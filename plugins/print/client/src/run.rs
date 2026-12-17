//! The poll, claim, render, print, report loop across every server and printer.
//! The server's atomic claim serializes concurrent stations, and each printer's
//! pacing (`pacing`) decides when it takes the next job.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};

use crate::api::{ClaimOutcome, Job, ServerClient};
use crate::config::{Config, PrinterCfg};
use crate::health::{self, PrinterHealth};
use crate::pacing::{Pacer, Rotation, Waiting};
use crate::render::{self, DocMeta, RenderConfig};

/// Whether `printer` may take `job`: the server pins a job to a printer by the
/// name a station's heartbeat lists, and claims it onto that printer only.
fn printer_matches(printer: &PrinterCfg, job: &Job) -> bool {
    job.target_printer
        .as_deref()
        .is_none_or(|target| target == printer.name)
}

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

fn temp_pdf_path(job: &Job) -> std::path::PathBuf {
    let safe: String = job
        .filename
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    std::env::temp_dir().join(format!("broccoli-print-{}-{}.pdf", job.id, safe))
}

/// What became of a job the station took.
enum Sent {
    /// In the printer's system queue as `os_job`, reported `printing`; it is
    /// done once it leaves the queue.
    Queued { os_job: String, pages: u32 },
    /// Reported finished (done or failed), or no longer the station's.
    Finished,
}

fn process_job(client: &ServerClient, cfg: &Config, printer: &PrinterCfg, job: &Job) -> Sent {
    println!(
        "  ▶ job #{} ({}, {}) → printer '{}'",
        job.id, job.username, job.filename, printer.name
    );
    // A refused `printing` report means the job is no longer this station's
    // (canceled, or claimed by another station after the lease), so printing it
    // would print it twice or print a canceled job.
    if let Err(e) = client.report(job.id, "printing", None, None) {
        eprintln!("    ✗ not printing #{}: {e}", job.id);
        return Sent::Finished;
    }

    let rendered = match render_job(cfg, job) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("    ✗ render failed: {e}");
            report(
                client,
                job.id,
                "failed",
                None,
                Some(&format!("render error: {e}")),
            );
            return Sent::Finished;
        }
    };

    let path = temp_pdf_path(job);
    if let Err(e) = std::fs::write(&path, &rendered.bytes) {
        eprintln!("    ✗ could not write temp PDF: {e}");
        report(client, job.id, "failed", None, Some("temp file error"));
        return Sent::Finished;
    }

    let pages = rendered.pages as u32;
    let sent = match crate::print::print_pdf(printer, &path) {
        Ok(Some(os_job)) => {
            println!("    → queued as {os_job} ({pages} page(s))");
            Sent::Queued { os_job, pages }
        }
        Ok(None) => {
            println!("    ✓ printed ({pages} page(s))");
            report(client, job.id, "done", Some(pages), None);
            Sent::Finished
        }
        Err(e) => {
            eprintln!("    ✗ print failed: {e}");
            report(client, job.id, "failed", Some(pages), Some(&e.to_string()));
            Sent::Finished
        }
    };
    let _ = std::fs::remove_file(&path);
    sent
}

/// Report a finished job, logging a refusal: the server keeps the job's
/// state, so a lost report needs an operator's attention.
fn report(client: &ServerClient, id: i64, status: &str, pages: Option<u32>, error: Option<&str>) {
    if let Err(e) = client.report(id, status, pages, error) {
        eprintln!("    ! report '{status}' for #{id} was not accepted: {e}");
    }
}

