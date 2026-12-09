//! Each contestant's own time (a late start, extra time, a pause of their
//! own): the admin API and its log, each contestant's own submit window, how
//! it composes with contest pauses, and how long the contest runs.

use crate::common::{TestApp, routes};
use chrono::{DateTime, Utc};
use sea_orm::{ActiveModelTrait, EntityTrait, Set};
use serde_json::json;
use server::entity::{contest, contest_pause};

fn submission_body() -> serde_json::Value {
    json!({
        "files": [{"filename": "main.cpp", "content": "int main() {}"}],
        "language": "cpp",
    })
}

fn at_ms(ms: i64) -> DateTime<Utc> {
    DateTime::from_timestamp_millis(ms).expect("valid instant")
}

fn parse(v: &serde_json::Value) -> DateTime<Utc> {
    v.as_str().expect("an instant").parse().expect("RFC 3339")
}

const MIN: i64 = 60_000;

/// A public contest with one problem and two registered contestants, one on
/// time and one who will start late, running for an hour either side of now
/// so offsets can be set; [`schedule`] then moves it where a test needs it.
struct Setup {
    admin: String,
    on_time: String,
    late: String,
    late_id: i32,
    on_time_id: i32,
    contest_id: i32,
    problem_id: i32,
}

async fn setup(app: &TestApp) -> Setup {
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let on_time = app.create_authenticated_user("team1", "pass1234").await;
    let late = app.create_authenticated_user("team2", "pass1234").await;
    let problem_id = app.create_problem(&admin, "Offset Problem").await;
    let now = app.clock().now_ms().await;
    let created = app
        .post_with_token(
            routes::CONTESTS,
            &json!({
                "title": "Offsets",
                "description": "A contest someone starts late.",
                "activate_time": "2020-01-01T00:00:00Z",
                "start_time": at_ms(now - 60 * MIN).to_rfc3339(),
                "end_time": at_ms(now + 60 * MIN).to_rfc3339(),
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
    app.register_for_contest(contest_id, &on_time).await;
    app.register_for_contest(contest_id, &late).await;
    let me = app
        .get_with_token(&format!("{}/{contest_id}/me", routes::CONTESTS), &late)
        .await;
    let late_id = me.body["user_id"].as_i64().expect("user id") as i32;
    let me = app
        .get_with_token(&format!("{}/{contest_id}/me", routes::CONTESTS), &on_time)
        .await;
    let on_time_id = me.body["user_id"].as_i64().expect("user id") as i32;
    Setup {
        on_time_id,
        admin,
        on_time,
        late,
        late_id,
        contest_id,
        problem_id,
    }
}

/// Schedules the contest `[start_ms, end_ms)`.
async fn schedule(app: &TestApp, contest_id: i32, start_ms: i64, end_ms: i64) {
    let mut row: contest::ActiveModel = contest::Entity::find_by_id(contest_id)
        .one(&app.db)
        .await
        .unwrap()
        .unwrap()
        .into();
    row.start_time = Set(at_ms(start_ms));
    row.end_time = Set(at_ms(end_ms));
    row.update(&app.db).await.unwrap();
}

fn time_path(contest_id: i32) -> String {
    format!("{}/{contest_id}/participants/time", routes::CONTESTS)
}

/// Applies `change` to `user_ids` as `token`.
async fn adjust(
    app: &TestApp,
    contest_id: i32,
    user_ids: &[i32],
    change: serde_json::Value,
    token: &str,
) -> test_support::TestResponse {
    app.post_with_token(
        &time_path(contest_id),
        &json!({ "user_ids": user_ids, "change": change, "reason": "test" }),
        token,
    )
    .await
}

async fn set_offset(app: &TestApp, s: &Setup, seconds: i64) -> test_support::TestResponse {
    adjust(
        app,
        s.contest_id,
        &[s.late_id],
        json!({ "action": "set_late_start", "seconds": seconds }),
        &s.admin,
    )
    .await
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

#[tokio::test]
async fn a_contestant_cannot_read_the_roster_or_change_anyones_time() {
    let app = TestApp::spawn().await;
    let s = setup(&app).await;
    let res = adjust(
        &app,
        s.contest_id,
        &[s.late_id],
        json!({ "action": "add_extra_time", "seconds": 600 }),
        &s.late,
    )
    .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app
        .get_with_token(
            &format!(
                "{}/{}/participants/time-log",
                routes::CONTESTS,
                s.contest_id
            ),
            &s.late,
        )
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app
        .get_with_token(
            &format!("{}/{}/participants/roster", routes::CONTESTS, s.contest_id),
            &s.on_time,
        )
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
}

#[tokio::test]
async fn an_offset_is_between_zero_and_a_day_and_only_for_a_participant() {
    let app = TestApp::spawn().await;
    let s = setup(&app).await;
    for seconds in [-1, 86_401] {
        let res = set_offset(&app, &s, seconds).await;
        assert_eq!(res.status, 400, "{seconds}: {}", res.text);
    }
    let res = adjust(
        &app,
        s.contest_id,
        &[s.late_id, s.late_id + 1000],
        json!({ "action": "set_late_start", "seconds": 60 }),
        &s.admin,
    )
    .await;
    assert_eq!(res.status, 404, "{}", res.text);
    // A day late, in a contest long enough to start them before its end.
    let now = app.clock().now_ms().await;
    schedule(&app, s.contest_id, now - MIN, now + 25 * 60 * MIN).await;
    let res = set_offset(&app, &s, 86_400).await;
    assert_eq!(res.status, 200, "{}", res.text);
}

#[tokio::test]
async fn a_late_contestant_submits_in_their_own_window() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app).await;
    let res = set_offset(&app, &s, 30 * 60).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body["participants"][0]["time"]["start_offset_seconds"], 1800,
        "{}",
        res.text
    );

    // Ran an hour, ended a minute ago. The late contestant started 30
    // minutes late, so they have 29 minutes left.
    let start_ms = now - 61 * MIN;
    let end_ms = now - MIN;
    schedule(&app, s.contest_id, start_ms, end_ms).await;
    let submit = routes::contest_problem_submissions(s.contest_id, s.problem_id);
    let read_path = format!("{}/{}", routes::CONTESTS, s.contest_id);
    let me_path = format!("{read_path}/me");

    // The contest runs on until its latest contestant is done.
    let read = app.get_with_token(&read_path, &s.on_time).await;
    assert_eq!(read.body["phase"], "running", "{}", read.text);
    assert_eq!(parse(&read.body["timeline"]["ends_at"]), at_ms(end_ms));
    assert_eq!(
        parse(&read.body["timeline"]["closes_at"]),
        at_ms(end_ms + 30 * MIN)
    );

    // Each contestant reads their own window.
    let me = app.get_with_token(&me_path, &s.late).await;
    assert_eq!(me.body["start_offset_seconds"], 1800, "{}", me.text);
    assert_eq!(
        parse(&me.body["window"]["starts_at"]),
        at_ms(start_ms + 30 * MIN)
    );
    assert_eq!(
        parse(&me.body["window"]["ends_at"]),
        at_ms(end_ms + 30 * MIN)
    );
    let me = app.get_with_token(&me_path, &s.on_time).await;
    assert_eq!(me.body["start_offset_seconds"], 0, "{}", me.text);
    assert_eq!(parse(&me.body["window"]["ends_at"]), at_ms(end_ms));

    // The contestant on time is done; the late one submits, and again.
    let res = app
        .post_with_token(&submit, &submission_body(), &s.on_time)
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert!(
        res.body["message"].as_str().unwrap().contains("ended"),
        "{}",
        res.text
    );
    for _ in 0..2 {
        let res = app
            .post_with_token(&submit, &submission_body(), &s.late)
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
    }

    // At the edges of their window: 10 seconds left, then ended 10 seconds
    // ago.
    let late_end = |ms: i64| (ms - 30 * MIN - 60 * MIN, ms - 30 * MIN);
    let (start, end) = late_end(now + 10_000);
    schedule(&app, s.contest_id, start, end).await;
    let res = app
        .post_with_token(&submit, &submission_body(), &s.late)
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let (start, end) = late_end(now - 10_000);
    schedule(&app, s.contest_id, start, end).await;
    let res = app
        .post_with_token(&submit, &submission_body(), &s.late)
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert!(
        res.body["message"].as_str().unwrap().contains("ended"),
        "{}",
        res.text
    );

    // Before the late contestant's own start, they wait: the contest started
    // 20 minutes ago, so theirs starts in 10.
    schedule(&app, s.contest_id, now - 20 * MIN, now + 40 * MIN).await;
    let res = app
        .post_with_token(&submit, &submission_body(), &s.late)
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "CONTEST_TIME_NOT_STARTED", "{}", res.text);

    // Organizers submit whatever the window.
    let res = app
        .post_with_token(&submit, &submission_body(), &s.admin)
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
}

