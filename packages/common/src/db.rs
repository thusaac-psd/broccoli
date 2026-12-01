//! The single builder for every Postgres pool the server and the worker open.
//!
//! Every pool goes through [`pg_connect_options`] (per-connection session
//! settings) and [`PgPoolSpec`] (pool shape), so a robustness setting added here
//! reaches all of them at once instead of drifting across hand-rolled
//! `ConnectOptions` blocks.
//!
//! What the session settings buy, and what they cannot:
//!
//! - `statement_timeout` makes the *database* abort a statement that runs too
//!   long, so a slow query or a lock pile-up surfaces as an error instead of a
//!   stuck caller. Boot DDL opts out (see [`PgSession::unbounded`]), keeping every other setting.
//! - `tcp_keepalives_*` make the *database* notice a client that vanished
//!   without a FIN (power loss, cable pull) within about a minute, which frees
//!   its connection slot and every lock it held, including the boot advisory
//!   lock.
//! - Neither helps the *client* when the database host itself disappears while
//!   a query is in flight: sqlx exposes no socket options, so the client read
//!   waits for the kernel's retransmission budget. Callers that must not wedge
//!   (background loops, the worker's task cache) bound their calls with
//!   [`crate::deadline::bounded`] instead.

use std::time::Duration;

use sea_orm::sqlx::ConnectOptions as _;
use sea_orm::sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sea_orm::{DbErr, RuntimeErr, SqlxPostgresConnector};

mod handle;
mod reachability;
pub use handle::{DatabaseConnection, DatabaseTransaction, PoolConnections, PooledConnection};

/// Default server-side `statement_timeout`. Matches the HTTP `TimeoutLayer`: a
/// handler's statement cannot usefully outlive the request that issued it.
pub const DEFAULT_STATEMENT_TIMEOUT_SECS: u64 = 60;

/// Serde default for the `database.statement_timeout_secs` key of both binaries.
pub fn default_statement_timeout_secs() -> u64 {
    DEFAULT_STATEMENT_TIMEOUT_SECS
}

/// Serde default for the `database.tcp_keepalives` key of both binaries.
pub fn default_tcp_keepalives() -> bool {
    true
}

/// Server-side keepalive: first probe after 30 s idle, then every 10 s, give up
/// after 3 misses. A vanished client is reaped in about 60 s.
const TCP_KEEPALIVES: [(&str, &str); 3] = [
    ("tcp_keepalives_idle", "30"),
    ("tcp_keepalives_interval", "10"),
    ("tcp_keepalives_count", "3"),
];

/// Every session setting the host may enforce through startup `options`. A
/// session-level `SET` of one of these from untrusted SQL (plugin raw SQL)
/// would outlive the call on a pooled connection and silently lift the bound
/// for whoever reuses it, so the plugin SQL guard refuses it (see
/// `server::host_funcs::sql`).
pub const ENFORCED_SESSION_SETTINGS: [&str; 5] = [
    "statement_timeout",
    TCP_KEEPALIVES[0].0,
    TCP_KEEPALIVES[1].0,
    TCP_KEEPALIVES[2].0,
    CLIENT_CHECK_INTERVAL,
];

/// The session setting that has a backend running a statement check that its
/// client is still connected ([`PgSession::client_check_interval`]).
pub const CLIENT_CHECK_INTERVAL: &str = "client_connection_check_interval";

/// Per-connection session settings applied at connect time (startup
/// `options`), so they hold for every physical connection in the pool,
/// including ones opened after a reconnect.
///
/// Only enabled settings are sent: with `statement_timeout_secs = 0` and
/// `tcp_keepalives = false` no startup `options` parameter is sent at all,
/// which is what a PgBouncer in front of Postgres needs unless it lists
/// `options` in `ignore_startup_parameters` (configure the bounds on the
/// Postgres role instead in that setup).
#[derive(Debug, Clone)]
pub struct PgSession {
    /// Shown in `pg_stat_activity.application_name`, e.g. `broccoli-server`.
    pub application_name: &'static str,
    /// `None` sends no timeout (the server or role default applies).
    pub statement_timeout: Option<Duration>,
    /// Send the server-side keepalive settings.
    pub tcp_keepalives: bool,
    /// How often a backend running a statement checks that its client is
    /// still connected (`client_connection_check_interval`), so a statement
    /// whose connection the client closed stops and rolls back; `None` sends
    /// none (the backend never checks). Only some platforms take it.
    pub client_check_interval: Option<Duration>,
}

