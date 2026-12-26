//! Coding habits as evidence of where a submission comes from. Each reference
//! pass reads the habits of a problem's references and submissions; when one
//! finishes, the contest's profile is fitted from every finished pass: its
//! AI references against its own submissions. A submission is flagged when
//! its score is among the highest of the contest, one in a configured number.
//! The profile is a reason to read a contestant's code, never a finding.
//!
//! A finished pass also scores how much each accepted submission is shaped
//! like its problem's references (`engine::structure`), and the highest of
//! those scores in the contest are flagged the same way, one in the same
//! number, each with the reference it is most like.
//!
//! Three things are listed whatever the score, because a person can check
//! them by eye: a comment an assistant wrote to the person it answered, a copy
//! resubmitted with its comments stripped, and a statement marker. A marker is
//! a word the staff hid in a problem statement where only a model pasted the
//! whole statement reads it, asking for that word in the code. Markers are
//! looked for in every submission of the contest, in any language.

use broccoli_server_sdk::db::Params;
use broccoli_server_sdk::{Host, Transaction, error::SdkError};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::engine::habits::{
    FIT_PROGRAMS, Habit, Habits, Profile, STRIP_CHARS, STRIP_KEEPS_ONE_IN, Tally,
};
use crate::engine::structure::FLAGGED_FROM;
use crate::jobs::BY_CONTESTANT;
use crate::store::{Review, like_pattern};

/// The reasons listed with a flagged submission.
const REASONS: usize = 6;

/// The habit rows and references of the contest's finished passes.
const FIELD: &str = "dolos_pass_habit h JOIN dolos_reference_pass rp \
    ON rp.id = h.pass_id AND rp.status = 'done'";
const MODEL: &str = "dolos_pass_reference r JOIN dolos_reference_pass rp \
    ON rp.id = r.pass_id AND rp.status = 'done'";

fn tally(tx: &Transaction, from: &str, column: &str, contest: i32) -> Result<Tally, SdkError> {
    let counts: Vec<String> = Habit::ALL
        .iter()
        .enumerate()
        .map(|(at, habit)| {
            format!(
                "count(*) FILTER (WHERE {column} & {} <> 0) AS h{at}",
                habit.bit()
            )
        })
        .collect();
    let row: Option<serde_json::Map<String, serde_json::Value>> = tx.query_one_with_args(
        &format!(
            "SELECT count(*) AS programs, {} FROM {from} \
             WHERE rp.contest_id = $1 AND {column} IS NOT NULL",
            counts.join(", ")
        ),
        &[contest],
    )?;
    let row = row.unwrap_or_default();
    let read = |key: &str| {
        row.get(key)
            .and_then(serde_json::Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| SdkError::Other(format!("the habit tally has no count `{key}`")))
    };
    let mut showing = [0; Habit::ALL.len()];
    for (at, count) in showing.iter_mut().enumerate() {
        *count = read(&format!("h{at}"))?;
    }
    Ok(Tally {
        programs: read("programs")?,
        showing,
    })
}

/// Fits the contest's profile from its finished passes, in the transaction
/// that finishes one. With too few references to fit from, the contest has
/// no profile.
pub fn refit(tx: &Transaction, contest: i32) -> Result<(), SdkError> {
    let model = tally(tx, MODEL, "r.habits", contest)?;
    let field = tally(tx, FIELD, "h.habits", contest)?;
    let Some(profile) = Profile::from_tallies(&model, &field) else {
        tx.execute_with_args(
            "DELETE FROM dolos_habit_profile WHERE contest_id = $1",
            &[contest],
        )?;
        return Ok(());
    };
    let (shown, absent) = profile.weights();
    tx.execute_with_args(
        "INSERT INTO dolos_habit_profile \
           (contest_id, shown, absent, model_programs, field_programs, fitted_at) \
         VALUES ($1, $2::jsonb, $3::jsonb, $4, $5, NOW()) \
         ON CONFLICT (contest_id) DO UPDATE SET shown = EXCLUDED.shown, \
           absent = EXCLUDED.absent, model_programs = EXCLUDED.model_programs, \
           field_programs = EXCLUDED.field_programs, fitted_at = NOW()",
        &[
            json!(contest),
            json!(shown),
            json!(absent),
            json!(model.programs),
            json!(field.programs),
        ],
    )?;
    Ok(())
}

