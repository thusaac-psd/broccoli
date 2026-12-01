use std::sync::{Arc, RwLock};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::process::Command;
use tokio::time::timeout;
use tracing::{info, warn};

#[derive(Clone, Debug)]
pub struct Probe {
    pub name: &'static str,
    pub command: &'static str,
    pub args: &'static [&'static str],
}

pub fn default_probes() -> &'static [Probe] {
    &[
        Probe {
            name: "gcc",
            command: "gcc",
            args: &["--version"],
        },
        Probe {
            name: "g++",
            command: "g++",
            args: &["--version"],
        },
        Probe {
            name: "clang",
            command: "clang",
            args: &["--version"],
        },
        Probe {
            name: "clang++",
            command: "clang++",
            args: &["--version"],
        },
        Probe {
            name: "python3",
            command: "python3",
            args: &["--version"],
        },
        Probe {
            name: "java",
            command: "java",
            args: &["-version"],
        },
        Probe {
            name: "javac",
            command: "javac",
            args: &["-version"],
        },
        // The C library every compiled program links against.
        Probe {
            name: "libc",
            command: "ldd",
            args: &["--version"],
        },
        // The C++ runtime a C++ program links against: the file the
        // compiler links, named by its full versioned path. Without g++ there
        // is none, and the probe says so as a missing command does.
        Probe {
            name: "libstdc++",
            command: "sh",
            args: &[
                "-c",
                "command -v g++ >/dev/null || exit 127; \
                 readlink -f \"$(g++ -print-file-name=libstdc++.so)\"",
            ],
        },
        Probe {
            name: "rustc",
            command: "rustc",
            args: &["--version"],
        },
        Probe {
            name: "go",
            command: "go",
            args: &["version"],
        },
        Probe {
            name: "kotlinc",
            command: "kotlinc",
            args: &["-version"],
        },
        Probe {
            name: "pypy3",
            command: "pypy3",
            args: &["--version"],
        },
        Probe {
            name: "fpc",
            command: "fpc",
            args: &["-iV"],
        },
        Probe {
            name: "node",
            command: "node",
            args: &["--version"],
        },
    ]
}

const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// The exit status a POSIX shell gives a command it cannot find.
const COMMAND_NOT_FOUND: i32 = 127;

/// The contents of the program a step's `argv[0]` runs, by path, so a cache
/// key names the very compiler that produced its outputs whatever language
/// it is: a version flag only covers the toolchains [`default_probes`] lists.
/// Hashed once per file version (device, inode, size, modification time).
#[derive(Default)]
pub struct ProgramHashes(
    std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, (FileVersion, String)>>,
);

type FileVersion = (u64, u64, u64, i64, i64);

/// Where a sandboxed step finds a program named without a path.
const PROGRAM_PATH: &[&str] = &[
    "/usr/local/sbin",
    "/usr/local/bin",
    "/usr/sbin",
    "/usr/bin",
    "/sbin",
    "/bin",
];

impl ProgramHashes {
    /// The content hashes of the programs a step's command runs: `argv[0]`,
    /// and every later argument that is an absolute path to an executable
    /// file, which a launcher (`env`, a wrapper script) runs in turn. Go
    /// compiles as `/usr/bin/env ... /usr/bin/go build`, and the cache key
    /// names the `go` it ran, not only `env`.
    pub async fn of_command(&self, argv: &[String]) -> String {
        let mut programs = Vec::new();
        for (i, arg) in argv.iter().enumerate() {
            if i == 0 || is_executable_path(arg) {
                programs.push(self.of(arg).await);
            }
        }
        programs.join("\0")
    }

    /// The content hash of the program `argv0` names, following symlinks;
    /// `argv0` itself when no such file exists here.
    pub async fn of(&self, argv0: &str) -> String {
        let Some(path) = resolve(argv0) else {
            return format!("unresolved:{argv0}");
        };
        let Ok(meta) = std::fs::metadata(&path) else {
            return format!("unresolved:{argv0}");
        };
        use std::os::unix::fs::MetadataExt;
        let version = (
            meta.dev(),
            meta.ino(),
            meta.size(),
            meta.mtime(),
            meta.mtime_nsec(),
        );
        if let Some((seen, hash)) = self.0.lock().unwrap_or_else(|p| p.into_inner()).get(&path)
            && *seen == version
        {
            return hash.clone();
        }
        let hashed = {
            let path = path.clone();
            tokio::task::spawn_blocking(move || -> std::io::Result<String> {
                use sha2::{Digest, Sha256};
                use std::io::Read;
                let mut file = std::fs::File::open(&path)?;
                let mut hasher = Sha256::new();
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    let n = file.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    hasher.update(&buf[..n]);
                }
                Ok(hex::encode(hasher.finalize()))
            })
            .await
        };
        match hashed {
            Ok(Ok(hash)) => {
                self.0
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .insert(path, (version, hash.clone()));
                hash
            }
            _ => format!("unreadable:{}", path.display()),
        }
    }
}

