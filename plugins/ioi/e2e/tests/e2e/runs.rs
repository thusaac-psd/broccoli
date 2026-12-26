//! The run feed an overlay reads on air: the contest's latest runs, each
//! with a score only where the scoreboard the same viewer reads shows it.

use std::time::Duration;

use chrono::Utc;
use common::{SubmissionStatus, Verdict};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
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

/// Each run of a feed as `(username, label, status, score)`, latest first.
fn feed(body: &Value) -> Vec<(String, String, String, Value)> {
    body["runs"]
        .as_array()
        .unwrap_or_else(|| panic!("a run feed: {body}"))
        .iter()
        .map(|run| {
            (
                run["username"].as_str().unwrap().to_owned(),
                run["label"].as_str().unwrap().to_owned(),
                run["status"].as_str().unwrap().to_owned(),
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
    app.create_test_case_with(problem_id, "1", "1\n", 100, false, admin)
        .await;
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
        (ana.clone(), s("A"), s("judged"), json!(70.0)),
        (ana.clone(), s("A"), s("judged"), json!(70.0)),
        (ana, s("A"), s("judged"), json!(40.0)),
    ]
}

/// Nothing on air shows a score the IOI board hides from the same viewer.
/// A board shown only to organizers during the contest shows no feed on
/// air or to a contestant; one shown to every viewer at a feedback level
/// that shows no problem's score holds every result back, each run pending
/// without a score; once the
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
    assert_eq!(res.body["held_back"], false, "{}", res.text);
    assert_eq!(feed(&res.body), scored_feed("air_hidden"), "{}", res.text);
    assert!(res.body["runs"][0]["id"].is_number(), "{}", res.text);
    assert!(
        res.body["runs"][1]["contest_seconds"].is_number(),
        "{}",
        res.text
    );
    assert_eq!(res.body["runs"][1]["accepted"], false, "{}", res.text);
    assert!(
        res.body["runs"][1]["display_name"].is_string(),
        "{}",
        res.text
    );
    assert!(res.body.get("phase").is_none(), "{}", res.text);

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
        assert_eq!(res.body["held_back"], true, "{level}: {}", res.text);
        let shown: Vec<_> = scored_feed(&prefix)
            .into_iter()
            .map(|(who, label, _, _)| (who, label, "pending".to_owned(), Value::Null))
            .collect();
        for run in res.body["runs"].as_array().unwrap() {
            assert!(run.get("accepted").is_none(), "{level}: {}", res.text);
        }
        assert_eq!(feed(&res.body), shown, "{level}: {}", res.text);
        // A page holds every score back as the feed does.
        let page = read_on_air(&app, &key, &format!("{IOI}/{contest}/runs?after=0")).await;
        assert_eq!(page.status, 200, "{level}: {}", page.text);
        assert_eq!(page.body["held_back"], true, "{level}: {}", page.text);
        for run in page.body["runs"].as_array().unwrap() {
            assert_eq!(run["status"], "pending", "{level}: {}", page.text);
            assert!(run.get("score").is_none(), "{level}: {}", page.text);
        }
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
    // One contestant's runs alone, with the same scores; a team that is no
    // user id is refused.
    let ana_id = res.body["runs"][1]["user_id"].as_i64().unwrap();
    let res = read_on_air(&app, &key, &format!("{IOI}/{open}/runs?user_id={ana_id}")).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        feed(&res.body),
        scored_feed("air_open")[1..],
        "{}",
        res.text
    );
    let res = read_on_air(&app, &key, &format!("{IOI}/{open}/runs?user_id=0")).await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "ioi.BAD_TEAM", "{}", res.text);
    // The feed paged by run id, lowest first, each run with the score it
    // shows on the latest-first feed; a page after one run holds the rest.
    let latest = read_on_air(&app, &key, &format!("{IOI}/{open}/runs")).await;
    let mut runs = latest.body["runs"].as_array().unwrap().clone();
    runs.sort_by_key(|run| run["id"].as_i64().unwrap());
    let page = read_on_air(&app, &key, &format!("{IOI}/{open}/runs?after=0")).await;
    assert_eq!(page.status, 200, "{}", page.text);
    assert_eq!(page.body["runs"], json!(runs), "{}", page.text);
    assert!(page.body.get("more").is_none(), "{}", page.text);
    let first = runs[0]["id"].as_i64().unwrap();
    let rest = read_on_air(&app, &key, &format!("{IOI}/{open}/runs?after={first}")).await;
    assert_eq!(rest.body["runs"], json!(runs[1..]), "{}", rest.text);
    let res = read_on_air(&app, &key, &format!("{IOI}/{open}/runs?after=x")).await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "ioi.BAD_CURSOR", "{}", res.text);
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
    assert_eq!(res.body["runs"][0]["status"], "pending", "{}", res.text);
    assert!(res.body["runs"][0].get("score").is_none(), "{}", res.text);
    app.resume_worker();
}

