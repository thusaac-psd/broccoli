use broccoli_server_sdk::types::{
    CompileSpec, MountSource, MountSpec, OutputSpec, ResolveLanguageInput, ResolveLanguageOutput,
    RunSpec, SOURCE_GUARD_TOOL, SourceFile, StartFailureSigns, StartProbe,
};
use serde::Deserialize;
use std::path::Path;

use crate::EntryPointConfig;

pub struct LanguageMeta {
    pub id: &'static str,
    pub display_name: &'static str,
    pub default_filename: &'static str,
    pub extensions: &'static [&'static str],
    pub template: &'static str,
    /// How submitted files become a program. Each kind is one resolver, so a
    /// language in [`LANGUAGES`] always resolves.
    pub kind: Kind,
}

/// The toolchain shape of a language: what its compile and run commands look
/// like. Tool paths and flags come from the plugin config (see [`Tools`]).
pub enum Kind {
    /// gcc-style: `tool flags... ./primary ./others... -o <bin> libs...`, run
    /// `./<bin>`. In every kind, `others` are the other files of the program
    /// that [`LanguageMeta::compiles`].
    Gcc { libs: &'static [&'static str] },
    /// `tool flags... ./primary -o <bin>`, run `./<bin>`. rustc reads the other
    /// files itself, through the `mod` items of the crate root.
    Rustc,
    /// `tool flags... -o<bin> ./primary`, run `./<bin>`. fpc finds the units a
    /// program uses beside it.
    Fpc,
    /// `env GOCACHE=... CGO_ENABLED=0 tool build flags... -o <bin> ./primary
    /// ./others...`, run `./<bin>`. The Go runtime sizes its scheduler from
    /// `GOMAXPROCS`.
    Go,
    /// `tool flags... ./primary ./others...`, run `runner -cp . <Main>`.
    Javac,
    /// `tool flags... ./primary ./others... -include-runtime -d <bin>.jar`, run
    /// `runner -jar <bin>.jar`.
    Kotlinc,
    /// No compile step: run `tool <before_primary...> <primary>` with every
    /// file beside it.
    Interpreter {
        /// The runtime's thread floor, when it needs more than one.
        min_process_limit: Option<u32>,
        /// Arguments the interpreter takes before the program's file.
        before_primary: &'static [&'static str],
    },
}