#[tokio::test]
async fn an_offset_does_not_change_once_the_participant_has_submitted() {
    let app = TestApp::spawn().await;
    let s = setup(&app).await;
    let submit = routes::contest_problem_submissions(s.contest_id, s.problem_id);
    let res = app
        .post_with_token(&submit, &submission_body(), &s.late)
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let res = set_offset(&app, &s, 600).await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(
        res.body["code"], "START_OFFSET_AFTER_ACTIVITY",
        "{}",
        res.text
    );
    // Setting the offset it already has changes nothing and passes.
    let res = set_offset(&app, &s, 0).await;
    assert_eq!(res.status, 200, "{}", res.text);
}

#[tokio::test]
async fn an_offset_does_not_change_once_the_contest_has_ended() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app).await;
    schedule(&app, s.contest_id, now - 61 * MIN, now - MIN).await;
    let res = set_offset(&app, &s, 30 * 60).await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(
        res.body["code"], "TIME_ADJUSTMENT_AFTER_END",
        "{}",
        res.text
    );
    let read = app
        .get_with_token(&format!("{}/{}", routes::CONTESTS, s.contest_id), &s.admin)
        .await;
    assert_eq!(read.body["phase"], "ended", "{}", read.text);
}

#[tokio::test]
async fn an_offset_does_not_change_after_the_on_time_end_while_a_late_starter_runs() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app).await;
    // The contest runs [now - 30, now + 30): an offset must start the
    // participant before its end.
    schedule(&app, s.contest_id, now - 30 * MIN, now + 30 * MIN).await;
    let res = set_offset(&app, &s, 60 * 60).await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(
        res.body["code"], "TIME_ADJUSTMENT_AFTER_END",
        "{}",
        res.text
    );
    let res = set_offset(&app, &s, 30 * 60).await;
    assert_eq!(res.status, 200, "{}", res.text);

    // Now it ended a minute ago for everyone on time, and the late
    // participant keeps its phase running for 29 more minutes.
    schedule(&app, s.contest_id, now - 61 * MIN, now - MIN).await;
    let read = app
        .get_with_token(&format!("{}/{}", routes::CONTESTS, s.contest_id), &s.admin)
        .await;
    assert_eq!(read.body["phase"], "running", "{}", read.text);
    for seconds in [86_400, 0] {
        let res = set_offset(&app, &s, seconds).await;
        assert_eq!(res.status, 409, "{seconds}: {}", res.text);
        assert_eq!(
            res.body["code"], "TIME_ADJUSTMENT_AFTER_END",
            "{}",
            res.text
        );
    }
}

