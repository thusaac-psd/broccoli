//! The poll, claim, render, print, report loop across every server and printer.
//! The server's atomic claim serializes concurrent stations.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Result, bail};

use crate::api::{ClaimOutcome, Job, ServerClient};
use crate::config::{Config, PrinterCfg};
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

fn process_job(client: &ServerClient, cfg: &Config, printer: &PrinterCfg, job: &Job) {
    println!(
        "  ▶ job #{} ({}, {}) → printer '{}'",
        job.id, job.username, job.filename, printer.name
    );
    // A refused `printing` report means the job is no longer this station's
    // (canceled, or claimed by another station after the lease), so printing it
    // would print it twice or print a canceled job.
    if let Err(e) = client.report(job.id, "printing", None, None) {
        eprintln!("    ✗ not printing #{}: {e}", job.id);
        return;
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
            return;
        }
    };

    let path = temp_pdf_path(job);
    if let Err(e) = std::fs::write(&path, &rendered.bytes) {
        eprintln!("    ✗ could not write temp PDF: {e}");
        report(client, job.id, "failed", None, Some("temp file error"));
        return;
    }

    match crate::print::print_pdf(printer, &path) {
        Ok(()) => {
            println!("    ✓ printed ({} page(s))", rendered.pages);
            report(client, job.id, "done", Some(rendered.pages as u32), None);
        }
        Err(e) => {
            eprintln!("    ✗ print failed: {e}");
            report(
                client,
                job.id,
                "failed",
                Some(rendered.pages as u32),
                Some(&e.to_string()),
            );
        }
    }
    let _ = std::fs::remove_file(&path);
}

/// Report a finished job, logging a refusal: the server keeps the job's
/// state, so a lost report needs an operator's attention.
fn report(client: &ServerClient, id: i64, status: &str, pages: Option<u32>, error: Option<&str>) {
    if let Err(e) = client.report(id, status, pages, error) {
        eprintln!("    ! report '{status}' for #{id} was not accepted: {e}");
    }
}

fn tick_server(client: &ServerClient, cfg: &Config, printer_names: &[String]) {
    if let Err(e) = client.heartbeat(printer_names, 0).map(drop) {
        eprintln!("  ! heartbeat to {} failed: {e}", client.label);
    }

    let limit = (cfg.printers.len() * 3).max(4);
    let jobs = match client.fetch_jobs(limit) {
        Ok(j) => j,
        Err(e) => {
            eprintln!("  ! fetch from {} failed: {e}", client.label);
            return;
        }
    };
    if jobs.is_empty() {
        return;
    }

    // Claim one job per printer first, since claims are just quick HTTP calls.
    let mut claims: Vec<(PrinterCfg, Job)> = Vec::new();
    let mut handled: HashSet<i64> = HashSet::new();
    for printer in &cfg.printers {
        for job in &jobs {
            if handled.contains(&job.id) || !printer_matches(printer, job) {
                continue;
            }
            match client.claim(job.id, &printer.name) {
                Ok(ClaimOutcome::Claimed) => {
                    handled.insert(job.id);
                    claims.push((printer.clone(), job.clone()));
                    break; // one job per printer per tick
                }
                Ok(ClaimOutcome::Taken) => {
                    handled.insert(job.id);
                }
                Err(e) => {
                    eprintln!("  ! claim #{} failed: {e}", job.id);
                }
            }
        }
    }

    // Render and print every claimed job in parallel, one thread per printer.
    if claims.is_empty() {
        return;
    }
    let cfg = Arc::new(cfg.clone());
    let client = Arc::new(client.clone());
    let handles: Vec<std::thread::JoinHandle<()>> = claims
        .into_iter()
        .map(|(printer, job)| {
            let cfg = Arc::clone(&cfg);
            let client = Arc::clone(&client);
            std::thread::spawn(move || {
                process_job(&client, &cfg, &printer, &job);
            })
        })
        .collect();
    for h in handles {
        let _ = h.join();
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
    let printer_names = cfg.printer_names();

    println!(
        "print-client: serving {} printer(s) across {} server(s){}",
        cfg.printers.len(),
        clients.len(),
        if once { " (single pass)" } else { "" }
    );

    loop {
        for client in &clients {
            if !running.load(Ordering::Relaxed) {
                break;
            }
            tick_server(client, cfg, &printer_names);
        }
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
