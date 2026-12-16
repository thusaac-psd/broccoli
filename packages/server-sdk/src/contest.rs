//! Contest helpers for plugins. A route's contest, its phase and the
//! caller's access to it come from the host (`PluginHttpRequest::contest`),
//! never from plugin SQL.

#[cfg(feature = "guest")]
use crate::error::SdkError;

/// The contest's `contest` config namespace as the plugin's config type, with
/// the schema's defaults filled in by the host.
#[cfg(feature = "guest")]
pub fn load_config<T: serde::de::DeserializeOwned>(
    host: &crate::sdk::Host,
    contest_id: i32,
) -> Result<T, SdkError> {
    host.config.get_contest(contest_id, "contest")?.parse()
}

/// The SQL condition that submission row `alias` holds its standing result:
/// its status is terminal. The host projects a submission's current
/// judgement onto its row, but keeps a result that may still change (one in
/// flight, or a system error the retry may still take back) at a status that
/// is not terminal, so a view that reads what a submission scored reads only
/// rows this holds for.
pub fn standing_result(alias: &str) -> String {
    format!(
        "{alias}.status IN {}",
        crate::types::StatusPhase::Terminal.sql_list()
    )
}

/// The SQL condition that the result of some submission in `scope` may
/// still change, `scope` being a condition on submission row `s`: one does
/// not hold its standing result yet, or a rejudge of one is running, whose
/// judgement replaces the standing result once it is final
/// (`submission_judgement.apply_when_final`). The rejudges are found from
/// the waiting ones, which the host indexes, not probed per submission.
pub fn results_may_change_in(scope: &str) -> String {
    format!(
        "(EXISTS (SELECT 1 FROM submission s WHERE {scope} AND NOT ({standing})) \
          OR EXISTS (SELECT 1 FROM submission_judgement rj \
                     JOIN submission s ON s.id = rj.submission_id \
                     WHERE rj.apply_when_final AND {scope}))",
        standing = standing_result("s"),
    )
}

/// Whether a view computed from the contest's results, such as its board, may
/// still change: the contest has not ended, or the result of one of its
/// submissions may still change ([`results_may_change_in`]), as that of a
/// submission made in the last minute, or of one rejudged, does after the end.
/// A board polls while this holds; it reads the database only once the
/// contest has ended.
#[cfg(feature = "guest")]
pub fn results_may_change(
    host: &crate::sdk::Host,
    contest_id: i32,
    phase: crate::types::ContestPhase,
) -> Result<bool, SdkError> {
    if !phase.has_ended() {
        return Ok(true);
    }
    #[derive(serde::Deserialize)]
    struct Pending {
        pending: bool,
    }
    let mut p = crate::db::Params::new();
    let sql = format!(
        "SELECT {} AS pending",
        results_may_change_in(&format!("s.contest_id = {}", p.bind(contest_id))),
    );
    Ok(host
        .db
        .query_one_with_args::<Pending>(&sql, &p.into_args())?
        .is_some_and(|row| row.pending))
}

/// One problem of a contest, as the contest names it.
#[cfg(feature = "guest")]
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ContestProblem {
    pub problem_id: i32,
    /// The contest's label for the problem, which the host requires and
    /// every view of the contest shows.
    pub label: String,
    /// The problem's own title.
    pub title: String,
}

/// The contest's problems in the contest's order, each with the label the
/// contest gives it. A board names its columns by these labels, as the host's
/// own contest pages do.
#[cfg(feature = "guest")]
pub fn problems(host: &crate::sdk::Host, contest_id: i32) -> Result<Vec<ContestProblem>, SdkError> {
    let mut p = crate::db::Params::new();
    let sql = format!(
        "SELECT cp.problem_id, cp.label, p.title FROM contest_problem cp \
         JOIN problem p ON p.id = cp.problem_id \
         WHERE cp.contest_id = {} ORDER BY cp.position",
        p.bind(contest_id)
    );
    host.db.query_with_args(&sql, &p.into_args())
}

