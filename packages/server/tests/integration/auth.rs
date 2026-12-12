use broccoli_server_sdk::permissions as perm;
use serde_json::json;

use crate::common::{TestApp, TestResponse, routes};

mod registration {
    use super::*;

    #[tokio::test]
    async fn new_user_can_register_with_valid_credentials() {
        let app = TestApp::spawn().await;

        let res = app
            .post_without_token(
                routes::REGISTER,
                &json!({"username": "alice", "password": "securepass"}),
            )
            .await;

        assert_eq!(res.status, 201);
        assert!(res.body["id"].is_number());
        assert_eq!(res.body["username"], "alice");
    }

    #[tokio::test]
    async fn cannot_register_with_an_already_taken_username() {
        let app = TestApp::spawn().await;
        let body = json!({"username": "alice", "password": "securepass"});

        let first = app.post_without_token(routes::REGISTER, &body).await;
        assert_eq!(
            first.status, 201,
            "First registration failed: {}",
            first.text
        );

        let res = app.post_without_token(routes::REGISTER, &body).await;

        assert_eq!(res.status, 409);
        assert_eq!(res.body["code"], "USERNAME_TAKEN");
    }

    #[tokio::test]
    async fn cannot_register_with_a_password_that_is_too_short() {
        let app = TestApp::spawn().await;

        let res = app
            .post_without_token(
                routes::REGISTER,
                &json!({"username": "alice", "password": "short"}),
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn cannot_register_with_a_password_that_is_too_long() {
        let app = TestApp::spawn().await;
        let long_password = "a".repeat(129);

        let res = app
            .post_without_token(
                routes::REGISTER,
                &json!({"username": "alice", "password": long_password}),
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn cannot_register_with_an_invalid_username() {
        let app = TestApp::spawn().await;

        let res = app
            .post_without_token(
                routes::REGISTER,
                &json!({"username": "no spaces!", "password": "securepass"}),
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn cannot_register_with_an_empty_username() {
        let app = TestApp::spawn().await;

        let res = app
            .post_without_token(
                routes::REGISTER,
                &json!({"username": "   ", "password": "securepass"}),
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn cannot_register_with_a_username_that_is_too_long() {
        let app = TestApp::spawn().await;
        let long_name = "a".repeat(33);

        let res = app
            .post_without_token(
                routes::REGISTER,
                &json!({"username": long_name, "password": "securepass"}),
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }
}

mod login {
    use super::*;

    #[tokio::test]
    async fn registered_user_can_login_and_receives_token() {
        let app = TestApp::spawn().await;
        let body = json!({"username": "alice", "password": "securepass"});

        let reg = app.post_without_token(routes::REGISTER, &body).await;
        assert_eq!(reg.status, 201, "Registration failed: {}", reg.text);
        let res = app.post_without_token(routes::LOGIN, &body).await;

        assert_eq!(res.status, 200);
        assert!(res.body["token"].is_string());
        assert_eq!(res.body["username"], "alice");
    }

    #[tokio::test]
    async fn new_user_receives_contestant_role_with_submit_permission() {
        let app = TestApp::spawn().await;
        let body = json!({"username": "alice", "password": "securepass"});

        let reg = app.post_without_token(routes::REGISTER, &body).await;
        assert_eq!(reg.status, 201, "Registration failed: {}", reg.text);
        let res = app.post_without_token(routes::LOGIN, &body).await;

        assert_eq!(res.body["roles"], json!(["contestant"]));
        let permissions = res.body["permissions"]
            .as_array()
            .expect("permissions should be an array");
        assert!(permissions.contains(&json!(perm::SUBMISSION_SUBMIT)));
    }

    #[tokio::test]
    async fn cannot_login_with_wrong_password() {
        let app = TestApp::spawn().await;

        let reg = app
            .post_without_token(
                routes::REGISTER,
                &json!({"username": "alice", "password": "securepass"}),
            )
            .await;
        assert_eq!(reg.status, 201, "Registration failed: {}", reg.text);

        let res = app
            .post_without_token(
                routes::LOGIN,
                &json!({"username": "alice", "password": "wrongpass"}),
            )
            .await;

        assert_eq!(res.status, 401);
        assert_eq!(res.body["code"], "INVALID_CREDENTIALS");
    }

    /// A stored hash that does not parse is refused like a wrong password,
    /// at the same cost, and an empty one cannot be stored at all.
    #[tokio::test]
    async fn an_unusable_stored_password_is_refused_like_a_wrong_one() {
        use sea_orm::ConnectionTrait;
        let app = TestApp::spawn().await;
        let body = json!({"username": "alice", "password": "securepass"});
        let reg = app.post_without_token(routes::REGISTER, &body).await;
        assert_eq!(reg.status, 201, "Registration failed: {}", reg.text);

        app.db
            .execute_unprepared(
                r#"UPDATE "user" SET password = 'not-an-argon2-hash' WHERE username = 'alice'"#,
            )
            .await
            .unwrap();
        let res = app.post_without_token(routes::LOGIN, &body).await;
        assert_eq!(res.status, 401, "{}", res.text);
        assert_eq!(res.body["code"], "INVALID_CREDENTIALS");

        let blank = app
            .db
            .execute_unprepared(r#"UPDATE "user" SET password = '' WHERE username = 'alice'"#)
            .await;
        assert!(blank.is_err(), "an empty hash is not storable");
    }

    #[tokio::test]
    async fn cannot_login_with_nonexistent_username() {
        let app = TestApp::spawn().await;

        let res = app
            .post_without_token(
                routes::LOGIN,
                &json!({"username": "nobody", "password": "securepass"}),
            )
            .await;

        assert_eq!(res.status, 401);
        assert_eq!(res.body["code"], "INVALID_CREDENTIALS");
    }
}

mod token_refresh {
    use super::*;

    #[tokio::test]
    async fn authenticated_user_can_refresh_access_token() {
        let app = TestApp::spawn().await;
        let body = json!({"username": "alice", "password": "securepass"});
        app.post_without_token(routes::REGISTER, &body).await;

        let login_res = app.post_without_token(routes::LOGIN, &body).await;
        let old_token = login_res.body["token"].as_str().unwrap().to_string();

        let refresh_res = app.post_without_token(routes::REFRESH, &json!({})).await;

        assert_eq!(refresh_res.status, 200);
        assert!(refresh_res.body["token"].is_string());
        assert_ne!(refresh_res.body["token"].as_str().unwrap(), old_token);
    }

    #[tokio::test]
    async fn cannot_refresh_without_cookie() {
        let app = TestApp::spawn().await;

        let res = app.post_without_token(routes::REFRESH, &json!({})).await;

        assert_eq!(res.status, 401);
        assert_eq!(res.body["code"], "TOKEN_MISSING");
    }

    #[tokio::test]
    async fn refresh_rotates_the_refresh_cookie() {
        fn extract_refresh_cookie(resp: &TestResponse) -> String {
            for hv in resp.headers.get_all("set-cookie").iter() {
                let s = hv.to_str().expect("set-cookie utf-8");
                if let Some(rest) = s.strip_prefix("broccoli_refresh=") {
                    let val = rest.split(';').next().unwrap_or("").to_string();
                    if !val.is_empty() {
                        return val;
                    }
                }
            }
            panic!("no broccoli_refresh Set-Cookie on response");
        }

        let app = TestApp::spawn().await;
        let body = json!({"username": "alice", "password": "securepass"});
        app.post_without_token(routes::REGISTER, &body).await;

        let login_res = app.post_without_token(routes::LOGIN, &body).await;
        let cookie_a = extract_refresh_cookie(&login_res);

        // First refresh via the cookie-store-aware client: success, sets cookie B.
        let r1 = app.post_without_token(routes::REFRESH, &json!({})).await;
        assert_eq!(r1.status, 200);
        let cookie_b = extract_refresh_cookie(&r1);
        assert_ne!(
            cookie_a, cookie_b,
            "refresh must rotate the cookie (selector + validator)"
        );

        let raw_client = reqwest::Client::builder()
            .no_proxy()
            .cookie_store(false)
            .build()
            .unwrap();
        // Replaying A right away is a benign race (another tab, or a retry
        // after a lost response): it is answered with a sibling token rather
        // than a 401 that would log the client out.
        let replay_a = raw_client
            .post(format!("http://{}{}", app.addr, routes::REFRESH))
            .header("cookie", format!("broccoli_refresh={}", cookie_a))
            .json(&json!({}))
            .send()
            .await
            .expect("send refresh replay A");
        assert_eq!(replay_a.status(), 200, "in-grace replay must succeed");

        // Past the grace window, the same replay is reuse.
        {
            use sea_orm::ConnectionTrait;
            app.db
                .execute_unprepared(
                    "UPDATE refresh_tokens SET revoked_at = NOW() - INTERVAL '1 hour' \
                     WHERE revoked_at IS NOT NULL",
                )
                .await
                .expect("backdate revoked_at");
        }
        let replay_a = raw_client
            .post(format!("http://{}{}", app.addr, routes::REFRESH))
            .header("cookie", format!("broccoli_refresh={}", cookie_a))
            .json(&json!({}))
            .send()
            .await
            .expect("send refresh replay A past grace");
        assert_eq!(replay_a.status(), 401);
        let replay_a_body: serde_json::Value = replay_a.json().await.unwrap();
        assert_eq!(replay_a_body["code"], "TOKEN_INVALID");
    }

    /// Two refreshes carrying the same cookie (two tabs, or a retry after the
    /// response with the new cookie was lost) both succeed, and both resulting
    /// tokens stay usable.
    #[tokio::test]
    async fn concurrent_refreshes_with_one_cookie_both_succeed() {
        fn extract_refresh_cookie(resp: &reqwest::Response) -> String {
            for hv in resp.headers().get_all("set-cookie").iter() {
                let s = hv.to_str().expect("set-cookie utf-8");
                if let Some(rest) = s.strip_prefix("broccoli_refresh=") {
                    let val = rest.split(';').next().unwrap_or("").to_string();
                    if !val.is_empty() {
                        return val;
                    }
                }
            }
            panic!("no broccoli_refresh Set-Cookie on response");
        }

        let app = TestApp::spawn().await;
        let body = json!({"username": "dora", "password": "securepass"});
        app.post_without_token(routes::REGISTER, &body).await;
        let raw = reqwest::Client::builder()
            .no_proxy()
            .cookie_store(false)
            .build()
            .unwrap();
        let login = raw
            .post(format!("http://{}{}", app.addr, routes::LOGIN))
            .json(&body)
            .send()
            .await
            .unwrap();
        let cookie = extract_refresh_cookie(&login);

        let refresh = |cookie: String| {
            let raw = raw.clone();
            let url = format!("http://{}{}", app.addr, routes::REFRESH);
            async move {
                raw.post(url)
                    .header("cookie", format!("broccoli_refresh={cookie}"))
                    .json(&json!({}))
                    .send()
                    .await
                    .unwrap()
            }
        };
        let (a, b) = tokio::join!(refresh(cookie.clone()), refresh(cookie));
        assert_eq!(a.status(), 200);
        assert_eq!(b.status(), 200);
        let (cookie_a, cookie_b) = (extract_refresh_cookie(&a), extract_refresh_cookie(&b));
        assert_ne!(cookie_a, cookie_b);

        for next in [cookie_a, cookie_b] {
            let res = refresh(next).await;
            assert_eq!(res.status(), 200, "a sibling token must stay usable");
        }
    }

    /// Replaying a rotated refresh token AFTER the benign-race grace window is
    /// treated as theft: it revokes the user's entire token family, so even the
    /// current (legitimately rotated) token stops working.
    #[tokio::test]
    async fn reused_refresh_token_past_grace_kills_the_family() {
        fn extract_refresh_cookie(resp: &TestResponse) -> String {
            for hv in resp.headers.get_all("set-cookie").iter() {
                let s = hv.to_str().expect("set-cookie utf-8");
                if let Some(rest) = s.strip_prefix("broccoli_refresh=") {
                    let val = rest.split(';').next().unwrap_or("").to_string();
                    if !val.is_empty() {
                        return val;
                    }
                }
            }
            panic!("no broccoli_refresh Set-Cookie on response");
        }

        let app = TestApp::spawn().await;
        let body = json!({"username": "carol", "password": "securepass"});
        app.post_without_token(routes::REGISTER, &body).await;
        let login_res = app.post_without_token(routes::LOGIN, &body).await;
        let cookie_a = extract_refresh_cookie(&login_res);

        // Rotate A -> B (A is now retained as revoked).
        let r1 = app.post_without_token(routes::REFRESH, &json!({})).await;
        assert_eq!(r1.status, 200);
        let cookie_b = extract_refresh_cookie(&r1);

        // Backdate the revoked token past the grace window so a replay reads as
        // theft rather than a concurrent-refresh race (avoids sleeping the grace
        // period). A is the only revoked row in this fresh DB.
        {
            use sea_orm::ConnectionTrait;
            app.db
                .execute_unprepared(
                    "UPDATE refresh_tokens SET revoked_at = NOW() - INTERVAL '1 hour' \
                     WHERE revoked_at IS NOT NULL",
                )
                .await
                .expect("backdate revoked_at");
        }

        let raw = reqwest::Client::builder()
            .no_proxy()
            .cookie_store(false)
            .build()
            .unwrap();

        // Replay A past grace: reuse detected -> family kill -> 401.
        let replay_a = raw
            .post(format!("http://{}{}", app.addr, routes::REFRESH))
            .header("cookie", format!("broccoli_refresh={cookie_a}"))
            .json(&json!({}))
            .send()
            .await
            .expect("send refresh replay A past grace");
        assert_eq!(replay_a.status(), 401);

        // The current token B was legitimately issued, but the family kill revoked
        // it too: a stolen chain cannot outlive detection.
        let use_b = raw
            .post(format!("http://{}{}", app.addr, routes::REFRESH))
            .header("cookie", format!("broccoli_refresh={cookie_b}"))
            .json(&json!({}))
            .send()
            .await
            .expect("send refresh with current token B");
        assert_eq!(
            use_b.status(),
            401,
            "reuse past grace must revoke the whole token family, including the current token"
        );
    }
}

mod refresh_validator {
    use super::*;

    #[tokio::test]
    async fn wrong_validator_is_rejected() {
        let app = TestApp::spawn().await;
        let body = json!({"username": "wrong_rt", "password": "securepass"});
        app.post_without_token(routes::REGISTER, &body).await;
        let login = app.post_without_token(routes::CLI_TOKEN, &json!({})).await;
        assert_eq!(
            login.status, 401,
            "cli-token needs a bearer: {}",
            login.text
        );

        let token = app.post_without_token(routes::LOGIN, &body).await.body["token"]
            .as_str()
            .unwrap()
            .to_string();
        let issued = app
            .post_with_token(routes::CLI_TOKEN, &json!({}), &token)
            .await;
        let rt = issued.body["refresh_token"].as_str().unwrap();
        let (selector, _) = rt.split_once(':').unwrap();

        let res = app
            .post_without_token(
                routes::CLI_REFRESH,
                &json!({ "refresh_token": format!("{selector}:not-the-validator") }),
            )
            .await;
        assert_eq!(res.status, 401);
        assert_eq!(res.body["code"], "TOKEN_INVALID");
    }
}

mod refresh_grace_cap {
    use super::*;

    fn cookie_of(resp: &reqwest::Response) -> String {
        for hv in resp.headers().get_all("set-cookie").iter() {
            let s = hv.to_str().expect("set-cookie utf-8");
            if let Some(rest) = s.strip_prefix("broccoli_refresh=") {
                let val = rest.split(';').next().unwrap_or("").to_string();
                if !val.is_empty() {
                    return val;
                }
            }
        }
        panic!("no broccoli_refresh Set-Cookie on response");
    }

    struct Raw {
        client: reqwest::Client,
        base: String,
    }

    impl Raw {
        fn new(app: &TestApp) -> Self {
            Self {
                client: reqwest::Client::builder()
                    .no_proxy()
                    .cookie_store(false)
                    .build()
                    .unwrap(),
                base: format!("http://{}", app.addr),
            }
        }

        async fn login(&self, username: &str) -> String {
            let res = self
                .client
                .post(format!("{}{}", self.base, routes::LOGIN))
                .json(&json!({"username": username, "password": "securepass"}))
                .send()
                .await
                .unwrap();
            cookie_of(&res)
        }

        async fn post(&self, path: &str, cookie: &str) -> reqwest::Response {
            self.client
                .post(format!("{}{}", self.base, path))
                .header("cookie", format!("broccoli_refresh={cookie}"))
                .json(&json!({}))
                .send()
                .await
                .unwrap()
        }
    }

    async fn setup(app: &TestApp, username: &str) -> Raw {
        app.post_without_token(
            routes::REGISTER,
            &json!({"username": username, "password": "securepass"}),
        )
        .await;
        Raw::new(app)
    }

    /// Backdate every rotated token's retirement by `secs`, as if the replay
    /// that follows came that much later.
    async fn age_rotations(app: &TestApp, secs: u32) {
        use sea_orm::ConnectionTrait;
        app.db
            .execute_unprepared(&format!(
                "UPDATE refresh_tokens SET revoked_at = revoked_at - make_interval(secs => {secs}) \
                 WHERE revoked_at IS NOT NULL"
            ))
            .await
            .unwrap();
    }

    /// A client on a flaky link (a VPN reconnecting, a proxy dropping the
    /// connection) whose refresh response was lost keeps presenting the old
    /// cookie through its backoff, minutes after the server rotated it. While
    /// the successor has not been used, that is a lost response, not theft:
    /// the client stays signed in.
    #[tokio::test]
    async fn a_replay_minutes_after_a_lost_response_is_answered() {
        let app = TestApp::spawn().await;
        let raw = setup(&app, "fay").await;
        let a = raw.login("fay").await;

        assert_eq!(raw.post(routes::REFRESH, &a).await.status(), 200);
        age_rotations(&app, 4 * 60).await;
        let retry = raw.post(routes::REFRESH, &a).await;
        assert_eq!(
            retry.status(),
            200,
            "the retry after a lost response is answered"
        );
        let b = cookie_of(&retry);
        assert_eq!(
            raw.post(routes::REFRESH, &b).await.status(),
            200,
            "the session goes on with the token the client received"
        );
    }

    /// Several lost responses in a row are each answered, up to
    /// `REFRESH_REPLAY_ANSWERS`; a replay past that is refused without
    /// ending the session.
    #[tokio::test]
    async fn replays_are_answered_up_to_the_cap() {
        let app = TestApp::spawn().await;
        let raw = setup(&app, "gina").await;
        let a = raw.login("gina").await;

        let first = raw.post(routes::REFRESH, &a).await;
        assert_eq!(first.status(), 200);
        let b = cookie_of(&first);
        for n in 0..server::services::auth_tokens::REFRESH_REPLAY_ANSWERS {
            let replay = raw.post(routes::REFRESH, &a).await;
            assert_eq!(replay.status(), 200, "replay {n} is answered");
        }

        let past_cap = raw.post(routes::REFRESH, &a).await;
        assert_eq!(past_cap.status(), 401, "a replay past the cap is refused");

        // A refused extra replay is not treated as theft.
        assert_eq!(raw.post(routes::REFRESH, &b).await.status(), 200);
    }

    /// Once the successor has itself been rotated, the chain moved on without
    /// the old token: a replay is reuse even inside the grace window.
    #[tokio::test]
    async fn replay_after_the_successor_was_used_is_reuse() {
        let app = TestApp::spawn().await;
        let raw = setup(&app, "hank").await;
        let a = raw.login("hank").await;

        let b = cookie_of(&raw.post(routes::REFRESH, &a).await);
        let next = raw.post(routes::REFRESH, &b).await;
        assert_eq!(next.status(), 200);
        let c = cookie_of(&next);

        assert_eq!(raw.post(routes::REFRESH, &a).await.status(), 401);
        assert_eq!(
            raw.post(routes::REFRESH, &c).await.status(),
            401,
            "reuse must revoke the whole family"
        );
    }

    /// Logging out also retires the token the presented one replaced, so it
    /// cannot be replayed during the rest of the grace window.
    #[tokio::test]
    async fn logout_retires_the_rotated_predecessor() {
        let app = TestApp::spawn().await;
        let raw = setup(&app, "ivy").await;
        let a = raw.login("ivy").await;
        let b = cookie_of(&raw.post(routes::REFRESH, &a).await);

        assert_eq!(raw.post(routes::LOGOUT, &b).await.status(), 204);
        assert_eq!(
            raw.post(routes::REFRESH, &a).await.status(),
            401,
            "the predecessor stayed replayable after logout"
        );
    }
}

mod refresh_vs_credential_change {
    use super::*;
    use sea_orm::{ConnectionTrait, Database, DbBackend, Statement, TransactionTrait};
    use std::time::Duration;

    /// A refresh that races a password reset (which locks the user row, then
    /// deletes the user's refresh rows) must not leave a fresh refresh row
    /// behind that the reset's DELETE did not see.
    #[tokio::test]
    async fn refresh_waits_for_a_concurrent_session_revocation() {
        let app = TestApp::spawn().await;
        let body = json!({"username": "racer", "password": "securepass"});
        app.post_without_token(routes::REGISTER, &body).await;
        let login = app.post_without_token(routes::LOGIN, &body).await;
        let uid = login.body["id"].as_i64().unwrap() as i32;

        let other = Database::connect(&app.state.config.database.url)
            .await
            .unwrap();
        let reset = other.begin().await.unwrap();
        reset
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r#"SELECT 1 FROM "user" WHERE id = $1 FOR UPDATE"#,
                [uid.into()],
            ))
            .await
            .unwrap();

        let empty = json!({});
        let refresh = app.post_without_token(routes::REFRESH, &empty);
        tokio::pin!(refresh);
        let waiting = async {
            loop {
                let n: i64 = other
                    .query_one_raw(Statement::from_string(
                        DbBackend::Postgres,
                        "SELECT count(*) AS n FROM pg_stat_activity \
                         WHERE wait_event_type = 'Lock' AND datname = current_database()",
                    ))
                    .await
                    .unwrap()
                    .unwrap()
                    .try_get("", "n")
                    .unwrap();
                if n >= 1 {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::select! {
            res = &mut refresh => panic!("refresh did not wait for the reset: {}", res.text),
            r = tokio::time::timeout(Duration::from_secs(15), waiting) => {
                r.expect("refresh should queue behind the user row lock");
            }
        }

        reset
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "DELETE FROM refresh_tokens WHERE user_id = $1",
                [uid.into()],
            ))
            .await
            .unwrap();
        reset.commit().await.unwrap();

        let res = refresh.await;
        assert_eq!(res.status, 401, "{}", res.text);
        let left: i64 = other
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT count(*) AS n FROM refresh_tokens WHERE user_id = $1",
                [uid.into()],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "n")
            .unwrap();
        assert_eq!(left, 0, "a refresh row survived the revocation");
        other.close().await.unwrap();
    }
}

mod logout {
    use super::*;

    #[tokio::test]
    async fn authenticated_user_can_logout_and_revoke_refresh_token() {
        let app = TestApp::spawn().await;
        let body = json!({"username": "alice", "password": "securepass"});
        app.post_without_token(routes::REGISTER, &body).await;
        app.post_without_token(routes::LOGIN, &body).await;

        let logout_res = app.post_without_token(routes::LOGOUT, &json!({})).await;
        assert_eq!(logout_res.status, 204);

        let refresh_res = app.post_without_token(routes::REFRESH, &json!({})).await;
        assert_eq!(refresh_res.status, 401);
        assert_eq!(refresh_res.body["code"], "TOKEN_MISSING");
    }

    #[tokio::test]
    async fn logout_is_idempotent_and_handles_missing_token_gracefully() {
        let app = TestApp::spawn().await;

        let res = app.post_without_token(routes::LOGOUT, &json!({})).await;

        assert_eq!(res.status, 204);
    }

    /// One sign-in: the access token and refresh cookie a login hands out.
    struct SignIn {
        token: String,
        cookie: String,
    }

    /// A client without a cookie store, so each request carries exactly the
    /// credentials the test gives it.
    fn bare_client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .cookie_store(false)
            .build()
            .unwrap()
    }

    async fn sign_in(app: &TestApp, username: &str) -> SignIn {
        let res = bare_client()
            .post(app.url(routes::LOGIN))
            .json(&json!({"username": username, "password": "securepass"}))
            .send()
            .await
            .unwrap();
        let cookie = res
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|v| v.to_str().ok()?.strip_prefix("broccoli_refresh="))
            .map(|rest| rest.split(';').next().unwrap_or_default().to_owned())
            .find(|value| !value.is_empty())
            .expect("a refresh cookie");
        let res = TestResponse::from_response(res).await;
        assert_eq!(res.status, 200, "login: {}", res.text);
        SignIn {
            token: res.body["token"].as_str().unwrap().to_owned(),
            cookie,
        }
    }

    async fn post_with_cookie(app: &TestApp, path: &str, cookie: &str) -> TestResponse {
        let res = bare_client()
            .post(app.url(path))
            .header("cookie", format!("broccoli_refresh={cookie}"))
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        TestResponse::from_response(res).await
    }

    /// A logout ends its own sign-in on the server: the refresh token is
    /// refused, and the access token can no longer change anything or read
    /// `/auth/me`, while plain reads keep the documented expiry bound. The
    /// same user's other sign-in stays signed in.
    #[tokio::test]
    async fn logout_ends_its_session_and_no_other() {
        let app = TestApp::spawn().await;
        app.post_without_token(
            routes::REGISTER,
            &json!({"username": "lena", "password": "securepass"}),
        )
        .await;
        let laptop = sign_in(&app, "lena").await;
        let phone = sign_in(&app, "lena").await;

        let out = post_with_cookie(&app, routes::LOGOUT, &laptop.cookie).await;
        assert_eq!(out.status, 204, "{}", out.text);

        let refresh = post_with_cookie(&app, routes::REFRESH, &laptop.cookie).await;
        assert_eq!(refresh.status, 401, "{}", refresh.text);
        let mutate = app
            .post_with_token(routes::CLI_TOKEN, &json!({}), &laptop.token)
            .await;
        assert_eq!(
            mutate.status, 401,
            "logged-out token mutated: {}",
            mutate.text
        );
        assert_eq!(mutate.body["code"], "TOKEN_INVALID");
        let me = app.get_with_token(routes::ME, &laptop.token).await;
        assert_eq!(me.status, 401, "logged-out token read /me: {}", me.text);
        let read = app.get_with_token(routes::CONTESTS, &laptop.token).await;
        assert_eq!(
            read.status, 200,
            "a read keeps the expiry bound: {}",
            read.text
        );

        let me = app.get_with_token(routes::ME, &phone.token).await;
        assert_eq!(me.status, 200, "the other sign-in was ended: {}", me.text);
        let refresh = post_with_cookie(&app, routes::REFRESH, &phone.cookie).await;
        assert_eq!(refresh.status, 200, "{}", refresh.text);
    }

    /// A client without a cookie, like the CLI, logs out with its access
    /// token, which ends the refresh token it holds in the same session.
    #[tokio::test]
    async fn logout_with_an_access_token_ends_its_session() {
        let app = TestApp::spawn().await;
        let token = app
            .create_authenticated_user("cli_user", "securepass")
            .await;
        let cli = app
            .post_with_token(routes::CLI_TOKEN, &json!({}), &token)
            .await;
        assert_eq!(cli.status, 200, "{}", cli.text);
        let cli_token = cli.body["token"].as_str().unwrap();

        let out = app
            .post_with_token(routes::LOGOUT, &json!({}), cli_token)
            .await;
        assert_eq!(out.status, 204, "{}", out.text);

        let refresh = app
            .post_without_token(
                routes::CLI_REFRESH,
                &json!({ "refresh_token": cli.body["refresh_token"] }),
            )
            .await;
        assert_eq!(refresh.status, 401, "{}", refresh.text);
        assert_eq!(app.get_with_token(routes::ME, cli_token).await.status, 401);
        // The login the CLI exchanged was the same sign-in.
        assert_eq!(app.get_with_token(routes::ME, &token).await.status, 401);
    }

    /// A logout with a refresh cookie that names no session still succeeds
    /// and clears the cookie.
    #[tokio::test]
    async fn logout_with_an_unknown_cookie_succeeds() {
        let app = TestApp::spawn().await;
        let res = post_with_cookie(&app, routes::LOGOUT, "nope:nope").await;
        assert_eq!(res.status, 204, "{}", res.text);
    }
}

mod request_validation {
    use super::*;

    #[tokio::test]
    async fn malformed_json_body_returns_validation_error() {
        let app = TestApp::spawn().await;

        let res = app
            .client
            .post(format!("http://{}{}", app.addr, routes::REGISTER))
            .header("Content-Type", "application/json")
            .body("not valid json")
            .send()
            .await
            .expect("Failed to send request");

        let res = TestResponse::from_response(res).await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn missing_required_fields_returns_validation_error() {
        let app = TestApp::spawn().await;

        let res = app
            .post_without_token(routes::REGISTER, &json!({"username": "alice"}))
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }
}

mod authenticated_access {
    use super::*;

    #[tokio::test]
    async fn authenticated_user_can_retrieve_their_profile() {
        let app = TestApp::spawn().await;
        let token = app.create_authenticated_user("alice", "securepass").await;

        let res = app.get_with_token(routes::ME, &token).await;

        assert_eq!(res.status, 200);
        assert_eq!(res.body["username"], "alice");
        assert!(res.body["id"].is_number());
        assert_eq!(res.body["roles"], json!(["contestant"]));
        assert!(res.body["permissions"].is_array());
    }

    #[tokio::test]
    async fn request_without_token_is_rejected() {
        let app = TestApp::spawn().await;

        let res = app.get_without_token(routes::ME).await;

        assert_eq!(res.status, 401);
        assert_eq!(res.body["code"], "TOKEN_MISSING");
    }

    #[tokio::test]
    async fn request_with_malformed_token_is_rejected() {
        let app = TestApp::spawn().await;

        let res = app.get_with_token(routes::ME, "not-a-valid-jwt").await;

        assert_eq!(res.status, 401);
        assert_eq!(res.body["code"], "TOKEN_INVALID");
    }

    #[tokio::test]
    async fn request_with_non_bearer_auth_scheme_is_rejected() {
        let app = TestApp::spawn().await;

        let res = app
            .client
            .get(format!("http://{}{}", app.addr, routes::ME))
            .header("Authorization", "Basic abc123")
            .send()
            .await
            .expect("Failed to send request");

        let res = TestResponse::from_response(res).await;
        assert_eq!(res.status, 401);
        assert_eq!(res.body["code"], "TOKEN_INVALID");
    }
}

mod token_freshness {
    use super::*;
    use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, Statement};
    use server::entity::user;

    /// A mutation must reject an access token minted before the caller's
    /// `credentials_changed_at`, while the stateless read path keeps accepting
    /// the same token (so the hot path stays DB-free).
    #[tokio::test]
    async fn stale_access_token_rejected_on_mutation_but_accepted_on_reads() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("fresh_admin", "securepass", "admin")
            .await;

        let admin_id = user::Entity::find()
            .filter(user::Column::Username.eq("fresh_admin"))
            .one(&app.db)
            .await
            .expect("db query failed")
            .expect("admin should exist")
            .id;

        // Simulate a credential/authorization change strictly after the token
        // was minted (an hour ahead removes any same-second flakiness).
        app.db
            .execute_raw(Statement::from_string(
                app.db.get_database_backend(),
                format!(
                    "UPDATE \"user\" SET credentials_changed_at = now() + interval '1 hour' WHERE id = {admin_id}"
                ),
            ))
            .await
            .expect("bump credentials_changed_at");

        // Guarded high-value mutation rejects the now-stale token.
        let stale = app
            .post_with_token(
                &routes::user_roles(admin_id),
                &json!({ "role": "contestant" }),
                &admin_token,
            )
            .await;
        assert_eq!(
            stale.status, 401,
            "stale token must be rejected on a guarded mutation: {}",
            stale.text
        );
        assert_eq!(stale.body["code"], "TOKEN_INVALID");

        // The stateless read path still accepts the same token.
        let read = app.get_with_token(routes::USERS, &admin_token).await;
        assert_eq!(
            read.status, 200,
            "stateless read path must keep accepting the token: {}",
            read.text
        );
    }

    /// Makes every token minted so far for the user named `username` stale.
    /// Setting `credentials_changed_at` an hour ahead keeps the check clear of
    /// same-second timing.
    async fn make_tokens_stale(app: &TestApp, username: &str) -> i32 {
        let uid = user::Entity::find()
            .filter(user::Column::Username.eq(username))
            .one(&app.db)
            .await
            .expect("db query failed")
            .expect("user should exist")
            .id;
        app.db
            .execute_raw(Statement::from_string(
                app.db.get_database_backend(),
                format!(
                    "UPDATE \"user\" SET credentials_changed_at = now() + interval '1 hour' WHERE id = {uid}"
                ),
            ))
            .await
            .expect("bump credentials_changed_at");
        uid
    }

    /// Submitting and running code spend the caller's quota and change state,
    /// so a stale token can do neither, and `/auth/me` tells the client to
    /// refresh instead of echoing the token's old grants.
    #[tokio::test]
    async fn a_stale_token_cannot_submit_or_run_code() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("fresh_admin", "securepass", "admin")
            .await;
        let problem_id = app.create_problem(&admin, "Fresh").await;
        let token = app
            .create_authenticated_user("fresh_bob", "securepass")
            .await;
        app.create_submission(problem_id, &token, "cpp", "int main(){}")
            .await;
        make_tokens_stale(&app, "fresh_bob").await;

        let submit = app
            .post_with_token(
                &routes::problem_submissions(problem_id),
                &json!({
                    "files": [{"filename": "main.cpp", "content": "int main(){}"}],
                    "language": "cpp",
                }),
                &token,
            )
            .await;
        assert_eq!(submit.status, 401, "stale token submitted: {}", submit.text);
        assert_eq!(submit.body["code"], "TOKEN_INVALID");

        let run = app
            .post_with_token(
                &routes::problem_code_runs(problem_id),
                &json!({
                    "files": [{"filename": "main.cpp", "content": "int main(){}"}],
                    "language": "cpp",
                    "custom_test_cases": [{"input": "1"}],
                }),
                &token,
            )
            .await;
        assert_eq!(run.status, 401, "stale token ran code: {}", run.text);
        assert_eq!(run.body["code"], "TOKEN_INVALID");

        let me = app.get_with_token(routes::ME, &token).await;
        assert_eq!(me.status, 401, "stale token read /auth/me: {}", me.text);
    }

    /// An admin's password reset ends the user's sign-ins at once: the old
    /// access token can no longer submit, whatever second the reset lands in.
    #[tokio::test]
    async fn a_password_reset_ends_the_old_token_for_submissions() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("reset_admin", "securepass", "admin")
            .await;
        let problem_id = app.create_problem(&admin, "Reset").await;
        let token = app
            .create_authenticated_user("reset_bob", "securepass")
            .await;
        let bob = app.get_with_token(routes::ME, &token).await.body["id"]
            .as_i64()
            .unwrap() as i32;

        let reset = app
            .patch_with_token(
                &routes::user(bob),
                &json!({ "password": "brandnewpass" }),
                &admin,
            )
            .await;
        assert_eq!(reset.status, 200, "{}", reset.text);

        let submit = app
            .post_with_token(
                &routes::problem_submissions(problem_id),
                &json!({
                    "files": [{"filename": "main.cpp", "content": "int main(){}"}],
                    "language": "cpp",
                }),
                &token,
            )
            .await;
        assert_eq!(submit.status, 401, "old token submitted: {}", submit.text);
        assert_eq!(submit.body["code"], "TOKEN_INVALID");
    }

    /// Every operation the API documents as authenticated and whose method
    /// changes state answers a stale token with 401 before its handler runs,
    /// whatever the handler extracts. Path parameters are placeholders: the
    /// identity is checked before any resource is looked up.
    #[tokio::test]
    async fn every_state_changing_route_refuses_a_stale_token() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("fresh_walker", "securepass", "admin")
            .await;
        make_tokens_stale(&app, "fresh_walker").await;

        let doc: serde_json::Value =
            serde_json::from_str(&server::openapi_json()).expect("OpenAPI document");
        let mut checked = Vec::new();
        for (path, item) in doc["paths"].as_object().expect("paths") {
            for (method, operation) in item.as_object().expect("path item") {
                let method = match method.as_str() {
                    "post" => reqwest::Method::POST,
                    "put" => reqwest::Method::PUT,
                    "patch" => reqwest::Method::PATCH,
                    "delete" => reqwest::Method::DELETE,
                    _ => continue,
                };
                let authenticated = operation["security"]
                    .as_array()
                    .is_some_and(|schemes| schemes.iter().any(|s| s.get("jwt").is_some()));
                if !authenticated {
                    continue;
                }
                let url = app.url(&format!("/api/v1{}", with_placeholders(path)));
                let res = app
                    .client
                    .request(method.clone(), &url)
                    .bearer_auth(&token)
                    .json(&json!({}))
                    .send()
                    .await
                    .expect("send");
                let res = TestResponse::from_response(res).await;
                assert_eq!(
                    (res.status, res.body["code"].as_str()),
                    (401, Some("TOKEN_INVALID")),
                    "{method} {path} accepted a stale token: {}",
                    res.text
                );
                checked.push(format!("{method} {path}"));
            }
        }
        assert!(
            checked.len() > 50,
            "the walk found too few operations: {checked:?}"
        );
    }

    /// `path` with each `{param}` replaced by `1`.
    fn with_placeholders(path: &str) -> String {
        let mut out = String::with_capacity(path.len());
        let mut in_param = false;
        for c in path.chars() {
            match c {
                '{' => {
                    in_param = true;
                    out.push('1');
                }
                '}' => in_param = false,
                _ if in_param => {}
                _ => out.push(c),
            }
        }
        out
    }
}

mod token_reissue {
    use super::*;
    use crate::common::routes::CLI_TOKEN;
    use sea_orm::{
        ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, Set, Statement,
    };
    use server::entity::user_role;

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

    /// Makes every token minted so far for `uid` stale, the same way a role revoke
    /// or password reset does. Setting `credentials_changed_at` an hour ahead keeps
    /// the check clear of same-second timing.
    async fn invalidate_sessions(app: &TestApp, uid: i32) {
        app.db
        .execute_raw(Statement::from_string(
            app.db.get_database_backend(),
            format!(
                "UPDATE \"user\" SET credentials_changed_at = now() + interval '1 hour' WHERE id = {uid}"
            ),
        ))
        .await
        .expect("bump credentials_changed_at");
    }

    /// Replaces a user's roles directly in the database without bumping
    /// `credentials_changed_at`, so their existing access token still counts as
    /// fresh. This stands in for a role change landing in the same second the token
    /// was minted, which the freshness check tolerates by design.
    async fn replace_roles_without_bump(app: &TestApp, uid: i32, role: &str) {
        user_role::Entity::delete_many()
            .filter(user_role::Column::UserId.eq(uid))
            .exec(&app.db)
            .await
            .expect("clear user roles");
        user_role::ActiveModel {
            user_id: Set(uid),
            role: Set(role.to_string()),
        }
        .insert(&app.db)
        .await
        .expect("insert user role");
    }

    /// Roles and permissions a token carries, as `/auth/me` echoes its claims.
    async fn token_grants(app: &TestApp, token: &str) -> (serde_json::Value, Vec<String>) {
        let me = app.get_with_token(routes::ME, token).await;
        assert_eq!(me.status, 200, "/me with minted token: {}", me.text);
        let permissions = me.body["permissions"]
            .as_array()
            .expect("permissions array")
            .iter()
            .map(|p| p.as_str().expect("permission string").to_string())
            .collect();
        (me.body["roles"].clone(), permissions)
    }

    /// Starts a device-flow login and returns `(device_code, user_code)`.
    async fn start_device_flow(app: &TestApp) -> (String, String) {
        let res = app
            .post_without_token(routes::DEVICE_CODE, &json!({}))
            .await;
        assert_eq!(res.status, 200, "device-code: {}", res.text);
        (
            res.body["device_code"].as_str().unwrap().to_string(),
            res.body["user_code"].as_str().unwrap().to_string(),
        )
    }

    /// `/auth/cli-token` refuses an access token minted before the user's
    /// `credentials_changed_at`. Exchanging it would turn a session revoked by a role
    /// change or password reset into a fresh token plus a new refresh token.
    #[tokio::test]
    async fn cli_token_refuses_a_stale_access_token() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("aa_admin", "password123", "admin")
            .await;
        let uid = user_id(&app, "aa_admin").await;
        invalidate_sessions(&app, uid).await;

        // Control: the stale token is already refused on a guarded mutation.
        let guarded = app
            .post_with_token(
                &routes::user_roles(uid),
                &json!({"role": "contestant"}),
                &token,
            )
            .await;
        assert_eq!(guarded.status, 401, "control: {}", guarded.text);

        let res = app.post_with_token(CLI_TOKEN, &json!({}), &token).await;
        assert_eq!(
            res.status, 401,
            "stale token was exchanged for a fresh one: {}",
            res.text
        );
    }

    /// `/auth/cli-token` refuses the token of a soft-deleted user, so a deleted
    /// account cannot keep minting fresh tokens.
    #[tokio::test]
    async fn cli_token_refuses_a_deleted_user() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("aa_admin", "password123", "admin")
            .await;
        let victim = app
            .create_user_with_role("aa_gone", "password123", "contestant")
            .await;
        let vid = user_id(&app, "aa_gone").await;
        let del = app.delete_with_token(&routes::user(vid), &admin).await;
        assert_eq!(del.status, 204, "{}", del.text);

        let res = app.post_with_token(CLI_TOKEN, &json!({}), &victim).await;
        assert_eq!(res.status, 401, "deleted user minted a token: {}", res.text);
    }

