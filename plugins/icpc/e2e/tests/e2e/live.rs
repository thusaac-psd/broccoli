//! A contest board's pages hear of each result live (`announce_board`).

use std::time::Duration;

use serde_json::{Value, json};

use crate::common::E2eTestApp;

/// The topics of the `change` events on `response`, until every one of
/// `topics` has arrived, in whatever order.
async fn hear(response: &mut reqwest::Response, topics: &[&str]) -> Vec<String> {
    let mut heard = Vec::new();
    let mut buffer = String::new();
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            while let Some(end) = buffer.find("\n\n") {
                let block: String = buffer.drain(..end + 2).collect();
                let Some(data) = block.lines().find_map(|l| l.strip_prefix("data: ")) else {
                    continue;
                };
                if !block.lines().any(|l| l == "event: change") {
                    continue;
                }
                let data: Value = serde_json::from_str(data).unwrap();
                let heard_topic = data["topic"].as_str().unwrap().to_string();
                heard.push(heard_topic);
                if topics.iter().all(|t| heard.iter().any(|h| h == t)) {
                    return;
                }
            }
            let chunk = response.chunk().await.unwrap().expect("the stream is open");
            buffer.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{topics:?} are heard; heard only {heard:?}"));
    heard
}

/// Every contestant's page hears that the board changed once a result is
/// in, and its author also hears of the result itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_result_tells_every_page_of_the_contest_that_its_board_changed() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("live_admin", "pass1234", "admin")
        .await;
    let watcher = app
        .create_authenticated_user("live_watcher", "pass1234")
        .await;
    let res = app
        .put_with_token(
            "/api/v1/admin/settings/live-updates",
            &json!({ "on": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    app.live_updates_serving().await;

    for contest_type in ["icpc", "ioi"] {
        // No test cases: the contest plugin ends each submission at once.
        let problem = app.create_problem(&admin, "Live").await;
        let contest = app
            .create_typed_contest(&admin, "Live", contest_type, true, true)
            .await;
        app.add_problem_to_contest(contest, problem, &admin).await;
        let open = |token: &str| {
            app.client
                .get(format!("{}/api/v1/contests/{contest}/events", app.base_url))
                .bearer_auth(token)
                .header("Accept", "text/event-stream")
                .send()
        };
        let mut author = open(&admin).await.unwrap();
        let mut other = open(&watcher).await.unwrap();
        assert_eq!(author.status(), 200);
        assert_eq!(other.status(), 200);
        hear_ready(&mut author).await;
        hear_ready(&mut other).await;

        app.create_contest_submission(contest, problem, &admin, "cpp", "int main( {")
            .await;
        let board = format!("{contest_type}.board");
        hear(&mut author, &[&board, "submission"]).await;
        // Someone else's result: the watcher hears of the board, never of
        // the submission.
        let by_other = hear(&mut other, &[&board]).await;
        assert_eq!(by_other, vec![board.clone()]);
    }
}

/// On air, an overlay that hears the board changed reads the change at once,
/// though the board and the run feed are shared answers kept for two
/// seconds: the event retired the copies a broadcast key read before it.
#[tokio::test(flavor = "multi_thread")]
async fn an_overlay_that_hears_the_board_changed_reads_the_change_at_once() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("air_admin", "pass1234", "admin")
        .await;
    let team = app.create_authenticated_user("air_team", "pass1234").await;
    let res = app
        .put_with_token(
            "/api/v1/admin/settings/live-updates",
            &json!({ "on": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    app.live_updates_serving().await;
    // A test case, so the try counts on the board once judged, pending
    // until then: a submission the plugin ends for want of tests is no try.
    let problem = app.create_problem(&admin, "On Air").await;
    app.create_test_case(problem, &admin).await;
    let contest = app
        .create_typed_contest(&admin, "On Air", "icpc", true, false)
        .await;
    app.add_problem_to_contest(contest, problem, &admin).await;
    app.register_for_contest(contest, &team).await;
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest}/broadcast-keys"),
            &json!({ "label": "OBS" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let key = res.body["key"].as_str().unwrap().to_string();
    let on_air = |path: String| {
        let request = app
            .client
            .get(format!("{}{path}", app.base_url))
            .header("X-Broadcast-Key", &key);
        async move {
            let res = request.send().await.unwrap();
            assert_eq!(res.status(), 200);
            res.json::<Value>().await.unwrap()
        }
    };
    let base = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest}");
    let mut stream = app
        .client
        .get(format!("{}/api/v1/contests/{contest}/events", app.base_url))
        .header("X-Broadcast-Key", &key)
        .header("Accept", "text/event-stream")
        .send()
        .await
        .unwrap();
    assert_eq!(stream.status(), 200);
    hear_ready(&mut stream).await;

    // The copies kept for the next two seconds: nothing yet.
    let read_at = std::time::Instant::now();
    let board = on_air(format!("{base}/standings")).await;
    assert!(board["rows"][0]["problems"]["A"].is_null(), "{board}");
    let runs = on_air(format!("{base}/runs")).await;
    assert_eq!(runs["runs"], json!([]), "{runs}");

    app.create_contest_submission(contest, problem, &team, "cpp", "int main() {}")
        .await;
    hear(&mut stream, &["icpc.board"]).await;
    let board = on_air(format!("{base}/standings")).await;
    let runs = on_air(format!("{base}/runs")).await;
    assert!(
        read_at.elapsed() < Duration::from_secs(2),
        "read again within the copies' two seconds, else this shows nothing: {:?}",
        read_at.elapsed()
    );
    assert!(!board["rows"][0]["problems"]["A"].is_null(), "{board}");
    assert_eq!(runs["runs"][0]["username"], "air_team", "{runs}");
}

async fn hear_ready(response: &mut reqwest::Response) {
    let mut text = String::new();
    tokio::time::timeout(Duration::from_secs(20), async {
        while !text.contains("event: ready") {
            let chunk = response.chunk().await.unwrap().expect("the stream is open");
            text.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    })
    .await
    .expect("the stream opens with ready");
}
