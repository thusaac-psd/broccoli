//! The balloon queue of a contest, read from the host's tables and this
//! plugin's own, and the moves runners make on it.
//!
//! A contestant earns a balloon for a problem with their first accepted
//! submission to it during the contest. Nothing records that a balloon was
//! earned: [`solves`] reads it from the contest's accepted submissions every
//! time, so a rejudge that takes a solve away or gives one moves the queue at
//! once. Only what runners did is stored (`balloon`), and a stored balloon
//! whose solve no longer stands is shown as revoked, for a runner to fetch
//! back.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;
use broccoli_server_sdk::prelude::Params;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use std::collections::HashMap;

use broccoli_server_sdk::contest::{
    ContestTime, ContestTimeRow, contest_time_sql, instant_ms_sql, participant_elapsed_ms_sql,
    participant_times, standing_result,
};
use broccoli_server_sdk::types::ParticipantTime;

/// When a solve earns a balloon and when it is held, on a contestant's own
/// clock as of the database's now: solves from their start until their end
/// (their extra time included, moved by every pause after their start, the
/// contest's and their own) count, and ones from `hold_from_ms` on are held
/// until the contest closes for its last contestant. [`solves`] reads one per
/// contestant timed apart and one for everyone else ([`Windows`]) as `$2`, so
/// a pause moves the queue with the contest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Window {
    pub from_ms: i64,
    pub until_ms: i64,
    /// `None` when nothing is held: no hold window, or the contest is over.
    pub hold_from_ms: Option<i64>,
}

impl Window {
    /// The window at `time` of a contestant with their own time `own`,
    /// holding solves from when their clock reaches `hold_opens_ms`, a
    /// contest time ([`ContestRow::hold_opens_ms`]): extra time is held too.
    /// The hold ends with the contest's close, or stands past it when
    /// `past_close`: as a board that keeps its freeze until a reveal.
    pub fn of(
        time: &ContestTime,
        own: &ParticipantTime,
        hold_opens_ms: Option<i64>,
        past_close: bool,
    ) -> Self {
        let theirs = time.for_participant(own);
        Window {
            from_ms: theirs.clock.start_ms,
            until_ms: theirs.clock.end_at_ms(time.now_ms),
            hold_from_ms: hold_opens_ms
                .map(|at| theirs.wall_ms(at))
                .filter(|_| past_close || time.now_ms < time.closes_at_ms()),
        }
    }
}

/// The [`Window`] of everyone on the contest's clock and of each contestant
/// timed apart from it, and the contest time every contestant's own clock has
/// passed (`ContestTime::settled_elapsed_ms`), as the JSON object [`solves`]
/// reads: `{"settled_ms": .., "default": {..}, "windows": {..}}`, the
/// windows keyed by user id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Windows {
    settled_ms: i64,
    default: Window,
    by_user: Vec<(i32, Window)>,
}

impl Windows {
    /// The [`Window::of`] everyone, those in `own_times` on their own clock.
    pub fn of(
        time: &ContestTime,
        own_times: &HashMap<i32, ParticipantTime>,
        hold_opens_ms: Option<i64>,
        past_close: bool,
    ) -> Self {
        let window = |own: &ParticipantTime| Window::of(time, own, hold_opens_ms, past_close);
        let mut by_user: Vec<(i32, Window)> = own_times
            .iter()
            .map(|(user_id, own)| (*user_id, window(own)))
            .collect();
        by_user.sort_by_key(|(user_id, _)| *user_id);
        Windows {
            settled_ms: time.settled_elapsed_ms(),
            default: window(&ParticipantTime::default()),
            by_user,
        }
    }

    pub(crate) fn json(&self) -> Value {
        let windows: serde_json::Map<String, Value> = self
            .by_user
            .iter()
            .map(|(user_id, w)| {
                (
                    user_id.to_string(),
                    serde_json::to_value(w).unwrap_or(Value::Null),
                )
            })
            .collect();
        serde_json::json!({
            "settled_ms": self.settled_ms,
            "default": serde_json::to_value(self.default).unwrap_or(Value::Null),
            "windows": windows,
        })
    }
}

/// The solves of contest `$1` that earn a balloon, as relation `eligible`
/// (`user_id`, `problem_id`, `submission_id`, `solved_at`, `held`), and the
/// first solve of each problem as `firsts`, behind relation `c` (the contest).
/// `$2` is the contest's [`Windows`] as JSON, read by each contestant's user
/// id, or its default for everyone timed as the contest.
///
/// A solve counts when the contestant is enrolled and not disqualified (as on
/// a scoreboard, their solves count for nothing), their account is active, the
/// problem is still in the contest, and the submission was made between
/// their start and their end, both on their own clock. It is held when it
/// was made from their window's `hold_from_ms` on. The first solve of a
/// problem is the earliest on contestants' own clocks, ties broken by
/// submission id, among the solves that count, and only once every
/// contestant's clock has passed it (`settled_ms`) and no other contestant's
/// submission made as early is still being judged: a later starter could
/// still solve earlier on their own clock, that submission may turn out the
/// first, and a first-solve balloon that went out cannot come back. Only a standing result
/// counts: one the host may still change (in flight, or a system error a
/// retry may take back) earns nothing yet.
pub fn solves() -> String {
    solves_where("")
}

