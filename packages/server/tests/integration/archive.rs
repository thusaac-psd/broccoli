//! `server::archive`: an export holds every record of its contests in a zip
//! a person can read, with checksums; only `contest:export` reaches it; a
//! deleted archive frees its file; an export whose server stops is taken
//! by another; a plugin adds its records only through `[server.archive]`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::common::{TestApp, routes};

const ARCHIVES: &str = "/api/v1/archives";

async fn exec(app: &TestApp, sql: &str) {
    app.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

async fn int(app: &TestApp, sql: &str) -> i64 {
    let row = app
        .db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
        .expect("one row");
    row.try_get_by_index::<i64>(0)
        .or_else(|_| row.try_get_by_index::<i32>(0).map(i64::from))
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
}

async fn user_id(app: &TestApp, username: &str) -> i64 {
    int(
        app,
        &format!("SELECT id FROM \"user\" WHERE username = '{username}'"),
    )
    .await
}

/// Run every queued export on this server.
async fn run_exports(app: &TestApp) {
    while server::archive::job::run_next(&app.state, "archive-test-server")
        .await
        .expect("run an export")
    {}
}

/// The archive's files, by path.
fn unzip(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a zip");
    let mut files = BTreeMap::new();
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).unwrap();
        let mut content = Vec::new();
        file.read_to_end(&mut content).unwrap();
        let name = file.name().unwrap().to_string();
        files.insert(name, content);
    }
    files
}

fn text(files: &BTreeMap<String, Vec<u8>>, path: &str) -> String {
    String::from_utf8(
        files
            .get(path)
            .unwrap_or_else(|| panic!("no {path} in {:#?}", files.keys()))
            .clone(),
    )
    .unwrap()
}

