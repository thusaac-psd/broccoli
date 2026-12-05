//! Privilege ceiling: "you cannot grant or revoke what you do not hold".
//!
//! Every privilege-moving surface goes through
//! `services::privileges::require_within_ceiling`:
//! - role-permission grant/revoke (`/roles/{role}/permissions`, gated by
//!   `role:manage`)
//! - user-role assign/revoke (`/users/{id}/roles`, gated by `user:manage`)
//!
//! Neither gate permission is root-equivalent. Only `system:admin` bypasses the
//! ceiling.

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{Value, json};
use server::entity::role_permission;

use crate::common::{TestApp, TestResponse, routes};

const PASSWORD: &str = "securepass";

/// The permissions stored for `role`, sorted.
async fn role_grants(app: &TestApp, role: &str) -> Vec<String> {
    let mut grants: Vec<String> = role_permission::Entity::find()
        .filter(role_permission::Column::Role.eq(role))
        .all(&app.db)
        .await
        .expect("query role_permission")
        .into_iter()
        .map(|rp| rp.permission)
        .collect();
    grants.sort();
    grants
}

/// Logs `username` in again and returns the fresh access token.
async fn login(app: &TestApp, username: &str) -> String {
    let res = app
        .post_without_token(
            routes::LOGIN,
            &json!({"username": username, "password": PASSWORD}),
        )
        .await;
    assert_eq!(res.status, 200, "re-login failed: {}", res.text);
    res.body["token"].as_str().unwrap().to_string()
}

/// Logs `username` in again and returns the permissions in the fresh token.
async fn login_permissions(app: &TestApp, username: &str) -> Vec<Value> {
    let login = app
        .post_without_token(
            routes::LOGIN,
            &json!({"username": username, "password": PASSWORD}),
        )
        .await;
    assert_eq!(login.status, 200, "re-login failed: {}", login.text);
    login.body["permissions"]
        .as_array()
        .expect("login response carries permissions")
        .clone()
}

fn assert_permission_denied(res: &TestResponse, what: &str) {
    assert_eq!(res.status, 403, "{what}: {}", res.text);
    assert_eq!(
        res.body["code"], "PERMISSION_DENIED",
        "{what}: {}",
        res.text
    );
}

mod role_permission_grant {
    use super::*;

    /// The escalation this ceiling closes: a `role:manage`-only principal
    /// grants `system:admin` to its own role, logs in again, and holds it.
    #[tokio::test]
    async fn role_manager_cannot_grant_system_admin_to_own_role() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_permissions("escalator", PASSWORD, &["role:manage"])
            .await;

        let res = app
            .post_with_token(
                &routes::role_permissions("escalator_role"),
                &json!({"permission": "system:admin"}),
                &token,
            )
            .await;
        assert_permission_denied(&res, "granting system:admin to own role");

        assert_eq!(role_grants(&app, "escalator_role").await, ["role:manage"]);
        let perms = login_permissions(&app, "escalator").await;
        assert!(
            !perms.contains(&json!("system:admin")),
            "re-login must not carry system:admin: {perms:?}"
        );
    }

    /// The ceiling is not specific to `system:admin`: any permission the caller
    /// lacks is refused, on any role.
    #[tokio::test]
    async fn role_manager_cannot_grant_any_permission_it_lacks() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_permissions("lacker", PASSWORD, &["role:manage"])
            .await;

        for (role, permission) in [
            ("lacker_role", "user:manage"),
            ("contestant", "problem:create"),
        ] {
            let res = app
                .post_with_token(
                    &routes::role_permissions(role),
                    &json!({"permission": permission}),
                    &token,
                )
                .await;
            assert_permission_denied(&res, &format!("granting {permission} to {role}"));
            assert!(
                !role_grants(&app, role)
                    .await
                    .contains(&permission.to_string()),
                "{permission} must not have been granted to {role}"
            );
        }
    }

    #[tokio::test]
    async fn role_manager_can_grant_permission_it_holds() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_permissions(
                "holder",
                PASSWORD,
                &["role:manage", "problem:create", "submission:submit"],
            )
            .await;

        let res = app
            .post_with_token(
                &routes::role_permissions("contestant"),
                &json!({"permission": "problem:create"}),
                &token,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
        assert_eq!(
            role_grants(&app, "contestant").await,
            ["problem:create", "submission:submit"]
        );
    }

    /// Only a permission the host or an installed plugin checks can be
    /// granted: anything else would authorize nothing and still invalidate
    /// every holder's tokens.
    #[tokio::test]
    async fn granting_an_unknown_permission_is_a_validation_error() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_permissions("root", PASSWORD, &["role:manage", "system:admin"])
            .await;

        let res = app
            .post_with_token(
                &routes::role_permissions("contestant"),
                &json!({"permission": "bogus:perm"}),
                &token,
            )
            .await;
        assert_eq!(res.status, 400, "{}", res.text);
        assert_eq!(res.body["code"], "VALIDATION_ERROR", "{}", res.text);
        assert_eq!(role_grants(&app, "contestant").await, ["submission:submit"]);
    }

    /// `system:admin` is the one root-equivalent grant, so it bypasses the
    /// ceiling for permissions its holder does not otherwise carry.
    #[tokio::test]
    async fn system_admin_bypasses_ceiling() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_permissions("root", PASSWORD, &["role:manage", "system:admin"])
            .await;

        let res = app
            .post_with_token(
                &routes::role_permissions("contestant"),
                &json!({"permission": "user:manage"}),
                &token,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
        assert!(
            role_grants(&app, "contestant")
                .await
                .contains(&"user:manage".to_string())
        );
    }
}

