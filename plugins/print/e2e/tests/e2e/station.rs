use std::collections::HashSet;

use serde_json::{Value, json};

use crate::common::{E2eTestApp, ROUTES, desk};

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

    let station = desk(&app, "tok-a");
    station.ready(&["main"]).await;
    let jobs = station.offered(&["main"], 5).await;
    assert_eq!(jobs[0]["banner"], "Regionals 2026", "{jobs:?}");
    let id = jobs[0]["id"].as_i64().expect("job id");

    let claim = station.claim(id, "main").await.expect("claimed");
    for report in ["printing", "printing", "done", "done"] {
        assert_eq!(
            station
                .report(id, &claim, json!({ "status": report, "pages": 1 }))
                .await,
            200,
            "a repeated '{report}' is accepted"
        );
    }
    assert_eq!(
        station
            .report(id, &claim, json!({ "status": "failed", "error": "late" }))
            .await,
        409,
        "a printed job never turns failed"
    );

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
        let station = desk(app, token);
        station.ready(&["main"]).await;
        let mut printed = Vec::new();
        loop {
            let jobs = station.offered(&["main"], 12).await;
            if jobs.is_empty() {
                return printed;
            }
            for job in jobs {
                let id = job["id"].as_i64().expect("job id");
                let claim = match station.claim(id, "main").await {
                    Ok(claim) => claim,
                    Err(409) => continue,
                    Err(status) => panic!("claim #{id}: {status}"),
                };
                for report in ["printing", "done"] {
                    let status = station
                        .report(id, &claim, json!({ "status": report, "pages": 1 }))
                        .await;
                    assert_eq!(status, 200, "{token} '{report}' #{id}");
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

/// A job no printer takes is the oldest, so it would be offered first every
/// time and hold up everyone's: handed back twice, it waits behind the others
/// and is still printed. Sent again by staff, it is back in its turn.
#[tokio::test(flavor = "multi_thread")]
async fn a_job_handed_back_twice_waits_behind_the_others() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = printing_contest(&app, "return_admin", json!({}), &["tok-r"]).await;
    print(&app, &admin, contest, 0).await;
    print(&app, &admin, contest, 1).await;
    let station = desk(&app, "tok-r");
    station.ready(&["main"]).await;
    let [id, next] = station.offered_ids(&["main"]).await[..] else {
        panic!("both jobs are offered");
    };
    let returned = json!({ "status": "returned", "error": "printer 'main' did not take it" });

    for order in [[id, next], [next, id]] {
        let claim = station.claim(id, "main").await.expect("claimed");
        // Its answer may be lost, so it is sent twice and counts once.
        for _ in 0..2 {
            assert_eq!(station.report(id, &claim, returned.clone()).await, 200);
        }
        assert_eq!(station.offered_ids(&["main"]).await, order);
    }

    let claim = station.claim(id, "main").await.expect("still offered");
    let failed = json!({ "status": "failed", "error": "no font" });
    assert_eq!(station.report(id, &claim, failed).await, 200);
    let path = format!("{ROUTES}/admin/jobs/{id}/reprint");
    let res = app.post_with_token(&path, &json!({}), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(station.offered_ids(&["main"]).await, [id, next]);
}

/// A print that fails at the printer, or that staff cancel, is given back to
/// the contestant, once: the limit stops runaway printing and never charges a
/// team for a jammed printer.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_or_canceled_print_is_given_back_once() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = printing_contest(
        &app,
        "quota_admin",
        json!({ "max_jobs_per_user": 2 }),
        &["tok-q"],
    )
    .await;
    let team = app
        .create_user_with_role("quota_team", "password", "contestant")
        .await;
    app.register_for_contest(contest, &team).await;
    let send = || async {
        app.post_with_token(
            &format!("{ROUTES}/contests/{contest}/jobs"),
            &json!({ "filename": "a.cpp", "language": "cpp", "source": "int main() {}" }),
            &team,
        )
        .await
        .status
    };
    assert_eq!(send().await, 201);
    assert_eq!(send().await, 201);
    assert_eq!(send().await, 429, "the limit holds");

    let res = app
        .get_with_token(
            &format!("{ROUTES}/admin/jobs?contest_id={contest}&sort_order=asc"),
            &admin,
        )
        .await;
    let ids: Vec<i64> = res.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|j| j["id"].as_i64().unwrap())
        .collect();

    // Staff cancel the first: one print comes back.
    let res = app
        .post_with_token(
            &format!("{ROUTES}/admin/jobs/{}/cancel", ids[0]),
            &json!({}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(send().await, 201);
    assert_eq!(send().await, 429);

    // The second fails at the printer, reported twice: one print comes back.
    let id = ids[1];
    let station = desk(&app, "tok-q");
    let claim = station.claim(id, "main").await.expect("claimed");
    for _ in 0..2 {
        let failed = json!({ "status": "failed", "error": "jam" });
        assert_eq!(station.report(id, &claim, failed).await, 200);
    }
    // Canceling the failed job gives nothing more.
    let res = app
        .post_with_token(
            &format!("{ROUTES}/admin/jobs/{id}/cancel"),
            &json!({}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(send().await, 201);
    assert_eq!(send().await, 429, "each job gave its print back once");
}
