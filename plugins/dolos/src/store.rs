//! What the review pages read and write: per-problem status, the ranked pair
//! list, one pair with both sources, clusters, and reviews. Every read
//! covers the newest finished run of each problem only.

use std::collections::HashMap;

use broccoli_server_sdk::Host;
use broccoli_server_sdk::db::Params;
use broccoli_server_sdk::error::SdkError;
use serde::{Deserialize, Serialize};

use crate::config::Flagging;
use crate::engine;

/// The newest finished run of each problem of the contest bound at `$c`.
pub const LATEST_RUNS: &str = "SELECT DISTINCT ON (problem_id) id FROM dolos_run \
     WHERE contest_id = {c} AND status = 'done' ORDER BY problem_id, id DESC";

/// A reviewer's decision on a pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Review {
    Unreviewed,
    /// Reviewed and judged to be copied.
    Confirmed,
    /// Reviewed and judged a false positive.
    Dismissed,
}

impl Review {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "unreviewed" => Some(Self::Unreviewed),
            "confirmed" => Some(Self::Confirmed),
            "dismissed" => Some(Self::Dismissed),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unreviewed => "unreviewed",
            Self::Confirmed => "confirmed",
            Self::Dismissed => "dismissed",
        }
    }
}

/// Where a check or a comparison with the references is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Queued,
    Running,
    Done,
    Failed,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProblemStatus {
    pub problem_id: i32,
    pub label: String,
    pub title: String,
    pub run_id: Option<i64>,
    pub run_status: Option<RunStatus>,
    pub run_trigger: Option<crate::jobs::Trigger>,
    pub run_error: Option<String>,
    pub run_created_at: Option<String>,
    pub run_finished_at: Option<String>,
    pub submissions: Option<i32>,
    pub pairs: Option<i32>,
    /// The similarity the shown run's pairs are flagged from, 0..=1.
    pub flag_at: Option<f64>,
    /// Whether that threshold is the problem's own.
    pub flag_own: bool,
    /// Pairs at or above the flag threshold in the newest finished run.
    pub flagged: i64,
    pub flagged_unreviewed: i64,
    pub confirmed: i64,
    /// Whether a newer run than the one shown is queued or running.
    pub pending: bool,
    /// Whether a finished run's pairs are shown, even when a newer check
    /// failed.
    pub has_results: bool,
    /// Contestants' submissions the shown check did not see as they are now:
    /// sent, judged or rejudged since it started.
    pub outdated: i64,
    /// Reference solutions the problem holds now.
    pub reference_count: i64,
    /// The newest comparison can still be working while an older one is shown.
    pub reference_status: Option<RunStatus>,
    pub reference_error: Option<String>,
    pub reference_pass_id: Option<i64>,
    /// Contestants whose strongest match in the published pass is flagged.
    pub reference_flagged: i64,
    pub reference_flagged_unreviewed: i64,
}

pub(crate) const NEEDS_REVIEW: &str = "(rv.status IS NULL OR evidence.versions_changed)";
pub(crate) const REVIEW_JOIN: &str = "LEFT JOIN dolos_review rv ON rv.contest_id = pr.contest_id
    AND rv.problem_id = pr.problem_id AND rv.left_user = pr.left_user AND rv.right_user = pr.right_user
    CROSS JOIN LATERAL (SELECT rv.status IS NOT NULL AND
      (rv.left_submission, rv.right_submission) <> (pr.left_submission, pr.right_submission)
      AS versions_changed) evidence";

/// A decision belongs to the evidence the reviewer saw. Keep earlier
/// decisions visible, but include them only in the unreviewed filter.
pub(crate) fn review_filter(p: &mut Params, review: Review) -> String {
    if review == Review::Unreviewed {
        NEEDS_REVIEW.into()
    } else {
        format!(
            "NOT {NEEDS_REVIEW} AND rv.status = {}",
            p.bind(review.as_str())
        )
    }
}

