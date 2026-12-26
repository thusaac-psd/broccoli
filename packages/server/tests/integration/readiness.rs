//! Readiness: everything a problem or contest still lacks before it can be
//! judged, listed up front instead of found when judging fails.

use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{Value, json};
use server::plugin_lifecycle;

use crate::common::{TestApp, routes};

async fn exec(app: &TestApp, sql: &str) {
    app.db
        .execute_raw(Statement::from_string(DbBackend::Postgres, sql.to_string()))
        .await
        .unwrap();
}

fn governs(fields: Value) -> String {
    let mut governs = json!({
        "visibility": false, "contest_types": [], "problem_types": [],
        "checker_formats": [], "languages": [], "unchecked_problem_types": [],
        "hooks": [], "judging_inputs": [], "checker_languages": [],
        "practice_contest_types": [], "config_namespaces": [], "outside_contest": []
    });
    for (key, value) in fields.as_object().unwrap() {
        governs[key] = value.clone();
    }
    governs.to_string()
}

async fn readiness(app: &TestApp, problem_id: i32, token: &str) -> Value {
    let res = app
        .get_with_token(&routes::problem_readiness(problem_id), token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body
}

fn codes(report: &Value) -> Vec<&str> {
    report["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["code"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn a_problem_without_test_cases_is_not_ready_until_it_has_one() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("ready_admin", "password123", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "Fresh").await;

    let report = readiness(&app, problem_id, &admin).await;
    assert_eq!(report["problem_id"], problem_id);
    assert_eq!(report["ready"], false, "{report}");
    assert_eq!(codes(&report), ["no_test_cases"], "{report}");
    assert_eq!(report["config_issues"], json!([]), "{report}");

    app.create_test_case(problem_id, &admin).await;
    let report = readiness(&app, problem_id, &admin).await;
    assert_eq!(report["ready"], true, "{report}");
    assert_eq!(report["issues"], json!([]), "{report}");
}

#[tokio::test]
async fn a_type_no_plugin_provides_is_named() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("ready_admin", "password123", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "Typo").await;
    app.create_test_case(problem_id, &admin).await;
    exec(
        &app,
        &format!("UPDATE problem SET problem_type = 'nobody-provides' WHERE id = {problem_id}"),
    )
    .await;

    let report = readiness(&app, problem_id, &admin).await;
    assert_eq!(report["ready"], false, "{report}");
    assert_eq!(
        report["issues"],
        json!([{ "code": "no_provider", "provides": "problem_type", "key": "nobody-provides" }]),
        "{report}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disabled_provider_names_the_plugin_that_closes_the_problem() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("ready_admin", "password123", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "Closed").await;
    app.create_test_case(problem_id, &admin).await;
    exec(
        &app,
        &format!(
            "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) VALUES \
             ('evaluator-off', FALSE, 1, NOW(), '{}')",
            governs(json!({ "problem_types": ["closed-type"] }))
        ),
    )
    .await;
    exec(
        &app,
        &format!("UPDATE problem SET problem_type = 'closed-type' WHERE id = {problem_id}"),
    )
    .await;
    plugin_lifecycle::reconcile(&app.state).await.unwrap();

    let report = readiness(&app, problem_id, &admin).await;
    assert_eq!(codes(&report), ["plugin_closed"], "{report}");
    let closed_by = &report["issues"][0]["closed_by"];
    assert_eq!(closed_by["plugin_id"], "evaluator-off", "{report}");
    assert_eq!(closed_by["provides"], "problem_type", "{report}");
    assert_eq!(closed_by["reason"], "disabled", "{report}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_checker_that_compiles_a_source_needs_one_it_can_compile() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("ready_admin", "password123", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "Compiled checker").await;
    app.create_test_case(problem_id, &admin).await;
    exec(
        &app,
        &format!(
            "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) VALUES \
             ('compiling-checker', TRUE, 1, NOW(), '{}')",
            governs(json!({
                "checker_formats": ["compiled"],
                "checker_languages": [
                    { "format": "compiled", "namespace": "source", "extension": "cpp", "language": "cpp" }
                ],
                "config_namespaces": [
                    { "namespace": "source", "scopes": ["problem"] }
                ],
            }))
        ),
    )
    .await;
    exec(
        &app,
        &format!("UPDATE problem SET checker_format = 'compiled' WHERE id = {problem_id}"),
    )
    .await;
    plugin_lifecycle::reconcile(&app.state).await.unwrap();

    let missing = json!({
        "code": "no_checker_source",
        "format": "compiled",
        "plugin_id": "compiling-checker",
        "namespace": "source",
    });
    let report = readiness(&app, problem_id, &admin).await;
    assert_eq!(report["ready"], false, "{report}");
    assert!(
        report["issues"].as_array().unwrap().contains(&missing),
        "{report}"
    );

    // A header alone is nothing the checker compiles.
    let store = |files: Value| {
        format!(
            "INSERT INTO plugin_config (scope, ref_id, namespace, config, secret_refs, position, updated_at) \
             VALUES ('problem', '{problem_id}', 'compiling-checker:source', '{}', '[]', 0, NOW()) \
             ON CONFLICT (scope, ref_id, namespace) DO UPDATE SET config = EXCLUDED.config",
            json!({ "files": files })
        )
    };
    exec(
        &app,
        &store(json!([{ "filename": "testlib.h", "content": "" }])),
    )
    .await;
    let report = readiness(&app, problem_id, &admin).await;
    assert!(
        report["issues"].as_array().unwrap().contains(&missing),
        "{report}"
    );

    exec(
        &app,
        &store(json!([
            { "filename": "testlib.h", "content": "" },
            { "filename": "checker.cpp", "content": "int main() {}" }
        ])),
    )
    .await;
    let report = readiness(&app, problem_id, &admin).await;
    assert!(
        !report["issues"].as_array().unwrap().contains(&missing),
        "{report}"
    );
}

#[tokio::test]
async fn a_contest_lists_its_own_issues_and_each_problems() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("ready_admin", "password123", "admin")
        .await;
    let contest_id = app.create_contest(&admin, "Round", true, false).await;

    let res = app
        .get_with_token(&routes::contest_readiness(contest_id), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["contest_id"], contest_id);
    assert_eq!(res.body["ready"], false, "{}", res.text);
    assert_eq!(codes(&res.body), ["no_problems"], "{}", res.text);
    assert_eq!(res.body["problems"], json!([]), "{}", res.text);

    let ready = app.create_problem(&admin, "Ready").await;
    app.create_test_case(ready, &admin).await;
    let lacking = app.create_problem(&admin, "Lacking").await;
    app.add_problem_to_contest(contest_id, ready, &admin).await;
    exec(
        &app,
        &format!(
            "INSERT INTO contest_problem (contest_id, problem_id, label, position) \
             VALUES ({contest_id}, {lacking}, 'B', 1)"
        ),
    )
    .await;

    let res = app
        .get_with_token(&routes::contest_readiness(contest_id), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let body = &res.body;
    assert_eq!(body["ready"], false, "{body}");
    assert_eq!(body["issues"], json!([]), "{body}");
    let problems = body["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 2, "{body}");
    assert_eq!(problems[0]["problem_id"], ready, "in contest order: {body}");
    assert_eq!(problems[0]["label"], "A", "{body}");
    assert_eq!(problems[0]["ready"], true, "{body}");
    assert_eq!(problems[1]["problem_id"], lacking, "{body}");
    assert_eq!(problems[1]["label"], "B", "{body}");
    assert_eq!(codes(&problems[1]), ["no_test_cases"], "{body}");
}

/// A contest nobody can enter is not ready to run, however ready its
/// problems are.
#[tokio::test]
async fn a_contest_nobody_can_enter_is_not_ready() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("ready_admin", "password123", "admin")
        .await;
    let contest_id = app.create_contest(&admin, "Round", true, false).await;
    let problem = app.create_problem(&admin, "Ready").await;
    app.create_test_case(problem, &admin).await;
    app.add_problem_to_contest(contest_id, problem, &admin)
        .await;
    exec(
        &app,
        &format!(
            "UPDATE contest SET is_public = false, activate_time = NULL WHERE id = {contest_id}"
        ),
    )
    .await;
    let path = routes::contest_readiness(contest_id);
    let res = app.get_with_token(&path, &admin).await;
    assert_eq!(res.body["ready"], false, "{}", res.text);
    assert_eq!(
        codes(&res.body),
        ["not_activated", "no_participants"],
        "{}",
        res.text
    );

    app.create_user_with_role("ready_team", "password123", "contestant")
        .await;
    for sql in [
        format!("UPDATE contest SET activate_time = now() WHERE id = {contest_id}"),
        format!(
            "INSERT INTO contest_user (contest_id, user_id, registered_at) \
             SELECT {contest_id}, id, now() FROM \"user\" WHERE username = 'ready_team'"
        ),
    ] {
        exec(&app, &sql).await;
    }
    let res = app.get_with_token(&path, &admin).await;
    assert_eq!(res.body["ready"], true, "{}", res.text);
}

#[tokio::test]
async fn readiness_is_for_those_who_set_problems_and_run_contests() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("ready_admin", "password123", "admin")
        .await;
    let contestant = app
        .create_user_with_role("ready_user", "password123", "contestant")
        .await;
    let problem_id = app.create_problem(&admin, "Hidden").await;
    let contest_id = app.create_contest(&admin, "Round", true, false).await;

    for path in [
        routes::problem_readiness(problem_id),
        routes::contest_readiness(contest_id),
    ] {
        let res = app.get_with_token(&path, &contestant).await;
        assert_eq!(res.status, 403, "{path}: {}", res.text);
    }
    let res = app
        .get_with_token(&routes::problem_readiness(problem_id + 1000), &admin)
        .await;
    assert_eq!(res.status, 404, "{}", res.text);
}

/// A contest judges its problems under its own type: a plugin that only
/// provides a problem's default type has nothing to check there, and a
/// problem's checker source is read for every problem at once.
#[tokio::test]
async fn a_contest_judges_its_problems_under_its_own_type() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("ready_admin", "password123", "admin")
        .await;
    let contest_id = app.create_contest(&admin, "Typed", true, false).await;
    let plain = app.create_problem(&admin, "Plain").await;
    app.create_test_case(plain, &admin).await;
    let compiled = app.create_problem(&admin, "Compiled").await;
    app.create_test_case(compiled, &admin).await;
    app.add_problem_to_contest(contest_id, plain, &admin).await;
    exec(
        &app,
        &format!(
            "INSERT INTO contest_problem (contest_id, problem_id, label, position) \
             VALUES ({contest_id}, {compiled}, 'B', 1)"
        ),
    )
    .await;
    // `x-rules` provides the problems' default type and is loaded nowhere,
    // so its checks cannot run; the contest's type is another.
    exec(
        &app,
        &format!(
            "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) VALUES \
             ('x-rules', TRUE, 1, NOW(), '{}'), ('compiling-checker', TRUE, 1, NOW(), '{}')",
            governs(json!({ "contest_types": ["rules-x"] })),
            governs(json!({
                "checker_formats": ["compiled"],
                "checker_languages": [
                    { "format": "compiled", "namespace": "source", "extension": "cpp", "language": "cpp" }
                ],
                "config_namespaces": [
                    { "namespace": "source", "scopes": ["problem"] }
                ],
            })),
        ),
    )
    .await;
    for sql in [
        format!(
            "UPDATE problem SET default_contest_type = 'rules-x' WHERE id IN ({plain}, {compiled})"
        ),
        format!("UPDATE problem SET checker_format = 'compiled' WHERE id = {compiled}"),
        format!("UPDATE contest SET contest_type = 'rules-y' WHERE id = {contest_id}"),
    ] {
        exec(&app, &sql).await;
    }
    plugin_lifecycle::reconcile(&app.state).await.unwrap();

    let res = app
        .get_with_token(&routes::contest_readiness(contest_id), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let body = &res.body;
    assert!(
        !body.to_string().contains("x-rules"),
        "the problems' default type is not the contest's: {body}"
    );
    // The contest's type lacks a plugin; the checker plugin, loaded
    // nowhere, cannot check its configs, which is said once.
    assert_eq!(codes(body), ["no_provider", "configs_unchecked"], "{body}");
    let problems = body["problems"].as_array().unwrap();
    assert_eq!(codes(&problems[0]), Vec::<&str>::new(), "{body}");
    assert_eq!(
        codes(&problems[1]),
        ["plugin_closed", "no_checker_source"],
        "{body}"
    );
}

/// A contest with no activate time is a draft at any hour: its start comes
/// and no contestant sees it, so it is not ready however good its problems.
#[tokio::test]
async fn a_contest_never_activated_is_not_ready() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("ready_draft", "password123", "admin")
        .await;
    let contest_id = app.create_contest(&admin, "Draft", true, false).await;
    let lists_draft = async || {
        let res = app
            .get_with_token(&routes::contest_readiness(contest_id), &admin)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        codes(&res.body).contains(&"not_activated")
    };
    assert!(!lists_draft().await);

    exec(
        &app,
        &format!("UPDATE contest SET activate_time = NULL WHERE id = {contest_id}"),
    )
    .await;
    assert!(lists_draft().await);
}
