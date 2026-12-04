use serde_json::json;

use crate::common::E2eTestApp;

const ROUTES: &str = "/api/v1/p/print/api/plugins/print";

/// The staff queue spans every contest, so each job names its contest and the
/// contest filter offers exactly the contests that have jobs, by title. Each
/// job lists the moves staff may make on it now.
#[tokio::test(flavor = "multi_thread")]
async fn the_staff_queue_names_each_jobs_contest_and_filters_by_it() {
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
        .get_with_token(&format!("{ROUTES}/admin/contests"), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body["data"],
        json!([
            { "id": south, "title": "South Cup" },
            { "id": north, "title": "North Cup" },
        ])
    );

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
