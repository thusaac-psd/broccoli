use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, bail};
use clap::Args;
use console::style;

use broccoli_cli_core::api::code_run::{CodeRunResponse, CustomTestCaseInput};
use broccoli_cli_core::api::problem::ProblemSamplesResponse;
use broccoli_cli_core::api::submission::SubmissionFileDto;
use broccoli_cli_core::client::Client;
use broccoli_cli_core::config::{self, load_user_config};
use broccoli_cli_core::model::{Standing, StatusDisplay, SubmissionStatus, VerdictDisplay};
use broccoli_cli_core::samples::SampleTexts;
use broccoli_cli_core::{resolve, samples};

use super::wait;
use super::{Rejected, context};

#[derive(Args)]
pub struct TestArgs {
    /// Source files to test
    #[arg(required = true)]
    pub files: Vec<String>,

    /// Problem label, position, title or #ID (e.g. A, 1, "Two Sum" or #42)
    #[arg(short = 'p', long)]
    pub problem: Option<String>,

    /// Contest ID or name (e.g. 3 or "Spring Round")
    #[arg(short = 'c', long)]
    pub contest: Option<String>,

    /// Programming language (auto-detected from file extensions if omitted)
    #[arg(short = 'l', long)]
    pub language: Option<String>,

    /// Input file for local-only testing
    #[arg(short = 'i', long)]
    pub input: Option<String>,

    /// Run tests locally instead of against the server
    #[arg(long, default_value = "false")]
    pub local: bool,
}

