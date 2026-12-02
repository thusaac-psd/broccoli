//! The balloon queue of a contest, read from the host's tables and this
//! plugin's own, and the moves runners make on it.
//!
//! A contestant earns a balloon for a problem with their first accepted
//! submission to it during the contest. Nothing records that a balloon was
//! earned: [`SOLVES`] reads it from the contest's accepted submissions every
//! time, so a rejudge that takes a solve away or gives one moves the queue at
//! once. Only what runners did is stored (`balloon`), and a stored balloon
//! whose solve no longer stands is shown as revoked, for a runner to fetch
//! back.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;
use broccoli_server_sdk::prelude::Params;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The solves of contest `$1` that earn a balloon, as relation `eligible`
/// (`user_id`, `problem_id`, `submission_id`, `solved_at`, `held`), and the
/// first solve of each problem as `firsts`, behind relation `c` (the contest's
/// times). `$2` is the hold window in minutes.
///
/// A solve counts when the contestant is enrolled, their account is active,
/// the problem is still in the contest, and the submission was made between
/// the start and the end. It is held while the contest runs when it was made
/// in the last `$2` minutes (none when `$2` is 0). The first solve of a
/// problem is the earliest, ties broken by submission id, among the solves
/// that count.
pub const SOLVES: &str = "\
c AS (SELECT id, start_time, end_time FROM contest WHERE id = $1), \
solves AS ( \
  SELECT DISTINCT ON (s.user_id, s.problem_id) \
         s.user_id, s.problem_id, s.id AS submission_id, s.created_at AS solved_at \
  FROM submission s, c \
  WHERE s.contest_id = c.id AND s.verdict = 'Accepted' \
    AND s.created_at >= c.start_time AND s.created_at < c.end_time \
  ORDER BY s.user_id, s.problem_id, s.created_at, s.id \
), \
eligible AS ( \
  SELECT so.user_id, so.problem_id, so.submission_id, so.solved_at, \
         ($2::int > 0 AND now() < c.end_time \
           AND so.solved_at >= c.end_time - make_interval(mins => $2::int)) AS held \
  FROM solves so \
  CROSS JOIN c \
  JOIN contest_user cu ON cu.contest_id = c.id AND cu.user_id = so.user_id \
  JOIN \"user\" u ON u.id = so.user_id AND u.deleted_at IS NULL \
  JOIN contest_problem cp ON cp.contest_id = c.id AND cp.problem_id = so.problem_id \
), \
firsts AS ( \
  SELECT DISTINCT ON (problem_id) problem_id, user_id FROM eligible \
  ORDER BY problem_id, solved_at, submission_id \
)";

/// The most balloons one move names: more than a runner carries, fewer than
/// a statement minds.
pub const MAX_ITEMS: usize = 200;

/// One balloon: a contestant and a problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Item {
    pub user_id: i32,
    pub problem_id: i32,
}

/// `items` as the JSON array `jsonb_to_recordset` reads.
fn items_json(items: &[Item]) -> Value {
    serde_json::to_value(items).unwrap_or(Value::Array(Vec::new()))
}

/// The contest the routes act on.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ContestRow {
    pub id: i32,
    pub title: String,
    pub start_time: f64,
    pub end_time: f64,
    /// The database clock, which every node agrees on.
    pub now: f64,
}

pub fn contest(host: &Host, contest_id: i32) -> Result<Option<ContestRow>, SdkError> {
    let mut p = Params::new();
    let sql = format!(
        "SELECT id, title, \
                EXTRACT(EPOCH FROM start_time)::float8 AS start_time, \
                EXTRACT(EPOCH FROM end_time)::float8 AS end_time, \
                EXTRACT(EPOCH FROM now())::float8 AS now \
         FROM contest WHERE id = {}",
        p.bind(contest_id)
    );
    host.db.query_one_with_args(&sql, &p.into_args())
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

/// A contestant: who they are and where they sit.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TeamRow {
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
    pub room: Option<String>,
    pub seat: Option<String>,
}

pub fn teams(host: &Host, contest_id: i32) -> Result<Vec<TeamRow>, SdkError> {
    let mut p = Params::new();
    let id = p.bind(contest_id);
    let sql = format!(
        "SELECT cu.user_id, u.username, u.display_name, cu.room, cu.seat \
         FROM contest_user cu \
         JOIN \"user\" u ON u.id = cu.user_id AND u.deleted_at IS NULL \
         WHERE cu.contest_id = {id}"
    );
    host.db.query_with_args(&sql, &p.into_args())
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
    /// `claimed` or `delivered` when a runner acted on it, else `None`.
    pub state: Option<String>,
    pub runner_id: Option<i32>,
    pub runner_name: Option<String>,
    pub claimed_at: Option<f64>,
    pub delivered_at: Option<f64>,
}

