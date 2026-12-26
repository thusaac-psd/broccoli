//! HTTP handler logic, kept off wasm so it unit-tests on the host. The
//! `#[plugin_fn]` wrappers in `lib.rs` adapt these to the WASM ABI. Every
//! route addresses a contest the host has already resolved, and the
//! manifest gates each on its permission.

use std::collections::HashSet;

use broccoli_server_sdk::prelude::*;
use serde::{Deserialize, Serialize};

use crate::config;
use crate::engine::analyze::{Document, Options, fragments};
use crate::engine::tokenize::Grammar;
use crate::jobs::{self, Trigger};
use crate::references::{self, MatchQuery, MatchRow, NewReference, ReferenceRow};
use crate::refusal::Refusal;
use crate::store::{self, Cluster, PairQuery, PairRow, Review, StoredFragment};

/// At most this many pairs are reviewed in one request.
pub const MAX_BULK_REVIEW: usize = 1000;
/// Review notes longer than this are refused.
pub const MAX_NOTE_LEN: usize = 2000;

/// The body of every answer but a page's.
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Data<T> {
    pub data: T,
}

pub(crate) fn data<T>(data: T) -> Result<Answer<Data<T>>, ApiError> {
    Ok(Answer(Data { data }))
}

/// A page of a list.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Page<T> {
    pub data: Vec<T>,
    pub pagination: Pagination,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Pagination {
    pub page: i64,
    pub per_page: i64,
    pub total: i64,
    pub total_pages: i64,
}

impl Pagination {
    pub fn of(total: i64, page: i64, per_page: i64) -> Self {
        Self {
            page,
            per_page,
            total,
            total_pages: ((total + per_page - 1) / per_page).max(1),
        }
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Updated {
    pub updated: u64,
}

fn bad_filter(name: &str) -> ApiError {
    PluginHttpResponse::refuse(
        400,
        Refusal::InvalidFilter,
        format!("Invalid filter: {name}"),
    )
    .into()
}

pub(crate) fn query_opt<T: std::str::FromStr>(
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
        flagged: None,
        undismissed: false,
        search: req.query.get("search").cloned(),
        sort_by: req.query.get("sort_by").cloned().unwrap_or_default(),
        sort_order: req.query.get("sort_order").cloned().unwrap_or_default(),
        page: query_opt(req, "page")?.unwrap_or(1).clamp(1, 1_000_000),
        per_page: query_opt(req, "per_page")?.unwrap_or(25).clamp(1, 200),
    })
}

