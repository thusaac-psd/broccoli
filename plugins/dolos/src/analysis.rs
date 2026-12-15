//! Staff views of submitted versions, library hits and common passages.
//! Only a detail request returns source bodies. Size and elapsed time are
//! calculated for the visible page after filtering and numbering attempts.

use broccoli_server_sdk::prelude::*;
use serde_json::{Value, json};

use crate::handlers::{ok, pair_query};
use crate::{jobs, refusal::Refusal, store};

pub(crate) fn missing() -> ApiError {
    PluginHttpResponse::refuse(404, Refusal::RecordNotFound, "This record is unavailable").into()
}

enum List {
    History,
    Common,
    Users(i64),
}

fn page(
    host: &Host,
    req: &PluginHttpRequest,
    rows: &str,
    order: &str,
    search: &str,
    list: List,
) -> Result<PluginHttpResponse, ApiError> {
    let contest = req.contest()?.id;
    let q = pair_query(req)?;
    let mut p = Params::new();
    let c = p.bind(contest);
    let mut filter = format!("cp.contest_id={c}");
    if let List::Users(id) = list {
        filter.push_str(&format!(" AND x.id={}", p.bind(id)));
    }
    if let Some(problem) = q.problem_id {
        filter.push_str(&format!(" AND cp.problem_id={}", p.bind(problem)));
    }
    if let Some(user) = q.user_id
        && matches!(list, List::History)
    {
        filter.push_str(&format!(" AND s.user_id={}", p.bind(user)));
    }
    if let Some(needle) = q.search.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        filter.push_str(&format!(
            " AND concat_ws(' ',cp.label,p.title,{search}) ILIKE {}",
            p.bind(store::like_pattern(needle))
        ));
    }
    let from = rows
        .replace("{where}", &filter)
        .replace("{latest}", &store::LATEST_RUNS.replace("{c}", &c));
    let limit = p.bind(q.per_page);
    let offset = p.bind((q.page - 1) * q.per_page);
    let row = match list {
        List::History => {
            let elapsed =
                broccoli_server_sdk::contest::participant_elapsed_ms_sql("c", "cu", "s.created_at");
            format!(
                "to_jsonb(m) || (SELECT jsonb_build_object(
                'elapsed_ms', ({elapsed})::bigint,
                'match_id', hit.id, 'match_similarity', hit.similarity,
                'bytes', (SELECT COALESCE(sum(octet_length(f->>'content')),0)
                          FROM jsonb_array_elements(s.files) f))
                FROM submission s JOIN contest c ON c.id=s.contest_id
                LEFT JOIN contest_user cu ON cu.contest_id=c.id AND cu.user_id=s.user_id
                LEFT JOIN dolos_published_match hit ON hit.contest_id = s.contest_id
                  AND hit.problem_id = s.problem_id AND hit.submission_id = s.id
                WHERE s.id=m.id)"
            )
        }
        List::Common | List::Users(_) => "to_jsonb(m)".into(),
    };
    let sql = format!(
        "WITH results AS ({from})
        SELECT (SELECT count(*) FROM results) AS total,
            COALESCE((SELECT json_agg({row}) FROM (SELECT * FROM results ORDER BY {order}
                LIMIT {limit} OFFSET {offset}) m),'[]'::json) AS data"
    );
    #[derive(serde::Deserialize)]
    struct Page {
        total: i64,
        data: Vec<Value>,
    }
    let mut result: Page = host
        .db
        .query_one_with_args(&sql, &p.into_args())?
        .ok_or_else(missing)?;
    if matches!(list, List::History) {
        // Each version says what the AI signals list flags it for.
        let ids: Vec<i32> = result
            .data
            .iter()
            .filter_map(|row| row["id"].as_i64().and_then(|id| i32::try_from(id).ok()))
            .collect();
        let cfg = crate::config::load(host, contest)?;
        let flags =
            crate::habits::flags_of(host, contest, cfg.habit_flag_one_in, &cfg.markers(), &ids)?;
        for row in &mut result.data {
            let kinds = flags
                .iter()
                .find(|f| row["id"].as_i64() == Some(i64::from(f.submission_id)))
                .map_or(&[][..], |f| &f.kinds[..]);
            row["ai_flags"] = json!(kinds);
        }
    }
    ok(json!({
        "data": result.data,
        "pagination": {
            "page": q.page,
            "per_page": q.per_page,
            "total": result.total,
            "total_pages": ((result.total + q.per_page - 1) / q.per_page).max(1)
        }
    }))
}