/// Every balloon of the contest: each solve that counts, with what runners
/// did with it, and each stored balloon whose solve no longer stands.
pub fn balloons(
    host: &Host,
    contest_id: i32,
    hold_minutes: i32,
) -> Result<Vec<BalloonRow>, SdkError> {
    let mut p = Params::new();
    p.bind(contest_id);
    p.bind(hold_minutes);
    let sql = format!(
        "WITH {SOLVES} \
         SELECT COALESCE(e.user_id, b.user_id) AS user_id, \
                COALESCE(e.problem_id, b.problem_id) AS problem_id, \
                EXTRACT(EPOCH FROM e.solved_at)::float8 AS solved_at, \
                (f.user_id IS NOT NULL) AS first_solve, \
                COALESCE(e.held, false) AS held, \
                b.state, b.runner_id, b.runner_name, \
                EXTRACT(EPOCH FROM b.claimed_at)::float8 AS claimed_at, \
                EXTRACT(EPOCH FROM b.delivered_at)::float8 AS delivered_at \
         FROM eligible e \
         LEFT JOIN firsts f ON f.problem_id = e.problem_id AND f.user_id = e.user_id \
         FULL JOIN (SELECT * FROM balloon WHERE contest_id = $1) b \
           ON b.user_id = e.user_id AND b.problem_id = e.problem_id"
    );
    host.db.query_with_args(&sql, &p.into_args())
}

/// How many balloons are waiting for a runner, and how many `runner` holds.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Counts {
    pub waiting: i64,
    pub mine: i64,
}