/// The SQL expression of epoch milliseconds of the SQL instant `at`, whole
/// (floored), as the host stores every contest instant, as a `bigint`.
///
/// `date_part` reads the instant as `float8` seconds, which holds its
/// microseconds to within a quarter of one, so rounding to whole microseconds
/// is exact and integer division floors to the millisecond. It is as cheap
/// per row as subtracting two timestamps, where `EXTRACT`'s exact `numeric`
/// is several times dearer on a board's rows.
fn epoch_ms_sql(at: &str) -> String {
    format!("((date_part('epoch', {at}) * 1000000)::bigint / 1000)")
}

/// The SQL expression of the instant `at` in whole epoch milliseconds
/// (`bigint`), floored as the host keeps every contest instant. A board that
/// places many submissions on the contest's clock selects each one's
/// `instant_ms_sql("s.created_at")`, reads `clock` (a `guest` feature
/// function) once, and maps each with
/// [`ContestClock::elapsed_ms`](crate::types::ContestClock::elapsed_ms): the
/// query then costs the same however often the contest paused. Contest time
/// never decreases as wall time passes, so an aggregate or an order over the
/// instants (a first solve, a latest submission) is the same over the contest
/// times: `elapsed(MIN(created_at))` is `MIN(elapsed(created_at))`.
pub fn instant_ms_sql(at: &str) -> String {
    epoch_ms_sql(at)
}

/// The contest time, in whole milliseconds (`float8`), of the SQL instant
/// `at` in the contest whose row is aliased `contest`: the time since its
/// start with its pauses taken out, exactly as
/// [`ContestClock::elapsed_ms`](crate::types::ContestClock::elapsed_ms)
/// computes it. Negative before the start. A view that places submissions
/// on the contest's clock (a penalty, a freeze cut, a tie-break)
/// reads it as `{elapsed_ms_sql("c", "s.created_at")} AS elapsed_ms` with
/// `JOIN contest c ON c.id = s.contest_id`, and the clock's own instants
/// through `clock`.
///
/// A contest that never paused reads no pauses: the expression is the plain
/// difference, so the boards' per-row cost is unchanged until a pause.
pub fn elapsed_ms_sql(contest: &str, at: &str) -> String {
    elapsed_from_sql(contest, &epoch_ms_sql(&format!("{contest}.start_time")), at)
}

/// [`elapsed_ms_sql`] on a contestant's own clock, exactly as
/// [`ContestClock::for_participant`](crate::types::ContestClock::for_participant)
/// computes it: counted from their own start (the contest's moved by their
/// late start), with the contest's pauses after it and their own pauses taken
/// out, a moment in both counted once. `cu` is the alias of their
/// registration row (`contest_user`), which may be NULL (a `LEFT JOIN` that
/// found none counts as on time). A view that places a contestant's
/// submission on the clock (a penalty, a solve time, a freeze cut, a
/// tie-break) joins the registration once and reads
/// `{participant_elapsed_ms_sql("c", "cu", "s.created_at")}` with
/// `LEFT JOIN contest_user cu ON cu.contest_id = s.contest_id AND
/// cu.user_id = s.user_id`.
///
/// A contest where nobody starts late or was paused alone
/// (`contest.latest_lag_ms` is 0 and nobody is paused now) reads no
/// registration: it is [`elapsed_ms_sql`]. Extra time moves only an end, so
/// it never changes a contest time.
pub fn participant_elapsed_ms_sql(contest: &str, cu: &str, at: &str) -> String {
    let start_ms = epoch_ms_sql(&format!("{contest}.start_time"));
    let own_start = format!("({start_ms} + COALESCE({cu}.start_offset_seconds, 0)::bigint * 1000)");
    let at_ms = epoch_ms_sql(at);
    let own_pauses = format!("COALESCE({cu}.pauses, '[]'::jsonb)");
    let contest_pauses = format!("{contest}.pauses");
    let both_paused = format!(
        "(CASE WHEN {contest}.pauses = '[]'::jsonb OR {own_pauses} = '[]'::jsonb THEN 0 \
           ELSE COALESCE((SELECT SUM(GREATEST(0, \
             LEAST(COALESCE((p->>'ended_ms')::bigint, {at_ms}), \
                   COALESCE((q->>'ended_ms')::bigint, {at_ms}), {at_ms}) \
             - GREATEST((p->>'started_ms')::bigint, (q->>'started_ms')::bigint, {own_start}))) \
           FROM jsonb_array_elements({contest}.pauses) p, \
                jsonb_array_elements({own_pauses}) q)::bigint, 0) END)"
    );
    format!(
        "(CASE WHEN {contest}.latest_lag_ms = 0 AND {contest}.held_since_ms IS NULL \
           THEN {plain} \
           ELSE ({at_ms} - {own_start} - {contest_paused} - {own_paused} + {both_paused})::float8 END)",
        plain = elapsed_ms_sql(contest, at),
        contest_paused = overlap_sum_sql(&contest_pauses, &own_start, &at_ms),
        own_paused = overlap_sum_sql(&own_pauses, &own_start, &at_ms),
    )
}