/// The contest list gives each participant their own window, as `/me`
/// does, and an organizer who takes no part none.
#[tokio::test]
async fn the_contest_list_shows_each_participant_their_own_window() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app).await;
    let res = set_offset(&app, &s, 30 * 60).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let start_ms = now - 61 * MIN;
    let end_ms = now - MIN;
    schedule(&app, s.contest_id, start_ms, end_ms).await;
    // Five minutes paused after both contestants started.
    record_pause(
        &app,
        s.contest_id,
        start_ms + 40 * MIN,
        Some(start_ms + 45 * MIN),
    )
    .await;

    let window_in_list = |token: String| {
        let app = &app;
        let contest_id = s.contest_id;
        async move {
            let list = app.get_with_token(routes::CONTESTS, &token).await;
            assert_eq!(list.status, 200, "{}", list.text);
            let item = list.body["data"]
                .as_array()
                .expect("a page of contests")
                .iter()
                .find(|c| c["id"] == contest_id)
                .cloned()
                .unwrap_or_else(|| panic!("contest {contest_id} listed: {}", list.text));
            item["my_window"].clone()
        }
    };

    let late = window_in_list(s.late.clone()).await;
    assert_eq!(parse(&late["starts_at"]), at_ms(start_ms + 30 * MIN));
    assert_eq!(parse(&late["ends_at"]), at_ms(end_ms + 35 * MIN));
    let on_time = window_in_list(s.on_time.clone()).await;
    assert_eq!(parse(&on_time["starts_at"]), at_ms(start_ms));
    assert_eq!(parse(&on_time["ends_at"]), at_ms(end_ms + 5 * MIN));
    assert!(window_in_list(s.admin.clone()).await.is_null());
}

#[tokio::test]
async fn only_the_pauses_after_a_late_start_move_its_end() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    // Ran [now - 120, now - 60); the late contestant starts 90 minutes late,
    // at now - 30, so their window is [now - 30, now + 30).
    let start_ms = now - 120 * MIN;
    let end_ms = now - 60 * MIN;
    let s = setup(&app).await;
    let res = set_offset(&app, &s, 90 * 60).await;
    assert_eq!(res.status, 200, "{}", res.text);
    schedule(&app, s.contest_id, start_ms, end_ms).await;
    let me_path = format!("{}/{}/me", routes::CONTESTS, s.contest_id);
    let read_path = format!("{}/{}", routes::CONTESTS, s.contest_id);

    // A pause before their start moves the contest's end, not theirs.
    record_pause(&app, s.contest_id, now - 100 * MIN, Some(now - 95 * MIN)).await;
    let me = app.get_with_token(&me_path, &s.late).await;
    assert_eq!(parse(&me.body["window"]["ends_at"]), at_ms(now + 30 * MIN));
    let read = app.get_with_token(&read_path, &s.late).await;
    assert_eq!(
        parse(&read.body["timeline"]["ends_at"]),
        at_ms(end_ms + 5 * MIN)
    );

    // One after it moves both.
    record_pause(&app, s.contest_id, now - 20 * MIN, Some(now - 10 * MIN)).await;
    let me = app.get_with_token(&me_path, &s.late).await;
    assert_eq!(parse(&me.body["window"]["ends_at"]), at_ms(now + 40 * MIN));
    let read = app.get_with_token(&read_path, &s.late).await;
    assert_eq!(
        parse(&read.body["timeline"]["ends_at"]),
        at_ms(end_ms + 15 * MIN)
    );
    assert_eq!(read.body["phase"], "running", "{}", read.text);

    // While paused, nobody submits, late or not.
    record_pause(&app, s.contest_id, now - MIN, None).await;
    let submit = routes::contest_problem_submissions(s.contest_id, s.problem_id);
    let res = app
        .post_with_token(&submit, &submission_body(), &s.late)
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "CONTEST_PAUSED");
}

