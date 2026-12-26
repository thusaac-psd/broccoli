use broccoli_server_sdk::types::*;
use serde::Deserialize;

#[cfg(target_arch = "wasm32")]
use broccoli_server_sdk::Host;

/// Compiler configuration for checker binaries (`standard-languages` plugin).
#[derive(Deserialize, Clone)]
pub struct CheckerCompilerConfig {
    pub compiler: String,
    pub flags: Vec<String>,
}

/// Testlib checker configuration: the global `testlib` config namespace. Its
/// defaults live in the namespace's schema in `plugin.toml`; the host fills
/// them in, so every field is present here. A checker reads BOTH the output
/// and the answer, so its working set scales with output size: the default
/// run limits are far above a solution's.
#[derive(Deserialize, Clone)]
pub struct TestlibConfig {
    pub cpp: CheckerCompilerConfig,
    pub c: CheckerCompilerConfig,
    pub compile_time_limit_s: f64,
    pub compile_memory_limit_kb: u32,
    pub run_time_limit_s: f64,
    pub run_memory_limit_kb: u32,
}

#[cfg(test)]
impl TestlibConfig {
    /// The config with nothing stored: the schema's defaults.
    pub(crate) fn schema_defaults() -> Self {
        broccoli_server_sdk::Host::mock()
            .config
            .get_global("testlib")
            .and_then(|c| c.parse())
            .expect("the schema defaults are a complete testlib config")
    }
}

/// The languages a checker source compiles in, each with the extensions of
/// its compile units: exactly the manifest's `checker_languages` (pinned by
/// `the_manifest_maps_checker_languages_as_the_code_does`), so the host and
/// this plugin read a problem's checker language alike.
pub const CHECKER_LANGUAGES: &[(&str, &[&str])] = &[("c", &["c"]), ("cpp", &["cpp", "cc", "cxx"])];

fn checker_languages() -> std::collections::BTreeMap<String, Vec<String>> {
    CHECKER_LANGUAGES
        .iter()
        .map(|(language, extensions)| {
            (
                language.to_string(),
                extensions.iter().map(|e| e.to_string()).collect(),
            )
        })
        .collect()
}

/// True for a C/C++ compile unit - the only files that belong on the compiler
/// command line: a file the checker language rule reads a language from
/// (`broccoli_server_sdk::checker_language`). Everything else in a checker
/// bundle (headers like testlib.h, and any auxiliary data files) is mounted
/// for `#include`/runtime use but never compiled.
pub fn is_checker_source(filename: &str) -> bool {
    broccoli_server_sdk::checker_language(&checker_languages(), [filename]).is_some()
}

/// Split a checker bundle into compile units (`.c`/`.cpp`/`.cc`/`.cxx`) and
/// everything else (headers, data files), preserving order. The first compile
/// unit is the primary (drives language detection and the compile command); all
/// compile units are compiled and linked; non-sources are excluded from the
/// command line but stay mounted in the checker env (e.g. so `#include
/// "testlib.h"` resolves). Errors if there is no compilable source.
pub fn partition_checker_sources(
    filenames: &[String],
) -> Result<(Vec<String>, Vec<String>), String> {
    let (sources, others): (Vec<String>, Vec<String>) = filenames
        .iter()
        .cloned()
        .partition(|f| is_checker_source(f));
    if sources.is_empty() {
        return Err(format!(
            "checker_source has no compilable .c/.cpp file (got: {}). \
             Upload the checker's .cpp; testlib.h is provided.",
            others.join(", ")
        ));
    }
    Ok((sources, others))
}

/// The language the checker source of `filenames` (in stored order) compiles
/// in, by the one rule the host reads it by
/// (`broccoli_server_sdk::checker_language`): the first file whose extension,
/// compared case-insensitively, `CHECKER_LANGUAGES` lists.
pub fn checker_language_id(filenames: &[String]) -> Result<String, String> {
    broccoli_server_sdk::checker_language(&checker_languages(), filenames.iter().map(String::as_str))
        .map(str::to_string)
        .ok_or_else(|| {
            format!(
                "Unsupported checker source language for '{}'. Only C (.c) and C++ (.cpp/.cc/.cxx) are supported.",
                filenames.join(", ")
            )
        })
}