/// Every problem of the contest with its newest run, finished or not.
pub fn problem_statuses(
    host: &Host,
    contest_id: i32,
    flagging: Flagging,
    reference_fraction: f64,
) -> Result<Vec<ProblemStatus>, SdkError> {
    let mut p = Params::new();
    let c = p.bind(contest_id);
    let latest = LATEST_RUNS.replace("{c}", &c);
    let sql = format!(
        r#"WITH shown AS ({latest}),
         newest AS (
           SELECT DISTINCT ON (problem_id) id, problem_id, status
           FROM dolos_run WHERE contest_id = {c} ORDER BY problem_id, id DESC
         ), counts AS (
           SELECT pr.problem_id,
             COUNT(*) FILTER (WHERE pr.similarity >= ({f})) AS flagged,
             COUNT(*) FILTER (WHERE pr.similarity >= ({f}) AND {NEEDS_REVIEW}) AS flagged_unreviewed,
             COUNT(*) FILTER (WHERE rv.status = 'confirmed' AND NOT {NEEDS_REVIEW}) AS confirmed
           FROM dolos_pair pr JOIN shown s ON s.id = pr.run_id
           JOIN dolos_run run ON run.id = pr.run_id
           {REVIEW_JOIN}
           GROUP BY pr.problem_id
         ), ref_counts AS (
           SELECT m.problem_id,
             COUNT(*) FILTER (WHERE m.similarity >= {rf}) AS reference_flagged,
             COUNT(*) FILTER (WHERE m.similarity >= {rf} AND {NEEDS_REVIEW})
               AS reference_flagged_unreviewed
           FROM dolos_published_match m {match_review}
           WHERE m.contest_id = {c} AND m.best
           GROUP BY m.problem_id
         ), refs AS (
           SELECT problem_id, COUNT(*) AS n FROM dolos_reference
           WHERE contest_id = {c} GROUP BY problem_id
         ), passes AS (
           SELECT DISTINCT ON (problem_id) problem_id, status, error
           FROM dolos_reference_pass WHERE contest_id = {c} ORDER BY problem_id, id DESC
         ), changed AS (
           SELECT s.problem_id, COUNT(*) AS n
           FROM shown JOIN dolos_run sr ON sr.id = shown.id
           JOIN submission s ON s.contest_id = {c} AND s.problem_id = sr.problem_id
           WHERE (s.id > sr.last_submission OR s.judged_at > sr.started_at) AND {by_contestant}
           GROUP BY s.problem_id
         )
         SELECT cp.problem_id, cp.label, p.title,
           d.id AS run_id, d.status AS run_status, d.trigger AS run_trigger, d.error AS run_error,
           to_char(d.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS run_created_at,
           to_char(d.finished_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS run_finished_at,
           d.submissions, d.pairs,
           (SELECT {f} FROM dolos_run run JOIN shown s ON s.id = run.id
            WHERE run.problem_id = cp.problem_id) AS flag_at,
           COALESCE((SELECT {own} FROM dolos_run run JOIN shown s ON s.id = run.id
            WHERE run.problem_id = cp.problem_id), false) AS flag_own,
           COALESCE(n.flagged, 0) AS flagged, COALESCE(n.flagged_unreviewed, 0) AS flagged_unreviewed,
           COALESCE(n.confirmed, 0) AS confirmed,
           COALESCE(w.status IN ('queued', 'running'), false) AS pending,
           EXISTS (SELECT 1 FROM shown s JOIN dolos_run sr ON sr.id = s.id
                   WHERE sr.problem_id = cp.problem_id) AS has_results,
           COALESCE(ch.n, 0) AS outdated,
           COALESCE(rf.n, 0) AS reference_count,
           j.status AS reference_status, CASE WHEN j.status = 'failed' THEN j.error END AS reference_error,
           published.id AS reference_pass_id,
           COALESCE(rc.reference_flagged, 0) AS reference_flagged,
           COALESCE(rc.reference_flagged_unreviewed, 0) AS reference_flagged_unreviewed
         FROM contest_problem cp JOIN problem p ON p.id = cp.problem_id
         LEFT JOIN newest w ON w.problem_id = cp.problem_id
         LEFT JOIN LATERAL (
             SELECT r.* FROM dolos_run r WHERE r.contest_id = cp.contest_id
             AND r.problem_id = cp.problem_id
             AND (r.status IN ('done', 'failed') OR r.id = w.id)
             ORDER BY (r.status IN ('done', 'failed')) DESC, r.id DESC LIMIT 1
         ) d ON true
         LEFT JOIN passes j ON j.problem_id = cp.problem_id
         LEFT JOIN dolos_reference_pass published ON published.contest_id = cp.contest_id
           AND published.problem_id = cp.problem_id AND published.status = 'done'
         LEFT JOIN counts n ON n.problem_id = cp.problem_id
         LEFT JOIN ref_counts rc ON rc.problem_id = cp.problem_id
         LEFT JOIN refs rf ON rf.problem_id = cp.problem_id
         LEFT JOIN changed ch ON ch.problem_id = cp.problem_id
         WHERE cp.contest_id = {c} ORDER BY cp.position, cp.problem_id"#,
        match_review = crate::references::MATCH_REVIEW,
        by_contestant = crate::jobs::BY_CONTESTANT,
        f = flagging.sql("run"),
        own = if flagging.per_problem {
            "run.chance_at IS NOT NULL"
        } else {
            "false"
        },
        rf = p.bind(reference_fraction),
    );
    host.db.query_with_args(&sql, &p.into_args())
}

/// The filters and page of the pair list.
#[derive(Debug, Clone, Default)]
pub struct PairQuery {
    pub problem_id: Option<i32>,
    pub user_id: Option<i32>,
    /// With `user_id`: only the pairs of these two contestants.
    pub with_user_id: Option<i32>,
    pub review: Option<Review>,
    /// 0..=1.
    pub min_similarity: Option<f64>,
    /// Only flagged pairs, by the contest's way of flagging.
    pub flagged: Option<Flagging>,
    /// Without the pairs decided on as they are now to be no copy.
    pub undismissed: bool,
    pub search: Option<String>,
    pub sort_by: String,
    pub sort_order: String,
    pub page: i64,
    pub per_page: i64,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PairRow {
    pub id: i64,
    pub problem_id: i32,
    pub label: Option<String>,
    pub title: Option<String>,
    pub grammar: String,
    pub left_submission: i32,
    pub right_submission: i32,
    pub left_user: i32,
    pub right_user: i32,
    pub left_username: String,
    pub left_display_name: Option<String>,
    pub right_username: String,
    pub right_display_name: Option<String>,
    /// Whether each contestant is disqualified from the contest now.
    pub left_disqualified: bool,
    pub right_disqualified: bool,
    /// 0..=1.
    pub similarity: f64,
    pub longest: i32,
    pub overlap: i32,
    pub reviewed_left: Option<i32>,
    pub reviewed_right: Option<i32>,
    pub versions_changed: bool,
    pub review: Review,
    pub note: String,
    /// When each side was submitted, read only where a view places the pair
    /// in time: the pair list and the timeline lookup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub left_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub right_at: Option<String>,
}

/// Whether the contestant `user` of the contest `contest` (both SQL) is
/// disqualified now.
pub(crate) fn disqualified_sql(contest: &str, user: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM contest_user dq WHERE dq.contest_id = {contest} \
           AND dq.user_id = {user} AND dq.disqualified_at IS NOT NULL)"
    )
}

/// [`PairRow::left_at`] and [`PairRow::right_at`], after [`pair_cols`]: UTC,
/// to the microsecond, so a timeline finds the submission's own entry.
pub(crate) const PAIR_TIMES: &str = "\
    (SELECT to_char(s.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') \
       FROM submission s WHERE s.id = pr.left_submission) AS left_at, \
    (SELECT to_char(s.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') \
       FROM submission s WHERE s.id = pr.right_submission) AS right_at";

/// The columns of a [`PairRow`] but its times.
pub(crate) fn pair_cols() -> String {
    format!(
        "pr.id, pr.problem_id, cp.label, p.title, pr.grammar, \
    pr.left_submission, pr.right_submission, pr.left_user, pr.right_user, \
    lu.username AS left_username, lu.display_name AS left_display_name, \
    ru.username AS right_username, ru.display_name AS right_display_name, \
    {left_dq} AS left_disqualified, {right_dq} AS right_disqualified, \
    pr.similarity, pr.longest, pr.overlap, \
    rv.left_submission AS reviewed_left, rv.right_submission AS reviewed_right, evidence.versions_changed, \
    COALESCE(rv.status, 'unreviewed') AS review, COALESCE(rv.note, '') AS note",
        left_dq = disqualified_sql("pr.contest_id", "pr.left_user"),
        right_dq = disqualified_sql("pr.contest_id", "pr.right_user"),
    )
}

pub(crate) const PAIR_JOINS: &str = "JOIN \"user\" lu ON lu.id = pr.left_user \
    JOIN \"user\" ru ON ru.id = pr.right_user \
    LEFT JOIN contest_problem cp ON cp.contest_id = pr.contest_id AND cp.problem_id = pr.problem_id \
    LEFT JOIN problem p ON p.id = pr.problem_id";

/// `LIKE` text matching `needle` literally, case folded by `ILIKE`.
pub fn like_pattern(needle: &str) -> String {
    let mut out = String::with_capacity(needle.len() + 2);
    out.push('%');
    for c in needle.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

fn sort_column(sort_by: &str) -> &'static str {
    match sort_by {
        "longest" => "pr.longest",
        "overlap" => "pr.overlap",
        _ => "pr.similarity",
    }
}

pub(crate) fn pair_order(q: &PairQuery) -> String {
    let direction = if q.sort_order.eq_ignore_ascii_case("asc") {
        "ASC"
    } else {
        "DESC"
    };
    format!(
        "{} {direction}, pr.similarity DESC, pr.id",
        sort_column(&q.sort_by)
    )
}

pub(crate) fn pair_where(p: &mut Params, contest_id: i32, q: &PairQuery) -> String {
    let c = p.bind(contest_id);
    let latest = LATEST_RUNS.replace("{c}", &c);
    let mut clauses = vec![format!("pr.run_id IN ({latest})")];
    if let Some(problem) = q.problem_id {
        clauses.push(format!("pr.problem_id = {}", p.bind(problem)));
    }
    if let Some(user) = q.user_id {
        let u = p.bind(user);
        clauses.push(format!("(pr.left_user = {u} OR pr.right_user = {u})"));
    }
    if let Some(other) = q.with_user_id {
        let o = p.bind(other);
        clauses.push(format!("(pr.left_user = {o} OR pr.right_user = {o})"));
    }
    if let Some(review) = q.review {
        clauses.push(review_filter(p, review));
    }
    if q.undismissed {
        clauses.push(format!(
            "({NEEDS_REVIEW} OR rv.status <> '{}')",
            Review::Dismissed.as_str()
        ));
    }
    if let Some(min) = q.min_similarity {
        clauses.push(format!("pr.similarity >= {}", p.bind(min)));
    }
    if let Some(flagging) = q.flagged {
        clauses.push(format!(
            "pr.similarity >= (SELECT {} FROM dolos_run run WHERE run.id = pr.run_id)",
            flagging.sql("run")
        ));
    }
    if let Some(search) = q.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let s = p.bind(like_pattern(search));
        clauses.push(format!(
            "(lu.username ILIKE {s} OR lu.display_name ILIKE {s} OR ru.username ILIKE {s} \
              OR ru.display_name ILIKE {s} OR p.title ILIKE {s} OR cp.label ILIKE {s})"
        ));
    }
    format!("WHERE {}", clauses.join(" AND "))
}

