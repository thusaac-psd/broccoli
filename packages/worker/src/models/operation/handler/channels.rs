//! The channels of one operation, laid out so that a step reaches only its own.
//!
//! A channel is a FIFO joining two boxes. Each step that produces or consumes
//! one gets a directory of its own, mounted read-only at `/channels`, holding
//! a hard link to each of its channels' FIFOs and nothing else: a program can
//! neither leave a file there for another box nor open a FIFO that is not its
//! step's, and it cannot replace a FIFO, since the directory belongs to the
//! worker. A FIFO on a read-only mount still opens for writing.

use super::super::models::{Channel, IOTarget, Step};
use super::paths::create_fifo;
use anyhow::{Context, Result, anyhow};
use std::collections::HashMap;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use tracing::debug;

/// Which step writes and which reads each channel, by channel name.
#[derive(Debug, Default)]
pub(super) struct ChannelRoles {
    pub producer_of: HashMap<String, String>,
    pub consumer_of: HashMap<String, String>,
}

/// The channel directory of each step that uses a channel.
#[derive(Debug, Default)]
pub(super) struct ChannelDirs(HashMap<String, PathBuf>);

impl ChannelDirs {
    /// Create the FIFOs of `channels` under `root`, a new directory only the
    /// worker enters, and link each into the directory of every step that uses
    /// it: the step's standard streams name it, or `roles` gives the step one
    /// of its ends. The FIFOs open for every user, so each box's own user can.
    pub(super) fn create(
        root: &Path,
        channels: &[Channel],
        tasks: &[Step],
        roles: &ChannelRoles,
    ) -> Result<Self> {
        for (name, step) in roles.producer_of.iter().chain(&roles.consumer_of) {
            if !tasks.iter().any(|task| &task.id == step) {
                return Err(anyhow!(
                    "channel '{name}' names step '{step}', which does not exist"
                ));
            }
        }
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(root)
            .context("Failed to create the channels directory")?;
        for channel in channels {
            let name = &channel.name;
            let fifo = root.join(name);
            create_fifo(&fifo)
                .and_then(|()| set_mode(&fifo, 0o666))
                .with_context(|| format!("mkfifo failed for channel {name}"))?;
            debug!(channel = %name, "Created channel FIFO");
        }
        let mut dirs = HashMap::new();
        for (index, step) in tasks.iter().enumerate() {
            let uses = |name: &String| {
                let end = |role: &HashMap<String, String>| role.get(name) == Some(&step.id);
                let stream =
                    |target: &IOTarget| matches!(target, IOTarget::Pipe { name: n } if n == name);
                end(&roles.producer_of)
                    || end(&roles.consumer_of)
                    || [&step.io.stdin, &step.io.stdout, &step.io.stderr]
                        .into_iter()
                        .any(stream)
            };
            let used: Vec<&String> = channels
                .iter()
                .map(|c| &c.name)
                .filter(|n| uses(n))
                .collect();
            if used.is_empty() {
                continue;
            }
            // A channel name has no dot, so this is never a FIFO's path.
            let dir = root.join(format!("step.{index}"));
            let filled = std::fs::create_dir(&dir)
                .and_then(|()| set_mode(&dir, 0o755))
                .and_then(|()| {
                    used.iter()
                        .try_for_each(|name| std::fs::hard_link(root.join(name), dir.join(name)))
                });
            filled.with_context(|| format!("Failed to give step '{}' its channels", step.id))?;
            dirs.insert(step.id.clone(), dir);
        }
        Ok(Self(dirs))
    }

    /// The directory holding the FIFOs of `step`'s channels, `None` when it
    /// uses no channel.
    pub(super) fn of(&self, step: &str) -> Option<&Path> {
        self.0.get(step).map(PathBuf::as_path)
    }
}

fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(test)]
mod tests {
    use super::*;
    use broccoli_types::types::{IOConfig, RunOptions, StepKind};
    use std::os::unix::fs::{FileTypeExt, MetadataExt};

    fn step(id: &str, io: IOConfig) -> Step {
        Step {
            id: id.to_string(),
            kind: StepKind::default(),
            env_ref: id.to_string(),
            argv: vec![],
            conf: RunOptions::default(),
            io,
            collect: vec![],
            depends_on: vec![],
            cache: None,
            mounts: vec![],
            start_failure: None,
        }
    }

    fn named(name: &str) -> Channel {
        Channel {
            name: name.to_string(),
            ..Channel::default()
        }
    }

    fn entries(dirs: &ChannelDirs, step: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dirs.of(step).unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_step_reaches_only_the_channels_it_uses() {
        let dir = tempfile::tempdir().unwrap();
        let writes_b = IOConfig {
            stdout: IOTarget::Pipe { name: "b".into() },
            ..Default::default()
        };
        let tasks = [
            step("manager", IOConfig::default()),
            step("player0", IOConfig::default()),
            step("player1", writes_b),
            step("compile", IOConfig::default()),
        ];
        let roles = ChannelRoles {
            producer_of: HashMap::from([
                ("a".into(), "player0".into()),
                ("b".into(), "player1".into()),
            ]),
            consumer_of: HashMap::from([
                ("a".into(), "manager".into()),
                ("b".into(), "manager".into()),
            ]),
        };
        let root = dir.path().join("channels");
        let dirs = ChannelDirs::create(&root, &[named("a"), named("b")], &tasks, &roles).unwrap();

        assert_eq!(entries(&dirs, "manager"), ["a", "b"]);
        assert_eq!(entries(&dirs, "player0"), ["a"]);
        assert_eq!(entries(&dirs, "player1"), ["b"]);
        assert!(dirs.of("compile").is_none(), "it uses no channel");

        // Both ends are one FIFO every box's user may open, in a directory
        // none of them may write.
        let end = |step: &str| std::fs::symlink_metadata(dirs.of(step).unwrap().join("a")).unwrap();
        assert!(end("manager").file_type().is_fifo());
        assert_eq!(end("manager").ino(), end("player0").ino());
        assert_eq!(end("player0").mode() & 0o777, 0o666);
        let player = std::fs::metadata(dirs.of("player0").unwrap()).unwrap();
        assert_eq!(player.mode() & 0o777, 0o755);
    }

    #[test]
    fn a_channel_naming_no_step_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let roles = ChannelRoles {
            producer_of: HashMap::from([("a".into(), "ghost".into())]),
            ..Default::default()
        };
        let created = ChannelDirs::create(&dir.path().join("c"), &[named("a")], &[], &roles);
        assert!(created.unwrap_err().to_string().contains("ghost"));
    }
}
