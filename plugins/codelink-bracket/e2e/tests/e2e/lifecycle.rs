use serde_json::json;

use crate::common::E2eTestApp;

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

/// A hidden problem of a public, started contest whose visibility plugin is
/// enabled and loaded nowhere stays hidden from a standalone read, as it is
/// through the contest: the plugin may hide it there until it opens, and its
/// failing never shows it. Once an administrator disables the plugin, the host
/// rules alone decide the read.
#[tokio::test(flavor = "multi_thread")]
async fn a_hidden_problem_stays_blind_outside_its_contest_while_its_plugin_is_loaded_nowhere() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("blind_hidden_admin", "pass1234", "admin")
        .await;
    let problem_id = app
        .create_problem(&admin, "Hidden in a governed contest")
        .await;
    let contest_id = app
        .create_contest(&admin, "Governed and started", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    record_plugin_elsewhere(&app, "hide-viz", true, "hide-type", "hide-lang").await;
    // It decides a problem's reads outside its contests, as codelink-bracket does.
    app.db
        .execute_raw(Statement::from_string(
            DbBackend::Postgres,
            r#"UPDATE plugin SET governs = jsonb_set(governs, '{outside_contest}', '["problem", "sample", "attachment"]') WHERE id = 'hide-viz'"#,
        ))
        .await
        .unwrap();
    app.db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE contest SET contest_type = 'hide-type' WHERE id = $1",
            [contest_id.into()],
        ))
        .await
        .unwrap();
    assert_eq!(app.reconcile_plugins_failing().await, ["hide-viz"]);
    let user = app
        .create_authenticated_user("blind_hidden_user", "pass1234")
        .await;
    let standalone = format!("/api/v1/problems/{problem_id}");
    let res = app.get_with_token(&standalone, &user).await;
    assert_eq!(res.status, 503, "{}", res.text);
    assert_eq!(res.body["code"], "PLUGIN_NOT_LOADED", "{}", res.text);
    assert_eq!(res.body["details"]["plugin_id"], "hide-viz", "{}", res.text);

    app.db
        .execute_raw(Statement::from_string(
            DbBackend::Postgres,
            "UPDATE plugin SET is_enabled = FALSE, generation = generation + 1 \
             WHERE id = 'hide-viz'",
        ))
        .await
        .unwrap();
    app.reconcile_plugins().await;
    let res = app.get_with_token(&standalone, &user).await;
    assert_ne!(res.status, 503, "the host rules decide: {}", res.text);
}
