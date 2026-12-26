use serde_json::json;

use crate::common::{TestApp, routes};

mod list_users {
    use super::*;

    #[tokio::test]
    async fn admin_can_list_all_users_with_full_fields() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_user", "securepass", "admin")
            .await;
        let _alice_token = app.create_authenticated_user("alice", "securepass").await;

        let res = app.get_with_token(routes::USERS, &admin_token).await;

        assert_eq!(res.status, 200, "list users failed: {}", res.text);
        let users = res.body["data"]
            .as_array()
            .expect("users response should be an array");
        assert!(users.len() >= 2);

        let admin = users
            .iter()
            .find(|u| u["username"] == "admin_user")
            .expect("admin_user should exist");
        assert!(admin["roles"].as_array().unwrap().contains(&json!("admin")));
        assert!(admin["id"].is_number());
        assert!(admin["created_at"].is_string());
        // The user API must never expose the stored password hash (or any
        // password material) to clients.
        assert!(
            admin.get("password").is_none(),
            "user response must not include a password field"
        );

        let alice = users
            .iter()
            .find(|u| u["username"] == "alice")
            .expect("alice should exist");
        assert_eq!(alice["roles"], json!(["contestant"]));
    }

    /// The list pages on the server: a user is found by username, display
    /// name or id, narrowed to a role, in a stable order across pages.
    #[tokio::test]
    async fn users_are_paged_and_found_by_name_role_or_id() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("pager_admin", "securepass", "admin")
            .await;
        for i in 0..12 {
            app.create_authenticated_user(&format!("member_{i:02}"), "securepass")
                .await;
        }
        let page = |query: &str| {
            let path = format!("{}?{query}", routes::USERS);
            let (app, admin) = (&app, &admin);
            async move {
                let res = app.get_with_token(&path, admin).await;
                assert_eq!(res.status, 200, "{}", res.text);
                res.body
            }
        };
        let names = |body: &serde_json::Value| -> Vec<String> {
            body["data"]
                .as_array()
                .unwrap()
                .iter()
                .map(|u| u["username"].as_str().unwrap().to_string())
                .collect()
        };

        let first = page("search=MEMBER_&sort_by=username&sort_order=asc&per_page=5").await;
        assert_eq!(first["pagination"]["total"], 12);
        assert_eq!(first["pagination"]["total_pages"], 3);
        assert_eq!(
            names(&first),
            [
                "member_00",
                "member_01",
                "member_02",
                "member_03",
                "member_04"
            ]
        );
        let last = page("search=member_&sort_by=username&sort_order=asc&per_page=5&page=3").await;
        assert_eq!(names(&last), ["member_10", "member_11"]);

        let admins = page("role=admin").await;
        assert_eq!(names(&admins), ["pager_admin"]);
        let id = admins["data"][0]["id"].as_i64().unwrap();
        assert_eq!(
            names(&page(&format!("search=%23{id}")).await),
            ["pager_admin"]
        );
        assert_eq!(page("search=50%25").await["pagination"]["total"], 0);

        let res = app
            .get_with_token(&format!("{}?sort_by=password", routes::USERS), &admin)
            .await;
        assert_eq!(res.status, 400, "{}", res.text);
    }

    /// A judge runs a contest's roster without managing users: the lookup
    /// finds the accounts a team sheet names, and the ones left to add.
    #[tokio::test]
    async fn a_judge_finds_whom_to_enroll() {
        let app = TestApp::spawn().await;
        let judge = app
            .create_user_with_role("lookup_judge", "securepass", "judge")
            .await;
        for name in ["member_00", "member_01", "member_02"] {
            app.create_authenticated_user(name, "securepass").await;
        }
        let found = |query: String| {
            let (app, judge) = (&app, &judge);
            async move {
                let res = app
                    .get_with_token(&format!("{}/lookup?{query}", routes::USERS), judge)
                    .await;
                assert_eq!(res.status, 200, "{}", res.text);
                let users = res.body.as_array().unwrap().clone();
                users
                    .iter()
                    .map(|u| {
                        (
                            u["username"].as_str().unwrap().to_string(),
                            u["id"].as_i64().unwrap(),
                        )
                    })
                    .collect::<Vec<_>>()
            }
        };

        // Named in any case, as a list of users to import names them.
        let named = found("usernames=Member_00,MEMBER_02,nobody".into()).await;
        let names: Vec<&str> = named.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["member_00", "member_02"]);
        let many = vec!["x"; 101].join(",");
        let res = app
            .get_with_token(
                &format!("{}/lookup?usernames={many}", routes::USERS),
                &judge,
            )
            .await;
        assert_eq!(res.status, 400, "{}", res.text);

        let admin = app
            .create_user_with_role("lookup_admin", "securepass", "admin")
            .await;
        let contest = app.create_contest(&admin, "Cup", true, true).await;
        let res = app
            .post_with_token(
                &format!("/api/v1/contests/{contest}/participants"),
                &json!({ "user_id": named[0].1 }),
                &judge,
            )
            .await;
        assert!(res.status < 300, "{}", res.text);
        let left = found(format!("search=member_&not_in_contest={contest}")).await;
        let left: Vec<&str> = left.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(left, ["member_01", "member_02"]);
    }

    /// A submission viewer names users in a filter without managing them:
    /// the lookup answers names only, and only to those who see every
    /// submission or manage users.
    #[tokio::test]
    async fn a_submission_viewer_finds_users_by_name() {
        let app = TestApp::spawn().await;
        let setter = app
            .create_user_with_role("lookup_setter", "securepass", "problem_setter")
            .await;
        let alice = app
            .create_authenticated_user("alice_lookup", "securepass")
            .await;
        app.create_authenticated_user("bob_lookup", "securepass")
            .await;

        let res = app
            .get_with_token(&format!("{}/lookup?search=ALICE", routes::USERS), &setter)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let found = res.body.as_array().unwrap();
        assert_eq!(found.len(), 1, "{}", res.text);
        assert_eq!(found[0]["username"], "alice_lookup");
        assert!(found[0].get("roles").is_none(), "{}", res.text);

        let res = app
            .get_with_token(&format!("{}/lookup?search=lookup", routes::USERS), &alice)
            .await;
        assert_eq!(res.status, 403, "{}", res.text);
    }

    #[tokio::test]
    async fn non_admin_cannot_list_all_users() {
        let app = TestApp::spawn().await;
        let token = app.create_authenticated_user("alice", "securepass").await;

        let res = app.get_with_token(routes::USERS, &token).await;

        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }

    #[tokio::test]
    async fn list_users_requires_token() {
        let app = TestApp::spawn().await;

        let res = app.get_without_token(routes::USERS).await;

        assert_eq!(res.status, 401);
        assert_eq!(res.body["code"], "TOKEN_MISSING");
    }
}

