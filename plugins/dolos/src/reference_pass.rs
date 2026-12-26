//! Reference passes: every version a finished check saw, compared with the
//! problem's reference solutions. A pass runs apart from the contestant
//! comparisons, so a change to the references never repeats them. It binds to
//! the problem's newest finished check and snapshots the references when it
//! starts, then compares one bounded batch per timer delivery and resumes
//! after the last submission a committed batch compared. The problem shows
//! its previous pass until a newer one finishes.

use std::collections::{HashMap, HashSet};

use broccoli_server_sdk::{Host, Transaction, error::SdkError};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::engine::{
    Document, Fragment, Grammar, Options,
    analyze::fragments,
    coverage::{Counts, Coverage},
    habits::{WEIGHED_CHARS, read},
    structure,
};
use crate::jobs::{BY_CONTESTANT, joined_source};

/// Submissions one timer delivery compares, read `PAGE` at a time.
const BATCH: usize = 512;
const PAGE: usize = 64;
/// Batches of a pass that may fail or lose their call in a row before the
/// pass stops as failed. A failure short of it retries from where the pass
/// stopped.
pub const MAX_FAILURES: i32 = 3;

/// Queue work in the same transaction as the library change or the check.
/// A bound pass already has its inputs, even while it waits between batches.
/// Only fresh requests can be combined.
pub fn queue(tx: &Transaction, contest: i32, problems: &[i32]) -> Result<u64, SdkError> {
    tx.execute_with_args(
        "INSERT INTO dolos_reference_pass (contest_id, problem_id)
         SELECT $1, x.pid
         FROM (SELECT DISTINCT jsonb_array_elements_text($2::jsonb)::int AS pid) x
         WHERE EXISTS (SELECT 1 FROM dolos_run d
                       WHERE d.contest_id = $1 AND d.problem_id = x.pid AND d.status = 'done')
           AND (EXISTS (SELECT 1 FROM dolos_reference r WHERE r.contest_id = $1 AND r.problem_id = x.pid)
             OR EXISTS (SELECT 1 FROM dolos_reference_pass p WHERE p.contest_id = $1 AND p.problem_id = x.pid))
         ORDER BY x.pid
         ON CONFLICT (contest_id, problem_id)
           WHERE status = 'queued' AND run_id IS NULL DO NOTHING",
        &[json!(contest), json!(problems)],
    )
}

/// The oldest queued pass of a problem may start once no pass is running.
const STARTABLE: &str = "p.status = 'queued' AND NOT EXISTS (
     SELECT 1 FROM dolos_reference_pass r
     WHERE r.contest_id = p.contest_id AND r.problem_id = p.problem_id
       AND (r.status = 'running' OR (r.status = 'queued' AND r.id < p.id)))";

/// Whether a pass waits that a delivery could start.
pub fn startable(host: &Host) -> Result<bool, SdkError> {
    #[derive(Deserialize)]
    struct Found {
        found: bool,
    }
    let found: Option<Found> = host.db.query_one(&format!(
        "SELECT EXISTS (SELECT 1 FROM dolos_reference_pass p WHERE {STARTABLE}) AS found"
    ))?;
    Ok(found.is_some_and(|f| f.found))
}

#[derive(Deserialize)]
struct Claimed {
    id: i64,
    bound: bool,
}

#[derive(Deserialize)]
struct Pass {
    id: i64,
    contest_id: i32,
    problem_id: i32,
    compared_through: i32,
    last_submission: i32,
    attempt: i32,
    ignored: HashMap<String, HashSet<u64>>,
    min_distinct: usize,
    min_similarity: f64,
}

#[derive(Deserialize)]
struct Reference {
    reference_id: i64,
    revision: i32,
    language: String,
    source: String,
}

struct Prepared {
    id: i64,
    revision: i32,
    doc: Document,
    counts: Counts,
}

