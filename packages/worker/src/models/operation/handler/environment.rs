use super::super::file_cacher::{BlobError, Deterministic, InputMissing};
use super::super::models::{Environment, IOConfig, IOTarget, SessionFile, Step};
use super::super::sandbox::ExecutionResult;
use super::OperationHandler;
use super::metrics::{materialization_path_kind, session_file_kind};
use super::paths::{BoxFile, box_files, lexical_path, make_way, safe_join, validate_pipe_name};
use anyhow::{Context, Result, anyhow};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use tracing::{debug, info, instrument, warn};

/// An environment's files, by when they are placed in its box.
///
/// A cached step's outputs are reused for every operation whose
/// `key_inputs` hold the same content, so the step may see nothing else that
/// differs between them: a compile that could read the test's input would
/// carry it into the runs of other tests, and into the output its contestant
/// is shown.
#[derive(Debug, Default)]
pub(super) struct EnvironmentFiles<'a> {
    /// Placed as the box is created: everything, or, when a step of the
    /// environment is cached, only what its cached steps declare.
    pub first: Vec<&'a (String, SessionFile)>,
    /// Placed after the environment's cached steps, before its first other one.
    pub later: Vec<&'a (String, SessionFile)>,
}

impl<'a> EnvironmentFiles<'a> {
    /// Split the files of `environment` for the steps of `tasks` that run in
    /// it. Of several files for one path the first is the declared one: a
    /// submitted file named like the evaluator's own never lets a compile see
    /// the evaluator's.
    pub(super) fn split(environment: &'a Environment, tasks: &[Step]) -> Self {
        let mut cached = tasks
            .iter()
            .filter(|step| step.env_ref == environment.id)
            .filter_map(|step| step.cache.as_ref())
            .peekable();
        if cached.peek().is_none() {
            return Self {
                first: environment.files_in.iter().collect(),
                later: Vec::new(),
            };
        }
        let mut declared: HashSet<PathBuf> = cached
            .flat_map(|cache| &cache.key_inputs)
            .map(|path| lexical_path(path))
            .collect();
        let (first, later) = environment
            .files_in
            .iter()
            .partition(|(path, _)| declared.remove(&lexical_path(path)));
        Self { first, later }
    }
}

impl OperationHandler {
    pub(super) async fn create_sandbox(&self, box_id: &str) -> Result<PathBuf> {
        let sandbox_path = self
            .sandbox_manager
            .create_sandbox(Some(box_id))
            .await
            .context("Sandbox creation failed")?;
        Ok(sandbox_path)
    }

