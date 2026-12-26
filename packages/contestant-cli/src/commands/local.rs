//! Running a solution on this machine, for `test --local` and `test -i`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use anyhow::{Context, bail};
use broccoli_cli_core::api::submission::SubmissionFileDto;
use broccoli_cli_core::config::UserConfig;

use super::context::Language;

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

/// Which system's commands a run uses.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Os {
    Unix,
    Windows,
}

const HOST: Os = if cfg!(windows) { Os::Windows } else { Os::Unix };

/// One program and its arguments, started without a shell, so no path in it
/// is ever quoted or read as a command.
#[derive(Debug, PartialEq, Eq)]
struct Step(Vec<String>);

impl Step {
    fn new<const N: usize>(words: [&str; N]) -> Self {
        Self(words.map(String::from).to_vec())
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.0[0]);
        command.args(&self.0[1..]);
        command
    }
}

/// How a language with no `[runtimes]` entry runs `file`: a compile, when it
/// needs one, and then the program.
fn default_steps(lang: &str, file: &str, outdir: &Path, os: Os) -> (Option<Step>, Step) {
    let program = outdir.join(match os {
        Os::Unix => "a.out",
        Os::Windows => "a.exe",
    });
    let program = program.to_string_lossy();
    let dir = outdir.to_string_lossy();
    let compiled = |step| (Some(step), Step::new([&program]));
    match lang {
        "cpp" => compiled(Step::new(["g++", "-O2", file, "-o", &program])),
        "c" => compiled(Step::new(["gcc", "-O2", file, "-o", &program])),
        "rust" => compiled(Step::new(["rustc", "-O", file, "-o", &program])),
        "java" => (
            Some(Step::new(["javac", file, "-d", &dir])),
            Step::new(["java", "-cp", &dir, "Main"]),
        ),
        "go" => (None, Step::new(["go", "run", file])),
        "javascript" => (None, Step::new(["node", file])),
        // Python's Windows installer adds `python`, never `python3`.
        _ => {
            let python = match os {
                Os::Unix => "python3",
                Os::Windows => "python",
            };
            (None, Step::new([python, file]))
        }
    }
}

/// A `[runtimes]` command with its `{file}` and `{outdir}` filled in, for
/// the system's shell: a filename may hold what the shell would act on (e.g.
/// `a;rm -rf ~.cpp`).
fn fill(template: &str, file: &str, outdir: &str, os: Os) -> String {
    let quote = |path: &str| match os {
        Os::Unix => format!("'{}'", path.replace('\'', r"'\''")),
        // No Windows path holds a quote.
        Os::Windows => format!("\"{path}\""),
    };
    template
        .replace("{file}", &quote(file))
        .replace("{outdir}", &quote(outdir))
}

/// What follows `cmd` to run `line`: with `/S`, cmd strips exactly the outer
/// quotes and reads the rest, the paths' own quotes included, as typed.
#[cfg_attr(not(windows), allow(dead_code))]
fn cmd_arguments(line: &str) -> String {
    format!("/S /C \"{line}\"")
}

#[cfg(windows)]
fn shell(line: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new("cmd");
    // As it is: `args` escapes quotes the way C programs read them, which
    // cmd does not.
    command.raw_arg(cmd_arguments(line));
    command
}

#[cfg(not(windows))]
fn shell(line: &str) -> Command {
    let mut command = Command::new("sh");
    command.args(["-c", line]);
    command
}