mod role_permission_revoke {
    use super::*;

    /// The lockout half: a `role:manage`-only principal strips `system:admin`
    /// from the seeded `admin` role.
    #[tokio::test]
    async fn role_manager_cannot_revoke_system_admin_from_admin_role() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_permissions("stripper", PASSWORD, &["role:manage"])
            .await;

        let res = app
            .delete_with_token(&routes::role_permission("admin", "system:admin"), &token)
            .await;
        assert_permission_denied(&res, "revoking system:admin from admin");
        assert!(
            role_grants(&app, "admin")
                .await
                .contains(&"system:admin".to_string())
        );
    }

    #[tokio::test]
    async fn role_manager_cannot_revoke_any_permission_it_lacks() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_permissions("revoker", PASSWORD, &["role:manage"])
            .await;

        let res = app
            .delete_with_token(
                &routes::role_permission("problem_setter", "problem:edit"),
                &token,
            )
            .await;
        assert_permission_denied(&res, "revoking problem:edit from problem_setter");
        assert!(
            role_grants(&app, "problem_setter")
                .await
                .contains(&"problem:edit".to_string())
        );
    }

    /// The ceiling runs before the existence lookup, so a caller cannot use
    /// 404-vs-204 to probe which grants exist above its ceiling.
    #[tokio::test]
    async fn ceiling_refusal_precedes_not_found() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_permissions("prober", PASSWORD, &["role:manage"])
            .await;

        let res = app
            .delete_with_token(
                &routes::role_permission("contestant", "system:admin"),
                &token,
            )
            .await;
        assert_permission_denied(&res, "revoking an absent grant above the ceiling");
    }

    #[tokio::test]
    async fn role_manager_can_revoke_permission_it_holds() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_permissions(
                "trimmer",
                PASSWORD,
                &[
                    "role:manage",
                    "problem:edit",
                    "problem:create",
                    "submission:submit",
                    "submission:view_all",
                ],
            )
            .await;

        let res = app
            .delete_with_token(
                &routes::role_permission("problem_setter", "problem:edit"),
                &token,
            )
            .await;
        assert_eq!(res.status, 204, "{}", res.text);
        assert!(
            !role_grants(&app, "problem_setter")
                .await
                .contains(&"problem:edit".to_string())
        );
    }

    /// Holding the permission being revoked is not enough: the caller must
    /// hold the whole role. Otherwise a `role:manage` holder could strip
    /// `role:manage` itself from `admin`, and the admins (who still hold
    /// `system:admin`) could no longer pass the `role:manage` gate to repair it.
    #[tokio::test]
    async fn role_manager_cannot_strip_a_role_above_its_ceiling() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_permissions("stripper", PASSWORD, &["role:manage", "user:manage"])
            .await;

        for permission in ["role:manage", "user:manage"] {
            let res = app
                .delete_with_token(&routes::role_permission("admin", permission), &token)
                .await;
            assert_permission_denied(&res, &format!("revoking {permission} from admin"));
            assert!(
                role_grants(&app, "admin")
                    .await
                    .contains(&permission.to_string())
            );
        }
    }

    /// Granting into a role above the caller is refused too, even when the
    /// caller holds the granted permission.
    #[tokio::test]
    async fn role_manager_cannot_grant_into_a_role_above_its_ceiling() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_permissions("granter", PASSWORD, &["role:manage", "problem:create"])
            .await;
        let res = app
            .post_with_token(
                &routes::role_permissions("contestant"),
                &json!({"permission": "problem:create"}),
                &token,
            )
            .await;
        assert_permission_denied(&res, "granting into contestant without submission:submit");
    }

    #[tokio::test]
    async fn system_admin_bypasses_ceiling() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_permissions("root", PASSWORD, &["role:manage", "system:admin"])
            .await;

        let res = app
            .delete_with_token(
                &routes::role_permission("problem_setter", "problem:edit"),
                &token,
            )
            .await;
        assert_eq!(res.status, 204, "{}", res.text);
    }
}

