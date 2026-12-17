//! `print-client.toml`. One station drives many printers across many servers.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

fn default_poll() -> u64 {
    3
}
fn default_paper() -> String {
    "A4".to_string()
}
fn default_font_size() -> f32 {
    9.0
}
fn default_cooldown() -> u64 {
    60
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerCfg {
    pub url: String,
    pub token: String,
    /// The contest whose Printing section lists this token. None for a token
    /// listed in the plugin's deployment-wide settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contest: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrinterCfg {
    /// The name the station's heartbeat lists, and a job pinned to this
    /// printer names.
    pub name: String,
    /// CUPS or Windows queue name. Empty means the system default.
    #[serde(default)]
    pub os_id: Option<String>,
    /// `lp -d {printer} {file}`, or `folder:/path` to write a PDF instead.
    #[serde(default)]
    pub command: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_poll")]
    pub poll_interval_secs: u64,
    /// No longer read: the contest's Printing > Max pages setting is the one
    /// page limit, checked when a job is sent. A station that refused a job
    /// the server had accepted failed it after the contestant had waited for
    /// it and spent a print on it. Kept so older config files still load, and
    /// so `run` can say it is ignored.
    #[serde(default, skip_serializing)]
    pub max_pages: Option<u32>,
    #[serde(default = "default_paper")]
    pub paper: String,
    #[serde(default = "default_font_size")]
    pub font_size: f32,
    #[serde(default)]
    pub banner: String,
    /// How long a printer rests after it recovers from trouble (a jam, no
    /// paper, offline, stuck) before it takes work again. A healthy printer
    /// never rests.
    #[serde(default = "default_cooldown")]
    pub cooldown_secs: u64,
    #[serde(rename = "server", default)]
    pub servers: Vec<ServerCfg>,
    #[serde(rename = "printer", default)]
    pub printers: Vec<PrinterCfg>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            poll_interval_secs: default_poll(),
            max_pages: None,
            paper: default_paper(),
            font_size: default_font_size(),
            banner: String::new(),
            cooldown_secs: default_cooldown(),
            servers: Vec::new(),
            printers: Vec::new(),
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading config {}", path.display()))?;
        let cfg: Config =
            toml::from_str(&text).with_context(|| format!("parsing config {}", path.display()))?;
        Ok(cfg)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self).context("serializing config")?;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).ok();
            }
        }
        std::fs::write(path, text).with_context(|| format!("writing config {}", path.display()))?;
        Ok(())
    }
}

/// `PRINT_CLIENT_CONFIG` overrides the default of `./print-client.toml`.
pub fn default_config_path() -> PathBuf {
    if let Ok(env) = std::env::var("PRINT_CLIENT_CONFIG") {
        return PathBuf::from(env);
    }
    PathBuf::from("print-client.toml")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_toml() {
        let cfg = Config {
            poll_interval_secs: 5,
            max_pages: None,
            paper: "Letter".into(),
            font_size: 10.0,
            banner: "Regionals".into(),
            cooldown_secs: 60,
            servers: vec![ServerCfg {
                url: "http://judge.local:3000".into(),
                token: "tok".into(),
                contest: Some(7),
            }],
            printers: vec![PrinterCfg {
                name: "main".into(),
                os_id: Some("HP_1".into()),
                command: None,
            }],
        };
        let text = toml::to_string_pretty(&cfg).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.servers.len(), 1);
        assert_eq!(back.servers[0].contest, Some(7));
        assert_eq!(back.printers[0].name, "main");
        assert_eq!(back.poll_interval_secs, 5);
    }

    #[test]
    fn applies_defaults_for_missing_fields() {
        let text = r#"
            [[server]]
            url = "http://x"
            token = "t"
            [[printer]]
            name = "p"
        "#;
        let cfg: Config = toml::from_str(text).unwrap();
        assert_eq!(cfg.poll_interval_secs, 3);
        assert_eq!(cfg.max_pages, None);
        assert_eq!(cfg.paper, "A4");
        assert_eq!(cfg.font_size, 9.0);
    }

    /// A file `setup` wrote before the station stopped checking pages still
    /// loads, and saving it again drops the stale limit.
    #[test]
    fn an_older_files_page_limit_loads_and_is_not_written_back() {
        let text = r#"
            max_pages = 10
            [[printer]]
            name = "p"
        "#;
        let cfg: Config = toml::from_str(text).unwrap();
        assert_eq!(cfg.max_pages, Some(10));
        let saved = toml::to_string_pretty(&cfg).unwrap();
        assert!(!saved.contains("max_pages"), "{saved}");
    }
}
