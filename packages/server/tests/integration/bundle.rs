//! `server::bundle`: a contest exported from one server restores onto another
//! with every row and blob, accounts merge by username without touching the
//! target's credentials or roles, and an export never writes a partial
//! archive.

use std::sync::Arc;

use common::storage::BlobStore;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use server::bundle::{ExportOptions, ImportOptions, Selection};

use crate::common::{TestApp, routes};

async fn text(app: &TestApp, sql: &str) -> String {
    app.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
        .expect("one row")
        .try_get::<String>("", "v")
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
}

async fn exec(app: &TestApp, sql: &str) {
    app.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// Every row of `table`, as JSON, in key order.
async fn rows(app: &TestApp, table: &str, order: &str) -> String {
    text(
        app,
        &format!("SELECT coalesce(json_agg(t ORDER BY {order}), '[]')::text AS v FROM {table} t"),
    )
    .await
}

async fn export(app: &TestApp, options: ExportOptions) -> anyhow::Result<Vec<u8>> {
    let mut archive = Vec::new();
    server::bundle::export(
        &app.db,
        &*app.state.blob_store,
        &app.state.config.plugin.plugins_dir,
        &options,
        &mut archive,
    )
    .await?;
    Ok(archive)
}

async fn import(app: &TestApp, archive: &[u8], options: ImportOptions) -> anyhow::Result<()> {
    let store: Arc<dyn BlobStore> = app.state.blob_store.clone();
    server::bundle::import(&app.db, store, options, archive)
        .await
        .map(|_| ())
}

/// A source server holding one contest: a problem with an inline and a
/// blob-backed test case, an attachment, an additional file, a contest
/// attachment, problem and contest plugin config, and a roster of two
/// accounts, one with a custom role. Returns the contest id and the blob's hash.
async fn seed_contest(app: &TestApp) -> (i32, String) {
    let admin = app
        .create_user_with_role("bundle_admin", "pass1234", "admin")
        .await;
    let problem = app.create_problem(&admin, "A + B").await;
    app.create_test_case(problem, &admin).await;
    let attachment = app
        .upload_attachment(problem, "notes.txt", b"read me".to_vec(), None, &admin)
        .await;
    assert_eq!(attachment.status, 201, "{}", attachment.text);
    let extra = app
        .upload_additional_file(
            problem,
            "grader.cpp",
            b"int main(){}".to_vec(),
            "cpp",
            &admin,
        )
        .await;
    assert_eq!(extra.status, 201, "{}", extra.text);

    let blob = app
        .state
        .blob_store
        .put(b"1 2\n3 4\n")
        .await
        .expect("store a test case body")
        .to_hex();
    exec(
        app,
        &format!(
            "INSERT INTO test_case (input, expected_output, input_blob_hash, input_size, \
               score, label, is_sample, position, problem_id, created_at) \
             VALUES ('', '3', '{blob}', 8, 10, 'big', false, 1, {problem}, now())"
        ),
    )
    .await;

    let contest = app.create_contest(&admin, "Bundle Cup", true, false).await;
    app.add_problem_to_contest(contest, problem, &admin).await;
    let statements = app
        .upload_contest_attachment(contest, "statements.pdf", b"%PDF".to_vec(), &admin)
        .await;
    assert_eq!(statements.status, 201, "{}", statements.text);
    // A picture of the contest's broadcast artwork.
    let artwork = app
        .state
        .blob_store
        .put(b"\x89PNG broadcast artwork")
        .await
        .expect("store a broadcast picture")
        .to_hex();
    exec(
        app,
        &format!(
            "INSERT INTO contest_broadcast_asset (contest_id, content_hash, name, content_type, \
               width, height, size, created_at) \
             VALUES ({contest}, '{artwork}', 'Backdrop', 'image/png', 1920, 1080, 23, now())"
        ),
    )
    .await;
    exec(
        app,
        &format!(
            "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) VALUES \
             ('problem', '{problem}', 'server-plugin:bundled', '{{\"tolerance\": 1}}', 0, now()), \
             ('contest', '{contest}', 'server-plugin:bundled', '{{\"freeze\": 60}}', 0, now())"
        ),
    )
    .await;

    for name in ["carol", "dave"] {
        let token = app
            .create_user_with_role(name, "source-password", "contestant")
            .await;
        app.register_for_contest(contest, &token).await;
    }
    exec(
        app,
        "UPDATE \"user\" SET display_name = 'Carol C.' WHERE username = 'carol'; \
         INSERT INTO role (name) VALUES ('volunteer'); \
         INSERT INTO role_permission (role, permission) VALUES \
           ('volunteer', 'contest:manage'), ('contestant', 'problem:manage'); \
         INSERT INTO user_role (user_id, role) SELECT id, 'volunteer' FROM \"user\" \
           WHERE username IN ('carol', 'dave')",
    )
    .await;
    (contest, blob)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contest_bundle_restores_every_row_and_blob_onto_another_server() {
    let source = TestApp::spawn().await;
    let (contest, blob) = seed_contest(&source).await;
    let archive = export(
        &source,
        ExportOptions {
            selection: Selection::Contest(contest),
            with_secrets: false,
        },
    )
    .await
    .expect("export");

    let target = TestApp::spawn().await;
    // The target already has an active `CAROL`: the same account as the
    // bundle's `carol`, with its own password and id.
    target
        .create_user_with_role("someone_first", "pass1234", "contestant")
        .await;
    target
        .create_user_with_role("CAROL", "target-password", "contestant")
        .await;
    let carol_before = text(
        &target,
        "SELECT id::text || ' ' || password AS v FROM \"user\" WHERE username = 'CAROL'",
    )
    .await;

    import(&target, &archive, ImportOptions::default())
        .await
        .expect("import");
    // The import marks what it restores for a config issues recheck, which
    // finds nothing here and clears the marks.
    server::services::recheck_marked(&target.state).await;

    for (table, order) in [
        ("problem", "id"),
        ("test_case", "id"),
        ("problem_attachment", "id"),
        ("additional_file", "id"),
        ("contest", "id"),
        ("contest_attachment", "id"),
        ("contest_broadcast_asset", "content_hash"),
        ("contest_problem", "contest_id, problem_id"),
        ("plugin_config", "scope, ref_id, namespace"),
    ] {
        assert_eq!(
            rows(&target, table, order).await,
            rows(&source, table, order).await,
            "{table} differs after the round trip"
        );
    }

    // The roster follows the accounts by username.
    let roster = "SELECT string_agg(u.username, ',' ORDER BY u.username) AS v \
                  FROM contest_user cu JOIN \"user\" u ON u.id = cu.user_id";
    assert_eq!(text(&target, roster).await, "CAROL,dave");
    assert_eq!(
        text(
            &target,
            "SELECT count(*)::text AS v FROM \"user\" WHERE lower(username) = 'carol'"
        )
        .await,
        "1",
        "a username differing only in case is the same account"
    );
    // An existing account keeps its id and credentials.
    assert_eq!(
        text(
            &target,
            "SELECT id::text || ' ' || password AS v FROM \"user\" WHERE username = 'CAROL'"
        )
        .await,
        carol_before
    );
    // ... and its roles: the bundle's `carol` holds `volunteer`, the target's
    // does not, and the import grants it nothing.
    assert_eq!(
        text(
            &target,
            "SELECT string_agg(ur.role, ',' ORDER BY ur.role) AS v FROM user_role ur \
             JOIN \"user\" u ON u.id = ur.user_id WHERE u.username = 'CAROL'"
        )
        .await,
        "contestant"
    );
    // A new account carries its profile and no password.
    assert_eq!(
        text(
            &target,
            "SELECT display_name || '|' || (password IS NULL)::text AS v FROM \"user\" \
             WHERE username = 'dave'"
        )
        .await,
        "dave|true"
    );
    // A role the target lacked comes with its permissions; a role it had
    // gains none.
    assert_eq!(
        text(
            &target,
            "SELECT string_agg(r.role || ':' || r.permission, ',') AS v FROM role_permission r \
             WHERE r.role = 'volunteer' OR r.permission = 'problem:manage'"
        )
        .await,
        "volunteer:contest:manage"
    );
    assert_eq!(
        text(
            &target,
            "SELECT string_agg(ur.role, ',' ORDER BY ur.role) AS v FROM user_role ur \
             JOIN \"user\" u ON u.id = ur.user_id WHERE u.username = 'dave'"
        )
        .await,
        "contestant,volunteer"
    );

    let hash = common::storage::ContentHash::from_hex(&blob).unwrap();
    assert_eq!(
        target.state.blob_store.get(&hash).await.expect("blob"),
        b"1 2\n3 4\n"
    );

    // New rows on the target do not collide with the restored ids.
    let after = target
        .create_user_with_role("admin2", "pass1234", "admin")
        .await;
    let problem = target.create_problem(&after, "Next").await;
    assert!(problem > 0);

    // The target now has problems that contest links reference.
    let refused = import(&target, &archive, ImportOptions::default())
        .await
        .expect_err("problems exist");
    assert!(
        refused.to_string().contains("--replace-problems"),
        "{refused}"
    );
    let refused = import(
        &target,
        &archive,
        ImportOptions {
            replace_problems: true,
            ..Default::default()
        },
    )
    .await
    .expect_err("contest links reference the problems");
    assert!(refused.to_string().contains("contest_problem"), "{refused}");
    // The target holds the bundle's contest id: the contest it has now.
    let refused = import(
        &target,
        &archive,
        ImportOptions {
            replace_problems: true,
            wipe_dependents: true,
            ..Default::default()
        },
    )
    .await
    .expect_err("the contest exists");
    assert!(
        refused.to_string().contains("--replace-contest"),
        "{refused}"
    );
    import(
        &target,
        &archive,
        ImportOptions {
            replace_problems: true,
            replace_contest: true,
            wipe_dependents: true,
        },
    )
    .await
    .expect("replace");
    server::services::recheck_marked(&target.state).await;
    assert_eq!(
        rows(&target, "problem", "id").await,
        rows(&source, "problem", "id").await
    );
}

/// A contest bundle restores the contest as it was exported: imported onto a
/// server whose contest has the same id, it replaces that contest, keeping
/// none of its roster, its clarifications or its contest-scope configs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contest_import_replaces_the_contest_with_its_id() {
    let source = TestApp::spawn().await;
    let (contest, _) = seed_contest(&source).await;
    let archive = export(
        &source,
        ExportOptions {
            selection: Selection::Contest(contest),
            with_secrets: false,
        },
    )
    .await
    .expect("export");

    let target = TestApp::spawn().await;
    import(&target, &archive, ImportOptions::default())
        .await
        .expect("import onto an empty server");
    // The target's contest with that id gains what the bundle lacks.
    let erin = target
        .create_user_with_role("erin", "pass1234", "contestant")
        .await;
    target.register_for_contest(contest, &erin).await;
    exec(
        &target,
        &format!(
            "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) \
             VALUES ('contest', '{contest}', 'server-plugin:extra', '{{}}', 0, now()); \
             INSERT INTO clarification (contest_id, author_id, content, clarification_type, created_at, updated_at) \
             SELECT {contest}, id, 'Is it open?', 'question', now(), now() FROM \"user\" WHERE username = 'erin'"
        ),
    )
    .await;

    import(
        &target,
        &archive,
        ImportOptions {
            replace_problems: true,
            replace_contest: true,
            wipe_dependents: true,
        },
    )
    .await
    .expect("replace the contest");

    for (what, sql) in [
        (
            "roster",
            format!(
                "SELECT string_agg(u.username, ',' ORDER BY u.username) AS v FROM contest_user cu \
                 JOIN \"user\" u ON u.id = cu.user_id WHERE cu.contest_id = {contest}"
            ),
        ),
        (
            "contest configs",
            format!(
                "SELECT string_agg(namespace, ',' ORDER BY namespace) AS v FROM plugin_config \
                 WHERE scope = 'contest' AND ref_id = '{contest}'"
            ),
        ),
        (
            "clarifications",
            format!("SELECT count(*)::text AS v FROM clarification WHERE contest_id = {contest}"),
        ),
    ] {
        assert_eq!(
            text(&target, &sql).await,
            text(&source, &sql).await,
            "{what}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_export_with_a_missing_blob_writes_nothing() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("bundle_admin", "pass1234", "admin")
        .await;
    let problem = app.create_problem(&admin, "Lost").await;
    let absent = "ab".repeat(32);
    exec(
        &app,
        &format!(
            "INSERT INTO test_case (input, expected_output, input_blob_hash, input_size, \
               score, label, is_sample, position, problem_id, created_at) \
             VALUES ('', '', '{absent}', 1, 0, 'gone', false, 0, {problem}, now())"
        ),
    )
    .await;
    let mut archive = Vec::new();
    let err = server::bundle::export(
        &app.db,
        &*app.state.blob_store,
        &app.state.config.plugin.plugins_dir,
        &ExportOptions {
            selection: Selection::Problems(vec![problem]),
            with_secrets: false,
        },
        &mut archive,
    )
    .await
    .expect_err("a missing blob fails the export");
    assert!(err.to_string().contains(&absent), "{err}");
    assert!(
        archive.is_empty(),
        "a failed export wrote {} bytes",
        archive.len()
    );
}

/// An account a bundle brings without its password has none: signing in to
/// it is refused like a wrong password, admins see that it has none, and it
/// signs in once an admin sets one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_account_imported_without_its_password_signs_in_once_one_is_set() {
    let source = TestApp::spawn().await;
    let (contest, _) = seed_contest(&source).await;
    let archive = export(
        &source,
        ExportOptions {
            selection: Selection::Contest(contest),
            with_secrets: false,
        },
    )
    .await
    .expect("export");
    let target = TestApp::spawn().await;
    let admin = target
        .create_user_with_role("target_admin", "pass1234", "admin")
        .await;
    import(&target, &archive, ImportOptions::default())
        .await
        .expect("import");

    for password in ["source-password", ""] {
        let login = target
            .post_without_token(
                routes::LOGIN,
                &serde_json::json!({ "username": "dave", "password": password }),
            )
            .await;
        if password.is_empty() {
            assert_eq!(login.status, 400, "{}", login.text);
        } else {
            assert_eq!(login.status, 401, "{}", login.text);
            assert_eq!(login.body["code"], "INVALID_CREDENTIALS");
        }
    }

    let users = target.get_with_token(routes::USERS, &admin).await;
    assert_eq!(users.status, 200, "{}", users.text);
    let dave = users.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["username"] == "dave");
    let dave = dave.expect("dave is listed").clone();
    assert_eq!(dave["has_password"], false, "{dave}");
    let admin_row = users.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["username"] == "target_admin");
    assert_eq!(admin_row.expect("admin is listed")["has_password"], true);

    let id = dave["id"].as_i64().unwrap() as i32;
    let set = target
        .patch_with_token(
            &routes::user(id),
            &serde_json::json!({ "password": "a-new-password" }),
            &admin,
        )
        .await;
    assert_eq!(set.status, 200, "{}", set.text);
    assert_eq!(set.body["has_password"], true);
    let login = target
        .post_without_token(
            routes::LOGIN,
            &serde_json::json!({ "username": "dave", "password": "a-new-password" }),
        )
        .await;
    assert_eq!(login.status, 200, "{}", login.text);
}

