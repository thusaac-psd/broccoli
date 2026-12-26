use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct DlqConfig {
    #[serde(default = "default_dlq_max_retries")]
    pub max_retries: u8,
    #[serde(default = "default_dlq_base_delay_ms")]
    pub base_delay_ms: u64,
    #[serde(default = "default_dlq_max_delay_ms")]
    pub max_delay_ms: u64,
    #[serde(default = "default_dlq_stuck_job_timeout_secs")]
    pub stuck_job_timeout_secs: u64,
    #[serde(default = "default_dlq_stuck_job_scan_interval_secs")]
    pub stuck_job_scan_interval_secs: u64,
    #[serde(default = "default_dlq_retry_cleanup_interval_secs")]
    pub retry_cleanup_interval_secs: u64,
    #[serde(default = "default_dlq_retry_max_age_secs")]
    pub retry_max_age_secs: u64,
    /// How long work a server judges may make no progress before the server
    /// stops refreshing its lease, so the work is taken back once the lease
    /// lapses: no operation of it started or finished, and it waits for no
    /// worker, permit or fan-out slot. Work that progresses or waits its turn
    /// is never taken back, however long ago it was claimed. Well above the
    /// longest single operation, below the 6h `stuck_job_timeout_secs` net.
    /// `0` disables.
    #[serde(default = "default_dlq_max_idle_secs")]
    pub max_idle_secs: u64,
}

impl DlqConfig {
    /// [`Self::max_idle_secs`], `None` when disabled.
    pub fn max_idle(&self) -> Option<std::time::Duration> {
        (self.max_idle_secs != 0).then(|| std::time::Duration::from_secs(self.max_idle_secs))
    }
}

fn default_dlq_max_retries() -> u8 {
    3
}
fn default_dlq_base_delay_ms() -> u64 {
    1000
}
fn default_dlq_max_delay_ms() -> u64 {
    60_000
}
fn default_dlq_stuck_job_timeout_secs() -> u64 {
    21_600
}
fn default_dlq_stuck_job_scan_interval_secs() -> u64 {
    60
}
fn default_dlq_retry_cleanup_interval_secs() -> u64 {
    300
}
fn default_dlq_retry_max_age_secs() -> u64 {
    7200
}
fn default_dlq_max_idle_secs() -> u64 {
    3600
}