fn jsonl(files: &BTreeMap<String, Vec<u8>>, path: &str) -> Vec<Value> {
    text(files, path)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

async fn download(app: &TestApp, token: &str, id: i64) -> Vec<u8> {
    let link = app
        .post_with_token(&format!("{ARCHIVES}/{id}/download"), &json!({}), token)
        .await;
    assert_eq!(link.status, 200, "{}", link.text);
    let ticket = link.body["ticket"].as_str().unwrap();
    let url = format!("{ARCHIVES}/{id}/file?ticket={ticket}");
    let res = app.client.get(app.url(&url)).send().await.unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(
        res.headers()["content-type"].to_str().unwrap(),
        "application/zip"
    );
    assert!(
        res.headers()["content-disposition"]
            .to_str()
            .unwrap()
            .starts_with("attachment;")
    );
    res.bytes().await.unwrap().to_vec()
}

/// A contest with two problems (one test inline, one in blob storage, an
/// attachment and a checker source), two contestants, three submissions (one
/// rejudged, with per-test results), and a clarification with a reply.
/// Returns the admin's token and the contest id.
async fn seed(app: &TestApp) -> (String, i64) {
    let admin = app
        .create_user_with_role("archive_admin", "pass1234", "admin")
        .await;
    let alice = app
        .create_user_with_role("alice", "pass1234", "contestant")
        .await;
    let _bob = app
        .create_user_with_role("bob", "pass1234", "contestant")
        .await;
    let contest = app
        .create_contest(&admin, "Day 1: Finals", true, false)
        .await;
    // Inserted directly: a server with plugins loaded may have no problem
    // types to create one with.
    let problem = |title: &str| {
        format!(
            "INSERT INTO problem (title, content, time_limit, memory_limit, problem_type, \
             default_contest_type, checker_format, is_public, show_test_details, created_at, \
             updated_at) VALUES ('{title}', 'Read two numbers.', 1000, 262144, 'standard', \
             'standard', 'exact', TRUE, FALSE, NOW(), NOW()) RETURNING id"
        )
    };
    let a = int(app, &problem("A + B")).await as i32;
    let b = int(app, &problem("Paths")).await as i32;
    exec(
        app,
        &format!(
            "INSERT INTO contest_problem (contest_id, problem_id, label, position) \
             VALUES ({contest}, {a}, 'A', 0), ({contest}, {b}, 'B', 1)"
        ),
    )
    .await;
    app.register_for_contest(contest, &alice).await;
    let bob_id = user_id(app, "bob").await;
    exec(
        app,
        &format!(
            "INSERT INTO contest_user (contest_id, user_id, registered_at, room, seat) \
             VALUES ({contest}, {bob_id}, now(), 'Hall B', '12')"
        ),
    )
    .await;
    let attachment = app
        .upload_attachment(a, "notes.txt", b"read me".to_vec(), None, &admin)
        .await;
    assert_eq!(attachment.status, 201, "{}", attachment.text);
    let statements = app
        .upload_contest_attachment(contest, "statements.pdf", b"%PDF all".to_vec(), &admin)
        .await;
    assert_eq!(statements.status, 201, "{}", statements.text);

    // Tests: one inline, one whose input is in blob storage.
    let t1 = app.create_test_case(a, &admin).await;
    let t2 = app.create_test_case(a, &admin).await;
    let big = app
        .state
        .blob_store
        .put(b"1000000 2000000\n")
        .await
        .unwrap()
        .to_hex();
    exec(
        app,
        &format!(
            "UPDATE test_case SET input = '', input_blob_hash = '{big}', input_size = 16, \
             label = 'big/one' WHERE id = {t2}"
        ),
    )
    .await;
    exec(
        app,
        &format!("UPDATE problem SET content = '# A + B\n\nAdd two numbers.' WHERE id = {a}"),
    )
    .await;

    // Submissions: alice's first is rejudged from WA to AC.
    let alice_id = user_id(app, "alice").await;
    let admin_id = user_id(app, "archive_admin").await;
    let files = json!([
        { "filename": "main.cpp", "content": "int main() { return 0; }\n" },
        { "filename": "../../etc/passwd", "content": "sneaky" },
    ]);
    let s1 = int(
        app,
        &format!(
            "INSERT INTO submission (files, language, user_id, problem_id, contest_id, \
                 contest_type, status, verdict, score) \
             VALUES ('{files}', 'cpp', {alice_id}, {a}, {contest}, 'standard', 'Judged', \
                 'Accepted', 100) RETURNING id"
        ),
    )
    .await;
    let j1 = int(
        app,
        &format!(
            "INSERT INTO submission_judgement (submission_id, version, is_current, \
                 is_finalized, status, verdict, score) \
             VALUES ({s1}, 1, false, true, 'Judged', 'WrongAnswer', 0) RETURNING id"
        ),
    )
    .await;
    let j2 = int(
        app,
        &format!(
            "INSERT INTO submission_judgement (submission_id, version, is_current, \
                 is_finalized, status, verdict, score, triggered_by_user_id, note) \
             VALUES ({s1}, 2, true, true, 'Judged', 'Accepted', 100, {admin_id}, \
                 'checker fixed') RETURNING id"
        ),
    )
    .await;
    exec(
        app,
        &format!(
            "INSERT INTO submission_feedback (submission_id, contest_id, user_id, plugin_id, \
                 state_key, outcome, metadata) \
             VALUES ({s1}, {contest}, {alice_id}, 'desk-feedback', 'b1', 'released', '{{}}')"
        ),
    )
    .await;
    for (judgement, verdict) in [(j1, "WrongAnswer"), (j2, "Accepted")] {
        for test in [t1, t2] {
            exec(
                app,
                &format!(
                    "INSERT INTO test_case_result (submission_id, judgement_id, test_case_id, \
                         verdict, score, time_used, memory_used, created_at) \
                     VALUES ({s1}, {judgement}, {test}, '{verdict}', 0, 12, 3400, now())"
                ),
            )
            .await;
        }
    }
    for (user, problem) in [(alice_id, b), (bob_id, a)] {
        let s = int(
            app,
            &format!(
                "INSERT INTO submission (files, language, user_id, problem_id, contest_id, \
                     contest_type, status) \
                 VALUES ('[{{\"filename\": \"sol.py\", \"content\": \"print(1)\"}}]', 'python', \
                     {user}, {problem}, {contest}, 'standard', 'Queued') RETURNING id"
            ),
        )
        .await;
        exec(
            app,
            &format!(
                "INSERT INTO submission_judgement (submission_id, version, is_current, status) \
                 VALUES ({s}, 1, true, 'Queued')"
            ),
        )
        .await;
    }

    // A clarification with a public reply.
    let c = int(
        app,
        &format!(
            "INSERT INTO clarification (contest_id, author_id, content, clarification_type, \
                 created_at, updated_at) \
             VALUES ({contest}, {alice_id}, 'Is n positive?', 'question', now(), now()) \
             RETURNING id"
        ),
    )
    .await;
    exec(
        app,
        &format!(
            "INSERT INTO clarification_reply (clarification_id, author_id, content, is_public, \
                 created_at) VALUES ({c}, {admin_id}, 'Yes.', true, now())"
        ),
    )
    .await;
    exec(
        app,
        &format!(
            "UPDATE clarification SET claimed_by = {admin_id}, claimed_at = now() WHERE id = {c}; \
             INSERT INTO clarification_template (contest_id, title, content, created_by, created_at) \
             VALUES ({contest}, 'Read the statement', 'Please read the statement again.', {admin_id}, now())"
        ),
    )
    .await;
    // Where each submission came from is personal data, not contest data.
    exec(
        app,
        &format!("UPDATE submission SET client_addr = '203.0.113.7' WHERE contest_id = {contest}"),
    )
    .await;
    (admin, contest as i64)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_archive_holds_every_record_of_its_contests_with_checksums() {
    let app = TestApp::spawn().await;
    let (admin, contest) = seed(&app).await;
    // Paused for half an hour after its start.
    let admin_id = user_id(&app, "archive_admin").await;
    exec(
        &app,
        &format!(
            "INSERT INTO contest_pause (contest_id, started_at, ended_at, paused_by, resumed_by, reason) \
             SELECT id, start_time + interval '1 minute', start_time + interval '31 minutes', \
                    {admin_id}, {admin_id}, 'power cut' FROM contest WHERE id = {contest}"
        ),
    )
    .await;

    let queued = app
        .post_with_token(ARCHIVES, &json!({ "contest_ids": [contest] }), &admin)
        .await;
    assert_eq!(queued.status, 201, "{}", queued.text);
    assert_eq!(queued.body["status"], "queued");
    assert_eq!(queued.body["contests"][0]["title"], "Day 1: Finals");
    assert_eq!(queued.body["requested_by"]["username"], "archive_admin");
    let id = queued.body["id"].as_i64().unwrap();

    // Not ready yet: no download.
    let early = app
        .post_with_token(&format!("{ARCHIVES}/{id}/download"), &json!({}), &admin)
        .await;
    assert_eq!(early.status, 409, "{}", early.text);

    run_exports(&app).await;
    let list = app.get_with_token(ARCHIVES, &admin).await;
    assert_eq!(list.status, 200, "{}", list.text);
    let row = &list.body["data"][0];
    assert_eq!(row["status"], "done", "{row}");
    assert_eq!(row["warnings"], json!([]), "{row}");
    assert!(
        row["file_name"]
            .as_str()
            .unwrap()
            .starts_with("Day-1-Finals-")
    );
    assert_eq!(row["progress"]["done"], row["progress"]["total"]);
    assert_eq!(list.body["pagination"]["total"], 1);

    let bytes = download(&app, &admin, id).await;
    assert_eq!(bytes.len() as i64, row["size_bytes"].as_i64().unwrap());
    let files = unzip(&bytes);

    // Every file's sum is in the manifest and in SHA256SUMS, and is right.
    let manifest: Value = serde_json::from_str(&text(&files, "manifest.json")).unwrap();
    assert_eq!(manifest["format"], "broccoli-archive/1");
    assert_eq!(manifest["contests"][0]["title"], "Day 1: Finals");
    let listed: BTreeSet<String> = manifest["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            let path = f["path"].as_str().unwrap();
            assert_eq!(
                f["sha256"].as_str().unwrap(),
                hex::encode(Sha256::digest(&files[path])),
                "{path}"
            );
            path.to_string()
        })
        .collect();
    let sums = text(&files, "SHA256SUMS");
    for line in sums.lines() {
        let (sum, path) = line.split_once("  ").unwrap();
        assert_eq!(sum, hex::encode(Sha256::digest(&files[path])), "{path}");
    }
    assert_eq!(sums.lines().count(), files.len() - 1);
    assert_eq!(listed.len(), files.len() - 2);

    let dir = format!("contests/{contest}-Day-1-Finals/");
    assert!(text(&files, "README.txt").contains(&dir));

    // The roster, problems and submissions as CSV.
    let participants = text(&files, &format!("{dir}participants.csv"));
    assert!(participants.starts_with('\u{feff}'));
    assert!(participants.contains("alice"), "{participants}");
    assert!(participants.contains("bob"), "{participants}");
    assert!(participants.contains("contestant"), "{participants}");
    assert!(participants.contains("room,seat"), "{participants}");
    assert!(participants.contains("Hall B,12"), "{participants}");
    let problems = text(&files, &format!("{dir}problems.csv"));
    assert!(
        problems.contains("A + B") && problems.contains("Paths"),
        "{problems}"
    );
    let submissions = text(&files, &format!("{dir}submissions.csv"));
    assert_eq!(submissions.lines().count(), 4, "{submissions}");

    // Every source, as a file that stays inside the archive's folder.
    let alice_sources: Vec<&String> = files
        .keys()
        .filter(|p| p.starts_with(&format!("{dir}sources/alice/")))
        .collect();
    assert_eq!(alice_sources.len(), 3, "{alice_sources:#?}");
    let main = alice_sources
        .iter()
        .find(|p| p.ends_with("/main.cpp"))
        .unwrap();
    assert_eq!(text(&files, main), "int main() { return 0; }\n");
    assert!(alice_sources.iter().any(|p| p.ends_with("/_/_/etc/passwd")));
    assert!(
        files
            .keys()
            .all(|p| !p.split('/').any(|s| s == ".." || s.is_empty()))
    );

    // The full records: rejudge history and per-test results.
    let judgements = jsonl(&files, &format!("{dir}data/judgements.jsonl"));
    assert_eq!(judgements.len(), 4);
    let rejudged: Vec<&Value> = judgements
        .iter()
        .filter(|j| j["note"] == "checker fixed")
        .collect();
    assert_eq!(rejudged.len(), 1);
    assert_eq!(rejudged[0]["triggered_by_username"], "archive_admin");
    assert_eq!(rejudged[0]["version"], 2);
    let feedback = jsonl(&files, &format!("{dir}data/submission_feedback.jsonl"));
    assert_eq!(feedback.len(), 1);
    assert_eq!(feedback[0]["plugin_id"], "desk-feedback");
    assert_eq!(feedback[0]["username"], "alice");
    let results = jsonl(&files, &format!("{dir}data/test_results.jsonl"));
    assert_eq!(results.len(), 4);
    assert!(results.iter().any(|r| r["test_label"] == "big/one"));
    let records = jsonl(&files, &format!("{dir}data/submissions.jsonl"));
    assert_eq!(records.len(), 3);
    assert_eq!(records[0]["username"], "alice");
    assert_eq!(records[0]["judgements"], 2);
    assert!(
        records
            .iter()
            .all(|r| r.get("client_addr").is_none() && r.get("session_id").is_none())
    );
    assert!(!text(&files, &format!("{dir}submissions.csv")).contains("203.0.113.7"));
    assert_eq!(records[0]["files"][0]["filename"], "main.cpp");
    assert!(
        records[0]["files"][0]["file"]
            .as_str()
            .unwrap()
            .starts_with("sources/alice/")
    );

    // Clarifications, with their replies.
    let clarifications = jsonl(&files, &format!("{dir}clarifications.jsonl"));
    assert_eq!(clarifications.len(), 1);
    assert_eq!(clarifications[0]["author_username"], "alice");
    assert_eq!(clarifications[0]["replies"][0]["content"], "Yes.");
    assert_eq!(
        clarifications[0]["replies"][0]["author_username"],
        "archive_admin"
    );
    assert_eq!(clarifications[0]["claimed_by_username"], "archive_admin");
    let templates = jsonl(&files, &format!("{dir}data/clarification_templates.jsonl"));
    assert_eq!(templates.len(), 1);
    assert_eq!(templates[0]["title"], "Read the statement");
    assert_eq!(templates[0]["created_by_username"], "archive_admin");

    // The contest's record.
    let record: Value = serde_json::from_str(&text(&files, &format!("{dir}contest.json"))).unwrap();
    assert_eq!(record["title"], "Day 1: Finals");
    assert_eq!(record["counts"]["submissions"], 3);
    assert_eq!(record["counts"]["participants"], 2);
    assert_eq!(record["problems"].as_array().unwrap().len(), 2);
    assert_eq!(record["attachments"][0]["filename"], "statements.pdf");
    assert_eq!(
        record["attachments"][0]["file"],
        "attachments/statements.pdf"
    );
    assert_eq!(
        text(&files, &format!("{dir}attachments/statements.pdf")),
        "%PDF all"
    );
    let at = |v: &Value| chrono::DateTime::parse_from_rfc3339(v.as_str().unwrap()).unwrap();
    assert_eq!(
        at(&record["ends_at"]) - at(&record["end_time"]),
        chrono::Duration::minutes(30),
        "the end the pause moved: {record}"
    );
    assert_eq!(record["counts"]["pauses"], 1);
    let pauses = jsonl(&files, &format!("{dir}pauses.jsonl"));
    assert_eq!(pauses.len(), 1);
    assert_eq!(pauses[0]["reason"], "power cut");
    assert_eq!(pauses[0]["paused_by_username"], "archive_admin");

    // Problems: statement, tests (the blob's bytes too) and attachments.
    let problem_dir = files
        .keys()
        .find(|p| p.starts_with("problems/") && p.ends_with("-A-B/problem.json"))
        .unwrap()
        .trim_end_matches("problem.json")
        .to_string();
    assert_eq!(
        text(&files, &format!("{problem_dir}statement.md")),
        "# A + B\n\nAdd two numbers."
    );
    assert_eq!(
        text(&files, &format!("{problem_dir}tests/002-big_one.in")),
        "1000000 2000000\n"
    );
    assert!(
        files.contains_key(&format!("{problem_dir}tests/001-1.in"))
            || files
                .keys()
                .any(|p| p.starts_with(&format!("{problem_dir}tests/001-")))
    );
    assert_eq!(
        text(&files, &format!("{problem_dir}attachments/notes.txt")),
        "read me"
    );
    let problem: Value =
        serde_json::from_str(&text(&files, &format!("{problem_dir}problem.json"))).unwrap();
    assert_eq!(problem["tests"].as_array().unwrap().len(), 2);
    assert!(problem.get("content").is_none());

    // No credentials anywhere.
    let hashes: Vec<String> = {
        let rows = app
            .db
            .query_all_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT password FROM \"user\" WHERE password IS NOT NULL",
            ))
            .await
            .unwrap();
        rows.iter()
            .map(|r| r.try_get::<String>("", "password").unwrap())
            .collect()
    };
    assert!(!hashes.is_empty());
    for (path, content) in &files {
        let content = String::from_utf8_lossy(content);
        for hash in &hashes {
            assert!(
                !content.contains(hash.as_str()),
                "{path} holds a password hash"
            );
        }
    }
}

