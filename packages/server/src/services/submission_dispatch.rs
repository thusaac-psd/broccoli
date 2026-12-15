use crate::error::HostCode;
use crate::providers::Provided;
use broccoli_server_sdk::types::{
    AfterJudgingEvent, DetachedSubmissionCompletion, HookEvent, OnSubmissionInput,
    OnSubmissionOutput, SourceFile, TestCaseBodyRef, TestCaseRow,
};
use common::db::DatabaseConnection;
use sea_orm::prelude::Expr;
use sea_orm::*;
use tracing::{Instrument, error, info, instrument, warn};

use crate::entity::{problem, submission, submission_judgement, test_case};
use crate::hooks;
use crate::services::judging::{
    self, ClaimedJudgement, Dispatch, DispatchFailure, DispatchFaults, LiveUnit, Unit,
};
use crate::state::AppState;
use crate::utils::judging::files_log_summary;
use crate::utils::test_case_body::{
    AGGREGATE_INLINE_TEST_CASE_BUDGET_BYTES, select_inline_within_budget,
};

#[derive(FromQueryResult)]
struct SubmissionDispatchTestCaseRow {
    id: i32,
    score: i32,
    is_sample: bool,
    position: i32,
    description: Option<String>,
    label: String,
    input: String,
    expected_output: String,
    input_blob_hash: Option<String>,
    expected_output_blob_hash: Option<String>,
}

/// How a submission came to show the result its after-judging hooks see,
/// which names the hook event: once per result shown, whichever paths fire it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResultShown {
    /// Its current judgement's attempt at its epoch finished, or its system
    /// error was confirmed.
    Judged,
    /// A judgement was applied, by an admin or as a rejudge that replaces
    /// the result once it is final; `generation` is the submission's
    /// `max_judge_epoch` that apply allocated, unique to that apply.
    Applied { generation: i32 },
}

impl ResultShown {
    /// The hook event id of `sub` showing its result this way.
    fn event_id(self, sub: &submission::Model) -> String {
        match self {
            Self::Judged => format!("after_judging:{}:{}", sub.id, sub.judge_epoch),
            Self::Applied { generation } => {
                format!("after_judging:{}:applied:{generation}", sub.id)
            }
        }
    }
}

/// Runs the after-judging hooks of a submission whose result a request or a
/// background scan just decided, in a task of its own that counts as judging
/// work (`judging_sessions`) until they have run: the caller neither waits
/// for the hooks' background calls nor loses them if it is dropped.
/// Judging that is tracked already awaits [`fire_after_judging_hooks`].
pub(crate) fn spawn_after_judging_hooks(state: &AppState, submission_id: i32, shown: ResultShown) {
    let judging = state.registries.judging_sessions.track();
    let db = state.db.clone();
    let hook_registry = state.registries.hook_registry.clone();
    let owners = state.type_providers();
    let live = state.live.clone();
    tokio::spawn(async move {
        let _judging = judging;
        fire_after_judging_hooks(&db, hook_registry, &owners, &live, submission_id, shown).await;
    });
}

/// Runs the after-judging hooks of `submission_id` once its result is
/// final. The caller is tracked judging work, which these hooks are part of.
pub(crate) async fn fire_after_judging_hooks(
    db: &DatabaseConnection,
    hook_registry: hooks::SharedHookRegistry,
    owners: &crate::registry::TypeProviders,
    live: &crate::services::live_events::LiveEvents,
    submission_id: i32,
    shown: ResultShown,
) {
    let sub = match submission::Entity::find_by_id(submission_id).one(db).await {
        Ok(Some(s)) => s,
        Ok(None) => {
            warn!(submission_id, "Submission not found for after_judging hook");
            return;
        }
        Err(e) => {
            warn!(submission_id, error = %e, "DB error reading submission for after_judging hook");
            return;
        }
    };

    if !sub.status.is_terminal() {
        return;
    }

    dispatch_after_judging_hooks(db, hook_registry, owners, live, &sub, shown).await;
}

