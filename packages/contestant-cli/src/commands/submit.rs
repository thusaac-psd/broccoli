use super::wait;
use super::{Rejected, ResultHidden, context};
use anyhow::Context;
use broccoli_cli_core::api::contest::ContestProblemResponse;
use broccoli_cli_core::api::submission::SubmissionFileDto;
use broccoli_cli_core::client::Client;
use broccoli_cli_core::fmt;
use broccoli_cli_core::ids::{ContestId, ProblemId};
use broccoli_cli_core::model::{Standing, StatusDisplay, VerdictDisplay};
use broccoli_cli_core::resolve;
use clap::Args;
use console::style;
use dialoguer::Select;
use dialoguer::theme::ColorfulTheme;
use std::collections::HashMap;
use std::fs;
use std::io::IsTerminal;
use std::time::Duration;

#[derive(Args)]
pub struct SubmitArgs {
    /// Source files to submit
    #[arg(required = true)]
    pub files: Vec<String>,

    /// Contest ID or name (e.g. 3 or "Spring Round")
    #[arg(short = 'c', long, conflicts_with = "no_contest")]
    pub contest: Option<String>,

    /// Problem label, position, title or #ID (e.g. A, 1, "Two Sum" or #42);
    /// with --no-contest, the problem id
    #[arg(short = 'p', long)]
    pub problem: Option<String>,

    /// Submit to a standalone problem instead of a contest
    #[arg(long, default_value_t = false)]
    pub no_contest: bool,

    /// Programming language (auto-detected from file extension if omitted)
    #[arg(short = 'l', long)]
    pub language: Option<String>,

    /// Wait for the verdict after submitting. Gives up after 5 minutes
    /// (exit status 4) while the submission is still queued or judged; it
    /// is not cancelled, and `broccoli status <id>` shows it later.
    #[arg(short = 'w', long, default_value_t = false)]
    pub watch: bool,
}