/// The milliseconds, as a SQL `bigint`, of the pauses in the JSON array
/// `pauses` that fall in `[from_ms, at_ms)`; a pause still going counts
/// until `at_ms`.
fn overlap_sum_sql(pauses: &str, from_ms: &str, at_ms: &str) -> String {
    format!(
        "(CASE WHEN {pauses} = '[]'::jsonb THEN 0 \
           ELSE COALESCE((SELECT SUM(GREATEST(0, \
             LEAST(COALESCE((p->>'ended_ms')::bigint, {at_ms}), {at_ms}) \
             - GREATEST((p->>'started_ms')::bigint, {from_ms}))) \
           FROM jsonb_array_elements({pauses}) p)::bigint, 0) END)"
    )
}

/// [`elapsed_ms_sql`] from the start `start_ms`, a SQL `bigint` of epoch
/// milliseconds.
fn elapsed_from_sql(contest: &str, start_ms: &str, at: &str) -> String {
    let at_ms = epoch_ms_sql(at);
    format!(
        "(({at_ms} - {start_ms} - {})::float8)",
        overlap_sum_sql(&format!("{contest}.pauses"), start_ms, &at_ms)
    )
}

/// The JSON object of [`ParticipantTime`](crate::types::ParticipantTime) of
/// the registration row aliased `cu` (`contest_user`), as a SQL `jsonb`; a
/// NULL row (a `LEFT JOIN` that found none) is on time. A board that places
/// each contestant on their own clock in Rust selects it once per
/// contestant and maps with
/// [`ContestClock::for_participant`](crate::types::ContestClock::for_participant).
pub fn participant_time_sql(cu: &str) -> String {
    format!(
        "jsonb_build_object('start_offset_ms', COALESCE({cu}.start_offset_seconds, 0)::bigint * 1000, \
                            'extra_ms', COALESCE({cu}.extra_seconds, 0)::bigint * 1000, \
                            'pauses', COALESCE({cu}.pauses, '[]'::jsonb))"
    )
}

/// The SQL that reads every contestant of contest `$1` (bound by the
/// caller) timed other than the contest, one row each: `user_id` and
/// `participant_time` ([`participant_time_sql`]). A board reads it once and
/// places each contestant on their own clock; everyone it leaves out is on
/// the contest's (`ParticipantTime::default()`). It reads only the partial
/// index of such rows, so it costs nothing while everyone is on time.
pub fn participant_times_sql(contest_id_placeholder: &str) -> String {
    format!(
        "SELECT cu.user_id, {} AS participant_time FROM contest_user cu \
         WHERE cu.contest_id = {contest_id_placeholder} AND {}",
        participant_time_sql("cu"),
        participant_time_differs_sql("cu"),
    )
}

