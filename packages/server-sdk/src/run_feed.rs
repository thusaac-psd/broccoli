//! The run feed a contest plugin serves for broadcast overlays: the
//! contest's latest runs, latest first, in one shape whatever the contest's
//! rules, so an overlay reads any contest's feed without knowing its type.
//!
//! A plugin builds a [`RunFeed`] and serves it as its route's JSON body. A
//! field the plugin does not know, or the viewer may not see, is left out of
//! the JSON rather than sent as `null`.
//!
//! The route takes two query parameters. With [`TEAM_PARAM`], the feed
//! holds that team's runs alone, up to [`TEAM_RUNS`], under the same rules,
//! so an overlay can draw one team's history (its timeline). With
//! [`AFTER_PARAM`], it holds the runs whose ids are above the one given,
//! lowest id first, up to [`PAGE_RUNS`] ([`RunFeed::page_after`]), so a reader
//! that needs every run (an export) walks the contest page by page. Each run
//! shows as it does in the latest-first feed: a page shows a viewer nothing
//! the feed would not.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::types::Verdict;

/// The run route's query parameter naming one team, by user id.
pub const TEAM_PARAM: &str = "user_id";

/// The most runs a run route serves for one team.
pub const TEAM_RUNS: usize = 200;

/// The run route's query parameter that pages the feed: a run id, the last
/// one the reader holds, or `0` for the first page.
pub const AFTER_PARAM: &str = "after";

/// The most runs one page of the feed holds.
pub const PAGE_RUNS: usize = 500;

/// The run id a run route's `query` pages after, if any. `Err` holds the
/// value that is not a run id, which the route refuses.
pub fn after_of(query: &HashMap<String, String>) -> Result<Option<i32>, String> {
    match query.get(AFTER_PARAM) {
        None => Ok(None),
        Some(value) => value
            .parse::<i32>()
            .ok()
            .filter(|id| *id >= 0)
            .map(Some)
            .ok_or_else(|| value.clone()),
    }
}

/// The team a run route's `query` names, if any. `Err` holds the value that
/// is not a user id, which the route refuses.
pub fn team_of(query: &HashMap<String, String>) -> Result<Option<i32>, String> {
    match query.get(TEAM_PARAM) {
        None => Ok(None),
        Some(value) => value
            .parse::<i32>()
            .ok()
            .filter(|id| *id > 0)
            .map(Some)
            .ok_or_else(|| value.clone()),
    }
}

/// A contest's run feed, as one viewer may see it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunFeed {
    /// The board is holding results back from this viewer right now: it is
    /// frozen with runs made in the freeze, or the contest's feedback level
    /// shows this viewer no problem's score. The runs it holds back are
    /// [`RunStatus::Pending`].
    pub held_back: bool,
    /// The latest runs, latest first; on a page ([`AFTER_PARAM`]), the runs
    /// after its cursor, lowest id first.
    pub runs: Vec<FeedRun>,
    /// A page stopped at [`PAGE_RUNS`]: more runs follow its last.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

impl RunFeed {
    /// The page of this feed after run `after`: its runs whose ids are above
    /// it, lowest first, at most [`PAGE_RUNS`], with [`more`](Self::more)
    /// set when it stopped short. A plugin builds the feed over at least one
    /// run past the page, so `more` is told.
    pub fn page_after(mut self, after: i32) -> Self {
        self.runs.retain(|run| run.id > after);
        self.runs.sort_by_key(|run| run.id);
        self.more = self.runs.len() > PAGE_RUNS;
        self.runs.truncate(PAGE_RUNS);
        self
    }
}

/// Whether a run's result is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    /// No result shown: still being judged, or held back from this viewer.
    Pending,
    /// Judged, and its result is shown.
    Judged,
}