/// What `files` print for `input`, compiled and run in a fresh folder.
pub fn run(
    files: &[SubmissionFileDto],
    language: &Language,
    input: &[u8],
    config: &UserConfig,
) -> anyhow::Result<String> {
    let main_file = files
        .iter()
        .find(|file| language.claims(&file.filename))
        .or_else(|| files.first())
        .map(|f| &f.filename)
        .context("No source files provided")?;

    let scratch = ScratchDir::new()?;
    let dir = scratch.path();
    for file in files {
        fs::write(dir.join(&file.filename), &file.content)?;
    }
    let main_path = dir.join(main_file);
    let main_path = main_path.to_string_lossy();

    let output = match config.runtimes.get(&language.id) {
        // The user's own command, which may be `compile && run`.
        Some(template) => {
            let line = fill(template, &main_path, &dir.to_string_lossy(), HOST);
            execute(shell(&line), dir, input).context("Could not start a shell")?
        }
        None => {
            let (compile, program) = default_steps(&language.id, &main_path, dir, HOST);
            if let Some(compile) = compile {
                let compiled = start(&compile, dir, b"")?;
                if !compiled.status.success() {
                    bail!("Compilation failed:\n{}", said(&compiled));
                }
            }
            start(&program, dir, input)?
        }
    };
    if !output.status.success() {
        bail!("Runtime error:\n{}", said(&output));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn start(step: &Step, dir: &Path, input: &[u8]) -> anyhow::Result<Output> {
    execute(step.command(), dir, input)
        .with_context(|| format!("Could not run {}. Is it installed?", step.0[0]))
}

fn execute(mut command: Command, dir: &Path, input: &[u8]) -> std::io::Result<Output> {
    let mut child = command
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // feed stdin on a separate thread to avoid deadlock if the program fills the stdout pipe
    if let Some(mut stdin) = child.stdin.take() {
        let input = input.to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    child.wait_with_output()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(words: &[&str]) -> Step {
        Step(words.iter().map(|w| w.to_string()).collect())
    }

    #[test]
    fn each_system_runs_the_commands_it_has() {
        let dir = Path::new("out dir");
        let exe = dir.join("a.exe").to_string_lossy().into_owned();
        let out = dir.join("a.out").to_string_lossy().into_owned();
        assert_eq!(
            default_steps("cpp", "my sol.cpp", dir, Os::Windows),
            (
                Some(step(&["g++", "-O2", "my sol.cpp", "-o", &exe])),
                step(&[&exe])
            )
        );
        assert_eq!(
            default_steps("cpp", "my sol.cpp", dir, Os::Unix),
            (
                Some(step(&["g++", "-O2", "my sol.cpp", "-o", &out])),
                step(&[&out])
            )
        );
        assert_eq!(
            default_steps("python3", "sol.py", dir, Os::Windows),
            (None, step(&["python", "sol.py"]))
        );
        assert_eq!(
            default_steps("python3", "sol.py", dir, Os::Unix),
            (None, step(&["python3", "sol.py"]))
        );
    }

    #[test]
    fn a_runtime_quotes_its_paths_for_the_systems_shell() {
        let line = fill(
            r"py -3 {file} && dir {outdir}",
            r"C:\my dir\sol.py",
            r"C:\my dir",
            Os::Windows,
        );
        assert_eq!(line, r#"py -3 "C:\my dir\sol.py" && dir "C:\my dir""#);
        assert_eq!(
            cmd_arguments(&line),
            r#"/S /C "py -3 "C:\my dir\sol.py" && dir "C:\my dir"""#
        );
        assert_eq!(
            fill("python3 {file}", "/tmp/it's;x.py", "/tmp", Os::Unix),
            r"python3 '/tmp/it'\''s;x.py'"
        );
    }

    #[cfg(unix)]
    fn run_shell_script(runtime: &str, body: &str, input: &[u8]) -> anyhow::Result<String> {
        let mut config = UserConfig::default();
        config.runtimes.insert("script".into(), runtime.into());
        run(
            &[SubmissionFileDto {
                filename: "my $sol's.sh".into(),
                content: body.into(),
            }],
            &Language {
                id: "script".into(),
                extensions: vec!["sh".into()],
            },
            input,
            &config,
        )
    }

    #[cfg(unix)]
    #[test]
    fn a_solution_reads_the_input_and_its_output_comes_back() {
        assert_eq!(
            run_shell_script("sh {file}", "cat", b"1 2\n").unwrap(),
            "1 2\n"
        );
        let failed = run_shell_script("sh {file}", "echo no >&2; exit 1", b"").unwrap_err();
        assert_eq!(failed.to_string(), "Runtime error:\nno\n");
    }
}