impl Kind {
    /// The whole lines the toolchain prints when the host refused it a
    /// thread or a process before it judged the source (see
    /// [`StartFailureSigns`]), `tool` being the configured compiler, whose
    /// name a driver prints its own failures under.
    fn start_failure(&self, tool: &str) -> StartFailureSigns {
        let name = Path::new(tool)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| tool.to_string())
            .replace('{', "{{")
            .replace('}', "}}");
        let lines = |patterns: &[&str]| patterns.iter().map(|p| p.to_string()).collect();
        const OUT_OF: &str = "{Resource temporarily unavailable|Cannot allocate memory}";
        match self {
            // The driver could not start the compiler proper, the assembler
            // or the linker; collect2 is the linker's wrapper. A program it
            // does not find is a host without its toolchain, which the shell's
            // exit status and the worker's startup checks report.
            Kind::Gcc { .. } => StartFailureSigns {
                preamble: vec![],
                signs: vec![
                    format!(
                        "{name}: fatal error: cannot execute '{{name}}': \
                         {{execvp|posix_spawn|posix_spawnp|vfork|fork}}: {OUT_OF}"
                    ),
                    format!("{name}: fatal error: {{vfork|fork|cannot fork}}: {OUT_OF}"),
                    format!("collect2: fatal error: {{vfork|fork|cannot fork}}: {OUT_OF}"),
                ],
                trailers: lines(&["compilation terminated."]),
                probe: None,
            },
            // rustc could not start a thread of its own: a panic names the
            // thread on its first line and gives the reason on the next, or,
            // in older releases, on the same line, and an internal compiler
            // error report may follow.
            Kind::Rustc => StartFailureSigns {
                preamble: lines(&[
                    "thread '{name}' panicked at {name}:{digits}:{digits}:",
                    "thread '<unnamed>' panicked at {name}:{digits}:{digits}:",
                ]),
                signs: lines(&[
                    "failed to spawn thread: Os {{ code: {digits}, kind: WouldBlock, message: \"Resource temporarily unavailable\" }}",
                    "thread '{name}' panicked at 'failed to spawn thread: Os {{ code: {digits}, kind: WouldBlock, message: \"Resource temporarily unavailable\" }}', {name}:{digits}:{digits}",
                ]),
                trailers: lines(&[
                    "note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace",
                    "error: the compiler unexpectedly panicked. this is a bug.",
                    "note: we would appreciate a bug report: https://github.com/rust-lang/rust/issues/new?labels=C-bug%2C+I-ICE%2C+T-compiler&template=ice.md",
                    "note: rustc {name} ({hex} {digits}-{digits}-{digits}) running on {name}",
                    "query stack during panic:",
                    "end of query stack",
                    "error: aborting due to {digits} previous error{|s}",
                ]),
                probe: None,
            },
            // The `go` command, or the compiler or linker it starts under a
            // `# <package>` heading, was refused a thread or a process; a
            // refused thread aborts with the runtime's goroutine dump, each of
            // whose lines has a frame's, a place's or a heading's shape.
            Kind::Go => StartFailureSigns {
                preamble: lines(&["# {name}"]),
                signs: vec![
                    "runtime: failed to create new OS thread (have {digits} already; errno={digits})"
                        .to_string(),
                    format!("{name} build: fork/exec {{name}}: resource temporarily unavailable"),
                    "fork/exec {name}: resource temporarily unavailable".to_string(),
                ],
                trailers: lines(&[
                    "runtime: may need to increase max user processes (ulimit -u)",
                    "fatal error: newosproc",
                    "runtime stack:",
                    "goroutine {digits} [{words}]:",
                    "goroutine {digits} [{words} (idle)]:",
                    "goroutine {digits} gp=0x{hex} m={digits|nil} mp=0x{hex} [{words}]:",
                    "{name}()",
                    "{name}({args})",
                    "{name}.(*{name}).{name}()",
                    "{name}.(*{name}).{name}({args})",
                    "\t{name}:{digits}",
                    "\t{name}:{digits} +0x{hex}",
                    "\t{name}:{digits} fp=0x{hex} sp=0x{hex} pc=0x{hex}",
                    "\t{name}:{digits} +0x{hex} fp=0x{hex} sp=0x{hex} pc=0x{hex}",
                    "created by {name}",
                    "created by {name} in goroutine {digits}",
                    "...additional frames elided...",
                    "go tool {name}: exit status {digits}",
                ]),
                probe: None,
            },
            // javac and kotlinc are JVMs: the VM could not create its threads
            // or reserve its memory, after its own warnings and banner.
            Kind::Javac | Kind::Kotlinc => StartFailureSigns {
                preamble: lines(&[
                    "[{name}][warning][os,thread] Failed to start thread \"{words}\" - pthread_create failed (EAGAIN) for attributes: stacksize: {digits}k, guardsize: {digits}k, detached.",
                    "#",
                ]),
                signs: lines(&[
                    "Error occurred during initialization of VM",
                    "# There is insufficient memory for the Java Runtime Environment to continue.",
                    "Exception in thread \"{words}\" java.lang.OutOfMemoryError: unable to create native thread: possibly out of memory or process/resource limits reached",
                    "java.lang.OutOfMemoryError: unable to create native thread: possibly out of memory or process/resource limits reached",
                    "Exception in thread \"{words}\" java.lang.OutOfMemoryError: unable to create new native thread",
                    "java.lang.OutOfMemoryError: unable to create new native thread",
                ]),
                trailers: lines(&[
                    "# {words}",
                    "#   {words}",
                    "# An error report file with more information is saved as:",
                    "# Native memory allocation ({mmap|malloc}) failed to {words}",
                    "# {name}",
                    "\tat {name}(Native Method)",
                    "\tat {name}({name}:{digits})",
                    "Error: Could not create the Java Virtual Machine.",
                    "Error: A fatal exception has occurred. Program will exit.",
                ]),
                probe: None,
            },
            Kind::Fpc | Kind::Interpreter { .. } => StartFailureSigns::default(),
        }
    }
}

