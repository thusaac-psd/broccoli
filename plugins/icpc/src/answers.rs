//! What the plugin's routes answer with.

use std::collections::HashMap;

use broccoli_server_sdk::prelude::ContestStage;
use serde::Serialize;

use crate::ceremony::{Cursor, Medals, PinnedTeam, Spot};
use crate::resolver::{InitialRow, Step};
use crate::standings::{Attempt, ProblemCell, ProblemStat};

/// The contest's rules its pages explain.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ContestInfo {
    pub penalty_minutes: i32,
    pub count_compile_error: bool,
    pub show_test_details: bool,
    /// Minutes before the end the board freezes; 0 for no freeze.
    pub freeze_minutes: i32,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Revealed {
    pub revealed: bool,
}

/// The board as the viewer reads it.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct StandingsView {
    pub phase: ContestStage,
    /// Whether the board may still change: the contest runs, a submission is
    /// still being judged, or a frozen board awaits its reveal. The board
    /// polls while it does.
    pub live: bool,
    /// Whether this viewer's board is frozen.
    pub frozen: bool,
    /// When this viewer's board froze, in epoch milliseconds; null unless it
    /// is frozen. On the contest's clock: a pause before the freeze moves it.
    pub frozen_since_ms: Option<i64>,
    /// Whether an organizer has revealed the final board.
    pub revealed: bool,
    /// For organizers, while the board is frozen and not yet revealed, so
    /// the freeze is never lifted early.
    pub can_reveal: bool,
    /// On an organizer's live board while contestants read a frozen one: when
    /// their board froze, in epoch milliseconds. On the contest's clock: a
    /// pause before the freeze moves it.
    pub contestants_frozen_since_ms: Option<i64>,
    pub penalty_minutes: i32,
    pub problem_labels: Vec<String>,
    /// The problems behind `problem_labels`, in the same order, for a viewer
    /// who may open them; null for any other (`board_feed::names_problems`).
    pub problems: Option<Vec<NamedProblem>>,
    /// Whether `rows` holds every team, rather than only the viewer's own row
    /// (or nothing, for a viewer with none).
    pub full_board: bool,
    /// Per problem label, the teams that solved it and the teams that tried
    /// it, over the whole board as this viewer sees it. Null unless
    /// `full_board`.
    pub problem_stats: Option<HashMap<String, ProblemStat>>,
    /// Whether this viewer may open a cell's tries (`tries_shown`).
    pub tries_shown: bool,
    /// In board order.
    pub rows: Vec<StandingsEntry>,
}

/// A problem a board's viewer may open.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct NamedProblem {
    pub id: i32,
    pub title: String,
}

/// One team's row of the board, as `/standings` serves it.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct StandingsEntry {
    /// Null on a board of the viewer's own row only, and for a disqualified
    /// team.
    pub rank: Option<usize>,
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
    /// The people the team's account stands for, in roster order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub members: Vec<String>,
    /// The school or organisation the team comes from.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub organization: Option<String>,
    /// The team's name where its full one does not fit.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub short_name: Option<String>,
    /// The content hashes of the team's school logo and photo.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub logo_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub photo_hash: Option<String>,
    pub solved: i32,
    pub penalty: i32,
    pub problems: HashMap<String, ProblemCell>,
    /// The team is disqualified: shown, unranked, counted nowhere.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(as = "Option<bool>", optional))]
    pub disqualified: bool,
    /// Why, for organizers only.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub disqualified_reason: Option<String>,
}

/// Every try one team made on one problem, as this viewer's board shows them.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TeamAttempts {
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
    pub members: Vec<String>,
    pub label: String,
    /// Whether the viewer's board is frozen, so tries since the freeze are
    /// pending.
    pub frozen: bool,
    pub penalty_minutes: i32,
    /// Oldest first.
    pub attempts: Vec<Attempt>,
}

/// The awards ceremony: the frozen board and every step that turns it into
/// the final one. While one is on air, the board and steps it started from.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ResolverView {
    /// Whether contestants already see the final board.
    pub revealed: bool,
    /// Whether a result may still change: a submission is still being judged
    /// or rejudged, so the ceremony would not end on the final board.
    pub judging: bool,
    /// The freeze window's key, not an instant to show: the window's
    /// scheduled start, unmoved by pauses or start offsets. The ceremony
    /// fingerprints its steps with it, so a changed window starts a new
    /// ceremony.
    pub frozen_since_ms: i64,
    pub penalty_minutes: i32,
    pub problem_labels: Vec<String>,
    /// The teams `initial` and `steps` name by index.
    pub teams: Vec<PinnedTeam>,
    pub initial: Vec<InitialRow>,
    pub steps: Vec<Step>,
    /// The ceremony on air, while one runs.
    pub ceremony: Option<CeremonyStatus>,
}

/// Where the ceremony on air stands, as the server last took it.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CeremonyStatus {
    pub presenter: String,
    pub seq: u64,
    pub spot: Spot,
    pub medals: Medals,
    /// The board as it stands now differs from the one on air: a rejudge
    /// since the start.
    pub board_changed: bool,
}

/// Where a write left the ceremony; null once it stopped.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OnAir {
    pub ceremony: Option<Cursor>,
}

impl OnAir {
    pub fn at(cursor: &Cursor) -> Self {
        Self {
            ceremony: Some(cursor.clone()),
        }
    }
}