#[derive(Deserialize)]
struct ProfileRow {
    shown: Vec<f64>,
    absent: Vec<f64>,
    model_programs: i32,
    field_programs: i32,
}

/// What the habits view says about the contest's profile.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProfileStatus {
    pub fitted: bool,
    /// References long enough to count habits in, and how many a profile
    /// needs.
    pub model_programs: i32,
    pub needed_programs: usize,
    pub field_programs: i32,
}

fn stored(host: &Host, contest: i32) -> Result<Option<(Profile, ProfileStatus)>, SdkError> {
    let row: Option<ProfileRow> = host.db.query_one_with_args(
        "SELECT shown, absent, model_programs, field_programs \
         FROM dolos_habit_profile WHERE contest_id = $1",
        &[contest],
    )?;
    let Some(row) = row else {
        return Ok(None);
    };
    let profile = Profile::from_weights(&row.shown, &row.absent).ok_or_else(|| {
        SdkError::Other("the stored habit profile does not hold a weight per habit".into())
    })?;
    Ok(Some((
        profile,
        ProfileStatus {
            fitted: true,
            model_programs: row.model_programs,
            needed_programs: FIT_PROGRAMS,
            field_programs: row.field_programs,
        },
    )))
}

#[derive(Deserialize)]
struct CountRow {
    count: i64,
}

fn unfitted(host: &Host, contest: i32) -> Result<ProfileStatus, SdkError> {
    let count = |from: &str, column: &str| -> Result<i32, SdkError> {
        let row: Option<CountRow> = host.db.query_one_with_args(
            &format!(
                "SELECT count(*) AS count FROM {from} \
                 WHERE rp.contest_id = $1 AND {column} IS NOT NULL"
            ),
            &[contest],
        )?;
        Ok(row.map_or(0, |r| i32::try_from(r.count).unwrap_or(i32::MAX)))
    };
    Ok(ProfileStatus {
        fitted: false,
        model_programs: count(MODEL, "r.habits")?,
        needed_programs: FIT_PROGRAMS,
        field_programs: count(FIELD, "h.habits")?,
    })
}

/// The SQL for a row's score under `profile`, given its habits column.
fn score_sql(profile: &Profile, column: &str) -> String {
    let (shown, absent) = profile.weights();
    let terms: Vec<String> = Habit::ALL
        .iter()
        .enumerate()
        .map(|(at, habit)| {
            format!(
                "CASE WHEN {column} & {} <> 0 THEN {:.6} ELSE {:.6} END",
                habit.bit(),
                shown[at],
                absent[at]
            )
        })
        .collect();
    format!("({})", terms.join(" + "))
}

/// The filters and page of the flagged list.
#[derive(Debug, Clone, Default)]
pub struct HabitQuery {
    pub problem_id: Option<i32>,
    pub user_id: Option<i32>,
    pub review: Option<Review>,
    pub search: Option<String>,
    pub page: i64,
    pub per_page: i64,
}

#[derive(Deserialize)]
struct FlaggedRow {
    problem_id: i32,
    label: Option<String>,
    title: Option<String>,
    user_id: i32,
    username: String,
    display_name: Option<String>,
    disqualified: bool,
    submission_id: i32,
    habits: Option<i64>,
    score: Option<f64>,
    note: Option<String>,
    stripped_from: Option<i32>,
    marker: Option<String>,
    versions: i64,
    problems: i64,
    by_habits: bool,
    by_shape: bool,
    structure: Option<f64>,
    shaped_submission: i32,
    nearest_reference: Option<i64>,
    nearest_label: Option<String>,
    nearest_alike: Option<f64>,
    match_id: Option<i64>,
    reference_similarity: Option<f64>,
    review: Review,
    review_note: String,
    review_changed: bool,
}

/// One habit behind a flag: shown by the program, or one people show that
/// it lacks.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Reason {
    pub habit: &'static str,
    pub shown: bool,
}

/// A submission's structure score and the reference it is most like.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Structure {
    /// The contestant's version on the problem that scores highest.
    pub submission_id: i32,
    pub score: f64,
    pub reference_id: i64,
    pub reference_label: String,
    pub alike: f64,
}

