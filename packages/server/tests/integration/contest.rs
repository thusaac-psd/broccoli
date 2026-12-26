use crate::common::{TestApp, routes};
use serde_json::json;

fn valid_contest_body(title: &str, is_public: bool) -> serde_json::Value {
    json!({
        "title": title,
        "description": "A contest description in **Markdown**.",
        "activate_time": "2020-01-01T00:00:00Z",
        "start_time": "2020-01-01T00:00:00Z",
        "end_time": "2099-01-02T00:00:00Z",
        "deactivate_time": null,
        "is_public": is_public,
        "contest_type": "standard",
    })
}

async fn create_contest_as_admin(
    app: &TestApp,
    admin_token: &str,
    title: &str,
    is_public: bool,
) -> i32 {
    let body = valid_contest_body(title, is_public);
    let res = app
        .post_with_token(routes::CONTESTS, &body, admin_token)
        .await;
    assert_eq!(res.status, 201, "create_contest failed: {}", res.text);
    res.id()
}

mod contest_creation {
    use super::*;

    #[tokio::test]
    async fn admin_can_create_a_contest() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;

        let body = valid_contest_body("My Contest", false);
        let res = app.post_with_token(routes::CONTESTS, &body, &token).await;

        assert_eq!(res.status, 201);
        assert_eq!(res.body["title"], "My Contest");
        assert_eq!(res.body["is_public"], false);
        assert!(res.body["id"].as_i64().is_some());
    }

    #[tokio::test]
    async fn creates_contest_without_activate_time() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;

        let mut body = valid_contest_body("No Activate", true);
        body.as_object_mut().unwrap().remove("activate_time");
        let res = app.post_with_token(routes::CONTESTS, &body, &token).await;

        assert_eq!(res.status, 201);
        assert!(res.body["activate_time"].is_null());
    }

    #[tokio::test]
    async fn creates_contest_with_is_public_true() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;

        let body = valid_contest_body("Public Contest", true);
        let res = app.post_with_token(routes::CONTESTS, &body, &token).await;

        assert_eq!(res.status, 201);
        assert_eq!(res.body["is_public"], true);
    }

    #[tokio::test]
    async fn returns_validation_error_for_empty_title() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;

        let mut body = valid_contest_body("", false);
        body["title"] = json!("   ");
        let res = app.post_with_token(routes::CONTESTS, &body, &token).await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn returns_validation_error_when_activate_after_start() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin", "pass1234", "admin")
            .await;

        let mut body = valid_contest_body("Bad Activate", true);
        body["activate_time"] = json!("2025-01-02T00:00:00Z");
        body["start_time"] = json!("2025-01-01T00:00:00Z");

        let res = app.post_with_token(routes::CONTESTS, &body, &token).await;
        assert_eq!(res.status, 400);
        assert!(res.text.contains("activate_time"));
    }

    #[tokio::test]
    async fn returns_validation_error_when_end_before_start() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;

        let body = json!({
            "title": "Bad Times",
            "description": "desc",
            "start_time": "2099-01-02T00:00:00Z",
            "end_time": "2099-01-01T00:00:00Z",
            "is_public": false,
            "contest_type": "standard",
        });
        let res = app.post_with_token(routes::CONTESTS, &body, &token).await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn returns_validation_error_when_deactivate_before_end() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin", "pass1234", "admin")
            .await;

        let mut body = valid_contest_body("Bad Deactivate", true);
        body["end_time"] = json!("2025-01-02T00:00:00Z");
        body["deactivate_time"] = json!("2025-01-01T00:00:00Z");

        let res = app.post_with_token(routes::CONTESTS, &body, &token).await;
        assert_eq!(res.status, 400);
        assert!(res.text.contains("deactivate_time"));
    }

    #[tokio::test]
    async fn contestant_cannot_create_a_contest() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;

        let body = valid_contest_body("Nope", false);
        let res = app.post_with_token(routes::CONTESTS, &body, &token).await;

        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }

    #[tokio::test]
    async fn unauthenticated_user_cannot_create_a_contest() {
        let app = TestApp::spawn().await;

        let body = valid_contest_body("Nope", false);
        let res = app.post_without_token(routes::CONTESTS, &body).await;

        assert_eq!(res.status, 401);
    }

    #[tokio::test]
    async fn returns_validation_error_for_missing_fields() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;

        let body = json!({"title": "partial"});
        let res = app.post_with_token(routes::CONTESTS, &body, &token).await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn a_contest_needs_no_description() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;

        let body = json!({
            "title": "Valid Title",
            "description": "",
            "start_time": "2099-01-01T00:00:00Z",
            "end_time": "2099-01-02T00:00:00Z",
            "is_public": false,
            "contest_type": "standard",
        });
        let res = app.post_with_token(routes::CONTESTS, &body, &token).await;

        assert_eq!(res.status, 201, "{}", res.text);
        assert_eq!(res.body["description"], "");
    }

    #[tokio::test]
    async fn trims_title_on_create_contest() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;

        let body = json!({
            "title": "  My Contest  ",
            "description": "A contest description.",
            "start_time": "2099-01-01T00:00:00Z",
            "end_time": "2099-01-02T00:00:00Z",
            "is_public": false,
            "contest_type": "standard",
        });
        let res = app.post_with_token(routes::CONTESTS, &body, &token).await;

        assert_eq!(res.status, 201);
        assert_eq!(res.body["title"], "My Contest");
    }
}

mod contest_listing {
    use super::*;

    #[tokio::test]
    async fn admin_sees_all_contests() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;

        create_contest_as_admin(&app, &admin, "Public One", true).await;

        create_contest_as_admin(&app, &admin, "Private One", false).await;

