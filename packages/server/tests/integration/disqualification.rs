//! A contestant's disqualification: the admin API, its log, and the state
//! contest types read from `contest_user`.

use crate::common::{TestApp, routes};
use sea_orm::ConnectionTrait;
use serde_json::json;

struct Setup {
    admin: String,
    contestant: String,
    alice: i32,
    bob: i32,
    contest_id: i32,
}

async fn setup(app: &TestApp) -> Setup {
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let contestant = app.create_authenticated_user("alice", "pass1234").await;
    let other = app.create_authenticated_user("bob", "pass1234").await;
    let contest_id = app
        .create_contest(&admin, "Disqualifications", true, true)
        .await;
    app.register_for_contest(contest_id, &contestant).await;
    app.register_for_contest(contest_id, &other).await;
    let id_of = |body: &serde_json::Value| body["user_id"].as_i64().expect("user id") as i32;
    let me = app
        .get_with_token(
            &format!("{}/{contest_id}/me", routes::CONTESTS),
            &contestant,
        )
        .await;
    let alice = id_of(&me.body);
    let me = app
        .get_with_token(&format!("{}/{contest_id}/me", routes::CONTESTS), &other)
        .await;
    let bob = id_of(&me.body);
    Setup {
        admin,
        contestant,
        alice,
        bob,
        contest_id,
    }
}

fn path(contest_id: i32, rest: &str) -> String {
    format!("{}/{contest_id}/participants/{rest}", routes::CONTESTS)
}

async fn set(
    app: &TestApp,
    s: &Setup,
    user_ids: &[i32],
    disqualified: bool,
    reason: &str,
) -> test_support::TestResponse {
    app.post_with_token(
        &path(s.contest_id, "disqualification"),
        &json!({ "user_ids": user_ids, "disqualified": disqualified, "reason": reason }),
        &s.admin,
    )
    .await
}

#[tokio::test]
async fn a_contestant_cannot_disqualify_or_read_disqualifications() {
    let app = TestApp::spawn().await;
    let s = setup(&app).await;
    let res = app
        .post_with_token(
            &path(s.contest_id, "disqualification"),
            &json!({ "user_ids": [s.bob], "disqualified": true, "reason": "x" }),
            &s.contestant,
        )
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app
        .get_with_token(
            &path(s.contest_id, &format!("{}/disqualification", s.alice)),
            &s.contestant,
        )
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app
        .get_with_token(&path(s.contest_id, "disqualification-log"), &s.contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
}

#[tokio::test]
async fn a_disqualification_needs_a_reason_and_a_participant() {
    let app = TestApp::spawn().await;
    let s = setup(&app).await;
    let res = set(&app, &s, &[s.alice], true, "   ").await;
    assert_eq!(res.status, 400, "{}", res.text);
    let res = set(&app, &s, &[], true, "copied").await;
    assert_eq!(res.status, 400, "{}", res.text);
    let res = set(&app, &s, &[s.alice], true, &"x".repeat(501)).await;
    assert_eq!(res.status, 400, "{}", res.text);
    // A user who is not enrolled: nothing changes, not even for the one who is.
    let res = set(&app, &s, &[s.alice, 999_999], true, "copied").await;
    assert_eq!(res.status, 404, "{}", res.text);
    let res = app
        .get_with_token(
            &path(s.contest_id, &format!("{}/disqualification", s.alice)),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(res.body["disqualification"].is_null(), "{}", res.text);
}

#[tokio::test]
async fn a_disqualification_is_kept_logged_and_reversible() {
    let app = TestApp::spawn().await;
    let s = setup(&app).await;

    let res = set(&app, &s, &[s.alice, s.bob], true, "  Copied code on B  ").await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["changed"], 2, "{}", res.text);
    let first = &res.body["participants"][0];
    assert_eq!(first["user_id"], s.alice);
    assert_eq!(first["disqualification"]["reason"], "Copied code on B");
    assert_eq!(first["disqualification"]["disqualified_by"], "admin1");

    // Again: nothing changes and the first reason stands.
    let res = set(&app, &s, &[s.alice], true, "another reason").await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["changed"], 0, "{}", res.text);
    assert_eq!(
        res.body["participants"][0]["disqualification"]["reason"],
        "Copied code on B"
    );

    // The roster and the participant list show it to organizers.
    let roster = app
        .get_with_token(&path(s.contest_id, "roster"), &s.admin)
        .await;
    assert_eq!(roster.status, 200, "{}", roster.text);
    let alice = roster.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["user_id"] == s.alice)
        .expect("alice on the roster");
    assert_eq!(alice["disqualification"]["disqualified_by"], "admin1");

    // Reinstating Bob leaves Alice disqualified.
    let res = set(&app, &s, &[s.bob], false, "Reviewed: independent work").await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["changed"], 1);
    assert!(res.body["participants"][0]["disqualification"].is_null());

    // The state contest types read.
    let rows: Vec<(i32, bool, Option<String>)> = stored_rows(&app, s.contest_id).await;
    assert_eq!(
        rows,
        vec![
            (s.alice, true, Some("Copied code on B".into())),
            (s.bob, false, None),
        ]
    );

    // The log, newest first, and one contestant's history.
    let log = app
        .get_with_token(&path(s.contest_id, "disqualification-log"), &s.admin)
        .await;
    assert_eq!(log.status, 200, "{}", log.text);
    let entries = log.body["data"].as_array().unwrap();
    assert_eq!(entries.len(), 3, "{}", log.text);
    assert_eq!(entries[0]["action"], "reinstate");
    assert_eq!(entries[0]["username"], "bob");
    assert_eq!(entries[0]["reason"], "Reviewed: independent work");
    assert_eq!(entries[0]["actor_username"], "admin1");
    let bob = app
        .get_with_token(
            &format!(
                "{}?user_id={}",
                path(s.contest_id, "disqualification-log"),
                s.bob
            ),
            &s.admin,
        )
        .await;
    let actions: Vec<&str> = bob.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert_eq!(actions, ["reinstate", "disqualify"]);
}