/// A contestant's highest-scoring flagged submission on a problem.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Flagged {
    pub problem_id: i32,
    pub label: Option<String>,
    pub title: Option<String>,
    pub user_id: i32,
    pub username: String,
    pub display_name: Option<String>,
    /// Whether the contestant is disqualified from the contest now.
    pub disqualified: bool,
    pub submission_id: i32,
    /// The submission's score under the contest's profile, when it has one.
    pub score: Option<f64>,
    /// A comment in it that an assistant wrote to the person it answered.
    pub note: Option<String>,
    /// The contestant's earlier submission with the same code, whose
    /// comments this one is stripped of.
    pub stripped_from: Option<i32>,
    /// The statement marker it holds.
    pub marker: Option<String>,
    /// How far toward its problem's references the submission's structure
    /// sits, when that is among the highest of the contest, with the
    /// reference it is most like and the share of shapes they have in common.
    pub structure: Option<Structure>,
    /// The contestant's flagged versions on this problem.
    pub versions: i64,
    /// The problems this contestant is flagged on.
    pub problems: i64,
    /// The contestant's reference match on the problem, when there is one.
    pub match_id: Option<i64>,
    pub reference_similarity: Option<f64>,
    /// The decision on this contestant and problem, shared with their
    /// reference match, and whether it was made on another version.
    pub review: Review,
    pub review_note: String,
    pub review_changed: bool,
    pub reasons: Vec<Reason>,
}

