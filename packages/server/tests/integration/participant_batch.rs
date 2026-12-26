//! Batch changes to a contest's participants: previews change nothing,
//! applied batches change exactly what they previewed, and an undo puts
//! everyone back once.

use crate::common::{TestApp, routes};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{Value, json};
use server::entity::{contest_user, user};

fn batch_path(contest_id: i32) -> String {
    format!("{}/{contest_id}/participants/batch", routes::CONTESTS)
}

fn batches_path(contest_id: i32) -> String {
    format!("{}/{contest_id}/participants/batches", routes::CONTESTS)
}

fn undo_path(contest_id: i32, batch_id: i64) -> String {
    format!("{}/{batch_id}/undo", batches_path(contest_id))
}

async fn user_id(app: &TestApp, username: &str) -> i32 {
    user::Entity::find()
        .filter(user::Column::Username.eq(username))
        .one(&app.db)
        .await
        .unwrap()
        .expect("user exists")
        .id
}

async fn enrolled(app: &TestApp, contest_id: i32) -> Vec<contest_user::Model> {
    let mut rows = contest_user::Entity::find()
        .filter(contest_user::Column::ContestId.eq(contest_id))
        .all(&app.db)
        .await
        .unwrap();
    rows.sort_by_key(|r| r.user_id);
    rows
}

fn names(list: &Value) -> Vec<String> {
    let mut out: Vec<String> = list
        .as_array()
        .expect("an array")
        .iter()
        .map(|v| v["username"].as_str().expect("a username").to_string())
        .collect();
    out.sort();
    out
}

/// An admin, a contest and `n` contestant accounts `p1`..`pn`.
async fn setup(app: &TestApp, tag: &str, n: usize) -> (String, i32, Vec<String>) {
    let admin = app
        .create_user_with_role(&format!("admin_{tag}"), "pass1234", "admin")
        .await;
    let cid = app.create_contest(&admin, "Batch", false, false).await;
    let mut users = Vec::new();
    for i in 1..=n {
        let name = format!("{tag}_p{i}");
        app.create_authenticated_user(&name, "pass1234").await;
        users.push(name);
    }
    (admin, cid, users)
}

#[tokio::test]
async fn an_enrolment_previews_applies_and_undoes_once() {
    let app = TestApp::spawn().await;
    let (admin, cid, users) = setup(&app, "pbe", 3).await;
    let request = |dry_run: bool| {
        json!({
            "targets": {"by": "usernames", "usernames": [&users[0], &users[1], " PBE_P1 ", "nobody_here"]},
            "action": {"kind": "enroll"},
            "dry_run": dry_run,
        })
    };

    let preview = app
        .post_with_token(&batch_path(cid), &request(true), &admin)
        .await;
    assert_eq!(preview.status, 200, "{}", preview.text);
    assert_eq!(preview.body["applied"], false);
    assert_eq!(names(&preview.body["changes"]), vec!["pbe_p1", "pbe_p2"]);
    assert_eq!(preview.body["not_found"], json!(["nobody_here"]));
    assert!(
        enrolled(&app, cid).await.is_empty(),
        "a preview changes nothing"
    );

    let applied = app
        .post_with_token(&batch_path(cid), &request(false), &admin)
        .await;
    assert_eq!(applied.status, 200, "{}", applied.text);
    assert_eq!(applied.body["applied"], true);
    assert_eq!(names(&applied.body["changes"]), vec!["pbe_p1", "pbe_p2"]);
    let batch_id = applied.body["batch_id"].as_i64().expect("a batch id");
    assert_eq!(enrolled(&app, cid).await.len(), 2);

    // Running it again changes no one.
    let again = app
        .post_with_token(&batch_path(cid), &request(false), &admin)
        .await;
    assert!(again.body["changes"].as_array().unwrap().is_empty());
    assert_eq!(names(&again.body["unchanged"]), vec!["pbe_p1", "pbe_p2"]);
    assert_eq!(again.body["batch_id"], Value::Null);

    let history = app.get_with_token(&batches_path(cid), &admin).await;
    assert_eq!(history.status, 200, "{}", history.text);
    assert_eq!(history.body["data"].as_array().unwrap().len(), 1);
    assert_eq!(history.body["data"][0]["action"], json!({"kind": "enroll"}));
    assert_eq!(history.body["data"][0]["changed"], 2);
    assert_eq!(history.body["data"][0]["can_undo"], true);

    let undo_preview = app
        .post_with_token(&undo_path(cid, batch_id), &json!({"dry_run": true}), &admin)
        .await;
    assert_eq!(undo_preview.status, 200, "{}", undo_preview.text);
    assert_eq!(
        names(&undo_preview.body["changes"]),
        vec!["pbe_p1", "pbe_p2"]
    );
    assert_eq!(
        enrolled(&app, cid).await.len(),
        2,
        "a preview changes nothing"
    );

    let undone = app
        .post_with_token(&undo_path(cid, batch_id), &json!({}), &admin)
        .await;
    assert_eq!(undone.status, 200, "{}", undone.text);
    assert!(enrolled(&app, cid).await.is_empty());

    let twice = app
        .post_with_token(&undo_path(cid, batch_id), &json!({}), &admin)
        .await;
    assert_eq!(twice.status, 409, "{}", twice.text);

    let history = app.get_with_token(&batches_path(cid), &admin).await;
    let undo_id = undone.body["batch_id"].as_i64().unwrap();
    assert_eq!(history.body["data"][0]["id"], undo_id);
    assert_eq!(history.body["data"][0]["undoes"], batch_id);
    assert_eq!(history.body["data"][1]["undone_by"], undo_id);
    assert_eq!(history.body["data"][1]["can_undo"], false);
}