#[tokio::test]
async fn the_public_participant_list_never_shows_a_disqualification() {
    let app = TestApp::spawn().await;
    let s = setup(&app).await;
    let res = set(&app, &s, &[s.alice], true, "Copied").await;
    assert_eq!(res.status, 200, "{}", res.text);
    let list = app
        .get_with_token(
            &format!("{}/{}/participants", routes::CONTESTS, s.contest_id),
            &s.contestant,
        )
        .await;
    if list.status == 200 {
        assert!(!list.text.contains("disqualification"), "{}", list.text);
    }
    let list = app
        .get_with_token(
            &format!("{}/{}/participants", routes::CONTESTS, s.contest_id),
            &s.admin,
        )
        .await;
    assert_eq!(list.status, 200, "{}", list.text);
    assert!(list.text.contains("\"disqualification\""), "{}", list.text);
}

async fn stored_rows(app: &TestApp, contest_id: i32) -> Vec<(i32, bool, Option<String>)> {
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
    use server::entity::contest_user;
    contest_user::Entity::find()
        .filter(contest_user::Column::ContestId.eq(contest_id))
        .order_by_asc(contest_user::Column::UserId)
        .all(&app.db)
        .await
        .unwrap()
        .into_iter()
        .map(|r| {
            (
                r.user_id,
                r.disqualified_at.is_some(),
                r.disqualified_reason,
            )
        })
        .collect()
}

#[tokio::test]
async fn a_disqualified_participant_stays_until_reinstated() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let alice = app.create_authenticated_user("alice", "pass1234").await;
    let contest_id = app.create_contest(&admin, "Upcoming", true, true).await;
    app.db
        .execute_unprepared(&format!(
            "UPDATE contest SET start_time = now() + interval '1 day' WHERE id = {contest_id}"
        ))
        .await
        .unwrap();
    app.register_for_contest(contest_id, &alice).await;
    let me = app
        .get_with_token(&format!("{}/{contest_id}/me", routes::CONTESTS), &alice)
        .await;
    let id = me.body["user_id"].as_i64().expect("user id") as i32;
    let s = Setup {
        admin,
        contestant: alice,
        alice: id,
        bob: id,
        contest_id,
    };
    let res = set(&app, &s, &[id], true, "Copied code").await;
    assert_eq!(res.status, 200, "{}", res.text);

    let own = format!("{}/{contest_id}/register", routes::CONTESTS);
    let left = app.delete_with_token(&own, &s.contestant).await;
    assert_eq!(left.status, 409, "{}", left.text);
    assert_eq!(left.body["code"], "PARTICIPANT_DISQUALIFIED");
    let one = path(contest_id, &id.to_string());
    let removed = app.delete_with_token(&one, &s.admin).await;
    assert_eq!(removed.status, 409, "{}", removed.text);
    assert_eq!(stored_rows(&app, contest_id).await.len(), 1);

    let res = set(&app, &s, &[id], false, "Appeal upheld").await;
    assert_eq!(res.status, 200, "{}", res.text);
    let removed = app.delete_with_token(&one, &s.admin).await;
    assert_eq!(removed.status, 204, "{}", removed.text);
}