/// One problem with a problem-scope config, on a server that also has a
/// plugin-wide setting `{"who": "<who>"}`. Returns the problem's id.
async fn seed_problem_with_configs(app: &TestApp, who: &str) -> i32 {
    let admin = app
        .create_user_with_role("bundle_config_admin", "pass1234", "admin")
        .await;
    let problem = app.create_problem(&admin, "Configured").await;
    exec(
        app,
        &format!(
            "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) VALUES \
             ('problem', '{problem}', 'server-plugin:bundled', '{{\"from\": \"{who}\"}}', 0, now()), \
             ('plugin', 'server-plugin', 'settings', '{{\"who\": \"{who}\"}}', 0, now())"
        ),
    )
    .await;
    problem
}

async fn plugin_settings(app: &TestApp) -> String {
    text(
        app,
        "SELECT coalesce((SELECT config::text FROM plugin_config \
         WHERE scope = 'plugin' AND ref_id = 'server-plugin'), 'none') AS v",
    )
    .await
}

/// A bundle carries the configs of what it exports, never a plugin's
/// fleet-wide settings: importing a problem leaves the target's own settings
/// as they were, and brings none to a target that has none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bundle_carries_no_plugin_wide_config() {
    let source = TestApp::spawn().await;
    let problem = seed_problem_with_configs(&source, "source").await;
    let archive = export(
        &source,
        ExportOptions {
            selection: Selection::Problems(vec![problem]),
            with_secrets: false,
        },
    )
    .await
    .expect("export");

    let target = TestApp::spawn().await;
    exec(
        &target,
        "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) \
         VALUES ('plugin', 'server-plugin', 'settings', '{\"who\": \"target\"}', 0, now())",
    )
    .await;
    import(&target, &archive, ImportOptions::default())
        .await
        .expect("import");
    assert_eq!(plugin_settings(&target).await, r#"{"who": "target"}"#);
    assert_eq!(
        text(
            &target,
            "SELECT string_agg(scope || '/' || ref_id || '/' || namespace, ',') AS v \
             FROM plugin_config WHERE scope <> 'plugin'"
        )
        .await,
        format!("problem/{problem}/server-plugin:bundled"),
        "the problem's own config comes along"
    );

    let empty = TestApp::spawn().await;
    import(&empty, &archive, ImportOptions::default())
        .await
        .expect("import");
    assert_eq!(plugin_settings(&empty).await, "none");
}