#[tokio::test]
async fn an_unenrolment_keeps_participants_with_their_own_time_and_undoes_with_seats_and_members() {
    let app = TestApp::spawn().await;
    let (admin, cid, users) = setup(&app, "pbu", 3).await;
    app.post_with_token(
        &routes::contest_participants_bulk(cid),
        &json!({"usernames": users}),
        &admin,
    )
    .await;
    let p1 = user_id(&app, "pbu_p1").await;
    let p3 = user_id(&app, "pbu_p3").await;
    let seat = app
        .put_with_token(
            &format!("{}/{p1}/seat", routes::contest_participants(cid)),
            &json!({"room": "Hall A", "seat": "A1", "machine": "lab-a-01"}),
            &admin,
        )
        .await;
    assert_eq!(seat.status, 200, "{}", seat.text);
    let members = app
        .put_with_token(
            &format!("{}/{p1}/members", routes::contest_participants(cid)),
            &json!({"members": ["Alice", "Bob"]}),
            &admin,
        )
        .await;
    assert_eq!(members.status, 200, "{}", members.text);
    let extra = app
        .post_with_token(
            &format!("{}/time", routes::contest_participants(cid)),
            &json!({
                "user_ids": [p3],
                "change": {"action": "add_extra_time", "seconds": 600},
                "reason": "test",
            }),
            &admin,
        )
        .await;
    assert_eq!(extra.status, 200, "{}", extra.text);
    let before = enrolled(&app, cid).await;

    let applied = app
        .post_with_token(
            &batch_path(cid),
            &json!({
                "targets": {"by": "search", "search": ""},
                "action": {"kind": "unenroll"},
            }),
            &admin,
        )
        .await;
    assert_eq!(applied.status, 200, "{}", applied.text);
    assert_eq!(names(&applied.body["changes"]), vec!["pbu_p1", "pbu_p2"]);
    assert_eq!(applied.body["kept"][0]["username"], "pbu_p3");
    assert_eq!(applied.body["kept"][0]["reason"], "has_activity");
    let left = enrolled(&app, cid).await;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].user_id, p3);

    let batch_id = applied.body["batch_id"].as_i64().unwrap();
    let undone = app
        .post_with_token(&undo_path(cid, batch_id), &json!({}), &admin)
        .await;
    assert_eq!(undone.status, 200, "{}", undone.text);
    assert_eq!(
        enrolled(&app, cid).await,
        before,
        "everyone is back as they were"
    );
}