impl Kind {
    /// A source the toolchain compiles cleanly whenever it can start: the
    /// probe that confirms a failure to start, as `(stem, content)`. Its file
    /// is the stem with the language's first extension.
    fn start_probe_source(&self) -> Option<(&'static str, &'static str)> {
        match self {
            Kind::Gcc { .. } => Some(("start_probe", "int main(void) { return 0; }\n")),
            Kind::Rustc => Some(("start_probe", "fn main() {}\n")),
            Kind::Go => Some(("start_probe", "package main\n\nfunc main() {}\n")),
            Kind::Javac => Some(("StartProbe", "class StartProbe {\n}\n")),
            Kind::Kotlinc => Some(("start_probe", "fun main() {}\n")),
            Kind::Fpc | Kind::Interpreter { .. } => None,
        }
    }
}

pub const LANGUAGES: &[LanguageMeta] = &[
    LanguageMeta {
        id: "c",
        display_name: "C",
        default_filename: "solution.c",
        extensions: &["c"],
        template: "#include <stdio.h>\n\nint main() {\n    // Your code here\n    return 0;\n}\n",
        kind: Kind::Gcc { libs: &["-lm"] },
    },
    LanguageMeta {
        id: "cpp",
        display_name: "C++",
        default_filename: "solution.cpp",
        extensions: &["cpp", "cc", "cxx", "c++"],
        template: "#include <iostream>\nusing namespace std;\n\nint main() {\n    // Your code here\n    return 0;\n}\n",
        kind: Kind::Gcc { libs: &[] },
    },
    LanguageMeta {
        id: "python3",
        display_name: "Python 3",
        default_filename: "solution.py",
        extensions: &["py"],
        template: "# Your code here\n",
        kind: Kind::Interpreter {
            min_process_limit: None,
            before_primary: &[],
        },
    },
    LanguageMeta {
        id: "java",
        display_name: "Java",
        default_filename: "Main.java",
        extensions: &["java"],
        template: "public class Main {\n    public static void main(String[] args) {\n        // Your code here\n    }\n}\n",
        kind: Kind::Javac,
    },
    LanguageMeta {
        id: "kotlin",
        display_name: "Kotlin",
        default_filename: "solution.kt",
        extensions: &["kt"],
        template: "fun main() {\n    // Your code here\n}\n",
        kind: Kind::Kotlinc,
    },
    LanguageMeta {
        id: "rust",
        display_name: "Rust",
        default_filename: "solution.rs",
        extensions: &["rs"],
        template: "fn main() {\n    // Your code here\n}\n",
        kind: Kind::Rustc,
    },
    LanguageMeta {
        id: "go",
        display_name: "Go",
        default_filename: "solution.go",
        extensions: &["go"],
        template: "package main\n\nfunc main() {\n\t// Your code here\n}\n",
        kind: Kind::Go,
    },
    LanguageMeta {
        id: "pascal",
        display_name: "Pascal",
        default_filename: "solution.pas",
        extensions: &["pas", "pp"],
        template: "program solution;\n\nbegin\n  { Your code here }\nend.\n",
        kind: Kind::Fpc,
    },
    LanguageMeta {
        id: "javascript",
        display_name: "JavaScript (Node.js)",
        default_filename: "solution.js",
        extensions: &["js"],
        template: "// Your code here\n",
        kind: Kind::Interpreter {
            min_process_limit: Some(NODE_MIN_PROCESS_LIMIT),
            before_primary: &["-e", NODE_STDIO_PRELUDE],
        },
    },
];

/// The language registered under `id`, if this plugin provides it.
pub fn language(id: &str) -> Option<&'static LanguageMeta> {
    LANGUAGES.iter().find(|language| language.id == id)
}

/// Which pragmas a contestant's C or C++ source may use, the `pragmas`
/// setting of the compilation config. NOI's rules forbid setting any compile
/// option in the source, so the default refuses every pragma.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pragmas {
    /// Every pragma but `#pragma once`, and the `optimize`, `target` and
    /// `target_clones` attributes.
    #[default]
    All,
    /// Only `#pragma GCC optimize` and `#pragma GCC target`, and the same
    /// attributes.
    Optimize,
    /// Anything the compiler accepts.
    Off,
}