/// Every contestant of `contest_id` timed other than the contest
/// ([`participant_times_sql`]), by user id: one statement.
#[cfg(feature = "guest")]
pub fn participant_times(
    host: &crate::sdk::Host,
    contest_id: i32,
) -> Result<std::collections::HashMap<i32, crate::types::ParticipantTime>, SdkError> {
    #[derive(serde::Deserialize)]
    struct Row {
        user_id: i32,
        participant_time: crate::types::ParticipantTime,
    }
    let mut p = crate::db::Params::new();
    let sql = participant_times_sql(&p.bind(contest_id));
    let rows: Vec<Row> = host.db.query_with_args(&sql, &p.into_args())?;
    Ok(rows
        .into_iter()
        .map(|r| (r.user_id, r.participant_time))
        .collect())
}

/// The SQL condition that the registration row aliased `cu` is timed other
/// than the contest (a late start, extra time or a pause of its own): the
/// rows a reader of every contestant's own window needs to read one by one.
pub fn participant_time_differs_sql(cu: &str) -> String {
    format!(
        "({cu}.start_offset_seconds <> 0 OR {cu}.extra_seconds <> 0 OR {cu}.pauses <> '[]'::jsonb)"
    )
}

/// The end, in whole epoch milliseconds (`float8`), of the contest whose row
/// is aliased `contest`, as of the SQL instant `now`: its scheduled end moved
/// by every pause after its start, one still going counted until `now`,
/// exactly as [`ContestClock::end_at_ms`](crate::types::ContestClock::end_at_ms)
/// computes it. A plugin that closes something at the contest's end compares
/// against this, never against `end_time`.
pub fn end_ms_sql(contest: &str, now: &str) -> String {
    let now_ms = epoch_ms_sql(now);
    let start_ms = epoch_ms_sql(&format!("{contest}.start_time"));
    let end_ms = epoch_ms_sql(&format!("{contest}.end_time"));
    format!(
        "(({end_ms} + CASE WHEN {contest}.pauses = '[]'::jsonb THEN 0 \
           ELSE COALESCE((SELECT SUM(GREATEST(0, \
             COALESCE((p->>'ended_ms')::bigint, {now_ms}) \
             - GREATEST((p->>'started_ms')::bigint, {start_ms}))) \
           FROM jsonb_array_elements({contest}.pauses) p)::bigint, 0) END)::float8)"
    )
}

/// When the contest whose row is aliased `contest` stops running, in whole
/// epoch milliseconds (`float8`), as of the SQL instant `now`: [`end_ms_sql`]
/// moved by the most time any contestant runs past it
/// (`contest.latest_overtime_ms`: a late start, extra time and their own
/// pauses), and, while a contestant is paused alone, by how long they have
/// been, so it runs until every contestant has had their full time. A plugin
/// that holds something while the contest runs for anyone compares against
/// this. It is [`ContestTime::closes_at_ms`].
pub fn closes_ms_sql(contest: &str, now: &str) -> String {
    format!(
        "({} + {contest}.latest_overtime_ms::float8 + {})",
        end_ms_sql(contest, now),
        held_growth_sql(contest, now)
    )
}

/// How far a contestant paused alone right now moves the contest's latest
/// end and lag as of the SQL instant `now`, in milliseconds (`float8`): the
/// time since the earliest such pause began (`contest.held_since_ms`), 0
/// while nobody is.
fn held_growth_sql(contest: &str, now: &str) -> String {
    format!(
        "(CASE WHEN {contest}.held_since_ms IS NULL THEN 0 \
           ELSE GREATEST(0, {} - {contest}.held_since_ms)::float8 END)",
        epoch_ms_sql(now)
    )
}

/// A contest's clock and the platform clock's now, read together. Built by
/// [`ContestTime::new`] (or read by `clock`), so a field added later does not
/// break a plugin that builds one; its fields stay public to read and set.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ContestTime {
    pub clock: crate::types::ContestClock,
    /// The database clock's now, in epoch milliseconds.
    pub now_ms: i64,
    /// The most any contestant's own clock trails the contest's, in
    /// milliseconds, from late starts and finished pauses of their own
    /// (`contest.latest_lag_ms`).
    pub latest_lag_ms: i64,
    /// The most any contestant runs past the contest's end, in milliseconds,
    /// from late starts, extra time and finished pauses of their own
    /// (`contest.latest_overtime_ms`).
    pub latest_overtime_ms: i64,
    /// When the earliest pause of a contestant alone that is still going
    /// began, in epoch milliseconds (`contest.held_since_ms`).
    pub held_since_ms: Option<i64>,
}

