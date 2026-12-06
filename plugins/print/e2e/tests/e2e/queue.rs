use serde_json::json;

use crate::common::E2eTestApp;

const ROUTES: &str = "/api/v1/p/print/api/plugins/print";

/// Each contest has its own queue: filtered by contest, it holds only that
/// contest's jobs, each naming its contest. Each job lists the moves staff may
/// make on it now.
#[tokio::test(flavor = "multi_thread")]
async fn a_contests_queue_holds_only_its_own_jobs() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("queue_admin", "password", "admin")
        .await;
    let north = app.create_contest(&admin, "North Cup", true, true).await;
    let south = app.create_contest(&admin, "South Cup", true, true).await;
    app.create_contest(&admin, "Quiet Cup", true, true).await;
    for contest in [north, south] {
        let res = app
            .put_with_token(
                &format!("/api/v1/contests/{contest}/config/print/print"),
                &json!({ "config": { "enabled": true, "allow_arbitrary": true } }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let res = app
            .post_with_token(
                &format!("{ROUTES}/contests/{contest}/jobs"),
                &json!({ "filename": "a.cpp", "language": "cpp", "source": "int main() {}" }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
    }

    let res = app
        .get_with_token(
            &format!("{ROUTES}/admin/jobs?page=1&per_page=25&contest_id={north}"),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let jobs = res.body["data"].as_array().expect("jobs");
    assert_eq!(jobs.len(), 1, "{}", res.text);
    assert_eq!(jobs[0]["contest_id"], north);
    assert_eq!(jobs[0]["contest_title"], "North Cup");
    assert_eq!(
        jobs[0]["actions"],
        json!(["cancel", "pin"]),
        "a queued job offers the moves the lifecycle allows"
    );
    assert!(jobs[0].get("lease_expired").is_none(), "{}", res.text);
}

/// A runner (`contest:assist`) works the queue as they work balloons: they see
/// and move jobs, but approving a job and reading its source stay with the
/// organizers (`contest:manage`).
#[tokio::test(flavor = "multi_thread")]
async fn a_runner_works_the_queue_but_neither_approves_nor_reads_source() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("runner_admin", "password", "admin")
        .await;
    let runner = app
        .create_user_with_permissions("queue_runner", "password", &["contest:assist"])
        .await;
    let contest = app.create_contest(&admin, "Venue Cup", true, true).await;
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest}/config/print/print"),
            &json!({ "config": { "enabled": true, "allow_arbitrary": true } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .post_with_token(
            &format!("{ROUTES}/contests/{contest}/jobs"),
            &json!({ "filename": "a.cpp", "language": "cpp", "source": "int main() {}" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);

    let res = app
        .get_with_token(
            &format!("{ROUTES}/admin/jobs?page=1&per_page=25&contest_id={contest}"),
            &runner,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let job = res.body["data"][0]["id"].as_i64().expect("job id");

    let res = app
        .get_with_token(&format!("{ROUTES}/admin/stations"), &runner)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .post_with_token(
            &format!("{ROUTES}/admin/jobs/{job}/pin"),
            &json!({}),
            &runner,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    let res = app
        .get_with_token(&format!("{ROUTES}/admin/jobs/{job}"), &runner)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app
        .post_with_token(
            &format!("{ROUTES}/admin/jobs/{job}/approve"),
            &json!({}),
            &runner,
        )
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
}