pub(crate) async fn fire_after_judging_hooks_for_detached_completion(
    db: &DatabaseConnection,
    hook_registry: hooks::SharedHookRegistry,
    owners: &crate::registry::TypeProviders,
    live: &crate::services::live_events::LiveEvents,
    completion: &DetachedSubmissionCompletion,
) {
    if !completion.fire_after_judging {
        // A detached session that finished a rejudge replacing the
        // submission's result once it is final applies it now.
        match judging::apply_when_final(db, completion.judgement_id).await {
            Ok(Some((submission_id, generation))) => {
                fire_after_judging_hooks(
                    db,
                    hook_registry,
                    owners,
                    live,
                    submission_id,
                    ResultShown::Applied { generation },
                )
                .await;
            }
            Ok(None) => {}
            Err(e) => common::db::log_failure("apply a finished rejudge", &e),
        }
        return;
    }

    let sub = match submission::Entity::find_by_id(completion.submission_id)
        .one(db)
        .await
    {
        Ok(Some(s)) => s,
        Ok(None) => {
            warn!(
                submission_id = completion.submission_id,
                "Submission not found for after_judging hook"
            );
            return;
        }
        Err(e) => {
            warn!(submission_id = completion.submission_id, error = %e, "DB error reading submission for after_judging hook");
            return;
        }
    };

    if sub.judge_epoch != completion.judge_epoch || !sub.status.is_terminal() {
        return;
    }

    let current_judgement = submission_judgement::Entity::find_by_id(completion.judgement_id)
        .filter(submission_judgement::Column::SubmissionId.eq(completion.submission_id))
        .filter(submission_judgement::Column::JudgeEpoch.eq(completion.judge_epoch))
        .filter(submission_judgement::Column::IsCurrent.eq(true))
        .filter(submission_judgement::Column::IsFinalized.eq(true))
        .one(db)
        .await;
    match current_judgement {
        Ok(Some(_)) => {}
        Ok(None) => return,
        Err(e) => {
            warn!(
                submission_id = completion.submission_id,
                judgement_id = completion.judgement_id,
                judge_epoch = completion.judge_epoch,
                error = %e,
                "DB error validating detached after_judging completion"
            );
            return;
        }
    }

    dispatch_after_judging_hooks(db, hook_registry, owners, live, &sub, ResultShown::Judged).await;
}

async fn dispatch_after_judging_hooks(
    db: &DatabaseConnection,
    hook_registry: hooks::SharedHookRegistry,
    owners: &crate::registry::TypeProviders,
    live: &crate::services::live_events::LiveEvents,
    sub: &submission::Model,
    shown: ResultShown,
) {
    // Its author's page reads the result now; what of it the author may see
    // is the read's to decide.
    live.submission_changed(sub.contest_id, sub.user_id, sub.id);
    if let Some(contest_id) = sub.contest_id {
        live.submissions_changed(contest_id);
    }
    let verdict = sub
        .verdict
        .as_ref()
        .map(|v| v.to_string())
        .unwrap_or_else(|| sub.status.to_string());

    let enabled_plugins =
        match hooks::resource_enablements(db, owners, sub.problem_id, sub.contest_id).await {
            Ok(e) => Some(e),
            Err(e) => {
                warn!(error = ?e, "Failed to fetch enablements for after_judging hook");
                None
            }
        };

    let event = AfterJudgingEvent {
        submission_id: sub.id,
        user_id: sub.user_id,
        problem_id: sub.problem_id,
        contest_id: sub.contest_id,
        verdict,
        score: sub.score,
    };
    let payload = match serde_json::to_value(&event) {
        Ok(payload) => payload,
        Err(e) => {
            warn!(error = %e, "Failed to serialize the after_judging event");
            return;
        }
    };
    // Awaited, not spawned: the hooks are part of the judging work that
    // calls this (see `judging_sessions`).
    hooks::dispatch_hooks_once(
        db,
        AfterJudgingEvent::TOPIC,
        payload,
        enabled_plugins.as_ref(),
        &hook_registry,
        Some(shown.event_id(sub)),
    )
    .await;
}

