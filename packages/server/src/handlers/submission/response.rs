use common::db::DatabaseConnection;
use std::collections::HashMap;

use broccoli_server_sdk::permissions as perm;
use common::SubmissionStatus;
use common::storage::BlobStore;
use sea_orm::prelude::Expr;
use sea_orm::*;

// visibility-bypass-audited: these DTO-building helpers are the row fetch
// that feeds the kernel for `handlers/submission/mod.rs`'s read handlers - every caller
// pairs the DTOs built here with `VisibilityKernel::decide`/`fetch_visible`/
// `fetch_visible_batch` (see this file's own `VisibilityContext` doc comment
// below) before anything reaches a response body. Never called standalone.
use crate::entity::{
    contest, problem, submission, submission_judgement, test_case, test_case_result, user,
};
use crate::error::AppError;
use crate::extractors::auth::AuthUser;
use crate::models::shared::{PageWindow, Pagination};
use crate::models::submission::*;
use crate::state::AppState;
use crate::utils::contest::compile_output_public;
use crate::utils::diagnostics::{Diagnostics, is_system_error};
use crate::utils::judging::files_from_json;
use crate::utils::test_case_body::{BodyRead, RESPONSE_BODY_PREVIEW_BYTES, read_stored_body};
use broccoli_api_types::problem::StoredText;
use common::Verdict;

pub(super) async fn build_submission_list_items(
    state: &AppState,
    submissions: Vec<(submission::Model, Option<user::Model>)>,
    diagnostics: Diagnostics,
) -> Result<Vec<SubmissionListItem>, AppError> {
    let db = &state.db;
    use std::collections::HashMap;

    if submissions.is_empty() {
        return Ok(vec![]);
    }

    let problem_ids: Vec<i32> = submissions.iter().map(|(s, _)| s.problem_id).collect();

    let problems: HashMap<i32, problem::Model> = problem::Entity::find()
        .filter(problem::Column::Id.is_in(problem_ids))
        .all(db)
        .await?
        .into_iter()
        .map(|p| (p.id, p))
        .collect();
    let problem_ids: Vec<i32> = problems.keys().copied().collect();
    let checker_languages = crate::providers::checker_languages_of(db, &problem_ids).await?;

    let mut data = Vec::with_capacity(submissions.len());
    for (sub, user_opt) in submissions {
        let user_model = user_opt.ok_or_else(|| AppError::Internal("User not found".into()))?;
        let problem_model = problems
            .get(&sub.problem_id)
            .ok_or_else(|| AppError::Internal("Problem not found".into()))?;
        let score = submission_score_for_status(&sub.status, sub.score);
        let parked_by = state.plugin_lifecycle.parked_by(
            state.plugin_lifecycle.needs_on(
                &sub.contest_type,
                problem_model,
                Some(&sub.language),
                checker_languages
                    .get(&problem_model.id)
                    .and_then(Option::as_deref),
            ),
            sub.status,
        );

        data.push(SubmissionListItem {
            id: sub.id,
            language: sub.language.clone(),
            status: Some(shown_status(sub.status, parked_by.as_ref())),
            verdict: sub.verdict,
            user_id: sub.user_id,
            username: user_model.username,
            display_name: user_model.display_name,
            problem_id: sub.problem_id,
            problem_title: problem_model.title.clone(),
            contest_id: sub.contest_id,
            contest_type: sub.contest_type.clone(),
            judge_epoch: sub.judge_epoch,
            target_worker_id: diagnostics.platform(sub.target_worker_id),
            created_at: sub.created_at,
            score,
            time_used: sub.time_used,
            memory_used: sub.memory_used,
            withheld: None,
            parked_by,
        });
    }

    Ok(data)
}

#[derive(Clone, Copy)]
pub(super) struct VisibilityContext {
    pub(super) viewer_id: i32,
    pub(super) has_view_all: bool,
    /// Whether the viewer operates the platform (`system:view`): only they see
    /// a system error's diagnostics (see [`Diagnostics`]).
    pub(super) sees_diagnostics: bool,
}

