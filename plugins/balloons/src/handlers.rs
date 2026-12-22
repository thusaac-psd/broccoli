//! HTTP handler logic, kept off wasm so its pure parts unit-test on the host.
//! The `#[plugin_fn]` wrappers in `lib.rs` adapt these to the WASM ABI.

use std::collections::{BTreeMap, HashMap, HashSet};

use broccoli_server_sdk::delivery_feed::{Delivery, DeliveryFeed, DeliveryState, VERSION_PARAM};
use broccoli_server_sdk::prelude::*;
use broccoli_server_sdk::types::host_io::LiveAudience;
use broccoli_server_sdk::types::{BroadcastScope, ResultsHold};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::board::{
    self, BalloonRow, ColorEntry, ContestRow, Item, MAX_ITEMS, Move, Taken, TeamRow,
};
use crate::config;
use crate::refusal::Refusal;

/// The longest color name a runner reads off a card.
pub const MAX_COLOR_NAME_CHARS: usize = 24;

/// The request's body, for a handler that takes one parsed.
pub fn parse_body<T: DeserializeOwned>(req: &PluginHttpRequest) -> Result<T, ApiError> {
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
#[cfg_attr(test, derive(ts_rs::TS))]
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
#[cfg_attr(test, derive(ts_rs::TS))]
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
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Balloon {
    pub user_id: i32,
    pub problem_id: i32,
    pub state: State,
    /// Epoch seconds; none when the solve no longer stands.
    pub solved_at: Option<f64>,
    pub first_solve: bool,
    pub runner_id: Option<i32>,
    pub runner_name: Option<String>,
    pub claimed_at: Option<f64>,
    pub delivered_at: Option<f64>,
}

pub fn state_of(row: &BalloonRow) -> State {
    match (row.solved_at.is_some(), row.state) {
        (false, _) => State::Revoked,
        (true, Some(Taken::Delivered)) => State::Delivered,
        (true, Some(Taken::Claimed)) => State::Claimed,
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
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Problem {
    pub problem_id: i32,
    pub label: String,
    pub title: String,
    pub color: Option<String>,
    pub color_name: Option<String>,
}

/// `rows` as the page reads them: an empty color name is none.
fn named(rows: Vec<board::ProblemRow>) -> Vec<Problem> {
    rows.into_iter()
        .map(|p| Problem {
            problem_id: p.problem_id,
            label: p.label,
            title: p.title,
            color: p.color,
            color_name: p.color_name.filter(|n| !n.is_empty()),
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct BoardContest {
    pub id: i32,
    pub title: String,
    pub now: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Settings {
    pub enabled: bool,
    pub hold_last_minutes: i32,
}

/// Rows a list page holds unless the caller asks for another size.
pub const PER_PAGE: usize = 20;
/// The most rows one list page holds.
pub const MAX_PER_PAGE: usize = 100;
/// Contestants without a seat the board names; the rest are counted.
const UNSEATED_NAMED: usize = 3;

/// Which page of a list to read, as the query string asks for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageQuery {
    pub page: usize,
    pub per_page: usize,
}

impl PageQuery {
    pub fn from_request(req: &PluginHttpRequest) -> Self {
        let number = |key: &str| {
            req.query
                .get(key)
                .and_then(|s| s.trim().parse::<usize>().ok())
        };
        Self {
            page: number("page").unwrap_or(1).max(1),
            per_page: number("per_page")
                .unwrap_or(PER_PAGE)
                .clamp(1, MAX_PER_PAGE),
        }
    }
}

/// Where a page sits in its list. A page past the end reads as the last one.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Pagination {
    pub page: usize,
    pub per_page: usize,
    pub total: usize,
    pub total_pages: usize,
}

/// One page of a list, in the shape the host's lists read.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Page<T> {
    pub data: Vec<T>,
    pub pagination: Pagination,
}

pub fn paginate<T>(items: Vec<T>, q: PageQuery) -> Page<T> {
    let total = items.len();
    let total_pages = total.div_ceil(q.per_page).max(1);
    let page = q.page.clamp(1, total_pages);
    let data = items
        .into_iter()
        .skip((page - 1) * q.per_page)
        .take(q.per_page)
        .collect();
    Page {
        data,
        pagination: Pagination {
            page,
            per_page: q.per_page,
            total,
            total_pages,
        },
    }
}

/// What narrows a list: a room, and text a runner typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    /// `None` for every room.
    pub room: Option<String>,
    /// Lowercased and trimmed; empty matches everything.
    pub q: String,
}

impl Filter {
    pub fn from_request(req: &PluginHttpRequest) -> Self {
        Self {
            room: req
                .query
                .get("room")
                .map(|r| r.trim().to_string())
                .filter(|r| !r.is_empty()),
            q: req
                .query
                .get("q")
                .map(|q| q.trim().to_lowercase())
                .unwrap_or_default(),
        }
    }

    fn in_room(&self, team: Option<&Team>) -> bool {
        match &self.room {
            None => true,
            Some(room) => team.and_then(|t| t.room.as_deref()) == Some(room.as_str()),
        }
    }

    /// Whether `team`, or the runner named, holds the typed text.
    fn found(&self, team: Option<&Team>, runner: Option<&str>) -> bool {
        if self.q.is_empty() {
            return true;
        }
        let fields = [
            team.and_then(|t| t.seat.as_deref()),
            team.map(|t| t.display_name.as_str()),
            team.map(|t| t.username.as_str()),
            runner,
        ];
        fields
            .into_iter()
            .flatten()
            .any(|f| f.to_lowercase().contains(&self.q))
    }
}

/// The balloons one list shows with the teams they go to, read once per
/// request and cut into a page.
pub struct Snapshot {
    pub balloons: Vec<Balloon>,
    pub teams: HashMap<i32, Team>,
    /// The problems each team has a balloon in hand for.
    pub in_hand: BTreeMap<i32, Vec<i32>>,
}

impl Snapshot {
    pub fn new(rows: &[BalloonRow], teams: &[TeamRow], in_hand: &[Item]) -> Self {
        let mut by_team: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
        for item in in_hand {
            by_team
                .entry(item.user_id)
                .or_default()
                .push(item.problem_id);
        }
        for problems in by_team.values_mut() {
            problems.sort_unstable();
            problems.dedup();
        }
        Self {
            balloons: rows.iter().map(Balloon::from).collect(),
            teams: teams.iter().map(|t| (t.user_id, Team::from(t))).collect(),
            in_hand: by_team,
        }
    }

    /// The teams `rows` name, as one more read.
    pub fn users(rows: &[BalloonRow]) -> Vec<i32> {
        let mut users: Vec<i32> = rows.iter().map(|r| r.user_id).collect();
        users.sort_unstable();
        users.dedup();
        users
    }

    fn team(&self, user_id: i32) -> Option<&Team> {
        self.teams.get(&user_id)
    }
}

/// `a` against `b` the way seats are walked: runs of digits by value, so B2
/// comes before B10, letters ignoring case.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        s.push(c);
                        it.next();
                    }
                    s
                };
                let (m, n) = (take(&mut x), take(&mut y));
                let (m, n) = (m.trim_start_matches('0'), n.trim_start_matches('0'));
                let ord = m.len().cmp(&n.len()).then_with(|| m.cmp(n));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(c), Some(d)) => {
                let ord = c.to_lowercase().cmp(d.to_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// Seats or rooms in walking order, a missing one last.
fn seat_cmp(a: Option<&str>, b: Option<&str>) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => natural_cmp(a, b),
    }
}

