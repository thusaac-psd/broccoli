use crate::common::{TestApp, routes};
use serde_json::json;

mod clarification_creation {
    use super::*;

    #[tokio::test]
    async fn contestant_can_create_a_question() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;

        app.register_for_contest(cid, &user).await;

        let body = json!({
            "content": "Is N <= 1000?",
            "clarification_type": "question",
            "is_public": false
        });

        let res = app
            .post_with_token(&routes::contest_clarifications(cid), &body, &user)
            .await;

        assert_eq!(res.status, 201);
        assert_eq!(res.body["content"], "Is N <= 1000?");
        assert_eq!(res.body["author_name"], "user1");
        assert_eq!(res.body["is_public"], false);
    }

    /// Before the start a contestant may ask about the contest, but not name
    /// a problem: a problem in the contest and one outside it get the same
    /// refusal, so asking reveals nothing about which ids the contest holds.
    #[tokio::test]
    async fn a_question_names_no_problem_before_the_start() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let created = app
            .post_with_token(
                routes::CONTESTS,
                &json!({
                    "title": "Later",
                    "description": "Starts later.",
                    "activate_time": "2020-01-01T00:00:00Z",
                    "start_time": "2098-01-01T00:00:00Z",
                    "end_time": "2099-01-02T00:00:00Z",
                    "is_public": true,
                    "contest_type": "standard",
                }),
                &admin,
            )
            .await;
        assert_eq!(created.status, 201, "{}", created.text);
        let cid = created.id();
        let inside = app.create_problem(&admin, "Inside").await;
        let outside = app.create_problem(&admin, "Outside").await;
        app.add_problem_to_contest(cid, inside, &admin).await;
        app.register_for_contest(cid, &user).await;

        let mut answers = Vec::new();
        for problem_id in [inside, outside] {
            let res = app
                .post_with_token(
                    &routes::contest_clarifications(cid),
                    &json!({
                        "content": "Is N <= 1000?",
                        "clarification_type": "question",
                        "problem_id": problem_id,
                    }),
                    &user,
                )
                .await;
            answers.push((res.status, res.body["code"].clone()));
        }
        assert_eq!(answers[0], answers[1], "{answers:?}");
        assert_eq!(answers[0].0, 400, "{answers:?}");

        let general = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &json!({ "content": "When does it start?", "clarification_type": "question" }),
                &user,
            )
            .await;
        assert_eq!(general.status, 201, "{}", general.text);
    }

    #[tokio::test]
    async fn contestant_cannot_create_announcement_or_dm() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;

        let body_ann = json!({
            "content": "Hack the server",
            "clarification_type": "announcement",
        });
        let res1 = app
            .post_with_token(&routes::contest_clarifications(cid), &body_ann, &user)
            .await;
        assert_eq!(res1.status, 403);

        let body_dm = json!({
            "content": "Psst",
            "clarification_type": "direct_message",
            "recipient_id": 1
        });
        let res2 = app
            .post_with_token(&routes::contest_clarifications(cid), &body_dm, &user)
            .await;
        assert_eq!(res2.status, 403);
    }

    #[tokio::test]
    async fn admin_can_create_announcement() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;

        let body = json!({
            "content": "Contest extended by 10 mins",
            "clarification_type": "announcement"
        });

        let res = app
            .post_with_token(&routes::contest_clarifications(cid), &body, &admin)
            .await;

        assert_eq!(res.status, 201);
        assert_eq!(res.body["is_public"], true);
    }
}

mod clarification_visibility {
    use super::*;

    #[tokio::test]
    async fn enforces_visibility_rules_for_questions_and_dms() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let u1 = app
            .create_user_with_role("u1", "pass1234", "contestant")
            .await;
        let u2 = app
            .create_user_with_role("u2", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;

        app.register_for_contest(cid, &u1).await;
        app.register_for_contest(cid, &u2).await;
        let u2_id = app.get_with_token(routes::ME, &u2).await.id();

        app.post_with_token(
            &routes::contest_clarifications(cid),
            &json!({
                "content": "U1 private question",
                "clarification_type": "question"
            }),
            &u1,
        )
        .await;

        app.post_with_token(
            &routes::contest_clarifications(cid),
            &json!({
                "content": "DM to U2",
                "clarification_type": "direct_message",
                "recipient_id": u2_id
            }),
            &admin,
        )
        .await;

        app.post_with_token(
            &routes::contest_clarifications(cid),
            &json!({
                "content": "Public Announcement",
                "clarification_type": "announcement"
            }),
            &admin,
        )
        .await;

        let res_admin = app
            .get_with_token(&routes::contest_clarifications(cid), &admin)
            .await;
        assert_eq!(res_admin.body["data"].as_array().unwrap().len(), 3);

        let res_u1 = app
            .get_with_token(&routes::contest_clarifications(cid), &u1)
            .await;
        let data_u1 = res_u1.body["data"].as_array().unwrap();
        assert_eq!(data_u1.len(), 2);
        assert!(
            data_u1
                .iter()
                .any(|c| c["content"] == "U1 private question")
        );
        assert!(
            data_u1
                .iter()
                .any(|c| c["content"] == "Public Announcement")
        );
        assert!(!data_u1.iter().any(|c| c["content"] == "DM to U2"));

        let res_u2 = app
            .get_with_token(&routes::contest_clarifications(cid), &u2)
            .await;
        let data_u2 = res_u2.body["data"].as_array().unwrap();
        assert_eq!(data_u2.len(), 2);
        assert!(data_u2.iter().any(|c| c["content"] == "DM to U2"));
        assert!(
            !data_u2
                .iter()
                .any(|c| c["content"] == "U1 private question")
        );
    }

    /// A private reply keeps a private question hidden from other contestants.
    /// Publishing the reply publishes the thread: a reply is only ever shown
    /// under its question, so a public reply under a private question would be
    /// visible to nobody new.
    #[tokio::test]
    async fn publishing_a_reply_publishes_its_question() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let u1 = app
            .create_user_with_role("u1", "pass1234", "contestant")
            .await;
        let u2 = app
            .create_user_with_role("u2", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &u1).await;

        let q_res = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &json!({
                    "content": "Is the input sorted?",
                    "clarification_type": "question"
                }),
                &u1,
            )
            .await;
        let clar_id = q_res.id();

        let rep_res = app
            .post_with_token(
                &routes::contest_clarification_reply(cid, clar_id),
                &json!({
                    "content": "Yes.",
                    "is_public": false
                }),
                &admin,
            )
            .await;
        assert_eq!(rep_res.status, 200);
        let reply_id = rep_res.body["replies"][0]["id"].as_i64().unwrap() as i32;

        let before = app
            .get_with_token(&routes::contest_clarifications(cid), &u2)
            .await;
        assert_eq!(
            before.body["data"].as_array().unwrap().len(),
            0,
            "a private reply must not reveal a private question"
        );

        let toggled = app
            .post_with_token(
                &routes::contest_clarification_reply_public(cid, clar_id, reply_id),
                &json!({ "is_public": true }),
                &admin,
            )
            .await;
        assert_eq!(toggled.status, 200);
        assert_eq!(toggled.body["is_public"], true);
        // A second judge publishing from a stale desk, or a double click,
        // leaves it public rather than flipping it back.
        let again = app
            .post_with_token(
                &routes::contest_clarification_reply_public(cid, clar_id, reply_id),
                &json!({ "is_public": true }),
                &admin,
            )
            .await;
        assert_eq!(again.status, 200, "{}", again.text);
        assert_eq!(again.body["is_public"], true);

        let after = app
            .get_with_token(&routes::contest_clarifications(cid), &u2)
            .await;
        let data = after.body["data"].as_array().unwrap();
        assert_eq!(data.len(), 1, "the published thread is visible to U2");
        assert_eq!(data[0]["content"], "Is the input sorted?");
        assert_eq!(data[0]["is_public"], true);
        assert_eq!(data[0]["replies"][0]["content"], "Yes.");

        // Making the reply private again hides it from U2 but leaves the
        // question public: it may carry other public replies.
        app.post_with_token(
            &routes::contest_clarification_reply_public(cid, clar_id, reply_id),
            &json!({ "is_public": false }),
            &admin,
        )
        .await;
        let reverted = app
            .get_with_token(&routes::contest_clarifications(cid), &u2)
            .await;
        let data = reverted.body["data"].as_array().unwrap();
        assert_eq!(data.len(), 1);
        assert_eq!(data[0]["replies"].as_array().unwrap().len(), 0);
    }
}