/// Ends a dispatch that produced no verdict with `failure`, or, when its
/// operations met a platform fault, with that fault, which hands a lost
/// attempt back (see `judging::fail_dispatch`).
async fn record_dispatch_failure(
    db: &DatabaseConnection,
    metrics: &common::metrics::Metrics,
    judgement: JudgementRef,
    faults: &DispatchFaults,
    failure: DispatchFailure,
) {
    let failure = failure.unless_fault(faults);
    let recovered = match judging::fail_dispatch(
        db,
        Unit::Judgement,
        judgement.id,
        judgement.judge_epoch,
        &failure,
    )
    .await
    {
        Ok(_) => true,
        Err(e) => {
            error!(
                submission_id = judgement.submission_id,
                judgement_id = judgement.id,
                error_code = failure.code.as_str(),
                marking_error = %e,
                "Failed to persist the dispatch failure; the judgement stays in flight until a detector requeues it"
            );
            false
        }
    };
    metrics.submission_dispatch_failure_total.add(
        1,
        &[
            opentelemetry::KeyValue::new("error_code", failure.code.as_str()),
            opentelemetry::KeyValue::new("recovered", recovered),
        ],
    );
}

/// The dispatch a failure is recorded against.
#[derive(Clone, Copy)]
struct JudgementRef {
    submission_id: i32,
    id: i32,
    judge_epoch: i32,
}