    /// Place `files` in the box at `working_dir`, replacing whatever is at
    /// their paths: a step that ran in the box owned it, so a link it left
    /// there must not lead the worker's writes out of the box.
    #[instrument(skip(self, files), fields(file_count = files.len()))]
    pub(super) async fn load_environment_files(
        &self,
        working_dir: &Path,
        files: &[&(String, SessionFile)],
    ) -> Result<()> {
        for (target_path, source) in files {
            let start = std::time::Instant::now();
            let source_kind = session_file_kind(source);
            let path_kind = materialization_path_kind(target_path, source);
            let dest = make_way(working_dir, target_path).await?;
            match source {
                SessionFile::Path { path: src } => {
                    let bytes = tokio::fs::copy(src, &dest).await.with_context(|| {
                        format!("Failed to copy file {} -> {}", src, dest.display())
                    })?;
                    self.record_file_materialization(
                        start,
                        source_kind,
                        path_kind,
                        "success",
                        bytes,
                    );
                }
                SessionFile::Content { content } => {
                    tokio::fs::write(&dest, content).await.with_context(|| {
                        format!("Failed to write content to {}", dest.display())
                    })?;
                    self.record_file_materialization(
                        start,
                        source_kind,
                        path_kind,
                        "success",
                        content.len() as u64,
                    );
                }
                SessionFile::Blob { hash: content_hash } => {
                    self.file_cacher
                        .fetch_to_path(content_hash, &dest)
                        .await
                        .map_err(|e| match e {
                            BlobError::Missing(hash) => anyhow::Error::new(InputMissing {
                                hash,
                                path: target_path.clone(),
                            }),
                            BlobError::Refused(why) => anyhow::Error::new(Deterministic(format!(
                                "blob {content_hash} for {target_path} is refused: {why}"
                            ))),
                            BlobError::Failed(why) => {
                                anyhow!("Failed to fetch blob {}: {}", content_hash, why)
                            }
                        })?;
                    let bytes = tokio::fs::metadata(&dest)
                        .await
                        .map(|m| m.len())
                        .unwrap_or(0);
                    self.record_file_materialization(
                        start,
                        source_kind,
                        path_kind,
                        "success",
                        bytes,
                    );
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        // 0o755 (world r-x), not 0o700: isolate runs the step as a
                        // per-box sandbox uid (first_uid + box_id), which does NOT
                        // own this worker-written file. A loaded source/input at
                        // 0o700 is unreadable to that uid -> the compiler (run as the
                        // sandbox uid) fails to open it. The execute bit is harmless
                        // for data files and required for any loaded executable.
                        // Matches restore_cached_outputs and file_cacher, all 0o755.
                        if let Err(e) =
                            std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755))
                        {
                            warn!(path = %dest.display(), error = %e, "Failed to set permissions on blob file");
                        }
                    }
                }
            }
            debug!(target = %target_path, dest = %dest.display(), "Loaded environment file");
        }
        Ok(())
    }

    pub(super) async fn prepare_io(
        &self,
        working_dir: &Path,
        io_config: &IOConfig,
        channel_names: &HashSet<String>,
    ) -> Result<(Option<PathBuf>, Option<PathBuf>, Option<PathBuf>)> {
        let stdin = self
            .prepare_io_target(working_dir, &io_config.stdin, channel_names)
            .await?;
        let stdout = self
            .prepare_io_target(working_dir, &io_config.stdout, channel_names)
            .await?;
        let stderr = self
            .prepare_io_target(working_dir, &io_config.stderr, channel_names)
            .await?;

        Ok((stdin, stdout, stderr))
    }

    async fn prepare_io_target(
        &self,
        working_dir: &Path,
        target: &IOTarget,
        channel_names: &HashSet<String>,
    ) -> Result<Option<PathBuf>> {
        match target {
            IOTarget::Null | IOTarget::Inherit => Ok(None),
            IOTarget::File { path } => {
                // Validate the redirect target is a safe box-relative path (no
                // absolute root, no `..`). Without this, an op-supplied
                // `io.stdout = File{path:"/etc/passwd"}` (or "../..") reads or
                // overwrites a host file outside the box -- under the mock
                // backend `resolve_runtime_path` joins it (an absolute path
                // replaces the base and escapes), and isolate's `--stdin`/etc.
                // must stay box-relative too. `safe_join` errors on any unsafe
                // component; we keep the original relative path so both backends
                // resolve it inside the box.
                safe_join(working_dir, path)?;
                Ok(Some(Path::new(path).to_path_buf()))
            }
            IOTarget::Pipe { name } => {
                validate_pipe_name(name)?;
                // A pipe is a declared channel: its FIFO lives in the step's
                // channels directory, outside every box. A FIFO inside a box
                // cannot join two steps: isolate runs one step per box at a
                // time and unlinks special files in the box before each run.
                if !channel_names.contains(name) {
                    return Err(anyhow!(
                        "Pipe '{}' names no declared channel; a pipe between steps is a channel",
                        name
                    ));
                }
                Ok(Some(PathBuf::from("/channels").join(name)))
            }
        }
    }

    /// Upload each of `step.collect` and return its blob hash by name.
    ///
    /// A file that is the step's own stdout or stderr redirect, and whose
    /// exact bytes `result` already carries inline, is not uploaded and gets
    /// no hash: the inline text is its content. A larger or non-text redirect
    /// (one the inline preview truncates or rewrites) is uploaded as usual.
    pub(super) async fn collect_output(
        &self,
        working_dir: &Path,
        step: &Step,
        result: &ExecutionResult,
    ) -> Result<HashMap<String, String>> {
        let mut collected = HashMap::new();
        for output in &step.collect {
            let files = box_files(working_dir, output).await?;
            if files.is_empty() {
                warn!(?output, "Collect output names no file in the box, skipping");
            }
            for BoxFile { relative, real } in files {
                if let Some(inline) = inline_copy(step, result, &relative)
                    && holds_exactly(&real, inline).await
                {
                    debug!(file = %relative, "Collected output travels inline");
                    continue;
                }
                let hash = self
                    .file_cacher
                    .upload_from_path(&real)
                    .await
                    .map_err(|e| match e {
                        BlobError::Refused(why) => anyhow::Error::new(Deterministic(format!(
                            "output file {relative} is refused by storage: {why}"
                        ))),
                        other => {
                            anyhow!("Failed to upload output file {}: {}", real.display(), other)
                        }
                    })?;
                info!(file = %relative, hash = %hash, "Collected output file");
                collected.insert(relative, hash);
            }
        }
        Ok(collected)
    }
}