mod clarification_asker {
    use super::*;

    /// A question answered for everyone does not say who asked it: other
    /// contestants see the question and the answer, as on DOMjudge, Kattis
    /// and Codeforces, while the asker and the staff still see the name.
    /// The asker stays hidden in every field that names them: the author,
    /// a reply of theirs that staff publish, and their own resolve.
    #[tokio::test]
    async fn a_public_question_does_not_name_its_asker_to_other_contestants() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let asker = app
            .create_user_with_role("asker", "pass1234", "contestant")
            .await;
        let other = app
            .create_user_with_role("other", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &asker).await;
        app.register_for_contest(cid, &other).await;

        let clar_id = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &json!({ "content": "Can n be 0?", "clarification_type": "question" }),
                &asker,
            )
            .await
            .id();
        let follow_up = app
            .post_with_token(
                &routes::contest_clarification_reply(cid, clar_id),
                &json!({ "content": "I mean in problem A.", "is_public": false }),
                &asker,
            )
            .await;
        assert_eq!(follow_up.status, 200, "{}", follow_up.text);
        let follow_up_id = follow_up.body["replies"][0]["id"].as_i64().unwrap() as i32;
        let answer = app
            .post_with_token(
                &routes::contest_clarification_reply(cid, clar_id),
                &json!({ "content": "No, n >= 1.", "is_public": true }),
                &admin,
            )
            .await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        let toggled = app
            .post_with_token(
                &routes::contest_clarification_reply_public(cid, clar_id, follow_up_id),
                &json!({ "is_public": true }),
                &admin,
            )
            .await;
        assert_eq!(toggled.status, 200, "{}", toggled.text);
        let resolved = app
            .post_with_token(
                &routes::contest_clarification_resolve(cid, clar_id),
                &json!({ "resolved": true }),
                &asker,
            )
            .await;
        assert_eq!(resolved.status, 200, "{}", resolved.text);

        let seen_by = |token: String| {
            let app = &app;
            async move {
                let res = app
                    .get_with_token(&routes::contest_clarifications(cid), &token)
                    .await;
                assert_eq!(res.status, 200, "{}", res.text);
                res.body["data"][0].clone()
            }
        };

        let thread = seen_by(other.clone()).await;
        assert_eq!(thread["content"], "Can n be 0?");
        assert!(thread["author_id"].is_null(), "{thread}");
        assert!(thread["author_name"].is_null(), "{thread}");
        assert!(thread["resolved_by"].is_null(), "{thread}");
        assert!(thread["resolved_by_name"].is_null(), "{thread}");
        assert_eq!(thread["resolved"], true);
        let replies = thread["replies"].as_array().unwrap();
        assert_eq!(replies.len(), 2, "{thread}");
        assert!(replies[0]["author_id"].is_null(), "{thread}");
        assert!(replies[0]["author_name"].is_null(), "{thread}");
        assert_eq!(replies[1]["author_name"], "admin1");

        for token in [asker.clone(), admin.clone()] {
            let thread = seen_by(token).await;
            assert_eq!(thread["author_name"], "asker", "{thread}");
            assert_eq!(thread["resolved_by_name"], "asker", "{thread}");
            assert_eq!(thread["replies"][0]["author_name"], "asker", "{thread}");
        }
    }
}

mod clarification_actions {
    use super::*;

    #[tokio::test]
    async fn author_can_resolve_and_reopen_thread() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let u1 = app
            .create_user_with_role("u1", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &u1).await;

        let q_res = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &json!({
                    "content": "Help?",
                    "clarification_type": "question"
                }),
                &u1,
            )
            .await;
        let clar_id = q_res.id();

        let res = app
            .post_with_token(
                &routes::contest_clarification_resolve(cid, clar_id),
                &json!({"resolved": true}),
                &u1,
            )
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["resolved"], true);
        assert_eq!(res.body["resolved_by_name"], "u1");

        let res = app
            .post_with_token(
                &routes::contest_clarification_resolve(cid, clar_id),
                &json!({"resolved": false}),
                &u1,
            )
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["resolved"], false);
        assert_eq!(res.body["resolved_by_name"], json!(null));
    }

    #[tokio::test]
    async fn a_contestants_reply_opens_a_resolved_thread_again() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let u1 = app
            .create_user_with_role("u1", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &u1).await;
        let u1_id = app.get_with_token(routes::ME, &u1).await.id();
        let question = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &json!({"content": "Help?", "clarification_type": "question"}),
                &u1,
            )
            .await
            .id();
        let message = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &json!({
                    "content": "Is your machine OK?",
                    "clarification_type": "direct_message",
                    "recipient_id": u1_id
                }),
                &admin,
            )
            .await
            .id();
        for thread in [question, message] {
            let reply = async |token: &str, content: &str, resolve: bool| {
                let res = app
                    .post_with_token(
                        &routes::contest_clarification_reply(cid, thread),
                        &json!({"content": content, "is_public": false, "resolve": resolve}),
                        token,
                    )
                    .await;
                assert_eq!(res.status, 200, "{}", res.text);
                res.body["resolved"].clone()
            };
            assert_eq!(reply(&admin, "Yes.", true).await, true);
            assert_eq!(reply(&admin, "One more thing.", false).await, true);
            assert_eq!(reply(&u1, "And this?", false).await, false);
        }
    }

    #[tokio::test]
    async fn a_published_message_does_not_name_its_recipient_to_other_contestants() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let u1 = app
            .create_user_with_role("u1", "pass1234", "contestant")
            .await;
        let u2 = app
            .create_user_with_role("u2", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &u1).await;
        app.register_for_contest(cid, &u2).await;
        let u1_id = app.get_with_token(routes::ME, &u1).await.id();
        let message = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &json!({
                    "content": "Use the other printer.",
                    "clarification_type": "direct_message",
                    "recipient_id": u1_id
                }),
                &admin,
            )
            .await
            .id();
        let res = app
            .post_with_token(
                &routes::contest_clarification_reply(cid, message),
                &json!({"content": "Everyone should.", "is_public": true}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);

        let shown = async |token: &str| {
            app.get_with_token(&routes::contest_clarifications(cid), token)
                .await
                .body["data"][0]
                .clone()
        };
        let other = shown(&u2).await;
        assert_eq!(other["id"], message);
        assert_eq!(other["recipient_id"], json!(null));
        assert_eq!(other["recipient_name"], json!(null));
        assert_eq!(other["recipient_display_name"], json!(null));
        assert_eq!(shown(&u1).await["recipient_id"], u1_id);
        assert_eq!(shown(&admin).await["recipient_name"], "u1");
    }

    #[tokio::test]
    async fn non_author_cannot_reply_or_resolve() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let u1 = app
            .create_user_with_role("u1", "pass1234", "contestant")
            .await;
        let u2 = app
            .create_user_with_role("u2", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &u1).await;

        let q_res = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &json!({
                    "content": "Help?",
                    "clarification_type": "question"
                }),
                &u1,
            )
            .await;
        let clar_id = q_res.id();

        let rep_res = app
            .post_with_token(
                &routes::contest_clarification_reply(cid, clar_id),
                &json!({
                    "content": "I know!",
                    "is_public": false
                }),
                &u2,
            )
            .await;
        assert_eq!(rep_res.status, 403);

        let res_res = app
            .post_with_token(
                &routes::contest_clarification_resolve(cid, clar_id),
                &json!({"resolved": true}),
                &u2,
            )
            .await;
        assert_eq!(res_res.status, 403);
    }

    /// A stranger to a *private* contest (never registered, no `contest:manage`)
    /// must get an identical 404 for `reply`/`resolve` whether the target
    /// clarification id exists or not. `reply_clarification`/
    /// `resolve_clarification` check contest reachability before fetching the
    /// row; fetching first would let an existing id fall through to the
    /// admin/author/recipient check and return 403 PermissionDenied while a
    /// missing id returns 404 NotFound - letting the stranger confirm a
    /// clarification exists in a contest they cannot otherwise reach at all.
    #[tokio::test]
    async fn stranger_to_private_contest_cannot_distinguish_existing_from_missing_clarification() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let u1 = app
            .create_user_with_role("u1", "pass1234", "contestant")
            .await;
        let stranger = app
            .create_user_with_role("stranger1", "pass1234", "contestant")
            .await;
        // Private contest: `is_public: false`. `stranger` is never registered
        // and has no `contest:manage` permission, so `check_contest_access_decision`/
        // the kernel's `Resource::Contest` decision denies them outright.
        // `register_for_contest` is self-service and only works on public
        // contests, so `u1` is enrolled via the admin `add_participant`
        // endpoint instead.
        let cid = app.create_contest(&admin, "Private C1", false, false).await;
        let u1_id = app.get_with_token(routes::ME, &u1).await.id();
        let add_res = app
            .post_with_token(
                &routes::contest_participants(cid),
                &json!({ "user_id": u1_id }),
                &admin,
            )
            .await;
        assert_eq!(add_res.status, 201);

        // admin can create in a private contest without being a registered
        // participant (`contest:manage` bypasses the reachability gate).
        let q_res = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &json!({
                    "content": "Existing question",
                    "clarification_type": "question"
                }),
                &admin,
            )
            .await;
        assert_eq!(q_res.status, 201);
        let existing_clar_id = q_res.id();
        let missing_clar_id = existing_clar_id + 999_000;

        for clar_id in [existing_clar_id, missing_clar_id] {
            let reply_res = app
                .post_with_token(
                    &routes::contest_clarification_reply(cid, clar_id),
                    &json!({
                        "content": "Trying to peek",
                        "is_public": false
                    }),
                    &stranger,
                )
                .await;
            assert_eq!(
                reply_res.status, 404,
                "reply: clarification_id={clar_id} must be indistinguishable from a missing one"
            );
            assert_eq!(reply_res.body["code"], "NOT_FOUND");

            let resolve_res = app
                .post_with_token(
                    &routes::contest_clarification_resolve(cid, clar_id),
                    &json!({"resolved": true}),
                    &stranger,
                )
                .await;
            assert_eq!(
                resolve_res.status, 404,
                "resolve: clarification_id={clar_id} must be indistinguishable from a missing one"
            );
            assert_eq!(resolve_res.body["code"], "NOT_FOUND");
        }
    }
}

