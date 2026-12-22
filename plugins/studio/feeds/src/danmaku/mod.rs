//! Bilibili danmaku for studio: viewers' chat in a live room, read through
//! the live open platform as a developer app, sent to the contest's studio
//! inbox for the director to pick from. Nothing goes on air from here: the
//! inbox only stores what arrived, and a signed-in director puts one on
//! air. [`open`] calls the platform's HTTP API, [`wire`] reads its long
//! connection, [`run`] keeps both up and posts what arrives.
//!
//! The app's keys, the streamer's 身份码, the inbox token and the broadcast
//! key live in one file only its owner reads ([`Secrets`]), never in a
//! command line or a log.

pub mod open;
pub mod run;
pub mod wire;

#[cfg(test)]
mod mock_platform_tests;

use std::path::Path;

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};

/// Everything the agent signs in with, as its secrets file holds it.
#[derive(Clone, Serialize, Deserialize)]
pub struct Secrets {
    /// The developer app's id on the live open platform.
    pub app_id: i64,
    /// The developer's access key id and secret, which sign each call.
    pub access_key_id: String,
    pub access_key_secret: String,
    /// The streamer's 身份码, which names the live room.
    pub code: String,
    /// The studio inbox token from the broadcast setup page: it only posts
    /// danmaku and the agent's state.
    pub inbox_token: String,
    /// A broadcast key of the contest, for the heartbeat and issues
    /// Operations watches.
    pub broadcast_key: String,
}

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Secrets")
            .field("app_id", &self.app_id)
            .finish_non_exhaustive()
    }
}

impl Secrets {
    /// The secrets in `path`, refused while anyone but its owner may read
    /// it.
    pub fn read(path: &Path) -> anyhow::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(path)
                .with_context(|| format!("reading {}", path.display()))?
                .permissions()
                .mode();
            if mode & 0o077 != 0 {
                bail!(
                    "{} can be read by other users (mode {:o}); run `chmod 600 {}`",
                    path.display(),
                    mode & 0o777,
                    path.display()
                );
            }
        }
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        // The parse error could quote a secret, so it is not passed on.
        let secrets: Self = toml::from_str(&text).map_err(|e| {
            anyhow::anyhow!(
                "{} is not a danmaku secrets file ({}); write it again with `danmaku init`, then run `danmaku install`",
                path.display(),
                e.message()
            )
        })?;
        secrets.check()?;
        Ok(secrets)
    }

    /// Writes the secrets to `path`, readable by its owner only.
    pub fn write(&self, path: &Path) -> anyhow::Result<()> {
        self.check()?;
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let text = toml::to_string(self).context("writing the secrets")?;
        crate::clics::accounts::write_private(path, text.as_bytes())
    }

    fn check(&self) -> anyhow::Result<()> {
        let empty = [
            ("access key id", &self.access_key_id),
            ("access key secret", &self.access_key_secret),
            ("身份码", &self.code),
            ("inbox token", &self.inbox_token),
            ("broadcast key", &self.broadcast_key),
        ]
        .into_iter()
        .find(|(_, value)| value.trim().is_empty());
        if let Some((what, _)) = empty {
            bail!("the {what} is empty");
        }
        if self.app_id <= 0 {
            bail!("the app id is not a positive number");
        }
        Ok(())
    }

    pub fn app(&self) -> open::App {
        open::App {
            app_id: self.app_id,
            access_key_id: self.access_key_id.trim().to_string(),
            access_key_secret: self.access_key_secret.trim().to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secrets() -> Secrets {
        Secrets {
            app_id: 42,
            access_key_id: "id".into(),
            access_key_secret: "shh".into(),
            code: "CODE".into(),
            inbox_token: "inbox".into(),
            broadcast_key: "key".into(),
        }
    }

    #[test]
    fn the_secrets_file_is_its_owners_alone_and_reads_back() {
        let dir = std::env::temp_dir().join(format!("danmaku-secrets-{}", std::process::id()));
        let path = dir.join("danmaku.toml");
        secrets().write(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            let refused = Secrets::read(&path).unwrap_err().to_string();
            assert!(refused.contains("chmod 600"), "{refused}");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let read = Secrets::read(&path).unwrap();
        assert_eq!((read.app_id, read.code.as_str()), (42, "CODE"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_secret_never_shows_in_debug_output() {
        let shown = format!("{:?}", secrets());
        assert!(!shown.contains("shh") && !shown.contains("CODE") && !shown.contains("inbox"));
    }
}
