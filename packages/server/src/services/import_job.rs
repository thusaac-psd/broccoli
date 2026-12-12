//! Imports as background jobs.
//!
//! Every upload the platform imports (a problem package's preview and
//! import, a ZIP of test cases) is stored in the blob store by the request,
//! which queues an `import_job` row and answers at once; the browser follows
//! the row (`GET /import-jobs/{id}`) until it ends. Unpacking an archive,
//! asking a format plugin about it and writing hundreds of test cases then
//! never holds a request open past a gateway's timeout, and a job runs on
//! whichever server has room.
//!
//! The server that took the request starts the job as soon as it has room
//! ([`CONCURRENCY`] at a time); every server also takes queued jobs from the
//! table ([`run_loop`]), so a job queued on a server that stopped is still
//! run. A running job reports progress and a heartbeat on the database
//! clock. An import writes in one transaction, so a job whose server stops
//! has written nothing: it fails as [`AppError::ImportInterrupted`] (at the
//! server's shutdown, or once its heartbeat is [`STALE_SECS`] old) rather
//! than run again, since a job that committed just before its server
//! stopped would import twice.
//!
//! A job ends with the answer its request would have given: a result
//! ([`ImportResult`]) or the HTTP status and error body. Finished jobs are
//! kept [`KEEP_HOURS`], then deleted with their archive unless a record
//! still names it: a staged package lives as long as a job that previews or
//! imports it is recent.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use common::storage::{BoxReader, ContentHash};
use sea_orm::{ConnectionTrait, DbBackend, DbErr, FromQueryResult, Statement};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, Semaphore, watch};
use tracing::{info, warn};

use crate::entity::import_job;
use crate::error::{AppError, ErrorBody};
use crate::models::import_job::{
    ImportJobFailure, ImportJobProgress, ImportJobResponse, ImportJobStatus,
};
use crate::models::problem::UploadTestCasesMergeStrategy;
use crate::state::AppState;

/// How many jobs one server runs at a time.
pub const CONCURRENCY: usize = 2;
/// How often each server looks for queued jobs no server has started.
pub const POLL: Duration = Duration::from_secs(5);
/// How often a running job reports its progress and heartbeat.
pub const HEARTBEAT: Duration = Duration::from_secs(5);
/// How long a running job may go without a heartbeat before it fails as
/// interrupted.
pub const STALE_SECS: i64 = 60;
/// How long a finished job, and the archive only it names, is kept.
pub const KEEP_HOURS: i64 = 24;

/// What a job does with its archive, and what its request asked.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Params {
    /// Read a staged package as `format` (the first that recognizes it when
    /// absent) and answer its preview.
    PackagePreview { format: Option<String> },
    /// Import a staged package as a new problem.
    PackageImport {
        format: Option<String>,
        statement_language: Option<String>,
        problem_type: Option<String>,
        default_contest_type: String,
    },
    /// Add test cases from a ZIP to a problem.
    TestCaseUpload {
        problem_id: i32,
        input_format: String,
        output_format: String,
        strategy: UploadTestCasesMergeStrategy,
        force: bool,
    },
}

impl Params {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::PackagePreview { .. } => "package_preview",
            Self::PackageImport { .. } => "package_import",
            Self::TestCaseUpload { .. } => "test_case_upload",
        }
    }
}

/// What a done job answers, by what it imported.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ImportResult {
    /// A staged package's preview.
    PackagePreview {
        preview: crate::models::problem_package::PackagePreview,
    },
    /// The problem a package imported as.
    Problem {
        problem: crate::models::problem::ProblemResponse,
    },
    /// What a ZIP of test cases added.
    TestCases {
        upload: crate::models::problem::UploadTestCasesResponse,
    },
}

/// A running job's progress, shared with its heartbeat: how many of its
/// steps (files unpacked, test cases written) are done.
#[derive(Debug, Clone, Default)]
pub struct Progress {
    done: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
}

impl Progress {
    pub fn set_total(&self, total: u64) {
        self.total.store(total, Ordering::Relaxed);
    }

    pub fn advance(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }

    fn done(&self) -> i64 {
        self.done.load(Ordering::Relaxed) as i64
    }

    fn total(&self) -> i64 {
        self.total.load(Ordering::Relaxed) as i64
    }
}

/// This server's room for jobs, and the signal that one ended here.
#[derive(Clone)]
pub struct ImportJobs {
    permits: Arc<Semaphore>,
    ended: Arc<Notify>,
}

