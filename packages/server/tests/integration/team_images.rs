//! Team pictures: organizers give a school's logo to its teams and a photo
//! to a team, and whoever may read the contest's board reads them, by hash,
//! and nothing else from blob storage.

use common::storage::ContentHash;
use serde_json::json;
use test_support::TestResponse;

use crate::common::{TestApp, routes};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nlogo-of-tsinghua";
const JPEG: &[u8] = b"\xff\xd8\xff\xe0team-photo";

fn images(contest: i32) -> String {
    format!("{}/images", routes::contest_participants(contest))
}

fn image(contest: i32, hash: &str) -> String {
    format!("{}/team-images/{hash}", routes::contest(contest))
}

/// Uploads `bytes` as `kind` for `user_ids`.
async fn upload(
    app: &TestApp,
    contest: i32,
    kind: &str,
    user_ids: &[i32],
    bytes: &[u8],
    token: &str,
) -> TestResponse {
    let mut form = reqwest::multipart::Form::new().text("kind", kind.to_string());
    for id in user_ids {
        form = form.text("user_id", id.to_string());
    }
    form = form.part(
        "file",
        reqwest::multipart::Part::bytes(bytes.to_vec()).file_name("picture"),
    );
    let res = app
        .client
        .post(app.url(&images(contest)))
        .header("Authorization", format!("Bearer {token}"))
        .multipart(form)
        .send()
        .await
        .expect("upload");
    TestResponse::from_response(res).await
}

