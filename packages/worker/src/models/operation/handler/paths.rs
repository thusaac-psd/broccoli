use super::super::models::{IOTarget, OutputSpec, Step};
use super::super::sandbox::leftover::{Left, left_at, regain_access};
use super::super::sandbox::{DirectoryOptions, DirectoryRule};
use anyhow::{Context, Result, anyhow};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use tracing::{debug, warn};

/// Create a FIFO at `path`, readable and writable by everyone the umask allows,
/// as `mkfifo(1)` does, without spawning it.
pub(super) fn create_fifo(path: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    // SAFETY: `c_path` is a valid NUL-terminated string for the call.
    if unsafe { libc::mkfifo(c_path.as_ptr(), 0o666) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// A file a step left in its box: its path relative to the box, and the
/// canonical path to read it from.
pub(super) struct BoxFile {
    pub relative: String,
    pub real: PathBuf,
}

/// The files `output` names that are regular files inside the box at `base`,
/// sorted. Whatever else the program left at a path ([`Left`]) is left out.
pub(super) async fn box_files(base: &Path, output: &OutputSpec) -> Result<Vec<BoxFile>> {
    let mut files = Vec::new();
    for relative in output_paths(base, output).await? {
        let path = lexical_path(&relative);
        safe_join(base, &relative)?;
        let left = left_at(base, &path)
            .await
            .with_context(|| format!("Failed to inspect output {relative}"))?;
        match left {
            Left::File { real, .. } => files.push(BoxFile { relative, real }),
            Left::Missing => debug!(output = %relative, "Output not found; skipping"),
            Left::NotUsable => {
                warn!(output = %relative, "Output is not a readable regular file of the box; skipping");
            }
        }
    }
    Ok(files)
}

/// Check that every output in `outputs` is well formed, before the step that
/// leaves them runs: a malformed output is the operation's fault.
pub(super) fn validate_outputs<'a>(
    outputs: impl IntoIterator<Item = &'a OutputSpec>,
) -> Result<()> {
    for output in outputs {
        output_patterns(output)?;
    }
    Ok(())
}

/// The pattern of each path component a glob output names, none for a
/// single file.
fn output_patterns(output: &OutputSpec) -> Result<Vec<glob::Pattern>> {
    output.validate().map_err(|e| anyhow!(e))?;
    let pattern = match output {
        OutputSpec::File(_) => return Ok(Vec::new()),
        OutputSpec::Glob(pattern) => pattern,
    };
    pattern
        .split('/')
        .filter(|c| !c.is_empty() && *c != ".")
        .map(glob::Pattern::new)
        .collect::<Result<_, _>>()
        .with_context(|| format!("Invalid output glob '{pattern}'"))
}

/// The paths, relative to `base`, that `output` names: a file's own path,
/// whether or not it exists, or every path a glob matches, sorted. A glob
/// component matches entries of one directory level, never a hidden entry
/// unless the component itself starts with a dot, and only a real directory
/// (never a symlink) is descended into.
async fn output_paths(base: &Path, output: &OutputSpec) -> Result<Vec<String>> {
    let components = output_patterns(output)?;
    if let OutputSpec::File(path) = output {
        return Ok(vec![path.clone()]);
    }
    let options = glob::MatchOptions {
        require_literal_leading_dot: true,
        ..glob::MatchOptions::new()
    };
    let mut level = vec![String::new()];
    for (depth, component) in components.iter().enumerate() {
        let last = depth + 1 == components.len();
        let mut next = Vec::new();
        for dir in &level {
            regain_access(base, Path::new(dir));
            let mut entries = match tokio::fs::read_dir(base.join(dir)).await {
                Ok(entries) => entries,
                // A directory the program gave to nobody holds no output.
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
                    ) =>
                {
                    continue;
                }
                Err(e) => return Err(e).context("Failed to list a directory for an output glob"),
            };
            while let Some(entry) = entries.next_entry().await? {
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if !component.matches_with(&name, options) {
                    continue;
                }
                let path = if dir.is_empty() {
                    name
                } else {
                    format!("{dir}/{name}")
                };
                if last || entry.file_type().await?.is_dir() {
                    next.push(path);
                }
            }
        }
        level = next;
    }
    level.sort();
    Ok(level)
}

pub(super) fn safe_join(base: &Path, relative: &str) -> Result<PathBuf> {
    let mut resolved = base.to_path_buf();
    for component in Path::new(relative).components() {
        match component {
            Component::Normal(part) => resolved.push(part),
            Component::CurDir => {}
            _ => {
                return Err(anyhow!(
                    "Unsafe path component in '{}': {:?}",
                    relative,
                    component
                ));
            }
        }
    }
    Ok(resolved)
}