impl VisibilityContext {
    /// Derives the field-suppression context (source/compile-output/test-IO
    /// gating in [`build_submission_response`] / [`build_judgement_response`])
    /// straight from the caller's auth, with no DB round trip.
    ///
    /// Reachability belongs solely to
    /// `VisibilityKernel::decide`/`fetch_visible` (`Resource::Submission`);
    /// this constructor gives callers a `VisibilityContext` for the
    /// orthogonal field-suppression rules without deciding reachability.
    pub(super) fn from_auth_user(auth_user: &AuthUser) -> Self {
        Self {
            viewer_id: auth_user.user_id,
            has_view_all: auth_user.has_permission(perm::SUBMISSION_VIEW_ALL),
            sees_diagnostics: auth_user.has_permission(perm::SYSTEM_VIEW),
        }
    }

    pub(super) fn diagnostics(&self) -> Diagnostics {
        Diagnostics::shown_if(self.sees_diagnostics)
    }
}

pub(super) const RESULT_PAGE_SIZE: u64 = 20;
const RESULT_PREVIEW_CHARS: usize = 240;
const RESULT_PREVIEW_LINES: usize = 5;

#[derive(FromQueryResult)]
struct ResultRow {
    id: i32,
    test_case_id: Option<i32>,
    verdict: Verdict,
    score: f64,
    time_used: Option<i32>,
    memory_used: Option<i32>,
    stdout: Option<String>,
    stderr: Option<String>,
    checker_output: Option<String>,
    is_sample: Option<bool>,
    /// The testcase's input and answer previews, only where they are shown.
    input: Option<String>,
    expected_output: Option<String>,
    input_blob_hash: Option<String>,
    expected_output_blob_hash: Option<String>,
    /// Rows matching the filter across all pages (`COUNT(*) OVER ()`).
    total: i64,
}

/// [`output_preview`] of a stored body's text; a body without text stays
/// as it is.
fn stored_preview(body: StoredText, full: bool) -> StoredText {
    match body {
        StoredText::Text { text } => StoredText::Text {
            text: output_preview(text, full),
        },
        other => other,
    }
}

fn output_preview(text: String, full: bool) -> String {
    let char_limit = if full {
        RESPONSE_BODY_PREVIEW_BYTES
    } else {
        RESULT_PREVIEW_CHARS
    };
    let line_limit = if full {
        usize::MAX
    } else {
        RESULT_PREVIEW_LINES
    };
    let mut end = 0;
    let mut lines = 1;
    for (count, (index, ch)) in text.char_indices().enumerate() {
        if count >= char_limit
            || (ch == '\n' && lines >= line_limit)
            || index + ch.len_utf8() > RESPONSE_BODY_PREVIEW_BYTES
        {
            break;
        }
        if ch == '\n' {
            lines += 1;
        }
        end = index + ch.len_utf8();
    }
    let mut preview = text[..end].to_owned();
    if end < text.len() {
        preview.push_str("\n… (truncated)");
    }
    preview
}

fn result_selection(query: &SubmissionResultQuery) -> Result<(PageWindow, Vec<i32>), AppError> {
    if query.full_output && query.result_id.is_none() {
        return Err(AppError::Validation(
            "full_output requires result_id".into(),
        ));
    }
    // A single selected result is always a one-row window.
    let per_page = if query.result_id.is_some() {
        Some(1)
    } else {
        query.per_page
    };
    let window = PageWindow::with_bounds(query.page, per_page, RESULT_PAGE_SIZE, RESULT_PAGE_SIZE)?;
    let ids = match query.test_case_ids.as_deref() {
        None => vec![],
        Some(raw) => {
            // Bound parsing as well as the SQL IN list.
            if raw.len() > 240 {
                return Err(AppError::Validation("Too many testcase IDs".into()));
            }
            let ids = raw
                .split(',')
                .map(|id| {
                    id.parse::<i32>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or_else(|| AppError::Validation("Invalid testcase ID".into()))
                })
                .collect::<Result<Vec<_>, _>>()?;
            if ids.len() > RESULT_PAGE_SIZE as usize {
                return Err(AppError::Validation(
                    "At most 20 testcase IDs are allowed".into(),
                ));
            }
            ids
        }
    };
    Ok((window, ids))
}

/// Only results written under their judgement's current epoch: a row a
/// requeued or superseded dispatch left behind is never shown.
fn results_of_their_judgements_epoch() -> sea_orm::sea_query::SimpleExpr {
    sea_orm::sea_query::Expr::cust(
        "test_case_result.judge_epoch = (SELECT j.judge_epoch FROM submission_judgement j \
         WHERE j.id = test_case_result.judgement_id)",
    )
}