mod user_deletion {
    use super::*;

    #[tokio::test]
    async fn a_started_contest_blocks_deletion_even_once_hidden() {
        use sea_orm::{ActiveModelTrait, EntityTrait, Set};
        use server::entity::{contest, contest_user};

        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_delete_hidden", "securepass", "admin")
            .await;
        let victim_token = app
            .create_authenticated_user("victim_delete_hidden", "securepass")
            .await;
        let victim_id = app.get_with_token(routes::ME, &victim_token).await.id();
        let contest_id = app
            .create_contest(&admin_token, "Ran then hidden", true, false)
            .await;
        contest_user::ActiveModel {
            contest_id: Set(contest_id),
            user_id: Set(victim_id),
            registered_at: Set(chrono::Utc::now()),
            room: Set(None),
            seat: Set(None),
            ..Default::default()
        }
        .insert(&app.db)
        .await
        .unwrap();
        let mut hidden: contest::ActiveModel = contest::Entity::find_by_id(contest_id)
            .one(&app.db)
            .await
            .unwrap()
            .unwrap()
            .into();
        hidden.activate_time = Set(None);
        hidden.update(&app.db).await.unwrap();

        let res = app
            .delete_with_token(&routes::user(victim_id), &admin_token)
            .await;
        assert_eq!(res.status, 409, "{}", res.text);
        assert!(
            contest_user::Entity::find_by_id((contest_id, victim_id))
                .one(&app.db)
                .await
                .unwrap()
                .is_some(),
            "the registration standings are built from survives"
        );
    }

    #[tokio::test]
    async fn admin_can_soft_delete_user_and_hide_from_list() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_delete_1", "securepass", "admin")
            .await;
        let victim_token = app
            .create_authenticated_user("victim_delete_1", "securepass")
            .await;
        let victim_id = app.get_with_token(routes::ME, &victim_token).await.id();

        let delete_res = app
            .delete_with_token(&routes::user(victim_id), &admin_token)
            .await;
        assert_eq!(delete_res.status, 204, "delete failed: {}", delete_res.text);