/// Which plugins a contest, each of its problems in it, and each problem
/// itself switch on or off is kept beside their configs.
#[tokio::test(flavor = "multi_thread")]
async fn an_archive_keeps_which_plugins_were_switched_on_or_off() {
    let app = TestApp::spawn().await;
    let (admin, contest) = seed(&app).await;
    let a_b = int(&app, "SELECT id FROM problem WHERE title = 'A + B'").await;
    exec(
        &app,
        &format!(
            "INSERT INTO plugin_enablement (scope, ref_id, plugin_id, enabled) VALUES \
             ('contest', '{contest}', 'sample-a', true), \
             ('contest_problem', '{contest}:{a_b}', 'sample-b', false), \
             ('problem', '{a_b}', 'sample-c', true), \
             ('contest', '{}', 'sample-a', false)",
            contest + 1000
        ),
    )
    .await;
    let id = app
        .post_with_token(ARCHIVES, &json!({ "contest_ids": [contest] }), &admin)
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    run_exports(&app).await;
    let files = unzip(&download(&app, &admin, id).await);

    let dir = format!("contests/{contest}-Day-1-Finals/");
    let record: Value = serde_json::from_str(&text(&files, &format!("{dir}contest.json"))).unwrap();
    assert_eq!(record["plugins"], json!({ "sample-a": true }), "{record}");
    assert_eq!(
        record["problem_plugins"],
        json!({ "A": { "sample-b": false } }),
        "{record}"
    );
    let problem_json = files
        .keys()
        .find(|p| p.starts_with("problems/") && p.ends_with("-A-B/problem.json"))
        .unwrap();
    let problem: Value = serde_json::from_str(&text(&files, problem_json)).unwrap();
    assert_eq!(problem["plugins"], json!({ "sample-c": true }), "{problem}");
    let other = files
        .keys()
        .find(|p| p.starts_with("problems/") && p.ends_with("-Paths/problem.json"))
        .unwrap();
    let other: Value = serde_json::from_str(&text(&files, other)).unwrap();
    assert_eq!(other["plugins"], json!({}), "{other}");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_contest_export_reaches_archives() {
    let app = TestApp::spawn().await;
    let (admin, contest) = seed(&app).await;
    let setter = app
        .create_user_with_role("setter", "pass1234", "problem_setter")
        .await;
    let contestant = app
        .create_user_with_role("carol", "pass1234", "contestant")
        .await;
    let queued = app
        .post_with_token(ARCHIVES, &json!({ "contest_ids": [contest] }), &admin)
        .await;
    let id = queued.body["id"].as_i64().unwrap();
    run_exports(&app).await;

    for token in [&setter, &contestant] {
        assert_eq!(app.get_with_token(ARCHIVES, token).await.status, 403);
        assert_eq!(
            app.post_with_token(ARCHIVES, &json!({ "contest_ids": [contest] }), token)
                .await
                .status,
            403
        );
        assert_eq!(
            app.post_with_token(&format!("{ARCHIVES}/{id}/download"), &json!({}), token)
                .await
                .status,
            403
        );
        assert_eq!(
            app.delete_with_token(&format!("{ARCHIVES}/{id}"), token)
                .await
                .status,
            403
        );
    }

    // A ticket opens only its own archive, and never without the permission.
    let link = app
        .post_with_token(&format!("{ARCHIVES}/{id}/download"), &json!({}), &admin)
        .await;
    let url = format!(
        "{ARCHIVES}/{id}/file?ticket={}",
        link.body["ticket"].as_str().unwrap()
    );
    let other = url.replace(&format!("/{id}/file"), &format!("/{}/file", id + 1));
    assert_eq!(app.get_without_token(&other).await.status, 401);
    let forged = format!("{ARCHIVES}/{id}/file?ticket=not-a-ticket");
    assert_eq!(app.get_without_token(&forged).await.status, 401);
    exec(
        &app,
        "DELETE FROM role_permission WHERE role = 'admin' AND permission = 'contest:export'",
    )
    .await;
    assert_eq!(app.get_without_token(&url).await.status, 403);

    // Bad requests.
    exec(
        &app,
        "INSERT INTO role_permission (role, permission) VALUES ('admin', 'contest:export')",
    )
    .await;
    assert_eq!(app.get_without_token(&url).await.status, 200);
    // A ticket ends with the session it was issued under.
    let admin_id = user_id(&app, "archive_admin").await;
    exec(
        &app,
        &format!("DELETE FROM auth_session WHERE user_id = {admin_id}"),
    )
    .await;
    assert_eq!(app.get_without_token(&url).await.status, 401);
    let admin = app
        .post_without_token(
            routes::LOGIN,
            &json!({ "username": "archive_admin", "password": "pass1234" }),
        )
        .await
        .body["token"]
        .as_str()
        .unwrap()
        .to_string();
    for body in [
        json!({ "contest_ids": [] }),
        json!({ "contest_ids": [contest, contest] }),
        json!({ "contest_ids": [999_999] }),
    ] {
        let res = app.post_with_token(ARCHIVES, &body, &admin).await;
        assert_eq!(res.status, 400, "{body}: {}", res.text);
    }
}

/// Sign-in activity goes in only when asked, by and for an account that may
/// review it: everyone who took part's account events around the contest,
/// and each submission's address and session.
#[tokio::test(flavor = "multi_thread")]
async fn an_archive_holds_sign_in_activity_only_when_asked_by_a_reviewer() {
    let app = TestApp::spawn().await;
    let (admin, contest) = seed(&app).await;
    let alice = user_id(&app, "alice").await;
    let _dave = app
        .create_user_with_role("dave", "pass1234", "contestant")
        .await;
    let dave = user_id(&app, "dave").await;
    exec(
        &app,
        &format!(
            "INSERT INTO contest_user (contest_id, user_id, registered_at) \
             SELECT {contest}, {alice}, now() WHERE NOT EXISTS ( \
                 SELECT 1 FROM contest_user WHERE contest_id = {contest} AND user_id = {alice}); \
             INSERT INTO account_event (user_id, kind, via, client_addr, user_agent, at) \
             SELECT {alice}, 'signed_in', 'password', '198.51.100.4', 'Firefox', start_time + interval '5 minutes' \
             FROM contest WHERE id = {contest}; \
             INSERT INTO account_event (user_id, kind, client_addr, at) \
             SELECT {alice}, 'sign_in_failed', '198.51.100.9', start_time - interval '3 days' \
             FROM contest WHERE id = {contest}; \
             INSERT INTO account_event (user_id, kind, via, client_addr, at) \
             SELECT {dave}, 'signed_in', 'password', '192.0.2.1', start_time + interval '5 minutes' \
             FROM contest WHERE id = {contest};"
        ),
    )
    .await;

    // Without asking: nothing of it.
    let plain = app
        .post_with_token(ARCHIVES, &json!({ "contest_ids": [contest] }), &admin)
        .await;
    assert_eq!(plain.body["includes_activity"], false);
    let plain = plain.body["id"].as_i64().unwrap();
    // Asked for.
    let asked = app
        .post_with_token(
            ARCHIVES,
            &json!({ "contest_ids": [contest], "include_activity": true }),
            &admin,
        )
        .await;
    assert_eq!(asked.status, 201, "{}", asked.text);
    assert_eq!(asked.body["includes_activity"], true);
    let asked = asked.body["id"].as_i64().unwrap();
    run_exports(&app).await;

    let files = unzip(&download(&app, &admin, plain).await);
    assert!(
        !files.keys().any(|k| k.contains("/activity/")),
        "{:#?}",
        files.keys()
    );
    let manifest: Value = serde_json::from_str(&text(&files, "manifest.json")).unwrap();
    assert_eq!(manifest["includes_activity"], false);

    let files = unzip(&download(&app, &admin, asked).await);
    let dir = files
        .keys()
        .find_map(|k| k.strip_suffix("contest.json"))
        .unwrap()
        .to_string();
    let events = jsonl(&files, &format!("{dir}activity/account_events.jsonl"));
    // Alice's sign-in during the contest, but not her failure days before,
    // and nothing of dave, who took no part.
    let alice_in = events
        .iter()
        .find(|e| e["client_addr"] == "198.51.100.4")
        .unwrap_or_else(|| panic!("{events:#?}"));
    assert_eq!(alice_in["username"], "alice");
    assert_eq!(alice_in["kind"], "signed_in");
    assert_eq!(alice_in["user_agent"], "Firefox");
    assert!(
        !events.iter().any(|e| e["client_addr"] == "198.51.100.9"),
        "{events:#?}"
    );
    assert!(
        !events.iter().any(|e| e["username"] == "dave"),
        "{events:#?}"
    );
    let addresses = jsonl(&files, &format!("{dir}activity/submission_addresses.jsonl"));
    let submissions = int(
        &app,
        &format!("SELECT count(*) FROM submission WHERE contest_id = {contest}"),
    )
    .await;
    assert_eq!(addresses.len() as i64, submissions);
    assert!(addresses.iter().all(|a| a["client_addr"] == "203.0.113.7"));
    let record: Value = serde_json::from_str(&text(&files, &format!("{dir}contest.json"))).unwrap();
    assert_eq!(record["activity"]["account_events"], events.len());
    assert!(text(&files, "README.txt").contains("sign-in activity"));
    let manifest: Value = serde_json::from_str(&text(&files, "manifest.json")).unwrap();
    assert_eq!(manifest["includes_activity"], true);

    // An account that may export but not review activity: may not ask for
    // it, and downloads only the archive without it.
    exec(
        &app,
        "INSERT INTO role (name) VALUES ('archivist'); \
         INSERT INTO role_permission (role, permission) VALUES ('archivist', 'contest:export')",
    )
    .await;
    let archivist = app
        .create_user_with_role("archivist", "pass1234", "archivist")
        .await;
    let denied = app
        .post_with_token(
            ARCHIVES,
            &json!({ "contest_ids": [contest], "include_activity": true }),
            &archivist,
        )
        .await;
    assert_eq!(denied.status, 403, "{}", denied.text);
    assert_eq!(
        app.post_with_token(
            &format!("{ARCHIVES}/{asked}/download"),
            &json!({}),
            &archivist
        )
        .await
        .status,
        403
    );
    download(&app, &archivist, plain).await;

    // A ticket stops working once its account loses the permission.
    let link = app
        .post_with_token(&format!("{ARCHIVES}/{asked}/download"), &json!({}), &admin)
        .await;
    assert_eq!(link.status, 200, "{}", link.text);
    let url = format!(
        "{ARCHIVES}/{asked}/file?ticket={}",
        link.body["ticket"].as_str().unwrap()
    );
    exec(
        &app,
        "DELETE FROM role_permission WHERE role = 'admin' AND permission = 'contest:review_activity'",
    )
    .await;
    assert_eq!(app.get_without_token(&url).await.status, 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_an_archive_frees_its_file() {
    let app = TestApp::spawn().await;
    let (admin, contest) = seed(&app).await;
    let id = app
        .post_with_token(ARCHIVES, &json!({ "contest_ids": [contest] }), &admin)
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    run_exports(&app).await;
    let hash: String = app
        .db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!("SELECT blob_hash FROM contest_archive WHERE id = {id}"),
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "blob_hash")
        .unwrap();
    let hash = common::storage::ContentHash::from_hex(&hash).unwrap();
    assert!(app.state.blob_store.exists(&hash).await.unwrap());

    let res = app
        .delete_with_token(&format!("{ARCHIVES}/{id}"), &admin)
        .await;
    assert_eq!(res.status, 204, "{}", res.text);
    assert!(!app.state.blob_store.exists(&hash).await.unwrap());
    assert_eq!(
        app.delete_with_token(&format!("{ARCHIVES}/{id}"), &admin)
            .await
            .status,
        404
    );
}

/// Blob storage is shared: deleting an archive keeps bytes another record
/// names, such as the same zip uploaded again as an attachment.
#[tokio::test(flavor = "multi_thread")]
async fn deleting_an_archive_keeps_a_file_another_record_names() {
    let app = TestApp::spawn().await;
    let (admin, contest) = seed(&app).await;
    let id = app
        .post_with_token(ARCHIVES, &json!({ "contest_ids": [contest] }), &admin)
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    run_exports(&app).await;
    let bytes = download(&app, &admin, id).await;
    let problem = int(&app, "SELECT min(id) FROM problem").await;
    let upload = app
        .upload_attachment(problem as i32, "day1.zip", bytes.clone(), None, &admin)
        .await;
    assert_eq!(upload.status, 201, "{}", upload.text);
    let hash =
        common::storage::ContentHash::from_hex(&hex::encode(Sha256::digest(&bytes))).unwrap();

    let res = app
        .delete_with_token(&format!("{ARCHIVES}/{id}"), &admin)
        .await;
    assert_eq!(res.status, 204, "{}", res.text);
    assert!(app.state.blob_store.exists(&hash).await.unwrap());
}

/// The same holds for bytes a contest attachment names.
#[tokio::test(flavor = "multi_thread")]
async fn deleting_an_archive_keeps_a_file_a_contest_attachment_names() {
    let app = TestApp::spawn().await;
    let (admin, contest) = seed(&app).await;
    let id = app
        .post_with_token(ARCHIVES, &json!({ "contest_ids": [contest] }), &admin)
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    run_exports(&app).await;
    let bytes = download(&app, &admin, id).await;
    let upload = app
        .upload_contest_attachment(contest as i32, "day1.zip", bytes.clone(), &admin)
        .await;
    assert_eq!(upload.status, 201, "{}", upload.text);
    let hash =
        common::storage::ContentHash::from_hex(&hex::encode(Sha256::digest(&bytes))).unwrap();

    let res = app
        .delete_with_token(&format!("{ARCHIVES}/{id}"), &admin)
        .await;
    assert_eq!(res.status, 204, "{}", res.text);
    assert!(app.state.blob_store.exists(&hash).await.unwrap());
}

/// A server that stored its file and stopped before marking the row done
/// leaves the hash on the row; the attempt that takes the row over deletes
/// that file, so nothing is left that no row names.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_an_interrupted_attempt_stored_is_deleted_by_the_next() {
    let app = TestApp::spawn().await;
    let (admin, contest) = seed(&app).await;
    let id = app
        .post_with_token(ARCHIVES, &json!({ "contest_ids": [contest] }), &admin)
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    let left = app
        .state
        .blob_store
        .put(b"an unfinished attempt")
        .await
        .unwrap();
    exec(
        &app,
        &format!(
            "UPDATE contest_archive SET status = 'running', attempts = 1, \
                 owner_server_id = 'gone', blob_hash = '{}', \
                 heartbeat_at = now() - interval '2 minutes' WHERE id = {id}",
            left.to_hex()
        ),
    )
    .await;
    run_exports(&app).await;
    assert!(!app.state.blob_store.exists(&left).await.unwrap());
    let row = &app.get_with_token(ARCHIVES, &admin).await.body["data"][0];
    assert_eq!(row["status"], "done", "{row}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_export_whose_server_stops_reporting_is_taken_by_another() {
    use server::archive::job::{MAX_ATTEMPTS, claim};

    let app = TestApp::spawn().await;
    let (admin, contest) = seed(&app).await;
    let id = app
        .post_with_token(ARCHIVES, &json!({ "contest_ids": [contest] }), &admin)
        .await
        .body["id"]
        .as_i64()
        .unwrap();

    let first = claim(&app.db, "server-a").await.unwrap().unwrap();
    assert_eq!(first.id as i64, id);
    assert_eq!(first.attempts, 1);
    // While server-a reports, no one else takes it.
    assert!(claim(&app.db, "server-b").await.unwrap().is_none());

    for attempt in 2..=MAX_ATTEMPTS {
        exec(
            &app,
            &format!(
                "UPDATE contest_archive SET heartbeat_at = now() - interval '2 minutes' \
                 WHERE id = {id}"
            ),
        )
        .await;
        let taken = claim(&app.db, "server-b").await.unwrap().unwrap();
        assert_eq!(taken.attempts, attempt);
        assert_eq!(taken.owner_server_id.as_deref(), Some("server-b"));
    }
    // After the last attempt stops too, the export fails instead of looping.
    exec(
        &app,
        &format!(
            "UPDATE contest_archive SET heartbeat_at = now() - interval '2 minutes' \
             WHERE id = {id}"
        ),
    )
    .await;
    assert!(claim(&app.db, "server-c").await.unwrap().is_none());
    let row = &app.get_with_token(ARCHIVES, &admin).await.body["data"][0];
    assert_eq!(row["status"], "failed", "{row}");
    assert_eq!(row["error"], "stopped_repeatedly", "{row}");
}

/// Every table of the schema is either archived or named as one an archive
/// leaves out, with a reason: a new table is decided on purpose.
#[tokio::test(flavor = "multi_thread")]
async fn every_table_is_archived_or_named_as_outside_a_contest() {
    let app = TestApp::spawn().await;
    let rows = app
        .db
        .query_all_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT tablename::text AS t FROM pg_tables WHERE schemaname = 'public'",
        ))
        .await
        .unwrap();
    let tables: BTreeSet<String> = rows
        .iter()
        .map(|r| r.try_get::<String>("", "t").unwrap())
        .collect();
    let decided: BTreeSet<String> = server::archive::ARCHIVED_TABLES
        .iter()
        .map(|t| t.to_string())
        .chain(
            server::archive::NOT_ARCHIVED_TABLES
                .iter()
                .map(|(t, _)| t.to_string()),
        )
        .collect();
    let undecided: Vec<&String> = tables.difference(&decided).collect();
    assert!(
        undecided.is_empty(),
        "add each to server::archive::ARCHIVED_TABLES (and write it in archive::export) or \
         NOT_ARCHIVED_TABLES with a reason: {undecided:?}"
    );
    let gone: Vec<&String> = decided.difference(&tables).collect();
    assert!(gone.is_empty(), "no such tables: {gone:?}");
}

