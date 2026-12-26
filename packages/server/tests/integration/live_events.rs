//! A contest page's live stream (`handlers::live`, `services::live_events`).

use std::time::Duration;

use serde_json::{Value, json};

use server::services::live_events::{Audience, LiveEvent};

use crate::common::{TestApp, routes};

const LIVE_UPDATES: &str = "/api/v1/admin/settings/live-updates";

fn events_path(contest_id: i32) -> String {
    format!("/api/v1/contests/{contest_id}/events")
}

fn tab_path(contests: &[i32]) -> String {
    let joined: Vec<String> = contests.iter().map(i32::to_string).collect();
    format!("/api/v1/events?contests={}", joined.join(","))
}

/// One event of a stream.
#[derive(Debug)]
struct Frame {
    event: String,
    id: Option<String>,
    data: Value,
}

/// An open stream, read frame by frame.
struct Stream {
    response: reqwest::Response,
    buffer: Vec<u8>,
}

impl Stream {
    async fn open(app: &TestApp, contest_id: i32, token: &str, last: Option<&str>) -> Self {
        let mut request = app
            .client
            .get(app.url(&events_path(contest_id)))
            .bearer_auth(token)
            .header("Accept", "text/event-stream");
        if let Some(last) = last {
            request = request.header("Last-Event-ID", last);
        }
        Self::from(request).await
    }

    /// A tab's one stream (`GET /events`), joining `contests`.
    async fn tab(app: &TestApp, contests: &[i32], token: &str, last: Option<&str>) -> Self {
        let mut request = app
            .client
            .get(app.url(&tab_path(contests)))
            .bearer_auth(token)
            .header("Accept", "text/event-stream");
        if let Some(last) = last {
            request = request.header("Last-Event-ID", last);
        }
        Self::from(request).await
    }

    /// The stream a broadcast key opens, with no token beside it.
    async fn open_with_key(app: &TestApp, contest_id: i32, key: &str) -> Self {
        let request = app
            .client
            .get(app.url(&events_path(contest_id)))
            .header("X-Broadcast-Key", key)
            .header("Accept", "text/event-stream");
        Self::from(request).await
    }

    async fn from(request: reqwest::RequestBuilder) -> Self {
        let response = request.send().await.expect("the stream opens");
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        assert_eq!(response.headers()["x-accel-buffering"], "no");
        Self {
            response,
            buffer: Vec::new(),
        }
    }

    /// The next event, skipping heartbeat comments; `None` once it ended.
    async fn next(&mut self) -> Option<Frame> {
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                if let Some(end) = self.buffer.windows(2).position(|b| b == b"\n\n") {
                    let raw: Vec<u8> = self.buffer.drain(..end + 2).collect();
                    let raw = String::from_utf8(raw).unwrap();
                    let (mut event, mut id, mut data) = (None, None, None);
                    for line in raw.lines() {
                        if let Some(v) = line.strip_prefix("event: ") {
                            event = Some(v.to_string());
                        } else if let Some(v) = line.strip_prefix("id: ") {
                            id = Some(v.to_string());
                        } else if let Some(v) = line.strip_prefix("data: ") {
                            data = Some(serde_json::from_str(v).unwrap());
                        }
                    }
                    let Some(event) = event else { continue };
                    return Some(Frame {
                        event,
                        id,
                        data: data.unwrap_or(Value::Null),
                    });
                }
                match self.response.chunk().await.unwrap() {
                    Some(chunk) => self.buffer.extend(chunk),
                    None => return None,
                }
            }
        })
        .await
        .expect("the next event arrives promptly")
    }

    async fn expect(&mut self, event: &str) -> Frame {
        let frame = self.next().await.expect("the stream is open");
        assert_eq!(frame.event, event, "{frame:?}");
        frame
    }
}

struct Contest {
    app: TestApp,
    admin: String,
    alice: String,
    bob: String,
    id: i32,
}

/// A running public contest with two contestants, live updates on.
async fn live_contest() -> Contest {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let alice = app
        .create_user_with_role("alice", "pass1234", "contestant")
        .await;
    let bob = app
        .create_user_with_role("bob", "pass1234", "contestant")
        .await;
    let id = app.create_contest(&admin, "Live", true, false).await;
    app.register_for_contest(id, &alice).await;
    app.register_for_contest(id, &bob).await;
    switch(&app, &admin, true).await;
    app.state.live.serving().await;
    Contest {
        app,
        admin,
        alice,
        bob,
        id,
    }
}

async fn switch(app: &TestApp, admin: &str, on: bool) {
    let res = app
        .put_with_token(LIVE_UPDATES, &json!({ "on": on }), admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["on"], on);
}