/// Fold every file of the checker bundle into the compile cache inputs. The
/// language resolver only sees the compile units, so headers (testlib.h, custom
/// helper .h) and auxiliary files consumed at compile time never reach
/// `cache_inputs` on their own - and the worker's compile cache key hashes only
/// argv + cache-input file contents. Without this, an author who fixes a bug in
/// a bundled header without touching checker.cpp gets an unchanged cache key
/// and every worker silently keeps judging with the STALE compiled checker.
/// All bundle files are mounted in the checker env, so the worker can hash them.
pub fn extend_cache_inputs_with_bundle(
    resolved: &mut ResolveLanguageOutput,
    bundle_filenames: &[String],
) {
    if let Some(compile) = resolved.compile.as_mut() {
        for f in bundle_filenames {
            if !compile.cache_inputs.contains(f) {
                compile.cache_inputs.push(f.clone());
            }
        }
    }
}

/// The testlib.h this plugin provides (github.com/MikeMirzayanov/testlib,
/// unmodified, MIT): checkers include it without uploading it, as on
/// Codeforces/Polygon.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) const BUNDLED_TESTLIB_H: &str = include_str!("../../vendor/testlib.h");

#[cfg(any(target_arch = "wasm32", test))]
const TESTLIB_HEADER: &str = "testlib.h";

/// True when `content` has an `#include` line that names testlib.h, in quotes
/// or angle brackets.
#[cfg(any(target_arch = "wasm32", test))]
fn includes_testlib(content: &str) -> bool {
    content.lines().any(|line| {
        line.trim_start()
            .strip_prefix('#')
            .map(str::trim_start)
            .and_then(|rest| rest.strip_prefix("include"))
            .map(str::trim_start)
            .is_some_and(|target| {
                target.starts_with("\"testlib.h\"") || target.starts_with("<testlib.h>")
            })
    })
}

/// The checker bundle with the bundled testlib.h appended when one of its files
/// includes testlib.h and the setter did not upload one. A setter's own
/// testlib.h always wins.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn with_bundled_testlib(mut files: Vec<SourceFile>) -> Vec<SourceFile> {
    let uploaded = files.iter().any(|f| f.filename == TESTLIB_HEADER);
    if !uploaded && files.iter().any(|f| includes_testlib(&f.content)) {
        files.push(SourceFile {
            filename: TESTLIB_HEADER.to_string(),
            content: BUNDLED_TESTLIB_H.to_string(),
        });
    }
    files
}

#[cfg(target_arch = "wasm32")]
fn load_testlib_config(host: &Host) -> Result<TestlibConfig, String> {
    host.config
        .get_global("testlib")
        .and_then(|c| c.parse())
        .map_err(|e| format!("testlib config: {e}"))
}

/// The id of the step that compiles a testlib checker.
pub(crate) const COMPILE_CHECKER_STEP_ID: &str = "compile_checker";

/// Build the cached `compile_checker` step for a testlib checker, or `None` when
/// the language needs no compile. Used by the fused stage builder; `env_id` is
/// the environment the step runs in.
pub(crate) fn build_compile_checker_step(
    resolved: &ResolveLanguageOutput,
    config: &TestlibConfig,
    env_id: &str,
) -> Option<Step> {
    let compile = resolved.compile.as_ref()?;

    let cache_outputs = compile.outputs.clone();
    let mut collect = cache_outputs.clone();
    collect.push(OutputSpec::file("checker_compile.log"));
    collect.push(OutputSpec::file("checker_compile_err.log"));

    Some(Step {
        id: COMPILE_CHECKER_STEP_ID.to_string(),
        kind: StepKind::CheckerCompile,
        env_ref: env_id.to_string(),
        argv: compile.command.clone(),
        conf: RunOptions {
            resource_limits: ResourceLimits {
                time_limit: Some(config.compile_time_limit_s),
                memory_limit: Some(config.compile_memory_limit_kb),
                process_limit: Some(64),
                ..Default::default()
            },
            // No inherited worker environment: the compiler is invoked by absolute
            // path and finds its tools via the worker's minimal default PATH, so
            // there is no reason to expose the worker's secrets to checker compiles.
            env_rules: vec![],
            ..Default::default()
        },
        io: IOConfig {
            stdin: IOTarget::Null,
            stdout: IOTarget::File {
                path: "checker_compile.log".to_string(),
            },
            stderr: IOTarget::File {
                path: "checker_compile_err.log".to_string(),
            },
        },
        collect,
        depends_on: vec![],
        cache: Some(StepCacheConfig {
            key_inputs: compile.cache_inputs.clone(),
            outputs: cache_outputs,
        }),
        mounts: compile.mounts.clone(),
        start_failure: (!compile.start_failure.is_empty()).then(|| compile.start_failure.clone()),
    })
}