impl PgSession {
    /// A session bounded by the configured `statement_timeout_secs` (`0`
    /// sends none), with keepalives when `tcp_keepalives` is set.
    pub fn new(
        application_name: &'static str,
        statement_timeout_secs: u64,
        tcp_keepalives: bool,
    ) -> Self {
        Self {
            application_name,
            statement_timeout: (statement_timeout_secs > 0)
                .then(|| Duration::from_secs(statement_timeout_secs)),
            tcp_keepalives,
            client_check_interval: None,
        }
    }

    /// This session without its statement timeout, for known long statements
    /// such as migrations and boot backfills; every other setting, the
    /// keepalives the operator chose included, is kept. Callers that must
    /// also override a role-level default run `SET statement_timeout = 0`
    /// themselves (see the server's boot session).
    pub fn unbounded(self) -> Self {
        Self {
            statement_timeout: None,
            ..self
        }
    }

    /// Whether the session sends startup `options` at all: an operator who
    /// puts a pooler such as PgBouncer in front of Postgres turns every bound
    /// off so it sends none.
    pub fn sends_startup_options(&self) -> bool {
        !self.startup_options().is_empty()
    }

    /// The startup `options` to send; empty when every bound is disabled.
    fn startup_options(&self) -> Vec<(String, String)> {
        let keepalives = TCP_KEEPALIVES
            .iter()
            .filter(|_| self.tcp_keepalives)
            .map(|(k, v)| (k.to_string(), v.to_string()));
        let timeout = self
            .statement_timeout
            .map(|d| ("statement_timeout".to_string(), d.as_millis().to_string()));
        let check = self
            .client_check_interval
            .map(|d| (CLIENT_CHECK_INTERVAL.to_string(), d.as_millis().to_string()));
        let mut options: Vec<(String, String)> = keepalives.chain(timeout).chain(check).collect();
        // JIT compiles a plan priced above `jit_above_cost`, and the planner
        // prices the server's statements over its small, rarely analyzed
        // tables far above what they cost to run. A session that sends
        // options at all asks for JIT off. The statements that depend on it
        // (the fleet predicates, the server's `providers::JitOff`) turn it
        // off in their own transaction, which holds behind a pooler that
        // takes no options.
        if !options.is_empty() {
            options.push(("jit".to_string(), "off".to_string()));
        }
        options
    }
}

/// Parse `url` and apply the session settings. Statement logging is disabled
/// (sqlx would otherwise log every statement at INFO).
pub fn pg_connect_options(url: &str, session: &PgSession) -> Result<PgConnectOptions, DbErr> {
    let mut options = url
        .parse::<PgConnectOptions>()
        .map_err(sqlx_err)?
        .disable_statement_logging()
        .application_name(session.application_name);
    // `options()` creates the startup parameter even for an empty iterator, so
    // only call it when there is something to send.
    let startup = session.startup_options();
    if !startup.is_empty() {
        options = options.options(startup);
    }
    Ok(options)
}

/// Pool shape. [`PgPoolSpec::new`] carries the defaults every long-lived pool
/// in the repo uses; tweak fields for special pools.
#[derive(Debug, Clone)]
pub struct PgPoolSpec {
    pub max_connections: u32,
    pub min_connections: u32,
    /// Bounds both connecting and waiting for a free connection.
    pub acquire_timeout: Duration,
    pub idle_timeout: Option<Duration>,
    pub max_lifetime: Option<Duration>,
    /// Ping a connection before handing it out, so a connection left desynced
    /// by a cancelled call (or broken by a DB restart) is discarded instead of
    /// failing the next statement.
    pub test_before_acquire: bool,
}

impl PgPoolSpec {
    pub fn new(max_connections: u32, min_connections: u32) -> Self {
        Self {
            max_connections,
            min_connections: min_connections.min(max_connections),
            acquire_timeout: Duration::from_secs(30),
            idle_timeout: Some(Duration::from_secs(600)),
            max_lifetime: Some(Duration::from_secs(1800)),
            test_before_acquire: true,
        }
    }

    /// One connection that is never recycled: the session (and any session
    /// level lock or setting) lives exactly as long as the pool.
    pub fn single_session() -> Self {
        Self {
            idle_timeout: None,
            max_lifetime: None,
            ..Self::new(1, 1)
        }
    }

    pub fn pool_options(&self) -> PgPoolOptions {
        PgPoolOptions::new()
            .max_connections(self.max_connections)
            .min_connections(self.min_connections)
            .acquire_timeout(self.acquire_timeout)
            .idle_timeout(self.idle_timeout)
            .max_lifetime(self.max_lifetime)
            .test_before_acquire(self.test_before_acquire)
    }
}