#[tokio::test]
async fn seats_and_rooms_change_for_everyone_picked_and_go_back_on_undo() {
    let app = TestApp::spawn().await;
    let (admin, cid, users) = setup(&app, "pbs", 3).await;
    app.post_with_token(
        &routes::contest_participants_bulk(cid),
        &json!({"usernames": [&users[0], &users[1]]}),
        &admin,
    )
    .await;
    let p1 = user_id(&app, "pbs_p1").await;
    let p2 = user_id(&app, "pbs_p2").await;
    let p3 = user_id(&app, "pbs_p3").await;
    app.put_with_token(
        &format!("{}/{p1}/seat", routes::contest_participants(cid)),
        &json!({"room": "Hall A", "seat": "A1"}),
        &admin,
    )
    .await;

    let moved = app
        .post_with_token(
            &batch_path(cid),
            &json!({
                "targets": {"by": "user_ids", "user_ids": [p1, p2, p3]},
                "action": {"kind": "move_room", "room": "  Hall B "},
            }),
            &admin,
        )
        .await;
    assert_eq!(moved.status, 200, "{}", moved.text);
    assert_eq!(moved.body["kept"][0]["username"], "pbs_p3");
    assert_eq!(moved.body["kept"][0]["reason"], "not_enrolled");
    let rows = enrolled(&app, cid).await;
    let seat_of = |id: i32| {
        rows.iter()
            .find(|r| r.user_id == id)
            .map(|r| (r.room.clone(), r.seat.clone()))
            .unwrap()
    };
    assert_eq!(seat_of(p1), (Some("Hall B".into()), Some("A1".into())));
    assert_eq!(seat_of(p2), (Some("Hall B".into()), None));

    let cleared = app
        .post_with_token(
            &batch_path(cid),
            &json!({
                "targets": {"by": "search", "search": "hall b"},
                "action": {"kind": "set_seat", "room": "", "seat": null},
            }),
            &admin,
        )
        .await;
    assert_eq!(cleared.status, 200, "{}", cleared.text);
    assert_eq!(cleared.body["changes"].as_array().unwrap().len(), 2);
    assert!(
        enrolled(&app, cid)
            .await
            .iter()
            .all(|r| r.room.is_none() && r.seat.is_none())
    );

    for batch in [&cleared, &moved] {
        let id = batch.body["batch_id"].as_i64().unwrap();
        let undone = app
            .post_with_token(&undo_path(cid, id), &json!({}), &admin)
            .await;
        assert_eq!(undone.status, 200, "{}", undone.text);
    }
    let rows = enrolled(&app, cid).await;
    let p1_row = rows.iter().find(|r| r.user_id == p1).unwrap();
    assert_eq!(
        (p1_row.room.as_deref(), p1_row.seat.as_deref()),
        (Some("Hall A"), Some("A1"))
    );
    let p2_row = rows.iter().find(|r| r.user_id == p2).unwrap();
    assert_eq!(
        (p2_row.room.as_deref(), p2_row.seat.as_deref()),
        (None, None)
    );
}

#[tokio::test]
async fn enrolling_by_search_needs_a_term() {
    let app = TestApp::spawn().await;
    let (admin, cid, _) = setup(&app, "pbt", 2).await;
    let blank = app
        .post_with_token(
            &batch_path(cid),
            &json!({"targets": {"by": "search", "search": " "}, "action": {"kind": "enroll"}}),
            &admin,
        )
        .await;
    assert_eq!(blank.status, 400, "{}", blank.text);

    let found = app
        .post_with_token(
            &batch_path(cid),
            &json!({
                "targets": {"by": "search", "search": "PBT_P"},
                "action": {"kind": "enroll"},
                "dry_run": true,
            }),
            &admin,
        )
        .await;
    assert_eq!(found.status, 200, "{}", found.text);
    assert_eq!(names(&found.body["changes"]), vec!["pbt_p1", "pbt_p2"]);
}

