//! On-demand feeds: which machines send which feeds at full rate, as the
//! relay's order hub reads it, from the show, the director's list, what a
//! console looks at, and recording.

use serde_json::{Value, json};

use crate::common::E2eTestApp;
use crate::suggestions::{as_owner, make_key, post, send};

fn studio(contest: i32, name: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/{name}")
}

const ENROL: &str = "/api/v1/p/studio/api/plugins/studio/capture/enrol";

fn report(extra: Value) -> Value {
    let mut report = json!({
        "cameras": ["HD Webcam"], "screen": true,
        "cam_running": true, "screen_running": true,
        "restarts": 0, "version": "0.1.0",
    });
    report
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    report
}

/// The `full` of the machine capturing team `user` in a warm set.
fn full(set: &Value, user: i64) -> (bool, bool) {
    let machine = set["machines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["user_id"] == user)
        .unwrap_or_else(|| panic!("no machine for {user} in {set}"));
    (
        machine["full"]["cam"].as_bool().unwrap(),
        machine["full"]["screen"].as_bool().unwrap(),
    )
}

/// The teams a warm set names, with why.
fn warm(set: &Value) -> Vec<(i64, String)> {
    set["teams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["user_id"].as_i64().unwrap(),
                t["why"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_feed_goes_full_only_while_it_is_recorded_or_may_be_shown_soon() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("warm_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let names = ["warm_a", "warm_b", "warm_c"];
    for name in names {
        let token = app.create_authenticated_user(name, "pass1234").await;
        app.register_for_contest(contest, &token).await;
    }
    let res = app
        .put_with_token(
            &studio(contest, "feeds"),
            &json!({ "relay_url": "http://10.0.0.5:8889" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    // Recording off, so only what may be shown goes full.
    let res = app
        .put_with_token(
            &studio(contest, "recording"),
            &json!({ "mode": "off", "retention_days": 30 }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    // Three machines, one per team.
    let res = app
        .post_with_token(&studio(contest, "capture/code"), &json!({}), &admin)
        .await;
    let code = res.body["code"].as_str().unwrap().to_string();
    let view = res.body.clone();
    let id_of = |name: &str| {
        view["teams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["username"] == name)
            .unwrap()["user_id"]
            .as_i64()
            .unwrap()
    };
    let (a, b, c) = (id_of("warm_a"), id_of("warm_b"), id_of("warm_c"));
    let mut secrets = Vec::new();
    for (i, user) in [a, b, c].into_iter().enumerate() {
        let res = app
            .post_without_token(
                ENROL,
                &json!({ "code": code, "hostname": format!("lab-0{i}") }),
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let secret = res.body["secret"].as_str().unwrap().to_string();
        let res = app
            .get_with_token(&studio(contest, "capture"), &admin)
            .await;
        let agent = res.body["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["hostname"] == format!("lab-0{i}"))
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        let res = app
            .put_with_token(
                &studio(contest, &format!("capture/agents/{agent}")),
                &json!({ "user_id": user, "stopped": false }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        secrets.push(secret);
    }
    let beat = |secret: String, extra: Value| {
        let app = &app;
        async move {
            let res = app
                .post_without_token(
                    &format!("/api/v1/p/studio/api/plugins/studio/capture/beat?secret={secret}"),
                    &report(extra),
                )
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body
        }
    };

    // The relay starts and reads the warm set with its secret.
    let relay_key = make_key(&app, &admin, contest, "relay").await;
    let res = send(
        &app,
        "GET",
        &studio(contest, "relay/config"),
        &relay_key,
        &Value::Null,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let report_path = res.body["report_path"].as_str().unwrap().to_string();
    let warm_route = res.body["warm_path"].as_str().unwrap().to_string();
    assert_eq!(res.body["hub_port"], 8890);
    let read = || {
        let app = &app;
        let route = warm_route.clone();
        async move {
            let res = app.get_without_token(&route).await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body
        }
    };
    let res = app
        .get_without_token("/api/v1/p/studio/api/plugins/studio/relay/warm?secret=forged")
        .await;
    assert_eq!(res.status, 403, "{}", res.text);

    // Off by default: the set says to send everything, names no machine
    // (the hub then orders every feed full), and machines hear no hub.
    let set = read().await;
    assert_eq!(set["on"], false);
    assert_eq!(set["machines"], json!([]));
    assert_eq!(
        beat(secrets[0].clone(), json!({})).await["hub"],
        Value::Null
    );

    // The switch is not offered yet: staff cannot turn it on.
    let res = app
        .put_with_token(
            &studio(contest, "capture"),
            &json!({ "on_demand": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["on_demand"], false);
    assert_eq!(read().await["on"], false);

    // Turned on: nothing may be shown yet, so nothing goes full, and each
    // machine is told the hub.
    let switch = |on: bool| {
        let app = &app;
        async move {
            as_owner(
                app,
                &format!(
                    "UPDATE plugin_studio.studio_capture SET on_demand = {on} \
                     WHERE contest_id = {contest};"
                ),
            )
            .await;
        }
    };
    switch(true).await;
    assert_eq!(
        beat(secrets[0].clone(), json!({})).await["hub"],
        "http://10.0.0.5:8890"
    );
    let set = read().await;
    assert_eq!(set["on"], true);
    assert!(warm(&set).is_empty(), "{set}");
    for user in [a, b, c] {
        assert_eq!(full(&set, user), (false, false));
    }
    let version = set["version"].as_i64().unwrap();
    // A read that finds nothing changed keeps the version.
    assert_eq!(read().await["version"], version);

    // A team in preview warms; a console hovering another warms it too.
    let res = app
        .post_with_token(
            &studio(contest, "preview"),
            &json!({ "version": 0, "shot": { "scene": "team", "params": { "team": a } } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .post_with_token(
            &studio(contest, "feeds/looking"),
            &json!({ "hovered": b, "selected": null }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["on"], true);
    assert_eq!(res.body["warm"][1]["user_id"], b, "{}", res.text);
    // Saying the same again only keeps the word fresh, and answers the
    // same teams.
    let again = app
        .post_with_token(
            &studio(contest, "feeds/looking"),
            &json!({ "hovered": b, "selected": null }),
            &admin,
        )
        .await;
    assert_eq!(again.body["warm"], res.body["warm"], "{}", again.text);
    let set = read().await;
    assert_eq!(
        warm(&set),
        vec![(a, "preview".to_string()), (b, "hovered".to_string())]
    );
    assert!(set["version"].as_i64().unwrap() > version);
    assert_eq!(full(&set, a), (true, true));
    assert_eq!(full(&set, b), (true, true));
    assert_eq!(full(&set, c), (false, false));

    // The hover moves on: the team it left lingers.
    let res = app
        .post_with_token(
            &studio(contest, "feeds/looking"),
            &json!({ "hovered": null, "selected": c }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let set = read().await;
    assert_eq!(
        warm(&set),
        vec![
            (a, "preview".to_string()),
            (c, "selected".to_string()),
            (b, "lingering".to_string()),
        ]
    );

    // Webcams are recorded in full mode: every webcam goes full, screens
    // only for warm teams.
    let res = app
        .put_with_token(
            &studio(contest, "recording"),
            &json!({ "mode": "webcams", "retention_days": 30 }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let set = read().await;
    // The contest's recording window is open (it runs now).
    assert_eq!(full(&set, a), (true, true));
    assert_eq!(full(&set, b), (true, true));

    // Replays record every webcam, so every webcam stays full, even a
    // team whose linger ran out.
    let res = app
        .put_with_token(
            &studio(contest, "recording"),
            &json!({ "mode": "replays", "retention_days": 30 }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    as_owner(
        &app,
        &format!(
            "UPDATE plugin_studio.studio_warm SET last_at = now() - interval '1 minute' \
             WHERE contest_id = {contest} AND user_id = {b};"
        ),
    )
    .await;
    let set = read().await;
    assert!(!warm(&set).iter().any(|(team, _)| *team == b), "{set}");
    assert_eq!(full(&set, b), (true, false), "{set}");

    // The relay's report carries the same set.
    let res = app
        .post_without_token(&report_path, &json!({ "feeds": [], "addresses": [] }))
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["warm"]["on"], true, "{}", res.text);

    // A set that cannot be read never fails the relay's report or the
    // director's post: the relay is told to have everything sent.
    as_owner(&app, "DROP TABLE plugin_studio.studio_warm_full;").await;
    let res = app
        .post_without_token(&report_path, &json!({ "feeds": [], "addresses": [] }))
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["warm"]["on"], false, "{}", res.text);
    assert_eq!(read().await["on"], false);
    let director = make_key(&app, &admin, contest, "director").await;
    let res = send(
        &app,
        "POST",
        &studio(contest, "suggestions"),
        &director,
        &post(json!([])),
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);

    // Turned off, the warm path is not read at all: everything is sent.
    switch(false).await;
    let res = app
        .post_without_token(&report_path, &json!({ "feeds": [], "addresses": [] }))
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["warm"]["on"], false, "{}", res.text);
    let res = app
        .post_with_token(
            &studio(contest, "feeds/looking"),
            &json!({ "hovered": a, "selected": null }),
            &admin,
        )
        .await;
    assert_eq!(res.body["on"], false);
}
