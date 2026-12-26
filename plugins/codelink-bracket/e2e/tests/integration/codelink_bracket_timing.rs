//! Timing, race, setup and ordering tests for the 下午场
//! (afternoon-session) bracket plugin. Visibility and submission-gate
//! scenarios live in `codelink_bracket_gating.rs`.
//!
//! Reuses `codelink_bracket.rs`'s `pub(crate)` helpers
//! (`spawn_bracket_app`, `player`, `create_all_round_problems`, `get_match`,
//! `submit`, `XIAOJU_SECONDS`), as `codelink_bracket_gating.rs` does. This
//! file defines its own local `Fixture` (the one in
//! `codelink_bracket_gating.rs` is private to its module) because its
//! scenarios need the timing knobs: `setup_fixture_with_timing` and its
//! siblings let each test pick `xiaoju_seconds`, `break_before_seconds`,
//! `escalation_grace_seconds` and related values instead of hard-coding
//! them (for example, a short escalation grace period keeps the
//! `AwaitingJudge` test from taking 120s, and a non-zero intermission
//! exercises the round-2 start gate).
//!
//! Tests never sleep through a deadline: they move the test database's clock
//! past it (`TestApp::clock`), which the plugin's time queries and the timer
//! dispatcher both read, then force timer delivery with `tick_once`. A test
//! that reads what one delivery left before the next (a failure and its
//! retry) spawns its app with `Timers::Manual`, so its own delivery is the
//! only one and has finished when it reads the effects.

use crate::codelink_bracket::{
    Player, RoundProblems, Timers, XIAOJU_SECONDS, bracket_route, create_all_round_problems,
    finish_first_stage, get_match, player, spawn_bracket_app, spawn_bracket_app_with, submit,
};
use crate::common::{TestApp, TestResponse, routes};
use broccoli_server_sdk::permissions as perm;
use chrono::{Duration as ChronoDuration, Utc};
use common::{SubmissionStatus, Verdict};
use sea_orm::{ActiveModelTrait, ConnectionTrait, Set};
use serde_json::{Value, json};
use server::dispatcher::plugin_timer::{TimerConfig, tick_once};
use server::entity::submission;
use std::time::Duration;

// =====================================================================
// Shared fixture
// =====================================================================

struct Fixture {
    app: TestApp,
    _plugins_tmp: tempfile::TempDir,
    contest_id: i32,
    staff_token: String,
    rounds: Vec<RoundProblems>,
    players: Vec<Player>,
}

fn full_setup_body(
    rounds: &[RoundProblems],
    seeds: &[i32],
    xiaoju_seconds: i64,
    break_before_seconds: i64,
    escalation_grace_seconds: i64,
) -> Value {
    json!({
        "rounds": rounds.iter().enumerate().map(|(i, r)| json!({
            "group_a": r.group_a,
            "group_b": r.group_b,
            "tiebreak": [r.tiebreak],
            "xiaoju_seconds": xiaoju_seconds,
            "tiebreak_seconds": xiaoju_seconds,
            "break_before_seconds": if i == 0 { 0 } else { break_before_seconds },
        })).collect::<Vec<_>>(),
        "escalation_grace_seconds": escalation_grace_seconds,
        "seeds": seeds,
    })
}

async fn setup_fixture_with_timing(
    xiaoju_seconds: i64,
    break_before_seconds: i64,
    escalation_grace_seconds: i64,
) -> Fixture {
    setup_fixture_with_extra_time(
        xiaoju_seconds,
        0,
        break_before_seconds,
        escalation_grace_seconds,
    )
    .await
}

async fn setup_fixture_with_extra_time(
    xiaoju_seconds: i64,
    match_extra_time_seconds: i64,
    break_before_seconds: i64,
    escalation_grace_seconds: i64,
) -> Fixture {
    setup_fixture_with_stage_timing(
        xiaoju_seconds,
        xiaoju_seconds,
        match_extra_time_seconds,
        break_before_seconds,
        escalation_grace_seconds,
        20,
    )
    .await
}

async fn setup_fixture_with_stage_timing(
    xiaoju_seconds: i64,
    tiebreak_seconds: i64,
    match_extra_time_seconds: i64,
    break_before_seconds: i64,
    escalation_grace_seconds: i64,
    penalty_seconds: i64,
) -> Fixture {
    setup_fixture_delivering(
        Timers::Background,
        [
            xiaoju_seconds,
            tiebreak_seconds,
            match_extra_time_seconds,
            break_before_seconds,
            escalation_grace_seconds,
            penalty_seconds,
        ],
    )
    .await
}

/// The fixture of [`setup_fixture_with_stage_timing`] (its arguments in
/// order), with `timers` delivering the plugin's timers.
async fn setup_fixture_delivering(timers: Timers, timing: [i64; 6]) -> Fixture {
    let [
        xiaoju_seconds,
        tiebreak_seconds,
        match_extra_time_seconds,
        break_before_seconds,
        escalation_grace_seconds,
        penalty_seconds,
    ] = timing;
    let (app, plugins_tmp) = spawn_bracket_app_with(timers).await;

    let staff_token = app
        .create_user_with_permissions(
            "timing_staff",
            "pass1234",
            &[
                perm::CONTEST_CREATE,
                perm::CONTEST_MANAGE,
                perm::PROBLEM_CREATE,
                perm::PROBLEM_EDIT,
            ],
        )
        .await;

    let mut players = Vec::with_capacity(16);
    for i in 0..16 {
        players.push(player(&app, &format!("timing_player_{i}")).await);
    }

    let res = app
        .post_with_token(
            routes::CONTESTS,
            &json!({
                "title": "Afternoon Bracket Timing",
                "description": "Bracket timing and setup validation contest",
                "activate_time": "2020-01-01T00:00:00Z",
                "start_time": "2020-01-01T00:00:00Z",
                "end_time": "2099-01-02T00:00:00Z",
                "is_public": true,
                "submissions_visible": true,
                "contest_type": "codelink-bracket",
            }),
            &staff_token,
        )
        .await;
    assert_eq!(
        res.status, 201,
        "create bracket contest failed: {}",
        res.text
    );
    let contest_id = res.id();

    for p in &players {
        app.register_for_contest(contest_id, &p.token).await;
    }

    let rounds = create_all_round_problems(&app, contest_id, &staff_token).await;
    let seeds: Vec<i32> = players.iter().map(|p| p.id).collect();
    let mut setup = full_setup_body(
        &rounds,
        &seeds,
        xiaoju_seconds,
        break_before_seconds,
        escalation_grace_seconds,
    );
    setup["match_extra_time_seconds"] = json!(match_extra_time_seconds);
    setup["penalty_seconds"] = json!(penalty_seconds);
    for stage in setup["rounds"].as_array_mut().unwrap() {
        stage["tiebreak_seconds"] = json!(tiebreak_seconds);
    }
    let res = app
        .post_with_token(&bracket_route(contest_id, "/setup"), &setup, &staff_token)
        .await;
    assert_eq!(res.status, 200, "bracket /setup failed: {}", res.text);

    Fixture {
        app,
        _plugins_tmp: plugins_tmp,
        contest_id,
        staff_token,
        rounds,
        players,
    }
}

async fn setup_fixture() -> Fixture {
    setup_fixture_with_timing(XIAOJU_SECONDS, 0, 120).await
}

/// Rank match `match_id` both directions: `b` (imposed order goes onto `a`)
/// ranks `round.group_a`, `a` ranks `round.group_b`. Caller must pass the
/// actual `player_a`/`player_b` of that match (see
/// `MatchState::order_a`/`order_b`'s doc comment: this direction is easy to
/// get backwards).
async fn order_match(fx: &Fixture, match_id: u8, round: &RoundProblems, a: &Player, b: &Player) {
    let res = fx
        .app
        .post_with_token(
            &bracket_route(fx.contest_id, &format!("/matches/{match_id}/order")),
            &json!({"order": round.group_a}),
            &b.token,
        )
        .await;
    assert_eq!(
        res.status, 200,
        "B's ranking of A's problems (match {match_id}) failed: {}",
        res.text
    );
    let res = fx
        .app
        .post_with_token(
            &bracket_route(fx.contest_id, &format!("/matches/{match_id}/order")),
            &json!({"order": round.group_b}),
            &a.token,
        )
        .await;
    assert_eq!(
        res.status, 200,
        "A's ranking of B's problems (match {match_id}) failed: {}",
        res.text
    );
}

async fn order_match_0(fx: &Fixture) {
    order_match(fx, 0, &fx.rounds[0], &fx.players[0], &fx.players[1]).await;
}

async fn start_match(fx: &Fixture, match_id: u8) -> TestResponse {
    fx.app
        .post_with_token(
            &bracket_route(fx.contest_id, &format!("/matches/{match_id}/start")),
            &json!({}),
            &fx.staff_token,
        )
        .await
}

/// Matches start by themselves once both players have ranked: assert that
/// match 0 is now in progress.
async fn start_match_0(fx: &Fixture) {
    expect_auto_started(fx, 0).await;
}

async fn expect_auto_started(fx: &Fixture, match_id: u8) {
    let res = fx
        .app
        .get_with_token(
            &bracket_route(fx.contest_id, &format!("/matches/{match_id}")),
            &fx.staff_token,
        )
        .await;
    assert_eq!(
        res.status, 200,
        "reading match {match_id} failed: {}",
        res.text
    );
    assert_eq!(
        res.body["state"], "in_progress",
        "match {match_id} should start by itself once both players have ranked"
    );
}

async fn force_decide(fx: &Fixture, match_id: u8, winner: Option<i32>) -> TestResponse {
    let body = match winner {
        Some(w) => json!({"winner": w}),
        None => json!({}),
    };
    fx.app
        .post_with_token(
            &bracket_route(fx.contest_id, &format!("/matches/{match_id}/force-decide")),
            &body,
            &fx.staff_token,
        )
        .await
}

/// Insert a submission row directly into the `submission` table, bypassing
/// the real HTTP submit path and the real judging pipeline entirely. Used
/// to construct submissions that are deterministically "still in flight"
/// (no real evaluator will ever touch a row it never dispatched) or
/// "already judged" (to control submitted-vs-judged ordering precisely,
/// rather than racing two real submissions through a fast fixture judge).
#[allow(clippy::too_many_arguments)]
async fn insert_submission(
    fx: &Fixture,
    user_id: i32,
    problem_id: i32,
    status: SubmissionStatus,
    verdict: Option<Verdict>,
    created_at: chrono::DateTime<Utc>,
) -> submission::Model {
    submission::ActiveModel {
        files: Set(json!([{"filename": "main.cpp", "content": "ACCEPT"}])),
        language: Set("cpp".into()),
        user_id: Set(user_id),
        problem_id: Set(problem_id),
        contest_id: Set(Some(fx.contest_id)),
        contest_type: Set("codelink-bracket".into()),
        status: Set(status),
        judged_at: Set(if verdict.is_some() {
            Some(created_at)
        } else {
            None
        }),
        verdict: Set(verdict),
        created_at: Set(created_at),
        ..Default::default()
    }
    .insert(&fx.app.db)
    .await
    .expect("insert directly-constructed submission")
}

/// Build a contest + rounds ready for a `/setup` call, without seeding
/// players into the bracket via `/setup` itself. For tests of `/setup`'s
/// own validation, where the interesting part is the request body sent to
/// `/setup`, not a running match.
async fn contest_and_rounds_for_setup_probe(
    title: &str,
) -> (
    TestApp,
    tempfile::TempDir,
    String,
    i32,
    Vec<RoundProblems>,
    Vec<Player>,
) {
    let (app, tmp) = spawn_bracket_app().await;
    let staff_token = app
        .create_user_with_permissions(
            "setup_probe_staff",
            "pass1234",
            &[
                perm::CONTEST_CREATE,
                perm::CONTEST_MANAGE,
                perm::PROBLEM_CREATE,
                perm::PROBLEM_EDIT,
            ],
        )
        .await;
    let mut players = Vec::with_capacity(16);
    for i in 0..16 {
        players.push(player(&app, &format!("setup_probe_player_{i}")).await);
    }
    let res = app
        .post_with_token(
            routes::CONTESTS,
            &json!({
                "title": title,
                "description": "setup validation contest",
                "activate_time": "2020-01-01T00:00:00Z",
                "start_time": "2020-01-01T00:00:00Z",
                "end_time": "2099-01-02T00:00:00Z",
                "is_public": true,
                "submissions_visible": true,
                "contest_type": "codelink-bracket",
            }),
            &staff_token,
        )
        .await;
    assert_eq!(res.status, 201, "create contest failed: {}", res.text);
    let contest_id = res.id();
    for p in &players {
        app.register_for_contest(contest_id, &p.token).await;
    }
    let rounds = create_all_round_problems(&app, contest_id, &staff_token).await;
    (app, tmp, staff_token, contest_id, rounds, players)
}

