//! The CLICS bridge against a real server: it reads a contest through a
//! broadcast key, as the overlays do, and serves it to ICPC tools as the
//! CLICS Contest API. Nothing a frozen board holds back reaches the frozen
//! account, the event feed resumes after a token, and the accounts are the
//! only way in.

use std::time::Duration;

use broccoli_feeds::clics::accounts::{Accounts, View};
use broccoli_feeds::clics::run::{ClicsOptions, NO_STAFF, NOT_STAFF, run_on};
use chrono::Utc;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use common::{SubmissionStatus, Verdict};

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
        status: SubmissionStatus::Judged,
        verdict: Some(verdict),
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
    assert_eq!(body["message"], NO_STAFF);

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

    // The full view: a contestant signed in to the bridge sees the board
    // frozen, so the view refuses rather than pass that off as everything.
    let staff = |token: String| {
        let (server, dir) = (app.base_url.clone(), dir.path().to_owned());
        async move {
            tokio::task::spawn_blocking(move || {
                broccoli_feeds::clics::login::login_with_token(&server, &dir, &token)
            })
            .await
            .unwrap()
            .unwrap()
        }
    };
    assert_eq!(staff(ana.clone()).await, "clics_ana");
    let refusal = |message: &'static str| {
        let (bridge, path) = (&bridge, &path);
        async move {
            let (status, body) = bridge.get(Some(View::Full), &path("")).await;
            status == 503 && body["message"] == message
        }
    };
    until("the full view refuses a contestant", || refusal(NOT_STAFF)).await;
    // Operations hears that the full view is not served, and why.
    until("the bridge reports the contestant is not staff", || async {
        let sources = app
            .get_with_token(
                &format!("/api/v1/contests/{contest}/broadcast/sources"),
                &admin,
            )
            .await;
        sources.body["sources"].as_array().is_some_and(|all| {
            all.iter().any(|s| {
                s["kind"] == "clics"
                    && s["health"] == "degraded"
                    && s["issues"][0]["condition"] == "not-staff"
                    && s["showing"].as_str().is_some_and(|showing| {
                        showing
                            .starts_with("frozen only (clics_ana does not see the whole contest)")
                    })
            })
        })
    })
    .await;
    // An organizer sees through the freeze: every judgement, while the
    // frozen view still holds the frozen ones back.
    assert_eq!(staff(admin.clone()).await, "clics_admin");
    until("the full view reads as the organizer", || async {
        bridge
            .get(Some(View::Full), &path("/judgements"))
            .await
            .1
            .as_array()
            .is_some_and(|j| j.len() == 4)
    })
    .await;
    let (_, frozen_judgements) = bridge.get(Some(View::Frozen), &path("/judgements")).await;
    assert_eq!(frozen_judgements.as_array().unwrap().len(), 2);
    let (_, full_board) = bridge.get(Some(View::Full), &path("/scoreboard")).await;
    let ben_row = full_board["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["team_id"] == *ben_id.to_string())
        .unwrap();
    assert_eq!(ben_row["score"]["num_solved"], 1, "{full_board}");
    // The bridge reports to Broccoli as a source Operations watches.
    until("the bridge reports who it reads as", || async {
        let sources = app
            .get_with_token(
                &format!("/api/v1/contests/{contest}/broadcast/sources"),
                &admin,
            )
            .await;
        sources.body["sources"].as_array().is_some_and(|all| {
            all.iter().any(|s| {
                s["kind"] == "clics"
                    && s["showing"].as_str().is_some_and(|showing| {
                        showing.starts_with("frozen and full (as clics_admin)")
                    })
            })
        })
    })
    .await;
    // Signed out, the full view stops; the frozen view goes on.
    let (server, place) = (app.base_url.clone(), dir.path().to_owned());
    let removed =
        tokio::task::spawn_blocking(move || broccoli_feeds::clics::login::logout(&server, &place))
            .await
            .unwrap()
            .unwrap();
    assert!(removed);
    until("the full view stops once signed out", || refusal(NO_STAFF)).await;
    assert_eq!(bridge.get(Some(View::Frozen), &path("")).await.0, 200);

    bridge.stop.cancel();
    running.await.unwrap().unwrap();
}

