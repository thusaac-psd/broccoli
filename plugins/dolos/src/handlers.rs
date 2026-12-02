//! HTTP handler logic, kept off wasm so it unit-tests on the host. The
//! `#[plugin_fn]` wrappers in `lib.rs` adapt these to the WASM ABI. Every
//! route addresses a contest the host has already resolved, and the
//! manifest gates each on its permission.

use broccoli_server_sdk::prelude::*;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::config;
use crate::jobs::{self, Trigger};
use crate::refusal::Refusal;
use crate::store::{self, PairQuery, Review};

/// At most this many pairs are reviewed in one request.
pub const MAX_BULK_REVIEW: usize = 1000;
/// Review notes longer than this are refused.
pub const MAX_NOTE_LEN: usize = 2000;

fn ok(body: serde_json::Value) -> Result<PluginHttpResponse, ApiError> {
    Ok(PluginHttpResponse {
        status: 200,
        body: Some(body),
        per_viewer: false,
    })
}

fn bad_filter(name: &str) -> ApiError {
    PluginHttpResponse::refuse(
        400,
        Refusal::InvalidFilter,
        format!("Invalid filter: {name}"),
    )
    .into()
}

fn parse_body<T: DeserializeOwned>(req: &PluginHttpRequest) -> Result<T, ApiError> {
    let value = req.body.clone().unwrap_or(serde_json::Value::Null);
    let value = if value.is_null() {
        serde_json::json!({})
    } else {
        value
    };
    serde_json::from_value(value).map_err(|e| {
        PluginHttpResponse::refuse(
            400,
            Refusal::InvalidRequestBody,
            format!("Invalid request body: {e}"),
        )
        .into()
    })
}

fn query_opt<T: std::str::FromStr>(
    req: &PluginHttpRequest,
    name: &str,
) -> Result<Option<T>, ApiError> {
    match req.query.get(name).map(String::as_str) {
        None | Some("") => Ok(None),
        Some(raw) => raw.parse().map(Some).map_err(|_| bad_filter(name)),
    }
}

/// The pair list's filters, from the query string.
pub fn pair_query(req: &PluginHttpRequest) -> Result<PairQuery, ApiError> {
    let review = match req.query.get("review").map(String::as_str) {
        None | Some("") | Some("all") => None,
        Some(raw) => Some(Review::parse(raw).ok_or_else(|| bad_filter("review"))?),
    };
    let min_similarity = match query_opt::<f64>(req, "min_similarity")? {
        None => None,
        Some(percent) if (0.0..=100.0).contains(&percent) => Some(percent / 100.0),
        Some(_) => return Err(bad_filter("min_similarity")),
    };
    Ok(PairQuery {
        problem_id: query_opt(req, "problem_id")?,
        user_id: query_opt(req, "user_id")?,
        with_user_id: query_opt(req, "with_user_id")?,
        review,
        min_similarity,
        search: req.query.get("search").cloned(),
        sort_by: req.query.get("sort_by").cloned().unwrap_or_default(),
        sort_order: req.query.get("sort_order").cloned().unwrap_or_default(),
        page: query_opt(req, "page")?.unwrap_or(1).clamp(1, 1_000_000),
        per_page: query_opt(req, "per_page")?.unwrap_or(25).clamp(1, 200),
    })
}

/// Every problem's check status, the contest's settings and whether it has
/// ended.
pub fn handle_overview(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest = req.contest()?;
    let cfg = config::load(host, contest.id)?;
    let problems = store::problem_statuses(host, contest.id, cfg.flag_fraction())?;
    #[derive(Deserialize)]
    struct Ended {
        ended: bool,
        auto_queued: bool,
    }
    let mut p = Params::new();
    let c = p.bind(contest.id);
    // The contest closes on its clock: a pause moves its end later, and it
    // runs until its latest starter has had the full length.
    let ended: Option<Ended> = host.db.query_one_with_args(
        &format!(
            "SELECT (SELECT {end} <= {now} FROM contest ct WHERE ct.id = {c}) AS ended, \
             EXISTS (SELECT 1 FROM dolos_auto WHERE contest_id = {c}) AS auto_queued",
            end = broccoli_server_sdk::contest::closes_ms_sql("ct", "NOW()"),
            now = broccoli_server_sdk::contest::instant_ms_sql("NOW()"),
        ),
        &p.into_args(),
    )?;
    let (ended, auto_queued) = ended.map_or((false, false), |e| (e.ended, e.auto_queued));
    ok(serde_json::json!({
        "data": {
            "problems": problems,
            "flag_threshold": cfg.flag_threshold,
            "min_similarity": cfg.min_similarity,
            "auto_check": cfg.auto_check,
            "contest_ended": ended,
            "auto_queued": auto_queued,
        }
    }))
}

#[derive(Debug, Deserialize)]
struct RunRequest {
    /// The problems to check; every problem of the contest when left out.
    #[serde(default)]
    problem_ids: Option<Vec<i32>>,
}

/// Queue a check of the given problems, or all of them.
pub fn handle_start_runs(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = req.contest()?.id;
    let body: RunRequest = parse_body(req)?;
    let all = jobs::contest_problem_ids(host, contest_id)?;
    let problems = match body.problem_ids {
        None => all,
        Some(ids) => {
            if let Some(stray) = ids.iter().find(|id| !all.contains(id)) {
                return Err(PluginHttpResponse::refuse(
                    400,
                    Refusal::ProblemNotInContest,
                    format!("Problem {stray} is not part of this contest"),
                )
                .into());
            }
            ids
        }
    };
    if problems.is_empty() {
        return Err(PluginHttpResponse::refuse(
            400,
            Refusal::NothingToCheck,
            "The contest has no problems to check",
        )
        .into());
    }
    let queued = jobs::queue_runs(host, contest_id, &problems, Trigger::Manual, req.user_id())?;
    ok(serde_json::json!({ "data": { "queued": queued } }))
}

