//! The contest activity review: who may read it, and the leads, shared
//! addresses, devices, timeline pages and overlap it builds from what
//! accounts did.

use crate::common::{TestApp, routes};
use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

fn activity(contest_id: i32, rest: &str) -> String {
    format!("{}/{contest_id}/activity{rest}", routes::CONTESTS)
}

async fn user_id(app: &TestApp, token: &str) -> i64 {
    let me = app.get_with_token(routes::ME, token).await;
    assert_eq!(me.status, 200, "{}", me.text);
    me.body["id"].as_i64().expect("id")
}

async fn submit(app: &TestApp, token: &str, contest_id: i32, problem_id: i32) -> i64 {
    let res = app
        .post_with_token(
            &routes::contest_problem_submissions(contest_id, problem_id),
            &json!({
                "files": [{"filename": "main.cpp", "content": "int main() {}"}],
                "language": "cpp",
            }),
            token,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    res.body["id"].as_i64().unwrap()
}

fn kinds(entries: &Value) -> Vec<String> {
    entries
        .as_array()
        .unwrap()
        .iter()
        .map(|e| match e["type"].as_str().unwrap() {
            "event" => e["kind"].as_str().unwrap().to_owned(),
            other => other.to_owned(),
        })
        .collect()
}

/// A contest with an admin and `names` registered contestants, each signed
/// in once from the test client's one address.
async fn contest_with(app: &TestApp, names: &[&str]) -> (String, i32, Vec<(String, i64)>) {
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let cid = app.create_contest(&admin, "C1", true, false).await;
    let mut people = Vec::new();
    for name in names {
        let token = app
            .create_user_with_role(name, "pass1234", "contestant")
            .await;
        app.register_for_contest(cid, &token).await;
        let id = user_id(app, &token).await;
        people.push((token, id));
    }
    (admin, cid, people)
}

#[tokio::test]
async fn only_reviewers_read_a_contests_activity() {
    let app = TestApp::spawn().await;
    let (admin, cid, people) = contest_with(&app, &["alice", "bob"]).await;
    let (alice, alice_id) = &people[0];
    let bob_id = people[1].1;

    for path in [
        activity(cid, ""),
        activity(cid, "/flagged"),
        activity(cid, "/addresses"),
        activity(cid, "/search?q=ali"),
        activity(cid, &format!("/{alice_id}")),
        activity(cid, &format!("/timeline?user={alice_id}")),
        activity(cid, &format!("/overlap?first={alice_id}&second={bob_id}")),
    ] {
        let denied = app.get_with_token(&path, alice).await;
        assert_eq!(denied.status, 403, "{path}: {}", denied.text);
        let allowed = app.get_with_token(&path, &admin).await;
        assert_eq!(allowed.status, 200, "{path}: {}", allowed.text);
    }
}

#[tokio::test]
async fn the_review_counts_and_pages_its_leads() {
    let app = TestApp::spawn().await;
    let (admin, cid, people) = contest_with(&app, &["alice", "bob", "carol"]).await;
    let bob_id = people[1].1;

    let wrong = app
        .post_without_token(
            routes::LOGIN,
            &json!({ "username": "bob", "password": "wrong-password" }),
        )
        .await;
    assert_eq!(wrong.status, 401, "{}", wrong.text);

    let summary = app.get_with_token(&activity(cid, ""), &admin).await;
    assert_eq!(summary.status, 200, "{}", summary.text);
    assert_eq!(summary.body["participant_count"], 3);
    // All three signed in from the test client's one address.
    assert_eq!(summary.body["flagged_count"], 3);
    assert_eq!(summary.body["flag_counts"]["shared_address"], 3);
    assert_eq!(summary.body["flag_counts"]["failed_sign_ins"], 1);
    assert_eq!(summary.body["shared_address_count"], 1);
    assert_eq!(summary.body["shared_network_count"], 0);

    let first = app
        .get_with_token(&activity(cid, "/flagged?per_page=2"), &admin)
        .await;
    assert_eq!(first.status, 200, "{}", first.text);
    assert_eq!(first.body["data"].as_array().unwrap().len(), 2);
    assert_eq!(first.body["pagination"]["total"], 3);
    assert_eq!(first.body["pagination"]["total_pages"], 2);
    let second = app
        .get_with_token(&activity(cid, "/flagged?per_page=2&page=2"), &admin)
        .await;
    assert_eq!(second.body["data"].as_array().unwrap().len(), 1);
    // The page names every account it mentions.
    let named: Vec<i64> = first.body["people"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_i64().unwrap())
        .collect();
    assert_eq!(named.len(), 3, "{named:?}");

    let failed = app
        .get_with_token(&activity(cid, "/flagged?kind=failed_sign_ins"), &admin)
        .await;
    assert_eq!(failed.body["pagination"]["total"], 1);
    assert_eq!(failed.body["data"][0]["user_id"], bob_id);
    let kinds: Vec<&str> = failed.body["data"][0]["flags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["shared_address", "failed_sign_ins"]);

    let small = app
        .get_with_token(&activity(cid, "/addresses"), &admin)
        .await;
    assert_eq!(small.body["pagination"]["total"], 1);
    assert_eq!(small.body["data"][0]["user_count"], 3);
    let networks = app
        .get_with_token(&activity(cid, "/addresses?networks=true"), &admin)
        .await;
    assert_eq!(networks.body["pagination"]["total"], 0);

    let search = app
        .get_with_token(&activity(cid, "/search?q=AL"), &admin)
        .await;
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
async fn more_than_a_small_group_at_one_address_is_a_shared_network() {
    let app = TestApp::spawn().await;
    let (admin, cid, _) = contest_with(&app, &["u1", "u2", "u3", "u4", "u5"]).await;
    let summary = app.get_with_token(&activity(cid, ""), &admin).await;
    assert_eq!(summary.body["flagged_count"], 0);
    assert_eq!(summary.body["shared_network_count"], 1);
    let networks = app
        .get_with_token(&activity(cid, "/addresses?networks=true"), &admin)
        .await;
    let group = &networks.body["data"][0];
    assert_eq!(group["user_count"], 5);
    assert_eq!(group["shared_network"], true);
}

#[tokio::test]
async fn a_timeline_pages_merges_filters_and_jumps() {
    let app = TestApp::spawn().await;
    let (admin, cid, people) = contest_with(&app, &["alice", "bob"]).await;
    let (alice, alice_id) = &people[0];
    let (bob, bob_id) = &people[1];
    let pid = app.create_problem(&admin, "P1").await;
    app.add_problem_to_contest(cid, pid, &admin).await;
    let first = submit(&app, alice, cid, pid).await;
    submit(&app, bob, cid, pid).await;
    submit(&app, alice, cid, pid).await;

    let one = app
        .get_with_token(
            &activity(cid, &format!("/timeline?user={alice_id}")),
            &admin,
        )
        .await;
    assert_eq!(one.status, 200, "{}", one.text);
    assert_eq!(
        kinds(&one.body["data"]),
        ["signed_in", "submission", "submission"]
    );
    let sign_in = &one.body["data"][0];
    let submission = &one.body["data"][1];
    assert_eq!(submission["id"], first);
    // The submission names the session that sent it and where from.
    assert_eq!(submission["session_id"], sign_in["session_id"]);
    assert_eq!(submission["client_addr"], sign_in["client_addr"]);
    assert_eq!(submission["problem_title"], "P1");

    let both = app
        .get_with_token(
            &activity(
                cid,
                &format!("/timeline?user={alice_id}&with={bob_id}&per_page=2"),
            ),
            &admin,
        )
        .await;
    assert_eq!(both.body["pagination"]["total"], 5);
    assert_eq!(both.body["pagination"]["total_pages"], 3);
    assert_eq!(both.body["previous_at"], Value::Null);
    let page2 = app
        .get_with_token(
            &activity(
                cid,
                &format!("/timeline?user={alice_id}&with={bob_id}&per_page=2&page=2"),
            ),
            &admin,
        )
        .await;
    // The page knows the time of the entry before it.
    assert_eq!(page2.body["previous_at"], both.body["data"][1]["at"]);
    let users: Vec<i64> = page2.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["user_id"].as_i64().unwrap())
        .collect();
    assert_eq!(users.len(), 2);

    let only_submissions = app
        .get_with_token(
            &activity(cid, &format!("/timeline?user={alice_id}&access=false")),
            &admin,
        )
        .await;
    assert_eq!(
        kinds(&only_submissions.body["data"]),
        ["submission", "submission"]
    );
    let elsewhere = app
        .get_with_token(
            &activity(
                cid,
                &format!("/timeline?user={alice_id}&address=203.0.113.9"),
            ),
            &admin,
        )
        .await;
    assert_eq!(elsewhere.body["pagination"]["total"], 0);

    // Jumping to the first submission's time opens its page and marks it.
    let at = submission["at"].as_str().unwrap();
    let jump = app
        .get_with_token(
            &activity(
                cid,
                &format!(
                    "/timeline?user={alice_id}&per_page=1&around={}",
                    urlencoding(at)
                ),
            ),
            &admin,
        )
        .await;
    assert_eq!(jump.status, 200, "{}", jump.text);
    assert_eq!(jump.body["pagination"]["page"], 2);
    assert_eq!(jump.body["focus_index"], 0);
    assert_eq!(jump.body["data"][0]["id"], first);
    // A time after everything lands on the last page.
    let late = app
        .get_with_token(
            &activity(
                cid,
                &format!(
                    "/timeline?user={alice_id}&per_page=2&around={}",
                    urlencoding("2099-01-01T00:00:00Z")
                ),
            ),
            &admin,
        )
        .await;
    assert_eq!(late.body["pagination"]["page"], 2);
    assert_eq!(late.body["focus_index"], Value::Null);
    let past_full_page = app
        .get_with_token(
            &activity(
                cid,
                &format!(
                    "/timeline?user={alice_id}&per_page=3&around={}",
                    urlencoding("2099-01-01T00:00:00Z")
                ),
            ),
            &admin,
        )
        .await;
    assert_eq!(past_full_page.body["pagination"]["page"], 1);
    assert_eq!(past_full_page.body["data"].as_array().unwrap().len(), 3);
    assert_eq!(past_full_page.body["focus_index"], Value::Null);

    let signed_out = app.post_with_token(routes::LOGOUT, &json!({}), alice).await;
    assert!(signed_out.status < 300, "{}", signed_out.text);
    let after = app
        .get_with_token(
            &activity(cid, &format!("/timeline?user={alice_id}&submissions=false")),
            &admin,
        )
        .await;
    assert_eq!(kinds(&after.body["data"]), ["signed_in", "signed_out"]);
}

fn urlencoding(value: &str) -> String {
    value.replace(':', "%3A").replace('+', "%2B")
}

#[tokio::test]
async fn a_contestant_shows_their_devices_and_leads() {
    let app = TestApp::spawn().await;
    let (admin, cid, people) = contest_with(&app, &["alice", "bob"]).await;
    let (alice, alice_id) = &people[0];
    let pid = app.create_problem(&admin, "P1").await;
    app.add_problem_to_contest(cid, pid, &admin).await;
    submit(&app, alice, cid, pid).await;
    // A second session of the same account.
    let again = app
        .post_without_token(
            routes::LOGIN,
            &json!({ "username": "alice", "password": "pass1234" }),
        )
        .await;
    assert_eq!(again.status, 200, "{}", again.text);

    let res = app
        .get_with_token(&activity(cid, &format!("/{alice_id}")), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let devices = res.body["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 2, "{devices:?}");
    assert_eq!(devices[0]["number"], 1);
    assert_eq!(devices[0]["via"], "password");
    assert_eq!(devices[0]["submissions"], 1);
    assert_eq!(devices[0]["addresses"].as_array().unwrap().len(), 1);
    assert_eq!(devices[1]["number"], 2);
    assert_eq!(devices[1]["submissions"], 0);
    assert_eq!(res.body["flags"][0]["kind"], "shared_address");
    assert_eq!(res.body["people"][0]["username"], "bob");

    let missing = app.get_with_token(&activity(cid, "/999999"), &admin).await;
    assert_eq!(missing.status, 404, "{}", missing.text);
}

#[tokio::test]
async fn the_overlap_names_shared_addresses_and_shared_solves() {
    let app = TestApp::spawn().await;
    let (admin, cid, people) = contest_with(&app, &["alice", "bob"]).await;
    let (alice_id, bob_id) = (people[0].1, people[1].1);
    let pid = app.create_problem(&admin, "P1").await;
    app.add_problem_to_contest(cid, pid, &admin).await;
    let res = app
        .get_with_token(
            &activity(cid, &format!("/overlap?first={alice_id}&second={bob_id}")),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["addresses"].as_array().unwrap().len(), 1);
    // Nothing was judged, so nothing is solved.
    assert_eq!(res.body["solves"], json!([]));

    submit(&app, &people[0].0, cid, pid).await;
    submit(&app, &people[1].0, cid, pid).await;
    app.db
        .execute_unprepared("UPDATE submission SET verdict = 'Accepted'")
        .await
        .unwrap();
    let res = app
        .get_with_token(
            &activity(cid, &format!("/overlap?first={alice_id}&second={bob_id}")),
            &admin,
        )
        .await;
    let solves = res.body["solves"].as_array().unwrap();
    assert_eq!(solves.len(), 1, "{solves:?}");
    assert_eq!(solves[0]["problem_title"], "P1");
    assert!(solves[0]["first_at"].as_str().unwrap() <= solves[0]["second_at"].as_str().unwrap());
}

#[tokio::test]
async fn an_account_with_no_part_in_the_contest_is_not_found() {
    let app = TestApp::spawn().await;
    let (admin, cid, people) = contest_with(&app, &["alice"]).await;
    let alice_id = people[0].1;
    let outsider = app
        .create_user_with_role("outsider", "pass1234", "contestant")
        .await;
    let outsider_id = user_id(&app, &outsider).await;
    let admin_id = user_id(&app, &admin).await;

    for other in [outsider_id, admin_id] {
        for path in [
            activity(cid, &format!("/{other}")),
            activity(cid, &format!("/timeline?user={other}&scope=all")),
            activity(cid, &format!("/timeline?user={alice_id}&with={other}")),
            activity(cid, &format!("/overlap?first={alice_id}&second={other}")),
            activity(cid, &format!("/overlap?first={other}&second={alice_id}")),
        ] {
            let res = app.get_with_token(&path, &admin).await;
            assert_eq!(res.status, 404, "{path}: {}", res.text);
        }
    }
}

#[tokio::test]
async fn a_page_past_the_end_is_the_last_page() {
    let app = TestApp::spawn().await;
    let (admin, cid, people) = contest_with(&app, &["alice", "bob", "carol"]).await;
    let alice_id = people[0].1;

    let timeline = app
        .get_with_token(
            &activity(cid, &format!("/timeline?user={alice_id}&page=99")),
            &admin,
        )
        .await;
    assert_eq!(timeline.status, 200, "{}", timeline.text);
    assert_eq!(timeline.body["pagination"]["page"], 1);
    assert_eq!(timeline.body["data"].as_array().unwrap().len(), 1);
    assert_eq!(timeline.body["previous_at"], Value::Null);

    for path in ["/flagged?per_page=2&page=99", "/addresses?page=99"] {
        let res = app.get_with_token(&activity(cid, path), &admin).await;
        assert_eq!(res.status, 200, "{path}: {}", res.text);
        let pagination = &res.body["pagination"];
        assert_eq!(pagination["page"], pagination["total_pages"], "{path}");
        assert!(!res.body["data"].as_array().unwrap().is_empty(), "{path}");
    }
}

#[tokio::test]
async fn an_overlap_needs_two_contestants() {
    let app = TestApp::spawn().await;
    let (admin, cid, people) = contest_with(&app, &["alice"]).await;
    let alice_id = people[0].1;
    let res = app
        .get_with_token(
            &activity(cid, &format!("/overlap?first={alice_id}&second={alice_id}")),
            &admin,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
}

#[tokio::test]
async fn an_address_pages_through_everyone_seen_at_it() {
    let app = TestApp::spawn().await;
    let names = ["u1", "u2", "u3", "u4", "u5", "u6", "u7"];
    let (admin, cid, _) = contest_with(&app, &names).await;
    let networks = app
        .get_with_token(&activity(cid, "/addresses?networks=true"), &admin)
        .await;
    let address = networks.body["data"][0]["address"]
        .as_str()
        .expect("address")
        .to_owned();

    let first = app
        .get_with_token(
            &activity(
                cid,
                &format!("/address?address={}&per_page=5", urlencoding(&address)),
            ),
            &admin,
        )
        .await;
    assert_eq!(first.status, 200, "{}", first.text);
    assert_eq!(first.body["pagination"]["total"], 7);
    let usernames: Vec<&str> = first.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["username"].as_str().unwrap())
        .collect();
    assert_eq!(usernames, ["u1", "u2", "u3", "u4", "u5"]);
    let second = app
        .get_with_token(
            &activity(
                cid,
                &format!(
                    "/address?address={}&per_page=5&page=2",
                    urlencoding(&address)
                ),
            ),
            &admin,
        )
        .await;
    assert_eq!(second.body["data"].as_array().unwrap().len(), 2);

    let nobody = app
        .get_with_token(&activity(cid, "/address?address=192.0.2.200"), &admin)
        .await;
    assert_eq!(nobody.body["pagination"]["total"], 0);

    let contestant = app
        .get_with_token(
            &activity(cid, &format!("/address?address={}", urlencoding(&address))),
            &app.create_user_with_role("eve", "pass1234", "contestant")
                .await,
        )
        .await;
    assert_eq!(contestant.status, 403, "{}", contestant.text);
}

/// Alice's timeline in `cid` after the contest is moved by `statements`,
/// with one failed sign-in half an hour ago, past the scheduled end and its
/// margin.
async fn late_event_kinds(statements: &[&str]) -> Vec<String> {
    let app = TestApp::spawn().await;
    let (admin, cid, people) = contest_with(&app, &["alice"]).await;
    let alice_id = people[0].1;
    let mut all = vec![
        format!(
            "UPDATE contest SET start_time = now() - interval '2 days', \
               end_time = now() - interval '3 hours' WHERE id = {cid}"
        ),
        format!(
            "INSERT INTO account_event (user_id, kind, client_addr, at) VALUES \
             ({alice_id}, 'sign_in_failed', '192.0.2.7', now() - interval '30 minutes')"
        ),
    ];
    all.extend(
        statements
            .iter()
            .map(|s| s.replace("{cid}", &cid.to_string())),
    );
    for stmt in all {
        app.db.execute_unprepared(&stmt).await.unwrap();
    }
    let res = app
        .get_with_token(
            &activity(cid, &format!("/timeline?user={alice_id}")),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    kinds(&res.body["data"])
}

#[tokio::test]
async fn the_timeline_runs_to_the_end_a_pause_moved() {
    assert!(
        !late_event_kinds(&[])
            .await
            .contains(&"sign_in_failed".to_owned())
    );
    let moved = late_event_kinds(&[
        "INSERT INTO contest_pause (contest_id, started_at, ended_at, reason) \
         VALUES ({cid}, date_trunc('milliseconds', now() - interval '47 hours'), \
                 date_trunc('milliseconds', now() - interval '43 hours'), '')",
    ])
    .await;
    assert!(
        moved.contains(&"sign_in_failed".to_owned()),
        "four hours of pause end it an hour from now: {moved:?}"
    );
}

#[tokio::test]
async fn the_timeline_runs_until_the_latest_starter_is_done() {
    let late = late_event_kinds(&[
        "UPDATE contest_user SET start_offset_seconds = 14400 WHERE contest_id = {cid}",
    ])
    .await;
    assert!(
        late.contains(&"sign_in_failed".to_owned()),
        "a contestant four hours late runs until an hour from now: {late:?}"
    );
}

#[tokio::test]
async fn the_sweep_drops_events_past_retention_for_accounts_that_never_return() {
    let app = TestApp::spawn().await;
    let (_admin, _cid, people) = contest_with(&app, &["alice"]).await;
    let alice_id = people[0].1;
    app.db
        .execute_unprepared(&format!(
            "INSERT INTO account_event (user_id, kind, client_addr, at) VALUES \
             ({alice_id}, 'sign_in_failed', '192.0.2.9', now() - interval '366 days'), \
             ({alice_id}, 'sign_in_failed', '192.0.2.9', now() - interval '364 days')"
        ))
        .await
        .unwrap();

    let deleted = server::services::account_activity::sweep_expired(&app.db)
        .await
        .unwrap();
    assert_eq!(deleted, 1);
    let left = app
        .db
        .query_one_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Postgres,
            format!(
                "SELECT count(*) AS n FROM account_event \
                 WHERE user_id = {alice_id} AND kind = 'sign_in_failed'"
            ),
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get::<i64>("", "n")
        .unwrap();
    assert_eq!(left, 1);
}