fn walk_cmp(a: Option<&Team>, b: Option<&Team>) -> std::cmp::Ordering {
    seat_cmp(
        a.and_then(|t| t.room.as_deref()),
        b.and_then(|t| t.room.as_deref()),
    )
    .then_with(|| {
        seat_cmp(
            a.and_then(|t| t.seat.as_deref()),
            b.and_then(|t| t.seat.as_deref()),
        )
    })
}

/// The views of the board that list teams.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamView {
    /// Waiting for a runner, whoever waited longest first.
    Queue,
    /// What the caller carries, in walking order.
    Mine,
}

/// The views of the board that list single balloons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum LineView {
    /// Every balloon a runner is carrying, the longest out first.
    Out,
    /// Balloons to fetch back after a rejudge, oldest first.
    Fetch,
    /// Handed over, newest first.
    Delivered,
}

/// One team's balloons that go to its desk together.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TeamCard {
    pub user_id: i32,
    pub team: Option<Team>,
    pub balloons: Vec<Balloon>,
    /// The earliest solve on the card, epoch seconds.
    pub oldest: Option<f64>,
    /// The problems the team has a balloon for already.
    pub has: Vec<i32>,
}

/// One balloon with the team it goes to.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Line {
    #[serde(flatten)]
    pub balloon: Balloon,
    pub team: Option<Team>,
}

fn cmp_f64(a: Option<f64>, b: Option<f64>) -> std::cmp::Ordering {
    a.unwrap_or(f64::MAX).total_cmp(&b.unwrap_or(f64::MAX))
}

pub fn team_page(
    snap: &Snapshot,
    view: TeamView,
    filter: &Filter,
    me: i32,
    q: PageQuery,
) -> Page<TeamCard> {
    let keep = |b: &Balloon| match view {
        TeamView::Queue => b.state == State::Waiting,
        TeamView::Mine => b.state == State::Claimed && b.runner_id == Some(me),
    };
    // What a runner carries stays theirs whichever room they look at.
    let roomed = view != TeamView::Mine;
    let mut cards: BTreeMap<i32, TeamCard> = BTreeMap::new();
    for b in snap.balloons.iter().filter(|b| keep(b)) {
        let team = snap.team(b.user_id);
        if (roomed && !filter.in_room(team)) || !filter.found(team, None) {
            continue;
        }
        let card = cards.entry(b.user_id).or_insert_with(|| TeamCard {
            user_id: b.user_id,
            team: team.cloned(),
            balloons: Vec::new(),
            oldest: None,
            has: snap.in_hand.get(&b.user_id).cloned().unwrap_or_default(),
        });
        card.oldest = match (card.oldest, b.solved_at) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (x, y) => x.or(y),
        };
        card.balloons.push(b.clone());
    }
    let mut list: Vec<TeamCard> = cards.into_values().collect();
    for card in &mut list {
        card.balloons.sort_by_key(|b| b.problem_id);
    }
    match view {
        TeamView::Queue => {
            list.sort_by(|a, b| cmp_f64(a.oldest, b.oldest).then(a.user_id.cmp(&b.user_id)))
        }
        TeamView::Mine => list.sort_by(|a, b| {
            walk_cmp(a.team.as_ref(), b.team.as_ref()).then(a.user_id.cmp(&b.user_id))
        }),
    }
    paginate(list, q)
}

pub fn line_page(snap: &Snapshot, view: LineView, filter: &Filter, q: PageQuery) -> Page<Line> {
    let mut list: Vec<Line> = snap
        .balloons
        .iter()
        .filter(|b| match view {
            LineView::Out => b.state == State::Claimed,
            LineView::Fetch => b.state == State::Revoked,
            LineView::Delivered => b.state == State::Delivered,
        })
        .filter(|b| {
            let team = snap.team(b.user_id);
            // Every room's: a balloon to fetch back often belongs to a team
            // removed from the contest, which sits in no room.
            filter.found(team, b.runner_name.as_deref())
        })
        .map(|b| Line {
            balloon: b.clone(),
            team: snap.team(b.user_id).cloned(),
        })
        .collect();
    let tie = |a: &Line, b: &Line| {
        a.balloon
            .user_id
            .cmp(&b.balloon.user_id)
            .then(a.balloon.problem_id.cmp(&b.balloon.problem_id))
    };
    match view {
        LineView::Out => list.sort_by(|a, b| {
            cmp_f64(a.balloon.claimed_at, b.balloon.claimed_at).then_with(|| tie(a, b))
        }),
        LineView::Fetch => list.sort_by(|a, b| {
            cmp_f64(
                a.balloon.claimed_at.or(a.balloon.delivered_at),
                b.balloon.claimed_at.or(b.balloon.delivered_at),
            )
            .then_with(|| tie(a, b))
        }),
        LineView::Delivered => list.sort_by(|a, b| {
            cmp_f64(b.balloon.delivered_at, a.balloon.delivered_at).then_with(|| tie(a, b))
        }),
    }
    paginate(list, q)
}

/// How many balloons each view holds. Queue and held count the chosen room
/// only; fetching back counts every room, since a team removed from the
/// contest sits in none.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Counts {
    pub waiting: usize,
    pub waiting_teams: usize,
    pub held: usize,
    pub mine: usize,
    pub fetch: usize,
    /// Of `fetch`, the balloons the caller took and never handed over: they
    /// left the caller's list, and go back to the desk.
    pub mine_revoked: usize,
    pub out: usize,
    pub delivered: usize,
}

