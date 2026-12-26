//! The show state: the director previews, takes, undoes and holds; the
//! overlays read the show with a broadcast key and hear each move live.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::common::{E2eTestApp, TestResponse};

struct Setup {
    app: E2eTestApp,
    admin: String,
    contestant: String,
    contest: i32,
    key: String,
}

async fn setup() -> Setup {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("show_admin", "pass1234", "admin")
        .await;
    let contestant = app.create_authenticated_user("show_team", "pass1234").await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    app.register_for_contest(contest, &contestant).await;
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest}/broadcast-keys"),
            &json!({ "label": "OBS" }),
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
        key,
    }
}

fn route(contest: i32, name: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/{name}")
}

async fn on_air(s: &Setup) -> Value {
    read_show(s, &s.key).await
}

async fn read_show(s: &Setup, key: &str) -> Value {
    let res = s
        .app
        .client
        .get(format!("{}{}", s.app.base_url, route(s.contest, "show")))
        .header("X-Broadcast-Key", key)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    res.json().await.unwrap()
}

async fn director(s: &Setup, name: &str, body: Value) -> TestResponse {
    s.app
        .post_with_token(&route(s.contest, name), &body, &s.admin)
        .await
}

/// Reads `stream` until a `change` event names `topic`.
async fn hear(stream: &mut reqwest::Response, buffer: &mut String, topic: &str) {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Some(end) = buffer.find("\n\n") {
                let block: String = buffer.drain(..end + 2).collect();
                if block.contains("event: change") && block.contains(topic) {
                    return;
                }
                continue;
            }
            let chunk = stream.chunk().await.unwrap().expect("the stream is open");
            buffer.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{topic} is heard"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_director_previews_takes_undoes_and_holds_and_the_key_reads_it() {
    let s = setup().await;
    // Nothing moved yet: blank on air.
    let show = on_air(&s).await;
    assert_eq!(show["version"], 0, "{show}");
    assert_eq!(show["program"]["scene"], "blank", "{show}");
    assert!(show.get("changed_by").is_none(), "{show}");

    let team = json!({ "scene": "team", "params": { "team_id": 7 } });
    let res = director(&s, "preview", json!({ "version": 0, "shot": team })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["preview"], team);
    assert_eq!(res.body["program"]["scene"], "blank");
    assert_eq!(res.body["changed_by"], "show_admin");

    let res = director(&s, "take", json!({ "version": 1 })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let show = on_air(&s).await;
    assert_eq!(show["version"], 2, "{show}");
    assert_eq!(show["program"], team, "{show}");
    // The key reads what is on air, never who put it there.
    assert!(show.get("changed_by").is_none(), "{show}");

    // What the director readies stays theirs: the overlay's key reads the
    // feeds it plays, to connect to them early, and nothing more.
    // The desk's key reads it whole.
    assert_eq!(show["next"], json!(null), "{show}");
    let split =
        json!({ "scene": "split", "params": { "teams": [7, 9], "view": "both", "note": "gold" } });
    let res = director(&s, "preview", json!({ "version": 2, "shot": split })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let show = on_air(&s).await;
    assert_eq!(
        show["next"],
        json!({ "scene": "split", "teams": [7, 9], "view": "both" }),
        "{show}"
    );
    assert!(show.get("preview").is_none(), "{show}");
    assert!(show.get("previous").is_none(), "{show}");
    assert!(!show.to_string().contains("gold"), "{show}");
    let res = s
        .app
        .post_with_token(
            &format!("/api/v1/contests/{}/broadcast-keys", s.contest),
            &json!({ "label": "MC", "scope": "desk" }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let desk = read_show(&s, res.body["key"].as_str().unwrap()).await;
    assert_eq!(desk["preview"], split, "{desk}");
    assert!(desk.get("next").is_none(), "{desk}");

    // A second console on the old version is told the show changed.
    let res = director(&s, "take", json!({ "version": 1 })).await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "studio.SHOW_CHANGED", "{}", res.text);

    let res = director(&s, "undo", json!({ "version": 3 })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["program"]["scene"], "blank", "{}", res.text);
    let res = director(&s, "hold", json!({ "version": 4, "held": true })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(on_air(&s).await["held"], true);

    // A pinned run is the key's to read, so the ticker keeps it; a take
    // leaves it, and a pin of nothing lets it go.
    let res = director(&s, "pin", json!({ "version": 5, "run": 77 })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(on_air(&s).await["pinned_run"], 77);
    let res = director(&s, "pin", json!({ "version": 6, "run": null })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(on_air(&s).await["pinned_run"].is_null());

    let res = director(
        &s,
        "preview",
        json!({ "version": 7, "shot": { "scene": "Board" } }),
    )
    .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "studio.INVALID_SCENE", "{}", res.text);

    // The log: every move, newest first, with who made it.
    let res = s
        .app
        .get_with_token(&route(s.contest, "log"), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let actions: Vec<&str> = res.body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert_eq!(
        actions,
        ["unpin", "pin", "hold", "undo", "preview", "take", "preview"]
    );
    assert_eq!(res.body["entries"][5]["shot"], team);
    assert_eq!(res.body["entries"][5]["by"], "show_admin");

    // Without edits of preview, the same length reaches further back.
    let res = s
        .app
        .get_with_token(&route(s.contest, "log?limit=5&previews=false"), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let entries = res.body["entries"].as_array().unwrap();
    let actions: Vec<_> = entries.iter().map(|e| e["action"].as_str()).collect();
    assert_eq!(actions, ["unpin", "pin", "hold", "undo", "take"].map(Some));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_contestant_never_reads_or_moves_the_show() {
    let s = setup().await;
    // A card readied in preview during the freeze is the director's, never
    // a team's: the show answers a key or staff only.
    let res = s
        .app
        .get_with_token(&route(s.contest, "show"), &s.contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    assert_eq!(res.body["code"], "studio.SHOW_HIDDEN", "{}", res.text);
    let res = s.app.get_without_token(&route(s.contest, "show")).await;
    assert_ne!(res.status, 200, "{}", res.text);
    let res = s
        .app
        .get_with_token(&route(s.contest, "show"), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    for (name, body) in [
        ("take", json!({ "version": 0 })),
        (
            "preview",
            json!({ "version": 0, "shot": { "scene": "board" } }),
        ),
        ("hold", json!({ "version": 0, "held": true })),
        ("pin", json!({ "version": 0, "run": 1 })),
    ] {
        let res = s
            .app
            .post_with_token(&route(s.contest, name), &body, &s.contestant)
            .await;
        assert_eq!(res.status, 403, "{name}: {}", res.text);
    }
    let res = s
        .app
        .get_with_token(&route(s.contest, "log"), &s.contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
}

/// An overlay hears each move on its key's stream and reads the show then.
#[tokio::test(flavor = "multi_thread")]
async fn a_take_is_heard_on_the_keys_stream() {
    let s = setup().await;
    let res = s
        .app
        .put_with_token(
            "/api/v1/admin/settings/live-updates",
            &json!({ "on": true }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    s.app.live_updates_serving().await;
    let mut stream = s
        .app
        .client
        .get(format!(
            "{}/api/v1/contests/{}/events",
            s.app.base_url, s.contest
        ))
        .header("X-Broadcast-Key", &s.key)
        .header("Accept", "text/event-stream")
        .send()
        .await
        .unwrap();
    assert_eq!(stream.status(), 200);
    let mut buffer = String::new();
    let res = director(
        &s,
        "preview",
        json!({ "version": 0, "shot": { "scene": "board" } }),
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    hear(&mut stream, &mut buffer, "\"studio.preview\"").await;
    let took = Instant::now();
    let res = director(&s, "take", json!({ "version": 1 })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    hear(&mut stream, &mut buffer, "\"studio.show\"").await;
    assert_eq!(on_air(&s).await["program"]["scene"], "board");
    println!("take to on-air read: {:?}", took.elapsed());
}

/// A show table an earlier release created, without the pin, takes the pin
/// once the plugin starts on it, and keeps the show it holds.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_over_an_earlier_show_table_adds_the_pin() {
    let s = setup().await;
    let res = director(&s, "hold", json!({ "version": 0, "held": true })).await;
    assert_eq!(res.status, 200, "{}", res.text);

    as_owner(&s, "ALTER TABLE studio_show DROP COLUMN pinned_run;").await;

    s.app.restart_plugins().await;

    let show = on_air(&s).await;
    assert_eq!(show["held"], true, "{show}");
    assert!(show["pinned_run"].is_null(), "{show}");
    let res = director(&s, "pin", json!({ "version": 1, "run": 77 })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(on_air(&s).await["pinned_run"], 77);
}

/// The role that owns the plugin's tables: only it changes them.
async fn owner(s: &Setup) -> String {
    use sea_orm::{DbBackend, FromQueryResult, Statement};

    #[derive(Debug, FromQueryResult)]
    struct Owner {
        tableowner: String,
    }
    Owner::find_by_statement(Statement::from_string(
        DbBackend::Postgres,
        "SELECT tableowner FROM pg_tables WHERE schemaname = 'plugin_studio' \
         AND tablename = 'studio_show'",
    ))
    .one(&s.app.db)
    .await
    .unwrap()
    .expect("the plugin created its tables")
    .tableowner
}

/// Runs `sql` on the plugin's tables, as their owner.
async fn as_owner(s: &Setup, sql: &str) {
    use sea_orm::ConnectionTrait;

    let owner = owner(s).await;
    s.app
        .db
        .execute_unprepared(&format!(
            "BEGIN;
             SET LOCAL ROLE \"{owner}\";
             SET LOCAL search_path TO plugin_studio;
             {sql}
             COMMIT;"
        ))
        .await
        .expect(sql);
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_is_switched_from_any_console_cuts_only_on_the_server_and_goes_off_unheard() {
    let s = setup().await;
    let board = json!({ "scene": "board", "params": {} });
    let res = director(&s, "preview", json!({ "version": 0, "shot": board })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = director(&s, "take", json!({ "version": 1 })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = director(&s, "auto/on", json!({ "version": 2 })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body["auto"]["driver"]["by"], "show_admin",
        "{}",
        res.text
    );
    // No console cuts: the routes that let one are gone.
    for gone in ["auto/cut", "auto/return", "auto/beat"] {
        let res = director(&s, gone, json!({ "version": 3, "console": "a" })).await;
        assert_eq!(res.status, 404, "{gone}: {}", res.text);
    }
    // The key reads what is on air, never who turned Auto on.
    let show = on_air(&s).await;
    assert!(show.get("auto").is_none(), "{show}");

    // An Auto cut stored with a reason of the older shape still reads, in
    // the show and in its log, as the engine's nearest reason.
    let old = r#"'{"kind": "judging", "team": 7, "name": "Seven", "problem": "C"}'::jsonb"#;
    as_owner(
        &s,
        &format!(
            "INSERT INTO studio_show_log \
               (contest_id, version, action, shot, held, at, by_user, by_name, note) \
             SELECT contest_id, version, 'auto-cut', program, false, now(), NULL, 'auto:x', \
                    jsonb_build_object('kind', 'cut', 'at_ms', 1, 'why', {old}) \
               FROM studio_show; \
             UPDATE studio_show SET auto = jsonb_set(auto, '{{last}}', \
               jsonb_build_object('kind', 'cut', 'at_ms', 1, 'why', {old}));"
        ),
    )
    .await;
    let res = s
        .app
        .get_with_token(&route(s.contest, "log?limit=1"), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body["entries"][0]["note"]["why"],
        json!({ "key": "waiting", "team": 7, "problem": "C" }),
        "{}",
        res.text
    );
    let res = s
        .app
        .get_with_token(&route(s.contest, "log/export"), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(res.text.contains(r#""key":"waiting""#), "{}", res.text);
    let res = s
        .app
        .get_with_token(&route(s.contest, "show"), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body["auto"]["last"]["why"]["key"], "waiting",
        "{}",
        res.text
    );
    let version = res.body["version"].as_i64().unwrap();

    // A minute with no suggestions: every reader sees Auto off.
    as_owner(
        &s,
        "UPDATE studio_show SET auto = jsonb_set(auto, '{driver,on_at_ms}', \
           to_jsonb((auto->'driver'->>'on_at_ms')::bigint - 60001));",
    )
    .await;
    let res = s
        .app
        .get_with_token(&route(s.contest, "show"), &s.admin)
        .await;
    assert!(res.body["auto"]["driver"].is_null(), "{}", res.text);
    assert_eq!(res.body["auto"]["last"]["reason"], "lapsed", "{}", res.text);
    // The read that found it so turned it off for good, as a move, once.
    assert_eq!(res.body["version"], version + 1, "{}", res.text);
    let res = s
        .app
        .get_with_token(&route(s.contest, "show"), &s.admin)
        .await;
    assert_eq!(res.body["version"], version + 1, "{}", res.text);
    let res = s
        .app
        .get_with_token(&route(s.contest, "log?limit=2"), &s.admin)
        .await;
    assert_eq!(
        res.body["entries"][0]["action"], "auto-lapsed",
        "{}",
        res.text
    );
    assert_ne!(
        res.body["entries"][1]["action"], "auto-lapsed",
        "{}",
        res.text
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn turning_danmaku_off_takes_it_off_air_when_another_move_lands_first() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};

    let s = setup().await;
    let switch = |on: bool| {
        let s = &s;
        async move {
            s.app
                .put_with_token(
                    &route(s.contest, "danmaku"),
                    &json!({ "enabled": on }),
                    &s.admin,
                )
                .await
        }
    };
    let res = switch(true).await;
    assert_eq!(res.status, 200, "{}", res.text);
    as_owner(
        &s,
        &format!(
            "INSERT INTO studio_danmaku_message \
               (contest_id, msg_id, open_id, uname, text, sent_at, received_at) \
             VALUES ({}, 'm1', '', 'Ada', 'AC!', 0, now());",
            s.contest
        ),
    )
    .await;
    let res = director(
        &s,
        "danmaku/preview",
        json!({ "version": 0, "msg_id": "m1" }),
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = director(&s, "take", json!({ "version": 1 })).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(on_air(&s).await["program"]["params"]["chat"]["text"], "AC!");

    // Another console's move in flight: it holds the show's row and has
    // moved its version, uncommitted.
    let other = s.app.db.begin().await.expect("begin");
    other
        .execute_unprepared(&format!(
            "SET LOCAL ROLE \"{}\";
             UPDATE plugin_studio.studio_show SET version = version + 1 \
             WHERE contest_id = {};",
            owner(&s).await,
            s.contest
        ))
        .await
        .expect("move the show");
    let off = switch(false);
    tokio::pin!(off);
    let waits_on_a_lock = || async {
        s.app
            .db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT count(*) AS n FROM pg_stat_activity \
                 WHERE datname = current_database() AND wait_event_type = 'Lock'",
            ))
            .await
            .expect("pg_stat_activity")
            .expect("a row")
            .try_get::<i64>("", "n")
            .expect("n")
            > 0
    };
    loop {
        tokio::select! {
            res = &mut off => panic!("danmaku went off past a move in flight: {}", res.text),
            waiting = waits_on_a_lock() => if waiting { break },
        }
    }
    other.commit().await.expect("commit the move");

    let res = off.await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["enabled"], false);
    let show = on_air(&s).await;
    assert!(show["program"]["params"].get("chat").is_none(), "{show}");
}
