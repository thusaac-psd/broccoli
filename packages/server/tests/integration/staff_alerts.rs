//! The staff alerts every staff member's browser watches (`GET /alerts`),
//! each covering what the caller's permissions answer for, and the chat
//! group bots they are pushed to (`/admin/alert-channels`).

use crate::common::{TestApp, routes};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{Value, json};
use server::services::{client_issues, waiting_questions};

const ALERTS: &str = "/api/v1/alerts";
const CHANNELS: &str = "/api/v1/admin/alert-channels";

fn kinds(body: &Value) -> Vec<String> {
    body["alerts"]
        .as_array()
        .expect("alerts")
        .iter()
        .map(|a| a["kind"].as_str().unwrap().to_string())
        .collect()
}

fn waiting(body: &Value) -> Option<&Value> {
    body["alerts"]
        .as_array()
        .expect("alerts")
        .iter()
        .find(|a| a["kind"] == "questions_waiting")
}

#[tokio::test]
async fn a_question_alerts_judges_until_answered_and_again_on_a_follow_up() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("alerts_admin", "pass1234", "admin")
        .await;
    let judge = app
        .create_user_with_role("alerts_judge", "pass1234", "judge")
        .await;
    let asker = app
        .create_user_with_role("alerts_asker", "pass1234", "contestant")
        .await;
    let cid = app.create_contest(&admin, "Alerts", true, false).await;
    app.register_for_contest(cid, &asker).await;

    let res = app.get_with_token(ALERTS, &asker).await;
    assert_eq!(res.status, 403, "a contestant is told of no alert");
    let res = app.get_with_token(ALERTS, &judge).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(kinds(&res.body).is_empty(), "{}", res.text);

    let asked = app
        .post_with_token(
            &routes::contest_clarifications(cid),
            &json!({"content": "Is N <= 1000?", "clarification_type": "question"}),
            &asker,
        )
        .await;
    assert_eq!(asked.status, 201, "{}", asked.text);
    let clar_id = asked.id();

    let res = app.get_with_token(ALERTS, &judge).await;
    assert_eq!(
        kinds(&res.body),
        ["questions_waiting"],
        "a judge sees the questions and nothing of the platform: {}",
        res.text
    );
    let alert = waiting(&res.body).unwrap();
    assert_eq!(alert["count"], 1);
    assert_eq!(alert["contest_id"], cid);
    assert_eq!(alert["topic"], "questions");
    assert_eq!(alert["severity"], "warning");
    let first_at = alert["newest_at"].as_str().unwrap().to_string();

    let now = app.state.clock.now();
    let arrived = waiting_questions::arrived(&app.db, now, None)
        .await
        .unwrap();
    assert_eq!(arrived.len(), 1, "{arrived:?}");
    assert_eq!(arrived[0].id, clar_id);
    assert_eq!(arrived[0].contest_id, cid);
    assert_eq!(arrived[0].text, "Is N <= 1000?");
    assert_eq!(arrived[0].username, "alerts_asker");
    assert!(!arrived[0].follow_up);
    let since = arrived[0].since;
    assert!(
        waiting_questions::arrived(&app.db, now, Some(since))
            .await
            .unwrap()
            .is_empty(),
        "nothing arrived after it"
    );

    let overview = app.get_with_token(routes::SYSTEM_OVERVIEW, &admin).await;
    assert!(
        waiting(&overview.body).is_some(),
        "the operations view carries it too: {}",
        overview.text
    );

    let res = app
        .post_with_token(
            &routes::contest_clarification_reply(cid, clar_id),
            &json!({"content": "Yes.", "is_public": false}),
            &judge,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app.get_with_token(ALERTS, &judge).await;
    assert!(waiting(&res.body).is_none(), "answered: {}", res.text);

    let res = app
        .post_with_token(
            &routes::contest_clarification_reply(cid, clar_id),
            &json!({"content": "And M?", "is_public": false}),
            &asker,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app.get_with_token(ALERTS, &judge).await;
    let alert = waiting(&res.body).expect("the follow-up waits");
    assert_eq!(alert["count"], 1);
    assert!(
        alert["newest_at"].as_str().unwrap() > first_at.as_str(),
        "it waits since the follow-up: {}",
        res.text
    );
    let arrived = waiting_questions::arrived(&app.db, app.state.clock.now(), Some(since))
        .await
        .unwrap();
    assert_eq!(arrived.len(), 1, "the follow-up arrived: {arrived:?}");
    assert_eq!(arrived[0].text, "And M?");
    assert!(arrived[0].follow_up);
}

#[tokio::test]
async fn a_contestants_answer_to_a_message_alerts_judges() {
    let app = TestApp::spawn().await;
    let judge = app
        .create_user_with_role("alerts_judge4", "pass1234", "judge")
        .await;
    let admin = app
        .create_user_with_role("alerts_admin4", "pass1234", "admin")
        .await;
    let team = app
        .create_user_with_role("alerts_team4", "pass1234", "contestant")
        .await;
    let cid = app.create_contest(&admin, "Messages", true, false).await;
    app.register_for_contest(cid, &team).await;
    let team_id = app.get_with_token(routes::ME, &team).await.id();
    let sent = app
        .post_with_token(
            &routes::contest_clarifications(cid),
            &json!({
                "content": "Is your machine OK?",
                "clarification_type": "direct_message",
                "recipient_id": team_id
            }),
            &admin,
        )
        .await;
    assert_eq!(sent.status, 201, "{}", sent.text);
    let res = app.get_with_token(ALERTS, &judge).await;
    assert!(waiting(&res.body).is_none(), "nobody waits: {}", res.text);

    let reply = async |token: &str, content: &str| {
        let res = app
            .post_with_token(
                &routes::contest_clarification_reply(cid, sent.id()),
                &json!({"content": content, "is_public": false}),
                token,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
    };
    reply(&team, "It keeps freezing.").await;
    let res = app.get_with_token(ALERTS, &judge).await;
    assert_eq!(waiting(&res.body).expect("the team waits")["count"], 1);
    let arrived = waiting_questions::arrived(&app.db, app.state.clock.now(), None)
        .await
        .unwrap();
    assert_eq!(arrived.len(), 1, "{arrived:?}");
    assert_eq!(arrived[0].text, "It keeps freezing.");
    assert_eq!(arrived[0].username, "alerts_team4");

    reply(&judge, "Someone is on the way.").await;
    let res = app.get_with_token(ALERTS, &judge).await;
    assert!(waiting(&res.body).is_none(), "answered: {}", res.text);
}

#[tokio::test]
async fn an_assigned_judge_is_alerted_only_of_the_questions_they_answer() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("alerts_admin5", "pass1234", "admin")
        .await;
    let scoped = app
        .create_user_with_role("alerts_scoped5", "pass1234", "judge")
        .await;
    let head = app
        .create_user_with_role("alerts_head5", "pass1234", "judge")
        .await;
    let asker = app
        .create_user_with_role("alerts_asker5", "pass1234", "contestant")
        .await;
    let cid = app.create_contest(&admin, "Scoped", true, false).await;
    let mine = app.create_problem(&admin, "Mine").await;
    let theirs = app.create_problem(&admin, "Theirs").await;
    for (problem, label) in [(mine, "A"), (theirs, "B")] {
        let added = app
            .post_with_token(
                &routes::contest_problems(cid),
                &json!({"problem_id": problem, "label": label}),
                &admin,
            )
            .await;
        assert_eq!(added.status, 201, "{}", added.text);
    }
    app.register_for_contest(cid, &asker).await;
    let scoped_id = app.get_with_token(routes::ME, &scoped).await.id();
    let assigned = app
        .put_with_token(
            &routes::contest_problem_judges(cid, mine),
            &json!({"user_ids": [scoped_id]}),
            &admin,
        )
        .await;
    assert_eq!(assigned.status, 200, "{}", assigned.text);

    let ask = async |problem: Option<i32>| {
        let asked = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &json!({
                    "content": "?",
                    "clarification_type": "question",
                    "problem_id": problem
                }),
                &asker,
            )
            .await;
        assert_eq!(asked.status, 201, "{}", asked.text);
    };
    let count = async |token: &str| {
        let res = app.get_with_token(ALERTS, token).await;
        waiting(&res.body).map(|a| a["count"].as_u64().unwrap())
    };
    ask(Some(theirs)).await;
    assert_eq!(count(&scoped).await, None);
    assert_eq!(count(&head).await, Some(1));
    ask(Some(mine)).await;
    ask(None).await;
    assert_eq!(count(&scoped).await, Some(2));
    assert_eq!(count(&head).await, Some(3));
}