// The submission model is skipped: its `files` hold the contestant's full
// source. Ids, language and file names/sizes only.
#[instrument(
    skip(state, claimed, live),
    fields(
        submission_id = claimed.submission.id,
        judgement_id = claimed.judgement.id,
        language = %claimed.submission.language,
        files = %files_log_summary(&claimed.submission.files),
        problem_id = claimed.submission.problem_id,
        contest_id = tracing::field::Empty,
    )
)]
pub(crate) async fn dispatch_judgement(state: AppState, claimed: ClaimedJudgement, live: LiveUnit) {
    let ClaimedJudgement {
        submission,
        judgement,
    } = claimed;
    // Hooks fire only for the judgement whose verdict is the submission's;
    // a replacement's fire when it is applied.
    let fire_after_judging = judgement.is_current;
    let judgement_ref = JudgementRef {
        submission_id: submission.id,
        id: judgement.id,
        judge_epoch: judgement.judge_epoch,
    };
    let judgement_id = judgement.id;
    // What the dispatch's operations meet, wherever they run: its plugin
    // calls start with these faults in their call locals.
    let faults = DispatchFaults::default();
    tracing::Span::current().record(
        "contest_id",
        tracing::field::display(
            submission
                .contest_id
                .map(|id| id.to_string())
                .unwrap_or_default(),
        ),
    );

    let handler = crate::providers::resolve(
        &*state.registries.contest_type_registry.read().await,
        state
            .plugin_lifecycle
            .provider(Provided::ContestType, &submission.contest_type),
        Provided::ContestType,
        &submission.contest_type,
    );
    let handler = match handler {
        Ok(h) => h,
        Err(unresolved) => {
            warn!(submission_id = submission.id, "{unresolved}");
            record_dispatch_failure(
                &state.db,
                &state.metrics,
                judgement_ref,
                &faults,
                DispatchFailure::no_handler(live.needs_loaded(), &unresolved),
            )
            .await;
            return;
        }
    };

    // Every judging input read here (the problem's limits and type, its test
    // cases) comes from one snapshot, which also gives the inputs version
    // the judgement is stamped with (`judging::stamp_inputs_version`).
    let inputs = match state
        .db
        .begin_with_config(
            Some(IsolationLevel::RepeatableRead),
            Some(AccessMode::ReadOnly),
        )
        .await
    {
        Ok(txn) => txn,
        Err(e) => {
            error!(error = %e, "DB error opening the judging inputs snapshot");
            record_dispatch_failure(
                &state.db,
                &state.metrics,
                judgement_ref,
                &faults,
                crate::host_funcs::host_db::dispatch_failed("read the judging inputs", &e),
            )
            .await;
            return;
        }
    };
    let problem = match problem::Entity::find_by_id(submission.problem_id)
        .one(&inputs)
        .await
    {
        Ok(Some(p)) => p,
        Ok(None) => {
            error!(problem_id = submission.problem_id, "Problem not found");
            record_dispatch_failure(
                &state.db,
                &state.metrics,
                judgement_ref,
                &faults,
                DispatchFailure::judging(
                    HostCode::ProblemNotFound,
                    format!("Problem {} not found", submission.problem_id),
                ),
            )
            .await;
            return;
        }
        Err(e) => {
            error!(error = %e, "DB error fetching problem");
            record_dispatch_failure(
                &state.db,
                &state.metrics,
                judgement_ref,
                &faults,
                crate::host_funcs::host_db::dispatch_failed("fetch the problem", &e),
            )
            .await;
            return;
        }
    };

    let files: Vec<SourceFile> = match serde_json::from_value(submission.files.clone()) {
        Ok(f) => f,
        Err(e) => {
            error!(error = %e, "Failed to parse submission files");
            record_dispatch_failure(
                &state.db,
                &state.metrics,
                judgement_ref,
                &faults,
                DispatchFailure::judging(
                    HostCode::InvalidFiles,
                    format!("Failed to parse submission files: {}", e),
                ),
            )
            .await;
            return;
        }
    };

    let resolved_test_cases = {
        let db_tcs = match test_case::Entity::find()
            .filter(test_case::Column::ProblemId.eq(submission.problem_id))
            .select_only()
            .column(test_case::Column::Id)
            .column(test_case::Column::Score)
            .column(test_case::Column::IsSample)
            .column(test_case::Column::Position)
            .column(test_case::Column::Description)
            .column(test_case::Column::Label)
            .column(test_case::Column::InputBlobHash)
            .column(test_case::Column::ExpectedOutputBlobHash)
            .column_as(
                Expr::cust("CASE WHEN \"input_blob_hash\" IS NULL THEN \"input\" ELSE '' END"),
                "input",
            )
            .column_as(
                Expr::cust(
                    "CASE WHEN \"expected_output_blob_hash\" IS NULL THEN \"expected_output\" ELSE '' END",
                ),
                "expected_output",
            )
            .order_by_asc(test_case::Column::Position)
            .into_model::<SubmissionDispatchTestCaseRow>()
            .all(&inputs)
            .await
        {
            // Everything judging reads in the snapshot is read: it closes
            // before any body is spilled to blob storage.
            Ok(tcs) => {
                drop(inputs);
                tcs
            }
            Err(e) => {
                error!(error = %e, "Failed to query test cases");
                record_dispatch_failure(
                    &state.db,
                    &state.metrics,
                    judgement_ref,
                    &faults,
                    crate::host_funcs::host_db::dispatch_failed("read the test cases", &e),
                )
                .await;
                return;
            }
        };
        // Bound the TOTAL inline bytes (input + expected_output, across every
        // test case) assembled into this submission's plugin payload, not
        // just each body individually. `INLINE_TEST_CASE_BODY_THRESHOLD_BYTES`
        // (checked at test-case create time) only bounds one body at a time;
        // fifty legally-under-threshold bodies can still sum to tens of MiB,
        // which is the measured cause of a guest OOM (see
        // AGGREGATE_INLINE_TEST_CASE_BUDGET_BYTES's doc comment). Bodies that
        // are already blob-backed are untouched -- they never occupy the
        // inline budget in the first place.
        //
        // The split is derived from current storage on every dispatch, so a
        // problem stored over budget is judged within budget. Candidates are walked in a fixed order (test-case
        // `position`, already the query's ORDER BY, then input before
        // expected_output within a case), so the split is deterministic and
        // stable across rejudges of the same test-case set.
        let candidate_sizes: Vec<usize> = db_tcs
            .iter()
            .flat_map(|tc| {
                [
                    tc.input_blob_hash.is_none().then_some(tc.input.len()),
                    tc.expected_output_blob_hash
                        .is_none()
                        .then_some(tc.expected_output.len()),
                ]
            })
            .flatten()
            .collect();
        let mut keep_flags =
            select_inline_within_budget(&candidate_sizes, AGGREGATE_INLINE_TEST_CASE_BUDGET_BYTES)
                .into_iter();

        let mut resolved_test_cases = Vec::with_capacity(db_tcs.len());
        for tc in db_tcs {
            let SubmissionDispatchTestCaseRow {
                id,
                score,
                is_sample,
                position,
                description,
                label,
                input,
                expected_output,
                input_blob_hash,
                expected_output_blob_hash,
            } = tc;

            let input_ref = match resolve_body_ref(&state, input_blob_hash, input, &mut keep_flags)
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    error!(error = %e, "Failed to spill over-budget inline test case input to blob store");
                    record_dispatch_failure(
                        &state.db,
                        &state.metrics,
                        judgement_ref,
                        &faults,
                        DispatchFailure::judging(
                            HostCode::BlobStoreError,
                            format!("Failed to store oversized inline test case input: {e}"),
                        ),
                    )
                    .await;
                    return;
                }
            };
            let expected_output_ref = match resolve_body_ref(
                &state,
                expected_output_blob_hash,
                expected_output,
                &mut keep_flags,
            )
            .await
            {
                Ok(r) => r,
                Err(e) => {
                    error!(error = %e, "Failed to spill over-budget inline test case expected_output to blob store");
                    record_dispatch_failure(
                        &state.db,
                        &state.metrics,
                        judgement_ref,
                        &faults,
                        DispatchFailure::judging(
                            HostCode::BlobStoreError,
                            format!(
                                "Failed to store oversized inline test case expected_output: {e}"
                            ),
                        ),
                    )
                    .await;
                    return;
                }
            };

            resolved_test_cases.push(TestCaseRow {
                id,
                score: score as f64,
                is_sample,
                position,
                description,
                label: Some(label),
                input: input_ref,
                expected_output: expected_output_ref,
                is_custom: false,
            });
        }
        resolved_test_cases
    };
    if let Err(e) = judging::stamp_inputs_version(
        &state.db,
        judgement_ref.id,
        judgement_ref.judge_epoch,
        problem.inputs_version,
    )
    .await
    {
        error!(error = %e, "DB error stamping the judging inputs version");
        record_dispatch_failure(
            &state.db,
            &state.metrics,
            judgement_ref,
            &faults,
            crate::host_funcs::host_db::dispatch_failed("record the judging inputs version", &e),
        )
        .await;
        return;
    }

    let input = OnSubmissionInput {
        submission_id: submission.id,
        judgement_id,
        fire_after_judging,
        user_id: submission.user_id,
        problem_id: submission.problem_id,
        contest_id: submission.contest_id,
        files,
        language: submission.language.clone(),
        time_limit_ms: problem.time_limit,
        memory_limit_kb: problem.memory_limit,
        problem_type: problem.problem_type.clone(),
        test_cases: resolved_test_cases,
        judge_epoch: judgement.judge_epoch,
        target_worker_id: judgement.target_worker_id.clone(),
    };

    let input_bytes = match serde_json::to_vec(&input) {
        Ok(b) => b,
        Err(e) => {
            error!(error = %e, "Failed to serialize plugin input");
            record_dispatch_failure(
                &state.db,
                &state.metrics,
                judgement_ref,
                &faults,
                DispatchFailure::judging(
                    HostCode::SerializationError,
                    format!("Failed to serialize input: {}", e),
                ),
            )
            .await;
            return;
        }
    };

    let plugin_id = handler.plugin_id.clone();
    let function_name = handler.submission_fn.clone();
    // The judgement goes to its contest type's plugin, which alone may write
    // it, through this call and the sessions it starts.
    let dispatch = Dispatch::new(&plugin_id, live, faults.clone());
    let plugins = state.plugins.clone();
    let hook_registry = state.registries.hook_registry.clone();
    let owners = state.type_providers();
    let db = state.db.clone();
    let live_events = state.live.clone();
    let metrics = state.metrics.clone();
    let submission_id = submission.id;
    let problem_id = submission.problem_id;
    let contest_id = submission.contest_id;

    info!(
        submission_id,
        judgement_id,
        problem_id,
        contest_id = ?contest_id,
        plugin_id = %plugin_id,
        function_name = %function_name,
        "Dispatching submission to plugin"
    );

    let span = tracing::info_span!(
        "plugin_submission_call",
        submission_id,
        judgement_id,
        problem_id,
        contest_id = ?contest_id,
        plugin_id = %plugin_id,
        function_name = %function_name,
    );
    let judging = state.registries.judging_sessions.track();
    tokio::spawn(async move {
        let _judging = judging;
        async move {
            // The contest call waits in host functions for the whole
            // judgement, holding no CPU token while it does.
            let result = plugins
                .call_raw(
                    &plugin_id,
                    &function_name,
                    input_bytes,
                    plugins
                        .get_config()
                        .judging_call()
                        .with_locals(dispatch.call_locals()),
                )
                .await;

            match judging::CallEnd::of::<OnSubmissionOutput>(result, &faults) {
                judging::CallEnd::Handled => {
                    // A plugin may handle the submission yet persist a
                    // SystemError verdict; the system-error retry decides it
                    // from the persisted state, whichever path finalized it.
                    info!(
                        submission_id,
                        judgement_id,
                        problem_id,
                        contest_id = ?contest_id,
                        "Plugin completed successfully"
                    );
                }
                judging::CallEnd::Failed(failure) => {
                    error!(
                        submission_id,
                        judgement_id,
                        problem_id,
                        contest_id = ?contest_id,
                        error_code = failure.code.as_str(),
                        error = %failure.message,
                        "Plugin call ended without a verdict"
                    );
                    record_dispatch_failure(&db, &metrics, judgement_ref, &faults, failure).await;
                }
                judging::CallEnd::ShuttingDown => {
                    // Not a judging failure: this server is stopping. Leave the
                    // submission in flight (no verdict, no hooks, no retry
                    // spent); shutdown releases its lease and a peer
                    // re-dispatches it.
                    warn!(
                        submission_id,
                        judgement_id, "Server shutting down; leaving submission for a peer"
                    );
                    return;
                }
            }

            if fire_after_judging {
                fire_after_judging_hooks(
                    &db,
                    hook_registry,
                    &owners,
                    &live_events,
                    submission_id,
                    ResultShown::Judged,
                )
                .await;
            } else {
                // A rejudge that replaces the submission's result once it is
                // final takes over now; one the call left unfinished is taken
                // over by the dispatcher's scan when it is.
                match judging::apply_when_final(&db, judgement_id).await {
                    Ok(Some((submission_id, generation))) => {
                        fire_after_judging_hooks(
                            &db,
                            hook_registry,
                            &owners,
                            &live_events,
                            submission_id,
                            ResultShown::Applied { generation },
                        )
                        .await;
                    }
                    Ok(None) => {}
                    Err(e) => common::db::log_failure("apply a finished rejudge", &e),
                }
            }
        }
        .instrument(span)
        .await;
    });
}

