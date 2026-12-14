//! The MC's crib: each team's pronunciation, each problem's title and the
//! desk's notes, read with a broadcast key or by staff, and never by a team.

use serde_json::{Value, json};

use crate::common::E2eTestApp;

struct Setup {
    app: E2eTestApp,
    admin: String,
    contestant: String,
    contest: i32,
    problem: i32,
    key: String,
}

/// A contest of `start_time` with one problem, a team with a pronunciation,
/// and a broadcast key.
async fn setup(start_time: &str) -> Setup {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("crib_admin", "pass1234", "admin")
        .await;
    let contestant = app.create_authenticated_user("crib_team", "pass1234").await;
    let res = app
        .post_with_token(
            "/api/v1/contests",
            &json!({
                "title": "Finals",
                "description": "The finals.",
                "activate_time": "2020-01-01T00:00:00Z",
                "start_time": start_time,
                "end_time": "2099-12-31T00:00:00Z",
                "is_public": true,
                "submissions_visible": false,
                "contest_type": "ioi",
            }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let contest = res.id();
    let problem = app.create_problem(&admin, "Bridges of Königsberg").await;
    app.add_problem_to_contest(contest, problem, &admin).await;
    app.register_for_contest(contest, &contestant).await;
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest}/participants/seats"),
            &json!({ "seats": [{
                "username": "crib_team",
                "members": ["吕布"],
                "pronunciation": "Lǚ Bù",
            }] }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest}/broadcast-keys"),
            &json!({ "label": "MC" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let key = res.body["key"].as_str().unwrap().to_string();
    Setup {
        app,
        admin,
        contestant,
        contest,
        problem,
        key,
    }
}

fn route(contest: i32, rest: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/{rest}")
}

async fn keyed_crib(s: &Setup) -> Value {
    let res = s
        .app
        .client
        .get(format!("{}{}", s.app.base_url, route(s.contest, "crib")))
        .header("X-Broadcast-Key", &s.key)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    res.json().await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_key_reads_pronunciations_titles_and_the_notes_staff_write() {
    let s = setup("2020-01-01T00:00:00Z").await;
    let note = route(s.contest, &format!("problems/{}/note", s.problem));
    let res = s
        .app
        .put_with_token(
            &note,
            &json!({ "idea": "  Euler path on a multigraph ", "note": "Count odd degrees." }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["idea"], "Euler path on a multigraph");

    let crib = keyed_crib(&s).await;
    assert_eq!(crib["teams"].as_array().unwrap().len(), 1, "{crib}");
    assert_eq!(crib["teams"][0]["pronunciation"], "Lǚ Bù", "{crib}");
    assert_eq!(crib["problems"][0]["label"], "A", "{crib}");
    assert_eq!(
        crib["problems"][0]["title"], "Bridges of Königsberg",
        "{crib}"
    );
    assert_eq!(crib["problems"][0]["idea"], "Euler path on a multigraph");
    assert_eq!(crib["problems"][0]["note"], "Count odd degrees.");

    // Empty notes clear them.
    let res = s
        .app
        .put_with_token(&note, &json!({ "idea": "", "note": " " }), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(keyed_crib(&s).await["problems"][0]["idea"], "");

    let res = s
        .app
        .put_with_token(
            &note,
            &json!({ "idea": "x".repeat(201), "note": "" }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "studio.NOTE_TOO_LONG", "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_team_never_reads_the_crib_or_writes_a_note() {
    let s = setup("2020-01-01T00:00:00Z").await;
    let res = s
        .app
        .get_with_token(&route(s.contest, "crib"), &s.contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = s.app.get_without_token(&route(s.contest, "crib")).await;
    assert_ne!(res.status, 200, "{}", res.text);
    let res = s
        .app
        .put_with_token(
            &route(s.contest, &format!("problems/{}/note", s.problem)),
            &json!({ "idea": "leak", "note": "" }),
            &s.contestant,
        )
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn before_the_start_the_key_reads_no_problem_title() {
    let s = setup("2099-01-01T00:00:00Z").await;
    let crib = keyed_crib(&s).await;
    assert_eq!(crib["problems"][0]["label"], "A", "{crib}");
    assert!(crib["problems"][0].get("title").is_none(), "{crib}");
    let res = s
        .app
        .get_with_token(&route(s.contest, "crib"), &s.admin)
        .await;
    assert_eq!(res.body["problems"][0]["title"], "Bridges of Königsberg");
}