impl Pragmas {
    /// The guard's `--pragmas` value, or `None` when nothing is refused.
    fn guard_policy(self) -> Option<&'static str> {
        match self {
            Pragmas::All => Some("all"),
            Pragmas::Optimize => Some("optimize"),
            Pragmas::Off => None,
        }
    }
}

/// Where the compile's box sees the source guard (see [`SOURCE_GUARD_TOOL`]).
pub const SOURCE_GUARD_PATH: &str = "/tools/broccoli-source-guard";

/// The configured toolchain for one resolution: the plugin config cascade,
/// with a caller's overrides on top.
#[derive(Default)]
pub struct Tools<'a> {
    /// The compiler, or the interpreter of an interpreted language.
    pub tool: &'a str,
    /// The VM that runs compiled JVM bytecode (`java`).
    pub runner: &'a str,
    pub flags: &'a [String],
    /// Per-problem flags appended after `flags`.
    pub extra_flags: &'a [String],
    /// What a contestant's C or C++ source may not use.
    pub pragmas: Pragmas,
}

impl LanguageMeta {
    /// How `req`'s files compile and run, or why the problem's entry point
    /// leaves every submission nothing to compile: it names a file that is
    /// neither the problem's nor the submission's, and a compile that asks
    /// for it would blame the contestant.
    pub fn resolve(
        &self,
        req: &ResolveLanguageInput,
        entry_point_config: Option<&EntryPointConfig>,
        tools: &Tools<'_>,
    ) -> Result<ResolveLanguageOutput, String> {
        // An entry point is a file of the contestants' program: a checker or
        // a manager the problem compiles has its own.
        let entry_point = entry_point_config
            .and_then(EntryPointConfig::entry_point)
            .filter(|_| !req.trusted);
        if let Some(entry_point) = entry_point
            && !collect_files(req).contains(&entry_point)
        {
            return Err(format!(
                "the problem's {} entry point '{entry_point}' is neither one of its files nor a \
                 file of the submission: change the entry point, add the file to the problem or \
                 require it in the submission format",
                self.display_name
            ));
        }
        let mut resolved = self.resolve_files(req, entry_point, tools);
        if let Some(compile) = &mut resolved.compile {
            compile.start_failure = self.kind.start_failure(tools.tool);
            if !compile.start_failure.signs.is_empty() {
                compile.start_failure.probe = self.start_probe(req, tools);
            }
        }
        Ok(resolved)
    }

    /// The probe compile: the language's probe source, compiled with the
    /// same toolchain and flags as a submission.
    fn start_probe(&self, req: &ResolveLanguageInput, tools: &Tools<'_>) -> Option<StartProbe> {
        let (stem, content) = self.kind.start_probe_source()?;
        let filename = format!("{stem}.{}", self.extensions.first()?);
        let probe_req = ResolveLanguageInput {
            language_id: req.language_id.clone(),
            submitted_files: vec![filename.clone()],
            additional_files: vec![],
            problem_id: req.problem_id,
            contest_id: req.contest_id,
            overrides: None,
            trusted: req.trusted,
            memory_limit_kb: req.memory_limit_kb,
        };
        let compile = self.resolve_files(&probe_req, None, tools).compile?;
        Some(StartProbe {
            files: vec![SourceFile {
                filename,
                content: content.to_string(),
            }],
            command: compile.command,
        })
    }

    /// Whether `file` goes on the compile command as a source of its own, by
    /// its extension. The rest (a header, a data file) only lies beside the
    /// sources and in the compile's cache key: a header compiled by itself
    /// fails when it relies on what its includer declares, and gcc hands a
    /// file it does not know to the linker.
    ///
    /// A problem may hold a grader in C and one in C++, so a submission
    /// compiles its own language's only. The problem's own program
    /// (`trusted`) is one bundle, whose C and C++ files link together.
    fn compiles(&self, file: &str, trusted: bool) -> bool {
        let is_gcc = |language: &LanguageMeta| matches!(language.kind, Kind::Gcc { .. });
        self.has_source_extension(file)
            || (trusted
                && is_gcc(self)
                && LANGUAGES
                    .iter()
                    .any(|language| is_gcc(language) && language.has_source_extension(file)))
    }

