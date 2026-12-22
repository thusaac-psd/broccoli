//! What each viewer is served of every contest route the studio answers
//! reads on: the contest's staff, a key of each scope, a contestant and a
//! guest, before the start and while the contest runs. The outcome is kept in
//! `frontend/e2e/viewers.gen.json`, and the browser checks' mocked studio
//! answers by it (`frontend/e2e/studio.ts`), so a page that asks as someone
//! the server refuses, or reads a field it withholds, fails there too.

use std::collections::{BTreeMap, BTreeSet};

use sea_orm::ConnectionTrait;
use serde_json::{Map, Value, json};

use crate::common::{E2eTestApp, TestResponse, repo_root};
use crate::suggestions::{later, make_key, post, send, set_results};

const FILE: &str = "plugins/studio/frontend/e2e/viewers.gen.json";
/// Set to write the file instead of checking it.
const WRITE_ENV: &str = "WRITE_VIEWER_ANSWERS";
const CONTEST: &str = "/api/plugins/studio/contests/{contest_id}";
const SCOPES: [&str; 5] = ["overlay", "desk", "relay", "display", "director"];

fn studio(contest: i32, rest: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/{rest}")
}

/// What follows the contest in the path of each GET route of a contest a
/// page may read: the relay alone reads its config, and doing so takes the
/// media over.
fn routes() -> Vec<String> {
    let manifest = std::fs::read_to_string(repo_root().join("plugins/studio/plugin.toml")).unwrap();
    let manifest: toml::Value = toml::from_str(&manifest).unwrap();
    manifest["server"]["routes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|route| route["method"].as_str() == Some("GET"))
        .filter_map(|route| route["path"].as_str().unwrap().strip_prefix(CONTEST))
        .filter(|path| *path != "/relay/config")
        .map(str::to_owned)
        .collect()
}

/// A value that says nothing: how a reader is served a field withheld from
/// it, where the field is not left out.
fn is_blank(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        Value::Bool(true) | Value::Number(_) => false,
    }
}

/// Every path in `value` and the values it holds, the items of a list under
/// one path: `problems[].title`. The whole is the empty path.
fn paths<'a>(value: &'a Value, at: &str, out: &mut BTreeMap<String, Vec<&'a Value>>) {
    out.entry(at.to_owned()).or_default().push(value);
    match value {
        Value::Object(fields) => {
            for (name, field) in fields {
                let dot = if at.is_empty() { "" } else { "." };
                paths(field, &format!("{at}{dot}{name}"), out);
            }
        }
        Value::Array(items) => {
            for item in items {
                paths(item, &format!("{at}[]"), out);
            }
        }
        _ => {}
    }
}

/// The answers each viewer got to one route, asked at several moments.
type Answers = BTreeMap<&'static str, Vec<TestResponse>>;

/// What each viewer is served less than the fullest answer any of them got:
/// a refusal, or the fields left out or blank. A viewer served all of it has
/// no entry.
fn differences(answers: &Answers) -> BTreeMap<&'static str, Value> {
    let served: BTreeMap<&str, BTreeMap<String, Vec<&Value>>> = answers
        .iter()
        .filter_map(|(viewer, reads)| {
            let mut out = BTreeMap::new();
            for read in reads.iter().filter(|read| read.status == 200) {
                paths(&read.body, "", &mut out);
            }
            (!out.is_empty()).then_some((*viewer, out))
        })
        .collect();
    let told: BTreeSet<&String> = served
        .values()
        .flatten()
        .filter(|(_, values)| values.iter().any(|value| !is_blank(value)))
        .map(|(path, _)| path)
        .collect();
    // A route that answers nobody yet refuses alike whoever it would answer.
    let not_yet = served
        .is_empty()
        .then(|| answers["staff"][0].body["code"].clone());

    let mut out = BTreeMap::new();
    for (viewer, reads) in answers {
        let Some(own) = served.get(viewer) else {
            let refusal = &reads[0];
            if not_yet.as_ref() != Some(&refusal.body["code"]) {
                out.insert(
                    *viewer,
                    json!({ "status": refusal.status, "code": refusal.body["code"] }),
                );
            }
            continue;
        };
        let mut missing: Vec<&str> = Vec::new();
        let mut blank = Map::new();
        for path in &told {
            let under = |parent: &str| {
                parent.is_empty()
                    || path
                        .strip_prefix(parent)
                        .is_some_and(|rest| rest.starts_with(['.', '[']))
            };
            if missing.iter().any(|parent| under(parent))
                || blank.keys().any(|parent| under(parent))
            {
                continue;
            }
            match own.get(*path) {
                None => missing.push(path),
                Some(values) if values.iter().all(|value| is_blank(value)) => {
                    blank.insert((*path).clone(), values[0].clone());
                }
                Some(_) => {}
            }
        }
        if !missing.is_empty() || !blank.is_empty() {
            out.insert(*viewer, json!({ "missing": missing, "blank": blank }));
        }
    }
    out
}