#[tokio::test]
async fn the_roster_pages_searches_and_sorts_and_removing_the_latest_shortens_the_contest() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app).await;
    let res = set_offset(&app, &s, 600).await;
    assert_eq!(res.status, 200, "{}", res.text);
    schedule(&app, s.contest_id, now - 61 * MIN, now - MIN).await;
    let roster = format!("{}/{}/participants/roster", routes::CONTESTS, s.contest_id);

    let page = app
        .get_with_token(&format!("{roster}?per_page=1"), &s.admin)
        .await;
    assert_eq!(page.status, 200, "{}", page.text);
    assert_eq!(page.body["pagination"]["total"], 2, "{}", page.text);
    assert_eq!(page.body["data"].as_array().unwrap().len(), 1);
    assert_eq!(page.body["data"][0]["username"], "team1", "{}", page.text);

    let sorted = app
        .get_with_token(
            &format!("{roster}?sort_by=start_offset_seconds&sort_order=desc"),
            &s.admin,
        )
        .await;
    assert_eq!(
        sorted.body["data"][0]["username"], "team2",
        "{}",
        sorted.text
    );
    assert_eq!(sorted.body["data"][0]["time"]["start_offset_seconds"], 600);

    let found = app
        .get_with_token(&format!("{roster}?search=TEAM2"), &s.admin)
        .await;
    assert_eq!(found.body["pagination"]["total"], 1, "{}", found.text);
    let res = app
        .get_with_token(&format!("{roster}?sort_by=password"), &s.admin)
        .await;
    assert_eq!(res.status, 400, "{}", res.text);

    // The contestants' own list of who takes part shows no offsets.
    let public = app
        .get_with_token(
            &format!("{}/{}/participants", routes::CONTESTS, s.contest_id),
            &s.on_time,
        )
        .await;
    assert_eq!(public.status, 200, "{}", public.text);
    for row in public.body.as_array().unwrap() {
        assert!(row.get("time").is_none(), "{}", public.text);
    }

    let read_path = format!("{}/{}", routes::CONTESTS, s.contest_id);
    let read = app.get_with_token(&read_path, &s.admin).await;
    assert_eq!(read.body["phase"], "running", "{}", read.text);
    let res = app
        .delete_with_token(
            &format!(
                "{}/{}/participants/{}",
                routes::CONTESTS,
                s.contest_id,
                s.late_id
            ),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 204, "{}", res.text);
    let read = app.get_with_token(&read_path, &s.admin).await;
    assert_eq!(read.body["phase"], "ended", "{}", read.text);
    assert_eq!(
        read.body["timeline"]["closes_at"],
        read.body["timeline"]["ends_at"]
    );
}

#[tokio::test]
async fn extra_time_moves_only_the_contestants_end_and_the_close() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app).await;
    for (change, why) in [
        (
            json!({ "action": "add_extra_time", "seconds": 0 }),
            "nothing to add",
        ),
        (
            json!({ "action": "set_extra_time", "seconds": 86_401 }),
            "over a day",
        ),
        (
            json!({ "action": "set_extra_time", "seconds": -1 }),
            "negative",
        ),
    ] {
        let res = adjust(&app, s.contest_id, &[s.late_id], change, &s.admin).await;
        assert_eq!(res.status, 400, "{why}: {}", res.text);
    }
    let res = adjust(
        &app,
        s.contest_id,
        &[s.late_id],
        json!({ "action": "add_extra_time", "seconds": 30 * 60 }),
        &s.admin,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["changed"], 1, "{}", res.text);
    assert_eq!(res.body["participants"][0]["time"]["extra_seconds"], 1800);

    // Ran an hour, ended a minute ago: the contestant with extra time has 29
    // minutes left, from the same start.
    let start_ms = now - 61 * MIN;
    let end_ms = now - MIN;
    schedule(&app, s.contest_id, start_ms, end_ms).await;
    let read_path = format!("{}/{}", routes::CONTESTS, s.contest_id);
    let read = app.get_with_token(&read_path, &s.on_time).await;
    assert_eq!(read.body["phase"], "running", "{}", read.text);
    assert_eq!(parse(&read.body["timeline"]["ends_at"]), at_ms(end_ms));
    assert_eq!(
        parse(&read.body["timeline"]["closes_at"]),
        at_ms(end_ms + 30 * MIN)
    );
    let me = app
        .get_with_token(&format!("{read_path}/me"), &s.late)
        .await;
    assert_eq!(me.body["extra_seconds"], 1800, "{}", me.text);
    assert_eq!(me.body["start_offset_seconds"], 0, "{}", me.text);
    assert_eq!(parse(&me.body["window"]["starts_at"]), at_ms(start_ms));
    assert_eq!(
        parse(&me.body["window"]["ends_at"]),
        at_ms(end_ms + 30 * MIN)
    );

    let submit = routes::contest_problem_submissions(s.contest_id, s.problem_id);
    let res = app
        .post_with_token(&submit, &submission_body(), &s.on_time)
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    let res = app
        .post_with_token(&submit, &submission_body(), &s.late)
        .await;
    assert_eq!(res.status, 201, "{}", res.text);

    // Extra time changes after they have submitted: it moves no result.
    // Taking back more than they have leaves none, and the contest ends.
    let res = adjust(
        &app,
        s.contest_id,
        &[s.late_id],
        json!({ "action": "add_extra_time", "seconds": -3600 }),
        &s.admin,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["participants"][0]["time"]["extra_seconds"], 0);
    let read = app.get_with_token(&read_path, &s.on_time).await;
    assert_eq!(read.body["phase"], "ended", "{}", read.text);

    // Once it has ended for everyone, nothing reopens it.
    let res = adjust(
        &app,
        s.contest_id,
        &[s.late_id],
        json!({ "action": "add_extra_time", "seconds": 600 }),
        &s.admin,
    )
    .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(
        res.body["code"], "TIME_ADJUSTMENT_AFTER_END",
        "{}",
        res.text
    );
}

