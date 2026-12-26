//! On-demand team feeds: which feeds go at full rate now.
//!
//! With on-demand on for a contest, a machine sends its small copies all
//! the time and a feed at full rate only while that feed is recorded or
//! its team may be shown soon ("warm"). A team is warm while it is in
//! program or preview, on a venue screen's pick, on Auto's list, selected
//! or hovered on a console's feed wall, or in the top ten of the director's
//! board, and for [`LINGER_MS`] after the last of those ends. At most
//! [`CEILING`] teams are warm; past it the lowest [`Why`] goes first, so a
//! director sweeping the wall never warms everyone.
//!
//! Studio computes the set ([`refresh`]); the relay reads it with its
//! secret, on each studio event it hears and with every report, and tells
//! each machine over its order hub. The set is versioned, and a change is
//! announced as `studio.warm` so the relay reads it at once.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;
use broccoli_server_sdk::types::host_io::LiveAudience;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::recording;
use crate::show::{self, Shot, Show};
use crate::suggestions::{self, Suggestion};
use crate::venue::Item;

/// How long a team stays warm after its last reason ends, so a quick back
/// and forth between teams never lets one go cold.
pub const LINGER_MS: i64 = 30_000;

/// The most teams warm at once.
pub const CEILING: usize = 40;

/// How many teams of the director's board count as the top.
pub const TOP: usize = 10;

/// How long a console's word on what it hovers or selects counts: the
/// console says it again every [`LOOKING_REPEAT_SECS`] while it holds.
pub const LOOKING_FRESH_SECS: f64 = 20.0;
pub const LOOKING_REPEAT_SECS: u32 = 10;

/// How long a feed ordered full may take to come up before it reads as
/// down rather than cold: the warm-up target (under a second at p95) plus
/// the agent's hub poll, the relay's 2 s report and a margin.
pub const WARMING_SECS: f64 = 5.0;

/// How many of Auto's list warm their team: as many as a reader is served.
pub const AUTO_WARM: usize = broccoli_studio_engine::SERVED;

/// The live topic a change of the warm set announces to the contest:
/// `studio.warm`. It goes to the whole contest, the one audience the
/// relay's broadcast key hears (a key is no user and not staff), so it is
/// announced only when the set changes and at most once per
/// [`ANNOUNCE_EVERY_MS`]. The event carries nothing, and contest pages
/// read nothing on it.
pub const TOPIC: &str = "warm";

/// Why a team is warm, from kept longest to dropped first past the ceiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "WarmWhy"))]
#[serde(rename_all = "snake_case")]
pub enum Why {
    Program,
    Preview,
    Venue,
    Auto,
    Selected,
    Top,
    Hovered,
    Lingering,
}

/// The teams each reason names now, each list in its own order of
/// importance (Auto's best first, the board's leader first).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reasons {
    pub program: Vec<i32>,
    pub preview: Vec<i32>,
    pub venue: Vec<i32>,
    pub auto: Vec<i32>,
    pub selected: Vec<i32>,
    pub top: Vec<i32>,
    pub hovered: Vec<i32>,
}

impl Reasons {
    fn by_why(&self) -> [(Why, &[i32]); 7] {
        [
            (Why::Program, &self.program),
            (Why::Preview, &self.preview),
            (Why::Venue, &self.venue),
            (Why::Auto, &self.auto),
            (Why::Selected, &self.selected),
            (Why::Top, &self.top),
            (Why::Hovered, &self.hovered),
        ]
    }

    /// Every team with a reason, once each, in team order.
    fn named(&self) -> BTreeSet<i32> {
        self.by_why()
            .iter()
            .flat_map(|(_, teams)| teams.iter().copied())
            .collect()
    }
}

/// A warm team and its strongest reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct WarmTeam {
    pub user_id: i32,
    pub why: Why,
}

/// The warm teams, strongest reason first: each team once, under its
/// strongest reason, then the teams that still linger (`last_ms`, when a
/// team last had a reason), most recent first, and the whole cut to
/// [`CEILING`]. Program and preview hold at most a split's teams each, so
/// they are never cut.
pub fn warm_teams(reasons: &Reasons, last_ms: &BTreeMap<i32, i64>, now_ms: i64) -> Vec<WarmTeam> {
    let mut seen = HashSet::new();
    let mut warm = Vec::new();
    for (why, teams) in reasons.by_why() {
        for &user_id in teams {
            if seen.insert(user_id) {
                warm.push(WarmTeam { user_id, why });
            }
        }
    }
    let mut lingering: Vec<(i32, i64)> = last_ms
        .iter()
        .filter(|(team, at)| !seen.contains(team) && now_ms - **at < LINGER_MS)
        .map(|(team, at)| (*team, *at))
        .collect();
    lingering.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    warm.extend(lingering.into_iter().map(|(user_id, _)| WarmTeam {
        user_id,
        why: Why::Lingering,
    }));
    warm.truncate(CEILING);
    warm
}

/// Which of a machine's feeds go at full rate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Full {
    pub cam: bool,
    pub screen: bool,
}