/// Wait until Postgres at `url` accepts a connection (see [`crate::boot`]).
/// One direct connection per attempt surfaces the real cause (refused,
/// unknown host, bad password) instead of a pool's bare "timed out".
pub async fn wait_until_reachable(url: &str, session: &PgSession) -> anyhow::Result<()> {
    use crate::boot::{Unreachable, wait_for};
    use sea_orm::sqlx::Connection;

    let options = pg_connect_options(url, session)?;
    let target = crate::redact::redact_url(url);
    wait_for("the database", &target, || async {
        match tokio::time::timeout(CONNECT_ATTEMPT, options.connect()).await {
            Ok(Ok(conn)) => {
                let _ = conn.close().await;
                Ok(())
            }
            Ok(Err(e)) if connect_error_is_fatal(&e) => Err(Unreachable::Fatal(e.to_string())),
            Ok(Err(e)) => Err(Unreachable::Transient(e.to_string())),
            Err(_) => Err(Unreachable::Transient(format!(
                "no answer within {CONNECT_ATTEMPT:?}"
            ))),
        }
    })
    .await
}

/// How long one connection attempt at boot may take.
const CONNECT_ATTEMPT: Duration = Duration::from_secs(5);

/// Whether a connection error is a refusal no retry fixes: a malformed URL,
/// rejected credentials (SQLSTATE class 28) or a database that does not exist
/// (3D000). Anything else (refused, reset, timed out, too many clients) is
/// the server not being ready yet.
fn connect_error_is_fatal(e: &sea_orm::sqlx::Error) -> bool {
    use sea_orm::sqlx::Error;
    match e {
        Error::Configuration(_) => true,
        Error::Database(db) => db
            .code()
            .is_some_and(|code| code.starts_with("28") || code == "3D000"),
        _ => false,
    }
}

/// Open a pool with `spec` and `session` behind a [`DatabaseConnection`].
pub async fn connect(
    url: &str,
    spec: &PgPoolSpec,
    session: &PgSession,
) -> Result<DatabaseConnection, DbErr> {
    connect_with(spec.pool_options(), pg_connect_options(url, session)?).await
}

/// Open a pool from pre-built options (for pools that add an `after_connect`
/// hook or override credentials) behind a [`DatabaseConnection`].
pub async fn connect_with(
    pool_options: PgPoolOptions,
    connect_options: PgConnectOptions,
) -> Result<DatabaseConnection, DbErr> {
    let pool = pool_options
        .connect_with(connect_options)
        .await
        .map_err(sqlx_err)?;
    Ok(SqlxPostgresConnector::from_sqlx_postgres_pool(pool).into())
}

/// [`connect_with`], but the pool opens no connection until its first use.
pub fn connect_lazy_with(
    pool_options: PgPoolOptions,
    connect_options: PgConnectOptions,
) -> DatabaseConnection {
    SqlxPostgresConnector::from_sqlx_postgres_pool(pool_options.connect_lazy_with(connect_options))
        .into()
}

/// How bad a database error is, for the one rule every caller logs it by
/// ([`log_failure`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Severity {
    /// The pool is saturated ([`Outage::Busy`]): a designed state that
    /// serves again a moment later.
    Busy,
    /// The database cannot be reached or cannot serve ([`Outage::Lost`]).
    Down,
    /// Anything else: the statement failed.
    Failure,
}

/// The [`Severity`] of `err`, by the one outage rule ([`outage`]).
pub fn severity(err: &DbErr) -> Severity {
    match outage(err) {
        Some(Outage::Busy) => Severity::Busy,
        Some(Outage::Lost) => Severity::Down,
        None => Severity::Failure,
    }
}

/// The process's window for the warnings [`log_failure`] gives.
static WARNINGS: std::sync::LazyLock<crate::log_window::Warnings<Severity>> =
    std::sync::LazyLock::new(Default::default);

/// Log that `context` (a request, a background pass) met `err`, by its
/// [`Severity`]: a busy pool at debug each time, and at warn at most once a
/// window while it lasts; a database that is down at warn, at most once a
/// window; any other failure at error, which is worth an alert. Every caller
/// that meets a database error and logs it goes through this one rule.
pub fn log_failure(context: &'static str, err: &DbErr) {
    log_failure_in(&WARNINGS, std::time::Instant::now(), context, err);
}