/// The in-sandbox command to invoke the compiled testlib checker (e.g.
/// `./checker`). Defaults to `./checker` when there is no compile output.
pub(crate) fn testlib_checker_binary(resolved: &ResolveLanguageOutput) -> String {
    resolved
        .compile
        .as_ref()
        .and_then(|c| c.outputs.first())
        .map(|o| match o {
            OutputSpec::File(f) => format!("./{f}"),
            OutputSpec::Glob(_) => "./checker".to_string(), // unreachable since it's always C/C++
        })
        .unwrap_or_else(|| "./checker".to_string())
}

/// Resolve the testlib checker's compile/run spec + config by asking the
/// language plugin to resolve its source language. Used by the fused resolver
/// (`resolve_checker`) to build the checker stage.
#[cfg(target_arch = "wasm32")]
pub(crate) fn resolve_testlib_compile(
    host: &Host,
    checker_source: &[SourceFile],
) -> Result<(ResolveLanguageOutput, TestlibConfig), String> {
    if checker_source.is_empty() {
        return Err("checker_source is empty".to_string());
    }

    let filenames: Vec<String> = checker_source.iter().map(|f| f.filename.clone()).collect();
    // Compile only the source files; headers (testlib.h, ...) stay mounted in the
    // checker env for #include but must not appear on the compile command line and
    // must not drive language detection.
    let (sources, _headers) = partition_checker_sources(&filenames)?;
    let lang_id = checker_language_id(&filenames)?;
    let config = load_testlib_config(host)?;
    let checker_compiler = match lang_id.as_str() {
        "cpp" => &config.cpp,
        "c" => &config.c,
        _ => &config.cpp, // unreachable for testlib (always C/C++)
    };

    let mut resolved = host
        .language
        .resolve(&ResolveLanguageInput {
            language_id: lang_id.to_string(),
            submitted_files: sources,
            additional_files: vec![],
            problem_id: None,
            contest_id: None,
            overrides: Some(serde_json::json!({
                "compiler": checker_compiler.compiler,
                "flags": checker_compiler.flags,
            })),
            trusted: true,
            memory_limit_kb: config.run_memory_limit_kb,
        })
        .map_err(|e| format!("Failed to resolve checker language: {e}"))?;

    // The resolver derived cache_inputs from the compile units only. Headers and
    // auxiliary files also shape the compiled binary (#include, data tables), so
    // they MUST be part of the compile cache key or edits to them serve a stale
    // checker. (They cannot go through additional_files: the language resolver
    // would put them on the compiler command line.)
    extend_cache_inputs_with_bundle(&mut resolved, &filenames);

    Ok((resolved, config))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The host reads a problem's checker language from the manifest's
    /// `checker_languages`; it must name the language this module compiles
    /// each extension in, and only the extensions it compiles.
    #[test]
    fn the_manifest_maps_checker_languages_as_the_code_does() {
        let manifest: toml::Value =
            toml::from_str(include_str!("../../plugin.toml")).expect("plugin.toml");
        let namespace = &manifest["config"]["checker_source"];
        let declared: std::collections::BTreeMap<String, Vec<String>> =
            namespace["checker_languages"]
                .as_table()
                .expect("checker_languages")
                .iter()
                .map(|(language, extensions)| {
                    let extensions = extensions
                        .as_array()
                        .expect("extensions")
                        .iter()
                        .map(|e| e.as_str().expect("an extension").to_string())
                        .collect();
                    (language.clone(), extensions)
                })
                .collect();
        assert_eq!(
            declared,
            checker_languages(),
            "the manifest declares the code's table"
        );
        assert_eq!(
            namespace["compiles"].as_array().expect("compiles"),
            &vec![toml::Value::String("testlib".into())],
            "the testlib format compiles its source"
        );
    }

    /// The primary file is the first one whose extension, in any case, the
    /// table lists, whatever comes before it: the rule the host reads a
    /// problem's checker language by.
    #[test]
    fn the_checker_language_is_the_first_listed_files_in_any_case() {
        let files = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        for (names, language) in [
            (&["Checker.CPP"][..], "cpp"),
            (&["testlib.h", "check.c", "other.cpp"][..], "c"),
            (&["README", "x.Cxx"][..], "cpp"),
        ] {
            assert_eq!(
                checker_language_id(&files(names)).unwrap(),
                language,
                "{names:?}"
            );
        }
        assert!(checker_language_id(&files(&["testlib.h"])).is_err());
    }

    #[test]
    fn checker_language_id_cpp() {
        for file in ["checker.cpp", "checker.cc", "checker.cxx"] {
            assert_eq!(checker_language_id(&[file.to_string()]).unwrap(), "cpp");
        }
    }

    #[test]
    fn checker_language_id_c() {
        assert_eq!(
            checker_language_id(&["checker.c".to_string()]).unwrap(),
            "c"
        );
    }

    #[test]
    fn checker_language_id_unsupported() {
        let err = checker_language_id(&["checker.py".to_string()]).unwrap_err();
        assert!(err.contains("Unsupported"));
    }

    #[test]
    fn is_checker_source_detects_compile_units() {
        for s in ["checker.cpp", "checker.c", "checker.cc", "checker.CXX"] {
            assert!(is_checker_source(s), "{s} is a compile unit");
        }
        for x in ["testlib.h", "foo.hpp", "bar.HH", "data.txt", "gen.py"] {
            assert!(!is_checker_source(x), "{x} is not a compile unit");
        }
    }

    #[test]
    fn partition_skips_header_first_bundle() {
        // An author may bundle testlib.h BEFORE checker.cpp. Picking
        // filenames[0] = testlib.h would fail with "Unsupported checker source
        // language for 'testlib.h'" -> SystemError. The primary must be the
        // .cpp; the header stays mounted (not a compile unit).
        let files = vec!["testlib.h".to_string(), "checker.cpp".to_string()];
        let (sources, others) = partition_checker_sources(&files).unwrap();
        assert_eq!(sources, vec!["checker.cpp".to_string()]);
        assert_eq!(others, vec!["testlib.h".to_string()]);
        assert_eq!(checker_language_id(&sources).unwrap(), "cpp");
    }

    #[test]
    fn partition_compiles_all_sources_mounts_the_rest() {
        // Multiple .cpp are all compiled+linked; headers AND auxiliary files
        // (e.g. a data table the checker reads) are mounted, never compiled.
        let files = vec![
            "a.cpp".to_string(),
            "testlib.h".to_string(),
            "b.cpp".to_string(),
            "table.txt".to_string(),
        ];
        let (sources, others) = partition_checker_sources(&files).unwrap();
        assert_eq!(sources, vec!["a.cpp".to_string(), "b.cpp".to_string()]);
        assert_eq!(
            others,
            vec!["testlib.h".to_string(), "table.txt".to_string()]
        );
    }

    #[test]
    fn partition_errors_when_no_source() {
        let err = partition_checker_sources(&["testlib.h".to_string()]).unwrap_err();
        assert!(err.contains("no compilable"), "got: {err}");
    }

    fn resolved_compile_with_inputs(cache_inputs: Vec<String>) -> ResolveLanguageOutput {
        ResolveLanguageOutput {
            compile: Some(CompileSpec {
                command: vec![
                    "/usr/bin/g++".to_string(),
                    "checker.cpp".to_string(),
                    "-o".to_string(),
                    "checker".to_string(),
                ],
                cache_inputs,
                outputs: vec![OutputSpec::File("checker".to_string())],
                resource_limits: None,
                min_process_limit: None,
                start_failure: Default::default(),
                mounts: vec![],
            }),
            run: RunSpec {
                command: vec!["./checker".to_string()],
                extra_files: vec![],
                min_process_limit: None,
            },
        }
    }

    #[test]
    fn cache_inputs_cover_headers_and_aux_files() {
        // The compile cache key must hash headers and aux files too: hashing
        // only the compile units would keep the same key when an author fixes
        // testlib.h or a bundled data table without touching checker.cpp, and
        // serve the STALE compiled checker.
        let mut resolved = resolved_compile_with_inputs(vec!["checker.cpp".to_string()]);
        let bundle = vec![
            "checker.cpp".to_string(),
            "testlib.h".to_string(),
            "table.txt".to_string(),
        ];
        extend_cache_inputs_with_bundle(&mut resolved, &bundle);

        let inputs = &resolved.compile.as_ref().unwrap().cache_inputs;
        assert!(inputs.contains(&"checker.cpp".to_string()));
        assert!(inputs.contains(&"testlib.h".to_string()), "header in key");
        assert!(inputs.contains(&"table.txt".to_string()), "aux file in key");
    }

    #[test]
    fn cache_inputs_extension_does_not_duplicate_sources() {
        let mut resolved =
            resolved_compile_with_inputs(vec!["a.cpp".to_string(), "b.cpp".to_string()]);
        let bundle = vec![
            "a.cpp".to_string(),
            "b.cpp".to_string(),
            "testlib.h".to_string(),
        ];
        extend_cache_inputs_with_bundle(&mut resolved, &bundle);

        assert_eq!(
            resolved.compile.as_ref().unwrap().cache_inputs,
            vec![
                "a.cpp".to_string(),
                "b.cpp".to_string(),
                "testlib.h".to_string()
            ]
        );
    }

    #[test]
    fn cache_inputs_extension_noop_without_compile() {
        let mut resolved = ResolveLanguageOutput {
            compile: None,
            run: RunSpec {
                command: vec!["./checker".to_string()],
                extra_files: vec![],
                min_process_limit: None,
            },
        };
        extend_cache_inputs_with_bundle(&mut resolved, &["testlib.h".to_string()]);
        assert!(resolved.compile.is_none());
    }

    fn file(filename: &str, content: &str) -> SourceFile {
        SourceFile {
            filename: filename.to_string(),
            content: content.to_string(),
        }
    }

    #[test]
    fn a_checker_that_includes_testlib_gets_the_bundled_header() {
        let files = with_bundled_testlib(vec![file(
            "checker.cpp",
            "#include \"testlib.h\"\nint main(int c, char* v[]) { registerTestlibCmd(c, v); }\n",
        )]);
        let names: Vec<&str> = files.iter().map(|f| f.filename.as_str()).collect();
        assert_eq!(names, ["checker.cpp", "testlib.h"]);
        assert_eq!(files[1].content, BUNDLED_TESTLIB_H);
        assert!(BUNDLED_TESTLIB_H.contains("registerTestlibCmd"));
    }

    #[test]
    fn spaced_and_angle_bracket_includes_count_as_including_testlib() {
        for line in ["#  include \"testlib.h\"", "  #include<testlib.h>"] {
            let files = with_bundled_testlib(vec![file("checker.cpp", line)]);
            assert_eq!(files.len(), 2, "{line}");
        }
    }

    #[test]
    fn the_setters_own_testlib_wins_over_the_bundled_one() {
        let own = file("testlib.h", "// patched testlib\n");
        let files = with_bundled_testlib(vec![
            file("checker.cpp", "#include \"testlib.h\"\n"),
            own.clone(),
        ]);
        assert_eq!(files.len(), 2);
        assert_eq!(files[1].content, own.content);
    }

    #[test]
    fn a_checker_that_does_not_include_testlib_is_left_as_uploaded() {
        let files = with_bundled_testlib(vec![file(
            "checker.cpp",
            "// uses testlib.h style exit codes\n#include <cstdio>\nint main() {}\n",
        )]);
        assert_eq!(files.len(), 1);
    }

    #[test]
    fn a_helper_header_that_includes_testlib_gets_the_bundled_header() {
        let files = with_bundled_testlib(vec![
            file("checker.cpp", "#include \"helpers.h\"\n"),
            file("helpers.h", "#include \"testlib.h\"\n"),
        ]);
        assert_eq!(files.len(), 3);
        assert_eq!(files[2].filename, "testlib.h");
    }
}
