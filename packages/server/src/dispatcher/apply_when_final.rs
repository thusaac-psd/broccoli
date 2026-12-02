//! Applies rejudges that replace their submission's result once they are
//! final (`submission_judgement.apply_when_final`).
//!
//! The dispatch that finishes such a judgement applies it at once; this
//! fiber reconciles from the durable state, whatever path finalized it (the
//! reaper's exhaustion, a confirmed system error, a dispatch on a replica
//! that stopped before applying it), so no finished rejudge is left beside
//! the result it replaces. See `services::judging::apply_when_final`.

use std::time::Duration;

use tokio::sync::watch;
use tracing::info;

use crate::services::judging;
use crate::services::submission_dispatch::{ResultShown, spawn_after_judging_hooks};
use crate::state::AppState;

/// How often to scan; the scan is a lookup on a partial index that holds
/// only the replacements still waiting.
const SCAN_INTERVAL_SECS: u64 = 5;
/// Maximum judgements applied per scan.
const SCAN_BATCH_SIZE: u32 = 32;

pub async fn run(state: AppState, server_id: String, mut cancel: watch::Receiver<bool>) {
    let mut interval = tokio::time::interval(Duration::from_secs(SCAN_INTERVAL_SECS));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = interval.tick() => {
                let scan = judging::apply_final_replacements(&state.db, SCAN_BATCH_SIZE);
                match common::deadline::bounded("dispatcher.apply_when_final", common::deadline::BACKGROUND_STEP, scan).await {
                    None => {}
                    Some(Ok(applied)) => {
                        if !applied.is_empty() {
                            info!(server_id = %server_id, applied = applied.len(), "Applied finished rejudges");
                        }
                        for (submission_id, generation) in applied {
                            spawn_after_judging_hooks(&state, submission_id, ResultShown::Applied { generation });
                        }
                    }
                    Some(Err(e)) => common::db::log_failure("apply finished rejudges", &e),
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