mod clarification_reply_publishing {
    use super::*;

    /// An admin replying with `is_public: true` publishes the reply in one call -
    /// no separate toggle-public round-trip.
    #[tokio::test]
    async fn admin_reply_publishes_without_a_separate_toggle() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let u1 = app
            .create_user_with_role("u1", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &u1).await;

        let q_res = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &json!({
                    "content": "Time limit?",
                    "clarification_type": "question"
                }),
                &u1,
            )
            .await;
        let clar_id = q_res.id();

        let rep_res = app
            .post_with_token(
                &routes::contest_clarification_reply(cid, clar_id),
                &json!({
                    "content": "2 seconds.",
                    "is_public": true
                }),
                &admin,
            )
            .await;
        assert_eq!(rep_res.status, 200);
        assert_eq!(
            rep_res.body["replies"][0]["is_public"], true,
            "admin reply with is_public:true must be public at reply time"
        );
        assert_eq!(
            rep_res.body["is_public"], true,
            "a public reply publishes its question"
        );

        let u2 = app
            .create_user_with_role("u2", "pass1234", "contestant")
            .await;
        app.register_for_contest(cid, &u2).await;
        let seen = app
            .get_with_token(&routes::contest_clarifications(cid), &u2)
            .await;
        let data = seen.body["data"].as_array().unwrap();
        assert_eq!(data.len(), 1, "every participant sees the published thread");
        assert_eq!(data[0]["replies"][0]["content"], "2 seconds.");
    }

    /// A non-admin (here the question's own author) may reply, but their
    /// `is_public: true` is forced false - only admins can broadcast a reply to
    /// every participant, the same gate the create path and toggle enforce.
    #[tokio::test]
    async fn non_admin_reply_cannot_publish() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let u1 = app
            .create_user_with_role("u1", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &u1).await;

        let q_res = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &json!({
                    "content": "Can I get a hint?",
                    "clarification_type": "question"
                }),
                &u1,
            )
            .await;
        let clar_id = q_res.id();

        let rep_res = app
            .post_with_token(
                &routes::contest_clarification_reply(cid, clar_id),
                &json!({
                    "content": "Publishing this to everyone!",
                    "is_public": true
                }),
                &u1,
            )
            .await;
        assert_eq!(rep_res.status, 200);
        assert_eq!(
            rep_res.body["replies"][0]["is_public"], false,
            "a non-admin's reply is_public:true must be forced private"
        );
    }
}

mod clarification_admission {
    use super::*;

    async fn user_id(app: &TestApp, token: &str) -> i32 {
        app.get_with_token(routes::ME, token).await.id()
    }

    fn question(content: &str) -> serde_json::Value {
        json!({ "content": content, "clarification_type": "question" })
    }

    /// Seeing a public contest is not enough to write into its
    /// clarification channel: a question comes from a participant.
    #[tokio::test]
    async fn a_stranger_to_a_public_contest_cannot_ask() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let stranger = app
            .create_user_with_role("stranger", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;

        let res = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &question("Hello?"),
                &stranger,
            )
            .await;
        assert_eq!(res.status, 403, "{}", res.text);
        assert_eq!(res.body["code"], "CONTEST_NOT_REGISTERED");
    }

    #[tokio::test]
    async fn a_participant_asks_at_most_ten_questions_a_minute() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &user).await;

        for i in 0..10 {
            let res = app
                .post_with_token(
                    &routes::contest_clarifications(cid),
                    &question(&format!("Question {i}")),
                    &user,
                )
                .await;
            assert_eq!(res.status, 201, "question {i}: {}", res.text);
        }
        let res = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &question("One more"),
                &user,
            )
            .await;
        assert_eq!(res.status, 429, "{}", res.text);
        assert_eq!(res.body["code"], "RATE_LIMITED");
    }

    /// Replies on a participant's own thread share the per-user window with
    /// their questions; staff replies are not counted.
    #[tokio::test]
    async fn a_participants_replies_share_the_question_quota() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &user).await;

        let clar_id = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &question("Question"),
                &user,
            )
            .await
            .id();
        let reply = json!({ "content": "More detail", "is_public": false });
        for i in 0..9 {
            let res = app
                .post_with_token(
                    &routes::contest_clarification_reply(cid, clar_id),
                    &reply,
                    &user,
                )
                .await;
            assert_eq!(res.status, 200, "reply {i}: {}", res.text);
        }
        let res = app
            .post_with_token(
                &routes::contest_clarification_reply(cid, clar_id),
                &reply,
                &user,
            )
            .await;
        assert_eq!(res.status, 429, "{}", res.text);
        assert_eq!(res.body["code"], "RATE_LIMITED");

        for i in 0..11 {
            let res = app
                .post_with_token(
                    &routes::contest_clarification_reply(cid, clar_id),
                    &reply,
                    &admin,
                )
                .await;
            assert_eq!(res.status, 200, "staff reply {i}: {}", res.text);
        }
    }

    /// A direct message goes to an active participant of the contest, never
    /// to a deleted account or a user outside it.
    #[tokio::test]
    async fn a_direct_message_names_an_active_participant() {
        use sea_orm::ConnectionTrait;
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let participant = app
            .create_user_with_role("participant", "pass1234", "contestant")
            .await;
        let outsider = app
            .create_user_with_role("outsider", "pass1234", "contestant")
            .await;
        let deleted = app
            .create_user_with_role("deleted", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &participant).await;
        app.register_for_contest(cid, &deleted).await;
        let deleted_id = user_id(&app, &deleted).await;
        app.db
            .execute_unprepared(&format!(
                "UPDATE \"user\" SET deleted_at = NOW() WHERE id = {deleted_id}"
            ))
            .await
            .unwrap();

        let dm = |recipient_id: i32| {
            json!({
                "content": "A note for you",
                "clarification_type": "direct_message",
                "recipient_id": recipient_id,
            })
        };
        for recipient in [user_id(&app, &outsider).await, deleted_id] {
            let res = app
                .post_with_token(&routes::contest_clarifications(cid), &dm(recipient), &admin)
                .await;
            assert_eq!(res.status, 404, "recipient {recipient}: {}", res.text);
            assert_eq!(res.body["code"], "NOT_FOUND");
        }
        let res = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &dm(user_id(&app, &participant).await),
                &admin,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
        assert_eq!(res.body["recipient_name"], "participant");
    }
}

mod clarification_write_results {
    use super::*;

    async fn seed_kv(app: &TestApp, key: &str, value: &str) {
        let route = routes::plugin_proxy("server-plugin", &format!("kv/{key}"));
        let res = app
            .post_without_token(&route, &json!({ "value": value }))
            .await;
        assert_eq!(res.status, 200, "seeding KV `{key}` failed: {}", res.text);
    }