/// Checks the feed against the board `viewer` reads, both read once: for
/// each cell, the newest judged run's score in the feed is the cell's score
/// on the board, and the run is accepted exactly when the cell is full.
/// Returns each compared cell's score by `(username, label)`.
async fn feed_matches_board(
    app: &E2eTestApp,
    contest: i32,
    viewer: &str,
) -> std::collections::BTreeMap<(String, String), f64> {
    let board = app
        .get_with_token(&format!("{IOI}/{contest}/scoreboard"), viewer)
        .await;
    assert_eq!(board.status, 200, "{}", board.text);
    let feed = app
        .get_with_token(&format!("{IOI}/{contest}/runs"), viewer)
        .await;
    assert_eq!(feed.status, 200, "{}", feed.text);
    assert_eq!(feed.body["held_back"], false, "{}", feed.text);
    let runs = feed.body["runs"].as_array().unwrap();
    let mut compared = std::collections::BTreeMap::new();
    for row in board.body["rankings"].as_array().unwrap() {
        for cell in row["problems"].as_array().unwrap() {
            let Some(newest) = runs.iter().find(|run| {
                run["user_id"] == row["user_id"]
                    && run["problem_id"] == cell["problem_id"]
                    && run["status"] == "judged"
            }) else {
                continue;
            };
            let score = cell["score"].as_f64().unwrap();
            assert_eq!(
                newest["score"].as_f64(),
                Some(score),
                "{} on {}: board {}, feed {}",
                row["username"],
                newest["label"],
                board.text,
                feed.text
            );
            let full = cell["max_score"]
                .as_f64()
                .is_some_and(|max| max > 0.0 && score >= max);
            assert_eq!(newest["accepted"], full, "{}", feed.text);
            compared.insert(
                (
                    newest["username"].as_str().unwrap().to_owned(),
                    newest["label"].as_str().unwrap().to_owned(),
                ),
                score,
            );
        }
    }
    compared
}

/// A contest of `mode` with contestants `{prefix}_ana` and `{prefix}_ben`
/// and one problem `A` of two test cases, labelled `a` (40 points) and `b`
/// (60), each its own subtask. Returns the contest, the problem and Ana's
/// token.
async fn contest_of_mode(
    app: &E2eTestApp,
    admin: &str,
    prefix: &str,
    config: Value,
) -> (i32, i32, String) {
    let ana = app
        .create_authenticated_user(&format!("{prefix}_ana"), "password")
        .await;
    let ben = app
        .create_authenticated_user(&format!("{prefix}_ben"), "password")
        .await;
    let problem = app.create_problem(admin, &format!("{prefix} A")).await;
    for (label, input, output, score) in [("a", "2\n1 2", "3\n", 40), ("b", "3\n1 2 3", "6\n", 60)]
    {
        let res = app
            .post_with_token(
                &format!("/api/v1/problems/{problem}/test-cases"),
                &json!({
                    "input": input,
                    "expected_output": output,
                    "score": score,
                    "is_sample": false,
                    "label": label,
                }),
                admin,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
    }
    let contest = app
        .create_typed_contest(admin, &format!("{prefix} contest"), "ioi", true, true)
        .await;
    set_ioi_contest_config(app, contest, admin, config).await;
    app.add_problem_to_contest_with_label(contest, problem, "A", admin)
        .await;
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest}/problems/{problem}/config/ioi/task"),
            &json!({ "config": { "subtasks": [
                { "name": "S1", "max_score": 40, "test_cases": ["a"] },
                { "name": "S2", "max_score": 60, "test_cases": ["b"] },
            ]}}),
            admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    app.register_for_contest(contest, &ana).await;
    app.register_for_contest(contest, &ben).await;
    (contest, problem, ana)
}