async fn enroll(app: &TestApp, admin: &str, contest: i32, username: &str) -> (i32, String) {
    let token = app
        .create_user_with_role(username, "pass1234", "contestant")
        .await;
    let me = app.get_with_token("/api/v1/auth/me", &token).await;
    let user_id = me.body["id"].as_i64().unwrap() as i32;
    let res = app
        .post_with_token(
            &routes::contest_participants(contest),
            &json!({ "user_id": user_id }),
            admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    (user_id, token)
}

async fn participant(app: &TestApp, admin: &str, contest: i32, user_id: i32) -> serde_json::Value {
    let res = app
        .get_with_token(&routes::contest_participants(contest), admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["user_id"] == user_id)
        .cloned()
        .expect("participant")
}

#[tokio::test(flavor = "multi_thread")]
async fn an_organizer_gives_a_school_its_logo_and_a_team_its_photo() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("ti_admin", "pass1234", "admin")
        .await;
    let contest = app.create_contest(&admin, "Finals", false, false).await;
    let (ana, ana_token) = enroll(&app, &admin, contest, "ti_ana").await;
    let (bo, _) = enroll(&app, &admin, contest, "ti_bo").await;

    // One logo for both teams of a school; a stranger is reported, not set.
    let res = upload(&app, contest, "logo", &[ana, bo, 99_999], PNG, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let logo = res.body["hash"].as_str().unwrap().to_string();
    assert_eq!(res.body["updated"], 2);
    assert_eq!(res.body["not_enrolled"], json!([99_999]));
    let res = upload(&app, contest, "photo", &[ana], JPEG, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let photo = res.body["hash"].as_str().unwrap().to_string();

    let row = participant(&app, &admin, contest, ana).await;
    assert_eq!(row["logo_hash"], logo);
    assert_eq!(row["photo_hash"], photo);
    assert_eq!(
        participant(&app, &admin, contest, bo).await["logo_hash"],
        logo
    );

    let res = app.get_with_token(&image(contest, &logo), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.headers["content-type"], "image/png");
    assert_eq!(res.headers["x-content-type-options"], "nosniff");
    assert!(
        res.headers["cache-control"]
            .to_str()
            .unwrap()
            .contains("immutable")
    );
    let res = app.get_with_token(&image(contest, &photo), &admin).await;
    assert_eq!(res.headers["content-type"], "image/jpeg");

    // Only raster images, only small ones, only from organizers.
    for bad in [&b"<svg onload='alert(1)'/>"[..], &b"GIF89a"[..]] {
        let res = upload(&app, contest, "logo", &[ana], bad, &admin).await;
        assert_eq!(res.status, 400, "{}", res.text);
    }
    let mut big = PNG.to_vec();
    big.resize(1024 * 1024 + 1, 0);
    let res = upload(&app, contest, "logo", &[ana], &big, &admin).await;
    assert!(matches!(res.status, 400 | 413), "{}", res.text);
    let res = upload(&app, contest, "logo", &[ana], PNG, &ana_token).await;
    assert_eq!(res.status, 403, "{}", res.text);

    // Removing one team's logo keeps the other's, and the shared blob.
    let res = app
        .delete_with_token(
            &format!("{}/images/logo", routes::contest_participant(contest, ana)),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(res.body["logo_hash"].is_null());
    assert_eq!(res.body["photo_hash"], photo);
    let res = app.get_with_token(&image(contest, &logo), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let held = ContentHash::from_hex(&logo).unwrap();
    assert!(app.state.blob_store.get(&held).await.is_ok());

    // A replaced photo no one else has leaves blob storage.
    let res = upload(
        &app,
        contest,
        "photo",
        &[ana],
        b"\xff\xd8\xff\xe1new",
        &admin,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let old = ContentHash::from_hex(&photo).unwrap();
    assert!(app.state.blob_store.get(&old).await.is_err());
    let res = app.get_with_token(&image(contest, &photo), &admin).await;
    assert_eq!(res.status, 404, "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_is_read_by_whoever_reads_the_board_and_no_other_blob_is() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("tr_admin", "pass1234", "admin")
        .await;
    let contest = app.create_contest(&admin, "Finals", false, false).await;
    let (ana, ana_token) = enroll(&app, &admin, contest, "tr_ana").await;
    let res = upload(&app, contest, "logo", &[ana], PNG, &admin).await;
    let logo = res.body["hash"].as_str().unwrap().to_string();

    // An enrolled team reads its contest; a stranger and nobody do not.
    let res = app.get_with_token(&image(contest, &logo), &ana_token).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let stranger = app
        .create_user_with_role("tr_stranger", "pass1234", "contestant")
        .await;
    let res = app.get_with_token(&image(contest, &logo), &stranger).await;
    assert_eq!(res.status, 404, "{}", res.text);
    let res = app.get_without_token(&image(contest, &logo)).await;
    assert_eq!(res.status, 404, "{}", res.text);

    // A broadcast key reads its own contest's pictures, and only those.
    let res = app
        .post_with_token(
            &format!("{}/broadcast-keys", routes::contest(contest)),
            &json!({ "label": "OBS" }),
            &admin,
        )
        .await;
    let key = res.body["key"].as_str().unwrap().to_string();
    let get_with_key = |path: String, key: String| {
        let req = app
            .client
            .get(app.url(&path))
            .header("X-Broadcast-Key", key);
        async move { TestResponse::from_response(req.send().await.unwrap()).await }
    };
    let res = get_with_key(image(contest, &logo), key.clone()).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let other = app.create_contest(&admin, "Other", false, false).await;
    let res = get_with_key(image(other, &logo), key.clone()).await;
    assert_eq!(res.status, 404, "{}", res.text);

    // Publishing results opens the pictures to everyone.
    let res = app
        .patch_with_token(
            &routes::contest(contest),
            &json!({ "public_results": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app.get_without_token(&image(contest, &logo)).await;
    assert_eq!(res.status, 200, "{}", res.text);

    // The route serves team pictures, never another blob of the contest.
    let res = app
        .upload_contest_attachment(contest, "statements.png", PNG[..8].to_vec(), &admin)
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let attachment = app.state.blob_store.put(&PNG[..8]).await.unwrap().to_hex();
    let res = app.get_without_token(&image(contest, &attachment)).await;
    assert_eq!(res.status, 404, "{}", res.text);
    let res = app.get_without_token(&image(contest, "not-a-hash")).await;
    assert_eq!(res.status, 404, "{}", res.text);
}
