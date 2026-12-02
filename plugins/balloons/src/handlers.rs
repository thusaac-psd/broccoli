//! HTTP handler logic, kept off wasm so its pure parts unit-test on the host.
//! The `#[plugin_fn]` wrappers in `lib.rs` adapt these to the WASM ABI.

use std::collections::{BTreeMap, HashMap, HashSet};

use broccoli_server_sdk::prelude::*;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::board::{self, BalloonRow, ColorEntry, ContestRow, Item, MAX_ITEMS, Move, TeamRow};
use crate::config;
use crate::refusal::Refusal;

/// The longest color name a runner reads off a card.
pub const MAX_COLOR_NAME_CHARS: usize = 24;

/// Delivered balloons the board lists in full, newest first, for the desk to
/// check and undo.
const RECENT_DELIVERED: usize = 40;

/// Contestants without a seat the board names, for organizers to fix.
const UNSEATED_LISTED: usize = 20;

fn ok(body: impl Serialize) -> Result<PluginHttpResponse, ApiError> {
    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::to_value(body).map_err(|e| ApiError::internal(e.to_string()))?),
        per_viewer: false,
    })
}

fn parse_body<T: DeserializeOwned>(req: &PluginHttpRequest) -> Result<T, ApiError> {
    let value = req.body.clone().ok_or_else(|| {
        PluginHttpResponse::refuse(400, Refusal::InvalidRequestBody, "Missing request body")
    })?;
    serde_json::from_value(value).map_err(|e| {
        PluginHttpResponse::refuse(
            400,
            Refusal::InvalidRequestBody,
            format!("Invalid request body: {e}"),
        )
        .into()
    })
}

fn contest_of(host: &Host, req: &PluginHttpRequest) -> Result<ContestRow, ApiError> {
    let id: i32 = req.param("contest_id")?;
    board::contest(host, id)?.ok_or_else(|| {
        PluginHttpResponse::refuse(404, Refusal::ContestNotFound, "Contest not found").into()
    })
}

/// A team as a card shows it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Team {
    pub username: String,
    pub display_name: String,
    pub room: Option<String>,
    pub seat: Option<String>,
}

impl From<&TeamRow> for Team {
    fn from(row: &TeamRow) -> Self {
        Self {
            username: row.username.clone(),
            display_name: row.display_name.clone(),
            room: row.room.clone(),
            seat: row.seat.clone(),
        }
    }
}

/// Where a balloon stands, as runners see it.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Earned, and no runner has it yet.
    Waiting,
    /// Earned in the hold window: it waits until the contest ends.
    Held,
    /// A runner is taking it.
    Claimed,
    /// Handed over.
    Delivered,
    /// Taken or handed over, but its solve no longer stands (a rejudge took
    /// it away): a runner fetches it back.
    Revoked,
}

/// One balloon on the board.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Balloon {
    pub user_id: i32,
    pub problem_id: i32,
    pub state: State,
    pub solved_at: Option<f64>,
    pub first_solve: bool,
    pub runner_id: Option<i32>,
    pub runner_name: Option<String>,
    pub claimed_at: Option<f64>,
    pub delivered_at: Option<f64>,
}

pub fn state_of(row: &BalloonRow) -> State {
    match (row.solved_at.is_some(), row.state.as_deref()) {
        (false, _) => State::Revoked,
        (true, Some("delivered")) => State::Delivered,
        (true, Some(_)) => State::Claimed,
        (true, None) if row.held => State::Held,
        (true, None) => State::Waiting,
    }
}

