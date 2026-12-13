use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{Value, json};
use server::dispatcher::plugin_timer::{TimerConfig, tick_once};

use crate::common::E2eTestApp;

// The programs are contest-sized on purpose: the check skips programs too
// short to judge (about 17 lines), since short solutions to one task look alike.

/// Shortest paths from city 1, the program the copy is made from.
pub(super) const CPP_ORIGINAL: &str = r#"
#include <iostream>
#include <vector>
#include <queue>
#include <utility>
using namespace std;

const long long INF = (long long)4e18;

vector<long long> dijkstra(int source, const vector<vector<pair<int, int>>> &graph) {
    vector<long long> dist(graph.size(), INF);
    priority_queue<pair<long long, int>, vector<pair<long long, int>>, greater<>> pq;
    dist[source] = 0;
    pq.push({0, source});
    while (!pq.empty()) {
        auto [d, u] = pq.top();
        pq.pop();
        if (d != dist[u]) continue;
        for (auto [v, w] : graph[u]) {
            if (dist[u] + w < dist[v]) {
                dist[v] = dist[u] + w;
                pq.push({dist[v], v});
            }
        }
    }
    return dist;
}

int main() {
    int n, m;
    std::cin >> n >> m;
    vector<vector<pair<int, int>>> graph(n + 1);
    for (int i = 0; i < m; i++) {
        int a, b, c;
        std::cin >> a >> b >> c;
        graph[a].push_back({b, c});
        graph[b].push_back({a, c});
    }
    vector<long long> dist = dijkstra(1, graph);
    for (int i = 1; i <= n; i++) {
        if (dist[i] == INF) cout << -1 << '\n';
        else cout << dist[i] << '\n';
    }
    return 0;
}
"#;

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
        if problems
            .iter()
            .all(|p| p["pending"] == false && !p["run_status"].is_null())
        {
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

    // Deleting the references keeps what was found until the next check,
    // and a review survives the re-check that clears the match.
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
    app.post_with_token(&url("runs"), &json!({}), &s.admin)
        .await;
    let overview = checks_finished(&app, s.contest_id, &s.admin).await;
    assert_eq!(overview["problems"][0]["reference_count"], 0, "{overview}");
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
    let diff = app
        .get_with_token(&format!("{url}/history/{last}?with={first}"), admin)
        .await;
    assert_eq!(diff.status, 200, "{}", diff.text);
    assert_eq!(diff.body["data"]["left"]["source"], CPP_ORIGINAL);
    assert_eq!(diff.body["data"]["right"]["source"], CPP_OTHER);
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
    let mixed = json!({"references":[import["references"][0],{"problem_id":-1,"label":"other","language":"cpp","source":"int main(){}"}]});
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
    assert_eq!(queued.body["data"]["problems"][0]["pending"], true);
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
        format!("history/{last}?with={first}"),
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
    let edit = app.post_with_token(&format!("{refs}/{id}/edit"),&json!({"problem_id":s.problem_id,"label":"Example 2","language":"cpp","source":CPP_OTHER}),admin).await;
    assert_eq!(edit.status, 200, "{}", edit.text);
    assert_eq!(
        app.get_with_token(&format!("{url}/reference-matches/{}", hit["id"]), admin)
            .await
            .status,
        404
    );
    let changed = app.get_with_token(&format!("{refs}/{id}"), admin).await;
    assert_eq!(changed.body["data"]["source"], CPP_OTHER);
    checks_finished(&app, s.contest_id, admin).await;
    let rerun = app
        .get_with_token(&format!("{url}/reference-matches?search=alice"), admin)
        .await;
    assert_eq!(rerun.body["data"][0]["submission_id"], last);
    let remove = app
        .post_with_token(&format!("{refs}/delete"), &json!({"ids":[id]}), admin)
        .await;
    assert_eq!(remove.status, 200, "{}", remove.text);
    app.post_with_token(&format!("{url}/runs"), &json!({}), admin)
        .await;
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
    let mismatch = app
        .get_with_token(
            &format!("{url}/history/{first}?with={}", pair["right_submission"]),
            admin,
        )
        .await;
    assert_eq!(mismatch.status, 404);
    let reviewed = app
        .post_with_token(
            &format!("{url}/reviews"),
            &json!({"pair_ids":[pair["id"]],"status":"confirmed","note":"checked"}),
            admin,
        )
        .await;
    assert_eq!(reviewed.status, 200, "{}", reviewed.text);

    sql(&app,&format!("UPDATE submission SET verdict='WrongAnswer',score=CASE WHEN id={first} THEN 80 ELSE 20 END WHERE id IN ({first},{last})")).await;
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
    assert_eq!(overview["problems"][0]["confirmed"], 1);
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
    sql(&app,&format!(
      "INSERT INTO submission (user_id,contest_id,problem_id,contest_type,language,files,status)
       SELECT user_id,contest_id,problem_id,contest_type,language,files,status
       FROM submission CROSS JOIN generate_series(1,515)
       WHERE contest_id={} AND user_id=(SELECT id FROM \"user\" WHERE username='alice')",s.contest_id)).await;
    let last = app
        .create_contest_submission(s.contest_id, s.problem_id, &s.contestant, "cpp", CPP_OTHER)
        .await;
    sql(&app,&format!("UPDATE submission SET score=0,verdict='WrongAnswer',created_at=now()+id*interval '1 second' WHERE contest_id={}",s.contest_id)).await;
    let add=app.post_with_token(&format!("{url}/references"),&json!({"references":[{"problem_id":s.problem_id,"language":"cpp","source":CPP_ORIGINAL}]}),admin).await;
    assert_eq!(add.status, 200, "{}", add.text);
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
    let interrupted=sql(&app,"UPDATE plugin_dolos.dolos_reference_job SET status='running',started_at=now()-interval '1 hour' WHERE processed>0 AND status='queued'").await;
    assert_eq!(interrupted, 1);
    sql(&app,"UPDATE plugin_timer SET fire_at=now()-interval '1 second' WHERE plugin_id='dolos' AND key='sweep'").await;
    let result = checks_finished(&app, s.contest_id, admin).await;
    assert_eq!(result["problems"][0]["run_status"], "done", "{result}");
    let matches = app.get_with_token(&matches, admin).await;
    assert_eq!(matches.body["pagination"]["total"], 516);
    let review=app.post_with_token(&format!("{url}/reference-reviews"),&json!({
        "status":"dismissed","match_ids":[matches.body["data"][0]["id"],matches.body["data"][1]["id"]]
    }),admin).await;
    assert_eq!(review.body["data"]["updated"], 2, "{}", review.text);

    // An export spans the entire filtered list, including the short last page.
    let export = app
        .post_with_token(
            &format!("{url}/exports?search=alice&min_similarity=90"),
            &json!({"kind":"matches"}),
            admin,
        )
        .await;
    assert_eq!(export.status, 200, "{}", export.text);
    let meta = &export.body["data"];
    let id = meta["id"].as_str().unwrap();
    let pages = meta["pages"].as_u64().unwrap();
    assert!(pages > 1);
    let mut ids = std::collections::HashSet::new();
    let mut dismissed = 0;
    for page in 1..=pages {
        let result = app
            .get_with_token(&format!("{url}/exports/{id}/{page}"), admin)
            .await;
        assert_eq!(result.status, 200, "{}", result.text);
        for row in result.body["data"].as_array().unwrap() {
            assert_eq!(row["username"], "alice");
            assert!(ids.insert(row["id"].as_i64().unwrap()));
            if row["review"] == "dismissed" {
                assert_eq!(row["reviewer"], "dolos_admin");
                dismissed += 1;
            }
        }
    }
    assert_eq!(ids.len(), 516);
    assert_eq!(dismissed, 2);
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
    sql(&app,&format!(
        "INSERT INTO submission(user_id,contest_id,problem_id,contest_type,language,files,status)
         SELECT u.id,s.contest_id,s.problem_id,s.contest_type,s.language,s.files,s.status
         FROM submission s CROSS JOIN \"user\" u WHERE u.username LIKE 'extra%'
         AND s.contest_id={} AND s.user_id=(SELECT id FROM \"user\" WHERE username='alice')",s.contest_id)).await;
    app.post_with_token(&format!("{url}/runs"), &json!({}), admin)
        .await;
    checks_finished(&app, s.contest_id, admin).await;
    let examples = app.get_with_token(&format!("{url}/common"), admin).await;
    let sample = &examples.body["data"][0];
    assert!(sample["holders"].as_i64().unwrap() >= 12);
    assert!(sample.get("username").is_none());
    let path = format!("{url}/common/{}/users?per_page=3", sample["id"]);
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