/// Replacing the target's problems replaces their configs too: no config of
/// a replaced problem, at the problem scope or in a contest, survives to
/// configure the imported problem that takes its id.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replacing_problems_removes_the_configs_of_the_replaced_ones() {
    let source = TestApp::spawn().await;
    let admin = source
        .create_user_with_role("bundle_replace_admin", "pass1234", "admin")
        .await;
    let problem = source.create_problem(&admin, "Fresh").await;
    let archive = export(
        &source,
        ExportOptions {
            selection: Selection::Problems(vec![problem]),
            with_secrets: false,
        },
    )
    .await
    .expect("export");

    let target = TestApp::spawn().await;
    let admin = target
        .create_user_with_role("bundle_replace_admin", "pass1234", "admin")
        .await;
    let old = target.create_problem(&admin, "Old").await;
    assert_eq!(old, problem, "the imported problem takes the replaced id");
    let contest = target.create_contest(&admin, "Old Cup", true, false).await;
    target.add_problem_to_contest(contest, old, &admin).await;
    exec(
        &target,
        &format!(
            "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) VALUES \
             ('problem', '{old}', 'server-plugin:old_ns', '{{}}', 0, now()), \
             ('contest_problem', '{contest}:{old}', 'server-plugin:limits', '{{}}', 0, now()), \
             ('contest', '{contest}', 'server-plugin:scoring', '{{}}', 0, now())"
        ),
    )
    .await;

    import(
        &target,
        &archive,
        ImportOptions {
            replace_problems: true,
            wipe_dependents: true,
            ..Default::default()
        },
    )
    .await
    .expect("replace");
    assert_eq!(
        text(
            &target,
            "SELECT coalesce(string_agg(scope || '/' || namespace, ',' ORDER BY scope), '') AS v \
             FROM plugin_config"
        )
        .await,
        "contest/server-plugin:scoring",
        "only the contest's own config, which no replaced problem owns, stays"
    );
}