impl Counts {
    pub fn from_rows(rows: &[board::CountRow]) -> Self {
        let mut c = Counts::default();
        let n = |v: i64| usize::try_from(v).unwrap_or(0);
        for row in rows.iter().filter(|r| r.problem_id.is_none()) {
            match (row.kind.as_str(), row.in_room) {
                ("waiting", true) => {
                    c.waiting += n(row.balloons);
                    c.waiting_teams += n(row.teams);
                }
                ("held", true) => c.held += n(row.balloons),
                ("mine", _) => {
                    c.mine += n(row.balloons);
                    c.out += n(row.balloons);
                }
                ("out", _) => c.out += n(row.balloons),
                ("delivered", _) => c.delivered += n(row.balloons),
                ("fetch", _) => c.fetch += n(row.balloons),
                ("mine_revoked", _) => {
                    c.fetch += n(row.balloons);
                    c.mine_revoked += n(row.balloons);
                }
                _ => {}
            }
        }
        c
    }
}

/// How many balloons of one problem a runner fetches from the desk.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Pickup {
    pub problem_id: i32,
    pub count: usize,
}

/// What every view of the page needs, without the lists themselves.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Board {
    pub contest: BoardContest,
    pub settings: Settings,
    pub problems: Vec<Problem>,
    pub rooms: Vec<String>,
    /// Every runner's view: what anyone carries counts as `out`, and
    /// `mine` and `mine_revoked` are 0; [`Mine`] has the caller's own.
    pub counts: Counts,
    /// When the hold window opens, epoch seconds, if there is one.
    pub hold_from: Option<f64>,
    pub participant_count: usize,
    pub unseated_count: usize,
    /// The first few contestants with no seat, by name.
    pub unseated: Vec<String>,
}

/// What the caller carries: the part of the board that is theirs alone, read
/// on its own so the rest is computed once for every runner.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Mine {
    /// The caller, so the page knows which claims are theirs.
    pub me: i32,
    /// Balloons the caller carries whose solve stands.
    pub mine: usize,
    /// Balloons the caller carries whose solve no longer stands: they go
    /// back to the desk.
    pub mine_revoked: usize,
    /// The balloons the caller carries, by problem, in problem order.
    pub pickup: Vec<Pickup>,
}

impl Mine {
    /// The caller's balloons from [`board::mine`]'s rows, one a kind and
    /// problem, in the order of `problems`.
    pub fn from_rows(me: i32, problems: &[board::ProblemRow], rows: &[board::CountRow]) -> Self {
        let n = |v: i64| usize::try_from(v).unwrap_or(0);
        let mut carried: BTreeMap<i32, usize> = BTreeMap::new();
        let (mut mine, mut mine_revoked) = (0, 0);
        for row in rows {
            let Some(problem) = row.problem_id else {
                continue;
            };
            match row.kind.as_str() {
                "mine" => {
                    mine += n(row.balloons);
                    *carried.entry(problem).or_default() += n(row.balloons);
                }
                "mine_revoked" => mine_revoked += n(row.balloons),
                _ => {}
            }
        }
        let pickup = problems
            .iter()
            .filter_map(|p| {
                carried.get(&p.problem_id).map(|&count| Pickup {
                    problem_id: p.problem_id,
                    count,
                })
            })
            .collect();
        Self {
            me,
            mine,
            mine_revoked,
            pickup,
        }
    }
}

/// Assembles the board from what [`board`] read. Pure, so it unit-tests.
pub fn assemble(
    contest: &ContestRow,
    settings: Settings,
    problems: Vec<board::ProblemRow>,
    counts: &[board::CountRow],
    roster: board::Roster,
) -> Board {
    let mut rooms = roster.rooms.unwrap_or_default();
    rooms.sort_by(|a, b| natural_cmp(a, b));
    Board {
        contest: BoardContest {
            id: contest.id,
            title: contest.title.clone(),
            now: contest.now(),
        },
        hold_from: board::hold_opens_ms(
            &contest.time,
            contest.time.clock.duration_ms(),
            settings.hold_last_minutes,
        )
        .map(|ms| ms as f64 / 1000.0),
        settings,
        problems: named(problems),
        rooms,
        counts: Counts::from_rows(counts),
        participant_count: usize::try_from(roster.participants).unwrap_or(0),
        unseated_count: usize::try_from(roster.unseated).unwrap_or(0),
        unseated: roster.unseated_names.unwrap_or_default(),
    }
}

/// The board every runner of the contest shares, in the chosen room: a
/// shared read (`plugin.toml`), so a poll burst at a freeze release costs
/// one computation a room. Names no runner; [`handle_mine`] has the caller's
/// own.
pub fn handle_board(host: &Host, req: &PluginHttpRequest) -> Result<Answer<Board>, ApiError> {
    let contest = contest_of(host, req)?;
    let cfg = config::load(host, &contest)?;
    let filter = Filter::from_request(req);
    let counts = board::counts(
        host,
        contest.id,
        &contest.windows(cfg.hold_last_minutes),
        None,
        filter.room.as_deref(),
    )?;
    let problems = board::problems(host, contest.id)?;
    let roster = board::roster(host, contest.id, UNSEATED_NAMED)?;
    Ok(Answer(assemble(
        &contest,
        Settings {
            enabled: cfg.enabled,
            hold_last_minutes: cfg.hold_last_minutes,
        },
        problems,
        &counts,
        roster,
    )))
}

/// What the caller carries, read at once after each of their moves.
pub fn handle_mine(host: &Host, req: &PluginHttpRequest) -> Result<Answer<Mine>, ApiError> {
    let me = req.require_user_id()?;
    let contest = contest_of(host, req)?;
    let cfg = config::load(host, &contest)?;
    let rows = board::mine(
        host,
        contest.id,
        &contest.windows(cfg.hold_last_minutes),
        me,
    )?;
    let problems = board::problems(host, contest.id)?;
    Ok(Answer(Mine::from_rows(me, &problems, &rows)))
}

/// The balloons in `scope` with their teams, and with what those teams have
/// in hand when `in_hand` asks for it.
fn snapshot(
    host: &Host,
    contest: &ContestRow,
    window: &board::Windows,
    scope: board::Scope,
    in_hand: bool,
) -> Result<Snapshot, ApiError> {
    let rows = board::balloons(host, contest.id, window, scope)?;
    let users = Snapshot::users(&rows);
    let teams = board::teams(host, contest.id, &users)?;
    let hand = if in_hand {
        board::in_hand(host, contest.id, &users)?
    } else {
        Vec::new()
    };
    Ok(Snapshot::new(&rows, &teams, &hand))
}

/// The view a list was asked for, `default` when the query names none.
fn view_of<V: DeserializeOwned>(req: &PluginHttpRequest, default: V) -> Result<V, ApiError> {
    let Some(view) = req.query.get("view") else {
        return Ok(default);
    };
    serde_json::from_value(view.as_str().into()).map_err(|_| {
        PluginHttpResponse::refuse(400, Refusal::InvalidView, format!("Unknown view '{view}'"))
            .detail("view", view.as_str())
            .into()
    })
}