#[tokio::test]
async fn a_contestant_paused_alone_cannot_act_and_keeps_the_contest_running() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app).await;
    let submit = routes::contest_problem_submissions(s.contest_id, s.problem_id);
    let read_path = format!("{}/{}", routes::CONTESTS, s.contest_id);
    let pause = json!({ "action": "pause" });
    let resume = json!({ "action": "resume" });

    let res = adjust(&app, s.contest_id, &[s.late_id], pause.clone(), &s.admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(
        res.body["participants"][0]["time"]["window"]["paused_since"].is_string(),
        "{}",
        res.text
    );
    let res = adjust(&app, s.contest_id, &[s.late_id], pause.clone(), &s.admin).await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(
        res.body["code"], "PARTICIPANT_ALREADY_PAUSED",
        "{}",
        res.text
    );

    let res = app
        .post_with_token(&submit, &submission_body(), &s.late)
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "PARTICIPANT_PAUSED", "{}", res.text);
    let res = app
        .post_with_token(&submit, &submission_body(), &s.on_time)
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let me = app
        .get_with_token(&format!("{read_path}/me"), &s.late)
        .await;
    assert!(me.body["window"]["paused_since"].is_string(), "{}", me.text);

    let res = adjust(&app, s.contest_id, &[s.late_id], resume.clone(), &s.admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(
        res.body["participants"][0]["time"]["window"]["paused_since"].is_null(),
        "{}",
        res.text
    );
    let res = adjust(&app, s.contest_id, &[s.late_id], resume.clone(), &s.admin).await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "PARTICIPANT_NOT_PAUSED", "{}", res.text);

    // Paused alone since 30 minutes ago in a contest that ended a minute
    // ago: it runs on while they are held.
    schedule(&app, s.contest_id, now - 61 * MIN, now - MIN).await;
    server::entity::contest_participant_pause::ActiveModel {
        contest_id: Set(s.contest_id),
        user_id: Set(s.late_id),
        started_at: Set(at_ms(now - 30 * MIN)),
        ended_at: Set(None),
        paused_by: Set(None),
        resumed_by: Set(None),
        reason: Set(String::new()),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("record a participant pause");
    let read = app.get_with_token(&read_path, &s.on_time).await;
    assert_eq!(read.body["phase"], "running", "{}", read.text);
    // The timeline says since when someone held alone keeps it open.
    assert_eq!(
        parse(&read.body["timeline"]["held_since"]),
        at_ms(now - 30 * MIN),
        "{}",
        read.text
    );
    let res = app
        .post_with_token(&submit, &submission_body(), &s.on_time)
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    // Someone whose own time is over cannot be paused.
    let res = adjust(&app, s.contest_id, &[s.on_time_id], pause.clone(), &s.admin).await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "PARTICIPANT_NOT_RUNNING", "{}", res.text);

    // Resumed, they have the 29 minutes they had left.
    let res = adjust(&app, s.contest_id, &[s.late_id], resume, &s.admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let ends = parse(&res.body["participants"][0]["time"]["window"]["ends_at"]);
    assert!(
        ends >= at_ms(now + 29 * MIN) && ends < at_ms(now + 31 * MIN),
        "{}",
        res.text
    );
    let res = app
        .post_with_token(&submit, &submission_body(), &s.late)
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let read = app.get_with_token(&read_path, &s.on_time).await;
    assert_eq!(read.body["phase"], "running", "{}", read.text);
    assert!(
        read.body["timeline"]["held_since"].is_null(),
        "{}",
        read.text
    );
}

#[tokio::test]
async fn a_pause_of_their_own_moves_their_end_once_with_the_contests() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app).await;
    // Ran [now - 60, now): the contest paused from -40 to -30, and this
    // contestant alone from -35 to -20, so their clock stood 20 minutes.
    let start_ms = now - 60 * MIN;
    let end_ms = now;
    schedule(&app, s.contest_id, start_ms, end_ms).await;
    record_pause(&app, s.contest_id, now - 40 * MIN, Some(now - 30 * MIN)).await;
    server::entity::contest_participant_pause::ActiveModel {
        contest_id: Set(s.contest_id),
        user_id: Set(s.late_id),
        started_at: Set(at_ms(now - 35 * MIN)),
        ended_at: Set(Some(at_ms(now - 20 * MIN))),
        paused_by: Set(None),
        resumed_by: Set(None),
        reason: Set(String::new()),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("record a participant pause");

    let read_path = format!("{}/{}", routes::CONTESTS, s.contest_id);
    let me = app
        .get_with_token(&format!("{read_path}/me"), &s.late)
        .await;
    assert_eq!(
        parse(&me.body["window"]["ends_at"]),
        at_ms(end_ms + 20 * MIN),
        "{}",
        me.text
    );
    let me = app
        .get_with_token(&format!("{read_path}/me"), &s.on_time)
        .await;
    assert_eq!(
        parse(&me.body["window"]["ends_at"]),
        at_ms(end_ms + 10 * MIN)
    );
    // The contest closes with them: the five minutes both were paused count
    // once there too.
    let read = app.get_with_token(&read_path, &s.on_time).await;
    assert_eq!(
        parse(&read.body["timeline"]["closes_at"]),
        at_ms(end_ms + 20 * MIN),
        "{}",
        read.text
    );
    let roster = app
        .get_with_token(
            &format!("{read_path}/participants/roster?sort_by=username&sort_order=desc"),
            &s.admin,
        )
        .await;
    assert_eq!(
        roster.body["data"][0]["username"], "team2",
        "{}",
        roster.text
    );
    assert_eq!(roster.body["data"][0]["time"]["paused_seconds"], 15 * 60);
}