/// [`log_failure`] for an error that may wrap a database error: one that
/// does is logged by its [`Severity`], any other as a failure.
pub fn log_any_failure(context: &'static str, err: &anyhow::Error) {
    match err.downcast_ref::<DbErr>() {
        Some(db) => log_failure(context, db),
        None => tracing::error!(context, error = %err, "failed"),
    }
}

fn log_failure_in(
    warnings: &crate::log_window::Warnings<Severity>,
    now: std::time::Instant,
    context: &'static str,
    err: &DbErr,
) {
    match severity(err) {
        Severity::Busy => {
            tracing::debug!(context, error = %err, "database busy");
            if let Some(skipped) = warnings.admit(Severity::Busy, now) {
                tracing::warn!(
                    context,
                    skipped,
                    "database busy: every connection of a pool is in use"
                );
            }
        }
        Severity::Down => {
            if let Some(skipped) = warnings.admit(Severity::Down, now) {
                tracing::warn!(context, skipped, error = %err, "database unavailable");
            } else {
                tracing::debug!(context, error = %err, "database unavailable");
            }
        }
        Severity::Failure => tracing::error!(context, error = %err, "database statement failed"),
    }
}

/// Whether `err` says the database cannot be reached or cannot serve
/// connections right now, rather than refusing this statement: no pooled
/// connection came free in time, the connection broke, or the server is
/// shutting down, starting up or out of connection slots (SQLSTATE class 08,
/// 57P01-57P03, 53300). A caller answers it as a retryable outage; every
/// other error is about the statement.
pub fn is_outage(err: &DbErr) -> bool {
    outage(err).is_some()
}

/// Why the database cannot serve a statement right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outage {
    /// It cannot be reached or cannot serve connections.
    Lost,
    /// It answers, but every pooled connection is in use and none came free
    /// in time: the pool is saturated, and a moment later serves again.
    Busy,
}

/// The outage `err` reports, if it reports one ([`is_outage`]), and which
/// kind. Only the handle's acquire decides a pool is busy (it knows whether a
/// connection is checked out), and says so with the error this reads as
/// [`Outage::Busy`].
pub fn outage(err: &DbErr) -> Option<Outage> {
    match err {
        DbErr::Conn(RuntimeErr::Internal(message)) if message == POOL_BUSY => Some(Outage::Busy),
        DbErr::ConnectionAcquire(_) => Some(Outage::Lost),
        DbErr::Conn(RuntimeErr::SqlxError(e))
        | DbErr::Exec(RuntimeErr::SqlxError(e))
        | DbErr::Query(RuntimeErr::SqlxError(e)) => sqlx_outage(e).then_some(Outage::Lost),
        _ => None,
    }
}

/// The message of the error an acquire on a saturated pool fails with.
const POOL_BUSY: &str = "every pooled database connection is in use";

/// The error an acquire on a saturated pool fails with ([`Outage::Busy`]).
pub fn pool_busy() -> DbErr {
    DbErr::Conn(RuntimeErr::Internal(POOL_BUSY.to_owned()))
}

fn sqlx_outage(e: &sea_orm::sqlx::Error) -> bool {
    use sea_orm::sqlx::Error;
    match e {
        Error::Io(_)
        | Error::Tls(_)
        | Error::PoolTimedOut
        | Error::PoolClosed
        | Error::WorkerCrashed => true,
        Error::Database(db) => db.code().is_some_and(|code| {
            code.starts_with("08") || matches!(&*code, "57P01" | "57P02" | "57P03" | "53300")
        }),
        _ => false,
    }
}