        let list_res = app.get_with_token(routes::USERS, &admin_token).await;
        assert_eq!(list_res.status, 200, "list failed: {}", list_res.text);
        let users = list_res.body["data"]
            .as_array()
            .expect("users response should be an array");
        assert!(
            users.iter().all(|u| u["id"] != json!(victim_id)),
            "soft-deleted user should not be returned by /users"
        );
    }

    #[tokio::test]
    async fn soft_deleted_user_cannot_login_again() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_delete_2", "securepass", "admin")
            .await;
        let username = "victim_delete_2";
        let password = "securepass";
        let victim_token = app.create_authenticated_user(username, password).await;
        let victim_id = app.get_with_token(routes::ME, &victim_token).await.id();

        let delete_res = app
            .delete_with_token(&routes::user(victim_id), &admin_token)
            .await;
        assert_eq!(delete_res.status, 204, "delete failed: {}", delete_res.text);

        let login_res = app
            .post_without_token(
                routes::LOGIN,
                &json!({"username": username, "password": password}),
            )
            .await;
        assert_eq!(login_res.status, 401);
        assert_eq!(login_res.body["code"], "INVALID_CREDENTIALS");
    }

    #[tokio::test]
    async fn soft_deleted_user_cannot_refresh_token() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_delete_3", "securepass", "admin")
            .await;
        let username = "victim_delete_3";
        let password = "securepass";
        let victim_token = app.create_authenticated_user(username, password).await;
        let victim_id = app.get_with_token(routes::ME, &victim_token).await.id();

        let delete_res = app
            .delete_with_token(&routes::user(victim_id), &admin_token)
            .await;
        assert_eq!(delete_res.status, 204, "delete failed: {}", delete_res.text);

        let refresh_res = app.post_without_token(routes::REFRESH, &json!({})).await;
        assert_eq!(refresh_res.status, 401);
        assert_eq!(refresh_res.body["code"], "TOKEN_INVALID");
    }

    #[tokio::test]
    async fn can_register_same_username_after_soft_delete() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_delete_3", "securepass", "admin")
            .await;
        let username = "recyclable_user";
        let password = "securepass";

        let reg1 = app
            .post_without_token(
                routes::REGISTER,
                &json!({"username": username, "password": password}),
            )
            .await;
        assert_eq!(
            reg1.status, 201,
            "initial registration failed: {}",
            reg1.text
        );

        let login1 = app
            .post_without_token(
                routes::LOGIN,
                &json!({"username": username, "password": password}),
            )
            .await;
        assert_eq!(login1.status, 200, "initial login failed: {}", login1.text);
        let first_user_id = login1.body["id"]
            .as_i64()
            .expect("login response should contain user id") as i32;

        let delete_res = app
            .delete_with_token(&routes::user(first_user_id), &admin_token)
            .await;
        assert_eq!(delete_res.status, 204, "delete failed: {}", delete_res.text);

        let reg2 = app
            .post_without_token(
                routes::REGISTER,
                &json!({"username": username, "password": password}),
            )
            .await;
        assert_eq!(
            reg2.status, 201,
            "re-registration should be allowed after soft delete: {}",
            reg2.text
        );
        assert_ne!(reg2.body["id"], json!(first_user_id));
    }
}

mod user_modification {
    use super::*;

    #[tokio::test]
    async fn admin_can_update_user_password_and_login_works() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_mod", "securepass", "admin")
            .await;
        let victim_token = app.create_authenticated_user("victim", "old_pass").await;
        let victim_id = app.get_with_token(routes::ME, &victim_token).await.id();

        let res = app
            .patch_with_token(
                &routes::user(victim_id),
                &json!({"password": "new_secure_pass"}),
                &admin_token,
            )
            .await;
        assert_eq!(res.status, 200);

        let refresh_res = app.post_without_token(routes::REFRESH, &json!({})).await;
        assert_eq!(refresh_res.status, 401);
        assert_eq!(refresh_res.body["code"], "TOKEN_INVALID");

        let login_old = app
            .post_without_token(
                routes::LOGIN,
                &json!({"username": "victim", "password": "old_pass"}),
            )
            .await;
        assert_eq!(login_old.status, 401);

        let login_new = app
            .post_without_token(
                routes::LOGIN,
                &json!({"username": "victim", "password": "new_secure_pass"}),
            )
            .await;
        assert_eq!(login_new.status, 200);
    }

    #[tokio::test]
    async fn user_cannot_modify_themselves_without_permission() {
        let app = TestApp::spawn().await;
        let token = app
            .create_authenticated_user("self_hacker", "securepass")
            .await;
        let id = app.get_with_token(routes::ME, &token).await.id();

        let res = app
            .patch_with_token(&routes::user(id), &json!({"username": "new_name"}), &token)
            .await;

        assert_eq!(res.status, 403);
    }

    #[tokio::test]
    async fn admin_can_assign_and_unassign_roles() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_role_mgr", "securepass", "admin")
            .await;
        let user_token = app
            .create_authenticated_user("role_victim", "securepass")
            .await;
        let user_id = app.get_with_token(routes::ME, &user_token).await.id();

        let assign_res = app
            .post_with_token(
                &routes::user_roles(user_id),
                &json!({"role": "problem_setter"}),
                &admin_token,
            )
            .await;
        assert_eq!(assign_res.status, 201);

        let refresh_res = app.post_without_token(routes::REFRESH, &json!({})).await;
        assert_eq!(refresh_res.status, 401);
        assert_eq!(refresh_res.body["code"], "TOKEN_INVALID");

        let login_res = app
            .post_without_token(
                routes::LOGIN,
                &json!({"username": "role_victim", "password": "securepass"}),
            )
            .await;
        assert_eq!(login_res.status, 200);
        let roles = login_res.body["roles"].as_array().unwrap();
        assert!(roles.contains(&json!("problem_setter")));

        let unassign_res = app
            .delete_with_token(&routes::user_role(user_id, "problem_setter"), &admin_token)
            .await;
        assert_eq!(unassign_res.status, 204);

        // A role change ends the user's sessions, so the old token learns
        // from `/me` that it must sign in again; a new sign-in lacks the role.
        let me_res_after = app.get_with_token(routes::ME, &user_token).await;
        assert_eq!(me_res_after.status, 401, "{}", me_res_after.text);
        let login_res = app
            .post_without_token(
                routes::LOGIN,
                &json!({"username": "role_victim", "password": "securepass"}),
            )
            .await;
        assert_eq!(login_res.status, 200);
        assert!(
            !login_res.body["roles"]
                .as_array()
                .unwrap()
                .contains(&json!("problem_setter"))
        );
    }
}

