//! Team pictures: organizers give a school's logo to its teams and a photo
//! to a team, and whoever may read the contest's board reads them, by hash,
//! and nothing else from blob storage.

use common::storage::ContentHash;
use serde_json::json;
use test_support::TestResponse;
use test_support::pictures::{jpeg, png};

use crate::common::{TestApp, routes};

fn images(contest: i32) -> String {
    format!("{}/images", routes::contest_participants(contest))
}

fn image(contest: i32, hash: &str) -> String {
    format!("{}/team-images/{hash}", routes::contest(contest))
}

/// Uploads `bytes` as `kind` for `user_ids`. The body is written out here,
/// as a browser writes it: a client's multipart stream of ten thousand
/// parts nests too deep for a test thread's stack.
async fn upload(
    app: &TestApp,
    contest: i32,
    kind: &str,
    user_ids: &[i32],
    bytes: &[u8],
    token: &str,
) -> TestResponse {
    const BOUNDARY: &str = "----BroccoliTeamPicture7MA4YWxkTrZu0gW";
    let mut body = Vec::new();
    let mut field = |name: &str, extra: &str, value: &[u8]| {
        body.extend(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"{extra}\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend(value);
        body.extend(b"\r\n");
    };
    field("kind", "", kind.as_bytes());
    for id in user_ids {
        field("user_id", "", id.to_string().as_bytes());
    }
    field(
        "file",
        "; filename=\"picture\"\r\nContent-Type: application/octet-stream",
        bytes,
    );
    body.extend(format!("--{BOUNDARY}--\r\n").as_bytes());
    let res = app
        .client
        .post(app.url(&images(contest)))
        .header("Authorization", format!("Bearer {token}"))
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(body)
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
    let (png_logo, jpeg_photo) = (png(512, 512, "thu"), jpeg(1280, 960, "ana"));
    let (logo_png, photo_jpeg) = (png_logo.as_slice(), jpeg_photo.as_slice());

    // One logo for both teams of a school; a stranger is reported, not set.
    let res = upload(&app, contest, "logo", &[ana, bo, 99_999], logo_png, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let logo = res.body["hash"].as_str().unwrap().to_string();
    assert_eq!(res.body["updated"], 2);
    assert_eq!(res.body["not_enrolled"], json!([99_999]));
    let res = upload(&app, contest, "photo", &[ana], photo_jpeg, &admin).await;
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
    let mut big = logo_png.to_vec();
    big.resize(1024 * 1024 + 1, 0);
    let res = upload(&app, contest, "logo", &[ana], &big, &admin).await;
    assert!(matches!(res.status, 400 | 413), "{}", res.text);
    // A small file that declares a huge image is refused too, as is one
    // whose size cannot be read.
    let res = upload(
        &app,
        contest,
        "logo",
        &[ana],
        &png(30_000, 300, "x"),
        &admin,
    )
    .await;
    assert_eq!(res.status, 400, "{}", res.text);
    let res = upload(
        &app,
        contest,
        "photo",
        &[ana],
        &jpeg(800, 4097, "x"),
        &admin,
    )
    .await;
    assert_eq!(res.status, 400, "{}", res.text);
    let res = upload(&app, contest, "logo", &[ana], &logo_png[..14], &admin).await;
    assert_eq!(res.status, 400, "{}", res.text);
    let res = upload(&app, contest, "logo", &[ana], logo_png, &ana_token).await;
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
        &jpeg(640, 480, "new"),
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
    let logo_bytes = png(256, 256, "pku");
    let logo_png = logo_bytes.as_slice();
    let res = upload(&app, contest, "logo", &[ana], logo_png, &admin).await;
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
        .upload_contest_attachment(contest, "statements.png", logo_png[..8].to_vec(), &admin)
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let attachment = app
        .state
        .blob_store
        .put(&logo_png[..8])
        .await
        .unwrap()
        .to_hex();
    let res = app.get_without_token(&image(contest, &attachment)).await;
    assert_eq!(res.status, 404, "{}", res.text);
    let res = app.get_without_token(&image(contest, "not-a-hash")).await;
    assert_eq!(res.status, 404, "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_largest_picture_fits_beside_a_whole_rosters_ids() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("tl_admin", "pass1234", "admin")
        .await;
    let contest = app.create_contest(&admin, "Finals", false, false).await;
    let (ana, _) = enroll(&app, &admin, contest, "tl_ana").await;
    let mut largest = png(4096, 4096, "largest");
    largest.resize(1024 * 1024, 0);

    // Ten thousand ids, the most one upload names, with the most digits.
    let mut ids: Vec<i32> = (1_000_000_000..1_000_009_999).collect();
    ids.push(ana);
    let res = upload(&app, contest, "logo", &ids, &largest, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["updated"], 1);
    assert_eq!(res.body["not_enrolled"].as_array().unwrap().len(), 9_999);

    ids.push(1_000_009_999);
    let res = upload(&app, contest, "logo", &ids, &largest, &admin).await;
    assert_eq!(res.status, 400, "{}", res.text);
}

/// A forget that runs while an upload of the same bytes is between storing
/// them and committing its row waits for the row, and keeps the blob.
#[tokio::test(flavor = "multi_thread")]
async fn a_forget_never_deletes_a_blob_an_upload_is_about_to_name() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
    use server::utils::blob::{forget_unreferenced, store_named};

    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("tf_admin", "pass1234", "admin")
        .await;
    let contest = app.create_contest(&admin, "Finals", false, false).await;
    let (ana, _) = enroll(&app, &admin, contest, "tf_ana").await;
    let bytes = png(64, 64, "raced");

    let upload = app.state.db.begin().await.unwrap();
    let hash = store_named(&upload, &*app.state.blob_store, &bytes)
        .await
        .unwrap();
    upload
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE contest_user SET photo_hash = $1 WHERE contest_id = $2 AND user_id = $3",
            [hash.to_hex().into(), contest.into(), ana.into()],
        ))
        .await
        .unwrap();

    let forget = tokio::spawn({
        let state = app.state.clone();
        async move { forget_unreferenced(&state, &hash).await }
    });
    // The forget is blocked on the blob's lock before the upload commits,
    // watched from a connection of its own: the app's pool is in use.
    use sea_orm::sqlx::Connection;
    let mut watcher = sea_orm::sqlx::PgConnection::connect(app.database.url())
        .await
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        loop {
            let waiting: i64 = sea_orm::sqlx::query_scalar(
                "SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' AND NOT granted",
            )
            .fetch_one(&mut watcher)
            .await
            .unwrap();
            if waiting > 0 {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the forget waits on the blob's lock");
    upload.commit().await.unwrap();
    forget.await.unwrap().unwrap();

    assert!(app.state.blob_store.get(&hash).await.is_ok());
}