    /// A token minted by `/auth/cli-token` carries the user's current roles and
    /// permissions from the database, not the claims of the presented token, and its
    /// refresh token works.
    #[tokio::test]
    async fn cli_token_reissues_from_current_roles_not_the_presented_claims() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("aa_demoted", "password123", "admin")
            .await;
        let uid = user_id(&app, "aa_demoted").await;
        replace_roles_without_bump(&app, uid, "contestant").await;

        let res = app
            .post_with_token(CLI_TOKEN, &json!({}), &admin_token)
            .await;
        assert_eq!(res.status, 200, "cli-token: {}", res.text);

        let (roles, permissions) = token_grants(&app, res.body["token"].as_str().unwrap()).await;
        assert_eq!(roles, json!(["contestant"]));
        assert!(
            !permissions.iter().any(|p| p == perm::USER_MANAGE),
            "minted token must not carry the revoked admin permissions: {permissions:?}"
        );

        let refreshed = app
            .post_without_token(
                routes::CLI_REFRESH,
                &json!({ "refresh_token": res.body["refresh_token"] }),
            )
            .await;
        assert_eq!(refreshed.status, 200, "cli-refresh: {}", refreshed.text);
    }

    /// `/auth/device-authorize` refuses a stale access token with `TOKEN_INVALID`
    /// and leaves the device code pending.
    #[tokio::test]
    async fn device_authorize_refuses_a_stale_access_token() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("aa_stale_dev", "password123", "admin")
            .await;
        let uid = user_id(&app, "aa_stale_dev").await;
        invalidate_sessions(&app, uid).await;

        let (device_code, user_code) = start_device_flow(&app).await;
        let res = app
            .post_with_token(
                routes::DEVICE_AUTHORIZE,
                &json!({ "user_code": user_code }),
                &token,
            )
            .await;
        assert_eq!(
            res.status, 401,
            "stale token authorized a device: {}",
            res.text
        );
        assert_eq!(res.body["code"], "TOKEN_INVALID");

        let poll = app
            .post_without_token(routes::DEVICE_TOKEN, &json!({ "device_code": device_code }))
            .await;
        assert_eq!(poll.status, 400, "device-token: {}", poll.text);
        assert_eq!(poll.body["error"], "authorization_pending");
    }

    /// The token a device poll receives carries the approving user's current roles
    /// and permissions, not the claims of the token that approved the device.
    #[tokio::test]
    async fn device_authorize_issues_a_token_from_current_roles() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("aa_dev_demoted", "password123", "admin")
            .await;
        let uid = user_id(&app, "aa_dev_demoted").await;
        replace_roles_without_bump(&app, uid, "contestant").await;

        let (device_code, user_code) = start_device_flow(&app).await;
        let res = app
            .post_with_token(
                routes::DEVICE_AUTHORIZE,
                &json!({ "user_code": user_code }),
                &admin_token,
            )
            .await;
        assert_eq!(res.status, 200, "device-authorize: {}", res.text);

        let poll = app
            .post_without_token(routes::DEVICE_TOKEN, &json!({ "device_code": device_code }))
            .await;
        assert_eq!(poll.status, 200, "device-token: {}", poll.text);

        let (roles, permissions) = token_grants(&app, poll.body["token"].as_str().unwrap()).await;
        assert_eq!(roles, json!(["contestant"]));
        assert!(
            !permissions.iter().any(|p| p == perm::USER_MANAGE),
            "device token must not carry the revoked admin permissions: {permissions:?}"
        );
    }
}