// =====================================================================
// Timing and races
// =====================================================================

/// Submission-time ordering decides a 小局: when B's AC lands (already
/// judged) while A's earlier submission is still in flight, `decide_xiaoju`
/// reports "not yet" instead of awarding B the 小局 because B's verdict
/// resolved first. Once A's older submission also resolves Accepted, A
/// wins. Uses direct DB inserts (rather than racing two real submissions
/// through the fixture judge) so the submitted-vs-judged ordering is exact
/// and deterministic, not a coin flip against a fast fixture evaluator.
#[tokio::test]
async fn earliest_submitted_wins_and_the_intermediate_awaiting_state_is_pinned() {
    let fx = setup_fixture().await;
    order_match_0(&fx).await;
    start_match_0(&fx).await;

    let a = &fx.players[0];
    let b = &fx.players[1];
    let prob_a = fx.rounds[0].group_a[0];
    let prob_b = fx.rounds[0].group_b[0];

    let t0 = db_now(&fx.app).await;
    let t1 = t0 + ChronoDuration::milliseconds(50);

    // A submits FIRST (t0) but is still being judged.
    let a_sub = insert_submission(&fx, a.id, prob_a, SubmissionStatus::Running, None, t0).await;
    // B submits SECOND (t1) but is ALREADY judged Accepted.
    insert_submission(
        &fx,
        b.id,
        prob_b,
        SubmissionStatus::Judged,
        Some(Verdict::Accepted),
        t1,
    )
    .await;

    // Nudge `advance` well before the deadline: must report the blocked
    // intermediate state, not award B the 小局.
    let res = force_decide(&fx, 0, None).await;
    assert_eq!(
        res.status, 200,
        "advance (pre-deadline) failed: {}",
        res.text
    );

    let view = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(
        view["state"], "in_progress",
        "must stay in_progress/undecided while A's earlier submission is unresolved, even \
         though B's later submission already has a confirmed AC, got {view}"
    );
    assert_eq!(view["score_a"].as_i64(), Some(0));
    assert_eq!(view["score_b"].as_i64(), Some(0));

    // A's verdict now lands: Accepted, still earlier-submitted than B's.
    let mut update: submission::ActiveModel = a_sub.into();
    update.status = Set(SubmissionStatus::Judged);
    update.verdict = Set(Some(Verdict::Accepted));
    update.judged_at = Set(Some(t0));
    update
        .update(&fx.app.db)
        .await
        .expect("update A's submission to Accepted");

    let res = force_decide(&fx, 0, None).await;
    assert_eq!(
        res.status, 200,
        "advance (post-verdict) failed: {}",
        res.text
    );

    let view = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(
        view["score_a"].as_i64(),
        Some(1),
        "A submitted earlier and must win the 小局 despite B's AC landing (being judged) \
         first, got {view}"
    );
    assert_eq!(view["score_b"].as_i64(), Some(0));
}

/// Staff force-decides while A's submission is mid-judge (unresolved); the
/// override must stick even once A's verdict later lands.
#[tokio::test]
async fn force_decide_overrides_a_match_with_a_submission_mid_judge_and_a_later_verdict_does_not_reopen_it()
 {
    let fx = setup_fixture().await;
    order_match_0(&fx).await;
    start_match_0(&fx).await;

    let a = &fx.players[0];
    let b = &fx.players[1];
    let prob_a = fx.rounds[0].group_a[0];

    let a_sub = insert_submission(
        &fx,
        a.id,
        prob_a,
        SubmissionStatus::Running,
        None,
        db_now(&fx.app).await,
    )
    .await;

    let res = force_decide(&fx, 0, Some(b.id)).await;
    assert_eq!(
        res.status, 200,
        "force-decide while A's submission is mid-judge failed: {}",
        res.text
    );

    let view = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(view["state"], "decided");
    assert_eq!(view["winner"].as_i64(), Some(b.id as i64));

    // A's verdict finally lands, Accepted. The real trigger for a landing
    // verdict is the judging callback; the closest host-wired equivalent
    // reachable over HTTP without touching plugin source is force-decide
    // with no winner (`judge::advance`).
    let mut update: submission::ActiveModel = a_sub.into();
    update.status = Set(SubmissionStatus::Judged);
    update.verdict = Set(Some(Verdict::Accepted));
    update
        .update(&fx.app.db)
        .await
        .expect("land A's late verdict");

    let res = force_decide(&fx, 0, None).await;
    assert_eq!(
        res.status, 200,
        "advance after a late verdict failed: {}",
        res.text
    );

    let view = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(
        view["state"], "decided",
        "a late-landing verdict must not reopen a force-decided match"
    );
    assert_eq!(
        view["winner"].as_i64(),
        Some(b.id as i64),
        "staff's override must not be clobbered by a verdict landing afterwards"
    );
}

/// Two concurrent force-decides for the same match: exactly one must win,
/// the match must never end up corrupted (no winner, or a state neither
/// caller asked for).
#[tokio::test]
async fn two_concurrent_force_decides_never_corrupt_match_state() {
    let fx = setup_fixture().await;
    order_match_0(&fx).await;
    start_match_0(&fx).await;

    let a_id = fx.players[0].id;
    let b_id = fx.players[1].id;

    let (r1, r2) = tokio::join!(
        force_decide(&fx, 0, Some(a_id)),
        force_decide(&fx, 0, Some(b_id)),
    );

    let successes = [r1.status, r2.status]
        .into_iter()
        .filter(|s| *s == 200)
        .count();
    assert_eq!(
        successes, 1,
        "exactly one of two concurrent force-decides must win; got statuses {} / {} \
         (bodies: {} / {})",
        r1.status, r2.status, r1.text, r2.text
    );

    let view = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(view["state"], "decided");
    let winner = view["winner"].as_i64().expect("a winner must be recorded");
    assert!(
        winner == a_id as i64 || winner == b_id as i64,
        "winner must be exactly one of the two participants, got {winner} (view: {view})"
    );
}

/// The losing side of a concurrent force-decide gets a 4xx conflict
/// response, not a bare 500.
#[tokio::test]
async fn the_losing_side_of_a_concurrent_force_decide_gets_a_4xx() {
    let fx = setup_fixture().await;
    order_match_0(&fx).await;
    start_match_0(&fx).await;

    let a_id = fx.players[0].id;
    let b_id = fx.players[1].id;

    let (r1, r2) = tokio::join!(
        force_decide(&fx, 0, Some(a_id)),
        force_decide(&fx, 0, Some(b_id)),
    );
    let loser = if r1.status == 200 { &r2 } else { &r1 };
    assert!(
        loser.status < 500,
        "the losing side of a concurrent force-decide should be a 4xx conflict, not a {} \
         (body: {})",
        loser.status,
        loser.text
    );
}

/// Per-slot storage keys keep sibling decisions independent: two round-1
/// matches decided at the same time both land in the shared round-2 slot,
/// and neither winner is lost to a failed CAS retry.
#[tokio::test]
async fn two_sibling_matches_decided_simultaneously_both_land_in_the_shared_round2_slot() {
    let fx = setup_fixture().await;
    order_match_0(&fx).await;
    start_match_0(&fx).await;
    order_match(&fx, 1, &fx.rounds[0], &fx.players[2], &fx.players[3]).await;
    expect_auto_started(&fx, 1).await;

    let winner0 = fx.players[0].id;
    let winner1 = fx.players[2].id;
    let (r0, r1) = tokio::join!(
        force_decide(&fx, 0, Some(winner0)),
        force_decide(&fx, 1, Some(winner1)),
    );
    assert_eq!(r0.status, 200, "force-decide match 0 failed: {}", r0.text);
    assert_eq!(r1.status, 200, "force-decide match 1 failed: {}", r1.text);

    finish_first_stage(&fx.app, fx.contest_id, &fx.staff_token, &fx.players, 2).await;

    // Round 2 match id 8 = storage::match_id_for(2, 0), fed by round-1
    // matches 0 and 1 (pos/2 == 0 for both).
    let round2 = get_match(&fx.app, fx.contest_id, 8, &fx.staff_token).await;
    let a = round2["player_a"].as_i64();
    let b = round2["player_b"].as_i64();
    let present = [a, b];
    assert!(
        present.contains(&Some(winner0 as i64)) && present.contains(&Some(winner1 as i64)),
        "both sibling winners must land in round 2's shared slot; got player_a={a:?} \
         player_b={b:?} (per-slot storage keys must make this race structurally \
         impossible, not merely unlikely)"
    );
}