/// [`solves`], of only the submissions `extra` (an SQL condition on `s`,
/// starting with `AND`) also admits: a read about a few teams reads only
/// their submissions.
fn solves_where(extra: &str) -> String {
    let standing = standing_result("s");
    let made = instant_ms_sql("s.created_at");
    let solved = instant_ms_sql("so.solved_at");
    let elapsed = participant_elapsed_ms_sql("c", "cu", "s.created_at");
    format!(
        "\
c AS (SELECT * FROM contest WHERE id = $1), \
solves AS ( \
  SELECT DISTINCT ON (s.user_id, s.problem_id) \
         s.user_id, s.problem_id, s.id AS submission_id, s.created_at AS solved_at, \
         {elapsed} AS solved_elapsed_ms, w.win \
  FROM submission s \
  CROSS JOIN c \
  JOIN contest_user cu ON cu.contest_id = c.id AND cu.user_id = s.user_id \
    AND cu.disqualified_at IS NULL \
  CROSS JOIN LATERAL (SELECT COALESCE($2::jsonb -> 'windows' -> cu.user_id::text, \
                                      $2::jsonb -> 'default') AS win) w \
  WHERE s.contest_id = c.id AND s.verdict = 'Accepted' AND {standing} {extra} \
    AND {made} >= (w.win->>'from_ms')::bigint \
    AND {made} < (w.win->>'until_ms')::bigint \
  ORDER BY s.user_id, s.problem_id, s.created_at, s.id \
), \
eligible AS ( \
  SELECT so.user_id, so.problem_id, so.submission_id, so.solved_at, so.solved_elapsed_ms, \
         COALESCE({solved} >= (so.win->>'hold_from_ms')::bigint, false) AS held \
  FROM solves so \
  CROSS JOIN c \
  JOIN \"user\" u ON u.id = so.user_id AND u.deleted_at IS NULL \
  JOIN contest_problem cp ON cp.contest_id = c.id AND cp.problem_id = so.problem_id \
), \
firsts AS ( \
  SELECT f.problem_id, f.user_id FROM ( \
    SELECT DISTINCT ON (problem_id) problem_id, user_id, solved_elapsed_ms FROM eligible \
    WHERE solved_elapsed_ms <= ($2::jsonb->>'settled_ms')::float8 \
    ORDER BY problem_id, solved_elapsed_ms, submission_id \
  ) f \
  WHERE NOT EXISTS ( \
    SELECT 1 FROM submission s \
    CROSS JOIN c \
    JOIN contest_user cu ON cu.contest_id = c.id AND cu.user_id = s.user_id \
      AND cu.disqualified_at IS NULL \
    WHERE s.contest_id = c.id AND s.problem_id = f.problem_id \
      AND s.user_id <> f.user_id AND NOT ({standing}) \
      AND {elapsed} <= f.solved_elapsed_ms) \
)"
    )
}

/// The most balloons one move names: more than a runner carries, fewer than
/// a statement minds.
pub const MAX_ITEMS: usize = 200;

/// One balloon: a contestant and a problem. Ordered by contestant, then
/// problem: the order every move locks its balloons in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Item {
    pub user_id: i32,
    pub problem_id: i32,
}

/// `items` as the JSON array `jsonb_to_recordset` reads.
fn items_json(items: &[Item]) -> Value {
    serde_json::to_value(items).unwrap_or(Value::Array(Vec::new()))
}

/// The contest the routes act on, with its clock and the database's now,
/// which every node agrees on.
#[derive(Debug, Clone)]
pub struct ContestRow {
    pub id: i32,
    pub title: String,
    pub time: ContestTime,
    /// The own time of every contestant timed apart from the contest, by
    /// user id: empty while everyone is on its clock.
    pub own_times: HashMap<i32, ParticipantTime>,
    /// The contest time at which the hold opened, recorded while it was open
    /// ([`record_hold`]); `None` when it has not, or was recorded for another
    /// start.
    pub hold_opened_ms: Option<i64>,
}

impl ContestRow {
    /// The database's now, epoch seconds.
    pub fn now(&self) -> f64 {
        self.time.now_ms as f64 / 1000.0
    }

    /// The contest time at which the hold of the last `hold_minutes` minutes
    /// opens, `None` without one. A hold that has opened never opens later:
    /// an end moved later, or a shorter hold, would let go of the balloons it
    /// held while the board still hides their solves. Only 0 ends it.
    pub fn hold_opens_ms(&self, hold_minutes: i32) -> Option<i64> {
        let opens = self.time.clock.duration_ms() - i64::from(hold_minutes) * 60_000;
        (hold_minutes > 0).then(|| self.hold_opened_ms.map_or(opens, |at| at.min(opens)))
    }