/// Pins the user-role ceiling, which now shares its check with the
/// role-permission handlers.
mod user_role_assignment {
    use super::*;

    #[tokio::test]
    async fn user_manager_cannot_assign_role_above_ceiling() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_permissions("assigner", PASSWORD, &["user:manage"])
            .await;
        let me = app.get_with_token(routes::ME, &token).await.id();

        let res = app
            .post_with_token(&routes::user_roles(me), &json!({"role": "admin"}), &token)
            .await;
        assert_permission_denied(&res, "assigning admin to self");
        let perms = login_permissions(&app, "assigner").await;
        assert!(
            !perms.contains(&json!("system:admin")),
            "re-login must not carry system:admin: {perms:?}"
        );
    }

    #[tokio::test]
    async fn user_manager_cannot_revoke_role_above_ceiling() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_permissions("demoter", PASSWORD, &["user:manage"])
            .await;
        let admin_token = app
            .create_user_with_role("an_admin", PASSWORD, "admin")
            .await;
        let admin_id = app.get_with_token(routes::ME, &admin_token).await.id();

        let res = app
            .delete_with_token(&routes::user_role(admin_id, "admin"), &token)
            .await;
        assert_permission_denied(&res, "revoking admin from an admin");
    }

    #[tokio::test]
    async fn user_manager_can_assign_role_within_ceiling() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_permissions(
                "granter",
                PASSWORD,
                // `submission:submit` covers the recipient's `contestant` role,
                // which the revoke's user-level ceiling also measures.
                &["user:manage", "problem:create", "submission:submit"],
            )
            .await;
        // Creates `setter_role`, whose permission set is a subset of the
        // caller's own.
        app.create_user_with_permissions("setter", PASSWORD, &["problem:create"])
            .await;
        // Change someone else's roles: changing the caller's own would make
        // its token stale for the next request.
        let recipient_token = app.create_authenticated_user("recipient", PASSWORD).await;
        let recipient_id = app.get_with_token(routes::ME, &recipient_token).await.id();

        let res = app
            .post_with_token(
                &routes::user_roles(recipient_id),
                &json!({"role": "setter_role"}),
                &token,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);

        let res = app
            .delete_with_token(&routes::user_role(recipient_id, "setter_role"), &token)
            .await;
        assert_eq!(res.status, 204, "{}", res.text);
    }

    /// Adding even a low role is refused when the target user is above the
    /// caller, as update, delete and revoke are.
    #[tokio::test]
    async fn user_manager_cannot_add_a_low_role_to_a_user_above_ceiling() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_permissions("addmgr", PASSWORD, &["user:manage", "submission:submit"])
            .await;
        let boss_token = app.create_user_with_role("boss2", PASSWORD, "admin").await;
        let boss = app.get_with_token(routes::ME, &boss_token).await.id();
        let res = app
            .post_with_token(
                &routes::user_roles(boss),
                &json!({"role": "contestant"}),
                &token,
            )
            .await;
        assert_permission_denied(&res, "adding contestant to an admin");
    }

    /// A grant takes nothing away, so the user stays signed in: their
    /// session still refreshes, and the refreshed token carries the role.
    #[tokio::test]
    async fn a_role_grant_keeps_the_user_signed_in() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("granter2", PASSWORD, "admin")
            .await;
        app.create_user_with_permissions("helper", PASSWORD, &["problem:create"])
            .await;
        app.create_authenticated_user("kept", PASSWORD).await;
        // Signed in last, so the test client holds this user's session.
        let login = app
            .post_without_token(
                routes::LOGIN,
                &json!({"username": "kept", "password": PASSWORD}),
            )
            .await;
        assert_eq!(login.status, 200, "{}", login.text);
        let kept_token = login.body["token"].as_str().expect("token").to_string();
        let kept = app.get_with_token(routes::ME, &kept_token).await.id();

        let res = app
            .post_with_token(
                &routes::user_roles(kept),
                &json!({"role": "helper_role"}),
                &admin_token,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);

        let refreshed = app.post_without_token(routes::REFRESH, &json!({})).await;
        assert_eq!(
            refreshed.status, 200,
            "the session survives a grant: {}",
            refreshed.text
        );
        let perms = refreshed.body["permissions"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(perms.contains(&json!("problem:create")), "{perms:?}");
    }

    /// Revoking even a low role is refused when the target user is above the
    /// caller, consistent with update and delete.
    #[tokio::test]
    async fn user_manager_cannot_revoke_a_low_role_from_a_user_above_ceiling() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_permissions("lowmgr", PASSWORD, &["user:manage", "submission:submit"])
            .await;
        let boss_token = app.create_user_with_role("boss", PASSWORD, "admin").await;
        let boss = app.get_with_token(routes::ME, &boss_token).await.body["id"]
            .as_i64()
            .unwrap() as i32;
        // The boss also holds `contestant`, a role within the caller's ceiling.
        let res = app
            .post_with_token(
                &routes::user_roles(boss),
                &json!({"role": "contestant"}),
                &boss_token,
            )
            .await;
        assert!(res.status < 300, "{}", res.text);

        let res = app
            .delete_with_token(&routes::user_role(boss, "contestant"), &token)
            .await;
        assert_permission_denied(&res, "revoking contestant from an admin");
    }
}

