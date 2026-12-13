//! Staff views of submitted versions, library hits and common passages.
//! Only a detail request returns source bodies. Size and elapsed time are
//! calculated for the visible page after filtering and numbering attempts.

use broccoli_server_sdk::prelude::*;
use serde_json::{Value, json};

use crate::engine::{Document, Grammar, Options, coverage::Counts};
use crate::handlers::{ok, pair_query, query_opt};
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
                'bytes', (SELECT COALESCE(sum(octet_length(f->>'content')),0)
                          FROM jsonb_array_elements(s.files) f))
                FROM submission s JOIN contest c ON c.id=s.contest_id
                LEFT JOIN contest_user cu ON cu.contest_id=c.id AND cu.user_id=s.user_id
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
    let result: Page = host
        .db
        .query_one_with_args(&sql, &p.into_args())?
        .ok_or_else(missing)?;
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

#[derive(serde::Deserialize)]
struct Version {
    id: i32,
    language: String,
    files: Value,
}

pub fn history_detail(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let id: i32 = req.param("submission_id")?;
    let other = query_opt::<i32>(req, "with")?.unwrap_or(id);
    // Both ids must belong to the same contestant, problem and contest.
    let versions: Vec<Version> = host.db.query_with_args(
        "SELECT s.id,s.language,s.files FROM submission s
         JOIN submission t ON t.id=$2 AND t.contest_id=s.contest_id AND t.problem_id=s.problem_id AND t.user_id=s.user_id
         JOIN contest_problem cp ON cp.contest_id=s.contest_id AND cp.problem_id=s.problem_id
         WHERE s.contest_id=$1 AND s.id IN ($2,$3)",
        &[req.contest()?.id, id, other],
    )?;
    let source = |id| -> Result<_, ApiError> {
        let v = versions.iter().find(|v| v.id == id).ok_or_else(missing)?;
        Ok((v.language.as_str(), jobs::joined_source(&v.files)?))
    };
    let (language, right) = source(id)?;
    let (older_language, left) = source(other)?;
    let grammar = Grammar::for_language(language);
    let coverage = if grammar == Grammar::for_language(older_language) && other != id {
        let counts =
            |text: &str| Counts::from(&Document::parse(0, grammar, text, &Options::default()));
        counts(&left).coverage(&counts(&right))
    } else {
        None
    };
    ok(json!({"data": {
        "left": {"id":other, "language":older_language, "source":left},
        "right": {"id":id, "language":language, "source":right},
        "coverage": coverage
    }}))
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
