use sea_orm::EntityTrait;
use serde_json::json;
use server::entity::submission;

use crate::common::E2eTestApp;

use crate::common::CPP_SUM;

/// The problem, public, with one test case, under `title`, and a contestant.
async fn problem_with_checker_format(
    app: &E2eTestApp,
    admin: &str,
    title: &str,
    format: &str,
) -> i32 {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    let problem_id = app.create_problem(admin, title).await;
    app.create_test_case_with(problem_id, "5\n1 2 3 4 5", "15", 100, true, admin)
        .await;
    let res = app
        .patch_with_token(
            &format!("/api/v1/problems/{problem_id}"),
            &json!({"is_public": true}),
            admin,
        )
        .await;
    assert!(res.status < 300, "{}", res.text);
    app.db
        .execute_raw(Statement::from_string(
            DbBackend::Postgres,
            format!("UPDATE problem SET checker_format = '{format}' WHERE id = {problem_id}"),
        ))
        .await
        .unwrap();
    problem_id
}

/// Work whose checker plugin is enabled fleet-wide but loaded on no replica
/// waits for a replica to load it, as work of a disabled plugin does: a
/// submission is refused, retryably, naming the plugin
/// (`503 PLUGIN_NOT_LOADED` with `Retry-After`), and none is taken to fail.
#[tokio::test(flavor = "multi_thread")]
async fn a_submission_whose_plugin_is_loaded_nowhere_is_refused_until_one_loads_it() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("nowhere_admin", "pass1234", "admin")
        .await;
    let problem_id =
        problem_with_checker_format(&app, &admin, "Checker loaded nowhere", "absent-format").await;
    app.db
        .execute_raw(Statement::from_string(
            DbBackend::Postgres,
            "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) VALUES \
             ('absent-checker', TRUE, 1, NOW(), '{\"visibility\": false, \"contest_types\": [], \
               \"problem_types\": [], \"checker_formats\": [\"absent-format\"], \
               \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}')"
                .to_string(),
        ))
        .await
        .unwrap();
    // Converge on the table; the recorded plugin cannot load here (it has
    // no files), which is the point.
    assert_eq!(app.reconcile_plugins_failing().await, ["absent-checker"]);
    let contestant = app
        .create_authenticated_user("nowhere_user", "pass1234")
        .await;

    let res = app
        .post_with_token(
            &format!("/api/v1/problems/{problem_id}/submissions"),
            &json!({
                "language": "cpp",
                "files": [{"filename": "main.cpp", "content": CPP_SUM}],
            }),
            &contestant,
        )
        .await;
    assert_eq!(res.status, 503, "{}", res.text);
    assert_eq!(res.body["code"], "PLUGIN_NOT_LOADED", "{}", res.text);
    assert!(res.text.contains("absent-checker"), "{}", res.text);
    assert!(res.headers.contains_key("retry-after"), "{:?}", res.headers);
}

/// Records `plugin_id` enabled fleet-wide, providing `contest_type` (which
/// judges practice) and `language`, with files on no replica this test runs.
async fn record_plugin_elsewhere(
    app: &E2eTestApp,
    plugin_id: &str,
    visibility: bool,
    contest_type: &str,
    language: &str,
) {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    let governs = json!({
        "visibility": visibility,
        "contest_types": [contest_type],
        "problem_types": [],
        "checker_formats": [],
        "languages": [language],
        "unchecked_problem_types": [],
        "hooks": [],
        "judging_inputs": [],
        "checker_languages": [],
        "practice_contest_types": [contest_type],
        "config_namespaces": [],
        "outside_contest": [],
    });
    app.db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) \
             VALUES ($1, TRUE, 1, NOW(), $2)",
            [plugin_id.into(), governs.into()],
        ))
        .await
        .unwrap();
}

