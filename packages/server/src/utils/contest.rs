use broccoli_server_sdk::permissions as perm;
use chrono::{DateTime, Duration, Utc};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, Select};

use crate::entity::{contest, contest_problem, contest_user, problem};
use crate::error::AppError;
use crate::extractors::auth::AuthUser;
use crate::utils::soft_delete::SoftDeletable;

/// Where a contest is at a given instant: the one phase table of the
/// platform, shared with plugins. Every time-based contest rule derives from
/// [`contest_phase`], so all of them share one set of boundaries.
pub use broccoli_server_sdk::types::ContestPhase;
use broccoli_server_sdk::types::{ContestClock, ContestPauses};

/// The phase of `contest` at `now`.
pub fn contest_phase(contest: &contest::Model, now: DateTime<Utc>) -> ContestPhase {
    phase_at(
        contest.activate_time,
        contest.start_time,
        contest.end_time,
        contest.deactivate_time,
        &contest.pauses,
        now,
    )
}

/// The clock of `contest`: its schedule with its pauses, the one rule of
/// contest time the host and every plugin share
/// (`broccoli_server_sdk::types::ContestClock`).
pub fn clock(contest: &contest::Model) -> ContestClock {
    clock_of(contest.start_time, contest.end_time, &contest.pauses)
}

/// When `contest` ends as of `now`: its scheduled end moved by every pause
/// after its start, one still going counted until `now`
/// (`ContestClock::end_at_ms`).
pub fn ends_at(contest: &contest::Model, now: DateTime<Utc>) -> DateTime<Utc> {
    contest.end_time + pause_shift(contest.start_time, &contest.pauses, now)
}

/// The clock of a contest with this schedule and these pauses.
pub fn clock_of(
    start_time: DateTime<Utc>,
    end_time: DateTime<Utc>,
    pauses: &ContestPauses,
) -> ContestClock {
    ContestClock::new(
        start_time.timestamp_millis(),
        end_time.timestamp_millis(),
        pauses.0.clone(),
    )
}

/// How far the contest's pauses move its end (and its deactivation) as of
/// `now`: every pause after the start, one still going counted until `now`
/// (`ContestClock::paused_total_ms`).
fn pause_shift(start_time: DateTime<Utc>, pauses: &ContestPauses, now: DateTime<Utc>) -> Duration {
    let clock = clock_of(start_time, start_time, pauses);
    Duration::milliseconds(clock.paused_total_ms(now.timestamp_millis()))
}

/// The phase at `now` of the contest with this timeline: the one definition
/// of every phase boundary. Pauses move the end and the deactivation later by
/// the time the contest stood paused, so a paused contest keeps running,
/// past its scheduled end if need be, until it has run its full length.
pub fn phase_at(
    activate_time: Option<DateTime<Utc>>,
    start_time: DateTime<Utc>,
    end_time: DateTime<Utc>,
    deactivate_time: Option<DateTime<Utc>>,
    pauses: &ContestPauses,
    now: DateTime<Utc>,
) -> ContestPhase {
    let shift = pause_shift(start_time, pauses, now);
    if activate_time.is_none_or(|at| at > now) {
        ContestPhase::Unactivated
    } else if deactivate_time.is_some_and(|dt| dt + shift <= now) {
        ContestPhase::Deactivated
    } else if now < start_time {
        ContestPhase::Upcoming
    } else if now < end_time + shift {
        ContestPhase::Running
    } else {
        ContestPhase::Ended
    }
}

/// The SQL expression of [`pause_shift`] for the `contest` row aliased `row`
/// at the SQL instant `now`, as an interval. A contest that never paused
/// reads no pauses.
fn pause_shift_sql(row: &str, now: &str) -> String {
    format!(
        "(CASE WHEN {row}.pauses = '[]'::jsonb THEN interval '0' \
           ELSE make_interval(secs => COALESCE((SELECT SUM(GREATEST(0, \
             COALESCE((p->>'ended_ms')::float8, FLOOR(EXTRACT(EPOCH FROM {now}) * 1000)) \
             - GREATEST((p->>'started_ms')::float8, FLOOR(EXTRACT(EPOCH FROM {row}.start_time) * 1000)))) \
           FROM jsonb_array_elements({row}.pauses) p), 0) / 1000) END)"
    )
}