/// What a pass reads in one program.
#[derive(Serialize)]
struct Shown {
    /// The submission or the reference.
    id: i64,
    user_id: i32,
    /// Its habits, when it holds enough code to weigh them.
    habits: Option<u64>,
    code_hash: i64,
    comment_chars: i32,
    note: Option<String>,
    /// The problem's shapes an accepted submission shows.
    shape: Option<String>,
}

fn shown(id: i64, user_id: i32, grammar: Grammar, source: &str) -> Option<Shown> {
    let reading = read(grammar, source)?;
    Some(Shown {
        id,
        user_id,
        habits: (reading.chars >= WEIGHED_CHARS).then(|| reading.habits.bits()),
        code_hash: i64::from_ne_bytes(reading.code_hash.to_ne_bytes()),
        comment_chars: i32::try_from(reading.comment_chars).unwrap_or(i32::MAX),
        note: reading.note,
        shape: None,
    })
}

/// A submission as a pass reads it.
#[derive(Deserialize)]
struct Read {
    id: i32,
    user_id: i32,
    language: String,
    files: serde_json::Value,
    accepted: bool,
}

/// The shapes a reference shows.
#[derive(Serialize)]
struct ReferenceShape {
    id: i64,
    shape: String,
}

/// The shapes a pass scores its problem's structure on: those common among
/// its references or among the problem's first accepted submissions. The
/// same in every batch of a pass, and empty with too few references to fit
/// from.
fn shape_vocabulary(
    host: &Host,
    pass: &Pass,
    references: &[HashSet<u64>],
) -> Result<Vec<u64>, SdkError> {
    if references.len() < structure::FIT_REFERENCES {
        return Ok(Vec::new());
    }
    let rows: Vec<Read> = host.db.query_with_args(
        &format!(
            "SELECT id, user_id, language, files, true AS accepted FROM submission s \
             WHERE contest_id = $1 AND problem_id = $2 AND id <= $3 AND verdict = 'Accepted' \
               AND {BY_CONTESTANT} \
             ORDER BY id LIMIT $4"
        ),
        &[
            pass.contest_id,
            pass.problem_id,
            pass.last_submission,
            structure::SAMPLE as i32,
        ],
    )?;
    let mut sample = Vec::new();
    for row in rows {
        let source = joined_source(&row.files)?;
        sample.extend(structure::shapes(
            Grammar::for_language(&row.language),
            &source,
        ));
    }
    Ok(structure::vocabulary(references, &sample))
}

#[derive(Serialize)]
struct Hit {
    user_id: i32,
    submission_id: i32,
    reference_id: i64,
    revision: i32,
    grammar: &'static str,
    similarity: f64,
    submission_share: f64,
    reference_share: f64,
    longest: u32,
    overlap: u32,
    submission_total: u32,
    reference_total: u32,
    fragments: Vec<Fragment>,
}

/// A submission's closest reference in its grammar, once the fingerprints
/// the contestants share are left out of both.
fn closest(
    id: i32,
    doc: &Document,
    refs: &[Prepared],
    ignored: &HashSet<u64>,
    options: &Options,
) -> Option<Hit> {
    let counts = Counts::filtered(doc, ignored);
    if !counts.sufficient(options.min_distinct) {
        return None;
    }
    let mut best: Option<(&Prepared, Coverage)> = None;
    for r in refs {
        if r.doc.grammar != doc.grammar || !r.counts.sufficient(options.min_distinct) {
            continue;
        }
        let Some(c) = counts.coverage(&r.counts) else {
            continue;
        };
        if c.distinct == 0 || c.similarity() < options.min_similarity {
            continue;
        }
        if best
            .as_ref()
            .is_none_or(|(_, score)| score.similarity() < c.similarity())
        {
            best = Some((r, c));
        }
    }
    let (r, c) = best?;
    let fragments = fragments(&doc.prints, &r.doc.prints, ignored);
    Some(Hit {
        user_id: doc.user_id,
        submission_id: id,
        reference_id: r.id,
        revision: r.revision,
        grammar: doc.grammar.as_str(),
        similarity: c.similarity(),
        submission_share: c.left,
        reference_share: c.right,
        longest: fragments.iter().map(|f| f.length).max().unwrap_or(0),
        overlap: c.overlap,
        submission_total: counts.total(),
        reference_total: r.counts.total(),
        fragments,
    })
}