/// The inline text `result` carries for `file_path`, when that file is the
/// step's stdout or stderr redirect target.
fn inline_copy<'a>(step: &Step, result: &'a ExecutionResult, file_path: &str) -> Option<&'a str> {
    let redirects =
        |target: &IOTarget| matches!(target, IOTarget::File { path } if path == file_path);
    if redirects(&step.io.stdout) {
        Some(&result.stdout)
    } else if redirects(&step.io.stderr) {
        Some(&result.stderr)
    } else {
        None
    }
}

/// Whether the file at `path` holds exactly the bytes of `text`. The length is
/// compared first, so a file larger than the inline preview is never read.
async fn holds_exactly(path: &Path, text: &str) -> bool {
    match tokio::fs::metadata(path).await {
        Ok(meta) if meta.len() == text.len() as u64 => tokio::fs::read(path)
            .await
            .is_ok_and(|bytes| bytes == text.as_bytes()),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use broccoli_types::types::{RunOptions, StepCacheConfig, StepKind};

    fn step(env: &str, key_inputs: Option<&[&str]>) -> Step {
        Step {
            id: "step".into(),
            kind: StepKind::default(),
            env_ref: env.into(),
            argv: vec![],
            conf: RunOptions::default(),
            io: IOConfig::default(),
            collect: vec![],
            depends_on: vec![],
            cache: key_inputs.map(|inputs| StepCacheConfig {
                key_inputs: inputs.iter().map(|s| s.to_string()).collect(),
                outputs: vec![],
            }),
            mounts: vec![],
            start_failure: None,
        }
    }

    fn environment(files: &[(&str, &str)]) -> Environment {
        let file = |(path, content): &(&str, &str)| {
            let content = content.to_string();
            (path.to_string(), SessionFile::Content { content })
        };
        Environment {
            id: "env".into(),
            files_in: files.iter().map(file).collect(),
        }
    }

    fn listed(files: &[&(String, SessionFile)]) -> Vec<String> {
        let one = |(path, source): &&(String, SessionFile)| match source {
            SessionFile::Content { content } => format!("{path}={content}"),
            other => format!("{path}={other:?}"),
        };
        files.iter().map(one).collect()
    }

    #[test]
    fn a_cached_steps_environment_first_gets_only_what_it_declares() {
        let env = environment(&[("main.c", "src"), ("lib.h", "lib"), ("input.txt", "test")]);
        let files = EnvironmentFiles::split(
            &env,
            &[
                step("env", Some(&["main.c", "./lib.h"])),
                step("env", None),
                step("other", Some(&["input.txt"])),
            ],
        );
        assert_eq!(listed(&files.first), ["main.c=src", "lib.h=lib"]);
        assert_eq!(listed(&files.later), ["input.txt=test"]);
    }

    #[test]
    fn an_environment_with_no_cached_step_gets_every_file_at_once() {
        let env = environment(&[("main.py", "src"), ("input.txt", "test")]);
        let files = EnvironmentFiles::split(&env, &[step("env", None)]);
        assert_eq!(listed(&files.first), ["main.py=src", "input.txt=test"]);
        assert!(files.later.is_empty());
    }

    /// A contestant can submit a file named like the test's input: their
    /// compile declares it and sees theirs, never the test's.
    #[test]
    fn a_submitted_file_named_like_the_input_does_not_declare_the_input() {
        let env = environment(&[
            ("main.c", "src"),
            ("./input.txt", "own"),
            ("input.txt", "test"),
        ]);
        let files = EnvironmentFiles::split(&env, &[step("env", Some(&["main.c", "./input.txt"]))]);
        assert_eq!(listed(&files.first), ["main.c=src", "./input.txt=own"]);
        assert_eq!(listed(&files.later), ["input.txt=test"]);
    }
}
