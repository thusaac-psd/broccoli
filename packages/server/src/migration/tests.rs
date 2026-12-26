//! The migrated schema is the schema the code expects.
//!
//! The code describes what it expects in three places: the entities (tables,
//! columns, keys, relations), the trigger definitions the claim listener and
//! the plugin config cache rely on, and the predicates the queue scans use
//! inline so the planner can match their partial indexes. These tests migrate
//! an empty database and fail on any difference, so a schema change that
//! ships without its migration (or a migration without its code change) never
//! passes.

use std::collections::BTreeSet;

use common::StatusPhase;
use common::db::{DatabaseConnection, PgPoolSpec, PgSession};
use sea_orm::{ConnectionTrait, DbBackend, Schema, Statement, TransactionTrait};
use testcontainers::ContainerAsync;
use testcontainers::runners::AsyncRunner;
use testcontainers_modules::postgres::Postgres;

use crate::database::BootSession;

async fn postgres() -> (ContainerAsync<Postgres>, u16) {
    let container = common::test_util::postgres_image()
        .start()
        .await
        .expect("start postgres container");
    let port = container.get_host_port_ipv4(5432).await.expect("port");
    (container, port)
}

fn url(port: u16, database: &str) -> String {
    format!("postgres://postgres:postgres@127.0.0.1:{port}/{database}")
}

async fn connect(url: &str) -> DatabaseConnection {
    common::db::connect(
        url,
        &PgPoolSpec::single_session(),
        &PgSession::new("schema-test", 0, true),
    )
    .await
    .expect("connect")
}

async fn rows(db: &DatabaseConnection, sql: &str) -> BTreeSet<String> {
    db.query_all_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
        .into_iter()
        .map(|row| row.try_get::<String>("", "fact").expect("fact"))
        .collect()
}

/// Every table with its columns (type, nullability, default), every
/// constraint, index, trigger, function and sequence of schema `public`, one
/// line each.
async fn catalog(db: &DatabaseConnection) -> BTreeSet<String> {
    let mut facts = BTreeSet::new();
    for sql in [
        "SELECT format('column %s.%s %s %s default %s', c.relname, a.attname, \
                format_type(a.atttypid, a.atttypmod), \
                CASE WHEN a.attnotnull THEN 'not null' ELSE 'null' END, \
                coalesce(pg_get_expr(d.adbin, d.adrelid), '-')) AS fact \
         FROM pg_attribute a JOIN pg_class c ON c.oid = a.attrelid \
         JOIN pg_namespace n ON n.oid = c.relnamespace \
         LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
         WHERE n.nspname = 'public' AND c.relkind = 'r' AND a.attnum > 0 AND NOT a.attisdropped",
        "SELECT format('constraint %s.%s %s', c.relname, k.conname, pg_get_constraintdef(k.oid)) \
           AS fact \
         FROM pg_constraint k JOIN pg_class c ON c.oid = k.conrelid \
         JOIN pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = 'public'",
        "SELECT format('index %s', indexdef) AS fact FROM pg_indexes WHERE schemaname = 'public'",
        "SELECT format('trigger %s', pg_get_triggerdef(t.oid)) AS fact \
         FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid \
         JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = 'public' AND NOT t.tgisinternal",
        "SELECT format('function %s', pg_get_functiondef(p.oid)) AS fact \
         FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace \
         LEFT JOIN pg_depend e ON e.objid = p.oid AND e.deptype = 'e' \
         WHERE n.nspname = 'public' AND e.objid IS NULL",
        "SELECT format('sequence %s', sequencename) AS fact FROM pg_sequences \
         WHERE schemaname = 'public'",
    ] {
        facts.extend(rows(db, sql).await);
    }
    facts
}

/// Each column of every table the entities define, as `table.column type
/// nullability`.
async fn entity_columns(db: &DatabaseConnection, tables: &BTreeSet<String>) -> BTreeSet<String> {
    rows(
        db,
        "SELECT format('%s.%s %s %s', c.relname, a.attname, \
                format_type(a.atttypid, a.atttypmod), \
                CASE WHEN a.attnotnull THEN 'not null' ELSE 'null' END) AS fact \
         FROM pg_attribute a JOIN pg_class c ON c.oid = a.attrelid \
         JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = 'public' AND c.relkind = 'r' AND a.attnum > 0 AND NOT a.attisdropped",
    )
    .await
    .into_iter()
    .filter(|fact| tables.contains(fact.split('.').next().unwrap_or_default()))
    .collect()
}

/// Build, from the code alone, every table some node reads through an entity:
/// the server's entities by schema sync, and the blob store and task cache
/// tables the storage layer and the workers use.
async fn create_from_entities(db: &DatabaseConnection) {
    let schema = db.as_sea_orm();
    schema
        .get_schema_registry("server::entity::*")
        .sync(schema)
        .await
        .expect("schema sync");
    let builder = Schema::new(DbBackend::Postgres);
    for mut table in
        [builder.create_table_from_entity(common::storage::database::blob_data::Entity)]
    {
        table.if_not_exists();
        db.execute(&table).await.expect("create an entity table");
    }
}

