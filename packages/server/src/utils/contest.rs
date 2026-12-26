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
use broccoli_server_sdk::types::{ContestClock, ContestPauses, ParticipantTime};

/// Whether anyone, signed in or not, may read `contest`'s results at `now`:
/// it publishes them (`public_results`) and is active, between its
/// activation and deactivation, as any contest a reader can see is. The one
/// rule for its spectators: the contest they read (`spectateContest`) and the
/// plugin routes they call (`access = "spectator"`).
pub fn publishes_results(contest: &contest::Model, now: DateTime<Utc>) -> bool {
    contest.public_results && contest_phase(contest, now).is_active()
}

/// The phase of `contest` at `now`.
pub fn contest_phase(contest: &contest::Model, now: DateTime<Utc>) -> ContestPhase {
    phase_at(
        contest.activate_time,
        contest.start_time,
        contest.end_time,
        contest.deactivate_time,
        &contest.pauses,
        overtime(contest),
        now,
    )
}

/// How far past its end `contest` runs for its last contestant
/// (`Overtime`), from its row's bounds.
pub fn overtime(contest: &contest::Model) -> Overtime {
    Overtime {
        latest_overtime_ms: contest.latest_overtime_ms,
        held_since_ms: contest.held_since_ms,
    }
}

/// How far past its end a contest runs for its last contestant: the most
/// any contestant runs past it from a late start, extra time and finished
/// pauses of their own (`contest.latest_overtime_ms`), and, while a
/// contestant is paused alone, the time since the earliest such pause began
/// (`contest.held_since_ms`), so the contest runs on while one is held.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Overtime {
    pub latest_overtime_ms: i64,
    pub held_since_ms: Option<i64>,
}

impl Overtime {
    /// The overtime as of `now`.
    pub fn at(self, now: DateTime<Utc>) -> Duration {
        let held = self
            .held_since_ms
            .map_or(0, |since| (now.timestamp_millis() - since).max(0));
        Duration::milliseconds(self.latest_overtime_ms + held)
    }
}

/// `at`, to the millisecond: the precision the rows' copies of pauses keep
/// (`contest.pauses`, `contest_user.pauses`), so a row and its table agree
/// exactly.
pub fn to_ms(at: DateTime<Utc>) -> DateTime<Utc> {
    at - Duration::nanoseconds(i64::from(at.timestamp_subsec_nanos() % 1_000_000))
}

/// The clock of `contest`: its schedule with its pauses, the one rule of
/// contest time the host and every plugin share
/// (`broccoli_server_sdk::types::ContestClock`).
pub fn clock(contest: &contest::Model) -> ContestClock {
    clock_of(contest.start_time, contest.end_time, &contest.pauses)
}

/// The clock of a contestant in `contest` with their own `time`: from their
/// own start, with their extra time and their own pauses
/// (`ContestClock::for_participant`).
pub fn participant_clock(contest: &contest::Model, time: &ParticipantTime) -> ContestClock {
    clock(contest).for_participant(time)
}

/// When `contest` ends as of `now`: its scheduled end moved by every pause
/// after its start, one still going counted until `now`
/// (`ContestClock::end_at_ms`).
pub fn ends_at(contest: &contest::Model, now: DateTime<Utc>) -> DateTime<Utc> {
    contest.end_time + pause_shift(contest.start_time, &contest.pauses, now)
}

