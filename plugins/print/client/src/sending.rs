//! One claimed job on its way to a printer: say it is printing, render it, hand
//! it to the print system. It runs on a thread of its own, so a print system
//! that hangs never keeps the station from checking in.

use anyhow::Result;

use crate::api::{Failure, Job, Report, Status, Upstream};
use crate::config::{Config, PrinterCfg};
use crate::pacing::Claim;
use crate::print::{SendError, Spooler};
use crate::render::{self, DocMeta, RenderConfig};

fn format_when(epoch: Option<f64>) -> String {
    match epoch {
        Some(secs) => {
            let dt = chrono::DateTime::from_timestamp(secs as i64, 0)
                .map(|dt| dt.with_timezone(&chrono::Local))
                .unwrap_or_default();
            dt.format("%m-%d %H:%M").to_string()
        }
        None => String::new(),
    }
}

/// "B10 · Hall B", the seat first because that is what a runner reads.
fn seat_label(job: &Job) -> String {
    let parts: Vec<&str> = [job.seat.as_deref(), job.room.as_deref()]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    parts.join(" \u{b7} ")
}

/// The contest's banner (its Printing settings), else the station's own.
fn banner(cfg: &Config, job: &Job) -> String {
    job.banner
        .as_deref()
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .map(String::from)
        .unwrap_or_else(|| cfg.banner.clone())
}

fn render_job(cfg: &Config, job: &Job) -> Result<render::Rendered> {
    let meta = DocMeta {
        banner: banner(cfg, job),
        problem_label: job.problem_label.clone(),
        who: job
            .display_name
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| job.username.clone()),
        username: job.username.clone(),
        seat: seat_label(job),
        filename: if job.filename.is_empty() {
            "print.txt".to_string()
        } else {
            job.filename.clone()
        },
        when: format_when(job.created_at),
        job_id: job.id,
    };
    render::render(
        &job.source,
        &job.language,
        &meta,
        &RenderConfig {
            font_size: cfg.font_size,
            paper: cfg.paper.clone(),
        },
    )
}

/// The PDF's file, named by ids alone: a contestant's file name may be longer
/// than a file system takes.
fn temp_pdf_path(claim: &Claim) -> std::path::PathBuf {
    let claim_id: String = claim
        .claim_id
        .chars()
        .map(|c| match c {
            c if c.is_ascii_alphanumeric() || c == '-' => c,
            _ => '_',
        })
        .collect();
    std::env::temp_dir().join(format!("broccoli-print-{}-{claim_id}.pdf", claim.job_id))
}

/// What became of a job the station took.
#[derive(Debug, PartialEq, Eq)]
pub enum Sent {
    /// In the printer's system queue as `os_job`: done once it leaves it.
    Queued { os_job: String, pages: u32 },
    /// Printed, as far as a system that names no job can tell.
    Printed { pages: u32 },
    /// The job itself cannot be rendered, on this printer or any other.
    Unprintable(String),
    /// The printer did not take it: another may.
    NotTaken(String),
    /// The printer may have taken it, whole or in part, and may not have.
    MaybePrinted(String),
    /// Never sent, through no fault of the printer.
    NotStarted(String),
    /// The claim is no longer this station's.
    Void,
}