/// Starts the oldest pass that may start and compares one batch. Returns
/// whether it found one.
pub fn run_next(host: &Host) -> Result<bool, SdkError> {
    let Some(pass) = claim(host)? else {
        return Ok(false);
    };
    if let Err(error) = batch(host, &pass) {
        failed(host, &pass, &error.to_string())?;
        host.log.info(&format!(
            "dolos: reference pass {} failed: {error}",
            pass.id
        ))?;
    }
    Ok(true)
}

/// Marks the oldest startable pass running under a new attempt, binding a
/// fresh one to the problem's newest finished check and its references. A
/// check that recorded no ignored fingerprints was made by an earlier engine
/// and is never bound: the problem's next check queues the pass again.
fn claim(host: &Host) -> Result<Option<Pass>, SdkError> {
    let tx = host.db.begin()?;
    let claimed: Option<Claimed> = tx.query_one(&format!(
        "SELECT p.id, p.run_id IS NOT NULL AS bound FROM dolos_reference_pass p \
         WHERE {STARTABLE} ORDER BY p.id LIMIT 1 FOR UPDATE OF p SKIP LOCKED"
    ))?;
    let Some(claimed) = claimed else {
        tx.rollback()?;
        return Ok(None);
    };
    if claimed.bound && superseded(&tx, claimed.id)? {
        tx.commit()?;
        return Ok(None);
    }
    if !claimed.bound {
        let bound = tx.execute_with_args(
            "UPDATE dolos_reference_pass p SET run_id = r.id, \
               last_submission = COALESCE(r.last_submission, 0), ignored = r.ignored, \
               min_distinct = r.min_distinct, min_similarity = r.min_similarity \
             FROM dolos_run r \
             WHERE p.id = $1 AND r.id = (SELECT max(d.id) FROM dolos_run d \
               WHERE d.contest_id = p.contest_id AND d.problem_id = p.problem_id \
                 AND d.status = 'done' AND d.ignored IS NOT NULL)",
            &[claimed.id],
        )?;
        if bound == 0 {
            // No check has finished: the first one to finish queues its own.
            tx.execute_with_args(
                "DELETE FROM dolos_reference_pass WHERE id = $1",
                &[claimed.id],
            )?;
            tx.commit()?;
            return Ok(None);
        }
        tx.execute_with_args(
            "INSERT INTO dolos_pass_reference \
               (pass_id, reference_id, revision, label, language, source) \
             SELECT p.id, r.id, r.revision, r.label, r.language, r.source \
             FROM dolos_reference_pass p JOIN dolos_reference r \
               ON r.contest_id = p.contest_id AND r.problem_id = p.problem_id \
             WHERE p.id = $1",
            &[claimed.id],
        )?;
    }
    tx.execute_with_args(
        "UPDATE dolos_reference_pass \
         SET status = 'running', started_at = NOW(), attempt = attempt + 1 WHERE id = $1",
        &[claimed.id],
    )?;
    let pass: Option<Pass> = tx.query_one_with_args(
        "SELECT id, contest_id, problem_id, compared_through, last_submission, attempt, \
           ignored, min_distinct, min_similarity \
         FROM dolos_reference_pass WHERE id = $1",
        &[claimed.id],
    )?;
    tx.commit()?;
    Ok(pass)
}

