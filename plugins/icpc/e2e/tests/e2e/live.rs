//! A contest board's pages hear of each result live (`announce_board`).

use std::time::Duration;

use serde_json::{Value, json};

use crate::common::E2eTestApp;

/// The topics of the `change` events on `response`, until `topic` arrives.
async fn hear(response: &mut reqwest::Response, topic: &str) -> Vec<String> {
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
                heard.push(heard_topic.clone());
                if heard_topic == topic {
                    return;
                }
            }
            let chunk = response.chunk().await.unwrap().expect("the stream is open");
            buffer.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{topic} is heard; heard only {heard:?}"));
    heard
}

/// Every contestant's page hears that the board changed once a result is
/// in, after its author hears of the result itself.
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
        let by_author = hear(&mut author, &board).await;
        assert!(
            by_author.contains(&"submission".to_string()),
            "{by_author:?}"
        );
        // Someone else's result: the watcher hears of the board, never of
        // the submission.
        let by_other = hear(&mut other, &board).await;
        assert_eq!(by_other, vec![board.clone()]);
    }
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