        let never_active_body = json!({
            "title": "Never Active",
            "description": "desc",
            "activate_time": null,
            "start_time": "2020-01-02T00:00:00Z",
            "end_time": "2099-01-03T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        app.post_with_token(routes::CONTESTS, &never_active_body, &admin)
            .await;

        let future_body = json!({
            "title": "Future Contest",
            "description": "desc",
            "activate_time": "2099-01-01T00:00:00Z",
            "start_time": "2099-01-02T00:00:00Z",
            "end_time": "2099-01-03T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        app.post_with_token(routes::CONTESTS, &future_body, &admin)
            .await;

        let deactivated_body = json!({
            "title": "Deactivated Contest",
            "description": "desc",
            "activate_time": "2020-01-01T00:00:00Z",
            "start_time": "2020-01-02T00:00:00Z",
            "end_time": "2020-01-03T00:00:00Z",
            "deactivate_time": "2020-01-04T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        app.post_with_token(routes::CONTESTS, &deactivated_body, &admin)
            .await;

        let res = app.get_with_token(routes::CONTESTS, &admin).await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["data"].as_array().unwrap().len(), 5);
    }

    #[tokio::test]
    async fn contestant_sees_only_public_and_enrolled_contests() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;

        create_contest_as_admin(&app, &admin, "Public", true).await;
        let private_id = create_contest_as_admin(&app, &admin, "Private Enrolled", false).await;
        create_contest_as_admin(&app, &admin, "Private Hidden", false).await;

        let user_id = app.get_with_token(routes::ME, &user).await.id();
        let enroll_body = json!({"user_id": user_id});
        let enroll_res = app
            .post_with_token(
                &routes::contest_participants(private_id),
                &enroll_body,
                &admin,
            )
            .await;
        assert_eq!(enroll_res.status, 201);

        let res = app.get_with_token(routes::CONTESTS, &user).await;
        assert_eq!(res.status, 200);
        let data = res.body["data"].as_array().unwrap();
        assert_eq!(data.len(), 2);
    }

    #[tokio::test]
    async fn contestant_does_not_see_never_activating_contests() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user", "pass1234", "contestant")
            .await;

        let body = json!({
            "title": "Never Active",
            "description": "desc",
            "activate_time": null,
            "start_time": "2020-01-02T00:00:00Z",
            "end_time": "2099-01-03T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        app.post_with_token(routes::CONTESTS, &body, &admin).await;

        let res = app.get_with_token(routes::CONTESTS, &user).await;
        let data = res.body["data"].as_array().unwrap();
        assert_eq!(data.len(), 0);
    }

    #[tokio::test]
    async fn contestant_does_not_see_not_yet_activated_contests() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user", "pass1234", "contestant")
            .await;

        let body = json!({
            "title": "Invisible",
            "description": "desc",
            "activate_time": "2099-01-01T00:00:00Z",
            "start_time": "2099-01-02T00:00:00Z",
            "end_time": "2099-01-03T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        app.post_with_token(routes::CONTESTS, &body, &admin).await;

        let res = app.get_with_token(routes::CONTESTS, &user).await;
        let data = res.body["data"].as_array().unwrap();
        assert_eq!(data.len(), 0);
    }

    #[tokio::test]
    async fn contestant_does_not_see_deactivated_contests() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user", "pass1234", "contestant")
            .await;

        let body = json!({
            "title": "Archived",
            "description": "desc",
            "activate_time": "2020-01-01T00:00:00Z",
            "start_time": "2020-01-02T00:00:00Z",
            "end_time": "2020-01-03T00:00:00Z",
            "deactivate_time": "2020-01-04T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        app.post_with_token(routes::CONTESTS, &body, &admin).await;

        let res = app.get_with_token(routes::CONTESTS, &user).await;
        let data = res.body["data"].as_array().unwrap();
        assert_eq!(data.len(), 0);
    }

    #[tokio::test]
    async fn supports_pagination() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;

        for i in 0..5 {
            create_contest_as_admin(&app, &admin, &format!("Contest {i}"), true).await;
        }

        let res = app
            .get_with_token(&format!("{}?per_page=2&page=1", routes::CONTESTS), &admin)
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["data"].as_array().unwrap().len(), 2);
        assert_eq!(res.body["pagination"]["total"], 5);
        assert_eq!(res.body["pagination"]["total_pages"], 3);
    }

    /// Contests that share a start time page in id order, so walking the
    /// pages lists each exactly once, for a manager (paged in SQL) and for a
    /// contestant (paged after the activation filter).
    #[tokio::test]
    async fn pages_through_contests_with_one_start_time_listing_each_once() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;

        let mut ids = Vec::new();
        for i in 0..25 {
            ids.push(create_contest_as_admin(&app, &admin, &format!("Round {i}"), true).await);
        }
        ids.sort_unstable_by(|a, b| b.cmp(a));

        for token in [&admin, &user] {
            let mut listed = Vec::new();
            for page in 1..=2 {
                let res = app
                    .get_with_token(
                        &format!(
                            "{}?sort_by=start_time&sort_order=desc&per_page=20&page={page}",
                            routes::CONTESTS
                        ),
                        token,
                    )
                    .await;
                assert_eq!(res.status, 200, "{}", res.text);
                listed.extend(
                    res.body["data"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|c| c["id"].as_i64().unwrap() as i32),
                );
            }
            assert_eq!(listed, ids);
        }
    }

    /// Sorting by phase lists running contests first, then upcoming, then
    /// ended: running and upcoming soonest start first, ended latest start
    /// first, whatever `sort_order` says, for a manager (ordered in SQL) and
    /// for a contestant (ordered in SQL, then narrowed to active contests).
    #[tokio::test]
    async fn sorting_by_phase_lists_running_then_upcoming_then_ended() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;

        let create = |title: &'static str, start: &'static str, end: &'static str| {
            let app = &app;
            let admin = &admin;
            async move {
                let mut body = valid_contest_body(title, true);
                body["start_time"] = json!(start);
                body["end_time"] = json!(end);
                let res = app.post_with_token(routes::CONTESTS, &body, admin).await;
                assert_eq!(res.status, 201, "{}", res.text);
                res.id()
            }
        };
        let ended_old = create("Ended old", "2020-01-01T00:00:00Z", "2020-01-02T00:00:00Z").await;
        let running_old = create(
            "Running old",
            "2020-01-01T00:00:00Z",
            "2099-01-02T00:00:00Z",
        )
        .await;
        let upcoming_late = create(
            "Upcoming late",
            "2098-01-01T00:00:00Z",
            "2098-01-02T00:00:00Z",
        )
        .await;
        let ended_new = create("Ended new", "2021-01-01T00:00:00Z", "2021-01-02T00:00:00Z").await;
        let running_new = create(
            "Running new",
            "2022-01-01T00:00:00Z",
            "2099-01-02T00:00:00Z",
        )
        .await;
        let upcoming_soon = create(
            "Upcoming soon",
            "2097-01-01T00:00:00Z",
            "2097-01-02T00:00:00Z",
        )
        .await;

        let expected = vec![
            running_old,
            running_new,
            upcoming_soon,
            upcoming_late,
            ended_new,
            ended_old,
        ];
        for (token, sort_order) in [(&admin, "desc"), (&user, "desc"), (&user, "asc")] {
            let mut listed = Vec::new();
            for page in 1..=2 {
                let res = app
                    .get_with_token(
                        &format!(
                            "{}?sort_by=phase&sort_order={sort_order}&per_page=4&page={page}",
                            routes::CONTESTS
                        ),
                        token,
                    )
                    .await;
                assert_eq!(res.status, 200, "{}", res.text);
                listed.extend(
                    res.body["data"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|c| c["id"].as_i64().unwrap() as i32),
                );
            }
            assert_eq!(listed, expected, "sort_order={sort_order}");
        }
    }

    #[tokio::test]
    async fn supports_search_by_title() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;

        create_contest_as_admin(&app, &admin, "Alpha Contest", true).await;
        create_contest_as_admin(&app, &admin, "Beta Challenge", true).await;

        let res = app
            .get_with_token(&format!("{}?search=alpha", routes::CONTESTS), &admin)
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["data"].as_array().unwrap().len(), 1);
        assert_eq!(res.body["data"][0]["title"], "Alpha Contest");
    }

    #[tokio::test]
    async fn supports_sorting_by_activate_time() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;

        let body_early = json!({
            "title": "Early",
            "description": "desc",
            "activate_time": "2020-01-01T00:00:00Z",
            "start_time": "2020-01-02T00:00:00Z",
            "end_time": "2099-01-03T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        app.post_with_token(routes::CONTESTS, &body_early, &admin)
            .await;

        let body_late = json!({
            "title": "Late",
            "description": "desc",
            "activate_time": "2099-01-01T00:00:00Z",
            "start_time": "2099-01-02T00:00:00Z",
            "end_time": "2099-01-03T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        app.post_with_token(routes::CONTESTS, &body_late, &admin)
            .await;

        let body_never = json!({
            "title": "Never",
            "description": "desc",
            "activate_time": null,
            "start_time": "2020-01-02T00:00:00Z",
            "end_time": "2099-01-03T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        app.post_with_token(routes::CONTESTS, &body_never, &admin)
            .await;

        let res = app
            .get_with_token(
                &format!("{}?sort_by=activate_time&sort_order=asc", routes::CONTESTS),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200);
        let data = res.body["data"].as_array().unwrap();
        assert_eq!(data[0]["title"], "Early");
        assert_eq!(data[1]["title"], "Late");
        assert_eq!(data[2]["title"], "Never");
    }

    #[tokio::test]
    async fn supports_sorting_by_start_time() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;

        let body_early = json!({
            "title": "Early",
            "description": "desc",
            "start_time": "2099-01-01T00:00:00Z",
            "end_time": "2099-01-02T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        app.post_with_token(routes::CONTESTS, &body_early, &admin)
            .await;

        let body_late = json!({
            "title": "Late",
            "description": "desc",
            "start_time": "2099-06-01T00:00:00Z",
            "end_time": "2099-06-02T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        app.post_with_token(routes::CONTESTS, &body_late, &admin)
            .await;

        let res = app
            .get_with_token(
                &format!("{}?sort_by=start_time&sort_order=asc", routes::CONTESTS),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200);
        let data = res.body["data"].as_array().unwrap();
        assert_eq!(data[0]["title"], "Early");
        assert_eq!(data[1]["title"], "Late");
    }

    #[tokio::test]
    async fn rejects_invalid_sort_by() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;

        let res = app
            .get_with_token(&format!("{}?sort_by=bogus", routes::CONTESTS), &admin)
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn unauthenticated_user_cannot_list_contests() {
        let app = TestApp::spawn().await;
        let res = app.get_without_token(routes::CONTESTS).await;
        assert_eq!(res.status, 401);
    }
}

mod contest_retrieval {
    use super::*;

    #[tokio::test]
    async fn admin_can_get_any_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Private", false).await;

        let res = app.get_with_token(&routes::contest(id), &admin).await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["title"], "Private");
        assert!(res.body["description"].as_str().is_some());
    }

    #[tokio::test]
    async fn participant_can_get_enrolled_private_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Private", false).await;

        let uid = app.get_with_token(routes::ME, &user).await.id();
        app.post_with_token(
            &routes::contest_participants(id),
            &json!({"user_id": uid}),
            &admin,
        )
        .await;

        let res = app.get_with_token(&routes::contest(id), &user).await;
        assert_eq!(res.status, 200);
    }

    #[tokio::test]
    async fn non_participant_cannot_see_private_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Private", false).await;

        let res = app.get_with_token(&routes::contest(id), &user).await;
        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    /// A runner (`contest:assist`) finds a private contest in the contest list
    /// and opens it without registering, but sees none of its problems and
    /// cannot ask a question in it.
    #[tokio::test]
    async fn assistant_sees_a_private_contest_but_nothing_under_it() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let runner = app
            .create_user_with_permissions("runner1", "pass1234", &["contest:assist"])
            .await;
        let id = create_contest_as_admin(&app, &admin, "Private", false).await;
        let p1 = app.create_problem(&admin, "P1").await;
        app.post_with_token(
            &routes::contest_problems(id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let res = app.get_with_token(routes::CONTESTS, &runner).await;
        assert_eq!(res.status, 200, "{}", res.text);
        let ids: Vec<i64> = res.body["data"]
            .as_array()
            .expect("contests")
            .iter()
            .filter_map(|c| c["id"].as_i64())
            .collect();
        assert!(ids.contains(&i64::from(id)), "{}", res.text);

        let res = app.get_with_token(&routes::contest(id), &runner).await;
        assert_eq!(res.status, 200, "{}", res.text);

        let res = app
            .get_with_token(&routes::contest_problems(id), &runner)
            .await;
        if res.status == 200 {
            assert_eq!(res.body, json!([]), "{}", res.text);
        } else {
            assert_ne!(res.status, 500, "{}", res.text);
        }

        let res = app
            .post_with_token(
                &routes::contest_clarifications(id),
                &json!({ "content": "Where is my seat?", "clarification_type": "question" }),
                &runner,
            )
            .await;
        assert_eq!(res.status, 404, "{}", res.text);
    }

    #[tokio::test]
    async fn anyone_can_get_public_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Public", true).await;

        let res = app.get_with_token(&routes::contest(id), &user).await;
        assert_eq!(res.status, 200);
    }

    #[tokio::test]
    async fn contest_my_info_reports_registration_status_for_current_user() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Public", true).await;

        let before = app
            .get_with_token(&routes::contest_my_info(id), &user)
            .await;
        assert_eq!(before.status, 200);
        assert_eq!(before.body["is_registered"], false);

        app.post_with_token(&routes::contest_register(id), &json!({}), &user)
            .await;

        let after = app
            .get_with_token(&routes::contest_my_info(id), &user)
            .await;
        assert_eq!(after.status, 200);
        assert_eq!(after.body["is_registered"], true);
    }
}

mod contest_update {
    use super::*;

    #[tokio::test]
    async fn admin_can_update_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Original", false).await;

        let patch = json!({"title": "Updated"});
        let res = app
            .patch_with_token(&routes::contest(id), &patch, &admin)
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["title"], "Updated");
    }

    /// Every submission of a contest is judged and ranked under one contest
    /// type: it can change until the first submission, never after.
    #[tokio::test]
    async fn contest_type_is_fixed_once_the_contest_has_a_submission() {
        let app = TestApp::spawn().await;
        app.state
            .registries
            .contest_type_registry
            .write()
            .await
            .insert(
                "other".into(),
                server::registry::ContestTypeHandlers {
                    plugin_id: "stand-in".into(),
                    submission_fn: "noop".into(),
                    code_run_fn: "noop".into(),
                    submission_admission: false,
                    follows_contest_clock: false,
                    pass_fail: false,
                },
            );
        let admin = app
            .create_user_with_role("ct_admin", "pass1234", "admin")
            .await;
        let id = app.create_contest(&admin, "Typed", true, true).await;
        let problem_id = app.create_problem(&admin, "P").await;
        app.add_problem_to_contest(id, problem_id, &admin).await;

        let res = app
            .patch_with_token(
                &routes::contest(id),
                &json!({"contest_type": "other"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "no submission yet: {}", res.text);
        assert_eq!(res.body["contest_type"], "other");

        let user_id = {
            use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
            use server::entity::user;
            user::Entity::find()
                .filter(user::Column::Username.eq("ct_admin"))
                .one(&app.db)
                .await
                .unwrap()
                .unwrap()
                .id
        };
        app.insert_submission(server::entity::submission::ActiveModel {
            files: sea_orm::Set(json!([])),
            language: sea_orm::Set("cpp".into()),
            user_id: sea_orm::Set(user_id),
            problem_id: sea_orm::Set(problem_id),
            contest_id: sea_orm::Set(Some(id)),
            contest_type: sea_orm::Set("other".into()),
            ..Default::default()
        })
        .await;

        let res = app
            .patch_with_token(
                &routes::contest(id),
                &json!({"contest_type": "standard"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 409, "{}", res.text);
        assert_eq!(res.body["code"], "CONTEST_TYPE_LOCKED");
        let res = app.get_with_token(&routes::contest(id), &admin).await;
        assert_eq!(res.body["contest_type"], "other");

        // Restating the current type, alone or beside other edits, is no change.
        let res = app
            .patch_with_token(
                &routes::contest(id),
                &json!({"contest_type": "other", "title": "Renamed"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["title"], "Renamed");
    }

    #[tokio::test]
    async fn empty_patch_returns_current_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Stable", false).await;

        let res = app
            .patch_with_token(&routes::contest(id), &json!({}), &admin)
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["title"], "Stable");
    }

    #[tokio::test]
    async fn validates_start_time_against_existing_end_time() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Test", false).await;

        let patch = json!({"start_time": "2099-01-03T00:00:00Z"});
        let res = app
            .patch_with_token(&routes::contest(id), &patch, &admin)
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn validates_activate_time_against_existing_start_time() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "pass1234", "admin")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Test", true).await;

        let patch = json!({"activate_time": "2020-01-02T00:00:00Z"});
        let res = app
            .patch_with_token(&routes::contest(id), &patch, &admin)
            .await;
        assert_eq!(res.status, 400);
    }

    #[tokio::test]
    async fn validates_deactivate_time_against_existing_end_time() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "pass1234", "admin")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Test", true).await;

        let patch = json!({"deactivate_time": "2099-01-01T00:00:00Z"});
        let res = app
            .patch_with_token(&routes::contest(id), &patch, &admin)
            .await;
        assert_eq!(res.status, 400);
    }

    #[tokio::test]
    async fn can_set_activate_time_to_null() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "pass1234", "admin")
            .await;

        let mut body = valid_contest_body("Activate Test", true);
        body["activate_time"] = json!("2020-01-01T00:00:00Z");
        let res = app.post_with_token(routes::CONTESTS, &body, &admin).await;
        let id = res.id();

        let patch = json!({"activate_time": null});
        let res = app
            .patch_with_token(&routes::contest(id), &patch, &admin)
            .await;
        assert_eq!(res.status, 200);
        assert!(res.body["activate_time"].is_null());
    }

    #[tokio::test]
    async fn can_set_deactivate_time_to_null() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "pass1234", "admin")
            .await;

        let mut body = valid_contest_body("Deactivate Test", true);
        body["deactivate_time"] = json!("2099-12-31T23:59:59Z");
        let res = app.post_with_token(routes::CONTESTS, &body, &admin).await;
        let id = res.id();

        let patch = json!({"deactivate_time": null});
        let res = app
            .patch_with_token(&routes::contest(id), &patch, &admin)
            .await;
        assert_eq!(res.status, 200);
        assert!(res.body["deactivate_time"].is_null());
    }

    #[tokio::test]
    async fn contestant_cannot_update_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Locked", false).await;

        let patch = json!({"title": "Hacked"});
        let res = app
            .patch_with_token(&routes::contest(id), &patch, &user)
            .await;
        assert_eq!(res.status, 403);
    }

    #[tokio::test]
    async fn returns_not_found_for_nonexistent_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;

        let res = app
            .patch_with_token(&routes::contest(99999), &json!({"title": "X"}), &admin)
            .await;
        assert_eq!(res.status, 404);
    }

    #[tokio::test]
    async fn can_toggle_is_public() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Toggle", false).await;

        let res = app
            .patch_with_token(&routes::contest(id), &json!({"is_public": true}), &admin)
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["is_public"], true);
    }
}

