//! Pausing a running contest: the admin API, its audit record, the submit
//! gate and the contest's clock as the contest read reports it.

use crate::common::{TestApp, routes};
use chrono::{DateTime, Duration, Utc};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;
use server::entity::{contest, contest_pause, user};

fn submission_body() -> serde_json::Value {
    json!({
        "files": [{"filename": "main.cpp", "content": "int main() {}"}],
        "language": "cpp",
    })
}

fn code_run_body() -> serde_json::Value {
    json!({
        "files": [{"filename": "main.cpp", "content": "int main() {}"}],
        "language": "cpp",
        "custom_test_cases": [{"input": "1", "expected_output": "1"}],
    })
}

fn at_ms(ms: i64) -> DateTime<Utc> {
    DateTime::from_timestamp_millis(ms).expect("valid instant")
}

/// A public contest with one problem and one registered contestant,
/// scheduled `[start_ms, end_ms)` on the platform clock.
struct Setup {
    admin: String,
    contestant: String,
    contest_id: i32,
    problem_id: i32,
}

async fn setup(app: &TestApp, start_ms: i64, end_ms: i64) -> Setup {
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let contestant = app.create_authenticated_user("team1", "pass1234").await;
    let problem_id = app.create_problem(&admin, "Pause Problem").await;
    let created = app
        .post_with_token(
            routes::CONTESTS,
            &json!({
                "title": "Paused",
                "description": "A contest that pauses.",
                "activate_time": "2020-01-01T00:00:00Z",
                "start_time": at_ms(start_ms).to_rfc3339(),
                "end_time": at_ms(end_ms).to_rfc3339(),
                "is_public": true,
                "contest_type": "standard",
            }),
            &admin,
        )
        .await;
    assert_eq!(created.status, 201, "{}", created.text);
    let contest_id = created.id();
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant).await;
    Setup {
        admin,
        contestant,
        contest_id,
        problem_id,
    }
}

fn pause_path(contest_id: i32, action: &str) -> String {
    format!("{}/{contest_id}/{action}", routes::CONTESTS)
}

async fn record_pause(app: &TestApp, contest_id: i32, from_ms: i64, until_ms: Option<i64>) {
    contest_pause::ActiveModel {
        contest_id: Set(contest_id),
        started_at: Set(at_ms(from_ms)),
        ended_at: Set(until_ms.map(at_ms)),
        paused_by: Set(None),
        resumed_by: Set(None),
        reason: Set(String::new()),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("record a pause");
}

const MIN: i64 = 60_000;

#[tokio::test]
async fn a_contestant_cannot_pause_resume_or_read_the_pauses() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app, now - 60 * MIN, now + 60 * MIN).await;
    for action in ["pause", "resume"] {
        let res = app
            .post_with_token(&pause_path(s.contest_id, action), &json!({}), &s.contestant)
            .await;
        assert_eq!(res.status, 403, "{action}: {}", res.text);
    }
    let res = app
        .get_with_token(&pause_path(s.contest_id, "pauses"), &s.contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
}

