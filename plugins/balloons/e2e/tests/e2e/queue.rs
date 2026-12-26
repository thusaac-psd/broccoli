//! The runner's queue against a real server and database: balloons come
//! from accepted submissions, a claim is one runner's, a rejudge sends a
//! runner back for the balloon, and the hold window keeps late solves back.

use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use crate::common::E2eTestApp;

pub(crate) const BALLOONS: &str = "/api/v1/p/balloons/api/plugins/balloons/contests";

pub(crate) struct Contest {
    pub(crate) admin: String,
    pub(crate) id: i32,
    pub(crate) problems: [i32; 2],
}

/// A contest with problems A and B and balloons turned on, holding solves
/// in the last `hold` minutes of a contest that ends `ends_in` minutes from
/// now.
pub(crate) async fn contest(app: &E2eTestApp, tag: &str, ends_in: i64, hold: i32) -> Contest {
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
pub(crate) async fn team(app: &E2eTestApp, c: &Contest, name: &str, seat: &str) -> (String, i32) {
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
pub(crate) async fn solve(app: &E2eTestApp, c: &Contest, token: &str, problem: i32) -> i32 {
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

/// The board as a runner's page shows it: the shared board with what the
/// runner carries. Tests change submissions and pauses with their own
/// statements, which no write of the plugin forgets, so it reads the board
/// fresh; [`the_runners_share_one_board_and_each_reads_their_own_at_once`]
/// checks the sharing itself.
async fn board(app: &E2eTestApp, c: &Contest, token: &str) -> Value {
    app.forget_shared_reads();
    let res = app
        .get_with_token(&format!("{BALLOONS}/{}/board", c.id), token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    with_mine(res.body, mine(app, c, token).await)
}

async fn mine(app: &E2eTestApp, c: &Contest, token: &str) -> Value {
    let res = app
        .get_with_token(&format!("{BALLOONS}/{}/mine", c.id), token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body
}

/// What the page's `withMine` does: the shared counts already hold the
/// runner's balloons in `out` and `fetch`.
fn with_mine(mut board: Value, mine: Value) -> Value {
    board["counts"]["mine"] = mine["mine"].clone();
    board["counts"]["mine_revoked"] = mine["mine_revoked"].clone();
    board["pickup"] = mine["pickup"].clone();
    board["me"] = mine["me"].clone();
    board
}

pub(crate) async fn act(
    app: &E2eTestApp,
    c: &Contest,
    token: &str,
    mv: &str,
    body: Value,
) -> Vec<Value> {
    let res = app
        .post_with_token(&format!("{BALLOONS}/{}/{mv}", c.id), &body, token)
        .await;
    assert_eq!(res.status, 200, "{mv}: {}", res.text);
    res.body["items"].as_array().expect("items").clone()
}

pub(crate) fn item(user: i32, problem: i32) -> Value {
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
    // A release from another runner, a retry or a stale page, leaves the
    // claim alone; the desk takes it back only by forcing it.
    let kept = act(&app, &c, &other, "release", item(first_id, a)).await;
    assert_eq!(kept[0]["state"], "claimed", "{kept:?}");
    assert_eq!(kept[0]["runner_name"], "flow_runner", "{kept:?}");
    let mut forced = item(first_id, a);
    forced["force"] = json!(true);
    let back = act(&app, &c, &other, "release", forced).await;
    assert_eq!(back[0]["state"], Value::Null, "{back:?}");
    let again = act(&app, &c, &runner, "claim", item(first_id, a)).await;
    assert_eq!(again[0]["state"], "claimed");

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

/// A contest that never set a hold holds the last hour, as the ICPC freeze
/// does by default, so balloons never give away a board frozen by default.
#[tokio::test(flavor = "multi_thread")]
async fn a_contest_that_never_set_a_hold_holds_the_last_hour() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "unset", 30, 0).await;
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{}/config/balloons/balloons", c.id),
            &json!({ "config": { "enabled": true } }),
            &c.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let [a, _] = c.problems;
    let (token, id) = team(&app, &c, "unset_team", "B3").await;
    let runner = app
        .create_user_with_permissions("unset_runner", "password", &["contest:assist"])
        .await;
    solve(&app, &c, &token, a).await;

    let b = board(&app, &c, &runner).await;
    assert_eq!(b["settings"]["hold_last_minutes"], 60, "{b}");
    assert!(b["hold_from"].is_number(), "{b}");
    assert_eq!(b["counts"]["held"], 1, "{b}");
    assert!(balloon(&app, &c, &runner, id, a).await.is_none());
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

/// `minutes` from `t0` as a SQL timestamp, to the millisecond the clock
/// keeps.
fn at(t0: chrono::DateTime<chrono::Utc>, minutes: i64) -> String {
    format!(
        "'{}'::timestamptz",
        (t0 + chrono::Duration::minutes(minutes))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    )
}

async fn run(app: &E2eTestApp, statements: &[String]) {
    for stmt in statements {
        app.db
            .execute_unprepared(stmt)
            .await
            .expect("move the clock");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pause_still_going_holds_the_end_open_until_it_is_resumed() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "open", 24 * 60, 0).await;
    let [a, b] = c.problems;
    let (token, id) = team(&app, &c, "open_team", "E5").await;
    let runner = app
        .create_user_with_permissions("open_runner", "password", &["contest:assist"])
        .await;
    let first = solve(&app, &c, &token, a).await;
    let second = solve(&app, &c, &token, b).await;

    // Scheduled to end thirty minutes ago; a twenty-minute pause moved that
    // to ten minutes ago, and a pause began fifteen minutes ago and still
    // goes. Both solves came after the scheduled end, the second during the
    // open pause.
    let t0 = chrono::Utc::now();
    run(
        &app,
        &[
            format!(
                "UPDATE contest SET start_time = {}, end_time = {} WHERE id = {}",
                at(t0, -120),
                at(t0, -30),
                c.id
            ),
            format!(
                "INSERT INTO contest_pause (contest_id, started_at, ended_at, reason) \
                 VALUES ({id}, {}, {}, ''), ({id}, {}, NULL, '')",
                at(t0, -100),
                at(t0, -80),
                at(t0, -15),
                id = c.id
            ),
            format!(
                "UPDATE submission SET created_at = {} WHERE id = {first}",
                at(t0, -20)
            ),
            format!(
                "UPDATE submission SET created_at = {} WHERE id = {second}",
                at(t0, -5)
            ),
        ],
    )
    .await;
    let board_now = board(&app, &c, &runner).await;
    assert_eq!(
        board_now["counts"]["waiting"], 2,
        "while it is paused the contest has not ended: {board_now}"
    );

    // Resumed after a minute: it ended nine minutes ago, before the second.
    run(
        &app,
        &[format!(
            "UPDATE contest_pause SET ended_at = {} WHERE contest_id = {} AND ended_at IS NULL",
            at(t0, -14),
            c.id
        )],
    )
    .await;
    let after = board(&app, &c, &runner).await;
    assert_eq!(after["counts"]["waiting"], 1, "{after}");
    assert!(balloon(&app, &c, &runner, id, a).await.is_some());
    assert!(
        balloon(&app, &c, &runner, id, b).await.is_none(),
        "a solve after the moved end earns nothing"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_late_starter_solves_on_their_own_clock() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "offset", 24 * 60, 0).await;
    let [a, b] = c.problems;
    let (on_time, on_time_id) = team(&app, &c, "offset_on_time", "F1").await;
    let (after, after_id) = team(&app, &c, "offset_after", "F3").await;
    let (late, late_id) = team(&app, &c, "offset_late", "F2").await;
    let runner = app
        .create_user_with_permissions("offset_runner", "password", &["contest:assist"])
        .await;
    let on_time_a = solve(&app, &c, &on_time, a).await;
    let on_time_b = solve(&app, &c, &on_time, b).await;
    let after_b = solve(&app, &c, &after, b).await;
    let late_a = solve(&app, &c, &late, a).await;
    let late_b = solve(&app, &c, &late, b).await;
    set_verdict(&app, late_b, "WrongAnswer").await;

    // Two hours long from two hours ago, so over ten minutes ago for whoever
    // started on time; the late team started half an hour late and runs
    // twenty more minutes. Every clock has passed minute 100.
    let t0 = chrono::Utc::now();
    run(
        &app,
        &[
            format!(
                "UPDATE contest SET start_time = {}, end_time = {} WHERE id = {}",
                at(t0, -130),
                at(t0, -10),
                c.id
            ),
            format!(
                "UPDATE contest_user SET start_offset_seconds = 1800 \
                 WHERE contest_id = {} AND user_id = {late_id}",
                c.id
            ),
            // A an hour in for the on-time team and forty minutes in for the
            // late one, ten minutes later on the wall clock.
            format!(
                "UPDATE submission SET created_at = {} WHERE id = {on_time_a}",
                at(t0, -70)
            ),
            format!(
                "UPDATE submission SET created_at = {} WHERE id = {late_a}",
                at(t0, -60)
            ),
            // B at minute 115 for the on-time team, which the late team can
            // still beat; five minutes ago, past the end, for the other.
            format!(
                "UPDATE submission SET created_at = {} WHERE id = {on_time_b}",
                at(t0, -15)
            ),
            format!(
                "UPDATE submission SET created_at = {} WHERE id IN ({after_b}, {late_b})",
                at(t0, -5)
            ),
        ],
    )
    .await;
    assert!(
        balloon(&app, &c, &runner, after_id, b).await.is_none(),
        "after the on-time team's end"
    );

    let first_of = |user: i32, problem: i32| {
        let app = &app;
        let c = &c;
        let runner = &runner;
        async move {
            balloon(app, c, runner, user, problem)
                .await
                .expect("the solve counts")["first_solve"]
                .as_bool()
                .expect("first_solve")
        }
    };
    assert!(
        first_of(late_id, a).await,
        "forty minutes in on their own clock beats sixty"
    );
    assert!(!first_of(on_time_id, a).await);
    assert!(
        !first_of(on_time_id, b).await,
        "minute 115 is held: the late team's clock has not passed it"
    );

    // The late team solves B at minute 95 of their own clock, inside their
    // window: theirs is the one first solve.
    set_verdict(&app, late_b, "Accepted").await;
    assert!(first_of(late_id, b).await);
    assert!(
        !first_of(on_time_id, b).await,
        "only one first solve goes out"
    );
}

pub(crate) async fn set_config(app: &E2eTestApp, c: &Contest, enabled: bool, hold: i32) {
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
    app.forget_shared_reads();
    let res = app
        .get_with_token(&format!("{BALLOONS}/{}/board?room=Hall%20A", c.id), &runner)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["counts"]["fetch"], 1, "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_balloon_a_runner_carries_when_its_solve_goes_is_brought_back_to_the_desk() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "carry", 24 * 60, 0).await;
    let [a, _] = c.problems;
    let (token, id) = team(&app, &c, "carry_team", "C1").await;
    let runner = app
        .create_user_with_permissions("carry_runner", "password", &["contest:assist"])
        .await;
    let other = app
        .create_user_with_permissions("carry_other", "password", &["contest:assist"])
        .await;
    let solved = solve(&app, &c, &token, a).await;
    act(&app, &c, &runner, "claim", item(id, a)).await;
    assert_eq!(board(&app, &c, &runner).await["counts"]["mine"], 1);

    set_verdict(&app, solved, "WrongAnswer").await;
    let b = board(&app, &c, &runner).await;
    assert_eq!(b["counts"]["mine"], 0, "it leaves the runner's list: {b}");
    assert_eq!(
        b["counts"]["mine_revoked"], 1,
        "and the runner is told they still carry it: {b}"
    );
    assert_eq!(b["counts"]["fetch"], 1, "{b}");
    let o = board(&app, &c, &other).await;
    assert_eq!(o["counts"]["mine_revoked"], 0, "{o}");
    assert_eq!(o["counts"]["fetch"], 1, "{o}");
    let line = balloon(&app, &c, &runner, id, a)
        .await
        .expect("a balloon to fetch back");
    assert_eq!(line["state"], "revoked", "{line}");
    assert_eq!(
        line["delivered_at"],
        Value::Null,
        "never handed over, so it is with the runner, not the team: {line}"
    );

    let gone = act(&app, &c, &runner, "deliver", item(id, a)).await;
    assert_eq!(
        gone[0]["state"], "claimed",
        "it cannot be delivered: {gone:?}"
    );
    act(&app, &c, &runner, "retrieved", item(id, a)).await;
    let b = board(&app, &c, &runner).await;
    assert_eq!(b["counts"]["mine_revoked"], 0, "{b}");
    assert_eq!(b["counts"]["fetch"], 0, "{b}");
}

/// Runners tap Take on the top of the same queue at once, each having
/// ticked the teams in their own order: every request is answered and every
/// balloon has exactly one runner.
#[tokio::test(flavor = "multi_thread")]
async fn the_runners_share_one_board_and_each_reads_their_own_at_once() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "share", 24 * 60, 0).await;
    let [a, b] = c.problems;
    let (token, id) = team(&app, &c, "share_team", "S1").await;
    let runner = app
        .create_user_with_permissions("share_runner", "password", &["contest:assist"])
        .await;
    let other = app
        .create_user_with_permissions("share_other", "password", &["contest:assist"])
        .await;
    solve(&app, &c, &token, a).await;
    solve(&app, &c, &token, b).await;
    app.forget_shared_reads();
    let url = format!("{BALLOONS}/{}/board", c.id);

    let seen = app.get_with_token(&url, &runner).await;
    assert_eq!(seen.status, 200, "{}", seen.text);
    assert_eq!(seen.body["counts"]["waiting"], 2, "{}", seen.text);
    assert!(
        seen.body.get("me").is_none(),
        "it names no runner: {}",
        seen.text
    );
    let theirs = app.get_with_token(&url, &other).await;
    assert_eq!(theirs.body, seen.body, "every runner reads the same board");

    // No forgetting from here: the claim, a write of the plugin's own,
    // makes the server read the board again.
    act(&app, &c, &runner, "claim", item(id, a)).await;
    let own = mine(&app, &c, &runner).await;
    assert_eq!(own["mine"], 1, "their own claim shows at once: {own}");
    assert_eq!(
        own["pickup"],
        json!([{ "problem_id": a, "count": 1 }]),
        "{own}"
    );
    assert_eq!(mine(&app, &c, &other).await["mine"], 0);
    let after = app.get_with_token(&url, &other).await;
    assert_eq!(after.body["counts"]["out"], 1, "{}", after.text);
    assert_eq!(after.body["counts"]["waiting"], 1, "{}", after.text);
    assert_eq!(after.body["counts"]["mine"], 0, "{}", after.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn runners_taking_the_same_balloons_at_once_in_any_order_each_get_an_answer() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "rush", 24 * 60, 0).await;
    let mut items = Vec::new();
    for n in 0..4 {
        let (token, id) = team(&app, &c, &format!("rush_team{n}"), &format!("R{n}")).await;
        for p in c.problems {
            solve(&app, &c, &token, p).await;
            items.push(json!({ "user_id": id, "problem_id": p }));
        }
    }
    let mut runners = Vec::new();
    for n in 0..4 {
        runners.push(
            app.create_user_with_permissions(
                &format!("rush_runner{n}"),
                "password",
                &["contest:assist"],
            )
            .await,
        );
    }
    let path = format!("{BALLOONS}/{}/claim", c.id);
    for round in 0..40 {
        // Each runner's own order: the list turned and, for half, reversed.
        let order = |n: usize| {
            let mut mine = items.clone();
            mine.rotate_left((n * 3 + round) % items.len());
            if n % 2 == 1 {
                mine.reverse();
            }
            json!({ "items": mine })
        };
        let bodies: Vec<Value> = (0..4).map(order).collect();
        let (r0, r1, r2, r3) = tokio::join!(
            app.post_with_token(&path, &bodies[0], &runners[0]),
            app.post_with_token(&path, &bodies[1], &runners[1]),
            app.post_with_token(&path, &bodies[2], &runners[2]),
            app.post_with_token(&path, &bodies[3], &runners[3]),
        );
        for res in [&r0, &r1, &r2, &r3] {
            assert_eq!(res.status, 200, "round {round}: {}", res.text);
        }
        let claimed = board(&app, &c, &c.admin).await;
        assert_eq!(
            claimed["counts"]["out"],
            items.len(),
            "round {round}: {claimed}"
        );
        assert_eq!(claimed["counts"]["waiting"], 0, "round {round}: {claimed}");
        let mut all = json!({ "items": items.clone() });
        all["force"] = json!(true);
        act(&app, &c, &c.admin, "release", all).await;
    }
}

/// The first solve waits for every submission made as early that is still
/// being judged, as on a scoreboard: a first-solve balloon that went out for
/// a later solve cannot come back.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_solve_waits_for_an_earlier_submission_still_being_judged() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "undecided", 24 * 60, 0).await;
    let [a, _] = c.problems;
    let (early, early_id) = team(&app, &c, "undecided_early", "A1").await;
    let (late, late_id) = team(&app, &c, "undecided_late", "A2").await;
    let desk = app
        .create_user_with_permissions("undecided_desk", "password", &["contest:assist"])
        .await;
    let undecided = solve(&app, &c, &early, a).await;
    solve(&app, &c, &late, a).await;
    let set_status = async |status: &str| {
        app.db
            .execute_unprepared(&format!(
                "UPDATE submission SET status = '{status}' WHERE id = {undecided}"
            ))
            .await
            .expect("set the status");
    };

    set_status("Judging").await;
    let owed = balloon(&app, &c, &desk, late_id, a)
        .await
        .expect("the later solve still earns its balloon");
    assert_eq!(owed["first_solve"], false, "{owed}");

    set_status("Judged").await;
    let first = balloon(&app, &c, &desk, early_id, a)
        .await
        .expect("the earlier solve has its balloon");
    assert_eq!(first["first_solve"], true, "{first}");
    set_verdict(&app, undecided, "WrongAnswer").await;
    let first = balloon(&app, &c, &desk, late_id, a)
        .await
        .expect("still owed");
    assert_eq!(first["first_solve"], true, "{first}");
}

/// A disqualified team's solves count for nothing here as on a scoreboard: no
/// balloon goes out for them, one that did is fetched back, and the first
/// solve is the next team's. A reinstated team is owed its balloons again.
#[tokio::test(flavor = "multi_thread")]
async fn a_disqualified_team_is_owed_no_balloon_and_holds_no_first_solve() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "dq", 24 * 60, 0).await;
    let [a, b] = c.problems;
    let (copier, copier_id) = team(&app, &c, "dq_copier", "A1").await;
    let (honest, honest_id) = team(&app, &c, "dq_honest", "A2").await;
    let admin = app
        .create_user_with_role("dq_desk", "password", "admin")
        .await;
    solve(&app, &c, &copier, a).await;
    solve(&app, &c, &copier, b).await;
    solve(&app, &c, &honest, a).await;
    act(&app, &c, &admin, "claim", item(copier_id, a)).await;
    act(&app, &c, &admin, "deliver", item(copier_id, a)).await;

    let disqualify = async |disqualified: bool| {
        let res = app
            .post_with_token(
                &format!("/api/v1/contests/{}/participants/disqualification", c.id),
                &json!({
                    "user_ids": [copier_id],
                    "disqualified": disqualified,
                    "reason": "Copied code",
                }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
    };

    disqualify(true).await;
    assert!(
        balloon(&app, &c, &admin, copier_id, b).await.is_none(),
        "a waiting balloon leaves the queue"
    );
    let out = balloon(&app, &c, &admin, copier_id, a)
        .await
        .expect("the delivered balloon is still listed");
    assert_eq!(out["state"], "revoked", "{out}");
    assert_eq!(out["reason"], "team_disqualified", "{out}");
    let owed = balloon(&app, &c, &admin, honest_id, a)
        .await
        .expect("the honest team is owed its balloon");
    assert_eq!(owed["first_solve"], true, "{owed}");

    disqualify(false).await;
    let back = balloon(&app, &c, &admin, copier_id, b)
        .await
        .expect("a reinstated team is owed its balloons");
    assert_eq!(back["state"], "waiting", "{back}");
}

/// Moves contest `c` to run from `from` to `to`, minutes from `t0`.
async fn run_from(
    app: &E2eTestApp,
    c: &Contest,
    t0: chrono::DateTime<chrono::Utc>,
    from: i64,
    to: i64,
) {
    run(
        app,
        &[format!(
            "UPDATE contest SET start_time = {}, end_time = {} WHERE id = {}",
            at(t0, from),
            at(t0, to),
            c.id
        )],
    )
    .await;
}

/// The board freezes from where its freeze opened, whatever the end moves
/// to, so balloons held before an extension stay held after it.
#[tokio::test(flavor = "multi_thread")]
async fn an_extension_during_the_hold_keeps_the_balloons_it_held() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "extend", 24 * 60, 60).await;
    let [a, _] = c.problems;
    let (token, _) = team(&app, &c, "extend_team", "A1").await;
    let runner = app
        .create_user_with_permissions("extend_runner", "password", &["contest:assist"])
        .await;
    let solved = solve(&app, &c, &token, a).await;
    let t0 = chrono::Utc::now();
    run(
        &app,
        &[format!(
            "UPDATE submission SET created_at = {} WHERE id = {solved}",
            at(t0, -5)
        )],
    )
    .await;

    // Extended an hour and a half before the end: the hold moves with it.
    run_from(&app, &c, t0, -210, 90).await;
    let before = board(&app, &c, &runner).await;
    assert_eq!(before["counts"]["waiting"], 1, "{before}");
    run_from(&app, &c, t0, -210, 120).await;
    let moved = board(&app, &c, &runner).await;
    let opened = |b: &Value| b["hold_from"].as_f64().expect("hold_from");
    assert_eq!(opened(&moved) - opened(&before), 1800.0, "{moved}");

    // Forty minutes before the end the hold is open, over the solve.
    run_from(&app, &c, t0, -260, 40).await;
    let held = board(&app, &c, &runner).await;
    assert_eq!(held["counts"]["held"], 1, "{held}");
    run_from(&app, &c, t0, -260, 100).await;
    let extended = board(&app, &c, &runner).await;
    assert_eq!(extended["counts"]["held"], 1, "{extended}");
    assert_eq!(extended["counts"]["waiting"], 0, "{extended}");
    assert_eq!(opened(&extended), opened(&held), "{extended}");

    // Another start is another contest: the hold is the last hour of it.
    run_from(&app, &c, t0, -200, 100).await;
    let restarted = board(&app, &c, &runner).await;
    assert_eq!(restarted["counts"]["held"], 0, "{restarted}");
    assert_eq!(restarted["counts"]["waiting"], 1, "{restarted}");
}