    /// What a write returns is the clarification as the kernel shows it to
    /// the caller: a plugin's field mask on it holds on the reply and resolve
    /// results exactly as on the list.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_plugin_field_mask_holds_on_every_write_result() {
        let app = TestApp::spawn_with_plugins().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let user = app
            .create_user_with_role("user1", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &user).await;
        let res = app
            .post_with_token(
                &routes::contest_clarifications(cid),
                &json!({ "content": "Is N <= 1000?", "clarification_type": "question" }),
                &user,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
        let clar_id = res.id();

        seed_kv(
            &app,
            "redact_resource_keys",
            &format!("clarification:{clar_id}"),
        )
        .await;
        seed_kv(&app, "redact_resource_fields", "replies").await;

        let listed = app
            .get_with_token(&routes::contest_clarifications(cid), &user)
            .await;
        assert_eq!(listed.status, 200, "{}", listed.text);
        assert_eq!(listed.body["data"][0]["content"], "Is N <= 1000?");

        let replied = app
            .post_with_token(
                &routes::contest_clarification_reply(cid, clar_id),
                &json!({ "content": "More detail", "is_public": false }),
                &user,
            )
            .await;
        assert_eq!(replied.status, 200, "{}", replied.text);
        assert_eq!(replied.body["id"], clar_id);
        assert_eq!(
            replied.body["replies"],
            serde_json::json!([]),
            "{}",
            replied.text
        );

        let resolved = app
            .post_with_token(
                &routes::contest_clarification_resolve(cid, clar_id),
                &json!({ "resolved": true }),
                &user,
            )
            .await;
        assert_eq!(resolved.status, 200, "{}", resolved.text);
        assert_eq!(resolved.body["resolved"], true);
        assert_eq!(
            resolved.body["replies"],
            serde_json::json!([]),
            "{}",
            resolved.text
        );
    }
}

mod clarification_revalidation {
    use super::*;
    use test_support::TestResponse;

    /// The list `token` reads, revalidating the answer tagged `etag` if given.
    async fn list(app: &TestApp, cid: i32, token: &str, etag: Option<&str>) -> TestResponse {
        let mut request = app
            .client
            .get(app.url(&routes::contest_clarifications(cid)))
            .header("Authorization", format!("Bearer {token}"));
        if let Some(etag) = etag {
            request = request.header("If-None-Match", etag);
        }
        TestResponse::from_response(request.send().await.unwrap()).await
    }

    fn etag(res: &TestResponse) -> String {
        res.headers
            .get("etag")
            .expect("the list is tagged")
            .to_str()
            .unwrap()
            .to_string()
    }

    /// The tag of the list `token` reads now, which must differ from
    /// `before`: the answer tagged `before` is no longer the list.
    async fn changed(app: &TestApp, cid: i32, token: &str, before: &str, what: &str) -> String {
        let res = list(app, cid, token, Some(before)).await;
        assert_eq!(res.status, 200, "{what} changes the list: {}", res.text);
        let after = etag(&res);
        assert_ne!(after, before, "{what} changes the tag");
        after
    }

    async fn post(app: &TestApp, path: &str, body: serde_json::Value, token: &str) -> i32 {
        let res = app.post_with_token(path, &body, token).await;
        assert!(res.status < 300, "{path}: {}", res.text);
        res.body["id"].as_i64().map_or(0, |id| id as i32)
    }

    /// A list that has not changed since the answer a viewer holds is
    /// answered 304 without a body, under the same tag, so a poll of an
    /// unchanged list sends nothing. Every answer must be revalidated before
    /// it is reused, and only by the viewer's own browser.
    #[tokio::test]
    async fn an_unchanged_list_is_answered_not_modified_without_a_body() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let u1 = app
            .create_user_with_role("u1", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &u1).await;
        post(
            &app,
            &routes::contest_clarifications(cid),
            json!({ "content": "Welcome", "clarification_type": "announcement" }),
            &admin,
        )
        .await;

        let first = list(&app, cid, &u1, None).await;
        assert_eq!(first.status, 200, "{}", first.text);
        assert_eq!(first.body["data"].as_array().unwrap().len(), 1);
        assert_eq!(
            first.headers.get("cache-control").unwrap(),
            "private, no-cache"
        );
        let tag = etag(&first);
        assert!(
            tag.starts_with("W/\""),
            "the gzip and plain bodies share a weak tag: {tag}"
        );

        let again = list(&app, cid, &u1, Some(&tag)).await;
        assert_eq!(again.status, 304, "{}", again.text);
        assert!(again.text.is_empty(), "a 304 carries no body");
        assert_eq!(etag(&again), tag);