/// Reads every printer, settles what its reading says (jobs printed, jobs to
/// hand back), and answers each printer's health for the heartbeat.
fn observe_printers(
    clients: &[ServerClient],
    cfg: &Config,
    pacers: &mut [Pacer],
    now: Instant,
) -> Vec<PrinterHealth> {
    cfg.printers
        .iter()
        .zip(pacers.iter_mut())
        .map(|(printer, pacer)| {
            let was_out = matches!(pacer.rotation, Rotation::Out { .. });
            let actions = pacer.observe(&health::probe(printer), now);
            for w in actions.printed {
                println!("  ✓ job #{} printed on '{}'", w.job_id, printer.name);
                report(&clients[w.server], w.job_id, "done", Some(w.pages), None);
            }
            match &pacer.rotation {
                Rotation::Out { reason, .. } if !was_out => {
                    eprintln!("  ! printer '{}' out of rotation: {reason}", printer.name);
                }
                Rotation::Cooling { .. } if was_out => {
                    println!(
                        "  ✓ printer '{}' ready again; resting {}s before new work",
                        printer.name, cfg.cooldown_secs
                    );
                }
                _ => {}
            }
            for (w, reason) in actions.returned {
                let client = &clients[w.server];
                match crate::print::cancel_os_job(&w.os_job) {
                    Ok(()) => {
                        println!(
                            "  ↩ job #{} handed back from '{}' for another printer",
                            w.job_id, printer.name
                        );
                        let why = format!("printer '{}' in trouble: {reason}", printer.name);
                        report(client, w.job_id, "returned", None, Some(&why));
                    }
                    // Still in the printer's queue: it may yet print, so a
                    // second copy is staff's call.
                    Err(e) => {
                        eprintln!(
                            "  ✗ could not take job #{} off '{}': {e}",
                            w.job_id, printer.name
                        );
                        let why = format!(
                            "printer '{}' in trouble ({reason}) and the job could not be \
                             taken off its queue: check the printer before reprinting",
                            printer.name
                        );
                        report(client, w.job_id, "failed", Some(w.pages), Some(&why));
                    }
                }
            }
            PrinterHealth {
                name: printer.name.clone(),
                state: pacer.state,
                reason: pacer.reason.clone(),
                os_queue: pacer.os_queue,
            }
        })
        .collect()
}

fn tick(clients: &[ServerClient], cfg: &Config, pacers: &mut [Pacer], now: Instant) {
    let health = observe_printers(clients, cfg, pacers, now);
    // Each printer takes at most one new job a tick, from the first server
    // that has one for it; the least busy printer picks first.
    let mut free: Vec<usize> = (0..cfg.printers.len())
        .filter(|&i| pacers[i].takes_work())
        .collect();
    free.sort_by_key(|&i| pacers[i].load());

    for (server, client) in clients.iter().enumerate() {
        if let Err(e) = client.heartbeat(&health, 0).map(drop) {
            eprintln!("  ! heartbeat to {} failed: {e}", client.label);
        }
        if free.is_empty() {
            continue;
        }
        let limit = (cfg.printers.len() * 3).max(4);
        let jobs = match client.fetch_jobs(limit) {
            Ok(j) => j,
            Err(e) => {
                eprintln!("  ! fetch from {} failed: {e}", client.label);
                continue;
            }
        };
        let mut claims: Vec<(usize, Job)> = Vec::new();
        let mut handled: HashSet<i64> = HashSet::new();
        free.retain(|&i| {
            let printer = &cfg.printers[i];
            for job in &jobs {
                if handled.contains(&job.id) || !printer_matches(printer, job) {
                    continue;
                }
                match client.claim(job.id, &printer.name) {
                    Ok(ClaimOutcome::Claimed) => {
                        handled.insert(job.id);
                        claims.push((i, job.clone()));
                        return false;
                    }
                    Ok(ClaimOutcome::Taken) => {
                        handled.insert(job.id);
                    }
                    Err(e) => eprintln!("  ! claim #{} failed: {e}", job.id),
                }
            }
            true
        });

        // Render and send every claimed job in parallel, one thread per
        // printer.
        let handles: Vec<_> = claims
            .into_iter()
            .map(|(i, job)| {
                let cfg = cfg.clone();
                let client = client.clone();
                let printer = cfg.printers[i].clone();
                std::thread::spawn(move || (i, job.id, process_job(&client, &cfg, &printer, &job)))
            })
            .collect();
        for handle in handles {
            let Ok((i, job_id, sent)) = handle.join() else {
                continue;
            };
            if let Sent::Queued { os_job, pages } = sent {
                pacers[i].sent(
                    Waiting {
                        server,
                        job_id,
                        os_job,
                        pages,
                    },
                    Instant::now(),
                );
            }
        }
    }
}

