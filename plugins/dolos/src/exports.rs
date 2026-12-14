//! The plugin proxy returns JSON. Freeze a report in one database statement,
//! then let its owner download bounded pages and encode the CSV locally.

use broccoli_server_sdk::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::handlers::{match_query, ok, parse_body};
use crate::references::{MATCH_COLS, MATCH_JOINS, MATCH_ORDER, MATCH_REVIEW, match_where};
use crate::refusal::Refusal;
use crate::store::{PAIR_COLS, PAIR_JOINS, REVIEW_JOIN, pair_order, pair_where};

const PAGE_SIZE: usize = 128;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Pairs,
    Matches,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    kind: Kind,
    /// Absent for the entire query, including when the query has no filters.
    ids: Option<Vec<i64>>,
}

#[derive(Deserialize)]
struct ExportId {
    id: String,
}

/// Use the list projections so neither sources nor matched fragments enter the snapshot.
pub fn create(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let contest = req.contest()?.id;
    let owner = req.require_user_id()?;
    let Export { kind, ids } = parse_body(req)?;
    if ids.as_ref().is_some_and(Vec::is_empty) {
        return Err(PluginHttpResponse::refuse(
            400,
            Refusal::InvalidRequestBody,
            "Select at least one row",
        )
        .into());
    }
    let config = crate::config::load(host, contest)?;
    let mut p = Params::new();
    let (columns, from, filters, order, key, threshold) = match kind {
        Kind::Pairs => {
            let q = crate::handlers::flagged_pair_query(req, &config)?;
            (
                format!(
                    "{PAIR_COLS}, pr.run_id, ls.language AS left_language, \
                     rs.language AS right_language, \
                     (SELECT {} FROM dolos_run run WHERE run.id = pr.run_id) AS flag_at",
                    config.flagging().sql("run")
                ),
                format!(
                    "dolos_pair pr {PAIR_JOINS} {REVIEW_JOIN}
                         LEFT JOIN submission ls ON ls.id = pr.left_submission
                         LEFT JOIN submission rs ON rs.id = pr.right_submission"
                ),
                pair_where(&mut p, contest, &q),
                pair_order(&q),
                "pr.id",
                config.flag_threshold,
            )
        }
        Kind::Matches => (
            format!("{MATCH_COLS}, m.run_id, m.pass_id, s.language"),
            format!(
                "dolos_published_match m {MATCH_JOINS} {MATCH_REVIEW}
                     LEFT JOIN submission s ON s.id = m.submission_id"
            ),
            match_where(&mut p, contest, &match_query(req)?),
            MATCH_ORDER.to_owned(),
            "m.id",
            config.reference_flag_threshold,
        ),
    };
    // A re-check may invalidate even a subset of the selection. Publish all
    // selected IDs or none, so a stale selection never yields a partial file.
    let (selection, complete) = match &ids {
        Some(ids) => (
            format!(
                "AND {key} IN (SELECT jsonb_array_elements_text({}::jsonb)::bigint)",
                p.bind(json!(ids))
            ),
            format!(
                "WHERE (SELECT count(*) FROM ranked) = {}",
                p.bind(ids.len() as i64)
            ),
        ),
        None => (String::new(), String::new()),
    };
    let ExportId { id } = host
        .db
        .query_one("SELECT gen_random_uuid()::text AS id")?
        .ok_or_else(|| SdkError::Other("Missing export ID".into()))?;
    let sql = format!(
        r#"WITH ranked AS (
              SELECT {columns}, reviewer.username AS reviewer,
                     to_char(rv.reviewed_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS reviewed_at_utc,
                     row_number() OVER (ORDER BY {order}) - 1 AS n
                FROM {from}
                LEFT JOIN "user" reviewer ON reviewer.id = rv.reviewed_by
                {filters} {selection}
           )
           INSERT INTO dolos_export_page (export_id, page, contest_id, owner_id, data)
           SELECT {}, (n / {PAGE_SIZE}) + 1, {}, {},
                  jsonb_agg(to_jsonb(ranked) - 'n' ORDER BY n)
             FROM ranked {complete}
            GROUP BY n / {PAGE_SIZE}"#,
        p.bind(id.as_str()),
        p.bind(contest),
        p.bind(owner),
    );
    let pages = host.db.execute_with_args(&sql, &p.into_args())?;
    if pages == 0 && ids.is_some() {
        return Err(PluginHttpResponse::refuse(
            409,
            Refusal::SelectionChanged,
            "The selection changed",
        )
        .into());
    }
    ok(json!({"data": {"id":id, "pages":pages, "threshold":threshold}}))
}

/// A snapshot belongs to the requesting reviewer in this contest only.
pub fn page(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let mut p = Params::new();
    let sql = format!(
        "SELECT data FROM dolos_export_page
         WHERE contest_id = {} AND owner_id = {} AND export_id = {} AND page = {}
           AND expires_at > NOW()",
        p.bind(req.contest()?.id),
        p.bind(req.require_user_id()?),
        p.bind(req.param::<String>("export_id")?),
        p.bind(req.param::<i32>("page")?),
    );
    let row = host
        .db
        .query_one_with_args::<Value>(&sql, &p.into_args())?
        .ok_or_else(|| {
            PluginHttpResponse::refuse(404, Refusal::ExportNotFound, "Export unavailable")
        })?;
    ok(row)
}