/// Drives the full `AwaitingJudge` -> escalation -> `NeedsAdjudication` path
/// end to end via `server::dispatcher::plugin_timer::tick_once`, matching
/// `tests/integration/plugin_timer.rs`'s pattern, rather than sleeping and
/// polling for the background dispatcher loop to get around to it. The
/// deadlines are passed by moving the database clock to the deadline the
/// server reports, and delivery is forced via `tick_once` right after.
///
/// Both submissions are inserted directly with fixed verdicts. Sending B's
/// AC through the real judging pipeline with a short game is flaky: under
/// load the judgement can arrive late, or the pre-deadline check can slip
/// past a 3 s deadline.
#[tokio::test]
async fn awaiting_judge_end_to_end_then_escalates_to_needs_adjudication() {
    const GAME_SECONDS: i64 = 8;
    const GRACE_SECONDS: i64 = 2;
    let fx = setup_fixture_with_timing(GAME_SECONDS, 0, GRACE_SECONDS).await;
    order_match_0(&fx).await;
    start_match_0(&fx).await;

    let a = &fx.players[0];
    let b = &fx.players[1];
    let prob_a = fx.rounds[0].group_a[0];
    let prob_b = fx.rounds[0].group_b[0];

    // A's submission never resolves; B's, submitted later, is already an
    // AC. That makes A's submission a blocker rather than simply the only
    // submission on the board (a separate test below covers that case).
    let t0 = db_now(&fx.app).await;
    let stuck = insert_submission(&fx, a.id, prob_a, SubmissionStatus::Running, None, t0).await;
    insert_submission(
        &fx,
        b.id,
        prob_b,
        SubmissionStatus::Judged,
        Some(Verdict::Accepted),
        t0 + ChronoDuration::seconds(1),
    )
    .await;

    let res = force_decide(&fx, 0, None).await;
    assert_eq!(
        res.status, 200,
        "advance (pre-deadline) failed: {}",
        res.text
    );
    let view = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    let deadline_ms = view["current_xiaoju_deadline_ms"]
        .as_i64()
        .expect("game 1 is open and has a deadline");
    assert!(
        fx.app.clock().now_ms().await < deadline_ms,
        "the pre-deadline check ran after the {GAME_SECONDS}s deadline; the run is too \
         slow for this test to say anything"
    );
    assert_eq!(
        view["state"], "in_progress",
        "must stay in_progress (blocked, not yet decided) while A's older submission is \
         still in flight and the deadline has not passed yet, got {view}"
    );
    assert_eq!(view["score_a"].as_i64(), Some(0));
    assert_eq!(view["score_b"].as_i64(), Some(0));

    // The first AC wakeup cannot decide while A is unresolved. The independent
    // deadline timer must remain armed after that wakeup is delivered.
    let config = TimerConfig::default();
    advance_clock_to_ms(&fx.app, t0.timestamp_millis() + 1_250).await;
    tick_once(&fx.app.state, &config)
        .await
        .expect("early AC wakeup");

    // Wait out the real deadline, then force delivery deterministically.
    advance_clock_to_ms(&fx.app, deadline_ms + 250).await;
    tick_once(&fx.app.state, &config)
        .await
        .expect("tick_once (xiaoju deadline) failed");

    // The background timer loop may have claimed the row just before our
    // explicit tick. Wait for its delivery rather than inspecting mid-call.
    let view = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let view = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
            if view["state"] != "in_progress" {
                return view;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("deadline callback did not complete");
    assert_eq!(
        view["state"], "awaiting_judge",
        "the deadline passed while blocked on A's still-in-flight submission with B's AC \
         on record, so the match must enter awaiting_judge, got {view}"
    );
    assert_eq!(
        view["awaiting_submission_id"].as_i64(),
        Some(stuck.id as i64),
        "the blocking submission id exposed to staff must be A's stuck submission"
    );

    // The escalation timer was armed during the tick above, so the grace
    // period is over GRACE_SECONDS after it returned.
    advance_clock_to_ms(
        &fx.app,
        fx.app.clock().now_ms().await + GRACE_SECONDS * 1_000 + 250,
    )
    .await;
    tick_once(&fx.app.state, &config)
        .await
        .expect("tick_once (escalation) failed");

    let view = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(
        view["state"], "needs_adjudication",
        "a match still blocked after the escalation grace period must escalate for staff, \
         got {view}"
    );
    assert_eq!(view["adjudication_reason"], "stuck_judge");
}

/// The contest ending mid-game: nobody can submit any more, so the game
/// must not be scored as if both players had failed. It goes to staff with
/// the reason, and neither the auto-start nor a staff start can begin
/// another match afterwards.
#[tokio::test]
async fn a_game_cut_off_by_the_contest_end_goes_to_staff() {
    let fx = setup_fixture_with_timing(30, 0, 2).await;
    order_match_0(&fx).await;
    start_match_0(&fx).await;

    // Staff pull the end forward to well before game 1's deadline.
    fx.app
        .db
        .execute_unprepared(&format!(
            "UPDATE contest SET end_time = NOW() + INTERVAL '1 second' WHERE id = {}",
            fx.contest_id
        ))
        .await
        .expect("move the contest end");
    fx.app.clock().advance(Duration::from_millis(1_500)).await;

    // Anything that looks at the match after the end (a verdict landing, a
    // timer, this nudge) must see that the game can no longer be played.
    let res = force_decide(&fx, 0, None).await;
    assert_eq!(
        res.status, 200,
        "advance after the end failed: {}",
        res.text
    );

    let view = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(view["state"], "needs_adjudication", "got {view}");
    assert_eq!(view["adjudication_reason"], "contest_ended");
    assert_eq!(view["score_a"].as_i64(), Some(0));
    assert_eq!(view["score_b"].as_i64(), Some(0));
    assert_eq!(
        view["games"][0]["decided"], false,
        "the cut-off game is left unscored for staff, got {view}"
    );

    // A second match ranked after the end neither starts by itself nor on
    // a staff start.
    order_match(&fx, 1, &fx.rounds[0], &fx.players[2], &fx.players[3]).await;
    let view = get_match(&fx.app, fx.contest_id, 1, &fx.staff_token).await;
    assert_eq!(view["state"], "ordering", "got {view}");
    let res = start_match(&fx, 1).await;
    assert_eq!(res.status, 400, "staff start after the end: {}", res.text);
}

/// Moves the database clock to `at_ms`, past which the plugin and the timer
/// dispatcher see the deadline as passed.
async fn advance_clock_to_ms(app: &TestApp, at_ms: i64) {
    app.clock().advance_to_ms(at_ms).await;
}

/// When the plugin's timer `key` is due, in epoch milliseconds. Waits for the
/// plugin to schedule it, which happens asynchronously after a verdict.
async fn timer_fire_at_ms(app: &TestApp, key: &str) -> i64 {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let row = app
                .db
                .query_one_raw(sea_orm::Statement::from_sql_and_values(
                    sea_orm::DbBackend::Postgres,
                    "SELECT (EXTRACT(EPOCH FROM fire_at) * 1000)::bigint AS ms FROM plugin_timer \
                     WHERE plugin_id = 'codelink-bracket' AND key = $1",
                    [key.into()],
                ))
                .await
                .expect("read plugin_timer");
            if let Some(row) = row {
                return row.try_get::<i64>("", "ms").expect("ms column");
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("plugin timer {key} was never scheduled"))
}

/// The database's current time: the clock deadlines are computed from.
async fn db_now(app: &TestApp) -> chrono::DateTime<Utc> {
    chrono::DateTime::from_timestamp_millis(app.clock().now_ms().await).expect("db time")
}

#[tokio::test]
async fn shared_extra_time_settles_a_real_submission_once_through_the_host() {
    use sea_orm::EntityTrait;

    let fx = setup_fixture_with_extra_time(2, 10, 0, 120).await;
    order_match_0(&fx).await;
    start_match_0(&fx).await;
    let before = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    let base = before["current_game_base_deadline_ms"].as_i64().unwrap();
    assert_eq!(
        before["current_xiaoju_deadline_ms"].as_i64(),
        Some(base + 10_000)
    );

    // Exercise the real submission hook during extra time, then the fixture
    // evaluator's callback through the freshly built WASM plugin.
    advance_clock_to_ms(&fx.app, base + 200).await;
    let response = submit(
        &fx.app,
        fx.contest_id,
        fx.rounds[0].group_a[0],
        &fx.players[0].token,
        "ACCEPT",
    )
    .await;
    assert_eq!(
        response.status, 201,
        "extra-time submission failed: {}",
        response.text
    );
    let submitted = submission::Entity::find_by_id(response.id())
        .one(&fx.app.db)
        .await
        .unwrap()
        .unwrap();
    let used = submitted.created_at.timestamp_millis() - base;
    assert!(
        (1..10_000).contains(&used),
        "submission missed the intended extra-time window"
    );

    let after = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let view = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
            if view["current_xiaoju_index"] == 1 {
                break view;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("judging callback did not open game 2");
    assert_eq!(after["score_a"], 1);
    assert_eq!(after["games"][0]["extra_time_used_ms"], used);
    assert_eq!(after["extra_time_remaining_ms"], 10_000 - used);
    assert_eq!(
        after["current_xiaoju_deadline_ms"].as_i64().unwrap()
            - after["current_game_base_deadline_ms"].as_i64().unwrap(),
        10_000 - used
    );

    // Two independent nudges must not charge the settled game again.
    let (first, second) = tokio::join!(force_decide(&fx, 0, None), force_decide(&fx, 0, None));
    assert_eq!(first.status, 200, "{}", first.text);
    assert_eq!(second.status, 200, "{}", second.text);
    let after = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(after["score_a"], 1);
    assert_eq!(after["extra_time_remaining_ms"], 10_000 - used);
}

#[tokio::test]
async fn shared_extra_time_timeout_leaves_later_games_and_tiebreaks_at_base_duration() {
    let fx = setup_fixture_with_extra_time(2, 2, 0, 120).await;
    order_match_0(&fx).await;
    start_match_0(&fx).await;
    for index in 0..3 {
        let before = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
        assert_eq!(before["current_xiaoju_index"], index);
        let deadline = before["current_xiaoju_deadline_ms"].as_i64().unwrap();
        advance_clock_to_ms(&fx.app, deadline + 100).await;
        tick_once(&fx.app.state, &TimerConfig::default())
            .await
            .unwrap();
        let response = force_decide(&fx, 0, None).await;
        assert_eq!(response.status, 200, "{}", response.text);
        let after = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
        assert_eq!(after["current_xiaoju_index"], index + 1);
        assert_eq!(after["extra_time_remaining_ms"], 0);
        assert_eq!(after["score_a"], 0);
        assert_eq!(after["score_b"], 0);
        assert_eq!(
            after["current_xiaoju_deadline_ms"].as_i64().unwrap()
                - after["current_xiaoju_opened_at_ms"].as_i64().unwrap(),
            2_000
        );
    }
    let after = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(after["state"], "tiebreak");
    assert_eq!(after["games"][0]["extra_time_used_ms"], 2_000);
}

/// An in-flight submission blocks a scoreless decision even with no
/// competing AC: when `best_ac` is `None` on both sides at the deadline,
/// `decide_xiaoju` waits for the pending verdict (`awaiting_judge`) instead
/// of declaring the 小局 scoreless.
#[tokio::test]
async fn a_lone_in_flight_submission_blocks_a_scoreless_decision_at_the_deadline() {
    let fx = setup_fixture().await;
    order_match_0(&fx).await;
    start_match_0(&fx).await;

    let a = &fx.players[0];
    let prob_a = fx.rounds[0].group_a[0];

    // A submits well before the deadline; still in flight (no verdict at
    // all) when the deadline passes. B never submits anything, so best_ac
    // is None on both sides.
    let stuck = insert_submission(
        &fx,
        a.id,
        prob_a,
        SubmissionStatus::Running,
        None,
        db_now(&fx.app).await,
    )
    .await;

    fx.app
        .clock()
        .advance(Duration::from_secs(XIAOJU_SECONDS as u64 + 1))
        .await;
    let config = TimerConfig::default();
    tick_once(&fx.app.state, &config)
        .await
        .expect("tick_once (xiaoju deadline) failed");

    let view = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(
        view["state"], "awaiting_judge",
        "expected awaiting_judge (A's in-flight submission must block a scoreless decision, \
         per the platform-fault policy), got {view}"
    );
    assert_eq!(
        view["awaiting_submission_id"].as_i64(),
        Some(stuck.id as i64)
    );
}

/// A stale xiaoju-N deadline timer firing after that 小局 already resolved
/// early (on a real AC) is a no-op: a timer whose 小局 has already resolved
/// is discarded (see `xiaoju_timer_key` in the plugin's `judge.rs`), and it
/// must not decide the next 小局 prematurely.
/// 小局 1 opens when the AC is judged, so its fresh deadline lies after the
/// stale timer's original fire time, which the test moves the clock just past.
/// The 小局 is long so that 小局 1's own deadline cannot pass in real time
/// on a slow runner before the stale timer is delivered.
#[tokio::test]
async fn a_stale_xiaoju_deadline_timer_after_early_resolution_is_a_noop() {
    let fx = setup_fixture_with_timing(120, 0, 120).await;
    order_match_0(&fx).await;
    start_match_0(&fx).await;
    let stale_fire_at_ms =
        get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await["current_xiaoju_deadline_ms"]
            .as_i64()
            .expect("xiaoju 0 has a deadline");

    let a = &fx.players[0];
    let prob_a = fx.rounds[0].group_a[0];

    // 小局 0 resolves early via a real AC, well ahead of its original 120s
    // deadline. The original xiaoju-0 timer still fires at (match start +
    // 120s); xiaoju-1 opens once the AC is judged, so its own fresh deadline
    // lies after the stale fire.
    let res = submit(&fx.app, fx.contest_id, prob_a, &a.token, "ACCEPT").await;
    assert_eq!(res.status, 201, "A's submission failed: {}", res.text);

    let after_early_decision = crate::codelink_bracket::poll_match(
        &fx.app,
        fx.contest_id,
        0,
        &fx.staff_token,
        Duration::from_secs(15),
        |view| view["score_a"].as_i64() == Some(1),
    )
    .await;
    assert_eq!(after_early_decision["score_a"].as_i64(), Some(1));
    assert_eq!(after_early_decision["state"], "in_progress");
    assert_eq!(
        after_early_decision["current_xiaoju_index"].as_i64(),
        Some(1),
        "xiaoju 1 should now be open, got {after_early_decision}"
    );
    assert!(
        after_early_decision["current_xiaoju_deadline_ms"].as_i64() > Some(stale_fire_at_ms + 1),
        "xiaoju 1's deadline must lie after the stale fire, got {after_early_decision}"
    );

    // Move just past the original (now stale) xiaoju-0 deadline and force
    // delivery deterministically.
    advance_clock_to_ms(&fx.app, stale_fire_at_ms + 1).await;
    let config = TimerConfig::default();
    tick_once(&fx.app.state, &config)
        .await
        .expect("tick_once (stale xiaoju-0 timer) failed");

    let after_stale_fire = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(
        after_stale_fire["state"], "in_progress",
        "a stale xiaoju-0 timer firing after xiaoju-0 already resolved early must be a \
         no-op, not decide xiaoju-1 prematurely, got {after_stale_fire}"
    );
    assert_eq!(after_stale_fire["score_a"].as_i64(), Some(1));
    assert_eq!(after_stale_fire["score_b"].as_i64(), Some(0));
    assert_eq!(
        after_stale_fire["current_xiaoju_index"].as_i64(),
        Some(1),
        "xiaoju 1 must still be the open one, undecided"
    );
    assert_eq!(
        after_stale_fire["current_xiaoju_deadline_ms"],
        after_early_decision["current_xiaoju_deadline_ms"],
        "xiaoju 1's own deadline must be unaffected by the stale xiaoju-0 timer"
    );
}

// =====================================================================
// Setup and ordering validation
// =====================================================================

#[tokio::test]
async fn setup_freezes_opened_stages_and_allows_future_stage_edits() {
    let fx = setup_fixture().await;
    let seeds: Vec<_> = fx.players.iter().map(|p| p.id).collect();
    let original = full_setup_body(&fx.rounds, &seeds, XIAOJU_SECONDS, 0, 120);
    let before = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    for field in ["group_a", "group_b", "tiebreak", "seeds"] {
        let mut edited = original.clone();
        if field == "seeds" {
            edited[field].as_array_mut().unwrap().swap(0, 1);
        } else {
            let first = edited["rounds"][0][field].clone();
            edited["rounds"][0][field] = edited["rounds"][3][field].clone();
            edited["rounds"][3][field] = first;
        }
        let response = fx
            .app
            .post_with_token(
                &bracket_route(fx.contest_id, "/setup"),
                &edited,
                &fx.staff_token,
            )
            .await;
        assert_eq!(response.status, 409, "{field}: {}", response.text);
        assert_eq!(
            get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await,
            before
        );
    }

    for field in ["xiaoju_seconds", "tiebreak_seconds"] {
        let mut edited = original.clone();
        edited["rounds"][0][field] = json!(600);
        let response = fx
            .app
            .post_with_token(
                &bracket_route(fx.contest_id, "/setup"),
                &edited,
                &fx.staff_token,
            )
            .await;
        assert_eq!(response.status, 409, "{}", response.text);
    }
    let mut timing = original;
    timing["rounds"][1]["xiaoju_seconds"] = json!(300);
    timing["rounds"][1]["tiebreak_seconds"] = json!(600);
    timing["rounds"][1]["break_before_seconds"] = json!(30);
    let response = fx
        .app
        .post_with_token(
            &bracket_route(fx.contest_id, "/setup"),
            &timing,
            &fx.staff_token,
        )
        .await;
    assert_eq!(response.status, 200, "{}", response.text);
    order_match_0(&fx).await;
    let started = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(
        started["current_xiaoju_deadline_ms"].as_i64().unwrap()
            - started["current_xiaoju_opened_at_ms"].as_i64().unwrap(),
        XIAOJU_SECONDS * 1000,
    );
    let accepted = submit(
        &fx.app,
        fx.contest_id,
        fx.rounds[0].group_a[0],
        &fx.players[0].token,
        "ACCEPT",
    )
    .await;
    assert_eq!(accepted.status, 201, "{}", accepted.text);
    assert_eq!(
        wait_published(&fx, accepted.id(), &fx.players[0].token).await["result"]["verdict"],
        "Accepted"
    );
}

/// Re-running setup is refused once a stage has opened, and the live match
/// keeps the pacing it started under.
#[tokio::test]
async fn setup_is_refused_once_a_stage_has_opened() {
    let fx = setup_fixture_with_stage_timing(3, 7, 0, 0, 120, 20).await;
    let seeds: Vec<i32> = fx.players.iter().map(|p| p.id).collect();
    order_match_0(&fx).await;
    start_match_0(&fx).await;

    let res = fx
        .app
        .post_with_token(
            &bracket_route(fx.contest_id, "/setup"),
            &full_setup_body(&fx.rounds, &seeds, 300, 0, 120),
            &fx.staff_token,
        )
        .await;
    assert_eq!(
        res.status, 409,
        "an opened stage must be immutable: {}",
        res.text
    );

    let a = &fx.players[0];
    let prob_a = fx.rounds[0].group_a[0];
    let res = submit(&fx.app, fx.contest_id, prob_a, &a.token, "ACCEPT").await;
    assert_eq!(res.status, 201, "A's submission failed: {}", res.text);
    wait_published(&fx, res.id(), &a.token).await;

    let view = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(
        view["current_xiaoju_index"].as_i64(),
        Some(1),
        "xiaoju 1 should now be open, got {view}"
    );
    let opened_at = view["current_xiaoju_opened_at_ms"]
        .as_i64()
        .expect("xiaoju 1 should have an opened_at");
    let deadline = view["current_xiaoju_deadline_ms"]
        .as_i64()
        .expect("xiaoju 1 should have a deadline");
    assert_eq!(
        deadline - opened_at,
        3_000,
        "expected 小局 1 (opened within the same already-started match) to keep the \
         xiaoju_seconds=3 pacing the match started under; a {}-ms window means the second \
         /setup call's xiaoju_seconds=300 applied to a live match mid-play (view: {view})",
        deadline - opened_at
    );

    let b = &fx.players[1];
    let reply = submit(
        &fx.app,
        fx.contest_id,
        fx.rounds[0].group_b[1],
        &b.token,
        "ACCEPT",
    )
    .await;
    assert_eq!(reply.status, 201, "{}", reply.text);
    wait_published(&fx, reply.id(), &b.token).await;
    let third = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(third["current_xiaoju_index"], 2);
    advance_clock_to_ms(
        &fx.app,
        third["current_xiaoju_deadline_ms"].as_i64().unwrap() + 150,
    )
    .await;
    assert_eq!(force_decide(&fx, 0, None).await.status, 200);
    let tiebreak = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(tiebreak["state"], "tiebreak", "{tiebreak}");
    assert_eq!(tiebreak["current_xiaoju_index"], 3);
    assert_eq!(
        tiebreak["current_xiaoju_deadline_ms"].as_i64().unwrap()
            - tiebreak["current_xiaoju_opened_at_ms"].as_i64().unwrap(),
        7_000,
        "the tiebreak duration is pinned when the match starts, before the setup correction",
    );
}

/// A ranking cannot be resubmitted once the match has left the Ordering
/// phase.
#[tokio::test]
async fn a_ranking_cannot_be_resubmitted_after_the_match_has_started() {
    let fx = setup_fixture().await;
    order_match_0(&fx).await;
    start_match_0(&fx).await;

    let before = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(before["state"], "in_progress");

    let b = &fx.players[1];
    let original = fx.rounds[0].group_a;
    let swapped = [original[2], original[0], original[1]];
    let res = fx
        .app
        .post_with_token(
            &bracket_route(fx.contest_id, "/matches/0/order"),
            &json!({"order": swapped}),
            &b.token,
        )
        .await;
    assert_ne!(
        res.status, 200,
        "expected a resubmitted ranking to be rejected once the match has left the Ordering \
         phase, but it was accepted: {}",
        res.text
    );
}

#[tokio::test]
async fn ranking_rejects_a_repeated_problem_id() {
    let fx = setup_fixture().await;
    let b = &fx.players[1];
    let g = fx.rounds[0].group_a;
    let res = fx
        .app
        .post_with_token(
            &bracket_route(fx.contest_id, "/matches/0/order"),
            &json!({"order": [g[0], g[0], g[1]]}),
            &b.token,
        )
        .await;
    assert_eq!(
        res.status, 400,
        "a repeated problem id must be rejected: {}",
        res.text
    );
}

#[tokio::test]
async fn ranking_rejects_a_foreign_problem_id() {
    let fx = setup_fixture().await;
    let b = &fx.players[1];
    let g = fx.rounds[0].group_a;
    let foreign = fx.rounds[1].group_a[0]; // real problem, but not this match's group
    let res = fx
        .app
        .post_with_token(
            &bracket_route(fx.contest_id, "/matches/0/order"),
            &json!({"order": [g[0], g[1], foreign]}),
            &b.token,
        )
        .await;
    assert_eq!(
        res.status, 400,
        "a foreign problem id must be rejected: {}",
        res.text
    );
}

#[tokio::test]
async fn ranking_rejects_the_wrong_length_via_deserialization() {
    let fx = setup_fixture().await;
    let b = &fx.players[1];
    let g = fx.rounds[0].group_a;
    let res = fx
        .app
        .post_with_token(
            &bracket_route(fx.contest_id, "/matches/0/order"),
            &json!({"order": [g[0], g[1]]}),
            &b.token,
        )
        .await;
    assert_eq!(
        res.status, 400,
        "a 2-element order (OrderRequest.order is a fixed [i32; 3]) must be rejected: {}",
        res.text
    );
}

#[tokio::test]
async fn ranking_from_a_submitter_not_in_the_match_is_forbidden() {
    let fx = setup_fixture().await;
    // Seeded elsewhere in the bracket (round-1 match 2), not a participant
    // of match 0.
    let not_in_match_0 = &fx.players[5];
    let g = fx.rounds[0].group_a;
    let res = fx
        .app
        .post_with_token(
            &bracket_route(fx.contest_id, "/matches/0/order"),
            &json!({"order": g}),
            &not_in_match_0.token,
        )
        .await;
    assert_eq!(
        res.status, 403,
        "a ranking from a non-participant must be forbidden: {}",
        res.text
    );
    assert_eq!(
        res.body["code"], "codelink-bracket.NOT_IN_MATCH",
        "{}",
        res.text
    );
}

/// A player who never ranks must not stall the bracket: the staff start
/// override fills the missing ranking with the setup's listed order.
#[tokio::test]
async fn staff_start_fills_a_missing_ranking_with_the_listed_order() {
    let fx = setup_fixture().await;
    let b = &fx.players[1];
    let res = fx
        .app
        .post_with_token(
            &bracket_route(fx.contest_id, "/matches/0/order"),
            &json!({"order": fx.rounds[0].group_a}),
            &b.token,
        )
        .await;
    assert_eq!(res.status, 200, "B's ranking failed: {}", res.text);
    // A never ranks B's problems, so the match cannot start by itself.
    let view = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(
        view["state"], "ordering",
        "must wait for A's ranking, got {view}"
    );
    assert!(
        view["starts_at_ms"].is_null(),
        "no start time without both rankings"
    );

    let res = start_match(&fx, 0).await;
    assert_eq!(res.status, 200, "staff override failed: {}", res.text);
    let view = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(view["state"], "in_progress", "got {view}");
    // Orders are masked for this staff user (no submission:view_all), so
    // read B's own view: B plays order_b and sees only its current, first
    // entry - which must be the first problem of the listed group.
    let b_view = get_match(&fx.app, fx.contest_id, 0, &b.token).await;
    assert_eq!(
        b_view["order_b"][0],
        json!(fx.rounds[0].group_b[0]),
        "A's missing ranking of B's problems becomes the listed order: {b_view}"
    );
}

#[tokio::test]
async fn setup_rejects_fewer_than_16_seeds() {
    let (app, _tmp, staff_token, contest_id, rounds, players) =
        contest_and_rounds_for_setup_probe("Short Seeds").await;
    let seeds: Vec<i32> = players.iter().take(15).map(|p| p.id).collect();
    let res = app
        .post_with_token(
            &bracket_route(contest_id, "/setup"),
            &full_setup_body(&rounds, &seeds, 3, 0, 120),
            &staff_token,
        )
        .await;
    assert_eq!(
        res.status, 400,
        "a 15-element seeds array (SetupRequest.seeds is a fixed [i32; 16]) must be \
         rejected: {}",
        res.text
    );
}

#[tokio::test]
async fn setup_rejects_a_duplicate_seed() {
    let (app, _tmp, staff_token, contest_id, rounds, players) =
        contest_and_rounds_for_setup_probe("Duplicate Seed").await;
    let mut seeds: Vec<i32> = players.iter().map(|p| p.id).collect();
    seeds[15] = seeds[0]; // 16 elements, only 15 distinct ids
    let res = app
        .post_with_token(
            &bracket_route(contest_id, "/setup"),
            &full_setup_body(&rounds, &seeds, 3, 0, 120),
            &staff_token,
        )
        .await;
    assert_eq!(
        res.status, 400,
        "a duplicate seed must be rejected: {}",
        res.text
    );
    assert!(
        res.text.contains("distinct"),
        "unexpected rejection message: {}",
        res.text
    );
}

#[tokio::test]
async fn setup_rejects_a_problem_reused_across_two_groups() {
    let (app, _tmp, staff_token, contest_id, mut rounds, players) =
        contest_and_rounds_for_setup_probe("Reused Problem").await;
    rounds[1].group_a[0] = rounds[0].group_a[0];
    let seeds: Vec<i32> = players.iter().map(|p| p.id).collect();
    let res = app
        .post_with_token(
            &bracket_route(contest_id, "/setup"),
            &full_setup_body(&rounds, &seeds, 3, 0, 120),
            &staff_token,
        )
        .await;
    assert_eq!(
        res.status, 400,
        "a problem reused across two groups/rounds must be rejected: {}",
        res.text
    );
    assert!(
        res.text.contains("more than one"),
        "unexpected rejection message: {}",
        res.text
    );
}

#[tokio::test]
async fn setup_rejects_an_empty_tiebreak_list() {
    let (app, _tmp, staff_token, contest_id, rounds, players) =
        contest_and_rounds_for_setup_probe("Empty Tiebreak").await;
    let seeds: Vec<i32> = players.iter().map(|p| p.id).collect();
    let mut body = full_setup_body(&rounds, &seeds, 3, 0, 120);
    body["rounds"][0]["tiebreak"] = json!([]);
    let res = app
        .post_with_token(&bracket_route(contest_id, "/setup"), &body, &staff_token)
        .await;
    assert_eq!(
        res.status, 400,
        "an empty tiebreak list must be rejected: {}",
        res.text
    );
    assert!(
        res.text.contains("tiebreak"),
        "unexpected rejection message: {}",
        res.text
    );
}

/// Round 2 opens only after every first-stage match and the intermission.
/// Ordering and staff starts remain unavailable until the opening timer fires.
#[tokio::test]
async fn scheduled_stages_require_rescheduling_and_feed_both_final_matches_through_the_host() {
    let (app, plugins, staff_token, contest_id, rounds, players) =
        contest_and_rounds_for_setup_probe("Scheduled championship and bronze").await;
    let fx = Fixture {
        app,
        _plugins_tmp: plugins,
        staff_token,
        contest_id,
        rounds,
        players,
    };
    let seeds: Vec<_> = fx.players[..4].iter().map(|player| player.id).collect();
    let mut body = full_setup_body(&fx.rounds[..2], &seeds, 60, 0, 120);
    let first_at = fx.app.clock().now_ms().await + 1_000;
    let missed_at = first_at + 2_000;
    body["third_place"] = json!({"mode":"shared"});
    for (index, at) in [first_at, missed_at].into_iter().enumerate() {
        body["rounds"][index]["start_at_ms"] = json!(at);
        body["rounds"][index]["post_order_wait_seconds"] = json!(30);
        body["rounds"][index]["game_break_seconds"] = json!(60);
    }
    let setup_route = bracket_route(contest_id, "/setup");
    let saved = fx
        .app
        .post_with_token(&setup_route, &body, &fx.staff_token)
        .await;
    assert_eq!(saved.status, 200, "{}", saved.text);
    advance_clock_to_ms(&fx.app, first_at + 100).await;
    crate::codelink_bracket::poll_match(
        &fx.app,
        contest_id,
        0,
        &fx.staff_token,
        Duration::from_secs(10),
        |view| view["state"] == "ordering",
    )
    .await;
    order_match_0(&fx).await;
    let ordering = get_match(&fx.app, contest_id, 0, &fx.staff_token).await;
    assert_eq!(ordering["state"], "ordering");
    assert_eq!(ordering["ordering_deadline_ms"], first_at + 180_000);
    assert_eq!(ordering["starts_at_ms"], first_at + 210_000);
    assert_eq!(start_match(&fx, 0).await.status, 409);

    advance_clock_to_ms(&fx.app, missed_at + 100).await;
    // An ordinary setup retry also recovers a delayed stage timer.
    let retried = fx
        .app
        .post_with_token(&setup_route, &body, &fx.staff_token)
        .await;
    assert_eq!(retried.status, 200, "{}", retried.text);
    let bracket = fx
        .app
        .get_with_token(&bracket_route(contest_id, "/bracket"), &fx.staff_token)
        .await;
    assert_eq!(bracket.body["stages"][1]["phase"], "awaiting_reschedule");
    for id in 0..2 {
        assert_eq!(
            force_decide(&fx, id, Some(seeds[usize::from(id) * 2]))
                .await
                .status,
            200
        );
    }
    assert_eq!(
        fx.app
            .get_with_token(&bracket_route(contest_id, "/matches/2"), &fx.staff_token)
            .await
            .status,
        404
    );
    let rescheduled_at = fx.app.clock().now_ms().await + 1_000;
    body["rounds"][1]["start_at_ms"] = json!(rescheduled_at);
    let saved = fx
        .app
        .post_with_token(&setup_route, &body, &fx.staff_token)
        .await;
    assert_eq!(saved.status, 200, "{}", saved.text);
    advance_clock_to_ms(&fx.app, rescheduled_at + 100).await;
    for (id, a, b, kind) in [
        (2, seeds[0], seeds[2], "final"),
        (3, seeds[1], seeds[3], "third_place"),
    ] {
        let view = crate::codelink_bracket::poll_match(
            &fx.app,
            contest_id,
            id,
            &fx.staff_token,
            Duration::from_secs(10),
            |view| view["state"] == "ordering",
        )
        .await;
        assert_eq!(view["kind"], kind);
        assert_eq!(view["player_a"], a);
        assert_eq!(view["player_b"], b);
        assert_eq!(view["stage_start_at_ms"], rescheduled_at);
        assert_eq!(view["starts_at_ms"], rescheduled_at + 210_000);
    }
}

#[tokio::test]
async fn round2_waits_for_every_match_and_stage_opening_before_ordering() {
    let fx = setup_fixture_with_timing(3, 5, 120).await;
    let seeds: Vec<_> = fx.players.iter().map(|p| p.id).collect();
    let mut body = full_setup_body(&fx.rounds, &seeds, 3, 5, 120);
    body["rounds"][1]["xiaoju_seconds"] = json!(11);
    body["rounds"][1]["tiebreak_seconds"] = json!(19);
    body["rounds"][2]["break_before_seconds"] = json!(60);
    let updated = fx
        .app
        .post_with_token(
            &bracket_route(fx.contest_id, "/setup"),
            &body,
            &fx.staff_token,
        )
        .await;
    assert_eq!(updated.status, 200, "{}", updated.text);
    order_match(&fx, 0, &fx.rounds[0], &fx.players[0], &fx.players[1]).await;
    let first = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
    assert_eq!(
        first["current_xiaoju_deadline_ms"].as_i64().unwrap()
            - first["current_xiaoju_opened_at_ms"].as_i64().unwrap(),
        3_000
    );

    for pos in 0u8..2 {
        let res = force_decide(&fx, pos, Some(fx.players[usize::from(pos) * 2].id)).await;
        assert_eq!(res.status, 200, "{}", res.text);
    }
    let route = bracket_route(fx.contest_id, "/matches/8");
    let waiting = fx.app.get_with_token(&route, &fx.staff_token).await;
    assert_eq!(
        waiting.status, 404,
        "remaining matches must block stage creation"
    );
    finish_first_stage(&fx.app, fx.contest_id, &fx.staff_token, &fx.players, 2).await;
    let waiting = fx.app.get_with_token(&route, &fx.staff_token).await;
    assert_eq!(waiting.status, 404, "stage must wait for the intermission");
    let ranking = fx
        .app
        .post_with_token(
            &format!("{route}/order"),
            &json!({"order": fx.rounds[1].group_b}),
            &fx.players[0].token,
        )
        .await;
    assert_eq!(ranking.status, 404, "ordering cannot precede stage opening");
    assert_eq!(
        start_match(&fx, 8).await.status,
        404,
        "staff cannot bypass opening"
    );

    fx.app.clock().advance(Duration::from_millis(5_500)).await;
    tick_once(&fx.app.state, &TimerConfig::default())
        .await
        .expect("stage timer failed");
    for id in 8..12 {
        let view = crate::codelink_bracket::poll_match(
            &fx.app,
            fx.contest_id,
            id,
            &fx.staff_token,
            Duration::from_secs(10),
            |view| view["state"] == "ordering",
        )
        .await;
        assert_eq!(view["state"], "ordering", "stage match {id}: {view}");
    }
    order_match(&fx, 8, &fx.rounds[1], &fx.players[0], &fx.players[2]).await;
    expect_auto_started(&fx, 8).await;
    let second = get_match(&fx.app, fx.contest_id, 8, &fx.staff_token).await;
    assert_eq!(
        second["current_xiaoju_deadline_ms"].as_i64().unwrap()
            - second["current_xiaoju_opened_at_ms"].as_i64().unwrap(),
        11_000
    );
}

// Penalties and feedback use real HTTP submissions and the real WASM plugin.
async fn wait_raw_judgement(fx: &Fixture, id: i32) -> submission::Model {
    use sea_orm::EntityTrait;
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let row = submission::Entity::find_by_id(id)
                .one(&fx.app.db)
                .await
                .unwrap()
                .unwrap();
            if row.status.is_terminal() {
                return row;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("submission did not finish judging")
}

async fn wait_published(fx: &Fixture, id: i32, token: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let response = fx.app.get_with_token(&routes::submission(id), token).await;
            assert_eq!(response.status, 200, "{}", response.text);
            if matches!(
                response.body["status"].as_str(),
                Some("Judged" | "CompilationError")
            ) {
                return response.body;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("submission feedback did not release")
}

async fn assert_feedback_withheld(fx: &Fixture, id: i32, token: &str) {
    let detail = fx.app.get_with_token(&routes::submission(id), token).await;
    assert_eq!(detail.status, 200, "{}", detail.text);
    assert!(detail.body["status"].is_null(), "{}", detail.text);
    assert_eq!(detail.body["withheld"], json!({"reason": "hidden"}));
    assert!(detail.body["result"].is_null(), "{}", detail.text);
    for list in [
        routes::SUBMISSIONS.to_string(),
        routes::contest_submissions(fx.contest_id),
    ] {
        // No status filter matches a hidden status, and a status sort lists
        // the row in its own group.
        for (query, present) in [
            ("sort_by=status", true),
            ("sort_by=status&sort_order=asc", true),
            ("status=Running&sort_by=status", false),
            ("status=Judged&sort_by=status", false),
        ] {
            let response = fx
                .app
                .get_with_token(&format!("{list}?{query}"), token)
                .await;
            assert_eq!(response.status, 200, "{}", response.text);
            let found = response.body["data"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["id"] == id);
            assert_eq!(found, present, "{}", response.text);
        }
    }
    let history = fx
        .app
        .get_with_token(&routes::submission_judgements(id), token)
        .await;
    assert_eq!(history.status, 200, "{}", history.text);
    for judgement in history.body.as_array().unwrap() {
        assert!(judgement["status"].is_null(), "{judgement}");
        assert_eq!(judgement["withheld"], json!({"reason": "hidden"}));
        assert_eq!(judgement["is_finalized"], false);
        assert!(judgement["verdict"].is_null() && judgement["score"].is_null());
        assert!(judgement["finalized_at"].is_null());
        assert!(
            judgement["test_case_results"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
}

#[tokio::test]
async fn configured_penalties_control_admission_and_player_feedback_including_zero() {
    for seconds in [30, 0] {
        let fx = setup_fixture_with_stage_timing(120, 120, 0, 0, 120, seconds).await;
        let seeds: Vec<i32> = fx.players.iter().map(|p| p.id).collect();
        let mut body = full_setup_body(&fx.rounds, &seeds, 120, 0, 120);
        body["penalty_seconds"] = json!(seconds);
        for invalid_grace in [-1, i64::MAX] {
            body["escalation_grace_seconds"] = json!(invalid_grace);
            let invalid = fx
                .app
                .post_with_token(
                    &bracket_route(fx.contest_id, "/setup"),
                    &body,
                    &fx.staff_token,
                )
                .await;
            assert_eq!(invalid.status, 400, "{}", invalid.text);
        }
        body["escalation_grace_seconds"] = json!(120);
        let configured = fx
            .app
            .post_with_token(
                &bracket_route(fx.contest_id, "/setup"),
                &body,
                &fx.staff_token,
            )
            .await;
        assert_eq!(configured.status, 200, "{}", configured.text);
        order_match_0(&fx).await;
        let a = &fx.players[0];
        let wrong = submit(
            &fx.app,
            fx.contest_id,
            fx.rounds[0].group_a[0],
            &a.token,
            "WRONG",
        )
        .await;
        assert_eq!(wrong.status, 201, "{}", wrong.text);
        assert_eq!(
            wait_published(&fx, wrong.id(), &a.token).await["result"]["verdict"],
            "WrongAnswer"
        );
        let view = get_match(&fx.app, fx.contest_id, 0, &a.token).await;
        assert_eq!(view["own_feedback"]["penalty_count"], 1);
        assert_eq!(view["own_feedback"]["delay_seconds"], seconds);

        let accepted = submit(
            &fx.app,
            fx.contest_id,
            fx.rounds[0].group_a[0],
            &a.token,
            "ACCEPT",
        )
        .await;
        assert_eq!(accepted.status, 201, "{}", accepted.text);
        let raw = wait_raw_judgement(&fx, accepted.id()).await;
        let feedback = fx.app.db.query_one_raw(sea_orm::Statement::from_sql_and_values(
            sea_orm::DbBackend::Postgres,
            "SELECT (f.metadata->>'delay_seconds')::bigint AS delay_seconds,
            COALESCE((f.metadata->>'effective_at_us')::bigint, (EXTRACT(EPOCH FROM s.created_at)*1000000)::bigint + (f.metadata->>'delay_seconds')::bigint*1000000) AS effective_at_us
            FROM submission_feedback f JOIN submission s ON s.id=f.submission_id WHERE submission_id = $1",
            [accepted.id().into()],
        )).await.unwrap().unwrap();
        assert_eq!(
            feedback.try_get::<i64>("", "delay_seconds").unwrap(),
            seconds
        );
        assert_eq!(
            feedback.try_get::<i64>("", "effective_at_us").unwrap()
                - raw.created_at.timestamp_micros(),
            seconds * 1_000_000
        );
        if seconds == 0 {
            assert_eq!(
                wait_published(&fx, accepted.id(), &a.token).await["result"]["verdict"],
                "Accepted"
            );
        } else {
            assert_feedback_withheld(&fx, accepted.id(), &a.token).await;
        }
    }
}

#[tokio::test]
async fn penalty_delays_ac_allows_opponent_to_win_and_resets_next_game() {
    let fx = setup_fixture_with_timing(120, 0, 120).await;
    order_match_0(&fx).await;
    let a = &fx.players[0];
    let b = &fx.players[1];
    let wrong = submit(
        &fx.app,
        fx.contest_id,
        fx.rounds[0].group_a[0],
        &a.token,
        "WRONG",
    )
    .await;
    assert_eq!(wrong.status, 201, "{}", wrong.text);
    let wrong_result = wait_published(&fx, wrong.id(), &a.token).await;
    assert_eq!(wrong_result["result"]["verdict"], "WrongAnswer");
    let view = get_match(&fx.app, fx.contest_id, 0, &a.token).await;
    assert_eq!(view["own_feedback"]["penalty_count"], 1);

    let accepted = submit(
        &fx.app,
        fx.contest_id,
        fx.rounds[0].group_a[0],
        &a.token,
        "ACCEPT",
    )
    .await;
    assert_eq!(accepted.status, 201, "{}", accepted.text);
    let raw = wait_raw_judgement(&fx, accepted.id()).await;
    assert_eq!(raw.verdict, Some(Verdict::Accepted));
    assert_feedback_withheld(&fx, accepted.id(), &a.token).await;
    let feedback = fx.app.db.query_one_raw(sea_orm::Statement::from_sql_and_values(
        sea_orm::DbBackend::Postgres,
        "SELECT (f.metadata->>'delay_seconds')::bigint AS delay_seconds,
            COALESCE((f.metadata->>'effective_at_us')::bigint, (EXTRACT(EPOCH FROM s.created_at)*1000000)::bigint + (f.metadata->>'delay_seconds')::bigint*1000000) AS effective_at_us
            FROM submission_feedback f JOIN submission s ON s.id=f.submission_id WHERE submission_id = $1",
        [accepted.id().into()],
    )).await.unwrap().unwrap();
    assert_eq!(feedback.try_get::<i64>("", "delay_seconds").unwrap(), 20);
    assert_eq!(
        feedback.try_get::<i64>("", "effective_at_us").unwrap() - raw.created_at.timestamp_micros(),
        20_000_000
    );
    let again = submit(
        &fx.app,
        fx.contest_id,
        fx.rounds[0].group_a[0],
        &a.token,
        "ACCEPT",
    )
    .await;
    assert_eq!(
        again.body["code"], "codelink-bracket.SUBMISSION_IN_FLIGHT",
        "{}",
        again.text
    );

    let opponent = submit(
        &fx.app,
        fx.contest_id,
        fx.rounds[0].group_b[0],
        &b.token,
        "ACCEPT",
    )
    .await;
    assert_eq!(opponent.status, 201, "{}", opponent.text);
    assert_eq!(
        wait_published(&fx, opponent.id(), &b.token).await["result"]["verdict"],
        "Accepted"
    );
    assert_eq!(
        wait_published(&fx, accepted.id(), &a.token).await["result"]["verdict"],
        "TooLate"
    );
    assert_eq!(
        wait_raw_judgement(&fx, accepted.id()).await.verdict,
        Some(Verdict::Accepted)
    );
    let view = get_match(&fx.app, fx.contest_id, 0, &a.token).await;
    assert_eq!(view["score_b"], 1);
    assert_eq!(view["current_xiaoju_index"], 1);
    assert_eq!(view["own_feedback"]["penalty_count"], 0);
    let next = submit(
        &fx.app,
        fx.contest_id,
        fx.rounds[0].group_a[1],
        &a.token,
        "ACCEPT",
    )
    .await;
    assert_eq!(next.status, 201, "{}", next.text);
    assert_eq!(
        wait_published(&fx, next.id(), &a.token).await["result"]["verdict"],
        "Accepted"
    );
}

#[tokio::test]
async fn slow_earlier_judge_withholds_only_correct_opponent_results() {
    for earlier_correct in [true, false] {
        let fx = setup_fixture_with_timing(120, 0, 120).await;
        order_match_0(&fx).await;
        let a = &fx.players[0];
        let b = &fx.players[1];
        let earlier = insert_submission(
            &fx,
            a.id,
            fx.rounds[0].group_a[0],
            SubmissionStatus::Running,
            None,
            db_now(&fx.app).await,
        )
        .await;
        let wrong = submit(
            &fx.app,
            fx.contest_id,
            fx.rounds[0].group_b[0],
            &b.token,
            "WRONG",
        )
        .await;
        assert_eq!(wrong.status, 201, "{}", wrong.text);
        assert_eq!(
            wait_published(&fx, wrong.id(), &b.token).await["result"]["verdict"],
            "WrongAnswer"
        );
        let accepted = submit(
            &fx.app,
            fx.contest_id,
            fx.rounds[0].group_b[0],
            &b.token,
            "ACCEPT",
        )
        .await;
        assert_eq!(accepted.status, 201, "{}", accepted.text);
        wait_raw_judgement(&fx, accepted.id()).await;
        // Remove B's test-induced penalty while keeping A as an earlier blocker.
        fx.app.db.execute_raw(sea_orm::Statement::from_sql_and_values(sea_orm::DbBackend::Postgres,
            "UPDATE submission_feedback SET metadata = jsonb_set(metadata,'{effective_at_us}',to_jsonb((SELECT (EXTRACT(EPOCH FROM created_at) * 1000000)::bigint FROM submission WHERE id = $1))) WHERE submission_id = $1",
            [accepted.id().into()],
        )).await.unwrap();
        assert_eq!(force_decide(&fx, 0, None).await.status, 200);
        assert_feedback_withheld(&fx, accepted.id(), &b.token).await;
        let mut earlier: submission::ActiveModel = earlier.into();
        earlier.status = Set(SubmissionStatus::Judged);
        earlier.verdict = Set(Some(if earlier_correct {
            Verdict::Accepted
        } else {
            Verdict::WrongAnswer
        }));
        earlier.update(&fx.app.db).await.unwrap();
        assert_eq!(force_decide(&fx, 0, None).await.status, 200);
        let public = wait_published(&fx, accepted.id(), &b.token).await;
        assert_eq!(
            public["result"]["verdict"],
            if earlier_correct {
                "TooLate"
            } else {
                "Accepted"
            }
        );
    }
}

#[tokio::test]
async fn four_errors_accumulate_and_compile_errors_do_not_add_penalty() {
    let fx = setup_fixture_with_timing(120, 0, 120).await;
    order_match_0(&fx).await;
    let a = &fx.players[0];
    let ce = submit(
        &fx.app,
        fx.contest_id,
        fx.rounds[0].group_a[0],
        &a.token,
        "COMPILE_ERROR",
    )
    .await;
    assert_eq!(ce.status, 201, "{}", ce.text);
    assert_eq!(
        wait_published(&fx, ce.id(), &a.token).await["status"],
        "CompilationError"
    );
    assert_eq!(
        get_match(&fx.app, fx.contest_id, 0, &a.token).await["own_feedback"]["penalty_count"],
        0
    );
    for (index, source) in ["WRONG", "TIME_LIMIT", "MEMORY_LIMIT", "RUNTIME_ERROR"]
        .into_iter()
        .enumerate()
    {
        let wrong = submit(
            &fx.app,
            fx.contest_id,
            fx.rounds[0].group_a[0],
            &a.token,
            source,
        )
        .await;
        assert_eq!(wrong.status, 201, "{}", wrong.text);
        wait_published(&fx, wrong.id(), &a.token).await;
        assert_eq!(
            get_match(&fx.app, fx.contest_id, 0, &a.token).await["own_feedback"]["penalty_count"],
            index + 1
        );
    }
    let accepted = submit(
        &fx.app,
        fx.contest_id,
        fx.rounds[0].group_a[0],
        &a.token,
        "ACCEPT",
    )
    .await;
    assert_eq!(accepted.status, 201, "{}", accepted.text);
    wait_raw_judgement(&fx, accepted.id()).await;
    assert_feedback_withheld(&fx, accepted.id(), &a.token).await;
    let row = fx
        .app
        .db
        .query_one_raw(sea_orm::Statement::from_sql_and_values(
            sea_orm::DbBackend::Postgres,
            "SELECT (metadata->>'delay_seconds')::bigint AS delay_seconds FROM submission_feedback WHERE submission_id = $1",
            [accepted.id().into()],
        ))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.try_get::<i64>("", "delay_seconds").unwrap(), 80);
}

#[tokio::test]
async fn atomic_admission_accepts_only_one_concurrent_submission_and_checks_cutoff() {
    use broccoli_server_sdk::types::SubmissionAdmission;
    use sea_orm::EntityTrait;
    use server::entity::plugin_storage;
    let fx = setup_fixture_with_timing(120, 0, 120).await;
    order_match_0(&fx).await;
    let state_key = format!("match:{}:0", fx.contest_id);
    let guard = plugin_storage::Entity::find_by_id((
        "codelink-bracket".to_string(),
        "default".to_string(),
        state_key.clone(),
    ))
    .one(&fx.app.db)
    .await
    .unwrap()
    .unwrap();
    let admission = SubmissionAdmission {
        guard: broccoli_server_sdk::types::SubmissionStorageGuard::from_snapshot(
            state_key.clone(),
            broccoli_server_sdk::types::StorageSnapshot {
                value: guard.data.as_str().unwrap().to_string(),
                revision: guard.revision,
            },
        ),
        feedback_key: state_key,
        metadata: json!({"scope_key":format!("game:{}:0:0",fx.contest_id),"delay_seconds":240,"effective_at_us":null}),
        slot: Some(
            server::services::submission_feedback::observe_slot(
                &fx.app.db,
                "codelink-bracket",
                &format!("{}:{}", fx.contest_id, fx.players[0].id),
            )
            .await
            .unwrap()
            .token,
        ),
        latest_arrival_ms: Some(fx.app.clock().now_ms().await + 120_000),
    };
    let new = submission::ActiveModel {
        user_id: Set(fx.players[0].id),
        problem_id: Set(fx.rounds[0].group_a[0]),
        contest_id: Set(Some(fx.contest_id)),
        contest_type: Set("codelink-bracket".into()),
        files: Set(json!([])),
        language: Set("cpp".into()),
        status: Set(SubmissionStatus::Running),
        created_at: Set(db_now(&fx.app).await),
        ..Default::default()
    };
    let mut too_late = admission.clone();
    too_late.latest_arrival_ms = Some(fx.app.clock().now_ms().await - 10_000);
    let rejected = server::services::submission_feedback::insert_admitted(
        &fx.app.state,
        new.clone(),
        &too_late,
        "codelink-bracket",
        None,
    )
    .await;
    assert!(matches!(
        rejected,
        Err(server::error::AppError::AdmissionRefused(
            server::error::AdmissionRefused::TooLate
        ))
    ));
    let outcomes = futures::future::join_all((0..8).map(|_| {
        server::services::submission_feedback::insert_admitted(
            &fx.app.state,
            new.clone(),
            &admission,
            "codelink-bracket",
            None,
        )
    }))
    .await;
    assert_eq!(outcomes.iter().filter(|result| result.is_ok()).count(), 1);
    let admitted = outcomes
        .iter()
        .find_map(|result| result.as_ref().ok())
        .unwrap();
    let feedback = fx
        .app
        .db
        .query_one_raw(sea_orm::Statement::from_sql_and_values(
            sea_orm::DbBackend::Postgres,
            "SELECT metadata FROM submission_feedback WHERE submission_id = $1",
            [admitted.id.into()],
        ))
        .await
        .unwrap()
        .unwrap();
    assert!(feedback.try_get::<Value>("", "metadata").unwrap()["delay_seconds"] == 240);
    for error in outcomes.into_iter().filter_map(Result::err) {
        assert!(
            matches!(
                error,
                server::error::AppError::AdmissionRefused(
                    server::error::AdmissionRefused::SlotInFlight
                )
            ),
            "{error:?}"
        );
    }

    // Simulate the first request finishing before another stale request writes.
    // The unique pending index alone cannot catch this case: hooks must rerun
    // to include the newly earned penalty, even though the slot is now free.
    fx.app
        .db
        .execute_raw(sea_orm::Statement::from_sql_and_values(
            sea_orm::DbBackend::Postgres,
            "UPDATE submission_feedback SET outcome = 'released' WHERE contest_id = $1",
            [fx.contest_id.into()],
        ))
        .await
        .unwrap();
    let stale = server::services::submission_feedback::insert_admitted(
        &fx.app.state,
        new,
        &admission,
        "codelink-bracket",
        None,
    )
    .await
    .unwrap_err();
    assert!(matches!(
        stale,
        server::error::AppError::AdmissionRefused(server::error::AdmissionRefused::SlotInFlight)
    ));
}

#[tokio::test]
async fn penalty_ac_releases_at_effective_time_without_another_submission() {
    let fx = setup_fixture_with_timing(120, 0, 120).await;
    order_match_0(&fx).await;
    let a = &fx.players[0];
    let problem = fx.rounds[0].group_a[0];
    let wrong = submit(&fx.app, fx.contest_id, problem, &a.token, "WRONG").await;
    assert_eq!(wrong.status, 201, "{}", wrong.text);
    wait_published(&fx, wrong.id(), &a.token).await;
    let accepted = submit(&fx.app, fx.contest_id, problem, &a.token, "ACCEPT").await;
    assert_eq!(accepted.status, 201, "{}", accepted.text);
    let raw = wait_raw_judgement(&fx, accepted.id()).await;
    assert_feedback_withheld(&fx, accepted.id(), &a.token).await;
    advance_clock_to_ms(&fx.app, raw.created_at.timestamp_millis() + 20_250).await;
    assert_eq!(
        wait_published(&fx, accepted.id(), &a.token).await["result"]["verdict"],
        "Accepted"
    );
    let view = get_match(&fx.app, fx.contest_id, 0, &a.token).await;
    assert_eq!(view["score_a"], 1);
    assert_eq!(view["current_xiaoju_index"], 1);
}

#[tokio::test]
async fn score_penalty_does_not_shorten_shared_extra_time_or_block_a_timely_ac() {
    let fx = setup_fixture_with_extra_time(3, 3, 0, 120).await;
    order_match_0(&fx).await;
    let a = &fx.players[0];
    let problem = fx.rounds[0].group_a[0];
    let before = get_match(&fx.app, fx.contest_id, 0, &a.token).await;
    let base = before["current_game_base_deadline_ms"].as_i64().unwrap();
    let deadline = before["current_xiaoju_deadline_ms"].as_i64().unwrap();
    let wrong = submit(&fx.app, fx.contest_id, problem, &a.token, "WRONG").await;
    assert_eq!(wrong.status, 201, "{}", wrong.text);
    wait_published(&fx, wrong.id(), &a.token).await;
    advance_clock_to_ms(&fx.app, base + 200).await;
    let accepted = submit(&fx.app, fx.contest_id, problem, &a.token, "ACCEPT").await;
    assert_eq!(
        accepted.status, 201,
        "the real window is still open: {}",
        accepted.text
    );
    let raw = wait_raw_judgement(&fx, accepted.id()).await;
    assert!(raw.created_at.timestamp_millis() + 20_000 > deadline);
    let used = raw.created_at.timestamp_millis() - base;
    assert!((1..3_000).contains(&used));
    advance_clock_to_ms(&fx.app, deadline + 100).await;
    tick_once(&fx.app.state, &TimerConfig::default())
        .await
        .unwrap();
    assert_eq!(
        wait_published(&fx, accepted.id(), &a.token).await["result"]["verdict"],
        "Accepted"
    );
    let after = get_match(&fx.app, fx.contest_id, 0, &a.token).await;
    assert_eq!(after["score_a"], 1);
    assert_eq!(after["games"][0]["extra_time_used_ms"], used);
    assert_eq!(after["extra_time_remaining_ms"], 3_000 - used);
}

#[tokio::test]
async fn system_errors_remain_pending_without_penalizing_the_player() {
    let fx = setup_fixture_with_timing(120, 0, 120).await;
    order_match_0(&fx).await;
    let a = &fx.players[0];
    let problem = fx.rounds[0].group_a[0];
    let failed = submit(&fx.app, fx.contest_id, problem, &a.token, "SYSTEM_ERROR").await;
    assert_eq!(failed.status, 201, "{}", failed.text);
    assert_eq!(
        wait_raw_judgement(&fx, failed.id()).await.verdict,
        Some(Verdict::SystemError)
    );
    assert_feedback_withheld(&fx, failed.id(), &a.token).await;
    let view = get_match(&fx.app, fx.contest_id, 0, &a.token).await;
    assert_eq!(view["own_feedback"]["penalty_count"], 0);
    let next = submit(&fx.app, fx.contest_id, problem, &a.token, "ACCEPT").await;
    assert_eq!(
        next.body["code"], "codelink-bracket.SUBMISSION_IN_FLIGHT",
        "{}",
        next.text
    );
}

/// A player has one submission slot for all their games. A submission left as
/// a system error when its game is decided must not keep it, or the player
/// could submit nothing for the rest of the match.
#[tokio::test]
async fn a_system_error_left_by_a_decided_game_does_not_block_the_next_game() {
    let fx = setup_fixture_with_timing(120, 0, 120).await;
    order_match_0(&fx).await;
    let (a, b) = (&fx.players[0], &fx.players[1]);
    let stuck = submit(
        &fx.app,
        fx.contest_id,
        fx.rounds[0].group_b[0],
        &b.token,
        "SYSTEM_ERROR",
    )
    .await;
    assert_eq!(stuck.status, 201, "{}", stuck.text);
    wait_raw_judgement(&fx, stuck.id()).await;
    let accepted = submit(
        &fx.app,
        fx.contest_id,
        fx.rounds[0].group_a[0],
        &a.token,
        "ACCEPT",
    )
    .await;
    assert_eq!(accepted.status, 201, "{}", accepted.text);
    wait_raw_judgement(&fx, accepted.id()).await;
    // The error came after the accepted submission, so it holds nothing up.
    fx.app
        .db
        .execute_raw(sea_orm::Statement::from_sql_and_values(
            sea_orm::DbBackend::Postgres,
            "UPDATE submission SET created_at = (SELECT created_at FROM submission WHERE id = $2) \
             + INTERVAL '1 millisecond' WHERE id = $1",
            [stuck.id().into(), accepted.id().into()],
        ))
        .await
        .unwrap();
    assert_eq!(force_decide(&fx, 0, None).await.status, 200);
    let view = get_match(&fx.app, fx.contest_id, 0, &b.token).await;
    assert_eq!(view["games"][0]["winner"], a.id, "{view}");
    assert_eq!(view["current_xiaoju_index"], 1, "{view}");
    assert!(
        view["own_feedback"]["pending_submission_id"].is_null(),
        "{view}"
    );
    let next = submit(
        &fx.app,
        fx.contest_id,
        fx.rounds[0].group_b[1],
        &b.token,
        "WRONG",
    )
    .await;
    assert_eq!(next.status, 201, "{}", next.text);
}

#[tokio::test]
async fn staff_force_decision_retires_stuck_admissions_and_unblocks_the_next_stage() {
    let fx = setup_fixture_with_timing(120, 0, 120).await;
    order_match_0(&fx).await;
    let a = &fx.players[0];
    let b = &fx.players[1];
    let mut stuck = Vec::new();
    for (player, problem) in [(a, fx.rounds[0].group_a[0]), (b, fx.rounds[0].group_b[0])] {
        let response = submit(
            &fx.app,
            fx.contest_id,
            problem,
            &player.token,
            "SYSTEM_ERROR",
        )
        .await;
        assert_eq!(response.status, 201, "{}", response.text);
        assert_eq!(
            wait_raw_judgement(&fx, response.id()).await.verdict,
            Some(Verdict::SystemError)
        );
        assert_feedback_withheld(&fx, response.id(), &player.token).await;
        stuck.push(response.id());
    }
    assert_eq!(force_decide(&fx, 0, Some(a.id)).await.status, 200);
    for (id, player) in stuck.iter().zip([a, b]) {
        assert_feedback_withheld(&fx, *id, &player.token).await;
        let row = fx
            .app
            .db
            .query_one_raw(sea_orm::Statement::from_sql_and_values(
                sea_orm::DbBackend::Postgres,
                "SELECT outcome FROM submission_feedback WHERE submission_id = $1",
                [(*id).into()],
            ))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.try_get::<String>("", "outcome").unwrap(), "retired");
        assert_eq!(
            wait_raw_judgement(&fx, *id).await.verdict,
            Some(Verdict::SystemError)
        );
    }

    finish_first_stage(&fx.app, fx.contest_id, &fx.staff_token, &fx.players, 1).await;
    order_match(&fx, 8, &fx.rounds[1], a, &fx.players[2]).await;
    expect_auto_started(&fx, 8).await;
    let view = get_match(&fx.app, fx.contest_id, 8, &a.token).await;
    assert!(
        view["own_feedback"]["pending_submission_id"].is_null(),
        "{view}"
    );
    let next = submit(
        &fx.app,
        fx.contest_id,
        fx.rounds[1].group_a[0],
        &a.token,
        "WRONG",
    )
    .await;
    assert_eq!(next.status, 201, "{}", next.text);
    let judged = wait_raw_judgement(&fx, next.id()).await;
    assert_eq!(judged.verdict, Some(Verdict::WrongAnswer), "{judged:?}");
    wait_published(&fx, next.id(), &a.token).await;

    // A late repaired result must still use the closed match's outcome, and
    // neither change the staff decision nor reacquire the admission slot.
    for id in &stuck {
        fx.app
            .db
            .execute_raw(sea_orm::Statement::from_sql_and_values(
                sea_orm::DbBackend::Postgres,
                "UPDATE submission SET status = 'Judged', verdict = 'Accepted' WHERE id = $1",
                [(*id).into()],
            ))
            .await
            .unwrap();
    }
    assert_eq!(force_decide(&fx, 0, None).await.status, 200);
    assert_eq!(
        wait_published(&fx, stuck[1], &b.token).await["result"]["verdict"],
        "TooLate"
    );
    assert_eq!(
        wait_published(&fx, stuck[0], &a.token).await["result"]["verdict"],
        "Accepted"
    );
    let closed = get_match(&fx.app, fx.contest_id, 0, &a.token).await;
    assert_eq!(closed["winner"], a.id);
}

#[tokio::test]
async fn feedback_publication_failure_retries_after_committing_the_match() {
    // Each failed delivery is inspected before the next, and the last one's
    // effects (the next match) are read as soon as its feedback publishes:
    // no background delivery may run beside the test's own.
    let fx = setup_fixture_delivering(Timers::Manual, [120, 120, 0, 0, 120, 3]).await;
    let a = &fx.players[0];
    order_match_0(&fx).await;
    for index in 0..1 {
        let accepted = submit(
            &fx.app,
            fx.contest_id,
            fx.rounds[0].group_a[index],
            &a.token,
            "ACCEPT",
        )
        .await;
        assert_eq!(accepted.status, 201, "{}", accepted.text);
        wait_published(&fx, accepted.id(), &a.token).await;
    }
    finish_first_stage(&fx.app, fx.contest_id, &fx.staff_token, &fx.players, 1).await;
    let wrong = submit(
        &fx.app,
        fx.contest_id,
        fx.rounds[0].group_a[1],
        &a.token,
        "WRONG",
    )
    .await;
    assert_eq!(wrong.status, 201, "{}", wrong.text);
    wait_published(&fx, wrong.id(), &a.token).await;
    let accepted = submit(
        &fx.app,
        fx.contest_id,
        fx.rounds[0].group_a[1],
        &a.token,
        "ACCEPT",
    )
    .await;
    assert_eq!(accepted.status, 201, "{}", accepted.text);
    let raw = wait_raw_judgement(&fx, accepted.id()).await;
    assert_eq!(raw.verdict, Some(Verdict::Accepted));
    fx.app
        .db
        .execute_unprepared(&format!(
            "CREATE FUNCTION reject_feedback_publication() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN IF NEW.submission_id = {} AND NEW.outcome <> 'pending' THEN
             RAISE EXCEPTION 'injected publication failure';
         END IF; RETURN NEW; END $$;
         CREATE TRIGGER reject_feedback_publication BEFORE UPDATE OF outcome ON submission_feedback
         FOR EACH ROW EXECUTE FUNCTION reject_feedback_publication()",
            accepted.id()
        ))
        .await
        .unwrap();
    // A single failure would exhaust this dispatcher's delivery budget without
    // the replacement wakeup and claim-aware cleanup.
    let config = TimerConfig {
        max_attempts: 1,
        ..Default::default()
    };
    let key = format!("match:{}:0:effective:1:{}", fx.contest_id, accepted.id());
    for _ in 0..2 {
        advance_clock_to_ms(&fx.app, timer_fire_at_ms(&fx.app, &key).await).await;
        tick_once(&fx.app.state, &config).await.unwrap();
        let committed = get_match(&fx.app, fx.contest_id, 0, &fx.staff_token).await;
        assert_eq!(committed["state"], "decided", "{committed}");
        assert_eq!(committed["winner"], a.id);
        assert_eq!(committed["score_a"], 2);
        let public = fx
            .app
            .get_with_token(&routes::submission(accepted.id()), &a.token)
            .await;
        assert!(public.body["status"].is_null(), "{}", public.text);
        let retry = fx.app.db.query_one_raw(sea_orm::Statement::from_sql_and_values(
            sea_orm::DbBackend::Postgres,
            "SELECT attempts, claimed_at FROM plugin_timer WHERE plugin_id = 'codelink-bracket' AND key = $1",
            [key.clone().into()],
        )).await.unwrap().expect("publication retry must remain durable");
        assert_eq!(retry.try_get::<i32>("", "attempts").unwrap(), 0);
        assert!(
            retry
                .try_get::<Option<chrono::DateTime<Utc>>>("", "claimed_at")
                .unwrap()
                .is_none()
        );
        assert_eq!(
            fx.app
                .get_with_token(&bracket_route(fx.contest_id, "/matches/8"), &fx.staff_token)
                .await
                .status,
            404
        );
    }
    fx.app.db.execute_unprepared(
        "DROP TRIGGER reject_feedback_publication ON submission_feedback; DROP FUNCTION reject_feedback_publication()"
    ).await.unwrap();
    advance_clock_to_ms(&fx.app, timer_fire_at_ms(&fx.app, &key).await).await;
    tick_once(&fx.app.state, &config).await.unwrap();
    assert_eq!(
        wait_published(&fx, accepted.id(), &a.token).await["result"]["verdict"],
        "Accepted"
    );
    let next = get_match(&fx.app, fx.contest_id, 8, &fx.staff_token).await;
    assert_eq!(next["state"], "ordering", "{next}");
    order_match(&fx, 8, &fx.rounds[1], a, &fx.players[2]).await;
    let next_submission = submit(
        &fx.app,
        fx.contest_id,
        fx.rounds[1].group_a[0],
        &a.token,
        "ACCEPT",
    )
    .await;
    assert_eq!(
        next_submission.status, 201,
        "publication retry must release admission: {}",
        next_submission.text
    );
}

#[tokio::test]
async fn variable_bracket_size_and_five_game_stage_run_through_the_real_host() {
    use sea_orm::{EntityTrait, IntoActiveModel};
    use server::entity::contest;
    let (app, _plugins, staff, contest_id, rounds, players) =
        contest_and_rounds_for_setup_probe("Variable stages").await;
    let row = contest::Entity::find_by_id(contest_id)
        .one(&app.db)
        .await
        .unwrap()
        .unwrap();
    let mut row = row.into_active_model();
    row.start_time = Set(db_now(&app).await + ChronoDuration::hours(1));
    row.update(&app.db).await.unwrap();
    let seeds: Vec<_> = players.iter().map(|p| p.id).collect();
    let original = full_setup_body(&rounds, &seeds, 60, 0, 120);
    assert_eq!(
        app.post_with_token(&bracket_route(contest_id, "/setup"), &original, &staff)
            .await
            .status,
        200
    );
    let mut smaller = full_setup_body(&rounds[..3], &seeds[..8], 60, 0, 120);
    // This scenario intentionally exercises every configured game, using FT5.
    smaller["rounds"][0]["wins_to_advance"] = json!(5);
    for group in ["group_a", "group_b"] {
        smaller["rounds"][0][group].as_array_mut().unwrap().extend(
            original["rounds"][3][group].as_array().unwrap()[..2]
                .iter()
                .cloned(),
        );
    }
    assert_eq!(
        app.post_with_token(&bracket_route(contest_id, "/setup"), &smaller, &staff)
            .await
            .status,
        200
    );
    let row = contest::Entity::find_by_id(contest_id)
        .one(&app.db)
        .await
        .unwrap()
        .unwrap();
    let mut row = row.into_active_model();
    row.start_time = Set(db_now(&app).await - ChronoDuration::seconds(1));
    row.update(&app.db).await.unwrap();
    assert_eq!(
        app.post_with_token(&bracket_route(contest_id, "/setup"), &smaller, &staff)
            .await
            .status,
        200
    );
    let bracket = app
        .get_with_token(&bracket_route(contest_id, "/bracket"), &staff)
        .await;
    assert_eq!(bracket.body["player_count"], 8);
    assert_eq!(bracket.body["matches"].as_array().unwrap().len(), 4);
    assert_eq!(bracket.body["matches"][0]["stage_count"], 3);
    assert_eq!(
        app.get_with_token(&bracket_route(contest_id, "/setup"), &players[0].token)
            .await
            .status,
        403
    );
    assert_eq!(
        app.post_with_token(&bracket_route(contest_id, "/setup"), &original, &staff)
            .await
            .status,
        409
    );
    let bad = app
        .post_with_token(
            &bracket_route(contest_id, "/matches/0/order"),
            &json!({"order": rounds[0].group_b}),
            &players[0].token,
        )
        .await;
    assert_eq!(bad.status, 400);
    assert_eq!(
        app.post_with_token(
            &bracket_route(contest_id, "/matches/0/start"),
            &json!({}),
            &staff
        )
        .await
        .status,
        200
    );
    for (index, problem) in smaller["rounds"][0]["group_a"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        // The match moves on when its state commits; the previous verdict's
        // admission slot is released just after that, so a submit landing in
        // between is refused as still in flight. Retry through that window.
        let released_by = tokio::time::Instant::now() + Duration::from_secs(10);
        let submitted = loop {
            let submitted = submit(
                &app,
                contest_id,
                problem.as_i64().unwrap() as i32,
                &players[0].token,
                "ACCEPT",
            )
            .await;
            if submitted.status == 201
                || !submitted.text.contains("SUBMISSION_IN_FLIGHT")
                || tokio::time::Instant::now() >= released_by
            {
                break submitted;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        assert_eq!(submitted.status, 201, "{}", submitted.text);
        // Wait for this submission's verdict to move the match on: the next
        // submission is refused while this one is still being judged.
        let judged_by = tokio::time::Instant::now() + Duration::from_secs(60);
        let next = loop {
            let next = get_match(&app, contest_id, 0, &staff).await;
            if next["state"] == "decided"
                || next["current_xiaoju_index"].as_u64().unwrap() > index as u64
            {
                break next;
            }
            assert!(
                tokio::time::Instant::now() < judged_by,
                "submission {index} was never judged: {next}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        if index < 4 {
            assert_eq!(next["state"], "in_progress", "{next}");
        } else {
            assert_eq!(next["state"], "decided", "{next}");
            assert_eq!(next["score_a"], 5);
        }
    }
    assert_eq!(
        app.get_with_token(&bracket_route(contest_id, "/matches/4"), &staff)
            .await
            .status,
        404
    );
    for id in 1..4 {
        assert_eq!(
            app.post_with_token(
                &bracket_route(contest_id, &format!("/matches/{id}/force-decide")),
                &json!({"winner":players[id as usize * 2].id}),
                &staff
            )
            .await
            .status,
            200
        );
    }
    let next = get_match(&app, contest_id, 4, &staff).await;
    assert_eq!(next["round"], 2);
    assert_eq!(next["group_a"].as_array().unwrap().len(), 3);
    // Future-stage rules lock as soon as ordering opens.
    smaller["rounds"][1]["xiaoju_seconds"] = json!(120);
    assert_eq!(
        app.post_with_token(&bracket_route(contest_id, "/setup"), &smaller, &staff)
            .await
            .status,
        409
    );
}

#[tokio::test]
async fn future_stage_edit_racing_with_opening_keeps_every_match_on_the_frozen_rules() {
    let fx = setup_fixture_with_timing(120, 0, 120).await;
    finish_first_stage(&fx.app, fx.contest_id, &fx.staff_token, &fx.players, 1).await;
    let seeds: Vec<_> = fx.players.iter().map(|p| p.id).collect();
    let mut edited = full_setup_body(&fx.rounds, &seeds, 120, 0, 120);
    for group in ["group_a", "group_b"] {
        let extra = edited["rounds"][3][group]
            .as_array_mut()
            .unwrap()
            .drain(..2)
            .collect::<Vec<_>>();
        edited["rounds"][1][group]
            .as_array_mut()
            .unwrap()
            .extend(extra);
    }
    edited["rounds"][1]["xiaoju_seconds"] = json!(300);
    let setup_route = bracket_route(fx.contest_id, "/setup");
    let (changed, finished) = tokio::join!(
        fx.app
            .post_with_token(&setup_route, &edited, &fx.staff_token),
        force_decide(&fx, 0, Some(fx.players[0].id)),
    );
    assert_eq!(finished.status, 200, "{}", finished.text);
    assert!([200, 409].contains(&changed.status), "{}", changed.text);
    let saved = fx
        .app
        .get_with_token(&bracket_route(fx.contest_id, "/setup"), &fx.staff_token)
        .await;
    assert_eq!(saved.body["setup"]["opened_rounds"], 2);
    let stage = &saved.body["setup"]["rounds"][1];
    assert_eq!(
        stage["group_a"].as_array().unwrap().len(),
        if changed.status == 200 { 5 } else { 3 }
    );
    for id in 8..12 {
        let view = get_match(&fx.app, fx.contest_id, id, &fx.staff_token).await;
        assert_eq!(
            view["group_a"].as_array().unwrap().len(),
            stage["group_a"].as_array().unwrap().len()
        );
        assert_eq!(start_match(&fx, id).await.status, 200);
        let playing = get_match(&fx.app, fx.contest_id, id, &fx.staff_token).await;
        assert_eq!(
            playing["current_xiaoju_deadline_ms"].as_i64().unwrap()
                - playing["current_xiaoju_opened_at_ms"].as_i64().unwrap(),
            stage["xiaoju_seconds"].as_i64().unwrap() * 1000
        );
    }
}

#[tokio::test]
async fn smallest_and_largest_brackets_complete_through_every_stage() {
    use sea_orm::{DbBackend, Statement};
    for player_count in [2u32, 128] {
        let (app, _plugins, staff, contest_id, rounds, players) =
            contest_and_rounds_for_setup_probe("Bracket size boundaries").await;
        let mut seeds: Vec<_> = players.iter().map(|p| p.id).collect();
        if player_count > 16 {
            // Seed the large fixture in one DB write; password hashing and
            // authenticating 112 unused accounts does not exercise the bracket.
            let rows = app
                .db
                .query_all_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    r#"INSERT INTO "user" (username, display_name, password, created_at, credentials_changed_at)
                   SELECT 'boundary_player_' || n, 'boundary_player_' || n, password, now(), now()
                   FROM "user" CROSS JOIN generate_series(1, 112) AS n WHERE id = $1
                   RETURNING id"#,
                    [players[0].id.into()],
                ))
                .await
                .unwrap();
            seeds.extend(rows.iter().map(|r| r.try_get::<i32>("", "id").unwrap()));
            app.db.execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO contest_user (contest_id, user_id, registered_at) SELECT $1, id, now() FROM \"user\" WHERE username LIKE 'boundary_player_%'",
                [contest_id.into()],
            )).await.unwrap();
        }
        seeds.truncate(player_count as usize);
        let stage_count = player_count.ilog2() as usize;
        let problems: Vec<_> = rounds
            .iter()
            .flat_map(|r| r.group_a.into_iter().chain(r.group_b).chain([r.tiebreak]))
            .collect();
        let rules: Vec<_> = problems
            .as_chunks::<3>()
            .0
            .iter()
            .take(stage_count)
            .map(|p| {
                json!({"group_a":[p[0]], "group_b":[p[1]], "tiebreak":[p[2]],
                "xiaoju_seconds":60, "tiebreak_seconds":90, "break_before_seconds":0})
            })
            .collect();
        let response = app
            .post_with_token(
                &bracket_route(contest_id, "/setup"),
                &json!({"seeds":seeds,"rounds":rules}),
                &staff,
            )
            .await;
        assert_eq!(response.status, 200, "{}", response.text);
        let mut expected_matches = player_count / 2;
        for round in 1..=stage_count {
            let view = app
                .get_with_token(&bracket_route(contest_id, "/bracket"), &staff)
                .await;
            assert_eq!(view.status, 200, "{}", view.text);
            let matches = view.body["matches"].as_array().unwrap();
            assert_eq!(matches.len(), expected_matches as usize);
            let active: Vec<_> = matches.iter().filter(|m| m["round"] == round).collect();
            assert_eq!(active.len(), (player_count >> round) as usize);
            for m in active {
                assert_eq!(m["stage_count"], stage_count);
                assert_eq!(m["state"], "ordering");
                let response = app
                    .post_with_token(
                        &bracket_route(contest_id, &format!("/matches/{}/force-decide", m["id"])),
                        &json!({"winner":m["player_a"]}),
                        &staff,
                    )
                    .await;
                assert_eq!(response.status, 200, "{}", response.text);
            }
            expected_matches += player_count >> (round + 1);
        }
        let final_match = get_match(&app, contest_id, (player_count - 2) as u8, &staff).await;
        assert_eq!(final_match["state"], "decided");
        assert_eq!(final_match["winner"], seeds[0]);
        let saved = app
            .get_with_token(&bracket_route(contest_id, "/setup"), &staff)
            .await;
        assert_eq!(saved.body["setup"]["opened_rounds"], stage_count);
    }
}