/// Whether a plugin runs for a problem is the problem's own setting, so its
/// bundle carries it as it carries the problem's configs, and replacing the
/// problem replaces it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bundle_carries_whether_each_plugin_runs_for_its_problems() {
    let source = TestApp::spawn().await;
    let problem = seed_problem_with_configs(&source, "source").await;
    exec(
        &source,
        &format!(
            "INSERT INTO plugin_enablement (scope, ref_id, plugin_id, enabled) VALUES \
             ('problem', '{problem}', 'server-plugin', FALSE), \
             ('plugin', 'server-plugin', 'server-plugin', TRUE)"
        ),
    )
    .await;
    let archive = export(
        &source,
        ExportOptions {
            selection: Selection::Problems(vec![problem]),
            with_secrets: false,
        },
    )
    .await
    .expect("export");

    let target = TestApp::spawn().await;
    let admin = target
        .create_user_with_role("bundle_enable_admin", "pass1234", "admin")
        .await;
    let old = target.create_problem(&admin, "Old").await;
    exec(
        &target,
        &format!(
            "INSERT INTO plugin_enablement (scope, ref_id, plugin_id, enabled) VALUES \
             ('problem', '{old}', 'gone-plugin', TRUE)"
        ),
    )
    .await;
    import(
        &target,
        &archive,
        ImportOptions {
            replace_problems: true,
            wipe_dependents: true,
            ..Default::default()
        },
    )
    .await
    .expect("import");
    assert_eq!(
        text(
            &target,
            "SELECT coalesce(string_agg(scope || '/' || ref_id || '/' || plugin_id || '/' || enabled, \
             ',' ORDER BY scope), '') AS v FROM plugin_enablement"
        )
        .await,
        format!("problem/{problem}/server-plugin/false"),
        "the problem's own record comes along, never the plugin-wide one, and the \
         replaced problem's goes"
    );
}