    /// Whether `file` has one of the language's extensions, in any case.
    fn has_source_extension(&self, file: &str) -> bool {
        Path::new(file)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                self.extensions
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(ext))
            })
    }

    /// How `req`'s files compile and run, without the signs of a failure to
    /// start.
    fn resolve_files(
        &self,
        req: &ResolveLanguageInput,
        entry_point: Option<&str>,
        tools: &Tools<'_>,
    ) -> ResolveLanguageOutput {
        let all_files = collect_files(req);
        let (primary, basename) = resolve_primary(self, &all_files, entry_point);
        let others = || {
            all_files
                .iter()
                .filter(move |file| **file != primary && self.compiles(file, req.trusted))
                .map(|file| as_path(file))
        };
        let configured = || {
            tools
                .flags
                .iter()
                .chain(tools.extra_flags)
                .cloned()
                .collect::<Vec<_>>()
        };

        let (command, outputs, run) = match &self.kind {
            Kind::Interpreter {
                min_process_limit,
                before_primary,
            } => {
                let mut command = vec![tools.tool.to_string()];
                command.extend(before_primary.iter().map(|arg| arg.to_string()));
                command.push(primary.to_string());
                return ResolveLanguageOutput {
                    compile: None,
                    run: RunSpec {
                        command,
                        extra_files: all_files.iter().map(|s| s.to_string()).collect(),
                        min_process_limit: *min_process_limit,
                    },
                };
            }
            Kind::Gcc { libs } => {
                let mut command = guard(req, tools);
                command.push(tools.tool.to_string());
                command.extend(configured());
                command.push(as_path(primary));
                command.extend(others());
                command.extend(["-o".to_string(), basename.clone()]);
                command.extend(libs.iter().map(|lib| lib.to_string()));
                (
                    command,
                    vec![OutputSpec::File(basename.clone())],
                    native_run(&basename),
                )
            }
            Kind::Rustc => {
                let mut command = vec![tools.tool.to_string()];
                command.extend(configured());
                command.extend([as_path(primary), "-o".to_string(), basename.clone()]);
                (
                    command,
                    vec![OutputSpec::File(basename.clone())],
                    native_run(&basename),
                )
            }
            Kind::Fpc => {
                let mut command = vec![tools.tool.to_string()];
                command.extend(configured());
                command.extend([format!("-o{basename}"), as_path(primary)]);
                (
                    command,
                    vec![OutputSpec::File(basename.clone())],
                    native_run(&basename),
                )
            }
            Kind::Go => {
                let mut command = vec![
                    ENV.to_string(),
                    format!("GOCACHE={GO_CACHE}"),
                    GO_NO_CGO.to_string(),
                    GO_MAXPROCS.to_string(),
                    tools.tool.to_string(),
                    "build".to_string(),
                ];
                command.extend(configured());
                command.extend(["-o".to_string(), basename.clone(), as_path(primary)]);
                command.extend(others());
                let run = RunSpec {
                    command: vec![ENV.into(), GO_MAXPROCS.into(), format!("./{basename}")],
                    extra_files: vec![],
                    min_process_limit: Some(GO_MIN_PROCESS_LIMIT),
                };
                (command, vec![OutputSpec::File(basename.clone())], run)
            }
            Kind::Javac => {
                let mut command = vec![tools.tool.to_string(), JAVAC_PROCESSORS.to_string()];
                command.extend(configured());
                command.push(as_path(primary));
                command.extend(others());
                let run = jvm_run(
                    tools.runner,
                    req.memory_limit_kb,
                    ["-cp".to_string(), ".".to_string(), basename],
                );
                // javac writes one .class file per class, inner classes included.
                (command, vec![OutputSpec::Glob("*.class".into())], run)
            }
            Kind::Kotlinc => {
                let jar = format!("{basename}.jar");
                let mut command = vec![tools.tool.to_string(), JAVAC_PROCESSORS.to_string()];
                command.extend(configured());
                command.push(as_path(primary));
                command.extend(others());
                command.extend([
                    "-include-runtime".to_string(),
                    "-d".to_string(),
                    jar.clone(),
                ]);
                let run = jvm_run(
                    tools.runner,
                    req.memory_limit_kb,
                    ["-jar".to_string(), jar.clone()],
                );
                (command, vec![OutputSpec::File(jar)], run)
            }
        };

        let compile_floor = match &self.kind {
            Kind::Go => Some(GO_COMPILE_MIN_PROCESS_LIMIT),
            Kind::Javac | Kind::Kotlinc => Some(JAVA_MIN_PROCESS_LIMIT),
            Kind::Gcc { .. } | Kind::Rustc | Kind::Fpc | Kind::Interpreter { .. } => None,
        };

        let mounts = if command.first().map(String::as_str) == Some(SOURCE_GUARD_PATH) {
            vec![MountSpec {
                inside_path: SOURCE_GUARD_PATH.to_string(),
                source: MountSource::PlatformTool {
                    name: SOURCE_GUARD_TOOL.to_string(),
                },
            }]
        } else {
            vec![]
        };

        ResolveLanguageOutput {
            compile: Some(CompileSpec {
                command,
                cache_inputs: all_files.iter().map(|s| s.to_string()).collect(),
                outputs,
                resource_limits: None,
                min_process_limit: compile_floor,
                start_failure: StartFailureSigns::default(),
                mounts,
            }),
            run,
        }
    }
}

