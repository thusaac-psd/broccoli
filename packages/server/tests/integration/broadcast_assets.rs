//! A contest's broadcast artwork: staff upload, list and delete pictures,
//! and staff and the contest's broadcast keys read them, by hash, and no
//! one else does, results published or not.

use common::storage::ContentHash;
use sea_orm::ConnectionTrait;
use serde_json::json;
use test_support::TestResponse;
use test_support::pictures::{jpeg, png};

use crate::common::{TestApp, routes};

fn assets(contest: i32) -> String {
    format!("{}/broadcast-assets", routes::contest(contest))
}

fn asset(contest: i32, hash: &str) -> String {
    format!("{}/{hash}", assets(contest))
}

/// Uploads `bytes` as file `file_name`, named `name` when given.
async fn upload(
    app: &TestApp,
    contest: i32,
    file_name: &str,
    name: Option<&str>,
    bytes: &[u8],
    token: &str,
) -> TestResponse {
    let mut form = reqwest::multipart::Form::new().part(
        "file",
        reqwest::multipart::Part::bytes(bytes.to_vec()).file_name(file_name.to_string()),
    );
    if let Some(name) = name {
        form = form.text("name", name.to_string());
    }
    let res = app
        .client
        .post(app.url(&assets(contest)))
        .header("Authorization", format!("Bearer {token}"))
        .multipart(form)
        .send()
        .await
        .expect("upload");
    TestResponse::from_response(res).await
}

async fn with_key(app: &TestApp, path: &str, key: &str) -> TestResponse {
    let res = app
        .client
        .get(app.url(path))
        .header("X-Broadcast-Key", key)
        .send()
        .await
        .unwrap();
    TestResponse::from_response(res).await
}

async fn key(app: &TestApp, contest: i32, admin: &str) -> String {
    scoped_key(app, contest, admin, "overlay").await
}

