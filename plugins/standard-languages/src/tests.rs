use broccoli_server_sdk::types::{FileRef, OutputSpec, ResolveLanguageInput};

use broccoli_server_sdk::types::ResolveLanguageOutput;

use crate::EntryPointConfig;
use crate::resolve::{self, Pragmas, SOURCE_GUARD_PATH, Tools};

fn resolve_with(
    language: &str,
    req: &ResolveLanguageInput,
    entry_point: Option<&EntryPointConfig>,
    tools: Tools<'_>,
) -> ResolveLanguageOutput {
    resolve::language(language)
        .unwrap_or_else(|| panic!("{language} is registered"))
        .resolve(req, entry_point, &tools)
        .expect("resolves")
}

fn resolve_cpp(
    req: &ResolveLanguageInput,
    entry_point: Option<&EntryPointConfig>,
    compiler: &str,
    flags: &[String],
    extra_flags: &[String],
) -> ResolveLanguageOutput {
    let tools = Tools {
        tool: compiler,
        flags,
        extra_flags,
        pragmas: Pragmas::Off,
        ..Tools::default()
    };
    resolve_with("cpp", req, entry_point, tools)
}

fn resolve_c(
    req: &ResolveLanguageInput,
    entry_point: Option<&EntryPointConfig>,
    compiler: &str,
    flags: &[String],
    extra_flags: &[String],
) -> ResolveLanguageOutput {
    let tools = Tools {
        tool: compiler,
        flags,
        extra_flags,
        pragmas: Pragmas::Off,
        ..Tools::default()
    };
    resolve_with("c", req, entry_point, tools)
}

fn resolve_python3(
    req: &ResolveLanguageInput,
    entry_point: Option<&EntryPointConfig>,
    interpreter: &str,
) -> ResolveLanguageOutput {
    let tools = Tools {
        tool: interpreter,
        ..Tools::default()
    };
    resolve_with("python3", req, entry_point, tools)
}

fn resolve_java(
    req: &ResolveLanguageInput,
    entry_point: Option<&EntryPointConfig>,
    compiler: &str,
    runner: &str,
    flags: &[String],
    extra_flags: &[String],
) -> ResolveLanguageOutput {
    let tools = Tools {
        tool: compiler,
        runner,
        flags,
        extra_flags,
        ..Tools::default()
    };
    resolve_with("java", req, entry_point, tools)
}

/// The plugin.toml default of `compilation.<language>.<key>`.
fn config_default(language: &str, key: &str) -> Option<toml::Value> {
    let doc: toml::Value =
        toml::from_str(include_str!("../plugin.toml")).expect("plugin.toml parses");
    doc["config"]["compilation"]["properties"]
        .get(language)?
        .get("properties")?
        .get(key)?
        .get("default")
        .cloned()
}

fn default_tool(language: &str, key: &str) -> String {
    config_default(language, key)
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| panic!("plugin.toml has a compilation.{language}.{key} default"))
}