impl ContestTime {
    /// `clock` as of the database clock's `now_ms`, in a contest where every
    /// contestant is timed as the contest.
    pub fn new(clock: crate::types::ContestClock, now_ms: i64) -> Self {
        ContestTime {
            clock,
            now_ms,
            latest_lag_ms: 0,
            latest_overtime_ms: 0,
            held_since_ms: None,
        }
    }

    /// `self` with its contestants' bounds: the most any trails the contest
    /// and runs past its end, and when the earliest pause of one alone that
    /// is still going began.
    pub fn with_bounds(
        mut self,
        latest_lag_ms: i64,
        latest_overtime_ms: i64,
        held_since_ms: Option<i64>,
    ) -> Self {
        self.latest_lag_ms = latest_lag_ms;
        self.latest_overtime_ms = latest_overtime_ms;
        self.held_since_ms = held_since_ms;
        self
    }

    /// `self` on the clock of one contestant
    /// ([`ContestClock::for_participant`](crate::types::ContestClock::for_participant)).
    pub fn for_participant(&self, time: &crate::types::ParticipantTime) -> Self {
        ContestTime {
            clock: self.clock.for_participant(time),
            ..self.clone()
        }
    }

    /// The contest time now ([`ContestClock::elapsed_ms`](crate::types::ContestClock::elapsed_ms)).
    pub fn now_elapsed_ms(&self) -> i64 {
        self.clock.elapsed_ms(self.now_ms)
    }

    /// The wall instant, in epoch milliseconds, the contest time reaches
    /// `elapsed_ms`, as known now.
    pub fn wall_ms(&self, elapsed_ms: i64) -> i64 {
        self.clock.wall_ms(elapsed_ms, self.now_ms)
    }

    /// How long a contestant paused alone right now has been, at the most.
    fn held_growth_ms(&self) -> i64 {
        self.held_since_ms
            .map_or(0, |since| (self.now_ms - since).max(0))
    }

    /// The contest time every contestant's own clock has passed now, however
    /// late they started or long they stood paused alone: the contest time
    /// now less the most any trails it. A result ranked on contest time (a
    /// first solve) that no other contestant can still beat is one at or
    /// before it. Read it from `clock` (a `guest` feature function), whose
    /// clock is the contest's own.
    pub fn settled_elapsed_ms(&self) -> i64 {
        self.now_elapsed_ms() - self.latest_lag_ms - self.held_growth_ms()
    }

    /// When the contest stops running for its last contestant, in epoch
    /// milliseconds, as known now: its end moved by its pauses and by the
    /// most any contestant runs past it. It is [`closes_ms_sql`].
    pub fn closes_at_ms(&self) -> i64 {
        self.clock.end_at_ms(self.now_ms) + self.latest_overtime_ms + self.held_growth_ms()
    }

    /// Whether now is inside the clock's window: from its start up to its
    /// end as moved by the pauses so far. On `participant_clock`'s answer (a
    /// `guest` feature function) this is the contestant's own window, which
    /// can close while the contest's phase still runs for another contestant.
    pub fn within_window(&self) -> bool {
        self.clock.start_ms <= self.now_ms && self.now_ms < self.clock.end_at_ms(self.now_ms)
    }

    /// Whether the clock's contestant may act now: inside their window and
    /// their clock not standing (a contest pause, or one of theirs alone on
    /// `participant_clock`'s answer), the rule the host submits by.
    pub fn may_act(&self) -> bool {
        self.within_window() && !self.clock.paused_at(self.now_ms)
    }
}

