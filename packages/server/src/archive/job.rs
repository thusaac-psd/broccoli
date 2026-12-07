//! Exports as background jobs. A request queues a `contest_archive` row;
//! every server polls for queued rows and runs one export at a time, so an
//! export never holds a request and a server never runs two. The running
//! server reports progress and a heartbeat on the database clock; a row
//! whose heartbeat stops (its server died) is taken by another server and
//! started over, at most [`MAX_ATTEMPTS`] times in all. Deleting a row
//! cancels its export: the running server sees the row gone at its next
//! heartbeat and stops.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use anyhow::Context;
use common::storage::ContentHash;
use sea_orm::sqlx;
use sea_orm::{ConnectionTrait, DbBackend, DbErr, FromQueryResult, Statement};
use tokio::sync::watch;
use tracing::{info, warn};

use crate::entity::contest_archive;
use crate::models::archive::{ArchiveError, ArchiveWarning};
use crate::state::AppState;

/// How often each server looks for a queued export.
pub const POLL: Duration = Duration::from_secs(3);
/// How often a running export reports its progress and heartbeat.
pub const HEARTBEAT: Duration = Duration::from_secs(10);
/// How long a running export may go without a heartbeat before another
/// server takes it.
pub const STALE_SECS: i64 = 60;
/// How many times an export is started before it is failed: a server that
/// dies on it every time is not helped by another try.
pub const MAX_ATTEMPTS: i32 = 3;

/// Where an export is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Queued,
    Running,
    Done,
    Failed,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }

    pub fn parse(status: &str) -> anyhow::Result<Self> {
        Ok(match status {
            "queued" => Self::Queued,
            "running" => Self::Running,
            "done" => Self::Done,
            "failed" => Self::Failed,
            other => anyhow::bail!("an archive has the unknown status '{other}'"),
        })
    }
}

/// The export stopped because its row was deleted or taken by another
/// server.
#[derive(Debug)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the export was cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// A running export's progress, shared with its heartbeat.
#[derive(Debug, Clone, Default)]
pub struct Progress {
    done: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    cancelled: Arc<AtomicBool>,
}

impl Progress {
    pub fn set_total(&self, total: u64) {
        self.total.store(total, Ordering::Relaxed);
    }

    /// Count `n` more records written; fails once the export is cancelled.
    pub fn advance(&self, n: u64) -> anyhow::Result<()> {
        self.done.fetch_add(n, Ordering::Relaxed);
        self.check()
    }

    /// Fails once the export is cancelled.
    pub fn check(&self) -> anyhow::Result<()> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(Cancelled.into());
        }
        Ok(())
    }

    pub fn done(&self) -> u64 {
        self.done.load(Ordering::Relaxed)
    }

    pub fn total(&self) -> u64 {
        self.total.load(Ordering::Relaxed)
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// Queue an export of `contest_ids`.
pub async fn enqueue<C: ConnectionTrait>(
    db: &C,
    contest_ids: &[i32],
    requested_by: i32,
) -> Result<i32, DbErr> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO contest_archive (contest_ids, requested_by) VALUES ($1, $2) RETURNING id",
            [serde_json::json!(contest_ids).into(), requested_by.into()],
        ))
        .await?
        .ok_or_else(|| DbErr::RecordNotInserted)?;
    row.try_get("", "id")
}

/// Fail every export whose server stopped reporting after its last allowed
/// attempt, then claim the oldest export that is queued or whose server
/// stopped reporting, for `server_id`.
pub async fn claim<C: ConnectionTrait>(
    db: &C,
    server_id: &str,
) -> Result<Option<contest_archive::Model>, DbErr> {
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            "UPDATE contest_archive SET status = 'failed', finished_at = now(), \
                 owner_server_id = NULL, error = $2 \
             WHERE status = 'running' AND attempts >= $1 \
               AND heartbeat_at < now() - interval '{STALE_SECS} seconds'"
        ),
        [
            MAX_ATTEMPTS.into(),
            ArchiveError::StoppedRepeatedly.as_str().into(),
        ],
    ))
    .await?;
    contest_archive::Model::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            "UPDATE contest_archive SET status = 'running', owner_server_id = $1, \
                 heartbeat_at = now(), started_at = now(), attempts = attempts + 1, \
                 progress_done = 0, progress_total = 0 \
             WHERE id = ( \
                 SELECT id FROM contest_archive \
                 WHERE status = 'queued' \
                    OR (status = 'running' AND attempts < $2 \
                        AND heartbeat_at < now() - interval '{STALE_SECS} seconds') \
                 ORDER BY id LIMIT 1 FOR UPDATE SKIP LOCKED) \
             RETURNING *"
        ),
        [server_id.into(), MAX_ATTEMPTS.into()],
    ))
    .one(db)
    .await
}