    /// What [`record_hold`] has to record: where the hold opened, once the
    /// contest is running inside it and no record of this start exists.
    pub fn hold_to_record(&self, hold_minutes: i32) -> Option<i64> {
        let opens = self.hold_opens_ms(hold_minutes)?.max(0);
        (self.hold_opened_ms.is_none() && self.time.now_elapsed_ms() >= opens).then_some(opens)
    }

    /// The contest's [`Windows`] holding the last `hold_minutes` minutes.
    pub fn windows(&self, hold_minutes: i32) -> Windows {
        self.windows_holding(hold_minutes, false)
    }

    /// The contest's [`Windows`] holding the last `hold_minutes` minutes,
    /// past its close too when `past_close`.
    pub fn windows_holding(&self, hold_minutes: i32, past_close: bool) -> Windows {
        Windows::of(
            &self.time,
            &self.own_times,
            self.hold_opens_ms(hold_minutes),
            past_close,
        )
    }
}

/// Records that the hold of `contest` opened at contest time `opened_ms`, for
/// [`ContestRow::hold_opens_ms`]. The first read of a runner's page, or the
/// first result, inside the hold records it. Of those that find it open at
/// once, the first one's record stands; one for another start (the contest
/// was rescheduled) is replaced. Written once a contest and start.
pub fn record_hold(host: &Host, contest: &ContestRow, opened_ms: i64) -> Result<(), SdkError> {
    host.db.execute_with_args(
        "INSERT INTO balloon_hold (contest_id, start_ms, opened_ms) VALUES ($1, $2, $3) \
         ON CONFLICT (contest_id) DO UPDATE \
           SET start_ms = EXCLUDED.start_ms, opened_ms = EXCLUDED.opened_ms \
           WHERE balloon_hold.start_ms <> EXCLUDED.start_ms",
        &[
            Value::from(contest.id),
            Value::from(contest.time.clock.start_ms),
            Value::from(opened_ms),
        ],
    )?;
    Ok(())
}

/// Forgets where the hold of contest `contest_id` opened. Saving a hold of 0
/// ends it, so a hold set again opens where its own minutes say: one opened
/// by mistake (300 minutes for 30) is corrected by 0, then the right number.
pub fn forget_hold(host: &Host, contest_id: i32) -> Result<(), SdkError> {
    host.db.execute_with_args(
        "DELETE FROM balloon_hold WHERE contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    Ok(())
}

/// The contest `contest_id`, its clock and its contestants' own times, in two
/// statements (the second reads only contestants timed apart).
pub fn contest(host: &Host, contest_id: i32) -> Result<Option<ContestRow>, SdkError> {
    let Some(mut contest) = contest_on_its_clock(host, contest_id)? else {
        return Ok(None);
    };
    contest.own_times = participant_times(host, contest_id)?;
    Ok(Some(contest))
}

/// [`contest`] without its contestants' own times, in one statement: enough to
/// tell whether its hold is open, which no contestant's own clock moves.
pub fn contest_on_its_clock(host: &Host, contest_id: i32) -> Result<Option<ContestRow>, SdkError> {
    #[derive(Deserialize)]
    struct Row {
        id: i32,
        title: String,
        #[serde(flatten)]
        time: ContestTimeRow,
        hold_start_ms: Option<i64>,
        hold_opened_ms: Option<i64>,
    }
    let mut p = Params::new();
    let id = p.bind(contest_id);
    let sql = format!(
        "SELECT c.id, c.title, t.*, h.start_ms AS hold_start_ms, h.opened_ms AS hold_opened_ms \
         FROM contest c CROSS JOIN ({}) t \
         LEFT JOIN balloon_hold h ON h.contest_id = c.id \
         WHERE c.id = {id} AND c.deleted_at IS NULL",
        contest_time_sql(&id)
    );
    let row: Option<Row> = host.db.query_one_with_args(&sql, &p.into_args())?;
    let Some(r) = row else {
        return Ok(None);
    };
    let time = r.time.time();
    Ok(Some(ContestRow {
        id: r.id,
        title: r.title,
        hold_opened_ms: r
            .hold_opened_ms
            .filter(|_| r.hold_start_ms == Some(time.clock.start_ms)),
        time,
        own_times: HashMap::new(),
    }))
}

/// A problem of the contest and its balloon.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ProblemRow {
    pub problem_id: i32,
    pub label: String,
    pub title: String,
    pub color: Option<String>,
    pub color_name: Option<String>,
}

pub fn problems(host: &Host, contest_id: i32) -> Result<Vec<ProblemRow>, SdkError> {
    let mut p = Params::new();
    let id = p.bind(contest_id);
    let sql = format!(
        "SELECT cp.problem_id, cp.label, pr.title, bc.color, bc.color_name \
         FROM contest_problem cp \
         JOIN problem pr ON pr.id = cp.problem_id \
         LEFT JOIN balloon_color bc ON bc.contest_id = cp.contest_id AND bc.problem_id = cp.problem_id \
         WHERE cp.contest_id = {id} \
         ORDER BY cp.position, cp.label"
    );
    host.db.query_with_args(&sql, &p.into_args())
}