async fn load_result_page(
    db: &DatabaseConnection,
    blob_store: &dyn BlobStore,
    submission_id: i32,
    judgement_id: Option<i32>,
    show_test_details: bool,
    diagnostics: Diagnostics,
    query: Option<&SubmissionResultQuery>,
) -> Result<(Vec<TestCaseResultResponse>, Pagination), AppError> {
    let default_query = SubmissionResultQuery::default();
    let (window, ids) = result_selection(query.unwrap_or(&default_query))?;
    let mut select = test_case_result::Entity::find()
        .filter(test_case_result::Column::SubmissionId.eq(submission_id))
        .filter(results_of_their_judgements_epoch());
    if let Some(id) = judgement_id {
        select = select.filter(test_case_result::Column::JudgementId.eq(Some(id)));
    }
    if !ids.is_empty() {
        select = select.filter(test_case_result::Column::TestCaseId.is_in(ids));
    }
    if let Some(id) = query.and_then(|q| q.result_id) {
        select = select.filter(test_case_result::Column::Id.eq(id));
    }
    // Version history loads summaries only, without reading any testcase text.
    let Some(query) = query else {
        let total = select.count(db).await?;
        return Ok((vec![], window.pagination(total)));
    };
    let full = query.full_output;
    let cap = if full {
        RESPONSE_BODY_PREVIEW_BYTES
    } else {
        RESULT_PREVIEW_CHARS
    };
    // Rows, their testcase previews and the total in one statement.
    let shown = format!("{show_test_details} OR COALESCE(test_case.is_sample, false)");
    let output_shown = format!(
        "({shown}) AND {}",
        diagnostics.sql_result_shown("test_case_result")
    );
    let mut page = select
        .clone()
        .join(
            JoinType::LeftJoin,
            test_case_result::Relation::TestCase.def(),
        )
        .select_only()
        .columns([
            test_case_result::Column::Id,
            test_case_result::Column::TestCaseId,
            test_case_result::Column::Verdict,
            test_case_result::Column::Score,
            test_case_result::Column::TimeUsed,
            test_case_result::Column::MemoryUsed,
        ])
        .column_as(test_case::Column::IsSample, "is_sample")
        .column_as(Expr::cust("COUNT(*) OVER ()"), "total");
    for (column, alias, shown) in [
        ("test_case_result.stdout", "stdout", &output_shown),
        ("test_case_result.stderr", "stderr", &output_shown),
        (
            "test_case_result.checker_output",
            "checker_output",
            &output_shown,
        ),
        ("test_case.input", "input", &shown),
        ("test_case.expected_output", "expected_output", &shown),
    ] {
        page = page.column_as(
            Expr::cust(format!(
                "CASE WHEN {shown} THEN LEFT({column}, {}) ELSE NULL END",
                cap + 1
            )),
            alias,
        );
    }
    for column in ["input_blob_hash", "expected_output_blob_hash"] {
        page = page.column_as(
            Expr::cust(format!(
                "CASE WHEN {shown} THEN test_case.{column} ELSE NULL END"
            )),
            column,
        );
    }
    let rows = page
        .order_by_asc(test_case::Column::Position)
        .order_by_asc(test_case_result::Column::Id)
        .offset(window.offset())
        .limit(window.limit())
        .into_model::<ResultRow>()
        .all(db)
        .await?;
    let total = match rows.first() {
        Some(row) => u64::try_from(row.total).unwrap_or(0),
        // Past the last page the window counts nothing; count separately.
        None if window.offset() > 0 => select.count(db).await?,
        None => 0,
    };
    let pagination = window.pagination(total);
    let mut io = HashMap::new();
    for row in &rows {
        let (Some(id), Some(input), Some(expected)) =
            (row.test_case_id, &row.input, &row.expected_output)
        else {
            continue;
        };
        let read = BodyRead::Preview { cap };
        let input =
            read_stored_body(input, row.input_blob_hash.as_deref(), blob_store, read).await?;
        let expected = read_stored_body(
            expected,
            row.expected_output_blob_hash.as_deref(),
            blob_store,
            read,
        )
        .await?;
        io.insert(
            id,
            (stored_preview(input, full), stored_preview(expected, full)),
        );
    }
    let results = rows
        .into_iter()
        .map(|r| {
            let show_io = show_test_details || r.is_sample == Some(true);
            let (input, expected_output) = r
                .test_case_id
                .and_then(|id| io.get(&id))
                .map(|(a, b)| (Some(a.clone()), Some(b.clone())))
                .unwrap_or_default();
            TestCaseResultResponse {
                id: r.id,
                test_case_id: r.test_case_id,
                verdict: Some(r.verdict),
                score: Some(r.score),
                time_used: r.time_used,
                memory_used: r.memory_used,
                input,
                expected_output,
                stdout: if show_io {
                    r.stdout.map(|s| output_preview(s, full))
                } else {
                    None
                },
                stderr: if show_io {
                    r.stderr.map(|s| output_preview(s, full))
                } else {
                    None
                },
                checker_output: if show_io {
                    r.checker_output.map(|s| output_preview(s, full))
                } else {
                    None
                },
            }
        })
        .collect();
    Ok((results, pagination))
}