impl Default for DlqConfig {
    fn default() -> Self {
        Self {
            max_retries: default_dlq_max_retries(),
            base_delay_ms: default_dlq_base_delay_ms(),
            max_delay_ms: default_dlq_max_delay_ms(),
            stuck_job_timeout_secs: default_dlq_stuck_job_timeout_secs(),
            stuck_job_scan_interval_secs: default_dlq_stuck_job_scan_interval_secs(),
            retry_cleanup_interval_secs: default_dlq_retry_cleanup_interval_secs(),
            retry_max_age_secs: default_dlq_retry_max_age_secs(),
            max_idle_secs: default_dlq_max_idle_secs(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct MqAppConfig {
    /// Required: there is no default Redis to connect to. Empty until set;
    /// loading the configuration refuses it empty (see [`require_nonempty`]).
    #[serde(default)]
    pub url: String,
    /// Prefix of every message queue key: the shared operation stream itself,
    /// and `<name>:worker:<id>`, `<name>:reply:<id>`, `<name>:dlq` (see the
    /// `mq` crate).
    #[serde(default = "default_operation_queue_name")]
    pub operation_queue_name: String,
    #[serde(default)]
    pub dlq: DlqConfig,
}

// `pub` so the worker's config builder uses the same default.
pub fn default_operation_queue_name() -> String {
    "operation_tasks".into()
}

impl Default for MqAppConfig {
    fn default() -> Self {
        Self {
            url: String::new(),
            operation_queue_name: default_operation_queue_name(),
            dlq: DlqConfig::default(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct OtlpConfig {
    #[serde(default = "default_otlp_endpoint")]
    pub endpoint: String,
    #[serde(default = "default_otlp_service_name")]
    pub service_name: String,
}

fn default_otlp_endpoint() -> String {
    String::new()
}
fn default_otlp_service_name() -> String {
    "broccoli".into()
}

impl Default for OtlpConfig {
    fn default() -> Self {
        Self {
            endpoint: default_otlp_endpoint(),
            service_name: default_otlp_service_name(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct ObservabilityConfig {
    /// `json`, `pretty`, or `auto` (the default): `pretty` on a terminal,
    /// `json` otherwise (a container or a service manager's log).
    #[serde(default = "default_log_format")]
    pub log_format: String,
    #[serde(default = "default_log_filter")]
    pub log_filter: String,
    #[serde(default)]
    pub otlp: OtlpConfig,
}

fn default_log_format() -> String {
    "auto".into()
}

impl ObservabilityConfig {
    /// Whether logs are written as JSON, resolving `auto` against stdout.
    pub fn json_logs(&self) -> bool {
        match self.log_format.to_ascii_lowercase().as_str() {
            "json" => true,
            "pretty" => false,
            _ => !std::io::IsTerminal::is_terminal(&std::io::stdout()),
        }
    }
}
fn default_log_filter() -> String {
    "info".into()
}

impl Default for ObservabilityConfig {
    fn default() -> Self {
        Self {
            log_format: default_log_format(),
            log_filter: default_log_filter(),
            otlp: OtlpConfig::default(),
        }
    }
}

/// Deserializes `T` from `built` (the config file, environment and defaults)
/// and returns the dotted paths of the settings `T` did not read, leaving out
/// those under `sibling`: the sections and keys another Broccoli binary reads
/// from a config file it shares with this one. What `T` reads comes from its
/// own fields, so a new field is known the moment it exists, and a typo is
/// still reported.
pub fn deserialize_noting_ignored<T: serde::de::DeserializeOwned>(
    built: ::config::Config,
    sibling: &[&str],
) -> Result<(T, Vec<String>), ::config::ConfigError> {
    let mut ignored = std::collections::BTreeSet::new();
    let value = serde_ignored::deserialize(built, |path| {
        ignored.insert(path.to_string());
    })?;
    let unknown = ignored
        .into_iter()
        .filter(|path| {
            !sibling.iter().any(|s| {
                path == s
                    || path
                        .strip_prefix(s)
                        .is_some_and(|rest| rest.starts_with('.'))
            })
        })
        .collect();
    Ok((value, unknown))
}

/// The variable that names the config file, without its extension.
pub const CONFIG_FILE_ENV: &str = "BROCCOLI_CONFIG";

/// The config file read when [`CONFIG_FILE_ENV`] is unset, relative to the
/// working directory, without its extension.
pub const DEFAULT_CONFIG_FILE: &str = "config/config";

/// The config file source of every Broccoli binary (see [`config_file_for`]).
pub fn config_file() -> ::config::File<::config::FileSourceFile, ::config::FileFormat> {
    config_file_for(std::env::var(CONFIG_FILE_ENV).ok())
}

/// The config file source for `named`, the value of [`CONFIG_FILE_ENV`]: the
/// file it names, which must exist, or else [`DEFAULT_CONFIG_FILE`] when that
/// exists. Every binary resolves its file this one way, so a server and a
/// worker given the same environment read the same file.
pub fn config_file_for(
    named: Option<String>,
) -> ::config::File<::config::FileSourceFile, ::config::FileFormat> {
    match named.filter(|path| !path.trim().is_empty()) {
        Some(path) => ::config::File::with_name(&path).required(true),
        None => ::config::File::with_name(DEFAULT_CONFIG_FILE).required(false),
    }
}

/// The environment prefix of every setting: `a.b` is `BROCCOLI__A__B`.
pub const ENV_PREFIX: &str = "BROCCOLI";

/// The environment source of every Broccoli binary's settings.
pub fn environment() -> ::config::Environment {
    ::config::Environment::with_prefix(ENV_PREFIX)
        .separator("__")
        .try_parsing(true)
}

/// The variables among `names` that are shaped like a setting but miss the
/// double underscore after the prefix (`BROCCOLI_WORKER__TOOLS__DIR`), which
/// [`environment`] would otherwise skip without a word. Variables without a
/// `__` (`BROCCOLI_CONFIG`, the deployment scripts' own) are not settings.
pub fn misnamed_env_settings(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let single = format!("{ENV_PREFIX}_");
    let double = format!("{ENV_PREFIX}__");
    let mut out: Vec<String> = names
        .into_iter()
        .filter(|name| {
            name.starts_with(&single) && !name.starts_with(&double) && name.contains("__")
        })
        .collect();
    out.sort();
    out
}

/// Logs one warning per variable [`misnamed_env_settings`] finds in this
/// process's environment.
pub fn warn_misnamed_env_settings() {
    let names = std::env::vars_os().filter_map(|(name, _)| name.into_string().ok());
    for name in misnamed_env_settings(names) {
        let meant = format!("{ENV_PREFIX}_{}", &name[ENV_PREFIX.len()..]);
        tracing::warn!(
            env = %name,
            meant = %meant,
            "Ignoring an environment variable shaped like a setting: settings take two underscores after the prefix"
        );
    }
}

/// Fails with a message naming `key` and its environment variable when the
/// required setting `value` is empty.
pub fn require_nonempty(key: &str, value: &str) -> Result<(), ::config::ConfigError> {
    if value.trim().is_empty() {
        return Err(::config::ConfigError::Message(format!(
            "{key} is required: set it in the config file or as {}",
            env_name(key)
        )));
    }
    Ok(())
}

/// The environment variable of setting `key`: `a.b` is `BROCCOLI__A__B`.
fn env_name(key: &str) -> String {
    format!("{ENV_PREFIX}__{}", key.replace('.', "__").to_uppercase())
}

/// Where a setting came from: the environment overrides the config file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingSource {
    /// This environment variable.
    Env(String),
    /// The config file (see [`config_file`]), which is the only other source.
    File,
}

/// The source of setting `key` among the environment variables `env_names`:
/// the variable that names it (setting `a.b` is `BROCCOLI__A__B`, in any
/// case), else the config file.
pub fn setting_source(key: &str, env_names: impl IntoIterator<Item = String>) -> SettingSource {
    let wanted = env_name(key);
    env_names
        .into_iter()
        .find(|name| name.eq_ignore_ascii_case(&wanted))
        .map_or(SettingSource::File, SettingSource::Env)
}

/// The config file this process reads, as [`config_file`] resolves it, for
/// messages: the file [`CONFIG_FILE_ENV`] names, else [`DEFAULT_CONFIG_FILE`],
/// with the extension of the file found there.
fn config_file_shown() -> String {
    let stem = std::env::var(CONFIG_FILE_ENV)
        .ok()
        .filter(|path| !path.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_CONFIG_FILE.to_string());
    ["toml", "json", "yaml", "yml", "ini", "ron", "json5"]
        .iter()
        .map(|ext| format!("{stem}.{ext}"))
        .find(|path| std::path::Path::new(path).is_file())
        .unwrap_or(stem)
}

/// Logs one warning per setting the binary does not read (see
/// [`deserialize_noting_ignored`]): a removed key, or a typo, named with the
/// source it came from (see [`setting_source`]).
pub fn warn_unknown_keys(keys: &[String]) {
    let env_names: Vec<String> = std::env::vars_os()
        .filter_map(|(name, _)| name.into_string().ok())
        .collect();
    for key in keys {
        match setting_source(key, env_names.iter().cloned()) {
            SettingSource::Env(env) => tracing::warn!(
                key,
                env,
                "Ignoring an unknown configuration key; it may have been removed or misspelled"
            ),
            SettingSource::File => tracing::warn!(
                key,
                config_file = %config_file_shown(),
                "Ignoring an unknown configuration key; it may have been removed or misspelled"
            ),
        }
    }
}

#[cfg(test)]
mod config_file_tests {
    use super::*;

    fn build(
        source: ::config::File<::config::FileSourceFile, ::config::FileFormat>,
    ) -> Result<::config::Config, ::config::ConfigError> {
        ::config::Config::builder().add_source(source).build()
    }

    #[test]
    fn a_named_config_file_is_read() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("node.toml"),
            "[server]\nid = \"from-file\"\n",
        )
        .unwrap();
        let named = dir.path().join("node").to_string_lossy().into_owned();
        let config = build(config_file_for(Some(named))).unwrap();
        assert_eq!(config.get_string("server.id").unwrap(), "from-file");
    }

    #[test]
    fn a_named_config_file_that_is_missing_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let named = dir.path().join("absent").to_string_lossy().into_owned();
        assert!(build(config_file_for(Some(named))).is_err());
    }

    #[test]
    fn without_a_name_the_default_file_is_optional() {
        assert!(build(config_file_for(None)).is_ok());
        assert!(build(config_file_for(Some(String::new()))).is_ok());
    }
}

#[cfg(test)]
mod unknown_key_tests {
    use super::*;

    #[test]
    fn a_setting_with_one_underscore_after_the_prefix_is_reported() {
        let names = [
            "BROCCOLI_WORKER__TOOLS__DIR",
            "BROCCOLI__WORKER__TOOLS__DIR",
            "BROCCOLI_CONFIG",
            "BROCCOLI_DB_USER",
            "PATH",
        ]
        .map(String::from);
        assert_eq!(
            misnamed_env_settings(names),
            ["BROCCOLI_WORKER__TOOLS__DIR"]
        );
    }

    #[test]
    fn an_unknown_key_names_the_source_it_came_from() {
        let env = || ["PATH", "broccoli__server__port"].map(String::from);
        assert_eq!(
            setting_source("server.prot", env()),
            SettingSource::File,
            "a key no variable names came from the config file"
        );
        assert_eq!(
            setting_source("server.port", env()),
            SettingSource::Env("broccoli__server__port".into())
        );
    }

    #[test]
    fn the_environment_source_reads_double_underscore_settings() {
        #[derive(serde::Deserialize)]
        struct Worker {
            tools: Tools,
        }
        #[derive(serde::Deserialize)]
        struct Tools {
            dir: String,
        }
        #[derive(serde::Deserialize)]
        struct App {
            worker: Worker,
        }
        let env = [(
            "BROCCOLI__WORKER__TOOLS__DIR".to_string(),
            "/x/tools".to_string(),
        )]
        .into_iter()
        .collect();
        let app: App = ::config::Config::builder()
            .add_source(environment().source(Some(env)))
            .build()
            .unwrap()
            .try_deserialize()
            .unwrap();
        assert_eq!(app.worker.tools.dir, "/x/tools");
    }

    #[derive(Debug, serde::Deserialize)]
    struct Binary {
        #[serde(default)]
        mq: MqAppConfig,
        #[serde(default)]
        own: Own,
    }

    /// Stands for a section the binary gained after this test was written.
    #[derive(Debug, Default, serde::Deserialize)]
    struct Own {
        #[serde(default)]
        newly_added: u32,
    }

    fn read(settings: &[(&str, &str)]) -> (Binary, Vec<String>) {
        let mut builder = ::config::Config::builder();
        for (key, value) in settings {
            builder = builder.set_override(*key, *value).unwrap();
        }
        deserialize_noting_ignored(builder.build().unwrap(), &["sibling", "mq.sibling_only"])
            .unwrap()
    }

    #[test]
    fn a_typo_warns_and_a_sibling_setting_does_not() {
        let (config, unknown) = read(&[
            ("mq.url", "redis://infra:6379"),
            ("mq.dlq.max_retires", "7"),
            ("clock.max_skew_ms", "0"),
            ("sibling.port", "3000"),
            ("sibling.cors.max_age", "60"),
            ("mq.sibling_only", "x"),
        ]);
        assert_eq!(config.mq.url, "redis://infra:6379");
        assert_eq!(
            unknown,
            vec!["clock".to_string(), "mq.dlq.max_retires".to_string()]
        );
    }

    #[test]
    fn a_field_the_type_has_is_read_with_no_other_edit() {
        let (config, unknown) = read(&[("own.newly_added", "5")]);
        assert_eq!(config.own.newly_added, 5);
        assert!(unknown.is_empty(), "{unknown:?}");
    }

    #[test]
    fn an_unset_required_setting_names_the_key_and_its_variable() {
        let (config, _) = read(&[]);
        assert!(require_nonempty("mq.url", &config.mq.url).is_err());
        let err = require_nonempty("mq.url", " ").unwrap_err();
        assert_eq!(
            err.to_string(),
            "mq.url is required: set it in the config file or as BROCCOLI__MQ__URL"
        );
    }
}