async fn announce(c: &Contest, content: &str) {
    let res = c
        .app
        .post_with_token(
            &routes::contest_clarifications(c.id),
            &json!({ "content": content, "clarification_type": "announcement" }),
            &c.admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
}

#[tokio::test]
async fn a_fresh_install_serves_live_updates_and_opening_registration_keeps_them() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let status = app.get_with_token(LIVE_UPDATES, &admin).await;
    assert_eq!(status.status, 200, "{}", status.text);
    assert_eq!(status.body["on"], true);

    // The first setting written is registration's: live updates stay on.
    let res = app
        .put_with_token(
            "/api/v1/admin/settings/registration",
            &json!({ "open": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        app.get_with_token(LIVE_UPDATES, &admin).await.body["on"],
        true
    );

    app.state.live.serving().await;
    let id = app.create_contest(&admin, "On", true, false).await;
    let mut stream = Stream::open(&app, id, &admin, None).await;
    stream.expect("ready").await;
}

#[tokio::test]
async fn while_live_updates_are_off_a_page_is_told_to_poll() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let id = app.create_contest(&admin, "Off", true, false).await;

    let res = app
        .put_with_token(LIVE_UPDATES, &json!({ "on": false }), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let status = app.get_with_token(LIVE_UPDATES, &admin).await;
    assert_eq!(status.body["on"], false);
    let res = app
        .client
        .get(app.url(&events_path(id)))
        .bearer_auth(&admin)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 503);
    assert_eq!(res.headers()["retry-after"], "600");
    let body: Value = res.json().await.unwrap();
    assert_eq!(body["code"], "LIVE_UPDATES_OFF");
}

#[tokio::test]
async fn only_a_system_admin_turns_live_updates_on() {
    let app = TestApp::spawn().await;
    let alice = app
        .create_user_with_role("alice", "pass1234", "contestant")
        .await;
    let res = app
        .put_with_token(LIVE_UPDATES, &json!({ "on": true }), &alice)
        .await;
    assert_eq!(res.status, 403);
    assert_eq!(app.get_with_token(LIVE_UPDATES, &alice).await.status, 403);
}

#[tokio::test]
async fn every_contestant_hears_a_public_change_and_only_its_parties_a_private_one() {
    let c = live_contest().await;
    let mut alice = Stream::open(&c.app, c.id, &c.alice, None).await;
    let mut bob = Stream::open(&c.app, c.id, &c.bob, None).await;
    let mut staff = Stream::open(&c.app, c.id, &c.admin, None).await;
    for stream in [&mut alice, &mut bob, &mut staff] {
        let ready = stream.expect("ready").await;
        assert_eq!(ready.data["reset"], true);
    }

    // Bob's private question: Bob and the staff hear of it.
    let asked = c
        .app
        .post_with_token(
            &routes::contest_clarifications(c.id),
            &json!({ "content": "Is n at most 10?", "clarification_type": "question" }),
            &c.bob,
        )
        .await;
    assert_eq!(asked.status, 201, "{}", asked.text);
    let heard_by_bob = bob.expect("change").await;
    assert_eq!(
        heard_by_bob.data,
        json!({ "topic": "clarifications", "contest": c.id })
    );
    let heard_by_staff = staff.expect("change").await;
    assert_eq!(heard_by_staff.data["topic"], "clarifications");

    // An announcement: everyone hears it, and the first thing Alice hears is
    // the announcement, not Bob's question.
    announce(&c, "Problem B is fixed").await;
    let announced = bob.expect("change").await;
    let first_for_alice = alice.expect("change").await;
    assert_eq!(first_for_alice.id, announced.id);
    assert_ne!(first_for_alice.id, heard_by_bob.id);
}

async fn ask(c: &Contest, token: &str) -> i64 {
    let asked = c
        .app
        .post_with_token(
            &routes::contest_clarifications(c.id),
            &json!({ "content": "Is n at most 10?", "clarification_type": "question" }),
            token,
        )
        .await;
    assert_eq!(asked.status, 201, "{}", asked.text);
    asked.body["id"].as_i64().unwrap()
}

#[tokio::test]
async fn one_answer_to_several_questions_is_heard_by_every_contestant() {
    let c = live_contest().await;
    let question = ask(&c, &c.bob).await;
    let mut alice = Stream::open(&c.app, c.id, &c.alice, None).await;
    let mut bob = Stream::open(&c.app, c.id, &c.bob, None).await;
    alice.expect("ready").await;
    bob.expect("ready").await;

    let res = c
        .app
        .post_with_token(
            &format!("{}/answer", routes::contest_clarifications(c.id)),
            &json!({ "clarification_ids": [question], "content": "Yes", "publish": true }),
            &c.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(bob.expect("change").await.data["topic"], "clarifications");
    assert_eq!(alice.expect("change").await.data["topic"], "clarifications");
}

#[tokio::test]
async fn a_judge_claiming_a_question_is_heard_by_the_other_judges() {
    let c = live_contest().await;
    let question = ask(&c, &c.bob).await;
    let mut staff = Stream::open(&c.app, c.id, &c.admin, None).await;
    staff.expect("ready").await;

    let res = c
        .app
        .post_with_token(
            &format!("{}/{question}/claim", routes::contest_clarifications(c.id)),
            &json!({ "claimed": true }),
            &c.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(staff.expect("change").await.data["topic"], "clarifications");
}

#[tokio::test]
async fn a_reconnecting_page_is_replayed_what_it_missed() {
    let c = live_contest().await;
    let mut alice = Stream::open(&c.app, c.id, &c.alice, None).await;
    alice.expect("ready").await;
    announce(&c, "First").await;
    let first = alice.expect("change").await.id.expect("a change has an id");
    drop(alice);

    let mut staff = Stream::open(&c.app, c.id, &c.admin, Some(&first)).await;
    assert_eq!(staff.expect("ready").await.data["reset"], false);
    announce(&c, "Second").await;
    let second = staff.expect("change").await.id;

    let mut back = Stream::open(&c.app, c.id, &c.alice, Some(&first)).await;
    assert_eq!(back.expect("ready").await.data["reset"], false);
    let replayed = back.expect("change").await;
    assert_eq!(replayed.id, second);
    assert_eq!(replayed.data["topic"], "clarifications");
}

#[tokio::test]
async fn a_page_naming_an_event_the_stream_does_not_hold_reads_everything_again() {
    let c = live_contest().await;
    // Nothing published yet: the id names nothing the stream held.
    let mut early = Stream::open(&c.app, c.id, &c.alice, Some("1-0")).await;
    assert_eq!(early.expect("ready").await.data["reset"], true);
    announce(&c, "Kept").await;
    early.expect("change").await;
    // Past the stream's end, as after Redis came back empty.
    let mut ahead = Stream::open(&c.app, c.id, &c.alice, Some("99999999999999-0")).await;
    assert_eq!(ahead.expect("ready").await.data["reset"], true);
    // The id it named is forgotten: what is published next is heard.
    announce(&c, "After").await;
    ahead.expect("change").await;
}

#[tokio::test]
async fn a_page_that_heard_nothing_reconnects_from_where_its_stream_opened() {
    let c = live_contest().await;
    announce(&c, "Before").await;
    let mut first = Stream::open(&c.app, c.id, &c.alice, None).await;
    let ready = first.expect("ready").await;
    assert_eq!(ready.data["reset"], true);
    let opened_at = ready.id.expect("ready names where the stream stands");
    drop(first);

    let mut back = Stream::open(&c.app, c.id, &c.alice, Some(&opened_at)).await;
    let ready = back.expect("ready").await;
    assert_eq!(ready.data["reset"], false);
    assert_eq!(ready.id.as_deref(), Some(opened_at.as_str()));
}

#[tokio::test]
async fn turning_live_updates_off_and_straight_back_on_serves_again() {
    let c = live_contest().await;
    switch(&c.app, &c.admin, false).await;
    switch(&c.app, &c.admin, true).await;
    tokio::time::timeout(Duration::from_secs(30), c.app.state.live.serving())
        .await
        .expect("the server serves live updates again");
    let mut alice = Stream::open(&c.app, c.id, &c.alice, None).await;
    alice.expect("ready").await;
    announce(&c, "Back").await;
    alice.expect("change").await;
}

#[tokio::test]
async fn a_change_to_the_contest_is_heard_by_its_pages() {
    let c = live_contest().await;
    let mut alice = Stream::open(&c.app, c.id, &c.alice, None).await;
    alice.expect("ready").await;
    let res = c
        .app
        .patch_with_token(
            &routes::contest(c.id),
            &json!({ "title": "Renamed" }),
            &c.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(alice.expect("change").await.data["topic"], "contest");
}

#[tokio::test]
async fn a_pause_and_a_resume_are_heard_by_the_contests_pages() {
    let c = live_contest().await;
    let mut alice = Stream::open(&c.app, c.id, &c.alice, None).await;
    alice.expect("ready").await;
    for action in ["pause", "resume"] {
        let res = c
            .app
            .post_with_token(
                &format!("{}/{}/{action}", routes::CONTESTS, c.id),
                &json!({}),
                &c.admin,
            )
            .await;
        assert_eq!(res.status, 200, "{action}: {}", res.text);
        assert_eq!(
            alice.expect("change").await.data["topic"],
            "contest",
            "{action} moves the contest's end and phase on every open page"
        );
    }
}

#[tokio::test]
async fn turning_live_updates_off_ends_every_stream() {
    let c = live_contest().await;
    let mut alice = Stream::open(&c.app, c.id, &c.alice, None).await;
    alice.expect("ready").await;
    switch(&c.app, &c.admin, false).await;
    alice.expect("off").await;
    assert!(alice.next().await.is_none());
}

#[tokio::test]
async fn a_contest_the_viewer_may_not_see_has_no_stream() {
    let c = live_contest().await;
    let private = c
        .app
        .create_contest(&c.admin, "Private", false, false)
        .await;
    let res = c
        .app
        .client
        .get(c.app.url(&events_path(private)))
        .bearer_auth(&c.alice)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 404);
    let res = c
        .app
        .client
        .get(c.app.url(&events_path(c.id)))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 401);
}

async fn make_key(c: &Contest, contest_id: i32) -> (i64, String) {
    let res = c
        .app
        .post_with_token(
            &format!("{}/broadcast-keys", routes::contest(contest_id)),
            &json!({ "label": "OBS" }),
            &c.admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    (
        res.body["broadcast_key"]["id"].as_i64().unwrap(),
        res.body["key"].as_str().unwrap().to_string(),
    )
}

#[tokio::test]
async fn a_broadcast_key_hears_what_the_whole_contest_hears_and_nothing_private() {
    let c = live_contest().await;
    let (_, key) = make_key(&c, c.id).await;
    let mut air = Stream::open_with_key(&c.app, c.id, &key).await;
    let mut alice = Stream::open(&c.app, c.id, &c.alice, None).await;
    air.expect("ready").await;
    alice.expect("ready").await;

    // Bob's question is heard by Bob and the judges, never on air.
    ask(&c, &c.bob).await;
    // A public change after it: the key hears this one, and only this one.
    announce(&c, "Problem B is fixed").await;
    assert_eq!(alice.expect("change").await.data["topic"], "clarifications");
    let frame = air.expect("change").await;
    assert_eq!(frame.data["topic"], "clarifications");
    assert!(frame.data.get("subject").is_none(), "{frame:?}");

    let res = c
        .app
        .patch_with_token(
            &routes::contest(c.id),
            &json!({ "title": "Finals" }),
            &c.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(air.expect("change").await.data["topic"], "contest");
}

#[tokio::test]
async fn a_broadcast_key_opens_only_its_own_contests_stream() {
    let c = live_contest().await;
    let other = c.app.create_contest(&c.admin, "Other", true, false).await;
    let (_, key) = make_key(&c, other).await;
    let res = c
        .app
        .client
        .get(c.app.url(&events_path(c.id)))
        .header("X-Broadcast-Key", &key)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 404);
    let res = c
        .app
        .client
        .get(c.app.url(&events_path(c.id)))
        .header("X-Broadcast-Key", "bk_not-a-key")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 401);
    let body: Value = res.json().await.unwrap();
    assert_eq!(body["code"], "BROADCAST_KEY_INVALID", "{body}");
}

#[tokio::test]
async fn revoking_a_broadcast_key_ends_its_stream() {
    let c = live_contest().await;
    let (id, key) = make_key(&c, c.id).await;
    let mut air = Stream::open_with_key(&c.app, c.id, &key).await;
    air.expect("ready").await;
    let res = c
        .app
        .post_with_token(
            &format!("{}/broadcast-keys/{id}/revoke", routes::contest(c.id)),
            &json!({}),
            &c.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    air.expect("reauth").await;
    assert!(air.next().await.is_none());
    let res = c
        .app
        .client
        .get(c.app.url(&events_path(c.id)))
        .header("X-Broadcast-Key", &key)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 401);
}

async fn user_id(app: &TestApp, token: &str) -> i32 {
    let me = app.get_with_token(routes::ME, token).await;
    assert_eq!(me.status, 200, "{}", me.text);
    me.body["id"].as_i64().expect("me has an id") as i32
}

/// A site event to the viewers holding `permission`, as a host write path
/// or a plugin publishes it.
fn site_event(topic: &str, permission: &str) -> LiveEvent {
    LiveEvent {
        topic: topic.into(),
        contest_id: None,
        audience: Audience::Permission {
            permission: permission.into(),
        },
        subject: None,
    }
}

#[tokio::test]
async fn a_tab_hears_the_site_and_the_contests_it_joined_on_one_stream() {
    let c = live_contest().await;
    let other = c.app.create_contest(&c.admin, "Other", true, false).await;
    c.app.register_for_contest(other, &c.alice).await;
    let mut alice = Stream::tab(&c.app, &[c.id], &c.alice, None).await;
    let ready = alice.expect("ready").await;
    assert_eq!(ready.data, json!({ "reset": true, "contests": [c.id] }));

    // A contest it did not join is not heard; the one it joined is, named.
    c.app.state.live.contest_changed(other);
    announce(&c, "Joined").await;
    let heard = alice.expect("change").await;
    assert_eq!(
        heard.data,
        json!({ "topic": "clarifications", "contest": c.id })
    );

    // Its own submission outside any contest is a site event, to it alone.
    let alice_id = user_id(&c.app, &c.alice).await;
    let bob_id = user_id(&c.app, &c.bob).await;
    c.app.state.live.submission_changed(None, bob_id, 41);
    c.app.state.live.submission_changed(None, alice_id, 42);
    let own = alice.expect("change").await;
    assert_eq!(own.data, json!({ "topic": "submission", "subject": 42 }));

    // Reconnecting with the other contest joined replays from the one id
    // space every channel shares: nothing missed, nothing of another's.
    drop(alice);
    let mut moved = Stream::tab(&c.app, &[other], &c.alice, own.id.as_deref()).await;
    let ready = moved.expect("ready").await;
    assert_eq!(ready.data, json!({ "reset": false, "contests": [other] }));
    c.app.state.live.contest_changed(other);
    let heard = moved.expect("change").await;
    assert_eq!(heard.data, json!({ "topic": "contest", "contest": other }));
}

#[tokio::test]
async fn a_site_event_reaches_only_the_viewers_holding_its_permission() {
    let c = live_contest().await;
    // Something in the stream, so a reconnect from where it opened replays.
    announce(&c, "Before").await;
    let mut admin = Stream::tab(&c.app, &[], &c.admin, None).await;
    let mut alice = Stream::tab(&c.app, &[c.id], &c.alice, None).await;
    admin.expect("ready").await;
    let opened_at = alice.expect("ready").await.id;

    c.app.state.live.publish(site_event(
        "dlq",
        broccoli_server_sdk::permissions::SYSTEM_ADMIN,
    ));
    // A marker every contestant hears: Alice hears it first, so she heard
    // nothing of the admins' event before it.
    announce(&c, "Marker").await;
    assert_eq!(admin.expect("change").await.data, json!({ "topic": "dlq" }));
    assert_eq!(alice.expect("change").await.data["topic"], "clarifications");

    // Nor is it replayed to her.
    let mut back = Stream::tab(&c.app, &[c.id], &c.alice, opened_at.as_deref()).await;
    assert_eq!(back.expect("ready").await.data["reset"], false);
    assert_eq!(back.expect("change").await.data["topic"], "clarifications");
}

#[tokio::test]
async fn a_tab_joins_only_the_contests_its_viewer_may_read() {
    let c = live_contest().await;
    let private = c
        .app
        .create_contest(&c.admin, "Private", false, false)
        .await;
    let mut alice = Stream::tab(&c.app, &[private, c.id], &c.alice, None).await;
    let ready = alice.expect("ready").await;
    assert_eq!(ready.data["contests"], json!([c.id]));
    c.app.state.live.contest_changed(private);
    c.app.state.live.contest_changed(c.id);
    assert_eq!(alice.expect("change").await.data["contest"], c.id);

    let mut admin = Stream::tab(&c.app, &[private], &c.admin, None).await;
    assert_eq!(
        admin.expect("ready").await.data["contests"],
        json!([private])
    );
}

#[tokio::test]
async fn a_tab_stream_needs_a_session_and_few_contests() {
    let c = live_contest().await;
    let res = c
        .app
        .client
        .get(c.app.url(&tab_path(&[c.id])))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 401);
    let body: Value = res.json().await.unwrap();
    assert_eq!(body["code"], "TOKEN_MISSING");

    for path in [
        tab_path(&[1, 2, 3, 4, 5]),
        "/api/v1/events?contests=x".to_string(),
    ] {
        let res = c
            .app
            .client
            .get(c.app.url(&path))
            .bearer_auth(&c.alice)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 400, "{path}");
    }

    switch(&c.app, &c.admin, false).await;
    let res = c
        .app
        .client
        .get(c.app.url(&tab_path(&[])))
        .bearer_auth(&c.alice)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 503);
}