impl Default for ImportJobs {
    fn default() -> Self {
        Self {
            permits: Arc::new(Semaphore::new(CONCURRENCY)),
            ended: Arc::new(Notify::new()),
        }
    }
}

impl ImportJobs {
    /// Waits until job `id` has ended (done or failed), as this server or
    /// any other ran it, and answers its row.
    pub async fn ended(&self, state: &AppState, id: i32) -> Result<import_job::Model, AppError> {
        loop {
            let ended = self.ended.notified();
            tokio::pin!(ended);
            ended.as_mut().enable();
            let job = find(&state.db, id)
                .await?
                .ok_or_else(|| AppError::NotFound(format!("Import job {id} not found")))?;
            if matches!(job.status.as_str(), "done" | "failed") {
                return Ok(job);
            }
            tokio::select! {
                () = ended => {}
                // Another server may end it; look at its row again then.
                () = tokio::time::sleep(POLL) => {}
            }
        }
    }
}

async fn find<C: ConnectionTrait>(db: &C, id: i32) -> Result<Option<import_job::Model>, DbErr> {
    import_job::Model::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT * FROM import_job WHERE id = $1",
        [id.into()],
    ))
    .one(db)
    .await
}

/// Stores `archive` (an uploaded file) in the blob store.
pub async fn store_archive(
    state: &AppState,
    archive: std::fs::File,
) -> Result<ContentHash, AppError> {
    let reader: BoxReader = Box::new(tokio::fs::File::from_std(archive));
    Ok(state.blob_store.put_stream(reader).await?)
}

/// Queues a job that imports the archive `input` for `user_id`, starts it
/// on this server as soon as it has room, and answers the queued job.
pub async fn start(
    state: &AppState,
    user_id: i32,
    input: &ContentHash,
    params: Params,
) -> Result<ImportJobResponse, AppError> {
    let job = import_job::Model::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "INSERT INTO import_job (kind, params, input_hash, requested_by) \
         VALUES ($1, $2, $3, $4) RETURNING *",
        [
            params.kind().into(),
            serde_json::to_value(&params)
                .map_err(|e| AppError::Internal(format!("import job params: {e}")))?
                .into(),
            input.to_hex().into(),
            user_id.into(),
        ],
    ))
    .one(&state.db)
    .await?
    .ok_or_else(|| AppError::Internal("the import job was not inserted".into()))?;
    let id = job.id;
    let here = state.clone();
    tokio::spawn(async move {
        let Ok(permit) = here.import_jobs.permits.clone().acquire_owned().await else {
            return;
        };
        if let Err(e) = run_claimed(&here, claim_one(&here, Some(id)).await).await {
            warn!(job = id, error = %format!("{e:#}"), "Could not run an import job");
        }
        drop(permit);
    });
    response(job)
}

/// Job `id` as its requester sees it; not found for anyone else.
pub async fn get(state: &AppState, user_id: i32, id: i32) -> Result<ImportJobResponse, AppError> {
    match find(&state.db, id).await? {
        Some(job) if job.requested_by == user_id => response(job),
        _ => Err(AppError::NotFound(format!("Import job {id} not found"))),
    }
}

pub fn response(job: import_job::Model) -> Result<ImportJobResponse, AppError> {
    let status = match job.status.as_str() {
        "queued" => ImportJobStatus::Queued,
        "running" => ImportJobStatus::Running,
        "done" => ImportJobStatus::Done,
        "failed" => ImportJobStatus::Failed,
        other => {
            return Err(AppError::Internal(format!(
                "import job {} has the unknown status '{other}'",
                job.id
            )));
        }
    };
    let error = job
        .error
        .map(serde_json::from_value::<ImportJobFailure>)
        .transpose()
        .map_err(|e| AppError::Internal(format!("import job {}'s error: {e}", job.id)))?;
    Ok(ImportJobResponse {
        id: job.id,
        kind: job.kind,
        status,
        progress: ImportJobProgress {
            done: job.progress_done,
            total: job.progress_total,
        },
        result: job.result,
        error,
        created_at: job.created_at,
        finished_at: job.finished_at,
    })
}