        let stale = list(&app, cid, &u1, Some("\"another\"")).await;
        assert_eq!(stale.status, 200);
        assert_eq!(stale.body, first.body);
        assert_eq!(etag(&stale), tag);
    }

    /// Every write that changes what a viewer is shown changes the viewer's
    /// tag: a question, an answer, a reply made public, a thread resolved,
    /// another's thread published, and a renamed author.
    #[tokio::test]
    async fn every_change_its_viewer_is_shown_changes_the_tag() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let u1 = app
            .create_user_with_role("u1", "pass1234", "contestant")
            .await;
        let u2 = app
            .create_user_with_role("u2", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &u1).await;
        app.register_for_contest(cid, &u2).await;
        let clarifications = routes::contest_clarifications(cid);
        post(
            &app,
            &clarifications,
            json!({ "content": "Welcome", "clarification_type": "announcement" }),
            &admin,
        )
        .await;
        let tag = etag(&list(&app, cid, &u1, None).await);

        let asked = post(
            &app,
            &clarifications,
            json!({ "content": "Is N <= 1000?", "clarification_type": "question" }),
            &u1,
        )
        .await;
        let tag = changed(&app, cid, &u1, &tag, "a question of its own").await;

        let answer = app
            .post_with_token(
                &routes::contest_clarification_reply(cid, asked),
                &json!({ "content": "Read the statement.", "is_public": false }),
                &admin,
            )
            .await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        let reply = answer.body["replies"][0]["id"].as_i64().unwrap() as i32;
        let tag = changed(&app, cid, &u1, &tag, "a private answer to it").await;

        post(
            &app,
            &routes::contest_clarification_reply_public(cid, asked, reply),
            json!({ "is_public": true }),
            &admin,
        )
        .await;
        let tag = changed(&app, cid, &u1, &tag, "the answer made public").await;

        post(
            &app,
            &routes::contest_clarification_resolve(cid, asked),
            json!({ "resolved": true }),
            &u1,
        )
        .await;
        let tag = changed(&app, cid, &u1, &tag, "the thread resolved").await;

        let theirs = post(
            &app,
            &clarifications,
            json!({ "content": "Is the graph connected?", "clarification_type": "question" }),
            &u2,
        )
        .await;
        app.post_with_token(
            &routes::contest_clarification_reply(cid, theirs),
            &json!({ "content": "Yes.", "is_public": true }),
            &admin,
        )
        .await;
        let tag = changed(&app, cid, &u1, &tag, "another's thread published").await;

        let admin_id = app.get_with_token(routes::ME, &admin).await.id();
        let renamed = app
            .patch_with_token(
                &routes::user(admin_id),
                &json!({ "username": "judge" }),
                &admin,
            )
            .await;
        assert_eq!(renamed.status, 200, "{}", renamed.text);
        changed(&app, cid, &u1, &tag, "an author renamed").await;
    }

    /// What a viewer is not shown does not change its tag: another
    /// contestant's private question and its private answer leave the
    /// viewer's list as it was, while the staff, who see every thread, are
    /// shown a new list.
    #[tokio::test]
    async fn a_change_its_viewer_is_not_shown_keeps_the_tag() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let u1 = app
            .create_user_with_role("u1", "pass1234", "contestant")
            .await;
        let u2 = app
            .create_user_with_role("u2", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &u1).await;
        app.register_for_contest(cid, &u2).await;
        let clarifications = routes::contest_clarifications(cid);
        post(
            &app,
            &clarifications,
            json!({ "content": "Welcome", "clarification_type": "announcement" }),
            &admin,
        )
        .await;
        let viewer = etag(&list(&app, cid, &u1, None).await);
        let staff = etag(&list(&app, cid, &admin, None).await);

        let theirs = post(
            &app,
            &clarifications,
            json!({ "content": "May I use C++20?", "clarification_type": "question" }),
            &u2,
        )
        .await;
        app.post_with_token(
            &routes::contest_clarification_reply(cid, theirs),
            &json!({ "content": "Yes.", "is_public": false }),
            &admin,
        )
        .await;

        let unchanged = list(&app, cid, &u1, Some(&viewer)).await;
        assert_eq!(unchanged.status, 304, "{}", unchanged.text);
        changed(&app, cid, &admin, &staff, "a private thread, to the staff").await;
    }

    /// Two viewers shown the same threads hold different tags: a tag answers
    /// for one viewer's list only, so one viewer's tag never revalidates
    /// another's.
    #[tokio::test]
    async fn a_tag_is_its_viewers_own() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let u1 = app
            .create_user_with_role("u1", "pass1234", "contestant")
            .await;
        let u2 = app
            .create_user_with_role("u2", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &u1).await;
        app.register_for_contest(cid, &u2).await;
        post(
            &app,
            &routes::contest_clarifications(cid),
            json!({ "content": "Welcome", "clarification_type": "announcement" }),
            &admin,
        )
        .await;

        let first = list(&app, cid, &u1, None).await;
        let second = list(&app, cid, &u2, Some(&etag(&first))).await;
        assert_eq!(second.status, 200, "{}", second.text);
        assert_eq!(second.body, first.body);
        assert_ne!(etag(&second), etag(&first));
    }

    /// The replies `token` is shown under thread `id`, by content.
    async fn replies_shown(app: &TestApp, cid: i32, token: &str, id: i32) -> Vec<String> {
        let res = list(app, cid, token, None).await;
        assert_eq!(res.status, 200, "{}", res.text);
        res.body["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|thread| thread["id"] == id)
            .map(|thread| {
                thread["replies"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|reply| reply["content"].as_str().unwrap().to_string())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A thread every viewer is shown never shows one viewer another's
    /// private answer: the answer to the asker alone stays the asker's, how
    /// many viewers read the thread before and after it, and an answer made
    /// private again is gone from every other viewer's next read.
    #[tokio::test]
    async fn a_public_thread_never_shows_another_viewer_a_private_answer() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let u1 = app
            .create_user_with_role("u1", "pass1234", "contestant")
            .await;
        let u2 = app
            .create_user_with_role("u2", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &u1).await;
        app.register_for_contest(cid, &u2).await;
        let asked = post(
            &app,
            &routes::contest_clarifications(cid),
            json!({ "content": "Is N <= 1000?", "clarification_type": "question" }),
            &u1,
        )
        .await;
        let public = app
            .post_with_token(
                &routes::contest_clarification_reply(cid, asked),
                &json!({ "content": "Yes, for everyone.", "is_public": true }),
                &admin,
            )
            .await;
        assert_eq!(public.status, 200, "{}", public.text);
        let public_reply = public.body["replies"][0]["id"].as_i64().unwrap() as i32;
        assert_eq!(
            replies_shown(&app, cid, &u2, asked).await,
            ["Yes, for everyone."]
        );

        post(
            &app,
            &routes::contest_clarification_reply(cid, asked),
            json!({ "content": "And only for you: 1 <= N.", "is_public": false }),
            &admin,
        )
        .await;
        for _ in 0..3 {
            assert_eq!(
                replies_shown(&app, cid, &u1, asked).await,
                ["Yes, for everyone.", "And only for you: 1 <= N."],
                "the asker reads every answer to its question"
            );
            assert_eq!(
                replies_shown(&app, cid, &u2, asked).await,
                ["Yes, for everyone."],
                "another viewer reads the public answer only"
            );
        }

        post(
            &app,
            &routes::contest_clarification_reply_public(cid, asked, public_reply),
            json!({ "is_public": false }),
            &admin,
        )
        .await;
        assert_eq!(
            replies_shown(&app, cid, &u2, asked).await,
            Vec::<String>::new(),
            "an answer made private again is gone from another viewer's next read"
        );
        assert_eq!(
            replies_shown(&app, cid, &u1, asked).await,
            ["Yes, for everyone.", "And only for you: 1 <= N."]
        );
    }

    /// The public threads are rendered once for every contestant, whoever
    /// lists first. When the asker lists first and warms the shared copy,
    /// another contestant is still never told who asked: not as the author,
    /// not as who resolved it, not as the author of the asker's reply staff
    /// published.
    #[tokio::test]
    async fn the_asker_warming_the_shared_threads_never_names_them_to_another() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let u1 = app
            .create_user_with_role("u1", "pass1234", "contestant")
            .await;
        let u2 = app
            .create_user_with_role("u2", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &u1).await;
        app.register_for_contest(cid, &u2).await;
        let asked = post(
            &app,
            &routes::contest_clarifications(cid),
            json!({ "content": "Can N be 0?", "clarification_type": "question" }),
            &u1,
        )
        .await;
        let follow_up = app
            .post_with_token(
                &routes::contest_clarification_reply(cid, asked),
                &json!({ "content": "In problem A.", "is_public": false }),
                &u1,
            )
            .await;
        assert_eq!(follow_up.status, 200, "{}", follow_up.text);
        let follow_up = follow_up.body["replies"][0]["id"].as_i64().unwrap() as i32;
        post(
            &app,
            &routes::contest_clarification_reply(cid, asked),
            json!({ "content": "No, N >= 1.", "is_public": true }),
            &admin,
        )
        .await;
        post(
            &app,
            &routes::contest_clarification_reply_public(cid, asked, follow_up),
            json!({ "is_public": true }),
            &admin,
        )
        .await;
        post(
            &app,
            &routes::contest_clarification_resolve(cid, asked),
            json!({ "resolved": true }),
            &u1,
        )
        .await;

        let thread_of = |res: TestResponse| {
            assert_eq!(res.status, 200, "{}", res.text);
            res.body["data"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["id"] == asked)
                .cloned()
                .expect("the public thread is listed")
        };
        let mine = thread_of(list(&app, cid, &u1, None).await);
        assert_eq!(mine["author_name"], "u1", "{mine}");
        assert_eq!(mine["resolved_by_name"], "u1", "{mine}");

        let theirs = thread_of(list(&app, cid, &u2, None).await);
        for field in [
            "author_id",
            "author_name",
            "author_display_name",
            "resolved_by",
            "resolved_by_name",
        ] {
            assert!(theirs[field].is_null(), "{field}: {theirs}");
        }
        assert_eq!(theirs["resolved"], true);
        let replies = theirs["replies"].as_array().unwrap();
        assert_eq!(replies.len(), 2, "{theirs}");
        assert!(replies[0]["author_id"].is_null(), "{theirs}");
        assert!(replies[0]["author_name"].is_null(), "{theirs}");
        assert!(replies[0]["author_display_name"].is_null(), "{theirs}");
        assert_eq!(replies[1]["author_name"], "admin1");
    }

    /// The judge desk's writes forget the shared public threads at once, as
    /// every other write does: one answer to many questions publishing one,
    /// a claim, and a judge's reply that resolves the thread each show on
    /// another contestant's next read.
    #[tokio::test]
    async fn the_desk_writes_forget_the_shared_threads() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let u1 = app
            .create_user_with_role("u1", "pass1234", "contestant")
            .await;
        let u2 = app
            .create_user_with_role("u2", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        app.register_for_contest(cid, &u1).await;
        app.register_for_contest(cid, &u2).await;
        let asked = post(
            &app,
            &routes::contest_clarifications(cid),
            json!({ "content": "Can N be 0?", "clarification_type": "question" }),
            &u1,
        )
        .await;
        let first = list(&app, cid, &u2, None).await;
        assert_eq!(first.body["data"], json!([]), "{}", first.text);
        let tag = etag(&first);

        let answered = app
            .post_with_token(
                &routes::contest_clarifications_answer(cid),
                &json!({
                    "clarification_ids": [asked],
                    "content": "No, N >= 1.",
                    "publish": true,
                    "resolve": false,
                }),
                &admin,
            )
            .await;
        assert_eq!(answered.status, 200, "{}", answered.text);
        let tag = changed(&app, cid, &u2, &tag, "an answer to many published").await;

        post(
            &app,
            &routes::contest_clarification_claim(cid, asked),
            json!({ "claimed": true }),
            &admin,
        )
        .await;
        let res = list(&app, cid, &u2, Some(&tag)).await;
        assert_eq!(res.status, 200, "a claim changes the list: {}", res.text);
        let thread = &res.body["data"][0];
        assert_eq!(thread["id"], asked);
        assert!(thread["claimed_by"].is_null(), "{thread}");
        assert!(thread["claimed_by_name"].is_null(), "{thread}");
        let tag = etag(&res);

        post(
            &app,
            &routes::contest_clarification_reply(cid, asked),
            json!({ "content": "Closing this.", "is_public": false, "resolve": true }),
            &admin,
        )
        .await;
        let res = list(&app, cid, &u2, Some(&tag)).await;
        assert_eq!(
            res.status, 200,
            "a resolving reply changes the list: {}",
            res.text
        );
        assert_eq!(res.body["data"][0]["resolved"], true, "{}", res.text);
    }
}

/// What a judge needs to work through the queue: questions tagged with a
/// problem, claims, one answer to many questions and shared canned replies.
mod clarification_desk {
    use super::*;

    struct Desk {
        app: TestApp,
        admin: String,
        cid: i32,
        users: Vec<String>,
    }

    async fn desk(contestants: usize) -> Desk {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin1", "pass1234", "admin")
            .await;
        let cid = app.create_contest(&admin, "C1", true, false).await;
        let mut users = Vec::new();
        for i in 0..contestants {
            let user = app
                .create_user_with_role(&format!("u{i}"), "pass1234", "contestant")
                .await;
            app.register_for_contest(cid, &user).await;
            users.push(user);
        }
        Desk {
            app,
            admin,
            cid,
            users,
        }
    }

    async fn ask(d: &Desk, user: usize, content: &str) -> i32 {
        let res = d
            .app
            .post_with_token(
                &routes::contest_clarifications(d.cid),
                &json!({ "content": content, "clarification_type": "question" }),
                &d.users[user],
            )
            .await;
        assert_eq!(res.status, 201, "{:?}", res.body);
        res.id()
    }

    async fn list(d: &Desk, token: &str) -> Vec<serde_json::Value> {
        let res = d
            .app
            .get_with_token(&routes::contest_clarifications(d.cid), token)
            .await;
        assert_eq!(res.status, 200);
        res.body["data"].as_array().cloned().unwrap_or_default()
    }

    fn find(rows: &[serde_json::Value], id: i32) -> Option<&serde_json::Value> {
        rows.iter().find(|r| r["id"] == id)
    }

    #[tokio::test]
    async fn a_question_names_a_problem_of_its_own_contest_only() {
        let d = desk(1).await;
        let pid = d.app.create_problem(&d.admin, "P1").await;
        d.app.add_problem_to_contest(d.cid, pid, &d.admin).await;
        let elsewhere = d.app.create_problem(&d.admin, "P2").await;

        let res = d
            .app
            .post_with_token(
                &routes::contest_clarifications(d.cid),
                &json!({ "content": "Is N >= 1?", "clarification_type": "question", "problem_id": pid }),
                &d.users[0],
            )
            .await;
        assert_eq!(res.status, 201);
        assert_eq!(res.body["problem_id"], pid);

        let res = d
            .app
            .post_with_token(
                &routes::contest_clarifications(d.cid),
                &json!({ "content": "And here?", "clarification_type": "question", "problem_id": elsewhere }),
                &d.users[0],
            )
            .await;
        assert_eq!(res.status, 404);

        let general = ask(&d, 0, "When does it end?").await;
        let rows = list(&d, &d.users[0]).await;
        assert_eq!(find(&rows, general).unwrap()["problem_id"], json!(null));
    }

    #[tokio::test]
    async fn one_answer_goes_to_many_questions_and_is_published_once() {
        let d = desk(3).await;
        let first = ask(&d, 0, "Can N be 0?").await;
        let second = ask(&d, 1, "Is N ever zero?").await;

        let res = d
            .app
            .post_with_token(
                &routes::contest_clarifications_answer(d.cid),
                &json!({
                    "clarification_ids": [second, first],
                    "content": "No, N >= 1.",
                    "publish": true,
                    "resolve": true,
                }),
                &d.admin,
            )
            .await;
        assert_eq!(res.status, 200, "{:?}", res.body);
        let data = res.body["data"].as_array().unwrap();
        assert_eq!(data.len(), 2);
        assert_eq!(data[0]["id"], first, "earliest first");
        assert_eq!(data[0]["is_public"], true);
        assert_eq!(data[0]["replies"][0]["is_public"], true);
        assert_eq!(data[1]["is_public"], false);
        assert_eq!(data[1]["replies"][0]["is_public"], false);
        assert!(data.iter().all(|r| r["resolved"] == true));
        assert!(
            data.iter()
                .all(|r| r["replies"][0]["content"] == "No, N >= 1.")
        );

        // A bystander reads the answer once, under the earliest question.
        let rows = list(&d, &d.users[2]).await;
        assert!(find(&rows, first).is_some());
        assert!(find(&rows, second).is_none());
        // The second asker reads it under their own question as well.
        let rows = list(&d, &d.users[1]).await;
        assert_eq!(
            find(&rows, second).unwrap()["replies"][0]["content"],
            "No, N >= 1."
        );
    }

    /// A question the desk publishes keeps its asker anonymous to every
    /// other contestant, whichever desk path wrote to it: a problem tag on
    /// create, a claim, one answer to many questions and the asker's reply
    /// that resolves it. The other asker in the batch sees only their own name.
    #[tokio::test]
    async fn the_desk_paths_keep_a_published_asker_anonymous() {
        let d = desk(3).await;
        let pid = d.app.create_problem(&d.admin, "P1").await;
        d.app.add_problem_to_contest(d.cid, pid, &d.admin).await;
        let first = d
            .app
            .post_with_token(
                &routes::contest_clarifications(d.cid),
                &json!({ "content": "Can N be 0?", "clarification_type": "question", "problem_id": pid }),
                &d.users[0],
            )
            .await;
        assert_eq!(first.status, 201, "{}", first.text);
        assert_eq!(first.body["author_name"], "u0", "the asker sees their name");
        let first = first.id();
        let second = ask(&d, 1, "Is N ever zero?").await;

        let res = d
            .app
            .post_with_token(
                &routes::contest_clarification_claim(d.cid, first),
                &json!({ "claimed": true }),
                &d.admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["author_name"], "u0", "staff see the asker");

        let res = d
            .app
            .post_with_token(
                &routes::contest_clarifications_answer(d.cid),
                &json!({
                    "clarification_ids": [first, second],
                    "content": "No, N >= 1.",
                    "publish": true,
                    "resolve": false,
                }),
                &d.admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let data = res.body["data"].as_array().unwrap();
        assert_eq!(data[0]["author_name"], "u0");
        assert_eq!(data[1]["author_name"], "u1");

        let res = d
            .app
            .post_with_token(
                &routes::contest_clarification_reply(d.cid, first),
                &json!({ "content": "Thanks, that settles it.", "is_public": false, "resolve": true }),
                &d.users[0],
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["resolved_by_name"], "u0");
        let follow_up = res.body["replies"][1]["id"].as_i64().unwrap() as i32;
        let res = d
            .app
            .post_with_token(
                &routes::contest_clarification_reply_public(d.cid, first, follow_up),
                &json!({ "is_public": true }),
                &d.admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);

        for viewer in [2, 1] {
            let rows = list(&d, &d.users[viewer]).await;
            let thread = find(&rows, first).unwrap();
            assert_eq!(thread["problem_id"], pid);
            assert_eq!(thread["resolved"], true);
            for field in [
                "author_id",
                "author_name",
                "author_display_name",
                "resolved_by",
                "resolved_by_name",
                "claimed_by",
                "claimed_by_name",
            ] {
                assert!(thread[field].is_null(), "{field}: {thread}");
            }
            let replies = thread["replies"].as_array().unwrap();
            assert_eq!(replies.len(), 2, "{thread}");
            assert_eq!(replies[0]["author_name"], "admin1");
            assert!(replies[1]["author_id"].is_null(), "{thread}");
            assert!(replies[1]["author_name"].is_null(), "{thread}");
            assert!(replies[1]["author_display_name"].is_null(), "{thread}");
        }
        let rows = list(&d, &d.users[1]).await;
        assert_eq!(find(&rows, second).unwrap()["author_name"], "u1");

        for token in [&d.users[0], &d.admin] {
            let rows = list(&d, token).await;
            let thread = find(&rows, first).unwrap();
            assert_eq!(thread["author_name"], "u0", "{thread}");
            assert_eq!(thread["resolved_by_name"], "u0", "{thread}");
            assert!(thread["author_display_name"].is_string(), "{thread}");
            assert!(
                thread["replies"][1]["author_display_name"].is_string(),
                "{thread}"
            );
            assert_eq!(thread["replies"][1]["author_name"], "u0", "{thread}");
        }
    }

    #[tokio::test]
    async fn answering_many_is_for_staff_and_questions_of_this_contest() {
        let d = desk(1).await;
        let q = ask(&d, 0, "Q?").await;
        let answer = |ids: serde_json::Value| json!({ "clarification_ids": ids, "content": "A.", "publish": false, "resolve": false });

        let res = d
            .app
            .post_with_token(
                &routes::contest_clarifications_answer(d.cid),
                &answer(json!([q])),
                &d.users[0],
            )
            .await;
        assert_eq!(res.status, 403);

        let other = d.app.create_contest(&d.admin, "C2", true, false).await;
        let res = d
            .app
            .post_with_token(
                &routes::contest_clarifications_answer(other),
                &answer(json!([q])),
                &d.admin,
            )
            .await;
        assert_eq!(res.status, 404);

        let ann = d
            .app
            .post_with_token(
                &routes::contest_clarifications(d.cid),
                &json!({ "content": "Hi all", "clarification_type": "announcement" }),
                &d.admin,
            )
            .await
            .id();
        let res = d
            .app
            .post_with_token(
                &routes::contest_clarifications_answer(d.cid),
                &answer(json!([q, ann])),
                &d.admin,
            )
            .await;
        assert_eq!(res.status, 400);

        let res = d
            .app
            .post_with_token(
                &routes::contest_clarifications_answer(d.cid),
                &answer(json!([])),
                &d.admin,
            )
            .await;
        assert_eq!(res.status, 400);

        // Nothing was written by the refused requests.
        let rows = list(&d, &d.admin).await;
        assert_eq!(find(&rows, q).unwrap()["replies"], json!([]));
    }

    #[tokio::test]
    async fn a_claim_shows_to_judges_only_and_a_judges_reply_releases_it() {
        let d = desk(1).await;
        let q = ask(&d, 0, "Q?").await;

        let res = d
            .app
            .post_with_token(
                &routes::contest_clarification_claim(d.cid, q),
                &json!({ "claimed": true }),
                &d.users[0],
            )
            .await;
        assert_eq!(res.status, 403);

        let res = d
            .app
            .post_with_token(
                &routes::contest_clarification_claim(d.cid, q),
                &json!({ "claimed": true }),
                &d.admin,
            )
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["claimed_by_name"], "admin1");

        let rows = list(&d, &d.users[0]).await;
        let mine = find(&rows, q).unwrap();
        assert_eq!(mine["claimed_by"], json!(null));
        assert_eq!(mine["claimed_by_name"], json!(null));

        let res = d
            .app
            .post_with_token(
                &routes::contest_clarification_reply(d.cid, q),
                &json!({ "content": "Yes.", "is_public": false, "resolve": true }),
                &d.admin,
            )
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["claimed_by"], json!(null));
        assert_eq!(res.body["resolved"], true);
        assert_eq!(res.body["resolved_by_name"], "admin1");
    }

    #[tokio::test]
    async fn a_judge_releases_only_their_own_claim_and_claims_only_open_questions() {
        let d = desk(1).await;
        let other = d
            .app
            .create_user_with_role("admin2", "pass1234", "admin")
            .await;
        let q = ask(&d, 0, "Q?").await;
        let claim = |token: &str, claimed: bool| {
            let route = routes::contest_clarification_claim(d.cid, q);
            let token = token.to_owned();
            let app = &d.app;
            async move {
                app.post_with_token(&route, &json!({ "claimed": claimed }), &token)
                    .await
            }
        };

        assert_eq!(claim(&d.admin, true).await.status, 200);
        let res = claim(&other, true).await;
        assert_eq!(res.status, 200);
        assert_eq!(
            res.body["claimed_by_name"], "admin1",
            "a judge who did not know of the claim is told who holds it"
        );
        let res = d
            .app
            .post_with_token(
                &routes::contest_clarification_claim(d.cid, q),
                &json!({ "claimed": true, "take_over": true }),
                &other,
            )
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["claimed_by_name"], "admin2", "taking over");

        // The first judge leaving the question must not wipe the claim the
        // second one now holds.
        let res = claim(&d.admin, false).await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["claimed_by_name"], "admin2");

        let res = claim(&other, false).await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["claimed_by"], json!(null));

        let res = d
            .app
            .post_with_token(
                &routes::contest_clarification_resolve(d.cid, q),
                &json!({ "resolved": true }),
                &d.admin,
            )
            .await;
        assert_eq!(res.status, 200);
        let res = claim(&d.admin, true).await;
        assert_eq!(res.status, 400, "a resolved question is not claimed");

        let res = d
            .app
            .post_with_token(
                &routes::contest_clarifications(d.cid),
                &json!({ "content": "Note.", "clarification_type": "announcement" }),
                &d.admin,
            )
            .await;
        let note = res.id();
        let res = d
            .app
            .post_with_token(
                &routes::contest_clarification_claim(d.cid, note),
                &json!({ "claimed": true }),
                &d.admin,
            )
            .await;
        assert_eq!(res.status, 400, "only a question is claimed");
    }

    #[tokio::test]
    async fn staff_pin_announcements_and_contestants_read_the_pin() {
        let d = desk(1).await;
        let q = ask(&d, 0, "Q?").await;
        let announce = |content: &'static str| {
            let app = &d.app;
            let route = routes::contest_clarifications(d.cid);
            let admin = d.admin.clone();
            async move {
                let res = app
                    .post_with_token(
                        &route,
                        &json!({ "content": content, "clarification_type": "announcement" }),
                        &admin,
                    )
                    .await;
                assert_eq!(res.status, 201, "{:?}", res.body);
                res.id()
            }
        };
        let faq = announce("FAQ").await;
        let pin = |id: i32, pinned: bool, token: String| {
            let app = &d.app;
            let route = routes::contest_clarification_pin(d.cid, id);
            async move {
                app.post_with_token(&route, &json!({ "pinned": pinned }), &token)
                    .await
            }
        };

        assert_eq!(pin(faq, true, d.users[0].clone()).await.status, 403);
        assert_eq!(
            pin(q, true, d.admin.clone()).await.status,
            400,
            "only an announcement is pinned"
        );

        let res = pin(faq, true, d.admin.clone()).await;
        assert_eq!(res.status, 200, "{:?}", res.body);
        let pinned_at = res.body["pinned_at"].clone();
        assert!(pinned_at.is_string());

        // Pinning it again keeps its place among the pinned.
        let res = pin(faq, true, d.admin.clone()).await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["pinned_at"], pinned_at);

        let rows = list(&d, &d.users[0]).await;
        assert_eq!(find(&rows, faq).unwrap()["pinned_at"], pinned_at);
        assert_eq!(find(&rows, q).unwrap()["pinned_at"], json!(null));

        let res = pin(faq, false, d.admin.clone()).await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["pinned_at"], json!(null));
        let rows = list(&d, &d.users[0]).await;
        assert_eq!(find(&rows, faq).unwrap()["pinned_at"], json!(null));
    }

    #[tokio::test]
    async fn a_reply_resolves_only_for_staff_and_the_asker() {
        let d = desk(1).await;
        let u0_id = d.app.get_with_token(routes::ME, &d.users[0]).await.id();
        let dm = d
            .app
            .post_with_token(
                &routes::contest_clarifications(d.cid),
                &json!({ "content": "Please check your code", "clarification_type": "direct_message", "recipient_id": u0_id }),
                &d.admin,
            )
            .await
            .id();
        let res = d
            .app
            .post_with_token(
                &routes::contest_clarification_reply(d.cid, dm),
                &json!({ "content": "Ok", "is_public": false, "resolve": true }),
                &d.users[0],
            )
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["resolved"], false, "a recipient does not resolve");

        let q = ask(&d, 0, "Q?").await;
        let res = d
            .app
            .post_with_token(
                &routes::contest_clarification_reply(d.cid, q),
                &json!({ "content": "Never mind", "is_public": false, "resolve": true }),
                &d.users[0],
            )
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["resolved"], true);
    }

    #[tokio::test]
    async fn judges_share_a_contests_canned_replies() {
        let d = desk(1).await;
        let route = routes::contest_clarification_templates(d.cid);
        let body = json!({ "title": "As stated", "content": "All constraints are as stated." });

        let res = d.app.post_with_token(&route, &body, &d.users[0]).await;
        assert_eq!(res.status, 403);
        let res = d.app.get_with_token(&route, &d.users[0]).await;
        assert_eq!(res.status, 403);

        let res = d
            .app
            .post_with_token(&route, &json!({ "title": " ", "content": "x" }), &d.admin)
            .await;
        assert_eq!(res.status, 400);

        let res = d.app.post_with_token(&route, &body, &d.admin).await;
        assert_eq!(res.status, 201);
        let tid = res.id();

        let res = d.app.get_with_token(&route, &d.admin).await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["data"][0]["title"], "As stated");

        let other = d.app.create_contest(&d.admin, "C2", true, false).await;
        let res = d
            .app
            .delete_with_token(
                &routes::contest_clarification_template(other, tid),
                &d.admin,
            )
            .await;
        assert_eq!(
            res.status, 404,
            "a template is deleted through its own contest"
        );

        let res = d
            .app
            .delete_with_token(
                &routes::contest_clarification_template(d.cid, tid),
                &d.admin,
            )
            .await;
        assert_eq!(res.status, 204);
        let res = d.app.get_with_token(&route, &d.admin).await;
        assert_eq!(res.body["data"], json!([]));
    }
}

