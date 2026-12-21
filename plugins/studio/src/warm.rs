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

use std::collections::{BTreeMap, HashSet};

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;
use broccoli_server_sdk::types::host_io::LiveAudience;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::recording::{self, Mode};
use crate::show::Shot;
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

/// How many of Auto's list warm their team: as many as a reader is served.
pub const AUTO_WARM: usize = broccoli_studio_engine::SERVED;

/// The live topic a change of the warm set announces to the contest:
/// `studio.warm`. It goes to the whole contest, since the relay hears the
/// contest's stream with its broadcast key; it is announced only when the
/// set changes, not on every hover.
pub const TOPIC: &str = "warm";

/// Why a team is warm, from kept longest to dropped first past the ceiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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
}

/// A warm team and its strongest reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
    pub mode: Mode,
    pub webcams: bool,
    pub screens: bool,
}

/// The feeds a machine sends at full rate: a warm team's webcam, and its
/// screen while screens may go on air; and whatever the relay records now.
/// In Replays mode a machine that keeps its own buffer
/// (`buffers`) sends the clip when a replay asks, so its webcam need not
/// be full for the relay to record.
pub fn full_feeds(warm: bool, screens_on: bool, recorded: Recorded, buffers: bool) -> Full {
    let cam_recorded = recorded.webcams && !(recorded.mode == Mode::Replays && buffers);
    Full {
        cam: warm || cam_recorded,
        screen: (warm && screens_on) || recorded.screens,
    }
}

/// Every team `value` names among `teams`, in the order it names them: a
/// shot's params, or any part of them, read the way the capture agent's
/// orders read them, so a scene that shows several teams warms each.
pub fn teams_named(value: &Value, teams: &HashSet<i32>, out: &mut Vec<i32>) {
    match value {
        Value::Number(n) => {
            if let Some(id) = n.as_i64().and_then(|id| i32::try_from(id).ok())
                && teams.contains(&id)
                && !out.contains(&id)
            {
                out.push(id);
            }
        }
        Value::String(s) => {
            if let Ok(id) = s.parse::<i32>()
                && teams.contains(&id)
                && !out.contains(&id)
            {
                out.push(id);
            }
        }
        Value::Array(items) => {
            for item in items {
                teams_named(item, teams, out);
            }
        }
        Value::Object(map) => {
            for item in map.values() {
                teams_named(item, teams, out);
            }
        }
        _ => {}
    }
}