/// What a submission's detail response shows besides the submission row:
/// its author, problem, contest and current judgement, in one statement.
struct SubmissionContext {
    username: String,
    display_name: String,
    problem_title: String,
    problem_type: String,
    checker_format: String,
    checker_language: Option<String>,
    show_test_details: bool,
    contest: Option<contest::Model>,
    current_judgement_id: Option<i32>,
}

impl SubmissionContext {
    async fn load(db: &DatabaseConnection, sub: &submission::Model) -> Result<Self, AppError> {
        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                format!(
                    r#"SELECT u.username, u.display_name, p.title, p.problem_type, p.checker_format,
                          {checker_language} AS checker_language,
                          p.show_test_details,
                          CASE WHEN c.id IS NULL THEN NULL ELSE to_jsonb(c) END AS contest,
                          (SELECT j.id FROM submission_judgement j
                           WHERE j.submission_id = $3 AND j.is_current) AS current_judgement_id
                   FROM "user" u
                   JOIN problem p ON p.id = $2
                   LEFT JOIN contest c ON c.id = $4
                   WHERE u.id = $1"#,
                    checker_language =
                        crate::providers::checker_language_sql("p.id", "p.checker_format"),
                ),
                [
                    sub.user_id.into(),
                    sub.problem_id.into(),
                    sub.id.into(),
                    sub.contest_id.into(),
                ],
            ))
            .await?
            .ok_or_else(|| AppError::Internal("Submission user or problem not found".into()))?;
        let contest: Option<serde_json::Value> = row.try_get("", "contest")?;
        let contest = contest
            .map(serde_json::from_value::<contest::Model>)
            .transpose()
            .map_err(|e| AppError::Internal(format!("malformed contest row: {e}")))?;
        if sub.contest_id.is_some() && contest.is_none() {
            return Err(AppError::Internal("Contest not found".into()));
        }
        Ok(Self {
            username: row.try_get("", "username")?,
            display_name: row.try_get("", "display_name")?,
            problem_title: row.try_get("", "title")?,
            problem_type: row.try_get("", "problem_type")?,
            checker_format: row.try_get("", "checker_format")?,
            checker_language: row.try_get("", "checker_language")?,
            show_test_details: row.try_get("", "show_test_details")?,
            contest,
            current_judgement_id: row.try_get("", "current_judgement_id")?,
        })
    }
}

pub(super) async fn build_submission_response(
    state: &AppState,
    sub: submission::Model,
    visibility: Option<VisibilityContext>,
) -> Result<SubmissionResponse, AppError> {
    build_submission_response_with_cases(state, sub, visibility, &SubmissionResultQuery::default())
        .await
}