/// Whether `arg` is an absolute path to an executable regular file.
fn is_executable_path(arg: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    arg.starts_with('/')
        && std::fs::metadata(arg).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The file `argv0` runs: itself when it names a path, else the first match
/// in [`PROGRAM_PATH`]; symlinks resolved.
fn resolve(argv0: &str) -> Option<std::path::PathBuf> {
    let candidate = if argv0.contains('/') {
        std::path::PathBuf::from(argv0)
    } else {
        PROGRAM_PATH
            .iter()
            .map(|dir| std::path::Path::new(dir).join(argv0))
            .find(|p| p.is_file())?
    };
    std::fs::canonicalize(candidate).ok()
}

/// The toolchains this worker compiles with, as far as its probes could tell.
/// Part of every compile-cache key, so two workers share compiled artifacts
/// only when their toolchains match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolchainFingerprint {
    /// Every probe either reported a version or found its toolchain absent.
    Known(String),
    /// A probe failed in a way that says nothing about the toolchain (it
    /// timed out, exited non-zero, or could not be started for a reason other
    /// than the binary being absent). No cache key built from it can be
    /// trusted, so this worker compiles without the cache.
    Unreliable,
}

impl ToolchainFingerprint {
    /// The fingerprint to key the compile cache with, if it is trustworthy.
    pub fn cache_key_part(&self) -> Option<&str> {
        match self {
            Self::Known(fingerprint) => Some(fingerprint),
            Self::Unreliable => None,
        }
    }
}

impl std::fmt::Display for ToolchainFingerprint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Known(fingerprint) => f.write_str(fingerprint),
            Self::Unreliable => f.write_str("unreliable"),
        }
    }
}

/// This worker's current fingerprint. One that starts out unreliable is
/// probed again in the background until it is known, so a transient probe
/// failure at boot does not disable the compile cache for the life of the
/// process. Cloning shares it.
#[derive(Clone, Debug)]
pub struct SharedFingerprint(Arc<RwLock<ToolchainFingerprint>>);

impl From<ToolchainFingerprint> for SharedFingerprint {
    fn from(fingerprint: ToolchainFingerprint) -> Self {
        Self(Arc::new(RwLock::new(fingerprint)))
    }
}

/// First and longest delay between re-probes of an unreliable fingerprint.
const REPROBE_START: Duration = Duration::from_secs(5);
const REPROBE_MAX: Duration = Duration::from_secs(300);