/// Compares the next batch of submissions and commits its matches with the
/// pass's progress, only while this attempt still owns the pass.
fn batch(host: &Host, pass: &Pass) -> Result<(), SdkError> {
    let options = Options {
        min_distinct: pass.min_distinct,
        min_similarity: pass.min_similarity,
        ..Options::default()
    };
    let rows: Vec<Reference> = host.db.query_with_args(
        "SELECT reference_id, revision, language, source FROM dolos_pass_reference \
         WHERE pass_id = $1 ORDER BY reference_id",
        &[pass.id],
    )?;
    let no_references = rows.is_empty();
    let empty = HashSet::new();
    let mask = |g: Grammar| pass.ignored.get(g.as_str()).unwrap_or(&empty);
    let mut refs: HashMap<Grammar, Vec<Prepared>> = HashMap::new();
    let mut reference_habits = Vec::new();
    let mut reference_shapes = Vec::new();
    for row in rows {
        let g = Grammar::for_language(&row.language);
        reference_habits.extend(shown(row.reference_id, 0, g, &row.source));
        reference_shapes
            .extend(structure::shapes(g, &row.source).map(|shapes| (row.reference_id, shapes)));
        let doc = Document::parse(0, g, &row.source, &options);
        let counts = Counts::filtered(&doc, mask(g));
        if counts.sufficient(options.min_distinct) {
            refs.entry(g).or_default().push(Prepared {
                id: row.reference_id,
                revision: row.revision,
                doc,
                counts,
            });
        }
    }
    let vocabulary = {
        let sets: Vec<HashSet<u64>> = reference_shapes.iter().map(|r| r.1.clone()).collect();
        shape_vocabulary(host, pass, &sets)?
    };
    let reference_shapes: Vec<ReferenceShape> = if vocabulary.is_empty() {
        Vec::new()
    } else {
        reference_shapes
            .iter()
            .map(|(id, shapes)| ReferenceShape {
                id: *id,
                shape: structure::Shown::of(&vocabulary, shapes).to_hex(),
            })
            .collect()
    };
    let mut cursor = pass.compared_through;
    let mut hits = Vec::new();
    let mut submission_habits = Vec::new();
    // References too short to match still leave every submission to read for
    // its habits, comments and copies.
    let mut finished = no_references;
    for _ in 0..BATCH / PAGE {
        if finished {
            break;
        }
        let rows: Vec<Read> = host.db.query_with_args(
            &format!(
                "SELECT id, user_id, language, files, \
                   COALESCE(verdict = 'Accepted', false) AS accepted FROM submission s \
                 WHERE contest_id = $1 AND problem_id = $2 AND id > $3 AND id <= $4 \
                   AND {BY_CONTESTANT} \
                 ORDER BY id LIMIT $5"
            ),
            &[
                pass.contest_id,
                pass.problem_id,
                cursor,
                pass.last_submission,
                PAGE as i32,
            ],
        )?;
        finished = rows.len() < PAGE;
        for row in rows {
            cursor = row.id;
            let g = Grammar::for_language(&row.language);
            let choices = refs.get(&g);
            if choices.is_none() && g != Grammar::Cpp {
                continue;
            }
            let source = joined_source(&row.files)?;
            if let Some(mut shown) = shown(i64::from(row.id), row.user_id, g, &source) {
                if row.accepted && !vocabulary.is_empty() {
                    shown.shape = structure::shapes(g, &source)
                        .map(|shapes| structure::Shown::of(&vocabulary, &shapes).to_hex());
                }
                submission_habits.push(shown);
            }
            if let Some(choices) = choices {
                let doc = Document::parse(row.user_id, g, &source, &options);
                if let Some(hit) = closest(row.id, &doc, choices, mask(g), &options) {
                    hits.push(hit);
                }
            }
        }
    }
    let finished = finished || cursor >= pass.last_submission;

    let tx = host.db.begin()?;
    // A lost call's retry, or a newer attempt, may own the pass by now.
    let owned = tx.execute_with_args(
        "UPDATE dolos_reference_pass SET compared_through = $1, failures = 0 \
         WHERE id = $2 AND attempt = $3 AND status = 'running'",
        &[json!(cursor), json!(pass.id), json!(pass.attempt)],
    )?;
    if owned == 0 {
        return tx.rollback();
    }
    if superseded(&tx, pass.id)? {
        return tx.commit();
    }
    for chunk in hits.chunks(64) {
        tx.execute_with_args(
            "INSERT INTO dolos_pass_match (pass_id, contest_id, problem_id, user_id, \
               submission_id, reference_id, revision, grammar, similarity, submission_share, \
               reference_share, longest, overlap, submission_total, reference_total, fragments) \
             SELECT $1, $2, $3, x.* FROM jsonb_to_recordset($4::jsonb) AS x(user_id int, \
               submission_id int, reference_id bigint, revision int, grammar text, \
               similarity float8, submission_share float8, reference_share float8, \
               longest int, overlap int, submission_total int, reference_total int, \
               fragments jsonb)",
            &[
                json!(pass.id),
                json!(pass.contest_id),
                json!(pass.problem_id),
                serde_json::to_value(chunk)?,
            ],
        )?;
    }
    if pass.compared_through == 0 {
        tx.execute_with_args(
            "UPDATE dolos_pass_reference r SET habits = x.habits \
             FROM jsonb_to_recordset($2::jsonb) AS x(id bigint, habits bigint) \
             WHERE r.pass_id = $1 AND r.reference_id = x.id",
            &[json!(pass.id), serde_json::to_value(&reference_habits)?],
        )?;
        tx.execute_with_args(
            "UPDATE dolos_pass_reference r SET shape = x.shape \
             FROM jsonb_to_recordset($2::jsonb) AS x(id bigint, shape text) \
             WHERE r.pass_id = $1 AND r.reference_id = x.id",
            &[json!(pass.id), serde_json::to_value(&reference_shapes)?],
        )?;
    }
    for chunk in submission_habits.chunks(256) {
        tx.execute_with_args(
            "INSERT INTO dolos_pass_habit (pass_id, contest_id, problem_id, submission_id, \
               user_id, habits, code_hash, comment_chars, note, shape) \
             SELECT $1, $2, $3, x.id, x.user_id, x.habits, x.code_hash, x.comment_chars, \
               x.note, x.shape \
             FROM jsonb_to_recordset($4::jsonb) AS x(id int, user_id int, habits bigint, \
               code_hash bigint, comment_chars int, note text, shape text) \
             ON CONFLICT (pass_id, submission_id) DO NOTHING",
            &[
                json!(pass.id),
                json!(pass.contest_id),
                json!(pass.problem_id),
                serde_json::to_value(chunk)?,
            ],
        )?;
    }
    if finished {
        score_structure(&tx, pass)?;
        publish(&tx, pass.id)?;
        crate::habits::refit(&tx, pass.contest_id)?;
    } else {
        tx.execute_with_args(
            "UPDATE dolos_reference_pass SET status = 'queued', started_at = NULL WHERE id = $1",
            &[pass.id],
        )?;
    }
    tx.commit()
}