/// A plugin's records reach the archive through `[server.archive]`, page by
/// page, under its own folder; a plugin that answers badly leaves a warning
/// and the rest of the archive.
#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_adds_its_records_through_the_archive_hook() {
    let app = TestApp::spawn_with_plugins().await;
    let (admin, contest) = seed(&app).await;
    let id = app
        .post_with_token(ARCHIVES, &json!({ "contest_ids": [contest] }), &admin)
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    run_exports(&app).await;
    let files = unzip(&download(&app, &admin, id).await);
    let dir = format!("contests/{contest}-Day-1-Finals/plugins/server-plugin/");
    let summary: Value =
        serde_json::from_str(&text(&files, &format!("{dir}summary.json"))).unwrap();
    assert_eq!(summary["contest_id"], contest);
    assert_eq!(text(&files, &format!("{dir}pages/2.txt")), "page two");
    let manifest: Value = serde_json::from_str(&text(&files, "manifest.json")).unwrap();
    let outcome = manifest["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["plugin"] == "server-plugin")
        .unwrap()
        .clone();
    assert_eq!(outcome["files"], 2);
    assert!(outcome.get("error").is_none());

    for mode in ["bad_path", "fail"] {
        let route = routes::plugin_proxy("server-plugin", "kv/archive_mode");
        let res = app
            .post_without_token(&route, &json!({ "value": mode }))
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let id = app
            .post_with_token(ARCHIVES, &json!({ "contest_ids": [contest] }), &admin)
            .await
            .body["id"]
            .as_i64()
            .unwrap();
        run_exports(&app).await;
        let row = &app.get_with_token(ARCHIVES, &admin).await.body["data"][0];
        assert_eq!(row["id"].as_i64(), Some(id));
        assert_eq!(row["status"], "done", "{mode}: {row}");
        let warnings = row["warnings"].as_array().unwrap();
        assert_eq!(warnings.len(), 1, "{mode}: {row}");
        assert_eq!(warnings[0]["code"], "pluginFailed", "{mode}: {row}");
        assert_eq!(
            warnings[0]["params"]["plugin"], "server-plugin",
            "{mode}: {row}"
        );
        let files = unzip(&download(&app, &admin, id).await);
        assert!(files.contains_key(&format!("{dir}summary.json")), "{mode}");
        assert!(files.keys().all(|p| !p.contains("escape")), "{mode}");
    }
}