#[tokio::test]
async fn a_contestant_cannot_run_or_read_batches() {
    let app = TestApp::spawn().await;
    let (_, cid, _) = setup(&app, "pbc", 0).await;
    let contestant = app.create_authenticated_user("pbc_self", "pass1234").await;
    let run = app
        .post_with_token(
            &batch_path(cid),
            &json!({
                "targets": {"by": "usernames", "usernames": ["pbc_self"]},
                "action": {"kind": "enroll"},
            }),
            &contestant,
        )
        .await;
    assert_eq!(run.status, 403, "{}", run.text);
    let list = app.get_with_token(&batches_path(cid), &contestant).await;
    assert_eq!(list.status, 403, "{}", list.text);
    let undo = app
        .post_with_token(&undo_path(cid, 1), &json!({}), &contestant)
        .await;
    assert_eq!(undo.status, 403, "{}", undo.text);
}

#[tokio::test]
async fn the_roster_filters_narrow_the_list_and_a_search_batch_alike() {
    use sea_orm::{ActiveModelTrait, Set};

    let app = TestApp::spawn().await;
    let (admin, cid, users) = setup(&app, "prf", 4).await;
    let enrol = app
        .post_with_token(
            &batch_path(cid),
            &json!({
                "targets": {"by": "usernames", "usernames": users},
                "action": {"kind": "enroll"},
            }),
            &admin,
        )
        .await;
    assert_eq!(enrol.status, 200, "{}", enrol.text);
    let [p1, p2, p3, _p4] = [
        user_id(&app, &users[0]).await,
        user_id(&app, &users[1]).await,
        user_id(&app, &users[2]).await,
        user_id(&app, &users[3]).await,
    ];
    let row = |user_id: i32| contest_user::ActiveModel {
        contest_id: Set(cid),
        user_id: Set(user_id),
        ..Default::default()
    };
    let mut seated = row(p1);
    seated.seat = Set(Some("A1".into()));
    seated.update(&app.db).await.unwrap();
    let mut late = row(p2);
    late.extra_seconds = Set(600);
    late.update(&app.db).await.unwrap();
    let mut team = row(p3);
    team.members = Set(contest_user::ParticipantMembers(vec!["Ada".into()]));
    team.disqualified_at = Set(Some(chrono::Utc::now()));
    team.update(&app.db).await.unwrap();

    let roster = |query: &str| format!("{}/{cid}/participants/roster?{query}", routes::CONTESTS);
    for (query, expected) in [
        ("seated=true", vec![&users[0]]),
        ("time_adjusted=true", vec![&users[1]]),
        ("disqualified=true&has_members=true", vec![&users[2]]),
        (
            "seated=false&time_adjusted=false&disqualified=false",
            vec![&users[3]],
        ),
    ] {
        let res = app.get_with_token(&roster(query), &admin).await;
        assert_eq!(res.status, 200, "{}", res.text);
        let expected: Vec<String> = expected.into_iter().cloned().collect();
        assert_eq!(names(&res.body["data"]), expected, "{query}");
    }

    let moved = app
        .post_with_token(
            &batch_path(cid),
            &json!({
                "targets": {"by": "search", "search": "", "seated": false},
                "action": {"kind": "move_room", "room": "Hall C"},
            }),
            &admin,
        )
        .await;
    assert_eq!(moved.status, 200, "{}", moved.text);
    let rooms: Vec<_> = enrolled(&app, cid)
        .await
        .into_iter()
        .map(|r| (r.user_id, r.room))
        .collect();
    for (user, room) in rooms {
        assert_eq!(room.is_some(), user != p1, "user {user}");
    }
}

#[tokio::test]
async fn a_batch_by_search_reaches_only_the_room_it_names() {
    let app = TestApp::spawn().await;
    let (admin, cid, users) = setup(&app, "pbr", 3).await;
    app.post_with_token(
        &routes::contest_participants_bulk(cid),
        &json!({"usernames": users}),
        &admin,
    )
    .await;
    let seated = app
        .put_with_token(
            &format!("{}/seats", routes::contest_participants(cid)),
            &json!({"seats": [
                {"username": &users[0], "room": "Hall A", "seat": "1"},
                {"username": &users[1], "room": "Hall B", "seat": "1"},
            ]}),
            &admin,
        )
        .await;
    assert_eq!(seated.status, 200, "{}", seated.text);

    for (room, expected) in [("Hall A", &users[0]), ("", &users[2])] {
        let preview = app
            .post_with_token(
                &batch_path(cid),
                &json!({
                    "targets": {"by": "search", "search": "", "room": room},
                    "action": {"kind": "move_room", "room": "Hall Z"},
                    "dry_run": true,
                }),
                &admin,
            )
            .await;
        assert_eq!(preview.status, 200, "{}", preview.text);
        assert_eq!(
            names(&preview.body["changes"]),
            vec![expected.clone()],
            "room {room:?}"
        );
    }
}