async fn scoped_key(app: &TestApp, contest: i32, admin: &str, scope: &str) -> String {
    let res = app
        .post_with_token(
            &format!("{}/broadcast-keys", routes::contest(contest)),
            &json!({ "label": scope, "scope": scope }),
            admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    res.body["key"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn staff_keep_a_contests_broadcast_pictures() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("ba_admin", "pass1234", "admin")
        .await;
    let contestant = app
        .create_user_with_role("ba_team", "pass1234", "contestant")
        .await;
    let contest = app.create_contest(&admin, "Finals", false, false).await;

    let backdrop = png(1920, 1080, "backdrop");
    let res = upload(&app, contest, "backdrop@2x.png", None, &backdrop, &admin).await;
    assert_eq!(res.status, 201, "{}", res.text);
    let hash = res.body["hash"].as_str().unwrap().to_string();
    assert_eq!(res.body["name"], "backdrop@2x.png");
    assert_eq!(res.body["content_type"], "image/png");
    assert_eq!(res.body["width"], 1920);
    assert_eq!(res.body["height"], 1080);
    assert_eq!(res.body["size"], backdrop.len());
    // The same picture again keeps one copy under its new name.
    let res = upload(&app, contest, "x.png", Some("Backdrop"), &backdrop, &admin).await;
    assert_eq!(res.status, 201, "{}", res.text);
    assert_eq!(res.body["hash"], hash.as_str());
    let res = upload(
        &app,
        contest,
        "logo.jpg",
        Some("Sponsor"),
        &jpeg(800, 400, "s"),
        &admin,
    )
    .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let sponsor = res.body["hash"].as_str().unwrap().to_string();

    let res = app.get_with_token(&assets(contest), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["max"], 200);
    let listed: Vec<&str> = res.body["assets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    assert_eq!(listed.len(), 2);
    assert!(listed.contains(&"Backdrop") && listed.contains(&"Sponsor"));

    // Raster pictures only, within the size rules; SVG is refused.
    for bad in [
        &b"<svg onload='alert(1)'/>"[..],
        &b"GIF89a"[..],
        &backdrop[..14],
    ] {
        let res = upload(&app, contest, "bad", None, bad, &admin).await;
        assert_eq!(res.status, 400, "{}", res.text);
    }
    let res = upload(
        &app,
        contest,
        "huge.png",
        None,
        &png(4097, 100, "h"),
        &admin,
    )
    .await;
    assert_eq!(res.status, 400, "{}", res.text);
    let mut big = backdrop.clone();
    big.resize(4 * 1024 * 1024 + 1, 0);
    let res = upload(&app, contest, "big.png", None, &big, &admin).await;
    assert!(matches!(res.status, 400 | 413), "{}", res.text);

    // Only staff upload, list or delete.
    let res = upload(&app, contest, "a.png", None, &png(10, 10, "c"), &contestant).await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app.get_with_token(&assets(contest), &contestant).await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app
        .delete_with_token(&asset(contest, &hash), &contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);

    // A delete takes the picture and its bytes, unless another record
    // names them.
    let res = app
        .delete_with_token(&asset(contest, &sponsor), &admin)
        .await;
    assert_eq!(res.status, 204, "{}", res.text);
    let gone = ContentHash::from_hex(&sponsor).unwrap();
    assert!(app.state.blob_store.get(&gone).await.is_err());
    let res = app
        .delete_with_token(&asset(contest, &sponsor), &admin)
        .await;
    assert_eq!(res.status, 404, "{}", res.text);
    let other = app.create_contest(&admin, "Other", false, false).await;
    let res = upload(&app, other, "same.png", None, &backdrop, &admin).await;
    assert_eq!(res.status, 201, "{}", res.text);
    let res = app.delete_with_token(&asset(contest, &hash), &admin).await;
    assert_eq!(res.status, 204, "{}", res.text);
    let shared = ContentHash::from_hex(&hash).unwrap();
    assert!(app.state.blob_store.get(&shared).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_contest_keeps_at_most_two_hundred_pictures() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("bl_admin", "pass1234", "admin")
        .await;
    let contest = app.create_contest(&admin, "Finals", false, false).await;
    app.db
        .execute_unprepared(&format!(
            "INSERT INTO contest_broadcast_asset (contest_id, content_hash, name, content_type, \
               width, height, size, created_at) \
             SELECT {contest}, md5(n::text) || md5(n::text), 'filler', 'image/png', 1, 1, 1, now() \
             FROM generate_series(1, 199) n"
        ))
        .await
        .unwrap();
    let last = png(10, 10, "last");
    let res = upload(&app, contest, "last.png", None, &last, &admin).await;
    assert_eq!(res.status, 201, "{}", res.text);
    // Uploading one it already has renames it; a new one is refused.
    let res = upload(&app, contest, "again.png", None, &last, &admin).await;
    assert_eq!(res.status, 201, "{}", res.text);
    let res = upload(
        &app,
        contest,
        "more.png",
        None,
        &png(10, 10, "more"),
        &admin,
    )
    .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert!(res.text.contains("at most 200"), "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_is_read_by_staff_and_the_contests_keys_and_no_one_else() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("br_admin", "pass1234", "admin")
        .await;
    let contestant = app
        .create_user_with_role("br_team", "pass1234", "contestant")
        .await;
    let contest = app.create_contest(&admin, "Finals", true, false).await;
    let res = upload(
        &app,
        contest,
        "logo.png",
        None,
        &png(64, 64, "logo"),
        &admin,
    )
    .await;
    let hash = res.body["hash"].as_str().unwrap().to_string();

    let res = app.get_with_token(&asset(contest, &hash), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.headers["content-type"], "image/png");
    assert_eq!(res.headers["x-content-type-options"], "nosniff");
    assert!(
        res.headers["cache-control"]
            .to_str()
            .unwrap()
            .contains("immutable")
    );

    let key = key(&app, contest, &admin).await;
    let res = with_key(&app, &asset(contest, &hash), &key).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let desk = scoped_key(&app, contest, &admin, "desk").await;
    let res = with_key(&app, &asset(contest, &hash), &desk).await;
    assert_eq!(res.status, 200, "{}", res.text);
    // The relay serves media and draws nothing.
    let relay = scoped_key(&app, contest, &admin, "relay").await;
    let res = with_key(&app, &asset(contest, &hash), &relay).await;
    assert_eq!(res.status, 404, "{}", res.text);
    // Nor does a director, which proposes shots.
    let director = scoped_key(&app, contest, &admin, "director").await;
    let res = with_key(&app, &asset(contest, &hash), &director).await;
    assert_eq!(res.status, 404, "{}", res.text);
    // Another contest's key, a contestant and nobody read nothing, even
    // once the contest publishes its results.
    let other = app.create_contest(&admin, "Other", true, false).await;
    let other_key = self::key(&app, other, &admin).await;
    let res = with_key(&app, &asset(contest, &hash), &other_key).await;
    assert_eq!(res.status, 404, "{}", res.text);
    let res = app
        .patch_with_token(
            &routes::contest(contest),
            &json!({ "public_results": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .get_with_token(&asset(contest, &hash), &contestant)
        .await;
    assert_eq!(res.status, 404, "{}", res.text);
    let res = app.get_without_token(&asset(contest, &hash)).await;
    assert_eq!(res.status, 404, "{}", res.text);

    // Only hashes the contest names are served, never another blob.
    let blob = app
        .state
        .blob_store
        .put(b"someone else's bytes")
        .await
        .unwrap()
        .to_hex();
    let res = app.get_with_token(&asset(contest, &blob), &admin).await;
    assert_eq!(res.status, 404, "{}", res.text);
    let res = with_key(&app, &asset(other, &hash), &other_key).await;
    assert_eq!(res.status, 404, "{}", res.text);
}