/// Judges assigned to problems answer those problems' questions and the
/// general ones; judges assigned to none answer every question.
mod clarification_judges {
    use super::*;

    struct Fixture {
        app: TestApp,
        head: String,
        setter: String,
        setter_id: i32,
        contestant: String,
        cid: i32,
        mine: i32,
        theirs: i32,
    }

    async fn user_id(app: &TestApp, token: &str) -> i32 {
        app.get_with_token(routes::ME, token).await.id()
    }

    async fn fixture() -> Fixture {
        let app = TestApp::spawn().await;
        let head = app.create_user_with_role("head", "pass1234", "admin").await;
        let setter = app
            .create_user_with_role("setter", "pass1234", "judge")
            .await;
        let setter_id = user_id(&app, &setter).await;
        let contestant = app
            .create_user_with_role("u1", "pass1234", "contestant")
            .await;
        let cid = app.create_contest(&head, "C1", true, false).await;
        let mine = app.create_problem(&head, "Mine").await;
        let theirs = app.create_problem(&head, "Theirs").await;
        app.add_problem_to_contest(cid, mine, &head).await;
        let added = app
            .post_with_token(
                &routes::contest_problems(cid),
                &json!({ "problem_id": theirs, "label": "B" }),
                &head,
            )
            .await;
        assert_eq!(added.status, 201, "{}", added.text);
        app.register_for_contest(cid, &contestant).await;
        Fixture {
            app,
            head,
            setter,
            setter_id,
            contestant,
            cid,
            mine,
            theirs,
        }
    }