async fn table_names(db: &DatabaseConnection) -> BTreeSet<String> {
    rows(
        db,
        "SELECT tablename::text AS fact FROM pg_tables WHERE schemaname = 'public'",
    )
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_migrations_create_the_schema_the_code_expects() {
    let (_pg, port) = postgres().await;
    let admin = connect(&url(port, "postgres")).await;
    admin
        .execute_unprepared("CREATE DATABASE from_entities")
        .await
        .expect("create the entity database");

    let migrated_url = url(port, "postgres");
    let boot = BootSession::acquire(
        &migrated_url,
        &crate::database::app_session(&crate::config::DatabaseConfig::default()),
    )
    .await
    .expect("boot session");
    boot.migrate().await.expect("migrate an empty database");
    let migrated = boot.conn();
    let before = catalog(migrated).await;

    // Everything the code would create is already there, exactly: schema
    // sync adds no table, column, key or index, and the trigger definitions
    // the listeners rely on are the ones the migrations installed.
    create_from_entities(migrated).await;
    crate::services::judging::install_claim_notify(migrated)
        .await
        .expect("claim trigger");
    crate::services::plugin_config_cache::expected::install(migrated)
        .await
        .expect("config epoch trigger");
    crate::services::judging::install_inputs_triggers(migrated)
        .await
        .expect("inputs version triggers");
    let after = catalog(migrated).await;
    let added: Vec<_> = after.difference(&before).collect();
    let removed: Vec<_> = before.difference(&after).collect();
    assert!(
        added.is_empty() && removed.is_empty(),
        "the migrated schema differs from what the code expects; add a migration.\n\
         the code adds: {added:#?}\nthe code removes: {removed:#?}"
    );

    // Sync adds what is missing but never changes an existing column, so
    // compare each entity column's type and nullability with a database the
    // entities alone created.
    let entities = connect(&url(port, "from_entities")).await;
    create_from_entities(&entities).await;
    let tables = table_names(&entities).await;
    let expected = entity_columns(&entities, &tables).await;
    let actual = entity_columns(migrated, &tables).await;
    let missing: Vec<_> = expected.difference(&actual).collect();
    let unexpected: Vec<_> = actual.difference(&expected).collect();
    assert!(
        missing.is_empty() && unexpected.is_empty(),
        "entity columns and migrated columns differ; add a migration.\n\
         the entities have: {missing:#?}\nthe migrations have: {unexpected:#?}"
    );
    boot.release().await.expect("release");
}

/// The queue scans put their predicate inline so the planner can use the
/// partial claim indexes; an index whose predicate differs is never used.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_claim_indexes_match_the_predicates_the_queue_scans_use() {
    let (_pg, port) = postgres().await;
    let boot = BootSession::acquire(
        &url(port, "postgres"),
        &crate::database::app_session(&crate::config::DatabaseConfig::default()),
    )
    .await
    .expect("boot session");
    boot.migrate().await.expect("migrate");
    let db = boot.conn();
    let predicate = |sql: String| async move {
        db.query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .expect("predicate query")
            .expect("row")
            .try_get::<String>("", "fact")
            .expect("predicate")
    };
    let in_flight = format!("status IN {}", StatusPhase::InFlight.sql_list());
    for (index, table, expected) in [
        (
            "idx_submission_judgement_claim",
            "submission_judgement",
            crate::dispatcher::QUEUED_PREDICATE.to_string(),
        ),
        (
            "idx_code_run_claim",
            "code_run",
            crate::dispatcher::QUEUED_PREDICATE.to_string(),
        ),
        (
            "idx_submission_queued",
            "submission",
            crate::dispatcher::QUEUED_PREDICATE.to_string(),
        ),
        ("idx_code_run_in_flight", "code_run", in_flight),
    ] {
        let probe = format!("probe_{index}");
        db.execute_unprepared(&format!(
            "CREATE TEMP TABLE {probe} (LIKE {table}); \
             CREATE INDEX {probe}_idx ON {probe} (created_at) WHERE {expected}"
        ))
        .await
        .expect("probe index");
        let want = predicate(format!(
            "SELECT pg_get_expr(indpred, indrelid) AS fact FROM pg_index \
             WHERE indexrelid = '{probe}_idx'::regclass"
        ))
        .await;
        let have = predicate(format!(
            "SELECT pg_get_expr(indpred, indrelid) AS fact FROM pg_index \
             WHERE indexrelid = '{index}'::regclass"
        ))
        .await;
        assert_eq!(have, want, "{index}");
    }
    boot.release().await.expect("release");
}

/// `error_stands` arrives on judgements decided before it: every finalized
/// system error that no retry can take any more (one its submission already
/// shows, or one that is not current) stands; one still awaiting the retry's
/// decision (its submission shows the attempt in flight) does not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn error_stands_marks_the_system_errors_decided_before_it() {
    use sea_orm_migration::MigratorTrait;

    let (_pg, port) = postgres().await;
    let db = connect(&url(port, "postgres")).await;
    let before = super::Migrator::migrations()
        .iter()
        .position(|m| m.name() == "m0010_error_stands")
        .expect("m0010 is known");
    super::Migrator::up(db.as_sea_orm(), Some(before as u32))
        .await
        .expect("migrate up to m0010");
    db.execute_unprepared(
        "INSERT INTO \"user\" (id, username, display_name, password, created_at) \
             VALUES (1, 'u', 'u', 'x', NOW()); \
         INSERT INTO problem (id, title, content, time_limit, memory_limit, problem_type, \
             default_contest_type, checker_format, created_at, updated_at) \
             VALUES (1, 'p', 'c', 1000, 1024, 'standard', 'standard', 'lines', NOW(), NOW()); \
         INSERT INTO submission (id, files, language, user_id, problem_id, contest_type, \
             status, verdict, judge_epoch, max_judge_epoch, created_at) VALUES \
             (1, '[]', 'cpp', 1, 1, 'standard', 'SystemError', 'SystemError', 2, 2, NOW()), \
             (2, '[]', 'cpp', 1, 1, 'standard', 'Running', NULL, 2, 2, NOW()); \
         INSERT INTO submission_judgement (id, submission_id, version, is_current, \
             is_finalized, status, verdict, judge_epoch, created_at, queued_at) VALUES \
             (1, 1, 2, TRUE, TRUE, 'SystemError', 'SystemError', 2, NOW(), NOW()), \
             (2, 1, 1, FALSE, TRUE, 'Judged', 'SystemError', 1, NOW(), NOW()), \
             (3, 2, 1, TRUE, TRUE, 'SystemError', 'SystemError', 2, NOW(), NOW()), \
             (4, 2, 0, FALSE, TRUE, 'Judged', 'Accepted', 1, NOW(), NOW());",
    )
    .await
    .expect("seed judgements decided before m0010");
    super::Migrator::up(db.as_sea_orm(), None)
        .await
        .expect("migrate the rest");

    let standing = rows(
        &db,
        "SELECT id::text AS fact FROM submission_judgement WHERE error_stands",
    )
    .await;
    assert_eq!(
        standing,
        BTreeSet::from(["1".to_string(), "2".to_string()]),
        "the shown and the past system errors stand; the undecided one and a verdict do not"
    );
}

/// The relations a plan reads by a sequential scan, over every node.
fn seq_scanned(node: &serde_json::Value, out: &mut Vec<String>) {
    if node["Node Type"] == "Seq Scan"
        && let Some(relation) = node["Relation Name"].as_str()
    {
        out.push(relation.to_owned());
    }
    for child in node["Plans"].as_array().into_iter().flatten() {
        seq_scanned(child, out);
    }
}

