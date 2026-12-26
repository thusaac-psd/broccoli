use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use crate::common::{Desk, E2eTestApp, ROUTES, desk};

async fn offered(station: &Desk<'_>) -> Vec<String> {
    let jobs = station.offered(&["main"], 20).await;
    jobs.iter()
        .map(|j| j["username"].as_str().expect("username").to_string())
        .collect()
}

/// The staff's view of the contest's stations.
async fn stations(app: &E2eTestApp, admin: &str, contest: i32) -> Value {
    let res = app
        .get_with_token(
            &format!("{ROUTES}/admin/stations?contest_id={contest}"),
            admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body
}

/// The contest's jobs as staff see them, narrowed by `query`.
async fn jobs(app: &E2eTestApp, admin: &str, contest: i32, query: &str) -> Vec<Value> {
    let res = app
        .get_with_token(
            &format!("{ROUTES}/admin/jobs?per_page=50&contest_id={contest}{query}"),
            admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body["data"].as_array().expect("jobs").clone()
}

async fn job(app: &E2eTestApp, admin: &str, contest: i32, id: i64) -> Value {
    let jobs = jobs(app, admin, contest, "").await;
    jobs.into_iter().find(|j| j["id"] == id).expect("the job")
}

/// A staff move on job `id`, answering the status.
async fn staff(app: &E2eTestApp, admin: &str, id: i64, action: &str, body: Value) -> u16 {
    let path = format!("{ROUTES}/admin/jobs/{id}/{action}");
    app.post_with_token(&path, &body, admin).await.status
}

/// Moves a stored time `secs` into the past, as if that long had gone by.
async fn age(app: &E2eTestApp, table: &str, column: &str, secs: i64, of: &str) {
    app.db
        .execute_unprepared(&format!(
            "UPDATE plugin_print.{table} SET {column} = {column} - INTERVAL '{secs} seconds' \
             WHERE {of}"
        ))
        .await
        .expect("age the row");
}

/// A contest whose teams sit in Hall A, Hall B and nowhere, each with a job
/// queued, and two deployment-wide stations: `a` for Hall A and `rest` for
/// the others.
async fn venue(app: &E2eTestApp) -> (String, i32) {
    let admin = app
        .create_user_with_role("venue_admin", "password", "admin")
        .await;
    let contest = app.create_contest(&admin, "Venue Cup", true, true).await;
    let res = app
        .put_with_token(
            "/api/v1/admin/plugins/print/config/print",
            &json!({ "config": { "stations": [
                { "name": "a", "token": "token-a", "rooms": ["hall a"] },
                { "name": "rest", "token": "token-rest" },
            ] } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest}/config/print/print"),
            &json!({ "config": { "enabled": true, "allow_arbitrary": true } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let mut seats = Vec::new();
    for (name, room) in [
        ("team_a", Some("Hall A")),
        ("team_b", Some("Hall B")),
        ("team_x", None),
    ] {
        let token = app
            .create_user_with_role(name, "password", "contestant")
            .await;
        let res = app
            .post_with_token(
                &format!("/api/v1/contests/{contest}/participants/bulk"),
                &json!({ "usernames": [name] }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        seats.push(json!({ "username": name, "room": room, "seat": "1" }));
        let res = app
            .post_with_token(
                &format!("{ROUTES}/contests/{contest}/jobs"),
                &json!({ "filename": "a.cpp", "language": "cpp", "source": "int main() {}" }),
                &token,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
    }
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest}/participants/seats"),
            &json!({ "seats": seats }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    (admin, contest)
}

/// A station that lists rooms prints those rooms' jobs; one that lists none
/// prints every other room's and those of teams with no room.
#[tokio::test(flavor = "multi_thread")]
async fn each_station_is_offered_the_jobs_of_its_rooms() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    venue(&app).await;
    let (a, rest) = (desk(&app, "token-a"), desk(&app, "token-rest"));
    a.ready(&["main"]).await;
    rest.ready(&["main"]).await;

    assert_eq!(offered(&a).await, ["team_a"]);
    let mut rest = offered(&rest).await;
    rest.sort();
    assert_eq!(rest, ["team_b", "team_x"]);
}

/// A printer in error takes no job; a job its station hands back returns to
/// the queue for another printer, saying why; and the staff view counts each
/// printer's pages and marks the one in trouble.
#[tokio::test(flavor = "multi_thread")]
async fn a_printer_in_trouble_takes_nothing_and_its_jobs_go_back_to_the_queue() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = venue(&app).await;
    let rest = desk(&app, "token-rest");
    let jammed = json!({ "name": "right", "state": "error", "reason": "media-jam-error" });
    rest.check_in(
        json!([{ "name": "left", "state": "ready", "os_queue": 0 }, jammed]),
        &[],
    )
    .await;
    let ids = rest.offered_ids(&["left"]).await;
    let (first, second) = (ids[0], ids[1]);

    assert_eq!(
        rest.claim(first, "right").await,
        Err(409),
        "a jammed printer takes nothing"
    );
    let claim = rest.claim(first, "left").await.expect("claimed");
    let done = json!({ "status": "done", "pages": 3 });
    assert_eq!(rest.report(first, &claim, done).await, 200);
    let claim = rest.claim(second, "left").await.expect("claimed");
    let printing = json!({ "status": "printing" });
    assert_eq!(rest.report(second, &claim, printing).await, 200);
    let returned = json!({ "status": "returned", "error": "printer 'left' in trouble" });
    for _ in 0..2 {
        assert_eq!(
            rest.report(second, &claim, returned.clone()).await,
            200,
            "a return whose answer was lost may be sent again"
        );
    }

    let returned = job(&app, &admin, contest, second).await;
    assert_eq!(returned["status"], "pending");
    assert!(returned["claimed_by"].is_null());
    assert_eq!(returned["error"], "printer 'left' in trouble");

    let view = stations(&app, &admin, contest).await;
    assert_eq!(
        view["unserved_rooms"],
        json!([]),
        "`rest` prints every other room"
    );
    let printer = |view: &Value, name: &str| {
        let stations = view["data"].as_array().expect("stations");
        let rest = stations
            .iter()
            .find(|s| s["name"] == "global/rest")
            .expect("the station");
        let printers = rest["printers"].as_array().expect("printers");
        let printer = printers.iter().find(|p| p["name"] == name);
        printer.expect("the printer").clone()
    };
    assert_eq!(printer(&view, "left")["pages_printed"], 3);
    assert_eq!(printer(&view, "left")["jobs_done"], 1);
    assert_eq!(printer(&view, "left")["stalled"], false);
    assert_eq!(printer(&view, "right")["stalled"], true);
    assert_eq!(printer(&view, "right")["reason"], "media-jam-error");
    let since = printer(&view, "right")["stalled_since"].clone();
    assert!(since.is_f64(), "{since}");
    assert_eq!(view["pending_jobs"], 2, "the returned job waits again");

    // Still jammed at the next check-in: the stall keeps its start.
    rest.check_in(json!([jammed]), &[]).await;
    let view = stations(&app, &admin, contest).await;
    assert_eq!(printer(&view, "right")["stalled_since"], since);
}

/// With every station bound to rooms, a room none of them names is unserved,
/// and so are its waiting jobs and those of a team with no room; a room a
/// station names and no team sits in is pointed out.
#[tokio::test(flavor = "multi_thread")]
async fn rooms_and_jobs_no_station_prints_are_named() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = venue(&app).await;
    let res = app
        .put_with_token(
            "/api/v1/admin/plugins/print/config/print",
            &json!({ "config": { "stations": [
                { "name": "a", "token": "token-a", "rooms": ["hall a", "Hall Z"] },
            ] } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    let unserved = |view: &Value| -> Vec<(Value, i64)> {
        let rooms = view["unserved_jobs"].as_array().expect("rooms");
        rooms
            .iter()
            .map(|r| {
                let ids = r["job_ids"].as_array().expect("job ids");
                assert_eq!(ids.len() as i64, r["jobs"].as_i64().unwrap(), "{r}");
                (r["room"].clone(), r["jobs"].as_i64().unwrap())
            })
            .collect()
    };
    let view = stations(&app, &admin, contest).await;
    assert_eq!(view["unserved_rooms"], json!(["Hall B"]));
    assert_eq!(view["rooms"], json!(["Hall A", "Hall B"]));
    let everyone = [(json!("Hall A"), 1), (json!("Hall B"), 1), (Value::Null, 1)];
    assert_eq!(unserved(&view), everyone, "no station is online");

    let a = desk(&app, "token-a");
    a.ready(&["main"]).await;
    let view = stations(&app, &admin, contest).await;
    assert_eq!(unserved(&view), everyone[1..], "Hall A is served");
    assert_eq!(view["data"][0]["empty_rooms"], json!(["Hall Z"]));

    a.check_in(json!([{ "name": "main", "state": "error" }]), &[])
        .await;
    let view = stations(&app, &admin, contest).await;
    assert_eq!(unserved(&view), everyone, "its one printer jammed");

    // Pinned to a printer that works, a job is served whatever its room.
    a.ready(&["main"]).await;
    let stuck = view["unserved_jobs"][1]["job_ids"][0].as_i64().unwrap();
    let pin = json!({ "target": { "station": "global/a", "printer": "main" } });
    assert_eq!(staff(&app, &admin, stuck, "pin", pin).await, 200);
    let view = stations(&app, &admin, contest).await;
    assert_eq!(unserved(&view), everyone[2..]);
}

/// A job printing normally cannot be sent again, but once its printer reports
/// an error staff can reprint it at once instead of waiting out the lease.
#[tokio::test(flavor = "multi_thread")]
async fn staff_reprint_a_job_stuck_on_a_jammed_printer_at_once() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = venue(&app).await;
    let rest = desk(&app, "token-rest");
    let (id, _) = printing(&rest).await;

    let listed = job(&app, &admin, contest, id).await;
    assert_eq!(listed["actions"], json!(["cancel"]));
    assert_eq!(listed["may_be_printed"], true);
    assert_eq!(
        staff(&app, &admin, id, "reprint", json!({})).await,
        409,
        "still printing"
    );

    rest.check_in(json!([{ "name": "main", "state": "error" }]), &[])
        .await;
    assert_eq!(
        job(&app, &admin, contest, id).await["actions"],
        json!(["cancel", "reprint"])
    );
    assert_eq!(staff(&app, &admin, id, "reprint", json!({})).await, 200);
}

/// The first job `station`'s printer "main" is offered, printing there, with
/// its claim.
async fn printing(station: &Desk<'_>) -> (i64, String) {
    station.ready(&["main"]).await;
    let id = station.offered_ids(&["main"]).await[0];
    let claim = station.claim(id, "main").await.expect("claimed");
    let printing = json!({ "status": "printing" });
    assert_eq!(station.report(id, &claim, printing).await, 200);
    (id, claim)
}

/// A report is about one claim. After staff send a stuck job again, what the
/// first printer says late is refused, even from the same station, and the
/// station's next check-in names the job it should take off its printer.
#[tokio::test(flavor = "multi_thread")]
async fn a_late_report_says_nothing_about_the_copy_that_follows() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = venue(&app).await;
    let rest = desk(&app, "token-rest");
    let (id, first) = printing(&rest).await;
    let ready = json!([{ "name": "main", "state": "ready" }]);
    assert!(
        rest.check_in(ready.clone(), &[(id, &first)])
            .await
            .is_empty()
    );

    rest.check_in(json!([{ "name": "main", "state": "error" }]), &[])
        .await;
    assert_eq!(staff(&app, &admin, id, "reprint", json!({})).await, 200);
    assert_eq!(
        rest.check_in(ready.clone(), &[(id, &first)]).await,
        [id],
        "sent again"
    );
    let second = rest.claim(id, "main").await.expect("claimed again");
    assert_ne!(first, second);
    for late in ["returned", "done", "failed", "printing"] {
        let late = json!({ "status": late, "pages": 1 });
        assert_eq!(rest.report(id, &first, late.clone()).await, 409, "{late}");
    }
    let listed = job(&app, &admin, contest, id).await;
    assert_eq!(listed["status"], "claimed", "the second copy is untouched");
    assert_eq!(
        rest.check_in(ready.clone(), &[(id, &first)]).await,
        [id],
        "the first claim is over"
    );
    assert!(
        rest.check_in(ready.clone(), &[(id, &second)])
            .await
            .is_empty()
    );

    assert_eq!(staff(&app, &admin, id, "cancel", json!({})).await, 200);
    assert_eq!(rest.check_in(ready, &[(id, &second)]).await, [id]);
    let done = json!({ "status": "done", "pages": 1 });
    assert_eq!(rest.report(id, &second, done).await, 409);
}

/// A claim whose answer was lost does not hold the job: its own station may
/// claim it again at once, and another once that station stopped checking in.
/// A job that reached a printer is never taken over.
#[tokio::test(flavor = "multi_thread")]
async fn a_claim_that_never_printed_is_free_for_its_station_and_for_others_once_it_is_offline() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = venue(&app).await;
    let hall = json!({ "name": "hall", "token": "token-hall" });
    let config = format!("/api/v1/contests/{contest}/config/print/print");
    let config_body = json!({ "config": {
        "enabled": true, "allow_arbitrary": true, "stations": [hall],
    } });
    let res = app.put_with_token(&config, &config_body, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let rest = desk(&app, "token-rest");
    let hall = Desk {
        contest: Some(contest),
        ..desk(&app, "token-hall")
    };
    rest.ready(&["main"]).await;
    hall.ready(&["main"]).await;

    let id = rest.offered_ids(&["main"]).await[0];
    let lost = rest.claim(id, "main").await.expect("claimed");
    assert!(!hall.offered_ids(&["main"]).await.contains(&id));
    assert_eq!(
        hall.claim(id, "main").await,
        Err(409),
        "its holder is online"
    );
    assert!(rest.offered_ids(&["main"]).await.contains(&id));
    let again = rest.claim(id, "main").await.expect("claimed again");
    assert_ne!(lost, again);
    let printing = json!({ "status": "printing" });
    assert_eq!(
        rest.report(id, &lost, printing.clone()).await,
        409,
        "one claim prints it"
    );

    age(
        &app,
        "print_station",
        "last_seen",
        60,
        "name = 'global/rest'",
    )
    .await;
    assert!(hall.offered_ids(&["main"]).await.contains(&id));
    let taken = hall.claim(id, "main").await.expect("taken over");
    assert_eq!(hall.report(id, &taken, printing.clone()).await, 200);
    assert_eq!(rest.report(id, &again, printing).await, 409);

    age(&app, "print_station", "last_seen", 60, "true").await;
    rest.ready(&["main"]).await;
    assert_eq!(rest.claim(id, "main").await, Err(409), "it is on a printer");
}

/// How long a job may print before its printer counts as stalled follows its
/// pages, and starts again when the printer finishes another job.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_job_is_not_called_stalled_while_it_prints() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = venue(&app).await;
    let rest = desk(&app, "token-rest");
    let (id, _) = printing(&rest).await;
    let stalled = || async {
        let view = stations(&app, &admin, contest).await;
        let all = view["data"].as_array().expect("stations").clone();
        let rest = all.iter().find(|s| s["name"] == "global/rest").unwrap();
        let actions = job(&app, &admin, contest, id).await["actions"].clone();
        let resend = actions == json!(["cancel", "reprint"]);
        assert_eq!(rest["printers"][0]["stalled"], json!(resend));
        resend
    };
    let this = format!("id = {id}");
    age(&app, "print_job", "claimed_at", 400, &this).await;
    assert!(stalled().await, "one page in 400 s");

    app.db
        .execute_unprepared(&format!(
            "UPDATE plugin_print.print_job SET pages_est = 40 WHERE {this}"
        ))
        .await
        .expect("a long job");
    assert!(!stalled().await, "40 pages take a while");
    age(&app, "print_job", "claimed_at", 600, &this).await;
    assert!(stalled().await, "40 pages in 1000 s");

    let other = rest.offered_ids(&["main"]).await[0];
    let claim = rest.claim(other, "main").await.expect("claimed");
    let done = json!({ "status": "done", "pages": 1 });
    assert_eq!(rest.report(other, &claim, done).await, 200);
    assert!(!stalled().await, "the printer just finished a job");
}

/// Two stations may each have a "main": a pin names the station too.
#[tokio::test(flavor = "multi_thread")]
async fn a_pin_means_one_stations_printer() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = venue(&app).await;
    let (a, rest) = (desk(&app, "token-a"), desk(&app, "token-rest"));
    a.ready(&["main"]).await;
    rest.ready(&["main", "spare"]).await;
    let id = rest.offered_ids(&["main"]).await[0];

    let pin = json!({ "target": { "station": "global/a", "printer": "main" } });
    assert_eq!(staff(&app, &admin, id, "pin", pin).await, 200);
    assert!(!rest.offered_ids(&["main"]).await.contains(&id));
    assert_eq!(rest.claim(id, "main").await, Err(409));
    let listed = job(&app, &admin, contest, id).await;
    assert_eq!(listed["target_station"], "global/a");
    assert_eq!(listed["target_printer"], "main");
    assert!(a.offered_ids(&["main"]).await.contains(&id));
    a.claim(id, "main").await.expect("claimed where pinned");
}

/// Jobs pinned to a busy printer never fill the list another, free printer
/// picks from, whether the busy one is asked for or not.
#[tokio::test(flavor = "multi_thread")]
async fn a_pile_pinned_to_one_printer_starves_no_other() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = venue(&app).await;
    let rest = desk(&app, "token-rest");
    rest.ready(&["busy", "idle"]).await;
    let mut ids = rest.offered_ids(&["idle"]).await;
    let last = ids.pop().expect("the newest job");
    let pin = json!({ "target": { "station": "global/rest", "printer": "busy" } });
    for id in jobs(&app, &admin, contest, "").await {
        let id = id["id"].as_i64().unwrap();
        if id != last {
            assert_eq!(staff(&app, &admin, id, "pin", pin.clone()).await, 200);
        }
    }

    assert_eq!(rest.offered_ids(&["idle"]).await, [last]);
    let both: Vec<_> = rest.offered(&["busy", "idle"], 1).await;
    assert_eq!(both.len(), 2, "one for each: {both:?}");
    assert!(both.iter().any(|j| j["id"] == last), "{both:?}");
}

/// A deployment-wide station with no rooms leaves to a contest's own station
/// the rooms that station lists, in that contest alone.
#[tokio::test(flavor = "multi_thread")]
async fn a_station_with_no_rooms_leaves_a_contest_the_rooms_its_stations_list() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = venue(&app).await;
    let rest = desk(&app, "token-rest");
    rest.ready(&["main"]).await;
    let mut teams = offered(&rest).await;
    teams.sort();
    assert_eq!(teams, ["team_b", "team_x"]);
    let hall_b = jobs(&app, &admin, contest, "&room=hall%20b").await[0]["id"]
        .as_i64()
        .unwrap();

    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest}/config/print/print"),
            &json!({ "config": { "enabled": true, "allow_arbitrary": true, "stations": [
                { "name": "b", "token": "token-b", "rooms": [" HALL B "] },
            ] } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(offered(&rest).await, ["team_x"]);
    assert_eq!(rest.claim(hall_b, "main").await, Err(409));
    let view = stations(&app, &admin, contest).await;
    let waiting: Vec<_> = view["unserved_jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["room"].clone())
        .collect();
    assert_eq!(waiting, ["Hall A", "Hall B"], "neither station is online");
    let b = Desk {
        contest: Some(contest),
        ..desk(&app, "token-b")
    };
    b.ready(&["main"]).await;
    assert_eq!(offered(&b).await, ["team_b"]);
}

/// The list holds the stations configured for the contest or everywhere and
/// any other that still holds its jobs, not each that ever checked in.
#[tokio::test(flavor = "multi_thread")]
async fn a_station_no_longer_configured_leaves_the_list_once_it_holds_nothing() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = venue(&app).await;
    let elsewhere = app.create_contest(&admin, "Other Cup", true, true).await;
    let rest = desk(&app, "token-rest");
    let (id, _) = printing(&rest).await;
    let res = app
        .put_with_token(
            "/api/v1/admin/plugins/print/config/print",
            &json!({ "config": { "stations": [] } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    let names = |view: Value| -> Vec<String> {
        let stations = view["data"].as_array().unwrap().clone();
        stations
            .iter()
            .map(|s| s["name"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(
        names(stations(&app, &admin, contest).await),
        ["global/rest"],
        "it holds a job"
    );
    assert!(names(stations(&app, &admin, elsewhere).await).is_empty());
    assert_eq!(staff(&app, &admin, id, "cancel", json!({})).await, 200);
    assert!(names(stations(&app, &admin, contest).await).is_empty());
}

/// Staff and the printout read a contestant's name as their account has it
/// now, beside the login, and the search finds either.
#[tokio::test(flavor = "multi_thread")]
async fn a_job_carries_its_contestants_name_and_login() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = venue(&app).await;
    app.db
        .execute_unprepared(
            "UPDATE \"user\" SET display_name = 'Peking University 1' WHERE username = 'team_b'",
        )
        .await
        .expect("name the team");

    let rest = desk(&app, "token-rest");
    rest.ready(&["main"]).await;
    let offered = rest.offered(&["main"], 20).await;
    let named = |jobs: &[Value]| {
        let job = jobs.iter().find(|j| j["username"] == "team_b").unwrap();
        job["display_name"].clone()
    };
    assert_eq!(named(&offered), "Peking University 1");
    for term in ["peking", "team_b"] {
        let found = jobs(&app, &admin, contest, &format!("&search={term}")).await;
        assert_eq!(found.len(), 1, "{term}: {found:?}");
        assert_eq!(named(&found), "Peking University 1");
    }
}

/// The room filter matches a room whole, in any spelling.
#[tokio::test(flavor = "multi_thread")]
async fn the_room_filter_matches_the_whole_room() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = venue(&app).await;
    let teams =
        |jobs: Vec<Value>| -> Vec<Value> { jobs.iter().map(|j| j["username"].clone()).collect() };
    let in_room = |room: &'static str| jobs(&app, &admin, contest, room);
    assert_eq!(teams(in_room("&room=hall%20a").await), ["team_a"]);
    assert!(teams(in_room("&room=Hall").await).is_empty());
}

/// A failed job says whether a copy may be on paper, and counts for staff
/// until they deal with it. A contestant sees how many wait before theirs.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_job_says_whether_it_may_be_on_paper() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest) = venue(&app).await;
    let rest = desk(&app, "token-rest");
    for doubtful in [false, true] {
        let (id, claim) = printing(&rest).await;
        let failed = json!({
            "status": "failed", "error": "stuck in the queue", "may_be_printed": doubtful,
        });
        assert_eq!(rest.report(id, &claim, failed).await, 200);
        let listed = job(&app, &admin, contest, id).await;
        assert_eq!(listed["may_be_printed"], doubtful);
        assert_eq!(listed["error"], "stuck in the queue");
        assert_eq!(stations(&app, &admin, contest).await["failed_jobs"], 1);
        assert_eq!(staff(&app, &admin, id, "reprint", json!({})).await, 200);
        let listed = job(&app, &admin, contest, id).await;
        assert_eq!(listed["may_be_printed"], false);
        assert!(listed["error"].is_null());
        assert_eq!(staff(&app, &admin, id, "cancel", json!({})).await, 200);
    }
}

/// A contestant sees how many jobs wait before theirs for the same printers.
#[tokio::test(flavor = "multi_thread")]
async fn a_contestant_sees_how_many_wait_before_them() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (_, contest) = venue(&app).await;
    for (team, ahead) in [("team_a", 0), ("team_b", 0), ("team_x", 1)] {
        let login = json!({ "username": team, "password": "password" });
        let res = app.post_without_token("/api/v1/auth/login", &login).await;
        let token = res.body["token"].as_str().expect("a token").to_string();
        let res = app
            .get_with_token(&format!("{ROUTES}/jobs/mine?contest_id={contest}"), &token)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["data"][0]["ahead"], ahead, "{team}: {}", res.text);
    }
}