/// A judged run of `username` scoring `score`, whose judgement stored the
/// case ratios `ratios` (test case label to ratio) as live judging does.
async fn judged_with_ratios(
    app: &E2eTestApp,
    username: &str,
    problem: i32,
    contest: i32,
    score: f64,
    ratios: &[(&str, f64)],
) -> i32 {
    use sea_orm::ConnectionTrait;
    let sub = seed_ioi_submission(
        app,
        username,
        problem,
        contest,
        SubmissionStatus::Judged,
        Verdict::WrongAnswer,
        score,
    )
    .await;
    let mut by_id = serde_json::Map::new();
    for (label, ratio) in ratios {
        let case = server::entity::test_case::Entity::find()
            .filter(server::entity::test_case::Column::ProblemId.eq(problem))
            .filter(server::entity::test_case::Column::Label.eq(*label))
            .one(&app.db)
            .await
            .expect("query test case")
            .expect("the test case exists");
        by_id.insert(case.id.to_string(), json!(ratio));
    }
    let judgement = server::entity::submission_judgement::Entity::find()
        .filter(server::entity::submission_judgement::Column::SubmissionId.eq(sub))
        .one(&app.db)
        .await
        .expect("query judgement")
        .expect("the judgement exists");
    let subtasks = json!([
        { "name": "S1", "scoring_method": "group_min", "score": 0.0, "max_score": 40.0, "gated": false },
        { "name": "S2", "scoring_method": "group_min", "score": 0.0, "max_score": 60.0, "gated": false },
    ]);
    app.db
        .execute_raw(sea_orm::Statement::from_sql_and_values(
            sea_orm::DatabaseBackend::Postgres,
            "INSERT INTO plugin_ioi.case_ratio (judgement_id, judge_epoch, ratios, subtasks) \
             VALUES ($1, 1, $2, $3)",
            [
                judgement.id.into(),
                Value::Object(by_id).into(),
                subtasks.into(),
            ],
        ))
        .await
        .expect("store the case ratios");
    sub
}

/// Best submission: each cell's newest judged run shows the board's cell,
/// a lower run after a higher one included.
#[tokio::test(flavor = "multi_thread")]
async fn the_feed_scores_a_cell_as_the_board_under_the_best_submission() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_max_admin", "password", "admin")
        .await;
    let (contest, problem, _) = contest_of_mode(
        &app,
        &admin,
        "ioi_max",
        json!({ "scoring_mode": "max_submission" }),
    )
    .await;
    for (who, score, ratios) in [
        ("ioi_max_ana", 40.0, [("a", 1.0), ("b", 0.0)]),
        ("ioi_max_ana", 100.0, [("a", 1.0), ("b", 1.0)]),
        ("ioi_max_ana", 60.0, [("a", 0.0), ("b", 1.0)]),
        ("ioi_max_ben", 60.0, [("a", 0.0), ("b", 1.0)]),
    ] {
        judged_with_ratios(&app, who, problem, contest, score, &ratios).await;
    }
    let compared = feed_matches_board(&app, contest, &admin).await;
    assert_eq!(
        compared.into_values().collect::<Vec<_>>(),
        vec![100.0, 60.0]
    );
}

/// Sum of best subtasks: a cell adds each subtask's best over every run
/// whose judgement stored its ratios, so two partial runs make a full cell;
/// a run whose judgement stored none moves nothing.
#[tokio::test(flavor = "multi_thread")]
async fn the_feed_scores_a_cell_as_the_board_under_the_sum_of_best_subtasks() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_sum_admin", "password", "admin")
        .await;
    let (contest, problem, _) = contest_of_mode(
        &app,
        &admin,
        "ioi_sum",
        json!({ "scoring_mode": "sum_best_subtask" }),
    )
    .await;
    for (who, ratios) in [
        ("ioi_sum_ana", [("a", 1.0), ("b", 0.0)]),
        ("ioi_sum_ana", [("a", 0.0), ("b", 1.0)]),
        ("ioi_sum_ben", [("a", 1.0), ("b", 0.0)]),
    ] {
        judged_with_ratios(&app, who, problem, contest, 0.0, &ratios).await;
    }
    // Judged, with no ratios stored: the board reads no row of it.
    seed_ioi_submission(
        &app,
        "ioi_sum_ben",
        problem,
        contest,
        SubmissionStatus::Judged,
        Verdict::Accepted,
        100.0,
    )
    .await;
    let compared = feed_matches_board(&app, contest, &admin).await;
    assert_eq!(
        compared,
        [
            (("ioi_sum_ana".to_owned(), "A".to_owned()), 100.0),
            (("ioi_sum_ben".to_owned(), "A".to_owned()), 40.0),
        ]
        .into(),
    );
}

