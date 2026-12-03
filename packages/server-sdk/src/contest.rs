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
}

/// The contest's problems in the contest's order, each with the label the
/// contest gives it. A board names its columns by these labels, as the host's
/// own contest pages do.
#[cfg(feature = "guest")]
pub fn problems(host: &crate::sdk::Host, contest_id: i32) -> Result<Vec<ContestProblem>, SdkError> {
    let mut p = crate::db::Params::new();
    let sql = format!(
        "SELECT problem_id, label FROM contest_problem WHERE contest_id = {} ORDER BY position",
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

/// [`elapsed_ms_sql`] on a contestant's own clock: counted from their own
/// start, the contest's start moved by their start offset, with only the
/// pauses after it taken out, exactly as
/// [`ContestClock::with_offset`](crate::types::ContestClock::with_offset)
/// computes it. `start_offset_seconds` is the SQL expression of their offset
/// (`contest_user.start_offset_seconds`; NULL counts as 0). A view that
/// places a contestant's submission on the clock (a penalty, a solve time, a
/// freeze cut, a tie-break) joins the registration once and reads
/// `{participant_elapsed_ms_sql("c", "cu.start_offset_seconds", "s.created_at")}`
/// with `LEFT JOIN contest_user cu ON cu.contest_id = s.contest_id AND
/// cu.user_id = s.user_id`.
///
/// A contest where nobody starts late (`contest.max_start_offset_seconds` is
/// 0) reads no offset: it is [`elapsed_ms_sql`].
pub fn participant_elapsed_ms_sql(contest: &str, start_offset_seconds: &str, at: &str) -> String {
    let start_ms = epoch_ms_sql(&format!("{contest}.start_time"));
    let offset_ms = format!(
        "(CASE WHEN {contest}.max_start_offset_seconds = 0 THEN 0 \
           ELSE COALESCE({start_offset_seconds}, 0)::bigint * 1000 END)"
    );
    elapsed_from_sql(contest, &format!("({start_ms} + {offset_ms})"), at)
}

/// [`elapsed_ms_sql`] from the start `start_ms`, a SQL `bigint` of epoch
/// milliseconds.
fn elapsed_from_sql(contest: &str, start_ms: &str, at: &str) -> String {
    let at_ms = epoch_ms_sql(at);
    format!(
        "(({at_ms} - {start_ms} - CASE WHEN {contest}.pauses = '[]'::jsonb THEN 0 \
           ELSE COALESCE((SELECT SUM(GREATEST(0, \
             LEAST(COALESCE((p->>'ended_ms')::bigint, {at_ms}), {at_ms}) \
             - GREATEST((p->>'started_ms')::bigint, {start_ms}))) \
           FROM jsonb_array_elements({contest}.pauses) p)::bigint, 0) END)::float8)"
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
/// moved by its latest contestant's start offset
/// (`contest.max_start_offset_seconds`), so it runs until every contestant
/// has had its full length. A plugin that holds something while the contest
/// runs for anyone compares against this.
pub fn closes_ms_sql(contest: &str, now: &str) -> String {
    format!(
        "({} + {contest}.max_start_offset_seconds::float8 * 1000)",
        end_ms_sql(contest, now)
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
    /// The largest start offset in the contest, in milliseconds: how much
    /// later than the contest's start its latest contestant started.
    pub latest_start_offset_ms: i64,
}

impl ContestTime {
    /// `clock` as of the database clock's `now_ms`, in a contest whose latest
    /// contestant started `latest_start_offset_ms` late (0 when everyone
    /// starts together).
    pub fn new(
        clock: crate::types::ContestClock,
        now_ms: i64,
        latest_start_offset_ms: i64,
    ) -> Self {
        ContestTime {
            clock,
            now_ms,
            latest_start_offset_ms,
        }
    }

    /// `self` on the clock of a contestant who starts `start_offset_ms` late
    /// ([`ContestClock::with_offset`](crate::types::ContestClock::with_offset)).
    pub fn with_offset(&self, start_offset_ms: i64) -> Self {
        ContestTime {
            clock: self.clock.with_offset(start_offset_ms),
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

    /// The contest time every contestant's own clock has passed now, however
    /// late they started: the contest time now less the largest start offset.
    /// A result ranked on contest time (a first solve) that no later starter
    /// can still beat is one at or before it. Read it from `clock` (a `guest`
    /// feature function), whose clock is the contest's own.
    pub fn settled_elapsed_ms(&self) -> i64 {
        self.now_elapsed_ms() - self.latest_start_offset_ms
    }

    /// Whether now is inside the clock's window: from its start up to its
    /// end as moved by the pauses so far. On `participant_clock`'s answer (a
    /// `guest` feature function) this is the contestant's own window, which
    /// can close while the contest's phase still runs for a later starter.
    pub fn within_window(&self) -> bool {
        self.clock.start_ms <= self.now_ms && self.now_ms < self.clock.end_at_ms(self.now_ms)
    }
}

/// The SQL that reads [`ContestTime`] of the contest with id `$1` (bound by
/// the caller): one row, or none for a contest that does not exist.
pub fn contest_time_sql(contest_id_placeholder: &str) -> String {
    format!(
        "SELECT {start}::bigint AS start_ms, {end}::bigint AS end_ms, \
                {now}::bigint AS now_ms, pauses, \
                max_start_offset_seconds::bigint AS latest_start_offset_seconds \
         FROM contest WHERE id = {contest_id_placeholder}",
        start = epoch_ms_sql("start_time"),
        end = epoch_ms_sql("end_time"),
        now = epoch_ms_sql("NOW()"),
    )
}

/// The clock of the contest `contest_id`, with the database clock's now: one
/// statement. Contest time, the end and where a window such as a scoreboard
/// freeze starts all come from it, so they take the contest's pauses into
/// account; a plugin never subtracts `start_time` itself.
#[cfg(feature = "guest")]
pub fn clock(host: &crate::sdk::Host, contest_id: i32) -> Result<ContestTime, SdkError> {
    #[derive(serde::Deserialize)]
    struct Row {
        start_ms: i64,
        end_ms: i64,
        now_ms: i64,
        pauses: crate::types::ContestPauses,
        #[serde(default)]
        latest_start_offset_seconds: i64,
    }
    let mut p = crate::db::Params::new();
    let sql = contest_time_sql(&p.bind(contest_id));
    let row: Row = host
        .db
        .query_one_with_args(&sql, &p.into_args())?
        .ok_or_else(|| SdkError::Other(format!("contest {contest_id} does not exist")))?;
    Ok(ContestTime {
        clock: crate::types::ContestClock::new(row.start_ms, row.end_ms, row.pauses.0),
        now_ms: row.now_ms,
        latest_start_offset_ms: row.latest_start_offset_seconds * 1000,
    })
}

/// The SQL that reads [`ContestTime`] of the contestant with user id `$2` in
/// the contest with id `$1` (both bound by the caller), with their start
/// offset in `start_offset_seconds` (0 for anyone not registered).
pub fn participant_time_sql(contest_id_placeholder: &str, user_id_placeholder: &str) -> String {
    format!(
        "SELECT {start}::bigint AS start_ms, {end}::bigint AS end_ms, \
                {now}::bigint AS now_ms, pauses, \
                max_start_offset_seconds::bigint AS latest_start_offset_seconds, \
                COALESCE((SELECT cu.start_offset_seconds FROM contest_user cu \
                  WHERE cu.contest_id = contest.id AND cu.user_id = {user_id_placeholder}), 0) \
                  AS start_offset_seconds \
         FROM contest WHERE id = {contest_id_placeholder}",
        start = epoch_ms_sql("start_time"),
        end = epoch_ms_sql("end_time"),
        now = epoch_ms_sql("NOW()"),
    )
}

/// [`clock`] for one contestant: the clock from their own start, moved by
/// their start offset, with only the pauses after it
/// ([`ContestClock::with_offset`](crate::types::ContestClock::with_offset)).
/// A contestant's own contest time (tokens that regenerate, a personal
/// countdown) comes from it. One statement.
#[cfg(feature = "guest")]
pub fn participant_clock(
    host: &crate::sdk::Host,
    contest_id: i32,
    user_id: i32,
) -> Result<ContestTime, SdkError> {
    #[derive(serde::Deserialize)]
    struct Row {
        start_ms: i64,
        end_ms: i64,
        now_ms: i64,
        pauses: crate::types::ContestPauses,
        #[serde(default)]
        latest_start_offset_seconds: i64,
        start_offset_seconds: i32,
    }
    let mut p = crate::db::Params::new();
    let contest = p.bind(contest_id);
    let user = p.bind(user_id);
    let sql = participant_time_sql(&contest, &user);
    let row: Row = host
        .db
        .query_one_with_args(&sql, &p.into_args())?
        .ok_or_else(|| SdkError::Other(format!("contest {contest_id} does not exist")))?;
    Ok(ContestTime {
        clock: crate::types::ContestClock::new(row.start_ms, row.end_ms, row.pauses.0)
            .with_offset(i64::from(row.start_offset_seconds) * 1000),
        now_ms: row.now_ms,
        latest_start_offset_ms: row.latest_start_offset_seconds * 1000,
    })
}
