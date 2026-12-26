//! The qualifier places submissions on the contest's clock: a pause is left
//! out of their times, and a submission in the window a pause moved past the
//! scheduled end counts.

use chrono::{Duration, Utc};
use common::{SubmissionStatus, Verdict};
use sea_orm::{ActiveModelTrait, EntityTrait, Set};
use serde_json::json;
use server::entity::{contest, contest_pause, submission, submission_judgement};

use crate::common::E2eTestApp;

pub(crate) async fn seed_accepted(
    app: &E2eTestApp,
    user_id: i32,
    problem_id: i32,
    contest_id: i32,
    created_at: chrono::DateTime<Utc>,
) -> i32 {
    let row = submission::ActiveModel {
        files: Set(json!([{ "filename": "main.cpp", "content": "int main() {}" }])),
        language: Set("cpp".into()),
        user_id: Set(user_id),
        problem_id: Set(problem_id),
        contest_id: Set(Some(contest_id)),
        contest_type: Set("codelink-qualifier".into()),
        status: Set(SubmissionStatus::Judged),
        verdict: Set(Some(Verdict::Accepted)),
        score: Set(Some(1.0)),
        judge_epoch: Set(1),
        max_judge_epoch: Set(1),
        created_at: Set(created_at),
        judged_at: Set(Some(created_at)),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert submission");
    submission_judgement::ActiveModel {
        submission_id: Set(row.id),
        version: Set(1),
        is_current: Set(true),
        is_finalized: Set(true),
        triggered_by_user_id: Set(None),
        status: Set(SubmissionStatus::Judged),
        verdict: Set(Some(Verdict::Accepted)),
        score: Set(Some(1.0)),
        judge_epoch: Set(1),
        created_at: Set(created_at),
        finalized_at: Set(Some(created_at)),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert judgement");
    row.id
}

pub(crate) async fn user_id(app: &E2eTestApp, username: &str) -> i32 {
    use sea_orm::{ColumnTrait, QueryFilter};
    server::entity::user::Entity::find()
        .filter(server::entity::user::Column::Username.eq(username))
        .one(&app.db)
        .await
        .expect("query user")
        .expect("user exists")
        .id
}

#[tokio::test(flavor = "multi_thread")]
async fn qualifier_times_leave_out_a_pause_and_count_the_moved_window() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("qclock_admin", "password", "admin")
        .await;
    let early = app
        .create_authenticated_user("qclock_early", "password")
        .await;
    let late = app
        .create_authenticated_user("qclock_late", "password")
        .await;
    let contest_id = app
        .create_typed_contest(&admin, "Qualifier clock", "codelink-qualifier", true, true)
        .await;
    let problem = app.create_problem(&admin, "Qualifier clock A").await;
    app.add_problem_to_contest_with_label(contest_id, problem, "A", &admin)
        .await;
    app.register_for_contest(contest_id, &early).await;
    app.register_for_contest(contest_id, &late).await;

    // Scheduled for 60 minutes from wall minute 0, and paused from minute 30
    // to minute 100: it ends at minute 130. Now is minute 120.
    let now = Utc::now();
    let now = now - Duration::nanoseconds(i64::from(now.timestamp_subsec_nanos()));
    let start = now - Duration::minutes(120);
    let at = |m: i64| start + Duration::minutes(m);
    let mut row: contest::ActiveModel = contest::Entity::find_by_id(contest_id)
        .one(&app.db)
        .await
        .expect("query contest")
        .expect("contest exists")
        .into();
    row.start_time = Set(start);
    row.end_time = Set(at(60));
    row.activate_time = Set(Some(at(-1)));
    row.deactivate_time = Set(None);
    row.update(&app.db).await.expect("schedule the contest");
    contest_pause::ActiveModel {
        contest_id: Set(contest_id),
        started_at: Set(at(30)),
        ended_at: Set(Some(at(100))),
        paused_by: Set(None),
        resumed_by: Set(None),
        reason: Set("outage".into()),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("record the pause");

    // Minute 20 is contest minute 20; minute 110, past the scheduled end, is
    // contest minute 40.
    let early_id = user_id(&app, "qclock_early").await;
    let late_id = user_id(&app, "qclock_late").await;
    seed_accepted(&app, early_id, problem, contest_id, at(20)).await;
    let late_submission = seed_accepted(&app, late_id, problem, contest_id, at(110)).await;

    let res = app
        .get_with_token(
            &format!(
                "/api/v1/p/codelink-qualifier/api/plugins/codelink-qualifier/contests/{contest_id}/standings"
            ),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let rows = res.body["rows"].as_array().expect("rows");
    let cell = |uid: i32| {
        rows.iter()
            .find(|r| r["user_id"] == uid)
            .unwrap_or_else(|| panic!("a row for {uid}: {}", res.text))["problems"]
            [problem.to_string()]
        .clone()
    };
    assert_eq!(cell(early_id)["time_seconds"], 20 * 60, "{}", res.text);
    assert_eq!(cell(late_id)["time_seconds"], 40 * 60, "{}", res.text);
    assert_eq!(
        cell(late_id)["submission_id"],
        late_submission,
        "{}",
        res.text
    );
}