pub fn history(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    page(
        host,
        req,
        "SELECT s.id,s.user_id,u.username,u.display_name,s.problem_id,cp.label,p.title,s.language,
            s.verdict,s.status,s.score,s.created_at,
            row_number() OVER w AS attempt, lag(s.id) OVER w AS previous_id
         FROM submission s JOIN contest_problem cp ON cp.contest_id=s.contest_id AND cp.problem_id=s.problem_id
         JOIN problem p ON p.id=cp.problem_id JOIN \"user\" u ON u.id=s.user_id
         WHERE {where} WINDOW w AS (PARTITION BY s.user_id,s.problem_id ORDER BY s.created_at,s.id)",
        "username, user_id, label, problem_id, attempt",
        "u.username,u.display_name",
        List::History,
    )
}

/// Only the lines of an example in the contest's current check.
pub fn common_detail(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    #[derive(serde::Deserialize)]
    struct Example {
        files: Value,
        first_line: usize,
        last_line: usize,
    }
    let latest = store::LATEST_RUNS.replace("{c}", "$1");
    let sample: Example = host
        .db
        .query_one_with_args(
            &format!(
                "SELECT s.files, x.first_line, x.last_line FROM dolos_common x
             JOIN submission s ON s.id = x.submission_id AND s.contest_id = $1
             WHERE x.run_id IN ({latest}) AND x.id = $2"
            ),
            &[i64::from(req.contest()?.id), req.param::<i64>("sample_id")?],
        )?
        .ok_or_else(missing)?;
    let source = jobs::joined_source(&sample.files)?;
    let lines: Vec<_> = source
        .split('\n')
        .take(sample.last_line)
        .skip(sample.first_line.saturating_sub(1))
        .collect();
    ok(json!({"data": lines}))
}

pub fn common(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    page(
        host,
        req,
        "SELECT x.id,x.first_line,x.last_line,x.holders,x.length,x.submission_id,
            s.language,cp.problem_id,cp.label,p.title
         FROM dolos_common x JOIN dolos_run run ON run.id=x.run_id
         JOIN submission s ON s.id=x.submission_id AND s.contest_id=run.contest_id AND s.problem_id=run.problem_id
         JOIN contest_problem cp ON cp.contest_id=s.contest_id AND cp.problem_id=s.problem_id
         JOIN problem p ON p.id=s.problem_id
         WHERE {where} AND x.run_id IN ({latest})",
        "length DESC, holders DESC, id",
        "s.language",
        List::Common,
    )
}

/// A contestant appears once if any selected version shares a fingerprint
/// with this example. Different parts can have different holders.
pub fn shared_by(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    page(
        host,
        req,
        "SELECT u.id AS user_id,u.username,u.display_name
       FROM dolos_common x JOIN dolos_run run ON x.run_id=run.id
       JOIN contest_problem cp ON cp.contest_id=run.contest_id AND cp.problem_id=run.problem_id
       JOIN problem p ON p.id=cp.problem_id
       CROSS JOIN LATERAL jsonb_array_elements_text(x.shared_by) AS v(uid)
       JOIN \"user\" u ON u.id=v.uid::int
       WHERE {where} AND x.run_id IN ({latest})",
        "username,user_id",
        "u.username,u.display_name",
        List::Users(req.param("sample_id")?),
    )
}