/// Those of `ids` the contest no longer has, with no label: their titles and
/// colors, for balloons to fetch back.
pub fn removed_problems(
    host: &Host,
    contest_id: i32,
    ids: &[i32],
) -> Result<Vec<ProblemRow>, SdkError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    host.db.query_with_args(
        "SELECT pr.id AS problem_id, '' AS label, pr.title, bc.color, bc.color_name \
         FROM problem pr \
         LEFT JOIN balloon_color bc ON bc.contest_id = $1 AND bc.problem_id = pr.id \
         WHERE pr.id = ANY(SELECT jsonb_array_elements_text($2::jsonb)::int) \
           AND NOT EXISTS (SELECT 1 FROM contest_problem cp \
                           WHERE cp.contest_id = $1 AND cp.problem_id = pr.id)",
        &[
            Value::from(contest_id),
            serde_json::to_value(ids).unwrap_or(Value::Array(Vec::new())),
        ],
    )
}

/// A contestant: who they are and where they sit.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TeamRow {
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
    pub room: Option<String>,
    pub seat: Option<String>,
    /// Still in the contest, on an active account.
    pub enrolled: bool,
    /// Still in the contest, its results counting for nothing.
    pub disqualified: bool,
}

/// The contestants of `users`, with their seats in contest `contest_id` if
/// they still have one: a removed contestant's balloon still names them.
pub fn teams(host: &Host, contest_id: i32, users: &[i32]) -> Result<Vec<TeamRow>, SdkError> {
    if users.is_empty() {
        return Ok(Vec::new());
    }
    host.db.query_with_args(
        "SELECT u.id AS user_id, u.username, u.display_name, cu.room, cu.seat, \
                (cu.user_id IS NOT NULL AND u.deleted_at IS NULL) AS enrolled, \
                (cu.disqualified_at IS NOT NULL) AS disqualified \
         FROM \"user\" u \
         LEFT JOIN contest_user cu ON cu.contest_id = $1 AND cu.user_id = u.id \
         WHERE u.id = ANY(SELECT jsonb_array_elements_text($2::jsonb)::int)",
        &[
            Value::from(contest_id),
            serde_json::to_value(users).unwrap_or(Value::Array(Vec::new())),
        ],
    )
}

/// What a runner did with a balloon, as `balloon.state` stores it.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Taken {
    Claimed,
    Delivered,
}

/// A balloon as the queue shows it: earned, stored, or both.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct BalloonRow {
    pub user_id: i32,
    pub problem_id: i32,
    /// When the solve was made; `None` when the solve no longer stands.
    pub solved_at: Option<f64>,
    pub first_solve: bool,
    pub held: bool,
    /// `None` until a runner acted on it.
    pub state: Option<Taken>,
    pub runner_id: Option<i32>,
    pub runner_name: Option<String>,
    pub claimed_at: Option<f64>,
    pub delivered_at: Option<f64>,
    /// Where it was delivered.
    pub room: Option<String>,
    pub seat: Option<String>,
}

/// Which balloons a read returns, narrowed in SQL so a poll moves only the
/// rows its list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Earned, outside the hold window, and no runner has it.
    Waiting,
    /// Claimed by one runner.
    ClaimedBy(i32),
    /// Claimed by any runner.
    Claimed,
    /// Handed over, and the solve still stands.
    Delivered,
    /// Stored, but the solve no longer stands: to fetch back.
    Revoked,
    /// What a broadcast's floor map shows: outside the hold window, the
    /// solve standing, and either out with a runner or handed over.
    Deliveries,
}

impl Scope {
    /// The condition on `e` (the solve, if it stands) and `b` (what runners
    /// did, if anything); `runner` is the placeholder of a bound runner id.
    fn condition(self, runner: &str) -> String {
        match self {
            Scope::Waiting => "e.user_id IS NOT NULL AND b.user_id IS NULL AND NOT e.held".into(),
            Scope::ClaimedBy(_) => {
                format!("e.user_id IS NOT NULL AND b.state = 'claimed' AND b.runner_id = {runner}")
            }
            Scope::Claimed => "e.user_id IS NOT NULL AND b.state = 'claimed'".into(),
            Scope::Delivered => "e.user_id IS NOT NULL AND b.state = 'delivered'".into(),
            Scope::Revoked => "e.user_id IS NULL".into(),
            Scope::Deliveries => "e.user_id IS NOT NULL AND NOT e.held \
                                  AND b.state IN ('claimed', 'delivered')"
                .into(),
        }
    }
}