fn sqlx_err(e: sea_orm::sqlx::Error) -> DbErr {
    DbErr::Conn(RuntimeErr::SqlxError(e.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_or_exhausted_database_is_an_outage() {
        use sea_orm::ConnAcquireErr;
        use sea_orm::sqlx::Error;
        let io = || std::io::Error::from(std::io::ErrorKind::ConnectionRefused);
        assert!(is_outage(&DbErr::ConnectionAcquire(
            ConnAcquireErr::Timeout
        )));
        assert!(is_outage(&sqlx_err(Error::Io(io()))));
        assert!(is_outage(&DbErr::Query(RuntimeErr::SqlxError(
            Error::Io(io()).into()
        ))));
        assert!(is_outage(&DbErr::Exec(RuntimeErr::SqlxError(
            Error::PoolTimedOut.into()
        ))));
    }

    #[test]
    fn a_refused_statement_is_not_an_outage() {
        use sea_orm::sqlx::Error;
        assert!(!is_outage(&DbErr::RecordNotFound("user".into())));
        assert!(!is_outage(&DbErr::Query(RuntimeErr::SqlxError(
            Error::RowNotFound.into()
        ))));
        assert!(!is_outage(&DbErr::Custom("bad".into())));
    }

    fn startup_options(o: &PgConnectOptions) -> String {
        o.get_options().unwrap_or_default().to_string()
    }

    #[test]
    fn session_settings_reach_the_startup_options() {
        let o = pg_connect_options(
            "postgres://u:p@db:5432/x",
            &PgSession::new("broccoli-test", 60, true),
        )
        .unwrap();
        let s = startup_options(&o);
        assert!(s.contains("statement_timeout=60000"), "{s}");
        assert!(s.contains("tcp_keepalives_idle=30"), "{s}");
        assert!(s.contains("tcp_keepalives_count=3"), "{s}");
        assert_eq!(o.get_application_name(), Some("broccoli-test"));
    }

    /// Every database error is logged by its severity: a busy pool at debug
    /// with one warning a window, a lost database at warn once a window, a
    /// failed statement at error every time.
    #[test]
    fn a_database_error_logs_at_the_level_its_severity_gives() {
        use std::sync::{Arc, Mutex};
        use tracing_subscriber::layer::SubscriberExt;

        #[derive(Clone, Default)]
        struct Levels(Arc<Mutex<Vec<tracing::Level>>>);
        impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Levels {
            fn on_event(
                &self,
                event: &tracing::Event<'_>,
                _: tracing_subscriber::layer::Context<'_, S>,
            ) {
                self.0.lock().unwrap().push(*event.metadata().level());
            }
        }
        let busy = DbErr::Conn(RuntimeErr::Internal(POOL_BUSY.into()));
        let lost = DbErr::ConnectionAcquire(sea_orm::ConnAcquireErr::Timeout);
        let failed = DbErr::Custom("syntax error".into());
        assert_eq!(severity(&busy), Severity::Busy);
        assert_eq!(severity(&lost), Severity::Down);
        assert_eq!(severity(&failed), Severity::Failure);

        let levels = Levels::default();
        let subscriber = tracing_subscriber::registry().with(levels.clone());
        let warnings = crate::log_window::Warnings::default();
        let now = std::time::Instant::now();
        tracing::subscriber::with_default(subscriber, || {
            for err in [&busy, &busy, &lost, &lost, &failed, &failed] {
                log_failure_in(&warnings, now, "test", err);
            }
        });
        use tracing::Level;
        assert_eq!(
            *levels.0.lock().unwrap(),
            [
                Level::DEBUG,
                Level::WARN,
                Level::DEBUG,
                Level::WARN,
                Level::DEBUG,
                Level::ERROR,
                Level::ERROR
            ]
        );
    }

    #[test]
    fn disabled_bounds_are_not_sent() {
        let o = pg_connect_options("postgres://db/x", &PgSession::new("t", 0, true)).unwrap();
        let s = startup_options(&o);
        assert!(!s.contains("statement_timeout"), "{s}");
        assert!(s.contains("tcp_keepalives_idle=30"), "{s}");
        let o = pg_connect_options("postgres://db/x", &PgSession::new("t", 5, true).unbounded())
            .unwrap();
        assert!(!startup_options(&o).contains("statement_timeout"));
    }

    /// An unbounded session drops only its statement timeout: keepalives the
    /// operator turned off stay off.
    #[test]
    fn unbounded_keeps_the_configured_keepalives() {
        let session = PgSession::new("t", 5, false).unbounded();
        assert!(!session.sends_startup_options(), "{session:?}");
        assert!(PgSession::new("t", 5, true).unbounded().tcp_keepalives);
    }

    /// With every bound disabled no `options` startup parameter is sent, so a
    /// PgBouncer that does not ignore it accepts the connection.
    #[test]
    fn nothing_enabled_sends_no_options_parameter() {
        let o = pg_connect_options("postgres://db/x", &PgSession::new("t", 0, false)).unwrap();
        assert_eq!(o.get_options(), None);
    }

    #[test]
    fn url_options_are_kept() {
        let o = pg_connect_options(
            "postgres://db/x?options=-c%20search_path%3Dfoo",
            &PgSession::new("t", 5, true),
        )
        .unwrap();
        let s = startup_options(&o);
        assert!(s.contains("search_path=foo"), "{s}");
        assert!(s.contains("statement_timeout=5000"), "{s}");
    }
}
