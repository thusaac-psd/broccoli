//! Lease-refresh fiber: keeps the lease of every in-flight unit this server
//! owns, still works on and makes progress with fresh, so the steal scanner leaves that work alone
//! (see `judging::LiveDispatches`).

use std::time::Duration;

use common::db::DatabaseConnection;
use tokio::sync::watch;
use tracing::info;

use crate::services::judging;

pub async fn run(
    db: DatabaseConnection,
    server_id: String,
    live: judging::LiveDispatches,
    interval_secs: u64,
    max_idle: Option<Duration>,
    mut cancel: watch::Receiver<bool>,
) {
    let mut interval = tokio::time::interval(Duration::from_secs(interval_secs.max(1)));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = interval.tick() => {
                let refresh = judging::refresh_leases(&db, &server_id, &live, max_idle);
                match common::deadline::bounded("dispatcher.lease", common::deadline::BACKGROUND_STEP, refresh).await {
                    Some(Ok(counts)) => {
                        if counts.judgements > 0 || counts.code_runs > 0 {
                            info!(server_id = %server_id, judgements = counts.judgements, code_runs = counts.code_runs, "Refreshed owned judging leases");
                        }
                    }
                    Some(Err(e)) => common::db::log_failure("lease refresh", &e),
                    None => {}
                }
            }
            changed = cancel.changed() => {
                if changed.is_err() || *cancel.borrow() {
                    return;
                }
            }
        }
    }
}