/// The source guard's arguments in front of a C or C++ compile, when the
/// sources are a contestant's and the config refuses pragmas: it checks each
/// submitted file, trusts the problem's own files (a grader header) and
/// preprocesses with the configured flags, which follow the compiler.
fn guard(req: &ResolveLanguageInput, tools: &Tools<'_>) -> Vec<String> {
    let Some(policy) = tools.pragmas.guard_policy().filter(|_| !req.trusted) else {
        return vec![];
    };
    let mut args = vec![
        SOURCE_GUARD_PATH.to_string(),
        "--pragmas".to_string(),
        policy.to_string(),
        "--flags".to_string(),
        (tools.flags.len() + tools.extra_flags.len()).to_string(),
    ];
    for file in &req.submitted_files {
        args.extend(["--check".to_string(), as_path(file)]);
    }
    for file in &req.additional_files {
        args.extend(["--trust".to_string(), file.filename.clone()]);
    }
    args.push("--".to_string());
    args
}

/// Source files are passed as `./name`, so a name is always read as a path:
/// `-DNDEBUG` is never a gcc flag and `@opts` is never a javac argfile (an
/// argfile injects options, `-processorpath` included, into a trusted grader
/// compile). Upload validation rejects a leading `-` but not a leading `@`, so
/// this is the guard.
fn as_path(file: &str) -> String {
    format!("./{file}")
}

fn native_run(basename: &str) -> RunSpec {
    RunSpec {
        command: vec![format!("./{basename}")],
        extra_files: vec![],
        min_process_limit: None,
    }
}

fn jvm_run<const N: usize>(runner: &str, memory_limit_kb: u32, target: [String; N]) -> RunSpec {
    let mut command = vec![
        runner.to_string(),
        format!("-XX:ActiveProcessorCount={JAVA_ACTIVE_PROCESSORS}"),
        JAVA_THREAD_STACK.to_string(),
    ];
    command.extend(jvm_heap(memory_limit_kb));
    command.extend(
        JVM_DIAGNOSTICS_TO_STDERR
            .iter()
            .map(|flag| flag.to_string()),
    );
    command.extend(target);
    RunSpec {
        command,
        extra_files: vec![],
        min_process_limit: Some(JAVA_MIN_PROCESS_LIMIT),
    }
}

