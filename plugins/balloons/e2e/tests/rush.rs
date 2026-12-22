//! The balloon desk under a contest's busiest minutes, measured against a
//! real server and database. The shape is the THUPC 2027 preliminary's:
//! 758 teams, 13 problems, 510 accepted runs in the first five minutes and
//! 353 during the hour-long freeze, which all join the queue at once when
//! the contest ends.
//!
//! Teams and their runs are written straight to the database (registering
//! 758 accounts over HTTP would take the registration quota's hours), so
//! judging is not part of the load: runners' reads and moves are. Each
//! runner reads its page as the page does (the board and its list, no more
//! often than every four seconds), takes a team's balloons from the top of
//! the queue, walks, and hands them over, every runner aiming at the same
//! few teams. Prints how long each request took; asserts every request was
//! answered, every balloon reached its team exactly once, and nothing is
//! left over.
//!
//! Runs come in at a contest's own pace, so a run takes minutes whatever the
//! machine. That makes this a test target of its own, which the load tests
//! workflow runs, and not one of the suites every pull request waits for.
//! Run with `cargo test -p balloons-e2e --test rush -- --ignored
//! --nocapture`. `BALLOONS_RUSH_RUNNERS` (20) sets the number of runners.

// Tests are clients: they read the wall clock the way a contestant's machine
// does. The server itself keeps time by the platform clock.
#![allow(clippy::disallowed_methods)]

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use sea_orm::ConnectionTrait;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use plugin_e2e_support::{E2eOptions, E2eTestApp, TestResponse, stack_with};

const BALLOONS: &str = "/api/v1/p/balloons/api/plugins/balloons/contests";

const TEAMS: usize = 758;
const PROBLEMS: usize = 13;
const ROOMS: usize = 4;
/// How often a runner's page reads the board (`BOARD_POLL_MS`), live or not.
const PAGE_EVERY: Duration = Duration::from_secs(4);
/// A runner's walk from the desk to a seat and back.
const WALK: Duration = Duration::from_secs(5);
/// A request still unanswered after this long counts as failed.
const NO_ANSWER: Duration = Duration::from_secs(60);

/// The plugins the rush boots the server with.
fn stack() -> E2eOptions {
    stack_with(&["balloons"])
}

fn runners() -> usize {
    std::env::var("BALLOONS_RUSH_RUNNERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20)
}

/// A small deterministic generator, so every run has the same contest.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    /// A problem, the easy ones far more often: most early solves are of
    /// the two or three problems nearly every team solves.
    fn problem(&mut self) -> usize {
        let weights = [30, 28, 24, 14, 9, 7, 5, 4, 3, 2, 1, 1, 1];
        let total: usize = weights.iter().sum();
        let mut pick = self.below(total);
        for (i, w) in weights.iter().enumerate() {
            if pick < *w {
                return i;
            }
            pick -= w;
        }
        0
    }
}

struct Contest {
    admin: String,
    admin_name: String,
    id: i32,
    contest_type: String,
    problems: Vec<i32>,
    teams: Vec<i32>,
}