/// What is recorded now, as the relay is told.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Recorded {
    pub webcams: bool,
    pub screens: bool,
    /// Webcams are recorded for replays alone, which a machine that keeps
    /// its own webcam can also serve.
    pub replays_only: bool,
    /// Machines are asked for replay clips now ([`recording::asks_machines`]),
    /// whether or not the relay records.
    pub clips_asked: bool,
}

/// How far back, in seconds, a machine's own webcam must reach before the
/// relay stops recording it for replays: to before the oldest verdict still
/// offered, so no verdict falls between the two.
pub const KEPT_ENOUGH_SECS: f64 = (show::REPLAY_OFFER_MS + show::REPLAY_BEFORE_MS) as f64 / 1000.0;

/// The feeds a machine sends at full rate: a warm team's webcam, and its
/// screen while screens may go on air; and whatever the relay records now,
/// except a webcam recorded for replays alone that the machine keeps itself
/// (`kept`, [`KEPT_ENOUGH_SECS`]).
pub fn full_feeds(warm: bool, screens_on: bool, recorded: Recorded, kept: bool) -> Full {
    Full {
        cam: warm || (recorded.webcams && !(recorded.replays_only && kept)),
        screen: (warm && screens_on) || recorded.screens,
    }
}

/// A team id as a shot's params give it: a whole number or its digits.
fn team_id(value: &Value) -> Option<i32> {
    match value {
        Value::Number(n) => n.as_i64().and_then(|id| i32::try_from(id).ok()),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

/// The teams whose live feeds `shot` plays, once each: a team shot's
/// `team`, and a split's `teams`. No other scene plays a live feed (a
/// replay plays a recording), and only these keys name teams, so a page,
/// a count or a problem never names one. A rotating split cycles through
/// the whole board and names no team here.
pub fn named_teams(shot: &Shot) -> Vec<i32> {
    let named: Vec<i32> = match shot.scene.as_str() {
        "team" => shot
            .params
            .get("team")
            .and_then(team_id)
            .into_iter()
            .collect(),
        "split" => match shot.params.get("teams") {
            Some(Value::Array(items)) => items.iter().filter_map(team_id).collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    let mut out = Vec::new();
    for id in named {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// The teams of `teams` whose live feeds `shot` plays ([`named_teams`]).
pub fn shot_teams(shot: &Shot, teams: &HashSet<i32>) -> Vec<i32> {
    let mut named = named_teams(shot);
    named.retain(|id| teams.contains(id));
    named
}

/// The most teams a shot plays at once: a split's.
pub const SHOT_TEAMS_MAX: usize = 8;

/// The scenes that play teams' live feeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum FeedScene {
    Team,
    Split,
}

/// Which of a team's feeds a shot asks for, where it asks: its webcam
/// alone, or its webcam over its screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum FeedView {
    Cam,
    Both,
}

/// A shot told by the feeds it plays and nothing else of it: enough for an
/// overlay to connect to them early, and no word the director typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct NextFeeds {
    pub scene: FeedScene,
    pub teams: Vec<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub view: Option<FeedView>,
}

impl NextFeeds {
    /// The feeds `shot` plays; none for a shot that plays none, or a split
    /// that rotates, whose teams the board and the clock decide.
    pub fn of(shot: &Shot) -> Option<Self> {
        let scene = match shot.scene.as_str() {
            "team" => FeedScene::Team,
            "split" if shot.params.get("rotate").is_none_or(Value::is_null) => FeedScene::Split,
            _ => return None,
        };
        let mut teams = named_teams(shot);
        teams.truncate(SHOT_TEAMS_MAX);
        let view = match shot.params.get("view").and_then(Value::as_str) {
            Some("cam") => Some(FeedView::Cam),
            Some("both") => Some(FeedView::Both),
            _ => None,
        };
        (!teams.is_empty()).then_some(Self { scene, teams, view })
    }
}

/// The feeds that go on air next, as far as the show tells: those of Auto's
/// next cut (`auto_next`, [`crate::auto::next_cut`]) while Auto drives, else
/// of the shot in preview. None when they are on air already.
pub fn next_feeds(show: &Show, auto_next: Option<&NextFeeds>) -> Option<NextFeeds> {
    let on_air = NextFeeds::of(&show.program);
    let auto = &show.auto;
    let driving = auto.driver.is_some() && !auto.paused && !show.held;
    auto_next
        .cloned()
        .filter(|_| driving)
        .filter(|next| on_air.as_ref() != Some(next))
        .or_else(|| NextFeeds::of(&show.preview).filter(|next| on_air.as_ref() != Some(next)))
}

/// The teams on Auto's list that warm: the first [`AUTO_WARM`] not expired
/// by `contest_seconds`, in the list's order.
pub fn auto_teams(list: &[Suggestion], contest_seconds: i64) -> Vec<i32> {
    let mut out = Vec::new();
    for team in list
        .iter()
        .filter(|each| each.expires_at_seconds > contest_seconds)
        .filter_map(Suggestion::team)
    {
        if out.len() == AUTO_WARM {
            break;
        }
        if !out.contains(&team) {
            out.push(team);
        }
    }
    out
}

/// One machine as the relay's order hub knows it: by its secret's hash,
/// which the machine shows the hub as its bearer, and what it sends full.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Machine {
    pub secret_hash: String,
    pub user_id: i32,
    pub full: Full,
}

/// The warm set as the relay reads it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WarmSet {
    /// Grows by one whenever `teams`, `machines` or `clips` change.
    pub version: i64,
    /// On-demand is on for the contest: off, every machine sends everything.
    pub on: bool,
    pub teams: Vec<WarmTeam>,
    /// Every assigned machine that may publish, with what it sends full.
    pub machines: Vec<Machine>,
    /// The replay clips the relay asks the machines for ([`clips`]).
    pub clips: Vec<Clip>,
    /// How many machines on the hub send their webcam full because they
    /// keep too little of it for replays; none while they are not asked to
    /// keep it. A machine off the hub never keeps it, and is counted as off.
    pub unkept: Option<usize>,
}

/// A clip of team `user_id`'s webcam around a verdict, in server time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Clip {
    pub user_id: i32,
    /// The verdict it shows, epoch milliseconds: its name.
    pub verdict_at_ms: i64,
    pub from_ms: i64,
    pub to_ms: i64,
}