/// The pair list's filters, with `flagged=true` read as the contest flags.
pub fn flagged_pair_query(
    req: &PluginHttpRequest,
    cfg: &config::SimilarityConfig,
) -> Result<PairQuery, ApiError> {
    let mut q = pair_query(req)?;
    if query_opt::<bool>(req, "flagged")? == Some(true) {
        q.flagged = Some(cfg.flagging());
    }
    Ok(q)
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Overview {
    problems: Vec<store::ProblemStatus>,
    /// Percent: the threshold of a problem that has none of its own.
    flag_threshold: u32,
    /// Whether each problem is flagged from its own threshold.
    flag_per_problem: bool,
    /// Percent.
    reference_flag_threshold: u32,
    import_options: crate::archive::ImportOptions,
    /// Percent.
    min_similarity: u32,
    auto_check: bool,
    contest_ended: bool,
    auto_queued: bool,
}

/// Every problem's check status, the contest's settings and whether it has
/// ended.
pub fn handle_overview(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Data<Overview>>, ApiError> {
    let contest = req.contest()?;
    let cfg = config::load(host, contest.id)?;
    let problems = store::problem_statuses(
        host,
        contest.id,
        cfg.flagging(),
        f64::from(cfg.reference_flag_threshold) / 100.0,
    )?;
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
    data(Overview {
        problems,
        flag_threshold: cfg.flag_threshold,
        flag_per_problem: cfg.flag_per_problem,
        reference_flag_threshold: cfg.reference_flag_threshold,
        import_options: crate::archive::options(),
        min_similarity: cfg.min_similarity,
        auto_check: cfg.auto_check,
        contest_ended: ended,
        auto_queued,
    })
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RunRequest {
    /// The problems to check; every problem of the contest when left out.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    problem_ids: Option<Vec<i32>>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Queued {
    queued: u64,
}

/// Queue a check of the given problems, or all of them.
pub fn handle_start_runs(
    host: &Host,
    req: &PluginHttpRequest,
    body: RunRequest,
) -> Result<Answer<Data<Queued>>, ApiError> {
    let contest_id = req.contest()?.id;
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
    data(Queued { queued })
}

/// A page of pairs, most similar first unless asked otherwise.
pub fn handle_list_pairs(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Page<PairRow>>, ApiError> {
    let contest_id = req.contest()?.id;
    let q = flagged_pair_query(req, &config::load(host, contest_id)?)?;
    let (rows, total) = store::list_pairs(host, contest_id, &q)?;
    Ok(Answer(Page {
        data: rows,
        pagination: Pagination::of(total, q.page, q.per_page),
    }))
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SubmissionLinks {
    /// The strongest pairs holding each submission, most similar first.
    pairs: Vec<PairRow>,
    /// Each submission's closest reference, most similar first.
    matches: Vec<MatchRow>,
    /// What the AI signals list flags each submission for.
    flags: Vec<crate::habits::Flags>,
}

/// What the current results say about each of the submissions in `ids` (a
/// comma-separated list, at most a timeline page): the strongest pairs that
/// hold it, with when both sides were submitted, its closest reference, and
/// what the AI signals list flags it for.
pub fn handle_submission_links(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Data<SubmissionLinks>>, ApiError> {
    let contest_id = req.contest()?.id;
    let ids = submission_ids(req.query.get("ids").map_or("", String::as_str))?;
    let pairs = store::pairs_of_submissions(host, contest_id, &ids)?;
    let matches = references::matches_of_submissions(host, contest_id, &ids)?;
    let cfg = config::load(host, contest_id)?;
    let flags = crate::habits::flags_of(
        host,
        contest_id,
        cfg.habit_flag_one_in,
        &cfg.markers(),
        &ids,
    )?;
    data(SubmissionLinks {
        pairs,
        matches,
        flags,
    })
}

/// The submission ids of a `ids` filter: positive, at most
/// [`store::MAX_LINKED_SUBMISSIONS`] of them.
pub fn submission_ids(raw: &str) -> Result<Vec<i32>, ApiError> {
    let ids = raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.parse::<i32>().ok().filter(|id| *id > 0))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| bad_filter("ids"))?;
    if ids.len() > store::MAX_LINKED_SUBMISSIONS {
        return Err(bad_filter("ids"));
    }
    Ok(ids)
}

/// One of two programs shown side by side.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Program {
    language: String,
    source: String,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PairDetail {
    pair: PairRow,
    left_total: i32,
    right_total: i32,
    fragments: Vec<StoredFragment>,
    left: Program,
    right: Program,
}

/// One pair with both sources and the matched fragments.
pub fn handle_get_pair(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Data<PairDetail>>, ApiError> {
    let contest_id = req.contest()?.id;
    let pair_id: i64 = req.param("pair_id")?;
    let Some(row) = store::get_pair(host, contest_id, pair_id)? else {
        return Err(
            PluginHttpResponse::refuse(404, Refusal::PairNotFound, "Pair not found").into(),
        );
    };
    let left_source = jobs::joined_source(&row.left_files)?;
    let right_source = jobs::joined_source(&row.right_files)?;
    data(PairDetail {
        pair: row.pair,
        left_total: row.left_total,
        right_total: row.right_total,
        fragments: row.fragments,
        left: Program {
            language: row.left_language,
            source: left_source,
        },
        right: Program {
            language: row.right_language,
            source: right_source,
        },
    })
}

/// Contestants linked by flagged pairs.
pub fn handle_clusters(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Data<Vec<Cluster>>>, ApiError> {
    let contest_id = req.contest()?.id;
    let cfg = config::load(host, contest_id)?;
    let linked = match query_opt::<f64>(req, "min_similarity")? {
        None => store::Linked::Flagged(cfg.flagging()),
        Some(percent) if (0.0..=100.0).contains(&percent) => store::Linked::From(percent / 100.0),
        Some(_) => return Err(bad_filter("min_similarity")),
    };
    let clusters = store::clusters(host, contest_id, query_opt(req, "problem_id")?, linked)?;
    data(clusters)
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReviewRequest {
    pair_ids: Vec<i64>,
    status: Review,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    note: Option<String>,
}

/// What a review reached. A newer check can replace what the reviewer read;
/// the decision is then stored on nothing, and they are told.
fn reviewed(updated: u64) -> Result<Answer<Data<Updated>>, ApiError> {
    if updated == 0 {
        return Err(PluginHttpResponse::refuse(
            409,
            Refusal::SelectionChanged,
            "A newer check replaced these results",
        )
        .into());
    }
    data(Updated { updated })
}

/// Mark pairs confirmed, dismissed or back to unreviewed.
pub fn handle_review(
    host: &Host,
    req: &PluginHttpRequest,
    body: ReviewRequest,
) -> Result<Answer<Data<Updated>>, ApiError> {
    let contest_id = req.contest()?.id;
    let reviewer = req.require_user_id()?;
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
        body.status,
        body.note.as_deref(),
        reviewer,
    )?;
    reviewed(updated)
}

/// The match list's filters, from the query string.
pub fn match_query(req: &PluginHttpRequest) -> Result<MatchQuery, ApiError> {
    let pairs = pair_query(req)?;
    Ok(MatchQuery {
        problem_id: pairs.problem_id,
        user_id: pairs.user_id,
        review: pairs.review,
        min_similarity: pairs.min_similarity,
        search: pairs.search,
        page: pairs.page,
        per_page: pairs.per_page,
    })
}

fn invalid(why: &str) -> ApiError {
    PluginHttpResponse::refuse(400, Refusal::InvalidRequestBody, why.to_string()).into()
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReferenceBrief {
    contest_id: i32,
    problems: Vec<references::ProblemBrief>,
    /// Languages contestants submitted in, most used first.
    languages: Vec<String>,
}

/// What a reference generator needs: every problem with its statement, and
/// the languages contestants submit in.
pub fn handle_reference_brief(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Data<ReferenceBrief>>, ApiError> {
    let contest = req.contest()?;
    let problems = references::problem_briefs(host, contest.id)?;
    let languages = references::submitted_languages(host, contest.id)?;
    data(ReferenceBrief {
        contest_id: contest.id,
        problems,
        languages,
    })
}

/// The contest's references, without their source.
pub fn handle_list_references(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Data<Vec<ReferenceRow>>>, ApiError> {
    let contest_id = req.contest()?.id;
    let rows = references::list(host, contest_id, query_opt(req, "problem_id")?)?;
    data(rows)
}

/// One reference with its source.
pub fn handle_get_reference(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Data<references::ReferenceSource>>, ApiError> {
    let contest_id = req.contest()?.id;
    let id: i64 = req.param("reference_id")?;
    let Some(row) = references::get(host, contest_id, id)? else {
        return Err(PluginHttpResponse::refuse(
            404,
            Refusal::ReferenceNotFound,
            "Reference not found",
        )
        .into());
    };
    data(row)
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(untagged)]
pub enum AddReferencesRequest {
    Sources { references: Vec<NewReference> },
    Zip { zip: String },
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Added {
    added: u64,
    /// Already held.
    skipped: u64,
}

/// Add references to the contest's problems, skipping any already held.
pub fn handle_add_references(
    host: &Host,
    req: &PluginHttpRequest,
    body: AddReferencesRequest,
) -> Result<Answer<Data<Added>>, ApiError> {
    let contest_id = req.contest()?.id;
    let items = match body {
        AddReferencesRequest::Sources { references } => references,
        AddReferencesRequest::Zip { zip } => crate::archive::import(host, contest_id, &zip)?,
    };
    if items.is_empty() || items.len() > references::MAX_ADD {
        return Err(invalid("Add between 1 and 500 references at a time"));
    }
    let problems = jobs::contest_problem_ids(host, contest_id)?;
    for reference in &items {
        if !problems.contains(&reference.problem_id) {
            return Err(PluginHttpResponse::refuse(
                400,
                Refusal::ProblemNotInContest,
                format!(
                    "Problem {} is not part of this contest",
                    reference.problem_id
                ),
            )
            .into());
        }
        if references::invalid_reason(reference).is_some() {
            return Err(crate::archive::invalid());
        }
    }
    let added = references::add(host, contest_id, &items, req.user_id())?;
    let skipped = items.len() as u64 - added;
    data(Added { added, skipped })
}

/// Update a reference on its own problem.
pub fn handle_edit_reference(
    host: &Host,
    req: &PluginHttpRequest,
    item: NewReference,
) -> Result<Answer<Data<Updated>>, ApiError> {
    if references::invalid_reason(&item).is_some() {
        return Err(crate::archive::invalid());
    }
    let contest = req.contest()?.id;
    references::edit(host, contest, req.param("reference_id")?, item)?;
    data(Updated { updated: 1 })
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DeleteReferencesRequest {
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    ids: Option<Vec<i64>>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    problem_id: Option<i32>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Deleted {
    deleted: u64,
}

/// Delete references by id, or every reference of a problem.
pub fn handle_delete_references(
    host: &Host,
    req: &PluginHttpRequest,
    body: DeleteReferencesRequest,
) -> Result<Answer<Data<Deleted>>, ApiError> {
    let contest_id = req.contest()?.id;
    if body.ids.is_none() && body.problem_id.is_none() {
        return Err(invalid("Name the references or the problem to delete"));
    }
    if body
        .ids
        .as_ref()
        .is_some_and(|ids| ids.is_empty() || ids.len() > references::MAX_ADD)
    {
        return Err(invalid("Delete between 1 and 500 references at a time"));
    }
    let deleted = references::delete(host, contest_id, body.ids.as_deref(), body.problem_id)?;
    data(Deleted { deleted })
}

/// A page of contestants' closest references, most similar first.
pub fn handle_list_matches(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Page<MatchRow>>, ApiError> {
    let contest_id = req.contest()?.id;
    let q = match_query(req)?;
    let (rows, total) = references::list_matches(host, contest_id, &q)?;
    Ok(Answer(Page {
        data: rows,
        pagination: Pagination::of(total, q.page, q.per_page),
    }))
}

/// A [`Page`] of the AI signals list, with what it is judged from.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct HabitPage {
    data: Vec<crate::habits::Flagged>,
    pagination: Pagination,
    profile: crate::habits::ProfileStatus,
    flag_one_in: u32,
    /// Rows across the contest with no decision on what they show now.
    to_review: i64,
    /// Problems whose accepted submissions have a structure score.
    structure_problems: i64,
    structure_needs: StructureNeeds,
}

/// What a problem needs before its structure is scored.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct StructureNeeds {
    references: usize,
    submissions: usize,
}

/// A page of submissions flagged by their coding habits, with the state of
/// the contest's profile.
pub fn handle_list_habits(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<HabitPage>, ApiError> {
    let contest_id = req.contest()?.id;
    let cfg = crate::config::load(host, contest_id)?;
    let pairs = pair_query(req)?;
    let q = crate::habits::HabitQuery {
        problem_id: pairs.problem_id,
        user_id: pairs.user_id,
        review: pairs.review,
        search: pairs.search,
        page: pairs.page,
        per_page: pairs.per_page,
    };
    let (rows, counts, profile) =
        crate::habits::list(host, contest_id, cfg.habit_flag_one_in, &cfg.markers(), &q)?;
    Ok(Answer(HabitPage {
        data: rows,
        pagination: Pagination::of(counts.total, q.page, q.per_page),
        profile,
        flag_one_in: cfg.habit_flag_one_in,
        to_review: counts.to_review,
        structure_problems: counts.structure_problems,
        structure_needs: StructureNeeds {
            references: crate::engine::structure::FIT_REFERENCES,
            submissions: crate::engine::structure::FIT_SUBMISSIONS,
        },
    }))
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Likeness {
    problem_id: i32,
    label: Option<String>,
    title: Option<String>,
    user_id: i32,
    username: String,
    display_name: Option<String>,
    submission_id: i32,
    score: f64,
    alike: f64,
    reference_id: i64,
    reference_label: String,
    fragments: Vec<StoredFragment>,
    left: Program,
    right: Program,
}

/// A structure-scored submission beside the reference it is most like,
/// with the runs of code the two share.
pub fn handle_get_likeness(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Data<Likeness>>, ApiError> {
    let contest_id = req.contest()?.id;
    let submission_id: i32 = req.param("submission_id")?;
    let Some(row) = crate::habits::likeness(host, contest_id, submission_id)? else {
        return Err(PluginHttpResponse::refuse(
            404,
            Refusal::RecordNotFound,
            "No structure comparison for this submission",
        )
        .into());
    };
    let source = jobs::joined_source(&row.submission_files)?;
    let options = Options::default();
    let left = Document::parse(
        row.user_id,
        Grammar::for_language(&row.submission_language),
        &source,
        &options,
    );
    let right = Document::parse(
        0,
        Grammar::for_language(&row.reference_language),
        &row.reference_source,
        &options,
    );
    let fragments = fragments(&left.prints, &right.prints, &HashSet::new());
    data(Likeness {
        problem_id: row.problem_id,
        label: row.label,
        title: row.title,
        user_id: row.user_id,
        username: row.username,
        display_name: row.display_name,
        submission_id: row.submission_id,
        score: row.score,
        alike: row.alike,
        reference_id: row.reference_id,
        reference_label: row.reference_label,
        fragments: fragments.into_iter().map(StoredFragment::from).collect(),
        left: Program {
            language: row.submission_language,
            source,
        },
        right: Program {
            language: row.reference_language,
            source: row.reference_source,
        },
    })
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct MatchDetail {
    r#match: MatchRow,
    left_total: i32,
    right_total: i32,
    fragments: Vec<StoredFragment>,
    left: Program,
    right: Program,
}

/// One match with the submission, the reference and the matched fragments,
/// in the shape of a pair: the submission on the left.
pub fn handle_get_match(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Data<MatchDetail>>, ApiError> {
    let contest_id = req.contest()?.id;
    let match_id: i64 = req.param("match_id")?;
    let Some(row) = references::get_match(host, contest_id, match_id)? else {
        return Err(
            PluginHttpResponse::refuse(404, Refusal::MatchNotFound, "Match not found").into(),
        );
    };
    let source = jobs::joined_source(&row.submission_files)?;
    data(MatchDetail {
        left_total: row.submission_total,
        right_total: row.reference_total,
        fragments: row.fragments,
        left: Program {
            language: row.submission_language,
            source,
        },
        right: Program {
            language: row.r#match.reference_language.clone(),
            source: row.reference_source,
        },
        r#match: row.r#match,
    })
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct MatchReviewRequest {
    match_ids: Vec<i64>,
    status: Review,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    note: Option<String>,
}

/// Mark matches confirmed, dismissed or back to unreviewed.
pub fn handle_review_matches(
    host: &Host,
    req: &PluginHttpRequest,
    body: MatchReviewRequest,
) -> Result<Answer<Data<Updated>>, ApiError> {
    let contest_id = req.contest()?.id;
    let reviewer = req.require_user_id()?;
    if body.match_ids.is_empty() || body.match_ids.len() > MAX_BULK_REVIEW {
        return Err(invalid("Review between 1 and 1000 matches at a time"));
    }
    if body
        .note
        .as_ref()
        .is_some_and(|n| n.chars().count() > MAX_NOTE_LEN)
    {
        return Err(invalid("The note is too long"));
    }
    let updated = references::set_reviews(
        host,
        contest_id,
        &body.match_ids,
        body.status,
        body.note.as_deref(),
        reviewer,
    )?;
    reviewed(updated)
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct HabitReviewRequest {
    /// Each listed row, as its problem and contestant.
    rows: Vec<(i32, i32)>,
    status: Review,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    note: Option<String>,
}

/// Mark listed contestants' problems confirmed, dismissed or back to
/// unreviewed.
pub fn handle_review_habits(
    host: &Host,
    req: &PluginHttpRequest,
    body: HabitReviewRequest,
) -> Result<Answer<Data<Updated>>, ApiError> {
    let contest_id = req.contest()?.id;
    let reviewer = req.require_user_id()?;
    if body.rows.is_empty() || body.rows.len() > MAX_BULK_REVIEW {
        return Err(invalid("Review between 1 and 1000 rows at a time"));
    }
    if body
        .note
        .as_ref()
        .is_some_and(|n| n.chars().count() > MAX_NOTE_LEN)
    {
        return Err(invalid("The note is too long"));
    }
    let cfg = crate::config::load(host, contest_id)?;
    let updated = crate::habits::set_reviews(
        host,
        contest_id,
        cfg.habit_flag_one_in,
        &cfg.markers(),
        &body.rows,
        body.status,
        body.note.as_deref(),
        reviewer,
    )?;
    reviewed(updated)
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
    fn submission_ids_take_a_page_of_positive_ids() {
        assert_eq!(submission_ids("").unwrap(), Vec::<i32>::new());
        assert_eq!(submission_ids("3, 1,2,").unwrap(), vec![3, 1, 2]);
        for bad in ["1,x", "0", "-4", "99999999999"] {
            assert!(submission_ids(bad).is_err(), "{bad}");
        }
        let page = vec!["7"; store::MAX_LINKED_SUBMISSIONS].join(",");
        assert!(submission_ids(&page).is_ok());
        assert!(submission_ids(&format!("{page},7")).is_err());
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
