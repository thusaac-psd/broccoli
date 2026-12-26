//! Recording, as studio decides it: the setting, the window around the
//! contest, the disk guard, deleting, and what contestants are told. The
//! relay is played by these requests; `recording_media` runs the real one.

use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use crate::common::{E2eTestApp, TestResponse};

fn studio(contest: i32, name: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/{name}")
}

async fn with_key(app: &E2eTestApp, path: &str, key: &str) -> TestResponse {
    let res = app
        .client
        .get(format!("{}{path}", app.base_url))
        .header("X-Broadcast-Key", key)
        .send()
        .await
        .unwrap();
    TestResponse::from_response(res).await
}

/// A relay's report with `disk` and `deleted`, answering studio's answer.
async fn report(app: &E2eTestApp, route: &str, disk: Value, deleted: Value) -> Value {
    let res = app
        .post_without_token(
            route,
            &json!({ "now_ms": 0, "feeds": [], "addresses": [], "disk": disk, "deleted": deleted }),
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let mut record = res.body["record"].clone();
    // How long the window has left: checked apart, as it runs down.
    let left = record["stop_in_secs"].as_i64().unwrap();
    assert!(left >= 0, "{record}");
    record.as_object_mut().unwrap().remove("stop_in_secs");
    record
}

/// The seconds the relay is told are left in the window.
async fn left_in_window(app: &E2eTestApp, route: &str) -> i64 {
    let res = app
        .post_without_token(route, &json!({ "now_ms": 0, "feeds": [], "addresses": [] }))
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body["record"]["stop_in_secs"].as_i64().unwrap()
}

fn disk(free: u64, recorded: u64) -> Value {
    json!({ "free_bytes": free, "total_bytes": 1_000_000, "recorded_bytes": recorded })
}

/// Sets the contest's end through the database, as an extension or an
/// early close by staff would.
async fn set_end(app: &E2eTestApp, contest: i32, end: &str) {
    app.db
        .execute_unprepared(&format!(
            "UPDATE contest SET end_time = {end} WHERE id = {contest}"
        ))
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn recording_is_off_until_staff_turn_it_on_and_follows_the_window_and_the_disk() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("rec_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let contestant = app.create_authenticated_user("rec_team", "pass1234").await;
    app.register_for_contest(contest, &contestant).await;
    let outsider = app.create_authenticated_user("rec_other", "pass1234").await;

    // Off by default, kept 30 days.
    let res = app
        .get_with_token(&studio(contest, "recording"), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["mode"], "off");
    assert_eq!(res.body["retention_days"], 30);
    assert_eq!(res.body["in_window"], true);
    assert_eq!(res.body["disk"], Value::Null);
    // Only staff read or change it.
    let res = app
        .get_with_token(&studio(contest, "recording"), &contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app
        .put_with_token(
            &studio(contest, "recording"),
            &json!({ "mode": "both", "retention_days": 7 }),
            &contestant,
        )
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app
        .post_with_token(
            &studio(contest, "recording/delete"),
            &json!({}),
            &contestant,
        )
        .await;
    assert_eq!(res.status, 403, "{}", res.text);

    // The relay starts, and records nothing while the setting is off.
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest}/broadcast-keys"),
            &json!({ "label": "relay", "scope": "relay" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let relay_key = res.body["key"].as_str().unwrap().to_string();
    let res = with_key(&app, &studio(contest, "relay/config"), &relay_key).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let config = res.body["mediamtx"].as_str().unwrap();
    assert!(config.contains("  record: no\n"), "{config}");
    assert!(config.contains("  recordDeleteAfter: 720h\n"), "{config}");
    let route = res.body["report_path"].as_str().unwrap().to_string();
    let record = report(&app, &route, disk(500_000, 0), Value::Null).await;
    assert_eq!(
        record,
        json!({ "webcams": false, "screens": false, "delete_after_days": 30, "delete": null })
    );

    // The notice says nothing is recorded, to the people taking part
    // alone: staff and anyone not registered read nothing.
    let notice = studio(contest, "recording/notice");
    let res = app.get_with_token(&notice, &contestant).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body,
        json!({ "capture": false, "mode": "off", "retention_days": 30, "activity": false })
    );
    for reader in [&outsider, &admin] {
        let res = app.get_with_token(&notice, reader).await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body, Value::Null);
    }
    let res = app.get_without_token(&notice).await;
    assert_eq!(res.status, 401, "{}", res.text);

    // A retention out of range is refused; a setting round-trips.
    for days in [0, 366] {
        let res = app
            .put_with_token(
                &studio(contest, "recording"),
                &json!({ "mode": "both", "retention_days": days }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 400, "{}", res.text);
        assert_eq!(res.body["code"], "studio.INVALID_RETENTION");
    }
    let res = app
        .put_with_token(
            &studio(contest, "recording"),
            &json!({ "mode": "screens", "retention_days": 7 }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["mode"], "screens");
    assert_eq!(res.body["retention_days"], 7);
    let record = report(&app, &route, disk(500_000, 0), Value::Null).await;
    assert_eq!(
        record,
        json!({ "webcams": false, "screens": true, "delete_after_days": 7, "delete": null })
    );
    let res = app
        .get_with_token(&studio(contest, "recording"), &admin)
        .await;
    assert_eq!(res.body["recording_screens"], true);
    assert_eq!(res.body["disk"], disk(500_000, 0));
    let due = res.body["due_ms"].as_f64().unwrap();
    let now = res.body["now_ms"].as_f64().unwrap();
    assert!(
        (due - now - 7.0 * 86_400_000.0).abs() < 60_000.0,
        "{due} {now}"
    );
    assert_eq!(res.body["overdue"], false);
    let res = app.get_with_token(&notice, &contestant).await;
    assert_eq!(res.body["mode"], "screens");
    assert_eq!(res.body["retention_days"], 7);

    // Under 2% free, recording stops so live feeds keep the disk, and the
    // page says why; with room again it resumes.
    let record = report(&app, &route, disk(19_000, 400_000), Value::Null).await;
    assert_eq!(record["screens"], false);
    let res = app
        .get_with_token(&studio(contest, "recording"), &admin)
        .await;
    assert_eq!(res.body["stopped_for_space"], true);
    assert_eq!(res.body["recording_screens"], false);
    let record = report(&app, &route, disk(30_000, 400_000), Value::Null).await;
    assert_eq!(record["screens"], true);

    // Past the window it stops; an extension brings it back on the next
    // report.
    // The relay is told how long is left, so it stops on its own when
    // studio cannot be reached.
    set_end(&app, contest, "now() + interval '10 minutes'").await;
    let left = left_in_window(&app, &route).await;
    assert!((2380..=2400).contains(&left), "{left}");
    set_end(&app, contest, "now() - interval '31 minutes'").await;
    let record = report(&app, &route, disk(500_000, 0), Value::Null).await;
    assert_eq!(record["screens"], false);
    assert_eq!(left_in_window(&app, &route).await, 0);
    let res = app
        .get_with_token(&studio(contest, "recording"), &admin)
        .await;
    assert_eq!(res.body["in_window"], false);
    assert_eq!(res.body["stopped_for_space"], false);
    set_end(&app, contest, "now() + interval '1 hour'").await;
    let record = report(&app, &route, disk(500_000, 0), Value::Null).await;
    assert_eq!(record["screens"], true);
    let res = app
        .get_with_token(&studio(contest, "recording"), &admin)
        .await;
    // The estimate covers the window, for machines assigned a team: none.
    assert_eq!(res.body["machines"], 0);
    assert_eq!(res.body["estimates"]["both"], 0);

    // A delete stops recording until the relay reports it done.
    let res = app
        .post_with_token(&studio(contest, "recording/delete"), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["delete_pending"], true);
    let record = report(&app, &route, disk(500_000, 400_000), Value::Null).await;
    let id = record["delete"].as_str().unwrap().to_string();
    assert_eq!(record["screens"], false);
    let record = report(&app, &route, disk(900_000, 0), json!("not-this-one")).await;
    assert_eq!(record["delete"], id.as_str());
    let record = report(&app, &route, disk(900_000, 0), json!(id)).await;
    assert_eq!(record["delete"], Value::Null);
    assert_eq!(record["screens"], true);
    let res = app
        .get_with_token(&studio(contest, "recording"), &admin)
        .await;
    assert_eq!(res.body["delete_pending"], false);
    assert_eq!(res.body["deleted_by"], "rec_admin");
    assert!(res.body["deleted_ms"].as_f64().is_some());
    assert_eq!(res.body["disk"]["recorded_bytes"], 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn files_past_due_with_a_silent_relay_are_flagged() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("due_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let res = app
        .put_with_token(
            &studio(contest, "recording"),
            &json!({ "mode": "both", "retention_days": 1 }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["due_ms"], Value::Null);
    // Recorded two days ago, and no relay has run since.
    app.db
        .execute_unprepared(
            "DO $$ BEGIN EXECUTE format(\
               'UPDATE %I.studio_recording SET last_recorded_at = now() - interval ''2 days''', \
               (SELECT table_schema FROM information_schema.tables \
                WHERE table_name = 'studio_recording')); END $$",
        )
        .await
        .unwrap();
    let res = app
        .get_with_token(&studio(contest, "recording"), &admin)
        .await;
    assert_eq!(res.body["overdue"], true, "{}", res.text);
    let due = res.body["due_ms"].as_f64().unwrap();
    assert!(due < res.body["now_ms"].as_f64().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_playback_token_plays_one_teams_recordings_and_is_logged() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("pb_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let team = app.create_authenticated_user("pb_team", "pass1234").await;
    app.register_for_contest(contest, &team).await;
    let other = app.create_authenticated_user("pb_other", "pass1234").await;
    app.register_for_contest(contest, &other).await;
    let res = app
        .get_with_token(&studio(contest, "relay/feeds"), &admin)
        .await;
    let id_of = |name: &str| {
        res.body["teams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["username"] == name)
            .unwrap()["user_id"]
            .as_i64()
            .unwrap()
    };
    let (team_id, other_id) = (id_of("pb_team"), id_of("pb_other"));
    let playback = |user: i64| studio(contest, &format!("recording/playback/{user}"));

    // Staff alone ask, for a team of the contest, once the relay is set.
    let res = app
        .post_with_token(&playback(team_id), &json!({}), &team)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app
        .post_with_token(&playback(team_id), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "studio.NO_RELAY");
    let res = app
        .put_with_token(
            &studio(contest, "feeds"),
            &json!({ "relay_url": "http://10.0.0.5:8889" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .post_with_token(&playback(2_000_000), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 404, "{}", res.text);
    assert_eq!(res.body["code"], "studio.NO_SUCH_TEAM");
    let res = app
        .post_with_token(&playback(team_id), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["base"], "http://10.0.0.5:9996");
    assert_eq!(res.body["cam"], format!("c{contest}/u{team_id}/cam"));
    assert_eq!(res.body["expires_in_secs"], 600);
    let token = res.body["token"].as_str().unwrap().to_string();

    // The relay's check lets the token play that team's recordings alone,
    // sent in the query as a video element does, and read nothing live.
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest}/broadcast-keys"),
            &json!({ "label": "relay", "scope": "relay" }),
            &admin,
        )
        .await;
    let relay_key = res.body["key"].as_str().unwrap().to_string();
    let overlay = app
        .post_with_token(
            &format!("/api/v1/contests/{contest}/broadcast-keys"),
            &json!({ "label": "obs", "scope": "overlay" }),
            &admin,
        )
        .await
        .body["key"]
        .as_str()
        .unwrap()
        .to_string();
    let res = with_key(&app, &studio(contest, "relay/config"), &relay_key).await;
    let auth = res.body["auth_path"].as_str().unwrap().to_string();
    let config = res.body["mediamtx"].as_str().unwrap();
    assert!(config.contains("playback: yes\n"), "{config}");
    let check = |action: &str, user: i64, token: &str, in_query: bool| {
        let path = format!("c{contest}/u{user}/cam");
        let body = if in_query {
            json!({ "action": action, "path": path, "token": "", "password": "",
                    "query": format!("path={path}&start=2026-01-01T00:00:00Z&token={token}") })
        } else {
            json!({ "action": action, "path": path, "token": token, "password": "", "query": "" })
        };
        let (app, auth) = (&app, auth.clone());
        async move { app.post_without_token(&auth, &body).await.status }
    };
    assert_eq!(check("playback", team_id, &token, true).await, 200);
    assert_eq!(check("playback", team_id, &token, false).await, 200);
    assert_eq!(check("playback", other_id, &token, true).await, 403);
    assert_eq!(check("read", team_id, &token, false).await, 403);
    let (_, body) = {
        let res = with_key(&app, &studio(contest, "feeds/token"), &overlay).await;
        (res.status, res.body)
    };
    let read = body["token"].as_str().unwrap().to_string();
    assert_eq!(check("read", team_id, &read, false).await, 200);
    assert_eq!(check("playback", team_id, &read, true).await, 403);
    assert_eq!(check("playback", team_id, "", true).await, 403);

    // Staff see who opened which team's footage, newest first.
    let res = app
        .post_with_token(&playback(other_id), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .get_with_token(&studio(contest, "recording"), &admin)
        .await;
    let log = res.body["playbacks"].as_array().unwrap();
    assert_eq!(log.len(), 2, "{log:?}");
    assert_eq!(log[0]["username"], "pb_other");
    assert_eq!(log[0]["viewer"], "pb_admin");
    assert_eq!(log[1]["username"], "pb_team");
    assert!(log[1]["at_ms"].as_f64().is_some());
}

/// Reports as the relay behind `route`, named `host`.
async fn report_as(
    app: &E2eTestApp,
    route: &str,
    host: &str,
    recorded: u64,
    deleted: Value,
) -> Value {
    let res = app
        .post_without_token(
            route,
            &json!({ "now_ms": 0, "feeds": [], "addresses": [], "hostname": host,
                     "disk": disk(500_000, recorded), "deleted": deleted }),
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body["record"].clone()
}

/// A delete is done only on the relays that said so: one that was replaced
/// while it held footage stays listed until it runs again and deletes it,
/// or staff say they did it by hand.
#[tokio::test(flavor = "multi_thread")]
async fn a_delete_names_the_relays_that_still_hold_recordings() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("left_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest}/broadcast-keys"),
            &json!({ "label": "relay", "scope": "relay" }),
            &admin,
        )
        .await;
    let key = res.body["key"].as_str().unwrap().to_string();
    let start = |instance: &'static str| {
        let (app, key) = (&app, key.clone());
        async move {
            let route = format!("relay/config?instance={instance}&take_over=1");
            let res = with_key(app, &studio(contest, &route), &key).await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body["report_path"].as_str().unwrap().to_string()
        }
    };
    let recording = || {
        let (app, admin) = (&app, admin.clone());
        async move {
            let res = app
                .get_with_token(&studio(contest, "recording"), &admin)
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body
        }
    };
    let left = |view: &Value| -> Vec<Value> {
        view["left_on"]
            .as_array()
            .unwrap()
            .iter()
            .map(|relay| json!([relay["name"], relay["recorded_bytes"]]))
            .collect()
    };
    const OLD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const NEW: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let old = start(OLD).await;
    report_as(&app, &old, "relay-old", 400_000, Value::Null).await;
    assert_eq!(left(&recording().await), Vec::<Value>::new());

    // The relay moves; the old machine keeps its footage.
    let new = start(NEW).await;
    report_as(&app, &new, "relay-new", 100_000, Value::Null).await;
    let res = app
        .post_with_token(&studio(contest, "recording/delete"), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let id = report_as(&app, &new, "relay-new", 100_000, Value::Null).await["delete"].clone();
    assert!(id.is_string());
    let record = report_as(&app, &new, "relay-new", 0, id.clone()).await;
    assert_eq!(record["delete"], Value::Null);
    let view = recording().await;
    assert_eq!(view["delete_pending"], false);
    assert_eq!(left(&view), [json!(["relay-old", 400_000])]);

    // Started again, the old one is told to delete; then nothing is left.
    let old = start(OLD).await;
    let record = report_as(&app, &old, "relay-old", 400_000, Value::Null).await;
    assert_eq!(record["delete"], id);
    let record = report_as(&app, &old, "relay-old", 0, id).await;
    assert_eq!(record["delete"], Value::Null);
    let new = start(NEW).await;
    report_as(&app, &new, "relay-new", 5_000, Value::Null).await;
    assert_eq!(left(&recording().await), Vec::<Value>::new());

    // Deleted by hand, staff take it off the list; never the current one.
    start(OLD).await;
    assert_eq!(left(&recording().await), [json!(["relay-new", 5_000])]);
    for (instance, stays) in [(OLD, 1), (NEW, 0)] {
        let res = app
            .post_with_token(
                &studio(contest, &format!("recording/relays/{instance}/forget")),
                &json!({}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(left(&res.body).len(), stays, "{}", res.text);
    }
}

/// Contestants were told replays keep ten minutes: turning recording off
/// keeps that, and a relay starts with the rule in its config.
#[tokio::test(flavor = "multi_thread")]
async fn replays_turned_off_are_still_deleted_after_their_minutes() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("keep_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest}/broadcast-keys"),
            &json!({ "label": "relay", "scope": "relay" }),
            &admin,
        )
        .await;
    let key = res.body["key"].as_str().unwrap().to_string();
    let set = |mode: &'static str| {
        let (app, admin) = (&app, admin.clone());
        async move {
            let res = app
                .put_with_token(
                    &studio(contest, "recording"),
                    &json!({ "mode": mode, "retention_days": 30 }),
                    &admin,
                )
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body["keep_minutes"].as_i64().unwrap()
        }
    };
    let config = || async {
        let route = studio(
            contest,
            "relay/config?instance=cccccccccccccccccccccccccccccccc",
        );
        with_key(&app, &route, &key).await.body
    };
    assert_eq!(set("replays").await, 10);
    let body = config().await;
    let mediamtx = body["mediamtx"].as_str().unwrap();
    assert!(
        mediamtx.contains("  recordDeleteAfter: 10m\n"),
        "{mediamtx}"
    );
    let route = body["report_path"].as_str().unwrap();
    let record = report(&app, route, disk(500_000, 1_000), Value::Null).await;
    assert_eq!(record["webcams"], true);
    assert_eq!(set("off").await, 10);
    let record = report(&app, route, disk(500_000, 1_000), Value::Null).await;
    assert_eq!(record["webcams"], false);
    assert_eq!(record["delete_after_minutes"], 10);
    // Kept for days, then off: the days stand.
    assert_eq!(set("both").await, 30 * 24 * 60);
    report(&app, route, disk(500_000, 1_000), Value::Null).await;
    assert_eq!(set("off").await, 30 * 24 * 60);
}