/// The contest's close follows a contest pause recorded after a
/// contestant's own: time both were paused counts once either way round.
#[tokio::test]
async fn a_contest_pause_after_a_pause_of_their_own_moves_the_close_once() {
    let app = TestApp::spawn().await;
    let now = app.clock().now_ms().await;
    let s = setup(&app).await;
    let end_ms = now;
    schedule(&app, s.contest_id, now - 60 * MIN, end_ms).await;
    server::entity::contest_participant_pause::ActiveModel {
        contest_id: Set(s.contest_id),
        user_id: Set(s.late_id),
        started_at: Set(at_ms(now - 35 * MIN)),
        ended_at: Set(Some(at_ms(now - 20 * MIN))),
        paused_by: Set(None),
        resumed_by: Set(None),
        reason: Set(String::new()),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("record a participant pause");
    let read_path = format!("{}/{}", routes::CONTESTS, s.contest_id);
    let read = app.get_with_token(&read_path, &s.on_time).await;
    assert_eq!(
        parse(&read.body["timeline"]["closes_at"]),
        at_ms(end_ms + 15 * MIN),
        "{}",
        read.text
    );

    record_pause(&app, s.contest_id, now - 40 * MIN, Some(now - 30 * MIN)).await;
    let read = app.get_with_token(&read_path, &s.on_time).await;
    assert_eq!(
        parse(&read.body["timeline"]["closes_at"]),
        at_ms(end_ms + 20 * MIN),
        "{}",
        read.text
    );
}

#[tokio::test]
async fn a_change_to_many_applies_to_all_and_every_change_is_logged() {
    let app = TestApp::spawn().await;
    let s = setup(&app).await;
    let both = [s.on_time_id, s.late_id];
    let res = adjust(
        &app,
        s.contest_id,
        &both,
        json!({ "action": "add_extra_time", "seconds": 300 }),
        &s.admin,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["changed"], 2, "{}", res.text);
    let res = adjust(
        &app,
        s.contest_id,
        &[s.late_id],
        json!({ "action": "pause" }),
        &s.admin,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    // With several named, one already paused is skipped.
    let res = adjust(
        &app,
        s.contest_id,
        &both,
        json!({ "action": "pause" }),
        &s.admin,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["changed"], 1, "{}", res.text);
    let res = adjust(
        &app,
        s.contest_id,
        &both,
        json!({ "action": "resume" }),
        &s.admin,
    )
    .await;
    assert_eq!(res.body["changed"], 2, "{}", res.text);
    // Setting what they already have changes nothing and logs nothing.
    let res = adjust(
        &app,
        s.contest_id,
        &both,
        json!({ "action": "set_extra_time", "seconds": 300 }),
        &s.admin,
    )
    .await;
    assert_eq!(res.body["changed"], 0, "{}", res.text);

    let log_path = format!(
        "{}/{}/participants/time-log",
        routes::CONTESTS,
        s.contest_id
    );
    let log = app.get_with_token(&log_path, &s.admin).await;
    assert_eq!(log.status, 200, "{}", log.text);
    assert_eq!(log.body["pagination"]["total"], 6, "{}", log.text);
    let newest = &log.body["data"][0];
    assert_eq!(newest["kind"], "resume", "{}", log.text);
    assert_eq!(newest["actor_username"], "admin1", "{}", log.text);
    assert_eq!(newest["reason"], "test", "{}", log.text);
    let oldest = &log.body["data"][5];
    assert_eq!(oldest["kind"], "extra_time", "{}", log.text);
    assert_eq!(oldest["before_seconds"], 0, "{}", log.text);
    assert_eq!(oldest["after_seconds"], 300, "{}", log.text);
    let theirs = app
        .get_with_token(&format!("{log_path}?user_id={}", s.late_id), &s.admin)
        .await;
    assert_eq!(theirs.body["pagination"]["total"], 3, "{}", theirs.text);
    assert_eq!(
        theirs.body["data"][0]["username"], "team2",
        "{}",
        theirs.text
    );
}

/// A late starter reads none of the contest's problems before their own
/// start, in the contest's list or one by one.
#[tokio::test]
async fn a_late_starter_reads_no_problem_before_their_own_start() {
    let app = TestApp::spawn().await;
    let s = setup(&app).await;
    // The contest started an hour ago; 90 minutes late starts in 30.
    let res = set_offset(&app, &s, 90 * 60).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let list = format!("{}/{}/problems", routes::CONTESTS, s.contest_id);
    let res = app.get_with_token(&list, &s.late).await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "CONTEST_TIME_NOT_STARTED", "{}", res.text);
    let res = app.get_with_token(&list, &s.on_time).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body.as_array().map(Vec::len), Some(1), "{}", res.text);
    let problem = format!("{list}/{}", s.problem_id);
    let res = app.get_with_token(&problem, &s.late).await;
    assert!(res.status == 403 || res.status == 404, "{}", res.text);
    let res = app.get_with_token(&problem, &s.on_time).await;
    assert_eq!(res.status, 200, "{}", res.text);

    // From their start on, they read them.
    let res = set_offset(&app, &s, 30 * 60).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app.get_with_token(&list, &s.late).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app.get_with_token(&problem, &s.late).await;
    assert_eq!(res.status, 200, "{}", res.text);
}