/// `path` without its `.` components, so two spellings of one file in a box
/// compare equal.
pub(super) fn lexical_path(path: &str) -> PathBuf {
    Path::new(path)
        .components()
        .filter(|component| !matches!(component, Component::CurDir))
        .collect()
}

/// The path of a new file `relative` in the box at `base`, with its
/// directories created and nothing left at it. A step that ran in the box may
/// have put anything there, so a link on the way is removed, never followed,
/// and so is a file that stands where a directory goes.
pub(super) async fn make_way(base: &Path, relative: &str) -> Result<PathBuf> {
    let dest = safe_join(base, relative)?;
    let inside = lexical_path(relative);
    let Some(parent) = inside.parent() else {
        return Err(anyhow!("'{relative}' names no file in the box"));
    };
    let context = || format!("Failed to make way for '{relative}'");
    regain_access(base, parent);
    let mut dir = base.to_path_buf();
    for component in parent.components() {
        dir.push(component);
        match tokio::fs::symlink_metadata(&dir).await {
            Ok(meta) if meta.is_dir() => continue,
            Ok(_) => tokio::fs::remove_file(&dir).await.with_context(context)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(context),
        }
        tokio::fs::create_dir(&dir).await.with_context(context)?;
    }
    let cleared = match tokio::fs::symlink_metadata(&dest).await {
        Ok(meta) if meta.is_dir() => tokio::fs::remove_dir_all(&dest).await,
        Ok(_) => tokio::fs::remove_file(&dest).await,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    };
    cleared.with_context(context)?;
    Ok(dest)
}

/// Translate a `MountSource::PlatformTool { name }` into a read-only directory
/// rule that makes `<tools_dir>/<name>` reachable inside the box at `inside_path`.
/// The tool name must be a single safe path component - no separators, NUL, or
/// `..` - so a malicious op cannot escape the configured tools directory.
///
/// isolate's `--dir` bind-mounts **directories**, not single files (a file source
/// fails with `ENOTDIR`: "Cannot mount ... Not a directory"). So we mount the whole
/// `tools_dir` read-only at the *parent* of `inside_path` - e.g. mount
/// `<tools_dir>` at `/tools` so the tool is reachable at `/tools/<name>`, exactly
/// where the resolver's argv invokes it. `inside_path` must therefore name a
/// directory parent, and its basename must equal `name` (so the in-box path lands
/// on the tool). `tools_dir` is platform-controlled, so exposing its contents
/// read-only to the trusted checker step is safe.
///
/// The default [`DirectoryOptions`] are intentional: `read_write = false` (the
/// tools are immutable to the sandboxed process) and `no_exec = false` (they must
/// be runnable). Mirrors the safety stance of [`validate_pipe_name`].
pub(super) fn platform_tool_directory_rule(
    inside_path: &str,
    name: &str,
    tools_dir: &Path,
) -> Result<DirectoryRule> {
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
        || name.contains("..")
    {
        return Err(anyhow!("Unsafe platform tool name: '{name}'"));
    }
    let inside = PathBuf::from(inside_path);
    if inside.file_name().and_then(|n| n.to_str()) != Some(name) {
        return Err(anyhow!(
            "platform tool inside_path '{inside_path}' basename must equal tool name '{name}'"
        ));
    }
    let inside_dir = match inside.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => {
            return Err(anyhow!(
                "platform tool inside_path '{inside_path}' must include a directory component"
            ));
        }
    };
    Ok(DirectoryRule {
        inside_path: inside_dir,
        outside_path: Some(tools_dir.to_path_buf()),
        options: DirectoryOptions::default(),
    })
}

/// Where a step's output files are, for the steps that take them
/// (`MountSource::StepOutput`).
#[derive(Debug)]
pub(super) struct StepOutputs {
    working_dir: PathBuf,
    /// The files the step's standard output and error are redirected to.
    redirects: Vec<PathBuf>,
}

impl StepOutputs {
    pub(super) fn of(step: &Step, working_dir: &Path) -> Self {
        let redirect = |target: &IOTarget| match target {
            IOTarget::File { path } => Some(lexical_path(path)),
            _ => None,
        };
        Self {
            working_dir: working_dir.to_path_buf(),
            redirects: [&step.io.stdout, &step.io.stderr]
                .into_iter()
                .filter_map(redirect)
                .collect(),
        }
    }
}

