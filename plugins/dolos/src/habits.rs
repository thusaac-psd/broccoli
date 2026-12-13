//! Coding habits as evidence of where a submission comes from. Each reference
//! pass reads the habits of a problem's references and submissions; when one
//! finishes, the contest's profile is fitted from every finished pass: its
//! AI references against its own submissions. A submission is flagged when
//! its score is among the highest of the contest, one in a configured number.
//! The profile is a reason to read a contestant's code, never a finding.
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
use crate::store::like_pattern;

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
    submission_id: i32,
    habits: i64,
    score: Option<f64>,
    note: Option<String>,
    stripped_from: Option<i32>,
    marker: Option<String>,
    versions: i64,
    problems: i64,
    match_id: Option<i64>,
    reference_similarity: Option<f64>,
}

/// One habit behind a flag: shown by the program, or one people show that
/// it lacks.
#[derive(Debug, Serialize)]
pub struct Reason {
    pub habit: &'static str,
    pub shown: bool,
}

/// A contestant's highest-scoring flagged submission on a problem.
#[derive(Debug, Serialize)]
pub struct Flagged {
    pub problem_id: i32,
    pub label: Option<String>,
    pub title: Option<String>,
    pub user_id: i32,
    pub username: String,
    pub display_name: Option<String>,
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
    /// The contestant's flagged versions on this problem.
    pub versions: i64,
    /// The problems this contestant is flagged on, within the list's filters.
    pub problems: i64,
    /// The contestant's reference match on the problem, when there is one.
    pub match_id: Option<i64>,
    pub reference_similarity: Option<f64>,
    pub reasons: Vec<Reason>,
}

/// The flagged submissions under the list's filters: one in `one_in` of the
/// contest's weighed submissions, the highest scores first, and every one
/// with a note, stripped comments or one of `markers`, kept as each
/// contestant's best per problem. Without a profile only the latter are
/// flagged.
fn flagged_sql(
    p: &mut Params,
    profile: Option<&Profile>,
    contest: i32,
    one_in: u32,
    markers: &[String],
    q: &HabitQuery,
) -> String {
    let score = profile.map_or("NULL::float8".to_string(), |profile| {
        score_sql(profile, "h.habits")
    });
    let contest_arg = p.bind(contest);
    let one_in = p.bind(i64::from(one_in.max(1)));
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
               FROM submission s WHERE s.contest_id = {contest_arg}) x
             WHERE x.marker IS NOT NULL",
            tokens.join(", ")
        )
    };
    let mut clauses = vec!["true".to_string()];
    if let Some(problem) = q.problem_id {
        clauses.push(format!("b.problem_id = {}", p.bind(problem)));
    }
    if let Some(user) = q.user_id {
        clauses.push(format!("b.user_id = {}", p.bind(user)));
    }
    if let Some(search) = q.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let s = p.bind(like_pattern(search));
        clauses.push(format!(
            "(u.username ILIKE {s} OR u.display_name ILIKE {s} OR p.title ILIKE {s} \
              OR cp.label ILIKE {s})"
        ));
    }
    format!(
        "WITH marked AS ({marked}),
         scored AS (
           SELECT h.problem_id, h.user_id, h.submission_id, h.habits, h.note,
             {score} AS score,
             (SELECT min(e.submission_id) FROM dolos_pass_habit e
              WHERE e.pass_id = h.pass_id AND e.user_id = h.user_id
                AND e.submission_id < h.submission_id AND e.code_hash = h.code_hash
                AND e.comment_chars >= {STRIP_CHARS}
                AND h.comment_chars * {STRIP_KEEPS_ONE_IN} <= e.comment_chars) AS stripped_from,
             m.marker, true AS weighed
           FROM {FIELD} LEFT JOIN marked m ON m.submission_id = h.submission_id
           WHERE h.contest_id = {contest_arg}
           UNION ALL
           SELECT m.problem_id, m.user_id, m.submission_id, 0::bigint, NULL::text,
             NULL::float8, NULL::int, m.marker, false
           FROM marked m
           WHERE NOT EXISTS (SELECT 1 FROM {FIELD}
                             WHERE h.contest_id = {contest_arg}
                               AND h.submission_id = m.submission_id)),
         placed AS (
           SELECT s.*,
             (s.note IS NOT NULL OR s.stripped_from IS NOT NULL OR s.marker IS NOT NULL)
               AS direct,
             row_number() OVER (ORDER BY s.score DESC NULLS LAST, s.submission_id) AS place,
             count(*) FILTER (WHERE s.weighed) OVER () AS weighed_all
           FROM scored s),
         best AS (
           SELECT DISTINCT ON (user_id, problem_id) problem_id, user_id, submission_id, habits,
             score, note, stripped_from, marker, direct,
             count(*) OVER (PARTITION BY user_id, problem_id) AS versions
           FROM placed
           WHERE direct OR (score IS NOT NULL AND place <= weighed_all / {one_in})
           ORDER BY user_id, problem_id, direct DESC, score DESC NULLS LAST, submission_id),
         listed AS (
           SELECT b.*, cp.label, p.title, u.username, u.display_name,
             m.id AS match_id, m.similarity AS reference_similarity,
             count(*) OVER (PARTITION BY b.user_id) AS problems,
             max(b.score) OVER (PARTITION BY b.user_id) AS top,
             bool_or(b.direct) OVER (PARTITION BY b.user_id) AS quotable
           FROM best b
           JOIN \"user\" u ON u.id = b.user_id
           LEFT JOIN contest_problem cp
             ON cp.contest_id = {contest_arg} AND cp.problem_id = b.problem_id
           LEFT JOIN problem p ON p.id = b.problem_id
           LEFT JOIN dolos_published_match m ON m.contest_id = {contest_arg}
             AND m.problem_id = b.problem_id AND m.user_id = b.user_id AND m.best
           WHERE {})",
        clauses.join(" AND ")
    )
}