/// Contest-scoped reads of submissions, the shapes a contest's board and its
/// submission list read (every submission of one contest on its problems; one
/// page of contestants' submissions to some problems), read through an index
/// once the table holds many contests, never by scanning every submission.
/// A board is polled by every contestant of a contest, so a scan of the whole
/// table there grows with every contest the installation ever ran.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn contest_scoped_submission_reads_use_an_index() {
    let (_pg, port) = postgres().await;
    let boot = BootSession::acquire(
        &url(port, "postgres"),
        &crate::database::app_session(&crate::config::DatabaseConfig::default()),
    )
    .await
    .expect("boot session");
    boot.migrate().await.expect("migrate");
    let db = boot.conn();
    // 40 contests of 8 problems, 5,000 contestants and 400,000 submissions.
    db.execute_unprepared(
        "INSERT INTO \"user\" (id, username, display_name, password, created_at) \
             SELECT g, 'u' || g, 'u' || g, 'x', NOW() FROM generate_series(1, 5000) g; \
         INSERT INTO problem (id, title, content, time_limit, memory_limit, problem_type, \
             default_contest_type, checker_format, created_at, updated_at) \
             SELECT g, 'p', 'c', 1000, 1024, 'standard', 'standard', 'lines', NOW(), NOW() \
             FROM generate_series(1, 8) g; \
         INSERT INTO contest (id, title, description, start_time, end_time, contest_type, \
             created_at, updated_at) \
             SELECT g, 'c', 'd', NOW(), NOW() + interval '5 hours', 'standard', NOW(), NOW() \
             FROM generate_series(1, 40) g; \
         INSERT INTO contest_problem (contest_id, problem_id, label, position) \
             SELECT c, p, 'P' || p, p FROM generate_series(1, 40) c, generate_series(1, 8) p; \
         INSERT INTO submission (files, language, user_id, problem_id, contest_id, \
             contest_type, status, verdict, created_at) \
             SELECT '[]', 'cpp', g % 5000 + 1, g % 8 + 1, g % 40 + 1, 'standard', 'Judged', \
                 'Accepted', NOW() - make_interval(secs => g) \
             FROM generate_series(1, 400000) g; \
         ANALYZE;",
    )
    .await
    .expect("seed contests and their submissions");

    for read in [
        "SELECT s.id, s.user_id, s.problem_id, s.status, s.verdict, \
                s.created_at - c.start_time AS elapsed \
         FROM submission s \
         JOIN contest c ON c.id = s.contest_id \
         JOIN contest_problem cp ON cp.contest_id = s.contest_id \
          AND cp.problem_id = s.problem_id \
         WHERE s.contest_id = 7",
        "SELECT s.id, s.score FROM submission s \
         WHERE s.contest_id = 7 AND s.user_id IN (1, 2, 3, 4, 5, 6, 7, 8, 9, 10) \
           AND s.problem_id IN (1, 2, 3)",
        "SELECT s.id FROM submission s WHERE s.contest_id = 7 AND s.problem_id = 3",
    ] {
        let plan: serde_json::Value = db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                format!("EXPLAIN (FORMAT JSON) {read}"),
            ))
            .await
            .expect("explain")
            .expect("plan")
            .try_get_by_index(0)
            .expect("plan json");
        let mut scanned = Vec::new();
        seq_scanned(&plan[0]["Plan"], &mut scanned);
        assert!(
            !scanned.iter().any(|relation| relation == "submission"),
            "{read}\nscans every submission: {plan:#}"
        );
    }
    boot.release().await.expect("release");
}

/// The last migration of the release installations run (`master`). Every
/// migration after it is part of this release's upgrade.
const RELEASED: &str = "m0009_config_issues";

/// A database the released build ran, with rows in that build's shapes:
/// users with sessions, refresh tokens and device codes, a plugin group role,
/// enabled and disabled plugins with what they governed and a replica's
/// heartbeat, a problem, a contest, submissions and judgements, a code run
/// and a stored config. Migrated to the released schema first.
async fn released_database(db: &DatabaseConnection) {
    use sea_orm_migration::MigratorTrait;

    let released = super::Migrator::migrations()
        .iter()
        .position(|m| m.name() == RELEASED)
        .expect("the released migration is known");
    super::Migrator::up(db.as_sea_orm(), Some(released as u32 + 1))
        .await
        .expect("migrate to the released schema");
    db.execute_unprepared(
        "DO $$ BEGIN \
             IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'released_plugins') THEN \
                 CREATE ROLE released_plugins NOLOGIN; \
             END IF; \
         END $$; \
         INSERT INTO plugin_group_role (name) VALUES ('released_plugins'); \
         GRANT SELECT (id, error_message) ON submission, submission_judgement, code_run \
             TO released_plugins; \
         INSERT INTO \"user\" (id, username, display_name, password, created_at) VALUES \
             (1, 'alice', 'Alice', 'x', NOW()), (2, 'bob', 'Bob', 'x', NOW()); \
         INSERT INTO auth_session (id, user_id, created_at) VALUES (1, 1, NOW()); \
         INSERT INTO refresh_tokens (selector, validator, user_id, expires_at, created_at, \
             session_id) VALUES \
             ('s1', 'v', 1, NOW() + interval '1 day', NOW(), 1), \
             ('s2', 'v', 2, NOW() + interval '1 day', NOW(), NULL); \
         INSERT INTO device_authorization (device_code_hash, user_code, authorized_user_id, \
             created_at, expires_at) VALUES \
             ('pending', 'AAAA-AAAA', NULL, NOW(), NOW() + interval '10 minutes'), \
             ('approved', 'BBBB-BBBB', 1, NOW(), NOW() + interval '10 minutes'); \
         INSERT INTO plugin (id, is_enabled, generation, version, governs, updated_at) VALUES \
             ('alpha', TRUE, 3, '1.0.0', \
                 '{\"visibility\": false, \"contest_types\": [\"alpha\"]}', NOW()), \
             ('beta', FALSE, 2, '1.0.0', \
                 '{\"visibility\": true, \"contest_types\": [\"beta\"]}', NOW()), \
             ('notes', TRUE, 1, '0.1.0', NULL, NOW()), \
             ('odd', TRUE, 1, '0.1.0', '[\"alpha\"]', NOW()); \
         INSERT INTO plugin_replica (server_id, plugins, contest_types, state_at, \
             heartbeat_at) VALUES \
             ('server-a', '{\"alpha\": \"1.0.0\"}', '[\"alpha\"]', NOW(), NOW()); \
         INSERT INTO plugin_config (scope, ref_id, namespace, config, enabled) VALUES \
             ('problem', '1', 'alpha', '{}', TRUE), \
             ('contest', '1', 'alpha:rules', '{}', FALSE), \
             ('contest', '1', 'alpha:limits', '{}', TRUE), \
             ('contest_problem', '1:1', 'beta:limits', '{}', FALSE), \
             ('contest_problem', '1:1', 'notes:pad', '{}', NULL), \
             ('contest', '1', 'gamma:a', '{}', FALSE), \
             ('problem', '1', 'gamma:b', '{}', TRUE), \
             ('contest', '1', 'delta:a', '{}', FALSE), \
             ('plugin', 'delta', 'b', '{}', TRUE), \
             ('plugin', 'epsilon', 'epsilon', \
                 '{\"stations\": [{\"name\": \"desk\", \"token\": \"desk-token\"}]}', NULL); \
         INSERT INTO problem (id, title, content, time_limit, memory_limit, problem_type, \
             default_contest_type, checker_format, created_at, updated_at) VALUES \
             (1, 'p', 'c', 1000, 1024, 'batch', 'alpha', 'exact', NOW(), NOW()); \
         INSERT INTO contest (id, title, description, start_time, end_time, contest_type, \
             created_at, updated_at) VALUES \
             (1, 'c', 'd', NOW(), NOW() + interval '1 hour', 'alpha', NOW(), NOW()); \
         INSERT INTO contest_problem (contest_id, problem_id, label) VALUES (1, 1, 'A'); \
         INSERT INTO contest_user (contest_id, user_id, registered_at) VALUES (1, 2, NOW()); \
         INSERT INTO submission (id, files, language, user_id, problem_id, contest_id, \
             contest_type, status, verdict, judge_epoch, max_judge_epoch, created_at) VALUES \
             (1, '[]', 'cpp', 2, 1, 1, 'alpha', 'Judged', 'Accepted', 1, 1, NOW()), \
             (2, '[]', 'cpp', 2, 1, 1, 'alpha', 'SystemError', 'SystemError', 1, 1, NOW()), \
             (3, '[]', 'cpp', 2, 1, NULL, 'beta', 'Queued', NULL, 0, 0, NOW()); \
         INSERT INTO submission_judgement (id, submission_id, version, is_current, \
             is_finalized, status, verdict, judge_epoch, created_at, queued_at) VALUES \
             (1, 1, 1, TRUE, TRUE, 'Judged', 'Accepted', 1, NOW(), NOW()), \
             (2, 2, 1, TRUE, TRUE, 'SystemError', 'SystemError', 1, NOW(), NOW()); \
         INSERT INTO code_run (id, files, language, user_id, problem_id, contest_type, status, \
             custom_test_cases, created_at) VALUES \
             (1, '[]', 'cpp', 2, 1, 'alpha', 'Judged', '[]', NOW());",
    )
    .await
    .expect("seed the released build's rows");
}