/// The clips the show may replay as of `now_ms`: of the last high story on
/// air while its replay is offered, and of a replay on air or in preview,
/// which may be older. Each is wanted for as long as it is named, and the
/// relay drops it after.
pub fn clips(show: &Show, now_ms: i64) -> Vec<Clip> {
    let offered = show
        .aired
        .as_ref()
        .filter(|aired| now_ms - aired.verdict_at_ms <= show::REPLAY_OFFER_MS)
        .and_then(|aired| show::replayed(&aired.replay()));
    let mut out: Vec<Clip> = Vec::new();
    for (user_id, verdict_at_ms) in [
        show::replayed(&show.program),
        show::replayed(&show.preview),
        offered,
    ]
    .into_iter()
    .flatten()
    {
        if !out
            .iter()
            .any(|c| c.user_id == user_id && c.verdict_at_ms == verdict_at_ms)
        {
            out.push(Clip {
                user_id,
                verdict_at_ms,
                from_ms: verdict_at_ms - show::REPLAY_BEFORE_MS,
                to_ms: verdict_at_ms + show::REPLAY_AFTER_MS,
            });
        }
    }
    out
}

impl WarmSet {
    /// How many feeds go at full rate, out of a webcam and a screen per
    /// machine.
    pub fn full_count(&self) -> usize {
        self.machines
            .iter()
            .map(|m| usize::from(m.full.cam) + usize::from(m.full.screen))
            .sum()
    }
}

#[derive(Deserialize)]
struct Intent {
    hovered: Option<i32>,
    selected: Option<i32>,
}

#[derive(Deserialize)]
struct Last {
    user_id: i32,
    last_ms: i64,
}

#[derive(Deserialize)]
struct MachineRow {
    secret_hash: String,
    user_id: i32,
    replay_secs: Option<f64>,
    /// It hears the relay's order hub, so it can keep its webcam.
    hub: Option<bool>,
}

#[derive(Deserialize)]
struct SuggestionRow {
    list: Value,
    screens: bool,
    top: Option<Value>,
    fresh: bool,
    contest_seconds: Option<f64>,
}

#[derive(Deserialize)]
struct StateRow {
    version: i64,
}

#[derive(Deserialize)]
struct OnRow {
    on_demand: bool,
}

