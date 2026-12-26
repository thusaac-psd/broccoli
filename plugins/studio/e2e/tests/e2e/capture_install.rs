//! The one-command install on a contestant machine: the script the server
//! serves downloads the agent and ffmpeg from the server's own
//! `/downloads`, checks their digests, enrols the machine and installs the
//! service, and the agent's uninstall leaves nothing. It installs under a
//! scratch root, which starts no service. The server hands out the system's
//! ffmpeg (`FFMPEG`, else `ffmpeg` on the PATH) as its static one.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

use serde_json::json;

use crate::common::E2eTestApp;

/// The real `broccoli-feeds`, built once into the test tools' directory.
fn feeds_binary() -> PathBuf {
    static BINARY: OnceLock<PathBuf> = OnceLock::new();
    BINARY
        .get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
            let target = root.join("target/test-tools");
            let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
            let status = Command::new(cargo)
                .current_dir(&root)
                .args(["build", "--offline", "--locked", "-p", "broccoli-feeds"])
                .arg("--target-dir")
                .arg(&target)
                .status()
                .expect("run cargo to build broccoli-feeds");
            assert!(status.success(), "building broccoli-feeds failed: {status}");
            target.join("debug/broccoli-feeds")
        })
        .clone()
}

/// The licence the test's server hands out with its ffmpeg.
const FFMPEG_LICENSE: &str = "GNU GENERAL PUBLIC LICENSE\nVersion 3\n";

/// The ffmpeg the test's server hands out.
fn ffmpeg() -> PathBuf {
    let path = std::env::var_os("FFMPEG").map_or_else(
        || {
            let found = Command::new("sh")
                .args(["-c", "command -v ffmpeg"])
                .output()
                .expect("look for ffmpeg");
            PathBuf::from(String::from_utf8(found.stdout).unwrap().trim())
        },
        PathBuf::from,
    );
    assert!(
        path.is_file(),
        "no ffmpeg: set FFMPEG or put it on the PATH"
    );
    path
}

/// A downloads directory serving `binary` as the agent for Linux, and
/// `ffmpeg` as the ffmpeg it sends feeds with, with its licence.
fn downloads(dir: &Path, binary: &Path, ffmpeg: &Path) -> PathBuf {
    for (tool, file) in [("feeds", binary), ("ffmpeg", ffmpeg)] {
        let tool_dir = dir.join("downloads").join(tool);
        std::fs::create_dir_all(&tool_dir).unwrap();
        for platform in ["linux-x86_64", "linux-aarch64"] {
            std::fs::copy(file, tool_dir.join(platform)).unwrap();
        }
        if tool == "ffmpeg" {
            std::fs::write(tool_dir.join("LICENSE.txt"), FFMPEG_LICENSE).unwrap();
        }
        std::fs::write(
            tool_dir.join("manifest.json"),
            json!({ "version": "test", "platforms": {
                "linux-x86_64": {}, "linux-aarch64": {}
            } })
            .to_string(),
        )
        .unwrap();
    }
    dir.join("downloads")
}

/// Every file under `dir`.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.push(path);
        }
    }
    found
}

/// Runs `script` as `curl … | sh -s -- server` would, under `root`, with
/// `path` before the PATH.
fn run_script(script: &[u8], server: &str, root: &Path, code: &str, path: Option<&Path>) -> Output {
    use std::io::Write;
    let mut search = std::env::var_os("PATH").unwrap_or_default();
    if let Some(dir) = path {
        let mut paths = vec![dir.to_path_buf()];
        paths.extend(std::env::split_paths(&search));
        search = std::env::join_paths(paths).unwrap();
    }
    let mut child = Command::new("sh")
        .args(["-s", "--", server])
        .env("PATH", search)
        .env("BROCCOLI_CAPTURE_ROOT", root)
        .env("BROCCOLI_CAPTURE_CODE", code)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(script).unwrap();
    child.wait_with_output().unwrap()
}

fn studio(contest: i32, name: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/{name}")
}