/// Report `progress` for a running export; `false` once the row is no
/// longer this server's running export.
async fn report<C: ConnectionTrait>(
    db: &C,
    id: i32,
    server_id: &str,
    progress: &Progress,
) -> Result<bool, DbErr> {
    let updated = db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE contest_archive SET heartbeat_at = now(), progress_done = $3, \
                 progress_total = $4 \
             WHERE id = $1 AND owner_server_id = $2 AND status = 'running'",
            [
                id.into(),
                server_id.into(),
                (progress.done() as i64).into(),
                (progress.total() as i64).into(),
            ],
        ))
        .await?;
    Ok(updated.rows_affected() == 1)
}

/// Claim and run one export; `true` if there was one.
pub async fn run_next(state: &AppState, server_id: &str) -> anyhow::Result<bool> {
    let Some(row) = claim(&state.db, server_id).await? else {
        return Ok(false);
    };
    run(state, server_id, row).await;
    Ok(true)
}

/// Run the claimed export `row` to its end: done, failed, or cancelled.
async fn run(state: &AppState, server_id: &str, row: contest_archive::Model) {
    let id = row.id;
    let progress = Progress::default();
    let (stop, mut stopped) = watch::channel(false);
    let heartbeat = {
        let db = state.db.clone();
        let progress = progress.clone();
        let server_id = server_id.to_string();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = stopped.changed() => return,
                    () = tokio::time::sleep(HEARTBEAT) => {}
                }
                match report(&db, id, &server_id, &progress).await {
                    Ok(true) => {}
                    Ok(false) => {
                        progress.cancel();
                        return;
                    }
                    Err(e) => common::db::log_failure("contest archive heartbeat", &e),
                }
            }
        })
    };
    info!(
        archive = id,
        attempt = row.attempts,
        "Starting a contest archive export"
    );
    // The heartbeat runs until the row is done or failed, the upload
    // included: a long upload is not a dead server.
    let ended = async {
        if let Some(hash) = &row.blob_hash {
            // An earlier attempt stored its file and stopped before the row
            // said done.
            clear_blob(state, server_id, id).await?;
            forget_blob(state, hash).await?;
        }
        let outcome = match contest_ids(&row) {
            Ok(ids) => super::export::export(state, id, &ids, row.requested_by, &progress).await,
            Err(e) => Err(e),
        };
        match outcome {
            Ok(exported) => store(state, server_id, &row, exported, &progress).await,
            Err(e) if e.is::<Cancelled>() => {
                info!(archive = id, "A contest archive export was cancelled");
                Ok(())
            }
            Err(e) => fail(state, server_id, id, ArchiveError::ExportFailed, &e).await,
        }
    }
    .await;
    let _ = stop.send(true);
    let _ = heartbeat.await;
    if let Err(e) = ended {
        warn!(archive = id, error = %format!("{e:#}"), "Could not record a contest archive's end");
    }
}

fn contest_ids(row: &contest_archive::Model) -> anyhow::Result<Vec<i32>> {
    serde_json::from_value(row.contest_ids.clone())
        .with_context(|| format!("archive {}'s contest ids", row.id))
}

/// Put the finished archive in blob storage and mark the row done. When the
/// row is gone (deleted while it ran), the blob goes too.
async fn store(
    state: &AppState,
    server_id: &str,
    row: &contest_archive::Model,
    exported: super::export::Exported,
    progress: &Progress,
) -> anyhow::Result<()> {
    let super::export::Exported {
        archive,
        file_name,
        warnings,
    } = exported;
    let size = archive.size;
    let reader = tokio::fs::File::from_std(archive.file);
    let hash = match state.blob_store.put_stream(Box::new(reader)).await {
        Ok(hash) => hash.to_hex(),
        Err(e) => {
            let e = anyhow::Error::from(e);
            return fail(state, server_id, row.id, ArchiveError::StoreFailed, &e).await;
        }
    };
    let done = mark_done(
        state,
        server_id,
        row,
        &hash,
        (size, file_name, warnings),
        progress,
    )
    .await;
    match done {
        Ok(true) => Ok(()),
        // The row was deleted or taken while the file was stored.
        Ok(false) => forget_blob(state, &hash).await,
        Err(e) => {
            if let Err(forgot) = forget_blob(state, &hash).await {
                warn!(archive = row.id, error = %format!("{forgot:#}"), "Could not delete an unrecorded archive file");
            }
            Err(e)
        }
    }
}

