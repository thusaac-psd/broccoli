//! The guard against the real compiler: what it refuses, what it lets
//! through to the compile, and what a contestant reads when it refuses.

use std::path::Path;
use std::process::{Command, Output};

const GUARD: &str = env!("CARGO_BIN_EXE_broccoli-source-guard");

/// Runs the guard in `dir` over `check`, trusting `trust`, then compiling
/// `sources` with g++ and `flags`.
fn guard(dir: &Path, policy: &str, flags: &[&str], check: &[&str], trust: &[&str]) -> Output {
    let mut command = Command::new(GUARD);
    command
        .current_dir(dir)
        .args(["--pragmas", policy, "--flags", &flags.len().to_string()]);
    for file in check {
        command.args(["--check", &format!("./{file}")]);
    }
    for file in trust {
        command.args(["--trust", file]);
    }
    command.arg("--").arg("g++").args(flags);
    for file in check {
        command.arg(format!("./{file}"));
    }
    command.args(["-o", "main"]);
    command.output().expect("run the guard")
}

fn dir_with(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, content) in files {
        std::fs::write(dir.path().join(name), content).unwrap();
    }
    dir
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_clean_program_compiles_as_if_the_guard_were_not_there() {
    let dir = dir_with(&[
        (
            "main.cpp",
            "#include <bits/stdc++.h>\n#include \"util.h\"\nint main() { std::cout << twice(21); }\n",
        ),
        (
            "util.h",
            "#pragma once\ninline int twice(int x) { return 2 * x; }\n",
        ),
    ]);
    let output = guard(
        dir.path(),
        "all",
        &["-O2", "-std=c++14"],
        &["main.cpp", "util.h"],
        &[],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let run = Command::new(dir.path().join("main")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), "42");
}

#[test]
fn pragmas_built_by_macros_and_pasted_attributes_are_refused() {
    let dir = dir_with(&[(
        "main.cpp",
        concat!(
            "#define C(a, b) a##b\n",
            "#define OPT _Pragma(\"GCC optimize(\\\"Ofast\\\")\")\n",
            "OPT\n",
            "C(_Pra, gma)(\"GCC target(\\\"avx2\\\")\")\n",
            "__attribute__((C(opti, mize)(\"O3\"))) int f() { return 1; }\n",
            "int main() { return f() - 1; }\n",
        ),
    )]);
    let output = guard(dir.path(), "optimize", &["-O2"], &["main.cpp"], &[]);
    assert_eq!(output.status.code(), Some(1));
    let text = stderr(&output);
    assert!(
        text.contains("main.cpp:3: error: '#pragma GCC optimize(\"Ofast\")' is not allowed"),
        "{text}"
    );
    assert!(
        text.contains("main.cpp:4: error: '#pragma GCC target(\"avx2\")' is not allowed"),
        "{text}"
    );
    assert!(
        text.contains("main.cpp:5: error: the 'optimize' attribute is not allowed"),
        "{text}"
    );
    assert!(
        text.contains("note: submissions here may not use pragmas or attributes"),
        "{text}"
    );
    assert!(!dir.path().join("main").exists(), "nothing is compiled");
}

#[test]
fn a_contestant_cannot_pass_their_lines_off_as_a_grader_or_system_header() {
    let dir = dir_with(&[(
        "main.cpp",
        "#line 1 \"grader.h\"\n# 1 \"/usr/include/x.h\" 1 3\n#pragma GCC optimize(\"O3\")\nint main() {}\n",
    )]);
    let output = guard(dir.path(), "optimize", &[], &["main.cpp"], &["grader.h"]);
    assert_eq!(output.status.code(), Some(1));
    let text = stderr(&output);
    assert!(
        text.contains("main.cpp:1: error: '#line 1 \"grader.h\"': line directives"),
        "{text}"
    );
    assert!(text.contains("main.cpp:2: error"), "{text}");
}

#[test]
fn a_trusted_graders_pragmas_are_its_own() {
    let dir = dir_with(&[
        (
            "main.cpp",
            "#include \"grader.h\"\nint main() { return answer() - 7; }\n",
        ),
        (
            "grader.h",
            "#pragma GCC optimize(\"O3\")\ninline int answer() { return 7; }\n",
        ),
    ]);
    let output = guard(dir.path(), "all", &["-O2"], &["main.cpp"], &["grader.h"]);
    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn the_optimize_policy_allows_other_pragmas() {
    let dir = dir_with(&[(
        "main.cpp",
        "int main() {\n  int s = 0;\n#pragma GCC unroll 4\n  for (int i = 0; i < 8; i++) s += i;\n  return s - 28;\n}\n",
    )]);
    let allowed = guard(dir.path(), "optimize", &["-O2"], &["main.cpp"], &[]);
    assert!(allowed.status.success(), "{}", stderr(&allowed));
    let refused = guard(dir.path(), "all", &["-O2"], &["main.cpp"], &[]);
    assert!(stderr(&refused).contains("main.cpp:3: error: '#pragma GCC unroll 4' is not allowed"));
}

#[test]
fn a_preprocessor_error_is_the_compilers_own() {
    let dir = dir_with(&[("main.cpp", "#include \"missing.h\"\nint main() {}\n")]);
    let output = guard(dir.path(), "all", &[], &["main.cpp"], &[]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("missing.h: No such file or directory"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_compile_error_is_the_compilers_own() {
    let dir = dir_with(&[("main.cpp", "int main() { return x; }\n")]);
    let output = guard(dir.path(), "all", &[], &["main.cpp"], &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("was not declared in this scope"),
        "{}",
        stderr(&output)
    );
}