/// A hold opened by mistake would otherwise hold everything back to where it
/// opened: a hold of 0 forgets that, so the right number opens where it says.
#[tokio::test(flavor = "multi_thread")]
async fn a_hold_set_to_zero_and_then_right_opens_where_the_right_one_says() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "mistake", 24 * 60, 30).await;
    let [a, b] = c.problems;
    let (token, _) = team(&app, &c, "mistake_team", "A1").await;
    let early = solve(&app, &c, &token, a).await;
    let late = solve(&app, &c, &token, b).await;
    let t0 = chrono::Utc::now();
    run(
        &app,
        &[
            format!(
                "UPDATE submission SET created_at = {} WHERE id = {early}",
                at(t0, -60)
            ),
            format!(
                "UPDATE submission SET created_at = {} WHERE id = {late}",
                at(t0, -5)
            ),
        ],
    )
    .await;
    // Twenty minutes before the end of a contest of 280 minutes.
    run_from(&app, &c, t0, -260, 20).await;
    let held = async |hold: i32| {
        set_config(&app, &c, true, hold).await;
        let b = board(&app, &c, &c.admin).await;
        (
            b["counts"]["held"].as_i64().unwrap(),
            b["counts"]["waiting"].as_i64().unwrap(),
        )
    };
    assert_eq!(held(300).await, (2, 0), "the slip holds everything");
    assert_eq!(held(30).await, (2, 0), "a shorter hold lets go of nothing");
    assert_eq!(held(0).await, (0, 2), "0 ends the hold");
    assert_eq!(held(30).await, (1, 1), "30 holds the last 30 minutes");
}