#[tokio::test]
async fn the_reports_that_arrived_are_the_open_ones_sent_since() {
    let app = TestApp::spawn().await;
    app.create_user_with_role("reports_a", "pass1234", "contestant")
        .await;
    let insert = |summary: &str, at: &str, resolved: bool| {
        format!(
            "INSERT INTO client_issue (user_id, kind, fingerprint, summary, first_at, last_at, resolved_at) \
             SELECT id, 'report', '{summary}', '{summary}', NOW() - interval '{at}', \
                    NOW() - interval '{at}', {} FROM \"user\" WHERE username = 'reports_a'",
            if resolved { "NOW()" } else { "NULL" }
        )
    };
    for sql in [
        insert("earlier", "30 minutes", false),
        insert("later", "1 minute", false),
        insert("handled", "1 minute", true),
        insert("stale", "13 hours", false),
    ] {
        app.db
            .execute_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .unwrap();
    }
    let all = client_issues::reports_after(&app.db, None).await.unwrap();
    let summaries: Vec<&str> = all.iter().map(|r| r.summary.as_str()).collect();
    assert_eq!(summaries, ["later", "earlier"], "open ones, latest first");
    assert_eq!(all[0].username, "reports_a");
    let since = client_issues::reports_after(&app.db, Some(all[1].last_at))
        .await
        .unwrap();
    assert_eq!(since.len(), 1);
    assert_eq!(since[0].summary, "later");
}

