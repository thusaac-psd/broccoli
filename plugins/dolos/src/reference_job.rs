//! Resume reference checks from the last committed submission. Each timer
//! handles one bounded batch. The run owns the reference snapshot and the
//! exact common-code mask used for its contestant comparisons.
use std::collections::{HashMap, HashSet};

use broccoli_server_sdk::{Host, error::SdkError};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::engine::{
    Document, Fragment, Grammar, Options,
    analyze::fragments,
    coverage::{Counts, Coverage},
};
use crate::jobs::{SubmissionRow, joined_source};

const BATCH: usize = 512;
const PAGE: usize = 64;

#[derive(Deserialize)]
struct Job {
    run_id: i64,
    contest_id: i32,
    problem_id: i32,
    processed: i32,
    last_id: i32,
    attempt: i32,
    ignored: HashMap<String, HashSet<u64>>,
    min_distinct: usize,
    min_similarity: f64,
}

#[derive(Deserialize)]
struct Reference {
    reference_id: i64,
    language: String,
    source: String,
}

struct Prepared {
    id: i64,
    doc: Document,
    counts: Counts,
}

#[derive(Serialize)]
struct Hit {
    user_id: i32,
    submission_id: i32,
    reference_id: i64,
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

fn batch(host: &Host, job: &Job) -> Result<(), SdkError> {
    let options = Options {
        min_distinct: job.min_distinct,
        min_similarity: job.min_similarity,
        ..Options::default()
    };
    let rows: Vec<Reference> = host.db.query_with_args(
        "SELECT reference_id,language,source FROM dolos_run_reference WHERE run_id=$1 ORDER BY reference_id",
        &[job.run_id],
    )?;
    let empty = HashSet::new();
    let mask = |g: Grammar| job.ignored.get(g.as_str()).unwrap_or(&empty);
    let mut refs = HashMap::new();
    for row in rows {
        let g = Grammar::for_language(&row.language);
        let doc = Document::parse(0, g, &row.source, &options);
        let counts = Counts::filtered(&doc, mask(g));
        if counts.sufficient(options.min_distinct) {
            refs.entry(g).or_insert_with(Vec::new).push(Prepared {
                id: row.reference_id,
                doc,
                counts,
            });
        }
    }
    let mut cursor = job.processed;
    let mut hits = Vec::new();
    let mut done = refs.is_empty();
    for _ in 0..BATCH / PAGE {
        if done {
            break;
        }
        let rows: Vec<SubmissionRow> = host.db.query_with_args(
            "SELECT id,user_id,language,files FROM submission WHERE contest_id=$1 AND problem_id=$2
             AND id>$3 AND id<=$4 ORDER BY id LIMIT $5",
            &[
                job.contest_id,
                job.problem_id,
                cursor,
                job.last_id,
                PAGE as i32,
            ],
        )?;
        done = rows.len() < PAGE;
        for row in rows {
            cursor = row.id;
            let g = Grammar::for_language(&row.language);
            if let Some(choices) = refs.get(&g) {
                let doc = Document::parse(row.user_id, g, &joined_source(&row.files)?, &options);
                if let Some(hit) = closest(row.id, &doc, choices, mask(g), &options) {
                    hits.push(hit);
                }
            }
        }
    }
    let tx = host.db.begin()?;
    // A retry or newer run can supersede this call while it parses sources.
    let advanced = tx.execute_with_args(
        "UPDATE dolos_reference_job SET processed=$1,status=$2,started_at=NULL
         WHERE run_id=$3 AND attempt=$4 AND status='running'",
        &[
            json!(cursor),
            json!(if done || cursor >= job.last_id {
                "done"
            } else {
                "queued"
            }),
            json!(job.run_id),
            json!(job.attempt),
        ],
    )?;
    if advanced == 0 {
        return tx.rollback();
    }
    for chunk in hits.chunks(64) {
        tx.execute_with_args(
            "INSERT INTO dolos_reference_match
             (run_id,contest_id,problem_id,user_id,submission_id,reference_id,grammar,similarity,
              submission_share,reference_share,longest,overlap,submission_total,reference_total,fragments)
             SELECT $1,$2,$3,x.* FROM jsonb_to_recordset($4::jsonb) AS x(
              user_id int,submission_id int,reference_id bigint,grammar text,similarity float8,
              submission_share float8,reference_share float8,longest int,overlap int,
              submission_total int,reference_total int,fragments jsonb)",
            &[
                json!(job.run_id), json!(job.contest_id), json!(job.problem_id), serde_json::to_value(chunk)?,
            ],
        )?;
    }
    tx.commit()
}

pub fn run_next(host: &Host) -> Result<(), SdkError> {
    let tx = host.db.begin()?;
    let job: Option<Job> = tx.query_one(
        "SELECT j.*,r.contest_id,r.problem_id FROM dolos_reference_job j JOIN dolos_run r ON r.id=j.run_id
         WHERE j.status='queued' ORDER BY j.run_id LIMIT 1 FOR UPDATE OF j SKIP LOCKED",
    )?;
    let Some(mut job) = job else {
        return tx.rollback();
    };
    tx.execute_with_args(
        "UPDATE dolos_reference_job SET status='running',started_at=NOW(),attempt=attempt+1 WHERE run_id=$1",
        &[job.run_id],
    )?;
    tx.commit()?;
    job.attempt += 1;
    if let Err(error) = batch(host, &job) {
        host.db.execute_with_args(
            "UPDATE dolos_reference_job SET status='failed',error=$1 WHERE run_id=$2 AND attempt=$3 AND status='running'",
            &[json!(error.to_string()),json!(job.run_id),json!(job.attempt)])?;
        host.log
            .info(&format!("Reference check {} failed: {error}", job.run_id))?;
    }
    Ok(())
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
        Prepared { id, doc, counts }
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
}