mod role_management {
    use super::*;

    #[tokio::test]
    async fn admin_can_list_all_roles() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("super_admin", "securepass", "admin")
            .await;

        let res = app.get_with_token(routes::ROLES, &admin_token).await;
        assert_eq!(res.status, 200);
        let roles = res.body.as_array().unwrap();
        assert!(roles.contains(&json!("admin")));
        assert!(roles.contains(&json!("contestant")));

        // Who manages accounts picks their roles from it, without managing
        // roles.
        let accounts = app
            .create_user_with_permissions("accounts", "securepass", &["user:manage"])
            .await;
        let res = app.get_with_token(routes::ROLES, &accounts).await;
        assert_eq!(res.status, 200, "{}", res.text);
        let judge = app
            .create_user_with_role("roles_judge", "securepass", "judge")
            .await;
        let res = app.get_with_token(routes::ROLES, &judge).await;
        assert_eq!(res.status, 403, "{}", res.text);
    }

    /// The venue roles ship built in, since roles are not created through
    /// the API: a runner holds only `contest:assist`, and a judge runs
    /// contests without managing users.
    #[tokio::test]
    async fn the_venue_roles_ship_with_their_permissions() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("super_admin", "securepass", "admin")
            .await;
        let permissions = |role: &'static str| {
            let app = &app;
            let admin_token = &admin_token;
            async move {
                let res = app
                    .get_with_token(&routes::role_permissions(role), admin_token)
                    .await;
                assert_eq!(res.status, 200, "{}", res.text);
                let mut names: Vec<String> = res
                    .body
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|p| p.as_str().unwrap().to_owned())
                    .collect();
                names.sort();
                names
            }
        };
        assert_eq!(permissions("runner").await, ["contest:assist"]);
        assert_eq!(
            permissions("judge").await,
            [
                "contest:assist",
                "contest:manage",
                "submission:rejudge",
                "submission:view_all"
            ]
        );

        let judge = app
            .create_user_with_role("venue_judge", "securepass", "judge")
            .await;
        let res = app.get_with_token(routes::USERS, &judge).await;
        assert_eq!(res.status, 403, "{}", res.text);
    }

    #[tokio::test]
    async fn admin_can_manage_role_permissions() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("super_admin", "securepass", "admin")
            .await;
        let test_role = "contestant";

        let grant_res = app
            .post_with_token(
                &routes::role_permissions(test_role),
                &json!({"permission": "problem:create"}),
                &admin_token,
            )
            .await;
        assert_eq!(grant_res.status, 201);

        let list_res = app
            .get_with_token(&routes::role_permissions(test_role), &admin_token)
            .await;
        let perms = list_res.body.as_array().unwrap();
        assert!(perms.contains(&json!("problem:create")));

        let revoke_res = app
            .delete_with_token(
                &routes::role_permission(test_role, "problem:create"),
                &admin_token,
            )
            .await;
        assert_eq!(revoke_res.status, 204);

        let list_res_final = app
            .get_with_token(&routes::role_permissions(test_role), &admin_token)
            .await;
        assert!(
            !list_res_final
                .body
                .as_array()
                .unwrap()
                .contains(&json!("problem:create"))
        );
    }

    #[tokio::test]
    async fn regular_user_cannot_access_role_permissions() {
        let app = TestApp::spawn().await;
        let token = app.create_authenticated_user("peasant", "securepass").await;

        let res = app
            .get_with_token(&routes::role_permissions("admin"), &token)
            .await;
        assert_eq!(res.status, 403);
    }
}

mod user_creation {
    use super::*;
    use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
    use server::entity::user;