/// Fails every running job whose heartbeat stopped, then claims job `id`
/// (when given) or the oldest queued job, for this server.
async fn claim_one(state: &AppState, id: Option<i32>) -> Result<Option<import_job::Model>, DbErr> {
    let failure = failure_json(AppError::ImportInterrupted);
    state
        .db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "UPDATE import_job SET status = 'failed', finished_at = now(), \
                     owner_server_id = NULL, error = $1 \
                 WHERE status = 'running' \
                   AND heartbeat_at < now() - interval '{STALE_SECS} seconds'"
            ),
            [failure.into()],
        ))
        .await?;
    import_job::Model::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE import_job SET status = 'running', owner_server_id = $1, \
             heartbeat_at = now(), started_at = now() \
         WHERE id = ( \
             SELECT id FROM import_job \
             WHERE status = 'queued' AND ($2::integer IS NULL OR id = $2) \
             ORDER BY id LIMIT 1 FOR UPDATE SKIP LOCKED) \
         RETURNING *",
        [state.config.server.id.clone().into(), id.into()],
    ))
    .one(&state.db)
    .await
}

fn failure_json(error: AppError) -> serde_json::Value {
    let (status, body): (_, ErrorBody) = error.status_and_body();
    serde_json::to_value(ImportJobFailure {
        status: status.as_u16(),
        error: body,
    })
    .expect("an import job's failure serializes")
}

/// Runs `claimed`, the job this server just claimed, if any, reporting its
/// progress until it ends, and records how it ended.
async fn run_claimed(
    state: &AppState,
    claimed: Result<Option<import_job::Model>, DbErr>,
) -> anyhow::Result<bool> {
    let Some(job) = claimed? else {
        return Ok(false);
    };
    let id = job.id;
    let server_id = state.config.server.id.clone();
    let progress = Progress::default();
    let (stop_tx, mut stop_rx) = watch::channel(false);
    let heartbeat = {
        let state = state.clone();
        let progress = progress.clone();
        let server_id = server_id.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = stop_rx.changed() => return,
                    () = tokio::time::sleep(HEARTBEAT) => {}
                }
                if let Err(e) = state
                    .db
                    .execute_raw(Statement::from_sql_and_values(
                        DbBackend::Postgres,
                        "UPDATE import_job SET heartbeat_at = now(), progress_done = $3, \
                             progress_total = $4 \
                         WHERE id = $1 AND owner_server_id = $2 AND status = 'running'",
                        [
                            id.into(),
                            server_id.clone().into(),
                            progress.done().into(),
                            progress.total().into(),
                        ],
                    ))
                    .await
                {
                    warn!(job = id, error = %e, "Could not report an import job's progress");
                }
            }
        })
    };
    info!(job = id, kind = %job.kind, "Import job started");
    let outcome = run(state, &job, &progress).await;
    let _ = stop_tx.send(true);
    let _ = heartbeat.await;
    let (status, result, error) = match outcome {
        Ok(result) => (
            "done",
            Some(
                serde_json::to_value(&result)
                    .map_err(|e| anyhow::anyhow!("import job {id}'s result: {e}"))?,
            ),
            None,
        ),
        Err(error) => ("failed", None, Some(failure_json(error))),
    };
    state
        .db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE import_job SET status = $3, result = $4, error = $5, finished_at = now(), \
                 owner_server_id = NULL, heartbeat_at = now(), \
                 progress_done = greatest(progress_done, $6), progress_total = $7 \
             WHERE id = $1 AND owner_server_id = $2 AND status = 'running'",
            [
                id.into(),
                server_id.into(),
                status.into(),
                result.into(),
                error.into(),
                progress.done().into(),
                progress.total().into(),
            ],
        ))
        .await?;
    state.import_jobs.ended.notify_waiters();
    info!(job = id, status, "Import job ended");
    Ok(true)
}

/// Does what `job` asks, with its archive.
async fn run(
    state: &AppState,
    job: &import_job::Model,
    progress: &Progress,
) -> Result<ImportResult, AppError> {
    let params: Params = serde_json::from_value(job.params.clone())
        .map_err(|e| AppError::Internal(format!("import job {}'s params: {e}", job.id)))?;
    let input = ContentHash::from_hex(&job.input_hash)
        .map_err(|e| AppError::Internal(format!("import job {}'s archive: {e}", job.id)))?;
    match params {
        Params::PackagePreview { format } => {
            crate::services::problem_package::preview_job(
                state,
                job.requested_by,
                &input,
                format.as_deref(),
            )
            .await
        }
        Params::PackageImport {
            format,
            statement_language,
            problem_type,
            default_contest_type,
        } => {
            crate::services::problem_package::import_job(
                state,
                &input,
                format.as_deref(),
                crate::services::problem_package::ImportChoices {
                    statement_language,
                    problem_type,
                    default_contest_type,
                },
                progress,
            )
            .await
        }
        Params::TestCaseUpload {
            problem_id,
            input_format,
            output_format,
            strategy,
            force,
        } => {
            let archive = fetch_archive(state, &input).await?;
            crate::handlers::problem::upload::upload(
                state,
                problem_id,
                archive,
                crate::handlers::problem::upload::UploadChoices {
                    input_format,
                    output_format,
                    strategy,
                    force,
                },
                progress,
            )
            .await
            .map(|upload| ImportResult::TestCases { upload })
        }
    }
}