/// A bundle from before whether a plugin runs was a record of its own
/// carries it on each config row; the import brings it up to the record,
/// on where any of a plugin's configs at a scope was switched on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_bundles_config_toggles_import_as_enablement_records() {
    let source = TestApp::spawn().await;
    let problem = seed_problem_with_configs(&source, "source").await;
    let archive = export(
        &source,
        ExportOptions {
            selection: Selection::Problems(vec![problem]),
            with_secrets: false,
        },
    )
    .await
    .expect("export");
    // Every row of the older bundle's config table says switched on.
    let archive = with_columns(&archive, "plugin_config", &[("enabled", "t")]);

    let target = TestApp::spawn().await;
    import(&target, &archive, ImportOptions::default())
        .await
        .expect("import");
    assert_eq!(
        text(
            &target,
            "SELECT coalesce(string_agg(scope || '/' || ref_id || '/' || plugin_id || '/' || enabled, \
             ','), '') AS v FROM plugin_enablement"
        )
        .await,
        format!("problem/{problem}/server-plugin/true"),
    );
}

/// Whether a problem's configs have issues is a fact about the target's
/// plugins, so a bundle does not carry the flag. An imported problem's issues
/// are unknown until a server of the target decides them, and unknown reads
/// as having issues: it lands flagged and marked for any server, so a
/// judgement claimed before the decision says so, and the decision clears
/// both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_imported_problem_is_flagged_until_a_server_decides_it() {
    let source = TestApp::spawn().await;
    let admin = source
        .create_user_with_role("bundle_flag_admin", "pass1234", "admin")
        .await;
    let problem = source.create_problem(&admin, "Clean").await;
    let archive = export(
        &source,
        ExportOptions {
            selection: Selection::Problems(vec![problem]),
            with_secrets: false,
        },
    )
    .await
    .expect("export");

    let target = TestApp::spawn().await;
    import(&target, &archive, ImportOptions::default())
        .await
        .expect("import");
    assert_eq!(flags(&target, problem).await, "true/[]");

    server::services::recheck_marked(&target.state).await;
    assert_eq!(flags(&target, problem).await, "false/none");
}

