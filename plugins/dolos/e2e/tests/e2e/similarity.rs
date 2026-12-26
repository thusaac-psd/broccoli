use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{Value, json};
use server::dispatcher::plugin_timer::{TimerConfig, tick_once};

use crate::common::E2eTestApp;

// The programs are contest-sized on purpose: the check skips programs too
// short to judge (about 17 lines), since short solutions to one task look alike.

use crate::common::CPP_ORIGINAL;

/// CPP_ORIGINAL with every name changed, comments added and the layout redone.
const CPP_DISGUISED: &str = r#"
#include <iostream>
#include <vector>
#include <queue>
#include <utility>
using namespace std;

// my own solution, written from scratch
const long long BIG = (long long)4e18;

vector<long long> shortest(int start, const vector<vector<pair<int, int>>> &adj)
{
    vector<long long> best(adj.size(), BIG);
    priority_queue<pair<long long, int>, vector<pair<long long, int>>, greater<>> heap;
    best[start] = 0;
    heap.push({0, start});
    while (!heap.empty())
    {
        auto [cost, node] = heap.top();
        heap.pop();
        if (cost != best[node]) continue; // stale entry
        for (auto [next, len] : adj[node])
        {
            if (best[node] + len < best[next])
            {
                best[next] = best[node] + len;
                heap.push({best[next], next});
            }
        }
    }
    return best;
}

int main()
{
    int cities, roads;
    std::cin >> cities >> roads;
    vector<vector<pair<int, int>>> adj(cities + 1);
    for (int r = 0; r < roads; r++)
    {
        int x, y, z;
        std::cin >> x >> y >> z;
        adj[x].push_back({y, z});
        adj[y].push_back({x, z});
    }
    vector<long long> best = shortest(1, adj);
    for (int c = 1; c <= cities; c++)
    {
        if (best[c] == BIG) cout << -1 << '\n';
        else cout << best[c] << '\n';
    }
    return 0;
}
"#;

/// An independent C++ solution to the same task: Bellman-Ford with scanf.
const CPP_OTHER: &str = r#"
#include <cstdio>
#include <cstring>
#include <algorithm>

struct Edge { int from, to; long long w; };

static Edge edges[400005];
static long long d[100005];

int main() {
    int n, m;
    if (scanf("%d %d", &n, &m) != 2) return 0;
    int cnt = 0;
    for (int i = 0; i < m; ++i) {
        int a, b; long long c;
        scanf("%d %d %lld", &a, &b, &c);
        edges[cnt++] = {a, b, c};
        edges[cnt++] = {b, a, c};
    }
    const long long UNSEEN = -1;
    std::fill(d, d + n + 1, UNSEEN);
    d[1] = 0;
    bool changed = true;
    int rounds = 0;
    while (changed && rounds < n) {
        changed = false;
        ++rounds;
        for (int e = 0; e < cnt; ++e) {
            const Edge &ed = edges[e];
            if (d[ed.from] == UNSEEN) continue;
            long long cand = d[ed.from] + ed.w;
            if (d[ed.to] == UNSEEN || cand < d[ed.to]) {
                d[ed.to] = cand;
                changed = true;
            }
        }
    }
    for (int v = 1; v <= n; ++v) printf("%lld\n", d[v]);
    return 0;
}
"#;

/// A Python solution to the same task.
const PYTHON_SOLUTION: &str = r#"
import sys
import heapq


def main():
    data = sys.stdin.buffer.read().split()
    n, m = int(data[0]), int(data[1])
    graph = [[] for _ in range(n + 1)]
    pos = 2
    for _ in range(m):
        a, b, c = int(data[pos]), int(data[pos + 1]), int(data[pos + 2])
        pos += 3
        graph[a].append((b, c))
        graph[b].append((a, c))
    dist = [None] * (n + 1)
    dist[1] = 0
    heap = [(0, 1)]
    while heap:
        d, u = heapq.heappop(heap)
        if d > dist[u]:
            continue
        for v, w in graph[u]:
            nd = d + w
            if dist[v] is None or nd < dist[v]:
                dist[v] = nd
                heapq.heappush(heap, (nd, v))
    out = []
    for i in range(1, n + 1):
        out.append(str(dist[i] if dist[i] is not None else -1))
    sys.stdout.write("\n".join(out) + "\n")


main()
"#;

fn base(contest_id: i32) -> String {
    format!("/api/v1/p/dolos/api/plugins/dolos/contests/{contest_id}")
}

/// Waits until no problem of the contest has a check queued or running.
async fn checks_finished(app: &E2eTestApp, contest_id: i32, token: &str) -> Value {
    // The e2e stack runs no timer loop: deliver the plugin's timers here. Each
    // delivery runs one problem and the work timer is due again at once, so a
    // bounded number of ticks is enough without waiting on the clock.
    let mut last = String::new();
    for _ in 0..40 {
        tick_once(app.state(), &TimerConfig::default())
            .await
            .expect("timer tick");
        let res = app
            .get_with_token(&format!("{}/overview", base(contest_id)), token)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let problems = res.body["data"]["problems"].as_array().unwrap().clone();
        if problems.iter().all(|p| {
            p["pending"] == false
                && !p["run_status"].is_null()
                && !matches!(p["reference_status"].as_str(), Some("queued" | "running"))
        }) {
            return res.body["data"].clone();
        }
        last = res.text;
    }
    panic!("checks did not finish: {last}");
}

/// Runs one statement against the stack's database; the rows it touched.
async fn sql(app: &E2eTestApp, statement: &str) -> u64 {
    app.db
        .execute_raw(Statement::from_string(DbBackend::Postgres, statement))
        .await
        .expect(statement)
        .rows_affected()
}

struct Setup {
    admin: String,
    contest_id: i32,
    problem_id: i32,
    contestant: String,
}

/// A contest with one problem and four contestants: two submit the same
/// program in disguise, two submit their own.
async fn setup(app: &E2eTestApp) -> Setup {
    let admin = app
        .create_user_with_role("dolos_admin", "password", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "Sum").await;
    app.create_test_case(problem_id, &admin).await;
    let contest_id = app
        .create_contest(&admin, "Integrity Cup", true, false)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    let mut tokens = Vec::new();
    for (name, language, code) in [
        ("alice", "cpp", CPP_ORIGINAL),
        ("bob", "cpp", CPP_DISGUISED),
        ("carol", "cpp", CPP_OTHER),
        ("dave", "python3", PYTHON_SOLUTION),
    ] {
        let token = app.create_authenticated_user(name, "password").await;
        app.register_for_contest(contest_id, &token).await;
        app.create_contest_submission(contest_id, problem_id, &token, language, code)
            .await;
        tokens.push(token);
    }
    Setup {
        admin,
        contest_id,
        problem_id,
        contestant: tokens.remove(0),
    }
}