mod contest_deletion {
    use super::*;

    #[tokio::test]
    async fn admin_can_delete_a_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Doomed", false).await;

        let res = app.delete_with_token(&routes::contest(id), &admin).await;
        assert_eq!(res.status, 204);

        let get_res = app.get_with_token(&routes::contest(id), &admin).await;
        assert_eq!(get_res.status, 404);
    }

    #[tokio::test]
    async fn deletes_associated_problems_and_participants() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Complex", true).await;
        let problem_id = app.create_problem(&admin, "P1").await;

        let add_body = json!({"problem_id": problem_id, "label": "A"});
        app.post_with_token(&routes::contest_problems(contest_id), &add_body, &admin)
            .await;

        app.post_with_token(&routes::contest_register(contest_id), &json!({}), &user)
            .await;

        let res = app
            .delete_with_token(&routes::contest(contest_id), &admin)
            .await;
        assert_eq!(res.status, 204);

        let prob_res = app
            .get_with_token(&routes::problem(problem_id), &admin)
            .await;
        assert_eq!(prob_res.status, 200);
    }

    #[tokio::test]
    async fn contestant_cannot_delete_a_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Protected", false).await;

        let res = app.delete_with_token(&routes::contest(id), &user).await;
        assert_eq!(res.status, 403);
    }

    #[tokio::test]
    async fn returns_not_found_for_nonexistent_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;

        let res = app.delete_with_token(&routes::contest(99999), &admin).await;
        assert_eq!(res.status, 404);
    }

    #[tokio::test]
    async fn soft_deleted_contest_rejects_new_registration() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_softdel_contest_1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("contestant_softdel_1", "pass1234", "contestant")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Doomed Register", true).await;

        let delete_res = app.delete_with_token(&routes::contest(id), &admin).await;
        assert_eq!(delete_res.status, 204);

        let register_res = app
            .post_with_token(&routes::contest_register(id), &json!({}), &user)
            .await;
        assert_eq!(register_res.status, 404);
        assert_eq!(register_res.body["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn soft_deleted_contest_rejects_participant_management() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_softdel_contest_2", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("contestant_softdel_2", "pass1234", "contestant")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Doomed Manage", false).await;
        let user_id = app.get_with_token(routes::ME, &user).await.id();

        let delete_res = app.delete_with_token(&routes::contest(id), &admin).await;
        assert_eq!(delete_res.status, 204);

        let add_res = app
            .post_with_token(
                &routes::contest_participants(id),
                &json!({"user_id": user_id}),
                &admin,
            )
            .await;
        assert_eq!(add_res.status, 404);
        assert_eq!(add_res.body["code"], "NOT_FOUND");
    }
}

mod contest_problems {
    use super::*;

    /// Adding a problem while a deletion of it commits waits for the deletion,
    /// then finds no such problem: a contest never holds a deleted one.
    #[tokio::test]
    async fn adding_a_problem_waits_for_its_deletion_and_is_refused() {
        use sea_orm::{ConnectionTrait, Database, DbBackend, Statement, TransactionTrait};
        use std::time::Duration;

        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let problem_id = app.create_problem(&admin, "Deleted").await;
        let contest_id = app
            .create_contest(&admin, "Test Contest", true, false)
            .await;
        let other = Database::connect(&app.state.config.database.url)
            .await
            .unwrap();
        for (route, body) in [
            (
                routes::contest_problems(contest_id),
                json!({"problem_id": problem_id, "label": "A"}),
            ),
            (
                format!("{}/bulk", routes::contest_problems(contest_id)),
                json!({"problem_ids": [problem_id]}),
            ),
        ] {
            app.db
                .execute_unprepared("UPDATE problem SET deleted_at = NULL")
                .await
                .unwrap();
            let deletion = other.begin().await.unwrap();
            deletion
                .execute_unprepared(&format!(
                    "UPDATE problem SET deleted_at = NOW() WHERE id = {problem_id}"
                ))
                .await
                .unwrap();
            let add = app.post_with_token(&route, &body, &admin);
            tokio::pin!(add);
            let waiting = async {
                loop {
                    let blocked: bool = other
                        .query_one_raw(Statement::from_string(
                            DbBackend::Postgres,
                            "SELECT EXISTS (SELECT 1 FROM pg_stat_activity \
                             WHERE wait_event_type = 'Lock' \
                               AND datname = current_database()) AS blocked",
                        ))
                        .await
                        .unwrap()
                        .unwrap()
                        .try_get("", "blocked")
                        .unwrap();
                    if blocked {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            };
            tokio::select! {
                res = &mut add => panic!("the add did not wait: {}", res.text),
                r = tokio::time::timeout(Duration::from_secs(15), waiting) => {
                    r.expect("the add waits for the problem's lock");
                }
            }
            deletion.commit().await.unwrap();
            let res = add.await;
            assert!(res.text.contains("NOT_FOUND"), "{route}: {}", res.text);
        }
        let held: i64 = app
            .db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT COUNT(*) AS n FROM contest_problem",
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "n")
            .unwrap();
        assert_eq!(held, 0);
    }

    #[tokio::test]
    async fn admin_can_add_problem_to_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let problem_id = app.create_problem(&admin, "P1").await;

        let body = json!({"problem_id": problem_id, "label": "A"});
        let res = app
            .post_with_token(&routes::contest_problems(contest_id), &body, &admin)
            .await;

        assert_eq!(res.status, 201);
        assert_eq!(res.body["label"], "A");
        assert_eq!(res.body["problem_title"], "P1");
        assert_eq!(res.body["position"], 0);
    }

    #[tokio::test]
    async fn returns_conflict_for_duplicate_label() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;
        let p2 = app.create_problem(&admin, "P2").await;

        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let res = app
            .post_with_token(
                &routes::contest_problems(contest_id),
                &json!({"problem_id": p2, "label": "A"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 409);
        assert_eq!(res.body["code"], "CONFLICT");
    }

    #[tokio::test]
    async fn auto_increments_position_when_omitted() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;
        let p2 = app.create_problem(&admin, "P2").await;

        let r1 = app
            .post_with_token(
                &routes::contest_problems(contest_id),
                &json!({"problem_id": p1, "label": "A"}),
                &admin,
            )
            .await;
        let r2 = app
            .post_with_token(
                &routes::contest_problems(contest_id),
                &json!({"problem_id": p2, "label": "B"}),
                &admin,
            )
            .await;

        assert_eq!(r1.body["position"], 0);
        assert_eq!(r2.body["position"], 1);
    }