/// Deletes the pass when a newer one waits for its problem: the newer one
/// compares the newer references against the newest check, so this one's
/// remaining work would be thrown away. Returns whether it went.
fn superseded(tx: &Transaction, id: i64) -> Result<bool, SdkError> {
    let deleted = tx.execute_with_args(
        "DELETE FROM dolos_reference_pass p WHERE p.id = $1 AND EXISTS (SELECT 1 \
           FROM dolos_reference_pass q WHERE q.contest_id = p.contest_id \
             AND q.problem_id = p.problem_id AND q.status = 'queued' AND q.id > p.id)",
        &[id],
    )?;
    Ok(deleted > 0)
}

#[derive(Deserialize)]
struct Shaped {
    id: i64,
    shape: String,
}

#[derive(Serialize)]
struct Structure {
    id: i64,
    score: f64,
    nearest: i64,
    alike: f64,
}

/// Scores how much each accepted submission of a finished pass is shaped
/// like the pass's references, and names the reference it is most like. A
/// problem with too few references or accepted submissions gets no scores.
fn score_structure(tx: &Transaction, pass: &Pass) -> Result<(), SdkError> {
    let read = |rows: Vec<Shaped>| -> Result<(Vec<i64>, Vec<structure::Shown>), SdkError> {
        let mut ids = Vec::with_capacity(rows.len());
        let mut shapes = Vec::with_capacity(rows.len());
        for row in rows {
            let shape = structure::Shown::from_hex(&row.shape).ok_or_else(|| {
                SdkError::Other(format!("the stored shapes of {} are not hex", row.id))
            })?;
            ids.push(row.id);
            shapes.push(shape);
        }
        Ok((ids, shapes))
    };
    let (reference_ids, model) = read(tx.query_with_args(
        "SELECT reference_id AS id, shape FROM dolos_pass_reference \
         WHERE pass_id = $1 AND shape IS NOT NULL ORDER BY reference_id",
        &[pass.id],
    )?)?;
    let (submission_ids, field) = read(tx.query_with_args(
        "SELECT submission_id::bigint AS id, shape FROM dolos_pass_habit \
         WHERE pass_id = $1 AND shape IS NOT NULL ORDER BY submission_id",
        &[pass.id],
    )?)?;
    let features = model.first().map_or(0, |shape| shape.to_hex().len() * 4);
    let seed = u64::from(pass.problem_id.unsigned_abs());
    let Some(scores) = structure::scores(&model, &field, features, seed) else {
        return Ok(());
    };
    let scored: Vec<Structure> = submission_ids
        .iter()
        .zip(&field)
        .zip(scores)
        .filter_map(|((id, shape), score)| {
            let (at, alike) = structure::nearest(&model, shape)?;
            Some(Structure {
                id: *id,
                score,
                nearest: reference_ids[at],
                alike,
            })
        })
        .collect();
    for chunk in scored.chunks(512) {
        tx.execute_with_args(
            "UPDATE dolos_pass_habit h SET structure = x.score, \
               nearest_reference = x.nearest, nearest_alike = x.alike \
             FROM jsonb_to_recordset($2::jsonb) \
               AS x(id int, score float8, nearest bigint, alike float8) \
             WHERE h.pass_id = $1 AND h.submission_id = x.id",
            &[json!(pass.id), serde_json::to_value(chunk)?],
        )?;
    }
    Ok(())
}

