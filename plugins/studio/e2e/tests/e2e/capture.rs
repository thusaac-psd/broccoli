//! Capture agents: a machine enrols with the contest's code, staff assign it
//! a team, and the publish token each beat gives it then publishes that
//! team's feeds and nothing else.

use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use crate::common::{E2eTestApp, TestResponse};

fn studio(contest: i32, name: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/{name}")
}

const ENROL: &str = "/api/v1/p/studio/api/plugins/studio/capture/enrol";

/// The wrong enrolment codes counted in a minute before more are refused as busy.
const WRONG_CODES_MAX: usize = 30;

fn beat_route(secret: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/capture/beat?secret={secret}")
}

async fn with_key(app: &E2eTestApp, path: &str, key: &str) -> TestResponse {
    let res = app
        .client
        .get(format!("{}{path}", app.base_url))
        .header("X-Broadcast-Key", key)
        .send()
        .await
        .unwrap();
    TestResponse::from_response(res).await
}

/// What MediaMTX sends its sign-in check for `action` on `path`.
fn ask(action: &str, path: &str, token: &str) -> Value {
    json!({
        "ip": "10.0.0.9", "user": "", "password": "", "token": token,
        "action": action, "path": path, "protocol": "webrtc",
        "id": "6b6cf1fc-2416-4e11-a3dd-a809da6f8839", "query": "",
        "userAgent": "test",
    })
}

fn report() -> Value {
    json!({
        "cameras": ["HD Webcam"], "screen": true,
        "cam_running": true, "screen_running": true,
        "restarts": 0, "version": "0.1.0",
    })
}