/// Adds each viewer's answer to each route of `contest` to `reads`.
async fn read_all(
    app: &E2eTestApp,
    viewers: &Viewers,
    contest: i32,
    slate: i64,
    keys: &BTreeMap<&'static str, String>,
    reads: &mut BTreeMap<String, Answers>,
) {
    for route in routes() {
        let rest = route.replace("{slate_id}", &slate.to_string());
        assert!(!rest.contains('{'), "give {route} a value in its path");
        let path = studio(contest, rest.trim_start_matches('/'));
        let answers = reads.entry(format!("GET {route}")).or_default();
        let mut add = |viewer, read| answers.entry(viewer).or_default().push(read);
        add("staff", app.get_with_token(&path, &viewers.staff).await);
        add(
            "contestant",
            app.get_with_token(&path, &viewers.contestant).await,
        );
        add("guest", app.get_without_token(&path).await);
        for (scope, key) in keys {
            add(scope, send(app, "GET", &path, key, &Value::Null).await);
        }
    }
}

struct Viewers {
    staff: String,
    contestant: String,
    /// The contestant's account.
    team: i64,
}

/// A contest from `starts` to `ends` (SQL intervals from now), with all its
/// studio routes may tell: a team with a pronunciation and a seat, a problem
/// with a desk note, a relay, a slate and a shot on air that Auto put there.
/// Answers each route's differences between its viewers.
async fn record(
    app: &E2eTestApp,
    viewers: &Viewers,
    starts: &str,
    ends: &str,
) -> BTreeMap<String, BTreeMap<&'static str, Value>> {
    let admin = &viewers.staff;
    let team = viewers.team;
    let put = async |path: String, body: Value| {
        let res = app.put_with_token(&path, &body, admin).await;
        assert_eq!(res.status, 200, "{path} {}", res.text);
        res
    };
    let contest = app
        .create_typed_contest(admin, "Finals", "ioi", true, false)
        .await;
    app.db
        .execute_unprepared(&format!(
            "UPDATE contest SET start_time = now() + interval '{starts}', \
               end_time = now() + interval '{ends}' WHERE id = {contest}"
        ))
        .await
        .unwrap();
    set_results(app, admin, contest, "all_contest_viewers").await;
    let problem = app.create_problem(admin, "Sums").await;
    app.add_problem_to_contest_with_label(contest, problem, "C", admin)
        .await;
    app.register_for_contest(contest, &viewers.contestant).await;
    put(
        format!("/api/v1/contests/{contest}/participants/seats"),
        json!({ "seats": [{ "username": "viewers_team", "seat": "A-01", "members": ["吕布"],
                            "pronunciation": "Lǚ Bù" }] }),
    )
    .await;
    put(
        studio(contest, &format!("problems/{problem}/note")),
        json!({ "idea": "Add them", "note": "Mind the overflow." }),
    )
    .await;
    put(
        studio(contest, "feeds"),
        json!({ "relay_url": "http://10.0.0.2:8889" }),
    )
    .await;
    let res = app
        .post_with_token(
            &studio(contest, "slates"),
            &json!({ "name": "Welcome", "slate": { "theme": "default",
                "background": { "source": "theme", "fit": "cover" }, "blocks": [] } }),
            admin,
        )
        .await;
    assert!(matches!(res.status, 200 | 201), "{}", res.text);
    let slate = res.body["id"].as_i64().unwrap();

    let mut keys = BTreeMap::new();
    for scope in SCOPES {
        keys.insert(scope, make_key(app, admin, contest, scope).await);
    }
    // The relay reports the team's feeds up.
    let config = send(
        app,
        "GET",
        &studio(contest, "relay/config"),
        &keys["relay"],
        &Value::Null,
    )
    .await;
    let feed = |kind: &str| {
        json!({ "path": format!("c{contest}/u{team}/{kind}"), "ready": true, "readers": 0,
                "bytes_received": 1000, "ready_secs": 60.0 })
    };
    let res = app
        .post_without_token(
            config.body["report_path"].as_str().unwrap(),
            &json!({ "now_ms": 0, "feeds": [feed("cam"), feed("screen")] }),
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    // The board on air, Auto on, and its cut to a story that can be replayed.
    for (route, body) in [
        (
            "preview",
            json!({ "version": 0, "shot": { "scene": "board", "params": {} } }),
        ),
        ("take", json!({ "version": 1 })),
        ("auto/on", json!({ "version": 2 })),
    ] {
        let res = app
            .post_with_token(&studio(contest, route), &body, admin)
            .await;
        assert_eq!(res.status, 200, "{route} {}", res.text);
    }
    later(app, 30).await;
    let mut reads = BTreeMap::new();
    read_all(app, viewers, contest, slate, &keys, &mut reads).await;
    let verdict = chrono::Utc::now().timestamp_millis() - 2_000;
    let story = json!({
        "id": format!("first-solve:{team}:C"),
        "shot": { "scene": "team", "params": { "team": team } },
        "reason": { "key": "first-solve", "team": team, "problem": "C" },
        "stakes": "high",
        "expires_at_seconds": 14_400,
        "verdict_at_ms": verdict,
    });
    let res = send(
        app,
        "POST",
        &studio(contest, "suggestions"),
        &keys["director"],
        &post(json!([story])),
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);

    read_all(app, viewers, contest, slate, &keys, &mut reads).await;
    // The replay readied, where one is offered: its token is given then.
    let show = app.get_with_token(&studio(contest, "show"), admin).await;
    if show.body.get("replay_offer").is_some() {
        let res = app
            .post_with_token(
                &studio(contest, "preview"),
                &json!({ "version": show.body["version"], "shot": { "scene": "replay",
                    "params": { "team": team, "verdict_at_ms": verdict } } }),
                admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        read_all(app, viewers, contest, slate, &keys, &mut reads).await;
    }
    reads
        .iter()
        .map(|(route, answers)| (route.clone(), differences(answers)))
        .collect()
}

/// The recording as the file keeps it, a viewer to a line.
fn written(
    before: &BTreeMap<String, BTreeMap<&'static str, Value>>,
    running: &BTreeMap<String, BTreeMap<&'static str, Value>>,
) -> String {
    let phase = |name: &str, viewers: &BTreeMap<&str, Value>| {
        let lines: Vec<String> = viewers
            .iter()
            .map(|(viewer, less)| format!("      \"{viewer}\": {less}"))
            .collect();
        format!("    \"{name}\": {{\n{}\n    }}", lines.join(",\n"))
    };
    let routes: Vec<String> = before
        .iter()
        .map(|(route, before)| {
            let running = &running[route];
            let phases = if before == running {
                phase("always", before)
            } else {
                format!(
                    "{},\n{}",
                    phase("before", before),
                    phase("running", running)
                )
            };
            format!("  \"{route}\": {{\n{phases}\n  }}")
        })
        .collect();
    format!("{{\n{}\n}}\n", routes.join(",\n"))
}

#[tokio::test(flavor = "multi_thread")]
async fn each_viewer_is_served_what_the_browser_checks_mock_says() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let staff = app
        .create_user_with_role("viewers_admin", "pass1234", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("viewers_team", "pass1234")
        .await;
    let team = app
        .get_with_token("/api/v1/auth/me", &contestant)
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    let viewers = Viewers {
        staff,
        contestant,
        team,
    };
    let before = record(&app, &viewers, "1 hour", "5 hours").await;
    let running = record(&app, &viewers, "-1 hour", "4 hours").await;
    let recorded = written(&before, &running);

    let file = repo_root().join(FILE);
    if std::env::var_os(WRITE_ENV).is_some() {
        std::fs::write(&file, &recorded).unwrap();
    }
    let kept = std::fs::read_to_string(&file).unwrap_or_default();
    assert!(
        kept == recorded,
        "{FILE} is out of date: run this test with {WRITE_ENV}=1 and commit it.\n{recorded}"
    );
}