/// The SQL expression of the end of the `contest` row aliased `row` as of
/// the SQL instant `now`: its scheduled end moved by every pause so far
/// ([`clock`]'s `end_at_ms`).
pub fn end_sql(row: &str, now: &str) -> String {
    format!("({row}.end_time + {})", pause_shift_sql(row, now))
}

/// [`phase_at`] as a SQL expression over the `contest` row aliased `row` at
/// the SQL instant `now` (`NOW()` in a query, the database clock every
/// replica shares). It yields [`phase_sql_label`] of the phase, so a query
/// filters on a phase with `{phase_sql} = '{label}'` and keeps the same
/// boundaries as every other contest rule.
pub fn phase_sql(row: &str, now: &str) -> String {
    use ContestPhase::*;
    let shift = pause_shift_sql(row, now);
    let end = end_sql(row, now);
    format!(
        "(CASE WHEN {row}.activate_time IS NULL OR {row}.activate_time > {now} THEN '{unactivated}' \
               WHEN {row}.deactivate_time + {shift} <= {now} THEN '{deactivated}' \
               WHEN {now} < {row}.start_time THEN '{upcoming}' \
               WHEN {now} < {end} THEN '{running}' \
               ELSE '{ended}' END)",
        unactivated = phase_sql_label(Unactivated),
        deactivated = phase_sql_label(Deactivated),
        upcoming = phase_sql_label(Upcoming),
        running = phase_sql_label(Running),
        ended = phase_sql_label(Ended),
    )
}

/// The value [`phase_sql`] yields for `phase`.
pub fn phase_sql_label(phase: ContestPhase) -> &'static str {
    match phase {
        ContestPhase::Unactivated => "unactivated",
        ContestPhase::Upcoming => "upcoming",
        ContestPhase::Running => "running",
        ContestPhase::Ended => "ended",
        ContestPhase::Deactivated => "deactivated",
    }
}

/// Whether `contest`'s `start_time` has passed at `now`, whatever its
/// activation state: the boundary between [`ContestPhase::Upcoming`] and
/// [`ContestPhase::Running`]. From then on standings may exist.
pub fn start_has_passed(contest: &contest::Model, now: DateTime<Utc>) -> bool {
    phase_at(
        Some(contest.start_time),
        contest.start_time,
        contest.end_time,
        None,
        &contest.pauses,
        now,
    )
    .has_started()
}

/// Whether a submission's compile output is shown to viewers who neither own
/// it nor hold `submission:view_all`. Outside contests it always is; inside a
/// contest it is once the contest has ended, or throughout when the contest
/// opts in with `show_compile_output`.
pub fn compile_output_public(contest: Option<&contest::Model>, now: DateTime<Utc>) -> bool {
    contest.is_none_or(|c| c.show_compile_output || contest_phase(c, now).has_ended())
}

/// Whether any submission was made to the contest. From the first one on,
/// its contest type is fixed: every submission of a contest is judged and
/// ranked under the same rules, the ones it was made under.
pub async fn contest_has_submissions<C: sea_orm::ConnectionTrait>(
    db: &C,
    id: i32,
) -> Result<bool, AppError> {
    use crate::entity::submission;
    use sea_orm::QuerySelect;
    Ok(submission::Entity::find()
        .select_only()
        .column(submission::Column::Id)
        .filter(submission::Column::ContestId.eq(id))
        .into_tuple::<i32>()
        .one(db)
        .await?
        .is_some())
}

/// The contest type that judges submissions to `contest`. Contests created
/// before a type was required may have none; they accept no submissions until
/// an admin sets one, rather than being judged by whichever registered type
/// happens to sort first.
pub fn required_contest_type(contest: &contest::Model) -> Result<String, AppError> {
    contest.contest_type.clone().ok_or_else(|| {
        AppError::Conflict(
            "This contest has no contest type. An admin must set one before it accepts submissions."
                .into(),
        )
    })
}

/// The `contest_problem` link `(contest_id, problem_id)`, only while BOTH
/// parents are active (not soft-deleted). Every contest-problem lookup goes
/// through this, so a deleted contest's problems stop resolving everywhere at
/// once, and contest-problem config cannot be written back for a contest that
/// `delete_contest` purged. Both gates are `EXISTS` filters in the same
/// statement.
fn find_active_contest_problem(
    contest_id: i32,
    problem_id: i32,
) -> Select<contest_problem::Entity> {
    contest_problem::Entity::find_by_id((contest_id, problem_id))
        .filter(contest::Entity::active_exists(contest_id))
        .filter(problem::Entity::active_exists(problem_id))
}