/// The flagged submissions under the list's filters: one in `one_in` of the
/// contest's weighed submissions, the highest scores first, and every one
/// with a note, stripped comments or one of `markers`, kept as each
/// contestant's best per problem. Without a profile only the latter are
/// flagged. With `only`, markers are looked for in those submissions alone.
fn flagged_sql(
    p: &mut Params,
    profile: Option<&Profile>,
    contest: i32,
    one_in: u32,
    markers: &[String],
    only: Option<&[i32]>,
) -> String {
    let score = profile.map_or("NULL::float8".to_string(), |profile| {
        format!(
            "CASE WHEN h.habits IS NULL THEN NULL ELSE {} END",
            score_sql(profile, "h.habits")
        )
    });
    let contest_arg = p.bind(contest);
    let one_in = p.bind(i64::from(one_in.max(1)));
    // Looking for markers reads whole programs, so a page of submissions has
    // only its own read.
    let only = only.map_or(String::new(), |ids| {
        format!(
            " AND s.id = ANY(SELECT jsonb_array_elements_text({}::jsonb)::int)",
            p.bind(json!(ids))
        )
    });
    let marked = if markers.is_empty() {
        "SELECT NULL::int AS submission_id, NULL::int AS problem_id, NULL::int AS user_id, \
           NULL::text AS marker WHERE false"
            .to_string()
    } else {
        let tokens: Vec<String> = markers
            .iter()
            .map(|marker| format!("({}::text)", p.bind(marker.as_str())))
            .collect();
        format!(
            "SELECT * FROM (
               SELECT s.id AS submission_id, s.problem_id, s.user_id,
                 (SELECT min(t.token) FROM (VALUES {}) AS t(token)
                  WHERE EXISTS (SELECT 1 FROM jsonb_array_elements(s.files) f
                                WHERE strpos(f->>'content', t.token) > 0)) AS marker
               FROM submission s WHERE s.contest_id = {contest_arg} AND {BY_CONTESTANT}{only}) x
             WHERE x.marker IS NOT NULL",
            tokens.join(", ")
        )
    };
    format!(
        "WITH marked AS ({marked}),
         scored AS (
           SELECT h.problem_id, h.user_id, h.submission_id, h.habits, h.note,
             {score} AS score, h.structure, h.pass_id, h.nearest_reference, h.nearest_alike,
             (SELECT min(e.submission_id) FROM dolos_pass_habit e
              WHERE e.pass_id = h.pass_id AND e.user_id = h.user_id
                AND e.submission_id < h.submission_id AND e.code_hash = h.code_hash
                AND e.comment_chars >= {STRIP_CHARS}
                AND h.comment_chars * {STRIP_KEEPS_ONE_IN} <= e.comment_chars) AS stripped_from,
             m.marker, h.habits IS NOT NULL AS weighed
           FROM {FIELD} LEFT JOIN marked m ON m.submission_id = h.submission_id
           WHERE h.contest_id = {contest_arg}
           UNION ALL
           SELECT m.problem_id, m.user_id, m.submission_id, NULL::bigint, NULL::text,
             NULL::float8, NULL::float8, NULL::bigint, NULL::bigint, NULL::float8, NULL::int,
             m.marker, false
           FROM marked m
           WHERE NOT EXISTS (SELECT 1 FROM {FIELD}
                             WHERE h.contest_id = {contest_arg}
                               AND h.submission_id = m.submission_id)),
         placed AS (
           SELECT s.*,
             (s.note IS NOT NULL OR s.stripped_from IS NOT NULL OR s.marker IS NOT NULL)
               AS direct,
             row_number() OVER (ORDER BY s.score DESC NULLS LAST, s.submission_id) AS place,
             count(*) FILTER (WHERE s.weighed) OVER () AS weighed_all,
             row_number() OVER (ORDER BY s.structure DESC NULLS LAST, s.submission_id)
               AS shape_place,
             count(s.structure) OVER () AS shaped_all
           FROM scored s),
         flagged AS (
           SELECT p.*,
             (p.score IS NOT NULL AND p.place <= p.weighed_all / {one_in}) AS by_habits,
             (p.structure >= {FLAGGED_FROM} AND p.shape_place <= p.shaped_all / {one_in})
               AS by_shape
           FROM placed p),
         kinds AS (
           SELECT f.problem_id, f.user_id, f.submission_id, f.note, f.stripped_from, f.marker,
             f.direct, f.by_shape AS shaped_here, f.by_habits AS habits_here,
             first_value(f.habits) OVER h AS habits, first_value(f.score) OVER h AS score,
             bool_or(f.by_habits) OVER g AS by_habits,
             first_value(f.structure) OVER s AS structure,
             first_value(f.submission_id) OVER s AS shaped_submission,
             first_value(f.pass_id) OVER s AS pass_id,
             first_value(f.nearest_reference) OVER s AS nearest_reference,
             first_value(f.nearest_alike) OVER s AS nearest_alike,
             bool_or(f.by_shape) OVER g AS by_shape,
             min(f.submission_id) FILTER (WHERE f.direct) OVER g AS direct_submission,
             count(*) OVER g AS versions
           FROM flagged f
           WHERE f.direct OR f.by_habits OR f.by_shape
           WINDOW g AS (PARTITION BY f.user_id, f.problem_id),
             h AS (PARTITION BY f.user_id, f.problem_id
                   ORDER BY f.by_habits DESC, f.score DESC NULLS LAST, f.submission_id),
             s AS (PARTITION BY f.user_id, f.problem_id
                   ORDER BY f.by_shape DESC, f.structure DESC NULLS LAST, f.submission_id)),
         best AS (
           SELECT DISTINCT ON (user_id, problem_id) *
           FROM kinds
           ORDER BY user_id, problem_id, direct DESC, shaped_here DESC, habits_here DESC,
             submission_id),
         listed AS (
           SELECT b.*, cp.label, p.title, u.username, u.display_name, {dq} AS disqualified,
             m.id AS match_id, m.similarity AS reference_similarity,
             m.submission_id AS match_submission, m.reference_id AS match_reference,
             m.revision AS match_revision,
             COALESCE(rv.status, 'unreviewed') AS review,
             COALESCE(rv.note, '') AS review_note,
             (rv.status IS NOT NULL AND (rv.submission_id NOT IN (
                b.submission_id, b.shaped_submission,
                COALESCE(m.submission_id, b.submission_id))
              OR (rv.status = 'dismissed'
                AND rv.direct_submission IS DISTINCT FROM b.direct_submission
                AND b.direct_submission IS NOT NULL))) AS review_changed,
             n.label AS nearest_label,
             bool_or(b.by_shape) OVER (PARTITION BY b.user_id) AS shaped,
             count(*) OVER (PARTITION BY b.user_id) AS problems,
             max(b.score) OVER (PARTITION BY b.user_id) AS top,
             bool_or(b.direct) OVER (PARTITION BY b.user_id) AS quotable
           FROM best b
           JOIN \"user\" u ON u.id = b.user_id
           LEFT JOIN contest_problem cp
             ON cp.contest_id = {contest_arg} AND cp.problem_id = b.problem_id
           LEFT JOIN problem p ON p.id = b.problem_id
           LEFT JOIN dolos_pass_reference n
             ON n.pass_id = b.pass_id AND n.reference_id = b.nearest_reference
           LEFT JOIN dolos_published_match m ON m.contest_id = {contest_arg}
             AND m.problem_id = b.problem_id AND m.user_id = b.user_id AND m.best
           LEFT JOIN dolos_reference_review rv ON rv.contest_id = {contest_arg}
             AND rv.problem_id = b.problem_id AND rv.user_id = b.user_id)",
        dq = crate::store::disqualified_sql(&contest_arg, "b.user_id"),
    )
}