impl From<&BalloonRow> for Balloon {
    fn from(row: &BalloonRow) -> Self {
        Self {
            user_id: row.user_id,
            problem_id: row.problem_id,
            state: state_of(row),
            solved_at: row.solved_at,
            first_solve: row.first_solve,
            runner_id: row.runner_id,
            runner_name: row.runner_name.clone(),
            claimed_at: row.claimed_at,
            delivered_at: row.delivered_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Problem {
    pub problem_id: i32,
    pub label: String,
    pub title: String,
    pub color: Option<String>,
    pub color_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BoardContest {
    pub id: i32,
    pub title: String,
    pub start_time: f64,
    pub end_time: f64,
    pub now: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    pub hold_last_minutes: i32,
}

/// The whole queue of a contest, as one runner sees it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Board {
    pub contest: BoardContest,
    pub settings: Settings,
    pub problems: Vec<Problem>,
    /// Every balloon not yet handed over (waiting, held, claimed), and every
    /// revoked one, oldest solve first.
    pub active: Vec<Balloon>,
    /// The latest deliveries, newest first.
    pub recent_delivered: Vec<Balloon>,
    /// How many balloons were handed over in all.
    pub delivered_count: usize,
    /// The problems each team has a balloon for already, by user id: a runner
    /// checks the desk against them.
    pub delivered_by_team: BTreeMap<i32, Vec<i32>>,
    /// The teams the balloons above name, by user id.
    pub teams: BTreeMap<i32, Team>,
    /// Enrolled contestants with no seat, and the first few of them.
    pub unseated_count: usize,
    pub unseated: Vec<Team>,
    pub participant_count: usize,
    /// The caller, so the page knows which claims are theirs.
    pub me: i32,
}

/// Assembles the board from what [`board`] read. Pure, so it unit-tests.
pub fn assemble(
    contest: &ContestRow,
    settings: Settings,
    problems: Vec<board::ProblemRow>,
    rows: &[BalloonRow],
    teams: &[TeamRow],
    me: i32,
) -> Board {
    let mut active: Vec<Balloon> = Vec::new();
    let mut delivered: Vec<Balloon> = Vec::new();
    for row in rows {
        let balloon = Balloon::from(row);
        if balloon.state == State::Delivered {
            delivered.push(balloon);
        } else {
            active.push(balloon);
        }
    }
    active.sort_by(|a, b| {
        a.solved_at
            .unwrap_or(f64::MAX)
            .total_cmp(&b.solved_at.unwrap_or(f64::MAX))
            .then(a.user_id.cmp(&b.user_id))
            .then(a.problem_id.cmp(&b.problem_id))
    });
    delivered.sort_by(|a, b| {
        b.delivered_at
            .unwrap_or(0.0)
            .total_cmp(&a.delivered_at.unwrap_or(0.0))
            .then(a.user_id.cmp(&b.user_id))
            .then(a.problem_id.cmp(&b.problem_id))
    });

    let mut delivered_by_team: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
    for balloon in &delivered {
        delivered_by_team
            .entry(balloon.user_id)
            .or_default()
            .push(balloon.problem_id);
    }
    let delivered_count = delivered.len();
    delivered.truncate(RECENT_DELIVERED);

    let by_id: HashMap<i32, &TeamRow> = teams.iter().map(|t| (t.user_id, t)).collect();
    let named: HashSet<i32> = active
        .iter()
        .chain(delivered.iter())
        .map(|b| b.user_id)
        .collect();
    let teams_out: BTreeMap<i32, Team> = named
        .into_iter()
        .filter_map(|id| by_id.get(&id).map(|t| (id, Team::from(*t))))
        .collect();

    let mut unseated: Vec<&TeamRow> = teams.iter().filter(|t| t.seat.is_none()).collect();
    unseated.sort_by(|a, b| a.username.cmp(&b.username));
    let unseated_count = unseated.len();

    Board {
        contest: BoardContest {
            id: contest.id,
            title: contest.title.clone(),
            start_time: contest.start_time,
            end_time: contest.end_time,
            now: contest.now,
        },
        settings,
        problems: problems
            .into_iter()
            .map(|p| Problem {
                problem_id: p.problem_id,
                label: p.label,
                title: p.title,
                color: p.color,
                color_name: p.color_name.filter(|n| !n.is_empty()),
            })
            .collect(),
        active,
        recent_delivered: delivered,
        delivered_count,
        delivered_by_team,
        teams: teams_out,
        unseated_count,
        unseated: unseated
            .into_iter()
            .take(UNSEATED_LISTED)
            .map(Team::from)
            .collect(),
        participant_count: teams.len(),
        me,
    }
}

pub fn handle_board(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let me = req.require_user_id()?;
    let contest = contest_of(host, req)?;
    let cfg = config::load(host, contest.id)?;
    let rows = board::balloons(host, contest.id, cfg.hold_last_minutes)?;
    let problems = board::problems(host, contest.id)?;
    let teams = board::teams(host, contest.id)?;
    ok(assemble(
        &contest,
        Settings {
            enabled: cfg.enabled,
            hold_last_minutes: cfg.hold_last_minutes,
        },
        problems,
        &rows,
        &teams,
        me,
    ))
}

#[derive(Debug, Serialize)]
struct Summary {
    enabled: bool,
    waiting: i64,
    mine: i64,
}

/// What the sidebar shows: whether the contest uses balloons, and how many
/// wait. A contest without balloons reads nothing more.
pub fn handle_summary(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let me = req.require_user_id()?;
    let contest = contest_of(host, req)?;
    let cfg = config::load(host, contest.id)?;
    if !cfg.enabled {
        return ok(Summary {
            enabled: false,
            waiting: 0,
            mine: 0,
        });
    }
    let counts = board::counts(host, contest.id, cfg.hold_last_minutes, me)?;
    ok(Summary {
        enabled: true,
        waiting: counts.waiting,
        mine: counts.mine,
    })
}

#[derive(Debug, Deserialize)]
pub struct MoveRequest {
    pub items: Vec<Item>,
    /// Deliver a balloon another runner holds.
    #[serde(default)]
    pub force: bool,
}

/// `items` without repeats, refused when there are none or too many.
pub fn checked_items(items: Vec<Item>) -> Result<Vec<Item>, ApiError> {
    let mut seen = HashSet::new();
    let items: Vec<Item> = items.into_iter().filter(|i| seen.insert(*i)).collect();
    if items.is_empty() {
        return Err(PluginHttpResponse::refuse(
            400,
            Refusal::InvalidRequestBody,
            "Name at least one balloon",
        )
        .into());
    }
    if items.len() > MAX_ITEMS {
        return Err(PluginHttpResponse::refuse(
            400,
            Refusal::TooManyBalloons,
            format!("At most {MAX_ITEMS} balloons per request"),
        )
        .detail("max", MAX_ITEMS as i64)
        .into());
    }
    Ok(items)
}

fn handle_move(
    host: &Host,
    req: &PluginHttpRequest,
    mv: impl FnOnce(&MoveRequest) -> Move,
) -> Result<PluginHttpResponse, ApiError> {
    let me = req.require_user_id()?;
    let contest = contest_of(host, req)?;
    let body: MoveRequest = parse_body(req)?;
    let mv = mv(&body);
    let items = checked_items(body.items)?;
    let cfg = config::load(host, contest.id)?;
    let outcomes = board::apply(host, contest.id, cfg.hold_last_minutes, me, mv, &items)?;
    ok(serde_json::json!({ "items": outcomes }))
}

pub fn handle_claim(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    handle_move(host, req, |_| Move::Claim)
}

pub fn handle_release(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    handle_move(host, req, |_| Move::Release)
}

pub fn handle_deliver(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    handle_move(host, req, |body| Move::Deliver { force: body.force })
}

pub fn handle_undeliver(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    handle_move(host, req, |_| Move::Undeliver)
}

pub fn handle_retrieved(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    handle_move(host, req, |_| Move::Retrieved)
}

#[derive(Debug, Deserialize)]
pub struct ColorsRequest {
    pub colors: Vec<ColorEntry>,
}

/// Whether `color` is a `#rrggbb` hex color.
pub fn is_hex_color(color: &str) -> bool {
    color.len() == 7 && color.starts_with('#') && color[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// `colors` as stored: hex lowercased, names trimmed, refused when a color is
/// not hex or a name is too long.
pub fn checked_colors(colors: Vec<ColorEntry>) -> Result<Vec<ColorEntry>, ApiError> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(colors.len());
    for entry in colors {
        if !seen.insert(entry.problem_id) {
            continue;
        }
        if !is_hex_color(&entry.color) {
            return Err(PluginHttpResponse::refuse(
                400,
                Refusal::InvalidColor,
                format!("'{}' is not a #rrggbb color", entry.color),
            )
            .detail("color", entry.color.as_str())
            .into());
        }
        let name = entry.color_name.trim().to_string();
        if name.chars().count() > MAX_COLOR_NAME_CHARS {
            return Err(PluginHttpResponse::refuse(
                400,
                Refusal::ColorNameTooLong,
                format!("A color name is at most {MAX_COLOR_NAME_CHARS} characters"),
            )
            .detail("max", MAX_COLOR_NAME_CHARS as i64)
            .into());
        }
        out.push(ColorEntry {
            problem_id: entry.problem_id,
            color: entry.color.to_ascii_lowercase(),
            color_name: name,
        });
    }
    Ok(out)
}

pub fn handle_set_colors(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest = contest_of(host, req)?;
    let body: ColorsRequest = parse_body(req)?;
    let colors = checked_colors(body.colors)?;
    board::set_colors(host, contest.id, &colors)?;
    ok(serde_json::json!({ "problems": board::problems(host, contest.id)? }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(user_id: i32, problem_id: i32) -> BalloonRow {
        BalloonRow {
            user_id,
            problem_id,
            solved_at: Some(100.0),
            first_solve: false,
            held: false,
            state: None,
            runner_id: None,
            runner_name: None,
            claimed_at: None,
            delivered_at: None,
        }
    }

    fn team(user_id: i32, seat: Option<&str>) -> TeamRow {
        TeamRow {
            user_id,
            username: format!("team{user_id}"),
            display_name: format!("Team {user_id}"),
            room: Some("Hall".into()),
            seat: seat.map(str::to_string),
        }
    }

    fn contest() -> ContestRow {
        ContestRow {
            id: 1,
            title: "Regional".into(),
            start_time: 0.0,
            end_time: 1000.0,
            now: 500.0,
        }
    }

    fn settings() -> Settings {
        Settings {
            enabled: true,
            hold_last_minutes: 0,
        }
    }

    #[test]
    fn a_balloon_reads_its_state_from_its_solve_and_its_row() {
        let waiting = row(1, 1);
        assert_eq!(state_of(&waiting), State::Waiting);

        let held = BalloonRow {
            held: true,
            ..row(1, 1)
        };
        assert_eq!(state_of(&held), State::Held);

        let claimed = BalloonRow {
            state: Some("claimed".into()),
            ..row(1, 1)
        };
        assert_eq!(state_of(&claimed), State::Claimed);

        let delivered = BalloonRow {
            state: Some("delivered".into()),
            ..row(1, 1)
        };
        assert_eq!(state_of(&delivered), State::Delivered);

        // A stored balloon whose solve a rejudge took away is fetched back,
        // whatever a runner did with it.
        for state in ["claimed", "delivered"] {
            let revoked = BalloonRow {
                solved_at: None,
                state: Some(state.into()),
                ..row(1, 1)
            };
            assert_eq!(state_of(&revoked), State::Revoked);
        }
    }

    #[test]
    fn the_board_splits_deliveries_from_the_queue_and_names_only_the_teams_it_shows() {
        let rows = vec![
            BalloonRow {
                solved_at: Some(300.0),
                ..row(1, 1)
            },
            BalloonRow {
                solved_at: Some(200.0),
                ..row(2, 1)
            },
            BalloonRow {
                state: Some("delivered".into()),
                delivered_at: Some(250.0),
                ..row(1, 2)
            },
        ];
        let teams = vec![team(1, Some("A1")), team(2, None), team(3, None)];
        let board = assemble(&contest(), settings(), vec![], &rows, &teams, 9);

        let active: Vec<(i32, i32)> = board
            .active
            .iter()
            .map(|b| (b.user_id, b.problem_id))
            .collect();
        assert_eq!(active, vec![(2, 1), (1, 1)], "oldest solve first");
        assert_eq!(board.delivered_count, 1);
        assert_eq!(board.delivered_by_team.get(&1), Some(&vec![2]));
        assert_eq!(
            board.teams.keys().copied().collect::<Vec<_>>(),
            vec![1, 2],
            "team 3 has no balloon to show"
        );
        assert_eq!(board.unseated_count, 2);
        assert_eq!(board.participant_count, 3);
        assert_eq!(board.me, 9);
    }

    #[test]
    fn a_move_names_each_balloon_once_and_not_too_many() {
        let one = Item {
            user_id: 1,
            problem_id: 2,
        };
        assert_eq!(checked_items(vec![one, one]).unwrap(), vec![one]);
        assert!(checked_items(vec![]).is_err());
        let many: Vec<Item> = (0..=MAX_ITEMS as i32)
            .map(|user_id| Item {
                user_id,
                problem_id: 1,
            })
            .collect();
        assert!(checked_items(many).is_err());
    }

    #[test]
    fn colors_are_hex_and_names_are_short() {
        assert!(is_hex_color("#ff0000"));
        assert!(is_hex_color("#A1b2C3"));
        assert!(!is_hex_color("red"));
        assert!(!is_hex_color("#fff"));
        assert!(!is_hex_color("#gg0000"));

        let colors = checked_colors(vec![
            ColorEntry {
                problem_id: 1,
                color: "#FF0000".into(),
                color_name: "  Red ".into(),
            },
            ColorEntry {
                problem_id: 1,
                color: "#00ff00".into(),
                color_name: "Green".into(),
            },
        ])
        .unwrap();
        assert_eq!(
            colors,
            vec![ColorEntry {
                problem_id: 1,
                color: "#ff0000".into(),
                color_name: "Red".into(),
            }]
        );
        assert!(
            checked_colors(vec![ColorEntry {
                problem_id: 1,
                color: "#ff0000".into(),
                color_name: "x".repeat(MAX_COLOR_NAME_CHARS + 1),
            }])
            .is_err()
        );
    }
}