#[tokio::test]
async fn a_pause_blocks_submissions_moves_the_end_and_is_recorded() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let end_ms = now + 60 * MIN;
    let s = setup(&app, now - 60 * MIN, end_ms).await;
    let submit = routes::contest_problem_submissions(s.contest_id, s.problem_id);
    let run = routes::contest_problem_code_runs(s.contest_id, s.problem_id);

    let paused = app
        .post_with_token(
            &pause_path(s.contest_id, "pause"),
            &json!({"reason": "Judging outage"}),
            &s.admin,
        )
        .await;
    assert_eq!(paused.status, 200, "{}", paused.text);
    assert_eq!(paused.body["phase"], "running", "{}", paused.text);
    assert!(
        paused.body["timeline"]["paused_since"].is_string(),
        "{}",
        paused.text
    );

    // A second pause while paused is refused, and the first one stands.
    let again = app
        .post_with_token(&pause_path(s.contest_id, "pause"), &json!({}), &s.admin)
        .await;
    assert_eq!(again.status, 409, "{}", again.text);
    assert_eq!(again.body["code"], "CONTEST_ALREADY_PAUSED");

    // Nobody submits or runs code while paused, and the contest reads paused.
    let res = app
        .post_with_token(&submit, &submission_body(), &s.contestant)
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "CONTEST_PAUSED");
    let res = app
        .post_with_token(&run, &code_run_body(), &s.contestant)
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "CONTEST_PAUSED");
    let read = app
        .get_with_token(
            &format!("{}/{}", routes::CONTESTS, s.contest_id),
            &s.contestant,
        )
        .await;
    assert_eq!(read.status, 200, "{}", read.text);
    assert_eq!(
        read.body["timeline"]["paused_since"],
        paused.body["timeline"]["paused_since"]
    );
    // Contestants read why, as the organizers gave it.
    assert_eq!(read.body["pause_reason"], "Judging outage", "{}", read.text);

    let resumed = app
        .post_with_token(&pause_path(s.contest_id, "resume"), &json!({}), &s.admin)
        .await;
    assert_eq!(resumed.status, 200, "{}", resumed.text);
    assert!(
        resumed.body["timeline"]["paused_since"].is_null(),
        "{}",
        resumed.text
    );
    assert!(resumed.body["pause_reason"].is_null(), "{}", resumed.text);
    let again = app
        .post_with_token(&pause_path(s.contest_id, "resume"), &json!({}), &s.admin)
        .await;
    assert_eq!(again.status, 409, "{}", again.text);
    assert_eq!(again.body["code"], "CONTEST_NOT_PAUSED");

    // The record names who paused and resumed, and why.
    let pauses = app
        .get_with_token(&pause_path(s.contest_id, "pauses"), &s.admin)
        .await;
    assert_eq!(pauses.status, 200, "{}", pauses.text);
    let rows = pauses.body.as_array().expect("an array");
    assert_eq!(rows.len(), 1, "{}", pauses.text);
    let admin_id = user::Entity::find()
        .filter(user::Column::Username.eq("admin1"))
        .one(&app.db)
        .await
        .unwrap()
        .expect("the admin")
        .id;
    assert_eq!(rows[0]["paused_by"], admin_id);
    assert_eq!(rows[0]["resumed_by"], admin_id);
    assert_eq!(rows[0]["reason"], "Judging outage");

    // The end moves by exactly the time the contest stood paused, and the
    // contest row's copy of its pauses agrees with the record.
    let started: DateTime<Utc> = rows[0]["started_at"].as_str().unwrap().parse().unwrap();
    let ended: DateTime<Utc> = rows[0]["ended_at"].as_str().unwrap().parse().unwrap();
    let ends_at: DateTime<Utc> = resumed.body["timeline"]["ends_at"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(ends_at, at_ms(end_ms) + (ended - started));
    let row = contest::Entity::find_by_id(s.contest_id)
        .one(&app.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::to_value(&row.pauses).unwrap(),
        json!([{
            "started_ms": started.timestamp_millis(),
            "ended_ms": ended.timestamp_millis(),
        }])
    );

    // Submissions open again.
    let res = app
        .post_with_token(&submit, &submission_body(), &s.contestant)
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
}

/// A contest type whose plugin keeps wall-clock deadlines of its own does
/// not declare that it follows the contest clock: a pause would let those
/// deadlines decide outcomes, so the host refuses it.
#[tokio::test]
async fn a_contest_of_a_type_that_keeps_its_own_time_does_not_pause() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app, now - 60 * MIN, now + 60 * MIN).await;
    app.state
        .registries
        .contest_type_registry
        .write()
        .await
        .insert(
            "own-time".into(),
            server::registry::ContestTypeHandlers {
                plugin_id: "stand-in".into(),
                submission_fn: "noop".into(),
                code_run_fn: "noop".into(),
                submission_admission: false,
                follows_contest_clock: false,
                pass_fail: false,
            },
        );
    let mut row: contest::ActiveModel = contest::Entity::find_by_id(s.contest_id)
        .one(&app.db)
        .await
        .unwrap()
        .unwrap()
        .into();
    row.contest_type = Set(Some("own-time".into()));
    row.update(&app.db).await.unwrap();
    let res = app
        .post_with_token(&pause_path(s.contest_id, "pause"), &json!({}), &s.admin)
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "CONTEST_CLOCK_UNSUPPORTED");
    assert!(
        contest_pause::Entity::find()
            .all(&app.db)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_contest_of_a_type_no_plugin_registers_does_not_pause() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app, now - 60 * MIN, now + 60 * MIN).await;
    let mut row: contest::ActiveModel = contest::Entity::find_by_id(s.contest_id)
        .one(&app.db)
        .await
        .unwrap()
        .unwrap()
        .into();
    row.contest_type = Set(Some("unregistered-type".into()));
    row.update(&app.db).await.unwrap();
    let res = app
        .post_with_token(&pause_path(s.contest_id, "pause"), &json!({}), &s.admin)
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "CONTEST_CLOCK_UNSUPPORTED");
}