/// Whether a row of `listed` waits for a decision: it has none, or the one it
/// has was made on other evidence, as the pair and match lists count it.
const NEEDS_REVIEW: &str = "(review = 'unreviewed' OR review_changed)";

/// The list's filters, as a condition on `listed`.
fn filter_sql(p: &mut Params, q: &HabitQuery) -> String {
    let mut clauses = vec!["true".to_string()];
    if let Some(problem) = q.problem_id {
        clauses.push(format!("problem_id = {}", p.bind(problem)));
    }
    if let Some(user) = q.user_id {
        clauses.push(format!("user_id = {}", p.bind(user)));
    }
    if let Some(review) = q.review {
        clauses.push(if review == Review::Unreviewed {
            NEEDS_REVIEW.into()
        } else {
            format!(
                "NOT {NEEDS_REVIEW} AND review = {}",
                p.bind(review.as_str())
            )
        });
    }
    if let Some(search) = q.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let s = p.bind(like_pattern(search));
        clauses.push(format!(
            "(username ILIKE {s} OR display_name ILIKE {s} OR title ILIKE {s} OR label ILIKE {s})"
        ));
    }
    clauses.join(" AND ")
}

/// A structure-scored submission beside the reference it is most like.
#[derive(Debug, Deserialize)]
pub struct Likeness {
    pub problem_id: i32,
    pub label: Option<String>,
    pub title: Option<String>,
    pub user_id: i32,
    pub username: String,
    pub display_name: Option<String>,
    pub submission_id: i32,
    pub score: f64,
    pub alike: f64,
    pub reference_id: i64,
    pub reference_label: String,
    pub reference_language: String,
    pub reference_source: String,
    pub submission_language: String,
    pub submission_files: serde_json::Value,
}

/// The submission and the reference its structure is most like, as the
/// contest's finished comparisons hold them.
pub fn likeness(host: &Host, contest: i32, submission: i32) -> Result<Option<Likeness>, SdkError> {
    let mut p = Params::new();
    let contest_arg = p.bind(contest);
    let sql = format!(
        "SELECT h.problem_id, cp.label, pr.title, h.user_id, u.username, u.display_name, \
           h.submission_id, h.structure AS score, h.nearest_alike AS alike, \
           r.reference_id, r.label AS reference_label, r.language AS reference_language, \
           r.source AS reference_source, s.language AS submission_language, \
           s.files AS submission_files \
         FROM {FIELD} \
         JOIN dolos_pass_reference r \
           ON r.pass_id = h.pass_id AND r.reference_id = h.nearest_reference \
         JOIN submission s ON s.id = h.submission_id \
         JOIN \"user\" u ON u.id = h.user_id \
         LEFT JOIN contest_problem cp \
           ON cp.contest_id = {contest_arg} AND cp.problem_id = h.problem_id \
         LEFT JOIN problem pr ON pr.id = h.problem_id \
         WHERE h.contest_id = {contest_arg} AND h.submission_id = {} \
           AND h.structure IS NOT NULL AND h.nearest_alike IS NOT NULL",
        p.bind(submission)
    );
    host.db.query_one_with_args(&sql, &p.into_args())
}

