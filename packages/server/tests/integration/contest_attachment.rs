//! Files attached to a contest as a whole: organizers manage them, and they
//! are readable under the gate of the contest's problems.

use serde_json::json;

use crate::common::{TestApp, routes};

async fn admin(app: &TestApp) -> String {
    app.create_user_with_role("ca_admin", "pass1234", "admin")
        .await
}

async fn enroll(app: &TestApp, username: &str, contest_id: i32, admin: &str) -> String {
    let contestant = app
        .create_user_with_role(username, "pass1234", "contestant")
        .await;
    let me = app.get_with_token("/api/v1/auth/me", &contestant).await;
    let user_id = me.body["id"].as_i64().unwrap() as i32;
    let res = app
        .post_with_token(
            &routes::contest_participants(contest_id),
            &json!({ "user_id": user_id }),
            admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    contestant
}

/// A contest whose start is far in the future.
async fn upcoming_contest(app: &TestApp, admin: &str) -> i32 {
    app.post_with_token(
        routes::CONTESTS,
        &json!({
            "title": "Future Contest",
            "description": "desc",
            "activate_time": "2020-01-01T00:00:00Z",
            "start_time": "2099-01-01T00:00:00Z",
            "end_time": "2099-01-02T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        }),
        admin,
    )
    .await
    .id()
}

#[tokio::test]
async fn an_organizer_uploads_lists_downloads_and_replaces_an_attachment() {
    let app = TestApp::spawn().await;
    let admin = admin(&app).await;
    let contest = app.create_contest(&admin, "Cup", false, false).await;

    let res = app
        .upload_contest_attachment(contest, "statements.pdf", b"%PDF-1".to_vec(), &admin)
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    assert_eq!(res.body["filename"], "statements.pdf");
    assert_eq!(res.body["path"], "statements.pdf");
    assert_eq!(res.body["content_type"], "application/pdf");
    assert_eq!(res.body["size"], 6);
    let first_id = res.body["id"].as_str().unwrap().to_string();

    // The same path again replaces the file in place.
    let res = app
        .upload_contest_attachment(contest, "statements.pdf", b"%PDF-22".to_vec(), &admin)
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    assert_eq!(res.body["id"].as_str().unwrap(), first_id);
    assert_eq!(res.body["size"], 7);

    let res = app
        .get_with_token(&routes::contest_attachments(contest), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["total"], 1);
    assert_eq!(res.body["attachments"][0]["id"].as_str().unwrap(), first_id);

    let res = app
        .download_raw(&routes::contest_attachment(contest, &first_id), &admin)
        .await;
    assert_eq!(res.status().as_u16(), 200);
    assert_eq!(res.bytes().await.unwrap().as_ref(), b"%PDF-22");
}

#[tokio::test]
async fn a_participant_reads_the_attachments_of_a_started_contest() {
    let app = TestApp::spawn().await;
    let admin = admin(&app).await;
    let contest = app.create_contest(&admin, "Cup", false, false).await;
    let upload = app
        .upload_contest_attachment(contest, "all.pdf", b"PDF".to_vec(), &admin)
        .await;
    let id = upload.body["id"].as_str().unwrap().to_string();
    let contestant = enroll(&app, "ca_user", contest, &admin).await;

    let res = app
        .get_with_token(&routes::contest_attachments(contest), &contestant)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["total"], 1);

    let res = app
        .download_raw(&routes::contest_attachment(contest, &id), &contestant)
        .await;
    assert_eq!(res.status().as_u16(), 200);
    assert_eq!(res.bytes().await.unwrap().as_ref(), b"PDF");
}

#[tokio::test]
async fn an_outsider_cannot_see_a_private_contests_attachments() {
    let app = TestApp::spawn().await;
    let admin = admin(&app).await;
    let contest = app.create_contest(&admin, "Cup", false, false).await;
    let upload = app
        .upload_contest_attachment(contest, "all.pdf", b"PDF".to_vec(), &admin)
        .await;
    let id = upload.body["id"].as_str().unwrap().to_string();
    let outsider = app
        .create_user_with_role("ca_outsider", "pass1234", "contestant")
        .await;

    let res = app
        .get_with_token(&routes::contest_attachments(contest), &outsider)
        .await;
    assert_eq!(res.status, 404);
    let res = app
        .get_with_token(&routes::contest_attachment(contest, &id), &outsider)
        .await;
    assert_eq!(res.status, 404);
}

#[tokio::test]
async fn anyone_signed_in_reads_a_public_contests_attachments() {
    let app = TestApp::spawn().await;
    let admin = admin(&app).await;
    let contest = app.create_contest(&admin, "Open Cup", true, false).await;
    app.upload_contest_attachment(contest, "all.pdf", b"PDF".to_vec(), &admin)
        .await;
    let visitor = app
        .create_user_with_role("ca_visitor", "pass1234", "contestant")
        .await;

    let res = app
        .get_with_token(&routes::contest_attachments(contest), &visitor)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["total"], 1);
}

#[tokio::test]
async fn attachments_stay_hidden_from_contestants_until_the_start() {
    let app = TestApp::spawn().await;
    let admin = admin(&app).await;
    let contest = upcoming_contest(&app, &admin).await;
    let upload = app
        .upload_contest_attachment(contest, "all.pdf", b"PDF".to_vec(), &admin)
        .await;
    assert_eq!(upload.status, 201, "{}", upload.text);
    let id = upload.body["id"].as_str().unwrap().to_string();
    let contestant = enroll(&app, "ca_early", contest, &admin).await;

    let res = app
        .get_with_token(&routes::contest_attachments(contest), &contestant)
        .await;
    assert_eq!(res.status, 400);
    assert_eq!(res.body["code"], "CONTEST_NOT_STARTED");
    let res = app
        .get_with_token(&routes::contest_attachment(contest, &id), &contestant)
        .await;
    assert_eq!(res.status, 400);
    assert_eq!(res.body["code"], "CONTEST_NOT_STARTED");

    // Organizers check them before the start.
    let res = app
        .get_with_token(&routes::contest_attachments(contest), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["total"], 1);
}

#[tokio::test]
async fn a_contestant_cannot_upload_or_delete() {
    let app = TestApp::spawn().await;
    let admin = admin(&app).await;
    let contest = app.create_contest(&admin, "Cup", true, false).await;
    let upload = app
        .upload_contest_attachment(contest, "all.pdf", b"PDF".to_vec(), &admin)
        .await;
    let id = upload.body["id"].as_str().unwrap().to_string();
    let contestant = enroll(&app, "ca_writer", contest, &admin).await;

    let res = app
        .upload_contest_attachment(contest, "evil.pdf", b"x".to_vec(), &contestant)
        .await;
    assert_eq!(res.status, 403);
    let res = app
        .delete_with_token(&routes::contest_attachment(contest, &id), &contestant)
        .await;
    assert_eq!(res.status, 403);
}

#[tokio::test]
async fn an_organizer_deletes_an_attachment_of_this_contest_only() {
    let app = TestApp::spawn().await;
    let admin = admin(&app).await;
    let contest = app.create_contest(&admin, "Cup", true, false).await;
    let other = app.create_contest(&admin, "Other", true, false).await;
    let upload = app
        .upload_contest_attachment(contest, "all.pdf", b"PDF".to_vec(), &admin)
        .await;
    let id = upload.body["id"].as_str().unwrap().to_string();

    // Named through another contest, the attachment is not there.
    let res = app
        .delete_with_token(&routes::contest_attachment(other, &id), &admin)
        .await;
    assert_eq!(res.status, 404);
    let res = app
        .get_with_token(&routes::contest_attachment(other, &id), &admin)
        .await;
    assert_eq!(res.status, 404);

    let res = app
        .delete_with_token(&routes::contest_attachment(contest, &id), &admin)
        .await;
    assert_eq!(res.status, 204);
    let res = app
        .get_with_token(&routes::contest_attachments(contest), &admin)
        .await;
    assert_eq!(res.body["total"], 0);
}

#[tokio::test]
async fn a_deleted_contests_attachments_are_gone() {
    let app = TestApp::spawn().await;
    let admin = admin(&app).await;
    let contest = app.create_contest(&admin, "Cup", true, false).await;
    let upload = app
        .upload_contest_attachment(contest, "all.pdf", b"PDF".to_vec(), &admin)
        .await;
    let id = upload.body["id"].as_str().unwrap().to_string();

    let res = app
        .delete_with_token(&routes::contest(contest), &admin)
        .await;
    assert_eq!(res.status, 204, "{}", res.text);

    let res = app
        .get_with_token(&routes::contest_attachments(contest), &admin)
        .await;
    assert_eq!(res.status, 404);
    let res = app
        .get_with_token(&routes::contest_attachment(contest, &id), &admin)
        .await;
    assert_eq!(res.status, 404);
    let res = app
        .upload_contest_attachment(contest, "late.pdf", b"x".to_vec(), &admin)
        .await;
    assert_eq!(res.status, 404);
}

/// A runner (`contest:assist`) opens a private contest's overview without
/// registering (visibility rule 11), but its attachments are problem
/// content, which that rule keeps from them: the list does not name them
/// and the download does not serve them, even once the contest runs.
#[tokio::test]
async fn a_runner_cannot_read_a_private_contests_attachments() {
    let app = TestApp::spawn().await;
    let admin = admin(&app).await;
    let contest = app.create_contest(&admin, "Cup", false, false).await;
    let upload = app
        .upload_contest_attachment(contest, "all.pdf", b"PDF".to_vec(), &admin)
        .await;
    let id = upload.body["id"].as_str().unwrap().to_string();
    let runner = app
        .create_user_with_permissions("ca_runner", "pass1234", &["contest:assist"])
        .await;

    let res = app.get_with_token(&routes::contest(contest), &runner).await;
    assert_eq!(res.status, 200, "{}", res.text);

    let res = app
        .get_with_token(&routes::contest_attachments(contest), &runner)
        .await;
    assert_eq!(res.status, 404, "{}", res.text);
    let res = app
        .get_with_token(&routes::contest_attachment(contest, &id), &runner)
        .await;
    assert_eq!(res.status, 404, "{}", res.text);
}