    async fn ask(f: &Fixture, problem_id: Option<i32>) -> i32 {
        let res = f
            .app
            .post_with_token(
                &routes::contest_clarifications(f.cid),
                &json!({ "content": "Is N >= 1?", "clarification_type": "question", "problem_id": problem_id }),
                &f.contestant,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
        res.id()
    }

    async fn assign(f: &Fixture, token: &str, problem_id: i32, user_ids: &[i32]) -> u16 {
        f.app
            .put_with_token(
                &routes::contest_problem_judges(f.cid, problem_id),
                &json!({ "user_ids": user_ids }),
                token,
            )
            .await
            .status
    }

    async fn listed(f: &Fixture, token: &str) -> Vec<i64> {
        let res = f
            .app
            .get_with_token(&routes::contest_clarifications(f.cid), token)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let mut ids: Vec<i64> = res.body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_i64().unwrap())
            .collect();
        ids.sort_unstable();
        ids
    }

    #[tokio::test]
    async fn an_assigned_judge_sees_and_answers_only_their_problems_and_general_questions() {
        let f = fixture().await;
        let on_mine = ask(&f, Some(f.mine)).await;
        let on_theirs = ask(&f, Some(f.theirs)).await;
        let general = ask(&f, None).await;

        // Unassigned, the judge answers everything.
        let mut all = vec![on_mine as i64, on_theirs as i64, general as i64];
        all.sort_unstable();
        assert_eq!(listed(&f, &f.setter).await, all);

        assert_eq!(assign(&f, &f.head, f.mine, &[f.setter_id]).await, 200);
        let mut scoped = vec![on_mine as i64, general as i64];
        scoped.sort_unstable();
        assert_eq!(listed(&f, &f.setter).await, scoped);
        // The head judge, assigned nowhere, still answers everything.
        assert_eq!(listed(&f, &f.head).await, all);

        let reply = |id: i32| {
            let app = &f.app;
            let token = f.setter.clone();
            let cid = f.cid;
            async move {
                app.post_with_token(
                    &routes::contest_clarification_reply(cid, id),
                    &json!({ "content": "Yes.", "is_public": false }),
                    &token,
                )
                .await
                .status
            }
        };
        assert_eq!(reply(on_mine).await, 200);
        assert_eq!(reply(general).await, 200);
        assert_eq!(reply(on_theirs).await, 403);

        let claim = f
            .app
            .post_with_token(
                &routes::contest_clarification_claim(f.cid, on_theirs),
                &json!({ "claimed": true }),
                &f.setter,
            )
            .await;
        assert_eq!(claim.status, 403, "{}", claim.text);
        let answer = f
            .app
            .post_with_token(
                &routes::contest_clarifications_answer(f.cid),
                &json!({ "clarification_ids": [on_mine, on_theirs], "content": "No." }),
                &f.setter,
            )
            .await;
        assert_eq!(answer.status, 403, "{}", answer.text);
        let resolve = f
            .app
            .post_with_token(
                &format!(
                    "{}/{on_theirs}/resolve",
                    routes::contest_clarifications(f.cid)
                ),
                &json!({ "resolved": true }),
                &f.setter,
            )
            .await;
        assert_eq!(resolve.status, 403, "{}", resolve.text);

        // The head judge answers the other problem's question.
        let res = f
            .app
            .post_with_token(
                &routes::contest_clarification_reply(f.cid, on_theirs),
                &json!({ "content": "Yes.", "is_public": false }),
                &f.head,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);

        // Cleared, the judge answers everything again.
        assert_eq!(assign(&f, &f.head, f.mine, &[]).await, 200);
        assert_eq!(reply(on_theirs).await, 200);
    }

