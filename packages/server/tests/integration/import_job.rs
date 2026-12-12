//! Imports run as background jobs (`services::import_job`): the request
//! stores the archive and answers the queued job, which only its starter
//! follows to its end.

use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::Value;

use crate::common::{TestApp, TestResponse, routes};

fn zip_of(files: &[(&str, &str)]) -> Vec<u8> {
    use std::io::Write;
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, content) in files {
        writer
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(content.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// Starts an upload of one test case to `problem_id`, without waiting for
/// its job.
async fn start_upload(app: &TestApp, token: &str, problem_id: i32) -> TestResponse {
    let part = reqwest::multipart::Part::bytes(zip_of(&[("1.in", "1\n"), ("1.ans", "1\n")]))
        .file_name("tests.zip")
        .mime_str("application/zip")
        .unwrap();
    let form = reqwest::multipart::Form::new()
        .part("file", part)
        .text("input_format", "*.in")
        .text("output_format", "*.ans")
        .text("strategy", "replace");
    let res = app
        .client
        .post(app.url(&routes::test_cases_upload(problem_id)))
        .header("Authorization", format!("Bearer {token}"))
        .multipart(form)
        .send()
        .await
        .unwrap();
    TestResponse::from_response(res).await
}

async fn one_string(app: &TestApp, sql: String) -> String {
    app.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap()
        .expect("a row")
        .try_get_by_index::<String>(0)
        .unwrap()
}

#[tokio::test]
async fn an_upload_runs_as_a_job_only_its_starter_follows() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("job_admin", "password123", "admin")
        .await;
    let other = app
        .create_user_with_role("job_admin_2", "password123", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "Jobbed").await;

    let started = start_upload(&app, &admin, problem_id).await;
    assert_eq!(started.status, 202, "{}", started.text);
    assert_eq!(started.body["kind"], "test_case_upload");
    let id = started.id();

    let theirs = app.get_with_token(&routes::import_job(id), &other).await;
    assert_eq!(theirs.status, 404, "{}", theirs.text);

    let ended = app.settle_import(started, &admin).await;
    assert_eq!(ended.status, 201, "{}", ended.text);
    assert_eq!(ended.body["created"], 1);
    let job = app.get_with_token(&routes::import_job(id), &admin).await;
    assert_eq!(job.body["status"], "done", "{}", job.text);
    assert_eq!(job.body["progress"]["done"], 1, "{}", job.text);
    assert_eq!(job.body["progress"]["total"], 1, "{}", job.text);
}

#[tokio::test]
async fn what_is_not_a_zip_archive_is_refused_before_it_is_stored() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("job_admin_zip", "password123", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "Not a zip").await;
    let res = app
        .upload_with_token(
            &routes::test_cases_upload(problem_id),
            "tests.zip",
            b"not a zip".to_vec(),
            Some("*.in"),
            Some("*.ans"),
            Some("replace"),
            &admin,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    let jobs = one_string(&app, "SELECT count(*)::text FROM import_job".into()).await;
    assert_eq!(jobs, "0", "no job was queued for it");
}

/// A job whose server stops has written nothing (each import writes in one
/// transaction), so it fails as interrupted instead of running again.
#[tokio::test]
async fn a_job_whose_server_stops_fails_as_interrupted() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("job_admin_stop", "password123", "admin")
        .await;
    let id: i32 = one_string(
        &app,
        format!(
            "INSERT INTO import_job (kind, params, input_hash, requested_by, status, \
                                     owner_server_id, heartbeat_at, started_at) \
             SELECT 'test_case_upload', '{{}}', '{hash}', id, 'running', '{server}', now(), now() \
               FROM \"user\" WHERE username = 'job_admin_stop' \
             RETURNING id::text",
            hash = "0".repeat(64),
            server = app.state.config.server.id,
        ),
    )
    .await
    .parse()
    .unwrap();

    server::services::import_job::interrupt_own(&app.state).await;

    let job = app.get_with_token(&routes::import_job(id), &admin).await;
    assert_eq!(job.body["status"], "failed", "{}", job.text);
    assert_eq!(
        job.body["error"]["error"]["code"], "IMPORT_INTERRUPTED",
        "{}",
        job.text
    );
}

/// A finished job is kept a day; then it goes, and so does its archive
/// when no other record names it.
#[tokio::test]
async fn an_old_job_goes_with_the_archive_only_it_names() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("job_admin_old", "password123", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "Old").await;
    let started = start_upload(&app, &admin, problem_id).await;
    let id = started.id();
    assert_eq!(app.settle_import(started, &admin).await.status, 201);
    let hash = one_string(
        &app,
        format!("SELECT input_hash FROM import_job WHERE id = {id}"),
    )
    .await;
    let hash = common::storage::ContentHash::from_hex(&hash).unwrap();
    assert!(app.state.blob_store.exists(&hash).await.unwrap());

    server::services::import_job::sweep(&app.state)
        .await
        .unwrap();
    assert!(
        app.state.blob_store.exists(&hash).await.unwrap(),
        "a recent job keeps its archive"
    );

    app.db
        .execute_unprepared(&format!(
            "UPDATE import_job SET finished_at = now() - interval '2 days' WHERE id = {id}"
        ))
        .await
        .unwrap();
    server::services::import_job::sweep(&app.state)
        .await
        .unwrap();

    let job: Value = app
        .get_with_token(&routes::import_job(id), &admin)
        .await
        .body;
    assert_eq!(job["code"], "NOT_FOUND", "{job}");
    assert!(!app.state.blob_store.exists(&hash).await.unwrap());
}