    #[tokio::test]
    async fn manager_can_create_user_with_default_roles_and_supplied_password() {
        let app = TestApp::spawn().await;
        let manager = app
            .create_user_with_permissions("manager", "securepass", &["user:manage"])
            .await;
        let response = app
            .post_with_token(
                routes::USERS,
                &json!({"username": "  new_user  ", "password": " supplied_pass "}),
                &manager,
            )
            .await;
        assert_eq!(response.status, 201, "{}", response.text);
        assert_eq!(response.body["username"], "new_user");
        assert_eq!(response.body["roles"], json!(["contestant"]));
        assert!(response.body["created_at"].is_string());
        let login = app
            .post_without_token(
                routes::LOGIN,
                &json!({"username": "new_user", "password": " supplied_pass "}),
            )
            .await;
        assert_eq!(login.status, 200, "{}", login.text);
        assert_eq!(login.body["roles"], json!(["contestant"]));
        let stored = user::Entity::find_by_id(response.id())
            .one(&app.db)
            .await
            .unwrap()
            .unwrap();
        assert_ne!(stored.password.as_deref(), Some(" supplied_pass "));
        let list = app.get_with_token(routes::USERS, &manager).await;
        assert!(
            list.body["data"]
                .as_array()
                .unwrap()
                .iter()
                .all(|u| u.get("password").is_none())
        );
    }