/// An installation upgrades from the released build: boot migrates a database
/// that build ran, with its rows in its shapes, to this build's schema, and
/// every row then reads through the code's entities. A pending migration that
/// assumes an empty table fails here, not on an operator's upgrade.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_database_the_released_build_ran_upgrades_to_this_build() {
    use crate::entity;
    use crate::plugin_lifecycle::Governs;
    use sea_orm::EntityTrait;

    let (_pg, port) = postgres().await;
    let db_url = url(port, "postgres");
    released_database(&connect(&db_url).await).await;

    let boot = BootSession::acquire(
        &db_url,
        &crate::database::app_session(&crate::config::DatabaseConfig::default()),
    )
    .await
    .expect("boot session");
    boot.migrate()
        .await
        .expect("boot migrates a database the released build ran");
    let db = boot.conn().as_sea_orm();

    let plugins = entity::plugin::Entity::find()
        .all(db)
        .await
        .expect("plugins");
    assert_eq!(plugins.len(), 4);
    for plugin in &plugins {
        if let Some(governs) = &plugin.governs {
            serde_json::from_value::<Governs>(governs.clone()).unwrap_or_else(|e| {
                panic!("{}'s governs reads as this build's shape: {e}", plugin.id)
            });
        }
    }
    let beta = plugins.iter().find(|p| p.id == "beta").expect("beta");
    let governs: Governs = serde_json::from_value(beta.governs.clone().expect("kept")).unwrap();
    assert!(governs.visibility);
    assert_eq!(
        governs.provides.contest_types,
        ["beta"],
        "a disabled plugin still closes the contest types it governed"
    );
    assert!(
        governs.provides.languages.is_empty()
            && governs.unchecked_problem_types.is_empty()
            && governs.hooks.is_empty()
            && governs.judging_inputs.is_empty()
            && governs.checker_languages.is_empty(),
        "a key the released build did not record reads as none"
    );

    let odd = plugins.iter().find(|p| p.id == "odd").expect("odd");
    assert_eq!(
        odd.governs, None,
        "a row in no known shape is cleared for its next load to record"
    );

    macro_rules! reads {
        ($($table:ident),* $(,)?) => {$(
            entity::$table::Entity::find()
                .all(db)
                .await
                .unwrap_or_else(|e| panic!("{} rows read: {e}", stringify!($table)));
        )*};
    }
    reads!(
        user,
        auth_session,
        refresh_token,
        device_authorization,
        plugin_replica,
        plugin_config,
        problem,
        contest,
        contest_problem,
        contest_user,
        submission,
        submission_judgement,
        code_run,
    );

    // Whether a plugin runs at a scope moved off its config rows onto a
    // record of its own, so each plugin runs where it ran: it ran where any
    // of its namespaces was on, each by its most specific row that said.
    // Each scope a config said at keeps a record of what that made it there
    // (delta ran at contest 1, its plugin-wide namespace on though its
    // contest one was off); a scope that said nothing has none, except a
    // problem in a contest where the records above would now decide
    // otherwise (gamma ran at problem 1 in contest 1 by its problem's
    // namespace, which the contest's record alone would switch off).
    let mut enablements: Vec<_> = entity::plugin_enablement::Entity::find()
        .all(db)
        .await
        .expect("enablements")
        .into_iter()
        .map(|e| (e.scope, e.ref_id, e.plugin_id, e.enabled))
        .collect();
    enablements.sort();
    let record = |scope: &str, ref_id: &str, plugin: &str, enabled: bool| {
        (
            scope.to_string(),
            ref_id.to_string(),
            plugin.to_string(),
            enabled,
        )
    };
    assert_eq!(
        enablements,
        [
            record("contest", "1", "alpha", true),
            record("contest", "1", "delta", true),
            record("contest", "1", "gamma", false),
            record("contest_problem", "1:1", "beta", false),
            record("contest_problem", "1:1", "gamma", true),
            record("plugin", "delta", "delta", true),
            record("problem", "1", "alpha", true),
            record("problem", "1", "gamma", true),
        ]
    );

    // A secret the released build stored has no ref until its plugin, which
    // says the field is secret, loads; then a save of the config as read
    // keeps it.
    secret_stored_before_refs_is_kept_by_a_save_as_read(&db_url).await;

    // The judging-inputs triggers run on an upgraded row.
    let version = || async {
        entity::problem::Entity::find_by_id(1)
            .one(db)
            .await
            .expect("problem")
            .expect("kept")
            .inputs_version
    };
    let before = version().await;
    db.execute_unprepared("UPDATE problem SET time_limit = time_limit + 1 WHERE id = 1")
        .await
        .expect("change an upgraded problem's limits");
    assert!(
        version().await > before,
        "a change to an upgraded problem counts"
    );
    boot.release().await.expect("release");
}

