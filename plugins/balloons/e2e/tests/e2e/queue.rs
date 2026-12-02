//! The runner's queue against a real server and database: balloons come
//! from accepted submissions, a claim is one runner's, a rejudge sends a
//! runner back for the balloon, and the hold window keeps late solves back.

use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use crate::common::E2eTestApp;

const BALLOONS: &str = "/api/v1/p/balloons/api/plugins/balloons/contests";

struct Contest {
    admin: String,
    id: i32,
    problems: [i32; 2],
}

/// A contest with problems A and B and balloons turned on, holding solves
/// in the last `hold` minutes of a contest that ends `ends_in` minutes from
/// now.
async fn contest(app: &E2eTestApp, tag: &str, ends_in: i64, hold: i32) -> Contest {
    let admin = app
        .create_user_with_role(&format!("{tag}_admin"), "password", "admin")
        .await;
    let end = chrono::Utc::now() + chrono::Duration::minutes(ends_in);
    let res = app
        .post_with_token(
            "/api/v1/contests",
            &json!({
                "title": format!("{tag} cup"),
                "description": "Balloons",
                "activate_time": "2020-01-01T00:00:00Z",
                "start_time": "2020-01-01T00:00:00Z",
                "end_time": end.to_rfc3339(),
                "is_public": true,
                "submissions_visible": false,
                "contest_type": app.profile.contest_type,
            }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let id = res.id();
    let a = app.create_problem(&admin, "Apples").await;
    let b = app.create_problem(&admin, "Bananas").await;
    app.add_problem_to_contest_with_label(id, a, "A", &admin)
        .await;
    app.add_problem_to_contest_with_label(id, b, "B", &admin)
        .await;
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{id}/config/balloons/balloons"),
            &json!({ "config": { "enabled": true, "hold_last_minutes": hold } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    Contest {
        admin,
        id,
        problems: [a, b],
    }
}

/// An enrolled contestant seated at `seat`, and their user id.
async fn team(app: &E2eTestApp, c: &Contest, name: &str, seat: &str) -> (String, i32) {
    let token = app.create_authenticated_user(name, "password").await;
    app.register_for_contest(c.id, &token).await;
    let id = app.get_with_token("/api/v1/auth/me", &token).await.id();
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{}/participants/{id}/seat", c.id),
            &json!({ "room": "Hall A", "seat": seat }),
            &c.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    (token, id)
}

/// A submission by `token` that the judges accepted. It is judged first and
/// its verdict then set by hand, so judging never writes over it.
async fn solve(app: &E2eTestApp, c: &Contest, token: &str, problem: i32) -> i32 {
    let id = app
        .create_contest_submission(c.id, problem, token, "cpp", "int main() {}")
        .await;
    app.wait_for_submission_terminal(id, token, 120).await;
    app.judging_idle().await;
    set_verdict(app, id, "Accepted").await;
    id
}

async fn set_verdict(app: &E2eTestApp, submission: i32, verdict: &str) {
    app.db
        .execute_unprepared(&format!(
            "UPDATE submission SET status = 'Judged', verdict = '{verdict}' WHERE id = {submission}"
        ))
        .await
        .expect("set verdict");
}

async fn board(app: &E2eTestApp, c: &Contest, token: &str) -> Value {
    let res = app
        .get_with_token(&format!("{BALLOONS}/{}/board", c.id), token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body
}

async fn act(app: &E2eTestApp, c: &Contest, token: &str, mv: &str, body: Value) -> Vec<Value> {
    let res = app
        .post_with_token(&format!("{BALLOONS}/{}/{mv}", c.id), &body, token)
        .await;
    assert_eq!(res.status, 200, "{mv}: {}", res.text);
    res.body["items"].as_array().expect("items").clone()
}

fn item(user: i32, problem: i32) -> Value {
    json!({ "items": [{ "user_id": user, "problem_id": problem }] })
}

fn balloon(board: &Value, user: i32, problem: i32) -> Option<Value> {
    board["active"]
        .as_array()
        .expect("active")
        .iter()
        .find(|b| b["user_id"] == user && b["problem_id"] == problem)
        .cloned()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_balloon_goes_from_solve_to_desk_and_back_after_a_rejudge() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "flow", 24 * 60, 0).await;
    let [a, _] = c.problems;
    let (first, first_id) = team(&app, &c, "flow_first", "A1").await;
    let (second, second_id) = team(&app, &c, "flow_second", "A2").await;
    let runner = app
        .create_user_with_permissions("flow_runner", "password", &["contest:assist"])
        .await;
    let other = app
        .create_user_with_permissions("flow_other", "password", &["contest:assist"])
        .await;

    let res = app
        .get_with_token(&format!("{BALLOONS}/{}/board", c.id), &first)
        .await;
    assert_eq!(res.status, 403, "contestants never see the queue");

    let solved = solve(&app, &c, &first, a).await;
    solve(&app, &c, &second, a).await;

    let b = board(&app, &c, &runner).await;
    let one = balloon(&b, first_id, a).expect("first solve has a balloon");
    assert_eq!(one["state"], "waiting", "{b}");
    assert_eq!(one["first_solve"], true, "{b}");
    let two = balloon(&b, second_id, a).expect("second solve has a balloon");
    assert_eq!(two["first_solve"], false, "{b}");
    assert_eq!(b["teams"][first_id.to_string()]["seat"], "A1", "{b}");

    let won = act(&app, &c, &runner, "claim", item(first_id, a)).await;
    assert_eq!(won[0]["state"], "claimed");
    let lost = act(&app, &c, &other, "claim", item(first_id, a)).await;
    assert_eq!(
        lost[0]["runner_name"], "flow_runner",
        "the second runner learns who has it: {lost:?}"
    );

    let done = act(&app, &c, &runner, "deliver", item(first_id, a)).await;
    assert_eq!(done[0]["state"], "delivered");
    let b = board(&app, &c, &runner).await;
    assert_eq!(b["delivered_count"], 1, "{b}");
    assert_eq!(b["delivered_by_team"][first_id.to_string()], json!([a]));

    set_verdict(&app, solved, "WrongAnswer").await;
    let b = board(&app, &c, &runner).await;
    let gone = balloon(&b, first_id, a).expect("a delivered balloon to fetch back");
    assert_eq!(gone["state"], "revoked", "{b}");
    assert_eq!(
        balloon(&b, second_id, a).expect("still owed")["first_solve"],
        true,
        "the next solve becomes the first: {b}"
    );

    act(&app, &c, &runner, "retrieved", item(first_id, a)).await;
    let b = board(&app, &c, &runner).await;
    assert!(balloon(&b, first_id, a).is_none(), "{b}");
    assert_eq!(b["delivered_count"], 0, "{b}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_solve_in_the_hold_window_waits_and_cannot_be_taken() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "hold", 30, 60).await;
    let [a, _] = c.problems;
    let (token, id) = team(&app, &c, "hold_team", "B2").await;
    let runner = app
        .create_user_with_permissions("hold_runner", "password", &["contest:assist"])
        .await;
    solve(&app, &c, &token, a).await;

    let b = board(&app, &c, &runner).await;
    assert_eq!(balloon(&b, id, a).expect("held")["state"], "held", "{b}");
    let claim = act(&app, &c, &runner, "claim", item(id, a)).await;
    assert_eq!(claim[0]["state"], Value::Null, "{claim:?}");
}