/// One page of teams: `view` is `queue` or `mine`. Held balloons are only
/// counted: listing them would show the frozen results.
pub fn handle_teams(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Page<TeamCard>>, ApiError> {
    let me = req.require_user_id()?;
    let view = view_of(req, TeamView::Queue)?;
    let contest = contest_of(host, req)?;
    let cfg = config::load(host, &contest)?;
    let scope = match view {
        TeamView::Queue => board::Scope::Waiting,
        TeamView::Mine => board::Scope::ClaimedBy(me),
    };
    let snap = snapshot(
        host,
        &contest,
        &contest.windows(cfg.hold_last_minutes),
        scope,
        true,
    )?;
    Ok(Answer(team_page(
        &snap,
        view,
        &Filter::from_request(req),
        me,
        PageQuery::from_request(req),
    )))
}

/// One page of single balloons: `view` is `out`, `fetch` or `delivered`.
pub fn handle_lines(host: &Host, req: &PluginHttpRequest) -> Result<Answer<Page<Line>>, ApiError> {
    req.require_user_id()?;
    let view = view_of(req, LineView::Out)?;
    let contest = contest_of(host, req)?;
    let cfg = config::load(host, &contest)?;
    let scope = match view {
        LineView::Out => board::Scope::Claimed,
        LineView::Fetch => board::Scope::Revoked,
        LineView::Delivered => board::Scope::Delivered,
    };
    let snap = snapshot(
        host,
        &contest,
        &contest.windows(cfg.hold_last_minutes),
        scope,
        false,
    )?;
    Ok(Answer(line_page(
        &snap,
        view,
        &Filter::from_request(req),
        PageQuery::from_request(req),
    )))
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Summary {
    pub enabled: bool,
    pub waiting: i64,
    pub mine: i64,
}

/// What the sidebar shows: whether the contest uses balloons, and how many
/// wait. A contest without balloons reads nothing more.
pub fn handle_summary(host: &Host, req: &PluginHttpRequest) -> Result<Answer<Summary>, ApiError> {
    let me = req.require_user_id()?;
    let contest = contest_of(host, req)?;
    let cfg = config::load(host, &contest)?;
    if !cfg.enabled {
        return Ok(Answer(Summary {
            enabled: false,
            waiting: 0,
            mine: 0,
        }));
    }
    let counts = board::summary(
        host,
        contest.id,
        &contest.windows(cfg.hold_last_minutes),
        me,
    )?;
    Ok(Answer(Summary {
        enabled: true,
        waiting: counts.waiting,
        mine: counts.mine,
    }))
}

/// `ms` in whole minutes, rounded up.
fn whole_minutes(ms: i64) -> i32 {
    i32::try_from((ms + 59_999) / 60_000).unwrap_or(i32::MAX)
}

/// What a contest's board holds back now, by the contest type's rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoardHold {
    /// The minutes of the contest's end it holds.
    pub minutes: i32,
    /// It keeps holding them after the contest closes, until staff reveal
    /// the results.
    pub past_close: bool,
}

/// What the board holds back now, by the contest type's rule, for a contest
/// `duration_ms` long: `None` when what the board shows is not known, or
/// nothing may be shown at all. While a hold is open, it reaches back to
/// where it opened, so an end moved later never shows what it held.
pub fn board_hold(rule: Option<ResultsHold>, duration_ms: i64) -> Option<BoardHold> {
    let whole = whole_minutes(duration_ms);
    let hold = |minutes, past_close| {
        Some(BoardHold {
            minutes,
            past_close,
        })
    };
    match rule? {
        ResultsHold::Never => hold(0, false),
        ResultsHold::Always => None,
        // Held until the end, then public.
        ResultsHold::UntilEnd => hold(whole, false),
        ResultsHold::LastMinutes { revealed: true, .. } => hold(0, false),
        ResultsHold::LastMinutes {
            minutes, opened_ms, ..
        } => {
            let since_opened = opened_ms.map_or(0, |at| whole_minutes((duration_ms - at).max(0)));
            hold(minutes.max(since_opened), true)
        }
    }
}

/// The feed of `rows` (read in [`board::Scope::Deliveries`]), with the
/// problems' colors, for a reader that holds version `held`.
pub fn deliveries_of(
    rows: &[board::DeliveryRow],
    problems: &[board::ProblemRow],
    held: Option<&str>,
) -> DeliveryFeed {
    let colors: BTreeMap<i32, String> = problems
        .iter()
        .filter_map(|p| p.color.clone().map(|c| (p.problem_id, c)))
        .collect();
    let deliveries = rows
        .iter()
        .map(|row| Delivery {
            user_id: row.user_id,
            problem_id: row.problem_id,
            state: if row.delivered {
                DeliveryState::Handed
            } else {
                DeliveryState::Out
            },
        })
        .collect();
    DeliveryFeed::answer(colors, deliveries, held)
}

/// What runners carry and what has reached the seats, for a broadcast's floor map
/// (`[[server.feeds]]` of kind `deliveries`): an overlay, desk or director
/// key, or the contest's staff. A display key is anyone in the hall, and
/// the runners are never named. It leaves out every balloon whose solve
/// falls in balloons' own hold or the board's, whichever is longer.
pub fn handle_deliveries(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<DeliveryFeed>, ApiError> {
    let info = req.contest().map_err(ApiError::internal)?;
    let reader = matches!(
        info.broadcast,
        Some(BroadcastScope::Overlay | BroadcastScope::Desk | BroadcastScope::Director)
    ) || (info.broadcast.is_none() && req.is_staff());
    if !reader {
        return Err(PluginHttpResponse::refuse(
            403,
            Refusal::DeliveriesHidden,
            "Deliveries are read with an overlay, desk or director key, or by the contest's staff",
        )
        .into());
    }
    let contest = contest_of(host, req)?;
    let cfg = config::load(host, &contest)?;
    if !cfg.enabled {
        return Err(PluginHttpResponse::refuse(
            404,
            Refusal::NoDeliveries,
            "This contest does not use balloons",
        )
        .into());
    }
    let held = req.query.get(VERSION_PARAM).map(String::as_str);
    let Some(board) = board_hold(info.results_hold, contest.time.clock.duration_ms()) else {
        return Ok(Answer(DeliveryFeed::answer(
            BTreeMap::new(),
            Vec::new(),
            held,
        )));
    };
    let windows =
        contest.windows_holding(cfg.hold_last_minutes.max(board.minutes), board.past_close);
    let rows = board::deliveries(host, contest.id, &windows)?;
    let problems = board::problems(host, contest.id)?;
    Ok(Answer(deliveries_of(&rows, &problems, held)))
}

/// The topic every runner's view hears (`balloons.board`).
pub const BOARD_TOPIC: &str = "board";

/// Who hears that the balloons moved: those who run them. A solve during the
/// freeze tells no contestant anything.
pub fn board_audience() -> LiveAudience {
    LiveAudience::Permission {
        permission: "contest:assist".into(),
    }
}

/// Tell the runners of `contest_id` that the balloons moved, so their views
/// read the board now. The move stands whether or not the hint goes out:
/// the views also poll.
pub fn announce(host: &Host, contest_id: i32) {
    if let Err(error) = host.live.publish(contest_id, BOARD_TOPIC, board_audience()) {
        let _ = host
            .log
            .info(&format!("Could not announce the balloons' move: {error}"));
    }
}

/// An `after_judging` hook: a result in a contest may earn, or take back, a
/// balloon. Returns the hook's answer.
pub fn announce_result(host: &Host, input: &str) -> Result<String, SdkError> {
    let event: broccoli_server_sdk::types::AfterJudgingEvent = serde_json::from_str(input)?;
    if let Some(contest_id) = event.contest_id {
        announce(host, contest_id);
    }
    Ok(serde_json::to_string(
        &broccoli_server_sdk::types::HookResponse::pass(),
    )?)
}

/// Where the balloons of a move stand after it.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Moved {
    pub items: Vec<board::Outcome>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct MoveRequest {
    pub items: Vec<Item>,
    /// Deliver, or put back, a balloon another runner holds.
    #[serde(default)]
    pub force: bool,
}

/// `items` without repeats, in [`Item`] order, the order a move locks them
/// in, refused when there are none or too many.
pub fn checked_items(mut items: Vec<Item>) -> Result<Vec<Item>, ApiError> {
    items.sort_unstable();
    items.dedup();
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
    body: MoveRequest,
    mv: Move,
) -> Result<Answer<Moved>, ApiError> {
    let me = req.require_user_id()?;
    let contest = contest_of(host, req)?;
    let items = checked_items(body.items)?;
    let cfg = config::load(host, &contest)?;
    if !cfg.enabled {
        return Err(PluginHttpResponse::refuse(
            409,
            Refusal::BalloonsOff,
            "Balloons are off for this contest",
        )
        .into());
    }
    let outcomes = board::apply(
        host,
        contest.id,
        &contest.windows(cfg.hold_last_minutes),
        me,
        mv,
        &items,
    )?;
    announce(host, contest.id);
    Ok(Answer(Moved { items: outcomes }))
}

pub fn handle_claim(
    host: &Host,
    req: &PluginHttpRequest,
    body: MoveRequest,
) -> Result<Answer<Moved>, ApiError> {
    handle_move(host, req, body, Move::Claim)
}

pub fn handle_release(
    host: &Host,
    req: &PluginHttpRequest,
    body: MoveRequest,
) -> Result<Answer<Moved>, ApiError> {
    let force = body.force;
    handle_move(host, req, body, Move::Release { force })
}

pub fn handle_deliver(
    host: &Host,
    req: &PluginHttpRequest,
    body: MoveRequest,
) -> Result<Answer<Moved>, ApiError> {
    let force = body.force;
    handle_move(host, req, body, Move::Deliver { force })
}

pub fn handle_undeliver(
    host: &Host,
    req: &PluginHttpRequest,
    body: MoveRequest,
) -> Result<Answer<Moved>, ApiError> {
    handle_move(host, req, body, Move::Undeliver)
}

pub fn handle_retrieved(
    host: &Host,
    req: &PluginHttpRequest,
    body: MoveRequest,
) -> Result<Answer<Moved>, ApiError> {
    handle_move(host, req, body, Move::Retrieved)
}

/// The contest's problems with their new colors.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ColorsSet {
    pub problems: Vec<Problem>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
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
    body: ColorsRequest,
) -> Result<Answer<ColorsSet>, ApiError> {
    let contest = contest_of(host, req)?;
    let colors = checked_colors(body.colors)?;
    board::set_colors(host, contest.id, &colors)?;
    announce(host, contest.id);
    Ok(Answer(ColorsSet {
        problems: named(board::problems(host, contest.id)?),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frontend_contract_is_current() {
        broccoli_server_sdk::testing::Contract::new()
            .route("api_board", handle_board)
            .route("api_mine", handle_mine)
            .route("api_teams", handle_teams)
            .route("api_lines", handle_lines)
            .route("api_summary", handle_summary)
            .route_with_body("api_claim", handle_claim)
            .route_with_body("api_release", handle_release)
            .route_with_body("api_deliver", handle_deliver)
            .route_with_body("api_undeliver", handle_undeliver)
            .route_with_body("api_retrieved", handle_retrieved)
            .route_with_body("api_set_colors", handle_set_colors)
            .not_for_the_frontend("api_deliveries")
            .query_value::<TeamView>()
            .query_value::<LineView>()
            .limit("MAX_COLOR_NAME_CHARS", MAX_COLOR_NAME_CHARS)
            .limit("PER_PAGE", PER_PAGE)
            .check();
    }

    use broccoli_server_sdk::contest::ContestTime;
    use broccoli_server_sdk::types::{ContestClock, ContestPause, ParticipantTime};
    use std::collections::HashMap;

    #[test]
    fn the_board_holds_back_what_its_rule_holds() {
        const MIN: i64 = 60_000;
        let last = |minutes, revealed, opened_ms| {
            Some(ResultsHold::LastMinutes {
                minutes,
                revealed,
                opened_ms,
            })
        };
        let hold = |minutes, past_close| {
            Some(BoardHold {
                minutes,
                past_close,
            })
        };
        // Unknown, or never public: nothing is listed.
        assert_eq!(board_hold(None, 300 * MIN), None);
        assert_eq!(board_hold(Some(ResultsHold::Always), 300 * MIN), None);
        assert_eq!(
            board_hold(Some(ResultsHold::Never), 300 * MIN),
            hold(0, false)
        );
        // Held until the end, then public.
        assert_eq!(
            board_hold(Some(ResultsHold::UntilEnd), 300 * MIN),
            hold(300, false)
        );
        assert_eq!(
            board_hold(Some(ResultsHold::UntilEnd), 90 * MIN + 1),
            hold(91, false)
        );
        // A freeze holds past the end until the reveal.
        assert_eq!(board_hold(last(60, false, None), 300 * MIN), hold(60, true));
        assert_eq!(board_hold(last(60, true, None), 300 * MIN), hold(0, false));
        // An open hold whose end moved later still reaches back to where it
        // opened.
        assert_eq!(
            board_hold(last(60, false, Some(240 * MIN)), 330 * MIN),
            hold(90, true)
        );
    }

    #[test]
    fn the_feed_lists_balloons_out_and_at_the_seat_with_the_problems_colors() {
        let row = |user_id, problem_id, delivered| board::DeliveryRow {
            user_id,
            problem_id,
            delivered,
        };
        let problems = vec![
            board::ProblemRow {
                problem_id: 7,
                label: "A".into(),
                title: "a".into(),
                color: Some("#ff0000".into()),
                color_name: None,
            },
            board::ProblemRow {
                problem_id: 8,
                label: "B".into(),
                title: "b".into(),
                color: None,
                color_name: None,
            },
        ];
        let feed = deliveries_of(&[row(2, 7, false), row(1, 8, true)], &problems, None);
        assert_eq!(
            feed.deliveries,
            Some(vec![
                Delivery {
                    user_id: 1,
                    problem_id: 8,
                    state: DeliveryState::Handed,
                },
                Delivery {
                    user_id: 2,
                    problem_id: 7,
                    state: DeliveryState::Out,
                },
            ])
        );
        assert_eq!(
            feed.colors,
            Some(BTreeMap::from([(7, "#ff0000".to_string())]))
        );
        // No runner is named.
        let json = serde_json::to_string(&feed).unwrap();
        assert!(!json.contains("Runner") && !json.contains("runner"));
    }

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
            time: ContestTime::new(ContestClock::new(0, 1_000_000, Vec::new()), 500_000),
            own_times: HashMap::new(),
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
            state: Some(Taken::Claimed),
            ..row(1, 1)
        };
        assert_eq!(state_of(&claimed), State::Claimed);

        let delivered = BalloonRow {
            state: Some(Taken::Delivered),
            ..row(1, 1)
        };
        assert_eq!(state_of(&delivered), State::Delivered);

        // A stored balloon whose solve a rejudge took away is fetched back,
        // whatever a runner did with it.
        for state in [Taken::Claimed, Taken::Delivered] {
            let revoked = BalloonRow {
                solved_at: None,
                state: Some(state),
                ..row(1, 1)
            };
            assert_eq!(state_of(&revoked), State::Revoked);
        }
    }

    fn team_in(user_id: i32, room: &str, seat: &str) -> TeamRow {
        TeamRow {
            room: Some(room.into()),
            ..team(user_id, Some(seat))
        }
    }

    fn page(page: usize, per_page: usize) -> PageQuery {
        PageQuery { page, per_page }
    }

    fn all() -> PageQuery {
        page(1, MAX_PER_PAGE)
    }

    fn ids(cards: &Page<TeamCard>) -> Vec<i32> {
        cards.data.iter().map(|c| c.user_id).collect()
    }

    fn claimed(user_id: i32, problem_id: i32, runner: i32, at: f64) -> BalloonRow {
        BalloonRow {
            state: Some(Taken::Claimed),
            runner_id: Some(runner),
            runner_name: Some(format!("runner{runner}")),
            claimed_at: Some(at),
            ..row(user_id, problem_id)
        }
    }

    fn delivered(user_id: i32, problem_id: i32, at: f64) -> BalloonRow {
        BalloonRow {
            state: Some(Taken::Delivered),
            runner_id: Some(7),
            runner_name: Some("runner7".into()),
            delivered_at: Some(at),
            ..row(user_id, problem_id)
        }
    }

    #[test]
    fn a_page_past_the_end_reads_as_the_last_and_an_empty_list_has_one_page() {
        let p = paginate((1..=45).collect::<Vec<_>>(), page(9, 20));
        assert_eq!(p.data, (41..=45).collect::<Vec<_>>());
        assert_eq!(
            p.pagination,
            Pagination {
                page: 3,
                per_page: 20,
                total: 45,
                total_pages: 3
            }
        );
        let empty = paginate(Vec::<i32>::new(), page(4, 20));
        assert!(empty.data.is_empty());
        assert_eq!(empty.pagination.page, 1);
        assert_eq!(empty.pagination.total_pages, 1);
    }

    #[test]
    fn seats_sort_by_number_not_by_text() {
        let mut seats = vec!["B10", "b2", "A1", "B2a", "10", "9"];
        seats.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(seats, vec!["9", "10", "A1", "b2", "B2a", "B10"]);
        assert_eq!(natural_cmp("A01", "A1"), natural_cmp("A1", "A01").reverse());
    }

    #[test]
    fn the_queue_lists_each_team_once_longest_waiting_first_with_what_it_has() {
        let rows = vec![
            BalloonRow {
                solved_at: Some(300.0),
                ..row(1, 2)
            },
            BalloonRow {
                solved_at: Some(100.0),
                ..row(1, 1)
            },
            BalloonRow {
                solved_at: Some(200.0),
                ..row(2, 1)
            },
            delivered(2, 3, 150.0),
            BalloonRow {
                held: true,
                ..row(3, 1)
            },
        ];
        let teams = vec![team(1, Some("A1")), team(2, Some("A2")), team(3, None)];
        let hand = [
            Item {
                user_id: 2,
                problem_id: 3,
            },
            Item {
                user_id: 2,
                problem_id: 3,
            },
        ];
        let snap = Snapshot::new(&rows, &teams, &hand);
        let queue = team_page(&snap, TeamView::Queue, &Filter::default(), 9, all());
        assert_eq!(ids(&queue), vec![1, 2], "team 1 solved first");
        let first = &queue.data[0];
        assert_eq!(
            first
                .balloons
                .iter()
                .map(|b| b.problem_id)
                .collect::<Vec<_>>(),
            vec![1, 2],
            "a card lists its balloons in problem order"
        );
        assert_eq!(first.oldest, Some(100.0));
        assert_eq!(queue.data[1].has, vec![3], "each problem once");
        assert_eq!(queue.pagination.total, 2, "a held balloon is not listed");
    }

    #[test]
    fn a_room_and_a_search_narrow_the_queue_but_not_what_a_runner_carries() {
        let rows = vec![
            row(1, 1),
            row(2, 1),
            row(3, 1),
            claimed(4, 1, 9, 50.0),
            claimed(5, 1, 8, 60.0),
        ];
        let teams = vec![
            team_in(1, "Hall A", "A1"),
            team_in(2, "Hall B", "B1"),
            team_in(3, "Hall B", "B2"),
            team_in(4, "Hall A", "A9"),
            team_in(5, "Hall A", "A8"),
        ];
        let snap = Snapshot::new(&rows, &teams, &[]);
        let hall_b = Filter {
            room: Some("Hall B".into()),
            q: String::new(),
        };
        assert_eq!(
            ids(&team_page(&snap, TeamView::Queue, &hall_b, 9, all())),
            vec![2, 3]
        );
        assert_eq!(
            ids(&team_page(&snap, TeamView::Mine, &hall_b, 9, all())),
            vec![4],
            "what runner 9 carries, whatever the room"
        );
        let typed = Filter {
            room: None,
            q: "b2".into(),
        };
        assert_eq!(
            ids(&team_page(&snap, TeamView::Queue, &typed, 9, all())),
            vec![3]
        );
        let by_name = Filter {
            room: None,
            q: "team 1".into(),
        };
        assert_eq!(
            ids(&team_page(&snap, TeamView::Queue, &by_name, 9, all())),
            vec![1]
        );
    }

    #[test]
    fn the_desk_lists_balloons_out_longest_first_and_deliveries_newest_first() {
        let rows = vec![
            claimed(1, 1, 8, 300.0),
            claimed(2, 1, 9, 100.0),
            delivered(3, 1, 100.0),
            delivered(4, 1, 400.0),
            BalloonRow {
                solved_at: None,
                ..delivered(5, 1, 50.0)
            },
        ];
        let teams = vec![
            team_in(1, "Hall A", "A1"),
            team_in(2, "Hall B", "B1"),
            team_in(3, "Hall A", "A3"),
            team_in(4, "Hall A", "A4"),
            team_in(5, "Hall B", "B5"),
        ];
        let snap = Snapshot::new(&rows, &teams, &[]);
        let users = |p: Page<Line>| p.data.iter().map(|l| l.balloon.user_id).collect::<Vec<_>>();
        let any = Filter::default();
        assert_eq!(
            users(line_page(&snap, LineView::Out, &any, all())),
            vec![2, 1]
        );
        assert_eq!(
            users(line_page(&snap, LineView::Delivered, &any, all())),
            vec![4, 3]
        );
        assert_eq!(
            users(line_page(&snap, LineView::Fetch, &any, all())),
            vec![5]
        );
        let runner = Filter {
            room: None,
            q: "RUNNER8".to_lowercase(),
        };
        assert_eq!(
            users(line_page(&snap, LineView::Out, &runner, all())),
            vec![1]
        );
        let hall_a = Filter {
            room: Some("Hall A".into()),
            q: String::new(),
        };
        assert_eq!(
            users(line_page(&snap, LineView::Out, &hall_a, all())),
            vec![2, 1],
            "the desk sees every runner"
        );
        assert_eq!(
            users(line_page(&snap, LineView::Fetch, &hall_a, all())),
            vec![5],
            "fetching back spans rooms"
        );
        let line = &line_page(&snap, LineView::Out, &any, page(1, 1)).data[0];
        let json = serde_json::to_value(line).unwrap();
        assert_eq!(
            json["user_id"], 2,
            "a line is a balloon with its team: {json}"
        );
        assert_eq!(json["team"]["seat"], "B1");
    }

    fn count(
        kind: &str,
        in_room: bool,
        problem_id: Option<i32>,
        balloons: i64,
        teams: i64,
    ) -> board::CountRow {
        board::CountRow {
            kind: kind.into(),
            in_room,
            problem_id,
            balloons,
            teams,
        }
    }

    #[test]
    fn the_board_counts_each_view_and_what_to_pick_up() {
        let counts = vec![
            count("waiting", true, None, 3, 2),
            count("waiting", true, Some(1), 3, 2),
            count("waiting", false, None, 5, 4),
            count("held", true, None, 1, 1),
            count("held", false, None, 7, 7),
            count("mine", true, None, 1, 1),
            count("mine", false, None, 2, 1),
            count("mine", true, Some(2), 1, 1),
            count("mine", false, Some(2), 1, 1),
            count("mine", false, Some(1), 1, 1),
            count("out", false, None, 1, 1),
            count("delivered", true, None, 4, 3),
            count("fetch", false, None, 2, 2),
            count("mine_revoked", true, None, 1, 1),
        ];
        let problems = vec![
            board::ProblemRow {
                problem_id: 2,
                label: "A".into(),
                title: "Apples".into(),
                color: None,
                color_name: Some(String::new()),
            },
            board::ProblemRow {
                problem_id: 1,
                label: "B".into(),
                title: "Bananas".into(),
                color: None,
                color_name: None,
            },
        ];
        let roster = board::Roster {
            participants: 7,
            unseated: 1,
            unseated_names: Some(vec!["Team 7".into()]),
            rooms: Some(vec!["Hall B10".into(), "Hall B2".into()]),
        };
        let b = assemble(&contest(), settings(), problems.clone(), &counts, roster);
        assert_eq!(
            b.counts,
            Counts {
                waiting: 3,
                waiting_teams: 2,
                held: 1,
                mine: 3,
                fetch: 3,
                mine_revoked: 1,
                out: 4,
                delivered: 4
            },
            "queue and held count the room; the rest count everywhere"
        );
        let mine = Mine::from_rows(
            9,
            &problems,
            &[
                count("mine", true, Some(2), 2, 2),
                count("mine", true, Some(1), 1, 1),
                count("mine_revoked", true, Some(2), 1, 1),
            ],
        );
        assert_eq!(
            mine.pickup,
            vec![
                Pickup {
                    problem_id: 2,
                    count: 2
                },
                Pickup {
                    problem_id: 1,
                    count: 1
                }
            ],
            "in problem order, from every room"
        );
        assert_eq!((mine.me, mine.mine, mine.mine_revoked), (9, 3, 1));
        assert_eq!(b.rooms, vec!["Hall B2", "Hall B10"]);
        assert_eq!(b.unseated_count, 1);
        assert_eq!(b.unseated, vec!["Team 7"]);
        assert_eq!(b.participant_count, 7);
        assert_eq!(b.problems[0].color_name, None, "a blank name is no name");
        assert_eq!(b.hold_from, None);

        let held = Settings {
            enabled: true,
            hold_last_minutes: 5,
        };
        let b = assemble(&contest(), held, problems, &[], board::Roster::default());
        assert_eq!(b.hold_from, Some(700.0));
        assert_eq!(b.counts, Counts::default());
        assert!(b.rooms.is_empty());
    }

    #[test]
    fn a_pause_moves_the_hold_window_and_the_end_with_the_contest() {
        let mut paused = contest();
        paused.time.clock = ContestClock::new(
            0,
            1_000_000,
            vec![ContestPause {
                started_ms: 200_000,
                ended_ms: Some(300_000),
            }],
        );
        let held = Settings {
            enabled: true,
            hold_last_minutes: 5,
        };
        let b = assemble(&paused, held, Vec::new(), &[], board::Roster::default());
        assert_eq!(
            b.hold_from,
            Some(800.0),
            "the last five minutes of contest time"
        );

        let w = board::Window::of(&paused.time, &on_time(), 5);
        assert_eq!(w.from_ms, 0);
        assert_eq!(w.until_ms, 1_100_000);
        assert_eq!(w.hold_from_ms, Some(800_000));

        paused.time.now_ms = 1_050_000;
        assert_eq!(
            board::Window::of(&paused.time, &on_time(), 5).hold_from_ms,
            Some(800_000),
            "past the scheduled end, the paused contest still runs"
        );
        paused.time.now_ms = 1_100_000;
        assert_eq!(
            board::Window::of(&paused.time, &on_time(), 5).hold_from_ms,
            None,
            "nothing is held once it ends"
        );
        assert_eq!(
            board::Window::of(&paused.time, &on_time(), 0).hold_from_ms,
            None
        );
    }

    #[test]
    fn a_pause_still_going_holds_the_end_open() {
        let mut paused = contest();
        paused.time.clock = ContestClock::new(
            0,
            1_000_000,
            vec![ContestPause {
                started_ms: 900_000,
                ended_ms: None,
            }],
        );
        paused.time.now_ms = 1_200_000;
        let w = board::Window::of(&paused.time, &on_time(), 5);
        assert_eq!(
            w.until_ms, 1_300_000,
            "the open pause counts until now, past the scheduled end"
        );
        assert_eq!(w.hold_from_ms, Some(700_000), "and still holds");
    }

    fn on_time() -> ParticipantTime {
        ParticipantTime::default()
    }

    #[test]
    fn a_late_starter_has_their_own_window_and_holds_wait_for_the_last() {
        let mut late = contest();
        let own = ParticipantTime {
            start_offset_ms: 120_000,
            ..Default::default()
        };
        late.time = late.time.clone().with_bounds(120_000, 120_000, None);
        late.own_times = HashMap::from([(7, own.clone())]);
        late.time.now_ms = 1_050_000;
        let everyone = board::Window::of(&late.time, &on_time(), 5);
        assert_eq!(everyone.until_ms, 1_000_000);
        assert_eq!(
            everyone.hold_from_ms,
            Some(700_000),
            "held until the latest starter is done"
        );
        let theirs = board::Window::of(&late.time, &own, 5);
        assert_eq!(theirs.from_ms, 120_000);
        assert_eq!(theirs.until_ms, 1_120_000);
        assert_eq!(theirs.hold_from_ms, Some(820_000));
        late.time.now_ms = 1_120_000;
        assert_eq!(
            board::Window::of(&late.time, &on_time(), 5).hold_from_ms,
            None
        );
        let json = late.windows(5).json();
        assert_eq!(json["windows"]["7"]["until_ms"], 1_120_000);
        assert_eq!(json["default"]["until_ms"], 1_000_000);
        assert_eq!(
            json["settled_ms"], 1_000_000,
            "every clock has passed the contest time now less the latest start"
        );
        late.time.now_ms = 500_000;
        assert_eq!(
            late.windows(5).json()["settled_ms"],
            380_000,
            "a first solve after it could still be beaten by the late starter"
        );
    }

    #[test]
    fn extra_time_counts_and_is_held_with_the_rest_of_the_last_minutes() {
        let mut c = contest();
        let extra = ParticipantTime {
            extra_ms: 100_000,
            ..Default::default()
        };
        c.time = c.time.clone().with_bounds(0, 100_000, None);
        c.time.now_ms = 1_050_000;
        let theirs = board::Window::of(&c.time, &extra, 5);
        assert_eq!(theirs.from_ms, 0);
        assert_eq!(theirs.until_ms, 1_100_000);
        assert_eq!(
            theirs.hold_from_ms,
            Some(700_000),
            "the hold starts at the same contest time as everyone's"
        );
        // A first solve is not settled by extra time: their clock keeps
        // pace with the contest's.
        assert_eq!(c.windows(5).json()["settled_ms"], 1_050_000);
    }

    #[test]
    fn a_contestant_paused_alone_holds_firsts_and_the_close() {
        let mut c = contest();
        let held = ParticipantTime {
            pauses: vec![ContestPause {
                started_ms: 400_000,
                ended_ms: None,
            }],
            ..Default::default()
        };
        c.time = c.time.clone().with_bounds(0, 0, Some(400_000));
        c.own_times = HashMap::from([(3, held.clone())]);
        c.time.now_ms = 1_200_000;
        let theirs = board::Window::of(&c.time, &held, 5);
        assert_eq!(theirs.until_ms, 1_800_000);
        assert_eq!(
            c.windows(5).json()["settled_ms"],
            400_000,
            "nothing after their pause is settled while they are held"
        );
        assert!(
            board::Window::of(&c.time, &on_time(), 5)
                .hold_from_ms
                .is_some(),
            "the contest is still running for them"
        );
    }

    #[test]
    fn a_move_names_each_balloon_once_and_not_too_many() {
        let one = Item {
            user_id: 1,
            problem_id: 2,
        };
        assert_eq!(checked_items(vec![one, one]).unwrap(), vec![one]);
        let item = |user_id, problem_id| Item {
            user_id,
            problem_id,
        };
        assert_eq!(
            checked_items(vec![item(2, 1), item(1, 3), item(2, 1), item(1, 2)]).unwrap(),
            vec![item(1, 2), item(1, 3), item(2, 1)],
            "every move names its balloons in one order, so runners never deadlock"
        );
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

    #[test]
    fn a_result_tells_only_the_contests_runners_and_practice_tells_nobody() {
        let host = Host::mock();
        let in_contest =
            r#"{"submission_id":1,"user_id":2,"problem_id":3,"contest_id":4,"verdict":"Accepted"}"#;
        let practice = r#"{"submission_id":5,"user_id":2,"problem_id":3,"verdict":"Accepted"}"#;
        announce_result(&host, in_contest).unwrap();
        announce_result(&host, practice).unwrap();
        let published = host.live.published();
        assert_eq!(published.len(), 1);
        assert_eq!(published[0].contest_id, Some(4));
        assert_eq!(published[0].name, BOARD_TOPIC);
        // Never the whole contest: a solve during the freeze tells no
        // contestant anything.
        assert_eq!(published[0].audience, board_audience());
        assert_ne!(published[0].audience, LiveAudience::Contest);
    }
}