/// A seat change recorded without where it put each participant cannot be
/// undone, since a team moved again since could not be told from one still
/// there: the upgrade clears its undo and keeps every other batch's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_seat_change_recorded_without_where_it_led_loses_its_undo() {
    use crate::entity::participant_batch;
    use sea_orm::{EntityTrait, QueryOrder};
    use sea_orm_migration::MigratorTrait;

    let (_pg, port) = postgres().await;
    let db_url = url(port, "postgres");
    let db = connect(&db_url).await;
    released_database(&db).await;
    let before = super::Migrator::migrations()
        .iter()
        .position(|m| m.name() == "m0071_participant_batch_undo_shape")
        .expect("the migration is known");
    let applied = super::Migrator::get_applied_migrations(db.as_sea_orm())
        .await
        .expect("applied migrations")
        .len();
    super::Migrator::up(db.as_sea_orm(), Some((before - applied) as u32))
        .await
        .expect("migrate up to the one before it");
    db.execute_unprepared(
        "INSERT INTO participant_batch (contest_id, actor_id, action, changed, undo, created_at) \
         VALUES \
             (1, 1, '{\"kind\": \"set_seat\", \"room\": \"Hall A\", \"seat\": \"A1\"}', 1, \
                 '{\"op\": \"reseat\", \"rows\": \
                     [{\"user_id\": 2, \"room\": \"Hall B\", \"seat\": null}]}', NOW()), \
             (1, 1, '{\"kind\": \"enroll\"}', 1, \
                 '{\"op\": \"unenroll\", \"user_ids\": [2]}', NOW()), \
             (1, 1, '{\"kind\": \"unenroll\"}', 1, \
                 '{\"op\": \"restore\", \"rows\": [{\"user_id\": 2, \
                     \"registered_at\": \"2026-01-01T00:00:00Z\", \"room\": null, \
                     \"seat\": \"A1\", \"members\": [\"Ann\"]}]}', NOW()), \
             (1, 1, '{\"kind\": \"move_room\", \"room\": \"Hall A\"}', 1, \
                 '{\"op\": \"reseat\", \"rows\": [{\"user_id\": 2, \
                     \"before\": {\"room\": null, \"seat\": null, \"machine\": null}, \
                     \"after\": {\"room\": \"Hall A\", \"seat\": null, \"machine\": null}}]}', \
                 NOW());",
    )
    .await
    .expect("batches in the released shapes");

    let boot = BootSession::acquire(
        &db_url,
        &crate::database::app_session(&crate::config::DatabaseConfig::default()),
    )
    .await
    .expect("boot session");
    boot.migrate().await.expect("migrate");
    let batches = participant_batch::Entity::find()
        .order_by_asc(participant_batch::Column::Id)
        .all(boot.conn().as_sea_orm())
        .await
        .expect("batches");
    let ops: Vec<Option<&str>> = batches
        .iter()
        .map(|b| b.undo.as_ref().map(|u| u["op"].as_str().expect("an op")))
        .collect();
    assert_eq!(
        ops,
        [None, Some("unenroll"), Some("restore"), Some("reseat")]
    );
    for undo in batches.into_iter().filter_map(|b| b.undo) {
        serde_json::from_value::<crate::services::participant_batch::Stored>(undo)
            .expect("an undo kept reads as this build's shape");
    }
    boot.release().await.expect("release");
}

/// A plugin whose config keeps a list of stations, each with a secret token.
const STATIONS_MANIFEST: &str = r#"
name = "epsilon"
version = "0.1.0"

[config.epsilon]
title = "Stations"
scopes = ["plugin"]

[config.epsilon.properties.stations]
type = "array"
key = "name"
title = "Stations"
default = []

[config.epsilon.properties.stations.items]
type = "object"
required = ["name", "token"]

[config.epsilon.properties.stations.items.properties.name]
type = "string"
title = "Station name"
min_length = 1

[config.epsilon.properties.stations.items.properties.token]
type = "string"
title = "Token"
min_length = 1
secret = true
"#;

async fn secret_stored_before_refs_is_kept_by_a_save_as_read(db_url: &str) {
    use crate::entity::plugin_config;
    use crate::services::plugin_config::{mint_secret_ref, ref_stored_secrets, secret_refs};
    use plugin_core::manifest::StoredSecrets;
    use sea_orm::EntityTrait;

    let db = connect(db_url).await;
    let row = || async {
        plugin_config::Entity::find_by_id(("plugin".into(), "epsilon".into(), "epsilon".into()))
            .one(db.as_sea_orm())
            .await
            .expect("read")
            .expect("kept")
    };
    assert_eq!(row().await.secret_refs, serde_json::json!([]));

    let plugins = tempfile::tempdir().expect("plugins dir");
    let dir = plugins.path().join("epsilon");
    std::fs::create_dir(&dir).expect("plugin dir");
    std::fs::write(dir.join("plugin.toml"), STATIONS_MANIFEST).expect("write the manifest");
    let mut entry =
        plugin_core::registry::PluginEntry::from_dir(&dir).expect("the stations manifest");
    entry.status = plugin_core::registry::PluginStatus::Loaded;
    let ns = entry.manifest.config["epsilon"].clone();
    let registry: plugin_core::registry::PluginRegistry = std::sync::Arc::new(
        std::sync::RwLock::new([("epsilon".to_string(), entry)].into_iter().collect()),
    );
    ref_stored_secrets(&db, &registry, None).await;

    let stored = row().await;
    let refs = secret_refs(&stored.secret_refs).unwrap();
    assert_eq!(refs.len(), 1, "the stored token has its ref");
    let mut read = stored.config.clone();
    ns.show_secrets(&mut read, &refs);
    assert_eq!(read["stations"][0]["token"]["$secret"], refs[0].id.as_str());
    let kept = ns.keep_secrets(
        &mut read,
        StoredSecrets {
            config: Some(&stored.config),
            refs: &refs,
        },
        &mut mint_secret_ref,
    );
    assert_eq!(
        kept,
        Ok(refs),
        "a save of the config as read keeps the token"
    );
    assert_eq!(read, stored.config);
}

/// Each migration of this release says in its docs whether it is additive
/// (`Additive` or `Not additive`), and the upgrade guide names every one that
/// is not, since such a release is upgraded with every server stopped.
#[test]
fn the_upgrade_guide_names_every_migration_of_this_release_that_is_not_additive() {
    use sea_orm_migration::MigratorTrait;

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/migration");
    let guide = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../release/docs/upgrade.md"),
    )
    .expect("release/docs/upgrade.md");
    let names: Vec<String> = super::Migrator::migrations()
        .iter()
        .map(|m| m.name().to_owned())
        .collect();
    let released = names
        .iter()
        .position(|name| name == RELEASED)
        .expect("the released migration is known");
    for name in &names[released + 1..] {
        let source = std::fs::read_to_string(dir.join(format!("{name}.rs")))
            .unwrap_or_else(|e| panic!("{name}.rs: {e}"));
        let docs: String = source
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("///"))
            .collect::<Vec<_>>()
            .join(" ");
        let not_additive = docs.contains("Not additive");
        assert!(
            not_additive || docs.contains("Additive"),
            "{name} does not say whether it is additive"
        );
        assert_eq!(
            guide.contains(&format!("`{name}`")),
            not_additive,
            "release/docs/upgrade.md must name exactly the migrations that are not additive; \
             {name} is {}",
            if not_additive {
                "not additive"
            } else {
                "additive"
            }
        );
    }
}

/// Every migration is `mNNNN_<what>`, numbered one past the one before it.
/// Two branches that each add the next migration take the same number; this
/// fails on whichever merges second, so it renumbers before anything runs it.
#[test]
fn the_migrations_are_numbered_in_order_with_no_gaps_or_repeats() {
    use sea_orm_migration::MigratorTrait;

    for (index, migration) in super::Migrator::migrations().iter().enumerate() {
        let name = migration.name();
        let number: usize = name
            .strip_prefix('m')
            .and_then(|rest| rest.get(..4))
            .filter(|_| name.as_bytes().get(5) == Some(&b'_'))
            .and_then(|digits| digits.parse().ok())
            .unwrap_or_else(|| panic!("{name} is not named mNNNN_<what>"));
        assert_eq!(
            number,
            index + 1,
            "{name} should be m{:04}: take the next free number after master's latest",
            index + 1
        );
    }
}

