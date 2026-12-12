use serde_json::json;

use crate::common::{TestApp, routes};

async fn assert_plugin_status(app: &TestApp, token: &str, plugin_id: &str, expected_status: &str) {
    let res = app
        .get_with_token(&routes::admin_plugin_details(plugin_id), token)
        .await;
    assert_eq!(res.status, 200);
    assert_eq!(res.body["status"], expected_status);
}

mod plugin_management {
    use super::*;

    #[tokio::test]
    async fn the_registries_say_which_evaluators_use_a_checker() {
        use broccoli_server_sdk::types::SampleCheck;
        use server::registry::{EvaluatorFunctions, EvaluatorHandler};

        let app = TestApp::spawn().await;
        let token = app.create_authenticated_user("viewer", "securepass").await;
        let types = [("checked", true), ("relayed", false)];
        for (problem_type, uses_checker) in types {
            app.state
                .registries
                .evaluator_registry
                .write()
                .await
                .insert(
                    problem_type.into(),
                    EvaluatorHandler {
                        plugin_id: "evaluator-x".into(),
                        functions: EvaluatorFunctions::Direct {
                            function: "noop".into(),
                        },
                        uses_checker,
                        samples: SampleCheck::ServerOnly,
                    },
                );
        }
        let res = app
            .get_with_token("/api/v1/plugins/registries", &token)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        for (problem_type, uses_checker) in types {
            let entry = res.body["evaluators"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["problem_type"] == problem_type)
                .unwrap();
            assert_eq!(entry["uses_checker"], uses_checker, "{entry}");
        }
    }

    /// The registries listing says which contest types judge pass or fail,
    /// as their plugins registered them, so clients show no score for them.
    #[tokio::test]
    async fn the_registries_say_which_contest_types_judge_pass_or_fail() {
        let app = TestApp::spawn().await;
        let contestant = app
            .create_user_with_role("registries_viewer", "securepass", "contestant")
            .await;
        for (contest_type, pass_fail) in [("binary-x", true), ("scored-x", false)] {
            app.state
                .registries
                .contest_type_registry
                .write()
                .await
                .insert(
                    contest_type.into(),
                    server::registry::ContestTypeHandlers {
                        plugin_id: "fmt-plugin".into(),
                        submission_fn: "noop".into(),
                        code_run_fn: "noop".into(),
                        submission_admission: false,
                        follows_contest_clock: false,
                        pass_fail,
                    },
                );
        }
        let res = app
            .get_with_token("/api/v1/plugins/registries", &contestant)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let pass_fail = |contest_type: &str| {
            res.body["contest_type_handlers"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["contest_type"] == contest_type)
                .map(|entry| entry["pass_fail"].clone())
        };
        assert_eq!(pass_fail("binary-x"), Some(json!(true)), "{}", res.text);
        assert_eq!(pass_fail("scored-x"), Some(json!(false)), "{}", res.text);
    }

    #[tokio::test]
    async fn unauthenticated_request_is_rejected() {
        let app = TestApp::spawn().await;

        let res = app
            .get_without_token(&routes::admin_plugin_details("server-plugin"))
            .await;
        assert_eq!(res.status, 401);
        assert_eq!(res.body["code"], "TOKEN_MISSING");

        let res = app
            .post_without_token(&routes::admin_plugin_enable("server-plugin"), &json!({}))
            .await;
        assert_eq!(res.status, 401);
        assert_eq!(res.body["code"], "TOKEN_MISSING");

        let res = app
            .post_without_token(&routes::admin_plugin_disable("server-plugin"), &json!({}))
            .await;
        assert_eq!(res.status, 401);
        assert_eq!(res.body["code"], "TOKEN_MISSING");
    }

    /// `plugin:manage` is the sole gate on every `handlers/admin.rs` endpoint -
    /// this pins that gate against a non-admin authenticated user for the
    /// guard test's `visibility-bypass-audited` comment above that file's
    /// entity import.
    #[tokio::test]
    async fn contestant_cannot_manage_plugins() {
        let app = TestApp::spawn().await;
        let contestant = app
            .create_user_with_role("contestant_plugin_mgmt", "securepass", "contestant")
            .await;

        let res = app.get_with_token(routes::ADMIN_PLUGINS, &contestant).await;
        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");

        let res = app
            .get_with_token(&routes::admin_plugin_details("server-plugin"), &contestant)
            .await;
        assert_eq!(res.status, 403);

        let res = app
            .post_with_token(
                &routes::admin_plugin_enable("server-plugin"),
                &json!({}),
                &contestant,
            )
            .await;
        assert_eq!(res.status, 403);

        let res = app
            .post_with_token(
                &routes::admin_plugin_disable("server-plugin"),
                &json!({}),
                &contestant,
            )
            .await;
        assert_eq!(res.status, 403);

        let res = app
            .get_with_token(
                &routes::admin_plugin_dependents("server-plugin"),
                &contestant,
            )
            .await;
        assert_eq!(res.status, 403);
    }

    /// Disabling a contest-format plugin is confirmed against the contests it
    /// would stop: those in their running phase now, in a format the plugin
    /// provides.
    #[tokio::test]
    async fn dependents_lists_the_running_contests_of_the_formats_a_plugin_provides() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("dependents_admin", "securepass", "admin")
            .await;
        // `fmt-x` is served here, so contests of it can be created; what the
        // plugin provides is what it recorded when it last loaded.
        app.state
            .registries
            .contest_type_registry
            .write()
            .await
            .insert(
                "fmt-x".into(),
                server::registry::ContestTypeHandlers {
                    plugin_id: "fmt-plugin".into(),
                    submission_fn: "noop".into(),
                    code_run_fn: "noop".into(),
                    submission_admission: false,
                    follows_contest_clock: false,
                    pass_fail: false,
                },
            );
        sea_orm::ConnectionTrait::execute_raw(
            &app.db,
            sea_orm::Statement::from_string(
                sea_orm::DbBackend::Postgres,
                "INSERT INTO plugin (id, is_enabled, governs) VALUES \
                 ('fmt-plugin', true, '{\"visibility\": false, \"contest_types\": [\"fmt-x\"], \"problem_types\": [], \"checker_formats\": [], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}')",
            ),
        )
        .await
        .unwrap();
        let contest = |title: &str, contest_type: &str, start: &str, end: &str| {
            json!({
                "title": title,
                "description": "A contest.",
                "activate_time": start,
                "start_time": start,
                "end_time": end,
                "is_public": true,
                "contest_type": contest_type,
            })
        };
        // Inside its start and end times but never activated: not running.
        let mut unactivated = contest(
            "unactivated",
            "fmt-x",
            "2020-01-01T00:00:00Z",
            "2099-01-01T00:00:00Z",
        );
        unactivated["activate_time"] = serde_json::Value::Null;
        let mut ids = Vec::new();
        for body in [
            contest(
                "running",
                "fmt-x",
                "2020-01-01T00:00:00Z",
                "2099-01-01T00:00:00Z",
            ),
            contest(
                "ended",
                "fmt-x",
                "2020-01-01T00:00:00Z",
                "2021-01-01T00:00:00Z",
            ),
            contest(
                "upcoming",
                "fmt-x",
                "2098-01-01T00:00:00Z",
                "2099-01-01T00:00:00Z",
            ),
            contest(
                "other format",
                "standard",
                "2020-01-01T00:00:00Z",
                "2099-01-01T00:00:00Z",
            ),
            unactivated,
        ] {
            let res = app.post_with_token(routes::CONTESTS, &body, &admin).await;
            assert_eq!(res.status, 201, "{}", res.text);
            ids.push(res.id());
        }