pub async fn is_problem_in_contest<C: sea_orm::ConnectionTrait>(
    db: &C,
    contest_id: i32,
    problem_id: i32,
) -> Result<bool, AppError> {
    let exists = find_active_contest_problem(contest_id, problem_id)
        .one(db)
        .await?
        .is_some();
    Ok(exists)
}

/// Self-registration and self-unregistration are only offered for active
/// public contests. Anything else is a 404 for both, so the two endpoints
/// cannot be told apart for a contest the caller may not see (no existence
/// oracle), and a caller can never leave a contest it could not rejoin.
/// Returns the contest's phase for the caller's own timing rules.
pub fn ensure_self_service_contest(
    contest: &contest::Model,
    now: DateTime<Utc>,
) -> Result<ContestPhase, AppError> {
    let phase = contest_phase(contest, now);
    if !phase.is_active() || !contest.is_public {
        return Err(AppError::NotFound("Contest not found".into()));
    }
    Ok(phase)
}

pub async fn find_contest<C: sea_orm::ConnectionTrait>(
    db: &C,
    id: i32,
) -> Result<contest::Model, AppError> {
    contest::Entity::find_active_by_id(id)
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("Contest not found".into()))
}

pub async fn find_contest_problem<C: sea_orm::ConnectionTrait>(
    db: &C,
    contest_id: i32,
    problem_id: i32,
) -> Result<contest_problem::Model, AppError> {
    find_active_contest_problem(contest_id, problem_id)
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("Contest problem not found".into()))
}

pub fn require_contest_started(
    auth_user: &AuthUser,
    contest: &contest::Model,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    if auth_user.has_permission(perm::CONTEST_MANAGE) {
        return Ok(());
    }
    match contest_phase(contest, now) {
        ContestPhase::Unactivated | ContestPhase::Deactivated => {
            Err(AppError::NotFound("Contest not found".into()))
        }
        ContestPhase::Upcoming => Err(AppError::Validation("Contest has not started yet".into())),
        ContestPhase::Running | ContestPhase::Ended => Ok(()),
    }
}

/// The submit window: a contestant acts in a contest (submits, runs code)
/// only while it runs and is not paused. `contest:manage` always may.
pub fn require_contest_running(
    auth_user: &AuthUser,
    contest: &contest::Model,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    if auth_user.has_permission(perm::CONTEST_MANAGE) {
        return Ok(());
    }
    match contest_phase(contest, now) {
        ContestPhase::Unactivated | ContestPhase::Deactivated => {
            Err(AppError::NotFound("Contest not found".into()))
        }
        ContestPhase::Upcoming => Err(AppError::Validation("Contest has not started yet".into())),
        ContestPhase::Running if clock(contest).paused_at(now.timestamp_millis()) => {
            Err(AppError::ContestPaused)
        }
        ContestPhase::Running => Ok(()),
        ContestPhase::Ended => Err(AppError::Validation("Contest has already ended".into())),
    }
}

pub async fn is_contest_participant<C: sea_orm::ConnectionTrait>(
    db: &C,
    contest_id: i32,
    user_id: i32,
) -> Result<bool, AppError> {
    let exists = contest_user::Entity::find()
        .filter(contest_user::Column::ContestId.eq(contest_id))
        .filter(contest_user::Column::UserId.eq(user_id))
        .one(db)
        .await?
        .is_some();
    Ok(exists)
}

pub async fn require_contest_participant<C: sea_orm::ConnectionTrait>(
    db: &C,
    auth_user: &AuthUser,
    contest: &contest::Model,
) -> Result<(), AppError> {
    if auth_user.has_permission(perm::CONTEST_MANAGE) {
        return Ok(());
    }
    let is_participant = is_contest_participant(db, contest.id, auth_user.user_id).await?;
    participant_gate(auth_user, contest, is_participant)
}