    #[tokio::test]
    async fn admin_can_list_contest_problems() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;
        let p2 = app.create_problem(&admin, "P2").await;

        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;
        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p2, "label": "B"}),
            &admin,
        )
        .await;

        let res = app
            .get_with_token(&routes::contest_problems(contest_id), &admin)
            .await;
        assert_eq!(res.status, 200);
        let data = res.body.as_array().unwrap();
        assert_eq!(data.len(), 2);
        assert_eq!(data[0]["label"], "A");
        assert!(data[0]["problem_title"].as_str().is_some());
    }

    #[tokio::test]
    async fn participant_can_see_problems_of_enrolled_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Private", false).await;
        let p1 = app.create_problem(&admin, "P1").await;

        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let uid = app.get_with_token(routes::ME, &user).await.id();
        app.post_with_token(
            &routes::contest_participants(contest_id),
            &json!({"user_id": uid}),
            &admin,
        )
        .await;

        let res = app
            .get_with_token(&routes::contest_problems(contest_id), &user)
            .await;
        assert_eq!(res.status, 200);
    }

    #[tokio::test]
    async fn admin_can_update_problem_label_and_position() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;

        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let patch = json!({"label": "Z", "position": 42});
        let res = app
            .patch_with_token(&routes::contest_problem(contest_id, p1), &patch, &admin)
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["label"], "Z");
        assert_eq!(res.body["position"], 42);
    }

    #[tokio::test]
    async fn empty_patch_returns_current_contest_problem() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;

        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let res = app
            .patch_with_token(&routes::contest_problem(contest_id, p1), &json!({}), &admin)
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["label"], "A");
        assert_eq!(res.body["problem_title"], "P1");
    }

    #[tokio::test]
    async fn admin_can_remove_problem_from_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;

        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let res = app
            .delete_with_token(&routes::contest_problem(contest_id, p1), &admin)
            .await;
        assert_eq!(res.status, 204);

        let list = app
            .get_with_token(&routes::contest_problems(contest_id), &admin)
            .await;
        assert_eq!(list.body.as_array().unwrap().len(), 0);
    }

    #[tokio::test]
    async fn returns_not_found_for_nonexistent_problem() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;

        let body = json!({"problem_id": 99999, "label": "X"});
        let res = app
            .post_with_token(&routes::contest_problems(contest_id), &body, &admin)
            .await;
        assert_eq!(res.status, 404);
    }

    #[tokio::test]
    async fn returns_conflict_for_duplicate_problem_id() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;

        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let res = app
            .post_with_token(
                &routes::contest_problems(contest_id),
                &json!({"problem_id": p1, "label": "B"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 409);
        assert_eq!(res.body["code"], "CONFLICT");
    }

    #[tokio::test]
    async fn returns_not_found_for_nonexistent_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let p1 = app.create_problem(&admin, "P1").await;

        let body = json!({"problem_id": p1, "label": "A"});
        let res = app
            .post_with_token(&routes::contest_problems(99999), &body, &admin)
            .await;
        assert_eq!(res.status, 404);
    }

    #[tokio::test]
    async fn contestant_cannot_add_problem_to_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;

        let body = json!({"problem_id": p1, "label": "A"});
        let res = app
            .post_with_token(&routes::contest_problems(contest_id), &body, &user)
            .await;
        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }

    #[tokio::test]
    async fn contestant_cannot_update_contest_problem() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;

        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let res = app
            .patch_with_token(
                &routes::contest_problem(contest_id, p1),
                &json!({"label": "Z"}),
                &user,
            )
            .await;
        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }

    #[tokio::test]
    async fn contestant_cannot_remove_contest_problem() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;

        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let res = app
            .delete_with_token(&routes::contest_problem(contest_id, p1), &user)
            .await;
        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }

    #[tokio::test]
    async fn update_returns_conflict_for_duplicate_label() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;
        let p2 = app.create_problem(&admin, "P2").await;

        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;
        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p2, "label": "B"}),
            &admin,
        )
        .await;

        let res = app
            .patch_with_token(
                &routes::contest_problem(contest_id, p2),
                &json!({"label": "A"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 409);
        assert_eq!(res.body["code"], "CONFLICT");
    }

    #[tokio::test]
    async fn update_with_same_label_succeeds() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;

        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let res = app
            .patch_with_token(
                &routes::contest_problem(contest_id, p1),
                &json!({"label": "A"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["label"], "A");
    }

    #[tokio::test]
    async fn rejects_empty_label_on_add_problem() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;

        let res = app
            .post_with_token(
                &routes::contest_problems(contest_id),
                &json!({"problem_id": p1, "label": "   "}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn rejects_label_exceeding_max_length() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;

        let res = app
            .post_with_token(
                &routes::contest_problems(contest_id),
                &json!({"problem_id": p1, "label": "ABCDEFGHIJK"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn rejects_negative_position_on_add_problem() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;

        let res = app
            .post_with_token(
                &routes::contest_problems(contest_id),
                &json!({"problem_id": p1, "label": "A", "position": -1}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn non_participant_cannot_see_problems_of_private_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Private", false).await;
        let p1 = app.create_problem(&admin, "P1").await;

        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let res = app
            .get_with_token(&routes::contest_problems(contest_id), &user)
            .await;
        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn admin_can_list_problems_before_contest_starts() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let body = json!({
            "title": "Future Contest",
            "description": "desc",
            "start_time": "2099-01-01T00:00:00Z",
            "end_time": "2099-01-02T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        let contest_id = app
            .post_with_token(routes::CONTESTS, &body, &admin)
            .await
            .id();
        let p1 = app.create_problem(&admin, "P1").await;
        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let res = app
            .get_with_token(&routes::contest_problems(contest_id), &admin)
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body.as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn participant_cannot_list_problems_before_contest_starts() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let body = json!({
            "title": "Future Contest",
            "description": "desc",
            "activate_time": "2020-01-01T00:00:00Z",
            "start_time": "2099-01-01T00:00:00Z",
            "end_time": "2099-01-02T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        let contest_id = app
            .post_with_token(routes::CONTESTS, &body, &admin)
            .await
            .id();

        let res = app
            .get_with_token(&routes::contest_problems(contest_id), &user)
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "CONTEST_NOT_STARTED");
    }

    #[tokio::test]
    async fn participant_can_list_problems_after_contest_starts() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Active", true).await;
        let p1 = app.create_problem(&admin, "P1").await;
        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let res = app
            .get_with_token(&routes::contest_problems(contest_id), &user)
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body.as_array().unwrap().len(), 1);
    }
}

mod contest_participants {
    use super::*;

    #[tokio::test]
    async fn admin_can_add_participant() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", false).await;

        let uid = app.get_with_token(routes::ME, &user).await.id();
        let body = json!({"user_id": uid});
        let res = app
            .post_with_token(&routes::contest_participants(contest_id), &body, &admin)
            .await;

        assert_eq!(res.status, 201);
        assert_eq!(res.body["user_id"], uid);
        assert_eq!(res.body["username"], "user1");
    }

    #[tokio::test]
    async fn returns_conflict_for_duplicate_participant() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", false).await;

        let uid = app.get_with_token(routes::ME, &user).await.id();
        let body = json!({"user_id": uid});
        app.post_with_token(&routes::contest_participants(contest_id), &body, &admin)
            .await;

        let res = app
            .post_with_token(&routes::contest_participants(contest_id), &body, &admin)
            .await;
        assert_eq!(res.status, 409);
        assert_eq!(res.body["code"], "CONFLICT");
    }

    #[tokio::test]
    async fn returns_not_found_for_nonexistent_user() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", false).await;

        let body = json!({"user_id": 99999});
        let res = app
            .post_with_token(&routes::contest_participants(contest_id), &body, &admin)
            .await;
        assert_eq!(res.status, 404);
    }

    #[tokio::test]
    async fn admin_can_list_participants() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;

        let uid = app.get_with_token(routes::ME, &user).await.id();
        app.post_with_token(
            &routes::contest_participants(contest_id),
            &json!({"user_id": uid}),
            &admin,
        )
        .await;

        let res = app
            .get_with_token(&routes::contest_participants(contest_id), &admin)
            .await;
        assert_eq!(res.status, 200);
        let data = res.body.as_array().unwrap();
        assert_eq!(data.len(), 1);
        assert_eq!(data[0]["username"], "user1");
    }

    #[tokio::test]
    async fn hidden_participant_list_denies_non_manager_participant() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_hide_list", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user_hide_list", "pass1234", "contestant")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Hidden list", true).await;

        let patch_res = app
            .patch_with_token(
                &routes::contest(contest_id),
                &json!({"show_participants_list": false}),
                &admin,
            )
            .await;
        assert_eq!(patch_res.status, 200, "patch failed: {}", patch_res.text);

        app.post_with_token(&routes::contest_register(contest_id), &json!({}), &user)
            .await;

        let res = app
            .get_with_token(&routes::contest_participants(contest_id), &user)
            .await;
        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }

    #[tokio::test]
    async fn hidden_participant_list_still_readable_by_contest_manager() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_hide_list2", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Hidden list 2", true).await;

        let patch_res = app
            .patch_with_token(
                &routes::contest(contest_id),
                &json!({"show_participants_list": false}),
                &admin,
            )
            .await;
        assert_eq!(patch_res.status, 200, "patch failed: {}", patch_res.text);

        let res = app
            .get_with_token(&routes::contest_participants(contest_id), &admin)
            .await;
        assert_eq!(res.status, 200);
    }

    #[tokio::test]
    async fn admin_can_remove_participant() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", false).await;

        let uid = app.get_with_token(routes::ME, &user).await.id();
        app.post_with_token(
            &routes::contest_participants(contest_id),
            &json!({"user_id": uid}),
            &admin,
        )
        .await;

        let res = app
            .delete_with_token(&routes::contest_participant(contest_id, uid), &admin)
            .await;
        assert_eq!(res.status, 204);

        let list = app
            .get_with_token(&routes::contest_participants(contest_id), &admin)
            .await;
        assert_eq!(list.body.as_array().unwrap().len(), 0);
    }

    #[tokio::test]
    async fn contestant_cannot_add_participant() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", false).await;

        let uid = app.get_with_token(routes::ME, &user).await.id();
        let res = app
            .post_with_token(
                &routes::contest_participants(contest_id),
                &json!({"user_id": uid}),
                &user,
            )
            .await;
        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }

    #[tokio::test]
    async fn contestant_cannot_remove_participant() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;

        let uid = app.get_with_token(routes::ME, &user).await.id();
        app.post_with_token(
            &routes::contest_participants(contest_id),
            &json!({"user_id": uid}),
            &admin,
        )
        .await;

        let res = app
            .delete_with_token(&routes::contest_participant(contest_id, uid), &user)
            .await;
        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }

    #[tokio::test]
    async fn participant_can_see_participant_list() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;

        app.post_with_token(&routes::contest_register(contest_id), &json!({}), &user)
            .await;

        let res = app
            .get_with_token(&routes::contest_participants(contest_id), &user)
            .await;
        assert_eq!(res.status, 200);
    }

    #[tokio::test]
    async fn list_marks_soft_deleted_participants_as_deleted() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_participant_soft_delete", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("participant_soft_deleted", "pass1234", "contestant")
            .await;
        let create_res = app
            .post_with_token(
                routes::CONTESTS,
                &json!({
                    "title": "C-soft-delete",
                    "description": "desc",
                    "activate_time": "2020-01-01T00:00:00Z",
                    "start_time": "2020-01-01T00:00:00Z",
                    "end_time": "2020-01-02T00:00:00Z",
                    "deactivate_time": "2020-01-03T00:00:00Z",
                    "is_public": true,
                    "contest_type": "standard",
                }),
                &admin,
            )
            .await;
        assert_eq!(
            create_res.status, 201,
            "create contest failed: {}",
            create_res.text
        );
        let contest_id = create_res.id();

        let user_id = app.get_with_token(routes::ME, &user).await.id();
        let add_res = app
            .post_with_token(
                &routes::contest_participants(contest_id),
                &json!({"user_id": user_id}),
                &admin,
            )
            .await;
        assert_eq!(
            add_res.status, 201,
            "add participant failed: {}",
            add_res.text
        );

        let delete_res = app
            .delete_with_token(&format!("{}/{}", routes::USERS, user_id), &admin)
            .await;
        assert_eq!(
            delete_res.status, 204,
            "delete user failed: {}",
            delete_res.text
        );

        let list_res = app
            .get_with_token(&routes::contest_participants(contest_id), &admin)
            .await;
        assert_eq!(
            list_res.status, 200,
            "list participants failed: {}",
            list_res.text
        );

        let participants = list_res
            .body
            .as_array()
            .expect("participants response should be array");
        let deleted_user = participants
            .iter()
            .find(|p| p["user_id"] == json!(user_id))
            .expect("deleted participant should remain in list");
        assert_eq!(deleted_user["username"], "participant_soft_deleted");
        assert_eq!(deleted_user["is_deleted"], true);
    }
}

mod contest_registration {
    use super::*;

    #[tokio::test]
    async fn user_can_register_for_public_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Public", true).await;