/// The balloons of the contest in `scope`: solves that count, with what
/// runners did with them, or stored balloons whose solve no longer stands.
pub fn balloons(
    host: &Host,
    contest_id: i32,
    window: &Windows,
    scope: Scope,
) -> Result<Vec<BalloonRow>, SdkError> {
    let mut p = Params::new();
    p.bind(contest_id);
    p.bind(window.json());
    let runner = match scope {
        Scope::ClaimedBy(id) => p.bind(id),
        _ => String::new(),
    };
    let solves = solves();
    let condition = scope.condition(&runner);
    let sql = format!(
        "WITH {solves} \
         SELECT COALESCE(e.user_id, b.user_id) AS user_id, \
                COALESCE(e.problem_id, b.problem_id) AS problem_id, \
                EXTRACT(EPOCH FROM e.solved_at)::float8 AS solved_at, \
                (f.user_id IS NOT NULL) AS first_solve, \
                COALESCE(e.held, false) AS held, \
                b.state, b.runner_id, b.runner_name, \
                EXTRACT(EPOCH FROM b.claimed_at)::float8 AS claimed_at, \
                EXTRACT(EPOCH FROM b.delivered_at)::float8 AS delivered_at, \
                b.room, b.seat \
         FROM eligible e \
         LEFT JOIN firsts f ON f.problem_id = e.problem_id AND f.user_id = e.user_id \
         FULL JOIN (SELECT * FROM balloon WHERE contest_id = $1) b \
           ON b.user_id = e.user_id AND b.problem_id = e.problem_id \
         WHERE {condition}"
    );
    host.db.query_with_args(&sql, &p.into_args())
}

/// A balloon a broadcast's floor map shows: out with a runner or at the
/// seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct DeliveryRow {
    pub user_id: i32,
    pub problem_id: i32,
    /// At the seat; otherwise out with a runner.
    pub delivered: bool,
}

/// The balloons of the contest in [`Scope::Deliveries`], with only what the
/// feed sends, gathered into one row: a floor map reads every one, every few
/// seconds, and one row of pairs crosses into the plugin far faster than a
/// row a balloon.
pub fn deliveries(
    host: &Host,
    contest_id: i32,
    window: &Windows,
) -> Result<Vec<DeliveryRow>, SdkError> {
    #[derive(Deserialize)]
    struct Gathered {
        rows: Vec<(i32, i32, bool)>,
    }
    let mut p = Params::new();
    p.bind(contest_id);
    p.bind(window.json());
    let solves = solves();
    let condition = Scope::Deliveries.condition("");
    let sql = format!(
        "WITH {solves} \
         SELECT COALESCE(json_agg(json_build_array(e.user_id, e.problem_id, \
                  b.state = 'delivered')), '[]'::json) AS rows \
         FROM eligible e \
         JOIN balloon b ON b.contest_id = $1 \
           AND b.user_id = e.user_id AND b.problem_id = e.problem_id \
         WHERE {condition}"
    );
    let args = p.into_args();
    let gathered: Option<Gathered> = host.db.query_one_with_args(&sql, &args)?;
    Ok(gathered
        .map(|g| g.rows)
        .unwrap_or_default()
        .into_iter()
        .map(|(user_id, problem_id, delivered)| DeliveryRow {
            user_id,
            problem_id,
            delivered,
        })
        .collect())
}

/// How many balloons of one kind, in the chosen room or not, for one problem
/// or (`problem_id` `None`) for all of them, with how many teams they go to.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct CountRow {
    /// `waiting`, `held`, `mine`, `out`, `delivered`, `fetch`, or
    /// `mine_revoked`: one the caller still carries whose solve no longer
    /// stands, which is to fetch back too.
    pub kind: String,
    pub in_room: bool,
    pub problem_id: Option<i32>,
    pub balloons: i64,
    pub teams: i64,
}

/// Every balloon of the contest counted by kind, room and problem, in one
/// statement: the board's numbers without its rows. `room` `None` counts
/// every room in; a team with no room counts in each, so that a runner of
/// some room takes its balloons. Rooms compare trimmed and case-folded. With `runner` `None` no balloon is anyone's own: what a
/// runner carries counts as `out` or `fetch`, as everyone else sees it.
pub fn counts(
    host: &Host,
    contest_id: i32,
    window: &Windows,
    runner: Option<i32>,
    room: Option<&str>,
) -> Result<Vec<CountRow>, SdkError> {
    let mut p = Params::new();
    p.bind(contest_id);
    p.bind(window.json());
    // A null parameter reaches Postgres as text; the cast keeps it a runner id.
    let runner = format!("{}::int", p.bind(runner));
    let room = p.bind(room.map(str::to_string));
    let solves = solves();
    let sql = format!(
        "WITH {solves}, \
         r AS ( \
           SELECT COALESCE(e.user_id, b.user_id) AS user_id, \
                  COALESCE(e.problem_id, b.problem_id) AS problem_id, \
                  CASE WHEN e.user_id IS NULL AND b.state = 'claimed' AND b.runner_id = {runner} \
                         THEN 'mine_revoked' \
                       WHEN e.user_id IS NULL THEN 'fetch' \
                       WHEN b.state = 'delivered' THEN 'delivered' \
                       WHEN b.state = 'claimed' AND b.runner_id = {runner} THEN 'mine' \
                       WHEN b.state = 'claimed' THEN 'out' \
                       WHEN e.held THEN 'held' \
                       ELSE 'waiting' END AS kind \
           FROM eligible e \
           FULL JOIN (SELECT * FROM balloon WHERE contest_id = $1) b \
             ON b.user_id = e.user_id AND b.problem_id = e.problem_id \
         ) \
         SELECT r.kind, ({room}::text IS NULL OR COALESCE(lower(btrim(cu.room)), '') \
                            IN ('', lower(btrim({room}::text)))) AS in_room, \
                CASE WHEN GROUPING(r.problem_id) = 0 THEN r.problem_id END AS problem_id, \
                COUNT(*) AS balloons, COUNT(DISTINCT r.user_id) AS teams \
         FROM r LEFT JOIN contest_user cu ON cu.contest_id = $1 AND cu.user_id = r.user_id \
         GROUP BY GROUPING SETS ((1, 2, r.problem_id), (1, 2))"
    );
    host.db.query_with_args(&sql, &p.into_args())
}