/// The JVM's heap bounds under a memory limit of `memory_limit_kb`. Nothing in
/// the sandbox tells the JVM its limit, so by default it sizes its heap from
/// the machine's memory, 1/64 of it to start with: on a 64 GB machine that is
/// 1 GB, a third of it young generation, and a program that only makes
/// garbage passes a 256 MB limit before its first collection.
///
/// The heap starts at a quarter of the limit. The JVM collects before it
/// grows it, so garbage alone never reaches the limit.
///
/// It may grow to twice the limit, so the sandbox, not the heap, stops a
/// program that keeps more than the limit alive: Memory Limit Exceeded, where
/// a full heap is an `OutOfMemoryError`, a Runtime Error. A maximum equal to
/// the limit would also refuse an array that fits in it, since one object
/// has to fit in the old generation, two thirds of the heap.
fn jvm_heap(memory_limit_kb: u32) -> [String; 2] {
    let limit = u64::from(memory_limit_kb);
    [
        format!("-Xms{}k", (limit / 4).max(JAVA_MIN_HEAP_KB)),
        format!("-Xmx{}k", (limit * 2).max(2 * JAVA_MIN_HEAP_KB)),
    ]
}

/// The initial heap under a limit too small for the JVM itself, in KB, which
/// needs some 40 MB to start: a heap it accepts, with a maximum of twice that,
/// so the sandbox reports the memory it ran out of.
const JAVA_MIN_HEAP_KB: u64 = 4096;

/// Send the JVM's own diagnostics to stderr. HotSpot prints its warnings
/// (unified logging's default `all=warning:stdout`, such as `[warning][os,thread]
/// Failed to start thread ... pthread_create failed (EAGAIN)`) and its other VM
/// output (`warning()`, `OpenJDK 64-Bit Server VM warning: ...`) to stdout, so a
/// VM that survives a resource warning under load puts a line into the judged
/// output and a correct program is judged Wrong Answer. `-Xlog:disable` drops
/// the default stdout output, `-Xlog:all=warning:stderr` keeps the warnings on
/// stderr, and `-XX:+DisplayVMOutputToStderr` moves the rest of the VM output
/// there. All three are product options since JDK 9.
const JVM_DIAGNOSTICS_TO_STDERR: [&str; 3] = [
    "-Xlog:disable",
    "-Xlog:all=warning:stderr",
    "-XX:+DisplayVMOutputToStderr",
];

/// The sandbox's only environment variable is `PATH`, so a program that needs
/// another one runs through `env`.
const ENV: &str = "/usr/bin/env";

/// `go build` needs a writable build cache; the sandbox's private `/tmp` is.
const GO_CACHE: &str = "/tmp/go-build";

/// A build never runs cgo: a source's C preamble is never handed to a C
/// compiler, whose diagnostics would print text the source chose.
const GO_NO_CGO: &str = "CGO_ENABLED=0";

/// The Go runtime starts one scheduler thread per `GOMAXPROCS`, which defaults
/// to the host's CPU count. One matches the single-core judging model, the way
/// `JAVA_ACTIVE_PROCESSORS` does for the JVM.
const GO_MAXPROCS: &str = "GOMAXPROCS=1";

/// Threads a Go program starts with `GOMAXPROCS=1`: the scheduler thread, the
/// system monitor and a few for blocking syscalls and the garbage collector.
const GO_MIN_PROCESS_LIMIT: u32 = 16;

/// Threads `go build` needs: the `go` command and the `compile`, `asm` and
/// `link` processes it starts are each a Go program with its own runtime
/// threads, all counted against one box. Under load at a cap of 32 the
/// runtime is refused a thread (`newosproc`, errno 11); 128 leaves headroom
/// above the 64 that already compiles every build cleanly.
const GO_COMPILE_MIN_PROCESS_LIMIT: u32 = 128;

/// Node.js makes its stdout non-blocking when it is a pipe (an interactive
/// problem's channel): Node 10 at startup, later versions once the program
/// touches `process.stdout`. A blocking write such as `fs.writeSync(1, ...)`
/// then throws EAGAIN, a runtime error, whenever the channel is full because
/// its reader has not read yet, where every other language waits. This
/// prelude, run with `-e`, makes stdout's writes block, then runs the program
/// as the main module, as `node <program>` does (`require.main === module`,
/// `process.argv[1]` the program's path). A stdout that is a file has no
/// handle to change. stdin is left as the program finds it: Node makes it
/// non-blocking only for a program that reads through `process.stdin`, whose
/// event-driven reads need it so, and blocking reads (`fs.readSync(0, ...)`)
/// of a stdin the program never touched already wait.
const NODE_STDIO_PRELUDE: &str = "(function () { \
var handle = process.stdout._handle; \
if (handle && handle.setBlocking) handle.setBlocking(true); \
})(); \
process.argv[1] = require('path').resolve(process.argv[1]); \
require('module').runMain();";