/// The team `username` of `view`, by its user id.
fn team(view: &Value, username: &str) -> i64 {
    view["teams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["username"] == username)
        .unwrap()["user_id"]
        .as_i64()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_enrolled_machine_publishes_only_its_assigned_teams_feeds() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("cap_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let other = app
        .create_typed_contest(&admin, "Warm-up", "ioi", true, false)
        .await;
    for name in ["cap_alpha", "cap_beta"] {
        let token = app.create_authenticated_user(name, "pass1234").await;
        app.register_for_contest(contest, &token).await;
    }
    let contestant = app.create_authenticated_user("cap_gamma", "pass1234").await;
    app.register_for_contest(contest, &contestant).await;

    // No code yet: nothing enrols. A contestant cannot make one.
    let res = app
        .post_without_token(ENROL, &json!({ "code": "nope", "hostname": "lab-01" }))
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    assert_eq!(res.body["code"], "studio.ENROL_CODE_INVALID");
    let res = app
        .post_with_token(&studio(contest, "capture/code"), &json!({}), &contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);

    let res = app
        .post_with_token(&studio(contest, "capture/code"), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let code = res.body["code"].as_str().unwrap().to_string();
    let expires = res.body["code_expires_in_secs"].as_f64().unwrap();
    assert!((86_000.0..=86_400.0).contains(&expires), "{expires}");
    // The contest is under way, so the page warns while the code is live.
    assert_eq!(res.body["started"], true);
    let view = res.body.clone();
    let alpha = team(&view, "cap_alpha");
    let beta = team(&view, "cap_beta");

    // A machine enrols with the code and its hostname; a bad hostname is
    // refused.
    let res = app
        .post_without_token(ENROL, &json!({ "code": code, "hostname": "lab 01" }))
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "studio.INVALID_HOSTNAME");
    // The code is three groups of four to type; it reads in any case,
    // without dashes, and with O for 0.
    assert_eq!(code.len(), 14, "{code}");
    assert_eq!(code.matches('-').count(), 2, "{code}");
    let typed = code.replace('-', "").replace('0', "o").to_lowercase();
    let mut secrets = Vec::new();
    for (hostname, code) in [("lab-01", code.clone()), ("lab-02", typed)] {
        let res = app
            .post_without_token(ENROL, &json!({ "code": code, "hostname": hostname }))
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["contest_id"], contest);
        secrets.push(res.body["secret"].as_str().unwrap().to_string());
    }
    let (one, two) = (&secrets[0], &secrets[1]);

    // Unassigned, a machine is told to capture nothing.
    let res = app.post_without_token(&beat_route(one), &report()).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["idle"], "unassigned");
    assert_eq!(res.body["cam_path"], Value::Null);
    let res = app
        .post_without_token(&beat_route("forged"), &report())
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    assert_eq!(res.body["code"], "studio.AGENT_UNKNOWN");

    // The relay starts, so the sign-in check exists.
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest}/broadcast-keys"),
            &json!({ "label": "relay", "scope": "relay" }),
            &admin,
        )
        .await;
    let relay_key = res.body["key"].as_str().unwrap().to_string();
    let res = with_key(&app, &studio(contest, "relay/config"), &relay_key).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let auth = res.body["auth_path"].as_str().unwrap().to_string();
    let alpha_cam = format!("c{contest}/u{alpha}/cam");
    let alpha_screen = format!("c{contest}/u{alpha}/screen");
    let beta_cam = format!("c{contest}/u{beta}/cam");
    let check = |action: &'static str, path: String, token: String| {
        let app = &app;
        let auth = auth.clone();
        async move {
            app.post_without_token(&auth, &ask(action, &path, &token))
                .await
                .status
        }
    };
    // A beat answers the machine's orders; a capturing machine gets a new
    // publish token with each.
    let beat = |secret: String| {
        let app = &app;
        async move {
            let res = app
                .post_without_token(&beat_route(&secret), &report())
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body
        }
    };
    let token = |orders: &Value| orders["publish_token"].as_str().unwrap_or("").to_string();
    // Enrolled but unassigned: it gets no token, and its secret publishes
    // nothing.
    assert_eq!(token(&beat(one.clone()).await), "");
    assert_eq!(check("publish", alpha_cam.clone(), one.clone()).await, 403);

    // The contest's seat plan names each team's machine; staff assign the
    // enrolled machines from it, and plan machines that never enrolled are
    // listed.
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest}/participants/seats"),
            &json!({ "seats": [
                { "username": "cap_alpha", "machine": "LAB-01" },
                { "username": "cap_beta", "machine": "lab-02" },
                { "username": "cap_gamma", "machine": "lab-09" },
            ] }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .post_with_token(&studio(contest, "capture/seats"), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["applied"]["assigned"], 2, "{}", res.text);
    assert_eq!(res.body["applied"]["unknown_hosts"], json!(["lab-09"]));
    let agents = res.body["capture"]["agents"].as_array().unwrap().clone();
    let agent = |hostname: &str| {
        agents.iter().find(|a| a["hostname"] == hostname).unwrap()["id"]
            .as_i64()
            .unwrap()
    };
    let (lab1, lab2) = (agent("lab-01"), agent("lab-02"));

    // No relay address yet: still nothing to publish to.
    let res = app.post_without_token(&beat_route(one), &report()).await;
    assert_eq!(res.body["idle"], "no_relay", "{}", res.text);
    let res = app
        .put_with_token(
            &studio(contest, "feeds"),
            &json!({ "relay_url": "http://10.0.0.5:8889" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let orders = beat(one.clone()).await;
    assert_eq!(orders["idle"], Value::Null, "{orders}");
    assert_eq!(orders["team"]["username"], "cap_alpha");
    assert_eq!(orders["publish_base"], "rtsp://10.0.0.5:8554");
    assert_eq!(orders["cam_path"], alpha_cam);
    assert_eq!(orders["webcam"]["kbps"], 1000);
    assert_eq!(orders["screen"]["fps"], 5);
    let t1 = token(&orders);
    let t2 = token(&beat(two.clone()).await);
    assert!(!t1.is_empty() && !t2.is_empty());

    // The machine publishes its own team's two feeds with its token, and
    // nothing else: not another team's, not another contest's, and it never
    // reads. Its enrolment secret publishes nothing.
    assert_eq!(check("publish", alpha_cam.clone(), t1.clone()).await, 200);
    assert_eq!(
        check("publish", alpha_screen.clone(), t1.clone()).await,
        200
    );
    assert_eq!(check("publish", alpha_cam.clone(), one.clone()).await, 403);
    assert_eq!(check("publish", beta_cam.clone(), t1.clone()).await, 403);
    assert_eq!(check("publish", beta_cam.clone(), t2.clone()).await, 200);
    assert_eq!(
        check("publish", format!("c{other}/u{alpha}/cam"), t1.clone()).await,
        403
    );
    assert_eq!(check("read", alpha_cam.clone(), t1.clone()).await, 403);
    assert_eq!(check("playback", alpha_cam.clone(), t1.clone()).await, 403);
    // A feed that warms while the next token is on its way, or after that
    // answer was lost, still publishes with the token the machine holds. One
    // read off the machine's process list stops working within two beats.
    let t1_next = token(&beat(one.clone()).await);
    assert_ne!(t1_next, t1);
    assert_eq!(check("publish", alpha_cam.clone(), t1.clone()).await, 200);
    assert_eq!(check("publish", beta_cam.clone(), t1.clone()).await, 403);
    let t1_spent = t1;
    let t1_before = t1_next;
    let t1_next = token(&beat(one.clone()).await);
    assert_eq!(check("publish", alpha_cam.clone(), t1_spent).await, 403);
    assert_eq!(
        check("publish", alpha_cam.clone(), t1_before.clone()).await,
        200
    );
    assert_eq!(
        check("publish", alpha_cam.clone(), t1_next.clone()).await,
        200
    );
    let t1 = t1_next;
    // A contestant's own session is no capture token.
    assert_eq!(
        check("publish", alpha_cam.clone(), contestant.clone()).await,
        403
    );

    // The setup page sees what each machine reported.
    let res = app
        .get_with_token(&studio(contest, "capture"), &admin)
        .await;
    let listed = res.body["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["hostname"] == "lab-01")
        .unwrap()
        .clone();
    assert_eq!(listed["username"], "cap_alpha");
    assert_eq!(listed["report"]["cameras"], json!(["HD Webcam"]));
    assert!(listed["seen_secs_ago"].as_f64().unwrap() < 30.0);

    // Stopping one machine stops its publishing, at its next beat too.
    let assign = |agent: i64, user: Value, stopped: bool| {
        let app = &app;
        let admin = admin.clone();
        async move {
            app.put_with_token(
                &studio(contest, &format!("capture/agents/{agent}")),
                &json!({ "user_id": user, "stopped": stopped }),
                &admin,
            )
            .await
        }
    };
    let res = assign(lab1, json!(alpha), true).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(check("publish", alpha_cam.clone(), t1.clone()).await, 403);
    assert_eq!(check("publish", alpha_cam.clone(), t1_before).await, 403);
    let orders = beat(one.clone()).await;
    assert_eq!(orders["idle"], "stopped");
    assert_eq!(token(&orders), "");
    let res = assign(lab1, json!(alpha), false).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let t1 = token(&beat(one.clone()).await);

    // A team has one machine: giving lab-02 team alpha takes it from lab-01.
    let res = assign(lab2, json!(alpha), false).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(check("publish", alpha_cam.clone(), t1.clone()).await, 403);
    assert_eq!(check("publish", alpha_cam.clone(), t2.clone()).await, 200);
    assert_eq!(check("publish", beta_cam.clone(), t2.clone()).await, 403);
    let res = assign(lab2, json!(999_999), false).await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "studio.NO_SUCH_TEAM");
    // A machine forgotten meanwhile takes no team: alpha keeps the one it has.
    let res = assign(999_999, json!(alpha), false).await;
    assert_eq!(res.status, 404, "{}", res.text);
    assert_eq!(check("publish", alpha_cam.clone(), t2.clone()).await, 200);

    // Pausing capture stops every machine; resuming lets them on again.
    let res = app
        .put_with_token(
            &studio(contest, "capture"),
            &json!({ "paused": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(check("publish", alpha_cam.clone(), t2.clone()).await, 403);
    let orders = beat(two.clone()).await;
    assert_eq!(orders["idle"], "paused");
    assert_eq!(token(&orders), "");
    app.put_with_token(
        &studio(contest, "capture"),
        &json!({ "paused": false }),
        &admin,
    )
    .await;
    let t2 = token(&beat(two.clone()).await);
    assert_eq!(check("publish", alpha_cam.clone(), t2.clone()).await, 200);

    // The code passes through every machine, so it cannot take over a
    // running one: enrolling under the name of a machine that just beat is
    // refused, and that machine keeps its feeds.
    let t2 = token(&beat(two.clone()).await);
    let res = app
        .post_without_token(ENROL, &json!({ "code": code, "hostname": "lab-02" }))
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "studio.MACHINE_ACTIVE");
    assert_eq!(check("publish", alpha_cam.clone(), t2.clone()).await, 200);
    // The machine itself, installing the agent again, keeps its enrolment
    // and its feeds: with the code or with none.
    for code in [code.as_str(), ""] {
        let again = json!({ "code": code, "hostname": "lab-02", "secret": two });
        let res = app.post_without_token(ENROL, &again).await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["contest_id"], contest);
        assert_eq!(res.body["secret"], two.as_str());
        assert_eq!(check("publish", alpha_cam.clone(), t2.clone()).await, 200);
    }
    // A secret no machine holds is no way in.
    let odd = json!({ "code": "", "hostname": "lab-02", "secret": "odd" });
    let res = app.post_without_token(ENROL, &odd).await;
    assert_eq!(res.status, 403, "{}", res.text);
    // A machine that enrolled but has not beaten yet is running too.
    let res = app
        .post_without_token(ENROL, &json!({ "code": code, "hostname": "lab-03" }))
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .post_without_token(ENROL, &json!({ "code": code, "hostname": "lab-03" }))
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "studio.MACHINE_ACTIVE");

    // Once it has gone silent, a machine of that name (reinstalled, say)
    // enrols again with a new secret and keeps the team. The contest is
    // under way, so it sends nothing until staff confirm it is theirs.
    app.db
        .execute_unprepared(
            "DO $$ BEGIN EXECUTE format(\
               'UPDATE %I.studio_capture_agent SET seen_at = now() - interval ''31 seconds'' \
                WHERE hostname = ''lab-02''', \
               (SELECT table_schema FROM information_schema.tables \
                WHERE table_name = 'studio_capture_agent')); END $$",
        )
        .await
        .unwrap();
    let res = app
        .post_without_token(ENROL, &json!({ "code": code, "hostname": "lab-02" }))
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let renewed = res.body["secret"].as_str().unwrap().to_string();
    assert_eq!(check("publish", alpha_cam.clone(), t2.clone()).await, 403);
    let res = app.post_without_token(&beat_route(two), &report()).await;
    assert_eq!(res.status, 403, "{}", res.text);
    let orders = beat(renewed.clone()).await;
    assert_eq!(orders["idle"], "unconfirmed");
    assert_eq!(token(&orders), "");
    let listed = |view: &Value, hostname: &str| {
        view["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["hostname"] == hostname)
            .unwrap()
            .clone()
    };
    let res = app
        .get_with_token(&studio(contest, "capture"), &admin)
        .await;
    assert_eq!(
        listed(&res.body, "lab-02")["reenrolled"],
        true,
        "{}",
        res.text
    );
    assert_eq!(listed(&res.body, "lab-02")["username"], "cap_alpha");
    // A machine enrolled once is no re-enrolment.
    assert_eq!(listed(&res.body, "lab-01")["reenrolled"], false);
    // Staff confirm the machines their page lists, and no other.
    for (agents, still) in [(json!([lab2 + 1_000]), true), (json!([lab2]), false)] {
        let res = app
            .post_with_token(
                &studio(contest, "capture/confirm"),
                &json!({ "agents": agents }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(listed(&res.body, "lab-02")["reenrolled"], still);
    }
    let res = app
        .post_with_token(
            &studio(contest, &format!("capture/agents/{lab2}/confirm")),
            &json!({}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(listed(&res.body, "lab-02")["reenrolled"], false);
    let t2 = token(&beat(renewed.clone()).await);
    assert_eq!(check("publish", alpha_cam.clone(), t2.clone()).await, 200);

    // A lab image copied after it enrolled gives two machines one secret:
    // the enrolment sends nothing until staff confirm the machine it is.
    let beat_as = |hostname: &'static str, id: &'static str| {
        let (app, secret) = (&app, renewed.clone());
        async move {
            let mut report = report();
            report["hostname"] = json!(hostname);
            report["machine_id"] = json!(id);
            let res = app.post_without_token(&beat_route(&secret), &report).await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body
        }
    };
    let confirm = |id: i64| {
        let (app, admin) = (&app, &admin);
        async move {
            let route = studio(contest, &format!("capture/agents/{id}/confirm"));
            let res = app.post_with_token(&route, &json!({}), admin).await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body
        }
    };
    confirm(lab2).await;
    let t2 = token(&beat_as("lab-02", "one").await);
    assert_eq!(check("publish", alpha_cam.clone(), t2.clone()).await, 200);
    beat_as("lab-02", "two").await;
    assert_eq!(check("publish", alpha_cam.clone(), t2.clone()).await, 403);
    assert_eq!(beat_as("lab-02", "one").await["idle"], "unconfirmed");
    let res = app
        .get_with_token(&studio(contest, "capture"), &admin)
        .await;
    let row = listed(&res.body, "lab-02");
    assert_eq!(row["identity_changed"], true, "{}", res.text);
    assert_eq!(row["reenrolled"], true, "{}", res.text);
    assert!(row["report"].get("machine_id").is_none(), "{}", res.text);
    // A renamed machine is the same case, and one confirm puts it right.
    assert_eq!(
        listed(&confirm(lab2).await, "lab-02")["identity_changed"],
        false
    );
    let t2 = token(&beat_as("lab-20", "one").await);
    assert_eq!(check("publish", alpha_cam.clone(), t2.clone()).await, 200);

    // Forgetting a machine ends its secret at once.
    let res = app
        .post_with_token(
            &studio(contest, &format!("capture/agents/{lab2}/forget")),
            &json!({}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(check("publish", alpha_cam.clone(), t2.clone()).await, 403);
    let res = app
        .post_without_token(&beat_route(&renewed), &report())
        .await;
    assert_eq!(res.status, 403, "{}", res.text);

    // A revoked code enrols nothing; so does an expired one.
    let res = app
        .post_with_token(&studio(contest, "capture/code/revoke"), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["code"], Value::Null);
    let res = app
        .post_without_token(ENROL, &json!({ "code": code, "hostname": "lab-03" }))
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app
        .post_with_token(&studio(contest, "capture/code"), &json!({}), &admin)
        .await;
    let fresh = res.body["code"].as_str().unwrap().to_string();
    assert_ne!(fresh, code);
    // The table lives in the plugin's own schema.
    app.db
        .execute_unprepared(
            "DO $$ BEGIN EXECUTE format(\
               'UPDATE %I.studio_capture SET code_expires_at = now() - interval ''1 second''', \
               (SELECT table_schema FROM information_schema.tables \
                WHERE table_name = 'studio_capture')); END $$",
        )
        .await
        .unwrap();
    let res = app
        .post_without_token(ENROL, &json!({ "code": fresh, "hostname": "lab-03" }))
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    // Machines already enrolled keep working.
    let res = app.post_without_token(&beat_route(one), &report()).await;
    assert_eq!(res.status, 200, "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn many_wrong_codes_show_on_the_page_and_the_right_code_still_enrols() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("guess_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let res = app
        .post_with_token(&studio(contest, "capture/code"), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["guessing"], false);
    let code = res.body["code"].as_str().unwrap().to_string();

    // Wrong codes are refused and counted, up to the limit.
    for n in 0..WRONG_CODES_MAX {
        let guess = format!("AAAA-AAAA-{n:04}");
        let res = app
            .post_without_token(ENROL, &json!({ "code": guess, "hostname": "lab-01" }))
            .await;
        assert_eq!(res.status, 403, "{}", res.text);
    }
    // Past it, a wrong code is refused as busy and not counted.
    let res = app
        .post_without_token(ENROL, &json!({ "code": "nope", "hostname": "lab-01" }))
        .await;
    assert_eq!(res.status, 429, "{}", res.text);
    assert_eq!(res.body["code"], "studio.ENROL_BUSY");
    assert_eq!(failures(&app).await, WRONG_CODES_MAX as i64);
    // The page says so, and the right code still enrols.
    let res = app
        .get_with_token(&studio(contest, "capture"), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["guessing"], true);
    let res = app
        .post_without_token(ENROL, &json!({ "code": code, "hostname": "lab-01" }))
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    // A minute on, the page is quiet again.
    app.db
        .execute_unprepared(
            "DO $$ BEGIN EXECUTE format(\
               'UPDATE %I.studio_enrol_failure SET at = at - interval ''61 seconds''', \
               (SELECT table_schema FROM information_schema.tables \
                WHERE table_name = 'studio_enrol_failure')); END $$",
        )
        .await
        .unwrap();
    let res = app
        .get_with_token(&studio(contest, "capture"), &admin)
        .await;
    assert_eq!(res.body["guessing"], false);
}

/// The wrong codes counted, in the plugin's own schema.
async fn failures(app: &E2eTestApp) -> i64 {
    let row = app
        .db
        .query_one_raw(sea_orm::Statement::from_string(
            sea_orm::DatabaseBackend::Postgres,
            "SELECT table_schema AS s FROM information_schema.tables \
             WHERE table_name = 'studio_enrol_failure'",
        ))
        .await
        .unwrap()
        .unwrap();
    let schema: String = row.try_get("", "s").unwrap();
    let row = app
        .db
        .query_one_raw(sea_orm::Statement::from_string(
            sea_orm::DatabaseBackend::Postgres,
            format!("SELECT count(*) AS n FROM \"{schema}\".studio_enrol_failure"),
        ))
        .await
        .unwrap()
        .unwrap();
    row.try_get("", "n").unwrap()
}

#[tokio::test]
async fn a_machine_the_seat_plan_names_gets_its_team_when_it_enrols() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("plan_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    for name in ["plan_alpha", "plan_beta"] {
        let token = app.create_authenticated_user(name, "pass1234").await;
        app.register_for_contest(contest, &token).await;
    }
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest}/participants/seats"),
            &json!({ "seats": [
                { "username": "plan_alpha", "machine": "lab-01" },
                { "username": "plan_beta", "machine": "lab-02" },
            ] }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .post_with_token(&studio(contest, "capture/code"), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let code = res.body["code"].as_str().unwrap().to_string();

    // The plan names lab-01, so it starts with its team; lab-03 is not in
    // the plan and waits for staff.
    for hostname in ["LAB-01", "lab-03"] {
        let res = app
            .post_without_token(ENROL, &json!({ "code": code, "hostname": hostname }))
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
    }
    let res = app
        .get_with_token(&studio(contest, "capture"), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let agents = res.body["agents"].as_array().unwrap();
    let team_of = |hostname: &str| {
        agents
            .iter()
            .find(|a| {
                a["hostname"]
                    .as_str()
                    .unwrap()
                    .eq_ignore_ascii_case(hostname)
            })
            .unwrap()["username"]
            .clone()
    };
    assert_eq!(team_of("lab-01"), "plan_alpha", "{}", res.text);
    assert_eq!(team_of("lab-03"), Value::Null, "{}", res.text);
}

/// The seat plan puts another team at a machine after it enrolled: the
/// machine keeps its team until staff apply the plan, and its row says both
/// what the plan has there and where it has the machine's team.
#[tokio::test]
async fn a_seat_changed_after_enrolling_shows_until_staff_apply_the_plan() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("move_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    for name in ["move_alpha", "move_beta"] {
        let token = app.create_authenticated_user(name, "pass1234").await;
        app.register_for_contest(contest, &token).await;
    }
    let seat = |alpha: &'static str, beta: &'static str| {
        let (app, admin) = (&app, admin.clone());
        async move {
            let res = app
                .put_with_token(
                    &format!("/api/v1/contests/{contest}/participants/seats"),
                    &json!({ "seats": [
                        { "username": "move_alpha", "machine": alpha },
                        { "username": "move_beta", "machine": beta },
                    ] }),
                    &admin,
                )
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
        }
    };
    let capture = || {
        let (app, admin) = (&app, admin.clone());
        async move {
            let res = app
                .get_with_token(&studio(contest, "capture"), &admin)
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body
        }
    };
    let stands = |view: &Value, hostname: &str| {
        let agent = view["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["hostname"] == hostname)
            .unwrap();
        json!([agent["username"], agent["plan_team"], agent["plan_machine"]])
    };
    seat("LAB-01", "lab-02").await;
    let res = app
        .post_with_token(&studio(contest, "capture/code"), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let code = res.body["code"].as_str().unwrap().to_string();
    for hostname in ["lab-01", "lab-02", "spare"] {
        let res = app
            .post_without_token(ENROL, &json!({ "code": code, "hostname": hostname }))
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
    }
    let view = capture().await;
    assert_eq!(stands(&view, "lab-01"), json!(["move_alpha", null, null]));
    assert_eq!(stands(&view, "lab-02"), json!(["move_beta", null, null]));
    assert_eq!(stands(&view, "spare"), json!([null, null, null]));

    // The two swap seats, then alpha moves on to the spare.
    seat("lab-02", "lab-01").await;
    let view = capture().await;
    assert_eq!(
        stands(&view, "lab-01"),
        json!(["move_alpha", "move_beta", "lab-02"])
    );
    assert_eq!(
        stands(&view, "lab-02"),
        json!(["move_beta", "move_alpha", "lab-01"])
    );
    seat("spare", "lab-01").await;
    let view = capture().await;
    assert_eq!(
        stands(&view, "spare"),
        json!([null, "move_alpha", null]),
        "{view}"
    );
    let res = app
        .post_with_token(&studio(contest, "capture/seats"), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let view = &res.body["capture"];
    assert_eq!(stands(view, "lab-01"), json!(["move_beta", null, null]));
    assert_eq!(stands(view, "lab-02"), json!([null, null, null]));
    assert_eq!(stands(view, "spare"), json!(["move_alpha", null, null]));
}

#[tokio::test]
async fn the_overlay_reads_which_teams_are_at_work_only_while_the_contest_measures_it() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("act_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let mut contestant = String::new();
    for name in ["act_alpha", "act_beta", "act_gamma"] {
        let token = app.create_authenticated_user(name, "pass1234").await;
        app.register_for_contest(contest, &token).await;
        contestant = token;
    }
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest}/participants/seats"),
            &json!({ "seats": [
                { "username": "act_alpha", "machine": "lab-01" },
                { "username": "act_beta", "machine": "lab-02" },
                { "username": "act_gamma", "machine": "lab-03" },
            ] }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .put_with_token(
            &studio(contest, "feeds"),
            &json!({ "relay_url": "http://10.0.0.5:8889" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .post_with_token(&studio(contest, "capture/code"), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let code = res.body["code"].as_str().unwrap().to_string();
    let view = res.body.clone();
    let alpha = team(&view, "act_alpha");
    let mut secrets = Vec::new();
    for hostname in ["lab-01", "lab-02", "lab-03"] {
        let res = app
            .post_without_token(ENROL, &json!({ "code": code, "hostname": hostname }))
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        secrets.push(res.body["secret"].as_str().unwrap().to_string());
    }
    // Alpha types, beta's screen is still, gamma's machine has no value.
    let beats = || {
        let (app, secrets) = (&app, secrets.clone());
        async move {
            for (secret, activity) in secrets.iter().zip([json!(2.5), json!(0.9), Value::Null]) {
                let mut body = report();
                body["activity"] = activity;
                let res = app.post_without_token(&beat_route(secret), &body).await;
                assert_eq!(res.status, 200, "{}", res.text);
            }
        }
    };
    let overlay = {
        let res = app
            .post_with_token(
                &format!("/api/v1/contests/{contest}/broadcast-keys"),
                &json!({ "label": "obs", "scope": "overlay" }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
        res.body["key"].as_str().unwrap().to_string()
    };
    let working = || {
        let (app, overlay) = (&app, overlay.clone());
        async move {
            let res = with_key(app, &studio(contest, "activity"), &overlay).await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body
        }
    };

    // Off: nothing reads, whatever a machine says.
    beats().await;
    assert_eq!(working().await, json!({ "working": [] }));

    // On: only the team over the threshold, by id and nothing else.
    let res = app
        .put_with_token(
            &studio(contest, "capture"),
            &json!({ "activity": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    beats().await;
    assert_eq!(working().await, json!({ "working": [alpha] }));
    // Staff read it too; a contestant does not.
    let res = app
        .get_with_token(&studio(contest, "activity"), &admin)
        .await;
    assert_eq!(res.body, json!({ "working": [alpha] }), "{}", res.text);
    let res = app
        .get_with_token(&studio(contest, "activity"), &contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);

    // A machine silent for 30 s: its last value is no value.
    app.db
        .execute_unprepared(
            "DO $$ BEGIN EXECUTE format(\
               'UPDATE %I.studio_capture_agent SET seen_at = now() - interval ''31 seconds'' \
                WHERE hostname = ''lab-01''', \
               (SELECT table_schema FROM information_schema.tables \
                WHERE table_name = 'studio_capture_agent')); END $$",
        )
        .await
        .unwrap();
    assert_eq!(working().await, json!({ "working": [] }));
    beats().await;
    assert_eq!(working().await, json!({ "working": [alpha] }));

    // Small copies off: the meter has nothing to read, so nothing reads.
    let res = app
        .put_with_token(
            &studio(contest, "capture"),
            &json!({ "thumbs": false }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(working().await, json!({ "working": [] }));
    let res = app
        .put_with_token(
            &studio(contest, "capture"),
            &json!({ "thumbs": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(working().await, json!({ "working": [alpha] }));

    // Off again: nothing.
    let res = app
        .put_with_token(
            &studio(contest, "capture"),
            &json!({ "activity": false }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(working().await, json!({ "working": [] }));
}

#[tokio::test]
async fn on_demand_feeds_need_the_small_copies_and_a_confirm_once_the_contest_runs() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("od_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let switch = |body: Value| {
        let app = &app;
        let admin = admin.clone();
        async move {
            app.put_with_token(&studio(contest, "capture"), &body, &admin)
                .await
        }
    };

    // Without the small copies, a cut to a cold feed would have nothing to
    // show while it warms.
    let res = switch(json!({ "thumbs": false })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = switch(json!({ "on_demand": true, "confirm": true })).await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "studio.ON_DEMAND_NEEDS_COPIES");
    let res = switch(json!({ "thumbs": true })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["on_demand"], false);

    // The contest runs: turning it blinks every feed, so it must be
    // confirmed, both ways.
    let res = switch(json!({ "on_demand": true })).await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "studio.ON_DEMAND_BLINKS");
    let res = switch(json!({ "on_demand": true, "confirm": true })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["on_demand"], true);
    // Asking for what it already is changes nothing and needs no confirm.
    let res = switch(json!({ "on_demand": true })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    // While it is on, the small copies stay on: the overlays read that
    // they are sent.
    let res = switch(json!({ "thumbs": false })).await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "studio.COPIES_HOLD_ON_DEMAND");
    let feeds = app.get_with_token(&studio(contest, "feeds"), &admin).await;
    assert_eq!(feeds.status, 200, "{}", feeds.text);
    assert_eq!(feeds.body["small_copies"], true);
    let res = switch(json!({ "on_demand": false })).await;
    assert_eq!(res.status, 409, "{}", res.text);
    let res = switch(json!({ "on_demand": false, "confirm": true })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["on_demand"], false);

    // Turning both off in one go turns on-demand off first; with the small
    // copies off the overlays ask for none.
    let res = switch(json!({ "on_demand": true, "confirm": true })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = switch(json!({ "on_demand": false, "thumbs": false, "confirm": true })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["on_demand"], false);
    assert_eq!(res.body["thumbs"], false);
    let feeds = app.get_with_token(&studio(contest, "feeds"), &admin).await;
    assert_eq!(feeds.body["small_copies"], false);
}

/// A machine nobody removed the agent from films nobody: capture ends by
/// itself some time after the contest, comes back with an extension, goes
/// on when staff ask, and ends with a deleted contest.
#[tokio::test]
async fn capture_ends_with_the_contest_unless_staff_keep_it_on() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("over_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let token = app
        .create_authenticated_user("over_alpha", "pass1234")
        .await;
    app.register_for_contest(contest, &token).await;
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest}/participants/seats"),
            &json!({ "seats": [{ "username": "over_alpha", "machine": "lab-01" }] }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .put_with_token(
            &studio(contest, "feeds"),
            &json!({ "relay_url": "http://10.0.0.5:8889" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .post_with_token(&studio(contest, "capture/code"), &json!({}), &admin)
        .await;
    let code = res.body["code"].as_str().unwrap().to_string();
    let res = app
        .post_without_token(ENROL, &json!({ "code": code, "hostname": "lab-01" }))
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let secret = res.body["secret"].as_str().unwrap().to_string();
    let idle = || {
        let (app, secret) = (&app, secret.clone());
        async move {
            let res = app
                .post_without_token(&beat_route(&secret), &report())
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            assert_eq!(
                res.body["publish_token"].is_null(),
                !res.body["idle"].is_null(),
                "{}",
                res.text
            );
            res.body["idle"].clone()
        }
    };
    let sql = |statement: String| {
        let app = &app;
        async move { app.db.execute_unprepared(&statement).await.unwrap() }
    };
    let ended = |ago: &str| {
        sql(format!(
            "UPDATE contest SET start_time = now() - interval '6 hours', \
               end_time = now() - interval '{ago}' WHERE id = {contest}"
        ))
    };
    let over = || {
        let (app, admin) = (&app, admin.clone());
        async move {
            app.get_with_token(&studio(contest, "capture"), &admin)
                .await
                .body["over"]
                .clone()
        }
    };

    ended("29 minutes").await;
    assert_eq!(idle().await, Value::Null);
    assert_eq!(over().await, false);
    ended("31 minutes").await;
    assert_eq!(idle().await, "over");
    assert_eq!(over().await, true);

    // An extension brings it back, and so do staff for the ceremony.
    ended("-1 hour").await;
    assert_eq!(idle().await, Value::Null);
    ended("31 minutes").await;
    let res = app
        .put_with_token(
            &studio(contest, "capture"),
            &json!({ "after_end": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["over"], false);
    assert_eq!(idle().await, Value::Null);

    // A deleted contest films nobody, whatever staff asked before.
    sql(format!(
        "UPDATE contest SET deleted_at = now() WHERE id = {contest}"
    ))
    .await;
    assert_eq!(idle().await, "over");
}