        let res = app
            .post_with_token(&routes::contest_register(id), &json!({}), &user)
            .await;
        assert_eq!(res.status, 201);
    }

    #[tokio::test]
    async fn user_cannot_register_for_private_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Private", false).await;

        let res = app
            .post_with_token(&routes::contest_register(id), &json!({}), &user)
            .await;
        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn user_cannot_register_for_never_activating_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user", "pass1234", "contestant")
            .await;

        let body = json!({
            "title": "Never",
            "description": "desc",
            "start_time": "2020-01-01T00:00:00Z",
            "end_time": "2020-01-02T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        let res = app.post_with_token(routes::CONTESTS, &body, &admin).await;
        let id = res.id();

        let res = app
            .post_with_token(&routes::contest_register(id), &json!({}), &user)
            .await;
        assert_eq!(res.status, 404);
    }

    #[tokio::test]
    async fn user_cannot_register_for_not_yet_activated_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user", "pass1234", "contestant")
            .await;

        let body = json!({
            "title": "Future",
            "description": "desc",
            "activate_time": "2099-01-01T00:00:00Z",
            "start_time": "2099-01-02T00:00:00Z",
            "end_time": "2099-01-03T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        let res = app.post_with_token(routes::CONTESTS, &body, &admin).await;
        let id = res.id();

        let res = app
            .post_with_token(&routes::contest_register(id), &json!({}), &user)
            .await;
        assert_eq!(res.status, 404);
    }

    #[tokio::test]
    async fn user_cannot_register_for_deactivated_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user", "pass1234", "contestant")
            .await;

        let body = json!({
            "title": "Dead",
            "description": "desc",
            "activate_time": "2020-01-01T00:00:00Z",
            "start_time": "2020-01-02T00:00:00Z",
            "end_time": "2020-01-03T00:00:00Z",
            "deactivate_time": "2020-01-04T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        let res = app.post_with_token(routes::CONTESTS, &body, &admin).await;
        let id = res.id();

        let res = app
            .post_with_token(&routes::contest_register(id), &json!({}), &user)
            .await;
        assert_eq!(res.status, 404);
    }

    #[tokio::test]
    async fn user_cannot_register_for_ended_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;

        let body = json!({
            "title": "Ended",
            "description": "desc",
            "activate_time": "2020-01-01T00:00:00Z",
            "start_time": "2020-01-01T00:00:00Z",
            "end_time": "2020-01-02T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        let create_res = app.post_with_token(routes::CONTESTS, &body, &admin).await;
        let id = create_res.id();

        let res = app
            .post_with_token(&routes::contest_register(id), &json!({}), &user)
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "CONTEST_ENDED");
    }

    #[tokio::test]
    async fn duplicate_registration_returns_conflict() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Public", true).await;

        app.post_with_token(&routes::contest_register(id), &json!({}), &user)
            .await;
        let res = app
            .post_with_token(&routes::contest_register(id), &json!({}), &user)
            .await;
        assert_eq!(res.status, 409);
        assert_eq!(res.body["code"], "CONFLICT");
    }

    #[tokio::test]
    async fn user_can_unregister_from_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        // Unregistering is only allowed before the contest starts.
        let mut body = valid_contest_body("Public", true);
        body["start_time"] = json!("2098-01-01T00:00:00Z");
        let res = app.post_with_token(routes::CONTESTS, &body, &admin).await;
        assert_eq!(res.status, 201, "{}", res.text);
        let id = res.id();

        app.post_with_token(&routes::contest_register(id), &json!({}), &user)
            .await;
        let res = app
            .delete_with_token(&routes::contest_register(id), &user)
            .await;
        assert_eq!(res.status, 204);
    }

    #[tokio::test]
    async fn unregister_returns_not_found_if_not_registered() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let mut body = valid_contest_body("Public", true);
        body["start_time"] = json!("2098-01-01T00:00:00Z");
        let id = app
            .post_with_token(routes::CONTESTS, &body, &admin)
            .await
            .id();

        let res = app
            .delete_with_token(&routes::contest_register(id), &user)
            .await;
        assert_eq!(res.status, 404);
    }

    #[tokio::test]
    async fn cannot_unregister_from_a_running_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let id = create_contest_as_admin(&app, &admin, "Public", true).await;
        app.post_with_token(&routes::contest_register(id), &json!({}), &user)
            .await;

        let res = app
            .delete_with_token(&routes::contest_register(id), &user)
            .await;
        assert_eq!(res.status, 400, "{}", res.text);
        assert_eq!(res.body["code"], "CONTEST_ALREADY_STARTED");
    }

    #[tokio::test]
    async fn unregister_from_a_private_contest_is_not_found() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let mut body = valid_contest_body("Private", false);
        body["start_time"] = json!("2098-01-01T00:00:00Z");
        let id = app
            .post_with_token(routes::CONTESTS, &body, &admin)
            .await
            .id();
        let uid = app.get_with_token(routes::ME, &user).await.id();
        let add = app
            .post_with_token(
                &routes::contest_participants(id),
                &json!({"user_id": uid}),
                &admin,
            )
            .await;
        assert!(add.status < 300, "{}", add.text);

        // Same answer as self-registration: the caller could not rejoin.
        let res = app
            .delete_with_token(&routes::contest_register(id), &user)
            .await;
        assert_eq!(res.status, 404, "{}", res.text);
        assert_eq!(res.body["message"], "Contest not found");
    }
}

mod contest_problem_reorder {
    use super::*;

    #[tokio::test]
    async fn admin_can_reorder_contest_problems() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;
        let p2 = app.create_problem(&admin, "P2").await;
        let p3 = app.create_problem(&admin, "P3").await;

        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;
        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p2, "label": "B"}),
            &admin,
        )
        .await;
        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p3, "label": "C"}),
            &admin,
        )
        .await;

        let body = json!({"problem_ids": [p3, p1, p2]});
        let res = app
            .put_with_token(&routes::contest_problems_reorder(contest_id), &body, &admin)
            .await;
        assert_eq!(res.status, 204);

        let list = app
            .get_with_token(&routes::contest_problems(contest_id), &admin)
            .await;
        assert_eq!(list.status, 200);
        let data = list.body.as_array().unwrap();
        assert_eq!(data[0]["label"], "C");
        assert_eq!(data[0]["position"], 0);
        assert_eq!(data[1]["label"], "A");
        assert_eq!(data[1]["position"], 1);
        assert_eq!(data[2]["label"], "B");
        assert_eq!(data[2]["position"], 2);

        // Asked to, the reorder labels them in the new order too.
        let body = json!({"problem_ids": [p3, p1, p2], "relabel": true});
        let res = app
            .put_with_token(&routes::contest_problems_reorder(contest_id), &body, &admin)
            .await;
        assert_eq!(res.status, 204, "{}", res.text);
        let list = app
            .get_with_token(&routes::contest_problems(contest_id), &admin)
            .await;
        let labelled: Vec<_> = list
            .body
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p["label"].clone(), p["problem_id"].clone()))
            .collect();
        assert_eq!(
            labelled,
            [
                (json!("A"), json!(p3)),
                (json!("B"), json!(p1)),
                (json!("C"), json!(p2)),
            ]
        );
    }

    #[tokio::test]
    async fn reorder_rejects_missing_problem_ids() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;
        let p2 = app.create_problem(&admin, "P2").await;

        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;
        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p2, "label": "B"}),
            &admin,
        )
        .await;

        let body = json!({"problem_ids": [p1]});
        let res = app
            .put_with_token(&routes::contest_problems_reorder(contest_id), &body, &admin)
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn reorder_rejects_extra_problem_ids() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;

        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let body = json!({"problem_ids": [p1, 99999]});
        let res = app
            .put_with_token(&routes::contest_problems_reorder(contest_id), &body, &admin)
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn reorder_rejects_duplicate_problem_ids() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;

        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let body = json!({"problem_ids": [p1, p1]});
        let res = app
            .put_with_token(&routes::contest_problems_reorder(contest_id), &body, &admin)
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn reorder_rejects_empty_list() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;

        let body = json!({"problem_ids": []});
        let res = app
            .put_with_token(&routes::contest_problems_reorder(contest_id), &body, &admin)
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn contestant_cannot_reorder_contest_problems() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "C1", true).await;
        let p1 = app.create_problem(&admin, "P1").await;

        app.post_with_token(
            &routes::contest_problems(contest_id),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let body = json!({"problem_ids": [p1]});
        let res = app
            .put_with_token(&routes::contest_problems_reorder(contest_id), &body, &user)
            .await;
        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }
}

mod bulk_delete_contest_problems {
    use super::*;

    #[tokio::test]
    async fn admin_can_bulk_delete_contest_problems() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_bdc1", "pass1234", "admin")
            .await;

        let cid = create_contest_as_admin(&app, &admin, "Bulk Del CP", false).await;
        let p1 = app.create_problem(&admin, "P1").await;
        let p2 = app.create_problem(&admin, "P2").await;
        let p3 = app.create_problem(&admin, "P3").await;

        app.post_with_token(
            &routes::contest_problems(cid),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;
        app.post_with_token(
            &routes::contest_problems(cid),
            &json!({"problem_id": p2, "label": "B"}),
            &admin,
        )
        .await;
        app.post_with_token(
            &routes::contest_problems(cid),
            &json!({"problem_id": p3, "label": "C"}),
            &admin,
        )
        .await;

        let res = app
            .delete_with_body_and_token(
                &routes::contest_problems_bulk(cid),
                &json!({"problem_ids": [p1, p2]}),
                &admin,
            )
            .await;

        assert_eq!(res.status, 200);
        assert_eq!(res.body["removed"], 2);

        let list = app
            .get_with_token(&routes::contest_problems(cid), &admin)
            .await;
        assert_eq!(list.status, 200);
        let data = list.body.as_array().expect("response should be array");
        assert_eq!(data.len(), 1);
        assert_eq!(data[0]["problem_id"], p3);
    }

    #[tokio::test]
    async fn returns_validation_error_for_empty_ids() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_bdc2", "pass1234", "admin")
            .await;

        let cid = create_contest_as_admin(&app, &admin, "Bulk Del CP", false).await;