/// Whether on-demand is on for contest `contest_id`.
pub fn is_on(host: &Host, contest_id: i32) -> Result<bool, SdkError> {
    let row: Option<OnRow> = host.db.query_one_with_args(
        "SELECT on_demand FROM studio_capture WHERE contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    Ok(row.is_some_and(|row| row.on_demand))
}

/// Records what console `viewer` hovers and selects on its feed wall now,
/// and says whether that changed its word (a word gone stale counts as
/// changed).
pub fn look(
    host: &Host,
    contest_id: i32,
    viewer: &str,
    hovered: Option<i32>,
    selected: Option<i32>,
) -> Result<bool, SdkError> {
    let before: Option<Intent> = host.db.query_one_with_args(
        "SELECT hovered, selected FROM studio_warm_intent \
         WHERE contest_id = $1 AND viewer = $2 \
           AND at > now() - make_interval(secs => $3::float8)",
        &[
            Value::from(contest_id),
            Value::from(viewer),
            Value::from(LOOKING_FRESH_SECS),
        ],
    )?;
    host.db.execute_with_args(
        "INSERT INTO studio_warm_intent (contest_id, viewer, hovered, selected, at) \
         VALUES ($1, $2, $3::int, $4::int, now()) \
         ON CONFLICT (contest_id, viewer) DO UPDATE \
           SET hovered = EXCLUDED.hovered, selected = EXCLUDED.selected, at = now()",
        &[
            Value::from(contest_id),
            Value::from(viewer),
            hovered.map_or(Value::Null, Value::from),
            selected.map_or(Value::Null, Value::from),
        ],
    )?;
    Ok(before.is_none_or(|b| b.hovered != hovered || b.selected != selected))
}

/// The set that sends everything at full rate: on-demand is off. Machines
/// then behave as without on-demand.
pub fn everything() -> WarmSet {
    WarmSet {
        version: 0,
        on: false,
        teams: Vec::new(),
        machines: Vec::new(),
        clips: Vec::new(),
        unkept: None,
    }
}

/// Contest `contest_id`'s warm set for the relay: [`everything`] while
/// on-demand is off, without reading anything more, else [`refresh`]. A set
/// that cannot be read is logged and answered as none, "could not tell",
/// never as off: off orders every machine full at once and restarts the
/// relay's feed paths, so one failed read mid-show would blink every feed.
/// The relay keeps the set it has, and its hub lets the machines fall back
/// on their own spread when no set comes for a while. None never fails a
/// report or a post.
pub fn current(host: &Host, contest_id: i32) -> Option<WarmSet> {
    let read = is_on(host, contest_id).and_then(|on| {
        if on {
            refresh(host, contest_id).map(Some)
        } else {
            Ok(None)
        }
    });
    match read {
        Ok(Some(set)) => Some(set),
        Ok(None) => Some(everything()),
        Err(error) => {
            let _ = host.log.info(&format!(
                "Could not read the warm feeds, so the relay keeps the set it has: {error}"
            ));
            None
        }
    }
}

/// Contest `contest_id`'s warm set as of now, with on-demand on: read from
/// the show, the venue, the director's last post, the consoles' word and
/// the recording, with each team that has a reason now marked so it
/// lingers. Notes when each feed was last ordered full ([`ordered_full`])
/// and announces `studio.warm` when the set changed since the last read.
pub fn refresh(host: &Host, contest_id: i32) -> Result<WarmSet, SdkError> {
    let roster = suggestions::contest_roster(host, contest_id)?;
    let teams: HashSet<i32> = roster.teams.iter().copied().collect();
    let machines: Vec<MachineRow> = host.db.query_with_args(
        &format!(
            "SELECT a.secret_hash, a.user_id, (a.report->>'replay_secs')::float8 AS replay_secs, \
                    (a.report->>'hub')::boolean AS hub \
             FROM studio_capture_agent a \
             LEFT JOIN studio_capture c ON c.contest_id = a.contest_id \
             WHERE a.contest_id = $1 AND a.user_id IS NOT NULL \
               AND NOT a.stopped AND NOT COALESCE(c.paused, false) AND NOT {} AND NOT {} \
             ORDER BY a.id",
            crate::capture::held_sql(),
            crate::capture::over_sql()
        ),
        &[Value::from(contest_id)],
    )?;
    let (stored, _) = crate::store::read(host, contest_id)?;
    let now_ms = stored.now_ms;
    let (reasons, screens_on) = reasons(host, contest_id, &teams, &stored.show)?;
    // Every team with a reason now is marked, so it lingers once the
    // reason ends; marks past the linger are dropped. Refreshes run at once,
    // so every write locks its rows in team order: none waits on another
    // that waits on it.
    let marked = reasons.named();
    host.db.execute_with_args(
        "INSERT INTO studio_warm (contest_id, user_id, last_at) \
         SELECT $1, t::int, now() FROM jsonb_array_elements_text($2::jsonb) AS j(t) \
         ON CONFLICT (contest_id, user_id) DO UPDATE SET last_at = now()",
        &[Value::from(contest_id), Value::from(json_text(&marked)?)],
    )?;
    host.db.execute_with_args(
        "DELETE FROM studio_warm WHERE contest_id = $1 AND user_id IN ( \
           SELECT user_id FROM studio_warm WHERE contest_id = $1 \
             AND last_at < now() - make_interval(secs => $2::float8) \
           ORDER BY user_id FOR UPDATE)",
        &[
            Value::from(contest_id),
            Value::from(LINGER_MS as f64 / 1000.0),
        ],
    )?;
    let rows: Vec<Last> = host.db.query_with_args(
        "SELECT user_id, (extract(epoch FROM last_at) * 1000)::bigint AS last_ms \
         FROM studio_warm WHERE contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    let last: BTreeMap<i32, i64> = rows
        .into_iter()
        .map(|row| (row.user_id, row.last_ms))
        .collect();
    let warm = warm_teams(&reasons, &last, now_ms);
    let recorded = recording::recorded_now(host, contest_id)?;
    let warm_ids: HashSet<i32> = warm.iter().map(|team| team.user_id).collect();
    // A clip is asked only of a machine that keeps its webcam.
    let kept = |row: &MachineRow| row.replay_secs.is_some_and(|secs| secs >= KEPT_ENOUGH_SECS);
    let clips: Vec<Clip> = if recorded.clips_asked {
        clips(&stored.show, now_ms)
            .into_iter()
            .filter(|clip| {
                machines
                    .iter()
                    .any(|row| row.user_id == clip.user_id && row.replay_secs.is_some())
            })
            .collect()
    } else {
        Vec::new()
    };
    let unkept = (recorded.webcams && recorded.clips_asked).then(|| {
        machines
            .iter()
            .filter(|row| row.hub == Some(true) && !kept(row))
            .count()
    });
    let machines: Vec<Machine> = machines
        .into_iter()
        .map(|row| Machine {
            full: full_feeds(
                warm_ids.contains(&row.user_id),
                screens_on,
                recorded,
                kept(&row),
            ),
            secret_hash: row.secret_hash,
            user_id: row.user_id,
        })
        .collect();
    note_ordered(host, contest_id, &machines)?;
    let version = keep_version(host, contest_id, &warm, &machines, &clips)?;
    Ok(WarmSet {
        version,
        on: true,
        teams: warm,
        machines,
        clips,
        unkept,
    })
}

fn json_text(value: &impl Serialize) -> Result<String, SdkError> {
    serde_json::to_string(value).map_err(|e| SdkError::Other(format!("the warm set: {e}")))
}

/// Notes, per team and feed, since when it has been ordered full: kept
/// while it stays full, cleared once it is not, or once the set orders no
/// machine of the team's.
fn note_ordered(host: &Host, contest_id: i32, machines: &[Machine]) -> Result<(), SdkError> {
    let orders: Vec<Value> = machines
        .iter()
        .map(|m| serde_json::json!({ "u": m.user_id, "cam": m.full.cam, "screen": m.full.screen }))
        .collect();
    let orders = json_text(&orders)?;
    host.db.execute_with_args(
        "INSERT INTO studio_warm_full (contest_id, user_id, cam_since, screen_since) \
         SELECT $1, (m->>'u')::int, \
                CASE WHEN (m->>'cam')::boolean THEN now() END, \
                CASE WHEN (m->>'screen')::boolean THEN now() END \
         FROM jsonb_array_elements($2::jsonb) AS m \
         ORDER BY 2 \
         ON CONFLICT (contest_id, user_id) DO UPDATE SET \
           cam_since = CASE WHEN EXCLUDED.cam_since IS NULL THEN NULL \
                            ELSE COALESCE(studio_warm_full.cam_since, EXCLUDED.cam_since) END, \
           screen_since = CASE WHEN EXCLUDED.screen_since IS NULL THEN NULL \
                               ELSE COALESCE(studio_warm_full.screen_since, EXCLUDED.screen_since) END",
        &[Value::from(contest_id), Value::from(orders.as_str())],
    )?;
    host.db.execute_with_args(
        "DELETE FROM studio_warm_full WHERE contest_id = $1 AND user_id IN ( \
           SELECT user_id FROM studio_warm_full WHERE contest_id = $1 \
             AND user_id NOT IN (SELECT (m->>'u')::int FROM jsonb_array_elements($2::jsonb) AS m) \
           ORDER BY user_id FOR UPDATE)",
        &[Value::from(contest_id), Value::from(orders)],
    )?;
    Ok(())
}

/// How long each team's feeds have been ordered full, in seconds; a feed
/// not ordered full has none. A team missing from the map has no machine
/// the set orders.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct OrderedFor {
    pub cam: Option<f64>,
    pub screen: Option<f64>,
}

#[derive(Deserialize)]
struct OrderedRow {
    user_id: i32,
    cam_secs: Option<f64>,
    screen_secs: Option<f64>,
}

/// Since when contest `contest_id`'s feeds have been ordered full, as of
/// the last [`refresh`].
pub fn ordered_full(host: &Host, contest_id: i32) -> Result<BTreeMap<i32, OrderedFor>, SdkError> {
    let rows: Vec<OrderedRow> = host.db.query_with_args(
        "SELECT user_id, \
                extract(epoch FROM now() - cam_since)::float8 AS cam_secs, \
                extract(epoch FROM now() - screen_since)::float8 AS screen_secs \
         FROM studio_warm_full WHERE contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    Ok(rows
        .into_iter()
        .map(|row| {
            (
                row.user_id,
                OrderedFor {
                    cam: row.cam_secs,
                    screen: row.screen_secs,
                },
            )
        })
        .collect())
}

/// The warm teams as of the last [`refresh`].
pub fn last_teams(host: &Host, contest_id: i32) -> Result<Vec<WarmTeam>, SdkError> {
    #[derive(Deserialize)]
    struct TeamsRow {
        teams: Value,
    }
    let row: Option<TeamsRow> = host.db.query_one_with_args(
        "SELECT teams FROM studio_warm_state WHERE contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    match row {
        Some(row) => serde_json::from_value(row.teams)
            .map_err(|e| SdkError::Other(format!("the stored warm teams: {e}"))),
        None => Ok(Vec::new()),
    }
}

/// How often at most a change of the set is announced to the contest: no
/// more often than a console's debounced hover (300 ms), so one console's
/// stop on a tile is never held back, and several together send at most
/// four empty ticks a second.
pub const ANNOUNCE_EVERY_MS: i64 = 250;

/// The set's version: the one stored while the set is the same, else the
/// next. A change is announced to the contest at most once per
/// [`ANNOUNCE_EVERY_MS`]; one inside that window reaches the relay with its
/// next report, at most two seconds later.
fn keep_version(
    host: &Host,
    contest_id: i32,
    warm: &[WarmTeam],
    machines: &[Machine],
    clips: &[Clip],
) -> Result<i64, SdkError> {
    let digest = digest(&json_text(&(warm, machines, clips))?);
    let teams = json_text(&warm)?;
    let changed = host.db.execute_with_args(
        "INSERT INTO studio_warm_state (contest_id, version, digest, teams) \
         VALUES ($1, 1, $2, $3::jsonb) \
         ON CONFLICT (contest_id) DO UPDATE \
           SET version = studio_warm_state.version + 1, digest = EXCLUDED.digest, \
               teams = EXCLUDED.teams \
           WHERE studio_warm_state.digest <> EXCLUDED.digest",
        &[
            Value::from(contest_id),
            Value::from(digest),
            Value::from(teams),
        ],
    )?;
    let row: StateRow = host
        .db
        .query_one_with_args(
            "SELECT version FROM studio_warm_state WHERE contest_id = $1",
            &[Value::from(contest_id)],
        )?
        .ok_or_else(|| SdkError::Other("the warm set's version is missing".into()))?;
    if changed > 0 {
        let due = host.db.execute_with_args(
            "UPDATE studio_warm_state SET announced_at = now() \
             WHERE contest_id = $1 AND (announced_at IS NULL \
               OR announced_at < now() - make_interval(secs => $2::float8))",
            &[
                Value::from(contest_id),
                Value::from(ANNOUNCE_EVERY_MS as f64 / 1000.0),
            ],
        )?;
        if due > 0
            && let Err(error) = host.live.publish(contest_id, TOPIC, LiveAudience::Contest)
        {
            let _ = host
                .log
                .info(&format!("Could not announce the warm feeds: {error}"));
        }
    }
    Ok(row.version)
}

/// A short fingerprint of the set's text, so the stored state stays small:
/// 64-bit FNV-1a, which needs to tell one set from the next, not resist
/// anyone.
fn digest(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// The reasons that hold now with `show` on air, and whether screens may go
/// on air by the director's last word (or staff's).
fn reasons(
    host: &Host,
    contest_id: i32,
    teams: &HashSet<i32>,
    show: &Show,
) -> Result<(Reasons, bool), SdkError> {
    let mut reasons = Reasons {
        program: shot_teams(&show.program, teams),
        preview: shot_teams(&show.preview, teams),
        ..Reasons::default()
    };
    let plan = crate::venues::read(host, contest_id)?.plan;
    for screen in crate::venues::screens(host, contest_id)? {
        if screen.name.is_none() {
            continue;
        }
        if let Item::Shot { shot } = plan.resolve(screen.group.as_deref(), screen.item.as_ref()) {
            for team in shot_teams(&shot, teams) {
                if !reasons.venue.contains(&team) {
                    reasons.venue.push(team);
                }
            }
        }
    }
    let row: Option<SuggestionRow> = host.db.query_one_with_args(
        &format!(
            "SELECT s.list, s.screens, s.top, \
                    s.received_at > now() - make_interval(secs => $2::float8 / 1000) AS fresh, \
                    ({}) / 1000.0 AS contest_seconds \
             FROM studio_suggestion s JOIN contest c ON c.id = s.contest_id \
             WHERE s.contest_id = $1",
            broccoli_server_sdk::contest::elapsed_ms_sql("c", "now()")
        ),
        &[
            Value::from(contest_id),
            Value::from(suggestions::STALE_MS as f64),
        ],
    )?;
    let mut screens_on = true;
    if let Some(row) = row.filter(|row| row.fresh) {
        let list = suggestions::parse_list(row.list)?;
        reasons.auto = auto_teams(&list, row.contest_seconds.unwrap_or(0.0).floor() as i64);
        let top: Vec<i32> = row
            .top
            .map(serde_json::from_value)
            .transpose()
            .map_err(|e| SdkError::Other(format!("the stored top of the board: {e}")))?
            .unwrap_or_default();
        reasons.top = top
            .into_iter()
            .filter(|t| teams.contains(t))
            .take(TOP)
            .collect();
        screens_on = row.screens;
    }
    if crate::feeds::read(host, contest_id)?.screens_while_held {
        screens_on = true;
    }
    let intents: Vec<Intent> = host.db.query_with_args(
        "SELECT hovered, selected FROM studio_warm_intent WHERE contest_id = $1 \
           AND at > now() - make_interval(secs => $2::float8) ORDER BY at DESC",
        &[Value::from(contest_id), Value::from(LOOKING_FRESH_SECS)],
    )?;
    for intent in intents {
        if let Some(team) = intent.selected.filter(|t| teams.contains(t))
            && !reasons.selected.contains(&team)
        {
            reasons.selected.push(team);
        }
        if let Some(team) = intent.hovered.filter(|t| teams.contains(t))
            && !reasons.hovered.contains(&team)
        {
            reasons.hovered.push(team);
        }
    }
    Ok((reasons, screens_on))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reasons() -> Reasons {
        Reasons::default()
    }

    #[test]
    fn each_team_is_warm_once_under_its_strongest_reason() {
        let r = Reasons {
            program: vec![1],
            preview: vec![2, 1],
            auto: vec![3, 2],
            hovered: vec![3, 4],
            ..reasons()
        };
        let warm = warm_teams(&r, &BTreeMap::new(), 0);
        assert_eq!(
            warm,
            vec![
                WarmTeam {
                    user_id: 1,
                    why: Why::Program
                },
                WarmTeam {
                    user_id: 2,
                    why: Why::Preview
                },
                WarmTeam {
                    user_id: 3,
                    why: Why::Auto
                },
                WarmTeam {
                    user_id: 4,
                    why: Why::Hovered
                },
            ]
        );
    }

    #[test]
    fn a_team_lingers_for_thirty_seconds_after_its_last_reason() {
        let last = BTreeMap::from([(7, 1_000), (8, 0)]);
        let at = |now| warm_teams(&reasons(), &last, now);
        assert_eq!(at(29_999).len(), 2);
        assert_eq!(
            at(30_000),
            vec![WarmTeam {
                user_id: 7,
                why: Why::Lingering
            }]
        );
        assert!(at(31_000).is_empty());
    }

    #[test]
    fn lingering_teams_go_newest_first() {
        let last = BTreeMap::from([(1, 100), (2, 300), (3, 200)]);
        let ids: Vec<i32> = warm_teams(&reasons(), &last, 400)
            .iter()
            .map(|t| t.user_id)
            .collect();
        assert_eq!(ids, vec![2, 3, 1]);
    }

    #[test]
    fn past_the_ceiling_the_weakest_reasons_go_first() {
        let r = Reasons {
            program: vec![1],
            preview: vec![2],
            top: (100..110).collect(),
            hovered: (200..240).collect(),
            ..reasons()
        };
        let last: BTreeMap<i32, i64> = (300..320).map(|t| (t, 0)).collect();
        let warm = warm_teams(&r, &last, 1_000);
        assert_eq!(warm.len(), CEILING);
        assert_eq!(warm[0].why, Why::Program);
        assert_eq!(warm[1].why, Why::Preview);
        assert!(warm[2..12].iter().all(|t| t.why == Why::Top));
        // The hovers fill what is left; nothing lingers.
        assert!(warm[12..].iter().all(|t| t.why == Why::Hovered));
        assert!(!warm.iter().any(|t| t.why == Why::Lingering));
    }

    #[test]
    fn a_sweep_of_the_wall_never_pushes_out_program_or_preview() {
        let r = Reasons {
            program: (1..=8).collect(),
            preview: (11..=18).collect(),
            hovered: (100..300).collect(),
            ..reasons()
        };
        let warm = warm_teams(&r, &BTreeMap::new(), 0);
        assert_eq!(warm.len(), CEILING);
        assert_eq!(warm.iter().filter(|t| t.why == Why::Program).count(), 8);
        assert_eq!(warm.iter().filter(|t| t.why == Why::Preview).count(), 8);
    }

    fn rec(webcams: bool, screens: bool) -> Recorded {
        Recorded {
            webcams,
            screens,
            replays_only: false,
            clips_asked: false,
        }
    }

    #[test]
    fn teams_are_marked_in_one_order_whatever_named_them() {
        let r = Reasons {
            program: vec![9],
            preview: vec![2, 9],
            hovered: vec![7, 4],
            ..Reasons::default()
        };
        assert_eq!(r.named().into_iter().collect::<Vec<_>>(), [2, 4, 7, 9]);
    }

    #[test]
    fn a_cold_team_sends_only_what_is_recorded() {
        assert_eq!(
            full_feeds(false, true, rec(false, false), false),
            Full::default()
        );
        assert_eq!(
            full_feeds(false, false, rec(true, true), false),
            Full {
                cam: true,
                screen: true
            }
        );
        // Webcams recorded for replays alone cool where the machine keeps
        // its own; those kept for staff to watch never do.
        for (replays_only, kept, cam) in [
            (true, false, true),
            (true, true, false),
            (false, true, true),
        ] {
            let recorded = Recorded {
                replays_only,
                ..rec(true, false)
            };
            let full = full_feeds(false, true, recorded, kept);
            assert_eq!(full, Full { cam, screen: false }, "{recorded:?} {kept}");
        }
    }

    #[test]
    fn a_clip_is_wanted_while_its_replay_is_offered_readied_or_on_air() {
        let replay = |team: i64, at: i64| {
            let mut shot = Shot {
                scene: show::REPLAY.into(),
                params: Default::default(),
            };
            shot.params.insert("team".into(), json!(team));
            shot.params.insert("verdict_at_ms".into(), json!(at));
            shot
        };
        let mut show = Show::default();
        assert!(clips(&show, 0).is_empty());
        show.aired = Some(show::Aired {
            team: 7,
            verdict_at_ms: 10_000,
            why: serde_json::from_value(json!({ "key": "first-solve", "team": 7, "problem": "C" }))
                .unwrap(),
            at_ms: 12_000,
        });
        let wanted = Clip {
            user_id: 7,
            verdict_at_ms: 10_000,
            from_ms: 7_000,
            to_ms: 17_000,
        };
        assert_eq!(clips(&show, 12_000), vec![wanted]);
        assert!(clips(&show, 10_001 + show::REPLAY_OFFER_MS).is_empty());
        // Readied, it is wanted for as long as it stays in preview.
        show.preview = replay(7, 10_000);
        assert_eq!(clips(&show, 12_000), vec![wanted], "once");
        assert_eq!(clips(&show, 10_000_000), vec![wanted]);
        show.program = replay(8, 5_000);
        let ids: Vec<i32> = clips(&show, 12_000).iter().map(|c| c.user_id).collect();
        assert_eq!(ids, vec![8, 7]);
    }

    #[test]
    fn a_warm_team_sends_its_screen_only_while_screens_may_go_on_air() {
        let off = rec(false, false);
        assert_eq!(
            full_feeds(true, true, off, false),
            Full {
                cam: true,
                screen: true
            }
        );
        assert_eq!(
            full_feeds(true, false, off, false),
            Full {
                cam: true,
                screen: false
            }
        );
    }

    fn shot(scene: &str, params: Value) -> Shot {
        Shot {
            scene: scene.into(),
            params: params.as_object().cloned().unwrap(),
        }
    }

    #[test]
    fn a_shot_warms_the_teams_whose_live_feeds_it_plays() {
        let teams: HashSet<i32> = [5, 6, 7].into_iter().collect();
        assert_eq!(shot_teams(&shot("team", json!({"team": 6})), &teams), [6]);
        assert_eq!(shot_teams(&shot("team", json!({"team": "6"})), &teams), [6]);
        assert_eq!(
            shot_teams(&shot("split", json!({"teams": [7, "5", 7, 99]})), &teams),
            [7, 5]
        );
    }

    #[test]
    fn next_is_autos_cut_while_it_drives_else_preview_and_never_what_is_on_air() {
        let team = |id: i32| shot("team", json!({ "team": id }));
        let auto = |id: i32| NextFeeds::of(&team(id));
        let next = |show: &Show, auto_next: Option<NextFeeds>| {
            next_feeds(show, auto_next.as_ref()).map(|next| next.teams)
        };
        let mut show = Show {
            program: team(5),
            preview: team(6),
            ..Show::default()
        };
        assert_eq!(next(&show, auto(7)), Some(vec![6]), "Auto is off");
        show.auto.driver = Some(show::Driver {
            by: "dana".into(),
            on_at_ms: 0,
        });
        assert_eq!(next(&show, auto(7)), Some(vec![7]));
        assert_eq!(next(&show, None), Some(vec![6]), "Auto waits");
        assert_eq!(next(&show, auto(5)), Some(vec![6]), "Auto's cut is on air");
        show.held = true;
        assert_eq!(next(&show, auto(7)), Some(vec![6]), "the show is held");
        show.held = false;
        show.auto.paused = true;
        assert_eq!(next(&show, auto(7)), Some(vec![6]), "the shot is pinned");
        // A take leaves its shot in preview too.
        show.preview = team(5);
        assert_eq!(next(&show, auto(7)), None);
        // The same team seen another way is another cut.
        show.preview = shot("team", json!({ "team": 5, "view": "cam" }));
        assert_eq!(next(&show, auto(7)), Some(vec![5]));
    }

    #[test]
    fn a_shot_is_told_by_its_feeds_and_nothing_typed_into_it() {
        let told = |scene: &str, params: Value| {
            serde_json::to_value(NextFeeds::of(&shot(scene, params))).unwrap()
        };
        assert_eq!(
            told(
                "team",
                json!({ "team": "6", "view": "cam", "note": "gold" })
            ),
            json!({ "scene": "team", "teams": [6], "view": "cam" })
        );
        assert_eq!(
            told("split", json!({ "teams": [7, 5, 7], "view": "both" })),
            json!({ "scene": "split", "teams": [7, 5], "view": "both" })
        );
        for view in [
            json!("gold"),
            json!("screen"),
            json!(7),
            json!(["cam"]),
            Value::Null,
        ] {
            assert_eq!(
                told("split", json!({ "teams": [7], "view": view })),
                json!({ "scene": "split", "teams": [7] }),
                "{view}"
            );
        }
        assert_eq!(
            told("split", json!({ "teams": [1, 2, 3, 4, 5, 6, 7, 8, 9] }))["teams"],
            json!([1, 2, 3, 4, 5, 6, 7, 8])
        );
        for (scene, params) in [
            ("board", json!({ "around": 6 })),
            ("replay", json!({ "team": 6 })),
            ("team", json!({})),
            ("split", json!({ "teams": [6], "rotate": 4 })),
        ] {
            assert_eq!(told(scene, params), Value::Null, "{scene}");
        }
    }

    #[test]
    fn no_other_number_in_any_scene_warms_a_team() {
        // Every scene the show draws, with every param it reads set to a
        // number that is also a team id.
        let teams: HashSet<i32> = [2, 7, 8].into_iter().collect();
        let seven = json!({
            "notice": "7", "page": 7, "around": 7, "view": "cam", "rotate": 8,
            "problem": "7", "reason": "7", "note": "7", "name": "7", "role": "7",
            "text": "7", "slate": 7, "version": 2, "verdict_at_ms": 7,
            "chat": [{"text": "7"}], "minutes": 7, "days": 7,
        });
        for scene in [
            "blank",
            "board",
            "stats",
            "first-solve",
            "paused",
            "lower-third",
            "hold",
            "ceremony",
            "slate",
            "replay",
        ] {
            let mut params = seven.clone();
            params["team"] = json!(7);
            params["teams"] = json!([7, 8]);
            assert!(
                shot_teams(&shot(scene, params), &teams).is_empty(),
                "{scene}"
            );
        }
        // A team shot or a split reads only its own keys; a rotating split
        // names no team.
        assert!(shot_teams(&shot("team", seven.clone()), &teams).is_empty());
        assert!(shot_teams(&shot("split", seven), &teams).is_empty());
    }
}