#[tokio::test]
async fn a_broadcast_key_opens_no_tab_stream() {
    let c = live_contest().await;
    let (_, key) = make_key(&c, c.id).await;
    let res = c
        .app
        .client
        .get(c.app.url(&tab_path(&[c.id])))
        .header("X-Broadcast-Key", key)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 401);
}

#[tokio::test]
async fn only_viewers_who_read_every_submission_hear_the_contests_submissions() {
    let c = live_contest().await;
    let problem_id = c.app.create_problem(&c.admin, "Live problem").await;
    c.app
        .add_problem_to_contest(c.id, problem_id, &c.admin)
        .await;
    let mut admin = Stream::tab(&c.app, &[c.id], &c.admin, None).await;
    let mut alice = Stream::tab(&c.app, &[c.id], &c.alice, None).await;
    admin.expect("ready").await;
    alice.expect("ready").await;

    // Bob submits: the staff list hears of the new row, a contestant not.
    let res = c
        .app
        .post_with_token(
            &routes::contest_problem_submissions(c.id, problem_id),
            &json!({
                "files": [{"filename": "main.cpp", "content": "int main() {}"}],
                "language": "cpp",
            }),
            &c.bob,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    // In the contest, and on the site, where the list of every submission
    // shows it: in either order.
    let mut heard = vec![
        admin.expect("change").await.data,
        admin.expect("change").await.data,
    ];
    heard.sort_by_key(Value::to_string);
    assert_eq!(
        heard,
        [
            json!({ "topic": "submissions", "contest": c.id }),
            json!({ "topic": "submissions" }),
        ]
    );

    // A marker every contestant hears: Alice hears it first, so she heard
    // nothing of the staff's event before it.
    announce(&c, "Marker").await;
    assert_eq!(alice.expect("change").await.data["topic"], "clarifications");
}

/// A site event every signed-in viewer hears, after which a stream has
/// heard everything sent before it.
fn site_marker() -> LiveEvent {
    LiveEvent {
        topic: "marker".into(),
        contest_id: None,
        audience: Audience::Contest,
        subject: None,
    }
}

/// The topics `stream` hears until it has heard each of `wanted`. A change
/// to a topic sent in the last `live_events::COALESCE` goes out when that gap
/// ends, so a marker published right after the move can overtake it: wait
/// for the topics themselves.
async fn heard_until_all(stream: &mut Stream, wanted: &[&str]) -> Vec<String> {
    let mut topics: Vec<String> = Vec::new();
    while !wanted.iter().all(|w| topics.iter().any(|t| t == w)) {
        let frame = stream.expect("change").await;
        topics.push(frame.data["topic"].as_str().unwrap().to_string());
    }
    topics
}

/// The topics `stream` hears up to the marker.
async fn heard_until_marker(stream: &mut Stream) -> Vec<String> {
    let mut topics = Vec::new();
    loop {
        let frame = stream.expect("change").await;
        let topic = frame.data["topic"].as_str().unwrap().to_string();
        if topic == "marker" {
            return topics;
        }
        topics.push(topic);
    }
}

#[tokio::test]
async fn a_submission_outside_any_contest_is_heard_on_the_site_by_who_reads_them_all() {
    let c = live_contest().await;
    let problem_id = c.app.create_problem(&c.admin, "Practice").await;
    let mut admin = Stream::tab(&c.app, &[], &c.admin, None).await;
    let mut alice = Stream::tab(&c.app, &[], &c.alice, None).await;
    admin.expect("ready").await;
    alice.expect("ready").await;

    let res = c
        .app
        .post_with_token(
            &format!("/api/v1/problems/{problem_id}/submissions"),
            &json!({
                "files": [{"filename": "main.cpp", "content": "int main() {}"}],
                "language": "cpp",
            }),
            &c.bob,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    assert_eq!(
        admin.expect("change").await.data,
        json!({ "topic": "submissions" })
    );
    c.app.state.live.publish(site_marker());
    assert_eq!(heard_until_marker(&mut alice).await, Vec::<String>::new());
}

#[tokio::test]
async fn the_dead_letter_queue_is_heard_by_whoever_manages_it_whichever_path_writes_it() {
    use common::{DlqEnvelope, DlqErrorCode, DlqMessageType};
    use server::dlq::DlqService;

    let c = live_contest().await;
    c.app.state.live.hearing_database().await;
    let mut admin = Stream::tab(&c.app, &[], &c.admin, None).await;
    let mut alice = Stream::tab(&c.app, &[c.id], &c.alice, None).await;
    admin.expect("ready").await;
    alice.expect("ready").await;

    // Written by the queue's consumer, which holds no live events: the
    // table's trigger tells, as the write commits.
    let letter = DlqService::new(&c.app.db)
        .send_to_dlq(&DlqEnvelope {
            message_id: "live-letter".into(),
            message_type: DlqMessageType::OperationTask,
            submission_id: None,
            payload: json!({}),
            error_code: DlqErrorCode::DeserializationError,
            error_message: "bad frame".into(),
            retry_history: vec![],
        })
        .await
        .expect("dead letter stored");
    assert_eq!(admin.expect("change").await.data, json!({ "topic": "dlq" }));

    // An operator resolving it is heard too.
    let res = c
        .app
        .delete_with_token(&format!("/api/v1/dlq/{}", letter.id), &c.admin)
        .await;
    assert!(res.status < 300, "{} {}", res.status, res.text);
    assert_eq!(admin.expect("change").await.data, json!({ "topic": "dlq" }));

    // A statement that changes no row says nothing, and a contestant never
    // hears the queue.
    use sea_orm::ConnectionTrait;
    c.app
        .db
        .execute_unprepared("UPDATE dead_letter_message SET resolved = TRUE WHERE id < 0")
        .await
        .unwrap();
    c.app.state.live.publish(site_marker());
    assert_eq!(heard_until_marker(&mut admin).await, Vec::<String>::new());
    assert_eq!(heard_until_marker(&mut alice).await, Vec::<String>::new());
}

#[tokio::test]
async fn a_burst_of_dead_letters_written_at_once_is_one_event_to_the_page() {
    use common::{DlqEnvelope, DlqErrorCode, DlqMessageType};
    use sea_orm::ConnectionTrait;
    use server::dlq::DlqService;

    let c = live_contest().await;
    c.app.state.live.hearing_database().await;
    let mut admin = Stream::tab(&c.app, &[], &c.admin, None).await;
    admin.expect("ready").await;
    DlqService::new(&c.app.db)
        .send_to_dlq(&DlqEnvelope {
            message_id: "burst-0".into(),
            message_type: DlqMessageType::OperationTask,
            submission_id: None,
            payload: json!({}),
            error_code: DlqErrorCode::DeserializationError,
            error_message: "bad frame".into(),
            retry_history: vec![],
        })
        .await
        .expect("dead letter stored");
    assert_eq!(admin.expect("change").await.data, json!({ "topic": "dlq" }));

    // A queue failing at once writes many letters in one transaction, and
    // an operator resolves them all with one statement: each is one event.
    c.app
        .db
        .execute_unprepared(
            "INSERT INTO dead_letter_message \
               (message_id, direction, submission_id, payload, error_message, \
                error_code, retry_count, retry_history) \
             SELECT 'burst-' || g, direction, submission_id, payload, error_message, \
                    error_code, retry_count, retry_history \
             FROM dead_letter_message, generate_series(1, 500) AS g",
        )
        .await
        .unwrap();
    assert_eq!(admin.expect("change").await.data, json!({ "topic": "dlq" }));
    c.app
        .db
        .execute_unprepared("UPDATE dead_letter_message SET resolved = TRUE")
        .await
        .unwrap();
    assert_eq!(admin.expect("change").await.data, json!({ "topic": "dlq" }));
    c.app.state.live.publish(site_marker());
    assert_eq!(heard_until_marker(&mut admin).await, Vec::<String>::new());
}

#[tokio::test]
async fn only_the_dead_letter_queue_is_taken_from_the_database_channel() {
    use sea_orm::ConnectionTrait;

    let c = live_contest().await;
    c.app.state.live.hearing_database().await;
    let mut admin = Stream::tab(&c.app, &[], &c.admin, None).await;
    admin.expect("ready").await;
    // Any role may notify, a plugin's included: a host topic it names is
    // not sent.
    c.app
        .db
        .execute_unprepared("SELECT pg_notify('broccoli_live', 'submissions')")
        .await
        .unwrap();
    c.app
        .db
        .execute_unprepared("SELECT pg_notify('broccoli_live', 'dlq')")
        .await
        .unwrap();
    assert_eq!(admin.expect("change").await.data, json!({ "topic": "dlq" }));
    c.app.state.live.publish(site_marker());
    assert_eq!(heard_until_marker(&mut admin).await, Vec::<String>::new());
}

#[tokio::test]
async fn a_report_and_its_resolution_are_heard_by_whoever_watches_the_issues() {
    let c = live_contest().await;
    let mut admin = Stream::tab(&c.app, &[], &c.admin, None).await;
    let mut alice = Stream::tab(&c.app, &[c.id], &c.alice, None).await;
    admin.expect("ready").await;
    alice.expect("ready").await;

    let res = c
        .app
        .post_with_token(
            routes::TELEMETRY_ISSUES,
            &json!({"kind": "report", "summary": "My screen froze"}),
            &c.bob,
        )
        .await;
    assert_eq!(res.status, 204, "{}", res.text);
    assert_eq!(
        admin.expect("change").await.data,
        json!({ "topic": "ops.issues" })
    );

    let issues = c
        .app
        .get_with_token(routes::SYSTEM_CLIENT_ISSUES, &c.admin)
        .await;
    let id = issues.body["issues"][0]["id"].as_i64().unwrap();
    let res = c
        .app
        .post_with_token(
            &routes::system_client_issue_resolve(id),
            &json!({}),
            &c.admin,
        )
        .await;
    assert_eq!(res.status, 204, "{}", res.text);
    assert_eq!(
        admin.expect("change").await.data,
        json!({ "topic": "ops.issues" })
    );

    // The reporter and every other contestant hear none of it.
    c.app.state.live.publish(site_marker());
    assert_eq!(heard_until_marker(&mut alice).await, Vec::<String>::new());
}

#[tokio::test]
async fn a_plugin_change_is_heard_by_whoever_manages_plugins_and_what_it_judges_by_everyone() {
    let app = TestApp::spawn_with_plugins().await;
    let admin = app
        .create_user_with_role("plugins_admin", "pass1234", "admin")
        .await;
    let alice = app
        .create_user_with_role("plugins_alice", "pass1234", "contestant")
        .await;
    switch(&app, &admin, true).await;
    app.state.live.serving().await;
    let mut admin_tab = Stream::tab(&app, &[], &admin, None).await;
    let mut alice_tab = Stream::tab(&app, &[], &alice, None).await;
    admin_tab.expect("ready").await;
    alice_tab.expect("ready").await;

    let res = app
        .post_with_token(
            "/api/v1/admin/plugins/server-plugin/disable",
            &json!({}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    heard_until_all(&mut admin_tab, &["plugins", "registries"]).await;
    // Both went out together, so the contestant has heard whatever she
    // will by the marker.
    app.state.live.publish(site_marker());
    let alice_heard = heard_until_marker(&mut alice_tab).await;
    assert!(
        alice_heard.iter().all(|t| t == "registries"),
        "{alice_heard:?}"
    );
}

#[tokio::test]
async fn a_correction_to_a_problem_is_heard_by_the_running_contests_that_hold_it() {
    let c = live_contest().await;
    let problem = c.app.create_problem(&c.admin, "Sum").await;
    let sample = c.app.create_test_case(problem, &c.admin).await;
    let updated_at = async || {
        let res = c
            .app
            .get_with_token(&routes::problem(problem), &c.admin)
            .await;
        res.body["updated_at"].as_str().unwrap().to_string()
    };
    let mut alice = Stream::open(&c.app, c.id, &c.alice, None).await;
    alice.expect("ready").await;
    c.app.add_problem_to_contest(c.id, problem, &c.admin).await;
    alice.expect("change").await;

    let mut last = updated_at().await;
    for (what, path, body) in [
        (
            "the statement",
            routes::problem(problem),
            json!({ "content": "n is at most 100." }),
        ),
        (
            "a sample",
            routes::test_case(problem, sample),
            json!({ "expected_output": "16" }),
        ),
    ] {
        let res = c.app.patch_with_token(&path, &body, &c.admin).await;
        assert_eq!(res.status, 200, "{what}: {}", res.text);
        assert_eq!(
            alice.expect("change").await.data,
            json!({ "topic": "contest", "contest": c.id }),
            "{what}"
        );
        let now = updated_at().await;
        assert_ne!(now, last, "{what} moves the problem's updated_at");
        last = now;
    }

    let figure = c
        .app
        .upload_attachment(problem, "figure.png", b"png".to_vec(), None, &c.admin)
        .await;
    assert_eq!(figure.status, 201, "{}", figure.text);
    assert_eq!(alice.expect("change").await.data["topic"], "contest");
    let now = updated_at().await;
    assert_ne!(now, last, "a figure moves the problem's updated_at");

    // Hidden test data is not on the page: nothing is told of it.
    let hidden = c
        .app
        .post_with_token(
            &routes::test_cases(problem),
            &json!({ "input": "1", "expected_output": "1", "score": 1, "is_sample": false }),
            &c.admin,
        )
        .await;
    assert_eq!(hidden.status, 201, "{}", hidden.text);
    announce(&c, "Problem A is fixed").await;
    assert_eq!(alice.expect("change").await.data["topic"], "clarifications");
    assert_eq!(updated_at().await, now);
}

#[tokio::test]
async fn problems_added_together_are_heard_by_the_contests_pages() {
    let c = live_contest().await;
    let problem = c.app.create_problem(&c.admin, "Late addition").await;
    let mut alice = Stream::open(&c.app, c.id, &c.alice, None).await;
    alice.expect("ready").await;
    let res = c
        .app
        .post_with_token(
            &routes::contest_problems_bulk(c.id),
            &json!({ "problem_ids": [problem] }),
            &c.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(alice.expect("change").await.data["topic"], "contest");
}