#[tokio::test]
async fn only_a_running_contest_pauses() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let upcoming = setup(&app, now + 60 * MIN, now + 120 * MIN).await;
    let res = app
        .post_with_token(
            &pause_path(upcoming.contest_id, "pause"),
            &json!({}),
            &upcoming.admin,
        )
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "CONTEST_NOT_RUNNING");

    let mut ended: contest::ActiveModel = contest::Entity::find_by_id(upcoming.contest_id)
        .one(&app.db)
        .await
        .unwrap()
        .unwrap()
        .into();
    ended.start_time = Set(at_ms(now - 120 * MIN));
    ended.end_time = Set(at_ms(now - 60 * MIN));
    ended.update(&app.db).await.unwrap();
    let res = app
        .post_with_token(
            &pause_path(upcoming.contest_id, "pause"),
            &json!({}),
            &upcoming.admin,
        )
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "CONTEST_NOT_RUNNING");
}

#[tokio::test]
async fn the_database_refuses_a_second_open_pause_and_a_pause_that_ends_before_it_starts() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app, now - 60 * MIN, now + 60 * MIN).await;
    record_pause(&app, s.contest_id, now - 10 * MIN, None).await;
    let second = contest_pause::ActiveModel {
        contest_id: Set(s.contest_id),
        started_at: Set(at_ms(now - 5 * MIN)),
        ended_at: Set(None),
        reason: Set(String::new()),
        ..Default::default()
    }
    .insert(&app.db)
    .await;
    assert!(second.is_err(), "a second open pause: {second:?}");
    let backwards = contest_pause::ActiveModel {
        contest_id: Set(s.contest_id),
        started_at: Set(at_ms(now - 20 * MIN)),
        ended_at: Set(Some(at_ms(now - 30 * MIN))),
        reason: Set(String::new()),
        ..Default::default()
    }
    .insert(&app.db)
    .await;
    assert!(
        backwards.is_err(),
        "a pause ending before it starts: {backwards:?}"
    );
}

/// A contest paused near its scheduled end keeps running past it while
/// paused, takes no submission then, and after the resume takes them until
/// its moved end, and none after.
#[tokio::test]
async fn a_pause_across_the_scheduled_end_carries_the_window_past_it() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    // Scheduled to end a minute ago; paused 30 minutes ago and still paused.
    // The contestant registered before the scheduled end.
    let end_ms = now - MIN;
    let s = setup(&app, now - 120 * MIN, now + 60 * MIN).await;
    record_pause(&app, s.contest_id, now - 30 * MIN, None).await;
    let mut row: contest::ActiveModel = contest::Entity::find_by_id(s.contest_id)
        .one(&app.db)
        .await
        .unwrap()
        .unwrap()
        .into();
    row.end_time = Set(at_ms(end_ms));
    row.update(&app.db).await.unwrap();
    let submit = routes::contest_problem_submissions(s.contest_id, s.problem_id);
    let read_path = format!("{}/{}", routes::CONTESTS, s.contest_id);

    let read = app.get_with_token(&read_path, &s.contestant).await;
    assert_eq!(read.body["phase"], "running", "{}", read.text);
    let res = app
        .post_with_token(&submit, &submission_body(), &s.contestant)
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "CONTEST_PAUSED");

    // Resumed 5 minutes ago after 25 minutes: 29 minutes were left at the
    // pause, so the contest ends 24 minutes from now.
    let mut open: contest_pause::ActiveModel = contest_pause::Entity::find()
        .one(&app.db)
        .await
        .unwrap()
        .unwrap()
        .into();
    open.ended_at = Set(Some(at_ms(now - 5 * MIN)));
    open.update(&app.db).await.unwrap();
    let read = app.get_with_token(&read_path, &s.contestant).await;
    assert_eq!(read.body["phase"], "running", "{}", read.text);
    let ends_at: DateTime<Utc> = read.body["timeline"]["ends_at"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(ends_at, at_ms(end_ms) + Duration::minutes(25));
    let res = app
        .post_with_token(&submit, &submission_body(), &s.contestant)
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    // A resubmission inside the moved window is taken too.
    let res = app
        .post_with_token(&submit, &submission_body(), &s.contestant)
        .await;
    assert_eq!(res.status, 201, "{}", res.text);

    // Had the pause been 30 seconds, the moved end would be 30 seconds ago.
    let mut short: contest_pause::ActiveModel = contest_pause::Entity::find()
        .one(&app.db)
        .await
        .unwrap()
        .unwrap()
        .into();
    short.ended_at = Set(Some(at_ms(now - 30 * MIN + 30_000)));
    short.update(&app.db).await.unwrap();
    let read = app.get_with_token(&read_path, &s.contestant).await;
    assert_eq!(read.body["phase"], "ended", "{}", read.text);
    let res = app
        .post_with_token(&submit, &submission_body(), &s.contestant)
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert!(
        res.body["message"].as_str().unwrap().contains("ended"),
        "{}",
        res.text
    );
}