    #[tokio::test]
    async fn bulk_create_returns_working_generated_and_supplied_credentials() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "securepass", "admin")
            .await;
        let response = app.post_with_token("/api/v1/users/bulk", &json!({"users": [
            {"username": "generated"}, {"username": "supplied", "password": "custom_pass123"}
        ]}), &admin).await;
        assert_eq!(response.status, 201, "{}", response.text);
        let users = response.body.as_array().unwrap();
        assert_eq!(users.len(), 2);
        assert_eq!(users[0]["password"].as_str().unwrap().len(), 16);
        assert_eq!(users[1]["password"], "custom_pass123");
        for user in users {
            let login = app
                .post_without_token(
                    routes::LOGIN,
                    &json!({"username": user["username"], "password": user["password"]}),
                )
                .await;
            assert_eq!(login.status, 200, "{}", login.text);
            assert_eq!(login.body["roles"], json!(["contestant"]));
        }
    }

    #[tokio::test]
    async fn a_bulk_import_takes_a_full_batch_in_one_request() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "securepass", "admin")
            .await;
        let max = server::models::user::BULK_CREATE_USERS_MAX;
        assert!(max >= 1000, "a 5,000-seat round imports in a few requests");
        let contestants = || async {
            server::entity::user_role::Entity::find()
                .filter(server::entity::user_role::Column::Role.eq("contestant"))
                .count(&app.db)
                .await
                .unwrap()
        };
        let before = contestants().await;
        let users: Vec<_> = (0..max)
            .map(|i| json!({"username": format!("seat_{i:05}")}))
            .collect();
        let response = app
            .post_with_token("/api/v1/users/bulk", &json!({"users": users}), &admin)
            .await;
        assert_eq!(response.status, 201, "{}", response.text);
        assert_eq!(response.body.as_array().unwrap().len(), max);
        assert_eq!(contestants().await - before, max as u64);
        let last = &response.body[max - 1];
        let login = app
            .post_without_token(
                routes::LOGIN,
                &json!({"username": last["username"], "password": last["password"]}),
            )
            .await;
        assert_eq!(login.status, 200, "{}", login.text);
    }

    #[tokio::test]
    async fn creation_requires_user_manage_and_authentication() {
        let app = TestApp::spawn().await;
        let contestant = app
            .create_authenticated_user("contestant", "securepass")
            .await;
        let role_manager = app
            .create_user_with_permissions("role_manager", "securepass", &["role:manage"])
            .await;
        for (path, body) in [
            (routes::USERS, json!({"username": "forbidden"})),
            (
                "/api/v1/users/bulk",
                json!({"users": [{"username": "forbidden"}]}),
            ),
        ] {
            assert_eq!(app.post_without_token(path, &body).await.status, 401);
            for token in [&contestant, &role_manager] {
                let response = app.post_with_token(path, &body, token).await;
                assert_eq!(response.status, 403, "{}", response.text);
                assert_eq!(response.body["code"], "PERMISSION_DENIED");
            }
        }
        assert_eq!(
            user::Entity::find()
                .filter(user::Column::Username.eq("forbidden"))
                .count(&app.db)
                .await
                .unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn invalid_batches_create_no_users() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "securepass", "admin")
            .await;
        let invalid_batches = vec![
            json!([]),
            json!([
                {"username": "valid"}, {"username": "bad-name"}
            ]),
            json!([
                {"username": "duplicate"}, {"username": " Duplicate "}
            ]),
            json!([
                {"username": "valid"}, {"username": "other", "password": "short"}
            ]),
            json!([
                {"username": "valid"}, {"username": "other", "password": "é".repeat(65)}
            ]),
            json!(
                (0..=server::models::user::BULK_CREATE_USERS_MAX)
                    .map(|i| json!({"username": format!("user_{i}")}))
                    .collect::<Vec<_>>()
            ),
        ];
        for users in invalid_batches {
            let response = app
                .post_with_token("/api/v1/users/bulk", &json!({"users": users}), &admin)
                .await;
            assert_eq!(response.status, 400, "{}", response.text);
            assert_eq!(response.body["code"], "VALIDATION_ERROR");
        }
        assert_eq!(user::Entity::find().count(&app.db).await.unwrap(), 1);
        for body in [
            json!({"username": ""}),
            json!({"username": "x".repeat(33)}),
            json!({"username": "invalid name"}),
            json!({"username": "valid", "password": ""}),
        ] {
            assert_eq!(
                app.post_with_token(routes::USERS, &body, &admin)
                    .await
                    .status,
                400
            );
        }
    }

    #[tokio::test]
    async fn existing_user_conflicts_never_modify_credentials_or_create_partial_batch() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "securepass", "admin")
            .await;
        app.create_authenticated_user("existing", "original_pass")
            .await;
        for (path, body) in [
            (
                routes::USERS,
                json!({"username": "existing", "password": "replacement_pass"}),
            ),
            (
                "/api/v1/users/bulk",
                json!({"users": [
                    {"username": "fresh"}, {"username": "existing", "password": "replacement_pass"}
                ]}),
            ),
        ] {
            let response = app.post_with_token(path, &body, &admin).await;
            assert_eq!(response.status, 409, "{}", response.text);
            assert_eq!(response.body["code"], "USERNAME_TAKEN");
        }
        assert!(
            user::Entity::find()
                .filter(user::Column::Username.eq("fresh"))
                .one(&app.db)
                .await
                .unwrap()
                .is_none()
        );
        let login = app
            .post_without_token(
                routes::LOGIN,
                &json!({"username": "existing", "password": "original_pass"}),
            )
            .await;
        assert_eq!(login.status, 200);
    }

    #[tokio::test]
    async fn failed_role_assignment_rolls_back_new_account() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "securepass", "admin")
            .await;
        server::entity::role_permission::Entity::delete_many()
            .filter(server::entity::role_permission::Column::Role.eq("contestant"))
            .exec(&app.db)
            .await
            .unwrap();
        server::entity::role::Entity::delete_by_id("contestant")
            .exec(&app.db)
            .await
            .unwrap();
        let response = app
            .post_with_token(routes::USERS, &json!({"username": "rolled_back"}), &admin)
            .await;
        assert_eq!(response.status, 500, "{}", response.text);
        assert!(
            user::Entity::find()
                .filter(user::Column::Username.eq("rolled_back"))
                .one(&app.db)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn bulk_insert_failure_rolls_back_earlier_accounts() {
        use sea_orm::{ConnectionTrait, DbBackend, Statement};
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "securepass", "admin")
            .await;
        // Simulate a constraint failure after the early username check, on the
        // second insert, to exercise rollback of the first account and its roles.
        app.db.execute_raw(Statement::from_string(DbBackend::Postgres, r#"
            CREATE FUNCTION reject_late_account() RETURNS trigger AS $$
            BEGIN
                IF NEW.username = 'late_conflict' THEN
                    RAISE EXCEPTION 'simulated concurrent username collision' USING ERRCODE = '23505';
                END IF;
                RETURN NEW;
            END;
            $$ LANGUAGE plpgsql;
        "#)).await.unwrap();
        app.db
            .execute_raw(Statement::from_string(
                DbBackend::Postgres,
                r#"
            CREATE TRIGGER reject_late_account BEFORE INSERT ON "user"
            FOR EACH ROW EXECUTE FUNCTION reject_late_account();
        "#,
            ))
            .await
            .unwrap();
        let response = app
            .post_with_token(
                "/api/v1/users/bulk",
                &json!({"users": [
                    {"username": "first_account"}, {"username": "late_conflict"}
                ]}),
                &admin,
            )
            .await;
        assert_eq!(response.status, 409, "{}", response.text);
        assert_eq!(response.body["code"], "USERNAME_TAKEN");
        assert_eq!(user::Entity::find().count(&app.db).await.unwrap(), 1);
    }

    #[tokio::test]
    async fn stale_manager_token_cannot_create_accounts() {
        use sea_orm::{ActiveModelTrait, Set};
        let app = TestApp::spawn().await;
        let manager = app
            .create_user_with_permissions("manager", "securepass", &["user:manage"])
            .await;
        let id = app.get_with_token(routes::ME, &manager).await.id();
        let mut account: user::ActiveModel = user::Entity::find_by_id(id)
            .one(&app.db)
            .await
            .unwrap()
            .unwrap()
            .into();
        account.credentials_changed_at = Set(chrono::Utc::now() + chrono::Duration::seconds(5));
        account.update(&app.db).await.unwrap();
        for (path, body) in [
            (routes::USERS, json!({"username": "forbidden"})),
            (
                "/api/v1/users/bulk",
                json!({"users": [{"username": "forbidden"}]}),
            ),
        ] {
            let response = app.post_with_token(path, &body, &manager).await;
            assert_eq!(response.status, 401, "{}", response.text);
            assert_eq!(response.body["code"], "TOKEN_INVALID");
        }
    }

    #[tokio::test]
    async fn admin_can_reuse_a_soft_deleted_username() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "securepass", "admin")
            .await;
        let old = app
            .create_authenticated_user("reusable", "original_pass")
            .await;
        let id = app.get_with_token(routes::ME, &old).await.id();
        assert_eq!(
            app.delete_with_token(&routes::user(id), &admin)
                .await
                .status,
            204
        );
        let response = app
            .post_with_token(routes::USERS, &json!({"username": "reusable"}), &admin)
            .await;
        assert_eq!(response.status, 201, "{}", response.text);
        assert_ne!(response.id(), id);
    }
}