#[derive(Deserialize)]
struct CountRow {
    count: i64,
}

/// A page of pairs and the total matching.
pub fn list_pairs(
    host: &Host,
    contest_id: i32,
    q: &PairQuery,
) -> Result<(Vec<PairRow>, i64), SdkError> {
    let mut pc = Params::new();
    let where_clause = pair_where(&mut pc, contest_id, q);
    let count_sql = format!(
        "SELECT COUNT(*) AS count FROM dolos_pair pr {PAIR_JOINS} {REVIEW_JOIN} {where_clause}"
    );
    let total = host
        .db
        .query_one_with_args::<CountRow>(&count_sql, &pc.into_args())?
        .map_or(0, |r| r.count);

    let mut pp = Params::new();
    let where_clause = pair_where(&mut pp, contest_id, q);
    let per_page = q.per_page.clamp(1, 200);
    let offset = (q.page.max(1) - 1) * per_page;
    let cols = pair_cols();
    let sql = format!(
        "SELECT {cols}, {PAIR_TIMES} FROM dolos_pair pr {PAIR_JOINS} {REVIEW_JOIN} {where_clause} \
         ORDER BY {} LIMIT {} OFFSET {}",
        pair_order(q),
        pp.bind(per_page),
        pp.bind(offset),
    );
    Ok((host.db.query_with_args(&sql, &pp.into_args())?, total))
}