/// After a frozen contest is revealed, the standings an ICPC tool computes
/// from the bridge's own data (its judgements, their types' penalty and the
/// contest's penalty time, by the ICPC rule) are Broccoli's revealed board,
/// rank for rank: a tie on time broken by the last solve, a compile error
/// and a judging error that cost nothing, solves made in the freeze, and
/// two teams with nothing that share a place.
#[tokio::test(flavor = "multi_thread")]
async fn a_revealed_contest_ranks_the_same_from_the_bridges_data() {
    let app = E2eTestApp::start(plugin_e2e_support::stack_with(&["studio"])).await;
    let admin = app
        .create_user_with_role("rank_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Rank Finals", "icpc", true, false)
        .await;
    let mut problems = Vec::new();
    for label in ["A", "B", "C"] {
        let problem = app.create_problem(&admin, &format!("Rank {label}")).await;
        app.add_problem_to_contest_with_label(contest, problem, label, &admin)
            .await;
        problems.push(problem);
    }
    let [a, b, c] = problems[..] else {
        unreachable!()
    };
    let mut teams = Vec::new();
    for n in 1..=6 {
        let token = app
            .create_authenticated_user(&format!("rank_t{n}"), "pass1234")
            .await;
        app.register_for_contest(contest, &token).await;
        let me = app.get_with_token("/api/v1/auth/me", &token).await;
        teams.push(me.body["id"].as_i64().unwrap() as i32);
    }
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
    // Ended ten minutes ago; the freeze ran from minute 240.
    let start = Utc::now() - chrono::Duration::minutes(310);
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
    let runs = [
        // Two solves, 95 minutes: the wrong answer costs 20, the compile
        // error nothing.
        (0, a, Some(Verdict::WrongAnswer), 10),
        (0, a, Some(Verdict::Accepted), 25),
        (0, b, None, 40),
        (0, b, Some(Verdict::Accepted), 50),
        // Two solves, 95 minutes, the last later: below the first.
        (1, a, Some(Verdict::Accepted), 30),
        (1, b, Some(Verdict::Accepted), 65),
        // Three solves, the judging error costing nothing: first.
        (2, a, Some(Verdict::Accepted), 30),
        (2, c, Some(Verdict::SystemError), 70),
        (2, c, Some(Verdict::Accepted), 80),
        (2, b, Some(Verdict::Accepted), 90),
        // Two solves, one in the freeze after a frozen wrong answer.
        (3, a, Some(Verdict::Accepted), 100),
        (3, c, Some(Verdict::WrongAnswer), 250),
        (3, c, Some(Verdict::Accepted), 260),
        // Nothing solved, a try in the freeze; the sixth team tried nothing.
        (4, b, Some(Verdict::WrongAnswer), 245),
    ];
    let run_count = runs.len();
    for (team, problem_id, verdict, minute) in runs {
        app.seed_judged_submission(JudgedSeed {
            user_id: teams[team],
            problem_id,
            contest_id: contest,
            contest_type: "icpc".into(),
            status: if verdict.is_none() {
                SubmissionStatus::CompilationError
            } else {
                SubmissionStatus::Judged
            },
            verdict,
            score: 0.0,
            created_at: start + chrono::Duration::minutes(minute),
        })
        .await;
    }
    let base = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest}");
    let res = app
        .post_with_token(&format!("{base}/reveal"), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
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
    let accounts = Accounts::load_or_make(dir.path()).unwrap().0;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let stop = CancellationToken::new();
    let running = tokio::spawn(run_on(
        ClicsOptions {
            server: app.base_url.clone(),
            contest_id: contest,
            key: key.clone(),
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
        stop,
    };
    let cid = contest.to_string();
    let path = |p: &str| format!("/api/contests/{cid}{p}");
    until("the bridge has read every result", || async {
        bridge
            .get(Some(View::Frozen), &path("/judgements"))
            .await
            .1
            .as_array()
            .is_some_and(|j| j.len() == run_count)
    })
    .await;
    let get = |p: &'static str| {
        let (bridge, path) = (&bridge, &path);
        async move { bridge.get(Some(View::Frozen), &path(p)).await.1 }
    };
    let (info, clics_teams, types, submissions, judgements, served, state) = (
        get("").await,
        get("/teams").await,
        get("/judgement-types").await,
        get("/submissions").await,
        get("/judgements").await,
        get("/scoreboard").await,
        get("/state").await,
    );
    // Started after the reveal, the bridge never saw the board frozen, and
    // says only what it saw.
    assert!(state["ended"].is_string(), "{state}");
    let from_clics = icpc_ranks(&info, &clics_teams, &types, &submissions, &judgements);

    let board = app
        .client
        .get(format!("{}{base}/board", app.base_url))
        .header("X-Broadcast-Key", &key)
        .send()
        .await
        .unwrap();
    let board = crate::common::TestResponse::from_response(board).await;
    assert_eq!(board.status, 200, "{}", board.text);
    assert_eq!(board.body["held_back"], false, "{}", board.text);
    let revealed: Vec<(String, u64)> = board.body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["user_id"].to_string(), row["rank"].as_u64().unwrap()))
        .collect();
    let by_rank = |mut ranks: Vec<(String, u64)>| {
        ranks.sort_by(|x, y| (x.1, &x.0).cmp(&(y.1, &y.0)));
        ranks
    };
    let board_sorted = by_rank(revealed.clone());
    assert_eq!(
        by_rank(from_clics.clone()),
        board_sorted,
        "CLICS {from_clics:?}, board {revealed:?}"
    );
    // And both are the standings the runs call for.
    let expected = by_rank(
        [(2, 1), (0, 2), (1, 3), (3, 4), (4, 5), (5, 5)]
            .iter()
            .map(|(t, r)| (teams[*t].to_string(), *r))
            .collect(),
    );
    assert_eq!(board_sorted, expected);
    // The scoreboard the bridge serves is the same board.
    let served_ranks: Vec<(String, u64)> = served["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["team_id"].as_str().unwrap().to_owned(),
                row["rank"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(by_rank(served_ranks), board_sorted);

    bridge.stop.cancel();
    running.await.unwrap().unwrap();
}

/// Each team's rank by the ICPC rule, from CLICS data alone: problems
/// solved, then total time (the minute of each solve plus the contest's
/// penalty time for each earlier try whose judgement type costs penalty),
/// then the solve minutes, latest first. Equal teams share a rank.
fn icpc_ranks(
    contest: &Value,
    teams: &Value,
    types: &Value,
    submissions: &Value,
    judgements: &Value,
) -> Vec<(String, u64)> {
    let minutes = |reltime: &str| -> i64 {
        let mut parts = reltime.split(':');
        let h: i64 = parts.next().unwrap().parse().unwrap();
        let m: i64 = parts.next().unwrap().parse().unwrap();
        h * 60 + m
    };
    let penalty_time = minutes(contest["penalty_time"].as_str().expect("penalty_time"));
    let kinds: std::collections::HashMap<&str, (bool, bool)> = types
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["id"].as_str().unwrap(),
                (
                    t["solved"].as_bool().unwrap(),
                    t["penalty"].as_bool().expect("penalty"),
                ),
            )
        })
        .collect();
    let verdict_of: std::collections::HashMap<&str, &str> = judgements
        .as_array()
        .unwrap()
        .iter()
        .map(|j| {
            (
                j["submission_id"].as_str().unwrap(),
                j["judgement_type_id"].as_str().unwrap(),
            )
        })
        .collect();
    let mut subs: Vec<&Value> = submissions.as_array().unwrap().iter().collect();
    subs.sort_by_key(|s| minutes(s["contest_time"].as_str().unwrap()));
    // (team, problem) -> (solved minute, tries before)
    let mut cells: std::collections::BTreeMap<(&str, &str), (Option<i64>, i64)> =
        std::collections::BTreeMap::new();
    let every_team: Vec<&str> = teams
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    for sub in subs {
        let team = sub["team_id"].as_str().unwrap();
        let cell = cells
            .entry((team, sub["problem_id"].as_str().unwrap()))
            .or_insert((None, 0));
        if cell.0.is_some() {
            continue;
        }
        let Some(kind) = verdict_of.get(sub["id"].as_str().unwrap()) else {
            continue;
        };
        let (solved, penalty) = kinds[kind];
        if solved {
            cell.0 = Some(minutes(sub["contest_time"].as_str().unwrap()));
        } else if penalty {
            cell.1 += 1;
        }
    }
    let score = |team: &str| {
        let mut solves: Vec<i64> = Vec::new();
        let mut total = 0;
        for ((t, _), (solved, tries)) in &cells {
            if *t == team
                && let Some(minute) = solved
            {
                solves.push(*minute);
                total += minute + tries * penalty_time;
            }
        }
        solves.sort_unstable_by(|x, y| y.cmp(x));
        (std::cmp::Reverse(solves.len()), total, solves)
    };
    every_team
        .iter()
        .map(|team| {
            let mine = score(team);
            let better = every_team
                .iter()
                .filter(|other| score(other) < mine)
                .count();
            ((*team).to_owned(), better as u64 + 1)
        })
        .collect()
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