/// Looks up the id of the user named `username`.
async fn user_id(app: &TestApp, username: &str) -> i32 {
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
    use server::entity::user;

    user::Entity::find()
        .filter(user::Column::Username.eq(username))
        .one(&app.db)
        .await
        .expect("db")
        .expect("user exists")
        .id
}

mod account_management_ceiling {
    use super::*;
    use broccoli_server_sdk::permissions as perm;

    /// A `user:manage` holder cannot reset the password of a user whose roles exceed
    /// its own permissions, so it cannot log in as an admin. Update and delete apply
    /// the same privilege ceiling as role assignment.
    #[tokio::test]
    async fn user_manager_cannot_take_over_an_admin() {
        let app = TestApp::spawn().await;
        let mgr = app
            .create_user_with_permissions("aa_mgr", "password123", &[perm::USER_MANAGE])
            .await;
        app.create_user_with_role("aa_boss", "password123", "admin")
            .await;
        let boss = user_id(&app, "aa_boss").await;

        let res = app
            .patch_with_token(
                &routes::user(boss),
                &json!({"password": "takeover123"}),
                &mgr,
            )
            .await;
        assert_eq!(
            res.status, 403,
            "user:manage reset an admin's password: {}",
            res.text
        );

        let login = app
            .post_without_token(
                routes::LOGIN,
                &json!({"username": "aa_boss", "password": "takeover123"}),
            )
            .await;
        assert_ne!(login.status, 200, "attacker logged in as the admin");
    }

    /// A `user:manage` holder cannot delete a user whose roles exceed its own
    /// permissions.
    #[tokio::test]
    async fn user_manager_cannot_delete_an_admin() {
        let app = TestApp::spawn().await;
        let mgr = app
            .create_user_with_permissions("aa_mgr", "password123", &[perm::USER_MANAGE])
            .await;
        app.create_user_with_role("aa_boss", "password123", "admin")
            .await;
        let boss = user_id(&app, "aa_boss").await;

        let res = app.delete_with_token(&routes::user(boss), &mgr).await;
        assert_eq!(
            res.status, 403,
            "user:manage deleted an admin: {}",
            res.text
        );
    }

    /// The ceiling allows what the caller does hold: a user manager can still
    /// reset a contestant's password and delete a contestant.
    #[tokio::test]
    async fn user_manager_can_manage_accounts_within_its_ceiling() {
        let app = TestApp::spawn().await;
        let mgr = app
            .create_user_with_permissions(
                "aa_mgr",
                "password123",
                &[perm::USER_MANAGE, perm::SUBMISSION_SUBMIT],
            )
            .await;
        app.create_authenticated_user("aa_pupil", "password123")
            .await;
        let pupil = user_id(&app, "aa_pupil").await;

        let res = app
            .patch_with_token(
                &routes::user(pupil),
                &json!({"password": "newpass123"}),
                &mgr,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let res = app.delete_with_token(&routes::user(pupil), &mgr).await;
        assert_eq!(res.status, 204, "{}", res.text);
    }
}

mod user_update_validation {
    use super::*;

    /// Renaming a user to a username another account holds is a 409
    /// `USERNAME_TAKEN`, not a server error.
    #[tokio::test]
    async fn update_user_to_taken_username_is_a_conflict() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("aa_admin", "password123", "admin")
            .await;
        app.create_authenticated_user("aa_alice", "password123")
            .await;
        app.create_authenticated_user("aa_bob", "password123").await;
        let bob = user_id(&app, "aa_bob").await;

        let res = app
            .patch_with_token(&routes::user(bob), &json!({"username": "aa_alice"}), &admin)
            .await;
        assert_eq!(res.status, 409, "{}", res.text);
        assert_eq!(res.body["code"], "USERNAME_TAKEN");
    }

    /// `PATCH /users/{id}` validates the username and password with the same rules
    /// as registration and trims surrounding whitespace from the username.
    #[tokio::test]
    async fn update_user_validates_like_registration() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("aa_admin", "password123", "admin")
            .await;
        app.create_authenticated_user("aa_carol", "password123")
            .await;
        let carol = user_id(&app, "aa_carol").await;

        for body in [json!({"password": "x"}), json!({"username": "has space!"})] {
            let res = app
                .patch_with_token(&routes::user(carol), &body, &admin)
                .await;
            assert_eq!(res.status, 400, "{body} accepted: {}", res.text);
        }