fn shot_teams(shot: &Shot, teams: &HashSet<i32>) -> Vec<i32> {
    let mut out = Vec::new();
    for value in shot.params.values() {
        teams_named(value, teams, &mut out);
    }
    out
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
    /// Grows by one whenever `teams` or `machines` change.
    pub version: i64,
    /// On-demand is on for the contest: off, every machine sends everything.
    pub on: bool,
    pub teams: Vec<WarmTeam>,
    /// Every assigned machine that may publish, with what it sends full.
    pub machines: Vec<Machine>,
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
    buffers: bool,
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

/// Records what console `viewer` hovers and selects on its feed wall now.
pub fn look(
    host: &Host,
    contest_id: i32,
    viewer: &str,
    hovered: Option<i32>,
    selected: Option<i32>,
) -> Result<(), SdkError> {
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
    Ok(())
}

/// Contest `contest_id`'s warm set as of now: read from the show, the
/// venue, the director's last post, the consoles' word and the recording,
/// with each team that has a reason now marked so it lingers. Announces
/// `studio.warm` when the set changed since the last read.
pub fn refresh(host: &Host, contest_id: i32) -> Result<WarmSet, SdkError> {
    let on = is_on(host, contest_id)?;
    let roster = suggestions::contest_roster(host, contest_id)?;
    let teams: HashSet<i32> = roster.teams.iter().copied().collect();
    let machines: Vec<MachineRow> = host.db.query_with_args(
        &format!(
            "SELECT a.secret_hash, a.user_id, \
                    COALESCE((a.report->>'buffer')::boolean, false) AS buffers \
             FROM studio_capture_agent a \
             LEFT JOIN studio_capture c ON c.contest_id = a.contest_id \
             WHERE a.contest_id = $1 AND a.user_id IS NOT NULL \
               AND NOT a.stopped AND NOT COALESCE(c.paused, false) AND NOT {} \
             ORDER BY a.id",
            crate::capture::held_sql()
        ),
        &[Value::from(contest_id)],
    )?;
    let (reasons, screens_on, now_ms) = if on {
        reasons(host, contest_id, &teams)?
    } else {
        (Reasons::default(), true, 0)
    };
    let last: BTreeMap<i32, i64> = if on {
        // Every team with a reason now is marked, so it lingers once the
        // reason ends; marks past the linger are dropped.
        let marked: Vec<i32> = reasons
            .by_why()
            .iter()
            .flat_map(|(_, teams)| teams.iter().copied())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        host.db.execute_with_args(
            "INSERT INTO studio_warm (contest_id, user_id, last_at) \
             SELECT $1, t::int, now() FROM jsonb_array_elements_text($2::jsonb) AS j(t) \
             ON CONFLICT (contest_id, user_id) DO UPDATE SET last_at = now()",
            &[
                Value::from(contest_id),
                Value::from(
                    serde_json::to_string(&marked)
                        .map_err(|e| SdkError::Other(format!("the warm teams: {e}")))?,
                ),
            ],
        )?;
        host.db.execute_with_args(
            "DELETE FROM studio_warm WHERE contest_id = $1 \
               AND last_at < now() - make_interval(secs => $2::float8)",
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
        rows.into_iter()
            .map(|row| (row.user_id, row.last_ms))
            .collect()
    } else {
        BTreeMap::new()
    };
    let warm = if on {
        warm_teams(&reasons, &last, now_ms)
    } else {
        Vec::new()
    };
    let recorded = recording::recorded_now(host, contest_id)?;
    let warm_ids: HashSet<i32> = warm.iter().map(|team| team.user_id).collect();
    let machines: Vec<Machine> = machines
        .into_iter()
        .map(|row| Machine {
            full: if on {
                full_feeds(
                    warm_ids.contains(&row.user_id),
                    screens_on,
                    recorded,
                    row.buffers,
                )
            } else {
                Full {
                    cam: true,
                    screen: true,
                }
            },
            secret_hash: row.secret_hash,
            user_id: row.user_id,
        })
        .collect();
    let digest = serde_json::to_string(&(on, &warm, &machines))
        .map_err(|e| SdkError::Other(format!("the warm set: {e}")))?;
    let version = keep_version(host, contest_id, &digest)?;
    Ok(WarmSet {
        version,
        on,
        teams: warm,
        machines,
    })
}

/// The set's version: the one stored while `digest` matches, else the next,
/// announced to the contest.
fn keep_version(host: &Host, contest_id: i32, digest: &str) -> Result<i64, SdkError> {
    let changed = host.db.execute_with_args(
        "INSERT INTO studio_warm_state (contest_id, version, digest) VALUES ($1, 1, $2) \
         ON CONFLICT (contest_id) DO UPDATE \
           SET version = studio_warm_state.version + 1, digest = EXCLUDED.digest \
           WHERE studio_warm_state.digest <> EXCLUDED.digest",
        &[Value::from(contest_id), Value::from(digest)],
    )?;
    let row: StateRow = host
        .db
        .query_one_with_args(
            "SELECT version FROM studio_warm_state WHERE contest_id = $1",
            &[Value::from(contest_id)],
        )?
        .ok_or_else(|| SdkError::Other("the warm set's version is missing".into()))?;
    if changed > 0
        && let Err(error) = host.live.publish(contest_id, TOPIC, LiveAudience::Contest)
    {
        let _ = host
            .log
            .info(&format!("Could not announce the warm feeds: {error}"));
    }
    Ok(row.version)
}

/// The reasons that hold now, whether screens may go on air by the
/// director's last word (or staff's), and the server's clock.
fn reasons(
    host: &Host,
    contest_id: i32,
    teams: &HashSet<i32>,
) -> Result<(Reasons, bool, i64), SdkError> {
    let (stored, _) = crate::store::read(host, contest_id)?;
    let now_ms = stored.now_ms;
    let mut reasons = Reasons {
        program: shot_teams(&stored.show.program, teams),
        preview: shot_teams(&stored.show.preview, teams),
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
    Ok((reasons, screens_on, now_ms))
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

    fn rec(mode: Mode, webcams: bool, screens: bool) -> Recorded {
        Recorded {
            mode,
            webcams,
            screens,
        }
    }

    #[test]
    fn a_cold_team_sends_only_what_is_recorded() {
        let off = rec(Mode::Off, false, false);
        assert_eq!(full_feeds(false, true, off, false), Full::default());
        let both = rec(Mode::Both, true, true);
        assert_eq!(
            full_feeds(false, false, both, true),
            Full {
                cam: true,
                screen: true
            }
        );
    }

    #[test]
    fn replays_keep_a_webcam_full_only_on_a_machine_without_its_own_buffer() {
        let replays = rec(Mode::Replays, true, false);
        assert!(full_feeds(false, true, replays, false).cam);
        assert!(!full_feeds(false, true, replays, true).cam);
        // Outside the recording window nothing is recorded.
        assert!(!full_feeds(false, true, rec(Mode::Replays, false, false), false).cam);
    }

    #[test]
    fn a_warm_team_sends_its_screen_only_while_screens_may_go_on_air() {
        let off = rec(Mode::Off, false, false);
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

    #[test]
    fn a_shot_warms_every_team_it_names() {
        let teams: HashSet<i32> = [5, 6, 7].into_iter().collect();
        let mut out = Vec::new();
        teams_named(
            &json!({"teams": [7, "5"], "team": 6, "page": 2, "other": 99}),
            &teams,
            &mut out,
        );
        out.sort();
        assert_eq!(out, vec![5, 6, 7]);
    }
}