/// Record the stored file `hash` on the row, then mark it done; `false` when
/// the row is no longer this server's running export. The hash goes on the
/// row first, so a server that stops between the two leaves a file the next
/// attempt deletes rather than one nothing names.
async fn mark_done(
    state: &AppState,
    server_id: &str,
    row: &contest_archive::Model,
    hash: &str,
    (size, file_name, warnings): (u64, String, Vec<ArchiveWarning>),
    progress: &Progress,
) -> anyhow::Result<bool> {
    let recorded = state
        .db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE contest_archive SET blob_hash = $3 \
             WHERE id = $1 AND owner_server_id = $2 AND status = 'running'",
            [row.id.into(), server_id.into(), hash.into()],
        ))
        .await?;
    if recorded.rows_affected() == 0 {
        return Ok(false);
    }
    let updated = state
        .db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE contest_archive SET status = 'done', finished_at = now(), \
                 owner_server_id = NULL, blob_hash = $3, size_bytes = $4, file_name = $5, \
                 warnings = $6, progress_done = $7, progress_total = $7 \
             WHERE id = $1 AND owner_server_id = $2 AND status = 'running'",
            [
                row.id.into(),
                server_id.into(),
                hash.into(),
                (size as i64).into(),
                file_name.into(),
                serde_json::json!(warnings).into(),
                (progress.total().max(progress.done()) as i64).into(),
            ],
        ))
        .await?;
    if updated.rows_affected() == 0 {
        return Ok(false);
    }
    info!(
        archive = row.id,
        bytes = size,
        "Finished a contest archive export"
    );
    Ok(true)
}

/// Forget the file an earlier attempt recorded on the row.
async fn clear_blob(state: &AppState, server_id: &str, id: i32) -> anyhow::Result<()> {
    state
        .db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE contest_archive SET blob_hash = NULL \
             WHERE id = $1 AND owner_server_id = $2 AND status = 'running'",
            [id.into(), server_id.into()],
        ))
        .await?;
    Ok(())
}

/// Mark the export failed with `code`; `cause` goes to the log only, since
/// it can name storage hosts and SQL.
async fn fail(
    state: &AppState,
    server_id: &str,
    id: i32,
    code: ArchiveError,
    cause: &anyhow::Error,
) -> anyhow::Result<()> {
    warn!(archive = id, code = code.as_str(), error = %format!("{cause:#}"), "A contest archive export failed");
    let error = code.as_str();
    state
        .db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE contest_archive SET status = 'failed', finished_at = now(), \
                 owner_server_id = NULL, error = $3 \
             WHERE id = $1 AND owner_server_id = $2 AND status = 'running'",
            [id.into(), server_id.into(), error.into()],
        ))
        .await?;
    Ok(())
}

/// Delete archive `id`, and its blob. `false` when there is no such
/// archive. A running export stops at its next heartbeat.
pub async fn delete(state: &AppState, id: i32) -> anyhow::Result<bool> {
    let row = state
        .db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "DELETE FROM contest_archive WHERE id = $1 RETURNING blob_hash",
            [id.into()],
        ))
        .await?;
    let Some(row) = row else {
        return Ok(false);
    };
    if let Some(hash) = row.try_get::<Option<String>>("", "blob_hash")? {
        forget_blob(state, &hash).await?;
    }
    Ok(true)
}

/// Delete the blob `hash` unless something still names it. Blob storage is
/// shared and content addressed, so the same bytes may be another record's
/// too: an archive downloaded and uploaded again as an attachment, say.
async fn forget_blob(state: &AppState, hash: &str) -> anyhow::Result<()> {
    let mut conn = state.db.acquire().await?;
    let held: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM contest_archive WHERE blob_hash = $1) \
             OR EXISTS (SELECT 1 FROM problem_attachment WHERE content_hash = $1) \
             OR EXISTS (SELECT 1 FROM contest_attachment WHERE content_hash = $1) \
             OR EXISTS (SELECT 1 FROM additional_file WHERE content_hash = $1) \
             OR EXISTS (SELECT 1 FROM test_case \
                        WHERE input_blob_hash = $1 OR expected_output_blob_hash = $1) \
             OR EXISTS (SELECT 1 FROM plugin WHERE content_hash = $1 OR archive_hash = $1) \
             OR EXISTS (SELECT 1 FROM plugin_config WHERE strpos(config::text, $1) > 0)",
    )
    .bind(hash)
    .fetch_one(conn.raw())
    .await?;
    drop(conn);
    if !held {
        state
            .blob_store
            .delete(&ContentHash::from_hex(hash)?)
            .await
            .with_context(|| format!("delete archive blob {hash}"))?;
    }
    Ok(())
}

/// The loop every server runs: look for a queued export every [`POLL`] and
/// run it, until `cancel` is set. A shutdown mid-export drops it; its row's
/// heartbeat stops and another server starts it over.
pub async fn run_loop(state: AppState, server_id: String, mut cancel: watch::Receiver<bool>) {
    loop {
        tokio::select! {
            _ = cancel.changed() => return,
            () = tokio::time::sleep(POLL) => {}
        }
        loop {
            let ran = tokio::select! {
                _ = cancel.changed() => return,
                ran = run_next(&state, &server_id) => ran,
            };
            match ran {
                Ok(true) => continue,
                Ok(false) => break,
                Err(e) => {
                    warn!(error = %format!("{e:#}"), "Could not claim a contest archive export");
                    break;
                }
            }
        }
    }
}