/// A problem's checker language is derived by the one rule, in SQL
/// (`providers::checker_language_sql`) as in the shared Rust rule
/// (`manifest::checker_language`) the checker compiles by: the first file of
/// the stored source, in order, whose extension the checker format's
/// fleet-wide provider declares for that format, in any case. A format the
/// provider declares no compiling for, another namespace's config, or a
/// provider that changes all answer at once, since nothing is stored.
#[tokio::test]
async fn the_checker_language_is_derived_by_the_one_rule() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (_, problem_id) = crate::test_support::seed_user_and_problem(&db).await;
    db.execute_unprepared(&format!(
        "UPDATE problem SET checker_format = 'testlib' WHERE id = {problem_id}"
    ))
    .await
    .unwrap();
    let declared = serde_json::json!([
        {"namespace": "checker_source", "format": "testlib", "extension": "c", "language": "c"},
        {"namespace": "checker_source", "format": "testlib", "extension": "cpp", "language": "cpp"},
        {"namespace": "checker_source", "format": "testlib", "extension": "cc", "language": "cpp"},
        // Pattern characters are plain text, never wildcards.
        {"namespace": "checker_source", "format": "testlib", "extension": "c_p", "language": "wild"},
        {"namespace": "checker_source", "format": "testlib", "extension": "x%", "language": "wild"},
        // Languages sharing an extension tie by language, bytewise, whatever
        // order they are declared in.
        {"namespace": "checker_source", "format": "testlib", "extension": "h", "language": "zeta"},
        {"namespace": "checker_source", "format": "testlib", "extension": "h", "language": "alpha"},
        // Only ASCII letters fold.
        {"namespace": "checker_source", "format": "testlib", "extension": "é", "language": "accent"},
    ]);
    let governs = |languages: &serde_json::Value| {
        serde_json::json!({
            "visibility": false, "contest_types": [], "problem_types": [],
            "checker_formats": ["testlib", "other"], "languages": [],
            "unchecked_problem_types": [], "hooks": [], "judging_inputs": [],
            "checker_languages": languages,
        "practice_contest_types": [], "config_namespaces": [],
        "outside_contest": [],
        })
        .to_string()
    };
    db.execute_unprepared(&format!(
        "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) \
         VALUES ('checkers', TRUE, 0, NOW(), '{}')",
        governs(&declared)
    ))
    .await
    .unwrap();
    // The Rust rule over the same declaration (language to extensions).
    let mut rule = std::collections::BTreeMap::<String, Vec<String>>::new();
    for entry in declared.as_array().unwrap() {
        rule.entry(entry["language"].as_str().unwrap().to_owned())
            .or_default()
            .push(entry["extension"].as_str().unwrap().to_owned());
    }
    let derived = || {
        let db = db.clone();
        async move {
            crate::providers::checker_language_of(&db, problem_id)
                .await
                .unwrap()
        }
    };
    let files = |names: &[&str]| {
        serde_json::json!({
            "files": names.iter().map(|n| serde_json::json!({"filename": n, "content": ""}))
                .collect::<Vec<_>>(),
        })
    };
    let store = |names: &[&str]| {
        format!(
            "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) \
             VALUES ('problem', '{problem_id}', 'checkers:checker_source', '{}', 0, NOW()) \
             ON CONFLICT (scope, ref_id, namespace) DO UPDATE SET config = EXCLUDED.config",
            files(names)
        )
    };
    let sources: [&[&str]; 14] = [
        &["testlib.h", "check.cpp"],
        &["check.c", "other.cpp"],
        &["README", "CHECK.CPP"],
        &["Check.Cc", "check.c"],
        &["testlib.h"],
        &["check.cpp.txt", "a.c"],
        &[],
        &["check.cpp"],
        &["a.xyz", "b.x%"],
        &["a.H"],
        &["check.é"],
        &["check.É"],
        &["noextension", ".c"],
        &["trailing.", "a.c"],
    ];
    for names in sources {
        db.execute_unprepared(&store(names)).await.unwrap();
        assert_eq!(
            derived().await.as_deref(),
            plugin_core::manifest::checker_language(&rule, names.iter().copied()),
            "{names:?}"
        );
    }

    db.execute_unprepared(&store(&["check.cpp"])).await.unwrap();
    assert_eq!(derived().await.as_deref(), Some("cpp"));
    // Another namespace's config is no checker source.
    db.execute_unprepared(&format!(
        "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) \
         VALUES ('problem', '{problem_id}', 'checkers:options', '{}', 0, NOW())",
        files(&["check.c"])
    ))
    .await
    .unwrap();
    assert_eq!(derived().await.as_deref(), Some("cpp"));
    // A format the provider declares no compiling for has no checker language.
    db.execute_unprepared(&format!(
        "UPDATE problem SET checker_format = 'other' WHERE id = {problem_id}"
    ))
    .await
    .unwrap();
    assert_eq!(derived().await, None);
    db.execute_unprepared(&format!(
        "UPDATE problem SET checker_format = 'testlib' WHERE id = {problem_id}"
    ))
    .await
    .unwrap();
    // A provider that sorts first and declares no compiling takes the format.
    db.execute_unprepared(&format!(
        "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) \
         VALUES ('a-checkers', TRUE, 0, NOW(), '{}')",
        governs(&serde_json::json!([]))
    ))
    .await
    .unwrap();
    assert_eq!(derived().await, None);
    db.execute_unprepared("UPDATE plugin SET is_enabled = FALSE WHERE id = 'a-checkers'")
        .await
        .unwrap();
    assert_eq!(derived().await.as_deref(), Some("cpp"));
    // A declaration's change takes effect at once.
    db.execute_unprepared(
        "UPDATE plugin SET governs = jsonb_set(governs, '{checker_languages}', '[]') \
         WHERE id = 'checkers'",
    )
    .await
    .unwrap();
    assert_eq!(derived().await, None);
    // A source that is gone has no checker language.
    db.execute_unprepared(&store(&["check.cpp"])).await.unwrap();
    db.execute_unprepared("DELETE FROM plugin_config WHERE namespace = 'checkers:checker_source'")
        .await
        .unwrap();
    assert_eq!(derived().await, None);
}