/// One run of a [`RunFeed`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeedRun {
    /// The submission's id: a key to tell one run from another as its result
    /// arrives. It tells nothing of the result, only that the run exists.
    pub id: i32,
    pub user_id: i32,
    pub username: String,
    /// The name the contest shows for the contestant.
    pub display_name: String,
    pub problem_id: i32,
    /// The problem's label in the contest.
    pub label: String,
    /// The language the run is written in, as the contest names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// When the run was made, in whole seconds on the contestant's own
    /// contest clock (a late start or a pause of their own moves it).
    pub contest_seconds: i64,
    /// When the run was made, in whole seconds on the contest's own clock,
    /// the pauses of the whole contest alone taken out: what a reader ages a
    /// run by, against the contest's time now and the board's
    /// `holds_from_seconds`. It differs from `contest_seconds` for a
    /// contestant who started late or was paused alone.
    pub at_seconds: i64,
    /// When the run was made, in epoch milliseconds on the server's clock:
    /// what every overlay reading the feed times the run from alike.
    pub submitted_at_ms: i64,
    /// When the run's result was given, in epoch milliseconds on the
    /// server's clock. Set only on a judged run, so a run whose result is
    /// held back tells nothing of when it was judged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judged_at_ms: Option<i64>,
    pub status: RunStatus,
    /// The run solved the problem. Set only on a judged run, and only by a
    /// contest whose rules say when a problem is solved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted: Option<bool>,
    /// The judged verdict, on a judged run of a contest that shows one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    /// The problem's score on the board once this run counted, on a judged
    /// run of a contest that scores problems.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    /// The run is the problem's first solve in the contest.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first_solve: bool,
    /// The contestant stands disqualified: the run is shown, marked, and
    /// counts for nothing on the board.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disqualified: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_route_reads_its_cursor_from_the_query() {
        let query = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect::<HashMap<_, _>>()
        };
        assert_eq!(after_of(&query(&[])), Ok(None));
        assert_eq!(after_of(&query(&[("after", "0")])), Ok(Some(0)));
        assert_eq!(after_of(&query(&[("after", "981")])), Ok(Some(981)));
        for bad in ["", "-1", "4x", "99999999999"] {
            assert_eq!(after_of(&query(&[("after", bad)])), Err(bad.to_owned()));
        }
    }

    fn run(id: i32) -> FeedRun {
        FeedRun {
            id,
            user_id: 3,
            username: "ana".into(),
            display_name: "Ana".into(),
            problem_id: 10,
            label: "A".into(),
            language: None,
            contest_seconds: 125,
            at_seconds: 125,
            submitted_at_ms: 1_700_000_125_000,
            judged_at_ms: None,
            status: RunStatus::Pending,
            accepted: None,
            verdict: None,
            score: None,
            first_solve: false,
            disqualified: false,
        }
    }

    #[test]
    fn a_page_holds_the_runs_after_its_cursor_lowest_first() {
        let feed = |ids: &[i32]| RunFeed {
            held_back: true,
            runs: ids.iter().map(|&id| run(id)).collect(),
            more: false,
        };
        let page = feed(&[9, 4, 7, 2]).page_after(3);
        assert_eq!(
            page.runs.iter().map(|r| r.id).collect::<Vec<_>>(),
            [4, 7, 9]
        );
        assert!(!page.more);
        assert!(page.held_back);
        let ids: Vec<i32> = (1..=PAGE_RUNS as i32 + 1).rev().collect();
        let full = feed(&ids).page_after(0);
        assert_eq!(full.runs.len(), PAGE_RUNS);
        assert_eq!(full.runs.last().map(|r| r.id), Some(PAGE_RUNS as i32));
        assert!(full.more);
        let value = serde_json::to_value(&full).unwrap();
        assert_eq!(value["more"], true);
        let last = feed(&ids).page_after(PAGE_RUNS as i32);
        assert_eq!(last.runs.len(), 1);
        assert!(serde_json::to_value(&last).unwrap().get("more").is_none());
    }

    #[test]
    fn a_run_route_reads_its_team_from_the_query() {
        let query = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect::<HashMap<_, _>>()
        };
        assert_eq!(team_of(&query(&[])), Ok(None));
        assert_eq!(team_of(&query(&[("user_id", "42")])), Ok(Some(42)));
        for bad in ["", "0", "-3", "4x", "99999999999"] {
            assert_eq!(team_of(&query(&[("user_id", bad)])), Err(bad.to_owned()));
        }
    }

    /// A field unknown or hidden is left out, never `null`, and a run that
    /// is not a first solve says nothing of it.
    #[test]
    fn a_run_leaves_out_what_it_does_not_show() {
        let run = FeedRun {
            id: 7,
            user_id: 3,
            username: "ana".into(),
            display_name: "Ana".into(),
            problem_id: 10,
            label: "A".into(),
            language: None,
            contest_seconds: 125,
            at_seconds: 125,
            submitted_at_ms: 1_700_000_125_000,
            judged_at_ms: None,
            status: RunStatus::Pending,
            accepted: None,
            verdict: None,
            score: None,
            first_solve: false,
            disqualified: false,
        };
        let feed = RunFeed {
            held_back: true,
            runs: vec![run.clone()],
            more: false,
        };
        assert_eq!(
            serde_json::to_value(&feed).unwrap(),
            serde_json::json!({
                "held_back": true,
                "runs": [{
                    "id": 7, "user_id": 3, "username": "ana", "display_name": "Ana",
                    "problem_id": 10, "label": "A", "contest_seconds": 125, "at_seconds": 125,
                    "submitted_at_ms": 1_700_000_125_000_i64, "status": "pending",
                }],
            })
        );
        let judged = FeedRun {
            status: RunStatus::Judged,
            judged_at_ms: Some(1_700_000_131_000),
            accepted: Some(true),
            verdict: Some(Verdict::Accepted),
            first_solve: true,
            disqualified: true,
            language: Some("cpp".into()),
            ..run
        };
        let value = serde_json::to_value(&judged).unwrap();
        assert_eq!(value["status"], "judged");
        assert_eq!(value["accepted"], true);
        assert_eq!(value["verdict"], "Accepted");
        assert_eq!(value["first_solve"], true);
        assert_eq!(value["disqualified"], true);
        assert_eq!(value["judged_at_ms"], 1_700_000_131_000_i64);
        assert_eq!(value["language"], "cpp");
        assert!(value.get("score").is_none());
        let back: FeedRun = serde_json::from_value(value).unwrap();
        assert_eq!(back, judged);
    }
}