/// At most this many submissions are looked up at once: a timeline page.
pub const MAX_LINKED_SUBMISSIONS: usize = 200;
/// The strongest pairs read for each submission.
pub const PAIRS_PER_SUBMISSION: i64 = 5;

/// The strongest pairs in the current results that hold each of
/// `submissions`, with when both sides were submitted, most similar first.
/// A pair whose two sides are both asked for appears once.
pub fn pairs_of_submissions(
    host: &Host,
    contest_id: i32,
    submissions: &[i32],
) -> Result<Vec<PairRow>, SdkError> {
    if submissions.is_empty() {
        return Ok(Vec::new());
    }
    let mut p = Params::new();
    let c = p.bind(contest_id);
    let latest = LATEST_RUNS.replace("{c}", &c);
    let ids = p.bind(serde_json::json!(submissions));
    let limit = p.bind(PAIRS_PER_SUBMISSION);
    let side = |column: &str| {
        format!(
            "SELECT pr.id, pr.similarity FROM dolos_pair pr \
             WHERE pr.run_id IN ({latest}) AND pr.{column} = asked.sid"
        )
    };
    let cols = pair_cols();
    let sql = format!(
        "SELECT {cols}, {PAIR_TIMES} FROM dolos_pair pr {PAIR_JOINS} {REVIEW_JOIN} \
         WHERE pr.id IN ( \
           SELECT top.id FROM (SELECT DISTINCT jsonb_array_elements_text({ids}::jsonb)::int AS sid) asked \
           CROSS JOIN LATERAL ( \
             SELECT id FROM ({left} UNION ALL {right}) side \
             ORDER BY similarity DESC, id LIMIT {limit} \
           ) top \
         ) \
         ORDER BY pr.similarity DESC, pr.id",
        left = side("left_submission"),
        right = side("right_submission"),
    );
    host.db.query_with_args(&sql, &p.into_args())
}