/// Threads Node.js starts before running a script: the V8 platform workers and
/// the libuv thread pool (four each), the main thread and a signal watcher.
const NODE_MIN_PROCESS_LIMIT: u32 = 16;

/// `javac` and `kotlinc` are JVMs too: `-J<opt>` passes an option to their own
/// VM, so they size their thread pools the way the run step does.
const JAVAC_PROCESSORS: &str = "-J-XX:ActiveProcessorCount=1";

/// Minimum process/thread count the JVM needs to start, for a run and for
/// `javac` and `kotlinc`, which are JVMs too. openjdk spawns a fixed
/// set of helper threads at boot (VM thread, reference handler, finalizer,
/// signal dispatcher) plus GC/JIT worker pools. 64 clears the fixed threads with
/// headroom while staying bounded (memory and time remain capped by the problem's
/// limits via the sandbox cgroup). This is a floor, not the real fix for thread
/// blow-up: see `JAVA_ACTIVE_PROCESSORS`.
const JAVA_MIN_PROCESS_LIMIT: u32 = 64;

/// Number of processors the JVM is told to size its thread pools against, via
/// `-XX:ActiveProcessorCount`. Without this the JVM sizes ParallelGCThreads,
/// JIT compiler threads and the ForkJoinPool common pool to the *host* CPU count,
/// not the sandbox. On a large judge host (e.g. 96 cores) a single default
/// `java` wants ~74 threads (ParallelGCThreads alone is ~63), which overruns the
/// per-box process cap and every run fails with EAGAIN ("unable to create native
/// thread") under load - independent of how much real work the solution does.
/// Pinning the JVM's processor view to a small constant decouples thread count
/// from host size: the VM then needs ~12 threads and comfortably fits the cap.
/// 1 matches the conventional single-core competitive-judge execution model
/// (isolate accounts CPU time, and contest solutions are single-threaded), which
/// also selects SerialGC and a single compiler thread - the minimal, most
/// deterministic footprint. Flag is JDK-version stable (present since JDK 10).
const JAVA_ACTIVE_PROCESSORS: u32 = 1;

/// Stack size of the JVM's threads, `main` included: the launcher runs
/// `main` on a thread of its own, sized by `-Xss`, not by the sandbox's stack
/// limit. The JVM's default of 1 MB overflows at a recursion depth of a few
/// ten thousand, where a C++ solution of the same depth runs; 64 MB is what
/// other judges give Java. Only the pages a program touches are committed,
/// and they count against the problem's memory limit.
const JAVA_THREAD_STACK: &str = "-Xss64m";

/// The primary source file and the basename of what it compiles to.
///
/// Priority: the configured entry point, then the default source filename, then
/// the first file with a matching extension, then the first file. The basename
/// falls back to the default filename's stem (`Main` for Java).
fn resolve_primary<'a>(
    language: &LanguageMeta,
    all_files: &[&'a str],
    entry_point: Option<&str>,
) -> (&'a str, String) {
    let primary = all_files
        .iter()
        .find(|file| entry_point == Some(**file))
        .or_else(|| {
            all_files
                .iter()
                .find(|file| **file == language.default_filename)
        })
        .or_else(|| {
            all_files
                .iter()
                .find(|file| language.has_source_extension(file))
        })
        .or(all_files.first())
        .copied()
        .unwrap_or_default();

    let stem = |file: &'a str| {
        Path::new(file)
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
    };
    let basename = stem(primary)
        .or_else(|| stem(language.default_filename))
        .unwrap_or("solution")
        .to_string();

    (primary, basename)
}

fn collect_files(req: &ResolveLanguageInput) -> Vec<&str> {
    req.submitted_files
        .iter()
        .map(|s| s.as_str())
        .chain(req.additional_files.iter().map(|f| f.filename.as_str()))
        .collect()
}
