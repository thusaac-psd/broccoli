//! Confirming that a failed compile's toolchain could not start: the output
//! of a compile reads so by its toolchain's signs only as a candidate, and
//! the worker then compiles the signs' probe with the same toolchain and
//! limits. A probe that compiles shows the toolchain starts, so the failure
//! depends on the submitted source.

use super::super::models::*;
use super::super::sandbox::{ExecutionResult, RunOptions, SandboxManager, Stop};
use super::paths::safe_join;
use broccoli_types::types::{StartFailureFinding, StartFailureSigns, StartProbe};
use std::io::Write;
use std::path::Path;

/// What the worker finds about `step`, a compile that failed as `result` in
/// box `box_id` (working directory `working_dir`) under `run_options`: `None`
/// when the step declares no signs, did not fail with output, or its output
/// does not read as its toolchain failing to start.
pub(super) async fn find(
    sandbox: &(dyn SandboxManager + Send + Sync),
    box_id: &str,
    working_dir: &Path,
    step: &Step,
    result: &ExecutionResult,
    run_options: &RunOptions,
    stop: Stop,
) -> Option<StartFailureFinding> {
    let signs = step.start_failure.as_ref()?;
    if result.exit_code == Some(0) || result.stopped {
        return None;
    }
    let output = [&result.stderr, &result.stdout]
        .into_iter()
        .find(|output| !output.trim().is_empty())?;
    match read(signs, output)? {
        Err(reason) => Some(StartFailureFinding::Unchecked { reason }),
        Ok(None) => Some(StartFailureFinding::NoProbe),
        Ok(Some(probe)) => Some(
            run_probe(sandbox, box_id, working_dir, probe, run_options, stop)
                .await
                .unwrap_or_else(|reason| StartFailureFinding::Unchecked { reason }),
        ),
    }
}

/// Whether `output` reads as a failure to start by `signs`, and if so the
/// probe that confirms it.
fn read<'a>(
    signs: &'a StartFailureSigns,
    output: &str,
) -> Option<Result<Option<&'a StartProbe>, String>> {
    match signs.read_as_failure_to_start(output) {
        Ok(false) => None,
        Ok(true) => Some(Ok(signs.probe.as_ref())),
        Err(reason) => Some(Err(format!("the toolchain's signs are wrong: {reason}"))),
    }
}

/// Write `probe`'s files into the box and compile them as the failed compile
/// ran, with nothing on its standard streams.
async fn run_probe(
    sandbox: &(dyn SandboxManager + Send + Sync),
    box_id: &str,
    working_dir: &Path,
    probe: &StartProbe,
    run_options: &RunOptions,
    stop: Stop,
) -> Result<StartFailureFinding, String> {
    if probe.command.is_empty() {
        return Err("the probe has no command".to_string());
    }
    for file in &probe.files {
        write_new(working_dir, &file.filename, &file.content)?;
    }
    let options = RunOptions {
        stdin: None,
        stdout: None,
        stderr: None,
        ..run_options.clone()
    };
    let ran = sandbox
        .execute_until(box_id, probe.command.clone(), &options, stop)
        .await
        .map_err(|e| format!("the probe could not be run: {e}"))?;
    Ok(match ran.exit_code {
        Some(0) => StartFailureFinding::ProbeCompiled,
        _ if ran.stopped => {
            return Err("the probe was stopped: the operation's arbiter had ended".to_string());
        }
        _ => StartFailureFinding::ProbeFailed,
    })
}

/// Write `content` to `name` in `working_dir` as a new file: whatever the
/// failed compile left at that path is removed first, and the file is
/// created without following a link there.
fn write_new(working_dir: &Path, name: &str, content: &str) -> Result<(), String> {
    let path = safe_join(working_dir, name).map_err(|e| format!("probe file {name:?}: {e}"))?;
    if path.parent() != Some(working_dir) {
        return Err(format!(
            "probe file {name:?} is not a plain name in the working directory"
        ));
    }
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("probe file {name:?} could not be replaced: {e}")),
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut file| file.write_all(content.as_bytes()))
        .map_err(|e| format!("probe file {name:?} could not be written: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A probe file replaces whatever the failed compile left at its path,
    /// a link included, and never writes through the link.
    #[test]
    fn a_probe_file_replaces_what_the_compile_left_without_following_a_link() {
        let outside = tempfile::tempdir().unwrap();
        let target = outside.path().join("host.txt");
        std::fs::write(&target, "host").unwrap();
        let box_dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(&target, box_dir.path().join("probe.c")).unwrap();
        std::fs::write(box_dir.path().join("probe.h"), "left over").unwrap();

        write_new(box_dir.path(), "probe.c", "int main(){}").unwrap();
        write_new(box_dir.path(), "probe.h", "").unwrap();

        assert_eq!(std::fs::read_to_string(&target).unwrap(), "host");
        let written = box_dir.path().join("probe.c");
        assert!(!written.symlink_metadata().unwrap().is_symlink());
        assert_eq!(std::fs::read_to_string(written).unwrap(), "int main(){}");
        assert_eq!(
            std::fs::read_to_string(box_dir.path().join("probe.h")).unwrap(),
            ""
        );
    }

    /// A probe file is a plain name in the working directory.
    #[test]
    fn a_probe_file_outside_the_working_directory_is_refused() {
        let box_dir = tempfile::tempdir().unwrap();
        for name in ["../escape.c", "/etc/passwd", "sub/probe.c", ""] {
            assert!(write_new(box_dir.path(), name, "x").is_err(), "{name:?}");
        }
    }
}