/// The rule of [`require_contest_participant`] once the caller's
/// registration is known: participants and `contest:manage` pass; anyone
/// else gets 403 `CONTEST_NOT_REGISTERED` on a public contest and 404 on a
/// private one, which they may not know exists.
pub fn participant_gate(
    auth_user: &AuthUser,
    contest: &contest::Model,
    is_participant: bool,
) -> Result<(), AppError> {
    if is_participant || auth_user.has_permission(perm::CONTEST_MANAGE) {
        Ok(())
    } else if contest.is_public {
        Err(AppError::ContestNotRegistered)
    } else {
        Err(AppError::NotFound("Contest not found".into()))
    }
}

/// Whether everything `contest`'s type times follows the contest clock, so
/// a pause moves it: true for a contest with no type, and otherwise what the
/// type's plugin declared (`ContestTypeHandlers::follows_contest_clock`). A
/// type that keeps wall-clock deadlines of its own would let a pause decide
/// its outcomes. A type no plugin has registered here (its plugin is down or
/// not loaded) may be one of those, so it is refused too.
pub async fn follows_contest_clock(
    state: &crate::state::AppState,
    contest: &contest::Model,
) -> bool {
    let Some(contest_type) = contest.contest_type.as_deref() else {
        return true;
    };
    state
        .registries
        .contest_type_registry
        .read()
        .await
        .get(contest_type)
        .is_some_and(|handlers| handlers.follows_contest_clock)
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone};

    use super::*;
    use broccoli_server_sdk::types::ContestPause;

    fn at(minute: i64) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap() + Duration::minutes(minute)
    }

    /// Runs during minutes [10, 20); the activation bounds are minutes too.
    fn timeline(activate: Option<i64>, deactivate: Option<i64>) -> contest::Model {
        contest::Model {
            id: 1,
            title: "Contest".into(),
            description: String::new(),
            activate_time: activate.map(at),
            deactivate_time: deactivate.map(at),
            start_time: at(10),
            end_time: at(20),
            is_public: true,
            submissions_visible: false,
            show_compile_output: false,
            show_participants_list: true,
            contest_type: None,
            pauses: ContestPauses::default(),
            created_at: at(0),
            updated_at: at(0),
            deleted_at: None,
        }
    }

    fn pauses(intervals: &[(i64, Option<i64>)]) -> ContestPauses {
        ContestPauses(
            intervals
                .iter()
                .map(|(from, until)| ContestPause {
                    started_ms: at(*from).timestamp_millis(),
                    ended_ms: until.map(|u| at(u).timestamp_millis()),
                })
                .collect(),
        )
    }

    #[test]
    fn a_pause_moves_the_end_and_the_deactivation() {
        // Runs [10, 20), deactivates at 30; paused from 12 to 15.
        let c = contest::Model {
            pauses: pauses(&[(12, Some(15))]),
            ..timeline(Some(0), Some(30))
        };
        let cases = [
            (9, ContestPhase::Upcoming),
            (13, ContestPhase::Running),
            (22, ContestPhase::Running),
            (23, ContestPhase::Ended),
            (32, ContestPhase::Ended),
            (33, ContestPhase::Deactivated),
        ];
        for (minute, expected) in cases {
            assert_eq!(contest_phase(&c, at(minute)), expected, "minute {minute}");
        }
    }

    #[test]
    fn a_paused_contest_runs_past_its_scheduled_end() {
        // Paused at minute 18 of a contest scheduled to end at 20, still
        // paused at 25: it runs on, and ends 2 minutes after a resume.
        let open = contest::Model {
            pauses: pauses(&[(18, None)]),
            ..timeline(Some(0), Some(30))
        };
        for minute in [18, 20, 25, 40] {
            assert_eq!(contest_phase(&open, at(minute)), ContestPhase::Running);
        }
        let resumed = contest::Model {
            pauses: pauses(&[(18, Some(25))]),
            ..open
        };
        assert_eq!(contest_phase(&resumed, at(26)), ContestPhase::Running);
        assert_eq!(contest_phase(&resumed, at(27)), ContestPhase::Ended);
    }

    #[test]
    fn the_end_moves_with_every_pause_and_one_still_going() {
        let c = contest::Model {
            pauses: pauses(&[(12, Some(15)), (18, None)]),
            ..timeline(Some(0), Some(30))
        };
        assert_eq!(ends_at(&timeline(None, None), at(25)), at(20));
        assert_eq!(ends_at(&c, at(18)), at(23));
        assert_eq!(
            ends_at(&c, at(25)),
            at(30),
            "the open pause counts until now"
        );
    }

    #[test]
    fn phase_boundaries_are_half_open() {
        let c = timeline(Some(0), Some(30));
        let cases = [
            (-1, ContestPhase::Unactivated),
            (0, ContestPhase::Upcoming),
            (9, ContestPhase::Upcoming),
            (10, ContestPhase::Running),
            (19, ContestPhase::Running),
            (20, ContestPhase::Ended),
            (29, ContestPhase::Ended),
            (30, ContestPhase::Deactivated),
        ];
        for (minute, expected) in cases {
            assert_eq!(contest_phase(&c, at(minute)), expected, "minute {minute}");
        }
    }

    #[test]
    fn contest_without_activate_time_is_never_active() {
        let c = timeline(None, None);
        for minute in [0, 15, 25] {
            assert_eq!(contest_phase(&c, at(minute)), ContestPhase::Unactivated);
        }
    }

    #[test]
    fn contest_without_deactivate_time_stays_ended() {
        let c = timeline(Some(0), None);
        assert_eq!(contest_phase(&c, at(10_000)), ContestPhase::Ended);
    }

    #[tokio::test]
    async fn the_sql_phase_agrees_with_phase_at_at_every_boundary() {
        use sea_orm::ConnectionTrait;
        let (_pg, db) = crate::test_support::postgres().await;
        let ts = |t: Option<DateTime<Utc>>| {
            t.map_or("NULL::timestamptz".to_string(), |t| {
                format!("'{}'::timestamptz", t.to_rfc3339())
            })
        };
        let bounds = [None, Some(0), Some(10), Some(15), Some(20), Some(30)];
        let pause_sets = [
            pauses(&[]),
            pauses(&[(12, Some(15))]),
            pauses(&[(5, Some(11)), (18, None)]),
            pauses(&[(19, Some(25)), (26, Some(28))]),
        ];
        let mut cases = Vec::new();
        for activate in bounds {
            for deactivate in bounds {
                for paused in &pause_sets {
                    for minute in [-1, 0, 9, 10, 15, 19, 20, 22, 23, 29, 30, 31, 33, 40] {
                        cases.push((activate.map(at), deactivate.map(at), paused, at(minute)));
                    }
                }
            }
        }
        let rows: Vec<String> = cases
            .iter()
            .enumerate()
            .map(|(i, (activate, deactivate, paused, now))| {
                format!(
                    "({i}, {}, {}, {}, {}, '{}'::jsonb, {})",
                    ts(*activate),
                    ts(Some(at(10))),
                    ts(Some(at(20))),
                    ts(*deactivate),
                    serde_json::to_string(paused).unwrap(),
                    ts(Some(*now)),
                )
            })
            .collect();
        let sql = format!(
            "SELECT t.i AS i, {} AS phase FROM (VALUES {}) \
             AS t(i, activate_time, start_time, end_time, deactivate_time, pauses, now) \
             ORDER BY t.i",
            phase_sql("t", "t.now"),
            rows.join(", "),
        );
        let got = db
            .query_all_raw(sea_orm::Statement::from_string(
                sea_orm::DbBackend::Postgres,
                sql,
            ))
            .await
            .unwrap();
        assert_eq!(got.len(), cases.len());
        for (row, (activate, deactivate, paused, now)) in got.iter().zip(&cases) {
            let phase: String = row.try_get("", "phase").unwrap();
            let expected = phase_at(*activate, at(10), at(20), *deactivate, paused, *now);
            assert_eq!(
                phase,
                phase_sql_label(expected),
                "activate {activate:?}, deactivate {deactivate:?}, pauses {paused:?}, now {now}"
            );
        }
    }

    /// The plugins' SQL contest time (`broccoli_server_sdk::contest::elapsed_ms_sql`)
    /// and the host's (`ContestClock::elapsed_ms`) are one rule.
    #[tokio::test]
    async fn the_sql_contest_time_agrees_with_the_clock() {
        use sea_orm::ConnectionTrait;
        let (_pg, db) = crate::test_support::postgres().await;
        let pause_sets = [
            pauses(&[]),
            pauses(&[(12, Some(15))]),
            pauses(&[(5, Some(11)), (18, None)]),
            pauses(&[(11, Some(13)), (14, Some(14)), (19, Some(25))]),
        ];
        let mut cases = Vec::new();
        for paused in &pause_sets {
            for second in (0..40 * 60).step_by(37) {
                // Instants off the whole millisecond too.
                let instant = at(0) + Duration::seconds(second) + Duration::microseconds(1_500);
                cases.push((paused, instant));
            }
        }
        let rows: Vec<String> = cases
            .iter()
            .enumerate()
            .map(|(i, (paused, instant))| {
                format!(
                    "({i}, '{}'::timestamptz, '{}'::timestamptz, '{}'::jsonb, '{}'::timestamptz)",
                    at(10).to_rfc3339(),
                    at(20).to_rfc3339(),
                    serde_json::to_string(paused).unwrap(),
                    instant.to_rfc3339(),
                )
            })
            .collect();
        let sql = format!(
            "SELECT t.i AS i, ({})::bigint AS elapsed, ({})::bigint AS end_ms, \
                    ({})::timestamptz AS host_end \
             FROM (VALUES {}) AS t(i, start_time, end_time, pauses, instant) ORDER BY t.i",
            broccoli_server_sdk::contest::elapsed_ms_sql("t", "t.instant"),
            broccoli_server_sdk::contest::end_ms_sql("t", "t.instant"),
            end_sql("t", "t.instant"),
            rows.join(", "),
        );
        let got = db
            .query_all_raw(sea_orm::Statement::from_string(
                sea_orm::DbBackend::Postgres,
                sql,
            ))
            .await
            .unwrap();
        assert_eq!(got.len(), cases.len());
        for (row, (paused, instant)) in got.iter().zip(&cases) {
            let elapsed: i64 = row.try_get("", "elapsed").unwrap();
            let clock = clock_of(at(10), at(20), paused);
            let expected = clock.elapsed_ms(instant.timestamp_millis());
            assert_eq!(elapsed, expected, "pauses {paused:?}, at {instant}");
            let end_ms: i64 = row.try_get("", "end_ms").unwrap();
            let expected_end = clock.end_at_ms(instant.timestamp_millis());
            assert_eq!(end_ms, expected_end, "end, pauses {paused:?}, at {instant}");
            let host_end: DateTime<Utc> = row.try_get("", "host_end").unwrap();
            assert_eq!(
                host_end.timestamp_millis(),
                expected_end,
                "host end, pauses {paused:?}, at {instant}"
            );
        }
    }

    #[tokio::test]
    async fn the_sql_contest_time_floors_every_microsecond_instant_exactly() {
        use sea_orm::ConnectionTrait;
        let (_pg, db) = crate::test_support::postgres().await;
        // Millions of instants over twenty years, at microsecond steps that
        // land on every residue of a millisecond, against the exact floor.
        let sql = format!(
            "SELECT COUNT(*) AS wrong FROM ( \
               SELECT instant, '1970-01-01T00:00:00Z'::timestamptz AS start_time, \
                      '[]'::jsonb AS pauses \
               FROM generate_series('2020-01-01T00:00:00Z'::timestamptz, \
                                    '2040-01-01T00:00:00Z'::timestamptz, \
                                    interval '211 seconds 777 microseconds') instant) t \
             WHERE ({})::bigint <> FLOOR(EXTRACT(EPOCH FROM t.instant) * 1000)",
            broccoli_server_sdk::contest::elapsed_ms_sql("t", "t.instant"),
        );
        let row = db
            .query_one_raw(sea_orm::Statement::from_string(
                sea_orm::DbBackend::Postgres,
                sql,
            ))
            .await
            .unwrap()
            .unwrap();
        let wrong: i64 = row.try_get("", "wrong").unwrap();
        assert_eq!(wrong, 0);
    }

    #[test]
    fn compile_output_is_public_from_end_time() {
        let c = timeline(Some(0), Some(30));
        assert!(!compile_output_public(Some(&c), at(19)));
        assert!(compile_output_public(Some(&c), at(20)));
        assert!(compile_output_public(Some(&c), at(30)));
        assert!(compile_output_public(None, at(15)));
        let opted_in = contest::Model {
            show_compile_output: true,
            ..c
        };
        assert!(compile_output_public(Some(&opted_in), at(15)));
    }
}