        let res = app
            .delete_with_body_and_token(
                &routes::contest_problems_bulk(cid),
                &json!({"problem_ids": []}),
                &admin,
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn returns_validation_error_for_duplicate_ids() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_bdc3", "pass1234", "admin")
            .await;

        let cid = create_contest_as_admin(&app, &admin, "Bulk Del CP", false).await;
        let p1 = app.create_problem(&admin, "P1").await;

        app.post_with_token(
            &routes::contest_problems(cid),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let res = app
            .delete_with_body_and_token(
                &routes::contest_problems_bulk(cid),
                &json!({"problem_ids": [p1, p1]}),
                &admin,
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn returns_not_found_for_nonexistent_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_bdc4", "pass1234", "admin")
            .await;

        let res = app
            .delete_with_body_and_token(
                &routes::contest_problems_bulk(99999),
                &json!({"problem_ids": [1]}),
                &admin,
            )
            .await;

        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn returns_not_found_for_ids_not_in_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_bdc5", "pass1234", "admin")
            .await;

        let cid = create_contest_as_admin(&app, &admin, "Bulk Del CP", false).await;
        let p1 = app.create_problem(&admin, "P1").await;
        let p_other = app.create_problem(&admin, "P Other").await;

        app.post_with_token(
            &routes::contest_problems(cid),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let res = app
            .delete_with_body_and_token(
                &routes::contest_problems_bulk(cid),
                &json!({"problem_ids": [p1, p_other]}),
                &admin,
            )
            .await;

        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn contestant_cannot_bulk_delete_contest_problems() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_bdc6", "pass1234", "admin")
            .await;
        let contestant = app
            .create_authenticated_user("contestant_bdc6", "pass1234")
            .await;

        let cid = create_contest_as_admin(&app, &admin, "Bulk Del CP", false).await;
        let p1 = app.create_problem(&admin, "P1").await;

        app.post_with_token(
            &routes::contest_problems(cid),
            &json!({"problem_id": p1, "label": "A"}),
            &admin,
        )
        .await;

        let res = app
            .delete_with_body_and_token(
                &routes::contest_problems_bulk(cid),
                &json!({"problem_ids": [p1]}),
                &contestant,
            )
            .await;

        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }
}

mod bulk_add_participants {
    use super::*;

    #[tokio::test]
    async fn admin_can_add_existing_users_by_username() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_bap1", "pass1234", "admin")
            .await;

        let cid = app.create_contest(&admin, "BAP Contest", true, false).await;

        app.create_authenticated_user("existuser1", "pass1234")
            .await;
        app.create_authenticated_user("existuser2", "pass1234")
            .await;

        let res = app
            .post_with_token(
                &routes::contest_participants_bulk(cid),
                &json!({"usernames": ["existuser1", "existuser2"]}),
                &admin,
            )
            .await;

        assert_eq!(res.status, 200);
        let added = res.body["added"].as_array().expect("added array");
        assert_eq!(added.len(), 2);
        assert!(res.body["not_found"].as_array().unwrap().is_empty());
        assert!(res.body["created"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn reports_not_found_for_nonexistent_usernames() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_bap2", "pass1234", "admin")
            .await;

        let cid = app.create_contest(&admin, "BAP Contest", true, false).await;

        let res = app
            .post_with_token(
                &routes::contest_participants_bulk(cid),
                &json!({"usernames": ["zzzfake_nonexist"]}),
                &admin,
            )
            .await;

        assert_eq!(res.status, 200);
        let not_found = res.body["not_found"].as_array().expect("not_found array");
        assert_eq!(not_found.len(), 1);
        assert_eq!(not_found[0], "zzzfake_nonexist");
        assert!(res.body["added"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn admin_can_create_and_enroll_new_users() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_bap3", "pass1234", "admin")
            .await;

        let cid = app.create_contest(&admin, "BAP Contest", true, false).await;

        let res = app
            .post_with_token(
                &routes::contest_participants_bulk(cid),
                &json!({
                    "create_users": [
                        {"username": "newuser_bap3"}
                    ]
                }),
                &admin,
            )
            .await;

        assert_eq!(res.status, 200);
        let created = res.body["created"].as_array().expect("created array");
        assert_eq!(created.len(), 1);
        assert_eq!(created[0]["username"], "newuser_bap3");
        assert!(created[0]["password"].as_str().is_some());
        assert!(created[0]["user_id"].as_i64().is_some());
    }

    #[tokio::test]
    async fn created_user_can_login_with_returned_password() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_bap4", "pass1234", "admin")
            .await;

        let cid = app.create_contest(&admin, "BAP Contest", true, false).await;

        let res = app
            .post_with_token(
                &routes::contest_participants_bulk(cid),
                &json!({
                    "create_users": [
                        {"username": "logintest_bap4"}
                    ]
                }),
                &admin,
            )
            .await;

        assert_eq!(res.status, 200);
        let created = res.body["created"].as_array().expect("created array");
        let password = created[0]["password"].as_str().expect("password");

        let login_res = app
            .post_without_token(
                routes::LOGIN,
                &json!({"username": "logintest_bap4", "password": password}),
            )
            .await;

        assert_eq!(login_res.status, 200);
        assert!(login_res.body["token"].as_str().is_some());
    }

    #[tokio::test]
    async fn handles_already_enrolled_users() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_bap5", "pass1234", "admin")
            .await;

        let cid = app.create_contest(&admin, "BAP Contest", true, false).await;

        let user_token = app
            .create_authenticated_user("enrolled_bap5", "pass1234")
            .await;
        app.register_for_contest(cid, &user_token).await;

        let res = app
            .post_with_token(
                &routes::contest_participants_bulk(cid),
                &json!({"usernames": ["enrolled_bap5"]}),
                &admin,
            )
            .await;

        assert_eq!(res.status, 200);
        let already = res.body["already_enrolled"]
            .as_array()
            .expect("already_enrolled");
        assert_eq!(already.len(), 1);
        assert_eq!(already[0]["username"], "enrolled_bap5");
        assert!(res.body["added"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn mixed_request_with_all_categories() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_bap6", "pass1234", "admin")
            .await;

        let cid = app.create_contest(&admin, "BAP Contest", true, false).await;

        let enrolled_token = app
            .create_authenticated_user("enrolled_bap6", "pass1234")
            .await;
        app.register_for_contest(cid, &enrolled_token).await;

        app.create_authenticated_user("notenrolled_bap6", "pass1234")
            .await;

        let res = app
            .post_with_token(
                &routes::contest_participants_bulk(cid),
                &json!({
                    "usernames": ["enrolled_bap6", "notenrolled_bap6", "fakename_bap6"],
                    "create_users": [{"username": "brandnew_bap6"}]
                }),
                &admin,
            )
            .await;

        assert_eq!(res.status, 200);

        let added = res.body["added"].as_array().expect("added");
        let created = res.body["created"].as_array().expect("created");
        let already = res.body["already_enrolled"]
            .as_array()
            .expect("already_enrolled");
        let not_found = res.body["not_found"].as_array().expect("not_found");

        assert_eq!(added.len(), 1);
        assert_eq!(added[0]["username"], "notenrolled_bap6");

        assert_eq!(created.len(), 1);
        assert_eq!(created[0]["username"], "brandnew_bap6");

        assert_eq!(already.len(), 1);
        assert_eq!(already[0]["username"], "enrolled_bap6");

        assert_eq!(not_found.len(), 1);
        assert_eq!(not_found[0], "fakename_bap6");
    }

    #[tokio::test]
    async fn returns_validation_error_for_empty_request() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_bap7", "pass1234", "admin")
            .await;

        let cid = app.create_contest(&admin, "BAP Contest", true, false).await;

        let res = app
            .post_with_token(&routes::contest_participants_bulk(cid), &json!({}), &admin)
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    /// A contest's roster arrives as one CSV of a few thousand usernames. It
    /// enrolls in one request: the known users are added, the ones already
    /// enrolled are reported as such, and each unknown username is reported
    /// in the roster's order without failing the rest.
    #[tokio::test]
    async fn enrolls_a_5000_row_roster_in_one_request_and_reports_unknown_usernames() {
        use sea_orm::ConnectionTrait;

        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_bap_roster", "pass1234", "admin")
            .await;
        let cid = app
            .create_contest(&admin, "Roster Contest", true, false)
            .await;

        // 4,990 accounts exist; every 500th roster row names none.
        app.db
            .execute_unprepared(
                "INSERT INTO \"user\" (username, display_name, credentials_changed_at) \
                 SELECT 'roster_' || g, 'Team ' || g, now() \
                 FROM generate_series(1, 5000) g WHERE g % 500 <> 0",
            )
            .await
            .expect("insert roster accounts");
        let usernames: Vec<String> = (1..=5000).map(|g| format!("roster_{g}")).collect();
        let unknown: Vec<String> = (1..=5000)
            .filter(|g| g % 500 == 0)
            .map(|g| format!("roster_{g}"))
            .collect();

        // Ten are enrolled already.
        let first = app
            .post_with_token(
                &routes::contest_participants_bulk(cid),
                &json!({"usernames": usernames[..10]}),
                &admin,
            )
            .await;
        assert_eq!(first.status, 200, "{}", first.text);

        let res = app
            .post_with_token(
                &routes::contest_participants_bulk(cid),
                &json!({"usernames": usernames}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["added"].as_array().unwrap().len(), 4980);
        assert_eq!(res.body["already_enrolled"].as_array().unwrap().len(), 10);
        assert_eq!(res.body["not_found"], json!(unknown));

        let enrolled: i64 = app
            .db
            .query_one_raw(sea_orm::Statement::from_string(
                sea_orm::DatabaseBackend::Postgres,
                format!("SELECT count(*) AS n FROM contest_user WHERE contest_id = {cid}"),
            ))
            .await
            .expect("count enrolled")
            .expect("a row")
            .try_get("", "n")
            .expect("n");
        assert_eq!(enrolled, 4990);
    }

    #[tokio::test]
    async fn rejects_more_usernames_than_one_roster_holds() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_bap_toomany", "pass1234", "admin")
            .await;
        let cid = app
            .create_contest(&admin, "Roster Contest", true, false)
            .await;
        let usernames: Vec<String> = (0..=10_000).map(|g| format!("u{g}")).collect();
        let res = app
            .post_with_token(
                &routes::contest_participants_bulk(cid),
                &json!({"usernames": usernames}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 400, "{}", res.text);
    }

    #[tokio::test]
    async fn contestant_cannot_bulk_add_participants() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_bap8", "pass1234", "admin")
            .await;
        let contestant = app
            .create_authenticated_user("contestant_bap8", "pass1234")
            .await;

        let cid = app.create_contest(&admin, "BAP Contest", true, false).await;

        let res = app
            .post_with_token(
                &routes::contest_participants_bulk(cid),
                &json!({"usernames": ["someone"]}),
                &contestant,
            )
            .await;

        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }
}

/// A contest must say which contest type judges it. The server never falls
/// back to a default type: the alphabetically first registered type depends
/// on plugin names and can land on a tournament format that rejects every
/// submission.
mod contest_type_required {
    use super::*;
    use sea_orm::{ActiveModelTrait, EntityTrait, Set};
    use server::entity::contest;

    fn contest_body(contest_type: Option<&str>) -> serde_json::Value {
        let mut body = json!({
            "title": "Typed",
            "description": "desc",
            "activate_time": "2020-01-01T00:00:00Z",
            "start_time": "2020-01-01T00:00:00Z",
            "end_time": "2099-01-02T00:00:00Z",
            "is_public": true,
        });
        if let Some(t) = contest_type {
            body["contest_type"] = json!(t);
        }
        body
    }

    #[tokio::test]
    async fn creating_a_contest_requires_a_registered_type() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_contest_type", "password123", "admin")
            .await;

        for (body, what) in [
            (contest_body(None), "missing"),
            (contest_body(Some("")), "empty"),
            (contest_body(Some("no-such-format")), "unregistered"),
        ] {
            let res = app.post_with_token(routes::CONTESTS, &body, &token).await;
            assert_eq!(res.status, 400, "{what} type: {}", res.text);
        }

        let ok = app
            .post_with_token(routes::CONTESTS, &contest_body(Some("standard")), &token)
            .await;
        assert_eq!(ok.status, 201, "{}", ok.text);
        assert_eq!(ok.body["contest_type"], "standard");

        let bad_update = app
            .patch_with_token(
                &routes::contest(ok.id()),
                &json!({"contest_type": "no-such-format"}),
                &token,
            )
            .await;
        assert_eq!(bad_update.status, 400, "{}", bad_update.text);
    }

    /// Contests created before the type was required keep a NULL type. They
    /// accept no submissions or code runs until an admin sets one.
    #[tokio::test]
    async fn an_untyped_contest_accepts_no_submissions_until_a_type_is_set() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_untyped", "password123", "admin")
            .await;
        let problem_id = app.create_problem(&admin, "Untyped contest problem").await;
        let created = app
            .post_with_token(routes::CONTESTS, &contest_body(Some("standard")), &admin)
            .await;
        let contest_id = created.id();
        app.add_problem_to_contest(contest_id, problem_id, &admin)
            .await;
        let mut legacy: contest::ActiveModel = contest::Entity::find_by_id(contest_id)
            .one(&app.db)
            .await
            .unwrap()
            .unwrap()
            .into();
        legacy.contest_type = Set(None);
        legacy.update(&app.db).await.unwrap();

        let user = app
            .create_authenticated_user("untyped_user", "pass1234")
            .await;
        app.register_for_contest(contest_id, &user).await;
        let files = json!([{"filename": "main.cpp", "content": "int main() {}"}]);

        let submit = app
            .post_with_token(
                &routes::contest_problem_submissions(contest_id, problem_id),
                &json!({"files": files, "language": "cpp"}),
                &user,
            )
            .await;
        assert_eq!(submit.status, 409, "{}", submit.text);

        let run = app
            .post_with_token(
                &routes::contest_problem_code_runs(contest_id, problem_id),
                &json!({
                    "files": files,
                    "language": "cpp",
                    "custom_test_cases": [{"input": "1", "expected_output": "1"}],
                }),
                &user,
            )
            .await;
        assert_eq!(run.status, 409, "{}", run.text);

        let fixed = app
            .patch_with_token(
                &routes::contest(contest_id),
                &json!({"contest_type": "standard"}),
                &admin,
            )
            .await;
        assert_eq!(fixed.status, 200, "{}", fixed.text);
        let submit = app
            .post_with_token(
                &routes::contest_problem_submissions(contest_id, problem_id),
                &json!({"files": files, "language": "cpp"}),
                &user,
            )
            .await;
        assert_eq!(submit.status, 201, "{}", submit.text);
    }
}

mod contest_list_projection {
    use super::*;

    /// Each row of `GET /contests` carries the contest's `contest_type`, matching
    /// the detail view, so the admin list never shows a contest without a type.
    #[tokio::test]
    async fn list_contests_includes_contest_type() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("ac_admin", "password123", "admin")
            .await;
        let cid = app.create_contest(&admin, "C", true, true).await;

        let one = app.get_with_token(&routes::contest(cid), &admin).await;
        assert_eq!(one.body["contest_type"], "standard", "control: detail view");

        let list = app.get_with_token(routes::CONTESTS, &admin).await;
        let row = list.body["data"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r["id"] == cid))
            .expect("contest listed");
        assert_eq!(row["contest_type"], "standard", "list row: {row}");
    }
}

mod unregistration_window {
    use super::*;

    /// A participant cannot unregister from a contest that has ended. Standings
    /// are built from `contest_user` rows, so leaving afterwards would erase the
    /// participant from the final results.
    #[tokio::test]
    async fn cannot_unregister_after_contest_end() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("ac_admin", "password123", "admin")
            .await;
        let contestant = app
            .create_user_with_role("ac_p", "password123", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C", true, true).await;
        app.register_for_contest(cid, &contestant).await;

        let end = app
            .patch_with_token(
                &routes::contest(cid),
                &json!({"end_time": "2021-01-01T00:00:00Z"}),
                &admin,
            )
            .await;
        assert!(end.status < 300, "end contest: {}", end.text);

        let res = app
            .delete_with_token(&routes::contest_register(cid), &contestant)
            .await;
        assert!(
            (400..500).contains(&res.status),
            "unregister after end returned {}: {}",
            res.status,
            res.text
        );
    }
}

mod soft_deleted_contest_children {
    use super::*;

    /// Contest-problem config endpoints 404 once the contest is soft-deleted, as
    /// contest-scope config does, so an upsert cannot re-create the config rows
    /// the delete purged.
    #[tokio::test]
    async fn deleted_contest_rejects_contest_problem_config_writes() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("ac_admin", "password123", "admin")
            .await;
        let cid = app.create_contest(&admin, "C", true, true).await;
        let pid = app.create_problem(&admin, "P").await;
        app.add_problem_to_contest(cid, pid, &admin).await;

        let del = app.delete_with_token(&routes::contest(cid), &admin).await;
        assert!(del.status < 300, "delete contest: {}", del.text);

        let body = json!({"config": {"time_limit": 2000}});
        let contest_scope = app
            .put_with_token(
                &routes::contest_config_ns(cid, "test-plugin", "limits"),
                &body,
                &admin,
            )
            .await;
        assert_eq!(contest_scope.status, 404, "control: contest scope 404s");

        let res = app
            .put_with_token(
                &routes::contest_problem_config_ns(cid, pid, "test-plugin", "limits"),
                &body,
                &admin,
            )
            .await;
        assert_eq!(
            res.status, 404,
            "wrote config for a deleted contest: {}",
            res.text
        );
    }

    /// Clarification lookups require an active contest too, so toggling a reply's
    /// visibility 404s once the contest is soft-deleted.
    #[tokio::test]
    async fn deleted_contest_rejects_reply_visibility_toggle() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("ac_admin", "password123", "admin")
            .await;
        let contestant = app
            .create_user_with_role("ac_p", "password123", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C", true, false).await;
        app.register_for_contest(cid, &contestant).await;
        let q = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &json!({"content": "Q?", "clarification_type": "question"}),
                &contestant,
            )
            .await;
        assert!(q.status < 300, "{}", q.text);
        let clar_id = q.id();
        let reply = app
            .post_with_token(
                &routes::contest_clarification_reply(cid, clar_id),
                &json!({"content": "A.", "is_public": false}),
                &admin,
            )
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text);
        let reply_id = reply.body["replies"][0]["id"].as_i64().unwrap() as i32;

