//! Stuck-job detector: the safety net behind the lease steal. It requeues
//! in-flight work with no heartbeat for `stuck_job_timeout_secs` or
//! dispatched more than `max_inflight_secs` ago (which also catches a wedged
//! job whose live server keeps its lease fresh), and finalizes work whose
//! dispatch-retry budget is spent as `SystemError` with a DLQ entry. Every
//! age is measured on the database clock. See
//! [`crate::services::judging::reclaim_abandoned`].

use common::db::DatabaseConnection;
use std::time::Duration;

use common::DlqConfig;
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
use tracing::{error, info, warn};

use crate::services::judging::{self, Abandoned, RetryBudget, Unit};
use crate::state::AppState;

/// Queued work older than this is reported as a dispatcher-health signal. It
/// is left alone: a deep durable queue is backlog, not a failure.
const QUEUED_OBSERVABILITY_THRESHOLD_SECS: u64 = 5 * 60;
/// Rows each detection transaction takes over; a pass repeats batches until
/// every stuck unit is taken (see `judging::reclaim_abandoned`).
const DETECT_BATCH_SIZE: u32 = 256;

pub async fn run_stuck_job_detector(state: AppState, config: DlqConfig) {
    info!(
        timeout_secs = config.stuck_job_timeout_secs,
        scan_interval_secs = config.stuck_job_scan_interval_secs,
        max_inflight_secs = config.max_inflight_secs,
        "Starting stuck job detector"
    );

    let mut interval = tokio::time::interval(Duration::from_secs(
        config.stuck_job_scan_interval_secs.max(1),
    ));
    loop {
        interval.tick().await;
        let scan = detect_once(&state, &config);
        if let Some(Err(e)) = common::deadline::bounded(
            "dlq.stuck_job_detector",
            common::deadline::BACKGROUND_STEP,
            scan,
        )
        .await
        {
            error!(error = %e, "Stuck job detection failed");
        }
    }
}

/// One detection pass, as the detector loop runs it. `pub` so integration
/// tests can drive it directly.
pub async fn detect_once(state: &AppState, config: &DlqConfig) -> anyhow::Result<()> {
    observe_old_queued_backlog(&state.db).await?;
    let abandoned = Abandoned::Stuck {
        timeout_secs: config.stuck_job_timeout_secs,
        max_inflight_secs: (config.max_inflight_secs != 0).then_some(config.max_inflight_secs),
    };
    let budget = RetryBudget::new(state.config.server.max_dispatch_retries);
    // Recovery requeues for the claim fiber, which leaves work to a replica
    // that can judge it, so any replica recovers any stuck work.
    for unit in [Unit::Judgement, Unit::CodeRun] {
        let reclaimed =
            judging::reclaim_abandoned(&state.db, unit, abandoned, budget, DETECT_BATCH_SIZE)
                .await?;
        if reclaimed.requeued > 0 || reclaimed.exhausted > 0 {
            warn!(
                ?unit,
                requeued = reclaimed.requeued,
                exhausted = reclaimed.exhausted,
                "Took over stuck work"
            );
        }
    }
    Ok(())
}

/// Warns about queued work older than the threshold. Parked work (a plugin
/// it needs has no enabled provider, see `Unit::runnable`) and held work (an
/// administrator holds it, see `Unit::held`) wait on purpose and are not
/// counted.
async fn observe_old_queued_backlog(db: &DatabaseConnection) -> anyhow::Result<()> {
    for unit in [Unit::Judgement, Unit::CodeRun] {
        let txn = db.begin().await?;
        let jit = crate::providers::jit_off(&txn).await?;
        let row = txn
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                {
                    let old = format!(
                        "u.{queued} AND u.queued_at < NOW() - make_interval(secs => $1)",
                        queued = crate::dispatcher::QUEUED_PREDICATE,
                    );
                    format!(
                        "SELECT COUNT(*)::bigint AS n FROM {from} \
                         WHERE {old} AND {open} AND NOT {held}",
                        from = unit.scan_from(),
                        open = unit.runnable(&old, &jit),
                        held = unit.held(),
                    )
                },
                [(QUEUED_OBSERVABILITY_THRESHOLD_SECS as f64).into()],
            ))
            .await?;
        txn.commit().await?;
        let count: i64 = row.map(|r| r.try_get("", "n")).transpose()?.unwrap_or(0);
        if count > 0 {
            warn!(
                ?unit,
                count,
                threshold_secs = QUEUED_OBSERVABILITY_THRESHOLD_SECS,
                "Queued work is older than the dispatcher observability threshold; leaving backlog intact"
            );
        }
    }
    Ok(())
}