pub(super) async fn build_submission_response_with_cases(
    state: &AppState,
    sub: submission::Model,
    visibility: Option<VisibilityContext>,
    query: &SubmissionResultQuery,
) -> Result<SubmissionResponse, AppError> {
    let (db, blob_store, now) = (&state.db, &*state.blob_store, state.clock.now());
    let context = SubmissionContext::load(db, &sub).await?;
    let contest_model = context.contest;

    let is_owner = visibility
        .as_ref()
        .is_some_and(|ctx| ctx.viewer_id == sub.user_id);
    let has_view_all = visibility.as_ref().is_some_and(|ctx| ctx.has_view_all);
    let diagnostics = visibility
        .as_ref()
        .map_or(Diagnostics::Hidden, VisibilityContext::diagnostics);
    let show_source_code = has_view_all || is_owner;

    let show_compile_output =
        has_view_all || is_owner || compile_output_public(contest_model.as_ref(), now);

    let parked_by = state.plugin_lifecycle.parked_by(
        state.plugin_lifecycle.needs(
            &sub.contest_type,
            &context.problem_type,
            &context.checker_format,
            Some(&sub.language),
            context.checker_language.as_deref(),
        ),
        sub.status,
    );
    let status = shown_status(sub.status, parked_by.as_ref());
    let is_running = status == SubmissionStatus::Running;
    let show_results = status.is_terminal() || is_running;

    let result_response = if show_results {
        let current_judgement_id = context.current_judgement_id;
        let (test_case_results, pagination) = load_result_page(
            db,
            blob_store,
            sub.id,
            current_judgement_id,
            has_view_all || context.show_test_details,
            diagnostics,
            Some(query),
        )
        .await?;

        if is_running {
            Some(JudgeResultResponse {
                judgement_id: current_judgement_id,
                test_case_pagination: Some(pagination),
                verdict: None,
                score: None,
                time_used: None,
                memory_used: None,
                compile_output: None,
                error_code: None,
                error_message: None,
                judged_at: None,
                test_case_results,
            })
        } else {
            let system_error = is_system_error(&sub.status, sub.verdict.as_ref());
            Some(JudgeResultResponse {
                judgement_id: current_judgement_id,
                test_case_pagination: Some(pagination),
                verdict: sub.verdict,
                score: submission_score_for_status(&sub.status, sub.score),
                time_used: sub.time_used,
                memory_used: sub.memory_used,
                compile_output: if show_compile_output {
                    sub.compile_output.clone()
                } else {
                    None
                },
                error_code: diagnostics.filter(
                    system_error,
                    sub.error_code.clone().filter(|_| show_compile_output),
                ),
                error_message: diagnostics.filter(
                    system_error,
                    sub.error_message.clone().filter(|_| show_compile_output),
                ),
                judged_at: sub.judged_at,
                test_case_results,
            })
        }
    } else {
        None
    };

    let files = if show_source_code {
        files_from_json(&sub.files)?
    } else {
        vec![]
    };

    Ok(SubmissionResponse {
        id: sub.id,
        files,
        language: sub.language.clone(),
        status: Some(status),
        user_id: sub.user_id,
        username: context.username,
        display_name: context.display_name,
        problem_id: sub.problem_id,
        problem_title: context.problem_title,
        contest_id: sub.contest_id,
        contest_type: sub.contest_type.clone(),
        judge_epoch: sub.judge_epoch,
        target_worker_id: diagnostics.platform(sub.target_worker_id),
        created_at: sub.created_at,
        result: result_response,
        withheld: None,
        parked_by,
    })
}

/// The status a submission shows. Parked work (`parked_by`) reads `Queued`
/// whatever its row says: work in flight when its provider closed fleet-wide
/// is cut and handed back to `Queued` (`judging::fail_dispatch`), and no
/// replica takes it until a provider opens, so `Queued` is where it is
/// going and where it waits.
pub(super) fn shown_status(
    status: SubmissionStatus,
    parked_by: Option<&broccoli_api_types::visibility::ClosedBy>,
) -> SubmissionStatus {
    if parked_by.is_some() {
        SubmissionStatus::Queued
    } else {
        status
    }
}

pub(super) async fn build_judgement_response(
    db: &DatabaseConnection,
    blob_store: &dyn BlobStore,
    judgement: submission_judgement::Model,
    show_compile_output: bool,
    show_test_details: bool,
    diagnostics: Diagnostics,
    query: Option<&SubmissionResultQuery>,
) -> Result<SubmissionJudgementResponse, AppError> {
    let (test_case_results, pagination) = load_result_page(
        db,
        blob_store,
        judgement.submission_id,
        Some(judgement.id),
        show_test_details,
        diagnostics,
        query,
    )
    .await?;
    let system_error = is_system_error(&judgement.status, judgement.verdict.as_ref());
    let score = submission_score_for_status(&judgement.status, judgement.score);

    Ok(SubmissionJudgementResponse {
        case_changes: None,
        id: judgement.id,
        submission_id: judgement.submission_id,
        version: judgement.version,
        is_current: judgement.is_current,
        is_finalized: judgement.is_finalized,
        status: judgement.status,
        verdict: judgement.verdict,
        score,
        time_used: judgement.time_used,
        memory_used: judgement.memory_used,
        compile_output: if show_compile_output {
            judgement.compile_output
        } else {
            None
        },
        error_code: diagnostics.filter(
            system_error,
            judgement.error_code.filter(|_| show_compile_output),
        ),
        error_message: diagnostics.filter(
            system_error,
            judgement.error_message.filter(|_| show_compile_output),
        ),
        judge_epoch: judgement.judge_epoch,
        target_worker_id: diagnostics.platform(judgement.target_worker_id),
        created_at: judgement.created_at,
        finalized_at: judgement.finalized_at,
        test_case_pagination: Some(pagination),
        withheld: None,
        config_issues: None,
        judged_on_earlier_inputs: None,
        parked_by: None,
        test_case_results,
    })
}