mod unknown_role {
    use super::*;

    /// Roles are not created through the API: granting into an unknown role is
    /// a 404, not a foreign-key failure (500).
    #[tokio::test]
    async fn granting_into_an_unknown_role_is_not_found() {
        let app = TestApp::spawn().await;
        let admin = app.create_user_with_role("adm", PASSWORD, "admin").await;
        let res = app
            .post_with_token(
                &routes::role_permissions("no_such_role"),
                &json!({"permission": "problem:create"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 404, "{}", res.text);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn revoking_from_an_unknown_role_is_not_found() {
        let app = TestApp::spawn().await;
        let admin = app.create_user_with_role("adm", PASSWORD, "admin").await;
        let res = app
            .delete_with_token(
                &routes::role_permission("no_such_role", "problem:create"),
                &admin,
            )
            .await;
        assert_eq!(res.status, 404, "{}", res.text);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    /// Callers without `role:manage` learn nothing about which roles exist.
    #[tokio::test]
    async fn the_gate_comes_before_the_existence_check() {
        let app = TestApp::spawn().await;
        let token = app.create_authenticated_user("nobody", PASSWORD).await;
        let res = app
            .post_with_token(
                &routes::role_permissions("no_such_role"),
                &json!({"permission": "problem:create"}),
                &token,
            )
            .await;
        assert_permission_denied(&res, "granting without role:manage");
    }
}

/// With built-in roles only: an admin delegates
/// `role:manage` to `problem_setter`; a problem setter must not be able to
/// strip `role:manage` from `admin` and lock the admins out of role
/// management.
#[tokio::test]
async fn delegated_role_manager_cannot_lock_admins_out_of_role_management() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("delegating_admin", PASSWORD, "admin")
        .await;
    let res = app
        .post_with_token(
            &routes::role_permissions("problem_setter"),
            &json!({"permission": "role:manage"}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "delegation: {}", res.text);

    let m_token = app.create_authenticated_user("qa_m", PASSWORD).await;
    let m = app.get_with_token(routes::ME, &m_token).await.id();
    let admin = login(&app, "delegating_admin").await;
    let res = app
        .post_with_token(
            &routes::user_roles(m),
            &json!({"role": "problem_setter"}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "assign problem_setter: {}", res.text);

    let m_token = login(&app, "qa_m").await;
    let res = app
        .delete_with_token(&routes::role_permission("admin", "role:manage"), &m_token)
        .await;
    assert_permission_denied(&res, "problem setter stripping role:manage from admin");

    // The admin can still manage roles.
    let admin = login(&app, "delegating_admin").await;
    let res = app
        .delete_with_token(
            &routes::role_permission("problem_setter", "role:manage"),
            &admin,
        )
        .await;
    assert_eq!(res.status, 204, "admin role management: {}", res.text);
    assert!(
        role_grants(&app, "admin")
            .await
            .contains(&"role:manage".to_string())
    );
}
