//! The post-contest report: who may read it, and what it counts.

use crate::common::{TestApp, routes};
use sea_orm::ConnectionTrait;
use serde_json::json;

fn report(contest_id: i32) -> String {
    format!("{}/{contest_id}/report", routes::CONTESTS)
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

async fn judge(app: &TestApp, id: i64, status: &str, verdict: Option<&str>) {
    let verdict = verdict.map_or("NULL".to_owned(), |v| format!("'{v}'"));
    app.db
        .execute_unprepared(&format!(
            "UPDATE submission SET status = '{status}', verdict = {verdict} WHERE id = {id}"
        ))
        .await
        .unwrap();
}

#[tokio::test]
async fn the_report_counts_participants_submissions_by_problem_and_outcome() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let cid = app.create_contest(&admin, "C1", true, false).await;
    let first = app.create_problem(&admin, "First").await;
    let second = app.create_problem(&admin, "Second").await;
    app.add_problem_to_contest(cid, first, &admin).await;
    let res = app
        .post_with_token(
            &routes::contest_problems(cid),
            &json!({ "problem_id": second, "label": "B" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let alice = app
        .create_user_with_role("alice", "pass1234", "contestant")
        .await;
    let bob = app
        .create_user_with_role("bob", "pass1234", "contestant")
        .await;
    let carol = app
        .create_user_with_role("carol", "pass1234", "contestant")
        .await;
    for token in [&alice, &bob, &carol] {
        app.register_for_contest(cid, token).await;
    }

    let a1 = submit(&app, &alice, cid, first).await;
    let a2 = submit(&app, &alice, cid, first).await;
    let b1 = submit(&app, &bob, cid, first).await;
    let b2 = submit(&app, &bob, cid, second).await;
    // Still queued: counted as being judged.
    submit(&app, &bob, cid, second).await;
    judge(&app, a1, "Judged", Some("WrongAnswer")).await;
    judge(&app, a2, "Judged", Some("Accepted")).await;
    judge(&app, b1, "CompilationError", None).await;
    judge(&app, b2, "Judged", Some("TimeLimitExceeded")).await;
    // Staff submit without registering; the report counts participants only.
    let staff = submit(&app, &admin, cid, first).await;
    judge(&app, staff, "Judged", Some("Accepted")).await;

    let res = app.get_with_token(&report(cid), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let body = &res.body;
    assert_eq!(body["participants"], 3);
    assert_eq!(body["submitters"], 2);
    assert_eq!(body["phase"], "running");

    let problems = body["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 2);
    let a = &problems[0];
    assert_eq!(a["problem_id"], first);
    assert_eq!(a["submissions"], 3);
    assert_eq!(a["attempted_users"], 2);
    assert_eq!(a["solved_users"], 1);
    assert!(a["first_solve_ms"].as_i64().unwrap() > 0);
    let mut outcomes: Vec<(String, i64)> = a["outcomes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            (
                o["outcome"].as_str().unwrap().to_owned(),
                o["count"].as_i64().unwrap(),
            )
        })
        .collect();
    outcomes.sort();
    assert_eq!(
        outcomes,
        [
            ("Accepted".to_owned(), 1),
            ("CompilationError".to_owned(), 1),
            ("WrongAnswer".to_owned(), 1),
        ]
    );
    let b = &problems[1];
    assert_eq!(b["submissions"], 2);
    assert_eq!(b["solved_users"], 0);
    assert!(b["first_solve_ms"].is_null());

    let buckets = body["timeline"]["buckets"].as_array().unwrap();
    assert!(buckets.len() <= 61, "{}", buckets.len());
    let total: i64 = buckets
        .iter()
        .map(|b| b["submissions"].as_i64().unwrap())
        .sum();
    let accepted: i64 = buckets
        .iter()
        .map(|b| b["accepted"].as_i64().unwrap())
        .sum();
    let pending: i64 = buckets.iter().map(|b| b["pending"].as_i64().unwrap()).sum();
    assert_eq!((total, accepted, pending), (5, 1, 1));

    // Disqualified, alice counts in nothing but the number of the disqualified.
    let me = app
        .get_with_token(&format!("{}/{cid}/me", routes::CONTESTS), &alice)
        .await;
    let res = app
        .post_with_token(
            &format!("{}/{cid}/participants/disqualification", routes::CONTESTS),
            &json!({"user_ids": [me.body["user_id"]], "disqualified": true, "reason": "Copied"}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app.get_with_token(&report(cid), &admin).await;
    let body = &res.body;
    assert_eq!(body["participants"], 2, "{}", res.text);
    assert_eq!(body["disqualified"], 1);
    assert_eq!(body["submitters"], 1);
    let a = &body["problems"][0];
    assert_eq!(a["submissions"], 1);
    assert_eq!(a["attempted_users"], 1);
    assert_eq!(a["solved_users"], 0);
    assert!(a["first_solve_ms"].is_null());

    // A pause moves the end the report gives.
    app.db
        .execute_unprepared(&format!(
            "UPDATE contest SET start_time = t.at, end_time = t.at + interval '2 hours', \
               pauses = jsonb_build_array(jsonb_build_object( \
                 'started_ms', (extract(epoch FROM t.at) * 1000)::bigint + 60000, \
                 'ended_ms', (extract(epoch FROM t.at) * 1000)::bigint + 660000)) \
             FROM (SELECT date_trunc('second', now()) - interval '1 hour' AS at) t \
             WHERE id = {cid}"
        ))
        .await
        .unwrap();
    let res = app.get_with_token(&report(cid), &admin).await;
    let at = |field: &str| {
        chrono::DateTime::parse_from_rfc3339(res.body[field].as_str().unwrap()).unwrap()
    };
    assert_eq!((at("end_time") - at("start_time")).num_minutes(), 130);
    assert_eq!(res.body["length_ms"], 2 * 60 * 60 * 1000);

    // Sent long after everyone's end, as staff who take part can: no board
    // time of the contest, so neither a count nor a slice.
    let bobs_before = res.body["problems"][0]["submissions"].as_i64().unwrap();
    app.db
        .execute_unprepared(&format!(
            "UPDATE submission SET created_at = now() + interval '30 days' WHERE id = {b1}"
        ))
        .await
        .unwrap();
    let res = app.get_with_token(&report(cid), &admin).await;
    assert_eq!(res.body["problems"][0]["submissions"], bobs_before - 1);
    assert!(res.body["timeline"]["buckets"].as_array().unwrap().len() <= 61);

    let denied = app.get_with_token(&report(cid), &alice).await;
    assert_eq!(denied.status, 403, "{}", denied.text);
    let missing = app.get_with_token(&report(cid + 1000), &admin).await;
    assert_eq!(missing.status, 404, "{}", missing.text);
}