pub fn run(args: TestArgs) -> anyhow::Result<()> {
    let creds = crate::commands::credentials()?;
    let client = Client::new(creds);
    let user_config = load_user_config();

    let language = context::resolve_language(
        &args.files,
        args.language.as_deref(),
        || context::server_languages(&client),
        // The problem is resolved here only when detection fails, to say
        // which plugin closes a language; a run resolves it again below.
        || {
            let contest_ref = context::contest_ref(args.contest.as_deref()).ok();
            contest_ref
                .and_then(|contest_ref| {
                    let contest_id = resolve::contest_id(&client, &contest_ref).ok()?;
                    let problem_ref =
                        context::problem_ref(args.problem.as_deref(), &args.files, || {
                            contest_labels(&client, contest_id)
                        })?;
                    let problem = resolve::problem(&client, contest_id, &problem_ref).ok()?;
                    Some(context::Closed::of(&client, Some(contest_id), problem.id))
                })
                .unwrap_or_default()
        },
    )?;

    let mut files = Vec::new();
    for path in &args.files {
        let content =
            fs::read_to_string(path).with_context(|| format!("Failed to read: {}", path))?;
        let filename = std::path::Path::new(path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        files.push(SubmissionFileDto { filename, content });
    }

    if let Some(ref input_path) = args.input {
        let input = fs::read_to_string(input_path)
            .with_context(|| format!("Failed to read input file: {}", input_path))?;
        println!("{}  Running locally...", style("→").blue().bold());
        let output = run_local(&files, &language, &input, &user_config)?;
        println!("  Output:\n{}", output);
        return Ok(());
    }

    let contest_ref = context::contest_ref(args.contest.as_deref())?;
    let contest_ref = contest_ref.as_str();
    let problem_ref = context::problem_ref(args.problem.as_deref(), &args.files, || {
        resolve::contest_id(&client, contest_ref)
            .map(|cid| contest_labels(&client, cid))
            .unwrap_or_default()
    })
    .context("Which problem? Pass -p <label> (e.g. -p A), or name the file for it (c.cpp).")?;
    let problem_ref = problem_ref.as_str();

    // --local works offline from the cached samples: a contest id and a
    // `#ID` problem reference need no server to resolve.
    let resolved = resolve::contest_id(&client, contest_ref).and_then(|c| {
        let p = resolve::problem(&client, c, problem_ref)?;
        println!("{}  Problem {}", style("→").blue().bold(), style(&p).cyan());
        Ok((c, p.id))
    });
    let (contest_id, problem_id) = match resolved {
        Ok(ids) => ids,
        Err(e) if args.local => {
            let offline = resolve::offline_contest_id(contest_ref)
                .zip(resolve::explicit_problem_id(problem_ref));
            match offline {
                Some(ids) => ids,
                None => {
                    return Err(e.context(
                        "Offline, --local needs a numeric contest id and a #ID problem reference",
                    ));
                }
            }
        }
        Err(e) => return Err(e),
    };

    println!(
        "{}  Fetching sample test cases...",
        style("→").blue().bold()
    );
    let answer = match client.get_contest_problem_samples(contest_id, problem_id) {
        Ok(answer) => answer,
        Err(e) if args.local => {
            match samples::read(&config::problem_cache_dir(contest_id, problem_id)) {
                Some(cached) => {
                    println!("  {}", style("(offline — using cached samples)").yellow());
                    cached
                }
                None => {
                    return Err(e).context(
                        "Could not reach the server and no cached samples found. \
                     Run `broccoli contest problems <contest> -p <problem>` while online first.",
                    );
                }
            }
        }
        Err(e) => return Err(e).context("Failed to fetch sample test cases"),
    };

    if answer.samples.is_empty() {
        bail!("No sample test cases are available for this problem.");
    }

    if args.local {
        let samples = local_samples(answer)?;
        println!(
            "{}  Running {} sample(s) locally...",
            style("→").blue().bold(),
            samples.len()
        );
        run_samples_locally(&files, &language, &samples, &user_config)?;
        return Ok(());
    }
    let samples = samples::texts(&answer.samples)?;

    // Server hard-caps custom_test_cases at 10 (code_run.rs); cap the remote path
    // to match and warn. `--local` (above) runs all samples.
    const MAX_REMOTE_SAMPLES: usize = 10;
    let selected: &[_] = if samples.len() > MAX_REMOTE_SAMPLES {
        println!(
            "{}  This problem has {} samples; the server accepts at most {} per remote run. Testing the first {} — use --local to run all.",
            style("!").yellow().bold(),
            samples.len(),
            MAX_REMOTE_SAMPLES,
            MAX_REMOTE_SAMPLES
        );
        &samples[..MAX_REMOTE_SAMPLES]
    } else {
        &samples
    };

    println!(
        "{}  Running {} sample(s) on the server...",
        style("→").blue().bold(),
        selected.len()
    );
    let custom: Vec<CustomTestCaseInput> = selected
        .iter()
        .map(|s| CustomTestCaseInput {
            input: s.input.clone(),
            expected_output: Some(s.output.clone()),
        })
        .collect();

    let created = client
        .run_contest_code(contest_id, problem_id, files, &language.id, custom)
        .context("Failed to start code run")?;
    let result = poll_code_run(&client, created.id)?;
    print_remote_result(&result)?;

    Ok(())
}

/// The samples `--local` checks, or why it cannot: the CLI checks a
/// problem's samples only when its problem type checks them by comparing a
/// run's stdout with the sample's output.
fn local_samples(answer: ProblemSamplesResponse) -> anyhow::Result<Vec<SampleTexts>> {
    if !answer.sample_check.checks_locally() {
        bail!(
            "This problem's samples can only be checked by the server: its problem type runs \
             your solution with other processes (a manager or an interactor), so --local \
             cannot compare its output. Test it without --local."
        );
    }
    samples::texts(&answer.samples)
}

/// How long a remote `test` waits for its code run before it gives up.
const RUN_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

fn poll_code_run(client: &Client, run_id: i32) -> anyhow::Result<CodeRunResponse> {
    let check_later = "run the test again later, or test with --local.";
    let names = client.plugin_names();
    let (run, _) = wait::until_final(RUN_WAIT, check_later, &names, || {
        let run = client.get_code_run(run_id)?;
        Ok((Standing::Status(run.status), run))
    })?;
    Ok(run)
}

fn run_samples_locally(
    files: &[SubmissionFileDto],
    language: &context::Language,
    samples: &[SampleTexts],
    config: &broccoli_cli_core::config::UserConfig,
) -> anyhow::Result<()> {
    let mut passed = 0usize;
    for (i, sample) in samples.iter().enumerate() {
        match run_local(files, language, &sample.input, config) {
            Ok(output) => {
                let got = output.trim_end();
                let want = sample.output.trim_end();
                if got == want {
                    println!("  Sample {}: {} PASSED", i + 1, style("✓").green());
                    passed += 1;
                } else {
                    println!("  Sample {}: {} FAILED", i + 1, style("✗").red());
                    print_diff(want, got);
                }
            }
            Err(e) => {
                println!("  Sample {}: {} ERROR — {}", i + 1, style("✗").red(), e);
            }
        }
    }
    println!("  {}/{} samples passed.", passed, samples.len());
    samples_verdict(passed, samples.len())
}

/// Every sample passing is success; anything less is [`Rejected`].
fn samples_verdict(passed: usize, total: usize) -> anyhow::Result<()> {
    if passed == total {
        Ok(())
    } else {
        Err(Rejected(format!("{passed}/{total} samples passed")).into())
    }
}

fn print_diff(expected: &str, got: &str) {
    const CAP: usize = 40; // keep big outputs from flooding the terminal
    let exp: Vec<&str> = expected.lines().collect();
    let act: Vec<&str> = got.lines().collect();
    let max = exp.len().max(act.len());

    println!(
        "    diff ({} / {}):",
        style("- expected").red(),
        style("+ got").green()
    );
    let mut shown = 0usize;
    for i in 0..max {
        if shown >= CAP {
            // count rendered rows (differing pair = two rows) so the hint isn't an undercount
            let remaining: usize = (i..max)
                .map(|j| match (exp.get(j), act.get(j)) {
                    (Some(e), Some(a)) if e == a => 1,
                    (Some(_), Some(_)) => 2,
                    _ => 1,
                })
                .sum();
            println!(
                "    {}",
                style(format!("… {} more line(s)", remaining)).dim()
            );
            break;
        }
        match (exp.get(i), act.get(i)) {
            (Some(e), Some(a)) if e == a => {
                println!("      {}", style(format!("  {}", e)).dim());
                shown += 1;
            }
            (e, a) => {
                if let Some(e) = e {
                    println!("    {}", style(format!("- {}", e)).red());
                    shown += 1;
                }
                if let Some(a) = a {
                    println!("    {}", style(format!("+ {}", a)).green());
                    shown += 1;
                }
            }
        }
    }
    if exp.len() != act.len() {
        println!(
            "    {}",
            style(format!(
                "(expected {} line(s), got {})",
                exp.len(),
                act.len()
            ))
            .dim()
        );
    }
}

/// Temp working dir removed on drop, so runs never leak files on early return.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    fn new() -> anyhow::Result<Self> {
        // unpredictable name avoids collisions on a shared temp dir
        let nonce: u64 = rand::random();
        let path = std::env::temp_dir().join(format!(
            "broccoli-test-{}-{:016x}",
            std::process::id(),
            nonce
        ));
        fs::create_dir_all(&path)
            .with_context(|| format!("Failed to create temp dir: {}", path.display()))?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn run_local(
    files: &[SubmissionFileDto],
    language: &context::Language,
    input: &str,
    config: &broccoli_cli_core::config::UserConfig,
) -> anyhow::Result<String> {
    // template is trusted user config (may contain `compile && run`), so run via shell;
    // stdin is piped directly to keep untrusted paths/filenames out of the command string
    let cmd_template = config
        .runtimes
        .get(&language.id)
        .cloned()
        .unwrap_or_else(|| default_runtime(&language.id));

    let main_file = files
        .iter()
        .find(|file| language.claims(&file.filename))
        .or_else(|| files.first())
        .map(|f| &f.filename)
        .context("No source files provided")?;

    let scratch = ScratchDir::new()?;
    let tmp = scratch.path();

    for file in files {
        fs::write(tmp.join(&file.filename), &file.content)?;
    }

    // shell-quote substituted paths; {file} derives from a filename that could
    // contain shell metacharacters (e.g. `a;rm -rf ~.cpp`)
    let cmd_str = cmd_template
        .replace(
            "{file}",
            &shell_quote(&tmp.join(main_file).to_string_lossy()),
        )
        .replace("{outdir}", &shell_quote(&tmp.to_string_lossy()));

    let mut command = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", &cmd_str]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", &cmd_str]);
        c
    };

    let mut child = command
        .current_dir(tmp)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Failed to execute. Is the runtime installed?")?;

    // feed stdin on a separate thread to avoid deadlock if the program fills the stdout pipe
    if let Some(mut stdin) = child.stdin.take() {
        let input_bytes = input.as_bytes().to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&input_bytes);
        });
    }

    let output = child
        .wait_with_output()
        .context("Failed to wait for program")?;

    if !output.status.success() {
        bail!(
            "Runtime error:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Quote a path for safe interpolation into a shell command string.
fn shell_quote(s: &str) -> String {
    if cfg!(windows) {
        format!("\"{}\"", s.replace('"', ""))
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

fn default_runtime(lang: &str) -> String {
    match lang {
        "python3" | "python" => "python3 {file}".into(),
        "cpp" => "g++ -O2 {file} -o {outdir}/a.out && {outdir}/a.out".into(),
        "c" => "gcc -O2 {file} -o {outdir}/a.out && {outdir}/a.out".into(),
        "java" => "javac {file} -d {outdir} && java -cp {outdir} Main".into(),
        "rust" => "rustc -O {file} -o {outdir}/a.out && {outdir}/a.out".into(),
        "go" => "go run {file}".into(),
        "javascript" => "node {file}".into(),
        _ => "python3 {file}".into(),
    }
}

fn print_remote_result(run: &CodeRunResponse) -> anyhow::Result<()> {
    let judge = run.result.as_ref();

    if let Some(compile) = judge.and_then(|r| r.compile_output.as_deref())
        && !compile.trim().is_empty()
    {
        println!("  {} Compilation output:", style("!").yellow());
        for line in compile.lines() {
            println!("    {}", style(line).dim());
        }
    }

    if run.status == SubmissionStatus::CompilationError {
        bail!("Compilation failed.");
    }

    let cases = judge.map(|r| r.test_case_results.as_slice()).unwrap_or(&[]);
    if cases.is_empty() {
        // A run that stopped without producing results is an error, not a success:
        // exiting 0 here would tell the contestant "finished" with zero information.
        bail!(
            "Code run ended with status {} but returned no results.",
            run.status.human()
        );
    }
    let mut passed = 0usize;
    for (i, case) in cases.iter().enumerate() {
        if case.verdict.is_accepted() {
            println!("  Sample {}: {} PASSED", i + 1, style("\u{2713}").green());
            passed += 1;
        } else {
            println!(
                "  Sample {}: {} {} — got {:?}",
                i + 1,
                style("\u{2717}").red(),
                case.verdict.human(),
                case.stdout.as_deref().unwrap_or("").trim()
            );
        }
    }
    println!("  {}/{} passed.", passed, cases.len());

    samples_verdict(passed, cases.len())
}

/// The labels of `contest`'s problems, none when they cannot be read.
fn contest_labels(client: &Client, contest: broccoli_cli_core::ids::ContestId) -> Vec<String> {
    client
        .list_contest_problems(contest)
        .map(|ps| ps.into_iter().map(|p| p.label).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod verdict_tests {
    use super::*;
    use broccoli_cli_core::api::problem::{SampleCase, SampleCheck, StoredText};

    fn answer(sample_check: SampleCheck) -> ProblemSamplesResponse {
        ProblemSamplesResponse {
            samples: vec![SampleCase {
                input: StoredText::Text {
                    text: "1 2\n".into(),
                },
                output: StoredText::Text { text: "3\n".into() },
                description: None,
            }],
            sample_check,
        }
    }

    /// `--local` checks the samples of a problem whose type compares a
    /// run's stdout, and refuses one only the server can judge instead of
    /// diffing its output against a manager's input.
    #[test]
    fn local_checks_only_samples_its_problem_type_lets_it() {
        assert_eq!(
            local_samples(answer(SampleCheck::StdioDiff)).unwrap().len(),
            1
        );
        let refused = local_samples(answer(SampleCheck::ServerOnly)).unwrap_err();
        assert!(refused.to_string().contains("without --local"), "{refused}");
    }

    #[test]
    fn a_failed_sample_is_a_rejection_not_an_error() {
        assert!(samples_verdict(2, 2).is_ok());
        let err = samples_verdict(1, 2).unwrap_err();
        assert_eq!(
            err.downcast_ref::<Rejected>().unwrap().0,
            "1/2 samples passed"
        );
    }
}
