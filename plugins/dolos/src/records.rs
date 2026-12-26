//! What a contest archive keeps of the similarity checks: the pairs and AI
//! matches as last checked, every decision made on them, and the AI
//! references. Decisions are people's work that nothing in the rest of an
//! archive could bring back.

use broccoli_server_sdk::prelude::*;
use broccoli_server_sdk::types::{ArchiveContestInput, ArchiveContestOutput, ArchiveFile};
use serde::Deserialize;

use crate::references::{MATCH_JOINS, MATCH_REVIEW, MatchQuery, match_cols, match_where};
use crate::store::{PAIR_JOINS, PairQuery, REVIEW_JOIN, pair_cols, pair_where};

/// The rows one file holds. A reference is at most 64 KiB, so a file of them
/// stays well under what one answer may carry.
const PAGE: i64 = 200;

/// A contest's rows as a query: one JSON object a row in `line`, ordered by `k`.
type Rows = fn(&mut Params, i32) -> String;

/// The archived tables by folder, in the order they are written.
const TABLES: [(&str, Rows); 5] = [
    ("pairs", |p, contest| {
        format!(
            "SELECT to_jsonb(x) AS line, x.id AS k FROM (SELECT {}, pr.run_id \
             FROM dolos_pair pr {PAIR_JOINS} {REVIEW_JOIN} {}) x",
            pair_cols(),
            pair_where(p, contest, &PairQuery::default()),
        )
    }),
    ("pair-decisions", |p, contest| {
        decisions(
            p,
            contest,
            "dolos_review",
            "lu.username AS left_username, ru.username AS right_username",
            "LEFT JOIN \"user\" lu ON lu.id = d.left_user \
             LEFT JOIN \"user\" ru ON ru.id = d.right_user",
            "d.problem_id, d.left_user, d.right_user",
        )
    }),
    ("ai-matches", |p, contest| {
        format!(
            "SELECT to_jsonb(x) AS line, x.id AS k FROM (SELECT {} \
             FROM dolos_published_match m {MATCH_JOINS} {MATCH_REVIEW} {}) x",
            match_cols(),
            match_where(p, contest, &MatchQuery::default()),
        )
    }),
    ("ai-decisions", |p, contest| {
        decisions(
            p,
            contest,
            "dolos_reference_review",
            "u.username",
            "LEFT JOIN \"user\" u ON u.id = d.user_id",
            "d.problem_id, d.user_id",
        )
    }),
    ("ai-references", |p, contest| {
        format!(
            "SELECT to_jsonb(r) AS line, r.id AS k FROM dolos_reference r WHERE r.contest_id = {}",
            p.bind(contest)
        )
    }),
];

/// Every decision `table` holds, one whose pair or match a later check
/// dropped included, with the names of whom it is about and who made it.
fn decisions(
    p: &mut Params,
    contest: i32,
    table: &str,
    names: &str,
    joins: &str,
    order: &str,
) -> String {
    format!(
        "SELECT to_jsonb(x) AS line, row_number() OVER (ORDER BY x.n) AS k FROM ( \
           SELECT d.*, {names}, reviewer.username AS reviewer, \
             row_number() OVER (ORDER BY {order}) AS n \
           FROM {table} d {joins} LEFT JOIN \"user\" reviewer ON reviewer.id = d.reviewed_by \
           WHERE d.contest_id = {}) x",
        p.bind(contest)
    )
}

/// Where an archive call stands: the table and the page of it to write next.
fn position(cursor: Option<&str>) -> Result<(usize, i64), SdkError> {
    let Some(cursor) = cursor else {
        return Ok((0, 0));
    };
    cursor
        .split_once(':')
        .and_then(|(table, page)| Some((table.parse().ok()?, page.parse().ok()?)))
        .filter(|&(table, page)| table < TABLES.len() && page >= 0)
        .ok_or_else(|| SdkError::Other(format!("unknown archive cursor '{cursor}'")))
}

#[derive(Deserialize)]
struct Lines {
    lines: Option<String>,
    n: i64,
}

/// `[server.archive]`: one page of one table a call.
pub fn archive(host: &Host, input: &ArchiveContestInput) -> Result<ArchiveContestOutput, SdkError> {
    let (table, page) = position(input.cursor.as_deref())?;
    let (folder, rows) = TABLES[table];
    let mut p = Params::new();
    let rows = rows(&mut p, input.contest_id);
    let read: Lines = host
        .db
        .query_one_with_args(
            &format!(
                "SELECT string_agg(line::text, E'\\n' ORDER BY k) AS lines, count(*) AS n \
                 FROM (SELECT line, k FROM ({rows}) t ORDER BY k LIMIT {} OFFSET {}) page",
                p.bind(PAGE),
                p.bind(page * PAGE),
            ),
            &p.into_args(),
        )?
        .ok_or_else(|| SdkError::Other("The page query returned no row".into()))?;
    let files = read
        .lines
        .map(|lines| ArchiveFile {
            path: format!("{folder}/{:04}.jsonl", page + 1),
            content: lines + "\n",
        })
        .into_iter()
        .collect();
    let next = if read.n == PAGE {
        Some((table, page + 1))
    } else {
        Some((table + 1, 0)).filter(|&(table, _)| table < TABLES.len())
    };
    Ok(ArchiveContestOutput {
        files,
        cursor: next.map(|(table, page)| format!("{table}:{page}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_names_a_table_that_exists() {
        assert_eq!(position(None).unwrap(), (0, 0));
        assert_eq!(position(Some("4:12")).unwrap(), (4, 12));
        for bad in ["5:0", "x:1", "1", "0:-1", ""] {
            assert!(position(Some(bad)).is_err(), "{bad}");
        }
    }
}
