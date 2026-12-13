//! Reference solutions and what checks find against them. Staff add
//! solutions they expect contestants might hand in, such as ones AI models
//! write for the contest's problems; every check of a problem then reports
//! each submission's closest reference, for staff to review like a pair.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::db::Params;
use broccoli_server_sdk::error::SdkError;
use serde::{Deserialize, Serialize};

use crate::store::{LATEST_RUNS, Review, like_pattern};

/// A reference longer than this many bytes is refused: a solution to a
/// contest problem is a few kilobytes.
pub const MAX_SOURCE_BYTES: usize = 64 * 1024;
/// At most this many references are added in one request.
pub const MAX_ADD: usize = 500;
/// At most this many references are kept per problem, so a check's cost
/// stays near that of the contestants alone.
pub const MAX_PER_PROBLEM: i64 = 200;
/// Labels longer than this are refused.
pub const MAX_LABEL_LEN: usize = 200;
/// Language ids longer than this are refused.
pub const MAX_LANGUAGE_LEN: usize = 64;

/// One reference as staff add it.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct NewReference {
    pub problem_id: i32,
    /// The submission language it is written in, as contestants submit it
    /// (`cpp`, `python3`, ...).
    pub language: String,
    /// Where it came from, such as the model and prompt that wrote it.
    #[serde(default)]
    pub label: String,
    pub source: String,
}

/// Why a reference is refused, or `None` when it is fine.
pub fn invalid_reason(reference: &NewReference) -> Option<&'static str> {
    if !crate::archive::supported(&reference.language) {
        return Some("Unsupported reference language");
    }
    if reference.language.chars().count() > MAX_LANGUAGE_LEN {
        return Some("The language is too long");
    }
    if reference.source.contains('\0') || reference.label.contains('\0') {
        return Some("Invalid reference text");
    }
    if reference.label.chars().count() > MAX_LABEL_LEN {
        return Some("The label is too long");
    }
    if reference.source.trim().is_empty() {
        return Some("A reference needs source code");
    }
    if reference.source.len() > MAX_SOURCE_BYTES {
        return Some("The source is longer than 64 KiB");
    }
    None
}

/// The rows of `references` not already stored: one of each language and
/// source per problem, leaving out any the problem already holds. A
/// reference uploaded twice, or written twice by the same model, is one
/// reference.
fn fresh_sql(
    p: &mut Params,
    contest_id: i32,
    references: &[NewReference],
) -> Result<String, SdkError> {
    Ok(format!(
        "SELECT DISTINCT ON (x.problem_id, x.language, x.source) \
           x.problem_id, x.language, x.label, x.source, x.n \
         FROM ROWS FROM (jsonb_to_recordset({rows}::jsonb) \
           AS (problem_id int, language text, label text, source text)) \
           WITH ORDINALITY AS x(problem_id, language, label, source, n) \
         WHERE NOT EXISTS (SELECT 1 FROM dolos_reference r WHERE r.contest_id = {c} \
           AND r.problem_id = x.problem_id AND r.language = x.language AND r.source = x.source) \
         ORDER BY x.problem_id, x.language, x.source, x.n",
        rows = p.bind(serde_json::to_value(references)?),
        c = p.bind(contest_id),
    ))
}

#[derive(Deserialize)]
struct CountRow {
    count: i64,
}

#[derive(Deserialize)]
struct OverRow {
    problem_id: i32,
}

