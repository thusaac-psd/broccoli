//! Plugin SQL privileges, enforced by Postgres. Each test boots an empty
//! database owned by a non-superuser `LOGIN CREATEROLE` app role through the
//! real migration and drives the real per-plugin pools, so what a statement
//! may do is decided by the engine, not by the SQL guard.

use std::time::Duration;

use common::db::DatabaseConnection;
use futures::FutureExt;
use sea_orm::{ConnectionTrait, DbBackend, DbErr, Statement};
use server::plugin_db::schema::PluginDbNames;
use server::plugin_db::{PluginSqlPools, SqlCall};
use test_support::TestDatabase;

struct Fixture {
    database: TestDatabase,
    app: DatabaseConnection,
}

impl Fixture {
    async fn new() -> Self {
        let name = format!("plugin_db_{}", uuid::Uuid::new_v4().simple());
        let database = test_support::create_app_owned_database(&name).await;
        let app = server::database::init_db(database.url())
            .await
            .expect("the app role migrates its own database");
        Self { database, app }
    }

    /// One server's plugin pools, `budget` connections together.
    fn pools(&self, budget: u32) -> PluginSqlPools {
        PluginSqlPools::new(
            self.app.clone(),
            self.database.url(),
            budget,
            Duration::from_secs(20),
            &server::database::app_session(&server::config::DatabaseConfig::default()),
        )
    }

    fn names(&self, plugin: &str) -> PluginDbNames {
        let group = server::plugin_db::schema::group_role(self.database.name());
        PluginDbNames::new(self.database.name(), &group, plugin)
    }
}

/// Run `sql` as `plugin`.
async fn exec(pools: &PluginSqlPools, plugin: &str, sql: &str) -> Result<(), DbErr> {
    let lease = pools
        .lease(plugin, &[], &SqlCall::default())
        .await
        .map_err(|e| DbErr::Custom(e.to_string()))?;
    lease.db.execute_unprepared(sql).await.map(drop)
}

/// The single text value `sql` returns, run as `plugin`.
async fn text(pools: &PluginSqlPools, plugin: &str, sql: &str) -> String {
    let lease = pools
        .lease(plugin, &[], &SqlCall::default())
        .await
        .expect("lease");
    lease
        .db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
        .expect("a row")
        .try_get_by_index::<String>(0)
        .expect("text")
}

/// `sql` must fail as `plugin` with a privilege error.
async fn denied(pools: &PluginSqlPools, plugin: &str, sql: &str) {
    let err = exec(pools, plugin, sql)
        .await
        .expect_err(&format!("{plugin} must be refused: {sql}"));
    let msg = err.to_string().to_lowercase();
    assert!(
        msg.contains("permission denied") || msg.contains("must be owner"),
        "{sql}: {err}"
    );
}