/// A restored problem's submission format passes the rule every write path
/// applies: a row that does not (hand-edited, or from a broken source) is
/// refused at import, naming the problem, and nothing is restored.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_import_refuses_a_problem_whose_submission_format_breaks_the_rule() {
    let source = TestApp::spawn().await;
    let admin = source
        .create_user_with_role("bundle_format_admin", "pass1234", "admin")
        .await;
    let problem = source.create_problem(&admin, "Formatted").await;
    for (format, why) in [
        (
            r#"{"cpp": "main.cpp"}"#,
            "not a map of language ids to file names",
        ),
        (r#"{"cpp": []}"#, "must include at least one filename"),
        (r#"{"cpp": [" main.cpp"]}"#, "not in normalised form"),
    ] {
        exec(
            &source,
            &format!("UPDATE problem SET submission_format = '{format}' WHERE id = {problem}"),
        )
        .await;
        let archive = export(
            &source,
            ExportOptions {
                selection: Selection::Problems(vec![problem]),
                with_secrets: false,
            },
        )
        .await
        .expect("export");

        let target = TestApp::spawn().await;
        let refused = import(&target, &archive, ImportOptions::default())
            .await
            .expect_err("a broken submission format is refused");
        let message = format!("{refused:#}");
        assert!(
            message.contains(&format!("problem {problem}")) && message.contains(why),
            "{format}: {message}"
        );
        assert_eq!(
            text(
                &target,
                &format!("SELECT count(*)::text AS v FROM problem WHERE id = {problem}")
            )
            .await,
            "0",
            "nothing is restored"
        );
    }
}

async fn flags(app: &TestApp, problem: i32) -> String {
    text(
        app,
        &format!(
            "SELECT config_issues::text || '/' || coalesce(config_recheck::text, 'none') AS v \
             FROM problem WHERE id = {problem}"
        ),
    )
    .await
}

/// A problem with a stored config its plugin refuses, as a database can hold
/// one no running server checked, exported on its own.
async fn bundle_with_a_refused_config(source: &TestApp) -> (i32, Vec<u8>) {
    let problem = source.insert_public_problem("Refused").await;
    exec(
        source,
        &format!(
            "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) \
             VALUES ('problem', '{problem}', 'server-plugin:checked', '{{\"refuse\": true}}', 0, now())"
        ),
    )
    .await;
    let archive = export(
        source,
        ExportOptions {
            selection: Selection::Problems(vec![problem]),
            with_secrets: false,
        },
    )
    .await
    .expect("export");
    (problem, archive)
}

/// An import runs no plugin, so it marks every problem it restores, and a
/// running server decides the marked problems on its next reconcile pass,
/// without a restart: the restored config its plugin refuses keeps the flag,
/// and the mark clears.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_running_server_rechecks_the_problems_an_import_restores() {
    let source = TestApp::spawn_with_plugins().await;
    let (problem, archive) = bundle_with_a_refused_config(&source).await;

    let target = TestApp::spawn_with_plugins().await;
    import(&target, &archive, ImportOptions::default())
        .await
        .expect("import");
    assert_eq!(flags(&target, problem).await, "true/[]");

    server::services::recheck_marked(&target.state).await;
    assert_eq!(flags(&target, problem).await, "true/none");
}

/// The columns a target works out for itself are never restored, whatever a
/// bundle carries: a bundle that holds a problem's flag and mark restores
/// neither, and the import marks the problem as it marks every other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_import_restores_no_derived_column_a_bundle_carries() {
    let source = TestApp::spawn().await;
    let admin = source
        .create_user_with_role("bundle_derived_admin", "pass1234", "admin")
        .await;
    let problem = source.create_problem(&admin, "Derived").await;
    let archive = export(
        &source,
        ExportOptions {
            selection: Selection::Problems(vec![problem]),
            with_secrets: false,
        },
    )
    .await
    .expect("export");
    let archive = with_problem_columns(
        &archive,
        &[("config_issues", "f"), ("config_recheck", "[\"x\"]")],
    );

    let target = TestApp::spawn().await;
    import(&target, &archive, ImportOptions::default())
        .await
        .expect("import");
    assert_eq!(flags(&target, problem).await, "true/[]");
}

/// `archive` with `columns` added to every row of its `problem` table, each
/// holding its value, as a bundle that carried them would.
fn with_problem_columns(archive: &[u8], columns: &[(&str, &str)]) -> Vec<u8> {
    with_columns(archive, "problem", columns)
}