/// The list narrows to the archives in one state.
#[tokio::test(flavor = "multi_thread")]
async fn the_list_filters_archives_by_state() {
    let app = TestApp::spawn().await;
    let (admin, contest) = seed(&app).await;
    let done = app
        .post_with_token(ARCHIVES, &json!({ "contest_ids": [contest] }), &admin)
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    run_exports(&app).await;
    let queued = app
        .post_with_token(ARCHIVES, &json!({ "contest_ids": [contest] }), &admin)
        .await
        .body["id"]
        .as_i64()
        .unwrap();

    let ids = |status: &str| {
        let app = &app;
        let admin = admin.clone();
        let url = format!("{ARCHIVES}?status={status}");
        async move {
            let res = app.get_with_token(&url, &admin).await;
            assert_eq!(res.status, 200, "{}", res.text);
            let total = res.body["pagination"]["total"].as_i64().unwrap();
            let ids: Vec<i64> = res.body["data"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a["id"].as_i64().unwrap())
                .collect();
            assert_eq!(total, ids.len() as i64);
            ids
        }
    };
    assert_eq!(ids("done").await, vec![done]);
    assert_eq!(ids("queued").await, vec![queued]);
    assert!(ids("failed").await.is_empty());
    let res = app.get_with_token(ARCHIVES, &admin).await;
    assert_eq!(res.body["pagination"]["total"], 2);
}