/// One click checks every problem: the disguised copy is flagged with its
/// matched regions, the independent solutions are not, and a review stays
/// with the two contestants through a re-check.
#[tokio::test(flavor = "multi_thread")]
async fn a_disguised_copy_is_flagged_and_its_review_survives_a_recheck() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let s = setup(&app).await;

    let res = app
        .post_with_token(
            &format!("{}/runs", base(s.contest_id)),
            &json!({}),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["data"]["queued"], 1);

    let overview = checks_finished(&app, s.contest_id, &s.admin).await;
    let problem = &overview["problems"][0];
    assert_eq!(problem["run_status"], "done", "{overview}");
    assert_eq!(problem["submissions"], 4);
    assert_eq!(problem["flagged"], 1, "{overview}");
    assert_eq!(problem["flagged_unreviewed"], 1);

    let res = app
        .get_with_token(
            &format!("{}/pairs?min_similarity=75&search=ALI", base(s.contest_id)),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let pairs = res.body["data"].as_array().unwrap();
    assert_eq!(pairs.len(), 1, "{}", res.text);
    let pair = &pairs[0];
    let names = [
        pair["left_username"].as_str(),
        pair["right_username"].as_str(),
    ];
    assert!(
        names.contains(&Some("alice")) && names.contains(&Some("bob")),
        "{pair}"
    );
    assert!(pair["similarity"].as_f64().unwrap() > 0.9, "{pair}");
    assert_eq!(pair["review"], "unreviewed");
    let pair_id = pair["id"].as_i64().unwrap();

    // The two contestants' own pairs, whatever their rank.
    let (left, right) = (
        pair["left_user"].as_i64().unwrap(),
        pair["right_user"].as_i64().unwrap(),
    );
    let res = app
        .get_with_token(
            &format!(
                "{}/pairs?user_id={left}&with_user_id={right}",
                base(s.contest_id)
            ),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let between = res.body["data"].as_array().unwrap();
    assert_eq!(between.len(), 1, "{}", res.text);
    assert_eq!(between[0]["id"], pair_id);

    let res = app
        .get_with_token(&format!("{}/pairs/{pair_id}", base(s.contest_id)), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let detail = &res.body["data"];
    assert!(
        detail["left"]["source"]
            .as_str()
            .unwrap()
            .contains("std::cin")
    );
    assert!(
        !detail["fragments"].as_array().unwrap().is_empty(),
        "{detail}"
    );

    // The Python solution is never paired with C++.
    let res = app
        .get_with_token(
            &format!("{}/pairs?min_similarity=0&search=dave", base(s.contest_id)),
            &s.admin,
        )
        .await;
    assert_eq!(
        res.body["data"].as_array().unwrap().len(),
        0,
        "{}",
        res.text
    );

    let res = app
        .post_with_token(
            &format!("{}/reviews", base(s.contest_id)),
            &json!({ "pair_ids": [pair_id], "status": "confirmed", "note": "same loop" }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["data"]["updated"], 1);

    let res = app
        .post_with_token(
            &format!("{}/runs", base(s.contest_id)),
            &json!({ "problem_ids": [s.problem_id] }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let overview = checks_finished(&app, s.contest_id, &s.admin).await;
    assert_eq!(overview["problems"][0]["confirmed"], 1, "{overview}");
    assert_eq!(overview["problems"][0]["flagged_unreviewed"], 0);

    let res = app
        .get_with_token(
            &format!("{}/pairs?review=confirmed", base(s.contest_id)),
            &s.admin,
        )
        .await;
    let pairs = res.body["data"].as_array().unwrap();
    assert_eq!(pairs.len(), 1, "{}", res.text);
    assert_ne!(
        pairs[0]["id"].as_i64().unwrap(),
        pair_id,
        "a re-check stores new pairs"
    );
    assert_eq!(pairs[0]["note"], "same loop");

    let res = app
        .get_with_token(&format!("{}/clusters", base(s.contest_id)), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let clusters = res.body["data"].as_array().unwrap();
    assert_eq!(clusters.len(), 1, "{}", res.text);
    assert_eq!(clusters[0]["members"].as_array().unwrap().len(), 2);
}

/// A timeline page asks once what the results say about its submissions:
/// the pairs that hold each, with when both sides were submitted, and each
/// one's closest reference.
#[tokio::test(flavor = "multi_thread")]
async fn a_timeline_page_reads_the_pairs_and_matches_of_its_submissions() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let s = setup(&app).await;
    let url = |path: &str| format!("{}/{path}", base(s.contest_id));
    let res = app
        .post_with_token(
            &url("references"),
            &json!({ "references": [{ "problem_id": s.problem_id, "language": "cpp",
                "label": "model", "source": CPP_ORIGINAL }] }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    app.post_with_token(&url("runs"), &json!({}), &s.admin)
        .await;
    checks_finished(&app, s.contest_id, &s.admin).await;

    let res = app
        .get_with_token(&url("pairs?min_similarity=75"), &s.admin)
        .await;
    let copied = res.body["data"][0].clone();
    let (left, right) = (
        copied["left_submission"].as_i64().unwrap(),
        copied["right_submission"].as_i64().unwrap(),
    );
    // The pair list places each side in time too.
    for side in ["left_at", "right_at"] {
        let at = copied[side].as_str().unwrap_or_default();
        assert!(at.ends_with('Z') && at.contains('T'), "{copied}");
    }

    // Both sides asked for: the pair once, and both matches.
    let res = app
        .get_with_token(
            &url(&format!("submission-links?ids={left},{right}")),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let data = &res.body["data"];
    let pairs = data["pairs"].as_array().unwrap();
    let ids: Vec<&Value> = pairs.iter().map(|p| &p["id"]).collect();
    assert_eq!(
        ids.iter().filter(|id| **id == &copied["id"]).count(),
        1,
        "{data}"
    );
    assert_eq!(pairs[0]["id"], copied["id"], "most similar first: {data}");
    assert_eq!(pairs[0]["left_at"], copied["left_at"]);
    for pair in pairs {
        assert!(
            [
                pair["left_submission"].as_i64(),
                pair["right_submission"].as_i64()
            ]
            .iter()
            .any(|id| *id == Some(left) || *id == Some(right)),
            "{pair}"
        );
    }
    let matched: Vec<i64> = data["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["submission_id"].as_i64().unwrap())
        .collect();
    assert_eq!(matched.len(), 2, "{data}");
    assert!(
        matched.contains(&left) && matched.contains(&right),
        "{data}"
    );

    // Nothing asked, nothing read; a bad list is refused; only staff ask.
    let res = app
        .get_with_token(&url("submission-links?ids="), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["data"]["pairs"], json!([]));
    let res = app
        .get_with_token(&url("submission-links?ids=1,x"), &s.admin)
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "dolos.INVALID_FILTER");
    let res = app
        .get_with_token(&url(&format!("submission-links?ids={left}")), &s.contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
}

/// A problem is flagged from its own threshold once its check found one,
/// never below the similarity the check kept pairs from, and from the fixed
/// threshold otherwise or when the contest turns per-problem flagging off.
#[tokio::test(flavor = "multi_thread")]
async fn a_problem_is_flagged_from_its_own_threshold() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let s = setup(&app).await;
    let url = base(s.contest_id);
    app.post_with_token(&format!("{url}/runs"), &json!({}), &s.admin)
        .await;

    // Four contestants give no tail to fit: the fixed threshold.
    let overview = checks_finished(&app, s.contest_id, &s.admin).await;
    assert_eq!(overview["flag_per_problem"], true, "{overview}");
    let problem = &overview["problems"][0];
    assert_eq!(problem["flag_at"], 0.65, "{overview}");
    assert_eq!(problem["flag_own"], false);
    assert_eq!(problem["flagged"], 1);
    async fn flagged(app: &E2eTestApp, s: &Setup) -> i64 {
        let res = app
            .get_with_token(
                &format!("{}/pairs?flagged=true", base(s.contest_id)),
                &s.admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        res.body["pagination"]["total"].as_i64().unwrap()
    }
    assert_eq!(flagged(&app, &s).await, 1);

    // A threshold between the copy and the rest flags nothing, in the
    // counts, the list and the groups alike.
    sql(
        &app,
        "UPDATE plugin_dolos.dolos_pair SET similarity = 0.7 WHERE similarity > 0.65",
    )
    .await;
    sql(&app, "UPDATE plugin_dolos.dolos_run SET chance_at = 0.8").await;
    let overview = checks_finished(&app, s.contest_id, &s.admin).await;
    let problem = &overview["problems"][0];
    assert_eq!(problem["flag_at"], 0.8, "{overview}");
    assert_eq!(problem["flag_own"], true);
    assert_eq!(problem["flagged"], 0);
    assert_eq!(flagged(&app, &s).await, 0);
    let groups = app
        .get_with_token(&format!("{url}/clusters"), &s.admin)
        .await;
    assert_eq!(
        groups.body["data"].as_array().unwrap().len(),
        0,
        "{}",
        groups.text
    );

    // A problem whose programs are all alike still flags a near-copy.
    sql(&app, "UPDATE plugin_dolos.dolos_run SET chance_at = 1.5").await;
    let overview = checks_finished(&app, s.contest_id, &s.admin).await;
    assert_eq!(overview["problems"][0]["flag_at"], 0.9, "{overview}");

    // A threshold below what the check kept is that floor: every kept pair.
    sql(&app, "UPDATE plugin_dolos.dolos_run SET chance_at = 0.1").await;
    let overview = checks_finished(&app, s.contest_id, &s.admin).await;
    let problem = &overview["problems"][0];
    assert_eq!(problem["flag_at"], 0.3, "{overview}");
    assert_eq!(problem["flagged"], problem["pairs"]);
    assert_eq!(Some(flagged(&app, &s).await), problem["pairs"].as_i64());

    // Turned off, the fixed threshold flags again.
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{}/config/dolos/similarity", s.contest_id),
            &json!({ "config": { "flag_per_problem": false } }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let overview = checks_finished(&app, s.contest_id, &s.admin).await;
    let problem = &overview["problems"][0];
    assert_eq!(problem["flag_at"], 0.65, "{overview}");
    assert_eq!(problem["flag_own"], false);
    assert_eq!(problem["flagged"], 1);
    assert_eq!(flagged(&app, &s).await, 1);
}

/// A queued run whose work timer is gone (the plugin was disabled mid-check,
/// or the timer spent its deliveries) is started by the periodic sweep.
#[tokio::test(flavor = "multi_thread")]
async fn the_sweep_restarts_a_queued_run_without_a_work_timer() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let s = setup(&app).await;

    let res = app
        .post_with_token(
            &format!("{}/runs", base(s.contest_id)),
            &json!({}),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let deleted = sql(
        &app,
        "DELETE FROM plugin_timer WHERE plugin_id = 'dolos' AND key = 'work'",
    )
    .await;
    assert_eq!(deleted, 1, "the check queued a work timer");
    let due = sql(
        &app,
        "UPDATE plugin_timer SET fire_at = now() - interval '1 second' \
         WHERE plugin_id = 'dolos' AND key = 'sweep'",
    )
    .await;
    assert_eq!(due, 1, "the sweep is scheduled");

    let overview = checks_finished(&app, s.contest_id, &s.admin).await;
    assert_eq!(overview["problems"][0]["run_status"], "done", "{overview}");
}

/// Contestants cannot read or start checks, and a check names only the
/// contest's own problems.
#[tokio::test(flavor = "multi_thread")]
async fn only_staff_check_and_only_the_contests_problems() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let s = setup(&app).await;

    for (method, path) in [("GET", "overview"), ("GET", "pairs"), ("POST", "runs")] {
        let url = format!("{}/{path}", base(s.contest_id));
        let res = if method == "GET" {
            app.get_with_token(&url, &s.contestant).await
        } else {
            app.post_with_token(&url, &json!({}), &s.contestant).await
        };
        assert_eq!(res.status, 403, "{method} {path}: {}", res.text);
    }

    let res = app
        .post_with_token(
            &format!("{}/runs", base(s.contest_id)),
            &json!({ "problem_ids": [s.problem_id + 1000] }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(
        res.body["code"], "dolos.PROBLEM_NOT_IN_CONTEST",
        "{}",
        res.text
    );

    let res = app
        .get_with_token(
            &format!("{}/pairs?review=guilty", base(s.contest_id)),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
}

/// The overview's `contest_ended`.
async fn contest_ended(app: &E2eTestApp, contest_id: i32, token: &str) -> Value {
    let res = app
        .get_with_token(&format!("{}/overview", base(contest_id)), token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body["data"]["contest_ended"].clone()
}

/// A contest has ended by its clock: a pause after its start moves its end
/// later, so a contest past its scheduled end that paused for longer than
/// that has not ended yet.
#[tokio::test(flavor = "multi_thread")]
async fn a_pause_moves_the_end_the_overview_reads() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let s = setup(&app).await;

    // Scheduled to end ten minutes ago.
    sql(
        &app,
        &format!(
            "UPDATE contest SET start_time = now() - interval '2 hours', \
               end_time = now() - interval '10 minutes' WHERE id = {}",
            s.contest_id
        ),
    )
    .await;
    assert_eq!(contest_ended(&app, s.contest_id, &s.admin).await, true);

    // Paused for half an hour after its start: it ends twenty minutes from now.
    sql(
        &app,
        &format!(
            "INSERT INTO contest_pause (contest_id, started_at, ended_at, reason) \
             VALUES ({}, date_trunc('milliseconds', now() - interval '90 minutes'), \
                     date_trunc('milliseconds', now() - interval '60 minutes'), '')",
            s.contest_id
        ),
    )
    .await;
    assert_eq!(contest_ended(&app, s.contest_id, &s.admin).await, false);
}

/// A contest runs until its latest starter has had the full length: one
/// contestant starting half an hour late keeps it from ending at its
/// scheduled end.
#[tokio::test(flavor = "multi_thread")]
async fn a_late_starter_keeps_the_contest_from_ending() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let s = setup(&app).await;
    sql(
        &app,
        &format!(
            "UPDATE contest SET start_time = now() - interval '2 hours', \
               end_time = now() - interval '10 minutes' WHERE id = {}",
            s.contest_id
        ),
    )
    .await;
    assert_eq!(contest_ended(&app, s.contest_id, &s.admin).await, true);

    sql(
        &app,
        &format!(
            "UPDATE contest_user SET start_offset_seconds = 1800 \
             WHERE contest_id = {} AND user_id = \
               (SELECT MIN(user_id) FROM contest_user WHERE contest_id = {0})",
            s.contest_id
        ),
    )
    .await;
    assert_eq!(contest_ended(&app, s.contest_id, &s.admin).await, false);
}

/// An AI reference staff add before checking: the contestants who handed in
/// its program, disguised or not, match it; the one who wrote their own does
/// not, and the Python solution is never compared with C++.
#[tokio::test(flavor = "multi_thread")]
async fn contestants_who_hand_in_a_reference_solution_match_it() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let s = setup(&app).await;
    let url = |path: &str| format!("{}/{path}", base(s.contest_id));

    // The generator's brief carries the statement.
    let res = app.get_with_token(&url("reference-brief"), &s.admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let brief = &res.body["data"];
    assert_eq!(brief["problems"][0]["problem_id"], s.problem_id);
    assert!(brief["problems"][0]["statement"].is_string(), "{brief}");
    let languages = brief["languages"].as_array().unwrap();
    assert_eq!(languages[0], "cpp", "most used first: {brief}");

    // A reference for another contest's problem is refused.
    let res = app
        .post_with_token(
            &url("references"),
            &json!({ "references": [{
                "problem_id": s.problem_id + 1000, "language": "cpp", "source": CPP_ORIGINAL,
            }] }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "dolos.PROBLEM_NOT_IN_CONTEST");

    let res = app
        .post_with_token(
            &url("references"),
            &json!({ "references": [
                { "problem_id": s.problem_id, "language": "cpp",
                  "label": "claude-opus-5-5 · direct #1", "source": CPP_ORIGINAL },
                { "problem_id": s.problem_id, "language": "cpp",
                  "label": "unrelated", "source": PYTHON_SOLUTION },
            ] }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["data"]["added"], 2);

    // The same file uploaded again, and a copy within one upload, add nothing.
    let res = app
        .post_with_token(
            &url("references"),
            &json!({ "references": [
                { "problem_id": s.problem_id, "language": "cpp",
                  "label": "uploaded again", "source": CPP_ORIGINAL },
                { "problem_id": s.problem_id, "language": "cpp",
                  "label": "new", "source": "int main() { return 0; }\n" },
                { "problem_id": s.problem_id, "language": "cpp",
                  "label": "new, twice", "source": "int main() { return 0; }\n" },
            ] }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["data"]["added"], 1, "{}", res.text);
    assert_eq!(res.body["data"]["skipped"], 2, "{}", res.text);

    let res = app
        .get_with_token(
            &url(&format!("references?problem_id={}", s.problem_id)),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let references = res.body["data"].as_array().unwrap().clone();
    assert_eq!(references.len(), 3, "{}", res.text);
    assert!(references[0]["lines"].as_i64().unwrap() > 17);
    assert!(
        references[0].get("source").is_none(),
        "the list leaves sources out"
    );

    app.post_with_token(&url("runs"), &json!({}), &s.admin)
        .await;
    let overview = checks_finished(&app, s.contest_id, &s.admin).await;
    let problem = &overview["problems"][0];
    assert_eq!(problem["reference_count"], 3, "{overview}");
    assert_eq!(problem["reference_flagged"], 2, "{overview}");
    // References never pair with each other or count as contestants.
    assert_eq!(problem["submissions"], 4);
    assert_eq!(problem["flagged"], 1, "{overview}");

    let res = app
        .get_with_token(&url("reference-matches?min_similarity=65"), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let matches = res.body["data"].as_array().unwrap().clone();
    let names: Vec<&str> = matches
        .iter()
        .map(|m| m["username"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 2, "{}", res.text);
    assert!(
        names.contains(&"alice") && names.contains(&"bob"),
        "{names:?}"
    );
    assert!(
        matches
            .iter()
            .all(|m| m["reference_label"] == "claude-opus-5-5 · direct #1")
    );
    let res = app
        .get_with_token(
            &url("reference-matches?min_similarity=0&search=dave"),
            &s.admin,
        )
        .await;
    assert_eq!(
        res.body["data"].as_array().unwrap().len(),
        0,
        "{}",
        res.text
    );

    let match_id = matches[0]["id"].as_i64().unwrap();
    let res = app
        .get_with_token(&url(&format!("reference-matches/{match_id}")), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let detail = &res.body["data"];
    assert_eq!(detail["right"]["source"], CPP_ORIGINAL);
    assert!(
        !detail["fragments"].as_array().unwrap().is_empty(),
        "{detail}"
    );

    let res = app
        .post_with_token(
            &url("reference-reviews"),
            &json!({ "match_ids": [match_id], "status": "confirmed", "note": "ai" }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["data"]["updated"], 1);

    let same = app.post_with_token(
        &url(&format!("references/{}/edit", references[1]["id"])),
        &json!({"problem_id":s.problem_id,"label":"duplicate","language":"cpp","source":CPP_ORIGINAL}),
        &s.admin
    ).await;
    assert_eq!(same.status, 409, "{}", same.text);
    assert_eq!(same.body["code"], "dolos.DUPLICATE_REFERENCE");

    // Deleting references keeps the published evidence until the next pass.
    let res = app
        .post_with_token(
            &url("references/delete"),
            &json!({ "problem_id": s.problem_id }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["data"]["deleted"], 3);
    let res = app
        .get_with_token(&url(&format!("reference-matches/{match_id}")), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let after = checks_finished(&app, s.contest_id, &s.admin).await;
    assert_eq!(after["problems"][0]["reference_count"], 0, "{after}");
    assert_eq!(after["problems"][0]["run_id"], problem["run_id"]);
    let res = app
        .get_with_token(&url("reference-matches"), &s.admin)
        .await;
    assert_eq!(res.body["pagination"]["total"], 0, "{}", res.text);
}

/// Contestants cannot read or add references, nor read what they match.
#[tokio::test(flavor = "multi_thread")]
async fn only_staff_reach_references() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let s = setup(&app).await;
    for (method, path) in [
        ("GET", "reference-brief"),
        ("GET", "references"),
        ("POST", "references"),
        ("POST", "references/delete"),
        ("GET", "reference-matches"),
        ("POST", "reference-reviews"),
        ("POST", "exports"),
        ("GET", "exports/example/1"),
    ] {
        let url = format!("{}/{path}", base(s.contest_id));
        let res = if method == "GET" {
            app.get_with_token(&url, &s.contestant).await
        } else {
            app.post_with_token(&url, &json!({}), &s.contestant).await
        };
        assert_eq!(res.status, 403, "{method} {path}: {}", res.text);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn history_and_reference_matches_are_scoped_and_separate_from_pairs() {
    let app = E2eTestApp::start(crate::common::stack().workers(Vec::new())).await;
    let s = setup(&app).await;
    let url = base(s.contest_id);
    let admin = &s.admin;
    app.create_contest_submission(s.contest_id, s.problem_id, &s.contestant, "cpp", CPP_OTHER)
        .await;
    let history = app
        .get_with_token(&format!("{url}/history?search=alice"), admin)
        .await;
    assert_eq!(history.status, 200, "{}", history.text);
    assert_eq!(history.body["pagination"]["total"], 2);
    let rows = history.body["data"].as_array().unwrap();
    let first = rows[0]["id"].as_i64().unwrap();
    let last = rows[1]["id"].as_i64().unwrap();
    assert_eq!(rows[1]["previous_id"], first);
    assert_eq!(rows[0]["bytes"], CPP_ORIGINAL.len());
    let second = app
        .get_with_token(
            &format!("{url}/history?search=alice&page=2&per_page=1"),
            admin,
        )
        .await;
    assert_eq!(second.body["data"][0]["previous_id"], first);
    assert!(second.body["data"][0]["elapsed_ms"].is_number());
    let before = app
        .post_with_token(&format!("{url}/runs"), &json!({}), admin)
        .await;
    assert_eq!(before.status, 200, "{}", before.text);
    checks_finished(&app, s.contest_id, admin).await;
    let peers = app.get_with_token(&format!("{url}/pairs"), admin).await;
    let import = json!({"references":[{"problem_id":s.problem_id,"label":"Example 1","language":"cpp","source": CPP_ORIGINAL}]});
    let refs = format!("{url}/references");
    for path in ["history", "reference-matches", "references", "common"] {
        assert_eq!(
            app.get_with_token(&format!("{url}/{path}"), &s.contestant)
                .await
                .status,
            403
        );
    }
    assert_eq!(
        app.post_with_token(&refs, &import, &s.contestant)
            .await
            .status,
        403
    );
    let mixed = json!({"references":[
        import["references"][0],
        {"problem_id":-1,"label":"other","language":"cpp","source":"int main(){}"}
    ]});
    assert_eq!(app.post_with_token(&refs, &mixed, admin).await.status, 400);
    let added = app.post_with_token(&refs, &import, admin).await;
    assert_eq!(added.status, 200, "{}", added.text);
    let list = app.get_with_token(&refs, admin).await;
    assert_eq!(
        list.body["data"].as_array().unwrap().len(),
        1,
        "{}",
        list.text
    );
    let id = list.body["data"][0]["id"].as_i64().unwrap();
    let queued = app.get_with_token(&format!("{url}/overview"), admin).await;
    assert_eq!(queued.body["data"]["problems"][0]["pending"], false);
    assert_eq!(
        queued.body["data"]["problems"][0]["reference_status"],
        "queued"
    );
    let overview = checks_finished(&app, s.contest_id, admin).await;
    assert_eq!(overview["problems"][0]["run_status"], "done", "{overview}");
    let after = app.get_with_token(&format!("{url}/pairs"), admin).await;
    let evidence = |body: &Value| {
        body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| json!([p["left_submission"], p["right_submission"], p["similarity"]]))
            .collect::<Vec<_>>()
    };
    assert!(!evidence(&peers.body).is_empty());
    assert_eq!(evidence(&peers.body), evidence(&after.body));
    assert_eq!(peers.body["data"], after.body["data"]);
    let found = app
        .get_with_token(&format!("{url}/reference-matches?search=alice"), admin)
        .await;
    assert_eq!(found.status, 200, "{}", found.text);
    let hit = &found.body["data"][0];
    assert_eq!(hit["submission_id"], first, "{}", found.text);
    assert_eq!(hit["reference_id"], id);
    assert_eq!(hit["similarity"], 1.0);
    let details = app
        .get_with_token(&format!("{url}/reference-matches/{}", hit["id"]), admin)
        .await;
    assert_eq!(details.status, 200, "{}", details.text);
    assert!(
        !details.body["data"]["fragments"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(details.body["data"]["right"]["source"], CPP_ORIGINAL);
    let other = app.create_contest(admin, "Other cup", true, false).await;
    for path in [
        format!("references/{id}"),
        format!("reference-matches/{}", hit["id"]),
    ] {
        assert_eq!(
            app.get_with_token(&format!("{}/{path}", base(other)), admin)
                .await
                .status,
            404
        );
    }
    let foreign = app
        .post_with_token(
            &format!("{}/references/delete", base(other)),
            &json!({"ids":[id]}),
            admin,
        )
        .await;
    assert_eq!(foreign.body["data"]["deleted"], 0);
    let review = app
        .post_with_token(
            &format!("{url}/reference-reviews"),
            &json!({"status":"confirmed","match_ids":[hit["id"]],"note":"read it"}),
            admin,
        )
        .await;
    assert_eq!(review.body["data"]["updated"], 1);
    let edit_url = format!("{refs}/{id}/edit");
    let edited = |source: &str| json!({"problem_id":s.problem_id,"label":"Example 2","language":"cpp","source":source});
    let rename = app
        .post_with_token(&edit_url, &edited(CPP_ORIGINAL), admin)
        .await;
    assert_eq!(rename.status, 200, "{}", rename.text);
    let named = app
        .get_with_token(&format!("{url}/reference-matches?search=alice"), admin)
        .await;
    let renamed = &named.body["data"][0];
    assert_eq!(renamed["id"], hit["id"]);
    assert_eq!(renamed["reference_revision"], 1);
    assert_eq!(renamed["reference_label"], "Example 2");
    assert_eq!(renamed["versions_changed"], false);
    let edit = app
        .post_with_token(&edit_url, &edited(CPP_OTHER), admin)
        .await;
    assert_eq!(edit.status, 200, "{}", edit.text);
    let shown = app
        .get_with_token(&format!("{url}/reference-matches/{}", hit["id"]), admin)
        .await;
    assert_eq!(shown.status, 200, "{}", shown.text);
    assert_eq!(shown.body["data"]["right"]["source"], CPP_ORIGINAL);
    let changed = app.get_with_token(&format!("{refs}/{id}"), admin).await;
    assert_eq!(changed.body["data"]["source"], CPP_OTHER);
    checks_finished(&app, s.contest_id, admin).await;
    let rerun = app
        .get_with_token(&format!("{url}/reference-matches?search=alice"), admin)
        .await;
    let replaced = &rerun.body["data"][0];
    assert_eq!(replaced["submission_id"], last);
    assert_eq!(replaced["reviewed_submission_id"], first);
    assert_eq!(replaced["reviewed_reference_id"], id);
    assert_eq!(replaced["reviewed_revision"], 1);
    assert_eq!(replaced["review"], "confirmed");
    assert_eq!(replaced["note"], "read it");
    assert_eq!(replaced["versions_changed"], true);
    assert_eq!(replaced["reference_revision"], 2);
    for (review, total) in [("unreviewed", 1), ("confirmed", 0)] {
        let res = app
            .get_with_token(
                &format!("{url}/reference-matches?search=alice&review={review}"),
                admin,
            )
            .await;
        assert_eq!(res.body["pagination"]["total"], total, "{}", res.text);
    }
    let current = app
        .post_with_token(
            &format!("{url}/reference-reviews"),
            &json!({"status":"dismissed","match_ids":[replaced["id"]]}),
            admin,
        )
        .await;
    assert_eq!(current.body["data"]["updated"], 1);
    let reviewed = app
        .get_with_token(
            &format!("{url}/reference-matches?search=alice&review=dismissed"),
            admin,
        )
        .await;
    assert_eq!(reviewed.body["data"][0]["versions_changed"], false);
    assert_eq!(reviewed.body["data"][0]["note"], "read it");
    let remove = app
        .post_with_token(&format!("{refs}/delete"), &json!({"ids":[id]}), admin)
        .await;
    assert_eq!(remove.status, 200, "{}", remove.text);
    checks_finished(&app, s.contest_id, admin).await;
    assert_eq!(
        app.get_with_token(&format!("{url}/reference-matches"), admin)
            .await
            .body["pagination"]["total"],
        0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_pair_keeps_its_decision_and_returns_to_review() {
    // No worker can replace the verdicts that drive each selection.
    let app = E2eTestApp::start(crate::common::stack().workers(Vec::new())).await;
    let s = setup(&app).await;
    let url = base(s.contest_id);
    let admin = &s.admin;
    let history = app
        .get_with_token(&format!("{url}/history?search=alice"), admin)
        .await;
    let first = history.body["data"][0]["id"].as_i64().unwrap();
    let last = app
        .create_contest_submission(s.contest_id, s.problem_id, &s.contestant, "cpp", CPP_OTHER)
        .await;
    sql(
        &app,
        &format!("UPDATE submission SET verdict='Accepted',score=100 WHERE id IN ({first},{last})"),
    )
    .await;

    async fn check(app: &E2eTestApp, s: &Setup) -> Vec<Value> {
        let url = base(s.contest_id);
        let start = app
            .post_with_token(&format!("{url}/runs"), &json!({}), &s.admin)
            .await;
        assert_eq!(start.status, 200, "{}", start.text);
        let result = checks_finished(app, s.contest_id, &s.admin).await;
        assert_eq!(result["problems"][0]["run_status"], "done", "{result}");
        let pairs = app
            .get_with_token(
                &format!("{url}/pairs?search=alice&min_similarity=90"),
                &s.admin,
            )
            .await;
        pairs.body["data"].as_array().unwrap().clone()
    }
    let pairs = check(&app, &s).await;
    assert_eq!(pairs.len(), 2, "{pairs:?}");
    let pair = pairs
        .iter()
        .find(|p| p["left_submission"] == first)
        .unwrap()
        .clone();
    assert!(pairs.iter().any(|p| p["left_submission"] == last));
    let reviewed = app
        .post_with_token(
            &format!("{url}/reviews"),
            &json!({"pair_ids":[pair["id"]],"status":"confirmed","note":"checked"}),
            admin,
        )
        .await;
    assert_eq!(reviewed.status, 200, "{}", reviewed.text);

    sql(
        &app,
        &format!(
            "UPDATE submission SET verdict = 'WrongAnswer',
            score = CASE WHEN id = {first} THEN 80 ELSE 20 END
         WHERE id IN ({first}, {last})"
        ),
    )
    .await;
    let pairs = check(&app, &s).await;
    assert_eq!(pairs.len(), 2);
    assert!(
        pairs
            .iter()
            .any(|p| p["left_submission"] == first && p["note"] == "checked")
    );

    let new_id = app
        .create_contest_submission(
            s.contest_id,
            s.problem_id,
            &s.contestant,
            "cpp",
            CPP_DISGUISED,
        )
        .await;
    sql(
        &app,
        &format!("UPDATE submission SET verdict='Accepted',score=100 WHERE id={new_id}"),
    )
    .await;
    let pairs = check(&app, &s).await;
    let replaced = pairs
        .iter()
        .find(|p| p["left_submission"] == new_id)
        .unwrap();
    assert_eq!(replaced["review"], "confirmed");
    assert_eq!(replaced["note"], "checked");
    assert_eq!(replaced["reviewed_left"], first);
    assert_eq!(replaced["reviewed_right"], pair["right_submission"]);
    assert_eq!(replaced["versions_changed"], true);
    let pending = app
        .get_with_token(&format!("{url}/pairs?review=unreviewed"), admin)
        .await;
    assert!(
        pending.body["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == replaced["id"])
    );
    let overview = checks_finished(&app, s.contest_id, admin).await;
    assert_eq!(overview["problems"][0]["confirmed"], 0);
    let confirmed = app
        .get_with_token(&format!("{url}/pairs?review=confirmed"), admin)
        .await;
    assert_eq!(confirmed.body["pagination"]["total"], 0);
    assert_eq!(overview["problems"][0]["flagged_unreviewed"], 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_reference_batch_resumes_without_hiding_pairs_or_replaying_matches() {
    let app = E2eTestApp::start(crate::common::stack().workers(Vec::new())).await;
    let s = setup(&app).await;
    let url = base(s.contest_id);
    let admin = &s.admin;
    // The earlier, zero-point attempts match Bob. Only the latest attempt
    // matches Carol. Reference screening must still see every earlier one.
    let seed = format!(
        "INSERT INTO submission (user_id,contest_id,problem_id,contest_type,language,files,status)
       SELECT user_id,contest_id,problem_id,contest_type,language,files,status
       FROM submission CROSS JOIN generate_series(1,515)
       WHERE contest_id={} AND user_id=(SELECT id FROM \"user\" WHERE username='alice')",
        s.contest_id
    );
    sql(&app, &seed).await;
    let last = app
        .create_contest_submission(s.contest_id, s.problem_id, &s.contestant, "cpp", CPP_OTHER)
        .await;
    sql(
        &app,
        &format!(
            "UPDATE submission SET score = 0, verdict = 'WrongAnswer',
            created_at = now() + id * interval '1 second'
         WHERE contest_id = {}",
            s.contest_id
        ),
    )
    .await;
    let body = json!({"references":[
        {"problem_id":s.problem_id,"language":"cpp","source":CPP_ORIGINAL}
    ]});
    let add = app
        .post_with_token(&format!("{url}/references"), &body, admin)
        .await;
    assert_eq!(add.status, 200, "{}", add.text);
    app.post_with_token(&format!("{url}/runs"), &json!({}), admin)
        .await;
    for _ in 0..2 {
        tick_once(app.state(), &TimerConfig::default())
            .await
            .unwrap();
    }
    let peers = app
        .get_with_token(
            &format!("{url}/pairs?search=alice&min_similarity=90"),
            admin,
        )
        .await;
    assert_eq!(peers.body["pagination"]["total"], 1, "{}", peers.text);
    assert_eq!(peers.body["data"][0]["left_submission"], last);
    let matches = format!("{url}/reference-matches?search=alice&min_similarity=90");
    assert_eq!(
        app.get_with_token(&matches, admin).await.body["pagination"]["total"],
        0
    );
    let interrupted = sql(
        &app,
        "UPDATE plugin_dolos.dolos_reference_pass
         SET status = 'running', started_at = now() - interval '1 hour'
         WHERE compared_through > 0 AND status = 'queued'",
    )
    .await;
    assert_eq!(interrupted, 1);
    sql(
        &app,
        "UPDATE plugin_timer SET fire_at = now() - interval '1 second'
         WHERE plugin_id = 'dolos' AND key = 'sweep'",
    )
    .await;
    let result = checks_finished(&app, s.contest_id, admin).await;
    assert_eq!(result["problems"][0]["run_status"], "done", "{result}");
    assert_eq!(
        result["problems"][0]["reference_status"], "done",
        "{result}"
    );
    let hits = app.get_with_token(&matches, admin).await;
    assert_eq!(hits.body["pagination"]["total"], 1);
    let best = &hits.body["data"][0];
    assert_eq!(best["versions"], 516);
    assert_eq!(best["best"], true);
    let history = app
        .get_with_token(&format!("{url}/history?search=alice"), admin)
        .await;
    let other = history.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["match_id"] != best["id"])
        .unwrap();
    let detail = app
        .get_with_token(
            &format!("{url}/reference-matches/{}", other["match_id"]),
            admin,
        )
        .await;
    assert_eq!(
        detail.body["data"]["match"]["best"], false,
        "{}",
        detail.text
    );
    assert_eq!(detail.body["data"]["match"]["submission_id"], other["id"]);
    // Only a contestant's strongest match takes a decision, and a selection
    // that names another is refused whole.
    let review = app
        .post_with_token(
            &format!("{url}/reference-reviews"),
            &json!({
                "status":"dismissed","match_ids":[best["id"],other["match_id"]]
            }),
            admin,
        )
        .await;
    assert_eq!(review.status, 409, "{}", review.text);
    let review = app
        .post_with_token(
            &format!("{url}/reference-reviews"),
            &json!({"status":"dismissed","match_ids":[best["id"]]}),
            admin,
        )
        .await;
    assert_eq!(review.body["data"]["updated"], 1, "{}", review.text);
    let export = app
        .post_with_token(
            &format!("{url}/exports?search=alice"),
            &json!({"kind":"matches"}),
            admin,
        )
        .await;
    let id = export.body["data"]["id"].as_str().unwrap();
    let page = app
        .get_with_token(&format!("{url}/exports/{id}/1"), admin)
        .await;
    assert_eq!(page.body["data"].as_array().unwrap().len(), 1);
    let row = &page.body["data"][0];
    assert_eq!(row["versions"], 516);
    assert_eq!(row["reviewer"], "dolos_admin");
    assert_eq!(row["pass_id"], result["problems"][0]["reference_pass_id"]);

    // Changing a bound pass's inputs between batches must start a fresh pass.
    let update = format!("{url}/references/{}/edit", best["reference_id"]);
    let body = |source: &str| json!({"problem_id":s.problem_id,"source":source,"language":"cpp"});
    let edit = app
        .post_with_token(&update, &body(CPP_DISGUISED), admin)
        .await;
    assert_eq!(edit.status, 200, "{}", edit.text);
    tick_once(app.state(), &TimerConfig::default())
        .await
        .unwrap();
    let edit = app.post_with_token(&update, &body(CPP_OTHER), admin).await;
    assert_eq!(edit.status, 200, "{}", edit.text);
    let after = checks_finished(&app, s.contest_id, admin).await;
    assert_eq!(
        after["problems"][0]["run_id"],
        result["problems"][0]["run_id"]
    );
    let hits = app.get_with_token(&matches, admin).await;
    assert_eq!(hits.body["data"][0]["reference_revision"], 3);
    assert_eq!(hits.body["data"][0]["submission_id"], last);
    assert_eq!(hits.body["data"][0]["versions"], 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn common_examples_page_through_distinct_contestants() {
    let app = E2eTestApp::start(crate::common::stack().workers(Vec::new())).await;
    let s = setup(&app).await;
    let url = base(s.contest_id);
    let admin = &s.admin;
    sql(
        &app,
        r#"INSERT INTO "user" (username,display_name,password)
       SELECT 'extra'||i,'Seat '||i,'unused' FROM generate_series(1,12) i"#,
    )
    .await;
    sql(
        &app,
        &format!(
            "INSERT INTO contest_user (contest_id, user_id, registered_at) \
             SELECT {}, id, now() FROM \"user\" WHERE username LIKE 'extra%'",
            s.contest_id
        ),
    )
    .await;
    let seed = format!(
        "INSERT INTO submission(user_id,contest_id,problem_id,contest_type,language,files,status)
         SELECT u.id,s.contest_id,s.problem_id,s.contest_type,s.language,s.files,s.status
         FROM submission s CROSS JOIN \"user\" u WHERE u.username LIKE 'extra%'
         AND s.contest_id={} AND s.user_id=(SELECT id FROM \"user\" WHERE username='alice')",
        s.contest_id
    );
    sql(&app, &seed).await;
    app.post_with_token(&format!("{url}/runs"), &json!({}), admin)
        .await;
    checks_finished(&app, s.contest_id, admin).await;
    let examples = app.get_with_token(&format!("{url}/common"), admin).await;
    let sample = &examples.body["data"][0];
    assert!(sample["holders"].as_i64().unwrap() >= 12);
    assert!(sample.get("username").is_none());
    let detail = format!("{url}/common/{}", sample["id"]);
    let snippet = app.get_with_token(&detail, admin).await;
    assert_eq!(snippet.status, 200, "{}", snippet.text);
    assert_eq!(
        snippet.body["data"].as_array().unwrap().len() as u64,
        sample["last_line"].as_u64().unwrap() - sample["first_line"].as_u64().unwrap() + 1
    );
    assert_eq!(app.get_with_token(&detail, &s.contestant).await.status, 403);
    let path = format!("{detail}/users?per_page=3");
    let users = app.get_with_token(&path, admin).await;
    assert_eq!(users.status, 200, "{}", users.text);
    assert!(users.body["pagination"]["total"].as_i64().unwrap() >= 12);
    assert_eq!(users.body["data"].as_array().unwrap().len(), 3);
    assert_eq!(app.get_with_token(&path, &s.contestant).await.status, 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn exports_freeze_the_filtered_and_selected_evidence_for_one_reviewer() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let s = setup(&app).await;
    let url = base(s.contest_id);
    let admin = &s.admin;
    let add = app
        .post_with_token(
            &format!("{url}/references"),
            &json!({"references":[{
                "problem_id":s.problem_id, "language":"cpp", "source":CPP_ORIGINAL, "label":"sample"
            }]}),
            admin,
        )
        .await;
    assert_eq!(add.status, 200, "{}", add.text);
    app.post_with_token(&format!("{url}/runs"), &json!({}), admin)
        .await;
    let overview = checks_finished(&app, s.contest_id, admin).await;

    let filters = "search=ALI&min_similarity=75&review=unreviewed&sort_by=longest&sort_order=asc";
    let pairs = app
        .get_with_token(&format!("{url}/pairs?{filters}"), admin)
        .await;
    let pair = &pairs.body["data"][0];
    let id = pair["id"].as_i64().unwrap();
    let export = app
        .post_with_token(
            &format!("{url}/exports?{filters}"),
            &json!({"kind":"pairs"}),
            admin,
        )
        .await;
    assert_eq!(export.status, 200, "{}", export.text);
    let meta = &export.body["data"];
    assert_eq!(meta["pages"], 1);
    assert_eq!(meta["threshold"], overview["flag_threshold"]);
    let page = format!("{url}/exports/{}/1", meta["id"].as_str().unwrap());
    let other = app
        .create_user_with_role("second_staff", "password", "admin")
        .await;
    assert_eq!(app.get_with_token(&page, &other).await.status, 404);
    let other_contest = app.create_contest(admin, "Other Cup", true, false).await;
    assert_eq!(
        app.get_with_token(&page.replace(&url, &base(other_contest)), admin)
            .await
            .status,
        404
    );

    let review = app
        .post_with_token(
            &format!("{url}/reviews"),
            &json!({
                "pair_ids":[id],"status":"confirmed","note":"same loop"
            }),
            admin,
        )
        .await;
    assert_eq!(review.status, 200, "{}", review.text);
    for (ids, status) in [(json!([]), 400), (json!([id, id + 10000]), 409)] {
        let res = app
            .post_with_token(
                &format!("{url}/exports"),
                &json!({"kind":"pairs","ids":ids}),
                admin,
            )
            .await;
        assert_eq!(res.status, status, "{}", res.text);
    }
    let selected = app
        .post_with_token(
            &format!("{url}/exports"),
            &json!({"kind":"pairs","ids":[id]}),
            admin,
        )
        .await;
    assert_eq!(selected.status, 200, "{}", selected.text);
    let reviewed = app
        .get_with_token(
            &format!(
                "{url}/exports/{}/1",
                selected.body["data"]["id"].as_str().unwrap()
            ),
            admin,
        )
        .await;
    let row = &reviewed.body["data"][0];
    assert_eq!(row["note"], "same loop");
    assert_eq!(row["reviewer"], "dolos_admin");
    assert!(row["reviewed_at_utc"].as_str().unwrap().ends_with('Z'));
    assert_eq!(row["reviewed_left"], pair["left_submission"]);

    let matches = app
        .post_with_token(
            &format!("{url}/exports?search=sample&min_similarity=65"),
            &json!({"kind":"matches"}),
            admin,
        )
        .await;
    assert_eq!(matches.status, 200, "{}", matches.text);
    let meta = &matches.body["data"];
    assert_eq!(meta["threshold"], overview["reference_flag_threshold"]);
    let result = app
        .get_with_token(
            &format!("{url}/exports/{}/1", meta["id"].as_str().unwrap()),
            admin,
        )
        .await;
    assert_eq!(result.status, 200, "{}", result.text);
    let rows = result.body["data"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["reference_label"], "sample");
    assert_eq!(rows[0]["reference_revision"], 1);
    assert_eq!(rows[0]["language"], "cpp");
    assert!(rows[0]["submission_share"].is_number());
    assert!(!result.text.contains("source"));

    app.post_with_token(&format!("{url}/runs"), &json!({}), admin)
        .await;
    checks_finished(&app, s.contest_id, admin).await;
    let frozen = app.get_with_token(&page, admin).await;
    assert_eq!(frozen.status, 200, "{}", frozen.text);
    let rows = frozen.body["data"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], id);
    assert_eq!(rows[0]["run_id"], overview["problems"][0]["run_id"]);
    assert_eq!(rows[0]["left_language"], "cpp");
    assert_eq!(rows[0]["review"], "unreviewed");
    assert!(rows[0]["reviewer"].is_null());
    assert!(!frozen.text.contains("source"));
    assert!(!frozen.text.contains("files"));
    sql(
        &app,
        "UPDATE plugin_dolos.dolos_export_page SET expires_at=now() - interval '1 second'",
    )
    .await;
    assert_eq!(app.get_with_token(&page, admin).await.status, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_comparison_keeps_both_published_results_and_recovers_on_edit() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let s = setup(&app).await;
    let admin = &s.admin;
    let url = base(s.contest_id);
    let source = |text: &str| {
        json!({
            "language":"cpp", "problem_id":s.problem_id, "source":text,
        })
    };
    let add = app
        .post_with_token(
            &format!("{url}/references"),
            &json!({"references":[source(CPP_ORIGINAL)]}),
            admin,
        )
        .await;
    assert_eq!(add.status, 200, "{}", add.text);
    let before = app.get_with_token(&format!("{url}/overview"), admin).await;
    assert!(before.body["data"]["problems"][0]["run_id"].is_null());
    app.post_with_token(&format!("{url}/runs"), &json!({}), admin)
        .await;
    let snapshot = checks_finished(&app, s.contest_id, admin).await;
    let problem = &snapshot["problems"][0];
    let matches = format!("{url}/reference-matches");
    let initial = app.get_with_token(&matches, admin).await;
    let edit = format!(
        "{url}/references/{}/edit",
        initial.body["data"][0]["reference_id"]
    );

    // Only the new revision fails to write, so retries and recovery use
    // the same timer callbacks as a genuine database failure.
    sql(
        &app,
        "ALTER TABLE plugin_dolos.dolos_pass_match
               ADD CONSTRAINT reject_second_revision CHECK (revision <> 2)",
    )
    .await;
    let changed = app.post_with_token(&edit, &source(CPP_OTHER), admin).await;
    assert_eq!(changed.status, 200, "{}", changed.text);
    for expected in ["queued", "queued", "failed"] {
        tick_once(app.state(), &TimerConfig::default())
            .await
            .unwrap();
        let state = app.get_with_token(&format!("{url}/overview"), admin).await;
        let row = &state.body["data"]["problems"][0];
        assert_eq!(row["reference_status"], expected, "{}", state.text);
        assert_eq!(row["reference_error"].is_string(), expected == "failed");
        assert_eq!(row["run_status"], "done");
        assert_eq!(row["run_id"], problem["run_id"]);
        assert_eq!(row["reference_pass_id"], problem["reference_pass_id"]);
        assert_eq!(app.get_with_token(&matches, admin).await.body, initial.body);
    }
    let edited = app
        .post_with_token(&edit, &source(CPP_DISGUISED), admin)
        .await;
    assert_eq!(edited.status, 200, "{}", edited.text);
    let recovered = checks_finished(&app, s.contest_id, admin).await;
    let row = &recovered["problems"][0];
    assert_eq!(row["run_id"], problem["run_id"]);
    assert_eq!(row["reference_status"], "done", "{recovered}");
    assert_ne!(row["reference_pass_id"], problem["reference_pass_id"]);
    assert!(row["reference_error"].is_null());
}

/// A database the release with reference solutions set up, rows included,
/// upgrades when the plugin loads: the plugin starts, every staff decision
/// keeps its evidence, and the next check rebuilds the reference matches in
/// the new shape.
#[tokio::test(flavor = "multi_thread")]
async fn a_database_an_earlier_release_set_up_upgrades_and_keeps_its_decisions() {
    use sea_orm::FromQueryResult;

    let app = E2eTestApp::start(crate::common::stack()).await;
    let s = setup(&app).await;
    let url = |path: &str| format!("{}/{path}", base(s.contest_id));

    // alice and bob hand in the same program; their submissions, by user.
    #[derive(Debug, sea_orm::FromQueryResult)]
    struct Row {
        user_id: i32,
        id: i32,
        username: String,
    }
    let rows = Row::find_by_statement(Statement::from_string(
        DbBackend::Postgres,
        format!(
            "SELECT s.user_id, s.id, u.username FROM submission s JOIN \"user\" u \
             ON u.id = s.user_id WHERE s.contest_id = {} ORDER BY s.user_id",
            s.contest_id
        ),
    ))
    .all(&app.db)
    .await
    .unwrap();
    let of = |name: &str| rows.iter().find(|r| r.username == name).unwrap();
    let (alice, bob) = (of("alice"), of("bob"));
    let (left, right) = if alice.user_id < bob.user_id {
        (alice, bob)
    } else {
        (bob, alice)
    };

    // The plugin's tables, replaced by the earlier release's, owned by the
    // plugin's role as the plugin created them.
    #[derive(Debug, sea_orm::FromQueryResult)]
    struct Owner {
        tableowner: String,
    }
    let owner = Owner::find_by_statement(Statement::from_string(
        DbBackend::Postgres,
        "SELECT tableowner FROM pg_tables WHERE schemaname = 'plugin_dolos' \
         AND tablename = 'dolos_run'",
    ))
    .one(&app.db)
    .await
    .unwrap()
    .expect("the plugin created its tables")
    .tableowner;
    let (c, p) = (s.contest_id, s.problem_id);
    let old = format!(
        "BEGIN;
         SET LOCAL ROLE \"{owner}\";
         SET LOCAL search_path TO plugin_dolos;
         DROP VIEW IF EXISTS dolos_published_match;
         DROP TABLE dolos_run, dolos_pair, dolos_review, dolos_reference,
           dolos_reference_pass, dolos_pass_reference, dolos_pass_match,
           dolos_reference_review, dolos_common, dolos_export_page, dolos_auto CASCADE;
         {schema}
         INSERT INTO dolos_run (id, contest_id, problem_id, status, submissions, pairs)
           VALUES (1, {c}, {p}, 'done', 4, 1);
         SELECT setval('dolos_run_id_seq', 1);
         INSERT INTO dolos_pair (run_id, contest_id, problem_id, grammar, left_submission,
           right_submission, left_user, right_user, similarity, longest, overlap,
           left_total, right_total)
           VALUES (1, {c}, {p}, 'cpp', {ls}, {rs}, {lu}, {ru}, 0.95, 10, 40, 42, 44);
         INSERT INTO dolos_review (contest_id, problem_id, left_user, right_user, status, note)
           VALUES ({c}, {p}, {lu}, {ru}, 'confirmed', 'same loop');
         INSERT INTO dolos_reference (id, contest_id, problem_id, language, label, source)
           VALUES (1, {c}, {p}, 'cpp', 'model', {source});
         SELECT setval('dolos_reference_id_seq', 1);
         INSERT INTO dolos_reference_match (run_id, contest_id, problem_id, grammar,
           submission_id, user_id, reference_id, reference_label, reference_language,
           reference_source, similarity, longest, overlap, submission_total, reference_total)
           VALUES (1, {c}, {p}, 'cpp', {as_}, {au}, 1, 'model', 'cpp', {source},
             1.0, 10, 40, 42, 42);
         INSERT INTO dolos_reference_review (contest_id, problem_id, user_id, status, note)
           VALUES ({c}, {p}, {au}, 'confirmed', 'ai');
         COMMIT;",
        schema = include_str!("fixtures/schema_rc13.sql"),
        ls = left.id,
        rs = right.id,
        lu = left.user_id,
        ru = right.user_id,
        as_ = alice.id,
        au = alice.user_id,
        source = format!("'{}'", CPP_ORIGINAL.replace('\'', "''")),
    );
    app.db
        .execute_unprepared(&old)
        .await
        .expect("the earlier schema");

    // The next start loads the plugin on it.
    app.restart_plugins().await;

    let res = app
        .get_with_token(&url("pairs?review=confirmed"), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let pairs = res.body["data"].as_array().unwrap();
    assert_eq!(pairs.len(), 1, "the decision is current: {}", res.text);
    assert_eq!(pairs[0]["note"], "same loop");

    let res = app.get_with_token(&url("references"), &s.admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body["data"].as_array().unwrap().len(),
        1,
        "{}",
        res.text
    );

    // A check by the new engine keeps the pair's decision and rebuilds the
    // reference matches, where alice's decision is still current.
    let res = app
        .post_with_token(&url("runs"), &json!({}), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let overview = checks_finished(&app, s.contest_id, &s.admin).await;
    let problem = &overview["problems"][0];
    assert_eq!(problem["run_status"], "done", "{overview}");
    assert_eq!(problem["confirmed"], 1, "{overview}");
    assert_eq!(problem["flagged_unreviewed"], 0, "{overview}");

    let res = app
        .get_with_token(&url("reference-matches?search=alice"), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let matches = res.body["data"].as_array().unwrap();
    assert_eq!(matches.len(), 1, "{}", res.text);
    assert_eq!(matches[0]["review"], "confirmed", "{}", res.text);
    assert_eq!(matches[0]["note"], "ai");
}

/// A program in the habits of a general-purpose model. `seed` makes each
/// one a different file.
fn model_program(seed: usize) -> String {
    format!(
        r#"#include <iostream>
#include <vector>
#include <array>
// Reads the values and prints the answer for case {seed}.
static std::vector<long long> solve(const std::vector<long long>& values) {{
    std::vector<long long> out;
    out.reserve(values.size());
    auto add = [&](long long v) {{ out.emplace_back(v + {seed}); }};
    for (std::size_t i = 0; i < values.size(); ++i) add(static_cast<long long>(values[i]));
    return out;
}}
int main() {{
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    int n;
    if (!(std::cin >> n)) return 0;
    constexpr int limit = {seed};
    std::array<int, 4> q{{n, 0, 0, limit}};
    std::vector<long long> values(static_cast<std::size_t>(n), q[3]);
    for (const long long v : solve(values)) std::cout << v << '\n';
    return 0;
}}
"#
    )
}

/// A program in the habits of a contest-trained person.
fn native_program(seed: usize) -> String {
    format!(
        r#"#include <bits/stdc++.h>
#define int long long
#define pb push_back
using namespace std;
const int N = 2e5 + {seed};
int a[N], n;
vector<int> g[N];
// int old(int x){{return x+{seed};}}
signed main() {{
    ios::sync_with_stdio(0); cin.tie(0);
#ifdef LOCAL
    freopen("in.txt", "r", stdin);
#endif
    scanf("%lld", &n);
    for (int i = 1; i <= n; i++) g[i].pb(a[i] + {seed});
    cerr << n << endl;
    assert(n > 0);
    printf("%lld\n", n + {seed});
    return 0;
}}
"#
    )
}

/// A contest's profile is fitted from its AI references, and the one
/// contestant who writes like them is flagged with the habits behind it. A
/// copy stripped of its comments and a comment in an assistant's voice are
/// listed too.
#[tokio::test]
async fn a_submission_in_the_habits_of_the_references_is_flagged() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("habit_admin", "password", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "Sum").await;
    app.create_test_case(problem_id, &admin).await;
    let contest_id = app.create_contest(&admin, "Habit Cup", true, false).await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    let url = |path: &str| format!("{}/{path}", base(contest_id));
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest_id}/config/dolos/similarity"),
            &json!({ "config": { "habit_flag_one_in": 20,
                                 "statement_markers": "zephyrTally, 暗记词" } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    // One contestant writes like the references. Another submits a program
    // with its explanation and then the same code without it, and a third
    // leaves in what an assistant said about a change.
    let explained = format!(
        "// Sort the edges by weight and join the two ends of each one in turn,\n\
         // skipping an edge whose ends are already joined by an earlier one.\n{}",
        native_program(3)
    );
    let narrated = format!(
        "{}// Fixed: the answer is now printed as a long long\n",
        native_program(5)
    );
    let mut commented_id = 0;
    for seed in 0..20 {
        let name = format!("habit{seed}");
        let token = app.create_authenticated_user(&name, "password").await;
        app.register_for_contest(contest_id, &token).await;
        let code = match seed {
            3 => explained.clone(),
            5 => narrated.clone(),
            7 => model_program(1000),
            _ => native_program(seed),
        };
        let id = app
            .create_contest_submission(contest_id, problem_id, &token, "cpp", &code)
            .await;
        if seed == 3 {
            commented_id = id;
            app.create_contest_submission(
                contest_id,
                problem_id,
                &token,
                "cpp",
                &native_program(3),
            )
            .await;
        }
    }

    // A short Python program repeats a word hidden in the statement.
    let pasted = app.create_authenticated_user("pasted", "password").await;
    app.register_for_contest(contest_id, &pasted).await;
    let marked_id = app
        .create_contest_submission(
            contest_id,
            problem_id,
            &pasted,
            "python3",
            "zephyrTally = int(input())\nprint(zephyrTally)\n",
        )
        .await;

    // Before any reference there is no profile, and the list says why. A
    // statement marker needs neither.
    app.post_with_token(&url("runs"), &json!({}), &admin).await;
    checks_finished(&app, contest_id, &admin).await;
    let res = app.get_with_token(&url("habits"), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["profile"]["fitted"], false, "{}", res.text);
    assert_eq!(res.body["profile"]["model_programs"], 0);
    assert_eq!(res.body["profile"]["needed_programs"], 30);
    assert_eq!(res.body["pagination"]["total"], 1, "{}", res.text);
    assert_eq!(res.body["data"][0]["submission_id"], marked_id);
    assert_eq!(res.body["data"][0]["marker"], "zephyrTally");
    assert_eq!(res.body["data"][0]["score"], Value::Null);
    assert_eq!(res.body["data"][0]["reasons"], json!([]));

    let references: Vec<Value> = (0..30)
        .map(|seed| {
            json!({ "problem_id": problem_id, "language": "cpp",
                    "label": format!("model #{seed}"), "source": model_program(seed) })
        })
        .collect();
    let res = app
        .post_with_token(
            &url("references"),
            &json!({ "references": references }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["data"]["added"], 30);
    checks_finished(&app, contest_id, &admin).await;

    let res = app.get_with_token(&url("habits"), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["profile"]["fitted"], true, "{}", res.text);
    assert_eq!(res.body["profile"]["model_programs"], 30);
    assert_eq!(res.body["profile"]["field_programs"], 21);
    assert_eq!(res.body["flag_one_in"], 20);
    let rows = res.body["data"].as_array().unwrap();
    assert_eq!(rows.len(), 4, "{}", res.text);

    // What a person can check by eye is listed first, whatever the score.
    let by_name = |name: &str| {
        rows.iter()
            .position(|row| row["username"] == name)
            .unwrap_or_else(|| panic!("{name} is not listed: {}", res.text))
    };
    assert_eq!(by_name("habit7"), 3, "{}", res.text);
    assert_eq!(rows[by_name("pasted")]["marker"], "zephyrTally");
    let stripped = &rows[by_name("habit3")];
    assert_eq!(stripped["stripped_from"], commented_id, "{}", res.text);
    assert_eq!(stripped["note"], Value::Null);
    let quoted = &rows[by_name("habit5")];
    assert_eq!(
        quoted["note"], "Fixed: the answer is now printed as a long long",
        "{}",
        res.text
    );
    assert_eq!(quoted["stripped_from"], Value::Null);

    let flagged = &rows[3..];
    assert_eq!(flagged[0]["note"], Value::Null);
    assert_eq!(flagged[0]["problems"], 1);
    assert_eq!(flagged[0]["versions"], 1);
    assert!(flagged[0]["score"].as_f64().unwrap() > 0.0);
    let reasons = flagged[0]["reasons"].as_array().unwrap();
    assert!(!reasons.is_empty(), "{}", res.text);
    assert!(
        reasons
            .iter()
            .all(|r| r["habit"].is_string() && r["shown"].is_boolean()),
        "{}",
        res.text
    );

    // Dismissed for one reason, a row asks for another look once it shows a
    // marker its reviewer never saw, in the queue, its count and its filter.
    let user_id = flagged[0]["user_id"].as_i64().unwrap();
    let before = res.body["to_review"].as_i64().unwrap();
    let done = app
        .post_with_token(
            &url("habits/reviews"),
            &json!({ "rows": [[problem_id, user_id]], "status": "dismissed" }),
            &admin,
        )
        .await;
    assert_eq!(done.body["data"]["updated"], 1, "{}", done.text);
    assert_eq!(
        res_to_review(&app, &url("habits"), &admin).await,
        before - 1
    );
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest_id}/config/dolos/similarity"),
            &json!({ "config": { "habit_flag_one_in": 20,
                                 "statement_markers": "zephyrTally, include" } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .get_with_token(&url("habits?review=unreviewed&search=habit7"), &admin)
        .await;
    assert_eq!(res.body["pagination"]["total"], 1, "{}", res.text);
    assert_eq!(res.body["data"][0]["review"], "dismissed");
    assert_eq!(res.body["data"][0]["review_changed"], true);
    let res = app
        .get_with_token(&url("habits?review=dismissed&search=habit7"), &admin)
        .await;
    assert_eq!(res.body["pagination"]["total"], 0, "{}", res.text);
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest_id}/config/dolos/similarity"),
            &json!({ "config": { "habit_flag_one_in": 20,
                                 "statement_markers": "zephyrTally" } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    // The filters narrow the list, and a contestant never reaches it.
    let res = app
        .get_with_token(&url("habits?search=habit4"), &admin)
        .await;
    assert_eq!(res.body["pagination"]["total"], 0, "{}", res.text);
    let contestant = app.create_authenticated_user("outsider", "password").await;
    let res = app.get_with_token(&url("habits"), &contestant).await;
    assert_eq!(res.status, 403, "{}", res.text);
}

/// An accepted submission built like a problem's AI references is flagged
/// with the reference it is most like, and opens beside it.
#[tokio::test]
async fn an_accepted_submission_built_like_the_references_is_flagged() {
    let app = E2eTestApp::start(crate::common::stack().workers(Vec::new())).await;
    let admin = app
        .create_user_with_role("shape_admin", "password", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "Sum").await;
    app.create_test_case(problem_id, &admin).await;
    let contest_id = app.create_contest(&admin, "Shape Cup", true, false).await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    let url = |path: &str| format!("{}/{path}", base(contest_id));
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest_id}/config/dolos/similarity"),
            &json!({ "config": { "habit_flag_one_in": 20 } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    // One contestant submits a reference's code under other names. The
    // contestant whose copy of it is rejected is never scored.
    let renamed = model_program(1000)
        .replace("values", "xs")
        .replace("solve", "go")
        .replace("out", "res");
    let mut built_like = 0;
    let mut rejected = 0;
    for seed in 0..20 {
        let name = format!("shape{seed}");
        let token = app.create_authenticated_user(&name, "password").await;
        app.register_for_contest(contest_id, &token).await;
        for version in 0..2 {
            let code = match (seed, version) {
                (7 | 9, 1) => renamed.clone(),
                _ => native_program(seed * 2 + version),
            };
            let id = app
                .create_contest_submission(contest_id, problem_id, &token, "cpp", &code)
                .await;
            match (seed, version) {
                (7, 1) => built_like = id,
                (9, 1) => rejected = id,
                _ => {}
            }
        }
    }
    sql(
        &app,
        &format!(
            "UPDATE submission SET verdict='Accepted',score=100 \
             WHERE contest_id={contest_id} AND id<>{rejected}"
        ),
    )
    .await;

    // Too few references for a habit profile, enough for the structure.
    let references: Vec<Value> = (0..6)
        .map(|seed| {
            json!({ "problem_id": problem_id, "language": "cpp",
                    "label": format!("model #{seed}"), "source": model_program(seed) })
        })
        .collect();
    let res = app
        .post_with_token(
            &url("references"),
            &json!({ "references": references }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    app.post_with_token(&url("runs"), &json!({}), &admin).await;
    checks_finished(&app, contest_id, &admin).await;

    // One in twenty of the 39 scored is one place, and people's own
    // programs sit under the floor whatever their place.
    let res = app.get_with_token(&url("habits"), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["profile"]["fitted"], false, "{}", res.text);
    assert_eq!(res.body["structure_problems"], 1, "{}", res.text);
    assert_eq!(res.body["structure_needs"]["references"], 5);
    assert_eq!(res.body["structure_needs"]["submissions"], 30);
    let rows = res.body["data"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{}", res.text);
    let row = &rows[0];
    assert_eq!(row["username"], "shape7");
    assert_eq!(row["submission_id"], built_like);
    assert_eq!(row["score"], Value::Null);
    assert_eq!(row["reasons"], json!([]));
    let structure = &row["structure"];
    assert_eq!(structure["submission_id"], built_like, "{}", res.text);
    assert!(structure["score"].as_f64().unwrap() >= 3.0, "{}", res.text);
    assert_eq!(structure["alike"], 1.0, "{}", res.text);
    assert!(
        structure["reference_label"]
            .as_str()
            .unwrap()
            .starts_with("model #"),
        "{}",
        res.text
    );

    let res = app
        .get_with_token(&url(&format!("habits/structure/{built_like}")), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let detail = &res.body["data"];
    assert_eq!(detail["username"], "shape7");
    assert_eq!(detail["reference_label"], structure["reference_label"]);
    assert_eq!(detail["left"]["source"], renamed);
    assert!(
        detail["right"]["source"]
            .as_str()
            .unwrap()
            .contains("solve(values)")
    );
    assert!(!detail["fragments"].as_array().unwrap().is_empty());

    let res = app
        .get_with_token(&url(&format!("habits/structure/{rejected}")), &admin)
        .await;
    assert_eq!(res.status, 404, "{}", res.text);
    assert_eq!(res.body["code"], "dolos.RECORD_NOT_FOUND", "{}", res.text);

    // A decision is recorded on a listed row only, and the list carries it.
    assert_eq!(row["review"], "unreviewed");
    assert_eq!(res_to_review(&app, &url("habits"), &admin).await, 1);
    let user_id = row["user_id"].as_i64().unwrap();
    let mark = |rows: Value, status: &'static str| {
        let (app, admin, path) = (&app, &admin, url("habits/reviews"));
        async move {
            app.post_with_token(&path, &json!({ "rows": rows, "status": status }), admin)
                .await
        }
    };
    let res = mark(json!([[problem_id, user_id + 1]]), "confirmed").await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "dolos.SELECTION_CHANGED", "{}", res.text);
    let res = mark(json!([[problem_id, user_id]]), "confirmed").await;
    assert_eq!(res.body["data"]["updated"], 1, "{}", res.text);
    let res = app.get_with_token(&url("habits"), &admin).await;
    assert_eq!(res.body["data"][0]["review"], "confirmed", "{}", res.text);
    assert_eq!(res.body["data"][0]["review_changed"], false);
    assert_eq!(res.body["to_review"], 0);
    let res = app
        .get_with_token(&url("habits?review=unreviewed"), &admin)
        .await;
    assert_eq!(res.body["pagination"]["total"], 0, "{}", res.text);
    let res = mark(json!([[problem_id, user_id]]), "unreviewed").await;
    assert_eq!(res.body["data"]["updated"], 1, "{}", res.text);
    assert_eq!(res_to_review(&app, &url("habits"), &admin).await, 1);
}

async fn res_to_review(app: &E2eTestApp, path: &str, admin: &str) -> i64 {
    let res = app.get_with_token(path, admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body["to_review"].as_i64().unwrap()
}

/// A check that finishes while a reviewer reads its results replaces them: a
/// decision on what is gone is refused, never reported as stored, and a bulk
/// decision that names one replaced pair stores none.
#[tokio::test(flavor = "multi_thread")]
async fn a_decision_on_replaced_results_is_refused() {
    let app = E2eTestApp::start(crate::common::stack().workers(Vec::new())).await;
    let s = setup(&app).await;
    let url = base(s.contest_id);
    async fn flagged(app: &E2eTestApp, s: &Setup) -> i64 {
        let url = base(s.contest_id);
        app.post_with_token(&format!("{url}/runs"), &json!({}), &s.admin)
            .await;
        checks_finished(app, s.contest_id, &s.admin).await;
        let pairs = app
            .get_with_token(&format!("{url}/pairs?min_similarity=90"), &s.admin)
            .await;
        assert_eq!(pairs.body["pagination"]["total"], 1, "{}", pairs.text);
        pairs.body["data"][0]["id"].as_i64().unwrap()
    }
    let old = flagged(&app, &s).await;
    let new = flagged(&app, &s).await;
    assert_ne!(old, new);

    for ids in [vec![old], vec![old, new]] {
        for status in ["confirmed", "unreviewed"] {
            let res = app
                .post_with_token(
                    &format!("{url}/reviews"),
                    &json!({ "pair_ids": ids, "status": status }),
                    &s.admin,
                )
                .await;
            assert_eq!(res.status, 409, "{}", res.text);
            assert_eq!(res.body["code"], "dolos.SELECTION_CHANGED");
        }
    }
    let res = app
        .get_with_token(&format!("{url}/pairs?min_similarity=90"), &s.admin)
        .await;
    assert_eq!(res.body["data"][0]["review"], "unreviewed", "{}", res.text);

    // A pair decided to be no copy links nobody into a group.
    let groups = |res: &Value| res["data"].as_array().unwrap().len();
    let res = app
        .get_with_token(&format!("{url}/clusters?min_similarity=90"), &s.admin)
        .await;
    assert_eq!(groups(&res.body), 1, "{}", res.text);
    let res = app
        .post_with_token(
            &format!("{url}/reviews"),
            &json!({ "pair_ids": [new], "status": "dismissed" }),
            &s.admin,
        )
        .await;
    assert_eq!(res.body["data"]["updated"], 1, "{}", res.text);
    let res = app
        .get_with_token(&format!("{url}/clusters?min_similarity=90"), &s.admin)
        .await;
    assert_eq!(groups(&res.body), 0, "{}", res.text);

    // The list marks who is disqualified.
    let res = app
        .get_with_token(&format!("{url}/pairs?min_similarity=90"), &s.admin)
        .await;
    let pair = &res.body["data"][0];
    assert_eq!(pair["left_disqualified"], false, "{pair}");
    let res = app
        .post_with_token(
            &format!(
                "/api/v1/contests/{}/participants/disqualification",
                s.contest_id
            ),
            &json!({ "user_ids": [pair["left_user"]], "disqualified": true, "reason": "copied" }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .get_with_token(&format!("{url}/pairs?min_similarity=90"), &s.admin)
        .await;
    assert_eq!(
        (
            &res.body["data"][0]["left_disqualified"],
            &res.body["data"][0]["right_disqualified"]
        ),
        (&json!(true), &json!(false)),
        "{}",
        res.text
    );
}

/// Staff try a contest's problems without taking part in it. Their programs
/// are no contestant's: they pair with nobody.
#[tokio::test(flavor = "multi_thread")]
async fn staff_who_try_the_problems_are_not_compared() {
    let app = E2eTestApp::start(crate::common::stack().workers(Vec::new())).await;
    let s = setup(&app).await;
    app.create_contest_submission(s.contest_id, s.problem_id, &s.admin, "cpp", CPP_ORIGINAL)
        .await;
    let url = base(s.contest_id);
    app.post_with_token(&format!("{url}/runs"), &json!({}), &s.admin)
        .await;
    let overview = checks_finished(&app, s.contest_id, &s.admin).await;
    assert_eq!(overview["problems"][0]["submissions"], 4, "{overview}");
    assert_eq!(overview["problems"][0]["outdated"], 0, "{overview}");
    let res = app
        .get_with_token(
            &format!("{url}/pairs?min_similarity=0&search=dolos_admin"),
            &s.admin,
        )
        .await;
    assert_eq!(res.body["pagination"]["total"], 0, "{}", res.text);
}

/// What was sent, judged or rejudged after a check is counted as missing
/// from it until the next one.
#[tokio::test(flavor = "multi_thread")]
async fn a_check_says_what_changed_since() {
    let app = E2eTestApp::start(crate::common::stack().workers(Vec::new())).await;
    let s = setup(&app).await;
    let url = base(s.contest_id);
    let outdated = async || {
        let res = app
            .get_with_token(&format!("{url}/overview"), &s.admin)
            .await;
        res.body["data"]["problems"][0]["outdated"].clone()
    };
    assert_eq!(outdated().await, 0);
    app.post_with_token(&format!("{url}/runs"), &json!({}), &s.admin)
        .await;
    checks_finished(&app, s.contest_id, &s.admin).await;
    assert_eq!(outdated().await, 0);

    sql(
        &app,
        "UPDATE submission SET status = 'Judged', verdict = 'WrongAnswer', judged_at = now() \
         WHERE id = (SELECT min(id) FROM submission)",
    )
    .await;
    assert_eq!(outdated().await, 1);
    app.create_contest_submission(s.contest_id, s.problem_id, &s.contestant, "cpp", CPP_OTHER)
        .await;
    assert_eq!(outdated().await, 2);
    app.post_with_token(&format!("{url}/runs"), &json!({}), &s.admin)
        .await;
    checks_finished(&app, s.contest_id, &s.admin).await;
    assert_eq!(outdated().await, 0);
}

/// The automatic check waits for the last submissions to be judged, since
/// their verdicts choose what it compares, and runs again when the contest's
/// end moves later after it.
#[tokio::test(flavor = "multi_thread")]
async fn the_automatic_check_waits_for_judging_and_follows_a_later_end() {
    let app = E2eTestApp::start(crate::common::stack().workers(Vec::new())).await;
    let s = setup(&app).await;
    let end = async |ago: &str| {
        sql(
            &app,
            &format!(
                "UPDATE contest SET start_time = now() - interval '6 hours', \
                   end_time = now() - interval '{ago}' WHERE id = {}",
                s.contest_id
            ),
        )
        .await;
    };
    // Sweeps once, then reads which run the problem shows.
    let swept = async || {
        sql(
            &app,
            "UPDATE plugin_timer SET fire_at = now() - interval '1 second' \
             WHERE plugin_id = 'dolos' AND key = 'sweep'",
        )
        .await;
        tick_once(app.state(), &TimerConfig::default())
            .await
            .expect("timer tick");
        let res = app
            .get_with_token(&format!("{}/overview", base(s.contest_id)), &s.admin)
            .await;
        if res.body["data"]["problems"][0]["pending"] == true {
            checks_finished(&app, s.contest_id, &s.admin).await["problems"][0]["run_id"].clone()
        } else {
            res.body["data"]["problems"][0]["run_id"].clone()
        }
    };

    end("30 minutes").await;
    assert_eq!(swept().await, Value::Null, "submissions are being judged");
    sql(
        &app,
        "UPDATE submission SET status = 'Judged', verdict = 'Accepted', judged_at = now()",
    )
    .await;
    let first = swept().await;
    assert!(first.is_i64(), "{first}");
    assert_eq!(swept().await, first, "one check per end");

    end("10 minutes").await;
    let second = swept().await;
    assert_ne!(second, first, "the end moved later");

    // Judging that never finishes does not hold the check for ever.
    end("3 hours").await;
    sql(&app, "DELETE FROM plugin_dolos.dolos_auto").await;
    sql(&app, "UPDATE submission SET status = 'Pending'").await;
    assert_ne!(swept().await, second);
}

/// What the reviewers decided is people's work: the contest's archive keeps it
/// with the results and the references it was made on.
#[tokio::test(flavor = "multi_thread")]
async fn an_archive_keeps_the_pairs_decisions_and_references() {
    let app = E2eTestApp::start(crate::common::stack().workers(Vec::new())).await;
    let s = setup(&app).await;
    let url = base(s.contest_id);
    let res = app
        .post_with_token(
            &format!("{url}/references"),
            &json!({"references": [{ "problem_id": s.problem_id, "language": "cpp",
                                     "label": "model", "source": CPP_ORIGINAL }]}),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    app.post_with_token(&format!("{url}/runs"), &json!({}), &s.admin)
        .await;
    checks_finished(&app, s.contest_id, &s.admin).await;
    let pairs = app
        .get_with_token(&format!("{url}/pairs?min_similarity=90"), &s.admin)
        .await;
    let pair = pairs.body["data"][0]["id"].clone();
    let res = app
        .post_with_token(
            &format!("{url}/reviews"),
            &json!({ "pair_ids": [pair], "status": "confirmed", "note": "same structs" }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    let mut files = std::collections::HashMap::new();
    let mut cursor = Value::Null;
    loop {
        let input = json!({ "contest_id": s.contest_id, "cursor": cursor });
        let plugins = &app.state().plugins;
        let output = plugins
            .call_raw(
                "dolos",
                "archive_contest",
                serde_json::to_vec(&input).unwrap(),
                plugins.get_config().background_call(),
            )
            .await
            .unwrap();
        let output: Value = serde_json::from_slice(&output).unwrap();
        for file in output["files"].as_array().unwrap() {
            let rows: Vec<Value> = file["content"]
                .as_str()
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            files.insert(file["path"].as_str().unwrap().to_owned(), rows);
        }
        cursor = output["cursor"].clone();
        if cursor.is_null() {
            break;
        }
    }
    let pair_row = files["pairs/0001.jsonl"]
        .iter()
        .find(|row| row["id"] == pair)
        .expect("the confirmed pair");
    assert_eq!(pair_row["review"], "confirmed");
    let decision = &files["pair-decisions/0001.jsonl"][0];
    assert_eq!(decision["status"], "confirmed");
    assert_eq!(decision["note"], "same structs");
    assert_eq!(decision["reviewer"], "dolos_admin");
    assert_eq!(decision["left_username"], "alice");
    assert!(!files["ai-matches/0001.jsonl"].is_empty());
    assert_eq!(files["ai-references/0001.jsonl"][0]["source"], CPP_ORIGINAL);
    // Nobody decided on an AI match, so no file says so.
    assert!(!files.contains_key("ai-decisions/0001.jsonl"));
}