/// Nobody has the balloons' page open: the result itself records where the
/// hold opened, and an extension keeps what it held.
#[tokio::test(flavor = "multi_thread")]
async fn a_result_in_the_hold_keeps_it_when_the_end_moves_before_anyone_looks() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "unseen", 24 * 60, 60).await;
    let [a, _] = c.problems;
    let (token, _) = team(&app, &c, "unseen_team", "A1").await;
    let t0 = chrono::Utc::now();
    run_from(&app, &c, t0, -260, 40).await;
    solve(&app, &c, &token, a).await;
    run_from(&app, &c, t0, -260, 100).await;
    let extended = board(&app, &c, &c.admin).await;
    assert_eq!(extended["counts"]["held"], 1, "{extended}");
    assert_eq!(extended["counts"]["waiting"], 0, "{extended}");
}

/// A server that made its tables before a balloon's row said where it was
/// delivered gains the columns when the plugin next loads.
#[tokio::test(flavor = "multi_thread")]
async fn a_balloon_table_without_the_seat_gains_it_when_the_plugin_loads() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "upgrade", 24 * 60, 0).await;
    let [a, _] = c.problems;
    let (token, id) = team(&app, &c, "upgrade_team", "A1").await;
    solve(&app, &c, &token, a).await;
    run(
        &app,
        &["DO $$ DECLARE t regclass; BEGIN \
               SELECT c.oid::regclass INTO STRICT t FROM pg_class c \
               WHERE c.relname = 'balloon' AND c.relkind = 'r'; \
               EXECUTE format('ALTER TABLE %s DROP COLUMN room, DROP COLUMN seat', t); \
             END $$"
            .to_string()],
    )
    .await;
    app.restart_plugins().await;
    let done = act(&app, &c, &c.admin, "deliver", item(id, a)).await;
    assert_eq!(done[0]["state"], "delivered", "{done:?}");
    let page = list(&app, &c, &c.admin, "balloons?view=delivered").await;
    assert_eq!(page["pagination"]["total"], 1, "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_board_says_whether_the_hold_was_saved() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "saved", 24 * 60, 45).await;
    let b = board(&app, &c, &c.admin).await;
    assert_eq!(b["settings"]["hold_saved"], true, "{b}");
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{}/config/balloons/balloons", c.id),
            &json!({ "config": { "enabled": true } }),
            &c.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let b = board(&app, &c, &c.admin).await;
    assert_eq!(b["settings"]["hold_saved"], false, "{b}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_team_with_no_room_is_in_the_queue_of_every_room() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "roomless", 24 * 60, 0).await;
    let [a, _] = c.problems;
    let (seated, seated_id) = team(&app, &c, "roomless_in", "A1").await;
    let (lost, lost_id) = team(&app, &c, "roomless_out", "A2").await;
    let (other, other_id) = team(&app, &c, "roomless_far", "B1").await;
    run(
        &app,
        &[
            format!("UPDATE contest_user SET room = NULL WHERE user_id = {lost_id}"),
            format!("UPDATE contest_user SET room = 'hall a' WHERE user_id = {seated_id}"),
            format!("UPDATE contest_user SET room = 'Hall B' WHERE user_id = {other_id}"),
        ],
    )
    .await;
    for token in [&seated, &lost, &other] {
        solve(&app, &c, token, a).await;
    }
    app.forget_shared_reads();
    let res = app
        .get_with_token(
            &format!("{BALLOONS}/{}/board?room=Hall%20A", c.id),
            &c.admin,
        )
        .await;
    assert_eq!(res.body["counts"]["waiting"], 2, "{}", res.text);
    assert_eq!(res.body["roomless_count"], 1, "{}", res.text);
    let queue = list(
        &app,
        &c,
        &c.admin,
        "teams?view=queue&sort=seat&room=Hall%20A",
    )
    .await;
    let users: Vec<_> = queue["data"]
        .as_array()
        .expect("data")
        .iter()
        .map(|card| card["user_id"].clone())
        .collect();
    assert_eq!(users, vec![json!(seated_id), json!(lost_id)], "{queue}");
    let by_label = list(&app, &c, &c.admin, "teams?view=queue&q=b").await;
    assert_eq!(
        by_label["pagination"]["total"], 1,
        "no team owes problem B; one sits in Hall B: {by_label}"
    );
    let res = app
        .get_with_token(&format!("{BALLOONS}/{}/teams?sort=nope", c.id), &c.admin)
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn setting_one_problems_color_keeps_the_others() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "colors", 24 * 60, 0).await;
    let [a, b] = c.problems;
    let set = |problem: i32, color: Value| {
        let body = json!({ "colors": [
            { "problem_id": problem, "color": color, "color_name": "" }
        ] });
        let (app, c) = (&app, &c);
        async move {
            let res = app
                .post_with_token(&format!("{BALLOONS}/{}/colors", c.id), &body, &c.admin)
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            [0, 1].map(|i| res.body["problems"][i]["color"].clone())
        }
    };
    set(a, json!("#ff0000")).await;
    assert_eq!(
        set(b, json!("#00ff00")).await,
        [json!("#ff0000"), json!("#00ff00")]
    );
    assert_eq!(
        set(b, json!("#0000FF")).await,
        [json!("#ff0000"), json!("#0000ff")]
    );
    assert_eq!(set(a, Value::Null).await, [Value::Null, json!("#0000ff")]);
}