#[tokio::test(flavor = "multi_thread")]
async fn one_command_installs_the_agent_and_its_uninstall_leaves_nothing() {
    let scratch = tempfile::tempdir().unwrap();
    let binary = feeds_binary();
    let ffmpeg = ffmpeg();
    let app = E2eTestApp::start(crate::common::stack().downloads(downloads(
        scratch.path(),
        &binary,
        &ffmpeg,
    )))
    .await;
    let admin = app
        .create_user_with_role("install_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let res = app
        .post_with_token(&studio(contest, "capture/code"), &json!({}), &admin)
        .await;
    let code = res.body["code"].as_str().unwrap().to_string();

    // The script is a plain file on the server, open to any machine.
    let res = app
        .get_without_token("/assets/studio/capture-install.sh")
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let script = res.text.into_bytes();
    let server = app.base_url.clone();

    // A script cut short in transit does nothing.
    let cut = scratch.path().join("cut");
    let out = run_script(&script[..script.len() / 2], &server, &cut, &code, None);
    assert!(!out.status.success());
    assert_eq!(files(&cut), Vec::<PathBuf>::new());

    // A damaged download is refused, and nothing is installed.
    let shims = scratch.path().join("shims");
    std::fs::create_dir_all(&shims).unwrap();
    let real_curl = String::from_utf8(
        Command::new("sh")
            .args(["-c", "command -v curl"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let curl = shims.join("curl");
    std::fs::write(
        &curl,
        format!(
            "#!/bin/sh\n\
             {} \"$@\" || exit $?\n\
             for last; do :; done\n\
             case \"$last\" in *.sha256) ;; *) printf x >> \"$5\" ;; esac\n",
            real_curl.trim()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&curl, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let damaged = scratch.path().join("damaged");
    let out = run_script(&script, &server, &damaged, &code, Some(&shims));
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("damaged"), "{stderr}");
    assert!(
        files(&damaged).is_empty(),
        "left behind: {:?}",
        files(&damaged)
    );

    // The real install: the agent in its own place, its service, and the
    // machine enrolled under its hostname.
    let root = scratch.path().join("root");
    let out = run_script(&script, &server, &root, &code, None);
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let installed = root.join("usr/local/lib/broccoli-capture/broccoli-feeds");
    assert_eq!(
        std::fs::read(&installed).unwrap(),
        std::fs::read(&binary).unwrap()
    );
    let unit =
        std::fs::read_to_string(root.join("etc/systemd/system/broccoli-capture.service")).unwrap();
    assert!(unit.contains(&format!("ExecStart={} capture run", installed.display())));
    // The ffmpeg the server handed out sends the feeds, with its licence and
    // notice.
    let own_ffmpeg = root.join("usr/local/lib/broccoli-capture/ffmpeg");
    assert_eq!(
        std::fs::read(&own_ffmpeg).unwrap(),
        std::fs::read(&ffmpeg).unwrap()
    );
    assert!(unit.contains(&format!("--ffmpeg {}\n", own_ffmpeg.display())));
    assert!(
        root.join("usr/local/lib/broccoli-capture/FFMPEG-NOTICE.txt")
            .is_file()
    );
    assert_eq!(
        std::fs::read_to_string(root.join("usr/local/lib/broccoli-capture/FFMPEG-LICENSE.txt"))
            .unwrap(),
        FFMPEG_LICENSE
    );
    let res = app
        .get_with_token(&studio(contest, "capture"), &admin)
        .await;
    assert_eq!(
        res.body["agents"].as_array().map(Vec::len),
        Some(1),
        "{}",
        res.text
    );
    // Run again, with the code or with none, it puts the program back and
    // the machine keeps the enrolment it has.
    let state = |root: &Path| {
        std::fs::read(
            root.join("var/lib/broccoli-capture")
                .join(broccoli_feeds::capture::STATE_FILE),
        )
        .unwrap()
    };
    let enrolment = state(&root);
    for code in [code.as_str(), ""] {
        std::fs::write(&installed, "old").unwrap();
        let out = run_script(&script, &server, &root, code, None);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            std::fs::read(&installed).unwrap(),
            std::fs::read(&binary).unwrap()
        );
        assert_eq!(state(&root), enrolment);
    }
    // The code is never written: only the machine's own secret is kept.
    for file in files(&root) {
        let bytes = std::fs::read(&file).unwrap();
        assert!(
            !bytes.windows(code.len()).any(|w| w == code.as_bytes()),
            "{} holds the enrolment code",
            file.display()
        );
    }

    // Uninstalling removes the service, the enrolment and the agent.
    let out = Command::new(&installed)
        .args(["capture", "uninstall", "--root"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(files(&root), Vec::<PathBuf>::new());
}
