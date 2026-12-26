//! The claim fiber's in-flight cap counts, per server, the judgements it has
//! claimed and not finished. Uses a unique owner id so parallel tests that
//! share the database (and the fixture's own server id) cannot interfere.

use crate::common::{SpawnOptions, TestApp};
use common::SubmissionStatus;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use server::dispatcher::permits::DispatcherSemaphore;
use server::entity::{code_run, submission, submission_judgement, user};
use server::services::judging::refresh_leases;

async fn insert(
    app: &TestApp,
    problem_id: i32,
    user_id: i32,
    owner: Option<&str>,
    status: SubmissionStatus,
) {
    let sub = submission::ActiveModel {
        files: Set(serde_json::json!([{ "filename": "main.cpp", "content": "int main() {}" }])),
        language: Set("cpp".into()),
        user_id: Set(user_id),
        problem_id: Set(problem_id),
        contest_id: Set(None),
        contest_type: Set("standard".into()),
        status: Set(status),
        judge_epoch: Set(0),
        created_at: Set(chrono::Utc::now()),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert submission");
    submission_judgement::ActiveModel {
        submission_id: Set(sub.id),
        version: Set(1),
        is_current: Set(true),
        is_finalized: Set(status.is_terminal()),
        status: Set(status),
        owner_server_id: Set(owner.map(str::to_string)),
        created_at: Set(chrono::Utc::now()),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert judgement");
}

#[tokio::test]
async fn the_in_flight_cap_counts_only_this_servers_unfinished_judgements() {
    let app = TestApp::spawn_with_options(SpawnOptions {
        disable_claim_fiber: true,
        ..Default::default()
    })
    .await;
    let token = app
        .create_user_with_role("claim_cap_admin", "password123", "admin")
        .await;
    let user_id = user::Entity::find()
        .filter(user::Column::Username.eq("claim_cap_admin"))
        .one(&app.db)
        .await
        .unwrap()
        .unwrap()
        .id;
    let problem = app.create_problem(&token, "Claim cap").await;
    let me = format!("claim-cap-{}", uuid::Uuid::new_v4());
    let other = format!("claim-cap-other-{}", uuid::Uuid::new_v4());

    // Mine and still judging: counted.
    for status in [
        SubmissionStatus::Pending,
        SubmissionStatus::Compiling,
        SubmissionStatus::Running,
    ] {
        insert(&app, problem, user_id, Some(&me), status).await;
    }
    // Mine but finished, another server's, and not yet claimed: not counted.
    insert(&app, problem, user_id, Some(&me), SubmissionStatus::Judged).await;
    insert(
        &app,
        problem,
        user_id,
        Some(&me),
        SubmissionStatus::SystemError,
    )
    .await;
    insert(
        &app,
        problem,
        user_id,
        Some(&other),
        SubmissionStatus::Running,
    )
    .await;
    insert(&app, problem, user_id, None, SubmissionStatus::Queued).await;

    // A cap of 5 leaves room for 2: one is queued.
    let pass = server::dispatcher::claim::claim_once(&app.state, &me, 32, 5)
        .await
        .expect("claim pass");
    assert_eq!(pass.judgements, (1, 2), "{pass:?}");
    assert!(pass.held_back, "the cap held the pass back: {pass:?}");
}

/// A judging backlog that fills the cap's room does not starve code runs: each
/// pass claims a share of code runs before judgements, inside the cap.
#[tokio::test]
async fn a_judging_backlog_leaves_room_for_a_code_run() {
    let app = TestApp::spawn_with_options(SpawnOptions {
        disable_claim_fiber: true,
        ..Default::default()
    })
    .await;
    let token = app
        .create_user_with_role("claim_share_admin", "password123", "admin")
        .await;
    let user_id = user::Entity::find()
        .filter(user::Column::Username.eq("claim_share_admin"))
        .one(&app.db)
        .await
        .unwrap()
        .unwrap()
        .id;
    let problem = app.create_problem(&token, "Claim share").await;
    let me = format!("claim-share-{}", uuid::Uuid::new_v4());

    // Three in flight under a cap of 5: room for 2, and more judgements
    // queued than that.
    for _ in 0..3 {
        insert(&app, problem, user_id, Some(&me), SubmissionStatus::Running).await;
    }
    for _ in 0..3 {
        insert(&app, problem, user_id, None, SubmissionStatus::Queued).await;
    }
    let run = code_run::ActiveModel {
        files: Set(serde_json::json!([{ "filename": "main.cpp", "content": "int main() {}" }])),
        language: Set("cpp".into()),
        user_id: Set(user_id),
        problem_id: Set(problem),
        contest_type: Set("standard".into()),
        status: Set(SubmissionStatus::Queued),
        custom_test_cases: Set(serde_json::json!([])),
        created_at: Set(chrono::Utc::now()),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert code run");

    let pass = server::dispatcher::claim::claim_once(&app.state, &me, 32, 5)
        .await
        .expect("claim pass");
    assert_eq!(pass.code_runs.0, 1, "the code run is claimed: {pass:?}");
    assert_eq!(pass.judgements.0, 1, "judgements take the rest: {pass:?}");
    let run = code_run::Entity::find_by_id(run.id)
        .one(&app.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(run.owner_server_id.as_deref(), Some(me.as_str()));
}

/// A claimed judgement is live from its claim: while its dispatch waits for a
/// dispatcher permit (or prepares its input), the lease refresh keeps its
/// lease, so no peer steals work this server is about to dispatch.
#[tokio::test]
async fn a_claimed_judgement_keeps_its_lease_before_its_dispatch_starts() {
    let app = TestApp::spawn_with_options(SpawnOptions {
        disable_claim_fiber: true,
        ..Default::default()
    })
    .await;
    let token = app
        .create_user_with_role("claim_live_admin", "password123", "admin")
        .await;
    let user_id = user::Entity::find()
        .filter(user::Column::Username.eq("claim_live_admin"))
        .one(&app.db)
        .await
        .unwrap()
        .unwrap()
        .id;
    let problem = app.create_problem(&token, "Claim live").await;
    insert(&app, problem, user_id, None, SubmissionStatus::Queued).await;

    // One dispatcher permit, held for the whole test: the claimed judgement's
    // dispatch waits for it and never starts.
    let mut inner = (*app.state).clone();
    inner.dispatcher_permits = DispatcherSemaphore::new(true, 1, 8);
    let state = server::state::AppState::from(inner);
    state
        .dispatcher_permits
        .reserve()
        .unwrap()
        .spawn("hold", std::future::pending());
    let me = format!("claim-live-{}", uuid::Uuid::new_v4());
    let pass = server::dispatcher::claim::claim_once(&state, &me, 32, 0)
        .await
        .expect("claim pass");
    assert_eq!(pass.judgements.0, 1, "{pass:?}");

    let refreshed = refresh_leases(
        &app.db,
        &me,
        &state.registries.live_dispatches,
        Some(std::time::Duration::ZERO),
    )
    .await
    .unwrap();
    assert_eq!(refreshed.judgements, 1, "the waiting dispatch's lease");
}

/// Live submissions go first in the judgement claim, but a backlog of them
/// does not starve a rejudge: each pass claims a share of rejudges first.
#[tokio::test]
async fn a_live_backlog_leaves_room_for_a_rejudge() {
    let app = TestApp::spawn_with_options(SpawnOptions {
        disable_claim_fiber: true,
        ..Default::default()
    })
    .await;
    let token = app
        .create_user_with_role("claim_rejudge_admin", "password123", "admin")
        .await;
    let user_id = user::Entity::find()
        .filter(user::Column::Username.eq("claim_rejudge_admin"))
        .one(&app.db)
        .await
        .unwrap()
        .unwrap()
        .id;
    let problem = app.create_problem(&token, "Claim rejudge share").await;
    let me = format!("claim-rejudge-{}", uuid::Uuid::new_v4());

    // A submission judged before, rejudged to replace its result.
    insert(&app, problem, user_id, Some(&me), SubmissionStatus::Judged).await;
    let judged = submission_judgement::Entity::find()
        .filter(submission_judgement::Column::OwnerServerId.eq(me.as_str()))
        .one(&app.db)
        .await
        .unwrap()
        .unwrap();
    // More live submissions queued than one pass takes, all before it.
    for _ in 0..10 {
        insert(&app, problem, user_id, None, SubmissionStatus::Queued).await;
    }
    let rejudge = submission_judgement::ActiveModel {
        submission_id: Set(judged.submission_id),
        version: Set(2),
        is_current: Set(false),
        apply_when_final: Set(true),
        status: Set(SubmissionStatus::Queued),
        triggered_by_user_id: Set(Some(user_id)),
        created_at: Set(chrono::Utc::now()),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert rejudge");

    let pass = server::dispatcher::claim::claim_once(&app.state, &me, 8, 0)
        .await
        .expect("claim pass");
    assert_eq!(
        pass.judgements.0, 8,
        "the whole batch is judgements: {pass:?}"
    );
    let rejudge = submission_judgement::Entity::find_by_id(rejudge.id)
        .one(&app.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        rejudge.owner_server_id.as_deref(),
        Some(me.as_str()),
        "the rejudge took its share though it arrived last"
    );
}