/// Resolve a `MountSource::StepOutput { from_step, file }` to the canonical
/// path of the producer step's `file`, or to `None` for an empty output. This
/// is the intra-op handoff: a dependent step consumes a prior step's output
/// file directly from that step's working dir - no blob round-trip.
///
/// `from_step` must be in the consuming step's `depends_on`, so it has already
/// run. The producer's box is writable by the contestant's program, so what it
/// left at `file` is read by [`left_at`]: only a regular file of the box is
/// handed over, never a link, which could give the author-controlled checker
/// a host file, nor a FIFO, whose copy would block forever.
///
/// The sandbox creates the files a step's standard streams are redirected to,
/// so one that is gone or replaced is the program's own doing: its output is
/// empty, as it is wherever else the redirect is read. Any other file the
/// producer did not leave is an error.
///
/// The resolved file is COPIED into the consumer's box by
/// [`stage_step_output_file`], NOT bind-mounted. isolate's `--dir` bind-mounts
/// **directories**, not single files - a file source fails with `ENOTDIR`
/// ("Cannot mount ... Not a directory"). Mounting the producer's *directory*
/// instead is unacceptable here: the producer (a solution exec/compile step)
/// holds the contestant's source and binary, which must never be exposed to the
/// author-controlled checker. A copy hands over exactly the one named file.
pub(super) async fn resolve_step_output_src(
    from_step: &str,
    file: &str,
    step_outputs: &HashMap<String, StepOutputs>,
    depends_on: &[String],
) -> Result<Option<PathBuf>> {
    if !depends_on.iter().any(|dep| dep == from_step) {
        return Err(anyhow!(
            "step mounts output of '{from_step}' but does not declare it in depends_on"
        ));
    }
    let producer = step_outputs
        .get(from_step)
        .ok_or_else(|| anyhow!("step mounts output of unknown step '{from_step}'"))?;
    safe_join(&producer.working_dir, file)?;
    let path = lexical_path(file);
    let left = left_at(&producer.working_dir, &path)
        .await
        .with_context(|| format!("inspecting step output '{file}' from '{from_step}'"))?;
    match left {
        Left::File { real, .. } => Ok(Some(real)),
        _ if producer.redirects.contains(&path) => {
            warn!(from_step, file, found = ?left, "A step left no usable output file; handing over an empty one");
            Ok(None)
        }
        _ => Err(anyhow!(
            "step output '{file}' from '{from_step}' is not a regular file of its box: {left:?}"
        )),
    }
}

/// Copy a [`resolve_step_output_src`] file, or an empty file for `None`, into
/// the consuming step's box working dir at `inside_path` (a box-relative path;
/// [`make_way`] keeps it inside the box). See [`resolve_step_output_src`] for
/// why the handoff is a copy rather than an isolate bind mount. The copy is
/// read by the consumer from its own cwd.
pub(super) async fn stage_step_output_file(
    src: Option<&Path>,
    inside_path: &str,
    consumer_working_dir: &Path,
) -> Result<()> {
    let dest = make_way(consumer_working_dir, inside_path).await?;
    let staged = match src {
        Some(src) => tokio::fs::copy(src, &dest).await.map(|_| ()),
        None => tokio::fs::write(&dest, "").await,
    };
    staged.with_context(|| format!("staging a step output at '{inside_path}'"))
}