/// A live peer replica that serves `plugin_id`, which provides
/// `contest_type` and `language` there.
async fn peer_serving(app: &E2eTestApp, plugin_id: &str, contest_type: &str, language: &str) {
    use server::plugin_fleet::{ReplicaPluginState, ReplicaPluginStatus};
    let report = [(
        plugin_id.to_string(),
        ReplicaPluginState {
            status: ReplicaPluginStatus::Loaded,
            error: None,
            generation: 1,
            retry_in_ms: None,
            version: None,
        },
    )]
    .into();
    let mut provides = server::providers::Loaded::default();
    provides
        .contest_types
        .insert(contest_type.into(), vec![plugin_id.into()]);
    provides
        .languages
        .insert(language.into(), vec![plugin_id.into()]);
    server::plugin_fleet::report(&app.db, "a-peer", &report, &provides)
        .await
        .unwrap();
}

/// A public problem that belongs to a contest whose visibility plugin is
/// enabled but out, a plugin that declares deciding no reads outside its
/// contests (as icpc and ioi), reads by the host's rules both while the plugin
/// is loaded nowhere and while a peer serves it. A practice submission, judged
/// under the problem's own default type, is taken either way.
#[tokio::test(flavor = "multi_thread")]
async fn a_public_problem_reads_outside_its_contest_while_an_undeclaring_plugin_is_out() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("blind_practice_admin", "pass1234", "admin")
        .await;
    let problem_id = app
        .create_public_problem(&admin, "In a contest of an out plugin")
        .await;
    app.create_test_case(problem_id, &admin).await;
    let contest_id = app
        .create_contest(&admin, "Out plugin's contest", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    record_plugin_elsewhere(&app, "blind-viz", true, "blind-type", "blind-lang").await;
    app.db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE contest SET contest_type = 'blind-type' WHERE id = $1",
            [contest_id.into()],
        ))
        .await
        .unwrap();
    assert_eq!(app.reconcile_plugins_failing().await, ["blind-viz"]);
    let contestant = app
        .create_authenticated_user("blind_practice_user", "pass1234")
        .await;
    let problem = format!("/api/v1/problems/{problem_id}");
    let submissions = format!("/api/v1/problems/{problem_id}/submissions");
    let body = json!({
        "language": "cpp",
        "files": [{"filename": "main.cpp", "content": CPP_SUM}],
    });
    let read = || app.get_with_token(&problem, &contestant);
    let submit = || app.post_with_token(&submissions, &body, &contestant);

    // Loaded nowhere: the host's rules decide the read.
    let res = read().await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = submit().await;
    assert!(res.status < 300, "{}", res.text);

    // A peer serves it.
    peer_serving(&app, "blind-viz", "blind-type", "blind-lang").await;
    app.reconcile_plugins_failing().await;
    let res = read().await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = submit().await;
    assert!(res.status < 300, "{}", res.text);
}