/// `archive` with `columns` added to every row of its `table`, each holding
/// its value, as a bundle that carried them would.
fn with_columns(archive: &[u8], table: &str, columns: &[(&str, &str)]) -> Vec<u8> {
    use std::io::{Read, Write};

    let mut entries = Vec::new();
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive));
    for entry in tar.entries().expect("entries") {
        let mut entry = entry.expect("entry");
        let path = entry.path().expect("path").to_string_lossy().into_owned();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).expect("read");
        entries.push((path, data));
    }
    for (path, data) in &mut entries {
        if path == "manifest.json" {
            let mut manifest: server::bundle::Manifest =
                serde_json::from_slice(data).expect("manifest");
            let rows = manifest
                .tables
                .iter_mut()
                .find(|t| t.name == table)
                .unwrap_or_else(|| panic!("the {table} table"));
            rows.columns
                .extend(columns.iter().map(|(name, _)| name.to_string()));
            *data = serde_json::to_vec(&manifest).expect("manifest");
        } else if *path == format!("db/{table}.copy") {
            let values: String = columns
                .iter()
                .map(|(_, value)| format!("\t{value}"))
                .collect();
            let rows = String::from_utf8(std::mem::take(data)).expect("text rows");
            *data = rows
                .lines()
                .map(|row| format!("{row}{values}\n"))
                .collect::<String>()
                .into_bytes();
        }
    }
    let mut out = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    for (path, data) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        out.append_data(&mut header, path, data.as_slice())
            .expect("append");
    }
    let mut gz = out.into_inner().expect("finish tar");
    gz.flush().expect("flush");
    gz.finish().expect("finish gzip")
}

/// A config whose plugin has no manifest on the source (removed, or never
/// installed there), or whose namespace its manifest no longer declares, is
/// one no one could say the secret fields of: the export leaves it out and
/// names it.
#[tokio::test]
async fn a_bundle_leaves_out_the_configs_of_a_plugin_without_a_manifest() {
    let source = TestApp::spawn().await;
    let problem = seed_problem_with_configs(&source, "source").await;
    exec(
        &source,
        &format!(
            "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) \
             VALUES ('problem', '{problem}', 'removed-plugin:task', '{{}}', 0, now()), \
             ('problem', '{problem}', 'server-plugin:renamed', '{{}}', 0, now())"
        ),
    )
    .await;
    let mut archive = Vec::new();
    let summary = server::bundle::export(
        &source.db,
        &*source.state.blob_store,
        &source.state.config.plugin.plugins_dir,
        &ExportOptions {
            selection: Selection::Problems(vec![problem]),
            with_secrets: false,
        },
        &mut archive,
    )
    .await
    .expect("export");
    assert_eq!(
        summary.configs_left_out,
        ["removed-plugin", "server-plugin:renamed"],
        "a plugin with no manifest here, and a namespace its manifest does not declare"
    );

    let target = TestApp::spawn().await;
    import(&target, &archive, ImportOptions::default())
        .await
        .expect("import");
    assert_eq!(
        text(
            &target,
            "SELECT string_agg(namespace, ',') AS v FROM plugin_config WHERE scope = 'problem'"
        )
        .await,
        "server-plugin:bundled",
        "only the configs of a plugin the source knows travel"
    );
}

/// Sets the token of problem `problem`'s bundled config to `token`, stored
/// with ref `id`, as a save does.
async fn set_token(app: &TestApp, problem: i32, token: &str, id: &str) {
    exec(
        app,
        &format!(
            "UPDATE plugin_config SET config = config || '{{\"token\": \"{token}\"}}', \
             secret_refs = '[{{\"identity\": [{{\"field\": \"token\"}}], \"ref\": \"{id}\"}}]' \
             WHERE scope = 'problem' AND ref_id = '{problem}' \
             AND namespace = 'server-plugin:bundled'"
        ),
    )
    .await;
}

/// The token of problem `problem`'s bundled config, `unset` for none.
async fn token(app: &TestApp, problem: i32) -> String {
    text(
        app,
        &format!(
            "SELECT coalesce(config->>'token', 'unset') AS v FROM plugin_config \
             WHERE scope = 'problem' AND ref_id = '{problem}' \
             AND namespace = 'server-plugin:bundled'"
        ),
    )
    .await
}

async fn export_problem(app: &TestApp, problem: i32) -> Vec<u8> {
    export(
        app,
        ExportOptions {
            selection: Selection::Problems(vec![problem]),
            with_secrets: false,
        },
    )
    .await
    .expect("export")
}

async fn replace_from(app: &TestApp, archive: &[u8]) -> server::bundle::Summary {
    let store: Arc<dyn BlobStore> = app.state.blob_store.clone();
    server::bundle::import(
        &app.db,
        store,
        ImportOptions {
            replace_problems: true,
            ..Default::default()
        },
        archive,
    )
    .await
    .expect("import")
}