/// How many balloons `runner` carries, by problem: `mine` while their
/// solve stands, `mine_revoked` once it no longer does. Reads only the
/// submissions of the teams those balloons go to, so it costs a few rows
/// whatever the contest's size.
pub fn mine(
    host: &Host,
    contest_id: i32,
    window: &Windows,
    runner: i32,
) -> Result<Vec<CountRow>, SdkError> {
    let mut p = Params::new();
    p.bind(contest_id);
    p.bind(window.json());
    let runner = p.bind(runner);
    let solves = solves_where(&format!(
        "AND s.user_id IN (SELECT user_id FROM balloon \
           WHERE contest_id = $1 AND state = 'claimed' AND runner_id = {runner})"
    ));
    let sql = format!(
        "WITH {solves} \
         SELECT CASE WHEN e.user_id IS NULL THEN 'mine_revoked' ELSE 'mine' END AS kind, \
                true AS in_room, b.problem_id, \
                COUNT(*) AS balloons, COUNT(DISTINCT b.user_id) AS teams \
         FROM balloon b \
         LEFT JOIN eligible e ON e.user_id = b.user_id AND e.problem_id = b.problem_id \
         WHERE b.contest_id = $1 AND b.state = 'claimed' AND b.runner_id = {runner} \
         GROUP BY 1, b.problem_id"
    );
    host.db.query_with_args(&sql, &p.into_args())
}

/// The balloons the sidebar counts: waiting in every room, and held by
/// `runner`.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Counts {
    pub waiting: i64,
    pub mine: i64,
}

pub fn summary(
    host: &Host,
    contest_id: i32,
    window: &Windows,
    runner: i32,
) -> Result<Counts, SdkError> {
    let mut p = Params::new();
    p.bind(contest_id);
    p.bind(window.json());
    let runner = p.bind(runner);
    let solves = solves();
    let sql = format!(
        "WITH {solves} \
         SELECT COUNT(*) FILTER (WHERE b.user_id IS NULL AND NOT e.held) AS waiting, \
                COUNT(*) FILTER (WHERE b.state = 'claimed' AND b.runner_id = {runner}) AS mine \
         FROM eligible e \
         LEFT JOIN balloon b ON b.contest_id = $1 AND b.user_id = e.user_id AND b.problem_id = e.problem_id"
    );
    Ok(host
        .db
        .query_one_with_args(&sql, &p.into_args())?
        .unwrap_or(Counts {
            waiting: 0,
            mine: 0,
        }))
}

/// The problems each of `users` has a balloon in hand for: delivered and
/// not yet fetched back, so a revoked one still counts until it is.
pub fn in_hand(host: &Host, contest_id: i32, users: &[i32]) -> Result<Vec<Item>, SdkError> {
    if users.is_empty() {
        return Ok(Vec::new());
    }
    host.db.query_with_args(
        "SELECT user_id, problem_id FROM balloon \
         WHERE contest_id = $1 AND state = 'delivered' \
           AND user_id = ANY(SELECT jsonb_array_elements_text($2::jsonb)::int)",
        &[
            Value::from(contest_id),
            serde_json::to_value(users).unwrap_or(Value::Array(Vec::new())),
        ],
    )
}

/// The contest's contestants in short: how many, how many have no seat, how
/// many have a seat but no room, the first few of each, and the rooms they
/// sit in.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Roster {
    pub participants: i64,
    pub unseated: i64,
    pub unseated_names: Option<Vec<String>>,
    pub roomless: i64,
    pub roomless_names: Option<Vec<String>>,
    pub rooms: Option<Vec<String>>,
}

