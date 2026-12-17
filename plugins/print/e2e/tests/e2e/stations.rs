use serde_json::{Value, json};

use crate::common::E2eTestApp;

const ROUTES: &str = "/api/v1/p/print/api/plugins/print";

/// A station's call with its token, answering the status and body.
async fn station(
    app: &E2eTestApp,
    token: &str,
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
) -> (u16, Value) {
    let mut req = app
        .client
        .request(method, format!("{}{ROUTES}{path}", app.base_url))
        .header("Authorization", format!("PrintStation {token}"));
    if let Some(body) = body {
        req = req.json(&body);
    }
    let res = req.send().await.expect("station request");
    let status = res.status().as_u16();
    (status, res.json().await.unwrap_or(Value::Null))
}

async fn heartbeat(app: &E2eTestApp, token: &str, printers: Value) {
    let (status, body) = station(
        app,
        token,
        reqwest::Method::POST,
        "/stations/heartbeat",
        Some(json!({ "printers": printers })),
    )
    .await;
    assert_eq!(status, 200, "{body}");
}

async fn offered(app: &E2eTestApp, token: &str) -> Vec<String> {
    let (status, body) = station(app, token, reqwest::Method::GET, "/stations/jobs", None).await;
    assert_eq!(status, 200, "{body}");
    body["data"]
        .as_array()
        .expect("jobs")
        .iter()
        .map(|j| j["username"].as_str().expect("username").to_string())
        .collect()
}

async fn claim(app: &E2eTestApp, id: i64, printer: &str) -> (u16, Value) {
    let path = format!("/stations/jobs/{id}/claim");
    let body = json!({ "printer": printer });
    station(app, "token-rest", reqwest::Method::POST, &path, Some(body)).await
}

async fn report(app: &E2eTestApp, id: i64, body: Value) -> (u16, Value) {
    let path = format!("/stations/jobs/{id}/status");
    station(app, "token-rest", reqwest::Method::POST, &path, Some(body)).await
}

