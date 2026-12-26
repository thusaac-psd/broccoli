//! `print-client run`: the station's loop.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};

use crate::api::{ServerClient, Upstream};
use crate::config::Config;
use crate::print::SystemSpooler;
use crate::state::Store;
use crate::station::Station;

/// The wait before the next tick: `secs`, give or take a sixth so many
/// stations do not poll in step.
fn poll_wait(secs: u64) -> Duration {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let base = secs.max(1) * 1000;
    let jitter = u64::from(nanos) % (base / 3 + 1);
    Duration::from_millis(base - base / 6 + jitter)
}

pub fn run(config_path: &Path, cfg: Config, once: bool) -> Result<()> {
    if cfg.servers.is_empty() {
        bail!("no [[server]] configured — run `print-client setup` first");
    }
    if cfg.printers.is_empty() {
        bail!("no [[printer]] configured — run `print-client setup` first");
    }

    let running = Arc::new(AtomicBool::new(true));
    {
        let running = running.clone();
        let _ = ctrlc::set_handler(move || {
            if !running.swap(false, Ordering::Relaxed) {
                std::process::exit(130);
            }
            eprintln!("\nfinishing the jobs being sent… (Ctrl-C again to stop now)");
        });
    }

    println!(
        "print-client: serving {} printer(s) across {} server(s){}",
        cfg.printers.len(),
        cfg.servers.len(),
        if once { " (single pass)" } else { "" }
    );

    let servers = cfg
        .servers
        .iter()
        .map(|server| {
            let client: Arc<dyn Upstream> = Arc::new(ServerClient::new(server));
            (server.key(), client)
        })
        .collect();
    let wait = cfg.poll_interval_secs;
    let mut station = Station::new(
        cfg,
        servers,
        Arc::new(SystemSpooler),
        Store::beside(config_path),
        Instant::now(),
    );
    while running.load(Ordering::Relaxed) {
        station.tick(Instant::now());
        if once {
            break;
        }
        station.wait(poll_wait(wait), &running);
    }
    station.finish();
    Ok(())
}