/// A page of pairs, most similar first unless asked otherwise.
pub fn handle_list_pairs(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = req.contest()?.id;
    let q = pair_query(req)?;
    let (rows, total) = store::list_pairs(host, contest_id, &q)?;
    let total_pages = ((total + q.per_page - 1) / q.per_page).max(1);
    ok(serde_json::json!({
        "data": rows,
        "pagination": {
            "page": q.page,
            "per_page": q.per_page,
            "total": total,
            "total_pages": total_pages,
        }
    }))
}

/// One pair with both sources and the matched fragments.
pub fn handle_get_pair(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = req.contest()?.id;
    let pair_id: i64 = req.param("pair_id")?;
    let Some(row) = store::get_pair(host, contest_id, pair_id)? else {
        return Err(
            PluginHttpResponse::refuse(404, Refusal::PairNotFound, "Pair not found").into(),
        );
    };
    let left_source = jobs::joined_source(&row.left_files)?;
    let right_source = jobs::joined_source(&row.right_files)?;
    ok(serde_json::json!({
        "data": {
            "pair": row.pair,
            "left_total": row.left_total,
            "right_total": row.right_total,
            "fragments": row.fragments,
            "left": { "language": row.left_language, "source": left_source },
            "right": { "language": row.right_language, "source": right_source },
        }
    }))
}

/// Contestants linked by flagged pairs.
pub fn handle_clusters(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = req.contest()?.id;
    let cfg = config::load(host, contest_id)?;
    let threshold = match query_opt::<f64>(req, "min_similarity")? {
        None => cfg.flag_fraction(),
        Some(percent) if (0.0..=100.0).contains(&percent) => percent / 100.0,
        Some(_) => return Err(bad_filter("min_similarity")),
    };
    let clusters = store::clusters(host, contest_id, query_opt(req, "problem_id")?, threshold)?;
    ok(serde_json::json!({ "data": clusters }))
}

#[derive(Debug, Deserialize)]
struct ReviewRequest {
    pair_ids: Vec<i64>,
    status: String,
    #[serde(default)]
    note: Option<String>,
}

/// Mark pairs confirmed, dismissed or back to unreviewed.
pub fn handle_review(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = req.contest()?.id;
    let reviewer = req.require_user_id()?;
    let body: ReviewRequest = parse_body(req)?;
    let invalid = |why: &str| -> ApiError {
        PluginHttpResponse::refuse(400, Refusal::InvalidRequestBody, why.to_string()).into()
    };
    let review = Review::parse(&body.status).ok_or_else(|| invalid("Unknown review status"))?;
    if body.pair_ids.is_empty() || body.pair_ids.len() > MAX_BULK_REVIEW {
        return Err(invalid("Review between 1 and 1000 pairs at a time"));
    }
    if body
        .note
        .as_ref()
        .is_some_and(|n| n.chars().count() > MAX_NOTE_LEN)
    {
        return Err(invalid("The note is too long"));
    }
    let updated = store::set_reviews(
        host,
        contest_id,
        &body.pair_ids,
        review,
        body.note.as_deref(),
        reviewer,
    )?;
    ok(serde_json::json!({ "data": { "updated": updated } }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn req(query: &[(&str, &str)]) -> PluginHttpRequest {
        let query: HashMap<String, String> = query
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        serde_json::from_value(serde_json::json!({
            "method": "GET",
            "path": "/",
            "query": query,
        }))
        .unwrap()
    }

    #[test]
    fn the_pair_query_reads_its_filters() {
        let q = pair_query(&req(&[
            ("problem_id", "4"),
            ("review", "confirmed"),
            ("min_similarity", "80"),
            ("search", "alice"),
            ("user_id", "7"),
            ("with_user_id", "9"),
            ("page", "2"),
            ("per_page", "500"),
        ]))
        .unwrap();
        assert_eq!(q.problem_id, Some(4));
        assert_eq!(q.review, Some(Review::Confirmed));
        assert_eq!(q.min_similarity, Some(0.8));
        assert_eq!(q.search.as_deref(), Some("alice"));
        assert_eq!((q.user_id, q.with_user_id), (Some(7), Some(9)));
        // A page far past the end must not overflow the offset.
        let far = pair_query(&req(&[("page", "2147483647"), ("per_page", "200")])).unwrap();
        assert_eq!(far.page, 1_000_000);
        assert_eq!((q.page, q.per_page), (2, 200));
    }

    #[test]
    fn a_bad_filter_is_refused_not_ignored() {
        for query in [
            [("review", "guilty")],
            [("min_similarity", "120")],
            [("problem_id", "A")],
        ] {
            let err = pair_query(&req(&query)).unwrap_err();
            assert_eq!(err.into_response().status, 400, "{query:?}");
        }
    }

    #[test]
    fn empty_filters_mean_no_filter() {
        let q = pair_query(&req(&[("review", "all"), ("problem_id", "")])).unwrap();
        assert_eq!((q.review, q.problem_id), (None, None));
    }
}
