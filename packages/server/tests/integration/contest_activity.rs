//! The contest activity review: who may read it, and the sign-ins, flags and
//! timeline it builds from what accounts did.

use crate::common::{TestApp, routes};
use serde_json::json;

fn review(contest_id: i32) -> String {
    format!("{}/{contest_id}/activity", routes::CONTESTS)
}

fn timeline(contest_id: i32, user_id: i64) -> String {
    format!("{}/{contest_id}/activity/{user_id}", routes::CONTESTS)
}

async fn user_id(app: &TestApp, token: &str) -> i64 {
    let me = app.get_with_token(routes::ME, token).await;
    assert_eq!(me.status, 200, "{}", me.text);
    me.body["id"].as_i64().expect("id")
}

#[tokio::test]
async fn only_reviewers_read_a_contests_activity() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let alice = app
        .create_user_with_role("alice", "pass1234", "contestant")
        .await;
    let cid = app.create_contest(&admin, "C1", true, false).await;
    app.register_for_contest(cid, &alice).await;
    let alice_id = user_id(&app, &alice).await;

    for path in [
        review(cid),
        timeline(cid, alice_id),
        format!("{}?q=ali", review(cid) + "/search"),
    ] {
        let denied = app.get_with_token(&path, &alice).await;
        assert_eq!(denied.status, 403, "{path}: {}", denied.text);
        let allowed = app.get_with_token(&path, &admin).await;
        assert_eq!(allowed.status, 200, "{path}: {}", allowed.text);
    }
}

#[tokio::test]
async fn the_review_flags_shared_addresses_and_wrong_passwords() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let alice = app
        .create_user_with_role("alice", "pass1234", "contestant")
        .await;
    let bob = app
        .create_user_with_role("bob", "pass1234", "contestant")
        .await;
    let cid = app.create_contest(&admin, "C1", true, false).await;
    app.register_for_contest(cid, &alice).await;
    app.register_for_contest(cid, &bob).await;
    let alice_id = user_id(&app, &alice).await;
    let bob_id = user_id(&app, &bob).await;

    let wrong = app
        .post_without_token(
            routes::LOGIN,
            &json!({ "username": "bob", "password": "wrong-password" }),
        )
        .await;
    assert_eq!(wrong.status, 401, "{}", wrong.text);

    let res = app.get_with_token(&review(cid), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["participant_count"], 2);

    let flags_of = |id: i64| -> Vec<String> {
        res.body["flagged"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["user_id"] == id)
            .map(|p| {
                p["flags"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|f| f["kind"].as_str().unwrap().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    };
    // Both signed in from the test client's one address.
    assert_eq!(flags_of(alice_id), ["shared_address"]);
    assert_eq!(flags_of(bob_id), ["shared_address", "failed_sign_ins"]);
    let shared = &res.body["shared_addresses"][0];
    assert_eq!(shared["user_count"], 2);
    assert_eq!(shared["shared_network"], false);

    let search = app
        .get_with_token(&format!("{}/search?q=AL", review(cid)), &admin)
        .await;
    assert_eq!(search.status, 200, "{}", search.text);
    let found: Vec<&str> = search
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["username"].as_str().unwrap())
        .collect();
    assert_eq!(found, ["alice"]);
}

#[tokio::test]
async fn a_timeline_shows_the_sign_in_and_the_submission_it_made() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let alice = app
        .create_user_with_role("alice", "pass1234", "contestant")
        .await;
    let cid = app.create_contest(&admin, "C1", true, false).await;
    let pid = app.create_problem(&admin, "P1").await;
    app.add_problem_to_contest(cid, pid, &admin).await;
    app.register_for_contest(cid, &alice).await;
    let alice_id = user_id(&app, &alice).await;
    let submit = app
        .post_with_token(
            &routes::contest_problem_submissions(cid, pid),
            &json!({
                "files": [{"filename": "main.cpp", "content": "int main() {}"}],
                "language": "cpp",
            }),
            &alice,
        )
        .await;
    assert_eq!(submit.status, 201, "{}", submit.text);
    let sid = submit.id();

    let res = app.get_with_token(&timeline(cid, alice_id), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let events = res.body["events"].as_array().unwrap();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["kind"], "signed_in");
    assert_eq!(events[0]["via"], "password");
    let session = events[0]["session_id"].clone();
    assert!(session.is_i64());
    let submission = &res.body["submissions"][0];
    assert_eq!(submission["id"], sid);
    // The submission names the session that sent it and where from.
    assert_eq!(submission["session_id"], session);
    assert_eq!(submission["client_addr"], events[0]["client_addr"]);

    let signed_out = app
        .post_with_token(routes::LOGOUT, &json!({}), &alice)
        .await;
    assert!(signed_out.status < 300, "{}", signed_out.text);
    let res = app.get_with_token(&timeline(cid, alice_id), &admin).await;
    let kinds: Vec<&str> = res.body["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["signed_in", "signed_out"]);
}