#[derive(Deserialize)]
struct FlagRow {
    submission_id: i32,
    problem_id: i32,
    user_id: i32,
    marker: bool,
    comment: bool,
    stripped: bool,
    habits: bool,
    structure: bool,
}

/// A reason a submission is on the AI signals list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum FlagKind {
    /// It repeats a word hidden in the statement.
    Marker,
    /// It holds a comment an assistant wrote to the person it answered.
    Comment,
    /// It is an earlier submission stripped of its comments.
    Stripped,
    Habits,
    Structure,
}

/// What one submission is listed for.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Flags {
    pub submission_id: i32,
    pub problem_id: i32,
    pub user_id: i32,
    pub kinds: Vec<FlagKind>,
}

/// Which of `submissions` the list flags, and for what: each submission's
/// own flags, not only a contestant's listed version.
pub fn flags_of(
    host: &Host,
    contest: i32,
    one_in: u32,
    markers: &[String],
    submissions: &[i32],
) -> Result<Vec<Flags>, SdkError> {
    if submissions.is_empty() {
        return Ok(Vec::new());
    }
    let profile = stored(host, contest)?.map(|(profile, _)| profile);
    let mut p = Params::new();
    let cte = flagged_sql(
        &mut p,
        profile.as_ref(),
        contest,
        one_in,
        markers,
        Some(submissions),
    );
    let rows: Vec<FlagRow> = host.db.query_with_args(
        &format!(
            "{cte} SELECT submission_id, problem_id, user_id, marker IS NOT NULL AS marker, \
               note IS NOT NULL AS comment, stripped_from IS NOT NULL AS stripped, \
               by_habits AS habits, by_shape AS structure \
             FROM flagged \
             WHERE (direct OR by_habits OR by_shape) AND submission_id = ANY( \
               SELECT jsonb_array_elements_text({}::jsonb)::int) \
             ORDER BY submission_id",
            p.bind(json!(submissions))
        ),
        &p.into_args(),
    )?;
    Ok(rows
        .into_iter()
        .map(|row| Flags {
            submission_id: row.submission_id,
            problem_id: row.problem_id,
            user_id: row.user_id,
            kinds: [
                (FlagKind::Marker, row.marker),
                (FlagKind::Comment, row.comment),
                (FlagKind::Stripped, row.stripped),
                (FlagKind::Habits, row.habits),
                (FlagKind::Structure, row.structure),
            ]
            .into_iter()
            .filter_map(|(kind, holds)| holds.then_some(kind))
            .collect(),
        })
        .collect())
}

/// How many rows a list holds.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Counts {
    /// Under the list's filters.
    pub total: i64,
    /// Across the contest, with no decision on what they show now.
    pub to_review: i64,
    /// The contest's problems whose submissions have a structure score.
    pub structure_problems: i64,
}

