//! The director against a real server: with a director key it reads the
//! contest's board and runs as an overlay does, and the contest's staff read
//! its suggestions from studio; a run judged while it runs reaches the list,
//! a key put in the relay's key file starts it and a key taken away stops
//! it, and a revoked key ends it.

use std::time::Duration;

use broccoli_feeds::director::{self, DirectorOptions};
use broccoli_feeds::relay::Refused;
use chrono::Utc;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use common::{SubmissionStatus, Verdict};

use crate::common::{E2eTestApp, JudgedSeed};
use crate::relay_media::until;

fn suggestions(contest: i32) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/suggestions")
}

/// The ids of the suggestions staff are served now.
async fn served(app: &E2eTestApp, admin: &str, contest: i32) -> (Vec<String>, Value) {
    let res = app.get_with_token(&suggestions(contest), admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let ids = res.body["list"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|each| each["id"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    (ids, res.body)
}

struct Contest {
    id: i32,
    admin: String,
    ana: i32,
    ben: i32,
    a: i32,
    b: i32,
    start: chrono::DateTime<Utc>,
}

/// An ICPC contest half an hour into five, with public standings and no
/// freeze, and two teams.
async fn contest(app: &E2eTestApp) -> Contest {
    contest_from(app, Utc::now() - chrono::Duration::minutes(30)).await
}

/// The same contest, of five hours from `start`.
async fn contest_from(app: &E2eTestApp, start: chrono::DateTime<Utc>) -> Contest {
    let admin = app
        .create_user_with_role("dir_admin", "pass1234", "admin")
        .await;
    let ana = app.create_authenticated_user("dir_ana", "pass1234").await;
    let ben = app.create_authenticated_user("dir_ben", "pass1234").await;
    let a = app.create_problem(&admin, "Director A").await;
    let b = app.create_problem(&admin, "Director B").await;
    let id = app
        .create_typed_contest(&admin, "Director Finals", "icpc", true, false)
        .await;
    for (problem, label) in [(a, "A"), (b, "B")] {
        app.add_problem_to_contest_with_label(id, problem, label, &admin)
            .await;
    }
    app.register_for_contest(id, &ana).await;
    app.register_for_contest(id, &ben).await;
    let config = format!("/api/v1/contests/{id}/config/icpc/contest");
    let res = app
        .put_with_token(
            &config,
            &json!({"config": {"public_standings": true, "freeze_minutes": 0}}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    app.set_enablement(&config, Some(true), &admin).await;
    let res = app
        .patch_with_token(
            &format!("/api/v1/contests/{id}"),
            &json!({
                "activate_time": start - chrono::Duration::minutes(1),
                "start_time": start,
                "end_time": start + chrono::Duration::minutes(300),
            }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let me = |token: String| async move {
        app.get_with_token("/api/v1/auth/me", &token).await.body["id"]
            .as_i64()
            .unwrap() as i32
    };
    Contest {
        id,
        ana: me(ana).await,
        ben: me(ben).await,
        admin,
        a,
        b,
        start,
    }
}

impl Contest {
    async fn judged(&self, app: &E2eTestApp, user_id: i32, problem_id: i32, minute: i64) -> i32 {
        app.seed_judged_submission(JudgedSeed {
            user_id,
            problem_id,
            contest_id: self.id,
            contest_type: "icpc".into(),
            status: SubmissionStatus::Judged,
            verdict: Some(Verdict::Accepted),
            score: 0.0,
            created_at: self.start + chrono::Duration::minutes(minute),
        })
        .await
    }

    /// A director key: its id, to revoke it, and the key.
    async fn director_key(&self, app: &E2eTestApp) -> (i64, String) {
        let res = app
            .post_with_token(
                &format!("/api/v1/contests/{}/broadcast-keys", self.id),
                &json!({ "label": "Director", "scope": "director" }),
                &self.admin,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
        (
            res.body["broadcast_key"]["id"].as_i64().unwrap(),
            res.body["key"].as_str().unwrap().to_owned(),
        )
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_director_posts_what_the_board_and_runs_say_until_its_key_is_revoked() {
    let app = E2eTestApp::start(plugin_e2e_support::stack_with(&["studio"])).await;
    let c = contest(&app).await;
    c.judged(&app, c.ana, c.a, 25).await;
    let (key_id, key) = c.director_key(&app).await;
    let (ids, body) = served(&app, &c.admin, c.id).await;
    assert!(ids.is_empty() && body["stale"] == true, "{body}");

    let stop = CancellationToken::new();
    let running = tokio::spawn(director::run(
        DirectorOptions {
            server: app.base_url.clone(),
            contest_id: c.id,
            key,
            source: "director-test".into(),
        },
        stop.clone(),
    ));
    let first_a = format!("first-solve:{}:A", c.ana);
    until("the director suggests the first solve of A", || async {
        served(&app, &c.admin, c.id).await.0.contains(&first_a)
    })
    .await;
    let (_, body) = served(&app, &c.admin, c.id).await;
    assert_eq!(body["stale"], false, "{body}");
    assert_eq!(body["engine"], director::ENGINE, "{body}");

    // A run judged while the director runs reaches the list in seconds.
    c.judged(&app, c.ben, c.b, 29).await;
    let first_b = format!("first-solve:{}:B", c.ben);
    until("the director suggests the first solve of B", || async {
        served(&app, &c.admin, c.id).await.0.contains(&first_b)
    })
    .await;

    // Operations hears it as a watched source.
    until("Operations hears the director", || async {
        let res = app
            .get_with_token(
                &format!("/api/v1/contests/{}/broadcast/sources", c.id),
                &c.admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        res.text.contains("director-test") && res.text.contains("\"director\"")
    })
    .await;

    // A revoked key ends the run: no retry helps.
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{}/broadcast-keys/{key_id}/revoke", c.id),
            &json!({}),
            &c.admin,
        )
        .await;
    assert!(res.status < 300, "{}", res.text);
    let ended = tokio::time::timeout(Duration::from_secs(30), running)
        .await
        .expect("the director ends once its key is revoked")
        .unwrap();
    let e = ended.expect_err("a revoked key is an error");
    assert!(e.downcast_ref::<Refused>().is_some(), "{e:#}");
    stop.cancel();
}

/// Before the start the run feed is hidden from a key, yet the director
/// posts: an empty list as each heartbeat, so a director who turns Auto on
/// in the pre-show sees it live, and it does not lapse for want of a post.
#[tokio::test(flavor = "multi_thread")]
async fn the_director_posts_before_the_contest_starts() {
    let app = E2eTestApp::start(plugin_e2e_support::stack_with(&["studio"])).await;
    let c = contest_from(&app, Utc::now() + chrono::Duration::minutes(10)).await;
    let (_, key) = c.director_key(&app).await;
    let runs = app
        .client
        .get(format!(
            "{}/api/v1/p/icpc/api/plugins/icpc/contests/{}/runs",
            app.base_url, c.id
        ))
        .header("X-Broadcast-Key", &key)
        .send()
        .await
        .unwrap();
    let runs = crate::common::TestResponse::from_response(runs).await;
    assert_eq!(runs.status, 403, "hidden before the start: {}", runs.text);
    // The setup page reads that the contest has not started, so it shows
    // the hidden run feed as expected, not as a failure.
    let feeds = app
        .get_with_token(
            &format!(
                "/api/v1/p/studio/api/plugins/studio/contests/{}/feeds",
                c.id
            ),
            &c.admin,
        )
        .await;
    assert_eq!(feeds.status, 200, "{}", feeds.text);
    assert_eq!(feeds.body["started"], false, "{}", feeds.text);

    let stop = CancellationToken::new();
    let running = tokio::spawn(director::run(
        DirectorOptions {
            server: app.base_url.clone(),
            contest_id: c.id,
            key,
            source: "director-prestart".into(),
        },
        stop.clone(),
    ));
    until("the director posts before the start", || async {
        served(&app, &c.admin, c.id).await.1["stale"] == false
    })
    .await;
    let (ids, body) = served(&app, &c.admin, c.id).await;
    assert!(ids.is_empty(), "{body}");
    // And it goes on posting, heartbeat by heartbeat: the list is still
    // fresh after six heartbeats, twice the three a list stays fresh for
    // without a post.
    let first = std::time::Instant::now();
    let fresh = director::HEARTBEAT * 6;
    until("the director keeps posting", || async {
        served(&app, &c.admin, c.id).await.1["stale"] == false && first.elapsed() > fresh
    })
    .await;
    stop.cancel();
    running.await.unwrap().unwrap();
}

/// A contest that keeps its standings to the organizers hides its run feed
/// from a key: the director posts an empty list, which reads as an engine with
/// nothing to say, and reports it as no fault; the stories come back with
/// the standings.
#[tokio::test(flavor = "multi_thread")]
async fn the_director_posts_an_empty_list_while_the_standings_are_hidden() {
    let app = E2eTestApp::start(plugin_e2e_support::stack_with(&["studio"])).await;
    let c = contest(&app).await;
    c.judged(&app, c.ana, c.a, 25).await;
    let standings = |public: bool| {
        let (app, admin, id) = (&app, &c.admin, c.id);
        async move {
            let res = app
                .put_with_token(
                    &format!("/api/v1/contests/{id}/config/icpc/contest"),
                    &json!({"config": {"public_standings": public, "freeze_minutes": 0}}),
                    admin,
                )
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
        }
    };
    standings(false).await;
    let (_, key) = c.director_key(&app).await;
    let stop = CancellationToken::new();
    let running = tokio::spawn(director::run(
        DirectorOptions {
            server: app.base_url.clone(),
            contest_id: c.id,
            key,
            source: "director-hidden".into(),
        },
        stop.clone(),
    ));
    until("Operations hears why there are no suggestions", || async {
        let res = app
            .get_with_token(
                &format!("/api/v1/contests/{}/broadcast/sources", c.id),
                &c.admin,
            )
            .await;
        assert!(!res.text.contains("degraded\""), "{}", res.text);
        res.text.contains("standings are hidden from the public")
    })
    .await;
    let (ids, body) = served(&app, &c.admin, c.id).await;
    assert!(ids.is_empty() && body["stale"] == false, "{body}");
    standings(true).await;
    let first_a = format!("first-solve:{}:A", c.ana);
    until(
        "the first solve is told once the standings show",
        || async { served(&app, &c.admin, c.id).await.0.contains(&first_a) },
    )
    .await;
    stop.cancel();
    running.await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_relay_runs_the_director_while_its_key_file_holds_a_key() {
    let app = E2eTestApp::start(plugin_e2e_support::stack_with(&["studio"])).await;
    let c = contest(&app).await;
    c.judged(&app, c.ana, c.a, 25).await;
    let (_, key) = c.director_key(&app).await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("director-c.key");

    let stop = CancellationToken::new();
    let watching = tokio::spawn(director::run_from_file(
        file.clone(),
        app.base_url.clone(),
        c.id,
        stop.clone(),
    ));
    std::fs::write(&file, format!("{key}\n")).unwrap();
    let first_a = format!("first-solve:{}:A", c.ana);
    until("the key put in the file starts the director", || async {
        served(&app, &c.admin, c.id).await.0.contains(&first_a)
    })
    .await;

    // Taken away, the director stops and its list goes stale.
    std::fs::remove_file(&file).unwrap();
    until("the key taken away stops the director", || async {
        served(&app, &c.admin, c.id).await.1["stale"] == true
    })
    .await;
    stop.cancel();
    watching.await.unwrap();
}

/// How long a verdict takes to reach the list staff read: from the moment a
/// judged run lands to the moment studio serves the story it makes, for a
/// first solve on each of ten problems in turn. Printed as p50, p90 and max
/// for the scorecard; asserted only to arrive.
#[tokio::test(flavor = "multi_thread")]
async fn a_verdict_reaches_the_list_within_the_directors_read_pace() {
    let app = E2eTestApp::start(plugin_e2e_support::stack_with(&["studio"])).await;
    let c = contest(&app).await;
    let labels: Vec<String> = ('C'..='L').map(String::from).collect();
    let mut problems = Vec::new();
    for label in &labels {
        let problem = app
            .create_problem(&c.admin, &format!("Director {label}"))
            .await;
        app.add_problem_to_contest_with_label(c.id, problem, label, &c.admin)
            .await;
        problems.push(problem);
    }
    let (_, key) = c.director_key(&app).await;
    let stop = CancellationToken::new();
    let running = tokio::spawn(director::run(
        DirectorOptions {
            server: app.base_url.clone(),
            contest_id: c.id,
            key,
            source: "director-latency".into(),
        },
        stop.clone(),
    ));
    until("the director posts its first list", || async {
        served(&app, &c.admin, c.id).await.1["stale"] == false
    })
    .await;

    let mut took = Vec::new();
    for (i, (problem, label)) in problems.iter().zip(&labels).enumerate() {
        // Each solve is the newest yet, so it is among the first solves the
        // list keeps.
        let seconds = 25 * 60 + 10 * i64::try_from(i).unwrap();
        // Spread the verdicts over the director's read cycle: each lands a
        // tenth of a cycle later after the last arrival than the one before.
        tokio::time::sleep(director::READ_EVERY.mul_f64(i as f64 / 10.0)).await;
        let landed = std::time::Instant::now();
        let team = if i % 2 == 0 { c.ana } else { c.ben };
        app.seed_judged_submission(JudgedSeed {
            user_id: team,
            problem_id: *problem,
            contest_id: c.id,
            contest_type: "icpc".into(),
            status: SubmissionStatus::Judged,
            verdict: Some(Verdict::Accepted),
            score: 0.0,
            created_at: c.start + chrono::Duration::seconds(seconds),
        })
        .await;
        let id = format!("first-solve:{team}:{label}");
        let deadline = landed + Duration::from_secs(30);
        loop {
            if served(&app, &c.admin, c.id).await.0.contains(&id) {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{id} never arrived");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        took.push(landed.elapsed());
    }
    took.sort();
    let at = |q: f64| took[((took.len() as f64 * q).ceil() as usize).clamp(1, took.len()) - 1];
    eprintln!(
        "verdict to list: p50 {:?}, p90 {:?}, max {:?} over {} verdicts",
        at(0.5),
        at(0.9),
        took[took.len() - 1],
        took.len()
    );
    stop.cancel();
    running.await.unwrap().unwrap();
}