/// Best tokened or last: a token holds a cell up above a lower last run,
/// and a rejudge of the last run moves the cell in the feed as on the
/// board.
#[tokio::test(flavor = "multi_thread")]
async fn the_feed_scores_a_cell_as_the_board_under_best_tokened_or_last_with_a_token_and_a_rejudge()
{
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_tok_admin", "password", "admin")
        .await;
    let (contest, problem, ana) = contest_of_mode(
        &app,
        &admin,
        "ioi_tok",
        json!({
            "scoring_mode": "best_tokened_or_last",
            "tokens": { "mode": "fixed_budget", "initial": 2 },
        }),
    )
    .await;
    let tokened = judged_with_ratios(
        &app,
        "ioi_tok_ana",
        problem,
        contest,
        40.0,
        &[("a", 1.0), ("b", 0.0)],
    )
    .await;
    let last = judged_with_ratios(&app, "ioi_tok_ana", problem, contest, 0.0, &[]).await;
    for score in [100.0, 60.0] {
        judged_with_ratios(&app, "ioi_tok_ben", problem, contest, score, &[]).await;
    }
    let res = app
        .post_with_token(
            &format!("{IOI}/{contest}/submissions/{tokened}/token"),
            &json!({}),
            &ana,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    // Ana's last run is judged again: a correct program, so it scores full.
    let res = app
        .post_with_token(
            &format!("/api/v1/submissions/{last}/rejudge"),
            &json!({ "apply_immediately": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let judged = app.wait_for_rejudge_applied(last, &admin, 60).await;
    assert_eq!(judged.body["status"], "Judged", "{}", judged.text);
    app.judging_idle().await;

    let compared = feed_matches_board(&app, contest, &admin).await;
    assert_eq!(
        compared,
        [
            (("ioi_tok_ana".to_owned(), "A".to_owned()), 100.0),
            (("ioi_tok_ben".to_owned(), "A".to_owned()), 60.0),
        ]
        .into(),
    );
}

/// Best tokened or last, before the rejudge: the token holds Ana's cell at
/// her tokened 40 above her last run's 0.
#[tokio::test(flavor = "multi_thread")]
async fn a_token_holds_a_cell_above_the_last_run_in_the_feed_as_on_the_board() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_held_admin", "password", "admin")
        .await;
    let (contest, problem, ana) = contest_of_mode(
        &app,
        &admin,
        "ioi_held",
        json!({
            "scoring_mode": "best_tokened_or_last",
            "tokens": { "mode": "fixed_budget", "initial": 2 },
        }),
    )
    .await;
    let tokened = judged_with_ratios(
        &app,
        "ioi_held_ana",
        problem,
        contest,
        40.0,
        &[("a", 1.0), ("b", 0.0)],
    )
    .await;
    judged_with_ratios(&app, "ioi_held_ana", problem, contest, 0.0, &[]).await;
    let res = app
        .post_with_token(
            &format!("{IOI}/{contest}/submissions/{tokened}/token"),
            &json!({}),
            &ana,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let compared = feed_matches_board(&app, contest, &admin).await;
    assert_eq!(
        compared,
        [(("ioi_held_ana".to_owned(), "A".to_owned()), 40.0)].into(),
    );
}

/// A row of a board feed as `(username, rank, score, cells)`, each cell
/// `(status, score)`.
type BoardRowSeen = (String, Value, Value, Vec<(String, Value)>);

/// Each row of a board feed.
fn board_rows(body: &Value) -> Vec<BoardRowSeen> {
    body["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("a board feed: {body}"))
        .iter()
        .map(|row| {
            (
                row["username"].as_str().unwrap().to_owned(),
                row.get("rank").cloned().unwrap_or(Value::Null),
                row.get("score").cloned().unwrap_or(Value::Null),
                row["cells"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|cell| {
                        (
                            cell["status"].as_str().unwrap().to_owned(),
                            cell.get("score").cloned().unwrap_or(Value::Null),
                        )
                    })
                    .collect(),
            )
        })
        .collect()
}

/// The board an overlay reads on air is the scoreboard the same viewer
/// reads, in the contest-neutral shape: every row with its rank, total and a
/// partial cell where the board shows every score; hidden problem results
/// where it shows only totals; and no rows at all while it is shown to organizers
/// only. An IOI board never holds results back for a reveal.
#[tokio::test(flavor = "multi_thread")]
async fn the_board_on_air_is_the_scoreboard_the_key_may_read() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("board_admin", "password", "admin")
        .await;
    let s = |v: &str| v.to_owned();

    let (open, _) = contest_with_runs(
        &app,
        &admin,
        "board_open",
        json!({ "scoreboard_visibility": "all_contest_viewers" }),
    )
    .await;
    // The roster's team details reach the board's rows.
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{open}/participants/seats"),
            &json!({ "seats": [{
                "username": "board_open_ana", "members": ["Ann", "Bo"],
                "organization": "Tsinghua University", "short_name": "THU",
            }] }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let roster = app
        .get_with_token(&format!("/api/v1/contests/{open}/participants"), &admin)
        .await;
    let ana_id = roster
        .body
        .as_array()
        .expect("participants")
        .iter()
        .find(|p| p["username"] == "board_open_ana")
        .and_then(|p| p["user_id"].as_i64())
        .expect("ana enrolled") as i32;
    let res = app
        .set_team_image(
            open,
            "photo",
            &[ana_id],
            &test_support::pictures::jpeg(1280, 960, "ann-and-bo"),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let photo = res.body["hash"].as_str().expect("hash").to_string();
    let key = broadcast_key(&app, open, &admin).await;
    let res = read_on_air(&app, &key, &format!("{IOI}/{open}/board")).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let ana = &res.body["rows"][0];
    assert_eq!(ana["username"], "board_open_ana", "{}", res.text);
    assert_eq!(ana["members"], json!(["Ann", "Bo"]), "{}", res.text);
    assert_eq!(ana["organization"], "Tsinghua University", "{}", res.text);
    assert_eq!(ana["short_name"], "THU", "{}", res.text);
    assert_eq!(ana["photo_hash"], photo, "{}", res.text);
    // The key that reads the board reads the photo it names.
    let image = read_on_air(
        &app,
        &key,
        &format!("/api/v1/contests/{open}/team-images/{photo}"),
    )
    .await;
    assert_eq!(image.status, 200, "{}", image.text);
    assert!(
        res.body["rows"][1].get("organization").is_none(),
        "{}",
        res.text
    );
    assert_eq!(res.body["held_back"], false, "{}", res.text);
    assert!(res.body.get("holds_from_seconds").is_none(), "{}", res.text);
    assert_eq!(res.body["full"], true, "{}", res.text);
    assert!(
        res.body.get("problem_results_hidden").is_none(),
        "{}",
        res.text
    );
    assert_eq!(res.body["problems"][0]["label"], "A", "{}", res.text);
    assert_eq!(res.body["problems"][0]["max_score"], 100.0, "{}", res.text);
    assert_eq!(
        board_rows(&res.body),
        vec![
            (
                s("board_open_ana"),
                json!(1),
                json!(70.0),
                vec![(s("partial"), json!(70.0))]
            ),
            (
                s("board_open_ben"),
                json!(2),
                json!(0.0),
                vec![(s("untried"), Value::Null)]
            ),
        ],
        "{}",
        res.text
    );

    let (totals, _) = contest_with_runs(
        &app,
        &admin,
        "board_totals",
        json!({
            "scoreboard_visibility": "all_contest_viewers",
            "feedback_level": "total_only",
        }),
    )
    .await;
    let key = broadcast_key(&app, totals, &admin).await;
    let res = read_on_air(&app, &key, &format!("{IOI}/{totals}/board")).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["problem_results_hidden"], true, "{}", res.text);
    for (who, _, _, cells) in board_rows(&res.body) {
        assert_eq!(
            cells,
            vec![(s("untried"), Value::Null)],
            "{who}: {}",
            res.text
        );
    }

    let (hidden, _) = contest_with_runs(
        &app,
        &admin,
        "board_hidden",
        json!({ "scoreboard_visibility": "admins_only" }),
    )
    .await;
    let key = broadcast_key(&app, hidden, &admin).await;
    let res = read_on_air(&app, &key, &format!("{IOI}/{hidden}/board")).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["full"], false, "{}", res.text);
    assert_eq!(res.body["rows"], json!([]), "{}", res.text);
}

/// A problem a contestant never opened is untried, on air and on the
/// scoreboard, under every scoring mode, while one they failed is rejected:
/// an overlay counts only the teams that tried a problem.
#[tokio::test(flavor = "multi_thread")]
async fn a_problem_nobody_opened_is_untried_under_every_scoring_mode() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("untried_admin", "password", "admin")
        .await;
    for (mode, tokens) in [
        ("max_submission", "none"),
        ("sum_best_subtask", "none"),
        ("best_tokened_or_last", "fixed_budget"),
    ] {
        let prefix = format!("untried_{mode}");
        let (contest, problem, _) = contest_of_mode(
            &app,
            &admin,
            &prefix,
            json!({
                "scoring_mode": mode,
                "scoreboard_visibility": "all_contest_viewers",
                "tokens": { "mode": tokens },
            }),
        )
        .await;
        judged_with_ratios(
            &app,
            &format!("{prefix}_ana"),
            problem,
            contest,
            0.0,
            &[("a", 0.0), ("b", 0.0)],
        )
        .await;

        let key = broadcast_key(&app, contest, &admin).await;
        let board = read_on_air(&app, &key, &format!("{IOI}/{contest}/board")).await;
        assert_eq!(board.status, 200, "{mode}: {}", board.text);
        let on_air: Vec<_> = board_rows(&board.body)
            .into_iter()
            .map(|(who, _, _, cells)| (who, cells))
            .collect();
        assert_eq!(
            on_air,
            vec![
                (
                    format!("{prefix}_ana"),
                    vec![("rejected".to_owned(), json!(0.0))]
                ),
                (
                    format!("{prefix}_ben"),
                    vec![("untried".to_owned(), Value::Null)]
                ),
            ],
            "{mode}: {}",
            board.text
        );

        let page = app
            .get_with_token(&format!("{IOI}/{contest}/scoreboard"), &admin)
            .await;
        assert_eq!(page.status, 200, "{mode}: {}", page.text);
        let tried: Vec<_> = page.body["rankings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["problems"][0]["tried"].clone())
            .collect();
        assert_eq!(
            tried,
            vec![json!(true), json!(false)],
            "{mode}: {}",
            page.text
        );
    }
}

/// While the contest runs, another contestant's submission and its subtask
/// scores show together, and only where the open board shows each problem's
/// score: a board of totals alone would otherwise be rebuilt from them.
#[tokio::test(flavor = "multi_thread")]
async fn a_peers_submission_shows_its_scores_only_where_the_board_does() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("peer_admin", "password", "admin")
        .await;
    for (level, shown) in [
        ("full", true),
        ("subtask_scores", true),
        ("total_only", false),
    ] {
        let prefix = format!("peer_{level}");
        let (contest, problem, peer) = contest_of_mode(
            &app,
            &admin,
            &prefix,
            json!({
                "feedback_level": level,
                "scoreboard_visibility": "all_contest_viewers",
            }),
        )
        .await;
        let sub = judged_with_ratios(
            &app,
            &format!("{prefix}_ben"),
            problem,
            contest,
            40.0,
            &[("a", 1.0), ("b", 0.0)],
        )
        .await;

        let detail = app
            .get_with_token(&format!("/api/v1/submissions/{sub}"), &peer)
            .await;
        assert_eq!(detail.status, 200, "{level}: {}", detail.text);
        let list = app
            .get_with_token(&format!("/api/v1/contests/{contest}/submissions"), &peer)
            .await;
        assert_eq!(list.status, 200, "{level}: {}", list.text);
        let listed = &list.body["data"][0];
        assert_eq!(listed["id"], json!(sub), "{level}: {}", list.text);
        for row in [&detail.body, listed] {
            assert_eq!(row["withheld"].is_null(), shown, "{level}: {row}");
        }
        assert_eq!(listed["score"].is_null(), !shown, "{level}: {}", list.text);

        let scores = app
            .get_with_token(
                &format!("{IOI}/{contest}/submissions/{sub}/subtask-scores"),
                &peer,
            )
            .await;
        if shown {
            assert_eq!(scores.status, 200, "{level}: {}", scores.text);
            assert_eq!(scores.body["max_score"], 100.0, "{}", scores.text);
            assert!(scores.body["subtasks"].is_array(), "{}", scores.text);
        } else {
            assert_eq!(scores.status, 403, "{level}: {}", scores.text);
            assert_eq!(
                scores.body["code"], "ioi.NOT_YOUR_SUBMISSION",
                "{}",
                scores.text
            );
        }
    }
}