pub fn counts(
    host: &Host,
    contest_id: i32,
    hold_minutes: i32,
    runner: i32,
) -> Result<Counts, SdkError> {
    let mut p = Params::new();
    p.bind(contest_id);
    p.bind(hold_minutes);
    let runner = p.bind(runner);
    let sql = format!(
        "WITH {SOLVES} \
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

/// A move a runner makes on some balloons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    /// Take waiting balloons to deliver.
    Claim,
    /// Put claimed balloons back in the queue.
    Release,
    /// Hand balloons over: waiting ones, ones the runner holds, and, with
    /// `force`, ones another runner holds.
    Deliver { force: bool },
    /// Take back a delivery made by mistake: the balloon is the runner's
    /// again, still to deliver.
    Undeliver,
    /// Forget delivered or claimed balloons whose solve no longer stands,
    /// once a runner fetched them back.
    Retrieved,
}

/// The write `mv` makes on contest `contest_id`'s balloons named in `items`,
/// as `runner`, reading [`SOLVES`] with hold window `hold_minutes`, and its
/// arguments. A balloon the move does not apply to is left as it is: a move is
/// idempotent, and the caller reads where each balloon stands afterwards.
///
/// Statements that read [`SOLVES`] bind the contest as `$1` and the hold window
/// as `$2`, as it expects; every statement binds exactly the arguments it reads.
fn move_sql(
    mv: Move,
    contest_id: i32,
    hold_minutes: i32,
    runner: i32,
    items: &[Item],
) -> (String, Vec<Value>) {
    const WANT: &str = "jsonb_to_recordset";
    let want = |n: u8| {
        format!("want AS (SELECT * FROM {WANT}(${n}::jsonb) AS w(user_id int, problem_id int))")
    };
    let runner_cte =
        |n: u8| format!("runner AS (SELECT id, display_name FROM \"user\" WHERE id = ${n})");
    let solving = vec![
        Value::from(contest_id),
        Value::from(hold_minutes),
        items_json(items),
        Value::from(runner),
    ];
    match mv {
        Move::Claim => (
            format!(
                "WITH {SOLVES}, {}, {} \
                 INSERT INTO balloon (contest_id, user_id, problem_id, state, runner_id, runner_name, claimed_at) \
                 SELECT $1, e.user_id, e.problem_id, 'claimed', r.id, r.display_name, now() \
                 FROM eligible e JOIN want w USING (user_id, problem_id) CROSS JOIN runner r \
                 WHERE NOT e.held \
                 ON CONFLICT (contest_id, user_id, problem_id) DO NOTHING",
                want(3),
                runner_cte(4)
            ),
            solving,
        ),
        Move::Deliver { force } => (
            format!(
                "WITH {SOLVES}, {}, {} \
                 INSERT INTO balloon (contest_id, user_id, problem_id, state, runner_id, runner_name, claimed_at, delivered_at) \
                 SELECT $1, e.user_id, e.problem_id, 'delivered', r.id, r.display_name, now(), now() \
                 FROM eligible e JOIN want w USING (user_id, problem_id) CROSS JOIN runner r \
                 WHERE NOT e.held \
                 ON CONFLICT (contest_id, user_id, problem_id) DO UPDATE \
                   SET state = 'delivered', delivered_at = now(), \
                       runner_id = EXCLUDED.runner_id, runner_name = EXCLUDED.runner_name \
                   WHERE balloon.state = 'claimed' AND ({force} OR balloon.runner_id = EXCLUDED.runner_id)",
                want(3),
                runner_cte(4)
            ),
            solving,
        ),
        Move::Release => (
            format!(
                "WITH {} \
                 DELETE FROM balloon b USING want w \
                 WHERE b.contest_id = $1 AND b.user_id = w.user_id AND b.problem_id = w.problem_id \
                   AND b.state = 'claimed'",
                want(2)
            ),
            vec![Value::from(contest_id), items_json(items)],
        ),
        Move::Undeliver => (
            format!(
                "WITH {}, {} \
                 UPDATE balloon b SET state = 'claimed', runner_id = r.id, runner_name = r.display_name, \
                        claimed_at = now(), delivered_at = NULL \
                 FROM want w, runner r \
                 WHERE b.contest_id = $1 AND b.user_id = w.user_id AND b.problem_id = w.problem_id \
                   AND b.state = 'delivered'",
                want(2),
                runner_cte(3)
            ),
            vec![
                Value::from(contest_id),
                items_json(items),
                Value::from(runner),
            ],
        ),
        Move::Retrieved => (
            format!(
                "WITH {SOLVES}, {} \
                 DELETE FROM balloon b USING want w \
                 WHERE b.contest_id = $1 AND b.user_id = w.user_id AND b.problem_id = w.problem_id \
                   AND NOT EXISTS (SELECT 1 FROM eligible e \
                                   WHERE e.user_id = b.user_id AND e.problem_id = b.problem_id)",
                want(3)
            ),
            vec![
                Value::from(contest_id),
                Value::from(hold_minutes),
                items_json(items),
            ],
        ),
    }
}

/// Where a balloon stands after a move.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Outcome {
    pub user_id: i32,
    pub problem_id: i32,
    /// `claimed` or `delivered`, or `None` when no runner holds it.
    pub state: Option<String>,
    pub runner_id: Option<i32>,
    pub runner_name: Option<String>,
}

/// Makes `mv` on `items` of `contest_id` as `runner`, and returns where each
/// item stands afterwards, read in the same transaction.
pub fn apply(
    host: &Host,
    contest_id: i32,
    hold_minutes: i32,
    runner: i32,
    mv: Move,
    items: &[Item],
) -> Result<Vec<Outcome>, SdkError> {
    let (sql, args) = move_sql(mv, contest_id, hold_minutes, runner, items);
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
pub struct ColorEntry {
    pub problem_id: i32,
    pub color: String,
    #[serde(default)]
    pub color_name: String,
}

/// Replaces the contest's colors with `colors`: a problem not listed has no
/// color, and an entry for a problem not in the contest is dropped.
pub fn set_colors(host: &Host, contest_id: i32, colors: &[ColorEntry]) -> Result<(), SdkError> {
    let txn = host.db.begin()?;
    txn.execute_with_args(
        "DELETE FROM balloon_color WHERE contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    if !colors.is_empty() {
        txn.execute_with_args(
            "INSERT INTO balloon_color (contest_id, problem_id, color, color_name) \
             SELECT $1, e.problem_id, e.color, e.color_name \
             FROM jsonb_to_recordset($2::jsonb) AS e(problem_id int, color text, color_name text) \
             JOIN contest_problem cp ON cp.contest_id = $1 AND cp.problem_id = e.problem_id",
            &[
                Value::from(contest_id),
                serde_json::to_value(colors).unwrap_or(Value::Array(Vec::new())),
            ],
        )?;
    }
    txn.commit()
}
