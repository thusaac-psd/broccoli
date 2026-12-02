//! Whether a plugin runs at a problem, contest, problem in a contest, or
//! everywhere is each scope's own record, set apart from the plugin's
//! configs, and every reader of the configs reads it with them.

use crate::common::{TestApp, routes};
use serde_json::json;

/// The cascade entry of `namespace` of `test-plugin` at a problem.
async fn problem_cascade(
    app: &TestApp,
    token: &str,
    problem_id: i32,
    namespace: &str,
) -> serde_json::Value {
    let res = app
        .get_with_token(
            &format!("{}/cascade", routes::problem_config(problem_id)),
            token,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["plugin_id"] == "test-plugin" && e["namespace"] == namespace)
        .unwrap_or_else(|| panic!("{namespace} in the cascade: {}", res.text))
        .clone()
}

/// A plugin is switched on for a problem though it stores no config there,
/// for all of its namespaces at once; clearing the record leaves it to the
/// scope above, and a config write neither needs nor changes it.
#[tokio::test]
async fn a_plugin_is_switched_on_and_off_apart_from_its_configs() {
    let app = TestApp::spawn_with_config_schemas().await;
    let admin = app
        .create_user_with_role("enable_admin", "password123", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "P1").await;
    let path = routes::problem_enablement(problem_id, "test-plugin");

    let res = app.get_with_token(&path, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body,
        json!({"plugin_id": "test-plugin", "enabled": null})
    );
    let cascade = problem_cascade(&app, &admin, problem_id, "checker").await;
    assert_eq!(cascade["effective"]["is_enabled"], false, "{cascade}");

    let res = app
        .put_with_token(&path, &json!({"enabled": true}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["enabled"], true);
    for namespace in ["checker", "sources"] {
        let cascade = problem_cascade(&app, &admin, problem_id, namespace).await;
        assert_eq!(
            cascade["effective"]["is_enabled"], true,
            "{namespace}: {cascade}"
        );
        assert_eq!(cascade["effective"]["levels"]["problem"]["enabled"], true);
    }

    let res = app
        .put_with_token(
            &routes::problem_config_ns(problem_id, "test-plugin", "checker"),
            &json!({"config": {"tolerance": 0.5}}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(res.body.get("enabled").is_none(), "{}", res.text);
    assert_eq!(
        app.get_with_token(&path, &admin).await.body["enabled"],
        true
    );

    let res = app
        .put_with_token(&path, &json!({"enabled": null}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        app.get_with_token(&path, &admin).await.body["enabled"],
        json!(null)
    );
    let cascade = problem_cascade(&app, &admin, problem_id, "checker").await;
    assert_eq!(cascade["effective"]["is_enabled"], false, "{cascade}");
    assert_eq!(
        cascade["effective"]["config"]["tolerance"], 0.5,
        "the config stays"
    );
}

/// A config write says nothing about whether its plugin runs: a body that
/// tries is refused, not half applied.
#[tokio::test]
async fn a_config_write_cannot_switch_its_plugin() {
    let app = TestApp::spawn_with_config_schemas().await;
    let admin = app
        .create_user_with_role("enable_cfg_admin", "password123", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "P1").await;
    let res = app
        .put_with_token(
            &routes::problem_config_ns(problem_id, "test-plugin", "checker"),
            &json!({"config": {}, "enabled": true}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    let res = app
        .get_with_token(
            &routes::problem_enablement(problem_id, "test-plugin"),
            &admin,
        )
        .await;
    assert_eq!(res.body["enabled"], json!(null));
}

/// A switch write says what it decides: a body that leaves `enabled` out is
/// refused, not read as clearing the record.
#[tokio::test]
async fn a_switch_write_must_say_what_it_decides() {
    let app = TestApp::spawn_with_config_schemas().await;
    let admin = app
        .create_user_with_role("enable_empty_admin", "password123", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "P1").await;
    let path = routes::problem_enablement(problem_id, "test-plugin");
    let res = app
        .put_with_token(&path, &json!({"enabled": true}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    let res = app.put_with_token(&path, &json!({}), &admin).await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(
        app.get_with_token(&path, &admin).await.body["enabled"],
        true
    );
}

/// Whether `test-plugin` runs, by the first of its namespaces in the
/// cascade at `path`.
async fn effective(app: &TestApp, path: &str, token: &str) -> serde_json::Value {
    let res = app.get_with_token(path, token).await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["plugin_id"] == "test-plugin")
        .expect("a test-plugin namespace")["effective"]["is_enabled"]
        .clone()
}

/// The most specific scope with a record decides: a contest that switches
/// the plugin off decides for its problems, and the problem in the contest
/// can switch it back on.
#[tokio::test]
async fn the_most_specific_record_decides() {
    let app = TestApp::spawn_with_config_schemas().await;
    let admin = app
        .create_user_with_role("enable_scope_admin", "password123", "admin")
        .await;
    let contest_id = app.create_contest(&admin, "C1", true, true).await;
    let problem_id = app.create_problem(&admin, "P1").await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    for (path, enabled) in [
        (routes::plugin_global_enablement("test-plugin"), true),
        (routes::contest_enablement(contest_id, "test-plugin"), false),
    ] {
        let res = app
            .put_with_token(&path, &json!({"enabled": enabled}), &admin)
            .await;
        assert_eq!(res.status, 200, "{path}: {}", res.text);
    }
    let cascade_path = format!(
        "{}/cascade",
        routes::contest_problem_config(contest_id, problem_id)
    );
    assert_eq!(
        effective(&app, &cascade_path, &admin).await,
        false,
        "the contest decides"
    );
    let res = app
        .put_with_token(
            &routes::contest_problem_enablement(contest_id, problem_id, "test-plugin"),
            &json!({"enabled": true}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        effective(&app, &cascade_path, &admin).await,
        true,
        "the problem in the contest decides"
    );

    // Removing the problem from the contest takes its record with it.
    app.delete_with_token(&routes::contest_problem(contest_id, problem_id), &admin)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    let res = app
        .get_with_token(
            &routes::contest_problem_enablement(contest_id, problem_id, "test-plugin"),
            &admin,
        )
        .await;
    assert_eq!(res.body["enabled"], json!(null), "{}", res.text);
}

/// Each scope's record needs the permission its configs need, and names a
/// plugin that is installed.
#[tokio::test]
async fn each_scope_needs_the_permission_its_configs_need() {
    let app = TestApp::spawn_with_config_schemas().await;
    let admin = app
        .create_user_with_role("enable_perm_admin", "password123", "admin")
        .await;
    let contest_id = app.create_contest(&admin, "C1", true, true).await;
    let problem_id = app.create_problem(&admin, "P1").await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    let setter = app
        .create_user_with_permissions("enable_setter", "password123", &["problem:edit"])
        .await;
    let paths = [
        (routes::plugin_global_enablement("test-plugin"), false),
        (routes::problem_enablement(problem_id, "test-plugin"), true),
        (routes::contest_enablement(contest_id, "test-plugin"), false),
        (
            routes::contest_problem_enablement(contest_id, problem_id, "test-plugin"),
            false,
        ),
    ];
    for (path, allowed) in &paths {
        let res = app.get_with_token(path, &setter).await;
        assert_eq!(res.status == 200, *allowed, "{path}: {}", res.text);
        let res = app
            .put_with_token(path, &json!({"enabled": false}), &setter)
            .await;
        assert_eq!(res.status == 200, *allowed, "{path}: {}", res.text);
        if !allowed {
            assert_eq!(res.body["code"], "PERMISSION_DENIED", "{path}");
        }
    }

    let res = app
        .put_with_token(
            &routes::problem_enablement(problem_id, "no-such-plugin"),
            &json!({"enabled": true}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 404, "{}", res.text);
    let res = app
        .put_with_token(
            &routes::problem_enablement(problem_id + 1000, "test-plugin"),
            &json!({"enabled": true}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 404, "{}", res.text);
}

/// A deleted problem's records go with it, so none switches a plugin for a
/// problem that later takes its id.
#[tokio::test]
async fn deleting_a_problem_deletes_its_records() {
    let app = TestApp::spawn_with_config_schemas().await;
    let admin = app
        .create_user_with_role("enable_del_admin", "password123", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "P1").await;
    app.put_with_token(
        &routes::problem_enablement(problem_id, "test-plugin"),
        &json!({"enabled": true}),
        &admin,
    )
    .await;
    let res = app
        .delete_with_token(&routes::problem(problem_id), &admin)
        .await;
    assert_eq!(res.status, 204, "{}", res.text);
    use sea_orm::{EntityTrait, PaginatorTrait};
    let left = server::entity::plugin_enablement::Entity::find()
        .count(&app.db)
        .await
        .unwrap();
    assert_eq!(left, 0);
}