/// A unit whose checker compiles the problem's checker source needs that
/// source's language as much as its own (derived from the stored source,
/// `providers::checker_language_sql`), and while every provider of that
/// language is disabled the work is parked, unclaimed, until one is enabled.
/// A checker that declares no compiling for the format needs none. Here,
/// beside the derivation's pin, since the stored source is a config written
/// directly.
#[tokio::test]
async fn work_whose_checker_language_plugin_is_disabled_is_parked_until_it_is_enabled() {
    use crate::services::judging::tests::{claimable, new_submission};
    let (_pg, db) = crate::test_support::postgres().await;
    let (sub, _) = new_submission(&db).await;
    let problem_id = sub.problem_id;
    let checker = |languages: serde_json::Value| {
        format!(
            "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) VALUES \
               ('checkers', TRUE, 0, NOW(), '{}') \
             ON CONFLICT (id) DO UPDATE SET governs = EXCLUDED.governs",
            serde_json::json!({
                "visibility": false, "contest_types": [], "problem_types": [],
                "checker_formats": ["lines"], "languages": [],
                "unchecked_problem_types": [], "hooks": [], "judging_inputs": [],
                "checker_languages": languages,
            "practice_contest_types": [], "config_namespaces": [],
            "outside_contest": [],
            })
        )
    };
    let compilers = |enabled: bool| {
        format!(
            "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) VALUES \
               ('compilers', {enabled}, 0, NOW(), '{}') \
             ON CONFLICT (id) DO UPDATE SET is_enabled = EXCLUDED.is_enabled",
            serde_json::json!({
                "visibility": false, "contest_types": [], "problem_types": [],
                "checker_formats": [], "languages": ["checker-cpp"],
                "unchecked_problem_types": [], "hooks": [], "judging_inputs": [],
                "checker_languages": [],
            "practice_contest_types": [], "config_namespaces": [],
            "outside_contest": [],
            })
        )
    };
    db.execute_unprepared(&checker(serde_json::json!([
        {"namespace": "checker_source", "format": "lines", "extension": "cpp", "language": "checker-cpp"},
    ])))
    .await
    .unwrap();
    db.execute_unprepared(&compilers(false)).await.unwrap();
    db.execute_unprepared(&format!(
        "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) \
         VALUES ('problem', '{problem_id}', 'checkers:checker_source', \
                 '{{\"files\": [{{\"filename\": \"check.cpp\", \"content\": \"\"}}]}}', 0, NOW())"
    ))
    .await
    .unwrap();
    assert_eq!(
        crate::providers::checker_language_of(&db, problem_id)
            .await
            .unwrap()
            .as_deref(),
        Some("checker-cpp")
    );
    assert_eq!(
        claimable(&db).await,
        0,
        "parked while its compiler is disabled"
    );
    db.execute_unprepared(&compilers(true)).await.unwrap();
    assert_eq!(claimable(&db).await, 1, "it resumes");

    new_submission(&db).await;
    db.execute_unprepared(&compilers(false)).await.unwrap();
    db.execute_unprepared(&checker(serde_json::json!([])))
        .await
        .unwrap();
    assert_eq!(
        claimable(&db).await,
        1,
        "a checker that compiles nothing needs no language"
    );
}

/// Every change to what judging reads of a problem counts in its
/// `inputs_version`, whatever path makes it: its limits, type and checker
/// format, its test cases, its additional files, the type of a contest it is
/// in and its default contest type, which contests it is in, and the
/// configs of a namespace its plugin declares a judging input at every scope
/// the cascade reads (the problem's, its contest problem's, its contest's;
/// the plugin's moves that plugin's inputs epoch instead). A change to
/// anything else (its title, its label in a contest, a config of a namespace
/// judging does not read) does not.
#[tokio::test]
async fn every_change_to_a_problems_judging_inputs_counts_in_its_version() {
    use sea_orm::EntityTrait;
    let (_pg, db) = crate::test_support::postgres().await;
    let (_, problem_id) = crate::test_support::seed_user_and_problem(&db).await;
    let exec = |sql: String| {
        let db = db.clone();
        async move {
            db.execute_unprepared(&sql).await.unwrap();
        }
    };
    let version = || {
        let db = db.clone();
        async move {
            crate::entity::problem::Entity::find_by_id(problem_id)
                .one(&db)
                .await
                .unwrap()
                .unwrap()
                .inputs_version
        }
    };
    exec(format!(
        "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) VALUES \
           ('judge', TRUE, 0, NOW(), '{governs}'), ('display', TRUE, 0, NOW(), '{display}'); \
         INSERT INTO contest (id, title, description, start_time, end_time, contest_type, \
                              created_at, updated_at) \
         VALUES (7, 'c', '', NOW(), NOW() + interval '1 day', 'judge', NOW(), NOW()), \
                (8, 'd', '', NOW(), NOW() + interval '1 day', 'judge', NOW(), NOW()); \
         INSERT INTO contest_problem (contest_id, problem_id, label, position) \
         VALUES (7, {problem_id}, 'A', 0)",
        governs = serde_json::json!({
            "visibility": false, "contest_types": ["judge"], "problem_types": [],
            "checker_formats": [], "languages": [], "unchecked_problem_types": [],
            "hooks": [], "judging_inputs": ["checker"], "checker_languages": [],
        "practice_contest_types": [], "config_namespaces": [],
        "outside_contest": [],
        }),
        display = serde_json::json!({
            "visibility": false, "contest_types": [], "problem_types": [],
            "checker_formats": [], "languages": [], "unchecked_problem_types": [],
            "hooks": [], "judging_inputs": [], "checker_languages": [],
        "practice_contest_types": [], "config_namespaces": [],
        "outside_contest": [],
        }),
    ))
    .await;
    let mut last = version().await;
    let changes = [
        (
            "title",
            "UPDATE problem SET title = 'renamed' WHERE id = {p}".to_string(),
            false,
        ),
        (
            "time limit",
            "UPDATE problem SET time_limit = time_limit + 1 WHERE id = {p}".into(),
            true,
        ),
        (
            "memory limit",
            "UPDATE problem SET memory_limit = memory_limit + 1 WHERE id = {p}".into(),
            true,
        ),
        (
            "checker format",
            "UPDATE problem SET checker_format = 'exact' WHERE id = {p}".into(),
            true,
        ),
        (
            "problem type",
            "UPDATE problem SET problem_type = 'other' WHERE id = {p}".into(),
            true,
        ),
        (
            "test case added",
            "INSERT INTO test_case (input, expected_output, score, label, is_sample, position, \
                                    problem_id, created_at) \
             VALUES ('1', '1', 10, 't1', false, 0, {p}, NOW())"
                .into(),
            true,
        ),
        (
            "test case changed",
            "UPDATE test_case SET score = 20 WHERE problem_id = {p}".into(),
            true,
        ),
        (
            "test case removed",
            "DELETE FROM test_case WHERE problem_id = {p}".into(),
            true,
        ),
        (
            "additional file",
            "INSERT INTO additional_file (id, problem_id, language, path, content_hash, filename, \
                                          size, created_at) \
             VALUES (gen_random_uuid(), {p}, 'cpp', 'grader.cpp', 'h', 'grader.cpp', 1, NOW())"
                .into(),
            true,
        ),
        (
            "problem config",
            "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) \
             VALUES ('problem', '{p}', 'judge:checker', '{{}}', 0, NOW())"
                .into(),
            true,
        ),
        (
            "problem config saved as it was",
            "UPDATE plugin_config SET config = config, updated_at = NOW() + interval '1 minute' \
             WHERE scope = 'problem' AND ref_id = '{p}'"
                .into(),
            false,
        ),
        (
            "problem config changed",
            "UPDATE plugin_config SET config = '{\"k\": 1}' \
             WHERE scope = 'problem' AND ref_id = '{p}'"
                .into(),
            true,
        ),
        (
            "contest-problem config",
            "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) \
             VALUES ('contest_problem', '7:{p}', 'judge:checker', '{{}}', 0, NOW())"
                .into(),
            true,
        ),
        (
            "contest config",
            "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) \
             VALUES ('contest', '7', 'judge:checker', '{{}}', 0, NOW())"
                .into(),
            true,
        ),
        (
            "another contest's config",
            "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) \
             VALUES ('contest', '8', 'judge:checker', '{{}}', 0, NOW())"
                .into(),
            false,
        ),
        (
            // A plugin-scope config moves its plugin's epoch, not every
            // problem's version (below).
            "plugin config",
            "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) \
             VALUES ('plugin', 'judge', 'checker', '{{}}', 0, NOW())"
                .into(),
            false,
        ),
        (
            "a config judging does not read",
            "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) \
             VALUES ('problem', '{p}', 'display:checker', '{{}}', 0, NOW()), \
                    ('contest', '7', 'judge:standings', '{{}}', 0, NOW()), \
                    ('plugin', 'display', 'checker', '{{}}', 0, NOW())"
                .into(),
            false,
        ),
        (
            "contest type",
            "UPDATE contest SET contest_type = 'other' WHERE id = 7".into(),
            true,
        ),
        (
            "another contest's type",
            "UPDATE contest SET contest_type = 'other' WHERE id = 8".into(),
            false,
        ),
        (
            "default contest type",
            "UPDATE problem SET default_contest_type = 'other' WHERE id = {p}".into(),
            true,
        ),
        (
            "added to a contest",
            "INSERT INTO contest_problem (contest_id, problem_id, label, position) \
             VALUES (8, {p}, 'B', 1)"
                .into(),
            true,
        ),
        (
            "relabelled in a contest",
            "UPDATE contest_problem SET label = 'C', position = 2 \
             WHERE contest_id = 8 AND problem_id = {p}"
                .into(),
            false,
        ),
        (
            "removed from a contest",
            "DELETE FROM contest_problem WHERE contest_id = 8 AND problem_id = {p}".into(),
            true,
        ),
        (
            "another problem's config",
            "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) \
             VALUES ('problem', '999999', 'judge:checker', '{{}}', 0, NOW())"
                .into(),
            false,
        ),
        (
            // Whether a plugin that declares judging inputs runs comes with
            // every config it reads.
            "problem enablement",
            "INSERT INTO plugin_enablement (scope, ref_id, plugin_id, enabled) \
             VALUES ('problem', '{p}', 'judge', TRUE)"
                .into(),
            true,
        ),
        (
            "problem enablement saved as it was",
            "UPDATE plugin_enablement SET updated_at = NOW() + interval '1 minute' \
             WHERE scope = 'problem' AND ref_id = '{p}'"
                .into(),
            false,
        ),
        (
            "problem enablement switched",
            "UPDATE plugin_enablement SET enabled = FALSE \
             WHERE scope = 'problem' AND ref_id = '{p}'"
                .into(),
            true,
        ),
        (
            "contest enablement",
            "INSERT INTO plugin_enablement (scope, ref_id, plugin_id, enabled) \
             VALUES ('contest', '7', 'judge', TRUE)"
                .into(),
            true,
        ),
        (
            "contest enablement removed",
            "DELETE FROM plugin_enablement WHERE scope = 'contest' AND ref_id = '7'".into(),
            true,
        ),
        (
            "the enablement of a plugin judging does not read",
            "INSERT INTO plugin_enablement (scope, ref_id, plugin_id, enabled) \
             VALUES ('problem', '{p}', 'display', TRUE), ('plugin', 'display', 'display', TRUE)"
                .into(),
            false,
        ),
        (
            // Like a plugin-scope config, it moves its plugin's epoch.
            "plugin enablement",
            "INSERT INTO plugin_enablement (scope, ref_id, plugin_id, enabled) \
             VALUES ('plugin', 'judge', 'judge', TRUE)"
                .into(),
            false,
        ),
    ];
    for (what, sql, counts) in changes {
        exec(
            sql.replace("{p}", &problem_id.to_string())
                .replace("{{}}", "{}"),
        )
        .await;
        let now = version().await;
        assert_eq!(now > last, counts, "{what}: {last} -> {now}");
        last = now;
    }

    // Each plugin-scope judging-input config or enablement moved exactly
    // its plugin's epoch: one each for `judge`, none for `display`, whose
    // namespace judging does not read.
    let epochs: Vec<(String, i32)> = db
        .query_all_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Postgres,
            "SELECT id, inputs_epoch FROM plugin ORDER BY id",
        ))
        .await
        .unwrap()
        .iter()
        .map(|r| {
            (
                r.try_get("", "id").unwrap(),
                r.try_get("", "inputs_epoch").unwrap(),
            )
        })
        .collect();
    assert_eq!(
        epochs,
        [("display".to_string(), 0), ("judge".to_string(), 2)]
    );

    // A restore (a bundle import) puts rows back as they were: it counts
    // nothing.
    let txn = db.begin().await.unwrap();
    txn.execute_unprepared(crate::services::judging::RESTORING)
        .await
        .unwrap();
    txn.execute_unprepared(&format!(
        "INSERT INTO test_case (input, expected_output, score, label, is_sample, position, \
                                problem_id, created_at) \
         VALUES ('2', '2', 10, 't2', false, 1, {problem_id}, NOW()); \
         UPDATE problem SET time_limit = time_limit + 1 WHERE id = {problem_id}"
    ))
    .await
    .unwrap();
    txn.commit().await.unwrap();
    assert_eq!(version().await, last, "a restore counts nothing");
}