/// The contest list carries the contest's own timeline: a contest that
/// paused lists its moved end, the one its contest read reports, not its
/// scheduled `end_time`.
#[tokio::test]
async fn the_contest_list_shows_the_end_a_pause_moved() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let end_ms = now + 60 * MIN;
    let s = setup(&app, now - 60 * MIN, end_ms).await;
    record_pause(&app, s.contest_id, now - 30 * MIN, Some(now - 20 * MIN)).await;

    let read = app
        .get_with_token(
            &format!("{}/{}", routes::CONTESTS, s.contest_id),
            &s.contestant,
        )
        .await;
    assert_eq!(read.status, 200, "{}", read.text);
    let list = app
        .get_with_token(
            &format!("{}?sort_by=phase&sort_order=desc", routes::CONTESTS),
            &s.contestant,
        )
        .await;
    assert_eq!(list.status, 200, "{}", list.text);
    let item = &list.body["data"][0];
    assert_eq!(item["id"], s.contest_id, "{}", list.text);
    assert_eq!(item["timeline"], read.body["timeline"], "{}", list.text);
    let ends_at: DateTime<Utc> = item["timeline"]["ends_at"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(ends_at, at_ms(end_ms) + Duration::minutes(10));
}

/// A submission whose handler read the contest just before a pause
/// committed: its write transaction checks the contest row it locks, not the
/// one it read, so it is refused as paused rather than recorded after the
/// pause began.
#[tokio::test]
async fn a_write_that_read_the_contest_before_a_pause_is_refused() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app, now - 60 * MIN, now + 60 * MIN).await;
    let before = contest::Entity::find_by_id(s.contest_id)
        .one(&app.db)
        .await
        .unwrap()
        .unwrap();
    let contestant_id = user::Entity::find()
        .filter(user::Column::Username.eq("team1"))
        .one(&app.db)
        .await
        .unwrap()
        .unwrap()
        .id;

    let paused = app
        .post_with_token(&pause_path(s.contest_id, "pause"), &json!({}), &s.admin)
        .await;
    assert_eq!(paused.status, 200, "{}", paused.text);

    let contestant = server::extractors::auth::AuthUser {
        user_id: contestant_id,
        session_id: 0,
        username: "team1".into(),
        roles: vec![],
        permissions: vec![],
    };
    let after_pause = at_ms(app.clock().now_ms().await);
    // The handler's own check on the row it read passes: it predates the pause.
    server::utils::contest::require_contest_running(&contestant, &before, after_pause)
        .expect("the stale row shows no pause");
    let txn = sea_orm::TransactionTrait::begin(&app.db).await.unwrap();
    let res =
        server::utils::contest::lock_participant_window(&txn, &contestant, &before, after_pause)
            .await;
    assert!(
        matches!(res, Err(server::error::AppError::ContestPaused)),
        "{res:?}"
    );
}