fn default_flags(language: &str) -> Vec<String> {
    config_default(language, "flags")
        .map(|v| {
            v.as_array()
                .expect("flags default is an array")
                .iter()
                .map(|f| f.as_str().expect("flag is a string").to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// Every registered language has its tools in the compilation config schema,
/// so an admin can see and change them, and a resolution never runs an empty
/// command.
#[test]
fn every_language_has_configurable_tools() {
    for language in resolve::LANGUAGES {
        let tool_key = match language.kind {
            resolve::Kind::Interpreter { .. } => "interpreter",
            _ => "compiler",
        };
        default_tool(language.id, tool_key);
        if matches!(language.kind, resolve::Kind::Javac | resolve::Kind::Kotlinc) {
            default_tool(language.id, "runner");
        }
    }
}

/// Resolves a language with its plugin.toml defaults.
fn resolve_default(language: &str, files: Vec<&str>) -> ResolveLanguageOutput {
    let meta = resolve::language(language).expect("registered");
    let tool_key = match meta.kind {
        resolve::Kind::Interpreter { .. } => "interpreter",
        _ => "compiler",
    };
    let tool = default_tool(language, tool_key);
    let runner = config_default(language, "runner")
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();
    let flags = default_flags(language);
    let tools = Tools {
        tool: &tool,
        runner: &runner,
        flags: &flags,
        extra_flags: &[],
        ..Tools::default()
    };
    meta.resolve(&req(language, files), None, &tools)
        .expect("resolves")
}

fn req(lang: &str, files: Vec<&str>) -> ResolveLanguageInput {
    ResolveLanguageInput {
        language_id: lang.into(),
        submitted_files: files.iter().map(|s| s.to_string()).collect(),
        additional_files: vec![],
        problem_id: None,
        contest_id: None,
        overrides: None,
        trusted: false,
        memory_limit_kb: 262_144,
    }
}

// Pragmas

/// C++ resolved with the default flags and `pragmas`.
fn resolve_cpp_refusing(req: &ResolveLanguageInput, pragmas: Pragmas) -> ResolveLanguageOutput {
    let flags = default_cpp_flags();
    let extra = vec!["-DONLINE_JUDGE".to_string()];
    let tools = Tools {
        tool: "/usr/bin/g++",
        flags: &flags,
        extra_flags: &extra,
        pragmas,
        ..Tools::default()
    };
    resolve_with("cpp", req, None, tools)
}

#[test]
fn a_contestants_compile_runs_under_the_source_guard_by_default() {
    let mut input = req("cpp", vec!["solution.cpp", "helper.h"]);
    input.additional_files = vec![FileRef {
        filename: "grader.h".into(),
        content_type: None,
        blob_hash: "h".into(),
        read_token: None,
    }];
    let compile = resolve_cpp_refusing(&input, Pragmas::default())
        .compile
        .unwrap();
    let guard_end = compile.command.iter().position(|a| a == "--").unwrap();
    assert_eq!(
        compile.command[..guard_end],
        [
            SOURCE_GUARD_PATH,
            "--pragmas",
            "all",
            "--flags",
            "2",
            "--check",
            "./solution.cpp",
            "--check",
            "./helper.h",
            "--trust",
            "grader.h",
        ]
    );
    // The configured flags follow the compiler, as `--flags` counts them.
    assert_eq!(
        compile.command[guard_end + 1..guard_end + 4],
        ["/usr/bin/g++", "-O2", "-DONLINE_JUDGE"]
    );
    assert_eq!(compile.mounts.len(), 1);
    assert_eq!(compile.mounts[0].inside_path, SOURCE_GUARD_PATH);
    assert!(matches!(
        &compile.mounts[0].source,
        broccoli_server_sdk::types::MountSource::PlatformTool { name }
            if name == broccoli_server_sdk::types::SOURCE_GUARD_TOOL
    ));
    // The guard's failures to start are the compiler's: it runs it by name.
    assert!(compile.start_failure.signs[0].starts_with("g++: "));
    let probe = compile.start_failure.probe.unwrap();
    assert_eq!(probe.command[0], SOURCE_GUARD_PATH);
}

#[test]
fn the_optimize_setting_refuses_only_optimization_pragmas() {
    let compile = resolve_cpp_refusing(&req("cpp", vec!["solution.cpp"]), Pragmas::Optimize)
        .compile
        .unwrap();
    assert_eq!(
        compile.command[..3],
        [SOURCE_GUARD_PATH, "--pragmas", "optimize"]
    );
}

#[test]
fn trusted_sources_and_the_off_setting_compile_without_the_guard() {
    let mut trusted = req("cpp", vec!["checker.cpp"]);
    trusted.trusted = true;
    for (input, pragmas) in [
        (trusted, Pragmas::All),
        (req("cpp", vec!["solution.cpp"]), Pragmas::Off),
    ] {
        let compile = resolve_cpp_refusing(&input, pragmas).compile.unwrap();
        assert_eq!(compile.command[0], "/usr/bin/g++");
        assert!(compile.mounts.is_empty());
    }
}

#[test]
fn only_c_and_cpp_compile_under_the_guard() {
    for language in resolve::LANGUAGES {
        let file = format!("main.{}", language.extensions[0]);
        let result = resolve_default(language.id, vec![&file]);
        let guarded = result
            .compile
            .is_some_and(|c| c.command[0] == SOURCE_GUARD_PATH && c.mounts.len() == 1);
        assert_eq!(
            guarded,
            matches!(language.id, "c" | "cpp"),
            "{}",
            language.id
        );
    }
}

fn default_cpp_flags() -> Vec<String> {
    default_flags("cpp")
}

#[test]
fn cpp_default_flags_are_o2_only_no_std_for_noi_parity() {
    // NOI Linux 2.0 compiles C++ with no `-std`, so gcc 9.3's default gnu++14 is
    // the parity behavior. The global default must be exactly ["-O2"] and carry
    // no `-std=` (never reintroduce `-std=c++NN` as the global default).
    let flags = default_cpp_flags();
    assert_eq!(
        flags,
        vec!["-O2".to_string()],
        "cpp default must be -O2 only"
    );
    assert!(
        !flags.iter().any(|f| f.starts_with("-std=")),
        "C++ default must carry no -std (gnu++14 parity): {flags:?}"
    );
}

fn default_c_flags() -> Vec<String> {
    default_flags("c")
}

// C++
#[test]
fn cpp_single_file() {
    let result = resolve_cpp(
        &req("cpp", vec!["solution.cpp"]),
        None,
        "/usr/bin/g++",
        &default_cpp_flags(),
        &[],
    );
    let compile = result.compile.unwrap();
    assert_eq!(compile.command[0], "/usr/bin/g++");
    assert!(compile.command.contains(&"./solution.cpp".to_string()));
    assert!(compile.command.contains(&"-o".to_string()));
    assert_eq!(result.run.command, vec!["./solution"]);
    assert!(result.run.extra_files.is_empty());
}

#[test]
fn cpp_with_grader_stubs() {
    let result = resolve_cpp(
        &req("cpp", vec!["solution.cpp", "grader.cpp", "grader.h"]),
        None,
        "/usr/bin/g++",
        &default_cpp_flags(),
        &[],
    );
    let compile = result.compile.unwrap();
    assert!(compile.command.contains(&"./solution.cpp".to_string()));
    assert!(compile.command.contains(&"./grader.cpp".to_string()));
    assert!(!compile.command.contains(&"./grader.h".to_string()));
    assert_eq!(
        compile.cache_inputs,
        vec!["solution.cpp", "grader.cpp", "grader.h"]
    );
}

#[test]
fn cpp_primary_matched_by_default_source_filename() {
    let result = resolve_cpp(
        &req("cpp", vec!["grader.cpp", "solution.cpp"]),
        None,
        "/usr/bin/g++",
        &default_cpp_flags(),
        &[],
    );
    assert_eq!(result.run.command, vec!["./solution"]);
}

#[test]
fn cpp_primary_prefers_source_extension_over_first_file() {
    let result = resolve_cpp(
        &req("cpp", vec!["notes.txt", "main.cc"]),
        None,
        "/usr/bin/g++",
        &default_cpp_flags(),
        &[],
    );
    let compile = result.compile.unwrap();
    assert_eq!(compile.command[2], "./main.cc");
    assert_eq!(result.run.command, vec!["./main"]);
}

#[test]
fn python_primary_prefers_source_extension_over_first_file() {
    let result = resolve_python3(
        &req("python3", vec!["notes.txt", "main.py"]),
        None,
        "python3",
    );
    assert_eq!(result.run.command, vec!["python3", "main.py"]);
}

#[test]
fn cpp_compiler_override() {
    let result = resolve_cpp(
        &req("cpp", vec!["solution.cpp"]),
        None,
        "/usr/local/bin/g++-13",
        &default_cpp_flags(),
        &[],
    );
    assert_eq!(result.compile.unwrap().command[0], "/usr/local/bin/g++-13");
}

#[test]
fn cpp_flag_override_replaces_defaults() {
    let custom_flags = vec!["-O3".into(), "-std=c++20".into()];
    let result = resolve_cpp(
        &req("cpp", vec!["solution.cpp"]),
        None,
        "/usr/bin/g++",
        &custom_flags,
        &[],
    );
    let cmd = result.compile.unwrap().command;
    assert!(cmd.contains(&"-O3".to_string()));
    assert!(cmd.contains(&"-std=c++20".to_string()));
    assert!(!cmd.contains(&"-O2".to_string()));
    // Structural args preserved
    assert!(cmd.contains(&"-o".to_string()));
    assert!(cmd.contains(&"solution".to_string()));
}

#[test]
fn cpp_extra_compile_flags() {
    let result = resolve_cpp(
        &req("cpp", vec!["solution.cpp"]),
        None,
        "/usr/bin/g++",
        &default_cpp_flags(),
        &["-DONLINE_JUDGE".into()],
    );
    let cmd = result.compile.unwrap().command;
    assert!(cmd.contains(&"-DONLINE_JUDGE".to_string()));
    assert!(cmd.contains(&"-O2".to_string()));
}

// C
#[test]
fn c_compiles_with_gcc() {
    let result = resolve_c(
        &req("c", vec!["solution.c"]),
        None,
        "/usr/bin/gcc",
        &default_c_flags(),
        &[],
    );
    let compile = result.compile.unwrap();
    assert_eq!(compile.command[0], "/usr/bin/gcc");
    assert!(compile.command.contains(&"-std=c17".to_string()));
    // -lm should come after source files and -o binary
    let lm_pos = compile.command.iter().position(|a| a == "-lm").unwrap();
    let source_pos = compile
        .command
        .iter()
        .position(|a| a == "./solution.c")
        .unwrap();
    assert!(lm_pos > source_pos, "-lm should be after source files");
}

// Python 3
#[test]
fn python_interpreted() {
    let result = resolve_python3(
        &req("python3", vec!["solution.py"]),
        None,
        "/usr/bin/python3",
    );
    assert!(result.compile.is_none());
    assert_eq!(result.run.command, vec!["/usr/bin/python3", "solution.py"]);
    assert_eq!(result.run.extra_files, vec!["solution.py"]);
}

#[test]
fn python_with_grader() {
    let result = resolve_python3(
        &req("python3", vec!["solution.py", "grader.py"]),
        None,
        "/usr/bin/python3",
    );
    assert_eq!(result.run.command, vec!["/usr/bin/python3", "solution.py"]);
    assert_eq!(result.run.extra_files, vec!["solution.py", "grader.py"]);
}

// Java
#[test]
fn java_uses_glob_output() {
    let result = resolve_java(
        &req("java", vec!["Solver.java"]),
        None,
        "javac",
        "java",
        &[],
        &[],
    );
    let compile = result.compile.unwrap();
    assert_eq!(
        compile.command,
        vec!["javac", "-J-XX:ActiveProcessorCount=1", "./Solver.java"]
    );
    assert_eq!(compile.outputs, vec![OutputSpec::Glob("*.class".into())]);
    assert_eq!(
        result.run.command,
        vec![
            "java",
            "-XX:ActiveProcessorCount=1",
            "-Xss64m",
            "-Xms65536k",
            "-Xmx524288k",
            "-Xlog:disable",
            "-Xlog:all=warning:stderr",
            "-XX:+DisplayVMOutputToStderr",
            "-cp",
            ".",
            "Solver"
        ]
    );
    assert_eq!(compile.min_process_limit, Some(64));
}

/// The JVM's heap follows the memory limit the program runs under, and the
/// compile, whose cache every limit shares, does not.
#[test]
fn a_jvm_heap_follows_the_memory_limit_and_the_compile_does_not() {
    for (language, file) in [("java", "Main.java"), ("kotlin", "solution.kt")] {
        let resolved = |memory_limit_kb: u32| {
            let input = ResolveLanguageInput {
                memory_limit_kb,
                ..req(language, vec![file])
            };
            let tools = Tools {
                tool: "compiler",
                runner: "java",
                ..Tools::default()
            };
            resolve_with(language, &input, None, tools)
        };
        let small = resolved(65_536);
        let large = resolved(4_194_304);
        let tiny = resolved(1_024);
        for (output, start, max) in [
            (&small, "-Xms16384k", "-Xmx131072k"),
            (&large, "-Xms1048576k", "-Xmx8388608k"),
            (&tiny, "-Xms4096k", "-Xmx8192k"),
        ] {
            for flag in [start, max] {
                assert!(
                    output.run.command.iter().any(|arg| arg == flag),
                    "{language}: {:?}",
                    output.run.command
                );
            }
        }
        let (small, large) = (small.compile.unwrap(), large.compile.unwrap());
        assert_eq!(small.command, large.command);
        assert_eq!(small.cache_inputs, large.cache_inputs);
        assert_eq!(small.start_failure, large.start_failure);
    }
}

#[test]
fn java_prefixes_sources_to_block_argfile_injection() {
    // A filename beginning with `@` is a javac argfile directive (`@file` reads
    // compiler options from `file`). Every source token must be `./`-prefixed so
    // javac reads it as a path, not an argfile -- otherwise a contestant injects
    // javac flags into the trusted grader compile. `validate_flat_filename`
    // rejects a leading `-` but not a leading `@`, so this is the real guard.
    let mut input = req("java", vec!["Main.java", "@opts.java"]);
    input.additional_files = vec![FileRef {
        filename: "@opts".into(),
        content_type: None,
        blob_hash: "opts-hash".into(),
        read_token: None,
    }];
    let compile = resolve_java(&input, None, "javac", "java", &[], &[])
        .compile
        .unwrap();
    assert!(
        compile.command.contains(&"./@opts.java".to_string()),
        "argfile-shaped name must be path-prefixed: {:?}",
        compile.command
    );
    assert!(
        !compile.command.iter().any(|a| a.starts_with('@')),
        "no argv token may start with `@`: {:?}",
        compile.command
    );
}

/// Only sources of the submission's language go on its compile command. The
/// rest is mounted beside them and part of the compile's cache key.
#[test]
fn a_compile_command_names_only_the_languages_sources() {
    let problem_files = [
        "grader.h",
        "grader.c",
        "grader.cpp",
        "Grader.java",
        "grader.kt",
        "grader.go",
        "grader.py",
        "data.txt",
    ];
    for (language, main, grader) in [
        ("c", "main.c", "./grader.c"),
        ("cpp", "main.CPP", "./grader.cpp"),
        ("java", "Main.java", "./Grader.java"),
        ("kotlin", "main.kt", "./grader.kt"),
        ("go", "main.go", "./grader.go"),
    ] {
        let mut files = vec![main];
        files.extend(problem_files);
        let compile = resolve_default(language, files.clone()).compile.unwrap();
        // Behind the source guard's own arguments, where there are any.
        let command = compile.command.iter().position(|arg| arg == "--");
        let named: Vec<_> = compile.command[command.unwrap_or(0)..]
            .iter()
            .filter(|arg| arg.starts_with("./"))
            .collect();
        assert_eq!(
            named,
            [&format!("./{main}"), &grader.to_string()],
            "{language}"
        );
        assert_eq!(compile.cache_inputs, files, "{language}");
    }
}

/// A checker or a manager is one program, whose C and C++ files link
/// together.
#[test]
fn a_trusted_bundle_links_its_c_and_cpp_files() {
    let bundle = ResolveLanguageInput {
        trusted: true,
        ..req("cpp", vec!["checker.cpp", "helper.c", "testlib.h"])
    };
    let compile = resolve_cpp(&bundle, None, "g++", &[], &[]).compile.unwrap();
    assert_eq!(
        compile.command,
        ["g++", "./checker.cpp", "./helper.c", "-o", "checker"]
    );
}

#[test]
fn entry_point_override_changes_primary() {
    let result = resolve_python3(
        &req("python3", vec!["solution.py", "grader.py"]),
        Some(&EntryPointConfig {
            entry_point: Some("grader.py".into()),
            extra_compile_flags: None,
        }),
        "/usr/bin/python3",
    );
    assert_eq!(result.run.command, vec!["/usr/bin/python3", "grader.py"]);
    assert!(result.run.extra_files.contains(&"solution.py".to_string()));
    assert!(result.run.extra_files.contains(&"grader.py".to_string()));
}

fn entry_point(file: &str) -> EntryPointConfig {
    EntryPointConfig {
        entry_point: Some(file.into()),
        extra_compile_flags: None,
    }
}

/// The settings form stores a cleared entry point as an empty string.
#[test]
fn an_empty_entry_point_is_none() {
    let input = req("cpp", vec!["grader.h", "main.cpp"]);
    for cleared in ["", "  "] {
        let result = resolve_cpp(&input, Some(&entry_point(cleared)), "g++", &[], &[]);
        assert_eq!(result.run.command, ["./main"]);
        assert_eq!(result.compile.unwrap().command[1], "./main.cpp");
    }
}

/// An entry point nobody provides fails every submission alike, which the
/// problem's setter has to fix: it is never the contestant's compile error.
#[test]
fn a_missing_entry_point_is_the_problems_failure() {
    let tools = Tools {
        tool: "g++",
        ..Tools::default()
    };
    let cpp = resolve::language("cpp").unwrap();
    let missing = entry_point("grader.cpp");
    let failure = cpp
        .resolve(&req("cpp", vec!["main.cpp"]), Some(&missing), &tools)
        .unwrap_err();
    assert!(failure.contains("'grader.cpp'"), "{failure}");

    let mut with_file = req("cpp", vec!["main.cpp"]);
    with_file.additional_files = vec![FileRef {
        filename: "grader.cpp".into(),
        content_type: None,
        blob_hash: "h".into(),
        read_token: None,
    }];
    let output = cpp.resolve(&with_file, Some(&missing), &tools).unwrap();
    assert_eq!(output.run.command, ["./grader"]);
}

/// The problem's own programs (a manager) have no part in the contestants'
/// entry point.
#[test]
fn an_entry_point_is_not_the_managers() {
    let manager = ResolveLanguageInput {
        trusted: true,
        ..req("cpp", vec!["manager.cpp"])
    };
    let result = resolve_cpp(&manager, Some(&entry_point("grader.cpp")), "g++", &[], &[]);
    assert_eq!(result.run.command, ["./manager"]);
}

#[test]
fn cpp_with_additional_file_refs() {
    let mut input = req("cpp", vec!["solution.cpp"]);
    input.additional_files = vec![
        FileRef {
            filename: "grader.cpp".into(),
            content_type: Some("text/x-c++src".into()),
            blob_hash: "grader-cpp-hash".into(),
            read_token: None,
        },
        FileRef {
            filename: "grader.h".into(),
            content_type: Some("text/x-c".into()),
            blob_hash: "grader-h-hash".into(),
            read_token: None,
        },
    ];
    let result = resolve_cpp(&input, None, "/usr/bin/g++", &default_cpp_flags(), &[]);
    let compile = result.compile.unwrap();
    assert!(compile.command.contains(&"./grader.cpp".to_string()));
    assert!(!compile.command.contains(&"./grader.h".to_string()));
    assert_eq!(
        compile.cache_inputs,
        vec!["solution.cpp", "grader.cpp", "grader.h"]
    );
}

// Kotlin
#[test]
fn kotlin_builds_a_self_contained_jar_and_runs_it_on_the_jvm() {
    let result = resolve_default("kotlin", vec!["solution.kt", "util.kt"]);
    let compile = result.compile.unwrap();
    assert_eq!(
        compile.command,
        vec![
            "/usr/local/bin/kotlinc",
            "-J-XX:ActiveProcessorCount=1",
            "./solution.kt",
            "./util.kt",
            "-include-runtime",
            "-d",
            "solution.jar",
        ]
    );
    assert_eq!(
        compile.outputs,
        vec![OutputSpec::File("solution.jar".into())]
    );
    assert_eq!(
        result.run.command,
        vec![
            "/usr/bin/java",
            "-XX:ActiveProcessorCount=1",
            "-Xss64m",
            "-Xms65536k",
            "-Xmx524288k",
            "-Xlog:disable",
            "-Xlog:all=warning:stderr",
            "-XX:+DisplayVMOutputToStderr",
            "-jar",
            "solution.jar"
        ]
    );
    assert_eq!(result.run.min_process_limit, Some(64));
    assert_eq!(compile.min_process_limit, Some(64));
}

// Rust
/// rustc defaults to the 2015 edition whatever its version, where common
/// contest code (`try_into` from the 2021 prelude, `dyn`, `crate::` paths)
/// fails to compile, so the default names the edition.
#[test]
fn rust_compiles_the_crate_root_only() {
    let result = resolve_default("rust", vec!["solution.rs", "graph.rs"]);
    let compile = result.compile.unwrap();
    assert_eq!(
        compile.command,
        vec![
            "/usr/bin/rustc",
            "-O",
            "--edition=2021",
            "./solution.rs",
            "-o",
            "solution"
        ]
    );
    assert_eq!(compile.cache_inputs, vec!["solution.rs", "graph.rs"]);
    assert_eq!(result.run.command, vec!["./solution"]);
}

// Go
#[test]
fn go_builds_with_a_sandbox_cache_no_cgo_and_one_scheduler_thread() {
    let result = resolve_default("go", vec!["solution.go", "grader.go"]);
    let compile = result.compile.unwrap();
    assert_eq!(
        compile.command,
        vec![
            "/usr/bin/env",
            "GOCACHE=/tmp/go-build",
            "CGO_ENABLED=0",
            "GOMAXPROCS=1",
            "/usr/bin/go",
            "build",
            "-o",
            "solution",
            "./solution.go",
            "./grader.go",
        ]
    );
    assert_eq!(
        result.run.command,
        vec!["/usr/bin/env", "GOMAXPROCS=1", "./solution"]
    );
    assert_eq!(result.run.min_process_limit, Some(16));
    assert_eq!(compile.min_process_limit, Some(128));
}

// Pascal
#[test]
fn pascal_compiles_with_fpc() {
    let result = resolve_default("pascal", vec!["solution.pas"]);
    let compile = result.compile.unwrap();
    assert_eq!(
        compile.command,
        vec!["/usr/bin/fpc", "-O2", "-osolution", "./solution.pas"]
    );
    assert_eq!(compile.outputs, vec![OutputSpec::File("solution".into())]);
    assert_eq!(result.run.command, vec!["./solution"]);
}

// JavaScript
#[test]
fn javascript_runs_on_node_with_its_thread_floor() {
    let result = resolve_default("javascript", vec!["solution.js"]);
    assert!(result.compile.is_none());
    let [node, flag, prelude, program] = result.run.command.as_slice() else {
        panic!("{:?}", result.run.command);
    };
    assert_eq!((node.as_str(), flag.as_str()), ("/usr/bin/node", "-e"));
    assert_eq!(program, "solution.js");
    // The prelude makes stdout's writes block, then runs the program as the
    // main module.
    assert!(prelude.contains("setBlocking(true)"), "{prelude}");
    assert!(prelude.contains("runMain()"), "{prelude}");
    assert_eq!(result.run.min_process_limit, Some(16));
}

#[test]
fn every_language_resolves_its_default_file_by_extension() {
    for language in resolve::LANGUAGES {
        let file = format!("main.{}", language.extensions[0]);
        let result = resolve_default(language.id, vec!["notes.txt", &file]);
        let mentions_source = |argv: &[String]| argv.iter().any(|a| a.ends_with(&file));
        let compiled = result
            .compile
            .as_ref()
            .is_some_and(|c| mentions_source(&c.command));
        assert!(
            compiled || mentions_source(&result.run.command),
            "{} did not pick {file}",
            language.id
        );
    }
}

mod compilation_config {
    use broccoli_server_sdk::Host;
    use serde_json::json;

    use crate::resolve::Pragmas;
    use crate::{CONFIG_COMPILATION, CompilerOverrides, load_lang_config};

    #[test]
    fn the_deployments_compiler_applies_to_every_problem_that_sets_none() {
        let host = Host::mock();
        host.config.seed(
            "plugin",
            "",
            CONFIG_COMPILATION,
            json!({"cpp": {"compiler": "/opt/gcc-14/bin/g++", "flags": ["-O2"]}}),
        );
        let config = load_lang_config(&host, "cpp", Some(7), Some(3)).unwrap();
        let overrides = CompilerOverrides::default();
        let tools = config.tools(&overrides, &[]);
        assert_eq!(tools.tool, "/opt/gcc-14/bin/g++");
    }

    #[test]
    fn a_switched_off_override_compiles_with_the_defaults() {
        let host = Host::mock();
        host.config.seed_with_enabled(
            "problem",
            "7",
            CONFIG_COMPILATION,
            json!({"cpp": {"compiler": "/opt/old/g++", "flags": []}}),
            Some(false),
        );
        let config = load_lang_config(&host, "cpp", Some(7), None).unwrap();
        let overrides = CompilerOverrides::default();
        let tools = config.tools(&overrides, &[]);
        assert_eq!(tools.tool, "/usr/bin/g++");
        assert_eq!(tools.flags, ["-O2"]);
    }

    #[test]
    fn every_pragma_is_refused_unless_a_scope_allows_more() {
        let host = Host::mock();
        let config = load_lang_config(&host, "cpp", Some(7), Some(3)).unwrap();
        let overrides = CompilerOverrides::default();
        assert_eq!(config.tools(&overrides, &[]).pragmas, Pragmas::All);

        host.config.seed(
            "contest",
            "3",
            CONFIG_COMPILATION,
            json!({"cpp": {"pragmas": "optimize"}}),
        );
        let config = load_lang_config(&host, "cpp", Some(7), Some(3)).unwrap();
        assert_eq!(config.tools(&overrides, &[]).pragmas, Pragmas::Optimize);
        let config = load_lang_config(&host, "c", Some(7), Some(3)).unwrap();
        assert_eq!(config.tools(&overrides, &[]).pragmas, Pragmas::All);
    }

    #[test]
    fn an_unknown_pragmas_setting_is_an_error() {
        let host = Host::mock();
        host.config.seed(
            "plugin",
            "",
            CONFIG_COMPILATION,
            json!({"cpp": {"pragmas": "some"}}),
        );
        assert!(load_lang_config(&host, "cpp", Some(7), None).is_err());
    }

    #[test]
    fn an_interpreted_language_runs_its_configured_interpreter() {
        let host = Host::mock();
        let config = load_lang_config(&host, "python3", Some(7), None).unwrap();
        let overrides = CompilerOverrides::default();
        let tools = config.tools(&overrides, &[]);
        assert!(!tools.tool.is_empty());
    }

    #[test]
    fn a_language_the_namespace_has_no_entry_for_is_an_error() {
        let host = Host::mock();
        assert!(load_lang_config(&host, "cobol", Some(7), None).is_err());
    }
}

/// Whether a failed compile of `language`, with its default toolchain, that
/// printed `output` reads as its toolchain failing to start: a candidate the
/// worker then confirms with the language's probe.
fn reads_as_failure_to_start(language: &str, file: &str, output: &str) -> bool {
    let resolved = resolve_default(language, vec![file]);
    let signs = resolved.compile.expect("a compiled language").start_failure;
    signs.read_as_failure_to_start(output).unwrap()
}

/// Each toolchain's own failure to start, as it prints it, reads so.
#[test]
fn a_toolchain_refused_a_thread_or_a_process_reads_so() {
    for (language, file, output) in [
        (
            "cpp",
            "main.cpp",
            "g++: fatal error: cannot fork: Resource temporarily unavailable\ncompilation terminated.",
        ),
        (
            "cpp",
            "main.cpp",
            "g++: fatal error: cannot execute 'cc1plus': vfork: Resource temporarily unavailable\ncompilation terminated.",
        ),
        (
            "c",
            "main.c",
            "gcc: fatal error: vfork: Resource temporarily unavailable",
        ),
        (
            "c",
            "main.c",
            "gcc: fatal error: cannot execute 'cc1': posix_spawn: Resource temporarily unavailable\ncompilation terminated.",
        ),
        // javac under an N=96, CONC=48 Java burst, verbatim.
        (
            "java",
            "Main.java",
            "[0.028s][warning][os,thread] Failed to start thread \"Unknown thread\" - pthread_create failed (EAGAIN) for attributes: stacksize: 1024k, guardsize: 0k, detached.\nError occurred during initialization of VM\njava.lang.OutOfMemoryError: unable to create native thread: possibly out of memory or process/resource limits reached",
        ),
        (
            "cpp",
            "main.cpp",
            "collect2: fatal error: vfork: Resource temporarily unavailable\ncompilation terminated.",
        ),
        (
            "java",
            "Main.java",
            "[0.028s][warning][os,thread] Failed to start thread \"Unknown thread\" - pthread_create failed (EAGAIN) for attributes: stacksize: 1024k, guardsize: 0k, detached.\n#\n# There is insufficient memory for the Java Runtime Environment to continue.\n# Cannot create worker GC thread. Out of system resources.",
        ),
        (
            "java",
            "Main.java",
            "Error occurred during initialization of VM\njava.lang.OutOfMemoryError: unable to create native thread: possibly out of memory or process/resource limits reached",
        ),
        (
            "kotlin",
            "solution.kt",
            "Exception in thread \"main\" java.lang.OutOfMemoryError: unable to create native thread: possibly out of memory or process/resource limits reached\n\tat java.base/java.lang.Thread.start0(Native Method)",
        ),
        (
            "go",
            "solution.go",
            "# command-line-arguments\nruntime: failed to create new OS thread (have 2 already; errno=11)\nruntime: may need to increase max user processes (ulimit -u)\nfatal error: newosproc\n\ngoroutine 1 [running]:\n\t/usr/lib/go-1.13/src/runtime/proc.go:166 +0x121\ngo tool compile: exit status 2",
        ),
        (
            "go",
            "solution.go",
            "runtime: failed to create new OS thread (have 2 already; errno=11)\nfatal error: newosproc",
        ),
        (
            "go",
            "solution.go",
            "go build: fork/exec /usr/lib/go-1.13/pkg/tool/linux_amd64/compile: resource temporarily unavailable",
        ),
        (
            "go",
            "solution.go",
            "# command-line-arguments\nfork/exec /usr/lib/go-1.13/pkg/tool/linux_amd64/link: resource temporarily unavailable",
        ),
        (
            "go",
            "solution.go",
            "# command-line-arguments\nruntime: failed to create new OS thread (have 2 already; errno=11)\nruntime: may need to increase max user processes (ulimit -u)\nfatal error: newosproc\n\nruntime stack:\nruntime.throw(0x9a6a1d, 0x9)\n\t/usr/lib/go-1.13/src/runtime/panic.go:774 +0x72\nruntime.newosproc(0xc000058000)\n\t/usr/lib/go-1.13/src/runtime/os_linux.go:166 +0x1c1\nruntime.mstart()\n\t/usr/lib/go-1.13/src/runtime/proc.go:1097\n\ngoroutine 1 [running]:\nruntime.systemstack_switch()\n\t/usr/lib/go-1.13/src/runtime/asm_amd64.s:330 fp=0xc0000447a0 sp=0xc000044798 pc=0x457170\nruntime.main()\n\t/usr/lib/go-1.13/src/runtime/proc.go:130 +0x67 fp=0xc0000447e0 sp=0xc0000447a0 pc=0x42c1a7\n\ngoroutine 2 [force gc (idle)]:\nruntime.gopark({0x9c5e68?, 0xd22590?}, 0x0?, 0x11, 0x14, 0x1)\ncmd/compile/internal/ssagen.(*state).stmt(...)\ncreated by runtime.init.6 in goroutine 1\n\t/usr/lib/go-1.13/src/runtime/proc.go:242 +0x35\ngo tool compile: exit status 2",
        ),
        (
            "rust",
            "solution.rs",
            "thread 'rustc' panicked at library/std/src/thread/mod.rs:722:29:\nfailed to spawn thread: Os { code: 11, kind: WouldBlock, message: \"Resource temporarily unavailable\" }",
        ),
        (
            "rust",
            "solution.rs",
            "thread 'main' panicked at 'failed to spawn thread: Os { code: 11, kind: WouldBlock, message: \"Resource temporarily unavailable\" }', library/std/src/thread/mod.rs:686:29",
        ),
    ] {
        assert!(
            reads_as_failure_to_start(language, file, output),
            "{language}: {output}"
        );
    }
}

/// What a source makes its compiler print, however it spells a toolchain's
/// failure, never reads as one: the compile error stands.
#[test]
fn a_source_that_prints_a_toolchain_failure_is_a_compile_error() {
    for (language, file, output) in [
        // static_assert(0, "x\n\x45rror occurred during initialization of VM");
        (
            "cpp",
            "main.cpp",
            "main.cpp: In function 'int main()':\nmain.cpp:1:13: error: static assertion failed: x\nError occurred during initialization of VM\n    1 | int main(){ static_assert(0, \"x\\n\\x45rror occurred during initialization of VM\"); }\n      |             ^~~~~~~~~~~~~",
        ),
        // static_assert(0, "x\n" "Err" "or occurred during initialization of VM");
        (
            "cpp",
            "main.cpp",
            "main.cpp: In function 'int main()':\nmain.cpp:1:13: error: static assertion failed: x\nError occurred during initialization of VM",
        ),
        // static_assert(0, "\ng++: fatal error: cannot fork");
        (
            "cpp",
            "main.cpp",
            "main.cpp:1:1: error: static assertion failed: \ng++: fatal error: cannot fork",
        ),
        // _Static_assert(0, "\ngcc: fatal error: vfork: x");
        (
            "c",
            "main.c",
            "main.c:1:1: error: static assertion failed: \"\\ngcc: fatal error: vfork: x\"",
        ),
        // #pragma message "\ng++: fatal error: cannot fork"
        (
            "cpp",
            "main.cpp",
            "main.cpp:1:9: note: '#pragma message: \ng++: fatal error: cannot fork'\n    1 | #pragma message \"\\ng++: fatal error: cannot fork\"\n      |         ^~~~~~~\n/usr/bin/ld: cannot find main",
        ),
        (
            "cpp",
            "main.cpp",
            "main.cpp:1:2: error: #error g++: fatal error: cannot execute cc1",
        ),
        // #line 1 "g++: fatal error: cannot execute 'cc1plus': execvp: Resource temporarily unavailable"
        (
            "cpp",
            "main.cpp",
            "g++: fatal error: cannot execute 'cc1plus': execvp: Resource temporarily unavailable: In function 'int main()':\ng++: fatal error: cannot execute 'cc1plus': execvp: Resource temporarily unavailable:1:9: error: 'x' was not declared in this scope",
        ),
        // #line 1 "g++: fatal error: cannot execute cc1plus"
        (
            "cpp",
            "main.cpp",
            "g++: fatal error: cannot execute cc1plus:1:9: error: expected ';' before '}' token",
        ),
        // #line 1 "g++: fatal error: cannot execute 'cc1plus': execvp"
        // #error : Resource temporarily unavailable
        (
            "cpp",
            "main.cpp",
            "g++: fatal error: cannot execute 'cc1plus': execvp:1:2: error: #error : Resource temporarily unavailable",
        ),
        // #line 1 "g++: fatal error: cannot fork: Resource temporarily unavailable\ncompilation terminated."
        (
            "cpp",
            "main.cpp",
            "g++: fatal error: cannot fork: Resource temporarily unavailable\ncompilation terminated.:1:2: error: #error x",
        ),
        // //line runtime: failed to create new OS thread (have 2 already; errno=11):1
        (
            "go",
            "solution.go",
            "# command-line-arguments\nruntime: failed to create new OS thread (have 2 already; errno=11):1:9: undefined: x",
        ),
        // //line runtime: failed to create new OS thread:1
        (
            "go",
            "solution.go",
            "# command-line-arguments\nruntime: failed to create new OS thread:1:9: undefined: x",
        ),
        // #[link(name = "x\ng++: fatal error: cannot execute cc1")]
        (
            "rust",
            "solution.rs",
            "error: linking with `cc` failed: exit status: 1\n  |\n  = note: LC_ALL=\"C\" \"cc\" \"-m64\" \"solution.o\" \"-l\" \"x\ng++: fatal error: cannot execute cc1\" \"-o\" \"solution\"\n  = note: /usr/bin/ld: cannot find -lx\n          collect2: error: ld returned 1 exit status",
        ),
        // compile_error!("could not exec the linker `cc`");
        (
            "rust",
            "solution.rs",
            "error: could not exec the linker `cc`\n --> solution.rs:1:1\n  |\n1 | compile_error!(\"could not exec the linker `cc`\");",
        ),
        // @Deprecated(message = "\nError occurred during initialization of VM")
        (
            "kotlin",
            "solution.kt",
            "solution.kt:4:5: warning: 'f(): Unit' is deprecated. \nError occurred during initialization of VM\nsolution.kt:5:1: error: expecting a top level declaration",
        ),
        (
            "java",
            "Main.java",
            "Main.java:3: error: not a statement\nError occurred during initialization of VM\n^",
        ),
        (
            "go",
            "solution.go",
            "# command-line-arguments\n./solution.go:3:8: package failed to create new os thread is not in std",
        ),
        // #line 0 "g++"
        // #include "cannot execute 'cc1plus': execvp"
        (
            "cpp",
            "main.cpp",
            "g++: fatal error: cannot execute 'cc1plus': execvp: No such file or directory\ncompilation terminated.",
        ),
        // A cgo preamble with
        // #line 0 "\nruntime: failed to create new OS thread (have 2 already; errno=11)\nfoo("
        // #error )
        (
            "go",
            "solution.go",
            "# command-line-arguments\n\nruntime: failed to create new OS thread (have 2 already; errno=11)\nfoo(: error: #error )",
        ),
        (
            "go",
            "solution.go",
            "runtime: failed to create new OS thread (have 2 already; errno=11)\ngoroutine 1 [x]: y\nmain.f(x)",
        ),
        // A JVM that fails after javac had already spoken reads as the
        // compile error it then is.
        (
            "java",
            "Main.java",
            "Note: Main.java uses unchecked or unsafe operations.\nError occurred during initialization of VM",
        ),
    ] {
        assert!(
            !reads_as_failure_to_start(language, file, output),
            "{language}: {output}"
        );
    }
}

/// A toolchain's signs are its own: another language's failure in words is
/// a compile error.
#[test]
fn a_sign_counts_only_for_its_own_toolchain() {
    for (language, file, output) in [
        (
            "cpp",
            "main.cpp",
            "Error occurred during initialization of VM",
        ),
        ("java", "Main.java", "g++: fatal error: cannot fork"),
        (
            "rust",
            "solution.rs",
            "runtime: failed to create new OS thread",
        ),
        ("go", "solution.go", "error: could not exec the linker `cc`"),
    ] {
        assert!(
            !reads_as_failure_to_start(language, file, output),
            "{language}: {output}"
        );
    }
}

/// A driver prints its failures under the name it was started by.
#[test]
fn a_driver_sign_follows_the_configured_compiler() {
    let resolved = resolve_cpp(
        &req("cpp", vec!["main.cpp"]),
        None,
        "/opt/gcc-13/bin/g++-13",
        &[],
        &[],
    );
    let signs = resolved.compile.unwrap().start_failure;
    assert!(
        signs
            .signs
            .iter()
            .any(|sign| sign.starts_with("g++-13: fatal error: ")),
        "{signs:?}"
    );
    assert!(
        signs
            .read_as_failure_to_start(
                "g++-13: fatal error: cannot fork: Resource temporarily unavailable"
            )
            .unwrap()
    );
}

/// Every pattern each language declares parses, and its preamble and
/// trailers are pinned to their shapes.
#[test]
fn every_language_declares_signs_that_parse() {
    for language in resolve::LANGUAGES {
        let file = language.default_filename;
        let resolved = resolve_default(language.id, vec![file]);
        if let Some(compile) = resolved.compile {
            let errors = compile.start_failure.pattern_errors();
            assert!(errors.is_empty(), "{}: {errors:?}", language.id);
        }
    }
}

/// A language that declares signs declares the probe that confirms them:
/// its own trivial source, compiled with the same compiler and flags as a
/// submission, into files of its own.
#[test]
fn every_language_with_signs_declares_a_probe_compiled_like_a_submission() {
    for language in resolve::LANGUAGES {
        let resolved = resolve_default(language.id, vec![language.default_filename]);
        let Some(compile) = resolved.compile else {
            continue;
        };
        let signs = &compile.start_failure;
        if signs.signs.is_empty() {
            assert_eq!(signs.probe, None, "{}", language.id);
            continue;
        }
        let probe = signs
            .probe
            .as_ref()
            .unwrap_or_else(|| panic!("{}", language.id));
        let [file] = probe.files.as_slice() else {
            panic!("{}: {:?}", language.id, probe.files);
        };
        assert!(!file.content.is_empty(), "{}", language.id);
        assert_ne!(file.filename, language.default_filename, "{}", language.id);
        let as_submission: Vec<String> = compile
            .command
            .iter()
            .map(|arg| {
                arg.replace("solution", "start_probe")
                    .replace("Main", "StartProbe")
            })
            .collect();
        assert_eq!(probe.command, as_submission, "{}", language.id);
    }

    let resolved = resolve_cpp(
        &req("cpp", vec!["main.cpp"]),
        None,
        "/opt/gcc-13/bin/g++-13",
        &["-O2".to_string()],
        &["-DLOCAL_JUDGE".to_string()],
    );
    let probe = resolved.compile.unwrap().start_failure.probe.unwrap();
    assert_eq!(
        probe.command,
        [
            "/opt/gcc-13/bin/g++-13",
            "-O2",
            "-DLOCAL_JUDGE",
            "./start_probe.cpp",
            "-o",
            "start_probe"
        ]
    );
}