/// The backend signal functions stay executable by every role: PUBLIC holds
/// EXECUTE on them and only a superuser could take it away, and the host
/// needs them itself (it cancels a cut plugin statement by pid and ends a
/// dropped plugin's sessions). What keeps a plugin from cutting a connection
/// is the plugin SQL guard, which refuses a statement naming them, and the
/// database's own rule: without `pg_signal_backend`, a role signals only the
/// backends of roles whose privileges it has, so a plugin never reaches the
/// host's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_may_signal_only_its_own_backends() {
    let f = Fixture::new().await;
    let pools = f.pools(1);
    let held = |sql: &'static str| {
        let pools = &pools;
        async move { text(pools, "epsilon", sql).await }
    };
    for function in [
        "pg_catalog.pg_cancel_backend(integer)",
        "pg_catalog.pg_terminate_backend(integer, bigint)",
    ] {
        let check = format!("SELECT has_function_privilege('{function}', 'EXECUTE')::text");
        assert_eq!(
            text(&pools, "epsilon", &check).await,
            "true",
            "plugin: {function}"
        );
        let host: Option<String> = f
            .app
            .query_one_raw(Statement::from_string(DbBackend::Postgres, check.clone()))
            .await
            .unwrap()
            .map(|r| r.try_get_by_index(0).unwrap());
        assert_eq!(host.as_deref(), Some("true"), "host: {function}");
    }
    assert_eq!(
        held("SELECT pg_has_role('pg_signal_backend', 'USAGE')::text").await,
        "false",
        "the plugin holds pg_signal_backend"
    );
    let host_pid: i32 = f
        .app
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT pg_backend_pid()",
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get_by_index(0)
        .unwrap();
    denied(
        &pools,
        "epsilon",
        &format!("SELECT pg_cancel_backend({host_pid})"),
    )
    .await;
    denied(
        &pools,
        "epsilon",
        &format!("SELECT pg_terminate_backend({host_pid})"),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_has_full_ddl_and_dml_in_its_own_schema() {
    let f = Fixture::new().await;
    let pools = f.pools(2);
    for sql in [
        "CREATE TABLE IF NOT EXISTS job (id BIGSERIAL PRIMARY KEY, v TEXT NOT NULL)",
        "CREATE INDEX job_v_idx ON job (v)",
        "INSERT INTO job (v) VALUES ('a'), ('b')",
        "UPDATE job SET v = 'c' WHERE v = 'a'",
        "DELETE FROM job WHERE v = 'b'",
        "ALTER TABLE job ADD COLUMN n INT",
        "CREATE TABLE child (job_id BIGINT REFERENCES job (id))",
        "CREATE VIEW job_view AS SELECT v FROM job",
        "TRUNCATE job, child",
        "DROP VIEW job_view",
        "DROP TABLE child",
    ] {
        exec(&pools, "epsilon", sql)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }
    // Unqualified DDL landed in the plugin's schema, owned by its role.
    let names = f.names("epsilon");
    let owner = text(
        &pools,
        "epsilon",
        "SELECT tableowner::text FROM pg_tables WHERE schemaname = 'plugin_epsilon' \
         AND tablename = 'job'",
    )
    .await;
    assert_eq!(owner, names.role);
    assert_eq!(
        text(&pools, "epsilon", "SELECT current_user::text").await,
        names.role
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_cannot_touch_another_plugins_schema() {
    let f = Fixture::new().await;
    let pools = f.pools(2);
    exec(&pools, "gamma", "CREATE TABLE claim (k TEXT PRIMARY KEY)")
        .await
        .expect("gamma creates its table");
    // The intruder's own schema exists, so only the privilege boundary is
    // in the way.
    exec(&pools, "intruder", "SELECT 1")
        .await
        .expect("intruder");
    for sql in [
        "SELECT * FROM plugin_gamma.claim",
        "INSERT INTO plugin_gamma.claim VALUES ('x')",
        "UPDATE plugin_gamma.claim SET k = 'y'",
        "DELETE FROM plugin_gamma.claim",
        "TRUNCATE plugin_gamma.claim",
        "DROP TABLE plugin_gamma.claim",
        "ALTER TABLE plugin_gamma.claim ADD COLUMN v INT",
        "CREATE TABLE plugin_gamma.planted (v INT)",
        "DROP SCHEMA plugin_gamma CASCADE",
        "GRANT USAGE ON SCHEMA plugin_gamma TO PUBLIC",
    ] {
        denied(&pools, "intruder", sql).await;
    }
    // Neither can it become the other plugin's role.
    let other = f.names("gamma").role;
    denied(&pools, "intruder", &format!("SET ROLE \"{other}\"")).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_role_escape_lands_on_the_plugins_own_role() {
    let f = Fixture::new().await;
    // One connection: a role change would persist into the next statement,
    // as it would into the plugin's next call.
    let pools = f.pools(1);
    let names = f.names("epsilon");
    exec(&pools, "epsilon", "RESET ROLE").await.expect("reset");
    assert_eq!(
        text(
            &pools,
            "epsilon",
            "SELECT current_user::text || ',' || session_user::text"
        )
        .await,
        format!("{0},{0}", names.role)
    );
    denied(&pools, "epsilon", "SET ROLE postgres").await;
    // Its group role holds less than the plugin role, so stepping down
    // gains nothing.
    let step_down = format!("SET ROLE \"{}\"", names.group);
    denied(
        &pools,
        "epsilon",
        &format!("{step_down}; CREATE TABLE plugin_epsilon.t (v INT)"),
    )
    .await;
    denied(
        &pools,
        "epsilon",
        &format!("{step_down}; SELECT password FROM plugin_login_secret"),
    )
    .await;
    // A role change ends with the call: the reset a connection gets on its
    // way back to the pool puts it back on the plugin's own role. Driven on
    // one held connection, so the reset runs on the connection that stepped
    // down rather than whichever the next lease happens to get.
    let lease = pools
        .lease("epsilon", &[], &SqlCall::default())
        .await
        .expect("lease");
    let mut conn = lease
        .db
        .as_sea_orm()
        .get_postgres_connection_pool()
        .acquire()
        .await
        .expect("a pooled connection");
    sea_orm::sqlx::raw_sql(sea_orm::sqlx::AssertSqlSafe(step_down.clone()))
        .execute(&mut *conn)
        .await
        .expect("step down");
    assert_eq!(current_user(&mut conn).await, names.group);
    server::plugin_db::reset_session(&mut conn)
        .await
        .expect("the release reset");
    assert_eq!(current_user(&mut conn).await, names.role);
    drop(conn);
    drop(lease);
    // Whichever connection serves the next call, it runs as the plugin.
    exec(&pools, "epsilon", &step_down)
        .await
        .expect("step down");
    assert_eq!(
        text(&pools, "epsilon", "SELECT current_user::text").await,
        names.role
    );
}

async fn current_user(conn: &mut sea_orm::sqlx::PgConnection) -> String {
    sea_orm::sqlx::query_scalar::<_, String>("SELECT current_user::text")
        .fetch_one(conn)
        .await
        .expect("current_user")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_cannot_read_the_plugin_logins() {
    let f = Fixture::new().await;
    let pools = f.pools(1);
    denied(
        &pools,
        "epsilon",
        "SELECT password FROM plugin_login_secret",
    )
    .await;
    denied(
        &pools,
        "epsilon",
        "SELECT * FROM public.plugin_login_secret",
    )
    .await;
}

/// Replicas booting together provision the same plugins at once: every lease
/// succeeds and every replica connects with the one stored password.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_first_uses_on_several_replicas_converge() {
    let f = Fixture::new().await;
    let replicas: Vec<PluginSqlPools> = (0..4).map(|_| f.pools(4)).collect();
    let mut calls = Vec::new();
    for pools in &replicas {
        for plugin in ["alpha", "beta", "epsilon"] {
            let pools = pools.clone();
            calls.push(tokio::spawn(async move {
                exec(&pools, plugin, "SELECT 1").await
            }));
        }
    }
    for call in calls {
        call.await
            .expect("join")
            .expect("every concurrent first use succeeds");
    }
    let secrets: i64 = f
        .app
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT COUNT(*)::bigint FROM plugin_login_secret",
        ))
        .await
        .expect("count")
        .expect("row")
        .try_get_by_index(0)
        .expect("count");
    assert_eq!(secrets, 3);
}

/// At most `budget` leases hold a connection at once: a lease past the budget
/// waits until one ends. Transactions pin their connections, so the count is
/// exact while they are open.
/// A lease waits for a permit no longer than its call's deadline: a call
/// past it fails at once, though the pools' acquire timeout is far off.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lease_waits_no_longer_than_its_calls_deadline() {
    let f = Fixture::new().await;
    let pools = f.pools(1);
    let held = pools.lease("a", &[], &SqlCall::default()).await.expect("a");
    let late = SqlCall {
        deadline: Some(std::time::Instant::now()),
        ..SqlCall::default()
    };
    let refused = tokio::time::timeout(Duration::from_secs(10), pools.lease("b", &[], &late))
        .await
        .expect("the lease ends at its call's deadline, not the acquire timeout");
    assert!(matches!(refused, Err(server::plugin_db::Unavailable::Busy)));
    drop(held);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_plugin_pools_keep_to_one_budget() {
    let f = Fixture::new().await;
    let pools = f.pools(2);
    let a = pools.lease("a", &[], &SqlCall::default()).await.expect("a");
    let a_txn = sea_orm::TransactionTrait::begin(&a.db)
        .await
        .expect("a begins");
    let b = pools.lease("b", &[], &SqlCall::default()).await.expect("b");
    let b_txn = sea_orm::TransactionTrait::begin(&b.db)
        .await
        .expect("b begins");
    assert_eq!(pools.open_connections(), 2);

    let no_call = SqlCall::default();
    let third = pools.lease("c", &[], &no_call);
    tokio::pin!(third);
    assert!(
        (&mut third).now_or_never().is_none(),
        "a third lease must wait while two are held"
    );
    a_txn.rollback().await.expect("a ends");
    drop(a);
    let third = third.await.expect("the third lease proceeds once one ends");
    third
        .db
        .execute_unprepared("SELECT 1")
        .await
        .expect("c runs");
    drop((third, b_txn, b));
}

/// Calls that keep the budget busy reuse the pools' connections: a
/// connection released while calls hold permits goes back to its pool,
/// where the caller already waiting runs on it, instead of being closed for
/// the connection that caller opened while it was on its way back. Opening a
/// connection costs the database a process and an authentication, so a busy
/// pool that opened one per statement would spend the database on logins.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_busy_budget_reuses_its_connections() {
    const BUDGET: u32 = 2;
    const CALLERS: usize = 8;
    const STATEMENTS: usize = 50;
    let f = Fixture::new().await;
    let pools = f.pools(BUDGET);
    let mut callers = Vec::new();
    for _ in 0..CALLERS {
        let pools = pools.clone();
        callers.push(tokio::spawn(async move {
            let mut pids = Vec::new();
            for _ in 0..STATEMENTS {
                pids.push(text(&pools, "alpha", "SELECT pg_backend_pid()::text").await);
            }
            pids
        }));
    }
    let mut backends = std::collections::HashSet::new();
    for caller in callers {
        backends.extend(caller.await.expect("join"));
    }
    // A pool holds at most its budget plus a call's open transactions; twice
    // that leaves room for connections closed once the callers thin out.
    let most = 2 * (BUDGET as usize + 8);
    assert!(
        backends.len() <= most,
        "{} statements ran on {} connections, more than {most}",
        CALLERS * STATEMENTS,
        backends.len()
    );
}

/// Wait until `pools` hold at most `most` connections, or fail after a few
/// seconds: a returning connection is closed from a task of sqlx's own.
async fn settles_at(pools: &PluginSqlPools, most: u32, why: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while pools.open_connections() > most {
        assert!(
            tokio::time::Instant::now() < deadline,
            "{why}: the pools hold {} connections, more than {most}",
            pools.open_connections()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Connections released past the budget while calls hold permits are
/// kept only up to the slack; once the permits are free, the idle ones past
/// the budget are closed, so the pools return to it after a burst.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_pools_return_to_their_budget_after_a_burst() {
    use server::plugin_db::KEEP_SLACK;
    const BUDGET: u32 = 2;
    let f = Fixture::new().await;
    let pools = f.pools(BUDGET);
    // Both permits taken, by a call of each plugin.
    let alpha = pools
        .lease("alpha", &[], &SqlCall::default())
        .await
        .expect("lease");
    let beta = pools
        .lease("beta", &[], &SqlCall::default())
        .await
        .expect("lease");
    // Each call holds connections past its statement, as open transactions
    // do: together more than the budget plus the slack.
    let per_plugin = (BUDGET + KEEP_SLACK) / 2 + 2;
    let mut held = Vec::new();
    for lease in [&alpha, &beta] {
        for _ in 0..per_plugin {
            held.push(lease.connection().await.expect("connection").0);
        }
    }
    assert_eq!(pools.open_connections(), 2 * per_plugin);
    drop(held);
    settles_at(
        &pools,
        BUDGET + KEEP_SLACK,
        "released while calls hold permits",
    )
    .await;
    drop((alpha, beta));
    settles_at(&pools, BUDGET, "once the permits are free").await;
}

/// What plugins may do with host relations: read the classified contest data,
/// nothing else. Driven over every relation in schema `public`, so a host
/// table added later is covered without a test change.
mod grants {
    use super::*;

    /// A declared scope grants exactly its columns, to that plugin alone, and
    /// a manifest that stops declaring it loses it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_declared_scope_grants_exactly_its_columns() {
        use plugin_core::manifest::SqlReadScope;
        let f = Fixture::new().await;
        let pools = f.pools(1);
        let files = vec![SqlReadScope::parse("submission.files").unwrap()];
        async fn run(
            pools: &PluginSqlPools,
            read: &[SqlReadScope],
            sql: &str,
        ) -> Result<(), DbErr> {
            let lease = pools
                .lease("epsilon", read, &SqlCall::default())
                .await
                .expect("lease");
            lease.db.execute_unprepared(sql).await.map(drop)
        }
        run(&pools, &files, "SELECT files FROM submission")
            .await
            .expect("the declared column is readable");
        for sql in [
            "SELECT compile_output FROM submission",
            "SELECT input FROM test_case",
            "SELECT stdout FROM test_case_result",
        ] {
            let err = run(&pools, &files, sql).await.expect_err(sql).to_string();
            assert!(err.contains("permission denied"), "{sql}: {err}");
        }
        denied(&pools, "alpha", "SELECT files FROM submission").await;
        // The next version of the manifest drops the scope.
        let err = run(&pools, &[], "SELECT files FROM submission")
            .await
            .expect_err("a dropped scope is revoked")
            .to_string();
        assert!(err.contains("permission denied"), "{err}");
    }
    use server::migration::{PLUGIN_READABLE, PLUGIN_READABLE_COLUMNS};

    /// Host relations no plugin may read at all: credentials, accounts and
    /// roles, other plugins' host-held state, and host machinery.
    const HIDDEN: &[&str] = &[
        "account_event",
        // Staff alert channels hold webhook secrets; their delivery state is
        // host machinery.
        "alert_channel",
        "alert_delivery",
        "auth_session",
        // Broadcast keys' hashes: plugins learn only that a caller reads
        // through one (`RouteContest::broadcast`).
        "broadcast_key",
        // What overlays reported, with their addresses and errors:
        // operational.
        "broadcast_issue",
        "broadcast_source",
        "clarification_template",
        "blob_data",
        "client_issue",
        "client_issue_screenshot",
        "contest_archive",
        // A contest's broadcast artwork: served to staff and broadcast keys
        // through the host's own route.
        "contest_broadcast_asset",
        // Files organizers attach to a whole contest: served to contestants
        // through the host's contest gate, nothing a plugin judges or ranks.
        "contest_attachment",
        // Which judges answer which problem's questions: a staff
        // arrangement.
        "contest_problem_judge",
        // Pauses with who paused and why: plugins read the contest's own
        // copy of the intervals (`contest.pauses`), not the audit record.
        "contest_pause",
        // A contestant's own pauses and the log of time changes, with who
        // made them and why: plugins read the registration's copy of the
        // intervals (`contest_user.pauses`), not the audit record.
        "contest_participant_pause",
        "contest_time_adjustment",
        // The log of disqualifications, with who made them and why: plugins
        // read the registration's state (`contest_user.disqualified_at`),
        // not the audit record.
        "contest_disqualification",
        "dead_letter_message",
        "device_authorization",
        "hook_event",
        "hook_event_delivery",
        "idempotency_key",
        "import_job",
        "judging_hold",
        // Staff's batch changes to a roster and how to undo them: plugins
        // read the registrations themselves (`contest_user`).
        "participant_batch",
        "plugin",
        "plugin_config",
        "plugin_enablement",
        "plugin_group_role",
        "plugin_login_secret",
        "plugin_replica",
        "plugin_storage",
        "plugin_timer",
        "platform_setting",
        "refresh_tokens",
        "role",
        "role_permission",
        "seaql_migrations",
        "seeded_role_permission",
        "submission_feedback",
        "task_cache",
        "user_role",
        "worker_sighting",
    ];

    async fn strings(db: &DatabaseConnection, sql: &str) -> Vec<String> {
        db.query_all_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
            .iter()
            .map(|r| r.try_get_by_index::<String>(0).expect("text"))
            .collect()
    }

    /// The host's relations in `public`, leaving out what an extension owns.
    async fn host_relations(f: &Fixture) -> Vec<String> {
        strings(
            &f.app,
            "SELECT c.relname::text FROM pg_class c \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p', 'v', 'm', 'f') \
               AND NOT EXISTS (SELECT 1 FROM pg_depend d WHERE d.objid = c.oid \
                               AND d.deptype = 'e') \
             ORDER BY 1",
        )
        .await
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn every_host_relation_is_classified() {
        let f = Fixture::new().await;
        for relation in host_relations(&f).await {
            let classified = PLUGIN_READABLE.contains(&relation.as_str())
                || PLUGIN_READABLE_COLUMNS.iter().any(|(t, _)| *t == relation)
                || HIDDEN.contains(&relation.as_str());
            assert!(
                classified,
                "host relation {relation} is neither plugin-readable nor hidden: classify it \
                 in m0001's PLUGIN_READABLE or in this test's HIDDEN"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_plugin_cannot_write_any_host_relation() {
        let f = Fixture::new().await;
        let pools = f.pools(1);
        for relation in host_relations(&f).await {
            let t = format!("public.\"{relation}\"");
            let column = strings(
                &f.app,
                &format!(
                    "SELECT attname::text FROM pg_attribute WHERE attrelid = '{t}'::regclass \
                     AND attnum > 0 AND NOT attisdropped ORDER BY attnum LIMIT 1"
                ),
            )
            .await
            .remove(0);
            let is_view = !strings(
                &f.app,
                &format!("SELECT relname::text FROM pg_class WHERE oid = '{t}'::regclass AND relkind = 'v'"),
            )
            .await
            .is_empty();
            let table_only: Vec<String> = if is_view {
                Vec::new()
            } else {
                vec![
                    format!("TRUNCATE {t}"),
                    format!("DROP TABLE {t}"),
                    format!(
                        "CREATE TRIGGER planted BEFORE INSERT ON {t} FOR EACH ROW EXECUTE FUNCTION suppress_redundant_updates_trigger()"
                    ),
                ]
            };
            for sql in [
                format!("INSERT INTO {t} DEFAULT VALUES"),
                format!("UPDATE {t} SET \"{column}\" = \"{column}\""),
                format!("DELETE FROM {t}"),
                format!("ALTER TABLE {t} ADD COLUMN planted INT"),
            ]
            .into_iter()
            .chain(table_only)
            {
                denied(&pools, "epsilon", &sql).await;
            }
            // No privilege that writes, references or hooks the relation.
            let held = text(
                &pools,
                "epsilon",
                &format!(
                    "SELECT concat_ws(',', \
                       CASE WHEN has_table_privilege('{t}', 'INSERT') THEN 'INSERT' END, \
                       CASE WHEN has_table_privilege('{t}', 'UPDATE') THEN 'UPDATE' END, \
                       CASE WHEN has_table_privilege('{t}', 'DELETE') THEN 'DELETE' END, \
                       CASE WHEN has_table_privilege('{t}', 'TRUNCATE') THEN 'TRUNCATE' END, \
                       CASE WHEN has_table_privilege('{t}', 'REFERENCES') THEN 'REFERENCES' END, \
                       CASE WHEN has_table_privilege('{t}', 'TRIGGER') THEN 'TRIGGER' END, \
                       CASE WHEN has_any_column_privilege('{t}', 'INSERT') THEN 'INSERT(col)' END, \
                       CASE WHEN has_any_column_privilege('{t}', 'UPDATE') THEN 'UPDATE(col)' END, \
                       CASE WHEN has_any_column_privilege('{t}', 'REFERENCES') THEN 'REFERENCES(col)' END)"
                ),
            )
            .await;
            assert_eq!(held, "", "{relation}: the plugin holds {held}");
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_plugin_cannot_use_host_sequences_or_create_in_public() {
        let f = Fixture::new().await;
        let pools = f.pools(1);
        let sequences = strings(
            &f.app,
            "SELECT c.relname::text FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = 'public' AND c.relkind = 'S' ORDER BY 1",
        )
        .await;
        assert!(!sequences.is_empty());
        for sequence in sequences {
            for sql in [
                format!("SELECT nextval('public.\"{sequence}\"')"),
                format!("SELECT setval('public.\"{sequence}\"', 1)"),
                format!("SELECT last_value FROM public.\"{sequence}\""),
            ] {
                denied(&pools, "epsilon", &sql).await;
            }
        }
        for sql in [
            "CREATE TABLE public.planted (v INT)",
            "CREATE VIEW public.planted AS SELECT 1 AS v",
            "CREATE FUNCTION public.planted() RETURNS int LANGUAGE sql AS 'SELECT 1'",
            "CREATE SCHEMA planted",
        ] {
            denied(&pools, "epsilon", sql).await;
        }
    }

    /// The diagnostics of a failed submission, judgement or code run are
    /// shown to staff only, so a plugin reads them only by declaring them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_plugin_reads_failure_diagnostics_only_when_it_declares_them() {
        let f = Fixture::new().await;
        let pools = f.pools(1);
        for relation in ["submission", "submission_judgement", "code_run"] {
            let sql = format!("SELECT error_message FROM public.\"{relation}\"");
            denied(&pools, "alpha", &sql).await;
            let scope =
                plugin_core::manifest::SqlReadScope::parse(&format!("{relation}.error_message"))
                    .expect("a grantable scope");
            pools
                .lease("epsilon", &[scope], &SqlCall::default())
                .await
                .expect("lease")
                .db
                .execute_unprepared(&sql)
                .await
                .unwrap_or_else(|e| panic!("a declared scope is readable: {e}"));
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_plugin_reads_contest_data_but_no_secret() {
        let f = Fixture::new().await;
        let pools = f.pools(1);
        for relation in PLUGIN_READABLE {
            let content = server::plugin_db::schema::content_columns(relation);
            let columns = strings(
                &f.app,
                &format!(
                    "SELECT attname::text FROM pg_attribute \
                     WHERE attrelid = 'public.\"{relation}\"'::regclass AND attnum > 0 \
                       AND NOT attisdropped ORDER BY attnum"
                ),
            )
            .await;
            let plain = columns
                .iter()
                .filter(|c| !content.contains(&c.as_str()))
                .map(|c| format!("\"{c}\""))
                .collect::<Vec<_>>()
                .join(", ");
            exec(
                &pools,
                "alpha",
                &format!("SELECT {plain} FROM public.\"{relation}\" LIMIT 1"),
            )
            .await
            .unwrap_or_else(|e| panic!("{relation} must be readable: {e}"));
            for column in &content {
                denied(
                    &pools,
                    "alpha",
                    &format!("SELECT \"{column}\" FROM public.\"{relation}\""),
                )
                .await;
            }
            if !content.is_empty() {
                denied(
                    &pools,
                    "alpha",
                    &format!("SELECT * FROM public.\"{relation}\""),
                )
                .await;
            }
        }
        exec(
            &pools,
            "alpha",
            "SELECT u.id, u.username, u.display_name, u.created_at, u.deleted_at \
             FROM \"user\" u LIMIT 1",
        )
        .await
        .expect("an account's public profile is readable");
        for sql in [
            "SELECT password FROM \"user\"",
            "SELECT credentials_changed_at FROM \"user\"",
            "SELECT * FROM \"user\"",
        ] {
            denied(&pools, "alpha", sql).await;
        }
        for relation in host_relations(&f).await {
            if HIDDEN.contains(&relation.as_str()) {
                denied(
                    &pools,
                    "alpha",
                    &format!("SELECT 1 FROM public.\"{relation}\" LIMIT 1"),
                )
                .await;
            }
        }
    }
}

/// A call that holds a permit reuses it: at a full budget, a transaction's call
/// runs further statements, and its nested call opens a transaction of its
/// own, while a different call waits.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_reuses_its_permit_at_a_full_budget() {
    use plugin_core::executor::CallLocals;
    use sea_orm::TransactionTrait;
    let f = Fixture::new().await;
    let pools = f.pools(1);
    let call = SqlCall {
        locals: Some(std::sync::Arc::new(CallLocals::default())),
        ..SqlCall::default()
    };

    let lease = pools.lease("alpha", &[], &call).await.expect("first lease");
    let txn = lease
        .db
        .begin()
        .await
        .expect("the call opens a transaction");
    let held = lease.permit.clone();
    drop(lease);

    // A lease that needed a second permit would wait out the acquire
    // timeout and fail; this one reuses the call's.
    let statement = pools.lease("alpha", &[], &call).await.expect("lease");
    assert!(std::sync::Arc::ptr_eq(&statement.permit, &held));
    statement
        .db
        .execute_unprepared("SELECT 1")
        .await
        .expect("statement beside the transaction");
    drop(statement);
    // A nested call shares its parent's call locals.
    let nested = pools.lease("beta", &[], &call).await.expect("lease");
    assert!(std::sync::Arc::ptr_eq(&nested.permit, &held));
    let nested_txn = nested.db.begin().await.expect("nested transaction");

    let other = SqlCall {
        locals: Some(std::sync::Arc::new(CallLocals::default())),
        ..SqlCall::default()
    };
    let waiting = pools.lease("alpha", &[], &other);
    tokio::pin!(waiting);
    assert!(
        (&mut waiting).now_or_never().is_none(),
        "another call waits while the budget is held"
    );
    nested_txn.rollback().await.expect("nested ends");
    drop(nested);
    txn.rollback().await.expect("transaction ends");
    drop(held);
    waiting
        .await
        .expect("the other call proceeds once the permit is free");
}

/// A plugin whose role cannot be provisioned is unavailable, and is not
/// retried on every call: the next call fails at once, even after the cause
/// is gone, until the back-off passes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_provisioning_backs_off() {
    use server::plugin_db::Unavailable;
    let f = Fixture::new().await;
    let pools = f.pools(1);
    let group = f.names("epsilon").group;
    f.app
        .execute_unprepared("DELETE FROM plugin_group_role")
        .await
        .expect("hide the group");
    let first = pools
        .lease("epsilon", &[], &SqlCall::default())
        .await
        .err()
        .expect("unprovisionable");
    assert!(
        matches!(&first, Unavailable::Unprovisioned(msg) if msg.contains("no plugin group role")),
        "{first}"
    );
    f.app
        .execute_unprepared(&format!("INSERT INTO plugin_group_role VALUES ('{group}')"))
        .await
        .expect("restore the group");
    let again = pools
        .lease("epsilon", &[], &SqlCall::default())
        .await
        .err()
        .expect("still backing off");
    assert!(
        matches!(&again, Unavailable::Unprovisioned(msg) if msg.contains("failed recently")),
        "{again}"
    );
    // Another server, with no failure behind it, provisions the plugin.
    exec(&f.pools(1), "epsilon", "SELECT 1")
        .await
        .expect("provisioned once the cause is gone");
}

/// Session state a plugin statement leaves does not outlive it on the pooled
/// connection: the reset a returning connection gets releases its advisory
/// locks, its `LISTEN`s and its settings.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_returned_connection_drops_its_session_state() {
    let f = Fixture::new().await;
    let pools = f.pools(1);
    let lease = pools
        .lease("epsilon", &[], &SqlCall::default())
        .await
        .expect("lease");
    // One held connection, so the reset runs on the connection that holds the
    // state rather than whichever the next lease happens to get.
    let mut conn = lease
        .db
        .as_sea_orm()
        .get_postgres_connection_pool()
        .acquire()
        .await
        .expect("a pooled connection");
    sea_orm::sqlx::raw_sql(
        "SELECT pg_advisory_lock(42); LISTEN plugin_channel; SET search_path = public",
    )
    .execute(&mut *conn)
    .await
    .expect("session state");
    let app_takes_the_lock = || async {
        f.app
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT pg_try_advisory_lock(42)",
            ))
            .await
            .expect("try lock")
            .expect("row")
            .try_get_by_index::<bool>(0)
            .expect("bool")
    };
    assert!(!app_takes_the_lock().await, "the plugin holds the lock");
    server::plugin_db::reset_session(&mut conn)
        .await
        .expect("the release reset");
    assert!(
        app_takes_the_lock().await,
        "the plugin's lock is released when its connection returns"
    );
    let state = sea_orm::sqlx::query_as::<_, (String, i64)>(
        "SELECT current_schema()::text, \
         (SELECT COUNT(*) FROM pg_listening_channels())::bigint",
    )
    .fetch_one(&mut *conn)
    .await
    .expect("session state");
    // The search_path is the role's again, and the LISTEN is gone.
    assert_eq!(state, (f.names("epsilon").schema, 0));
}

/// A plugin removed from the fleet can no longer log in. Installing the same
/// id again is the same plugin: its role logs in again and finds its data.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removed_plugin_cannot_log_in_until_it_is_installed_again() {
    let f = Fixture::new().await;
    let pools = f.pools(1);
    exec(
        &pools,
        "epsilon",
        "CREATE TABLE job (v INT); INSERT INTO job VALUES (7)",
    )
    .await
    .expect("the plugin keeps data");
    let role = f.names("epsilon").role;
    let can_login = || async {
        f.app
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                format!("SELECT rolcanlogin FROM pg_roles WHERE rolname = '{role}'"),
            ))
            .await
            .expect("query")
            .expect("the role stays")
            .try_get_by_index::<bool>(0)
            .expect("bool")
    };

    pools.forget("epsilon").await;
    server::plugin_db::schema::retire(&f.app, "epsilon")
        .await
        .expect("retire");
    assert!(!can_login().await, "a removed plugin's role cannot log in");

    assert_eq!(
        text(&pools, "epsilon", "SELECT v::text FROM job").await,
        "7",
        "the reinstalled plugin logs in and finds its data"
    );
    assert!(can_login().await);
}

/// A call still running on an unloaded plugin's instance never provisions
/// its role again: once its pool is forgotten and its role retired, the
/// call's leases are refused and the role stays unable to log in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_of_an_unloaded_plugin_never_provisions_its_role_again() {
    let f = Fixture::new().await;
    let pools = f.pools(1);
    let instance = plugin_core::pool::Liveness::default();
    let call = SqlCall {
        locals: None,
        instance: Some(instance.clone()),
        deadline: None,
    };
    drop(
        pools
            .lease("epsilon", &[], &call)
            .await
            .expect("a live call leases"),
    );
    let role = f.names("epsilon").role;

    // The unload: the instance is retired, then the pool forgotten and the
    // role retired.
    instance.retire();
    pools.forget("epsilon").await;
    server::plugin_db::schema::retire(&f.app, "epsilon")
        .await
        .expect("retire");

    let refused = pools.lease("epsilon", &[], &call).await;
    assert!(
        matches!(refused, Err(server::plugin_db::Unavailable::Unloaded)),
        "the stale call is refused"
    );
    let can_login = f
        .app
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!("SELECT rolcanlogin FROM pg_roles WHERE rolname = '{role}'"),
        ))
        .await
        .expect("query")
        .expect("the role stays")
        .try_get_by_index::<bool>(0)
        .expect("bool");
    assert!(!can_login, "the retired role stays unable to log in");
}
