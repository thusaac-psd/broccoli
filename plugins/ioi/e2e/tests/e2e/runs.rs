//! The run feed an overlay reads on air: the contest's latest runs, each
//! with a score only where the scoreboard the same viewer reads shows it.

use std::time::Duration;

use chrono::Utc;
use common::{SubmissionStatus, Verdict};
use sea_orm::{ActiveModelTrait, EntityTrait, Set};
use serde_json::{Value, json};

use crate::common::{CPP_SUM, E2eTestApp, TestResponse};
use crate::ioi::{seed_ioi_submission, set_ioi_contest_config};

const IOI: &str = "/api/v1/p/ioi/api/plugins/ioi/contests";

/// What a broadcast key reads of `path`, with no token beside it.
async fn read_on_air(app: &E2eTestApp, key: &str, path: &str) -> TestResponse {
    let res = app
        .client
        .get(format!("{}{path}", app.base_url))
        .header("X-Broadcast-Key", key)
        .send()
        .await
        .expect("GET with a broadcast key");
    TestResponse::from_response(res).await
}

async fn broadcast_key(app: &E2eTestApp, contest_id: i32, admin: &str) -> String {
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest_id}/broadcast-keys"),
            &json!({ "label": "OBS" }),
            admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    res.body["key"].as_str().unwrap().to_string()
}

/// Each run of a feed as `(username, label, result, score)`, latest first.
fn feed(body: &Value) -> Vec<(String, String, String, Value)> {
    body["runs"]
        .as_array()
        .unwrap_or_else(|| panic!("a run feed: {body}"))
        .iter()
        .map(|run| {
            (
                run["username"].as_str().unwrap().to_owned(),
                run["label"].as_str().unwrap().to_owned(),
                run["result"].as_str().unwrap().to_owned(),
                run.get("score").cloned().unwrap_or(Value::Null),
            )
        })
        .collect()
}

/// A contest with contestants `{prefix}_ana` and `{prefix}_ben`, one problem
/// `A`, and the IOI rules `config`, its scoring by the best submission. Ana
/// scored 40, then 70, then 30; Ben's run is still being judged. Returns the
/// contest and Ana's token.
async fn contest_with_runs(
    app: &E2eTestApp,
    admin: &str,
    prefix: &str,
    config: Value,
) -> (i32, String) {
    let ana_token = app
        .create_authenticated_user(&format!("{prefix}_ana"), "password")
        .await;
    let ben = app
        .create_authenticated_user(&format!("{prefix}_ben"), "password")
        .await;
    let problem_id = app.create_problem(admin, &format!("{prefix} A")).await;
    let contest_id = app
        .create_typed_contest(admin, &format!("{prefix} contest"), "ioi", true, true)
        .await;
    let mut config = config;
    config["scoring_mode"] = json!("max_submission");
    set_ioi_contest_config(app, contest_id, admin, config).await;
    app.add_problem_to_contest_with_label(contest_id, problem_id, "A", admin)
        .await;
    app.register_for_contest(contest_id, &ana_token).await;
    app.register_for_contest(contest_id, &ben).await;
    let ana = format!("{prefix}_ana");
    for score in [40.0, 70.0, 30.0] {
        let verdict = if score >= 70.0 {
            Verdict::Accepted
        } else {
            Verdict::WrongAnswer
        };
        seed_ioi_submission(
            app,
            &ana,
            problem_id,
            contest_id,
            SubmissionStatus::Judged,
            verdict,
            score,
        )
        .await;
    }
    seed_ioi_submission(
        app,
        &format!("{prefix}_ben"),
        problem_id,
        contest_id,
        SubmissionStatus::Running,
        Verdict::Accepted,
        100.0,
    )
    .await;
    (contest_id, ana_token)
}

/// The feed with every score the board shows: Ben pending, and each of
/// Ana's runs at the problem's board score once it counted, so her 30 after
/// a 70 shows 70, never its own 30.
fn scored_feed(prefix: &str) -> Vec<(String, String, String, Value)> {
    let s = |v: &str| v.to_owned();
    let ana = format!("{prefix}_ana");
    vec![
        (format!("{prefix}_ben"), s("A"), s("pending"), Value::Null),
        (ana.clone(), s("A"), s("scored"), json!(70.0)),
        (ana.clone(), s("A"), s("scored"), json!(70.0)),
        (ana, s("A"), s("scored"), json!(40.0)),
    ]
}

