//! A build script reads its crate's directory at run time
//! (`std::env::var("CARGO_MANIFEST_DIR")`), never with `env!`. `env!` bakes
//! the directory in when the build script compiles, and cargo reuses that
//! compiled script for another checkout sharing the target directory, which
//! then reads the first checkout's tree. `repo_guards::repo_root` reads it
//! at run time too, for the same reason.

use repo_guards::{
    Finding, assert_no_findings, line_at, relative, source_files, without_line_comments,
};

const FIX: &str = "read it at run time: `std::env::var(\"CARGO_MANIFEST_DIR\")`";

/// The lines of a build script that bake in a cargo directory variable.
fn baked_dirs(code: &str) -> Vec<usize> {
    let code = without_line_comments(code);
    code.match_indices("env!(")
        .filter(|(at, _)| {
            let args = code[at + 5..].trim_start();
            args.starts_with("\"CARGO_MANIFEST_DIR\"")
                || args.starts_with("\"CARGO_TARGET_DIR\"")
                || args.starts_with("\"OUT_DIR\"")
        })
        .map(|(at, _)| line_at(&code, at))
        .collect()
}

#[test]
fn build_scripts_read_their_directory_at_run_time() {
    let mut findings = Vec::new();
    for path in source_files(&["packages", "plugins", "examples"], &["build.rs"]) {
        let code = std::fs::read_to_string(&path).unwrap();
        for line in baked_dirs(&code) {
            findings.push(Finding {
                path: relative(&path),
                line,
                what: "a build script bakes in its directory with `env!`".into(),
            });
        }
    }
    assert_no_findings(&findings, FIX);
}

#[test]
fn the_guard_fires_on_env_and_passes_var() {
    assert_eq!(
        baked_dirs("let d = Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"x\");"),
        vec![1]
    );
    assert_eq!(
        baked_dirs("let d = PathBuf::from(env!( \"OUT_DIR\" ));").len(),
        1
    );
    assert!(baked_dirs("let d = std::env::var(\"CARGO_MANIFEST_DIR\").unwrap();").is_empty());
    assert!(baked_dirs("// env!(\"CARGO_MANIFEST_DIR\") would bake it in").is_empty());
}
