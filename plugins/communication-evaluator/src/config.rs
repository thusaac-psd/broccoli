use std::collections::HashSet;

use broccoli_server_sdk::evaluator::SandboxConfig;
use broccoli_server_sdk::types::{
    ConfigValidateInput, ConfigValidateOutput, ConfigViolation, EvaluationTimeoutBudget,
    ResourceLimits, RunSpec,
};
use serde::Deserialize;

/// A single manager source file entry (filename + content hash).
#[derive(Debug, Clone, Deserialize)]
pub struct ManagerSourceEntry {
    pub filename: String,
    pub hash: String,
}

/// Per-problem communication config: the `communication` config namespace.
/// Its defaults and bounds (`num_processes` from 1 to 10, for one) live in the
/// namespace's schema in `plugin.toml`; the host fills the defaults in, so
/// every field is present here.
#[derive(Debug, Clone, Deserialize)]
pub struct CommConfig {
    pub num_processes: u32,
    pub communication_mode: CommunicationMode,
    pub manager_language: String,
    /// Manager source files. Each entry maps a filename to a blob hash.
    /// The first entry is the primary source file used for language resolution.
    pub manager_sources: Vec<ManagerSourceEntry>,
    pub manager_time_limit_s: f64,
    pub manager_memory_limit_kb: u32,
    pub manager_protocol: ManagerProtocolSetting,
}

/// The `manager_protocol` setting.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ManagerProtocolSetting {
    /// What the problem's type is named for: an `interactive` problem runs a
    /// testlib interactor, a `communication` problem a CMS manager. A testlib
    /// interactor run as a CMS manager waits for its contestant as its
    /// contestant waits for it, and every submission runs out of time.
    ByType,
    Cms,
    Testlib,
}

impl ManagerProtocolSetting {
    /// The protocol of a problem whose type stands for `of_type`.
    pub fn resolve(self, of_type: ManagerProtocol) -> ManagerProtocol {
        match self {
            Self::ByType => of_type,
            Self::Cms => ManagerProtocol::Cms,
            Self::Testlib => ManagerProtocol::Testlib,
        }
    }
}

/// How the manager talks to the contestants and says its verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagerProtocol {
    /// CMS: the manager reads the test on stdin, gets each contestant's two
    /// FIFOs as arguments, and prints the score (0 to 1) as the first line of
    /// stdout and a message on stderr.
    Cms,
    /// A Codeforces-style testlib interactor (`registerInteraction`): run as
    /// `interactor input.txt tout.txt answer.txt`, without the last argument
    /// for a test that has no expected output, it talks to the one contestant
    /// on its own stdin and stdout and says its verdict by testlib's exit
    /// code.
    Testlib,
}

impl CommConfig {
    /// What keeps a problem from being judged until its setter fixes it: no
    /// manager to run. It is a config issue, since the setter uploads the
    /// manager when they will; judging the problem meanwhile fails as the
    /// problem's own fault.
    ///
    /// A check of the config does not know the problem's type, so a manager
    /// whose protocol follows it is checked again when it judges
    /// ([`Self::one_contestant`]).
    pub fn unjudgeable(&self) -> Option<ConfigViolation> {
        self.manager_sources.is_empty().then(|| {
            ConfigViolation::new(
                "manager_sources",
                "the problem has no manager source to run: upload the manager",
            )
            .key("communication-evaluator.config.noManager")
        })
    }

    /// A testlib interactor's standard input and output serve one contestant,
    /// so a problem that runs one with more cannot be judged.
    pub fn one_contestant(&self, protocol: ManagerProtocol) -> Option<ConfigViolation> {
        (protocol == ManagerProtocol::Testlib && self.num_processes != 1).then(|| {
            ConfigViolation::new(
                "num_processes",
                "a testlib interactor talks to exactly one contestant",
            )
            .key("communication-evaluator.config.testlibOneProcess")
        })
    }

    /// What the `communication` namespace refuses beyond its schema: two
    /// manager sources with one filename, of which the sandbox would keep
    /// only one.
    pub fn violations(&self) -> Vec<ConfigViolation> {
        let mut seen = HashSet::new();
        let one_contestant =
            self.one_contestant(self.manager_protocol.resolve(ManagerProtocol::Cms));
        let filenames = self
            .manager_sources
            .iter()
            .enumerate()
            .filter(|(_, source)| !seen.insert(source.filename.as_str()))
            .map(|(i, source)| {
                ConfigViolation::new(
                    format!("manager_sources[{i}].filename"),
                    format!(
                        "another manager source is already named '{}'",
                        source.filename
                    ),
                )
                .key("communication-evaluator.config.managerFilenameTaken")
                .param("filename", source.filename.as_str())
            });
        one_contestant.into_iter().chain(filenames).collect()
    }
}