/// Two organizers save at once, each clearing the color the other sets: both
/// are answered, one after the other.
#[tokio::test(flavor = "multi_thread")]
async fn two_saves_that_clear_and_set_each_others_colors_are_both_answered() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "crossed", 24 * 60, 0).await;
    let [a, b] = c.problems;
    let path = format!("{BALLOONS}/{}/colors", c.id);
    let colors = |of_a: Option<&str>, of_b: Option<&str>| {
        json!({ "colors": [
            { "problem_id": a, "color": of_a, "color_name": "" },
            { "problem_id": b, "color": of_b, "color_name": "" },
        ] })
    };
    let both = colors(Some("#ff0000"), Some("#00ff00"));
    let only_a = colors(Some("#0000ff"), None);
    let only_b = colors(None, Some("#0000ff"));
    for round in 0..60 {
        let res = app.post_with_token(&path, &both, &c.admin).await;
        assert_eq!(res.status, 200, "{}", res.text);
        let (r0, r1, r2, r3) = tokio::join!(
            app.post_with_token(&path, &only_a, &c.admin),
            app.post_with_token(&path, &only_b, &c.admin),
            app.post_with_token(&path, &only_a, &c.admin),
            app.post_with_token(&path, &only_b, &c.admin),
        );
        for res in [&r0, &r1, &r2, &r3] {
            assert_eq!(res.status, 200, "round {round}: {}", res.text);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_balloon_the_desk_marks_delivered_stays_the_runners_and_says_why_it_comes_back() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let c = contest(&app, "desk", 24 * 60, 0).await;
    let [a, b] = c.problems;
    let (token, id) = team(&app, &c, "desk_team", "D7").await;
    let runner = app
        .create_user_with_permissions("desk_runner", "password", &["contest:assist"])
        .await;
    solve(&app, &c, &token, a).await;
    solve(&app, &c, &token, b).await;
    act(&app, &c, &runner, "claim", item(id, a)).await;
    let mut forced = item(id, a);
    forced["force"] = json!(true);
    let done = act(&app, &c, &c.admin, "deliver", forced).await;
    assert_eq!(done[0]["state"], "delivered", "{done:?}");
    assert_eq!(done[0]["runner_name"], "desk_runner", "{done:?}");
    act(&app, &c, &runner, "deliver", item(id, b)).await;

    let res = app
        .post_with_token(
            &format!("{BALLOONS}/{}/colors", c.id),
            &json!({ "colors": [
                { "problem_id": b, "color": "#ff0000", "color_name": "Red" }
            ] }),
            &c.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    run(
        &app,
        &[format!(
            "DELETE FROM contest_problem WHERE contest_id = {} AND problem_id = {b}",
            c.id
        )],
    )
    .await;
    let page = list(&app, &c, &runner, "balloons?view=fetch").await;
    assert_eq!(page["pagination"]["total"], 1, "{page}");
    let line = &page["data"][0];
    assert_eq!(line["reason"], "problem_removed", "{line}");
    assert_eq!(line["removed_problem"]["title"], "Bananas", "{line}");
    assert_eq!(line["removed_problem"]["color"], "#ff0000", "{line}");

    run(
        &app,
        &[format!(
            "DELETE FROM contest_user WHERE contest_id = {} AND user_id = {id}",
            c.id
        )],
    )
    .await;
    let page = list(&app, &c, &runner, "balloons?view=fetch&q=d7").await;
    assert_eq!(page["pagination"]["total"], 2, "{page}");
    for line in page["data"].as_array().expect("data") {
        assert_eq!(line["reason"], "team_removed", "{line}");
        assert_eq!(line["team"]["seat"], "D7", "{line}");
        assert_eq!(line["team"]["room"], "Hall A", "{line}");
    }
}