pub fn roster(host: &Host, contest_id: i32, named: usize) -> Result<Roster, SdkError> {
    let mut p = Params::new();
    let id = p.bind(contest_id);
    let named = p.bind(named as i64);
    let roomless = "cu.seat IS NOT NULL AND COALESCE(btrim(cu.room), '') = ''";
    let sql = format!(
        "SELECT COUNT(*) AS participants, \
                COUNT(*) FILTER (WHERE cu.seat IS NULL) AS unseated, \
                (array_agg(u.display_name ORDER BY u.display_name, u.id) \
                   FILTER (WHERE cu.seat IS NULL))[1:{named}] AS unseated_names, \
                COUNT(*) FILTER (WHERE {roomless}) AS roomless, \
                (array_agg(u.display_name ORDER BY u.display_name, u.id) \
                   FILTER (WHERE {roomless}))[1:{named}] AS roomless_names, \
                array_agg(DISTINCT btrim(cu.room)) FILTER (WHERE btrim(cu.room) <> '') AS rooms \
         FROM contest_user cu \
         JOIN \"user\" u ON u.id = cu.user_id AND u.deleted_at IS NULL \
         WHERE cu.contest_id = {id}"
    );
    Ok(host
        .db
        .query_one_with_args(&sql, &p.into_args())?
        .unwrap_or_default())
}

/// A move a runner makes on some balloons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    /// Take waiting balloons to deliver.
    Claim,
    /// Put claimed balloons the runner holds back in the queue, and, with
    /// `force`, ones another runner holds.
    Release { force: bool },
    /// Hand balloons over: waiting ones, ones the runner holds, and, with
    /// `force`, ones another runner holds, which stay that runner's.
    Deliver { force: bool },
    /// Take back a delivery made by mistake: the balloon is again the
    /// runner's who delivered it, still to deliver.
    Undeliver,
    /// Forget delivered or claimed balloons whose solve no longer stands,
    /// once a runner fetched them back.
    Retrieved,
}

/// The write `mv` makes on contest `contest_id`'s balloons named in `items`,
/// as `runner`, reading [`solves`] with `window`, and its
/// arguments. A balloon the move does not apply to is left as it is: a move is
/// idempotent, and the caller reads where each balloon stands afterwards.
///
/// Statements that read [`solves`] bind the contest as `$1` and the window as
/// `$2`, as it expects; every statement binds exactly the arguments it reads.
///
/// Rows are written in [`Item`] order, as `items` come ([`checked_items`]
/// sorts them) and as each insert selects them: two runners taking the same
/// balloons at once, each having ticked them in their own order, then wait on
/// each other one balloon at a time instead of deadlocking.
///
/// [`checked_items`]: crate::handlers::checked_items
fn move_sql(
    mv: Move,
    contest_id: i32,
    window: &Windows,
    runner: i32,
    items: &[Item],
) -> (String, Vec<Value>) {
    const WANT: &str = "jsonb_to_recordset";
    let solves = solves();
    let want = |n: u8| {
        format!("want AS (SELECT * FROM {WANT}(${n}::jsonb) AS w(user_id int, problem_id int))")
    };
    let runner_cte =
        |n: u8| format!("runner AS (SELECT id, display_name FROM \"user\" WHERE id = ${n})");
    let solving = vec![
        Value::from(contest_id),
        window.json(),
        items_json(items),
        Value::from(runner),
    ];
    match mv {
        Move::Claim => (
            format!(
                "WITH {solves}, {}, {} \
                 INSERT INTO balloon (contest_id, user_id, problem_id, state, runner_id, runner_name, claimed_at) \
                 SELECT $1, e.user_id, e.problem_id, 'claimed', r.id, r.display_name, now() \
                 FROM eligible e JOIN want w USING (user_id, problem_id) CROSS JOIN runner r \
                 WHERE NOT e.held \
                 ORDER BY e.user_id, e.problem_id \
                 ON CONFLICT (contest_id, user_id, problem_id) DO NOTHING",
                want(3),
                runner_cte(4)
            ),
            solving,
        ),
        // A balloon a runner holds is handed over whether or not the hold
        // window covers it now; a waiting one only outside the window. The
        // runner who took it is the one who delivered it, whoever at the
        // desk says so.
        Move::Deliver { force } => (
            format!(
                "WITH {solves}, {}, {}, \
                 held AS ( \
                   UPDATE balloon b SET state = 'delivered', delivered_at = now(), \
                          room = cu.room, seat = cu.seat \
                   FROM want w, runner r, eligible e, contest_user cu \
                   WHERE b.contest_id = $1 AND b.user_id = w.user_id AND b.problem_id = w.problem_id \
                     AND e.user_id = b.user_id AND e.problem_id = b.problem_id \
                     AND cu.contest_id = b.contest_id AND cu.user_id = b.user_id \
                     AND b.state = 'claimed' AND ({force} OR b.runner_id = r.id) \
                   RETURNING b.user_id \
                 ) \
                 INSERT INTO balloon (contest_id, user_id, problem_id, state, runner_id, runner_name, claimed_at, delivered_at, room, seat) \
                 SELECT $1, e.user_id, e.problem_id, 'delivered', r.id, r.display_name, now(), now(), \
                        cu.room, cu.seat \
                 FROM eligible e JOIN want w USING (user_id, problem_id) \
                 JOIN contest_user cu ON cu.contest_id = $1 AND cu.user_id = e.user_id \
                 CROSS JOIN runner r \
                 WHERE NOT e.held \
                 ORDER BY e.user_id, e.problem_id \
                 ON CONFLICT (contest_id, user_id, problem_id) DO NOTHING",
                want(3),
                runner_cte(4)
            ),
            solving,
        ),
        // Only the holder's own claim unless forced, so a release retried or
        // sent from a stale page never takes back a balloon another runner
        // has claimed since.
        Move::Release { force } => (
            format!(
                "WITH {} \
                 DELETE FROM balloon b USING want w \
                 WHERE b.contest_id = $1 AND b.user_id = w.user_id AND b.problem_id = w.problem_id \
                   AND b.state = 'claimed' AND ({force} OR b.runner_id = $3)",
                want(2)
            ),
            vec![
                Value::from(contest_id),
                items_json(items),
                Value::from(runner),
            ],
        ),
        Move::Undeliver => (
            format!(
                "WITH {} \
                 UPDATE balloon b SET state = 'claimed', claimed_at = now(), delivered_at = NULL, \
                        room = NULL, seat = NULL \
                 FROM want w \
                 WHERE b.contest_id = $1 AND b.user_id = w.user_id AND b.problem_id = w.problem_id \
                   AND b.state = 'delivered'",
                want(2)
            ),
            vec![Value::from(contest_id), items_json(items)],
        ),
        Move::Retrieved => (
            format!(
                "WITH {solves}, {} \
                 DELETE FROM balloon b USING want w \
                 WHERE b.contest_id = $1 AND b.user_id = w.user_id AND b.problem_id = w.problem_id \
                   AND NOT EXISTS (SELECT 1 FROM eligible e \
                                   WHERE e.user_id = b.user_id AND e.problem_id = b.problem_id)",
                want(3)
            ),
            vec![Value::from(contest_id), window.json(), items_json(items)],
        ),
    }
}