#[tokio::test]
async fn a_late_starter_reads_no_clarification_or_other_submission_before_their_own_start() {
    let app = TestApp::spawn().await;
    let s = setup(&app).await;
    let res = app
        .patch_with_token(
            &format!("{}/{}", routes::CONTESTS, s.contest_id),
            &json!({ "submissions_visible": true }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .post_with_token(
            &routes::contest_clarifications(s.contest_id),
            &json!({ "content": "Problem A is fixed", "clarification_type": "announcement" }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let res = app
        .post_with_token(
            &routes::contest_problem_submissions(s.contest_id, s.problem_id),
            &submission_body(),
            &s.on_time,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);

    // The contest started an hour ago; 90 minutes late starts in 30.
    let res = set_offset(&app, &s, 90 * 60).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let clarifications = routes::contest_clarifications(s.contest_id);
    let res = app.get_with_token(&clarifications, &s.late).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body["data"].as_array().map(Vec::len),
        Some(0),
        "{}",
        res.text
    );
    let res = app.get_with_token(&clarifications, &s.on_time).await;
    assert_eq!(
        res.body["data"].as_array().map(Vec::len),
        Some(1),
        "{}",
        res.text
    );
    let res = app
        .post_with_token(
            &clarifications,
            &json!({ "content": "When do I start?", "clarification_type": "question" }),
            &s.late,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "CONTEST_TIME_NOT_STARTED", "{}", res.text);
    let submissions = routes::contest_submissions(s.contest_id);
    let res = app.get_with_token(&submissions, &s.late).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body["data"].as_array().map(Vec::len),
        Some(0),
        "{}",
        res.text
    );

    // From their start on, they read them.
    let res = set_offset(&app, &s, 30 * 60).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app.get_with_token(&clarifications, &s.late).await;
    assert_eq!(
        res.body["data"].as_array().map(Vec::len),
        Some(1),
        "{}",
        res.text
    );
    let res = app.get_with_token(&submissions, &s.late).await;
    assert_eq!(
        res.body["data"].as_array().map(Vec::len),
        Some(1),
        "{}",
        res.text
    );
}

mod time_vs_submission {
    use super::*;
    use sea_orm::{
        ConnectionTrait, Database, DatabaseConnection, DbBackend, Statement, TransactionTrait,
    };
    use std::time::Duration;

    /// Resolves once some backend waits on a row lock.
    async fn a_backend_waits_on_a_lock(db: &DatabaseConnection) {
        loop {
            let n: i64 = db
                .query_one_raw(Statement::from_string(
                    DbBackend::Postgres,
                    "SELECT count(*) AS n FROM pg_stat_activity \
                     WHERE wait_event_type = 'Lock' AND datname = current_database()",
                ))
                .await
                .unwrap()
                .unwrap()
                .try_get("", "n")
                .unwrap();
            if n >= 1 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// A submission in flight while an organizer moves the contestant's
    /// start later waits for the change, then is refused on the new start: it
    /// is never recorded before it.
    #[tokio::test]
    async fn a_submission_in_flight_waits_for_an_offset_change_and_checks_the_new_start() {
        let app = TestApp::spawn().await;
        let s = setup(&app).await;
        let other = Database::connect(&app.state.config.database.url)
            .await
            .unwrap();
        // An offset change in progress, locked as
        // `services::participant_time` locks it: the contest row, then the
        // participant's.
        let change = other.begin().await.unwrap();
        change
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT 1 FROM contest WHERE id = $1 FOR UPDATE",
                [s.contest_id.into()],
            ))
            .await
            .unwrap();
        change
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT 1 FROM contest_user WHERE contest_id = $1 AND user_id = $2 FOR UPDATE",
                [s.contest_id.into(), s.late_id.into()],
            ))
            .await
            .unwrap();

        let submit = routes::contest_problem_submissions(s.contest_id, s.problem_id);
        let body = submission_body();
        let submission = app.post_with_token(&submit, &body, &s.late);
        tokio::pin!(submission);
        tokio::select! {
            res = &mut submission => panic!("the submission did not wait for the change: {}", res.text),
            r = tokio::time::timeout(Duration::from_secs(15), a_backend_waits_on_a_lock(&other)) => {
                r.expect("the submission should queue behind the participant's row lock");
            }
        }
        // The contest started an hour ago; 90 minutes late starts in 30.
        change
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE contest_user SET start_offset_seconds = 5400 \
                 WHERE contest_id = $1 AND user_id = $2",
                [s.contest_id.into(), s.late_id.into()],
            ))
            .await
            .unwrap();
        change.commit().await.unwrap();

        let res = submission.await;
        assert_eq!(res.status, 400, "{}", res.text);
        assert_eq!(res.body["code"], "CONTEST_TIME_NOT_STARTED", "{}", res.text);
        let recorded: i64 = other
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT count(*) AS n FROM submission WHERE contest_id = $1 AND user_id = $2",
                [s.contest_id.into(), s.late_id.into()],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "n")
            .unwrap();
        assert_eq!(recorded, 0);
    }

    /// An offset change while a submission is being written waits for it,
    /// then sees it and refuses.
    #[tokio::test]
    async fn an_offset_change_waits_for_a_submission_being_written_and_refuses() {
        let app = TestApp::spawn().await;
        let s = setup(&app).await;
        let other = Database::connect(&app.state.config.database.url)
            .await
            .unwrap();
        // A submission being written: the participant's row read FOR SHARE,
        // as the submit path reads it, and the row inserted, not committed.
        let write = other.begin().await.unwrap();
        write
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT 1 FROM contest_user WHERE contest_id = $1 AND user_id = $2 FOR SHARE",
                [s.contest_id.into(), s.late_id.into()],
            ))
            .await
            .unwrap();
        server::entity::submission::ActiveModel {
            files: Set(submission_body()["files"].clone()),
            language: Set("cpp".into()),
            user_id: Set(s.late_id),
            problem_id: Set(s.problem_id),
            contest_id: Set(Some(s.contest_id)),
            contest_type: Set("standard".into()),
            status: Set(common::SubmissionStatus::Queued),
            judge_epoch: Set(0),
            created_at: Set(chrono::Utc::now()),
            ..Default::default()
        }
        .insert(&write)
        .await
        .expect("insert submission");

        let change = set_offset(&app, &s, 600);
        tokio::pin!(change);
        tokio::select! {
            res = &mut change => panic!("the change did not wait for the submission: {}", res.text),
            r = tokio::time::timeout(Duration::from_secs(15), a_backend_waits_on_a_lock(&other)) => {
                r.expect("the change should queue behind the submission's row lock");
            }
        }
        write.commit().await.unwrap();

        let res = change.await;
        assert_eq!(res.status, 409, "{}", res.text);
        assert_eq!(
            res.body["code"], "START_OFFSET_AFTER_ACTIVITY",
            "{}",
            res.text
        );
    }

    /// The real offset change and a submission's real window check, in the
    /// order that deadlocks unless both lock the contest row first: the
    /// submission has checked its window under the participant's row lock,
    /// the change then locks the contest row and waits on the participant's,
    /// and the submission's insert takes the contest row through its foreign
    /// key. Neither is aborted: the insert commits and the change refuses.
    #[tokio::test]
    async fn an_offset_change_and_a_submission_take_the_rows_in_one_order() {
        let app = TestApp::spawn().await;
        let s = setup(&app).await;
        let other = Database::connect(&app.state.config.database.url)
            .await
            .unwrap();
        let contest_model = contest::Entity::find_by_id(s.contest_id)
            .one(&other)
            .await
            .unwrap()
            .unwrap();
        let contestant = server::extractors::auth::AuthUser {
            user_id: s.late_id,
            session_id: 0,
            username: "team2".into(),
            roles: vec![],
            permissions: vec![],
        };
        let write = other.begin().await.unwrap();
        server::utils::contest::lock_participant_window(
            &write,
            &contestant,
            &contest_model,
            chrono::Utc::now(),
        )
        .await
        .expect("the window is open");

        let change = set_offset(&app, &s, 600);
        tokio::pin!(change);
        tokio::select! {
            res = &mut change => panic!("the change did not wait for the submission: {}", res.text),
            r = tokio::time::timeout(Duration::from_secs(15), a_backend_waits_on_a_lock(&other)) => {
                r.expect("the change should queue behind the submission's locks");
            }
        }
        server::entity::submission::ActiveModel {
            files: Set(submission_body()["files"].clone()),
            language: Set("cpp".into()),
            user_id: Set(s.late_id),
            problem_id: Set(s.problem_id),
            contest_id: Set(Some(s.contest_id)),
            contest_type: Set("standard".into()),
            status: Set(common::SubmissionStatus::Queued),
            judge_epoch: Set(0),
            created_at: Set(chrono::Utc::now()),
            ..Default::default()
        }
        .insert(&write)
        .await
        .expect("the submission is written, not aborted as a deadlock");
        write.commit().await.unwrap();

        let res = change.await;
        assert_eq!(res.status, 409, "{}", res.text);
        assert_eq!(
            res.body["code"], "START_OFFSET_AFTER_ACTIVITY",
            "{}",
            res.text
        );
    }
}

/// A contest type that keeps wall-clock deadlines of its own refuses a
/// contestant's own clock as it refuses a contest pause; undoing one stays
/// open.
#[tokio::test]
async fn a_contest_of_a_type_that_keeps_its_own_time_refuses_a_contestants_own_clock() {
    let app = TestApp::spawn().await;
    let s = setup(&app).await;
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

    for change in [
        json!({ "action": "pause" }),
        json!({ "action": "add_extra_time", "seconds": 600 }),
        json!({ "action": "set_extra_time", "seconds": 600 }),
        json!({ "action": "set_late_start", "seconds": 600 }),
    ] {
        let res = adjust(&app, s.contest_id, &[s.late_id], change.clone(), &s.admin).await;
        assert_eq!(res.status, 409, "{change}: {}", res.text);
        assert_eq!(res.body["code"], "CONTEST_CLOCK_UNSUPPORTED", "{change}");
    }
    let res = adjust(
        &app,
        s.contest_id,
        &[s.late_id],
        json!({ "action": "set_extra_time", "seconds": 0 }),
        &s.admin,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
}