/// The columns of [`ContestTime`] of the contest row aliased `c`: its clock,
/// the database's now and its contestants' bounds.
fn contest_time_columns(c: &str) -> String {
    format!(
        "{start}::bigint AS start_ms, {end}::bigint AS end_ms, \
         {now}::bigint AS now_ms, {c}.pauses, \
         {c}.latest_lag_ms, {c}.latest_overtime_ms, {c}.held_since_ms",
        start = epoch_ms_sql(&format!("{c}.start_time")),
        end = epoch_ms_sql(&format!("{c}.end_time")),
        now = epoch_ms_sql("NOW()"),
    )
}

/// One row of [`contest_time_sql`] or [`participant_clock_sql`].
#[derive(serde::Deserialize)]
pub struct ContestTimeRow {
    start_ms: i64,
    end_ms: i64,
    now_ms: i64,
    pauses: crate::types::ContestPauses,
    latest_lag_ms: i64,
    latest_overtime_ms: i64,
    held_since_ms: Option<i64>,
    #[serde(default)]
    participant_time: Option<crate::types::ParticipantTime>,
}

impl ContestTimeRow {
    /// The contest's time: on the contestant's own clock when the row read
    /// one ([`participant_clock_sql`]).
    pub fn time(self) -> ContestTime {
        let time = ContestTime::new(
            crate::types::ContestClock::new(self.start_ms, self.end_ms, self.pauses.0),
            self.now_ms,
        )
        .with_bounds(
            self.latest_lag_ms,
            self.latest_overtime_ms,
            self.held_since_ms,
        );
        match &self.participant_time {
            Some(own) => time.for_participant(own),
            None => time,
        }
    }
}

/// The SQL that reads [`ContestTimeRow`] of the contest with id `$1` (bound
/// by the caller): one row, or none for a contest that does not exist.
pub fn contest_time_sql(contest_id_placeholder: &str) -> String {
    format!(
        "SELECT {} FROM contest c WHERE c.id = {contest_id_placeholder}",
        contest_time_columns("c")
    )
}

/// The clock of the contest `contest_id`, with the database clock's now: one
/// statement. Contest time, the end and where a window such as a scoreboard
/// freeze starts all come from it, so they take the contest's pauses into
/// account; a plugin never subtracts `start_time` itself.
#[cfg(feature = "guest")]
pub fn clock(host: &crate::sdk::Host, contest_id: i32) -> Result<ContestTime, SdkError> {
    let mut p = crate::db::Params::new();
    let sql = contest_time_sql(&p.bind(contest_id));
    let row: ContestTimeRow = host
        .db
        .query_one_with_args(&sql, &p.into_args())?
        .ok_or_else(|| SdkError::Other(format!("contest {contest_id} does not exist")))?;
    Ok(row.time())
}

/// The SQL that reads [`ContestTimeRow`] of the contestant with user id `$2`
/// in the contest with id `$1` (both bound by the caller), with their own
/// time (on time for anyone not registered).
pub fn participant_clock_sql(contest_id_placeholder: &str, user_id_placeholder: &str) -> String {
    format!(
        "SELECT {}, {} AS participant_time \
         FROM contest c \
         LEFT JOIN contest_user cu ON cu.contest_id = c.id AND cu.user_id = {user_id_placeholder} \
         WHERE c.id = {contest_id_placeholder}",
        contest_time_columns("c"),
        participant_time_sql("cu"),
    )
}

/// [`clock`] for one contestant: the clock from their own start, with their
/// extra time and their own pauses
/// ([`ContestClock::for_participant`](crate::types::ContestClock::for_participant)).
/// A contestant's own contest time (tokens that regenerate, a personal
/// countdown, whether they may act now) comes from it. One statement.
#[cfg(feature = "guest")]
pub fn participant_clock(
    host: &crate::sdk::Host,
    contest_id: i32,
    user_id: i32,
) -> Result<ContestTime, SdkError> {
    let mut p = crate::db::Params::new();
    let contest = p.bind(contest_id);
    let user = p.bind(user_id);
    let sql = participant_clock_sql(&contest, &user);
    let row: ContestTimeRow = host
        .db
        .query_one_with_args(&sql, &p.into_args())?
        .ok_or_else(|| SdkError::Other(format!("contest {contest_id} does not exist")))?;
    Ok(row.time())
}