/// Resolve one test-case body (input or expected_output) to its dispatch
/// reference.
///
/// An already blob-backed body passes through unchanged -- it never
/// consumed a `keep_flags` entry (see `candidate_sizes` at the call site) and
/// is untouched by the aggregate inline budget. Otherwise this consumes the
/// next aggregate-budget decision -- callers must visit candidates in
/// exactly the order `candidate_sizes` was built in, so each body sees the
/// flag [`select_inline_within_budget`] computed for it -- and either keeps
/// the text inline or spills it to the blob store.
///
/// The blob store is content-addressed (`put` hashes the bytes and is a
/// no-op if that hash is already stored), so spilling a body that turns out
/// to already exist as a blob elsewhere, or re-spilling the same body on a
/// rejudge, is idempotent and cheap.
async fn resolve_body_ref(
    state: &AppState,
    blob_hash: Option<String>,
    inline_text: String,
    keep_flags: &mut impl Iterator<Item = bool>,
) -> Result<TestCaseBodyRef, common::storage::StorageError> {
    if let Some(hash) = blob_hash {
        return Ok(TestCaseBodyRef::blob(hash));
    }

    // `candidate_sizes` produces exactly one flag per inline candidate, in
    // the same order candidates are resolved here, so this always has a
    // matching entry. A missing flag keeps the body inline rather than
    // taking down submission dispatch.
    let keep = keep_flags.next().unwrap_or(true);
    if keep {
        return Ok(TestCaseBodyRef::inline(inline_text));
    }

    let hash = state.blob_store.put(inline_text.as_bytes()).await?;
    Ok(TestCaseBodyRef::blob(hash.to_hex()))
}