mod session_tables {
    use super::*;
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    /// Every foreign key of the sign-in tables leads an index. Each refresh
    /// purges the expired tokens of its user, and every credential change
    /// ends a user's sessions: without the index each of them reads the whole
    /// table, and a contest's contestants refresh within the same minute.
    #[tokio::test]
    async fn every_foreign_key_of_the_session_tables_leads_an_index() {
        let app = TestApp::spawn().await;
        let unindexed: Vec<String> = app
            .db
            .query_all_raw(Statement::from_string(
                DbBackend::Postgres,
                r#"
SELECT c.conrelid::regclass::text || '.' || c.conname AS fk
FROM pg_constraint c
WHERE c.contype = 'f'
  AND c.conrelid::regclass::text IN ('auth_session', 'refresh_tokens')
  AND NOT EXISTS (
      SELECT 1 FROM pg_index i
      WHERE i.indrelid = c.conrelid
        AND (i.indkey::int2[])[0:cardinality(c.conkey) - 1] @> c.conkey
        AND (i.indkey::int2[])[0:cardinality(c.conkey) - 1] <@ c.conkey
  )
ORDER BY 1
"#,
            ))
            .await
            .unwrap()
            .into_iter()
            .map(|row| row.try_get("", "fk").unwrap())
            .collect();
        assert!(unindexed.is_empty(), "unindexed: {unindexed:?}");
    }
}