/// A plugin a live peer serves and this server lacks is refused by name
/// wherever a request needs it: a submit under its contest type, its own
/// routes. Each answer is a 503 naming it, retried once the gateway has
/// moved the browser to a server that serves it. A language it provides is
/// known here, and an administrator enables it from this server too:
/// enabling is the fleet's state.
#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_a_peer_serves_and_this_server_lacks_is_refused_by_name() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("peer_only_admin", "pass1234", "admin")
        .await;
    let problem_id = app.create_public_problem(&admin, "Judged on a peer").await;
    app.create_test_case(problem_id, &admin).await;
    record_plugin_elsewhere(&app, "peer-judge", false, "peer-type", "peer-lang").await;
    peer_serving(&app, "peer-judge", "peer-type", "peer-lang").await;
    assert_eq!(app.reconcile_plugins_failing().await, ["peer-judge"]);
    let contestant = app
        .create_authenticated_user("peer_only_user", "pass1234")
        .await;

    let named = |res: &test_support::TestResponse| {
        assert_eq!(res.status, 503, "{}", res.text);
        assert_eq!(res.body["code"], "PLUGIN_NOT_LOADED_HERE", "{}", res.text);
        assert_eq!(
            res.body["details"]["plugin_id"], "peer-judge",
            "{}",
            res.text
        );
        assert_eq!(
            res.headers.get("Retry-After").unwrap(),
            &server::error::NOT_LOADED_HERE_RETRY_AFTER_SECS.to_string()
        );
    };
    let submit = |language: &'static str, contest_type: Option<&'static str>| {
        let mut body = json!({
            "language": language,
            "files": [{"filename": "main.cpp", "content": CPP_SUM}],
        });
        if let Some(contest_type) = contest_type {
            body["contest_type"] = json!(contest_type);
        }
        body
    };
    let res = app
        .post_with_token(
            &format!("/api/v1/problems/{problem_id}/submissions"),
            &submit("cpp", Some("peer-type")),
            &contestant,
        )
        .await;
    named(&res);
    named(
        &app.get_with_token("/api/v1/p/peer-judge/anything", &contestant)
            .await,
    );

    // Its language is known here; a peer judges it.
    let res = app
        .post_with_token(
            &format!("/api/v1/problems/{problem_id}/submissions"),
            &submit("peer-lang", None),
            &contestant,
        )
        .await;
    assert!(res.status < 300, "{}", res.text);

    app.db
        .execute_raw(Statement::from_string(
            DbBackend::Postgres,
            "UPDATE plugin SET is_enabled = FALSE, generation = generation + 1 \
             WHERE id = 'peer-judge'",
        ))
        .await
        .unwrap();
    app.reconcile_plugins().await;
    let res = app
        .post_with_token(
            "/api/v1/admin/plugins/peer-judge/enable",
            &json!({}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let enabled = server::entity::plugin::Entity::find_by_id("peer-judge")
        .one(&app.db)
        .await
        .unwrap()
        .unwrap()
        .is_enabled;
    assert!(enabled, "enabled for the fleet");
}

/// Reading a practice problem needs no contest plugin: while the plugin
/// of its default contest type is loaded nowhere, its statement reads, its
/// submit is closed by that plugin, and a submission in a language only
/// that plugin provides is refused by its name, never as unsupported.
#[tokio::test(flavor = "multi_thread")]
async fn a_practice_problem_reads_while_its_contest_plugin_is_loaded_nowhere() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("nowhere_read_admin", "pass1234", "admin")
        .await;
    let problem_id = app
        .create_public_problem(&admin, "Readable while its plugin is out")
        .await;
    app.create_test_case(problem_id, &admin).await;
    record_plugin_elsewhere(&app, "nowhere-viz", true, "nowhere-type", "nowhere-lang").await;
    app.db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE problem SET default_contest_type = 'nowhere-type' WHERE id = $1",
            [problem_id.into()],
        ))
        .await
        .unwrap();
    assert_eq!(app.reconcile_plugins_failing().await, ["nowhere-viz"]);
    let contestant = app
        .create_authenticated_user("nowhere_read_user", "pass1234")
        .await;

    let res = app
        .get_with_token(&format!("/api/v1/problems/{problem_id}"), &contestant)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body["plugin_outage"],
        json!({"state": "not_loaded", "plugin_id": "nowhere-viz"}),
        "{}",
        res.text
    );
    assert_eq!(
        res.body["closed_by"]["plugin_id"], "nowhere-viz",
        "{}",
        res.text
    );

    let res = app
        .post_with_token(
            &format!("/api/v1/problems/{problem_id}/submissions"),
            &json!({
                "language": "nowhere-lang",
                "contest_type": "nowhere-type",
                "files": [{"filename": "main.cpp", "content": CPP_SUM}],
            }),
            &contestant,
        )
        .await;
    assert_eq!(res.status, 503, "{}", res.text);
    assert_eq!(res.body["code"], "PLUGIN_NOT_LOADED", "{}", res.text);
    assert_eq!(
        res.body["details"]["plugin_id"], "nowhere-viz",
        "{}",
        res.text
    );
}

