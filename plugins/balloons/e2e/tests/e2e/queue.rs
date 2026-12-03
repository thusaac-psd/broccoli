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

/// Every balloon `token` can see, each with its team, from the board's lists.
async fn everything(app: &E2eTestApp, c: &Contest, token: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for view in ["queue", "mine"] {
        let page = list(app, c, token, &format!("teams?view={view}")).await;
        for card in page["data"].as_array().expect("data") {
            for b in card["balloons"].as_array().expect("balloons") {
                let mut b = b.clone();
                b["team"] = card["team"].clone();
                b["has"] = card["has"].clone();
                out.push(b);
            }
        }
    }
    for view in ["out", "fetch", "delivered"] {
        let page = list(app, c, token, &format!("balloons?view={view}")).await;
        out.extend(page["data"].as_array().expect("data").iter().cloned());
    }
    out
}

async fn list(app: &E2eTestApp, c: &Contest, token: &str, path: &str) -> Value {
    let size = if path.contains("per_page") {
        ""
    } else {
        "&per_page=100"
    };
    let res = app
        .get_with_token(&format!("{BALLOONS}/{}/{path}{size}", c.id), token)
        .await;
    assert_eq!(res.status, 200, "{path}: {}", res.text);
    res.body
}

async fn balloon(
    app: &E2eTestApp,
    c: &Contest,
    token: &str,
    user: i32,
    problem: i32,
) -> Option<Value> {
    everything(app, c, token)
        .await
        .into_iter()
        .find(|b| b["user_id"] == user && b["problem_id"] == problem)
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
    assert_eq!(b["counts"]["waiting"], 2, "{b}");
    assert_eq!(b["counts"]["waiting_teams"], 2, "{b}");
    let one = balloon(&app, &c, &runner, first_id, a)
        .await
        .expect("first solve has a balloon");
    assert_eq!(one["state"], "waiting", "{one}");
    assert_eq!(one["first_solve"], true, "{one}");
    assert_eq!(one["team"]["seat"], "A1", "{one}");
    let two = balloon(&app, &c, &runner, second_id, a)
        .await
        .expect("second solve has a balloon");
    assert_eq!(two["first_solve"], false, "{two}");
    let found = list(&app, &c, &runner, "teams?view=queue&q=a2").await;
    assert_eq!(
        found["pagination"]["total"], 1,
        "a search finds one seat: {found}"
    );
    assert_eq!(found["data"][0]["user_id"], second_id, "{found}");
    let paged = list(&app, &c, &runner, "teams?view=queue&page=2&per_page=1").await;
    assert_eq!(paged["pagination"]["total_pages"], 2, "{paged}");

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
    assert_eq!(b["counts"]["delivered"], 1, "{b}");
    let desk = list(&app, &c, &other, "balloons?view=delivered&q=flow_runner").await;
    assert_eq!(
        desk["data"][0]["user_id"], first_id,
        "the desk finds it by runner: {desk}"
    );

    set_verdict(&app, solved, "WrongAnswer").await;
    let gone = balloon(&app, &c, &runner, first_id, a)
        .await
        .expect("a delivered balloon to fetch back");
    assert_eq!(gone["state"], "revoked", "{gone}");
    assert_eq!(board(&app, &c, &runner).await["counts"]["fetch"], 1);
    let next = balloon(&app, &c, &runner, second_id, a)
        .await
        .expect("still owed");
    assert_eq!(
        next["first_solve"], true,
        "the next solve becomes the first: {next}"
    );

    act(&app, &c, &runner, "retrieved", item(first_id, a)).await;
    assert!(balloon(&app, &c, &runner, first_id, a).await.is_none());
    let b = board(&app, &c, &runner).await;
    assert_eq!(b["counts"]["delivered"], 0, "{b}");
    assert_eq!(b["counts"]["fetch"], 0, "{b}");

    let res = app
        .get_with_token(&format!("{BALLOONS}/{}/teams?view=nope", c.id), &runner)
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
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

    assert!(
        balloon(&app, &c, &runner, id, a).await.is_none(),
        "a held balloon is counted, never listed: the list would show the frozen results"
    );
    let res = app
        .get_with_token(&format!("{BALLOONS}/{}/teams?view=held", c.id), &runner)
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    let b = board(&app, &c, &runner).await;
    assert_eq!(b["counts"]["held"], 1, "{b}");
    assert_eq!(b["counts"]["waiting"], 0, "{b}");
    assert!(b["hold_from"].is_number(), "{b}");
    let claim = act(&app, &c, &runner, "claim", item(id, a)).await;
    assert_eq!(claim[0]["state"], Value::Null, "{claim:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pause_moves_the_end_and_the_hold_window_with_the_contest() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "pause", 24 * 60, 0).await;
    let [a, _] = c.problems;
    // Scheduled to end ten minutes ago, but paused for half an hour after its
    // start: it ends twenty minutes from now.
    for stmt in [
        format!(
            "UPDATE contest SET start_time = now() - interval '2 hours', \
               end_time = now() - interval '10 minutes' WHERE id = {}",
            c.id
        ),
        format!(
            "INSERT INTO contest_pause (contest_id, started_at, ended_at, reason) \
             VALUES ({}, date_trunc('milliseconds', now() - interval '90 minutes'), \
                     date_trunc('milliseconds', now() - interval '60 minutes'), '')",
            c.id
        ),
    ] {
        app.db
            .execute_unprepared(&stmt)
            .await
            .expect("move the clock");
    }
    let (token, id) = team(&app, &c, "pause_team", "D4").await;
    let runner = app
        .create_user_with_permissions("pause_runner", "password", &["contest:assist"])
        .await;
    solve(&app, &c, &token, a).await;

    let b = board(&app, &c, &runner).await;
    assert_eq!(
        b["counts"]["waiting"], 1,
        "a solve after the scheduled end but before the moved one counts: {b}"
    );

    // The last thirty minutes of contest time began ten minutes ago.
    set_config(&app, &c, true, 30).await;
    let b = board(&app, &c, &runner).await;
    assert_eq!(b["counts"]["held"], 1, "{b}");
    let opens = b["hold_from"].as_f64().expect("hold_from");
    let expected = (chrono::Utc::now() - chrono::Duration::minutes(10)).timestamp() as f64;
    assert!(
        (opens - expected).abs() < 120.0,
        "the hold opens ten minutes ago, not forty: {b}"
    );
    assert!(balloon(&app, &c, &runner, id, a).await.is_none());
}

async fn set_config(app: &E2eTestApp, c: &Contest, enabled: bool, hold: i32) {
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{}/config/balloons/balloons", c.id),
            &json!({ "config": { "enabled": enabled, "hold_last_minutes": hold } }),
            &c.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_balloon_in_hand_is_delivered_after_the_hold_window_grows_over_it() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "late", 30, 0).await;
    let [a, _] = c.problems;
    let (token, id) = team(&app, &c, "late_team", "C3").await;
    let runner = app
        .create_user_with_permissions("late_runner", "password", &["contest:assist"])
        .await;
    solve(&app, &c, &token, a).await;
    let took = act(&app, &c, &runner, "claim", item(id, a)).await;
    assert_eq!(took[0]["state"], "claimed");

    // The organizer turns the hold on at the freeze, over a balloon in hand.
    set_config(&app, &c, true, 60).await;
    let done = act(&app, &c, &runner, "deliver", item(id, a)).await;
    assert_eq!(done[0]["state"], "delivered", "{done:?}");

    set_config(&app, &c, false, 60).await;
    let res = app
        .post_with_token(
            &format!("{BALLOONS}/{}/undeliver", c.id),
            &item(id, a),
            &runner,
        )
        .await;
    assert_eq!(
        res.status, 409,
        "no moves while balloons are off: {}",
        res.text
    );
    assert_eq!(res.body["code"], "balloons.BALLOONS_OFF", "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_result_still_in_flight_earns_no_balloon_and_a_removed_team_is_still_named() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "flight", 24 * 60, 0).await;
    let [a, b] = c.problems;
    let (token, id) = team(&app, &c, "flight_team", "D4").await;
    let runner = app
        .create_user_with_permissions("flight_runner", "password", &["contest:assist"])
        .await;
    let pending = solve(&app, &c, &token, b).await;
    app.db
        .execute_unprepared(&format!(
            "UPDATE submission SET status = 'Judging' WHERE id = {pending}"
        ))
        .await
        .expect("mark in flight");
    assert!(
        balloon(&app, &c, &runner, id, b).await.is_none(),
        "an Accepted verdict the host may still change earns nothing yet"
    );

    solve(&app, &c, &token, a).await;
    act(&app, &c, &runner, "deliver", item(id, a)).await;
    app.db
        .execute_unprepared(&format!(
            "DELETE FROM contest_user WHERE contest_id = {} AND user_id = {id}",
            c.id
        ))
        .await
        .expect("remove the team");
    let page = list(&app, &c, &runner, "balloons?view=fetch&room=Elsewhere").await;
    assert_eq!(page["pagination"]["total"], 1, "every room's: {page}");
    assert_eq!(page["data"][0]["team"]["username"], "flight_team", "{page}");
    assert_eq!(board(&app, &c, &runner).await["counts"]["fetch"], 1);

    // A runner who picked a room still gets a board when a balloon belongs
    // to a team with no room (removed here, or never seated).
    let res = app
        .get_with_token(&format!("{BALLOONS}/{}/board?room=Hall%20A", c.id), &runner)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["counts"]["fetch"], 1, "{}", res.text);
}