        // Surrounding whitespace is trimmed, as at registration and login.
        let res = app
            .patch_with_token(
                &routes::user(carol),
                &json!({"username": " aa_carol2 "}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["username"], "aa_carol2");
        let login = app
            .post_without_token(
                routes::LOGIN,
                &json!({"username": "aa_carol2", "password": "password123"}),
            )
            .await;
        assert_eq!(login.status, 200, "{}", login.text);
    }
}

mod role_assignment_idempotency {
    use super::*;

    /// Assigning a role the user already holds (every new user holds `contestant`)
    /// is an idempotent 200 that leaves the user's sessions intact, and a malformed
    /// body is a `VALIDATION_ERROR`.
    #[tokio::test]
    async fn assigning_an_already_held_role_is_not_a_server_error() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("aa_admin", "password123", "admin")
            .await;
        app.create_authenticated_user("aa_dave", "password123")
            .await;
        let dave = user_id(&app, "aa_dave").await;

        let res = app
            .post_with_token(
                &routes::user_roles(dave),
                &json!({"role": "contestant"}),
                &admin,
            )
            .await;
        assert_eq!(
            res.status, 200,
            "duplicate role assignment -> {}: {}",
            res.status, res.text
        );

        // A no-op does not end the user's sessions.
        let dave_token = app
            .post_without_token(
                routes::LOGIN,
                &json!({"username": "aa_dave", "password": "password123"}),
            )
            .await
            .body["token"]
            .as_str()
            .unwrap()
            .to_string();
        let again = app
            .post_with_token(
                &routes::user_roles(dave),
                &json!({"role": "contestant"}),
                &admin,
            )
            .await;
        assert_eq!(again.status, 200, "{}", again.text);
        let me = app
            .post_with_token(routes::CLI_TOKEN, &json!({}), &dave_token)
            .await;
        assert_eq!(
            me.status, 200,
            "no-op assignment invalidated the session: {}",
            me.text
        );

        // A malformed body is a structured validation error.
        let malformed = app
            .post_with_token(&routes::user_roles(dave), &json!({"rol": "admin"}), &admin)
            .await;
        assert_eq!(malformed.status, 400, "{}", malformed.text);
        assert_eq!(malformed.body["code"], "VALIDATION_ERROR");
    }
}

mod builtin_role_permission_seeding {
    use super::*;
    use broccoli_server_sdk::permissions as perm;

    /// Seeding applies each built-in role permission once and records it in
    /// `seeded_role_permission`, so an admin's revoke of a built-in permission
    /// survives a restart.
    #[tokio::test]
    async fn revoked_builtin_permission_survives_reseed() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("aa_admin", "password123", "admin")
            .await;
        let res = app
            .delete_with_token(
                &routes::role_permission("contestant", perm::SUBMISSION_SUBMIT),
                &admin,
            )
            .await;
        if res.status == 400 || res.status == 403 || res.status == 409 {
            // Refusing to edit built-in mappings is also acceptable.
            return;
        }
        assert!(res.status < 300, "revoke failed: {}", res.text);

        server::seed::seed_role_permissions(&app.db)
            .await
            .expect("reseed (simulated restart)");

        let perms = app
            .get_with_token(&routes::role_permissions("contestant"), &admin)
            .await;
        assert!(
            !perms.text.contains(perm::SUBMISSION_SUBMIT),
            "revoked permission came back after restart: {}",
            perms.text
        );
    }

    /// A built-in mapping that seeding has never applied, such as one added by a
    /// later release, is still seeded and recorded on the next boot.
    #[tokio::test]
    async fn builtin_mapping_new_to_this_release_is_seeded_once() {
        use sea_orm::{ConnectionTrait, EntityTrait, Statement};
        use server::entity::{role_permission, seeded_role_permission};

        let app = TestApp::spawn().await;
        // Simulate a database from before this mapping existed.
        for table in ["seeded_role_permission", "role_permission"] {
            app.db
                .execute_raw(Statement::from_string(
                    app.db.get_database_backend(),
                    format!(
                        "DELETE FROM {table} WHERE role = 'problem_setter' AND permission = '{}'",
                        perm::PROBLEM_EDIT
                    ),
                ))
                .await
                .expect("delete mapping");
        }

        server::seed::seed_role_permissions(&app.db)
            .await
            .expect("reseed (upgrade boot)");
        let granted = role_permission::Entity::find_by_id((
            "problem_setter".to_string(),
            perm::PROBLEM_EDIT.to_string(),
        ))
        .one(&app.db)
        .await
        .expect("db");
        assert!(granted.is_some(), "new built-in mapping was not seeded");
        let recorded = seeded_role_permission::Entity::find_by_id((
            "problem_setter".to_string(),
            perm::PROBLEM_EDIT.to_string(),
        ))
        .one(&app.db)
        .await
        .expect("db");
        assert!(recorded.is_some(), "seeding was not recorded");
    }
}