fn sleep_interruptible(secs: u64, running: &AtomicBool) {
    // Deterministic jitter keeps many stations from polling in lockstep.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let base_ms = secs.max(1) * 1000;
    let jitter = (nanos as u64 % (base_ms / 3 + 1)) as i64 - (base_ms / 6) as i64;
    let total_ms = (base_ms as i64 + jitter).max(250) as u64;

    let mut slept = 0;
    while slept < total_ms && running.load(Ordering::Relaxed) {
        let step = (total_ms - slept).min(200);
        std::thread::sleep(Duration::from_millis(step));
        slept += step;
    }
}

pub fn run(cfg: &Config, once: bool) -> Result<()> {
    if cfg.servers.is_empty() {
        bail!("no [[server]] configured — run `print-client setup` first");
    }
    if cfg.printers.is_empty() {
        bail!("no [[printer]] configured — run `print-client setup` first");
    }

    let running = Arc::new(AtomicBool::new(true));
    {
        let r = running.clone();
        let _ = ctrlc::set_handler(move || {
            eprintln!("\nshutting down…");
            r.store(false, Ordering::Relaxed);
        });
    }

    if cfg.max_pages.is_some() {
        eprintln!(
            "note: max_pages in the config file is no longer used; the contest's \
             Printing > Max pages setting is checked when a job is sent"
        );
    }

    let clients: Vec<ServerClient> = cfg.servers.iter().map(ServerClient::new).collect();
    let cooldown = Duration::from_secs(cfg.cooldown_secs);
    let mut pacers: Vec<Pacer> = cfg
        .printers
        .iter()
        .map(|_| Pacer::new(Instant::now(), cooldown))
        .collect();

    println!(
        "print-client: serving {} printer(s) across {} server(s){}",
        cfg.printers.len(),
        clients.len(),
        if once { " (single pass)" } else { "" }
    );

    loop {
        tick(&clients, cfg, &mut pacers, Instant::now());
        if once || !running.load(Ordering::Relaxed) {
            break;
        }
        sleep_interruptible(cfg.poll_interval_secs, &running);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(target: Option<&str>) -> Job {
        Job {
            id: 1,
            username: "u".into(),
            display_name: None,
            problem_label: None,
            language: "text".into(),
            filename: "a.txt".into(),
            source: "x".into(),
            target_printer: target.map(String::from),
            created_at: None,
            room: None,
            seat: None,
            banner: None,
        }
    }

    #[test]
    fn the_contests_banner_wins_over_the_stations() {
        let cfg = Config {
            banner: "Station banner".into(),
            ..Config::default()
        };
        let mut j = job(None);
        assert_eq!(banner(&cfg, &j), "Station banner");
        j.banner = Some("  ".into());
        assert_eq!(banner(&cfg, &j), "Station banner");
        j.banner = Some("Regionals 2026".into());
        assert_eq!(banner(&cfg, &j), "Regionals 2026");
    }

    #[test]
    fn seat_label_reads_seat_then_room() {
        let mut j = job(None);
        assert_eq!(seat_label(&j), "");
        j.room = Some("Hall B".into());
        assert_eq!(seat_label(&j), "Hall B");
        j.seat = Some(" B10 ".into());
        assert_eq!(seat_label(&j), "B10 \u{b7} Hall B");
    }

    fn printer(name: &str, os_id: Option<&str>) -> PrinterCfg {
        PrinterCfg {
            name: name.into(),
            os_id: os_id.map(String::from),
            command: None,
        }
    }

    #[test]
    fn untargeted_jobs_match_any_printer() {
        assert!(printer_matches(&printer("main", None), &job(None)));
    }

    #[test]
    fn a_pinned_job_matches_only_the_printer_of_its_name() {
        let main = printer("main", Some("HP_1"));
        assert!(printer_matches(&main, &job(Some("main"))));
        assert!(!printer_matches(&main, &job(Some("HP_1"))));
        assert!(!printer_matches(&main, &job(Some("other"))));
    }

    #[test]
    fn formats_epoch_to_local_time() {
        let s = format_when(Some(3661.0));
        assert!(s.contains(':'), "expected time with colon, got '{s}'");
        assert!(!s.contains("UTC"), "expected local time, got '{s}'");
        assert_eq!(format_when(None), "");
    }
}