/// Where a balloon stands after a move.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Outcome {
    pub user_id: i32,
    pub problem_id: i32,
    /// `None` when no runner holds it.
    pub state: Option<Taken>,
    pub runner_id: Option<i32>,
    pub runner_name: Option<String>,
}

/// Makes `mv` on `items` of `contest_id` as `runner`, and returns where each
/// item stands afterwards, read in the same transaction.
pub fn apply(
    host: &Host,
    contest_id: i32,
    window: &Windows,
    runner: i32,
    mv: Move,
    items: &[Item],
) -> Result<Vec<Outcome>, SdkError> {
    let (sql, args) = move_sql(mv, contest_id, window, runner, items);
    let txn = host.db.begin()?;
    txn.execute_with_args(&sql, &args)?;
    let outcomes: Vec<Outcome> = txn.query_with_args(
        "WITH want AS (SELECT * FROM jsonb_to_recordset($2::jsonb) AS w(user_id int, problem_id int)) \
         SELECT w.user_id, w.problem_id, b.state, b.runner_id, b.runner_name \
         FROM want w \
         LEFT JOIN balloon b ON b.contest_id = $1 AND b.user_id = w.user_id AND b.problem_id = w.problem_id",
        &[Value::from(contest_id), items_json(items)],
    )?;
    txn.commit()?;
    Ok(outcomes)
}

/// One problem's balloon color, as organizers set it.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ColorEntry {
    pub problem_id: i32,
    /// `None` takes the problem's color away.
    pub color: Option<String>,
    #[serde(default)]
    pub color_name: String,
}

/// Sets or takes away the colors of the problems `colors` names and leaves
/// every other as it is, so organizers setting different problems at once
/// keep each other's. An entry for a problem not in the contest is dropped.
///
/// One contest's saves run one at a time: a save clears some rows and then
/// writes others, so two that name the same problems the other way round
/// would deadlock on each other's rows.
pub fn set_colors(host: &Host, contest_id: i32, colors: &[ColorEntry]) -> Result<(), SdkError> {
    let args = [
        Value::from(contest_id),
        serde_json::to_value(colors).unwrap_or(Value::Array(Vec::new())),
    ];
    const NAMED: &str =
        "jsonb_to_recordset($2::jsonb) AS e(problem_id int, color text, color_name text)";
    let txn = host.db.begin()?;
    txn.execute_with_args(
        "SELECT pg_advisory_xact_lock(hashtext('balloon_color'), $1::int)",
        &[Value::from(contest_id)],
    )?;
    txn.execute_with_args(
        &format!(
            "DELETE FROM balloon_color bc USING {NAMED} \
             WHERE bc.contest_id = $1 AND bc.problem_id = e.problem_id AND e.color IS NULL"
        ),
        &args,
    )?;
    txn.execute_with_args(
        &format!(
            "INSERT INTO balloon_color (contest_id, problem_id, color, color_name) \
             SELECT $1, e.problem_id, e.color, e.color_name FROM {NAMED} \
             JOIN contest_problem cp ON cp.contest_id = $1 AND cp.problem_id = e.problem_id \
             WHERE e.color IS NOT NULL \
             ORDER BY e.problem_id \
             ON CONFLICT (contest_id, problem_id) DO UPDATE \
               SET color = EXCLUDED.color, color_name = EXCLUDED.color_name"
        ),
        &args,
    )?;
    txn.commit()
}
