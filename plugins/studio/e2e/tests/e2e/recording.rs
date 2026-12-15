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
            &json!({ "feeds": [], "addresses": [], "disk": disk, "deleted": deleted }),
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body["record"].clone()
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

    // The notice says nothing is recorded. Anyone signed in who sees the
    // contest reads it, so it shows before they register; no one else does.
    let notice = studio(contest, "recording/notice");
    let res = app.get_with_token(&notice, &contestant).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body,
        json!({ "capture": false, "mode": "off", "retention_days": 30 })
    );
    let res = app.get_with_token(&notice, &outsider).await;
    assert_eq!(res.status, 200, "{}", res.text);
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
    set_end(&app, contest, "now() - interval '31 minutes'").await;
    let record = report(&app, &route, disk(500_000, 0), Value::Null).await;
    assert_eq!(record["screens"], false);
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
