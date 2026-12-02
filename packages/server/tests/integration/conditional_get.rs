//! An unchanged read answers 304 without a body (`middleware::conditional_get`).

use crate::common::{TestApp, routes};

async fn get(app: &TestApp, path: &str, token: &str, tag: Option<&str>) -> reqwest::Response {
    let mut request = app.client.get(app.url(path)).bearer_auth(token);
    if let Some(tag) = tag {
        request = request.header("If-None-Match", tag);
    }
    request.send().await.expect("request is sent")
}

fn tag_of(response: &reqwest::Response) -> String {
    response.headers()["etag"]
        .to_str()
        .expect("the tag is text")
        .to_string()
}

#[tokio::test]
async fn an_unchanged_read_is_answered_not_modified_and_a_changed_one_in_full() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let contest = app.create_contest(&admin, "Tagged", true, true).await;
    let path = routes::contest(contest);

    let first = get(&app, &path, &admin, None).await;
    assert_eq!(first.status(), 200);
    assert_eq!(first.headers()["cache-control"], "private, no-cache");
    let tag = tag_of(&first);

    let unchanged = get(&app, &path, &admin, Some(&tag)).await;
    assert_eq!(unchanged.status(), 304);
    assert_eq!(tag_of(&unchanged), tag);
    assert!(unchanged.bytes().await.unwrap().is_empty());

    let renamed = app
        .patch_with_token(&path, &serde_json::json!({ "title": "Renamed" }), &admin)
        .await;
    assert_eq!(renamed.status, 200, "{}", renamed.text);

    let changed = get(&app, &path, &admin, Some(&tag)).await;
    assert_eq!(changed.status(), 200);
    assert_ne!(tag_of(&changed), tag);
    let body: serde_json::Value = changed.json().await.unwrap();
    assert_eq!(body["title"], "Renamed");
}

#[tokio::test]
async fn a_tag_matches_only_the_body_its_viewer_is_sent() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    app.create_contest(&admin, "Staff only", false, false).await;
    let alice = app.create_authenticated_user("alice", "pass1234").await;
    let alice_tag = tag_of(&get(&app, routes::CONTESTS, &alice, None).await);
    // The same URL read by another viewer is another body (the admin sees the
    // private contest), so the tag the first viewer's browser kept gets the
    // second viewer a full answer.
    let other = get(&app, routes::CONTESTS, &admin, Some(&alice_tag)).await;
    assert_eq!(other.status(), 200);
    let body: serde_json::Value = other.json().await.unwrap();
    assert!(body.to_string().contains("Staff only"));
}

#[tokio::test]
async fn an_answer_that_must_not_be_stored_is_never_tagged() {
    let app = TestApp::spawn().await;
    let alice = app.create_authenticated_user("alice", "pass1234").await;
    let me = get(&app, routes::ME, &alice, None).await;
    assert_eq!(me.status(), 200);
    assert!(me.headers().get("etag").is_none());
}

#[tokio::test]
async fn a_head_is_tagged_as_its_get_and_any_named_tag_matches() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let contest = app.create_contest(&admin, "Head", true, true).await;
    let path = routes::contest(contest);
    let tag = tag_of(&get(&app, &path, &admin, None).await);
    // Weak: the compressed and plain bodies of one answer share it.
    assert!(tag.starts_with("W/\""), "{tag}");

    let head = app
        .client
        .head(app.url(&path))
        .bearer_auth(&admin)
        .send()
        .await
        .unwrap();
    assert_eq!(head.status(), 200);
    assert_eq!(tag_of(&head), tag);
    assert_eq!(head.headers()["cache-control"], "private, no-cache");

    let named_second = app
        .client
        .get(app.url(&path))
        .bearer_auth(&admin)
        .header("If-None-Match", "\"another\"")
        .header("If-None-Match", &tag)
        .send()
        .await
        .unwrap();
    assert_eq!(named_second.status(), 304);
}
