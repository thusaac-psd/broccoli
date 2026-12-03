//! The admission capability works with opaque data and independent plugin policies.
use crate::common::TestApp;
use broccoli_server_sdk::types::*;
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;
use server::entity::{plugin_storage, submission, user};
use server::services::submission_feedback;

#[tokio::test]
async fn opaque_admission_is_atomic_plugin_scoped_and_invalidates_decision_snapshots() {
    let app = TestApp::spawn().await;
    let token = app
        .create_user_with_role("admission_admin", "pass1234", "admin")
        .await;
    let user_id = user::Entity::find()
        .filter(user::Column::Username.eq("admission_admin"))
        .one(&app.db)
        .await
        .unwrap()
        .unwrap()
        .id;
    let problem_id = app.create_problem(&token, "Opaque admission").await;
    let contest_id = app
        .create_contest(&token, "Opaque admission", true, false)
        .await;
    let owner = "opaque-format";
    let key = "arbitrary-document";
    let original = "opaque bytes, not a JSON object";
    plugin_storage::ActiveModel {
        plugin_id: Set(owner.into()),
        collection: Set("default".into()),
        key: Set(key.into()),
        data: Set(json!(original)),
        revision: Set(0),
        created_at: Set(Utc::now()),
    }
    .insert(&app.db)
    .await
    .unwrap();
    let admission = SubmissionAdmission {
        guard: SubmissionStorageGuard::from_snapshot(
            key,
            StorageSnapshot {
                value: original.into(),
                revision: 0,
            },
        ),
        feedback_key: "attempt-group".into(),
        metadata: json!({"format_owned": [1, "anything"]}),
        slot: Some(
            submission_feedback::observe_slot(&app.db, owner, "custom-slot")
                .await
                .unwrap()
                .token,
        ),
        latest_arrival_ms: None,
    };
    let new = submission::ActiveModel {
        user_id: Set(user_id),
        problem_id: Set(problem_id),
        contest_id: Set(Some(contest_id)),
        contest_type: Set("standard".into()),
        status: Set(common::SubmissionStatus::Queued),
        files: Set(json!([])),
        language: Set("cpp".into()),
        created_at: Set(Utc::now()),
        ..Default::default()
    };
    let requests = futures::future::join_all((0..8).map(|_| {
        submission_feedback::insert_admitted(&app.state, new.clone(), &admission, owner, None)
    }))
    .await;
    assert_eq!(requests.iter().filter(|r| r.is_ok()).count(), 1);
    let admitted = requests.into_iter().find_map(Result::ok).unwrap();
    let stored = plugin_storage::Entity::find_by_id((owner.into(), "default".into(), key.into()))
        .one(&app.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.data, json!(original));
    assert_eq!(stored.revision, 1);
    let record = submission_feedback::query(&app.db, owner, &SubmissionFeedbackQuery::default())
        .await
        .unwrap()
        .remove(0);
    assert_eq!(record.metadata, admission.metadata);
    assert_eq!(record.outcome, FeedbackOutcome::Pending);
    assert!(record.holds_slot());
    assert!(
        submission_feedback::query(&app.db, "other-owner", &SubmissionFeedbackQuery::default())
            .await
            .unwrap()
            .is_empty()
    );
    let public = SubmissionFeedbackAction::Release(ReleaseResult::Override {
        verdict: Verdict::Other("CustomOutcome".into()),
        score: 17.0,
    });
    assert!(
        submission_feedback::update(&app.db, "other-owner", admitted.id, &public)
            .await
            .is_err(),
        "foreign records must not be silent successes"
    );
    assert!(
        submission_feedback::update(&app.db, owner, -1, &public)
            .await
            .is_err()
    );
    let observed = submission_feedback::observe_slot(&app.db, owner, "custom-slot")
        .await
        .unwrap();
    assert_eq!(observed.pending.unwrap().submission_id, admitted.id);
    for expected in [
        FeedbackUpdateOutcome::Applied,
        FeedbackUpdateOutcome::AlreadyApplied,
    ] {
        assert_eq!(
            submission_feedback::update(
                &app.db,
                owner,
                admitted.id,
                &SubmissionFeedbackAction::ReleaseSlot
            )
            .await
            .unwrap(),
            expected
        );
    }
    assert!(
        submission_feedback::query(&app.db, owner, &SubmissionFeedbackQuery::default())
            .await
            .unwrap()[0]
            .is_withheld()
    );
    let releases = futures::future::join_all(
        (0..8).map(|_| submission_feedback::update(&app.db, owner, admitted.id, &public)),
    )
    .await;
    assert_eq!(
        releases
            .iter()
            .filter(|r| matches!(r, Ok(FeedbackUpdateOutcome::Applied)))
            .count(),
        1
    );
    assert_eq!(
        releases
            .iter()
            .filter(|r| matches!(r, Ok(FeedbackUpdateOutcome::AlreadyApplied)))
            .count(),
        7
    );
    assert!(
        submission_feedback::update(
            &app.db,
            owner,
            admitted.id,
            &SubmissionFeedbackAction::Release(ReleaseResult::Original)
        )
        .await
        .is_err()
    );
    assert!(
        submission_feedback::observe_slot(&app.db, owner, "custom-slot")
            .await
            .unwrap()
            .pending
            .is_none()
    );
    let feedback = submission_feedback::load(&app.state, &[admitted.id])
        .await
        .unwrap()
        .remove(&admitted.id)
        .unwrap();
    let mut value = json!({"status":"Judged","result":{"verdict":"Accepted","score":1}});
    let submission_feedback::Feedback::Published(result) = feedback else {
        panic!("released feedback is published: {feedback:?}");
    };
    submission_feedback::publish(&mut value, &result);
    assert_eq!(value["result"]["verdict"], "CustomOutcome");
    assert_eq!(value["result"]["score"], 17.0);
    assert!(
        submission_feedback::insert_admitted(&app.state, new.clone(), &admission, owner, None)
            .await
            .is_err(),
        "released slots must still reject stale admission hooks"
    );
    let mut next = admission.clone();
    next.slot = Some(
        submission_feedback::observe_slot(&app.db, owner, "custom-slot")
            .await
            .unwrap()
            .token,
    );
    submission_feedback::insert_admitted(&app.state, new.clone(), &next, owner, None)
        .await
        .unwrap();
    // The same contestant may hold another slot when their format requests it.
    next.slot = Some(
        submission_feedback::observe_slot(&app.db, owner, "independent-slot")
            .await
            .unwrap()
            .token,
    );
    submission_feedback::insert_admitted(&app.state, new.clone(), &next, owner, None)
        .await
        .unwrap();
    // Independent slots may use the same document observation; admissions
    // invalidate state writers, not other players' unchanged decisions.
    let mut opponent = next.clone();
    opponent.slot = Some(
        submission_feedback::observe_slot(&app.db, owner, "opponent-slot")
            .await
            .unwrap()
            .token,
    );
    submission_feedback::insert_admitted(&app.state, new.clone(), &opponent, owner, None)
        .await
        .unwrap();
    let mut page_query = SubmissionFeedbackQuery {
        limit: 1,
        ..Default::default()
    };
    let first_page = submission_feedback::query(&app.db, owner, &page_query)
        .await
        .unwrap();
    assert_eq!(first_page.len(), 1);
    assert_eq!(first_page[0].submission_id, admitted.id);
    page_query.after_id = admitted.id;
    page_query.limit = 0;
    let next_page = submission_feedback::query(&app.db, owner, &page_query)
        .await
        .unwrap();
    assert_eq!(next_page.len(), 1, "zero must remain a bounded query");
    assert!(next_page[0].submission_id > admitted.id);
    let mut expired = next.clone();
    expired.slot = None;
    expired.latest_arrival_ms = Some(0);
    assert!(
        submission_feedback::insert_admitted(&app.state, new, &expired, owner, None)
            .await
            .is_err()
    );
    let stored = plugin_storage::Entity::find_by_id((owner.into(), "default".into(), key.into()))
        .one(&app.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        stored.revision, 4,
        "expired admission must roll back its revision bump"
    );
    let data = json!({"long_key": 1, "a": [2, 3]});
    let mut object: plugin_storage::ActiveModel = stored.into();
    object.data = Set(data.clone());
    object.update(&app.db).await.unwrap();
    let cas = server::services::plugin_storage::compare_and_set;
    assert!(
        !cas(
            &app.db,
            owner,
            key,
            Some("arbitrary opaque bytes"),
            "new",
            Some(4)
        )
        .await
        .unwrap(),
        "non-JSON expectations must return a mismatch, not a database error"
    );
    assert!(
        !cas(&app.db, owner, key, Some(&data.to_string()), "new", Some(3))
            .await
            .unwrap(),
        "stale revisions must not replace the document"
    );
    assert!(
        cas(
            &app.db,
            owner,
            key,
            Some(&data.to_string()),
            "opaque replacement",
            Some(4)
        )
        .await
        .unwrap()
    );
    assert!(
        !cas(
            &app.db,
            "other-owner",
            key,
            Some("opaque replacement"),
            "new",
            Some(5)
        )
        .await
        .unwrap()
    );
}