/// When `contest` stops running for its last contestant as of `now`, at
/// the latest: [`ends_at`] moved by its [`Overtime`].
pub fn closes_at(contest: &contest::Model, now: DateTime<Utc>) -> DateTime<Utc> {
    ends_at(contest, now) + overtime(contest).at(now)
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
/// past its scheduled end if need be, until it has run its full length. Its
/// [`Overtime`] moves them later too, so the contest runs until its last
/// contestant has had their full time; each contestant's own window is
/// [`require_participant_window`]'s.
pub fn phase_at(
    activate_time: Option<DateTime<Utc>>,
    start_time: DateTime<Utc>,
    end_time: DateTime<Utc>,
    deactivate_time: Option<DateTime<Utc>>,
    pauses: &ContestPauses,
    overtime: Overtime,
    now: DateTime<Utc>,
) -> ContestPhase {
    let shift = pause_shift(start_time, pauses, now) + overtime.at(now);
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

/// [`closes_at`] as a SQL expression over the `contest` row aliased `row` at
/// the SQL instant `now`: its end moved by its pauses and its overtime.
pub fn closes_sql(row: &str, now: &str) -> String {
    format!("({} + {})", end_sql(row, now), overtime_sql(row, now))
}

/// The SQL expression, as an interval, of the [`Overtime`] of the `contest`
/// row aliased `row` at the SQL instant `now`.
fn overtime_sql(row: &str, now: &str) -> String {
    format!(
        "make_interval(secs => ({row}.latest_overtime_ms \
           + CASE WHEN {row}.held_since_ms IS NULL THEN 0 \
             ELSE GREATEST(0, FLOOR(EXTRACT(EPOCH FROM {now}) * 1000)::bigint - {row}.held_since_ms) END) \
           / 1000.0)"
    )
}

/// [`phase_at`] as a SQL expression over the `contest` row aliased `row` at
/// the SQL instant `now` (`NOW()` in a query, the database clock every
/// replica shares). It yields [`phase_sql_label`] of the phase, so a query
/// filters on a phase with `{phase_sql} = '{label}'` and keeps the same
/// boundaries as every other contest rule.
pub fn phase_sql(row: &str, now: &str) -> String {
    use ContestPhase::*;
    let latest = overtime_sql(row, now);
    let shift = format!("({} + {latest})", pause_shift_sql(row, now));
    let end = format!("({} + {latest})", end_sql(row, now));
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

/// A SQL rank of [`phase_sql`] for listing contests by phase: running first,
/// then upcoming, then ended, then the phases only a manager lists
/// (unactivated, deactivated). It reads only the row and `now`, and reads a
/// row's pauses only when it has any, so ordering by it costs one pass over
/// the rows the query already reads; no index can serve an order that moves
/// with `now`, and the list keeps `start_time` and `id` after it.
pub fn phase_rank_sql(row: &str, now: &str) -> String {
    use ContestPhase::*;
    format!(
        "(CASE {phase} WHEN '{running}' THEN 0 WHEN '{upcoming}' THEN 1 \
           WHEN '{ended}' THEN 2 ELSE 3 END)",
        phase = phase_sql(row, now),
        running = phase_sql_label(Running),
        upcoming = phase_sql_label(Upcoming),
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
        overtime(contest),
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

/// Whether `contest`'s start anchors something already on its clock, so it
/// can no longer move: once it has started, every submission and code run is
/// placed at its time since the start, and a pause counts only from the
/// start. A new start would put a submission before the contest began (where
/// a board clamps it to minute 0) or keep a pause open across an "upcoming"
/// contest that no control can resume. Before the start, and for a started
/// contest no one has used, the start moves freely; a running contest takes
/// more time from a pause, and from a later end.
pub async fn start_is_anchored<C: sea_orm::ConnectionTrait>(
    db: &C,
    contest: &contest::Model,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<bool, AppError> {
    use crate::entity::code_run;
    use sea_orm::QuerySelect;
    if now < contest.start_time {
        return Ok(false);
    }
    if !contest.pauses.0.is_empty()
        || contest.held_since_ms.is_some()
        || contest_has_submissions(db, contest.id).await?
    {
        return Ok(true);
    }
    // A contestant's own pause counts from the start as the contest's does.
    if crate::entity::contest_participant_pause::Entity::find()
        .select_only()
        .column(crate::entity::contest_participant_pause::Column::Id)
        .filter(crate::entity::contest_participant_pause::Column::ContestId.eq(contest.id))
        .into_tuple::<i64>()
        .one(db)
        .await?
        .is_some()
    {
        return Ok(true);
    }
    Ok(code_run::Entity::find()
        .select_only()
        .column(code_run::Column::Id)
        .filter(code_run::Column::ContestId.eq(contest.id))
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
        ContestPhase::Upcoming => Err(AppError::ContestNotStarted),
        ContestPhase::Running | ContestPhase::Ended => Ok(()),
    }
}

/// Whether the caller is a contestant whose own start has not come: one who
/// starts late, before their start. Reads the registration only in a
/// contest where someone trails the contest's clock. `contest:manage` never
/// waits.
pub async fn own_start_pending<C: sea_orm::ConnectionTrait>(
    db: &C,
    auth_user: &AuthUser,
    contest: &contest::Model,
    now: DateTime<Utc>,
) -> Result<bool, AppError> {
    if auth_user.has_permission(perm::CONTEST_MANAGE) || contest.latest_lag_ms == 0 {
        return Ok(false);
    }
    let offset = contest_user::Entity::find_by_id((contest.id, auth_user.user_id))
        .one(db)
        .await?
        .map_or(0, |r| r.start_offset_seconds);
    Ok(now < contest.start_time + Duration::seconds(i64::from(offset)))
}

/// [`require_contest_started`] for the contestant's own start: a contestant
/// who starts late reads none of the contest's problems, its scoreboard or
/// its clarifications before it (`ContestTimeNotStarted`), as the
/// visibility kernel decides for each problem.
pub async fn require_own_start<C: sea_orm::ConnectionTrait>(
    db: &C,
    auth_user: &AuthUser,
    contest: &contest::Model,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    if own_start_pending(db, auth_user, contest, now).await? {
        return Err(AppError::ContestTimeNotStarted);
    }
    Ok(())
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
        ContestPhase::Upcoming => Err(AppError::ContestNotStarted),
        ContestPhase::Running if clock(contest).paused_at(now.timestamp_millis()) => {
            Err(AppError::ContestPaused)
        }
        ContestPhase::Running => Ok(()),
        ContestPhase::Ended => Err(AppError::ContestEnded),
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

/// The submit window and the registration together, for a contestant about
/// to act (submit, run code): one read of their registration, which carries
/// their own time, so the window costs no statement beyond the registration
/// check it replaces. Call it after [`require_contest_running`].
/// `contest:manage` always may.
async fn require_participant_window<C: sea_orm::ConnectionTrait>(
    db: &C,
    auth_user: &AuthUser,
    contest: &contest::Model,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    if auth_user.has_permission(perm::CONTEST_MANAGE) {
        return Ok(());
    }
    let registration = contest_user::Entity::find()
        .filter(contest_user::Column::ContestId.eq(contest.id))
        .filter(contest_user::Column::UserId.eq(auth_user.user_id))
        .one(db)
        .await?;
    participant_gate(auth_user, contest, registration.is_some())?;
    let time = registration.map(|r| r.time()).unwrap_or_default();
    participant_window(contest, &time, now)
}

/// Whether a contestant may act in a contest now (submit, run code): it runs
/// for them and they take part in it. A handler asks this before it looks the
/// problem up, since which problems a contest holds is as hidden before the
/// start as the problems themselves, and a found-or-not answer would tell.
/// `contest:manage` always may.
pub async fn require_open_to_participant<C: sea_orm::ConnectionTrait>(
    db: &C,
    auth_user: &AuthUser,
    contest: &contest::Model,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    if let Err(closed) = require_contest_running(auth_user, contest, now) {
        // Someone outside a private contest is not told that it exists.
        if !contest.is_public {
            require_contest_participant(db, auth_user, contest).await?;
        }
        return Err(closed);
    }
    require_participant_window(db, auth_user, contest, now).await
}

/// [`participant_window`] again inside the transaction that writes the
/// contestant's submission or code run, as of `at`, the instant the handler
/// checked the window open: their registration read `FOR SHARE`, so a change
/// to their time (`services::participant_time`, which locks the row `FOR
/// UPDATE`) either commits before this read and is seen, or waits until this
/// write commits and then sees it. A submission is never recorded before its
/// contestant's start, after their end or while they are paused. Every path
/// that locks both rows locks the contest row first. `contest:manage` always
/// may.
pub async fn lock_participant_window<C: sea_orm::ConnectionTrait>(
    txn: &C,
    auth_user: &AuthUser,
    contest: &contest::Model,
    at: DateTime<Utc>,
) -> Result<(), AppError> {
    use sea_orm::QuerySelect;
    use sea_orm::sea_query::LockType;
    if auth_user.has_permission(perm::CONTEST_MANAGE) {
        return Ok(());
    }
    // Lock order: the contest row first, then the participant's. The write
    // that follows takes the contest row `FOR KEY SHARE` through its foreign
    // key anyway; taking it here, before the participant's row, keeps the
    // order of `services::participant_time` and `remove_participant`
    // (contest row `FOR UPDATE`, then the participant's), so they never
    // deadlock.
    //
    // The row the lock returns is the one checked: a pause or resume takes
    // the row `FOR UPDATE`, so it either committed before this lock and its
    // pause is seen here, or it waits until this write commits and reads
    // its clock after `at`. `contest` was read before the lock and may
    // predate a pause.
    let locked = contest::Entity::find_by_id(contest.id)
        .lock(LockType::KeyShare)
        .one(txn)
        .await?
        .ok_or_else(|| AppError::NotFound("Contest not found".into()))?;
    require_contest_running(auth_user, &locked, at)?;
    let time = contest_user::Entity::find_by_id((contest.id, auth_user.user_id))
        .lock_shared()
        .one(txn)
        .await?
        .map(|r| r.time())
        .unwrap_or_default();
    participant_window(&locked, &time, at)
}

/// A contestant's own submit window: from their start, the contest's start
/// moved later by their late start, until they have had the contest's full
/// length and their extra time, moved by the contest's pauses and their own
/// after their start; never while they are paused alone. A contestant timed
/// as the contest has the contest's own window, which
/// [`require_contest_running`] already checked.
pub fn participant_window(
    contest: &contest::Model,
    time: &ParticipantTime,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    let clock = participant_clock(contest, time);
    let now_ms = now.timestamp_millis();
    if now_ms < clock.start_ms {
        Err(AppError::ContestTimeNotStarted)
    } else if now_ms >= clock.end_at_ms(now_ms) {
        Err(AppError::ContestEnded)
    } else if time
        .pauses
        .iter()
        .any(|p| p.started_ms <= now_ms && p.ended_ms.is_none_or(|end| now_ms < end))
    {
        Err(AppError::ParticipantPaused)
    } else {
        Ok(())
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

/// Moves `contest_id`'s `updated_at` to `now`, inside the caller's
/// transaction, so every view cached from the contest's state digest turns
/// over.
pub async fn touch_contest<C: sea_orm::ConnectionTrait>(
    db: &C,
    contest_id: i32,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    contest::Entity::update_many()
        .col_expr(
            contest::Column::UpdatedAt,
            sea_orm::prelude::Expr::value(now),
        )
        .filter(contest::Column::Id.eq(contest_id))
        .exec(db)
        .await?;
    Ok(())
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
            public_results: false,
            contest_type: None,
            pauses: ContestPauses::default(),
            latest_lag_ms: 0,
            latest_overtime_ms: 0,
            held_since_ms: None,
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
    fn the_contest_runs_until_its_latest_contestant_is_done() {
        // Runs [10, 20), deactivates at 30; one contestant starts 3 minutes
        // late, and a pause from 21 to 22 stops their clock too.
        let c = contest::Model {
            latest_overtime_ms: 180_000,
            pauses: pauses(&[(21, Some(22))]),
            ..timeline(Some(0), Some(30))
        };
        assert_eq!(contest_phase(&c, at(23)), ContestPhase::Running);
        assert_eq!(contest_phase(&c, at(24)), ContestPhase::Ended);
        assert_eq!(contest_phase(&c, at(33)), ContestPhase::Ended);
        assert_eq!(contest_phase(&c, at(34)), ContestPhase::Deactivated);
    }

    fn late(seconds: i64) -> ParticipantTime {
        ParticipantTime {
            start_offset_ms: seconds * 1000,
            ..Default::default()
        }
    }

    #[test]
    fn a_late_contestant_submits_in_their_own_window() {
        // Runs [10, 20). Starting 3 minutes late, the window is [13, 23);
        // paused from 21 to 22, it is [13, 24).
        let c = contest::Model {
            latest_overtime_ms: 180_000,
            ..timeline(Some(0), Some(30))
        };
        let second = Duration::seconds(1);
        let refused = |r: Result<(), AppError>| r.is_err();
        assert!(refused(participant_window(
            &c,
            &late(180),
            at(13) - Duration::milliseconds(1)
        )));
        assert!(participant_window(&c, &late(180), at(13)).is_ok());
        assert!(participant_window(&c, &late(180), at(23) - second).is_ok());
        assert!(refused(participant_window(&c, &late(180), at(23))));
        // On time, the window is the contest's own.
        assert!(participant_window(&c, &late(0), at(10)).is_ok());
        assert!(refused(participant_window(&c, &late(0), at(20))));
        let paused = contest::Model {
            pauses: pauses(&[(21, Some(22))]),
            ..c
        };
        assert!(participant_window(&paused, &late(180), at(24) - second).is_ok());
        assert!(refused(participant_window(&paused, &late(180), at(24))));
        // A pause before their start moves nothing of theirs.
        let early = contest::Model {
            pauses: pauses(&[(11, Some(12))]),
            ..paused
        };
        assert!(refused(participant_window(&early, &late(180), at(23))));
        assert!(participant_window(&early, &late(0), at(20)).is_ok());
    }

    #[test]
    fn extra_time_and_a_pause_of_their_own_move_only_their_window() {
        // Runs [10, 20). Five minutes extra: [10, 25). Paused alone from 12
        // to 14: refused meanwhile, and the end moves to 27.
        let c = timeline(Some(0), Some(30));
        let extra = ParticipantTime {
            extra_ms: 300_000,
            ..Default::default()
        };
        assert!(participant_window(&c, &extra, at(24)).is_ok());
        assert!(participant_window(&c, &extra, at(25)).is_err());
        let held = ParticipantTime {
            pauses: pauses(&[(12, Some(14))]).0,
            ..extra
        };
        assert!(matches!(
            participant_window(&c, &held, at(13)),
            Err(AppError::ParticipantPaused)
        ));
        assert!(participant_window(&c, &held, at(14)).is_ok());
        assert!(participant_window(&c, &held, at(27) - Duration::seconds(1)).is_ok());
        assert!(participant_window(&c, &held, at(27)).is_err());
        // Still paused: refused, and their window never closes meanwhile.
        let open = ParticipantTime {
            pauses: pauses(&[(19, None)]).0,
            ..Default::default()
        };
        assert!(matches!(
            participant_window(&c, &open, at(40)),
            Err(AppError::ParticipantPaused)
        ));
    }

    #[test]
    fn a_contestant_held_alone_keeps_the_contest_running() {
        // Runs [10, 20), deactivates at 30; one contestant has been paused
        // alone since minute 18.
        let c = contest::Model {
            held_since_ms: Some(at(18).timestamp_millis()),
            ..timeline(Some(0), Some(30))
        };
        for minute in [19, 25, 40, 100] {
            assert_eq!(contest_phase(&c, at(minute)), ContestPhase::Running);
        }
        assert_eq!(closes_at(&c, at(25)), at(27));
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
    fn the_close_is_the_end_moved_by_the_latest_start() {
        let c = contest::Model {
            pauses: pauses(&[(12, None)]),
            latest_overtime_ms: 180_000,
            ..timeline(Some(0), Some(30))
        };
        assert_eq!(closes_at(&c, at(15)), at(26));
        assert_eq!(closes_at(&timeline(None, None), at(25)), at(20));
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
                    for latest in [
                        Overtime::default(),
                        Overtime {
                            latest_overtime_ms: 180_000,
                            held_since_ms: None,
                        },
                        Overtime {
                            latest_overtime_ms: 60_000,
                            held_since_ms: Some(at(21).timestamp_millis()),
                        },
                    ] {
                        for minute in [
                            -1, 0, 9, 10, 15, 19, 20, 22, 23, 25, 26, 29, 30, 31, 33, 36, 40,
                        ] {
                            cases.push((
                                activate.map(at),
                                deactivate.map(at),
                                paused,
                                latest,
                                at(minute),
                            ));
                        }
                    }
                }
            }
        }
        let rows: Vec<String> = cases
            .iter()
            .enumerate()
            .map(|(i, (activate, deactivate, paused, latest, now))| {
                format!(
                    "({i}, {}, {}, {}, {}, '{}'::jsonb, {}::bigint, {}::bigint, {})",
                    ts(*activate),
                    ts(Some(at(10))),
                    ts(Some(at(20))),
                    ts(*deactivate),
                    serde_json::to_string(paused).unwrap(),
                    latest.latest_overtime_ms,
                    latest
                        .held_since_ms
                        .map_or("NULL".to_string(), |ms| ms.to_string()),
                    ts(Some(*now)),
                )
            })
            .collect();
        let sql = format!(
            "SELECT t.i AS i, {} AS phase FROM (VALUES {}) \
             AS t(i, activate_time, start_time, end_time, deactivate_time, pauses, latest_overtime_ms, held_since_ms, now) \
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
        for (row, (activate, deactivate, paused, latest, now)) in got.iter().zip(&cases) {
            let phase: String = row.try_get("", "phase").unwrap();
            let expected = phase_at(
                *activate,
                at(10),
                at(20),
                *deactivate,
                paused,
                *latest,
                *now,
            );
            assert_eq!(
                phase,
                phase_sql_label(expected),
                "activate {activate:?}, deactivate {deactivate:?}, pauses {paused:?}, overtime {latest:?}, now {now}"
            );
        }
    }

    /// The plugins' SQL contest time (`broccoli_server_sdk::contest::elapsed_ms_sql`,
    /// `participant_elapsed_ms_sql`, `closes_ms_sql`) and the host's
    /// (`ContestClock`, `ContestTime`) are one rule.
    #[tokio::test]
    async fn the_sql_contest_time_agrees_with_the_clock() {
        use broccoli_server_sdk::types::ContestPause;
        use sea_orm::ConnectionTrait;
        let (_pg, db) = crate::test_support::postgres().await;
        let pause_sets = [
            pauses(&[]),
            pauses(&[(12, Some(15))]),
            pauses(&[(5, Some(11)), (18, None)]),
            pauses(&[(11, Some(13)), (14, Some(14)), (19, Some(25))]),
        ];
        let own_sets: [Vec<ContestPause>; 4] = [
            pauses(&[]).0,
            // Overlaps the contest's pause from 12 to 15.
            pauses(&[(13, Some(17))]).0,
            // Before a late start, and one still going.
            pauses(&[(9, Some(11)), (21, None)]).0,
            pauses(&[(16, Some(16)), (24, Some(26))]).0,
        ];
        let mut cases = Vec::new();
        for paused in &pause_sets {
            for own in &own_sets {
                // On time, and 150 seconds late in a contest whose bounds are
                // its latest contestant's.
                for offset in [0, 150] {
                    let time = ParticipantTime {
                        start_offset_ms: i64::from(offset) * 1000,
                        extra_ms: 0,
                        pauses: own.clone(),
                    };
                    let (lag, overtime, held) = if time.is_plain() {
                        (0, 0, None)
                    } else {
                        (
                            300_000,
                            420_000,
                            own.iter()
                                .find(|p| p.ended_ms.is_none())
                                .map(|p| p.started_ms),
                        )
                    };
                    for second in (0..40 * 60).step_by(37) {
                        // Instants off the whole millisecond too.
                        let instant =
                            at(0) + Duration::seconds(second) + Duration::microseconds(1_500);
                        cases.push((paused, time.clone(), lag, overtime, held, instant));
                    }
                }
            }
        }
        let rows: Vec<String> = cases
            .iter()
            .enumerate()
            .map(|(i, (paused, time, lag, overtime, held, instant))| {
                format!(
                    "({i}, '{}'::timestamptz, '{}'::timestamptz, '{}'::jsonb, {lag}::bigint, \
                      {overtime}::bigint, {}::bigint, {}, '{}'::jsonb, '{}'::timestamptz)",
                    at(10).to_rfc3339(),
                    at(20).to_rfc3339(),
                    serde_json::to_string(paused).unwrap(),
                    held.map_or("NULL".to_string(), |ms| ms.to_string()),
                    time.start_offset_ms / 1000,
                    serde_json::to_string(&time.pauses).unwrap(),
                    instant.to_rfc3339(),
                )
            })
            .collect();
        let sql = format!(
            "SELECT t.i AS i, ({})::bigint AS elapsed, ({})::bigint AS end_ms, \
                    ({})::timestamptz AS host_end, ({})::bigint AS own_elapsed, \
                    ({})::bigint AS closes_ms \
             FROM (VALUES {}) AS t(i, start_time, end_time, pauses, latest_lag_ms, \
                                   latest_overtime_ms, held_since_ms, offset_s, own_pauses, instant) \
             CROSS JOIN LATERAL (SELECT t.offset_s AS start_offset_seconds, \
                                        t.own_pauses AS pauses) cu \
             ORDER BY t.i",
            broccoli_server_sdk::contest::elapsed_ms_sql("t", "t.instant"),
            broccoli_server_sdk::contest::end_ms_sql("t", "t.instant"),
            end_sql("t", "t.instant"),
            broccoli_server_sdk::contest::participant_elapsed_ms_sql("t", "cu", "t.instant"),
            broccoli_server_sdk::contest::closes_ms_sql("t", "t.instant"),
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
        for (row, (paused, time, lag, overtime, held, instant)) in got.iter().zip(&cases) {
            let now_ms = instant.timestamp_millis();
            let clock = clock_of(at(10), at(20), paused);
            let own_elapsed: i64 = row.try_get("", "own_elapsed").unwrap();
            assert_eq!(
                own_elapsed,
                clock.for_participant(time).elapsed_ms(now_ms),
                "own time {time:?}, pauses {paused:?}, at {instant}"
            );
            let closes_ms: i64 = row.try_get("", "closes_ms").unwrap();
            let contest_time =
                broccoli_server_sdk::contest::ContestTime::new(clock.clone(), now_ms)
                    .with_bounds(*lag, *overtime, *held);
            assert_eq!(
                closes_ms,
                contest_time.closes_at_ms(),
                "closes, overtime {overtime}, held {held:?}, pauses {paused:?}, at {instant}"
            );
            let elapsed: i64 = row.try_get("", "elapsed").unwrap();
            let expected = clock.elapsed_ms(now_ms);
            assert_eq!(elapsed, expected, "pauses {paused:?}, at {instant}");
            let end_ms: i64 = row.try_get("", "end_ms").unwrap();
            let expected_end = clock.end_at_ms(now_ms);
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
