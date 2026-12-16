use std::collections::HashSet;

use serde_json::{Value, json};

use crate::common::E2eTestApp;

const ROUTES: &str = "/api/v1/p/print/api/plugins/print";

/// An admin, and a contest printing pasted code under `config`, whose
/// deployment lists one station per token.
async fn printing_contest(
    app: &E2eTestApp,
    admin_name: &str,
    config: Value,
    tokens: &[&str],
) -> (String, i32) {
    let admin = app
        .create_user_with_role(admin_name, "password", "admin")
        .await;
    let stations: Vec<Value> = tokens
        .iter()
        .map(|t| json!({ "name": format!("desk-{t}"), "token": t }))
        .collect();
    let res = app
        .put_with_token(
            "/api/v1/admin/plugins/print/config/print",
            &json!({ "config": { "stations": stations } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let contest = app.create_contest(&admin, "Station Cup", true, true).await;
    let mut config = config;
    config["enabled"] = json!(true);
    config["allow_arbitrary"] = json!(true);
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest}/config/print/print"),
            &json!({ "config": config }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    (admin, contest)
}

async fn print(app: &E2eTestApp, admin: &str, contest: i32, n: usize) {
    let res = app
        .post_with_token(
            &format!("{ROUTES}/contests/{contest}/jobs"),
            &json!({ "filename": format!("t{n}.cpp"), "language": "cpp", "source": "int main() {}" }),
            admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
}

/// A station's request with its token: the status and the JSON answer.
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

/// The contest's Printing > Header banner reaches the station with the job,
/// and a station that resends a report whose answer it lost is told it still
/// holds the job, so it prints it instead of leaving it stuck.
#[tokio::test(flavor = "multi_thread")]
async fn a_station_prints_the_contests_banner_and_may_resend_a_report() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = printing_contest(
        &app,
        "banner_admin",
        json!({ "banner": "Regionals 2026" }),
        &["tok-a"],
    )
    .await;
    print(&app, &admin, contest, 0).await;

    let (status, body) = station(
        &app,
        "tok-a",
        reqwest::Method::POST,
        "/stations/heartbeat",
        Some(json!({ "printers": ["main"] })),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = station(&app, "tok-a", reqwest::Method::GET, "/stations/jobs", None).await;
    assert_eq!(status, 200, "{body}");
    let job = &body["data"][0];
    assert_eq!(job["banner"], "Regionals 2026", "{body}");
    let id = job["id"].as_i64().expect("job id");

    let (status, body) = station(
        &app,
        "tok-a",
        reqwest::Method::POST,
        &format!("/stations/jobs/{id}/claim"),
        Some(json!({ "printer": "main" })),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    for report in ["printing", "printing", "done", "done"] {
        let (status, body) = station(
            &app,
            "tok-a",
            reqwest::Method::POST,
            &format!("/stations/jobs/{id}/status"),
            Some(json!({ "status": report, "pages": 1 })),
        )
        .await;
        assert_eq!(status, 200, "a repeated '{report}' is accepted: {body}");
    }
    let (status, body) = station(
        &app,
        "tok-a",
        reqwest::Method::POST,
        &format!("/stations/jobs/{id}/status"),
        Some(json!({ "status": "failed", "error": "late" })),
    )
    .await;
    assert_eq!(status, 409, "a printed job never turns failed: {body}");

    let res = app
        .get_with_token(&format!("{ROUTES}/admin/jobs?contest_id={contest}"), &admin)
        .await;
    assert_eq!(res.body["data"][0]["status"], "done", "{}", res.text);
}

/// Two hundred teams' prints, raced for by four stations polling at once:
/// every job is claimed by exactly one station and ends printed, none twice.
#[tokio::test(flavor = "multi_thread")]
async fn four_stations_racing_for_two_hundred_jobs_print_each_exactly_once() {
    const JOBS: usize = 200;
    let tokens = ["r1", "r2", "r3", "r4"];
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = printing_contest(
        &app,
        "race_admin",
        json!({ "max_jobs_per_user": 0 }),
        &tokens,
    )
    .await;
    for n in 0..JOBS {
        print(&app, &admin, contest, n).await;
    }

    let app = &app;
    let runs = tokens.map(|token| async move {
        let mut printed = Vec::new();
        loop {
            let (status, body) = station(
                app,
                token,
                reqwest::Method::GET,
                "/stations/jobs?limit=12",
                None,
            )
            .await;
            assert_eq!(status, 200, "{body}");
            let jobs = body["data"].as_array().cloned().unwrap_or_default();
            if jobs.is_empty() {
                return printed;
            }
            for job in jobs {
                let id = job["id"].as_i64().expect("job id");
                let (status, body) = station(
                    app,
                    token,
                    reqwest::Method::POST,
                    &format!("/stations/jobs/{id}/claim"),
                    Some(json!({ "printer": "main" })),
                )
                .await;
                match status {
                    200 => {}
                    409 => continue,
                    _ => panic!("claim #{id}: {status} {body}"),
                }
                for report in ["printing", "done"] {
                    let (status, body) = station(
                        app,
                        token,
                        reqwest::Method::POST,
                        &format!("/stations/jobs/{id}/status"),
                        Some(json!({ "status": report, "pages": 1 })),
                    )
                    .await;
                    assert_eq!(status, 200, "{token} '{report}' #{id}: {body}");
                }
                printed.push(id);
            }
        }
    });
    let printed: Vec<Vec<i64>> = futures::future::join_all(runs).await;

    let all: Vec<i64> = printed.iter().flatten().copied().collect();
    let unique: HashSet<i64> = all.iter().copied().collect();
    assert_eq!(all.len(), JOBS, "each job printed once: {printed:?}");
    assert_eq!(unique.len(), JOBS);
    assert!(
        printed.iter().filter(|p| !p.is_empty()).count() > 1,
        "the stations shared the queue: {:?}",
        printed.iter().map(Vec::len).collect::<Vec<_>>()
    );
    let res = app
        .get_with_token(
            &format!("{ROUTES}/admin/jobs?contest_id={contest}&status=done&per_page=1"),
            &admin,
        )
        .await;
    assert_eq!(res.body["pagination"]["total"], JOBS as i64, "{}", res.text);
}