/// A started contest's start anchors its pauses, submissions and code runs,
/// so it moves only while none exist: a "restart" of a paused contest would
/// otherwise leave the pause open across an upcoming contest no control can
/// resume, and put earlier submissions before the new start.
#[tokio::test]
async fn the_start_of_a_started_contest_is_fixed_once_it_paused() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app, now - 10 * MIN, now + 60 * MIN).await;
    let contest_path = format!("{}/{}", routes::CONTESTS, s.contest_id);
    let later_start = |minutes: i64| json!({"start_time": at_ms(now + minutes * MIN).to_rfc3339()});

    // Started, but no one has used it: the start still moves.
    let moved = app
        .patch_with_token(&contest_path, &later_start(-5), &s.admin)
        .await;
    assert_eq!(moved.status, 200, "{}", moved.text);

    let paused = app
        .post_with_token(&pause_path(s.contest_id, "pause"), &json!({}), &s.admin)
        .await;
    assert_eq!(paused.status, 200, "{}", paused.text);
    let refused = app
        .patch_with_token(&contest_path, &later_start(30), &s.admin)
        .await;
    assert_eq!(refused.status, 409, "{}", refused.text);
    assert_eq!(
        refused.body["code"], "CONTEST_START_LOCKED",
        "{}",
        refused.text
    );

    // Resumed, the pause still counts from the start.
    let resumed = app
        .post_with_token(&pause_path(s.contest_id, "resume"), &json!({}), &s.admin)
        .await;
    assert_eq!(resumed.status, 200, "{}", resumed.text);
    let refused = app
        .patch_with_token(&contest_path, &later_start(30), &s.admin)
        .await;
    assert_eq!(refused.status, 409, "{}", refused.text);

    // The end still moves, and a PATCH that names the same start, even at a
    // browser's millisecond precision, is no change.
    let stored = contest::Entity::find_by_id(s.contest_id)
        .one(&app.db)
        .await
        .unwrap()
        .unwrap();
    let start_ms = stored.start_time.timestamp_millis();
    let mut row: contest::ActiveModel = stored.into();
    row.start_time = Set(at_ms(start_ms) + Duration::microseconds(789));
    row.update(&app.db)
        .await
        .expect("store a start finer than a millisecond");
    let extended = app
        .patch_with_token(
            &contest_path,
            &json!({
                "start_time": at_ms(start_ms).to_rfc3339(),
                "end_time": at_ms(now + 90 * MIN).to_rfc3339(),
            }),
            &s.admin,
        )
        .await;
    assert_eq!(extended.status, 200, "{}", extended.text);
}

#[tokio::test]
async fn the_start_of_a_started_contest_is_fixed_once_it_has_a_submission() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app, now - 10 * MIN, now + 60 * MIN).await;
    let contest_path = format!("{}/{}", routes::CONTESTS, s.contest_id);
    let submitted = app
        .post_with_token(
            &routes::contest_problem_submissions(s.contest_id, s.problem_id),
            &submission_body(),
            &s.contestant,
        )
        .await;
    assert_eq!(submitted.status, 201, "{}", submitted.text);
    let refused = app
        .patch_with_token(
            &contest_path,
            &json!({"start_time": at_ms(now + 5 * MIN).to_rfc3339()}),
            &s.admin,
        )
        .await;
    assert_eq!(refused.status, 409, "{}", refused.text);
    assert_eq!(
        refused.body["code"], "CONTEST_START_LOCKED",
        "{}",
        refused.text
    );
}

#[tokio::test]
async fn the_start_of_a_started_contest_is_fixed_once_it_ran_code() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app, now - 10 * MIN, now + 60 * MIN).await;
    let ran = app
        .post_with_token(
            &routes::contest_problem_code_runs(s.contest_id, s.problem_id),
            &code_run_body(),
            &s.contestant,
        )
        .await;
    assert!((200..300).contains(&ran.status), "{}", ran.text);
    let refused = app
        .patch_with_token(
            &format!("{}/{}", routes::CONTESTS, s.contest_id),
            &json!({"start_time": at_ms(now + 5 * MIN).to_rfc3339()}),
            &s.admin,
        )
        .await;
    assert_eq!(refused.status, 409, "{}", refused.text);
    assert_eq!(
        refused.body["code"], "CONTEST_START_LOCKED",
        "{}",
        refused.text
    );
}

#[tokio::test]
async fn the_start_of_an_upcoming_contest_moves_freely() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app, now + 10 * MIN, now + 60 * MIN).await;
    let moved = app
        .patch_with_token(
            &format!("{}/{}", routes::CONTESTS, s.contest_id),
            &json!({"start_time": at_ms(now + 20 * MIN).to_rfc3339()}),
            &s.admin,
        )
        .await;
    assert_eq!(moved.status, 200, "{}", moved.text);
}