        // The running contest stood paused for a day: it ends a day later.
        sea_orm::ConnectionTrait::execute_raw(
            &app.db,
            sea_orm::Statement::from_sql_and_values(
                sea_orm::DbBackend::Postgres,
                "INSERT INTO contest_pause (contest_id, started_at, ended_at, reason) \
                 VALUES ($1, '2025-01-01T00:00:00Z', '2025-01-02T00:00:00Z', '')",
                [ids[0].into()],
            ),
        )
        .await
        .unwrap();

        let res = app
            .get_with_token(&routes::admin_plugin_dependents("fmt-plugin"), &admin)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let running = res.body["running_contests"].as_array().unwrap();
        assert_eq!(running.len(), 1, "{}", res.text);
        assert_eq!(running[0]["id"], ids[0]);
        assert_eq!(running[0]["title"], "running");
        assert_eq!(running[0]["contest_type"], "fmt-x");
        let end: chrono::DateTime<chrono::Utc> =
            running[0]["end_time"].as_str().unwrap().parse().unwrap();
        assert_eq!(
            end,
            "2099-01-02T00:00:00Z"
                .parse::<chrono::DateTime<chrono::Utc>>()
                .unwrap()
        );

        let res = app
            .get_with_token(&routes::admin_plugin_dependents("unrelated"), &admin)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["running_contests"], json!([]));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn admin_can_enable_a_valid_plugin() {
        let app = TestApp::spawn_with_plugins().await;
        let token = app
            .create_user_with_role("admin_user", "securepass", "admin")
            .await;

        assert_plugin_status(&app, &token, "server-plugin", "Loaded").await;

        let res = app
            .post_with_token(
                &routes::admin_plugin_disable("server-plugin"),
                &json!({}),
                &token,
            )
            .await;
        assert_eq!(res.status, 200);
        assert_plugin_status(&app, &token, "server-plugin", "Unloaded").await;

        let res = app
            .post_with_token(
                &routes::admin_plugin_enable("server-plugin"),
                &json!({}),
                &token,
            )
            .await;
        assert_eq!(res.status, 200);
        assert_plugin_status(&app, &token, "server-plugin", "Loaded").await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn enabling_same_plugin_twice_returns_conflict() {
        let app = TestApp::spawn_with_plugins().await;
        let token = app
            .create_user_with_role("admin_user", "securepass", "admin")
            .await;

        let res = app
            .post_with_token(
                &routes::admin_plugin_enable("server-plugin"),
                &json!({}),
                &token,
            )
            .await;

        assert_eq!(res.status, 409);
        assert_eq!(res.body["code"], "CONFLICT");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn enabling_nonexistent_plugin_returns_not_found() {
        let app = TestApp::spawn_with_plugins().await;
        let token = app
            .create_user_with_role("admin_user", "securepass", "admin")
            .await;

        let res = app
            .post_with_token(
                &routes::admin_plugin_enable("no-such-plugin"),
                &json!({}),
                &token,
            )
            .await;

        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }
}

mod plugin_routing {
    use super::*;

    #[tokio::test]
    async fn get_route_streams_changed_snapshots_and_reconnects_at_current_state() {
        use crate::common::sse_snapshot;
        use std::time::Duration;
        let app = TestApp::spawn_with_plugins().await;
        let path = routes::plugin_proxy("server-plugin", "kv/stream");
        assert_eq!(
            app.post_without_token(&path, &json!({"value": "first"}))
                .await
                .status,
            200
        );
        let url = format!("http://{}{}", app.addr, path);
        let mut response = app
            .client
            .get(&url)
            .header("Accept", "text/event-stream")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        assert_eq!(response.headers()["x-accel-buffering"], "no");
        assert!(response.headers().get("content-encoding").is_none());
        let mut buffer = Vec::new();
        assert_eq!(
            sse_snapshot(&mut response, &mut buffer, |_| true).await["value"],
            "first"
        );
        assert!(
            tokio::time::timeout(
                Duration::from_millis(1200),
                sse_snapshot(&mut response, &mut buffer, |_| true)
            )
            .await
            .is_err()
        );
        assert_eq!(
            app.post_without_token(&path, &json!({"value": "second"}))
                .await
                .status,
            200
        );
        assert_eq!(
            sse_snapshot(&mut response, &mut buffer, |_| true).await["value"],
            "second"
        );
        drop(response);
        let mut resumed = app
            .client
            .get(&url)
            .header("Accept", "text/event-stream")
            .send()
            .await
            .unwrap();
        assert_eq!(
            sse_snapshot(&mut resumed, &mut Vec::new(), |_| true).await["value"],
            "second"
        );
    }

    #[tokio::test]
    async fn streaming_get_keeps_permission_checks_and_stops_when_identity_is_revoked() {
        use crate::common::sse_snapshot;
        use sea_orm::ConnectionTrait;
        use std::time::Duration;
        let app = TestApp::spawn_with_plugins().await;
        let url = format!(
            "http://{}{}",
            app.addr,
            routes::plugin_proxy("server-plugin", "protected/123")
        );
        let missing = app
            .client
            .get(&url)
            .header("Accept", "text/event-stream")
            .send()
            .await
            .unwrap();
        assert_eq!(missing.status(), 401);
        let token = app
            .create_user_with_role("stream_admin", "securepass", "admin")
            .await;
        let mut response = app
            .client
            .get(&url)
            .bearer_auth(&token)
            .header("Accept", "text/event-stream")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let first = sse_snapshot(&mut response, &mut Vec::new(), |_| true).await;
        assert!(first["auth_user_id"].is_number());
        app.db.execute_unprepared(r#"UPDATE "user" SET credentials_changed_at = now() + interval '2 seconds' WHERE username = 'stream_admin'"#).await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_secs(3), response.chunk())
                .await
                .unwrap()
                .unwrap()
                .is_none()
        );
        let revoked = app
            .client
            .get(&url)
            .bearer_auth(&token)
            .header("Accept", "text/event-stream")
            .send()
            .await
            .unwrap();
        assert_eq!(revoked.status(), 401);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn public_route_returns_correct_response() {
        let app = TestApp::spawn_with_plugins().await;

        let res = app
            .get_without_token(&routes::plugin_proxy_with_query(
                "server-plugin",
                "reflect/123",
                "page=1&sort=desc",
            ))
            .await;

        assert_eq!(res.status, 200);
        assert_eq!(res.body["params"]["id"], "123");
        assert_eq!(res.body["query"]["page"], "1");
        assert_eq!(res.body["query"]["sort"], "desc");
        assert_eq!(res.body["method"], "GET");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn valid_token_is_forwarded_to_unprotected_plugin_routes() {
        let app = TestApp::spawn_with_plugins().await;
        let token = app
            .create_user_with_role("plugin_user", "securepass", "contestant")
            .await;

        let me = app.get_with_token(routes::ME, &token).await;
        assert_eq!(me.status, 200);

        let res = app
            .get_with_token(
                &routes::plugin_proxy("server-plugin", "reflect/123"),
                &token,
            )
            .await;

        assert_eq!(res.status, 200);
        assert_eq!(res.body["auth_user_id"], me.body["id"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn protected_route_distinguishes_missing_and_invalid_tokens() {
        let app = TestApp::spawn_with_plugins().await;

        let missing = app
            .get_without_token(&routes::plugin_proxy("server-plugin", "protected/123"))
            .await;
        assert_eq!(missing.status, 401);
        assert_eq!(missing.body["code"], "TOKEN_MISSING");

        let invalid = app
            .get_with_token(
                &routes::plugin_proxy("server-plugin", "protected/123"),
                "bad.token",
            )
            .await;
        assert_eq!(invalid.status, 401);
        assert_eq!(invalid.body["code"], "TOKEN_INVALID");
    }

    /// An INVALID or EXPIRED bearer token must be rejected with 401 on an
    /// unprotected plugin route too - not silently downgraded to anonymous.
    ///
    /// Routes that check permissions inside the plugin (no manifest
    /// `permission`) would otherwise see an expired token as "no caller" and
    /// answer 403 "requires contest:manage". Clients refresh their access
    /// token on 401, never on 403, so a staff member whose 5-minute token
    /// lapsed would hit a misleading permissions error on every staff action
    /// until they reloaded. Plugin routes answer 401 here, as core routes do.
    /// A genuinely ABSENT token is still anonymous, because some plugin routes
    /// are public.
    #[tokio::test(flavor = "multi_thread")]
    async fn unprotected_route_rejects_an_invalid_token_but_allows_no_token() {
        let app = TestApp::spawn_with_plugins().await;
        let route = routes::plugin_proxy("server-plugin", "reflect/123");

        let invalid = app.get_with_token(&route, "bad.token").await;
        assert_eq!(
            invalid.status, 401,
            "a present-but-invalid token must be a 401 so the client refreshes: {}",
            invalid.text
        );
        assert_eq!(invalid.body["code"], "TOKEN_INVALID");

        let anonymous = app.get_without_token(&route).await;
        assert_eq!(
            anonymous.status, 200,
            "no token at all is still anonymous on a public route: {}",
            anonymous.text
        );
    }

    /// A validly signed token minted before the caller's last credential
    /// change (a role grant or revoke, a password reset, a deactivation) is
    /// a 401 on every plugin route, so the client refreshes and the plugin
    /// sees the caller's current roles. Answering such a request as
    /// anonymous would show an admin whose role just changed the public
    /// view of a plugin page.
    #[tokio::test(flavor = "multi_thread")]
    async fn stale_token_is_a_401_on_every_plugin_route() {
        use sea_orm::ConnectionTrait;
        let app = TestApp::spawn_with_plugins().await;
        let token = app
            .create_user_with_role("stale_user", "securepass", "admin")
            .await;
        app.db
            .execute_unprepared(
                r#"UPDATE "user" SET credentials_changed_at = now() + interval '1 hour' WHERE username = 'stale_user'"#,
            )
            .await
            .unwrap();

        for path in ["reflect/123", "protected/123"] {
            let res = app
                .get_with_token(&routes::plugin_proxy("server-plugin", path), &token)
                .await;
            assert_eq!(res.status, 401, "{path}: {}", res.text);
            assert_eq!(res.body["code"], "TOKEN_INVALID", "{path}");
        }
    }

    #[tokio::test]
    async fn nonexistent_route_returns_not_found() {
        let app = TestApp::spawn().await;

        let res = app
            .get_without_token(&routes::plugin_proxy("server-plugin", "no-such-route"))
            .await;
        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn nonexistent_plugin_returns_not_found() {
        let app = TestApp::spawn().await;

        let res = app
            .get_without_token(&routes::plugin_proxy("no-such-plugin", "some-route"))
            .await;
        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn plugin_can_use_kv_store_to_persist_data() {
        let app = TestApp::spawn_with_plugins().await;
        let url = routes::plugin_proxy("server-plugin", "kv/some-key");

        let res = app.get_without_token(&url).await;
        assert_eq!(res.status, 404);

        app.post_without_token(&url, &json!({"value": "42"})).await;

        let res = app.get_without_token(&url).await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["value"], "42");
    }
}

mod sql {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn plugin_can_execute_parameterized_sql() {
        let app = TestApp::spawn_with_plugins().await;

        let res = app
            .post_without_token(
                &routes::plugin_proxy("server-plugin", "sql/params"),
                &json!({ "name": "legit_user" }),
            )
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["found"], 1);

        let injection_attempt = "'; DROP TABLE p_names; --";
        let res = app
            .post_without_token(
                &routes::plugin_proxy("server-plugin", "sql/params"),
                &json!({ "name": injection_attempt }),
            )
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["found"], 1);

        let res = app
            .post_without_token(
                &routes::plugin_proxy("server-plugin", "sql/params"),
                &json!({ "name": "legit_user" }),
            )
            .await;
        assert_eq!(res.body["found"], 2);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn web_plugin_asset_is_served_with_correct_content_type() {
        let app = TestApp::spawn_with_plugins().await;

        let res = app
            .get_without_token(&routes::plugin_asset("web-plugin", "index.js"))
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.headers["Content-Type"], "text/javascript");
    }

    /// A file the plugin's web root does not contain (an unbuilt bundle, or a
    /// stale chunk name) is a 404, not a 500 the web client keeps retrying.
    #[tokio::test(flavor = "multi_thread")]
    async fn missing_file_in_a_web_plugin_returns_not_found() {
        let app = TestApp::spawn_with_plugins().await;

        let res = app
            .get_without_token(&routes::plugin_asset("web-plugin", "styles.css"))
            .await;
        assert_eq!(res.status, 404, "body: {}", res.text);
    }

    #[tokio::test]
    async fn asset_request_for_plugin_without_web_assets_returns_not_found() {
        let app = TestApp::spawn().await;

        let res = app
            .get_without_token(&routes::plugin_asset("server-plugin", "index.js"))
            .await;
        assert_eq!(res.status, 404);
    }

    #[tokio::test]
    async fn asset_request_for_nonexistent_plugin_returns_not_found() {
        let app = TestApp::spawn().await;

        let res = app
            .get_without_token(&routes::plugin_asset("no-such-plugin", "index.js"))
            .await;
        assert_eq!(res.status, 404);
    }

    #[tokio::test]
    async fn path_traversal_in_asset_request_is_rejected() {
        let app = TestApp::spawn().await;

        let res = app
            .get_without_token(&routes::plugin_asset("web-plugin", "../secret.txt"))
            .await;
        assert_eq!(res.status, 404);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_disabled_plugins_route_answers_that_it_is_disabled() {
        let app = TestApp::spawn_with_plugins().await;
        let token = app
            .create_user_with_role("admin_user", "securepass", "admin")
            .await;

        let res = app
            .post_with_token(
                &routes::admin_plugin_disable("server-plugin"),
                &json!({}),
                &token,
            )
            .await;
        assert_eq!(res.status, 200);

        let res = app
            .get_without_token(&routes::plugin_proxy("server-plugin", "reflect/123"))
            .await;
        assert_eq!(res.status, 503, "{}", res.text);
        assert_eq!(res.body["code"], "PLUGIN_DISABLED");
        assert!(
            res.body["message"]
                .as_str()
                .unwrap()
                .contains("'server-plugin'"),
            "{}",
            res.text
        );
        assert_eq!(
            res.headers.get("retry-after").map(|v| v.to_str().unwrap()),
            Some(
                server::error::DISABLED_RETRY_AFTER_SECS
                    .to_string()
                    .as_str()
            ),
            "a disabled plugin's 503 says when to ask again"
        );

        let res = app
            .get_without_token(&routes::plugin_proxy("server-plugin", "no/such/route"))
            .await;
        assert_eq!(res.status, 404, "{}", res.text);
    }
}

/// A plugin route that declares the contest or problem it addresses is
/// answered by the host exactly as the core route for that resource would
/// answer, before the plugin runs; the plugin receives the resolved contest.
mod route_access {
    use super::*;
    use sea_orm::ConnectionTrait;

    fn proxy(path: &str) -> String {
        routes::plugin_proxy("server-plugin", path)
    }

    async fn exec(app: &TestApp, sql: String) {
        app.db.execute_unprepared(&sql).await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn contest_route_answers_like_the_core_contest_route() {
        let app = TestApp::spawn_with_plugins().await;
        let admin = app
            .create_user_with_role("ra_admin", "securepass", "admin")
            .await;
        let user = app
            .create_user_with_role("ra_user", "securepass", "contestant")
            .await;
        let public = app.create_contest(&admin, "Public", true, false).await;
        let private = app.create_contest(&admin, "Private", false, false).await;
        let draft = app.create_contest(&admin, "Draft", true, false).await;
        exec(
            &app,
            format!("UPDATE contest SET activate_time = NULL WHERE id = {draft}"),
        )
        .await;

        for (contest, token) in [
            (public, Some(&user)),
            (private, Some(&user)),
            (draft, Some(&user)),
            (draft, Some(&admin)),
            (public, None),
            (999_999, Some(&user)),
        ] {
            let (core, plugin) = match token {
                Some(token) => (
                    app.get_with_token(&routes::contest(contest), token).await,
                    app.get_with_token(&proxy(&format!("contests/{contest}/reflect")), token)
                        .await,
                ),
                None => (
                    app.get_without_token(&routes::contest(contest)).await,
                    app.get_without_token(&proxy(&format!("contests/{contest}/reflect")))
                        .await,
                ),
            };
            assert_eq!(
                plugin.status, core.status,
                "contest {contest}: plugin {} vs core {}",
                plugin.text, core.text
            );
            if core.status != 200 {
                assert_eq!(plugin.body["code"], core.body["code"], "contest {contest}");
            }
        }

        let res = app
            .get_with_token(&proxy(&format!("contests/{public}/reflect")), &user)
            .await;
        assert_eq!(res.body["contest"]["id"], public);
        assert_eq!(res.body["contest"]["phase"], "running");
        assert_eq!(res.body["contest"]["is_public"], true);
        assert_eq!(res.body["contest"]["participant"], false);
        assert_eq!(res.body["contest"]["contest_type"], "standard");

        let res = app
            .get_with_token(&proxy(&format!("contests/{draft}/reflect")), &admin)
            .await;
        assert_eq!(res.body["contest"]["phase"], "unactivated");

        let res = app
            .get_with_token(&proxy("contests/abc/reflect"), &user)
            .await;
        assert_eq!(res.status, 400, "{}", res.text);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    /// A spectator route answers whoever may read its contest as a `user`
    /// route does, and anyone else, signed in or not, only while the contest
    /// publishes its results; otherwise 404, as a contest they cannot read.
    #[tokio::test(flavor = "multi_thread")]
    async fn spectator_route_opens_to_anyone_only_while_results_are_public() {
        let app = TestApp::spawn_with_plugins().await;
        let admin = app
            .create_user_with_role("rs_admin", "securepass", "admin")
            .await;
        let outsider = app
            .create_user_with_role("rs_outsider", "securepass", "contestant")
            .await;
        let member = app
            .create_user_with_role("rs_member", "securepass", "contestant")
            .await;
        let contest = app.create_contest(&admin, "Private", false, false).await;
        // A private contest takes no self-registration: its organizers enrol.
        exec(
            &app,
            format!(
                "INSERT INTO contest_user (contest_id, user_id, registered_at) \
                 SELECT {contest}, id, NOW() FROM \"user\" WHERE username = 'rs_member'"
            ),
        )
        .await;
        let path = proxy(&format!("contests/{contest}/spectate"));
        let core = routes::contest(contest);
        let spectate = format!("{core}/spectate");

        // Results not public: a reader is served, anyone else is not.
        let res = app.get_with_token(&path, &member).await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["contest"]["participant"], true);
        assert!(res.body["auth_user_id"].is_i64(), "{}", res.text);
        for res in [
            app.get_with_token(&path, &outsider).await,
            app.get_without_token(&path).await,
            app.get_without_token(&spectate).await,
        ] {
            assert_eq!(res.status, 404, "{}", res.text);
            assert_eq!(res.body["code"], "NOT_FOUND");
        }

        let res = app
            .patch_with_token(&core, &json!({"public_results": true}), &admin)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["public_results"], true);

        // Public: anyone reads the route, as no participant.
        let res = app.get_without_token(&path).await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["contest"]["id"], contest);
        assert_eq!(res.body["contest"]["participant"], false);
        assert_eq!(res.body["contest"]["phase"], "running");
        assert!(res.body["auth_user_id"].is_null(), "{}", res.text);
        let res = app.get_with_token(&path, &outsider).await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["contest"]["participant"], false);
        let res = app.get_with_token(&path, &member).await;
        assert_eq!(res.body["contest"]["participant"], true);

        // The contest itself, for the page that shows its results: never
        // what it tells its contestants.
        let res = app.get_without_token(&spectate).await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["title"], "Private");
        assert_eq!(res.body["description"], "");
        assert_eq!(res.body["phase"], "running");

        // A spectator never reads the contest any other way.
        let res = app.get_without_token(&core).await;
        assert_eq!(res.status, 401, "{}", res.text);
        let res = app.get_with_token(&core, &outsider).await;
        assert_eq!(res.status, 404, "{}", res.text);

        // A contest no longer active is closed to spectators again.
        exec(
            &app,
            format!(
                "UPDATE contest SET deactivate_time = NOW() - INTERVAL '1 minute', \
                 end_time = NOW() - INTERVAL '2 minutes' WHERE id = {contest}"
            ),
        )
        .await;
        for res in [
            app.get_without_token(&path).await,
            app.get_without_token(&spectate).await,
        ] {
            assert_eq!(res.status, 404, "{}", res.text);
        }

        let res = app
            .get_without_token(&proxy("contests/999999/spectate"))
            .await;
        assert_eq!(res.status, 404, "{}", res.text);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn contest_of_another_type_is_not_found() {
        let app = TestApp::spawn_with_plugins().await;
        let admin = app
            .create_user_with_role("rt_admin", "securepass", "admin")
            .await;
        let contest = app.create_contest(&admin, "Typed", true, false).await;
        let path = proxy(&format!("contests/{contest}/typed"));

        let res = app.get_with_token(&path, &admin).await;
        assert_eq!(res.status, 404, "{}", res.text);
        assert_eq!(res.body["code"], "NOT_FOUND");

        exec(
            &app,
            format!("UPDATE contest SET contest_type = 'fixture-type' WHERE id = {contest}"),
        )
        .await;
        let res = app.get_with_token(&path, &admin).await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["contest"]["contest_type"], "fixture-type");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn participant_route_needs_registration_and_a_problem_of_the_contest() {
        let app = TestApp::spawn_with_plugins().await;
        let admin = app
            .create_user_with_role("rp_admin", "securepass", "admin")
            .await;
        let user = app
            .create_user_with_role("rp_user", "securepass", "contestant")
            .await;
        let contest = app.create_contest(&admin, "Open", true, false).await;
        let problem = app.insert_public_problem("In contest").await;
        let other = app.insert_public_problem("Elsewhere").await;
        app.add_problem_to_contest(contest, problem, &admin).await;
        let mine = |p: i32| proxy(&format!("contests/{contest}/problems/{p}/mine"));

        let res = app.get_with_token(&mine(problem), &user).await;
        assert_eq!(res.status, 403, "non-participant: {}", res.text);
        assert_eq!(res.body["code"], "CONTEST_NOT_REGISTERED");

        app.register_for_contest(contest, &user).await;
        let res = app.get_with_token(&mine(problem), &user).await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["problem_id"], problem);
        assert_eq!(res.body["contest"]["participant"], true);

        let res = app.get_with_token(&mine(other), &user).await;
        assert_eq!(res.status, 404, "problem outside the contest: {}", res.text);

        let res = app.get_with_token(&mine(problem), &admin).await;
        assert_eq!(
            res.status, 200,
            "contest:manage needs no registration: {}",
            res.text
        );
    }

    /// Before a contest starts, a plugin route that addresses one of its
    /// problems answers exactly what the core problem route answers, for a
    /// problem in the contest and one that is not, so it neither serves the
    /// problem early nor tells which problems the contest holds.
    #[tokio::test(flavor = "multi_thread")]
    async fn contest_problem_route_before_the_start_answers_like_the_core_route() {
        let app = TestApp::spawn_with_plugins().await;
        let admin = app
            .create_user_with_role("ru_admin", "securepass", "admin")
            .await;
        let user = app
            .create_user_with_role("ru_user", "securepass", "contestant")
            .await;
        let contest = app.create_contest(&admin, "Soon", true, false).await;
        let problem = app.insert_public_problem("In contest").await;
        app.add_problem_to_contest(contest, problem, &admin).await;
        app.register_for_contest(contest, &user).await;
        exec(
            &app,
            format!(
                "UPDATE contest SET start_time = NOW() + INTERVAL '1 hour' WHERE id = {contest}"
            ),
        )
        .await;

        for p in [problem, problem + 10_000] {
            let core = app
                .get_with_token(&routes::contest_problem(contest, p), &user)
                .await;
            let plugin = app
                .get_with_token(
                    &proxy(&format!("contests/{contest}/problems/{p}/mine")),
                    &user,
                )
                .await;
            assert_eq!(core.status, 400, "core, problem {p}: {}", core.text);
            assert_eq!(
                (plugin.status, &plugin.body["code"]),
                (core.status, &core.body["code"]),
                "problem {p}: plugin {} vs core {}",
                plugin.text,
                core.text
            );
        }

        let res = app
            .get_with_token(
                &proxy(&format!("contests/{contest}/problems/{problem}/mine")),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "contest:manage reads early: {}", res.text);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn standalone_problem_route_answers_like_the_core_problem_route() {
        let app = TestApp::spawn_with_plugins().await;
        let admin = app
            .create_user_with_role("rs_admin", "securepass", "admin")
            .await;
        let user = app
            .create_user_with_role("rs_user", "securepass", "contestant")
            .await;
        let contest = app.create_contest(&admin, "Hidden", false, false).await;
        let hidden = app.insert_public_problem("Hidden problem").await;
        exec(
            &app,
            format!("UPDATE problem SET is_public = FALSE WHERE id = {hidden}"),
        )
        .await;
        app.add_problem_to_contest(contest, hidden, &admin).await;

        for (problem, token) in [(hidden, &user), (hidden, &admin), (999_999, &user)] {
            let core = app.get_with_token(&routes::problem(problem), token).await;
            let plugin = app
                .get_with_token(&proxy(&format!("problems/{problem}/reflect")), token)
                .await;
            assert_eq!(
                plugin.status, core.status,
                "problem {problem}: plugin {} vs core {}",
                plugin.text, core.text
            );
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn signed_in_route_refuses_anonymous_callers() {
        let app = TestApp::spawn_with_plugins().await;
        let res = app.get_without_token(&proxy("me")).await;
        assert_eq!(res.status, 401);
        assert_eq!(res.body["code"], "TOKEN_MISSING");
    }

    /// A plugin's server error never carries its detail to the caller: the
    /// host answers it with its generic body, whether the plugin built a 5xx
    /// response or failed the call.
    #[tokio::test(flavor = "multi_thread")]
    async fn plugin_server_errors_reach_the_caller_without_detail() {
        let app = TestApp::spawn_with_plugins().await;
        for path in ["server-error", "fail"] {
            let res = app.get_without_token(&proxy(path)).await;
            assert_eq!(res.status, 500, "{path}");
            assert_eq!(res.body["code"], "INTERNAL_ERROR", "{path}");
            assert!(
                !res.text.contains("permission denied"),
                "{path} leaked: {}",
                res.text
            );
        }
    }
}

/// What a plugin route answers reaches the caller only as a status and a JSON
/// body the host vouches for: a plugin can neither set headers on the host's
/// origin nor speak as the host or another plugin.
mod route_output {
    use super::*;

    fn answer() -> String {
        routes::plugin_proxy("server-plugin", "answer")
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_plugin_cannot_set_headers_or_serve_a_page() {
        let app = TestApp::spawn_with_plugins().await;
        let probe = "<img src=x onerror=alert(1)>";
        let res = app
            .post_without_token(
                &answer(),
                &json!({
                    "status": 200,
                    "headers": {
                        "set-cookie": "broccoli_refresh=x; HttpOnly; Path=/",
                        "content-type": "text/html",
                        "location": "https://elsewhere.example/",
                        "access-control-allow-origin": "*",
                        "content-security-policy": "default-src *",
                    },
                    "body": probe,
                }),
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let header = |name: &str| {
            res.headers
                .get(name)
                .map(|value| value.to_str().unwrap().to_string())
        };
        assert_eq!(header("set-cookie"), None);
        assert_eq!(header("location"), None);
        assert_eq!(header("access-control-allow-origin"), None);
        assert_eq!(header("content-type").as_deref(), Some("application/json"));
        assert_eq!(header("x-content-type-options").as_deref(), Some("nosniff"));
        assert_eq!(
            header("content-security-policy").as_deref(),
            Some("default-src 'none'; frame-ancestors 'none'; sandbox")
        );
        assert_eq!(res.body, json!(probe), "the body is the plugin's JSON");
    }

    /// A plugin's client error is its own: the host's codes a client acts on
    /// (rotate the session, retry later, the earlier send already succeeded)
    /// arrive under the plugin's id, and a status the host owns as 400.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_plugin_client_error_never_speaks_as_the_host() {
        let app = TestApp::spawn_with_plugins().await;
        for (status, code, sent_as) in [
            (401, "TOKEN_INVALID", 400),
            (409, "IDEMPOTENCY_RESPONSE_NOT_STORED", 409),
            (429, "PLUGIN_UNAVAILABLE", 429),
            (418, "TEAPOT", 400),
        ] {
            let res = app
                .post_without_token(
                    &answer(),
                    &json!({
                        "status": status,
                        "body": {"code": code, "message": "m", "details": {"n": 1}},
                    }),
                )
                .await;
            assert_eq!(res.status, sent_as, "{code}: {}", res.text);
            assert_eq!(res.body["code"], format!("server-plugin.{code}"));
            assert_eq!(res.body["message"], "m");
            assert_eq!(res.body["details"], json!({"n": 1}));
        }

        let res = app
            .post_without_token(&answer(), &json!({"status": 404, "body": "gone"}))
            .await;
        assert_eq!(res.status, 404, "{}", res.text);
        assert_eq!(res.body["code"], "server-plugin.NOT_FOUND");
    }

    /// A status that is neither a success nor a client error (a redirect, an
    /// informational status) is the plugin failing: the host's generic 500.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_redirect_from_a_plugin_is_a_plugin_failure() {
        let app = TestApp::spawn_with_plugins().await;
        for status in [302, 101] {
            let res = app
                .post_without_token(
                    &answer(),
                    &json!({"status": status, "headers": {"location": "/x"}, "body": null}),
                )
                .await;
            assert_eq!(res.status, 500, "{status}: {}", res.text);
            assert_eq!(res.body["code"], "INTERNAL_ERROR");
            assert!(res.headers.get("location").is_none());
        }
    }
}

/// Listed routes (`[server.routes.list]`): the handler computes the whole
/// list and the host serves each caller a page of it.
mod listed_rows {
    use super::*;

    async fn get(app: &TestApp, path: &str) -> test_support::TestResponse {
        app.get_without_token(&routes::plugin_proxy("server-plugin", path))
            .await
    }

    fn ids(res: &test_support::TestResponse) -> Vec<i64> {
        res.body["rows"]
            .as_array()
            .unwrap_or_else(|| panic!("rows: {}", res.text))
            .iter()
            .map(|row| row["user_id"].as_i64().unwrap())
            .collect()
    }

    /// Every page, search and pin of a shared listed route is cut from one
    /// computation of the whole list, which never sees the paging.
    #[tokio::test(flavor = "multi_thread")]
    async fn each_page_of_a_shared_list_is_cut_from_one_computation() {
        let app = TestApp::spawn_with_plugins().await;
        let first = get(&app, "board?per_page=3").await;
        assert_eq!(first.status, 200, "{}", first.text);
        assert_eq!(ids(&first), [1, 2, 3]);
        assert_eq!(
            first.body["pagination"],
            serde_json::json!({ "page": 1, "per_page": 3, "total": 7, "total_pages": 3 })
        );
        assert_eq!(first.body["pinned"], serde_json::Value::Null);
        assert_eq!(first.body["query"], serde_json::json!({}));

        let last = get(&app, "board?per_page=3&page=3&pin=2").await;
        assert_eq!(ids(&last), [7]);
        assert_eq!(last.body["pinned"]["display_name"], "Grace");
        let found = get(&app, "board?search=AL").await;
        assert_eq!(ids(&found), [3, 6]);
        assert_eq!(found.body["pagination"]["total"], 2);
        for res in [&first, &last, &found] {
            assert_eq!(res.body["calls"], 1, "one computation: {}", res.text);
            // Every page names the one board it was cut from.
            assert_eq!(res.body["list_version"], first.body["list_version"]);
        }
        assert!(first.body["list_version"].is_string(), "{}", first.text);
        assert_ne!(first.headers["etag"], last.headers["etag"]);
        let etag = last.headers["etag"].to_str().unwrap().to_owned();
        let unchanged = app
            .client
            .get(app.url(&routes::plugin_proxy(
                "server-plugin",
                "board?per_page=3&page=3&pin=2",
            )))
            .header("If-None-Match", &etag)
            .send()
            .await
            .unwrap();
        assert_eq!(unchanged.status(), 304, "a page keeps its entity tag");
    }

    /// A listed route that is not shared is paged the same way, and a
    /// page that is not a number is refused before the handler runs.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_list_that_is_not_shared_is_paged_too() {
        let app = TestApp::spawn_with_plugins().await;
        let page = get(&app, "board/live?per_page=2&page=2&search=a&pin=7").await;
        assert_eq!(page.status, 200, "{}", page.text);
        assert_eq!(page.body["pagination"]["total"], 6, "{}", page.text);
        assert_eq!(ids(&page), [3, 5], "Edsger has no a");
        assert_eq!(page.body["pinned"]["username"], "user7");
        assert_eq!(page.body["query"], serde_json::json!({}));
        let refused = get(&app, "board/live?page=two").await;
        assert_eq!(refused.status, 400, "{}", refused.text);
        assert_eq!(refused.body["code"], "VALIDATION_ERROR");
    }

    /// A listed route whose answer holds no list is the plugin's failure,
    /// answered as one.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_listed_route_that_answers_no_list_fails() {
        let app = TestApp::spawn_with_plugins().await;
        let res = get(&app, "board/broken").await;
        assert_eq!(res.status, 500, "{}", res.text);
        assert_eq!(res.body["code"], "INTERNAL_ERROR");
    }
}

/// Shared reads (`[server.routes.shared]`): one answer per class of viewers,
/// computed by a handler that is never told who asks.
mod shared_reads {
    use super::*;
    use sea_orm::ConnectionTrait;

    async fn me(app: &TestApp, token: &str) -> i64 {
        app.get_with_token(routes::ME, token).await.body["id"]
            .as_i64()
            .unwrap()
    }

    async fn get(
        app: &TestApp,
        path: &str,
        token: Option<&str>,
        etag: Option<&str>,
    ) -> test_support::TestResponse {
        let mut request = app
            .client
            .get(app.url(&routes::plugin_proxy("server-plugin", path)));
        if let Some(token) = token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        if let Some(etag) = etag {
            request = request.header("If-None-Match", etag);
        }
        test_support::TestResponse::from_response(request.send().await.unwrap()).await
    }

    /// Viewers of one class (signed in with the same permissions) share one
    /// call of the handler, which sees no caller, no header and no body, only
    /// the class; another class (staff, or signed out) gets its own call.
    /// No answer names a viewer, so none is served to another.
    #[tokio::test(flavor = "multi_thread")]
    async fn viewers_of_one_class_share_one_answer_that_names_none_of_them() {
        let app = TestApp::spawn_with_plugins().await;
        let alice = app
            .create_user_with_role("shared_alice", "securepass", "contestant")
            .await;
        let bob = app
            .create_user_with_role("shared_bob", "securepass", "contestant")
            .await;
        let admin = app
            .create_user_with_role("shared_admin", "securepass", "admin")
            .await;

        let for_alice = get(&app, "shared/1", Some(&alice), None).await;
        assert_eq!(for_alice.status, 200, "{}", for_alice.text);
        assert_eq!(for_alice.body["auth_user_id"], serde_json::Value::Null);
        assert_eq!(for_alice.body["headers"], 0);
        assert_eq!(for_alice.body["viewer"]["signed_in"], true);
        assert_eq!(for_alice.body["calls"], 1);
        assert_eq!(
            for_alice.headers["cache-control"].to_str().unwrap(),
            "private, no-cache"
        );
        let for_bob = get(&app, "shared/1", Some(&bob), None).await;
        assert_eq!(for_bob.text, for_alice.text, "bob shares alice's answer");
        assert_eq!(for_bob.headers["etag"], for_alice.headers["etag"]);

        let for_admin = get(&app, "shared/1", Some(&admin), None).await;
        assert_eq!(for_admin.body["calls"], 2, "staff is another class");
        assert_ne!(for_admin.body["viewer"], for_alice.body["viewer"]);
        let anonymous = get(&app, "shared/1", None, None).await;
        assert_eq!(anonymous.body["calls"], 3, "signed out is another class");
        assert_eq!(anonymous.body["viewer"]["signed_in"], false);
        // Another path, or a query parameter the route declares, is another
        // answer; one it does not declare never reaches the handler.
        assert_eq!(
            get(&app, "shared/2", Some(&alice), None).await.body["calls"],
            4
        );
        let paged = get(&app, "shared/1?page=2", Some(&alice), None).await;
        assert_eq!(paged.body["calls"], 5);
        assert_eq!(paged.body["query"], serde_json::json!({ "page": "2" }));
        let undeclared = get(&app, "shared/1?x=1", Some(&alice), None).await;
        assert_eq!(undeclared.text, for_alice.text, "x is not declared");
    }

    /// Distinct spellings of one request (undeclared query parameters, an id
    /// written with leading zeros) are one answer and one cache entry, so a
    /// client cannot make the server compute and hold a board per spelling.
    #[tokio::test(flavor = "multi_thread")]
    async fn distinct_spellings_of_one_request_share_one_entry() {
        let app = TestApp::spawn_with_plugins().await;
        let admin = app
            .create_user_with_role("spell_admin", "securepass", "admin")
            .await;
        let alice = app
            .create_user_with_role("spell_alice", "securepass", "contestant")
            .await;
        let contest = app.create_contest(&admin, "Spelled", true, false).await;
        app.register_for_contest(contest, &alice).await;

        let first = get(&app, "shared/1", Some(&alice), None).await;
        assert_eq!(first.status, 200, "{}", first.text);
        let keys = app.state.shared_reads.keys();
        for n in 0..200 {
            let res = get(&app, &format!("shared/1?_={n}&cb={n}"), Some(&alice), None).await;
            assert_eq!(res.text, first.text);
        }
        assert_eq!(app.state.shared_reads.keys(), keys);

        let canonical = get(
            &app,
            &format!("contests/{contest}/shared"),
            Some(&alice),
            None,
        )
        .await;
        assert_eq!(canonical.status, 200, "{}", canonical.text);
        assert_eq!(canonical.body["contest"]["id"], contest);
        let keys = app.state.shared_reads.keys();
        for padded in [
            format!("0{contest}"),
            format!("000{contest}"),
            format!("+{contest}"),
        ] {
            let res = get(
                &app,
                &format!("contests/{padded}/shared"),
                Some(&alice),
                None,
            )
            .await;
            assert_eq!(res.status, 200, "{padded}: {}", res.text);
            assert_eq!(res.text, canonical.text, "{padded} is contest {contest}");
        }
        assert_eq!(
            canonical.body["path"],
            format!("/contests/{contest}/shared")
        );
        assert_eq!(app.state.shared_reads.keys(), keys);
    }

    /// A shared read behind a contest gate answers each caller as the gate
    /// does before anything is shared: a caller the gate refuses gets the
    /// refusal, never the answer cached for those it lets in. Registered
    /// contestants, staff, and every phase are classes of their own.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_shared_read_behind_a_contest_gate_shares_only_within_the_gate() {
        let app = TestApp::spawn_with_plugins().await;
        let admin = app
            .create_user_with_role("gate_admin", "securepass", "admin")
            .await;
        let alice = app
            .create_user_with_role("gate_alice", "securepass", "contestant")
            .await;
        let bob = app
            .create_user_with_role("gate_bob", "securepass", "contestant")
            .await;
        let carol = app
            .create_user_with_role("gate_carol", "securepass", "contestant")
            .await;
        let contest = app.create_contest(&admin, "Gated", true, false).await;
        let private = app.create_contest(&admin, "Private", false, false).await;
        app.register_for_contest(contest, &alice).await;
        app.register_for_contest(contest, &bob).await;
        let path = format!("contests/{contest}/shared");

        let for_alice = get(&app, &path, Some(&alice), None).await;
        assert_eq!(for_alice.status, 200, "{}", for_alice.text);
        assert_eq!(for_alice.body["contest"]["participant"], true);
        assert_eq!(for_alice.body["contest"]["phase"], "running");
        let for_bob = get(&app, &path, Some(&bob), None).await;
        assert_eq!(for_bob.text, for_alice.text, "registered viewers share");

        let for_carol = get(&app, &path, Some(&carol), None).await;
        assert_eq!(for_carol.status, 403, "{}", for_carol.text);
        assert_eq!(for_carol.body["code"], "CONTEST_NOT_REGISTERED");
        let signed_out = get(&app, &path, None, None).await;
        assert_eq!(signed_out.status, 401, "{}", signed_out.text);
        let hidden = get(
            &app,
            &format!("contests/{private}/shared"),
            Some(&alice),
            None,
        )
        .await;
        assert_eq!(hidden.status, 404, "{}", hidden.text);

        let for_admin = get(&app, &path, Some(&admin), None).await;
        assert_eq!(for_admin.status, 200, "{}", for_admin.text);
        assert_ne!(
            for_admin.body["calls"], for_alice.body["calls"],
            "staff is another class"
        );
        assert_ne!(for_admin.body["viewer"], for_alice.body["viewer"]);

        // Before the start the contest is in another phase: a new answer,
        // never the running one.
        app.db
            .execute_unprepared(&format!(
                "UPDATE contest SET start_time = NOW() + INTERVAL '1 hour' WHERE id = {contest}"
            ))
            .await
            .unwrap();
        let early = get(&app, &path, Some(&alice), None).await;
        assert_eq!(early.status, 200, "{}", early.text);
        assert_eq!(early.body["contest"]["phase"], "upcoming");
        assert_ne!(early.body["calls"], for_alice.body["calls"]);
    }

    /// A refusal is the class's answer: every viewer of the class gets it,
    /// computed once, not a computation per request.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_shared_refusal_is_computed_once_for_the_class() {
        let app = TestApp::spawn_with_plugins().await;
        let alice = app
            .create_user_with_role("refuse_alice", "securepass", "contestant")
            .await;
        let bob = app
            .create_user_with_role("refuse_bob", "securepass", "contestant")
            .await;
        for token in [&alice, &bob, &alice] {
            let refused = get(&app, "shared/1?refuse=1", Some(token), None).await;
            assert_eq!(refused.status, 403, "{}", refused.text);
            assert_eq!(refused.body["code"], "server-plugin.BOARD_HIDDEN");
        }
        let served = get(&app, "shared/1", Some(&alice), None).await;
        assert_eq!(served.body["calls"], 2, "the refusal was computed once");
    }

    /// A client that holds the answer gets a bodiless 304 for it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_client_holding_the_answer_is_told_it_is_unchanged() {
        let app = TestApp::spawn_with_plugins().await;
        let alice = app
            .create_user_with_role("etag_alice", "securepass", "contestant")
            .await;
        let first = get(&app, "shared/1", Some(&alice), None).await;
        let etag = first.headers["etag"].to_str().unwrap().to_owned();
        let again = get(&app, "shared/1", Some(&alice), Some(&etag)).await;
        assert_eq!(again.status, 304);
        assert!(again.text.is_empty());
        assert_eq!(again.headers["etag"].to_str().unwrap(), etag);
        let stale = get(&app, "shared/1", Some(&alice), Some("\"stale\"")).await;
        assert_eq!(stale.status, 200);
        assert_eq!(stale.text, first.text);
    }

    /// A client that accepts gzip gets the answer compressed once, when it
    /// was computed, and it unzips to the answer every other client gets.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_shared_answer_is_sent_gzipped_to_a_client_that_accepts_it() {
        let app = TestApp::spawn_with_plugins().await;
        let alice = app
            .create_user_with_role("gzip_alice", "securepass", "contestant")
            .await;
        let plain = get(&app, "shared/1", Some(&alice), None).await;
        assert!(plain.headers.get("content-encoding").is_none());
        let zipped = app
            .client
            .get(app.url(&routes::plugin_proxy("server-plugin", "shared/1")))
            .header("Authorization", format!("Bearer {alice}"))
            .header("Accept-Encoding", "gzip")
            .send()
            .await
            .unwrap();
        assert_eq!(zipped.headers()["content-encoding"], "gzip");
        assert_eq!(zipped.headers()["vary"], "Accept-Encoding");
        let plain_etag = plain.headers["etag"].to_str().unwrap();
        assert_ne!(
            zipped.headers()["etag"].to_str().unwrap(),
            plain_etag,
            "each encoding has its own entity tag"
        );
        let bytes = zipped.bytes().await.unwrap();
        let mut unzipped = String::new();
        std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&bytes[..]), &mut unzipped)
            .unwrap();
        assert_eq!(unzipped, plain.text);
    }

    /// A handler that answers that its answer depends on who asks is called
    /// again with each caller's own request, and each caller gets their own.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_answer_that_depends_on_the_viewer_is_each_callers_own() {
        let app = TestApp::spawn_with_plugins().await;
        let alice = app
            .create_user_with_role("own_alice", "securepass", "contestant")
            .await;
        let bob = app
            .create_user_with_role("own_bob", "securepass", "contestant")
            .await;
        let for_alice = get(&app, "shared/1?per_viewer=1", Some(&alice), None).await;
        assert_eq!(for_alice.status, 200, "{}", for_alice.text);
        assert_eq!(for_alice.body["auth_user_id"], me(&app, &alice).await);
        assert!(for_alice.headers.get("etag").is_none());
        let for_bob = get(&app, "shared/1?per_viewer=1", Some(&bob), None).await;
        assert_eq!(for_bob.body["auth_user_id"], me(&app, &bob).await);
        // The shared call ran once; each caller's own call ran once.
        assert_eq!(for_bob.body["calls"], 3);
    }
}
