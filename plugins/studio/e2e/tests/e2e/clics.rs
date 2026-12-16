//! The CLICS bridge against a real server: it reads a contest through a
//! broadcast key, as the overlays do, and serves it to ICPC tools as the
//! CLICS Contest API. Nothing a frozen board holds back reaches the frozen
//! account, the event feed resumes after a token, and the accounts are the
//! only way in.

use std::time::Duration;

use broccoli_feeds::clics::accounts::{Accounts, View};
use broccoli_feeds::clics::run::{ClicsOptions, run_on};
use chrono::Utc;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use common::Verdict;

use crate::common::{E2eTestApp, JudgedSeed};
use crate::relay_media::until;

struct Bridge {
    url: String,
    accounts: Accounts,
    client: reqwest::Client,
    stop: CancellationToken,
}

impl Bridge {
    async fn get(&self, view: Option<View>, path: &str) -> (u16, Value) {
        let mut request = self.client.get(format!("{}{path}", self.url));
        if let Some(view) = view {
            request = request.basic_auth(view.name(), Some(self.accounts.password(view)));
        }
        let response = request.send().await.unwrap();
        let status = response.status().as_u16();
        (status, response.json().await.unwrap_or(Value::Null))
    }
}

/// An ICPC contest five hours long, started 250 minutes ago with the last
/// hour frozen: two teams, two problems, two runs before the freeze and two
/// in it.
#[tokio::test(flavor = "multi_thread")]
async fn the_bridge_serves_the_frozen_contest_to_icpc_tools() {
    let app = E2eTestApp::start(plugin_e2e_support::stack_with(&["studio"])).await;
    let admin = app
        .create_user_with_role("clics_admin", "pass1234", "admin")
        .await;
    let ana = app.create_authenticated_user("clics_ana", "pass1234").await;
    let ben = app.create_authenticated_user("clics_ben", "pass1234").await;
    let a = app.create_problem(&admin, "Clics A").await;
    let b = app.create_problem(&admin, "Clics B").await;
    let contest = app
        .create_typed_contest(&admin, "Clics Finals", "icpc", true, false)
        .await;
    for (problem, label) in [(a, "A"), (b, "B")] {
        app.add_problem_to_contest_with_label(contest, problem, label, &admin)
            .await;
    }
    app.register_for_contest(contest, &ana).await;
    app.register_for_contest(contest, &ben).await;
    let config = format!("/api/v1/contests/{contest}/config/icpc/contest");
    let res = app
        .put_with_token(
            &config,
            &json!({"config": {"public_standings": true, "freeze_minutes": 60}}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    app.set_enablement(&config, Some(true), &admin).await;
    let now = Utc::now();
    let start = now - chrono::Duration::minutes(250);
    let res = app
        .patch_with_token(
            &format!("/api/v1/contests/{contest}"),
            &json!({
                "activate_time": start - chrono::Duration::minutes(1),
                "start_time": start,
                "end_time": start + chrono::Duration::minutes(300),
            }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let id_of = |token: &str| {
        let token = token.to_owned();
        let app = &app;
        async move {
            let me = app.get_with_token("/api/v1/auth/me", &token).await;
            me.body["id"].as_i64().unwrap() as i32
        }
    };
    let (ana_id, ben_id) = (id_of(&ana).await, id_of(&ben).await);
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest}/participants/{ana_id}/profile"),
            &json!({ "organization": "Tsinghua University" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let seed = |user_id, problem_id, verdict, minute: i64| JudgedSeed {
        user_id,
        problem_id,
        contest_id: contest,
        contest_type: "icpc".into(),
        verdict,
        score: 0.0,
        created_at: start + chrono::Duration::minutes(minute),
    };
    let before = [
        app.seed_judged_submission(seed(ana_id, a, Verdict::Accepted, 20))
            .await,
        app.seed_judged_submission(seed(ben_id, a, Verdict::WrongAnswer, 30))
            .await,
    ];
    let frozen = [
        app.seed_judged_submission(seed(ben_id, b, Verdict::Accepted, 245))
            .await,
        app.seed_judged_submission(seed(ana_id, b, Verdict::WrongAnswer, 246))
            .await,
    ];
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest}/broadcast-keys"),
            &json!({ "label": "CLICS" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let key = res.body["key"].as_str().unwrap().to_string();

    let dir = tempfile::tempdir().unwrap();
    // Made before the bridge starts, which then reads them.
    let accounts = Accounts::load_or_make(dir.path()).unwrap().0;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let stop = CancellationToken::new();
    let running = tokio::spawn(run_on(
        ClicsOptions {
            server: app.base_url.clone(),
            contest_id: contest,
            key,
            dir: dir.path().to_owned(),
            bind: listener.local_addr().unwrap(),
        },
        listener,
        stop.clone(),
    ));
    let bridge = Bridge {
        url,
        accounts,
        client: reqwest::Client::new(),
        stop: stop.clone(),
    };
    let cid = contest.to_string();
    let path = |p: &str| format!("/api/contests/{cid}{p}");
    until("the bridge has read the contest", || async {
        bridge
            .get(Some(View::Frozen), &path("/submissions"))
            .await
            .1
            .as_array()
            .is_some_and(|subs| subs.len() == 4)
    })
    .await;

    // Only the accounts get in; the full view waits for a staff sign-in.
    assert_eq!(bridge.get(None, "/api").await.0, 401);
    let (status, body) = bridge.get(Some(View::Full), &path("")).await;
    assert_eq!(status, 503, "{body}");

    let (_, api) = bridge.get(Some(View::Frozen), "/api").await;
    assert_eq!(api["version"], "2026-01");
    let (_, info) = bridge.get(Some(View::Frozen), &path("")).await;
    assert_eq!(info["name"], "Clics Finals");
    assert_eq!(info["duration"], "5:00:00.000");
    assert_eq!(info["scoreboard_freeze_duration"], "1:00:00.000");
    assert_eq!(info["scoreboard_type"], "pass-fail");
    let (_, state) = bridge.get(Some(View::Frozen), &path("/state")).await;
    assert!(state["started"].is_string(), "{state}");
    assert!(state["frozen"].is_string(), "{state}");
    assert_eq!(state["ended"], Value::Null);

    // Every run is a submission; only those before the freeze are judged.
    let (_, judgements) = bridge.get(Some(View::Frozen), &path("/judgements")).await;
    let judged: Vec<&str> = judgements
        .as_array()
        .unwrap()
        .iter()
        .map(|j| j["submission_id"].as_str().unwrap())
        .collect();
    let mut expected: Vec<String> = before.iter().map(i32::to_string).collect();
    expected.sort();
    assert_eq!(judged, expected, "{judgements}");
    for id in frozen {
        let (status, _) = bridge
            .get(Some(View::Frozen), &path(&format!("/judgements/{id}")))
            .await;
        assert_eq!(status, 404);
        let (status, sub) = bridge
            .get(Some(View::Frozen), &path(&format!("/submissions/{id}")))
            .await;
        assert_eq!(status, 200, "{sub}");
    }
    let (_, ac) = bridge
        .get(
            Some(View::Frozen),
            &path(&format!("/judgements/{}", before[0])),
        )
        .await;
    assert_eq!(ac["judgement_type_id"], "AC");

    // The scoreboard is the board's: Ana first on A, B pending for both.
    let (_, board) = bridge.get(Some(View::Frozen), &path("/scoreboard")).await;
    let rows = board["rows"].as_array().unwrap();
    assert_eq!(rows[0]["team_id"], ana_id.to_string(), "{board}");
    assert_eq!(rows[0]["score"]["num_solved"], 1, "{board}");
    assert_eq!(rows[0]["score"]["total_time"], "0:20:00.000", "{board}");
    assert_eq!(rows[1]["problems"][1]["num_pending"], 1, "{board}");
    let (_, teams) = bridge.get(Some(View::Frozen), &path("/teams")).await;
    let ana_team = teams
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == *ana_id.to_string())
        .unwrap();
    let (_, org) = bridge
        .get(
            Some(View::Frozen),
            &path(&format!(
                "/organizations/{}",
                ana_team["organization_id"].as_str().unwrap()
            )),
        )
        .await;
    assert_eq!(org["name"], "Tsinghua University");

    // The feed sends every object, what is referred to first, and resumes
    // after a token with nothing repeated.
    let feed_path = path("/event-feed");
    let events = feed_lines(&bridge, &feed_path, Duration::from_secs(2)).await;
    let kinds: Vec<&str> = events.iter().map(|e| e["type"].as_str().unwrap()).collect();
    assert_eq!(kinds[0], "contest", "{kinds:?}");
    let first_judgement = kinds.iter().position(|k| *k == "judgements").unwrap();
    let last_submission = kinds.iter().rposition(|k| *k == "submissions").unwrap();
    assert!(last_submission < first_judgement, "{kinds:?}");
    assert_eq!(kinds.iter().filter(|k| **k == "submissions").count(), 4);
    let middle = events[2]["token"].as_str().unwrap();
    let rest = feed_lines(
        &bridge,
        &format!("{feed_path}?since_token={middle}"),
        Duration::from_secs(2),
    )
    .await;
    assert_eq!(rest.len(), events.len() - 3);
    let (status, _) = bridge
        .get(Some(View::Frozen), &format!("{feed_path}?since_token=nope"))
        .await;
    assert_eq!(status, 400);
    let (status, _) = bridge
        .get(Some(View::Frozen), &format!("{feed_path}?since_id=1"))
        .await;
    assert_eq!(status, 400);

    bridge.stop.cancel();
    running.await.unwrap().unwrap();
}

/// The event feed at `path`'s lines that arrive within `wait`.
async fn feed_lines(bridge: &Bridge, path: &str, wait: Duration) -> Vec<Value> {
    let mut response = bridge
        .client
        .get(format!("{}{path}", bridge.url))
        .basic_auth("frozen", Some(bridge.accounts.password(View::Frozen)))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let mut text = String::new();
    let deadline = tokio::time::Instant::now() + wait;
    while let Ok(Ok(Some(chunk))) = tokio::time::timeout_at(deadline, response.chunk()).await {
        text.push_str(std::str::from_utf8(&chunk).unwrap());
    }
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}