/// The `communication` namespace's answer to a validate call: a config it
/// cannot read is refused as a whole with why; otherwise it refuses what is
/// wrong whatever the data ([`CommConfig::violations`]) and lists as issues
/// what keeps the problem from being judged until its setter fixes it: no
/// manager ([`CommConfig::unjudgeable`]), or a manager language
/// `manager_resolves` says does not resolve.
pub fn validate(
    input: &ConfigValidateInput,
    manager_resolves: impl FnOnce(&CommConfig) -> Result<(), String>,
) -> ConfigValidateOutput {
    let mut issues = Vec::new();
    let mut output = input.check(|config: CommConfig| {
        issues = match config.unjudgeable() {
            Some(issue) => vec![issue],
            None => manager_resolves(&config)
                .err()
                .map(|why| {
                    ConfigViolation::new("manager_language", why)
                        .key("communication-evaluator.config.managerLanguageUnresolved")
                        .param("language", config.manager_language.as_str())
                })
                .into_iter()
                .collect(),
        };
        config.violations()
    });
    output.issues = issues;
    output
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The configs with nothing stored: the schema's defaults.
    pub(crate) fn default_sandbox() -> SandboxConfig {
        SandboxConfig::load(&broccoli_server_sdk::Host::mock()).unwrap()
    }

    pub(crate) fn default_comm() -> CommConfig {
        broccoli_server_sdk::Host::mock()
            .config
            .get_problem(1, "communication")
            .and_then(|c| c.parse())
            .unwrap()
    }

    fn source(filename: &str) -> ManagerSourceEntry {
        ManagerSourceEntry {
            filename: filename.into(),
            hash: "h".into(),
        }
    }

    fn validate_input(config: serde_json::Value) -> ConfigValidateInput {
        serde_json::from_value(serde_json::json!({
            "namespace": "communication",
            "scope": "problem",
            "contest_id": null,
            "problem_id": 1,
            "config": config,
        }))
        .unwrap()
    }

    /// A config the plugin cannot read is refused as a whole with why,
    /// never a failed call; one it reads is checked by its rules.
    #[test]
    fn a_config_it_cannot_read_is_refused_with_why() {
        let mut unreadable = broccoli_server_sdk::Host::mock()
            .config
            .get_problem(1, "communication")
            .unwrap()
            .config;
        unreadable["num_processes"] = serde_json::json!("two");

        let output = validate(&validate_input(unreadable), |_| Ok(()));

        assert_eq!(output.errors.len(), 1, "{output:?}");
        assert_eq!(output.errors[0].path, "");
        assert!(output.issues.is_empty(), "{output:?}");

        let defaults = broccoli_server_sdk::Host::mock()
            .config
            .get_problem(1, "communication")
            .unwrap()
            .config;
        let output = validate(&validate_input(defaults), |_| Ok(()));
        assert_eq!(output.errors, []);
        let issues: Vec<_> = output.issues.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(issues, ["manager_sources"], "no manager is uploaded yet");
    }

    #[test]
    fn manager_sources_sharing_a_filename_are_refused() {
        let config = CommConfig {
            manager_sources: vec![source("manager.cpp"), source("a.h"), source("manager.cpp")],
            ..default_comm()
        };
        let paths: Vec<_> = config.violations().into_iter().map(|v| v.path).collect();
        assert_eq!(paths, ["manager_sources[2].filename"]);
        let distinct = CommConfig {
            manager_sources: vec![source("manager.cpp"), source("a.h")],
            ..default_comm()
        };
        assert_eq!(distinct.violations(), []);
    }

    /// A problem with no manager cannot be judged: the setter sees it among
    /// the problem's config issues before anyone submits, and judging reads
    /// the same rule.
    #[test]
    fn a_problem_without_a_manager_cannot_be_judged() {
        let none = CommConfig {
            manager_sources: vec![],
            ..default_comm()
        };
        let issue = none.unjudgeable().expect("no manager");
        assert_eq!(issue.path, "manager_sources");
        assert_eq!(
            issue.key.as_deref(),
            Some("communication-evaluator.config.noManager")
        );
        let one = CommConfig {
            manager_sources: vec![source("manager.cpp")],
            ..default_comm()
        };
        assert!(one.unjudgeable().is_none());
    }

    #[test]
    fn a_testlib_interactor_serves_exactly_one_contestant() {
        let two = CommConfig {
            num_processes: 2,
            manager_protocol: ManagerProtocolSetting::Testlib,
            ..default_comm()
        };
        let paths: Vec<_> = two.violations().into_iter().map(|v| v.path).collect();
        assert_eq!(paths, ["num_processes"]);
        let one = CommConfig {
            num_processes: 1,
            ..two.clone()
        };
        assert_eq!(one.violations(), []);
        let cms = CommConfig {
            manager_protocol: ManagerProtocolSetting::Cms,
            ..two
        };
        assert_eq!(cms.violations(), []);
    }

    /// With nothing stored the type decides, so choosing Interactive for a
    /// testlib interactor is enough.
    #[test]
    fn an_unset_protocol_follows_the_problem_type() {
        let default = default_comm().manager_protocol;
        for of_type in [ManagerProtocol::Cms, ManagerProtocol::Testlib] {
            assert_eq!(default.resolve(of_type), of_type);
            assert_eq!(
                ManagerProtocolSetting::Cms.resolve(of_type),
                ManagerProtocol::Cms
            );
            assert_eq!(
                ManagerProtocolSetting::Testlib.resolve(of_type),
                ManagerProtocol::Testlib
            );
        }
        let two = CommConfig {
            num_processes: 2,
            ..default_comm()
        };
        assert_eq!(two.violations(), [], "the type may stand for CMS");
        assert!(two.one_contestant(ManagerProtocol::Testlib).is_some());
        assert!(two.one_contestant(ManagerProtocol::Cms).is_none());
    }

    #[test]
    fn result_timeout_accounts_for_compile_run_and_manager_budget() {
        let config = SandboxConfig {
            compile_time_limit_s: 120.0,
            compile_wall_time_multiplier: 3.0,
            exec_wall_time_multiplier: 5.0,
            ..default_sandbox()
        };
        let without_manager = result_timeout_ms(&config, 300_000, 3, 0.0);
        assert!(without_manager > config.result_timeout_ms);
        assert!(result_timeout_ms(&config, 300_000, 3, 120.0) > without_manager);
    }

    /// A manager waits on its contestants, so it must never run out of wall
    /// time before they do: a contestant that idles until its own wall limit
    /// would otherwise make the manager time out, a failure of the problem's
    /// that a submission caused.
    #[test]
    fn the_manager_outlives_every_contestant_however_long_their_time_limit() {
        let sandbox = default_sandbox();
        let manager = RunSpec {
            command: vec!["./manager".into()],
            extra_files: vec![],
            min_process_limit: None,
        };
        let comm = default_comm();
        for time_limit_s in [0.5, 2.0, 60.0] {
            let contestant = sandbox.run_limits(&manager, time_limit_s, 262144);
            let limits = manager_limits(&sandbox, &manager, &comm, &contestant);
            let contestant_wall =
                contestant.wall_time_limit.unwrap() + contestant.extra_time.unwrap_or(0.0);
            assert!(
                limits.wall_time_limit.unwrap() > contestant_wall,
                "{time_limit_s}s: {limits:?} against {contestant:?}"
            );
            // The host waits for the case at least that long.
            let waits_s = result_timeout_ms(
                &sandbox,
                (time_limit_s * 1000.0) as i32,
                0,
                comm.manager_time_limit_s,
            ) as f64
                / 1000.0;
            assert!(
                waits_s >= limits.wall_time_limit.unwrap(),
                "{time_limit_s}s"
            );
        }
    }

    #[test]
    fn the_manager_gets_two_fifos_per_contestant_and_its_languages_floor() {
        let comm = CommConfig {
            num_processes: 40,
            ..default_comm()
        };
        let manager = RunSpec {
            command: vec!["java".into(), "Manager".into()],
            extra_files: vec![],
            min_process_limit: Some(64),
        };
        let sandbox = default_sandbox();
        let contestant = sandbox.run_limits(&manager, 1.0, 262144);
        let limits = manager_limits(&sandbox, &manager, &comm, &contestant);
        assert_eq!(limits.open_files_limit, Some(88));
        assert_eq!(limits.process_limit, Some(64));
        assert_eq!(limits.time_limit, Some(comm.manager_time_limit_s));
        assert_eq!(limits.memory_limit, Some(comm.manager_memory_limit_kb));
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CommunicationMode {
    Redirect,
    FifoArgs,
}

/// How much longer than its longest-running contestant the manager may run,
/// to read what a contestant that ran out of time left and give its verdict.
const MANAGER_WALL_MARGIN_S: f64 = 5.0;

/// The limits the manager runs under: a run of the manager's language with
/// the manager's own time and memory, and file descriptors for its 2 FIFOs
/// per contestant beside its standard and input files, however low the
/// namespace's cap.
pub fn manager_limits(
    sandbox: &SandboxConfig,
    manager: &RunSpec,
    comm: &CommConfig,
    contestant: &ResourceLimits,
) -> ResourceLimits {
    let fds = 2 * comm.num_processes + 8;
    let mut limits = sandbox.run_limits(
        manager,
        comm.manager_time_limit_s,
        comm.manager_memory_limit_kb,
    );
    // The manager waits on its contestants, so it outlives the longest any of
    // them may run: an idle contestant runs out of time before its manager.
    let contestant_wall =
        contestant.wall_time_limit.unwrap_or(0.0) + contestant.extra_time.unwrap_or(0.0);
    limits.wall_time_limit = Some(
        limits
            .wall_time_limit
            .unwrap_or(0.0)
            .max(contestant_wall + MANAGER_WALL_MARGIN_S),
    );
    limits.open_files_limit = Some(sandbox.exec_open_files_limit.max(fds).max(64));
    limits
}

/// How long a case may take: the compiles, one contestant run and the
/// manager's run.
pub fn result_timeout_ms(
    sandbox: &SandboxConfig,
    time_limit_ms: i32,
    compile_units: u32,
    manager_time_limit_s: f64,
) -> u64 {
    EvaluationTimeoutBudget {
        manager_time_limit_s,
        manager_wall_time_multiplier: sandbox.exec_wall_time_multiplier,
        manager_extra_time_s: sandbox.exec_extra_time_s + MANAGER_WALL_MARGIN_S,
        ..sandbox.timeout_budget(time_limit_ms, compile_units)
    }
    .timeout_ms()
}