/// A plugin no server here has the files of is named by the name the fleet
/// recorded from its pack when it was last published, in every locale the
/// server serves, not by its id.
#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_loaded_nowhere_is_named_by_its_recorded_name() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    let app = E2eTestApp::start(crate::common::stack()).await;
    record_plugin_elsewhere(&app, "far-judge", false, "far-type", "far-lang").await;
    app.db
        .execute_raw(Statement::from_string(
            DbBackend::Postgres,
            r#"UPDATE plugin SET names = '{"en": "Far Judge", "zh-CN": "远方评测"}' WHERE id = 'far-judge'"#,
        ))
        .await
        .unwrap();
    assert_eq!(app.reconcile_plugins_failing().await, ["far-judge"]);
    for (locale, name) in [("en", "Far Judge"), ("zh-CN", "远方评测")] {
        let res = app
            .get_without_token(&format!("/api/v1/i18n/translations/{locale}"))
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["plugin.far-judge.name"], name, "{locale}");
    }
}

/// Work needing a key no enabled plugin provides (a checker format nothing
/// registered) fails on its first attempt and stands: no replica will ever
/// run it. Its system error names the role and the key (`NO_PROVIDER`); it
/// is judged once, never retried.
#[tokio::test(flavor = "multi_thread")]
async fn work_whose_key_no_plugin_provides_stands_at_once_naming_it() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("unprovided_admin", "pass1234", "admin")
        .await;
    let problem_id =
        problem_with_checker_format(&app, &admin, "Checker nobody provides", "absent-format").await;
    let contestant = app
        .create_authenticated_user("unprovided_user", "pass1234")
        .await;

    let id = app
        .create_submission(problem_id, &contestant, "cpp", CPP_SUM)
        .await;
    app.wait_for_submission_terminal(id, &contestant, 120).await;
    app.judging_idle().await;

    let staff = app
        .get_with_token(&format!("/api/v1/submissions/{id}"), &admin)
        .await;
    assert_eq!(staff.status, 200, "{}", staff.text);
    let result = &staff.body["result"];
    assert_eq!(result["verdict"], "SystemError", "{}", staff.text);
    assert_eq!(result["error_code"], "NO_PROVIDER", "{}", staff.text);
    assert_eq!(
        result["error_message"], "no checker plugin provides checker format \"absent-format\"",
        "{}",
        staff.text
    );
    let row = submission::Entity::find_by_id(id)
        .one(&app.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.system_error_retries, 0, "never retried");
    assert_eq!(row.judge_epoch, 0, "judged once");
}

/// A test case whose data is gone from storage fails every attempt the same
/// way: once the worker's own retries find the input still missing, it
/// reports it as `INPUT_MISSING`, and the system error stands under that
/// code, naming the input, on the submission's first attempt.
#[tokio::test(flavor = "multi_thread")]
async fn a_test_case_missing_from_storage_stands_at_once_naming_it() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("missing_blob_admin", "pass1234", "admin")
        .await;
    let problem_id = app
        .create_public_problem(&admin, "Data gone from storage")
        .await;
    let test_case = app.create_test_case(problem_id, &admin).await;
    let absent = "d".repeat(64);
    app.db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE test_case SET input = '', input_blob_hash = $1 WHERE id = $2",
            [absent.clone().into(), test_case.into()],
        ))
        .await
        .unwrap();
    let contestant = app
        .create_authenticated_user("missing_blob_user", "pass1234")
        .await;

    let id = app
        .create_submission(problem_id, &contestant, "cpp", CPP_SUM)
        .await;
    // The submission is read from its row: a view of it reads the test
    // case's data, which is what is missing.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(120);
    let row = loop {
        let row = submission::Entity::find_by_id(id)
            .one(&app.db)
            .await
            .unwrap()
            .unwrap();
        if row.status.is_terminal() {
            break row;
        }
        assert!(tokio::time::Instant::now() < deadline, "{row:?}");
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    };
    app.judging_idle().await;

    assert_eq!(row.verdict, Some(::common::Verdict::SystemError), "{row:?}");
    assert_eq!(row.error_code.as_deref(), Some("INPUT_MISSING"), "{row:?}");
    let message = row.error_message.as_deref().unwrap_or_default();
    assert!(message.contains(&absent), "{row:?}");
    let row = submission::Entity::find_by_id(id)
        .one(&app.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.system_error_retries, 0, "never retried");
    assert_eq!(row.judge_epoch, 0, "judged once");
}