pub(super) fn validate_pipe_name(name: &str) -> Result<()> {
    if name.is_empty() {
        return Err(anyhow!("Pipe/channel name cannot be empty"));
    }
    if name.contains('/') || name.contains('\\') || name.contains('\0') || name.contains("..") {
        return Err(anyhow!(
            "Pipe/channel name contains unsafe characters: '{name}'"
        ));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(anyhow!(
            "Pipe/channel name must be alphanumeric, underscore, or hyphen: '{name}'"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod make_way_tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[tokio::test]
    async fn a_link_a_step_planted_is_replaced_never_followed() {
        let root = tempfile::tempdir().unwrap();
        let outside = root.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("host.txt"), "host").unwrap();
        let base = root.path().join("box");
        std::fs::create_dir(&base).unwrap();
        symlink(outside.join("host.txt"), base.join("input.txt")).unwrap();
        symlink(&outside, base.join("data")).unwrap();
        std::fs::create_dir_all(base.join("was-a-dir/full")).unwrap();
        std::fs::write(base.join("was-a-file"), "").unwrap();

        for path in ["input.txt", "data/host.txt", "was-a-dir", "was-a-file/a"] {
            let dest = make_way(&base, path).await.unwrap();
            std::fs::write(&dest, "test").unwrap();
            assert!(std::fs::canonicalize(&dest).unwrap().starts_with(&base));
        }
        assert_eq!(
            std::fs::read_to_string(outside.join("host.txt")).unwrap(),
            "host"
        );
    }

    #[tokio::test]
    async fn a_path_that_is_no_file_in_the_box_is_refused() {
        let base = tempfile::tempdir().unwrap();
        std::fs::write(base.path().join("kept"), "").unwrap();
        for path in ["", ".", "./", "../out", "/etc/passwd"] {
            assert!(make_way(base.path(), path).await.is_err(), "{path:?}");
        }
        assert!(base.path().join("kept").exists());
    }
}

#[cfg(test)]
mod mount_tests {
    use super::*;

    #[test]
    fn platform_tool_mount_is_read_only_executable_under_tools_dir() {
        let tools = Path::new("/opt/broccoli/tools");
        let rule =
            platform_tool_directory_rule("/tools/broccoli-compare", "broccoli-compare", tools)
                .unwrap();

        // isolate binds directories, not files: mount the tools dir itself at the
        // parent of inside_path, so `/tools/broccoli-compare` resolves in-box.
        assert_eq!(rule.inside_path, PathBuf::from("/tools"));
        assert_eq!(
            rule.outside_path,
            Some(PathBuf::from("/opt/broccoli/tools")),
            "must bind the tools directory, not the single tool file"
        );
        // A mounted tool must be runnable but not writable.
        assert!(!rule.options.read_write, "tool mount must be read-only");
        assert!(!rule.options.no_exec, "tool mount must be executable");
    }

    #[test]
    fn platform_tool_inside_path_basename_must_match_name() {
        let tools = Path::new("/opt/broccoli/tools");
        // basename ("cmp") != tool name ("broccoli-compare") => the in-box path
        // would not land on the tool, so the rule must be rejected.
        assert!(
            platform_tool_directory_rule("/tools/cmp", "broccoli-compare", tools).is_err(),
            "mismatched basename must be rejected"
        );
    }

    #[test]
    fn platform_tool_inside_path_requires_directory_component() {
        let tools = Path::new("/opt/broccoli/tools");
        // A bare filename has no parent dir to mount the tools dir onto.
        assert!(
            platform_tool_directory_rule("broccoli-compare", "broccoli-compare", tools).is_err(),
            "bare inside_path (no directory component) must be rejected"
        );
    }

    #[test]
    fn platform_tool_name_rejects_path_traversal() {
        let tools = Path::new("/opt/broccoli/tools");
        for bad in ["../etc/passwd", "a/b", "..", "", "a\\b", "x\0y"] {
            assert!(
                platform_tool_directory_rule("/tools/x", bad, tools).is_err(),
                "name {bad:?} must be rejected"
            );
        }
    }

    fn dirs_with(step: &str, dir: &str) -> HashMap<String, StepOutputs> {
        let outputs = StepOutputs {
            working_dir: PathBuf::from(dir),
            redirects: vec![],
        };
        HashMap::from([(step.to_string(), outputs)])
    }

    /// A program can delete the file its output goes to or put anything in its
    /// place: its output is then empty, never an error, and what it planted is
    /// never handed over.
    #[tokio::test]
    async fn a_redirect_the_producer_replaced_is_an_empty_output() {
        let root = tempfile::tempdir().unwrap();
        let secret = root.path().join("secret.txt");
        std::fs::write(&secret, "host secret").unwrap();
        type Plant<'a> = &'a dyn Fn(&Path);
        let plants: [(&str, Plant); 4] = [
            ("deleted", &|_| {}),
            ("fifo", &|out| create_fifo(out).unwrap()),
            ("link", &|out| {
                std::os::unix::fs::symlink(&secret, out).unwrap();
            }),
            ("directory", &|out| std::fs::create_dir(out).unwrap()),
        ];
        for (name, plant) in plants {
            let producer = root.path().join(name);
            std::fs::create_dir(&producer).unwrap();
            plant(&producer.join("output.txt"));
            let outputs = StepOutputs {
                working_dir: producer,
                redirects: vec!["output.txt".into()],
            };
            let outputs = HashMap::from([("exec".to_string(), outputs)]);

            let src = resolve_step_output_src("exec", "./output.txt", &outputs, &["exec".into()])
                .await
                .unwrap();
            assert_eq!(src, None, "{name}");

            let consumer = root.path().join(format!("{name}-consumer"));
            std::fs::create_dir(&consumer).unwrap();
            stage_step_output_file(src.as_deref(), "output.txt", &consumer)
                .await
                .unwrap();
            assert_eq!(std::fs::read(consumer.join("output.txt")).unwrap(), b"");
        }
    }

    #[tokio::test]
    async fn step_output_src_resolves_a_real_file_under_from_step_dir() {
        let producer = tempfile::tempdir().unwrap();
        std::fs::write(producer.path().join("out.txt"), b"x").unwrap();
        let dirs = dirs_with("producer", producer.path().to_str().unwrap());
        let deps = ["producer".to_string()];
        let src = resolve_step_output_src("producer", "out.txt", &dirs, &deps)
            .await
            .unwrap()
            .expect("the file is there");
        let base = tokio::fs::canonicalize(producer.path()).await.unwrap();
        assert!(
            src.starts_with(&base),
            "resolved src must be inside the box"
        );
        assert_eq!(src.file_name().unwrap(), "out.txt");
    }

    #[tokio::test]
    async fn step_output_src_requires_declared_dependency() {
        let dirs = dirs_with("producer", "/work/a");
        // from_step not in depends_on -> rejected (ordering + visibility unsafe).
        assert!(
            resolve_step_output_src("producer", "out.txt", &dirs, &[])
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn step_output_src_rejects_file_path_traversal() {
        let dirs = dirs_with("producer", "/work/a");
        let deps = ["producer".to_string()];
        for bad in ["../escape", "/abs", "a/../../b"] {
            assert!(
                resolve_step_output_src("producer", bad, &dirs, &deps)
                    .await
                    .is_err(),
                "file {bad:?} must be rejected"
            );
        }
    }

    #[tokio::test]
    async fn step_output_src_unknown_from_step_errors() {
        let dirs: HashMap<String, StepOutputs> = HashMap::new();
        let deps = ["ghost".to_string()];
        assert!(
            resolve_step_output_src("ghost", "out.txt", &dirs, &deps)
                .await
                .is_err()
        );
    }

    /// SECURITY: a contestant can plant a symlink at the named output pointing at
    /// a host file (or the reference answer). `safe_join` passes it (the string is
    /// clean), so the canonicalize + containment check is the only thing that
    /// rejects it - without which the copy would follow it and hand the target's
    /// bytes to the author-controlled checker.
    #[cfg(unix)]
    #[tokio::test]
    async fn step_output_src_rejects_symlink_escaping_producer_box() {
        let producer = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), b"host secret").unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("secret.txt"),
            producer.path().join("out.txt"),
        )
        .unwrap();

        let dirs = dirs_with("producer", producer.path().to_str().unwrap());
        let deps = ["producer".to_string()];
        assert!(
            resolve_step_output_src("producer", "out.txt", &dirs, &deps)
                .await
                .is_err(),
            "a symlink escaping the producer box must be rejected"
        );
    }

    /// The producer box is where the contestant's program ran, so it can leave a
    /// FIFO at the output name. Copying it would block forever with no writer
    /// and wedge the worker; it is rejected before any copy.
    #[cfg(unix)]
    #[tokio::test]
    async fn step_output_src_rejects_a_fifo_left_by_the_producer() {
        let producer = tempfile::tempdir().unwrap();
        create_fifo(&producer.path().join("out.txt")).unwrap();

        let dirs = dirs_with("producer", producer.path().to_str().unwrap());
        let deps = ["producer".to_string()];
        let resolved = resolve_step_output_src("producer", "out.txt", &dirs, &deps).await;
        assert!(
            resolved.is_err(),
            "a FIFO must be rejected, got {resolved:?}"
        );
    }

    #[tokio::test]
    async fn stage_step_output_file_copies_only_the_named_file() {
        // The handoff copies exactly the one named file into the consumer box -
        // never the producer's other files (which hold the contestant's source).
        // This is what makes testlib (File-output) checkers work at all: isolate
        // cannot bind-mount a single file (ENOTDIR), so we copy instead.
        let producer = tempfile::tempdir().unwrap();
        let consumer = tempfile::tempdir().unwrap();
        std::fs::write(producer.path().join("out.txt"), b"contestant output").unwrap();
        std::fs::write(producer.path().join("solution.cpp"), b"secret source").unwrap();

        let dirs = dirs_with("producer", producer.path().to_str().unwrap());
        let deps = ["producer".to_string()];
        let src = resolve_step_output_src("producer", "out.txt", &dirs, &deps)
            .await
            .unwrap();

        stage_step_output_file(src.as_deref(), "output.txt", consumer.path())
            .await
            .unwrap();

        assert_eq!(
            std::fs::read(consumer.path().join("output.txt")).unwrap(),
            b"contestant output"
        );
        assert!(
            !consumer.path().join("solution.cpp").exists(),
            "only the single named file must be exposed to the checker"
        );
    }
}