/// Shows a finished pass in place of the problem's older passes, and marks
/// each contestant's strongest match with the number of their versions that
/// matched.
fn publish(tx: &Transaction, id: i64) -> Result<(), SdkError> {
    tx.execute_with_args(
        "DELETE FROM dolos_reference_pass o USING dolos_reference_pass p \
         WHERE p.id = $1 AND o.contest_id = p.contest_id AND o.problem_id = p.problem_id \
           AND o.id < p.id AND o.status IN ('done', 'failed')",
        &[id],
    )?;
    tx.execute_with_args(
        "UPDATE dolos_pass_match m SET best = true, versions = x.n \
         FROM (SELECT DISTINCT ON (user_id) id, count(*) OVER (PARTITION BY user_id) AS n \
               FROM dolos_pass_match WHERE pass_id = $1 \
               ORDER BY user_id, similarity DESC, longest DESC, submission_id) x \
         WHERE m.id = x.id",
        &[id],
    )?;
    tx.execute_with_args(
        "UPDATE dolos_reference_pass SET status = 'done', started_at = NULL, \
           finished_at = NOW(), error = NULL WHERE id = $1",
        &[id],
    )?;
    Ok(())
}

/// Records a failed batch: the pass waits to retry from where it stopped,
/// or stops as failed after [`MAX_FAILURES`] in a row.
fn failed(host: &Host, pass: &Pass, error: &str) -> Result<(), SdkError> {
    let tx = host.db.begin()?;
    let owned: Option<serde_json::Value> = tx.query_one_with_args(
        "SELECT id FROM dolos_reference_pass \
         WHERE id = $1 AND attempt = $2 AND status = 'running' FOR UPDATE",
        &[pass.id, i64::from(pass.attempt)],
    )?;
    if owned.is_none() {
        return tx.rollback();
    }
    if !superseded(&tx, pass.id)? {
        tx.execute_with_args(&release_sql("id = $1"), &[json!(pass.id), json!(error)])?;
    }
    tx.commit()
}