/// A contest whose teams sit in Hall A, Hall B and nowhere, each with a job
/// queued, and two deployment-wide stations: `a` for Hall A and `rest` for
/// the others.
async fn venue(app: &E2eTestApp) -> (String, i32) {
    let admin = app
        .create_user_with_role("venue_admin", "password", "admin")
        .await;
    let contest = app.create_contest(&admin, "Venue Cup", true, true).await;
    let res = app
        .put_with_token(
            "/api/v1/admin/plugins/print/config/print",
            &json!({ "config": { "stations": [
                { "name": "a", "token": "token-a", "rooms": ["hall a"] },
                { "name": "rest", "token": "token-rest" },
            ] } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest}/config/print/print"),
            &json!({ "config": { "enabled": true, "allow_arbitrary": true } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let mut seats = Vec::new();
    for (name, room) in [
        ("team_a", Some("Hall A")),
        ("team_b", Some("Hall B")),
        ("team_x", None),
    ] {
        let token = app
            .create_user_with_role(name, "password", "contestant")
            .await;
        let res = app
            .post_with_token(
                &format!("/api/v1/contests/{contest}/participants/bulk"),
                &json!({ "usernames": [name] }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        seats.push(json!({ "username": name, "room": room, "seat": "1" }));
        let res = app
            .post_with_token(
                &format!("{ROUTES}/contests/{contest}/jobs"),
                &json!({ "filename": "a.cpp", "language": "cpp", "source": "int main() {}" }),
                &token,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
    }
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest}/participants/seats"),
            &json!({ "seats": seats }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    (admin, contest)
}

/// A station that lists rooms prints those rooms' jobs; one that lists none
/// prints every other room's and those of teams with no room.
#[tokio::test(flavor = "multi_thread")]
async fn each_station_is_offered_the_jobs_of_its_rooms() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    venue(&app).await;
    let ready = json!([{ "name": "main", "state": "ready" }]);
    heartbeat(&app, "token-a", ready.clone()).await;
    heartbeat(&app, "token-rest", ready).await;

    assert_eq!(offered(&app, "token-a").await, ["team_a"]);
    let mut rest = offered(&app, "token-rest").await;
    rest.sort();
    assert_eq!(rest, ["team_b", "team_x"]);
}

/// A printer in error takes no job; a job its station hands back returns to
/// the queue for another printer, saying why; and the staff view counts each
/// printer's pages and marks the one in trouble.
#[tokio::test(flavor = "multi_thread")]
async fn a_printer_in_trouble_takes_nothing_and_its_jobs_go_back_to_the_queue() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = venue(&app).await;
    heartbeat(
        &app,
        "token-rest",
        json!([
            { "name": "left", "state": "ready", "os_queue": 0 },
            { "name": "right", "state": "error", "reason": "media-jam-error", "os_queue": 1 },
        ]),
    )
    .await;
    let (_, jobs) = station(
        &app,
        "token-rest",
        reqwest::Method::GET,
        "/stations/jobs",
        None,
    )
    .await;
    let first = jobs["data"][0]["id"].as_i64().expect("a job");
    let second = jobs["data"][1]["id"].as_i64().expect("another job");

    assert_eq!(
        claim(&app, first, "right").await.0,
        409,
        "a jammed printer takes nothing"
    );
    assert_eq!(claim(&app, first, "left").await.0, 200);
    assert_eq!(
        report(&app, first, json!({ "status": "printing" })).await.0,
        200
    );
    assert_eq!(
        report(&app, first, json!({ "status": "done", "pages": 3 }))
            .await
            .0,
        200
    );
    assert_eq!(claim(&app, second, "left").await.0, 200);
    assert_eq!(
        report(&app, second, json!({ "status": "printing" }))
            .await
            .0,
        200
    );
    let (status, body) = report(
        &app,
        second,
        json!({ "status": "returned", "error": "printer 'left' in trouble: media-empty" }),
    )
    .await;
    assert_eq!(status, 200, "{body}");

    let res = app
        .get_with_token(
            &format!("{ROUTES}/admin/jobs?page=1&per_page=25&contest_id={contest}"),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let job = res.body["data"]
        .as_array()
        .expect("jobs")
        .iter()
        .find(|j| j["id"] == second)
        .expect("the returned job")
        .clone();
    assert_eq!(job["status"], "pending");
    assert!(job["claimed_by"].is_null());
    assert_eq!(job["error"], "printer 'left' in trouble: media-empty");

    let res = app
        .get_with_token(
            &format!("{ROUTES}/admin/stations?contest_id={contest}"),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body["unserved_rooms"],
        json!([]),
        "`rest` prints every other room"
    );
    let rest = res.body["data"]
        .as_array()
        .expect("stations")
        .iter()
        .find(|s| s["name"] == "global/rest")
        .expect("the station")
        .clone();
    let printer = |name: &str| {
        rest["printers"]
            .as_array()
            .expect("printers")
            .iter()
            .find(|p| p["name"] == name)
            .expect("the printer")
            .clone()
    };
    assert_eq!(printer("left")["pages_printed"], 3);
    assert_eq!(printer("left")["jobs_done"], 1);
    assert_eq!(printer("left")["stalled"], false);
    assert_eq!(printer("right")["stalled"], true);
    assert_eq!(printer("right")["reason"], "media-jam-error");
    let since = printer("right")["stalled_since"]
        .as_f64()
        .expect("stalled since");
    assert_eq!(res.body["pending_jobs"], 2, "the returned job waits again");

    // Still jammed at the next check-in: the stall keeps its start.
    heartbeat(
        &app,
        "token-rest",
        json!([{ "name": "right", "state": "error", "reason": "media-jam-error" }]),
    )
    .await;
    let res = app
        .get_with_token(&format!("{ROUTES}/admin/stations"), &admin)
        .await;
    let right = res.body["data"]
        .as_array()
        .expect("stations")
        .iter()
        .find(|s| s["name"] == "global/rest")
        .and_then(|s| {
            s["printers"]
                .as_array()?
                .iter()
                .find(|p| p["name"] == "right")
                .cloned()
        })
        .expect("the printer");
    assert_eq!(right["stalled_since"].as_f64(), Some(since));
}

/// With every station bound to rooms, a room none of them names is unserved.
#[tokio::test(flavor = "multi_thread")]
async fn rooms_no_station_prints_are_named() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = venue(&app).await;
    let res = app
        .put_with_token(
            "/api/v1/admin/plugins/print/config/print",
            &json!({ "config": { "stations": [
                { "name": "a", "token": "token-a", "rooms": ["hall a"] },
            ] } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .get_with_token(
            &format!("{ROUTES}/admin/stations?contest_id={contest}"),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["unserved_rooms"], json!(["Hall B"]));
}

/// A job printing normally cannot be sent again, but once its printer reports
/// an error staff can reprint it at once instead of waiting out the lease.
#[tokio::test(flavor = "multi_thread")]
async fn staff_reprint_a_job_stuck_on_a_jammed_printer_at_once() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = venue(&app).await;
    heartbeat(
        &app,
        "token-rest",
        json!([{ "name": "left", "state": "ready", "os_queue": 0 }]),
    )
    .await;
    let (_, jobs) = station(
        &app,
        "token-rest",
        reqwest::Method::GET,
        "/stations/jobs",
        None,
    )
    .await;
    let id = jobs["data"][0]["id"].as_i64().expect("a job");
    assert_eq!(claim(&app, id, "left").await.0, 200);
    assert_eq!(
        report(&app, id, json!({ "status": "printing" })).await.0,
        200
    );

    assert_eq!(
        job_actions(&app, &admin, contest, id).await,
        json!(["cancel"])
    );
    assert_eq!(
        staff_reprint(&app, &admin, id).await.status,
        409,
        "still printing"
    );

    heartbeat(
        &app,
        "token-rest",
        json!([{ "name": "left", "state": "error", "reason": "media-jam-error" }]),
    )
    .await;
    assert_eq!(
        job_actions(&app, &admin, contest, id).await,
        json!(["cancel", "reprint"])
    );
    let res = staff_reprint(&app, &admin, id).await;
    assert_eq!(res.status, 200, "{}", res.text);
}

async fn job_actions(app: &E2eTestApp, admin: &str, contest: i32, id: i64) -> Value {
    let res = app
        .get_with_token(
            &format!("{ROUTES}/admin/jobs?page=1&per_page=25&contest_id={contest}"),
            admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body["data"]
        .as_array()
        .expect("jobs")
        .iter()
        .find(|j| j["id"] == id)
        .expect("the job")["actions"]
        .clone()
}

async fn staff_reprint(app: &E2eTestApp, admin: &str, id: i64) -> test_support::TestResponse {
    app.post_with_token(
        &format!("{ROUTES}/admin/jobs/{id}/reprint"),
        &json!({}),
        admin,
    )
    .await
}