/// `judgement` as the submission it belongs to shows it. A judgement that
/// finished as a system error the system-error retry may still re-judge
/// (`judging::retry_undecided`) is shown as an attempt in flight until the
/// retry decides, so no view shows a system error the retry then takes back:
/// a current one from its submission's projection, which keeps showing the
/// attempt, and a replacement of the submission's result, whose submission
/// shows the result it would replace, as `Running` with no outcome. Any other
/// judgement is shown as it is.
pub(super) fn as_its_submission_shows(
    mut judgement: submission_judgement::Model,
    sub: &submission::Model,
) -> submission_judgement::Model {
    if crate::services::judging::retry_undecided(&judgement, sub) {
        let shown = judgement.is_current.then_some(sub);
        judgement.status = shown.map_or(SubmissionStatus::Running, |s| s.status);
        judgement.verdict = shown.and_then(|s| s.verdict.clone());
        judgement.score = shown.and_then(|s| s.score);
        judgement.time_used = shown.and_then(|s| s.time_used);
        judgement.memory_used = shown.and_then(|s| s.memory_used);
        judgement.compile_output = shown.and_then(|s| s.compile_output.clone());
        judgement.error_code = shown.and_then(|s| s.error_code.clone());
        judgement.error_message = shown.and_then(|s| s.error_message.clone());
        judgement.is_finalized = false;
        judgement.finalized_at = None;
    }
    judgement
}

pub(super) fn submission_score_for_status(
    status: &SubmissionStatus,
    score: Option<f64>,
) -> Option<f64> {
    if status == &SubmissionStatus::Judged {
        score
    } else {
        None
    }
}

#[cfg(test)]
mod result_page_tests {
    use super::*;

    #[test]
    fn short_lines_and_unicode_are_bounded() {
        let preview = output_preview("x\n".repeat(10_000), false);
        assert_eq!(preview, "x\nx\nx\nx\nx\n… (truncated)");
        let preview = output_preview("界".repeat(10_000), false);
        assert_eq!(
            preview.chars().take_while(|c| *c != '\n').count(),
            RESULT_PREVIEW_CHARS
        );
        let expanded = output_preview("界".repeat(100_000), true);
        assert!(expanded.len() <= RESPONSE_BODY_PREVIEW_BYTES + 20);
        assert!(expanded.ends_with("… (truncated)"));
        assert_eq!(output_preview("short\ntext".into(), false), "short\ntext");
    }

    #[test]
    fn result_queries_cannot_remove_the_bounds() {
        let query = SubmissionResultQuery {
            per_page: Some(u64::MAX),
            ..Default::default()
        };
        assert_eq!(
            result_selection(&query).unwrap().0.limit(),
            RESULT_PAGE_SIZE
        );
        let query = SubmissionResultQuery {
            page: Some(u64::MAX),
            ..Default::default()
        };
        assert!(result_selection(&query).is_err());
        let query = SubmissionResultQuery {
            full_output: true,
            ..Default::default()
        };
        assert!(result_selection(&query).is_err());
        let query = SubmissionResultQuery {
            full_output: true,
            result_id: Some(1),
            per_page: Some(1000),
            ..Default::default()
        };
        assert_eq!(result_selection(&query).unwrap().0.limit(), 1);
        let query = SubmissionResultQuery {
            test_case_ids: Some(
                (1..=21)
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>()
                    .join(","),
            ),
            ..Default::default()
        };
        assert!(result_selection(&query).is_err());
    }
}

#[cfg(test)]
mod judgement_history_tests {
    use super::*;

