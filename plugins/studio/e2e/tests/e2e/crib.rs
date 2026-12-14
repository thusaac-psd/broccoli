//! The MC's crib: each team's pronunciation, each problem's title and the
//! desk's notes. Staff read it all; a desk key reads it, the notes and
//! titles only from the start; an overlay key reads only what the public
//! does; a team or a spectator reads none of it.

use serde_json::{Value, json};

use crate::common::E2eTestApp;

struct Setup {
    app: E2eTestApp,
    admin: String,
    contestant: String,
    contest: i32,
    problem: i32,
    desk: String,
    overlay: String,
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
    let make_key = async |label: &str, scope: &str| {
        let res = app
            .post_with_token(
                &format!("/api/v1/contests/{contest}/broadcast-keys"),
                &json!({ "label": label, "scope": scope }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
        res.body["key"].as_str().unwrap().to_string()
    };
    let desk = make_key("MC", "desk").await;
    let overlay = make_key("OBS", "overlay").await;
    let res = app
        .put_with_token(
            &route(contest, &format!("problems/{problem}/note")),
            &json!({ "idea": "Euler path on a multigraph", "note": "Count odd degrees." }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    Setup {
        app,
        admin,
        contestant,
        contest,
        problem,
        desk,
        overlay,
    }
}

fn route(contest: i32, rest: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/{rest}")
}

async fn keyed_crib(s: &Setup, key: &str) -> Value {
    let res = s
        .app
        .client
        .get(format!("{}{}", s.app.base_url, route(s.contest, "crib")))
        .header("X-Broadcast-Key", key)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    res.json().await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_desk_key_reads_pronunciations_titles_and_the_notes_staff_write() {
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

    let crib = keyed_crib(&s, &s.desk).await;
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
    assert_eq!(keyed_crib(&s, &s.desk).await["problems"][0]["idea"], "");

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

    // A problem of another contest is refused (the host resolves the route's
    // problem in its contest), not saved where no one reads it.
    let stray = s.app.create_problem(&s.admin, "Elsewhere").await;
    let res = s
        .app
        .put_with_token(
            &route(s.contest, &format!("problems/{stray}/note")),
            &json!({ "idea": "lost", "note": "" }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 404, "{}", res.text);
    assert_eq!(res.body["code"], "NOT_FOUND", "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_overlay_key_reads_only_what_the_public_does() {
    let s = setup("2020-01-01T00:00:00Z").await;
    let crib = keyed_crib(&s, &s.overlay).await;
    assert_eq!(crib["teams"], json!([]), "{crib}");
    assert_eq!(crib["problems"][0]["label"], "A", "{crib}");
    assert_eq!(
        crib["problems"][0]["title"], "Bridges of Königsberg",
        "{crib}"
    );
    assert_eq!(crib["problems"][0]["idea"], "", "{crib}");
    assert_eq!(crib["problems"][0]["note"], "", "{crib}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_team_or_a_spectator_never_reads_the_crib_or_writes_a_note() {
    let s = setup("2020-01-01T00:00:00Z").await;
    let res = s
        .app
        .get_with_token(&route(s.contest, "crib"), &s.contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    // A signed-in spectator of the public contest, registered in nothing.
    let spectator = s
        .app
        .create_authenticated_user("crib_viewer", "pass1234")
        .await;
    let res = s
        .app
        .get_with_token(&route(s.contest, "crib"), &spectator)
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
async fn before_the_start_no_key_reads_a_problems_title_or_notes() {
    let s = setup("2099-01-01T00:00:00Z").await;
    for key in [&s.desk, &s.overlay] {
        let crib = keyed_crib(&s, key).await;
        assert_eq!(crib["problems"][0]["label"], "A", "{crib}");
        assert!(crib["problems"][0].get("title").is_none(), "{crib}");
        assert_eq!(crib["problems"][0]["idea"], "", "{crib}");
        assert_eq!(crib["problems"][0]["note"], "", "{crib}");
    }
    // The desk can rehearse names before the start.
    let crib = keyed_crib(&s, &s.desk).await;
    assert_eq!(crib["teams"][0]["pronunciation"], "Lǚ Bù", "{crib}");
    let res = s
        .app
        .get_with_token(&route(s.contest, "crib"), &s.admin)
        .await;
    assert_eq!(res.body["problems"][0]["title"], "Bridges of Königsberg");
    assert_eq!(
        res.body["problems"][0]["idea"],
        "Euler path on a multigraph"
    );
}