pub fn run(args: SubmitArgs) -> anyhow::Result<()> {
    let creds = crate::commands::credentials()?;
    let client = Client::new(creds);
    let ctx = context::discover_context();

    let contest_id: Option<ContestId> = if args.no_contest {
        None
    } else {
        let contest_ref = context::contest_ref(args.contest.as_deref())?;
        Some(resolve::contest_id(&client, &contest_ref)?)
    };
    let problem_id: ProblemId = match contest_id {
        Some(cid) => {
            // Said before anything is sent: a contest remembered from this
            // folder or the config is the one a submit silently goes to.
            let title = client.get_contest(cid).map(|c| c.title).ok();
            println!(
                "{}  Contest {}{}",
                style("→").blue().bold(),
                style(title.as_deref().unwrap_or(&cid.to_string())).cyan(),
                if args.contest.is_none() {
                    " (from .broccoli or your config)"
                } else {
                    ""
                }
            );
            let problems = client.list_contest_problems(cid).unwrap_or_default();
            let problem_ref =
                match context::problem_ref(args.problem.as_deref(), &args.files, || {
                    problems.iter().map(|p| p.label.clone()).collect()
                }) {
                    Some(problem_ref) => problem_ref,
                    None => pick_problem(&problems)?,
                };
            let problem = resolve::problem(&client, cid, &problem_ref)?;
            println!(
                "{}  Problem {}",
                style("→").blue().bold(),
                style(&problem).cyan()
            );
            problem.id
        }
        None => resolve::standalone_problem_id(
            args.problem
                .as_deref()
                .context("No problem given. Pass its id with -p.")?,
        )?,
    };

    let mut submission_files = Vec::new();
    for path in &args.files {
        let content =
            fs::read_to_string(path).with_context(|| format!("Failed to read: {}", path))?;
        let filename = std::path::Path::new(path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        submission_files.push(SubmissionFileDto { filename, content });
    }

    let language = context::resolve_language(
        &args.files,
        args.language.as_deref(),
        || context::server_languages(&client),
        || context::Closed::of(&client, contest_id, problem_id),
    )?
    .id;

    println!(
        "{}  Language: {}",
        style("→").blue().bold(),
        style(&language).cyan()
    );

    if let [file] = submission_files.as_mut_slice() {
        // Read the problem the same way it is submitted: through its contest
        // when there is one, so another contest holding the same problem
        // cannot hide it here. A problem that cannot be read is sent as-is
        // and the server has the final word on its filename.
        let problem = match contest_id {
            Some(cid) => client.get_contest_problem(cid, problem_id),
            None => client.get_problem(problem_id),
        };
        if let Ok(problem) = problem
            && let Some(required) =
                single_required_filename(problem.submission_format.as_ref(), &language)
            && required != file.filename
        {
            println!(
                "{}  Submitting {} as {} (the filename this problem requires)",
                style("→").blue().bold(),
                style(&file.filename).cyan(),
                style(required).cyan()
            );
            file.filename = required.to_string();
        }
    }

    match contest_id {
        Some(c) => println!(
            "{}  Submitting to contest {}...",
            style("→").blue().bold(),
            style(c).cyan()
        ),
        None => println!(
            "{}  Submitting to standalone problem {}...",
            style("→").blue().bold(),
            style(&problem_id).cyan()
        ),
    }

    let sent = match contest_id {
        Some(cid) => {
            client.create_contest_submission(cid, problem_id, submission_files, &language, None)
        }
        None => client.create_submission(problem_id, submission_files, &language, None),
    };
    let submission = sent.map_err(|e| match may_have_been_recorded(&e) {
        true => anyhow::anyhow!(
            "{e}\nThe submission may have been recorded. Check `broccoli status` \
             before you submit again, or it may count twice."
        ),
        false => anyhow::Error::new(e).context("Failed to create submission"),
    })?;

    println!(
        "{}  Submitted! ID: {}",
        style("✓").green().bold(),
        style(submission.id).yellow()
    );

    // The folder remembers its contest and language, never the problem.
    if ctx.is_none() {
        let _ = context::save_context(&context::ProjectContext {
            contest: contest_id.map(|c| c.to_string()),
            language: Some(language),
        });
    }

    if args.watch {
        watch_verdict(&client, submission.id)?;
    } else {
        println!(
            "   Check the verdict any time with: {}",
            style(format!("broccoli status {}", submission.id)).cyan()
        );
    }

    Ok(())
}

/// Asks which problem to submit to, on a terminal; elsewhere refuses, so a
/// script never submits to a problem it did not name.
fn pick_problem(problems: &[ContestProblemResponse]) -> anyhow::Result<String> {
    let labels: Vec<&str> = problems.iter().map(|p| p.label.as_str()).collect();
    let refuse = || {
        anyhow::anyhow!(
            "Which problem? Pass -p <label> (one of {}), or name the file for it (c.cpp).",
            labels.join(", ")
        )
    };
    if problems.is_empty() || !(std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) {
        return Err(refuse());
    }
    let items: Vec<String> = problems
        .iter()
        .map(|p| match &p.problem_title {
            Some(title) => format!("{}. {title}", p.label),
            None => p.label.clone(),
        })
        .collect();
    let choice = Select::with_theme(&ColorfulTheme::default())
        .with_prompt("Submit to which problem? (Esc to cancel)")
        .items(&items)
        .interact_opt()?;
    choice.map(|i| problems[i].label.clone()).ok_or_else(refuse)
}

/// The one filename `submission_format` requires for `language`, if it
/// requires exactly one distinct non-empty name. `None` when the problem
/// fixes no filenames, says nothing about this language, or asks for several
/// files, since a single file cannot be renamed to fit those.
fn single_required_filename<'a>(
    submission_format: Option<&'a HashMap<String, Vec<String>>>,
    language: &str,
) -> Option<&'a str> {
    let mut names = submission_format?
        .get(language.trim())?
        .iter()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty());
    let first = names.next()?;
    names.all(|name| name == first).then_some(first)
}

/// How long `submit -w` waits for the verdict before it gives up.
const VERDICT_WAIT: Duration = Duration::from_secs(300);

fn watch_verdict(client: &Client, submission_id: i32) -> anyhow::Result<()> {
    let id = submission_id.to_string();
    let check_later = format!("check it later with `broccoli status {submission_id}`.");
    let names = client.plugin_names();
    let (sub, elapsed) = wait::until_final(VERDICT_WAIT, &check_later, &names, || {
        let sub = client
            .get_submission(&id)
            .context("Failed to poll submission status")?;
        Ok((Standing::of_submission(&sub), sub))
    })?;

    if Standing::of_submission(&sub) == Standing::Hidden {
        println!("{}", hidden_line(submission_id, elapsed.as_secs_f64()));
        return Err(ResultHidden.into());
    }

    let accepted = sub
        .result
        .as_ref()
        .and_then(|r| r.verdict.as_ref())
        .is_some_and(|v| v.is_accepted());
    // judged verdict if present, else where the submission stands
    let label = match sub.result.as_ref().and_then(|r| r.verdict.as_ref()) {
        Some(v) => v.human().to_string(),
        None => Standing::of_submission(&sub).human().to_string(),
    };
    let score = sub.result.as_ref().and_then(|r| r.score);
    println!(
        "{}",
        verdict_line(&label, accepted, score, elapsed.as_secs_f64())
    );

    if let Some(ref result) = sub.result {
        if let Some(msg) = result.error_message.as_deref().filter(|m| !m.is_empty()) {
            println!("  {}", style("Error:").red().bold());
            for line in msg.lines() {
                println!("    {}", style(line).red());
            }
        }
        if let Some(ref co) = result.compile_output
            && !co.is_empty()
        {
            println!("\n  Compilation output:");
            for line in co.lines() {
                println!("    {}", style(line).dim());
            }
        }
    }

    match accepted {
        true => Ok(()),
        false => Err(Rejected(label).into()),
    }
}

