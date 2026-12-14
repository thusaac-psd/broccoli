use std::process::Command;

fn main() {
    // A release image builds without .git, so the release passes its tag and
    // commit in (Dockerfile.server); a checkout asks git and Cargo.
    println!("cargo:rerun-if-env-changed=BROCCOLI_BUILD_VERSION");
    println!("cargo:rerun-if-env-changed=BROCCOLI_BUILD_REVISION");
    let version = std::env::var("BROCCOLI_BUILD_VERSION")
        .ok()
        .filter(|v| !v.is_empty() && v != "dev")
        .unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap_or_default());
    println!("cargo:rustc-env=BROCCOLI_VERSION={version}");

    let revision = std::env::var("BROCCOLI_BUILD_REVISION")
        .ok()
        .filter(|r| !r.is_empty() && r != "unknown")
        .map(|r| r.chars().take(7).collect::<String>());
    let sha = revision
        .or_else(|| {
            Command::new("git")
                .args(["rev-parse", "--short=7", "HEAD"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|s| s.trim().to_string())
        })
        .unwrap_or_else(|| "unknown".to_string());

    println!("cargo:rustc-env=BROCCOLI_GIT_SHA={sha}");

    // Resolve the real .git directory so rerun-if-changed works regardless of
    // workspace layout, worktrees, or submodules. Cargo interprets relative
    // paths against the package manifest dir, so we need absolute (or
    // git-resolved) paths here.
    if let Some(git_dir) = Command::new("git")
        .args(["rev-parse", "--git-dir"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
    {
        println!("cargo:rerun-if-changed={git_dir}/HEAD");
        println!("cargo:rerun-if-changed={git_dir}/packed-refs");
        println!("cargo:rerun-if-changed={git_dir}/refs");
    }
}