/// A contest of [`PROBLEMS`] problems that started `started_mins_ago` and
/// lasts `length_mins`, holding the last `hold` minutes, with [`TEAMS`]
/// teams seated in [`ROOMS`] rooms.
async fn contest(
    app: &E2eTestApp,
    tag: &str,
    started_mins_ago: i64,
    length_mins: i64,
    hold: i32,
    team_count: usize,
) -> Contest {
    let admin = app
        .create_user_with_role(&format!("{tag}_admin"), "password", "admin")
        .await;
    let start = chrono::Utc::now() - chrono::Duration::minutes(started_mins_ago);
    let end = start + chrono::Duration::minutes(length_mins);
    let res = app
        .post_with_token(
            "/api/v1/contests",
            &json!({
                "title": format!("{tag} cup"),
                "description": "Balloons under load",
                "activate_time": "2020-01-01T00:00:00Z",
                "start_time": start.to_rfc3339(),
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
    let mut problems = Vec::new();
    for n in 0..PROBLEMS {
        let label = char::from(b'A' + n as u8).to_string();
        let p = app
            .create_problem(&admin, &format!("Problem {label}"))
            .await;
        app.add_problem_to_contest_with_label(id, p, &label, &admin)
            .await;
        problems.push(p);
    }
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{id}/config/balloons/balloons"),
            &json!({ "config": { "enabled": true, "hold_last_minutes": hold } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    sql(
        app,
        &format!(
            "WITH u AS ( \
               INSERT INTO \"user\" (username, display_name, password, credentials_changed_at) \
               SELECT '{tag}_team' || g, '{tag} team ' || g, NULL, now() \
               FROM generate_series(1, {team_count}) g RETURNING id) \
             INSERT INTO contest_user (contest_id, user_id, registered_at, room, seat) \
             SELECT {id}, id, now(), \
                    'Hall ' || chr(65 + ((row_number() OVER (ORDER BY id) - 1) % {ROOMS})::int), \
                    'S' || row_number() OVER (ORDER BY id) \
             FROM u"
        ),
    )
    .await;
    let rows = app
        .db
        .query_all_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Postgres,
            format!("SELECT user_id FROM contest_user WHERE contest_id = {id} ORDER BY user_id"),
        ))
        .await
        .expect("read teams");
    let teams: Vec<i32> = rows
        .iter()
        .map(|r| r.try_get::<i32>("", "user_id").expect("user_id"))
        .collect();
    assert_eq!(teams.len(), team_count);
    Contest {
        admin,
        admin_name: format!("{tag}_admin"),
        id,
        contest_type: app.profile.contest_type.clone(),
        problems,
        teams,
    }
}

async fn sql(app: &E2eTestApp, statement: &str) {
    app.db
        .execute_unprepared(statement)
        .await
        .unwrap_or_else(|e| panic!("{e}: {statement}"));
}

/// A judged run: team, problem, accepted or not, and when, as an SQL
/// timestamp expression.
struct Run {
    user_id: i32,
    problem_id: i32,
    accepted: bool,
    at: String,
}

/// Writes `runs` as judged submissions with their current judgement, in
/// one statement.
async fn insert(app: &E2eTestApp, c: &Contest, runs: &[Run]) {
    if runs.is_empty() {
        return;
    }
    for chunk in runs.chunks(2_000) {
        let values: Vec<String> = chunk
            .iter()
            .map(|r| {
                format!(
                    "({}, {}, '{}', {})",
                    r.user_id,
                    r.problem_id,
                    if r.accepted {
                        "Accepted"
                    } else {
                        "WrongAnswer"
                    },
                    r.at
                )
            })
            .collect();
        sql(
            app,
            &format!(
                "WITH v (user_id, problem_id, verdict, created_at) AS (VALUES {}), \
                 s AS ( \
                   INSERT INTO submission (files, language, user_id, problem_id, contest_id, \
                     contest_type, status, verdict, score, judge_epoch, max_judge_epoch, \
                     created_at, judged_at) \
                   SELECT '[{{\"filename\": \"main.cpp\", \"content\": \"int main() {{}}\"}}]'::jsonb, \
                     'cpp', user_id, problem_id, {}, '{}', 'Judged', verdict, \
                     CASE WHEN verdict = 'Accepted' THEN 1 ELSE 0 END, 1, 1, \
                     created_at, created_at + interval '2 seconds' \
                   FROM v RETURNING id, status, verdict, score, created_at) \
                 INSERT INTO submission_judgement (submission_id, version, is_current, \
                   is_finalized, status, verdict, score, judge_epoch, created_at, finalized_at) \
                 SELECT id, 1, true, true, status, verdict, score, 1, created_at, \
                   created_at + interval '2 seconds' FROM s",
                values.join(", "),
                c.id,
                c.contest_type,
            ),
        )
        .await;
    }
}

/// `accepted` first solves and `rejected` other runs, each team solving a
/// problem at most once and nothing already in `solved`.
fn runs(
    rng: &mut Rng,
    c: &Contest,
    solved: &mut HashSet<(i32, i32)>,
    accepted: usize,
    rejected: usize,
) -> Vec<(i32, i32, bool)> {
    let mut out = Vec::new();
    while out.iter().filter(|r: &&(i32, i32, bool)| r.2).count() < accepted {
        let team = c.teams[rng.below(c.teams.len())];
        let problem = c.problems[rng.problem()];
        if solved.insert((team, problem)) {
            out.push((team, problem, true));
        }
    }
    for _ in 0..rejected {
        out.push((
            c.teams[rng.below(c.teams.len())],
            c.problems[rng.problem()],
            false,
        ));
    }
    // Interleaved, so solves and misses arrive mixed.
    for i in (1..out.len()).rev() {
        out.swap(i, rng.below(i + 1));
    }
    out
}

/// What the run measured: each request's time, by what it asked.
#[derive(Default)]
struct Timings {
    by_route: HashMap<&'static str, Vec<Duration>>,
    failures: Vec<String>,
}

impl Timings {
    fn report(&self, title: &str) {
        println!("\n{title}");
        println!(
            "{:<16} {:>7} {:>8} {:>8} {:>8} {:>8}",
            "request", "count", "p50 ms", "p95 ms", "p99 ms", "max ms"
        );
        let mut routes: Vec<_> = self.by_route.iter().collect();
        routes.sort_by_key(|(route, _)| *route);
        for (route, times) in routes {
            let mut ms: Vec<f64> = times.iter().map(|d| d.as_secs_f64() * 1000.0).collect();
            ms.sort_by(f64::total_cmp);
            let at = |q: f64| ms[((ms.len() - 1) as f64 * q).round() as usize];
            println!(
                "{route:<16} {:>7} {:>8.0} {:>8.0} {:>8.0} {:>8.0}",
                ms.len(),
                at(0.5),
                at(0.95),
                at(0.99),
                ms[ms.len() - 1]
            );
        }
    }
}

struct Client {
    app: Arc<E2eTestApp>,
    contest: i32,
    username: String,
    /// Signed in again when it expires, as the page refreshes its own.
    token: Mutex<String>,
    timings: Arc<Mutex<Timings>>,
}

impl Client {
    async fn get(&self, route: &'static str, path: &str) -> Option<Value> {
        self.send(route, path, None).await
    }

    async fn post(&self, route: &'static str, body: &Value) -> Option<Value> {
        self.send(route, route, Some(body)).await
    }

    async fn send(&self, route: &'static str, path: &str, body: Option<&Value>) -> Option<Value> {
        let url = format!("{BALLOONS}/{}/{path}", self.contest);
        let started = Instant::now();
        let mut res = self.answer(route, &url, body).await?;
        if res.status == 401 {
            self.sign_in().await;
            res = self.answer(route, &url, body).await?;
        }
        self.record(route, started.elapsed(), res.status, &res.text)
            .await
            .then_some(res.body)
    }

    /// The answer to one request, or a failure once it has waited
    /// [`NO_ANSWER`].
    async fn answer(
        &self,
        route: &'static str,
        url: &str,
        body: Option<&Value>,
    ) -> Option<TestResponse> {
        let token = self.token.lock().await.clone();
        let request = async {
            match body {
                Some(body) => self.app.post_with_token(url, body, &token).await,
                None => self.app.get_with_token(url, &token).await,
            }
        };
        match tokio::time::timeout(NO_ANSWER, request).await {
            Ok(res) => Some(res),
            Err(_) => {
                self.timings
                    .lock()
                    .await
                    .failures
                    .push(format!("{route}: no answer in {NO_ANSWER:?}"));
                None
            }
        }
    }

    async fn sign_in(&self) {
        let res = self
            .app
            .post_without_token(
                "/api/v1/auth/login",
                &json!({ "username": self.username, "password": "password" }),
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        *self.token.lock().await = res.body["token"].as_str().expect("token").to_string();
    }

    async fn record(&self, route: &'static str, took: Duration, status: u16, text: &str) -> bool {
        let mut timings = self.timings.lock().await;
        timings.by_route.entry(route).or_default().push(took);
        if status != 200 {
            timings.failures.push(format!(
                "{route}: {status} {}",
                &text[..text.len().min(300)]
            ));
        }
        status == 200
    }
}

/// One runner: reads the page, takes the balloons of one of the top few
/// teams, walks, hands them over; again until `done` and the queue is
/// empty. Returns what it handed over.
async fn runner(client: Client, n: usize, done: Arc<AtomicBool>) -> Vec<(i32, i32)> {
    let mut handed = Vec::new();
    loop {
        let tick = Instant::now();
        // The page reads the shared board and what it carries together.
        let (board, mine) = tokio::join!(client.get("board", "board"), client.get("mine", "mine"));
        let (Some(board), Some(mine)) = (board, mine) else {
            tokio::time::sleep(PAGE_EVERY).await;
            continue;
        };
        let me = mine["me"].as_i64().expect("me");
        let queue = client
            .get("teams?queue", "teams?view=queue&page=1&per_page=20")
            .await;
        let cards = queue
            .as_ref()
            .and_then(|q| q["data"].as_array().cloned())
            .unwrap_or_default();
        if cards.is_empty() {
            if done.load(Ordering::SeqCst) && board["counts"]["waiting"] == 0 {
                return handed;
            }
            tokio::time::sleep(PAGE_EVERY.saturating_sub(tick.elapsed())).await;
            continue;
        }
        // Everyone aims at the top: runners collide as they do on the floor.
        let card = &cards[n % cards.len().min(3)];
        let items: Vec<Value> = card["balloons"]
            .as_array()
            .expect("balloons")
            .iter()
            .filter(|b| b["state"] == "waiting")
            .map(|b| json!({ "user_id": b["user_id"], "problem_id": b["problem_id"] }))
            .collect();
        if items.is_empty() {
            continue;
        }
        let Some(taken) = client.post("claim", &json!({ "items": items })).await else {
            continue;
        };
        let mine: Vec<Value> = taken["items"]
            .as_array()
            .expect("items")
            .iter()
            .filter(|o| o["state"] == "claimed" && o["runner_id"] == me)
            .map(|o| json!({ "user_id": o["user_id"], "problem_id": o["problem_id"] }))
            .collect();
        if mine.is_empty() {
            continue;
        }
        // The page shows what the runner carries while they walk.
        client
            .get("teams?mine", "teams?view=mine&page=1&per_page=20")
            .await;
        tokio::time::sleep(WALK).await;
        let Some(delivered) = client.post("deliver", &json!({ "items": mine })).await else {
            continue;
        };
        for o in delivered["items"].as_array().expect("items") {
            assert_eq!(o["state"], "delivered", "{delivered}");
            handed.push((
                o["user_id"].as_i64().unwrap() as i32,
                o["problem_id"].as_i64().unwrap() as i32,
            ));
        }
    }
}

/// The desk's screen: the board and the balloons out and handed over,
/// every four seconds, until `done` and `stop`.
async fn desk(client: Client, done: Arc<AtomicBool>, stop: Arc<AtomicBool>) {
    while !(done.load(Ordering::SeqCst) && stop.load(Ordering::SeqCst)) {
        let tick = Instant::now();
        tokio::join!(client.get("board", "board"), client.get("mine", "mine"));
        client
            .get("balloons?out", "balloons?view=out&page=1&per_page=20")
            .await;
        client
            .get(
                "balloons?deliv",
                "balloons?view=delivered&page=1&per_page=20",
            )
            .await;
        tokio::time::sleep(PAGE_EVERY.saturating_sub(tick.elapsed())).await;
    }
}

/// Feeds `runs` into the contest at `per_second`, each stamped as made now.
async fn feed(app: &E2eTestApp, c: &Contest, runs: Vec<(i32, i32, bool)>, per_second: f64) {
    let started = Instant::now();
    let mut sent = 0;
    while sent < runs.len() {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let due = ((started.elapsed().as_secs_f64() * per_second) as usize).min(runs.len());
        let batch: Vec<Run> = runs[sent..due]
            .iter()
            .map(|&(user_id, problem_id, accepted)| Run {
                user_id,
                problem_id,
                accepted,
                at: "now()".into(),
            })
            .collect();
        insert(app, c, &batch).await;
        sent = due;
    }
}

/// Runs the runners and the desk while `feed_runs` come in and then
/// `before_drain` runs, until every balloon is handed over, and checks the
/// result: no request failed, every earned balloon reached its team once,
/// and the board agrees.
async fn rush(
    app: Arc<E2eTestApp>,
    c: Arc<Contest>,
    title: &str,
    feed_runs: Vec<(i32, i32, bool)>,
    per_second: f64,
    expect_delivered: usize,
    before_drain: impl std::future::Future<Output = ()>,
) {
    // The server's warnings, so a failed request shows its cause.
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .with_test_writer()
        .try_init();
    let timings = Arc::new(Mutex::new(Timings::default()));
    let done = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let mut tokens = Vec::new();
    for n in 0..runners() {
        let name = format!("{title}_runner{n}");
        let token = app
            .create_user_with_permissions(&name, "password", &["contest:assist"])
            .await;
        tokens.push((name, token));
    }
    let client = |(username, token): (String, String)| Client {
        app: app.clone(),
        contest: c.id,
        username,
        token: Mutex::new(token),
        timings: timings.clone(),
    };
    let admin = (c.admin_name.clone(), c.admin.clone());
    let desk = tokio::spawn(desk(client(admin.clone()), done.clone(), stop.clone()));
    let mut handles = Vec::new();
    for (n, token) in tokens.into_iter().enumerate() {
        handles.push(tokio::spawn(runner(client(token), n, done.clone())));
    }
    let started = Instant::now();
    let progress = {
        let (stop, watcher) = (stop.clone(), client(admin.clone()));
        tokio::spawn(async move {
            while !stop.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_secs(30)).await;
                let board = watcher.get("board", "board").await;
                let counts = board.map(|b| b["counts"].clone()).unwrap_or_default();
                println!("{:>5.0}s {counts}", started.elapsed().as_secs_f64());
            }
        })
    };
    feed(&app, &c, feed_runs, per_second).await;
    println!("{title}: runs fed in {:?}", started.elapsed());
    before_drain.await;
    done.store(true, Ordering::SeqCst);
    let mut handed = Vec::new();
    for h in handles {
        handed.extend(h.await.expect("runner"));
    }
    stop.store(true, Ordering::SeqCst);
    desk.await.expect("desk");
    progress.abort();
    println!(
        "{title}: queue drained {:?} after the start",
        started.elapsed()
    );

    // The shared board may be up to a second old: the totals are checked
    // on one computed now.
    app.forget_shared_reads();
    let board = client(admin).get("board", "board").await.expect("board");
    let counts = &board["counts"];
    let timings = timings.lock().await;
    timings.report(&format!(
        "{title}: {} runners, {TEAMS} teams, {PROBLEMS} problems",
        runners()
    ));
    assert!(
        timings.failures.is_empty(),
        "{} requests failed, the first: {:?}",
        timings.failures.len(),
        &timings.failures[..timings.failures.len().min(5)]
    );
    let unique: HashSet<_> = handed.iter().copied().collect();
    assert_eq!(
        unique.len(),
        handed.len(),
        "a balloon was handed over twice"
    );

    assert_eq!(counts["waiting"], 0, "{counts}");
    assert_eq!(counts["held"], 0, "{counts}");
    assert_eq!(counts["out"], 0, "{counts}");
    assert_eq!(counts["delivered"], expect_delivered, "{counts}");
}

/// The first five minutes: 510 solves and 390 misses as they came, at
/// their real pace, with runners on the floor from the first one.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement of minutes; run with --ignored --nocapture"]
async fn the_opening_rush_reaches_every_team() {
    let app = Arc::new(E2eTestApp::start(stack().db_pool(20)).await);
    let c = Arc::new(contest(&app, "open", 0, 300, 60, TEAMS).await);
    let mut rng = Rng(2027);
    let runs = runs(&mut rng, &c, &mut HashSet::new(), 510, 390);
    let per_second = runs.len() as f64 / 300.0;
    rush(app, c, "opening", runs, per_second, 510, async {}).await;
}

/// The freeze hour, at fifteen times its pace, on a board that already holds
/// four hours of the contest: 353 solves held while it runs, then all of
/// them released at once when the contest ends.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement of minutes; run with --ignored --nocapture"]
async fn the_freeze_hour_released_at_the_end_reaches_every_team() {
    let app = Arc::new(E2eTestApp::start(stack().db_pool(20)).await);
    let c = Arc::new(contest(&app, "freeze", 240, 300, 60, TEAMS).await);
    let mut rng = Rng(2028);
    let mut solved = HashSet::new();
    // The first four hours: 7,552 runs, 2,900 of them solves, all handed
    // over already.
    let history = runs(&mut rng, &c, &mut solved, 2_900, 4_652);
    let n = history.len();
    let past: Vec<Run> = history
        .iter()
        .enumerate()
        .map(|(i, &(user_id, problem_id, accepted))| Run {
            user_id,
            problem_id,
            accepted,
            // raw-contest-time: the history is laid out from the start of a
            // contest that never paused.
            at: format!(
                "(SELECT start_time FROM contest WHERE id = {}) + interval '{} seconds'",
                c.id,
                i * 240 * 60 / n
            ),
        })
        .collect();
    insert(&app, &c, &past).await;
    sql(
        &app,
        &format!(
            "INSERT INTO plugin_balloons.balloon (contest_id, user_id, problem_id, state, runner_id, \
               runner_name, claimed_at, delivered_at) \
             SELECT DISTINCT ON (user_id, problem_id) contest_id, user_id, problem_id, \
               'delivered', 0, 'earlier', now(), now() \
             FROM submission WHERE contest_id = {} AND verdict = 'Accepted'",
            c.id
        ),
    )
    .await;
    // The four hours were loaded in one go, so the planner has no
    // statistics for them yet; a contest's tables grow over hours, which
    // autovacuum analyzes as they do.
    sql(&app, "ANALYZE").await;
    let freeze = runs(&mut rng, &c, &mut solved, 353, 2_302);
    let per_second = freeze.len() as f64 / (60.0 * 60.0 / 15.0);
    let ends = {
        let app = app.clone();
        let id = c.id;
        async move {
            // The contest ends: everything held joins the queue at once.
            // raw-contest-time: the test moves the contest's end itself.
            sql(
                &app,
                &format!("UPDATE contest SET end_time = now() WHERE id = {id}"),
            )
            .await;
            app.forget_shared_reads();
        }
    };
    rush(app, c, "freeze", freeze, per_second, 2_900 + 353, ends).await;
}

/// What a broadcast's floor map pulls from the delivery feed late in a
/// final: 240 teams, 1,500 balloons at their seats and 10 on their way.
/// Prints the answer's size and how long the server takes, for the whole
/// feed and for a read whose version is still current.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement; run with --ignored --nocapture"]
async fn a_floor_map_reads_a_whole_contests_deliveries() {
    let app = E2eTestApp::start(stack()).await;
    // Minute 200 of 300: the board's hour of freeze is still ahead.
    let c = contest(&app, "floor", 200, 300, 60, 240).await;
    let mut rng = Rng(2029);
    let history = runs(&mut rng, &c, &mut HashSet::new(), 1_510, 1_000);
    let n = history.len();
    let past: Vec<Run> = history
        .iter()
        .enumerate()
        .map(|(i, &(user_id, problem_id, accepted))| Run {
            user_id,
            problem_id,
            accepted,
            // raw-contest-time: the history is laid out from the start of a
            // contest that never paused.
            at: format!(
                "(SELECT start_time FROM contest WHERE id = {}) + interval '{} seconds'",
                c.id,
                i * 190 * 60 / n
            ),
        })
        .collect();
    insert(&app, &c, &past).await;
    // The ten latest solves are on their way; the rest are at the seats.
    sql(
        &app,
        &format!(
            "INSERT INTO plugin_balloons.balloon (contest_id, user_id, problem_id, state, runner_id, \
               runner_name, claimed_at, delivered_at) \
             SELECT contest_id, user_id, problem_id, \
               CASE WHEN rank <= 10 THEN 'claimed' ELSE 'delivered' END, 0, 'runner', now(), \
               CASE WHEN rank <= 10 THEN NULL ELSE now() END \
             FROM (SELECT DISTINCT ON (user_id, problem_id) contest_id, user_id, problem_id, \
                     created_at FROM submission WHERE contest_id = {} AND verdict = 'Accepted' \
                   ORDER BY user_id, problem_id, created_at) s, \
                  LATERAL (SELECT count(*) AS rank FROM submission t \
                           WHERE t.contest_id = s.contest_id AND t.verdict = 'Accepted' \
                             AND t.created_at >= s.created_at) r",
            c.id
        ),
    )
    .await;
    // The tables were filled in one go; a contest's grow over hours, which
    // autovacuum analyzes as they do.
    sql(&app, "ANALYZE").await;
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{}/broadcast-keys", c.id),
            &json!({ "label": "obs", "scope": "overlay" }),
            &c.admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let key = res.body["key"].as_str().unwrap().to_string();
    let url = format!("{}{BALLOONS}/{}/deliveries", app.base_url, c.id);
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{}/broadcast-keys", c.id),
            &json!({ "label": "hall", "scope": "display" }),
            &c.admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let display = res.body["key"].as_str().unwrap().to_string();
    let read_as = |query: String, key: String, status: u16| {
        let request = app
            .client
            .get(format!("{url}{query}"))
            .header("X-Broadcast-Key", key);
        async move {
            let started = Instant::now();
            let res = request.send().await.expect("read the feed");
            assert_eq!(res.status(), status);
            let body = res.bytes().await.expect("the feed's body");
            (started.elapsed(), body)
        }
    };
    let read = |query: String| read_as(query, key.clone(), 200);
    let (_, first) = read(String::new()).await;
    let feed: Value = serde_json::from_slice(&first).expect("a feed");
    let list = feed["deliveries"].as_array().expect("deliveries");
    let out = list.iter().filter(|d| d["state"] == "out").count();
    assert_eq!(list.len(), 1_510, "{}", list.len());
    assert_eq!(out, 10);
    let version = feed["version"].as_str().unwrap().to_string();
    let mut whole = Vec::new();
    let mut current = Vec::new();
    let mut current_bytes = 0;
    // The plugin route's own cost: a read refused before any query.
    let mut refused = Vec::new();
    let mut desk = Vec::new();
    let board_url = format!("{BALLOONS}/{}/board", c.id);
    for _ in 0..30 {
        let started = Instant::now();
        let res = app.get_with_token(&board_url, &c.admin).await;
        assert_eq!(res.status, 200, "{}", res.text);
        desk.push(started.elapsed());
        refused.push(read_as(String::new(), display.clone(), 403).await.0);
        whole.push(read(String::new()).await.0);
        let (took, body) = read(format!("?version={version}")).await;
        current.push(took);
        current_bytes = body.len();
    }
    let ms = |times: &mut Vec<Duration>| {
        times.sort();
        let at =
            |q: f64| times[((times.len() - 1) as f64 * q).round() as usize].as_secs_f64() * 1000.0;
        (at(0.5), at(0.95))
    };
    let (whole_p50, whole_p95) = ms(&mut whole);
    let (current_p50, current_p95) = ms(&mut current);
    let (refused_p50, refused_p95) = ms(&mut refused);
    let (desk_p50, desk_p95) = ms(&mut desk);
    println!(
        "\nthe delivery feed, 240 teams, {} balloons ({out} on their way)",
        list.len()
    );
    println!(
        "{:<22} {:>8} {:>8} {:>8}",
        "read", "bytes", "p50 ms", "p95 ms"
    );
    println!(
        "{:<22} {:>8} {:>8.1} {:>8.1}",
        "whole feed",
        first.len(),
        whole_p50,
        whole_p95
    );
    println!(
        "{:<22} {:>8} {:>8.1} {:>8.1}",
        "version still current", current_bytes, current_p50, current_p95
    );
    println!(
        "{:<22} {:>8} {:>8.1} {:>8.1}",
        "refused (route cost)", "", refused_p50, refused_p95
    );
    println!(
        "{:<22} {:>8} {:>8.1} {:>8.1}",
        "runners' board", "", desk_p50, desk_p95
    );
    assert!(current_bytes < 64, "{current_bytes}");
}