    fn at() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    fn submission_row(status: SubmissionStatus) -> submission::Model {
        submission::Model {
            id: 1,
            files: serde_json::json!({}),
            language: "cpp".into(),
            user_id: 1,
            problem_id: 1,
            contest_id: None,
            contest_type: "beta".into(),
            attempt_id: None,
            status,
            verdict: None,
            compile_output: None,
            error_code: None,
            error_message: None,
            score: None,
            time_used: None,
            memory_used: None,
            judge_epoch: 2,
            max_judge_epoch: 2,
            target_worker_id: None,
            system_error_retries: 0,
            created_at: at(),
            judged_at: None,
            client_addr: None,
            session_id: None,
        }
    }

    fn system_error(is_current: bool, error_stands: bool) -> submission_judgement::Model {
        let now = at();
        submission_judgement::Model {
            id: 1,
            submission_id: 1,
            version: 1,
            is_current,
            is_finalized: true,
            triggered_by_user_id: None,
            target_worker_id: None,
            note: None,
            status: SubmissionStatus::SystemError,
            verdict: Some(Verdict::SystemError),
            score: None,
            time_used: None,
            memory_used: None,
            compile_output: None,
            error_code: Some("PLUGIN_EXECUTION_ERROR".into()),
            error_message: Some("plugin trapped".into()),
            judge_epoch: 2,
            owner_server_id: None,
            lease_heartbeat_at: None,
            leased_at: None,
            dispatch_retries: 0,
            config_issues: false,
            error_stands,
            inputs_version: 0,
            judged_on_earlier_inputs: false,
            apply_when_final: false,
            plugin_epochs: serde_json::json!({}),
            contended_handbacks: 0,
            lost_handbacks: 0,
            created_at: now,
            queued_at: now,
            finalized_at: Some(now),
        }
    }

    #[test]
    fn parked_work_reads_queued_whatever_its_row_says() {
        use broccoli_api_types::visibility::{ClosedBy, ClosedReason, Provided};
        let parked = ClosedBy {
            plugin_id: "p".into(),
            provides: Provided::ContestType,
            reason: ClosedReason::Disabled,
        };
        for status in [
            SubmissionStatus::Pending,
            SubmissionStatus::Compiling,
            SubmissionStatus::Running,
            SubmissionStatus::Queued,
        ] {
            assert_eq!(
                shown_status(status, Some(&parked)),
                SubmissionStatus::Queued
            );
            assert_eq!(shown_status(status, None), status);
        }
    }

    #[test]
    fn an_undecided_system_error_shows_the_attempt_its_submission_shows() {
        let sub = submission_row(SubmissionStatus::Running);
        let shown = as_its_submission_shows(system_error(true, false), &sub);
        assert_eq!(shown.status, SubmissionStatus::Running);
        assert_eq!(shown.verdict, None);
        assert_eq!(shown.error_code, None);
        assert_eq!(shown.error_message, None);
        assert!(!shown.is_finalized);
        assert_eq!(shown.finalized_at, None);
    }

    /// A replacement's undecided error shows as an attempt in flight, though
    /// its submission shows the final result it would replace.
    #[test]
    fn an_undecided_replacement_shows_in_flight() {
        let undecided = submission_judgement::Model {
            apply_when_final: true,
            judge_epoch: 3,
            ..system_error(false, false)
        };
        let shown = as_its_submission_shows(undecided, &submission_row(SubmissionStatus::Judged));
        assert_eq!(shown.status, SubmissionStatus::Running);
        assert_eq!(shown.verdict, None);
        assert_eq!(shown.error_code, None);
        assert!(!shown.is_finalized);
        assert_eq!(shown.finalized_at, None);
    }

    #[test]
    fn a_standing_or_past_system_error_shows_as_it_is() {
        let sub = submission_row(SubmissionStatus::Running);
        for (is_current, error_stands) in [(true, true), (false, false)] {
            let judgement = system_error(is_current, error_stands);
            let shown = as_its_submission_shows(judgement.clone(), &sub);
            assert_eq!(shown, judgement);
        }
        // Its submission already shows it as the final result: decided.
        let judgement = system_error(true, false);
        let shown = as_its_submission_shows(
            judgement.clone(),
            &submission_row(SubmissionStatus::SystemError),
        );
        assert_eq!(shown, judgement);
    }
}