/// The line a submission whose verdict the contest hides ends on: neutral,
/// since nothing is decided for the viewer yet.
fn hidden_line(submission_id: i32, secs: f64) -> String {
    format!(
        "{}  Result hidden until the contest releases it ({secs:.1}s). See it then with `broccoli status {submission_id}`.",
        style("•").cyan().bold()
    )
}

/// The line a judged submission ends on. The score appears only when the
/// server reports one, as the bare number it sent: what it measures (points,
/// a fraction, a count) depends on the contest, so no unit is added.
fn verdict_line(label: &str, accepted: bool, score: Option<f64>, secs: f64) -> String {
    let score = score.map_or(String::new(), |s| format!(", score {}", fmt::score(s)));
    match accepted {
        true => format!(
            "{}  Accepted{score} ({secs:.1}s)",
            style("✓").green().bold()
        ),
        false => format!("{}  {label}{score} ({secs:.1}s)", style("✗").red().bold()),
    }
}

/// Whether a failed submit may still have created the submission: the server
/// could not say whether its first send took effect, or it was still running
/// when the client stopped waiting.
fn may_have_been_recorded(error: &broccoli_cli_core::client::ClientError) -> bool {
    matches!(
        error,
        broccoli_cli_core::client::ClientError::Api(api)
            if api.code == "IDEMPOTENCY_OUTCOME_UNKNOWN" || api.code == "IDEMPOTENCY_KEY_IN_PROGRESS"
    ) || matches!(
        error,
        broccoli_cli_core::client::ClientError::Network { .. }
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_hidden_result_reads_as_neither_accepted_nor_rejected() {
        let line = super::hidden_line(7, 2.0);
        assert!(
            line.contains("Result hidden until the contest releases it"),
            "{line}"
        );
        assert!(!line.contains('✗') && !line.contains('✓'), "{line}");
        assert!(line.contains("broccoli status 7"), "{line}");
    }

    #[test]
    fn a_verdict_shows_the_score_the_server_reports_without_a_unit() {
        let line = super::verdict_line("Accepted", true, Some(1.0), 2.0);
        assert!(line.ends_with("Accepted, score 1 (2.0s)"), "{line}");
        let line = super::verdict_line("Wrong Answer", false, None, 2.0);
        assert!(line.ends_with("Wrong Answer (2.0s)"), "{line}");
    }

    use super::single_required_filename;
    use std::collections::HashMap;

    fn format(entries: &[(&str, &[&str])]) -> HashMap<String, Vec<String>> {
        entries
            .iter()
            .map(|(lang, names)| {
                (
                    lang.to_string(),
                    names.iter().map(|n| n.to_string()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn one_required_name_is_chosen() {
        let f = format(&[("cpp", &["solution.cpp"]), ("python3", &["main.py"])]);
        assert_eq!(
            single_required_filename(Some(&f), "cpp"),
            Some("solution.cpp")
        );
        assert_eq!(
            single_required_filename(Some(&f), "python3"),
            Some("main.py")
        );
    }

    #[test]
    fn no_format_or_unlisted_language_has_no_name() {
        let f = format(&[("cpp", &["solution.cpp"])]);
        assert_eq!(single_required_filename(None, "cpp"), None);
        assert_eq!(single_required_filename(Some(&f), "java"), None);
        assert_eq!(single_required_filename(Some(&HashMap::new()), "cpp"), None);
    }

    #[test]
    fn several_distinct_names_have_no_single_name() {
        let f = format(&[("cpp", &["grader.cpp", "solution.cpp"])]);
        assert_eq!(single_required_filename(Some(&f), "cpp"), None);
    }

    #[test]
    fn repeated_blank_and_padded_names_collapse_to_one() {
        let f = format(&[("cpp", &[" solution.cpp", "", "solution.cpp ", "  "])]);
        assert_eq!(
            single_required_filename(Some(&f), " cpp "),
            Some("solution.cpp")
        );
    }

    #[test]
    fn only_blank_names_have_no_name() {
        let f = format(&[("cpp", &["", "  "])]);
        assert_eq!(single_required_filename(Some(&f), "cpp"), None);
    }
}