/// A bundle never carries a secret, and an import keeps what the target
/// stores where it holds the bundle's ref: re-importing a server's own
/// export over its problems leaves their secrets as they were, though
/// replacing the problems deletes their configs first.
#[tokio::test]
async fn reimporting_an_export_over_its_own_problems_keeps_their_secrets() {
    let app = TestApp::spawn().await;
    let problem = seed_problem_with_configs(&app, "source").await;
    set_token(&app, problem, "problem-secret", "r1").await;
    let archive = export_problem(&app, problem).await;
    assert!(
        !String::from_utf8_lossy(&unpacked(&archive)).contains("problem-secret"),
        "the bundle carries the secret"
    );

    let summary = replace_from(&app, &archive).await;
    assert_eq!(summary.secrets_unset, 0, "{summary}");
    assert_eq!(token(&app, problem).await, "problem-secret");
}

/// A staging database restored from production's dump holds production's
/// rows, refs included: its bundle keeps production's secret where staging
/// still holds it, and never once staging set it again.
#[tokio::test(flavor = "multi_thread")]
async fn a_dump_restored_copy_keeps_only_the_secrets_it_still_shares() {
    let production = TestApp::spawn().await;
    let problem = seed_problem_with_configs(&production, "production").await;
    set_token(&production, problem, "production-secret", "r1").await;

    let staging = TestApp::spawn().await;
    replace_from(&staging, &export_problem(&production, problem).await).await;
    let dumped = text(
        &production,
        &format!(
            "SELECT json_build_array(config, secret_refs)::text AS v FROM plugin_config \
             WHERE scope = 'problem' AND ref_id = '{problem}'"
        ),
    )
    .await;
    exec(
        &staging,
        &format!(
            "UPDATE plugin_config SET config = ('{dumped}'::jsonb)->0, \
             secret_refs = ('{dumped}'::jsonb)->1 \
             WHERE scope = 'problem' AND ref_id = '{problem}'"
        ),
    )
    .await;

    let summary = replace_from(&production, &export_problem(&staging, problem).await).await;
    assert_eq!(summary.secrets_unset, 0, "{summary}");
    assert_eq!(token(&production, problem).await, "production-secret");

    set_token(&staging, problem, "staging-secret", "r2").await;
    let summary = replace_from(&production, &export_problem(&staging, problem).await).await;
    assert_eq!(summary.secrets_unset, 1, "{summary}");
    assert_eq!(
        token(&production, problem).await,
        "unset",
        "production's token never stands for the one staging set"
    );
}

/// `--replace-problems` restores the bundle's problems at their own ids: a
/// target problem the import replaces at the same id held its own secret,
/// never the bundle's, so none of it is kept.
#[tokio::test(flavor = "multi_thread")]
async fn a_problem_replaced_at_its_id_keeps_none_of_the_secret_the_id_held() {
    let target = TestApp::spawn().await;
    let replaced = seed_problem_with_configs(&target, "target").await;
    set_token(&target, replaced, "target-secret", "rt").await;
    let source = TestApp::spawn().await;
    let problem = seed_problem_with_configs(&source, "source").await;
    assert_eq!(
        problem, replaced,
        "both databases hand out the same first id"
    );
    set_token(&source, problem, "source-secret", "rs").await;

    let summary = replace_from(&target, &export_problem(&source, problem).await).await;
    assert_eq!(summary.secrets_unset, 1, "{summary}");
    assert_eq!(token(&target, problem).await, "unset");
}

/// `--replace-problems` removes every problem the target had: those the
/// bundle does not carry are named in the summary, not only counted away.
#[tokio::test(flavor = "multi_thread")]
async fn replacing_problems_names_those_the_bundle_does_not_carry() {
    let source = TestApp::spawn().await;
    let problem = seed_problem_with_configs(&source, "source").await;
    let target = TestApp::spawn().await;
    let admin = target
        .create_user_with_role("bundle_removed_admin", "pass1234", "admin")
        .await;
    let replaced = target.create_problem(&admin, "Replaced").await;
    let other = target.create_problem(&admin, "Not in the bundle").await;
    assert_eq!(
        replaced, problem,
        "both databases hand out the same first id"
    );

    let summary = replace_from(&target, &export_problem(&source, problem).await).await;
    assert_eq!(
        summary.problems_removed,
        vec![(other, "Not in the bundle".to_string())],
        "{summary}"
    );
    assert!(
        summary.to_string().contains("Not in the bundle"),
        "{summary}"
    );
}

/// The archive's entries, uncompressed.
fn unpacked(archive: &[u8]) -> Vec<u8> {
    use std::io::Read;
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(archive)
        .read_to_end(&mut out)
        .expect("a gzip archive");
    out
}