/// The archive `hash` from the blob store, in a temporary file. Not found
/// once it has been deleted.
pub async fn fetch_archive(
    state: &AppState,
    hash: &ContentHash,
) -> Result<std::fs::File, AppError> {
    if !state.blob_store.exists(hash).await? {
        return Err(AppError::NotFound(
            "The uploaded archive is gone; upload it again".into(),
        ));
    }
    let mut reader = state.blob_store.get_stream(hash).await?;
    let temp = tempfile::tempfile()
        .map_err(|e| AppError::Internal(format!("Failed to create a temporary file: {e}")))?;
    let mut writer = tokio::fs::File::from_std(
        temp.try_clone()
            .map_err(|e| AppError::Internal(format!("Failed to open a temporary file: {e}")))?,
    );
    tokio::io::copy(&mut reader, &mut writer)
        .await
        .map_err(|e| AppError::Internal(format!("Failed to read the uploaded archive: {e}")))?;
    drop(writer);
    let mut temp = temp;
    use std::io::Seek;
    temp.rewind()
        .map_err(|e| AppError::Internal(format!("Failed to read a temporary file: {e}")))?;
    Ok(temp)
}

/// Deletes the jobs that ended over [`KEEP_HOURS`] ago, and each archive no
/// record names any more.
pub async fn sweep(state: &AppState) -> anyhow::Result<()> {
    let rows = state
        .db
        .query_all_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "DELETE FROM import_job \
                 WHERE finished_at < now() - interval '{KEEP_HOURS} hours' \
                 RETURNING input_hash"
            ),
        ))
        .await?;
    let mut hashes: Vec<String> = rows
        .iter()
        .map(|r| r.try_get::<String>("", "input_hash"))
        .collect::<Result<_, _>>()?;
    hashes.sort();
    hashes.dedup();
    for hash in hashes {
        crate::utils::blob::forget_unreferenced(state, &ContentHash::from_hex(&hash)?).await?;
    }
    Ok(())
}

/// Fails this server's running jobs: it is shutting down, and their work
/// stops with it.
pub async fn interrupt_own(state: &AppState) {
    if let Err(e) = state
        .db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE import_job SET status = 'failed', finished_at = now(), \
                 owner_server_id = NULL, error = $2 \
             WHERE status = 'running' AND owner_server_id = $1",
            [
                state.config.server.id.clone().into(),
                failure_json(AppError::ImportInterrupted).into(),
            ],
        ))
        .await
    {
        warn!(error = %e, "Shutdown: could not fail this server's import jobs");
    }
}

/// The loop every server runs: every [`POLL`], fail the jobs whose server
/// stopped, run queued jobs while it has room, and delete old jobs, until
/// `cancel` is set.
pub async fn run_loop(state: AppState, mut cancel: watch::Receiver<bool>) {
    loop {
        tokio::select! {
            _ = cancel.changed() => return,
            () = tokio::time::sleep(POLL) => {}
        }
        if let Err(e) = sweep(&state).await {
            warn!(error = %format!("{e:#}"), "Could not delete old import jobs");
        }
        while let Ok(permit) = state.import_jobs.permits.clone().try_acquire_owned() {
            let claimed = claim_one(&state, None).await;
            if !matches!(claimed, Ok(Some(_))) {
                if let Err(e) = claimed {
                    warn!(error = %e, "Could not claim an import job");
                }
                break;
            }
            let state = state.clone();
            tokio::spawn(async move {
                if let Err(e) = run_claimed(&state, claimed).await {
                    warn!(error = %format!("{e:#}"), "Could not run an import job");
                }
                drop(permit);
            });
        }
    }
}