/// Nothing on air shows a score the IOI board hides from the same viewer.
/// A board shown only to organizers during the contest shows no feed on
/// air or to a contestant; one shown to every viewer at a feedback level
/// that shows no problem's score lists the runs without a score; once the
/// contest ends every score shows, as the board's. Organizers read every
/// score throughout. No run shows its own score, only its problem's on the
/// board, which a run below the best leaves as it was.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_on_air_shows_a_score_the_board_hides() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_air_admin", "password", "admin")
        .await;

    // Shown to organizers only, during the contest.
    let (hidden, ana) = contest_with_runs(
        &app,
        &admin,
        "air_hidden",
        json!({ "scoreboard_visibility": "admins_only" }),
    )
    .await;
    let key = broadcast_key(&app, hidden, &admin).await;
    let runs = format!("{IOI}/{hidden}/runs");
    let res = read_on_air(&app, &key, &runs).await;
    assert_eq!(res.status, 403, "{}", res.text);
    assert_eq!(res.body["code"], "ioi.RUNS_HIDDEN", "{}", res.text);
    assert!(res.body.get("runs").is_none(), "{}", res.text);
    let res = app.get_with_token(&runs, &ana).await;
    assert_eq!(res.status, 403, "{}", res.text);
    assert_eq!(res.body["code"], "ioi.RUNS_HIDDEN", "{}", res.text);
    let res = app.get_without_token(&runs).await;
    assert_ne!(res.status, 200, "{}", res.text);
    let res = app.get_with_token(&runs, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["scores_shown"], true, "{}", res.text);
    assert_eq!(feed(&res.body), scored_feed("air_hidden"), "{}", res.text);
    assert!(res.body["runs"][0]["id"].is_number(), "{}", res.text);
    assert!(
        res.body["runs"][0]["elapsed_seconds"].is_number(),
        "{}",
        res.text
    );

    // Shown to every viewer, at levels whose board shows no problem score.
    for level in ["total_only", "none"] {
        let prefix = format!("air_{level}");
        let (contest, ana) = contest_with_runs(
            &app,
            &admin,
            &prefix,
            json!({
                "scoreboard_visibility": "all_contest_viewers",
                "feedback_level": level,
            }),
        )
        .await;
        let board = app
            .get_with_token(&format!("{IOI}/{contest}/scoreboard"), &ana)
            .await;
        assert_eq!(board.status, 200, "{}", board.text);
        for row in board.body["rankings"].as_array().unwrap() {
            assert!(row.get("problems").is_none(), "{level}: {}", board.text);
        }
        let key = broadcast_key(&app, contest, &admin).await;
        let res = read_on_air(&app, &key, &format!("{IOI}/{contest}/runs")).await;
        assert_eq!(res.status, 200, "{level}: {}", res.text);
        assert_eq!(res.body["scores_shown"], false, "{level}: {}", res.text);
        let shown: Vec<_> = scored_feed(&prefix)
            .into_iter()
            .map(|(who, label, result, _)| (who, label, result, Value::Null))
            .collect();
        assert_eq!(feed(&res.body), shown, "{level}: {}", res.text);
        let res = app
            .get_with_token(&format!("{IOI}/{contest}/runs"), &admin)
            .await;
        assert_eq!(
            feed(&res.body),
            scored_feed(&prefix),
            "{level}: {}",
            res.text
        );
    }

    // Shown to every viewer with every score: on air as on the board.
    let (open, ana) = contest_with_runs(
        &app,
        &admin,
        "air_open",
        json!({ "scoreboard_visibility": "all_contest_viewers" }),
    )
    .await;
    let key = broadcast_key(&app, open, &admin).await;
    let res = read_on_air(&app, &key, &format!("{IOI}/{open}/runs")).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(feed(&res.body), scored_feed("air_open"), "{}", res.text);
    let board = app
        .get_with_token(&format!("{IOI}/{open}/scoreboard"), &ana)
        .await;
    let row = board.body["rankings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["username"] == "air_open_ana")
        .cloned()
        .unwrap();
    assert_eq!(row["problems"][0]["score"], json!(70.0), "{}", board.text);

    // Shown to organizers only and at no feedback, until the contest ends.
    let (ended, _) = contest_with_runs(
        &app,
        &admin,
        "air_ended",
        json!({ "scoreboard_visibility": "admins_only", "feedback_level": "none" }),
    )
    .await;
    let now = Utc::now();
    let mut row: server::entity::contest::ActiveModel =
        server::entity::contest::Entity::find_by_id(ended)
            .one(&app.db)
            .await
            .expect("query contest")
            .expect("contest exists")
            .into();
    row.start_time = Set(now - chrono::Duration::hours(2));
    row.end_time = Set(now - chrono::Duration::minutes(1));
    row.update(&app.db).await.expect("end the contest");
    let key = broadcast_key(&app, ended, &admin).await;
    let res = read_on_air(&app, &key, &format!("{IOI}/{ended}/runs")).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["phase"], "after", "{}", res.text);
    assert_eq!(feed(&res.body), scored_feed("air_ended"), "{}", res.text);
}