#[tokio::test]
async fn a_deactivated_contests_questions_raise_nothing() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("alerts_admin2", "pass1234", "admin")
        .await;
    let asker = app
        .create_user_with_role("alerts_asker2", "pass1234", "contestant")
        .await;
    let cid = app.create_contest(&admin, "Old", true, false).await;
    app.register_for_contest(cid, &asker).await;
    let asked = app
        .post_with_token(
            &routes::contest_clarifications(cid),
            &json!({"content": "Still there?", "clarification_type": "question"}),
            &asker,
        )
        .await;
    assert_eq!(asked.status, 201, "{}", asked.text);
    app.db
        .execute_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "UPDATE contest SET end_time = '2021-01-01Z', \
                 deactivate_time = '2021-01-02Z' WHERE id = {cid}"
            ),
        ))
        .await
        .unwrap();
    let res = app.get_with_token(ALERTS, &admin).await;
    assert!(waiting(&res.body).is_none(), "{}", res.text);
}

#[tokio::test]
async fn system_admins_manage_group_bots_and_never_read_a_key_back() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("channels_admin", "pass1234", "admin")
        .await;
    let judge = app
        .create_user_with_role("channels_judge", "pass1234", "judge")
        .await;
    assert_eq!(app.get_with_token(CHANNELS, &judge).await.status, 403);

    let res = app
        .post_with_token(
            CHANNELS,
            &json!({
                "name": "运维群",
                "webhook_url": "https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=secret-abcd",
                "system_alerts": true,
                "question_alerts": false,
                "locale": "xx-nowhere",
            }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 400, "a locale no pack serves: {}", res.text);
    let res = app
        .post_with_token(
            CHANNELS,
            &json!({
                "name": "x",
                "webhook_url": "not a url",
                "system_alerts": true,
                "question_alerts": false,
                "locale": "en",
            }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);

    // This app serves no language pack, so the channel is stored as one
    // would be in a served locale.
    app.db
        .execute_raw(Statement::from_string(
            DbBackend::Postgres,
            "INSERT INTO alert_channel \
             (name, webhook_url, system_alerts, question_alerts, locale, created_at) \
             VALUES ('运维群', 'https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=secret-abcd', \
                     true, false, 'zh-CN', NOW())"
                .to_string(),
        ))
        .await
        .unwrap();
    let res = app.get_with_token(CHANNELS, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(!res.text.contains("secret"), "{}", res.text);
    let channel = &res.body[0];
    assert_eq!(channel["webhook"], "https://qyapi.weixin.qq.com/…abcd");
    let id = channel["id"].as_i64().unwrap();
    let one = format!("{CHANNELS}/{id}");

    let res = app
        .patch_with_token(&one, &json!({"system_alerts": false}), &admin)
        .await;
    assert_eq!(res.status, 400, "a channel takes some topic: {}", res.text);
    let res = app
        .patch_with_token(
            &one,
            &json!({"question_alerts": true, "name": "答疑群"}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["question_alerts"], true);
    assert_eq!(res.body["system_alerts"], true);
    assert_eq!(res.body["name"], "答疑群");

    assert_eq!(app.delete_with_token(&one, &admin).await.status, 204);
    assert_eq!(app.delete_with_token(&one, &admin).await.status, 404);
}
