//! Whether a contest's results are held, for a route that asks: the host
//! reads its contest type's rule and works the value out on each request
//! from the contest's times and the clock.

use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use crate::common::{SpawnOptions, TestApp, routes};

fn fixtures_dir() -> std::path::PathBuf {
    test_support::require_built_plugins(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures_results_hold"),
    )
}

fn proxy(path: &str) -> String {
    routes::plugin_proxy("hold-plugin", path)
}

async fn spawn() -> (TestApp, String) {
    let app = TestApp::spawn_with_plugins_and_options(SpawnOptions {
        plugins_dir: Some(fixtures_dir()),
        ..Default::default()
    })
    .await;
    let admin = app
        .create_user_with_role("hold_admin", "securepass", "admin")
        .await;
    (app, admin)
}

/// A five-hour contest of the fixture's type, `minute` minutes in.
async fn contest_at(app: &TestApp, admin: &str, minute: f64) -> i32 {
    let res = app
        .post_with_token(
            routes::CONTESTS,
            &json!({
                "title": "Finals",
                "description": "A final",
                "activate_time": "2020-01-01T00:00:00Z",
                "start_time": "2020-01-01T00:00:00Z",
                "end_time": "2099-01-02T00:00:00Z",
                "is_public": true,
                "submissions_visible": false,
                "contest_type": "held-x",
            }),
            admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let contest = res.id();
    move_to(app, contest, minute).await;
    contest
}

/// Puts `contest` `minute` minutes into a five-hour run, by its times.
async fn move_to(app: &TestApp, contest: i32, minute: f64) {
    let start = minute * 60.0;
    app.db
        .execute_unprepared(&format!(
            "UPDATE contest SET contest_type = 'held-x', \
               start_time = now() - make_interval(secs => {start}), \
               end_time = now() - make_interval(secs => {start}) + interval '5 hours' \
             WHERE id = {contest}"
        ))
        .await
        .unwrap();
}

async fn set_rule(app: &TestApp, rule: Value) {
    let res = app
        .client
        .put(app.url(&proxy("rule")))
        .json(&rule)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
}

async fn asked(app: &TestApp) -> u64 {
    let res = app
        .client
        .get(app.url(&proxy("asked")))
        .send()
        .await
        .unwrap();
    let body: Value = res.json().await.unwrap();
    body["asked"].as_u64().unwrap()
}

/// What the route that asks reads for `contest`.
async fn held(app: &TestApp, admin: &str, contest: i32) -> Value {
    let res = app
        .get_with_token(&proxy(&format!("contests/{contest}/held")), admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body["contest"]["results_held"].clone()
}

const PLUGIN: &str = "hold-plugin";

const FREEZE: fn(bool) -> Value =
    |revealed| json!({ "kind": "last_minutes", "minutes": 60, "revealed": revealed });

#[tokio::test(flavor = "multi_thread")]
async fn a_freeze_holds_from_its_window_through_the_end_until_revealed() {
    let (app, admin) = spawn().await;
    set_rule(&app, FREEZE(false)).await;

    let contest = contest_at(&app, &admin, 250.0).await;
    assert_eq!(held(&app, &admin, contest).await, "held");
    assert_eq!(asked(&app).await, 1);

    // The value comes from the clock on every request, the rule from the
    // cache: a second before the window it reads open, a second into it
    // held, with the rule asked for once.
    move_to(&app, contest, 240.0 - 1.0 / 60.0).await;
    assert_eq!(held(&app, &admin, contest).await, "open");
    move_to(&app, contest, 240.0 + 1.0 / 60.0).await;
    assert_eq!(held(&app, &admin, contest).await, "held");
    assert_eq!(
        asked(&app).await,
        1,
        "the rule is kept, not asked for again"
    );

    // Before the start nothing is held; after the end, until the reveal,
    // everything is.
    move_to(&app, contest, -10.0).await;
    assert_eq!(held(&app, &admin, contest).await, "open");
    move_to(&app, contest, 310.0).await;
    assert_eq!(held(&app, &admin, contest).await, "held");

    // Staff reveal: the kept rule stands until the contest type says it
    // changed, and then the next request reads the new one.
    set_rule(&app, FREEZE(true)).await;
    assert_eq!(held(&app, &admin, contest).await, "held");
    let res = app
        .client
        .post(app.url(&proxy(&format!("contests/{contest}/hold-changed"))))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(held(&app, &admin, contest).await, "open");
    assert_eq!(asked(&app).await, 2);
}

/// A contestant with extra time still competes past the contest's end, so
/// what is held until the end stays held until theirs.
#[tokio::test(flavor = "multi_thread")]
async fn a_hold_until_the_end_lasts_until_the_last_contestants_end() {
    let (app, admin) = spawn().await;
    set_rule(&app, json!({ "kind": "until_end" })).await;
    let contest = contest_at(&app, &admin, 100.0).await;
    let team = app
        .create_user_with_role("extra_team", "securepass", "contestant")
        .await;
    app.register_for_contest(contest, &team).await;
    move_to(&app, contest, 310.0).await;
    assert_eq!(held(&app, &admin, contest).await, "open");

    app.db
        .execute_unprepared(&format!(
            "UPDATE contest_user SET extra_seconds = 1800 WHERE contest_id = {contest}"
        ))
        .await
        .unwrap();
    assert_eq!(held(&app, &admin, contest).await, "held");
    move_to(&app, contest, 331.0).await;
    assert_eq!(held(&app, &admin, contest).await, "open");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_route_that_asks_reads_it_and_pays_for_it() {
    let (app, admin) = spawn().await;
    set_rule(&app, FREEZE(false)).await;
    let contest = contest_at(&app, &admin, 250.0).await;
    let res = app
        .get_with_token(&proxy(&format!("contests/{contest}/plain")), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["contest"]["id"], contest, "{}", res.text);
    assert!(
        res.body["contest"].get("results_held").is_none(),
        "{}",
        res.text
    );
    assert!(
        res.body["contest"].get("results_hold").is_none(),
        "{}",
        res.text
    );
    assert_eq!(asked(&app).await, 0, "the contest type is never asked");

    // A route that asks reads the value and the rule it came from.
    let res = app
        .get_with_token(&proxy(&format!("contests/{contest}/held")), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["contest"]["results_held"], "held", "{}", res.text);
    assert_eq!(
        res.body["contest"]["results_hold"],
        FREEZE(false),
        "{}",
        res.text
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_contest_type_that_cannot_say_reads_unknown() {
    let (app, admin) = spawn().await;

    // A contest with no type: no rule to ask for.
    let untyped = contest_at(&app, &admin, 100.0).await;
    app.db
        .execute_unprepared(&format!(
            "UPDATE contest SET contest_type = NULL WHERE id = {untyped}"
        ))
        .await
        .unwrap();
    assert_eq!(held(&app, &admin, untyped).await, "unknown");

    // A query that fails.
    set_rule(&app, json!("error")).await;
    let failing = contest_at(&app, &admin, 100.0).await;
    assert_eq!(held(&app, &admin, failing).await, "unknown");

    // A query that never answers: the request reads unknown without
    // waiting for it, and the call ends at its own deadline.
    set_rule(&app, json!("slow")).await;
    let slow = contest_at(&app, &admin, 100.0).await;
    let asked_at = std::time::Instant::now();
    assert_eq!(held(&app, &admin, slow).await, "unknown");
    assert!(
        asked_at.elapsed() < std::time::Duration::from_secs(5),
        "waited {:?}",
        asked_at.elapsed()
    );
    // The miss is kept: the next request does not call it again.
    let before = asked(&app).await;
    assert_eq!(held(&app, &admin, slow).await, "unknown");
    assert_eq!(asked(&app).await, before);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_edit_of_the_contest_drops_the_kept_rule() {
    let (app, admin) = spawn().await;
    set_rule(&app, FREEZE(false)).await;
    let contest = contest_at(&app, &admin, 250.0).await;
    assert_eq!(held(&app, &admin, contest).await, "held");
    set_rule(&app, json!({ "kind": "never" })).await;
    let res = app
        .patch_with_token(
            &routes::contest(contest),
            &json!({ "description": "moved" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(held(&app, &admin, contest).await, "open");
}

#[tokio::test]
async fn a_saved_setting_drops_the_kept_rule() {
    let (app, admin) = spawn().await;
    set_rule(&app, FREEZE(false)).await;
    let contest = contest_at(&app, &admin, 250.0).await;
    assert_eq!(held(&app, &admin, contest).await, "held");

    set_rule(&app, json!({ "kind": "never" })).await;
    let res = app
        .put_with_token(
            &routes::contest_config_ns(contest, PLUGIN, "hold"),
            &json!({ "config": { "minutes": 30 } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(held(&app, &admin, contest).await, "open");

    set_rule(&app, FREEZE(false)).await;
    let res = app
        .put_with_token(
            &routes::plugin_global_config_ns(PLUGIN, "hold"),
            &json!({ "config": { "minutes": 45 } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(held(&app, &admin, contest).await, "held");
}