/// A page of flagged submissions and how many there are: contestants with a
/// note or stripped comments first, then those flagged on the most problems,
/// then by their highest score.
pub fn list(
    host: &Host,
    contest: i32,
    one_in: u32,
    markers: &[String],
    q: &HabitQuery,
) -> Result<(Vec<Flagged>, Counts, ProfileStatus), SdkError> {
    let (profile, status) = match stored(host, contest)? {
        Some((profile, status)) => (Some(profile), status),
        None => (None, unfitted(host, contest)?),
    };
    let profile = profile.as_ref();
    let mut pc = Params::new();
    let cte = flagged_sql(&mut pc, profile, contest, one_in, markers, None);
    let filter = filter_sql(&mut pc, q);
    let counts = host
        .db
        .query_one_with_args::<Counts>(
            &format!(
                "{cte} SELECT count(*) FILTER (WHERE {filter}) AS total, \
                   count(*) FILTER (WHERE {NEEDS_REVIEW}) AS to_review, \
                   (SELECT count(DISTINCT problem_id) FROM scored WHERE structure IS NOT NULL) \
                     AS structure_problems \
                 FROM listed"
            ),
            &pc.into_args(),
        )?
        .unwrap_or(Counts {
            total: 0,
            to_review: 0,
            structure_problems: 0,
        });

    let mut pp = Params::new();
    let cte = flagged_sql(&mut pp, profile, contest, one_in, markers, None);
    let filter = filter_sql(&mut pp, q);
    let per_page = q.per_page.clamp(1, 200);
    let offset = (q.page.max(1) - 1) * per_page;
    let rows: Vec<FlaggedRow> = host.db.query_with_args(
        &format!(
            "{cte} SELECT problem_id, label, title, user_id, username, display_name, \
               disqualified, submission_id, habits, score, note, stripped_from, marker, versions, \
               problems, by_habits, by_shape, structure, shaped_submission, nearest_reference, nearest_label, \
               nearest_alike, \
               match_id, reference_similarity, review, review_note, review_changed \
             FROM listed WHERE {filter} ORDER BY quotable DESC, problems DESC, shaped DESC, \
               top DESC NULLS LAST, user_id, \
               direct DESC, score DESC NULLS LAST, problem_id \
             LIMIT {} OFFSET {}",
            pp.bind(per_page),
            pp.bind(offset),
        ),
        &pp.into_args(),
    )?;
    let flagged = rows
        .into_iter()
        .map(|row| {
            let habits = row
                .habits
                .filter(|_| row.by_habits)
                .map(|bits| Habits::from_bits(u64::from_ne_bytes(bits.to_ne_bytes())));
            Flagged {
                problem_id: row.problem_id,
                label: row.label,
                title: row.title,
                user_id: row.user_id,
                username: row.username,
                display_name: row.display_name,
                disqualified: row.disqualified,
                submission_id: row.submission_id,
                score: row.score.filter(|_| row.by_habits),
                note: row.note,
                stripped_from: row.stripped_from,
                marker: row.marker,
                structure: match (
                    row.by_shape,
                    row.structure,
                    row.nearest_reference,
                    row.nearest_label,
                    row.nearest_alike,
                ) {
                    (true, Some(score), Some(reference_id), Some(reference_label), Some(alike)) => {
                        Some(Structure {
                            submission_id: row.shaped_submission,
                            score,
                            reference_id,
                            reference_label,
                            alike,
                        })
                    }
                    _ => None,
                },
                versions: row.versions,
                problems: row.problems,
                match_id: row.match_id,
                reference_similarity: row.reference_similarity,
                review: row.review,
                review_note: row.review_note,
                review_changed: row.review_changed,
                reasons: profile
                    .zip(habits)
                    .map_or_else(Vec::new, |(profile, habits)| {
                        profile
                            .reasons(habits, REASONS)
                            .into_iter()
                            .map(|(habit, shown, _)| Reason {
                                habit: habit.as_str(),
                                shown,
                            })
                            .collect()
                    }),
            }
        })
        .collect();
    Ok((flagged, counts, status))
}

/// Record `review` (with `note`) on each listed contestant and problem of
/// `rows`, given as `[problem, user]`. The decision is the one their
/// reference match shows, so it names the match's evidence when there is one
/// and the listed submission otherwise. When one of the rows is no longer
/// listed it reaches none. Returns how many rows it reached.
#[allow(clippy::too_many_arguments)]
pub fn set_reviews(
    host: &Host,
    contest: i32,
    one_in: u32,
    markers: &[String],
    rows: &[(i32, i32)],
    review: Review,
    note: Option<&str>,
    reviewer: i32,
) -> Result<u64, SdkError> {
    if rows.is_empty() {
        return Ok(0);
    }
    let profile = stored(host, contest)?.map(|(profile, _)| profile);
    let mut p = Params::new();
    let cte = flagged_sql(&mut p, profile.as_ref(), contest, one_in, markers, None);
    let contest_arg = p.bind(contest);
    let named = p.bind(json!(rows));
    let targets = format!(
        "{cte} SELECT {contest_arg}::int AS contest_id, l.problem_id, l.user_id,
           COALESCE(l.match_submission, l.submission_id) AS submission_id,
           COALESCE(l.match_reference, 0) AS reference_id,
           COALESCE(l.match_revision, 0) AS revision,
           l.direct_submission
         FROM listed l
         WHERE (l.problem_id, l.user_id) IN (
           SELECT (e->>0)::int, (e->>1)::int FROM jsonb_array_elements({named}::jsonb) e)"
    );
    let targets = crate::store::all_of(&targets, crate::store::distinct(rows));
    crate::references::decide(host, p, &targets, review, note, reviewer)
}