    #[tokio::test]
    async fn only_an_unassigned_judge_assigns_and_only_judges_are_assigned() {
        let f = fixture().await;
        let contestant_id = user_id(&f.app, &f.contestant).await;

        assert_eq!(assign(&f, &f.contestant, f.mine, &[]).await, 403);
        assert_eq!(assign(&f, &f.head, f.mine, &[contestant_id]).await, 400);
        assert_eq!(assign(&f, &f.head, f.mine, &[f.setter_id]).await, 200);
        // Assigned, the judge cannot widen their own scope.
        assert_eq!(assign(&f, &f.setter, f.theirs, &[f.setter_id]).await, 403);

        // Nor can an unassigned one shut themself out of the assignments; an
        // administrator keeps them whatever they are assigned.
        let other = f
            .app
            .create_user_with_role("other", "pass1234", "judge")
            .await;
        let other_id = user_id(&f.app, &other).await;
        assert_eq!(assign(&f, &other, f.theirs, &[other_id]).await, 400);
        let head_id = user_id(&f.app, &f.head).await;
        assert_eq!(assign(&f, &f.head, f.theirs, &[head_id]).await, 200);
        assert_eq!(assign(&f, &f.head, f.theirs, &[]).await, 200);

        let res = f
            .app
            .get_with_token(&routes::contest_clarification_judges(f.cid), &f.setter)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["mine"], json!([f.mine]));
        assert_eq!(res.body["can_assign"], false);
        assert_eq!(res.body["problems"][0]["problem_id"], f.mine);
        assert_eq!(res.body["problems"][0]["judges"][0]["username"], "setter");
        let candidates: Vec<&str> = res.body["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["username"].as_str().unwrap())
            .collect();
        assert_eq!(candidates, ["head", "other", "setter"]);

        let res = f
            .app
            .get_with_token(&routes::contest_clarification_judges(f.cid), &f.contestant)
            .await;
        assert_eq!(res.status, 403);
    }
}