/// Gives a running pass back after a failure (`$2` the error, `filter` the
/// passes): it waits to retry, or stops as failed once it has failed
/// [`MAX_FAILURES`] times in a row.
fn release_sql(filter: &str) -> String {
    format!(
        "UPDATE dolos_reference_pass SET failures = failures + 1, error = $2, \
           started_at = NULL, \
           status = CASE WHEN failures + 1 >= {MAX_FAILURES} THEN 'failed' ELSE 'queued' END, \
           finished_at = CASE WHEN failures + 1 >= {MAX_FAILURES} THEN NOW() END \
         WHERE status = 'running' AND {filter}"
    )
}

/// Gives back passes whose call was lost while running longer than `minutes`:
/// one a newer pass supersedes goes, the rest retry or fail like a failed
/// batch.
pub fn release_lost(host: &Host, minutes: i64) -> Result<(), SdkError> {
    let lost = "started_at < NOW() - make_interval(mins => $1::int)";
    let tx = host.db.begin()?;
    tx.execute_with_args(
        &format!(
            "DELETE FROM dolos_reference_pass p WHERE p.status = 'running' AND p.{lost} \
               AND EXISTS (SELECT 1 FROM dolos_reference_pass q \
                 WHERE q.contest_id = p.contest_id AND q.problem_id = p.problem_id \
                   AND q.status = 'queued')"
        ),
        &[minutes],
    )?;
    tx.execute_with_args(
        &release_sql(lost),
        &[json!(minutes), json!(crate::jobs::TIMED_OUT)],
    )?;
    tx.commit()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(language: Grammar, hashes: &[u64]) -> Document {
        use crate::engine::analyze::Fingerprint;
        Document {
            user_id: 7,
            grammar: language,
            prints: hashes
                .iter()
                .map(|&hash| Fingerprint {
                    hash,
                    start: Default::default(),
                    end: Default::default(),
                })
                .collect(),
        }
    }

    fn reference(id: i64, hashes: &[u64], mask: &HashSet<u64>) -> Prepared {
        let doc = doc(Grammar::Cpp, hashes);
        let counts = Counts::filtered(&doc, mask);
        Prepared {
            id,
            revision: 1,
            doc,
            counts,
        }
    }

    #[test]
    fn matching_removes_common_fingerprints_and_checks_both_remaining_sizes() {
        let mask = HashSet::from([1, 2, 3]);
        let opts = Options {
            min_distinct: 2,
            ..Options::default()
        };
        let sub = doc(Grammar::Cpp, &[1, 2, 3, 4, 5, 6]);
        for hashes in [&[1, 2, 3, 7, 8][..], &[1, 2, 3, 4][..]] {
            assert!(closest(1, &sub, &[reference(2, hashes, &mask)], &mask, &opts).is_none());
        }
        let refs = [
            reference(2, &[1, 2, 3, 4, 5], &mask),
            reference(3, &[4, 5], &mask),
        ];
        assert!(closest(1, &doc(Grammar::Cpp, &[1, 2, 3, 4]), &refs, &mask, &opts).is_none());
        assert!(closest(1, &doc(Grammar::Java, &[4, 5]), &refs, &mask, &opts).is_none());
        let hit = closest(1, &sub, &refs, &mask, &opts).unwrap();
        assert_eq!(hit.reference_id, 2);
        assert_eq!(
            (hit.submission_total, hit.reference_total, hit.overlap),
            (3, 2, 2)
        );
        assert_eq!(hit.longest, 2);
    }

    #[test]
    fn a_failure_retries_until_the_limit_then_stops() {
        let sql = release_sql("id = $1");
        assert!(sql.contains(&format!("failures + 1 >= {MAX_FAILURES} THEN 'failed'")));
        assert!(sql.contains("ELSE 'queued'"));
        assert!(sql.ends_with("WHERE status = 'running' AND id = $1"));
    }
}