/// The topics of the `change` events on `response`, until `topic` arrives.
async fn hear(response: &mut reqwest::Response, topic: &str) {
    let mut buffer = String::new();
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            while let Some(end) = buffer.find("\n\n") {
                let block: String = buffer.drain(..end + 2).collect();
                if !block.lines().any(|l| l == "event: change") {
                    continue;
                }
                let Some(data) = block.lines().find_map(|l| l.strip_prefix("data: ")) else {
                    continue;
                };
                let data: Value = serde_json::from_str(data).unwrap();
                if data["topic"] == topic {
                    return;
                }
            }
            let chunk = response.chunk().await.unwrap().expect("the stream is open");
            buffer.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{topic} is heard"));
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

/// A submission reaches an overlay's stream as it arrives, before it is
/// judged: the overlay hears the board changed and reads the new run,
/// pending, at once, though the feed is a shared answer kept two seconds.
#[tokio::test(flavor = "multi_thread")]
async fn a_submission_is_heard_on_air_before_it_is_judged() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_live_admin", "password", "admin")
        .await;
    let team = app
        .create_authenticated_user("ioi_live_team", "password")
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
    // A scored test case (IOI leaves samples out of the score), so judging
    // needs the worker, which holds it.
    let problem = app.create_problem(&admin, "IOI On Air").await;
    app.create_test_case_with(problem, "5\n1 2 3 4 5", "15\n", 100, false, &admin)
        .await;
    let contest = app
        .create_typed_contest(&admin, "IOI On Air", "ioi", true, true)
        .await;
    set_ioi_contest_config(
        &app,
        contest,
        &admin,
        json!({ "scoreboard_visibility": "all_contest_viewers" }),
    )
    .await;
    app.add_problem_to_contest(contest, problem, &admin).await;
    app.register_for_contest(contest, &team).await;
    let key = broadcast_key(&app, contest, &admin).await;
    let runs = format!("{IOI}/{contest}/runs");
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

    // The copy kept for the next two seconds: nothing yet.
    let read_at = std::time::Instant::now();
    let res = read_on_air(&app, &key, &runs).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["runs"], json!([]), "{}", res.text);

    app.pause_worker();
    app.create_contest_submission(contest, problem, &team, "cpp", CPP_SUM)
        .await;
    hear(&mut stream, "ioi.board").await;
    let res = read_on_air(&app, &key, &runs).await;
    assert!(
        read_at.elapsed() < Duration::from_secs(2),
        "read again within the copy's two seconds, else this shows nothing: {:?}",
        read_at.elapsed()
    );
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body["runs"][0]["username"], "ioi_live_team",
        "{}",
        res.text
    );
    assert_eq!(res.body["runs"][0]["result"], "pending", "{}", res.text);
    assert!(res.body["runs"][0].get("score").is_none(), "{}", res.text);
    app.resume_worker();
}