/// A problem that would hold more than [`MAX_PER_PROBLEM`] references once
/// the new ones among `adding` are stored, if any.
pub fn over_limit(
    host: &Host,
    contest_id: i32,
    adding: &[NewReference],
) -> Result<Option<i32>, SdkError> {
    if adding.is_empty() {
        return Ok(None);
    }
    let mut p = Params::new();
    let fresh = fresh_sql(&mut p, contest_id, adding)?;
    let sql = format!(
        "WITH fresh AS ({fresh}), added AS ( \
           SELECT problem_id, COUNT(*) AS n FROM fresh GROUP BY problem_id) \
         SELECT a.problem_id FROM added a \
         WHERE a.n + (SELECT COUNT(*) FROM dolos_reference r \
           WHERE r.contest_id = {c} AND r.problem_id = a.problem_id) > {max} \
         ORDER BY a.problem_id LIMIT 1",
        c = p.bind(contest_id),
        max = p.bind(MAX_PER_PROBLEM),
    );
    Ok(host
        .db
        .query_one_with_args::<OverRow>(&sql, &p.into_args())?
        .map(|r| r.problem_id))
}

/// Store those of `references` the contest does not hold yet, all of the
/// contest's problems. Returns how many were stored.
pub fn add(
    host: &Host,
    contest_id: i32,
    references: &[NewReference],
    added_by: Option<i32>,
) -> Result<u64, SdkError> {
    if references.is_empty() {
        return Ok(0);
    }
    let mut p = Params::new();
    let fresh = fresh_sql(&mut p, contest_id, references)?;
    let sql = format!(
        "INSERT INTO dolos_reference (contest_id, problem_id, language, label, source, added_by) \
         SELECT {c}, f.problem_id, f.language, f.label, f.source, {by}::int \
         FROM ({fresh}) f ORDER BY f.n",
        c = p.bind(contest_id),
        by = p.bind(added_by),
    );
    host.db.execute_with_args(&sql, &p.into_args())
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ReferenceRow {
    pub id: i64,
    pub problem_id: i32,
    pub label: String,
    pub language: String,
    pub lines: i32,
    pub added_at: String,
}

/// The contest's references, without their source, by problem.
pub fn list(
    host: &Host,
    contest_id: i32,
    problem_id: Option<i32>,
) -> Result<Vec<ReferenceRow>, SdkError> {
    let mut p = Params::new();
    let mut clauses = vec![format!("r.contest_id = {}", p.bind(contest_id))];
    if let Some(problem) = problem_id {
        clauses.push(format!("r.problem_id = {}", p.bind(problem)));
    }
    let sql = format!(
        "SELECT r.id, r.problem_id, r.label, r.language, \
           (length(r.source) - length(replace(r.source, E'\\n', '')) + 1)::int AS lines, \
           to_char(r.added_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS added_at \
         FROM dolos_reference r \
         LEFT JOIN contest_problem cp ON cp.contest_id = r.contest_id AND cp.problem_id = r.problem_id \
         WHERE {} ORDER BY cp.position, r.problem_id, r.id",
        clauses.join(" AND ")
    );
    host.db.query_with_args(&sql, &p.into_args())
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ReferenceSource {
    pub id: i64,
    pub problem_id: i32,
    pub label: String,
    pub language: String,
    pub source: String,
}

/// One reference with its source.
pub fn get(
    host: &Host,
    contest_id: i32,
    reference_id: i64,
) -> Result<Option<ReferenceSource>, SdkError> {
    let mut p = Params::new();
    let sql = format!(
        "SELECT id, problem_id, label, language, source FROM dolos_reference \
         WHERE contest_id = {} AND id = {}",
        p.bind(contest_id),
        p.bind(reference_id),
    );
    host.db.query_one_with_args(&sql, &p.into_args())
}

/// Delete the given references, or every reference of `problem_id`, of the
/// contest. Returns how many went. Matches already found keep their copy
/// of the reference until the problem is checked again.
pub fn delete(
    host: &Host,
    contest_id: i32,
    ids: Option<&[i64]>,
    problem_id: Option<i32>,
) -> Result<u64, SdkError> {
    let mut p = Params::new();
    let mut clauses = vec![format!("contest_id = {}", p.bind(contest_id))];
    if let Some(ids) = ids {
        clauses.push(format!(
            "id IN (SELECT jsonb_array_elements_text({}::jsonb)::bigint)",
            p.bind(serde_json::json!(ids))
        ));
    }
    if let Some(problem) = problem_id {
        clauses.push(format!("problem_id = {}", p.bind(problem)));
    }
    let sql = format!(
        "DELETE FROM dolos_reference WHERE {}",
        clauses.join(" AND ")
    );
    host.db.execute_with_args(&sql, &p.into_args())
}

/// One problem as a reference generator needs it.
#[derive(Debug, Serialize, Deserialize)]
pub struct ProblemBrief {
    pub problem_id: i32,
    pub label: String,
    pub title: String,
    /// The statement, as the problem page shows it (Markdown).
    pub statement: String,
    /// Milliseconds.
    pub time_limit: i32,
    /// KiB.
    pub memory_limit: i32,
}

/// Every problem of the contest with its statement, in contest order.
pub fn problem_briefs(host: &Host, contest_id: i32) -> Result<Vec<ProblemBrief>, SdkError> {
    let mut p = Params::new();
    let sql = format!(
        "SELECT cp.problem_id, cp.label, p.title, p.content AS statement, p.time_limit, \
           p.memory_limit \
         FROM contest_problem cp JOIN problem p ON p.id = cp.problem_id \
         WHERE cp.contest_id = {} ORDER BY cp.position, cp.problem_id",
        p.bind(contest_id)
    );
    host.db.query_with_args(&sql, &p.into_args())
}

#[derive(Deserialize)]
struct LanguageRow {
    language: String,
}

/// The languages contestants of the contest submitted in, most used first.
pub fn submitted_languages(host: &Host, contest_id: i32) -> Result<Vec<String>, SdkError> {
    let mut p = Params::new();
    let sql = format!(
        "SELECT language FROM submission WHERE contest_id = {} \
         GROUP BY language ORDER BY COUNT(*) DESC, language",
        p.bind(contest_id)
    );
    let rows: Vec<LanguageRow> = host.db.query_with_args(&sql, &p.into_args())?;
    Ok(rows
        .into_iter()
        .map(|r| r.language)
        .filter(|l| crate::archive::supported(l))
        .collect())
}

/// The filters and page of the match list.
#[derive(Debug, Clone, Default)]
pub struct MatchQuery {
    pub problem_id: Option<i32>,
    pub user_id: Option<i32>,
    pub review: Option<Review>,
    /// 0..=1.
    pub min_similarity: Option<f64>,
    pub search: Option<String>,
    pub page: i64,
    pub per_page: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MatchRow {
    pub id: i64,
    pub problem_id: i32,
    pub label: Option<String>,
    pub title: Option<String>,
    pub grammar: String,
    pub submission_id: i32,
    pub user_id: i32,
    pub username: String,
    pub display_name: Option<String>,
    pub reference_id: i64,
    pub reference_label: String,
    pub reference_language: String,
    pub similarity: f64,
    pub submission_share: f64,
    pub reference_share: f64,
    pub longest: i32,
    pub overlap: i32,
    pub review: String,
    pub note: String,
}

pub(crate) const MATCH_COLS: &str = "m.id, m.problem_id, cp.label, p.title, m.grammar, m.submission_id, \
    m.user_id, u.username, u.display_name, m.reference_id, m.reference_label, \
    m.reference_language, m.similarity, m.submission_share, m.reference_share, m.longest, m.overlap, \
    COALESCE(rv.status, 'unreviewed') AS review, COALESCE(rv.note, '') AS note";

pub(crate) const MATCH_JOINS: &str = "JOIN \"user\" u ON u.id = m.user_id \
    LEFT JOIN contest_problem cp ON cp.contest_id = m.contest_id AND cp.problem_id = m.problem_id \
    LEFT JOIN problem p ON p.id = m.problem_id \
    LEFT JOIN dolos_reference_review rv ON rv.contest_id = m.contest_id \
      AND rv.problem_id=m.problem_id AND rv.submission_id=m.submission_id AND rv.reference_id=m.reference_id AND rv.revision=m.revision";

pub(crate) const MATCH_ORDER: &str = "m.similarity DESC, m.longest DESC, m.id";

pub fn match_where(p: &mut Params, contest_id: i32, q: &MatchQuery) -> String {
    let c = p.bind(contest_id);
    let latest = LATEST_RUNS.replace("{c}", &c);
    let mut clauses = vec![format!("m.run_id IN ({latest})")];
    if let Some(problem) = q.problem_id {
        clauses.push(format!("m.problem_id = {}", p.bind(problem)));
    }
    if let Some(user) = q.user_id {
        clauses.push(format!("m.user_id = {}", p.bind(user)));
    }
    match q.review {
        None => {}
        Some(Review::Unreviewed) => clauses.push("rv.status IS NULL".into()),
        Some(review) => clauses.push(format!("rv.status = {}", p.bind(review.as_str()))),
    }
    if let Some(min) = q.min_similarity {
        clauses.push(format!("m.similarity >= {}", p.bind(min)));
    }
    if let Some(search) = q.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let s = p.bind(like_pattern(search));
        clauses.push(format!(
            "(u.username ILIKE {s} OR u.display_name ILIKE {s} OR p.title ILIKE {s} \
              OR cp.label ILIKE {s} OR m.reference_label ILIKE {s})"
        ));
    }
    format!("WHERE {}", clauses.join(" AND "))
}

/// A page of matches, most similar first, and the total matching.
pub fn list_matches(
    host: &Host,
    contest_id: i32,
    q: &MatchQuery,
) -> Result<(Vec<MatchRow>, i64), SdkError> {
    let mut pc = Params::new();
    let where_clause = match_where(&mut pc, contest_id, q);
    let count_sql = format!(
        "SELECT COUNT(*) AS count FROM dolos_published_match m {MATCH_JOINS} {where_clause}"
    );
    let total = host
        .db
        .query_one_with_args::<CountRow>(&count_sql, &pc.into_args())?
        .map_or(0, |r| r.count);

    let mut pp = Params::new();
    let where_clause = match_where(&mut pp, contest_id, q);
    let per_page = q.per_page.clamp(1, 200);
    let offset = (q.page.max(1) - 1) * per_page;
    let sql = format!(
        "SELECT {MATCH_COLS} FROM dolos_published_match m {MATCH_JOINS} {where_clause} \
         ORDER BY {MATCH_ORDER} LIMIT {} OFFSET {}",
        pp.bind(per_page),
        pp.bind(offset),
    );
    Ok((host.db.query_with_args(&sql, &pp.into_args())?, total))
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MatchDetailRow {
    #[serde(flatten)]
    pub r#match: MatchRow,
    pub submission_total: i32,
    pub reference_total: i32,
    pub fragments: serde_json::Value,
    pub reference_source: String,
    pub submission_language: String,
    pub submission_files: serde_json::Value,
}

/// One match of the contest's current results, with both programs.
pub fn get_match(
    host: &Host,
    contest_id: i32,
    match_id: i64,
) -> Result<Option<MatchDetailRow>, SdkError> {
    let mut p = Params::new();
    let where_clause = match_where(&mut p, contest_id, &MatchQuery::default());
    let sql = format!(
        "SELECT {MATCH_COLS}, m.submission_total, m.reference_total, m.fragments, \
           m.reference_source, s.language AS submission_language, s.files AS submission_files \
         FROM dolos_published_match m {MATCH_JOINS} \
         JOIN submission s ON s.id = m.submission_id \
         {where_clause} AND m.id = {}",
        p.bind(match_id)
    );
    host.db.query_one_with_args(&sql, &p.into_args())
}

/// Record `review` (with `note`) on each of `match_ids` in the contest's
/// current results. Returns how many matches it reached.
pub fn set_reviews(
    host: &Host,
    contest_id: i32,
    match_ids: &[i64],
    review: Review,
    note: Option<&str>,
    reviewer: i32,
) -> Result<u64, SdkError> {
    if match_ids.is_empty() {
        return Ok(0);
    }
    let mut p = Params::new();
    let c = p.bind(contest_id);
    let latest = LATEST_RUNS.replace("{c}", &c);
    let ids = p.bind(serde_json::json!(match_ids));
    let targets = format!(
        "SELECT m.contest_id, m.problem_id, m.user_id, m.submission_id, m.reference_id, m.revision FROM dolos_published_match m \
         WHERE m.run_id IN ({latest}) \
           AND m.id IN (SELECT jsonb_array_elements_text({ids}::jsonb)::bigint)"
    );
    let sql = match review {
        Review::Unreviewed => format!(
            "DELETE FROM dolos_reference_review rv USING ({targets}) t \
             WHERE rv.contest_id = t.contest_id AND rv.problem_id = t.problem_id \
               AND rv.submission_id=t.submission_id AND rv.reference_id=t.reference_id AND rv.revision=t.revision"
        ),
        _ => {
            let status = p.bind(review.as_str());
            let by = p.bind(reviewer);
            // A note left out keeps the one stored.
            let (note_value, note_update) = match note {
                Some(n) => {
                    let n = p.bind(n);
                    (n.clone(), format!("note = {n},"))
                }
                None => ("''".to_string(), String::new()),
            };
            format!(
                "INSERT INTO dolos_reference_review (contest_id, problem_id, user_id, submission_id, reference_id, revision, status, \
                   note, reviewed_by, reviewed_at) \
                 SELECT t.contest_id, t.problem_id, t.user_id, t.submission_id, t.reference_id, t.revision, {status}, {note_value}, {by}::int, \
                   NOW() FROM ({targets}) t \
                 ON CONFLICT (contest_id, problem_id, submission_id, reference_id, revision) DO UPDATE SET \
                   status = EXCLUDED.status, {note_update} reviewed_by = EXCLUDED.reviewed_by, \
                   reviewed_at = NOW()"
            )
        }
    };
    let args = p.into_args();
    let changed = host.db.execute_with_args(&sql, &args)?;
    if review != Review::Unreviewed {
        return Ok(changed);
    }
    #[derive(Deserialize)]
    struct Reached {
        n: i64,
    }
    let reached: Option<Reached> = host
        .db
        .query_one_with_args(&format!("SELECT COUNT(*) AS n FROM ({targets}) t"), &args)?;
    Ok(reached.map_or(0, |r| u64::try_from(r.n).unwrap_or(0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference(source: &str) -> NewReference {
        NewReference {
            problem_id: 1,
            language: "cpp".into(),
            label: "claude-opus-5-5 #1".into(),
            source: source.into(),
        }
    }

    #[test]
    fn a_reference_needs_a_language_and_source_of_bounded_size() {
        assert_eq!(invalid_reason(&reference("int main() {}")), None);
        assert!(invalid_reason(&reference("   \n")).is_some());
        assert!(invalid_reason(&reference(&"x".repeat(MAX_SOURCE_BYTES + 1))).is_some());
        let mut nameless = reference("int main() {}");
        nameless.language = " ".into();
        assert!(invalid_reason(&nameless).is_some());
        for language in ["Java 17", "h", "hpp", "madeup"] {
            nameless.language = language.into();
            assert!(invalid_reason(&nameless).is_some(), "{language}");
        }
        let mut long_label = reference("int main() {}");
        long_label.label = "l".repeat(MAX_LABEL_LEN + 1);
        assert!(invalid_reason(&long_label).is_some());
    }

    #[test]
    fn the_match_filter_always_limits_to_current_results() {
        let mut p = Params::new();
        let sql = match_where(
            &mut p,
            3,
            &MatchQuery {
                review: Some(Review::Confirmed),
                search: Some("gpt".into()),
                ..MatchQuery::default()
            },
        );
        assert!(sql.starts_with("WHERE m.run_id IN (SELECT DISTINCT ON"));
        assert!(sql.contains("rv.status = "));
        assert!(sql.contains("m.reference_label ILIKE"));
    }
}