/// Prints `job` on `printer`. `hand_over` is asked right before the print
/// system gets the job, and answers whether it still may.
pub fn send(
    upstream: &dyn Upstream,
    spooler: &dyn Spooler,
    cfg: &Config,
    printer: &PrinterCfg,
    job: &Job,
    claim: &Claim,
    hand_over: &dyn Fn() -> bool,
) -> Sent {
    let printing = Report {
        claim: claim.clone(),
        status: Status::Printing,
        pages: None,
        error: None,
        may_be_printed: false,
    };
    match upstream.report(&printing) {
        Ok(()) => {}
        // Canceled, or taken over: printing it would print it twice.
        Err(Failure::Conflict(_)) => return Sent::Void,
        Err(e) => return Sent::NotStarted(format!("the server did not hear of it: {e}")),
    }

    let rendered = match render_job(cfg, job) {
        Ok(rendered) => rendered,
        Err(e) => return Sent::Unprintable(format!("render error: {e}")),
    };
    let path = temp_pdf_path(claim);
    if let Err(e) = std::fs::write(&path, &rendered.bytes) {
        return Sent::NotTaken(format!("writing {}: {e}", path.display()));
    }
    let pages = rendered.pages as u32;
    let sent = if !hand_over() {
        Sent::Void
    } else {
        match spooler.print(printer, &cfg.paper, &path) {
            Ok(Some(os_job)) => Sent::Queued { os_job, pages },
            Ok(None) => Sent::Printed { pages },
            Err(SendError::NotSent(e)) => Sent::NotTaken(e),
            Err(SendError::MaybePrinted(e)) => Sent::MaybePrinted(e),
        }
    };
    let _ = std::fs::remove_file(&path);
    sent
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> Job {
        Job {
            id: 1,
            username: "u".into(),
            display_name: None,
            problem_label: None,
            language: "text".into(),
            filename: "a.txt".into(),
            source: "x".into(),
            target_printer: None,
            created_at: None,
            room: None,
            seat: None,
            banner: None,
        }
    }

    #[test]
    fn the_pdfs_file_name_fits_whatever_the_contestant_named_theirs() {
        struct Server;
        impl Upstream for Server {
            fn heartbeat(
                &self,
                _: &[crate::health::PrinterHealth],
                _: &[crate::api::Holding],
            ) -> Result<crate::api::Beat, Failure> {
                unreachable!()
            }
            fn fetch_jobs(&self, _: &[&str], _: usize) -> Result<Vec<Job>, Failure> {
                unreachable!()
            }
            fn claim(&self, _: i64, _: &str) -> Result<crate::api::ClaimOutcome, Failure> {
                unreachable!()
            }
            fn report(&self, _: &Report) -> Result<(), Failure> {
                Ok(())
            }
        }
        let dir = crate::state::tests::scratch("long-name");
        let printer = PrinterCfg {
            name: "main".into(),
            os_id: None,
            command: Some(format!("folder:{}", dir.display())),
        };
        let long = Job {
            filename: "\u{9898}".repeat(200),
            ..job()
        };
        let claim = Claim {
            server: "http://judge".into(),
            job_id: 1,
            claim_id: "018f4e0a-7c1e-7b7a-9d39-6a1c2f0b1d11".into(),
        };
        let sent = send(
            &Server,
            &crate::print::SystemSpooler,
            &Config::default(),
            &printer,
            &long,
            &claim,
            &|| true,
        );
        assert!(matches!(sent, Sent::Printed { .. }), "{sent:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_contests_banner_wins_over_the_stations() {
        let cfg = Config {
            banner: "Station banner".into(),
            ..Config::default()
        };
        let mut j = job();
        assert_eq!(banner(&cfg, &j), "Station banner");
        j.banner = Some("  ".into());
        assert_eq!(banner(&cfg, &j), "Station banner");
        j.banner = Some("Regionals 2026".into());
        assert_eq!(banner(&cfg, &j), "Regionals 2026");
    }

    #[test]
    fn seat_label_reads_seat_then_room() {
        let mut j = job();
        assert_eq!(seat_label(&j), "");
        j.room = Some("Hall B".into());
        assert_eq!(seat_label(&j), "Hall B");
        j.seat = Some(" B10 ".into());
        assert_eq!(seat_label(&j), "B10 \u{b7} Hall B");
    }

    #[test]
    fn formats_epoch_to_local_time() {
        let s = format_when(Some(3661.0));
        assert!(s.contains(':'), "expected time with colon, got '{s}'");
        assert!(!s.contains("UTC"), "expected local time, got '{s}'");
        assert_eq!(format_when(None), "");
    }
}