/// A matched run of code as a stored result holds it: an
/// [`engine::Fragment`], or its lines alone.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "Fragment"))]
pub struct StoredFragment {
    /// First and last line, one-based and inclusive.
    pub left: [u32; 2],
    pub right: [u32; 2],
    /// `[start row, start column, end row, end column]` of the exact code:
    /// zero-based, columns in UTF-8 bytes, the end inclusive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub left_span: Option<[u32; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub right_span: Option<[u32; 4]>,
    pub length: u32,
}

impl From<engine::Fragment> for StoredFragment {
    fn from(f: engine::Fragment) -> Self {
        Self {
            left: f.left,
            right: f.right,
            left_span: Some(f.left_span),
            right_span: Some(f.right_span),
            length: f.length,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct PairDetailRow {
    #[serde(flatten)]
    pub pair: PairRow,
    pub left_total: i32,
    pub right_total: i32,
    pub fragments: Vec<StoredFragment>,
    pub left_language: String,
    pub right_language: String,
    pub left_files: serde_json::Value,
    pub right_files: serde_json::Value,
}

/// One pair of the contest's current results with both submissions.
pub fn get_pair(
    host: &Host,
    contest_id: i32,
    pair_id: i64,
) -> Result<Option<PairDetailRow>, SdkError> {
    let mut p = Params::new();
    let where_clause = pair_where(&mut p, contest_id, &PairQuery::default());
    let cols = pair_cols();
    let sql = format!(
        "SELECT {cols}, pr.left_total, pr.right_total, pr.fragments, \
           ls.language AS left_language, rs.language AS right_language, \
           ls.files AS left_files, rs.files AS right_files \
         FROM dolos_pair pr {PAIR_JOINS} {REVIEW_JOIN} \
         JOIN submission ls ON ls.id = pr.left_submission \
         JOIN submission rs ON rs.id = pr.right_submission \
         {where_clause} AND pr.id = {}",
        p.bind(pair_id)
    );
    host.db.query_one_with_args(&sql, &p.into_args())
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ClusterMember {
    pub user_id: i32,
    pub username: String,
    pub display_name: Option<String>,
    pub submission_id: i32,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Cluster {
    pub problem_id: i32,
    pub label: Option<String>,
    pub title: Option<String>,
    pub members: Vec<ClusterMember>,
    pub pair_ids: Vec<i64>,
    pub max_similarity: f64,
    pub mean_similarity: f64,
}

/// At most this many pairs are read to build clusters.
const CLUSTER_PAIR_LIMIT: i64 = 20_000;

/// Which pairs link contestants into a group.
#[derive(Debug, Clone, Copy)]
pub enum Linked {
    /// Flagged pairs.
    Flagged(Flagging),
    /// Pairs at or above a similarity, 0..=1.
    From(f64),
}

/// Groups of contestants linked by pairs at or above `threshold`, per
/// problem, largest first. A pair dismissed as no copy links nobody.
pub fn clusters(
    host: &Host,
    contest_id: i32,
    problem_id: Option<i32>,
    linked: Linked,
) -> Result<Vec<Cluster>, SdkError> {
    let mut p = Params::new();
    // The query keeps only linking pairs, so every row read is an edge.
    let (min_similarity, flagged, threshold) = match linked {
        Linked::Flagged(flagging) => (None, Some(flagging), 0.0),
        Linked::From(threshold) => (Some(threshold), None, threshold),
    };
    let q = PairQuery {
        problem_id,
        min_similarity,
        flagged,
        undismissed: true,
        ..PairQuery::default()
    };
    let where_clause = pair_where(&mut p, contest_id, &q);
    let cols = pair_cols();
    let sql = format!(
        "SELECT {cols} FROM dolos_pair pr {PAIR_JOINS} {REVIEW_JOIN} {where_clause} \
         ORDER BY pr.similarity DESC LIMIT {}",
        p.bind(CLUSTER_PAIR_LIMIT)
    );
    let rows: Vec<PairRow> = host.db.query_with_args(&sql, &p.into_args())?;
    Ok(build_clusters(&rows, threshold))
}

/// [`clusters`] over rows already read.
pub fn build_clusters(rows: &[PairRow], threshold: f64) -> Vec<Cluster> {
    let mut by_problem: HashMap<i32, Vec<&PairRow>> = HashMap::new();
    for row in rows {
        by_problem.entry(row.problem_id).or_default().push(row);
    }
    let mut out = Vec::new();
    for (problem_id, rows) in by_problem {
        // Each edge holds the strongest match between two contestants.
        let mut members: HashMap<i32, ClusterMember> = HashMap::new();
        let mut edges = Vec::with_capacity(rows.len());
        for row in &rows {
            members
                .entry(row.left_user)
                .or_insert_with(|| ClusterMember {
                    user_id: row.left_user,
                    username: row.left_username.clone(),
                    display_name: row.left_display_name.clone(),
                    submission_id: row.left_submission,
                });
            members
                .entry(row.right_user)
                .or_insert_with(|| ClusterMember {
                    user_id: row.right_user,
                    username: row.right_username.clone(),
                    display_name: row.right_display_name.clone(),
                    submission_id: row.right_submission,
                });
            edges.push((
                row.left_user as usize,
                row.right_user as usize,
                row.similarity,
            ));
        }
        for group in engine::clusters(&edges, threshold) {
            let in_group = |u: i32| group.binary_search(&(u as usize)).is_ok();
            let pairs: Vec<&&PairRow> = rows
                .iter()
                .filter(|r| {
                    r.similarity >= threshold && in_group(r.left_user) && in_group(r.right_user)
                })
                .collect();
            let max = pairs.iter().map(|r| r.similarity).fold(0.0, f64::max);
            let mean = pairs.iter().map(|r| r.similarity).sum::<f64>() / pairs.len().max(1) as f64;
            out.push(Cluster {
                problem_id,
                label: rows[0].label.clone(),
                title: rows[0].title.clone(),
                members: group
                    .iter()
                    .filter_map(|u| members.remove(&(*u as i32)))
                    .collect(),
                pair_ids: pairs.iter().map(|r| r.id).collect(),
                max_similarity: max,
                mean_similarity: mean,
            });
        }
    }
    out.sort_by(|a, b| {
        b.members
            .len()
            .cmp(&a.members.len())
            .then(b.max_similarity.total_cmp(&a.max_similarity))
            .then(a.problem_id.cmp(&b.problem_id))
    });
    out
}

/// `targets` when they are `asked` rows, and none otherwise: a check that
/// finished since the reviewer read the list replaced some of what they
/// decided on, so nothing is stored and the caller says so.
pub(crate) fn all_of(targets: &str, asked: usize) -> String {
    format!(
        "SELECT * FROM (SELECT asked.*, count(*) OVER () AS reached FROM ({targets}) asked) w \
         WHERE w.reached = {asked}"
    )
}

/// How many different entries `ids` names.
pub(crate) fn distinct<T: Eq + std::hash::Hash>(ids: &[T]) -> usize {
    ids.iter().collect::<std::collections::HashSet<_>>().len()
}

/// Record `review` (with `note`) on each of `pair_ids` in the contest's
/// current results, or on none when one of them is no longer there. Returns
/// how many pairs it reached.
pub fn set_reviews(
    host: &Host,
    contest_id: i32,
    pair_ids: &[i64],
    review: Review,
    note: Option<&str>,
    reviewer: i32,
) -> Result<u64, SdkError> {
    if pair_ids.is_empty() {
        return Ok(0);
    }
    let mut p = Params::new();
    let c = p.bind(contest_id);
    let latest = LATEST_RUNS.replace("{c}", &c);
    let ids = p.bind(serde_json::json!(pair_ids));
    let targets = format!(
        "SELECT pr.contest_id, pr.problem_id, pr.left_user, pr.right_user,
                pr.left_submission, pr.right_submission
         FROM dolos_pair pr
         WHERE pr.run_id IN ({latest}) \
           AND pr.id IN (SELECT jsonb_array_elements_text({ids}::jsonb)::bigint)"
    );
    let targets = all_of(&targets, distinct(pair_ids));
    let sql = match review {
        Review::Unreviewed => format!(
            "DELETE FROM dolos_review rv USING ({targets}) t \
             WHERE rv.contest_id = t.contest_id AND rv.problem_id = t.problem_id \
               AND rv.left_user = t.left_user AND rv.right_user = t.right_user"
        ),
        _ => {
            let status = p.bind(review.as_str());
            let by = p.bind(reviewer);
            let note = p.bind(note);
            format!(
                "INSERT INTO dolos_review (
                   contest_id, problem_id, left_user, right_user, left_submission,
                   right_submission, status, note, reviewed_by, reviewed_at
                 )
                 SELECT t.contest_id, t.problem_id, t.left_user, t.right_user, t.left_submission,
                        t.right_submission, {status}, COALESCE({note}::text, ''), {by}::int, NOW()
                 FROM ({targets}) t
                 ON CONFLICT (contest_id, problem_id, left_user, right_user) DO UPDATE SET
                   left_submission = EXCLUDED.left_submission,
                   right_submission = EXCLUDED.right_submission, status = EXCLUDED.status,
                   note = COALESCE({note}::text, dolos_review.note),
                   reviewed_by = EXCLUDED.reviewed_by, reviewed_at = NOW()"
            )
        }
    };
    apply_reviews(host, &sql, &targets, &p.into_args(), review)
}

pub(crate) fn apply_reviews(
    host: &Host,
    sql: &str,
    targets: &str,
    args: &[serde_json::Value],
    review: Review,
) -> Result<u64, SdkError> {
    let changed = host.db.execute_with_args(sql, args)?;
    if review != Review::Unreviewed {
        return Ok(changed);
    }
    // Clearing results never reviewed deletes nothing yet reaches them: count
    // the rows the ids name in the shown results, as the upsert does.
    #[derive(Deserialize)]
    struct Reached {
        n: i64,
    }
    let reached: Option<Reached> = host
        .db
        .query_one_with_args(&format!("SELECT COUNT(*) AS n FROM ({targets}) t"), args)?;
    Ok(reached.map_or(0, |r| u64::try_from(r.n).unwrap_or(0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_stored_with_lines_alone_is_read() {
        let stored = serde_json::json!({ "left": [1, 4], "right": [2, 5], "length": 9 });
        let fragment: StoredFragment = serde_json::from_value(stored.clone()).unwrap();
        assert_eq!(serde_json::to_value(fragment).unwrap(), stored);
    }

    fn row(id: i64, problem: i32, l: i32, r: i32, s: f64) -> PairRow {
        PairRow {
            id,
            problem_id: problem,
            label: Some("A".into()),
            title: Some("Sum".into()),
            grammar: "cpp".into(),
            left_submission: l * 10,
            right_submission: r * 10,
            left_user: l,
            right_user: r,
            left_username: format!("u{l}"),
            left_display_name: None,
            right_username: format!("u{r}"),
            right_display_name: None,
            left_disqualified: false,
            right_disqualified: false,
            similarity: s,
            longest: 1,
            overlap: 1,
            review: Review::Unreviewed,
            reviewed_left: None,
            reviewed_right: None,
            versions_changed: false,
            note: String::new(),
            left_at: None,
            right_at: None,
        }
    }

    #[test]
    fn like_patterns_match_their_text_literally() {
        assert_eq!(like_pattern("a_b%c\\"), "%a\\_b\\%c\\\\%");
    }

    #[test]
    fn reviews_round_trip() {
        for r in [Review::Unreviewed, Review::Confirmed, Review::Dismissed] {
            assert_eq!(Review::parse(r.as_str()), Some(r));
        }
        assert_eq!(Review::parse("guilty"), None);
    }

    #[test]
    fn clusters_stay_within_their_problem() {
        let rows = vec![
            row(1, 7, 1, 2, 0.9),
            row(2, 7, 2, 3, 0.85),
            row(3, 8, 1, 2, 0.95),
            row(4, 7, 4, 5, 0.5),
        ];
        let clusters = build_clusters(&rows, 0.8);
        assert_eq!(clusters.len(), 2);
        assert_eq!(clusters[0].problem_id, 7);
        assert_eq!(
            clusters[0]
                .members
                .iter()
                .map(|m| m.user_id)
                .collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert_eq!(clusters[0].pair_ids, vec![1, 2]);
        assert_eq!(clusters[1].problem_id, 8);
    }

    #[test]
    fn the_pair_filter_always_limits_to_current_results() {
        let mut p = Params::new();
        let sql = pair_where(
            &mut p,
            3,
            &PairQuery {
                review: Some(Review::Unreviewed),
                search: Some("  ".into()),
                ..PairQuery::default()
            },
        );
        assert!(sql.starts_with("WHERE pr.run_id IN (SELECT DISTINCT ON"));
        assert!(sql.contains("rv.status IS NULL"));
        assert!(!sql.contains("ILIKE"));
        let confirmed = pair_where(
            &mut Params::new(),
            3,
            &PairQuery {
                review: Some(Review::Confirmed),
                ..PairQuery::default()
            },
        );
        assert!(confirmed.contains("evidence."));
    }
}