/// `plugin_governs_declarations` fails closed on a row recorded before it: a
/// plugin that decides visibility withholds every kind of read outside its
/// contests until its manifest is recorded again and narrows that to what it
/// declares, so a plugin that never loads again keeps its problems hidden; a
/// plugin that decides no visibility withholds nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn governs_declarations_withhold_every_read_outside_a_contest_of_a_visibility_plugin() {
    use sea_orm_migration::MigratorTrait;

    let (_pg, port) = postgres().await;
    let db = connect(&url(port, "postgres")).await;
    let before = super::Migrator::migrations()
        .iter()
        .position(|m| m.name() == "m0025_plugin_governs_declarations")
        .expect("m0025 is known");
    super::Migrator::up(db.as_sea_orm(), Some(before as u32))
        .await
        .expect("migrate up to m0025");
    let governs = |visibility: bool| {
        serde_json::json!({
            "visibility": visibility, "contest_types": ["t"], "problem_types": [],
            "checker_formats": [], "languages": [], "unchecked_problem_types": [],
            "hooks": [], "judging_inputs": [], "checker_languages": [],
        })
        .to_string()
    };
    db.execute_unprepared(&format!(
        "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) VALUES \
             ('decides', TRUE, 0, NOW(), '{}'), ('judges', TRUE, 0, NOW(), '{}')",
        governs(true),
        governs(false)
    ))
    .await
    .expect("seed plugins recorded before m0025");
    super::Migrator::up(db.as_sea_orm(), Some(1))
        .await
        .expect("run m0025");

    let outside = rows(
        &db,
        "SELECT id || ':' || (governs -> 'outside_contest')::text AS fact FROM plugin",
    )
    .await;
    let every: Vec<String> = plugin_core::manifest::VisibilityKind::ALL
        .iter()
        .filter(|k| !k.only_in_a_contest())
        .map(|k| format!("\"{}\"", k.as_str()))
        .collect();
    assert_eq!(
        outside,
        BTreeSet::from([
            format!("decides:[{}]", every.join(", ")),
            "judges:[]".to_string(),
        ])
    );
}
