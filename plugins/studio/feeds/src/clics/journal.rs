//! The event feed's log: every change to the export, numbered, kept on disk
//! so tokens and ids survive a restart and a tool that reconnects with
//! `since_token` gets what it missed.
//!
//! Each reading's export is compared with the objects as the log leaves
//! them; an object that is new or changed is one event, one that is gone is
//! a deletion (`data: null`). Events are appended to `events.ndjson`, one
//! JSON line each, and replayed at start. A last line with no newline is a
//! write cut short by a crash: it is dropped and the file cut back to the
//! last whole line. Any other line that does not read is an error.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use anyhow::Context;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tracing::warn;

use super::model::{COLLECTIONS, Export, Milestones};

/// One change, as the event feed sends it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: Option<String>,
    /// The object as it now is; `null` for a deletion.
    pub data: Value,
    pub token: String,
}

/// Where an object lives: its endpoint and, in a collection, its id.
type Key = (String, Option<String>);

/// The log of one view (frozen or full) of one contest.
pub struct Journal {
    dir: PathBuf,
    file: File,
    events: Vec<Event>,
    objects: BTreeMap<Key, Value>,
    milestones: Milestones,
}

const EVENTS: &str = "events.ndjson";
const MILESTONES: &str = "milestones.json";

impl Journal {
    /// The log kept in `dir`, read back from what is there.
    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        super::accounts::private_dir(dir)?;
        let path = dir.join(EVENTS);
        let events = read_events(&path)?;
        let file =
            super::accounts::open_private(&path, OpenOptions::new().create(true).append(true))?;
        let mut objects = BTreeMap::new();
        for event in &events {
            let key = (event.kind.clone(), event.id.clone());
            if event.data.is_null() {
                objects.remove(&key);
            } else {
                objects.insert(key, event.data.clone());
            }
        }
        let milestones_path = dir.join(MILESTONES);
        let milestones = match std::fs::read(&milestones_path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .with_context(|| format!("reading {}", milestones_path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Milestones::default(),
            Err(e) => {
                return Err(e).with_context(|| format!("reading {}", milestones_path.display()));
            }
        };
        Ok(Self {
            dir: dir.to_owned(),
            file,
            events,
            objects,
            milestones,
        })
    }

    pub fn milestones(&self) -> &Milestones {
        &self.milestones
    }

    /// Keeps `milestones`, written whole before it counts.
    pub fn keep_milestones(&mut self, milestones: Milestones) -> anyhow::Result<()> {
        if milestones == self.milestones {
            return Ok(());
        }
        let path = self.dir.join(MILESTONES);
        let staged = self.dir.join(format!("{MILESTONES}.new"));
        super::accounts::write_private(&staged, &serde_json::to_vec(&milestones)?)?;
        std::fs::rename(&staged, &path).with_context(|| format!("writing {}", path.display()))?;
        self.milestones = milestones;
        Ok(())
    }

    /// The token of the last event, if any.
    pub fn last_token(&self) -> Option<&str> {
        self.events.last().map(|e| e.token.as_str())
    }

    /// Every event, oldest first.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// The events after the one `token` names, or `None` when no event
    /// has that token.
    pub fn since(&self, token: &str) -> Option<&[Event]> {
        let at = self.events.iter().position(|e| e.token == token)?;
        Some(&self.events[at + 1..])
    }

    /// Records what changed from the log's objects to `export`, and returns
    /// how many events that made.
    pub fn record(&mut self, export: &Export) -> anyhow::Result<usize> {
        let mut next: BTreeMap<Key, Value> = BTreeMap::new();
        next.insert(("contest".into(), None), export.contest.clone());
        next.insert(("state".into(), None), export.state.clone());
        for kind in COLLECTIONS {
            if let Some(objects) = export.collections.get(kind) {
                for (id, value) in objects {
                    next.insert((kind.to_owned(), Some(id.clone())), value.clone());
                }
            }
        }
        let mut changes: Vec<(Key, Value)> = Vec::new();
        // In the order a client needs them: what is referred to first.
        let order = |kind: &str| {
            ["contest", "state"]
                .iter()
                .chain(COLLECTIONS.iter())
                .position(|k| *k == kind)
                .unwrap_or(usize::MAX)
        };
        for (key, value) in &next {
            if self.objects.get(key) != Some(value) {
                changes.push((key.clone(), value.clone()));
            }
        }
        for key in self.objects.keys() {
            if !next.contains_key(key) {
                changes.push((key.clone(), Value::Null));
            }
        }
        // Deletions go last, what refers to another object before what it
        // refers to, so nothing still refers to what they remove.
        changes.sort_by_key(|((kind, _), data)| {
            let place = order(kind);
            if data.is_null() {
                (true, usize::MAX - place)
            } else {
                (false, place)
            }
        });
        let mut lines = String::new();
        let mut made = Vec::with_capacity(changes.len());
        let mut token = self
            .events
            .last()
            .map(|e| e.token.parse::<u64>())
            .transpose()
            .context("an event token is not a number")?
            .unwrap_or(0);
        for ((kind, id), data) in changes {
            token += 1;
            let event = Event {
                kind,
                id,
                data,
                token: token.to_string(),
            };
            lines.push_str(&serde_json::to_string(&event)?);
            lines.push('\n');
            made.push(event);
        }
        if made.is_empty() {
            return Ok(0);
        }
        // One write, then the disk: a crash keeps whole events or cuts the
        // last one short, which `open` drops.
        self.file
            .write_all(lines.as_bytes())
            .and_then(|()| self.file.sync_data())
            .context("writing the event log")?;
        self.objects = next;
        let count = made.len();
        self.events.extend(made);
        Ok(count)
    }
}

fn read_events(path: &Path) -> anyhow::Result<Vec<Event>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let mut reader = BufReader::new(file);
    let mut events = Vec::new();
    let mut whole: u64 = 0;
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader
            .read_line(&mut line)
            .with_context(|| format!("reading {}", path.display()))?;
        if read == 0 {
            break;
        }
        if !line.ends_with('\n') {
            warn!("{} ends in an event cut short; dropping it", path.display());
            OpenOptions::new()
                .write(true)
                .open(path)
                .and_then(|f| f.set_len(whole))
                .with_context(|| format!("cutting {} back", path.display()))?;
            break;
        }
        let event: Event = serde_json::from_str(&line).with_context(|| {
            format!(
                "{} line {} is not an event",
                path.display(),
                events.len() + 1
            )
        })?;
        events.push(event);
        whole += read as u64;
    }
    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clics::model::Collections;
    use serde_json::json;

    fn export(submissions: &[(&str, &str)]) -> Export {
        let mut collections = Collections::new();
        collections.insert(
            "teams",
            [("1".to_owned(), json!({"id": "1", "name": "Team 1"}))].into(),
        );
        collections.insert(
            "submissions",
            submissions
                .iter()
                .map(|(id, time)| {
                    (
                        (*id).to_owned(),
                        json!({"id": id, "team_id": "1", "contest_time": time}),
                    )
                })
                .collect(),
        );
        Export {
            contest: json!({"id": "4", "name": "Finals"}),
            state: json!({"started": null}),
            collections,
            scoreboard: json!({}),
            access: json!({}),
        }
    }

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "broccoli-clics-journal-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn only_what_changed_is_an_event_and_what_is_referred_to_comes_first() {
        let dir = dir("changes");
        let mut log = Journal::open(&dir).unwrap();
        assert_eq!(log.record(&export(&[("7", "0:01:00.000")])).unwrap(), 4);
        let kinds: Vec<&str> = log.events().iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(kinds, ["contest", "state", "teams", "submissions"]);
        assert_eq!(log.record(&export(&[("7", "0:01:00.000")])).unwrap(), 0);
        assert_eq!(log.record(&export(&[("8", "0:02:00.000")])).unwrap(), 2);
        let tail = log.since("4").unwrap();
        assert_eq!(tail[0].id.as_deref(), Some("8"));
        assert_eq!(tail[1].id.as_deref(), Some("7"));
        assert_eq!(tail[1].data, Value::Null);
        assert_eq!(log.last_token(), Some("6"));
        assert!(log.since("99").is_none());
        // A team that goes takes its submissions with it, before it goes.
        let mut none = export(&[]);
        none.collections.clear();
        assert_eq!(log.record(&none).unwrap(), 2);
        let gone: Vec<&str> = log
            .since("6")
            .unwrap()
            .iter()
            .map(|e| e.kind.as_str())
            .collect();
        assert_eq!(gone, ["submissions", "teams"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The full view's log holds every result the freeze hides: only the
    /// bridge's own user may read it, also when an earlier run left its
    /// directory and files open to others.
    #[cfg(unix)]
    #[test]
    fn the_log_is_closed_to_other_users() {
        use std::os::unix::fs::PermissionsExt;
        let dir = dir("private");
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join(EVENTS), "").unwrap();
        std::fs::set_permissions(dir.join(EVENTS), std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::write(dir.join(format!("{MILESTONES}.new")), "").unwrap();
        std::fs::set_permissions(
            dir.join(format!("{MILESTONES}.new")),
            std::fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        let mut log = Journal::open(&dir).unwrap();
        log.record(&export(&[("7", "0:01:00.000")])).unwrap();
        log.keep_milestones(Milestones {
            started_ms: Some(5),
            ..Milestones::default()
        })
        .unwrap();
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&dir.join(EVENTS)), 0o600);
        assert_eq!(mode(&dir.join(MILESTONES)), 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tokens_and_objects_survive_a_restart() {
        let dir = dir("restart");
        {
            let mut log = Journal::open(&dir).unwrap();
            log.record(&export(&[("7", "0:01:00.000")])).unwrap();
            let m = Milestones {
                started_ms: Some(5),
                ..Milestones::default()
            };
            log.keep_milestones(m).unwrap();
        }
        let mut log = Journal::open(&dir).unwrap();
        assert_eq!(log.last_token(), Some("4"));
        assert_eq!(log.milestones().started_ms, Some(5));
        // Nothing changed while it was down: no event repeats.
        assert_eq!(log.record(&export(&[("7", "0:01:00.000")])).unwrap(), 0);
        assert_eq!(log.since("2").unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_event_cut_short_by_a_crash_is_dropped_and_a_bad_one_is_an_error() {
        let dir = dir("torn");
        {
            let mut log = Journal::open(&dir).unwrap();
            log.record(&export(&[("7", "0:01:00.000")])).unwrap();
        }
        let path = dir.join(EVENTS);
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b"{\"type\":\"subm").unwrap();
        drop(file);
        let mut log = Journal::open(&dir).unwrap();
        assert_eq!(log.events().len(), 4);
        log.record(&export(&[("8", "0:02:00.000")])).unwrap();
        drop(log);
        let log = Journal::open(&dir).unwrap();
        assert_eq!(log.last_token(), Some("6"));
        drop(log);
        std::fs::write(&path, "not json\n").unwrap();
        let err = Journal::open(&dir).err().unwrap();
        assert!(err.to_string().contains("line 1"), "{err:#}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