        let del = app.delete_with_token(&routes::contest(cid), &admin).await;
        assert!(del.status < 300, "delete contest: {}", del.text);

        let res = app
            .post_with_token(
                &routes::contest_clarification_reply_public(cid, clar_id, reply_id),
                &json!({ "is_public": true }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 404, "{}", res.text);
    }
}

mod participant_seats {
    use super::*;

    async fn enroll(app: &TestApp, admin: &str, contest_id: i32, username: &str) -> i32 {
        let token = app
            .create_user_with_role(username, "pass1234", "contestant")
            .await;
        let uid = app.get_with_token(routes::ME, &token).await.id();
        let res = app
            .post_with_token(
                &routes::contest_participants(contest_id),
                &json!({"user_id": uid}),
                admin,
            )
            .await;
        assert_eq!(res.status, 201, "enroll failed: {}", res.text);
        uid
    }

    fn seats_route(contest_id: i32) -> String {
        format!("{}/seats", routes::contest_participants(contest_id))
    }

    fn seat_route(contest_id: i32, uid: i32) -> String {
        format!("{}/seat", routes::contest_participant(contest_id, uid))
    }

    #[tokio::test]
    async fn manager_seats_one_participant_and_blank_clears_it() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("seat_admin", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Seats", true).await;
        let uid = enroll(&app, &admin, contest_id, "seat_team1").await;

        let res = app
            .put_with_token(
                &seat_route(contest_id, uid),
                &json!({"room": "  Hall B ", "seat": "B12"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["room"], "Hall B");
        assert_eq!(res.body["seat"], "B12");

        let res = app
            .put_with_token(
                &seat_route(contest_id, uid),
                &json!({"room": "Hall B", "seat": "  "}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert!(res.body["seat"].is_null());
    }

    #[tokio::test]
    async fn seat_with_control_characters_is_refused() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("seat_admin2", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Seats 2", true).await;
        let uid = enroll(&app, &admin, contest_id, "seat_team2").await;

        let res = app
            .put_with_token(
                &seat_route(contest_id, uid),
                &json!({"room": null, "seat": "B\n12"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 400, "{}", res.text);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn seat_plan_seats_the_enrolled_and_names_the_rest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("seat_admin3", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Seats 3", true).await;
        enroll(&app, &admin, contest_id, "plan_a").await;
        enroll(&app, &admin, contest_id, "plan_b").await;

        let res = app
            .put_with_token(
                &seats_route(contest_id),
                &json!({"seats": [
                    {"username": "plan_a", "room": "Hall A", "seat": "A1"},
                    {"username": "plan_b", "room": "Hall B", "seat": "B10"},
                    {"username": "nobody", "room": "Hall B", "seat": "B11"},
                ]}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["updated"], 2);
        assert_eq!(res.body["not_enrolled"], json!(["nobody"]));

        let list = app
            .get_with_token(&routes::contest_participants(contest_id), &admin)
            .await;
        let rows = list.body.as_array().unwrap();
        let a = rows.iter().find(|r| r["username"] == "plan_a").unwrap();
        assert_eq!(a["room"], "Hall A");
        assert_eq!(a["seat"], "A1");
    }

    fn seating_route(contest_id: i32) -> String {
        format!("{}/seating", routes::contest_participants(contest_id))
    }

    #[tokio::test]
    async fn seat_plan_and_one_seat_set_the_machine_and_blank_clears_it() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("machine_admin", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Machines", true).await;
        let uid = enroll(&app, &admin, contest_id, "machine_a").await;

        let res = app
            .put_with_token(
                &seats_route(contest_id),
                &json!({"seats": [
                    {"username": "machine_a", "room": "Hall A", "seat": "A1", "machine": " lab-a-01 "},
                ]}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let list = app
            .get_with_token(&routes::contest_participants(contest_id), &admin)
            .await;
        assert_eq!(list.body[0]["machine"], "lab-a-01");

        let res = app
            .put_with_token(
                &seat_route(contest_id, uid),
                &json!({"room": "Hall A", "seat": "A1", "machine": "lab-a-02"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["machine"], "lab-a-02");

        let res = app
            .put_with_token(
                &seat_route(contest_id, uid),
                &json!({"room": "Hall A", "seat": "A1", "machine": ""}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert!(res.body["machine"].is_null());
    }

    /// The seating reads the whole contest in walking order, counts each
    /// room, and names the seats two teams share however each is spelled, and
    /// the machines, compared trimmed and case-folded.
    #[tokio::test]
    async fn seating_counts_rooms_orders_seats_and_names_shared_ones() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("seating_admin", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Seating", true).await;
        for name in ["st_a10", "st_a2", "st_dup", "st_b1", "st_b01", "st_none"] {
            enroll(&app, &admin, contest_id, name).await;
        }
        let res = app
            .put_with_token(
                &seats_route(contest_id),
                &json!({"seats": [
                    {"username": "st_a10", "room": "Hall A", "seat": "A10", "machine": "PC-1"},
                    {"username": "st_a2", "room": "Hall A", "seat": "A2", "members": ["Ann"]},
                    {"username": "st_dup", "room": "Hall A", "seat": "a2", "machine": "pc-1"},
                    {"username": "st_b1", "room": "Hall B", "seat": "B1"},
                    {"username": "st_b01", "room": "hall-b", "seat": "Ｂ-01"},
                ]}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);

        let res = app.get_with_token(&seating_route(contest_id), &admin).await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["total"], 6);
        assert_eq!(res.body["seated"], 5);
        assert_eq!(
            res.body["rooms"],
            json!([
                {"room": "Hall A", "teams": 3, "seated": 3},
                {"room": "Hall B", "teams": 1, "seated": 1},
                {"room": "hall-b", "teams": 1, "seated": 1},
                {"room": null, "teams": 1, "seated": 0},
            ])
        );
        let order: Vec<&str> = res.body["seats"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["username"].as_str().unwrap())
            .collect();
        assert_eq!(
            order,
            ["st_a2", "st_dup", "st_a10", "st_b1", "st_b01", "st_none"]
        );
        assert_eq!(res.body["seats"][0]["members"], json!(["Ann"]));
        assert_eq!(
            res.body["conflicts"],
            json!([
                {"room": "Hall A", "seat": "A2", "usernames": ["st_a2", "st_dup"]},
                {"room": "Hall B", "seat": "B1", "usernames": ["st_b1", "st_b01"]},
            ])
        );
        assert_eq!(
            res.body["machine_conflicts"],
            json!([{"machine": "pc-1", "usernames": ["st_dup", "st_a10"]}])
        );

        let contestant = app
            .create_user_with_role("st_outsider", "pass1234", "contestant")
            .await;
        let res = app
            .get_with_token(&seating_route(contest_id), &contestant)
            .await;
        assert_eq!(res.status, 403, "{}", res.text);
    }

    #[tokio::test]
    async fn roster_keeps_one_room_or_those_with_none() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("roomfilter_admin", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Room filter", true).await;
        for name in ["rf_a", "rf_b", "rf_none"] {
            enroll(&app, &admin, contest_id, name).await;
        }
        let res = app
            .put_with_token(
                &seats_route(contest_id),
                &json!({"seats": [
                    {"username": "rf_a", "room": "Hall A", "seat": "1"},
                    {"username": "rf_b", "room": "Hall B", "seat": "1"},
                ]}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let roster = |query: &'static str| {
            let app = &app;
            let admin = &admin;
            async move {
                let res = app
                    .get_with_token(
                        &format!(
                            "{}/roster?{query}",
                            routes::contest_participants(contest_id)
                        ),
                        admin,
                    )
                    .await;
                assert_eq!(res.status, 200, "{}", res.text);
                res.body["data"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| r["username"].as_str().unwrap().to_string())
                    .collect::<Vec<_>>()
            }
        };
        assert_eq!(roster("room=Hall%20A").await, ["rf_a"]);
        assert_eq!(roster("room=").await, ["rf_none"]);
        assert_eq!(roster("room=Hall%20C").await, Vec::<String>::new());
    }

    fn members_route(contest_id: i32, uid: i32) -> String {
        format!("{}/members", routes::contest_participant(contest_id, uid))
    }

    #[tokio::test]
    async fn manager_sets_a_teams_members_and_an_empty_list_clears_them() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("members_admin", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Members", true).await;
        let uid = enroll(&app, &admin, contest_id, "members_team1").await;

        let res = app
            .put_with_token(
                &members_route(contest_id, uid),
                &json!({"members": ["  Alice Wang ", "", "李明"]}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["members"], json!(["Alice Wang", "李明"]));

        let res = app
            .put_with_token(
                &members_route(contest_id, uid),
                &json!({"members": ["A\nB"]}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 400, "{}", res.text);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");

        let res = app
            .put_with_token(
                &members_route(contest_id, uid),
                &json!({"members": []}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["members"], json!([]));
    }

    /// A room-only sheet or a dialog opened before a colleague's change
    /// leaves every field it does not give alone; null, blank and an empty
    /// list clear.
    #[tokio::test]
    async fn a_field_left_out_keeps_its_value_and_null_clears_it() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("keep_admin", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Keep", true).await;
        let uid = enroll(&app, &admin, contest_id, "keep_a").await;
        let put_row = async |row: serde_json::Value| {
            let res = app
                .put_with_token(&seats_route(contest_id), &json!({"seats": [row]}), &admin)
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            assert_eq!(res.body["updated"], 1, "{}", res.text);
        };
        let stored = async || {
            let list = app
                .get_with_token(&routes::contest_participants(contest_id), &admin)
                .await;
            let row = &list.body[0];
            json!([
                row["room"],
                row["seat"],
                row["machine"],
                row["members"],
                row["organization"],
                row["short_name"],
                row["pronunciation"],
            ])
        };
        put_row(json!({
            "username": "keep_a", "room": "Hall A", "seat": "A1", "machine": "lab-01",
            "members": ["Ann", "Bo"], "organization": "PKU", "short_name": "P1",
            "pronunciation": "pee one",
        }))
        .await;

        put_row(json!({"username": "keep_a", "room": "Hall B"})).await;
        assert_eq!(
            stored().await,
            json!([
                "Hall B",
                "A1",
                "lab-01",
                ["Ann", "Bo"],
                "PKU",
                "P1",
                "pee one"
            ])
        );

        let res = app
            .put_with_token(&seat_route(contest_id, uid), &json!({"seat": "B2"}), &admin)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(
            stored().await,
            json!([
                "Hall B",
                "B2",
                "lab-01",
                ["Ann", "Bo"],
                "PKU",
                "P1",
                "pee one"
            ])
        );
        let res = app
            .put_with_token(&seat_route(contest_id, uid), &json!({}), &admin)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["machine"], "lab-01");
        let res = app
            .put_with_token(
                &seat_route(contest_id, uid),
                &json!({"machine": null}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["machine"], json!(null));
        assert_eq!(res.body["seat"], "B2");

        put_row(json!({
            "username": "keep_a", "room": null, "seat": " ", "members": null,
            "organization": null, "short_name": "",
        }))
        .await;
        assert_eq!(
            stored().await,
            json!([null, null, null, [], null, null, "pee one"])
        );
    }

    /// A seat plan row carries the team's members with its seat; a row that
    /// leaves them out keeps them, and an empty list clears them.
    #[tokio::test]
    async fn seat_plan_sets_keeps_and_clears_members() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("members_admin2", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Members 2", true).await;
        enroll(&app, &admin, contest_id, "mplan_a").await;
        enroll(&app, &admin, contest_id, "mplan_b").await;

        let res = app
            .put_with_token(
                &seats_route(contest_id),
                &json!({"seats": [
                    {"username": "mplan_a", "room": null, "seat": "A1",
                     "members": ["Alice", "Bob"]},
                    {"username": "mplan_b", "room": null, "seat": "B1",
                     "members": ["Carol"]},
                ]}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let res = app
            .put_with_token(
                &seats_route(contest_id),
                &json!({"seats": [
                    {"username": "mplan_a", "seat": "A2"},
                    {"username": "mplan_b", "seat": "B2", "members": []},
                ]}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);

        let list = app
            .get_with_token(&routes::contest_participants(contest_id), &admin)
            .await;
        let rows = list.body.as_array().unwrap();
        let member_list =
            |name: &str| rows.iter().find(|r| r["username"] == name).unwrap()["members"].clone();
        assert_eq!(member_list("mplan_a"), json!(["Alice", "Bob"]));
        assert_eq!(member_list("mplan_b"), json!([]));
    }

    #[tokio::test]
    async fn contestants_neither_set_nor_list_members() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("members_admin3", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Members 3", true).await;
        let user = app
            .create_user_with_role("members_peek", "pass1234", "contestant")
            .await;
        app.post_with_token(&routes::contest_register(contest_id), &json!({}), &user)
            .await;
        let uid = app.get_with_token(routes::ME, &user).await.id();
        let res = app
            .put_with_token(
                &members_route(contest_id, uid),
                &json!({"members": ["Alice"]}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);

        let res = app
            .put_with_token(
                &members_route(contest_id, uid),
                &json!({"members": ["Eve"]}),
                &user,
            )
            .await;
        assert_eq!(res.status, 403, "{}", res.text);

        let list = app
            .get_with_token(&routes::contest_participants(contest_id), &user)
            .await;
        assert_eq!(list.status, 200, "{}", list.text);
        let row = &list.body.as_array().unwrap()[0];
        assert_eq!(row["members"], json!([]), "members leaked: {row}");
    }

    fn profile_route(contest_id: i32, uid: i32) -> String {
        format!("{}/profile", routes::contest_participant(contest_id, uid))
    }

    /// A team's profile is trimmed, and refused past its limits. A blank or
    /// null field is cleared and one left out keeps what is stored, so an
    /// editor that sends what it changed leaves a colleague's change alone.
    #[tokio::test]
    async fn a_profile_field_left_out_stays_and_a_blank_one_clears() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("profile_admin", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Profile", true).await;
        let uid = enroll(&app, &admin, contest_id, "profile_team1").await;

        let res = app
            .put_with_token(
                &profile_route(contest_id, uid),
                &json!({"organization": " 清华大学 ", "short_name": "THU-1",
                        "pronunciation": "ching-hwa one"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["organization"], "清华大学");
        assert_eq!(res.body["short_name"], "THU-1");
        assert_eq!(res.body["pronunciation"], "ching-hwa one");

        let long = "x".repeat(33);
        let res = app
            .put_with_token(
                &profile_route(contest_id, uid),
                &json!({"short_name": long}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 400, "{}", res.text);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");

        let res = app
            .put_with_token(
                &profile_route(contest_id, uid),
                &json!({"organization": "  ", "short_name": "THU-1"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["organization"], json!(null));
        assert_eq!(res.body["short_name"], "THU-1");
        assert_eq!(res.body["pronunciation"], "ching-hwa one");

        let res = app
            .put_with_token(
                &profile_route(contest_id, uid),
                &json!({"pronunciation": null}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["short_name"], "THU-1");
        assert_eq!(res.body["pronunciation"], json!(null));
    }

    /// A seat plan row carries the team's profile; the roster search finds a
    /// team by its school; contestants read none of it.
    #[tokio::test]
    async fn seat_plan_sets_the_profile_and_the_roster_finds_a_team_by_school() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("profile_admin2", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Profile 2", true).await;
        enroll(&app, &admin, contest_id, "pplan_a").await;
        enroll(&app, &admin, contest_id, "pplan_b").await;

        let res = app
            .put_with_token(
                &seats_route(contest_id),
                &json!({"seats": [
                    {"username": "pplan_a", "room": null, "seat": "A1",
                     "organization": "Peking University", "short_name": "PKU",
                     "pronunciation": "bay-jing"},
                    {"username": "pplan_b", "room": null, "seat": "B1"},
                ]}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["updated"], 2);

        let roster = app
            .get_with_token(
                &format!(
                    "{}/roster?search=peking",
                    routes::contest_participants(contest_id)
                ),
                &admin,
            )
            .await;
        assert_eq!(roster.status, 200, "{}", roster.text);
        let rows = roster.body["data"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{}", roster.text);
        assert_eq!(rows[0]["username"], "pplan_a");
        assert_eq!(rows[0]["short_name"], "PKU");
        assert_eq!(rows[0]["pronunciation"], "bay-jing");

        let user = app
            .create_user_with_role("profile_peek", "pass1234", "contestant")
            .await;
        app.post_with_token(&routes::contest_register(contest_id), &json!({}), &user)
            .await;
        let list = app
            .get_with_token(&routes::contest_participants(contest_id), &user)
            .await;
        assert_eq!(list.status, 200, "{}", list.text);
        for row in list.body.as_array().unwrap() {
            assert_eq!(row["organization"], json!(null), "leaked: {row}");
            assert_eq!(row["pronunciation"], json!(null), "leaked: {row}");
        }
    }

    #[tokio::test]
    async fn seat_plan_with_a_duplicate_row_is_refused() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("seat_admin4", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Seats 4", true).await;
        enroll(&app, &admin, contest_id, "dup_a").await;

        let res = app
            .put_with_token(
                &seats_route(contest_id),
                &json!({"seats": [
                    {"username": "dup_a", "room": null, "seat": "A1"},
                    {"username": "dup_a", "room": null, "seat": "A2"},
                ]}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 400, "{}", res.text);
    }

    #[tokio::test]
    async fn contestants_neither_set_nor_see_seats() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("seat_admin5", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Seats 5", true).await;
        let user = app
            .create_user_with_role("seat_peek", "pass1234", "contestant")
            .await;
        app.post_with_token(&routes::contest_register(contest_id), &json!({}), &user)
            .await;
        let uid = app.get_with_token(routes::ME, &user).await.id();
        let res = app
            .put_with_token(
                &seat_route(contest_id, uid),
                &json!({"room": "Hall A", "seat": "A1"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);

        let res = app
            .put_with_token(
                &seat_route(contest_id, uid),
                &json!({"room": "Hall A", "seat": "A2"}),
                &user,
            )
            .await;
        assert_eq!(res.status, 403);

        let list = app
            .get_with_token(&routes::contest_participants(contest_id), &user)
            .await;
        assert_eq!(list.status, 200, "{}", list.text);
        let row = &list.body.as_array().unwrap()[0];
        assert!(row["seat"].is_null(), "seat leaked: {row}");
        assert!(row["room"].is_null(), "room leaked: {row}");

        let res = app
            .put_with_token(
                &seats_route(contest_id),
                &json!({"seats": [{"username": "seat_peek", "room": "Hall A", "seat": "A3"}]}),
                &user,
            )
            .await;
        assert_eq!(res.status, 403, "{}", res.text);
    }

    /// Seats are contest children: once the contest is soft-deleted neither
    /// a single seat nor a seat plan can be written.
    #[tokio::test]
    async fn deleted_contest_rejects_seat_writes() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("seat_admin6", "pass1234", "admin")
            .await;
        let contest_id = create_contest_as_admin(&app, &admin, "Seats 6", true).await;
        let uid = enroll(&app, &admin, contest_id, "seat_gone").await;

        let del = app
            .delete_with_token(&routes::contest(contest_id), &admin)
            .await;
        assert!(del.status < 300, "delete contest: {}", del.text);

        let res = app
            .put_with_token(
                &seat_route(contest_id, uid),
                &json!({"room": "Hall A", "seat": "A1"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 404, "seated in a deleted contest: {}", res.text);

        let res = app
            .put_with_token(
                &seats_route(contest_id),
                &json!({"seats": [{"username": "seat_gone", "room": "Hall A", "seat": "A1"}]}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 404, "{}", res.text);
    }
}