impl SharedFingerprint {
    pub fn current(&self) -> ToolchainFingerprint {
        self.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Probe `probes` now, and keep re-probing in the background while the
    /// result is unreliable.
    pub async fn probe(probes: &'static [Probe]) -> Self {
        Self::probe_with(move || compute(probes)).await
    }

    async fn probe_with<F, Fut>(probe: F) -> Self
    where
        F: Fn() -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ToolchainFingerprint> + Send,
    {
        let shared = Self::from(probe().await);
        if shared.current() == ToolchainFingerprint::Unreliable {
            warn!(
                "Toolchain fingerprint unreliable; compile cache disabled until a re-probe succeeds"
            );
            let retry = shared.clone();
            tokio::spawn(async move { retry.reprobe(probe).await });
        }
        shared
    }

    async fn reprobe<F, Fut>(&self, probe: F)
    where
        F: Fn() -> Fut,
        Fut: std::future::Future<Output = ToolchainFingerprint>,
    {
        let mut delay = REPROBE_START;
        loop {
            tokio::time::sleep(delay).await;
            let fingerprint = probe().await;
            if fingerprint != ToolchainFingerprint::Unreliable {
                info!(fingerprint = %fingerprint, "Toolchain re-probe succeeded; compile cache enabled");
                *self.0.write().unwrap_or_else(|e| e.into_inner()) = fingerprint;
                return;
            }
            delay = (delay * 2).min(REPROBE_MAX);
            warn!(
                retry_in_secs = delay.as_secs(),
                "Toolchain re-probe still unreliable"
            );
        }
    }
}

/// What one probe found.
enum ProbeOutcome {
    Version(String),
    Absent,
    Failed,
}

pub async fn compute(probes: &[Probe]) -> ToolchainFingerprint {
    let mut entries: Vec<(&'static str, String)> = Vec::with_capacity(probes.len());
    for probe in probes {
        let entry = match probe_one(probe).await {
            ProbeOutcome::Version(version) => version,
            ProbeOutcome::Absent => "absent".to_string(),
            ProbeOutcome::Failed => return ToolchainFingerprint::Unreliable,
        };
        entries.push((probe.name, entry));
    }
    entries.sort_by_key(|(name, _)| *name);

    let mut hasher = Sha256::new();
    for (name, output) in &entries {
        hasher.update(name.as_bytes());
        hasher.update(b"\0");
        hasher.update(output.as_bytes());
        hasher.update(b"\0");
    }
    ToolchainFingerprint::Known(hex::encode(hasher.finalize()))
}

async fn probe_one(probe: &Probe) -> ProbeOutcome {
    let mut cmd = Command::new(probe.command);
    cmd.args(probe.args);
    cmd.kill_on_drop(true);

    match timeout(PROBE_TIMEOUT, cmd.output()).await {
        Ok(Ok(output)) if output.status.success() => {
            let mut combined = Vec::with_capacity(output.stdout.len() + output.stderr.len());
            combined.extend_from_slice(&output.stdout);
            combined.extend_from_slice(&output.stderr);
            let text = String::from_utf8_lossy(&combined).trim().to_string();
            info!(probe = probe.name, version = %text, "toolchain probe succeeded");
            ProbeOutcome::Version(text)
        }
        // A shell's "command not found": the toolchain is not installed.
        Ok(Ok(output)) if output.status.code() == Some(COMMAND_NOT_FOUND) => {
            info!(probe = probe.name, "toolchain not installed");
            ProbeOutcome::Absent
        }
        Ok(Ok(output)) => {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            warn!(
                probe = probe.name,
                exit_code = output.status.code(),
                stderr = %stderr,
                "toolchain probe exited non-zero; compile cache disabled"
            );
            ProbeOutcome::Failed
        }
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            info!(probe = probe.name, "toolchain not installed");
            ProbeOutcome::Absent
        }
        Ok(Err(e)) => {
            warn!(probe = probe.name, error = %e, "toolchain probe failed to spawn; compile cache disabled");
            ProbeOutcome::Failed
        }
        Err(_) => {
            warn!(
                probe = probe.name,
                "toolchain probe timed out; compile cache disabled"
            );
            ProbeOutcome::Failed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_program_hash_follows_the_file_argv0_runs() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("cc");
        std::fs::write(&program, "version one").unwrap();
        let hashes = ProgramHashes::default();
        let argv0 = program.to_str().unwrap();
        let first = hashes.of(argv0).await;
        assert_eq!(
            hashes.of(argv0).await,
            first,
            "the same file, the same hash"
        );
        // Another compiler at the same path, as an upgrade leaves it.
        std::fs::remove_file(&program).unwrap();
        std::fs::write(&program, "version two").unwrap();
        assert_ne!(hashes.of(argv0).await, first);
        assert_eq!(
            hashes.of("no-such-program-here").await,
            "unresolved:no-such-program-here"
        );
        assert!(
            !hashes.of("sh").await.starts_with("unresolved"),
            "found on the path"
        );
    }

    /// A launcher's command names the program it launches: replacing that
    /// program changes the command's hash, while plain arguments (flags,
    /// source files, data that is not executable) do not count as programs.
    #[tokio::test]
    async fn a_command_hash_covers_the_programs_a_launcher_runs() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let go = dir.path().join("go");
        let write_go = |body: &str| {
            let _ = std::fs::remove_file(&go);
            std::fs::write(&go, body).unwrap();
            std::fs::set_permissions(&go, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        write_go("go1.22");
        let data = dir.path().join("input.txt");
        std::fs::write(&data, "1 2").unwrap();
        let argv = |program: &std::path::Path| -> Vec<String> {
            vec![
                "/usr/bin/env".into(),
                "GOCACHE=/tmp/go".into(),
                program.to_str().unwrap().into(),
                "build".into(),
                data.to_str().unwrap().into(),
            ]
        };
        let hashes = ProgramHashes::default();
        let first = hashes.of_command(&argv(&go)).await;
        assert_eq!(first.split('\0').count(), 2, "env and go: {first}");
        write_go("go1.23");
        assert_ne!(hashes.of_command(&argv(&go)).await, first);
    }

    #[tokio::test]
    async fn compute_returns_nonempty_for_empty_probe_list() {
        let fp = compute(&[]).await;
        assert_eq!(fp.cache_key_part().map(str::len), Some(64));
    }

    #[tokio::test]
    async fn compute_is_deterministic_across_calls() {
        let probes = [
            Probe {
                name: "echo-a",
                command: "/bin/echo",
                args: &["a"],
            },
            Probe {
                name: "echo-b",
                command: "/bin/echo",
                args: &["b"],
            },
        ];
        let fp1 = compute(&probes).await;
        let fp2 = compute(&probes).await;
        assert_eq!(fp1, fp2);
    }

    #[tokio::test]
    async fn compute_is_order_independent() {
        let p1 = [
            Probe {
                name: "a",
                command: "/bin/echo",
                args: &["1"],
            },
            Probe {
                name: "b",
                command: "/bin/echo",
                args: &["2"],
            },
        ];
        let p2 = [
            Probe {
                name: "b",
                command: "/bin/echo",
                args: &["2"],
            },
            Probe {
                name: "a",
                command: "/bin/echo",
                args: &["1"],
            },
        ];
        assert_eq!(compute(&p1).await, compute(&p2).await);
    }

    #[tokio::test]
    async fn compute_differs_for_different_outputs() {
        let p1 = [Probe {
            name: "x",
            command: "/bin/echo",
            args: &["v1"],
        }];
        let p2 = [Probe {
            name: "x",
            command: "/bin/echo",
            args: &["v2"],
        }];
        assert_ne!(compute(&p1).await, compute(&p2).await);
    }

    #[tokio::test(start_paused = true)]
    async fn an_unreliable_fingerprint_is_reprobed_until_known() {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let probe = {
            let calls = calls.clone();
            move || {
                let n = calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                async move {
                    if n < 2 {
                        ToolchainFingerprint::Unreliable
                    } else {
                        ToolchainFingerprint::Known("fp".into())
                    }
                }
            }
        };
        let shared = SharedFingerprint::probe_with(probe).await;
        assert_eq!(shared.current(), ToolchainFingerprint::Unreliable);

        // Paused time auto-advances to each sleep: 5s, then 10s.
        while shared.current() == ToolchainFingerprint::Unreliable {
            tokio::task::yield_now().await;
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        assert_eq!(shared.current(), ToolchainFingerprint::Known("fp".into()));
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn missing_binaries_give_the_same_known_fingerprint() {
        let missing = [Probe {
            name: "x",
            command: "/no-such-binary-a",
            args: &[],
        }];
        let also_missing = [Probe {
            name: "x",
            command: "/no-such-binary-b",
            args: &[],
        }];
        let fp = compute(&missing).await;
        assert!(fp.cache_key_part().is_some());
        assert_eq!(fp, compute(&also_missing).await);
    }

    /// A probe that exits as a shell does for a missing command finds its
    /// toolchain absent, which keeps the fingerprint known.
    #[tokio::test]
    async fn a_probe_whose_command_is_missing_finds_its_toolchain_absent() {
        let probes = [Probe {
            name: "x",
            command: "sh",
            args: &["-c", "exit 127"],
        }];
        assert!(compute(&probes).await.cache_key_part().is_some());
    }

    /// On a host without g++ the libstdc++ probe finds it absent rather than
    /// failing, so a worker without C++ keeps its compile cache.
    #[tokio::test]
    async fn the_libstdcxx_probe_finds_no_gxx_absent() {
        let probe = default_probes()
            .iter()
            .find(|p| p.name == "libstdc++")
            .unwrap();
        let empty = tempfile::tempdir().unwrap();
        let status = std::process::Command::new("/bin/sh")
            .args(&probe.args[..])
            .env("PATH", empty.path())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(COMMAND_NOT_FOUND));
    }

    #[tokio::test]
    async fn a_failing_probe_makes_the_fingerprint_unreliable() {
        let probes = [
            Probe {
                name: "ok",
                command: "/bin/echo",
                args: &["1"],
            },
            Probe {
                name: "broken",
                command: "/bin/false",
                args: &[],
            },
        ];
        let fp = compute(&probes).await;
        assert_eq!(fp, ToolchainFingerprint::Unreliable);
        assert_eq!(fp.cache_key_part(), None);
    }
}
