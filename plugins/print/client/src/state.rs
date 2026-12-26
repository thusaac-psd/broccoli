//! What the station holds, saved beside its config so a restart forgets
//! nothing: the jobs in the printers' queues, the ones on their way there and
//! the reports no server has taken yet. Without it a job that prints across a
//! restart stays `printing` for the server, and staff print it twice.

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::api::Report;
use crate::pacing::{Claim, Waiting};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    /// Claimed and not yet in a printer's queue.
    pub taken: Vec<SavedTaken>,
    /// In the queue of the printer the config names `printer`.
    pub queued: Vec<SavedJob>,
    pub reports: Vec<Report>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTaken {
    pub claim: Claim,
    /// Set just before the job goes to its printer: from then on it may be on
    /// paper whether or not the station hears what became of it.
    pub handed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedJob {
    pub printer: String,
    pub job: Waiting,
}

/// The state file, written whole whenever what it holds changes.
pub struct Store {
    path: PathBuf,
    written: Option<Saved>,
    failing: bool,
}

impl Store {
    /// The state file of the station run from `config`.
    pub fn beside(config: &Path) -> Self {
        Self {
            path: config.with_extension("state.json"),
            written: None,
            failing: false,
        }
    }

    /// What the last run left. A file that does not read is moved aside, since
    /// the queue must still be printed; its jobs are staff's to check.
    pub fn load(&mut self) -> Saved {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Saved::default(),
            Err(e) => return self.set_aside(&e.to_string()),
        };
        match serde_json::from_str(&text) {
            Ok(saved) => saved,
            Err(e) => self.set_aside(&e.to_string()),
        }
    }

    fn set_aside(&self, why: &str) -> Saved {
        let aside = self.path.with_extension("json.unreadable");
        eprintln!(
            "  ! {} cannot be read ({why}). Jobs sent before this start are not followed: check \
             the ones shown as printing. The file is moved to {}",
            self.path.display(),
            aside.display()
        );
        let _ = std::fs::rename(&self.path, &aside);
        Saved::default()
    }

    /// Records that the job of `claim` is about to go to its printer.
    pub fn hand_over(&mut self, claim: &Claim) {
        let mut saved = self.written.clone().unwrap_or_default();
        saved.taken.retain(|taken| taken.claim != *claim);
        saved.taken.push(SavedTaken {
            claim: claim.clone(),
            handed: true,
        });
        self.save(saved);
    }

    /// Writes `saved` if it differs from the file. A failure is said once: the
    /// station prints on, and only a restart would forget.
    pub fn save(&mut self, saved: Saved) {
        if self.written.as_ref() == Some(&saved) {
            return;
        }
        match write_atomically(&self.path, &saved) {
            Ok(()) => {
                self.written = Some(saved);
                self.failing = false;
            }
            Err(e) => {
                if !self.failing {
                    eprintln!("  ! jobs in progress are not saved: {e:#}");
                }
                self.failing = true;
            }
        }
    }
}

/// Replaces `path` in one step, so a crash leaves the old file or the new one.
fn write_atomically(path: &Path, saved: &Saved) -> Result<()> {
    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(saved)?;
    let mut file =
        std::fs::File::create(&tmp).with_context(|| format!("writing {}", tmp.display()))?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::api::Status;

    /// A directory of its own for one test.
    pub(crate) fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("print-client-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn claim(job_id: i64) -> Claim {
        Claim {
            server: "http://judge".into(),
            job_id,
            claim_id: format!("c{job_id}"),
        }
    }

    #[test]
    fn a_restart_reads_what_the_last_run_saved() {
        let dir = scratch("saved");
        let config = dir.join("print-client.toml");
        let saved = Saved {
            taken: vec![SavedTaken {
                claim: claim(1),
                handed: true,
            }],
            queued: vec![SavedJob {
                printer: "main".into(),
                job: Waiting {
                    claim: claim(2),
                    os_job: "HP-2".into(),
                    pages: 3,
                    void: false,
                },
            }],
            reports: vec![Report {
                claim: claim(3),
                status: Status::Done,
                pages: Some(1),
                error: None,
                may_be_printed: false,
            }],
        };
        assert_eq!(Store::beside(&config).load(), Saved::default());
        Store::beside(&config).save(saved.clone());
        assert_eq!(Store::beside(&config).load(), saved);
        assert!(dir.join("print-client.state.json").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_file_that_does_not_read_is_kept_aside() {
        let dir = scratch("unreadable");
        let config = dir.join("print-client.toml");
        std::fs::write(dir.join("print-client.state.json"), "{ half").unwrap();
        assert_eq!(Store::beside(&config).load(), Saved::default());
        let aside = dir.join("print-client.state.json.unreadable");
        assert_eq!(std::fs::read_to_string(aside).unwrap(), "{ half");
        std::fs::remove_dir_all(&dir).ok();
    }
}