/// Seats the participants `rows` names, through the seat plan.
async fn seat(app: &TestApp, admin: &str, cid: i32, rows: Value) {
    let res = app
        .put_with_token(
            &format!("{}/seats", routes::contest_participants(cid)),
            &json!({ "seats": rows }),
            admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
}

/// Where each participant of `cid` sits, in user id order: room, seat and
/// machine.
async fn places(app: &TestApp, cid: i32) -> Vec<Value> {
    enrolled(app, cid)
        .await
        .into_iter()
        .map(|r| json!([r.room, r.seat, r.machine]))
        .collect()
}

/// The roster page and a batch by search find the same participants: what
/// staff see listed is what "select all matching" changes.
#[tokio::test]
async fn a_batch_by_search_reaches_everyone_the_roster_search_lists() {
    let app = TestApp::spawn().await;
    let (admin, cid, users) = setup(&app, "pbq", 8).await;
    app.post_with_token(
        &routes::contest_participants_bulk(cid),
        &json!({"usernames": users}),
        &admin,
    )
    .await;
    seat(
        &app,
        &admin,
        cid,
        json!([
            {"username": &users[0], "organization": "Needle_ University"},
            {"username": &users[1], "room": "needle_ hall"},
            {"username": &users[2], "seat": "NEEDLE_1"},
            {"username": &users[3], "members": ["Ann Needle_"]},
            {"username": &users[4], "machine": "needle_-01"},
            {"username": &users[5], "short_name": "NEEDLE_-1"},
            {"username": &users[6], "organization": "Needle University"},
        ]),
    )
    .await;

    let listed = app
        .get_with_token(
            &format!(
                "{}/roster?search=needle_",
                routes::contest_participants(cid)
            ),
            &admin,
        )
        .await;
    assert_eq!(listed.status, 200, "{}", listed.text);
    assert_eq!(names(&listed.body["data"]), users[..6]);
    let preview = app
        .post_with_token(
            &batch_path(cid),
            &json!({
                "targets": {"by": "search", "search": "needle_"},
                "action": {"kind": "move_room", "room": "Hall Z"},
                "dry_run": true,
            }),
            &admin,
        )
        .await;
    assert_eq!(preview.status, 200, "{}", preview.text);
    assert_eq!(names(&preview.body["changes"]), users[..6]);
}

/// Clearing a seat gives the desk's machine up with it, so the next team
/// there does not share a hostname; moving rooms keeps the machine. Both go
/// back on undo.
#[tokio::test]
async fn clearing_a_seat_clears_its_machine_and_undo_gives_it_back() {
    let app = TestApp::spawn().await;
    let (admin, cid, users) = setup(&app, "pbm", 2).await;
    app.post_with_token(
        &routes::contest_participants_bulk(cid),
        &json!({"usernames": users}),
        &admin,
    )
    .await;
    // The second has a machine and no seat: clearing changes them too.
    seat(
        &app,
        &admin,
        cid,
        json!([
            {"username": &users[0], "room": "Hall A", "seat": "A1", "machine": "lab-01"},
            {"username": &users[1], "machine": "lab-02"},
        ]),
    )
    .await;
    let run = async |action: Value| {
        let res = app
            .post_with_token(
                &batch_path(cid),
                &json!({
                    "targets": {"by": "usernames", "usernames": users},
                    "action": action,
                }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        res.body
    };

    run(json!({"kind": "move_room", "room": "Hall B"})).await;
    assert_eq!(
        places(&app, cid).await,
        [
            json!(["Hall B", "A1", "lab-01"]),
            json!(["Hall B", null, "lab-02"])
        ]
    );

    let cleared = run(json!({"kind": "set_seat", "room": null, "seat": null})).await;
    assert_eq!(
        cleared["changes"][0]["before"],
        json!({"room": "Hall B", "seat": "A1", "machine": "lab-01"})
    );
    assert_eq!(
        cleared["changes"][0]["after"],
        json!({"room": null, "seat": null, "machine": null})
    );
    assert_eq!(
        places(&app, cid).await,
        [json!([null, null, null]), json!([null, null, null])]
    );

    let undone = app
        .post_with_token(
            &undo_path(cid, cleared["batch_id"].as_i64().unwrap()),
            &json!({}),
            &admin,
        )
        .await;
    assert_eq!(undone.status, 200, "{}", undone.text);
    assert_eq!(
        places(&app, cid).await,
        [
            json!(["Hall B", "A1", "lab-01"]),
            json!(["Hall B", null, "lab-02"])
        ]
    );
}

/// An undo puts back only whoever still sits where the batch put them: a
/// team staff moved again since stays, reported as `moved_since`, and one
/// already back is unchanged.
#[tokio::test]
async fn an_undo_keeps_a_team_moved_again_since() {
    let app = TestApp::spawn().await;
    let (admin, cid, users) = setup(&app, "pbu", 3).await;
    app.post_with_token(
        &routes::contest_participants_bulk(cid),
        &json!({"usernames": users}),
        &admin,
    )
    .await;
    let rows: Vec<Value> = (0..3)
        .map(|i| json!({"username": &users[i], "room": "Hall A", "seat": format!("A{i}")}))
        .collect();
    seat(&app, &admin, cid, json!(rows)).await;
    let moved = app
        .post_with_token(
            &batch_path(cid),
            &json!({
                "targets": {"by": "usernames", "usernames": users},
                "action": {"kind": "move_room", "room": "Hall B"},
            }),
            &admin,
        )
        .await;
    assert_eq!(moved.status, 200, "{}", moved.text);
    seat(
        &app,
        &admin,
        cid,
        json!([
            {"username": &users[1], "seat": "C9"},
            {"username": &users[2], "room": "Hall A"},
        ]),
    )
    .await;

    let undo = undo_path(cid, moved.body["batch_id"].as_i64().unwrap());
    for dry_run in [true, false] {
        let res = app
            .post_with_token(&undo, &json!({ "dry_run": dry_run }), &admin)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(names(&res.body["changes"]), users[..1]);
        assert_eq!(names(&res.body["kept"]), users[1..2]);
        assert_eq!(res.body["kept"][0]["reason"], "moved_since");
        assert_eq!(names(&res.body["unchanged"]), users[2..]);
    }
    assert_eq!(
        places(&app, cid).await,
        [
            json!(["Hall A", "A0", null]),
            json!(["Hall B", "C9", null]),
            json!(["Hall A", "A2", null]),
        ]
    );
}

/// A batch whose stored undo this build cannot read is refused as one that
/// cannot be undone, not as a fault of the server.
#[tokio::test]
async fn a_batch_whose_undo_cannot_be_read_says_it_cannot_be_undone() {
    use sea_orm::{ActiveModelTrait, Set};
    use server::entity::participant_batch;

    let app = TestApp::spawn().await;
    let (admin, cid, users) = setup(&app, "pbu", 1).await;
    let uid = user_id(&app, &users[0]).await;
    let batch = |undo: Option<Value>| participant_batch::ActiveModel {
        contest_id: Set(cid),
        action: Set(Some(
            json!({"kind": "set_seat", "room": "Hall A", "seat": "A1"}),
        )),
        changed: Set(1),
        undo: Set(undo),
        created_at: Set(chrono::Utc::now()),
        ..Default::default()
    };
    for undo in [
        Some(json!({"op": "reseat", "rows": [{"user_id": uid, "room": null, "seat": "B1"}]})),
        None,
    ] {
        let stored = batch(undo).insert(&app.db).await.unwrap();
        for dry_run in [true, false] {
            let res = app
                .post_with_token(
                    &undo_path(cid, stored.id),
                    &json!({"dry_run": dry_run}),
                    &admin,
                )
                .await;
            assert_eq!(res.status, 400, "{}", res.text);
            assert_eq!(res.body["code"], "VALIDATION_ERROR");
            assert_eq!(res.body["message"], "This batch cannot be undone");
        }
    }
}