/// A page of flagged submissions and the total: contestants with a note or
/// stripped comments first, then those flagged on the most problems, then by
/// their highest score.
pub fn list(
    host: &Host,
    contest: i32,
    one_in: u32,
    markers: &[String],
    q: &HabitQuery,
) -> Result<(Vec<Flagged>, i64, ProfileStatus), SdkError> {
    let (profile, status) = match stored(host, contest)? {
        Some((profile, status)) => (Some(profile), status),
        None => (None, unfitted(host, contest)?),
    };
    let profile = profile.as_ref();
    let mut pc = Params::new();
    let cte = flagged_sql(&mut pc, profile, contest, one_in, markers, q);
    let total = host
        .db
        .query_one_with_args::<CountRow>(
            &format!("{cte} SELECT count(*) AS count FROM listed"),
            &pc.into_args(),
        )?
        .map_or(0, |r| r.count);

    let mut pp = Params::new();
    let cte = flagged_sql(&mut pp, profile, contest, one_in, markers, q);
    let per_page = q.per_page.clamp(1, 200);
    let offset = (q.page.max(1) - 1) * per_page;
    let rows: Vec<FlaggedRow> = host.db.query_with_args(
        &format!(
            "{cte} SELECT problem_id, label, title, user_id, username, display_name, \
               submission_id, habits, score, note, stripped_from, marker, versions, \
               problems, \
               match_id, reference_similarity \
             FROM listed ORDER BY quotable DESC, problems DESC, top DESC NULLS LAST, user_id, \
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
            let habits = Habits::from_bits(u64::from_ne_bytes(row.habits.to_ne_bytes()));
            Flagged {
                problem_id: row.problem_id,
                label: row.label,
                title: row.title,
                user_id: row.user_id,
                username: row.username,
                display_name: row.display_name,
                submission_id: row.submission_id,
                score: row.score,
                note: row.note,
                stripped_from: row.stripped_from,
                marker: row.marker,
                versions: row.versions,
                problems: row.problems,
                match_id: row.match_id,
                reference_similarity: row.reference_similarity,
                reasons: profile
                    .filter(|_| row.score.is_some())
                    .map_or_else(Vec::new, |profile| {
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
    Ok((flagged, total, status))
}
