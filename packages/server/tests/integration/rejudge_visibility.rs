//! Responses of `rejudge.rs`'s `apply_submission_judgement`,
//! `rejudge_submission` and `admin_fan_out_submission` must not leak what a
//! `GET` would hide. `submission:rejudge` is a permission documented as
//! independent of `submission:view_all`/`contest:manage` (see
//! `broccoli-types/src/permissions.rs`), and none of these handlers filters
//! its DB fetch by ownership or contest - so a response built without the
//! kernel would let ANY user holding only `submission:rejudge` exfiltrate
//! full source/compile-output/verdict for ANY submission id, in any contest,
//! frozen or not, just by triggering (or re-triggering) a rejudge on it.
//!
//! These tests pin that the response goes through the same
//! `Resource::Submission` kernel Read decision `GET /submissions/{id}`
//! would make for the SAME caller
//! (`apply_filter_to_response_after_mutation`,
//! `handlers/submission/filter.rs`). A `Deny` does NOT fail the request -
//! the mutation is authorised by `submission:rejudge` alone and must still
//! go through - it degrades the response to a minimal `{"id": ...}`
//! acknowledgement instead. A plugin `Redact` blanks exactly the fields a
//! `GET` would blank, never more, never less. A caller who ALSO holds
//! `submission:view_all` still sees everything, same as `GET` would show
//! them - a real admin is not over-restricted.

use broccoli_server_sdk::permissions as perm;
use chrono::Utc;
use common::liveness::{NodeRole, TTL};
use common::worker::HeartbeatPayload;
use common::{SubmissionStatus, Verdict};
use redis::AsyncCommands;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use server::entity::{submission, submission_judgement, user};
use testcontainers::runners::AsyncRunner;

use crate::common::{SpawnOptions, TestApp, routes};

async fn find_user_id(app: &TestApp, username: &str) -> i32 {
    user::Entity::find()
        .filter(user::Column::Username.eq(username))
        .one(&app.db)
        .await
        .expect("query user")
        .expect("user should exist")
        .id
}

/// Insert an already-`Judged`, standalone (contest-less) submission owned by
/// `owner_id`, with a real verdict/score/compile-output so a leak (or its
/// absence) is observable.
async fn insert_judged_submission(app: &TestApp, problem_id: i32, owner_id: i32) -> i32 {
    let now = Utc::now();
    let submission = submission::ActiveModel {
        files: Set(serde_json::json!([
            { "filename": "main.cpp", "content": "int main() { return 0; }" }
        ])),
        language: Set("cpp".into()),
        user_id: Set(owner_id),
        problem_id: Set(problem_id),
        contest_id: Set(None),
        contest_type: Set("standard".into()),
        status: Set(SubmissionStatus::Judged),
        verdict: Set(Some(Verdict::Accepted)),
        score: Set(Some(100.0)),
        time_used: Set(Some(7)),
        memory_used: Set(Some(128)),
        compile_output: Set(Some("g++ main.cpp -o main\n".into())),
        judge_epoch: Set(1),
        max_judge_epoch: Set(1),
        created_at: Set(now),
        judged_at: Set(Some(now)),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert judged submission");
    submission.id
}

// == A `submission:rejudge`-only caller must not see content a
// == `GET` would deny them ===================================================

#[tokio::test]
async fn rejudge_only_user_triggers_rejudge_without_leaking_unreachable_submission() {
    let app = TestApp::spawn().await;

    app.create_authenticated_user("rjv_owner", "pass1234").await;
    let owner_id = find_user_id(&app, "rjv_owner").await;
    let problem_id = app
        .insert_public_problem("Rejudge Visibility Problem")
        .await;
    let submission_id = insert_judged_submission(&app, problem_id, owner_id).await;

    let operator_token = app
        .create_user_with_permissions("rjv_operator", "pass1234", &[perm::SUBMISSION_REJUDGE])
        .await;

    // Premise check: this operator cannot read the submission via the normal
    // read path at all - not the owner, no `submission:view_all`, and the
    // submission is standalone (no contest to be a participant of). If this
    // isn't a 404, the assertions below are vacuous.
    let baseline_get = app
        .get_with_token(&routes::submission(submission_id), &operator_token)
        .await;
    assert_eq!(
        baseline_get.status, 404,
        "premise broken: rejudge-only operator should not be able to GET this submission: {}",
        baseline_get.text
    );

    let res = app
        .post_with_token(
            &routes::submission_rejudge(submission_id),
            &serde_json::json!({}),
            &operator_token,
        )
        .await;

    // The mutation must still succeed - `submission:rejudge` alone
    // authorises the write, independent of Read visibility.
    assert_eq!(
        res.status, 200,
        "rejudge must succeed for a submission:rejudge holder even when they can't read it: {}",
        res.text
    );

    // But the response must carry nothing beyond the id the caller already
    // supplied in the URL - no files, no verdict, no compile output. This is
    // the exact shape a denied Read degrades to.
    let obj = res.body.as_object().expect("response should be an object");
    assert_eq!(
        obj.len(),
        1,
        "a denied-read response must contain nothing but the id, got: {}",
        res.body
    );
    assert_eq!(res.body["id"], submission_id);

    // Prove the mutation genuinely happened despite the suppressed response:
    // the row must have flipped to Queued.
    let updated = submission::Entity::find_by_id(submission_id)
        .one(&app.db)
        .await
        .expect("query submission")
        .expect("submission should still exist");
    assert_eq!(
        updated.status,
        SubmissionStatus::Queued,
        "rejudge mutation should have happened even though the response was suppressed"
    );
}

#[tokio::test]
async fn rejudge_only_user_applies_judgement_without_leaking_unreachable_submission() {
    let app = TestApp::spawn().await;

    app.create_authenticated_user("rjv_apply_owner", "pass1234")
        .await;
    let owner_id = find_user_id(&app, "rjv_apply_owner").await;
    let problem_id = app.insert_public_problem("Apply Visibility Problem").await;
    let submission_id = insert_judged_submission(&app, problem_id, owner_id).await;

    // A second, finalized, non-current judgement candidate - as if an
    // earlier `apply_immediately=false` rejudge had produced one - with a
    // DIFFERENT verdict, so applying it is an observable mutation.
    let now = Utc::now();
    let candidate = submission_judgement::ActiveModel {
        submission_id: Set(submission_id),
        version: Set(2),
        is_current: Set(false),
        is_finalized: Set(true),
        status: Set(SubmissionStatus::Judged),
        verdict: Set(Some(Verdict::WrongAnswer)),
        score: Set(Some(0.0)),
        judge_epoch: Set(2),
        created_at: Set(now),
        finalized_at: Set(Some(now)),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert candidate judgement");

    let operator_token = app
        .create_user_with_permissions(
            "rjv_apply_operator",
            "pass1234",
            &[perm::SUBMISSION_REJUDGE],
        )
        .await;

    let baseline_get = app
        .get_with_token(&routes::submission(submission_id), &operator_token)
        .await;
    assert_eq!(
        baseline_get.status, 404,
        "premise broken: rejudge-only operator should not be able to GET this submission: {}",
        baseline_get.text
    );

    let res = app
        .post_with_token(
            &routes::submission_judgement_apply(submission_id, candidate.id),
            &serde_json::json!({}),
            &operator_token,
        )
        .await;

    assert_eq!(
        res.status, 200,
        "apply-judgement must succeed for a submission:rejudge holder: {}",
        res.text
    );
    let obj = res.body.as_object().expect("response should be an object");
    assert_eq!(
        obj.len(),
        1,
        "a denied-read response must contain nothing but the id, got: {}",
        res.body
    );
    assert_eq!(res.body["id"], submission_id);

    let updated = submission::Entity::find_by_id(submission_id)
        .one(&app.db)
        .await
        .expect("query submission")
        .expect("submission should still exist");
    assert_eq!(
        updated.verdict,
        Some(Verdict::WrongAnswer),
        "apply mutation should have happened even though the response was suppressed"
    );
}

// == Converse: a caller who ALSO holds submission:view_all is not
// == over-restricted =========================================================

#[tokio::test]
async fn rejudge_with_view_all_still_sees_full_response() {
    let app = TestApp::spawn().await;

    app.create_authenticated_user("rjv_va_owner", "pass1234")
        .await;
    let owner_id = find_user_id(&app, "rjv_va_owner").await;
    let problem_id = app
        .insert_public_problem("View All Visibility Problem")
        .await;
    let submission_id = insert_judged_submission(&app, problem_id, owner_id).await;

    let admin_token = app
        .create_user_with_permissions(
            "rjv_va_operator",
            "pass1234",
            &[perm::SUBMISSION_REJUDGE, perm::SUBMISSION_VIEW_ALL],
        )
        .await;

    // GET already works for this caller - positive control.
    let baseline_get = app
        .get_with_token(&routes::submission(submission_id), &admin_token)
        .await;
    assert_eq!(baseline_get.status, 200, "baseline GET failed");

    // `apply_immediately=false` so the submission's cached verdict/score
    // survive the call - a genuinely-cleared-by-the-mutation field would be
    // indistinguishable from a masked one, which would make this assertion
    // vacuous.
    let res = app
        .post_with_token(
            &routes::submission_rejudge(submission_id),
            &serde_json::json!({ "apply_immediately": false }),
            &admin_token,
        )
        .await;

    assert_eq!(res.status, 200, "rejudge failed: {}", res.text);
    assert_eq!(
        res.body["user_id"], owner_id,
        "a submission:view_all holder should see the real owner, got: {}",
        res.body
    );
    assert_eq!(res.body["language"], "cpp");
    assert!(
        res.body["files"].as_array().is_some_and(|f| !f.is_empty()),
        "a submission:view_all holder should see the source files, got: {}",
        res.body
    );
}

// == Redact: a plugin decision must shape the response the same way it
// == would shape a GET ========================================================

/// Seed the fixture plugin's `redact_submission_ids` KV key (read by
/// `decide_visibility` in `tests/fixtures/server-plugin/src/lib.rs`) - same
/// mechanism `visibility_plugin.rs`'s `plugin_cannot_author_a_verdict` uses
/// to prove a plugin can only blank `result.verdict`/`result.score`, never
/// author one. Reused here as a stand-in for a frozen contest / a
/// restricted feedback level: both are, from the kernel's perspective,
/// just a `Redact { fields: ["result.verdict", "result.score"] }` decision
/// on top of a host `Allow` - this test doesn't need real freeze/feedback
/// plugin logic to pin that the REJUDGE response respects whatever decision
/// comes back, exactly like a `GET` would.
async fn seed_redact_submission_id(app: &TestApp, submission_id: i32) {
    let route = routes::plugin_proxy("server-plugin", "kv/redact_submission_ids");
    let res = app
        .post_without_token(
            &route,
            &serde_json::json!({ "value": submission_id.to_string() }),
        )
        .await;
    assert_eq!(res.status, 200, "seeding KV failed: {}", res.text);
}

#[tokio::test]
async fn rejudge_response_is_redacted_like_a_read_would_be() {
    let app = TestApp::spawn_with_plugins().await;

    // Self-owned submission, so the host-level decision is Allow (owner
    // bypass) without needing a contest/participant fixture - only the
    // PLUGIN's Redact is under test here.
    let owner_token = app
        .create_user_with_permissions(
            "rjv_redact_operator",
            "pass1234",
            &[perm::SUBMISSION_REJUDGE],
        )
        .await;
    let owner_id = find_user_id(&app, "rjv_redact_operator").await;
    let problem_id = app.insert_public_problem("Redact Visibility Problem").await;
    let submission_id = insert_judged_submission(&app, problem_id, owner_id).await;

    // Unmasked baseline, before the plugin is armed.
    let baseline_get = app
        .get_with_token(&routes::submission(submission_id), &owner_token)
        .await;
    assert_eq!(baseline_get.status, 200, "baseline GET failed");
    assert_eq!(baseline_get.body["result"]["verdict"], "Accepted");
    assert_eq!(baseline_get.body["result"]["score"], 100.0);

    seed_redact_submission_id(&app, submission_id).await;

    // Confirm a GET now sees the redacted shape - this is the "ground
    // truth" the rejudge response must match.
    let redacted_get = app
        .get_with_token(&routes::submission(submission_id), &owner_token)
        .await;
    assert_eq!(redacted_get.status, 200);
    assert!(redacted_get.body["result"]["verdict"].is_null());
    assert!(redacted_get.body["result"]["score"].is_null());

    let res = app
        .post_with_token(
            &routes::submission_rejudge(submission_id),
            &serde_json::json!({ "apply_immediately": false }),
            &owner_token,
        )
        .await;

    assert_eq!(res.status, 200, "rejudge failed: {}", res.text);
    assert!(
        res.body["result"]["verdict"].is_null(),
        "rejudge response must be redacted the same way a GET is, got: {}",
        res.body
    );
    assert!(
        res.body["result"]["score"].is_null(),
        "rejudge response must be redacted the same way a GET is, got: {}",
        res.body
    );
    // Redact narrows exactly the nominated fields - unrelated fields (id,
    // status) stay visible, unlike the full-Deny case above.
    assert_eq!(res.body["id"], submission_id);
    assert_eq!(res.body["status"], "Judged");
}

// == admin_fan_out_submission: the third handler, covered on its own since
// == the four tests above do not exercise it
// == ==========================================================================

/// `admin_fan_out_submission` requires a `target_worker_ids` entry to have a
/// LIVE heartbeat (`handlers::system::live_worker_ids`), which reads
/// `AppState.redis_client` - `None` under the plain `TestApp::spawn*`
/// fixture, which makes `live_worker_ids` always return the empty set and
/// the handler's success path permanently unreachable. Spin up a real Redis
/// (mirroring `scaling.rs`) and write one worker's heartbeat key directly,
/// in the exact wire shape `handlers::system::read_workers` deserializes.
async fn seed_live_worker_heartbeat(redis_url: &str, worker_id: &str) {
    let client = redis::Client::open(redis_url).expect("valid redis url");
    let mut conn = client
        .get_multiplexed_async_connection()
        .await
        .expect("connect to redis");
    let now = Utc::now();
    let heartbeat = HeartbeatPayload {
        id: worker_id.to_string(),
        started_at: now,
        last_seen: now,
        in_flight: 0,
        max_concurrency: Some(1),
        fairness_mode: "unknown".to_string(),
        sandbox_backend: "test".to_string(),
        version: "test".to_string(),
        hostname: None,
        ip_addresses: Vec::new(),
        os: None,
        arch: None,
        cpu_count: None,
        pid: None,
        intake: common::worker::Intake::Accepting,
        database_connections: 0,
    };
    let key = NodeRole::Worker.key(&common::config::default_operation_queue_name(), worker_id);
    let value = serde_json::to_string(&heartbeat).expect("serialize heartbeat");
    // Mirror the worker's writer: the key's TTL is what makes it live.
    let _: () = conn
        .set_ex(&key, &value, TTL.as_secs())
        .await
        .expect("write heartbeat key");
}

#[tokio::test]
async fn admin_fan_out_response_is_denied_like_a_read_would_be() {
    let redis = common::test_util::redis_image()
        .start()
        .await
        .expect("failed to start Redis container");
    let port = redis
        .get_host_port_ipv4(6379)
        .await
        .expect("failed to get Redis port");
    let redis_url = format!("redis://127.0.0.1:{port}");

    let worker_id = "rjv-fanout-worker";
    seed_live_worker_heartbeat(&redis_url, worker_id).await;

    let app = TestApp::spawn_with_plugins_and_options(SpawnOptions {
        redis_url: Some(redis_url),
        ..Default::default()
    })
    .await;

    // The new submission is always owned by the fan-out caller
    // (`user_id: Set(auth_user.user_id)` in the handler), so the HOST
    // decision is an owner-bypass `Allow` - there is no ownership mismatch
    // to deny this via, unlike the other tests in this file. And the new
    // row's id doesn't exist until the handler inserts it, so it can't be
    // nominated by id after the fact either. Nominate a generous low-id
    // range up front instead: this test's database is freshly created by
    // `TestApp::spawn*` (see `spawn_internal`), so the very first
    // `submission` row ever inserted in it lands at id 1. A plugin `Deny`
    // on that id `meet`s the host's owner-bypass `Allow` and wins
    // (`Decision::meet`), giving exactly the scenario this test exists to
    // pin: a plugin denying an admin's own freshly-created submission.
    let deny_keys = (1..=20)
        .map(|id| format!("submission:{id}"))
        .collect::<Vec<_>>()
        .join(",");
    let res = app
        .post_without_token(
            &routes::plugin_proxy("server-plugin", "kv/deny_resource_keys"),
            &serde_json::json!({ "value": deny_keys }),
        )
        .await;
    assert_eq!(res.status, 200, "seeding deny KV failed: {}", res.text);

    let problem_id = app
        .insert_public_problem("Fan-out Visibility Problem")
        .await;
    let admin_token = app
        .create_user_with_permissions("rjv_fanout_admin", "pass1234", &[perm::SYSTEM_ADMIN])
        .await;

    let res = app
        .post_with_token(
            routes::ADMIN_FAN_OUT_SUBMISSION,
            &serde_json::json!({
                "problem_id": problem_id,
                "language": "cpp",
                "files": [{ "filename": "main.cpp", "content": "int main() { return 0; }" }],
                "target_worker_ids": [worker_id],
            }),
            &admin_token,
        )
        .await;

    // The mutation must still succeed - `system:admin` alone authorises the
    // fan-out, independent of the caller's own Read visibility into what it
    // just created.
    assert_eq!(res.status, 201, "fan-out must succeed: {}", res.text);

    let submissions = res.body["submissions"]
        .as_array()
        .expect("submissions should be an array");
    assert_eq!(
        submissions.len(),
        1,
        "expected one submission: {}",
        res.body
    );

    // But the response entry must carry nothing beyond the id - no files,
    // no language, no target_worker_id. This is the exact shape a denied
    // Read degrades to, same as the single-submission handlers above.
    let obj = submissions[0]
        .as_object()
        .expect("entry should be an object");
    assert_eq!(
        obj.len(),
        1,
        "a denied-read fan-out entry must contain nothing but the id, got: {}",
        submissions[0]
    );
    let submission_id = submissions[0]["id"].as_i64().expect("id should be present") as i32;

    // Prove the mutation genuinely happened despite the suppressed response
    // - verified against the DB, not trusted from the response body.
    let created = submission::Entity::find_by_id(submission_id)
        .one(&app.db)
        .await
        .expect("query submission")
        .expect("submission should have been created");
    assert_eq!(
        created.status,
        SubmissionStatus::Queued,
        "fan-out should have created a queued submission even though the response was suppressed"
    );
    assert_eq!(created.target_worker_id.as_deref(), Some(worker_id));
    assert_eq!(created.problem_id, problem_id);
}

/// A fan-out is accepted by the rule of every other submission: work whose
/// judging plugin is disabled is refused, and nothing is created.
#[tokio::test(flavor = "multi_thread")]
async fn a_fan_out_no_enabled_plugin_can_judge_is_refused() {
    use sea_orm::{ConnectionTrait, PaginatorTrait};

    let redis = common::test_util::redis_image()
        .start()
        .await
        .expect("failed to start Redis container");
    let port = redis.get_host_port_ipv4(6379).await.unwrap();
    let redis_url = format!("redis://127.0.0.1:{port}");
    seed_live_worker_heartbeat(&redis_url, "fanout-worker").await;
    let app = TestApp::spawn_with_options(SpawnOptions {
        redis_url: Some(redis_url),
        ..Default::default()
    })
    .await;
    let admin = app
        .create_user_with_role("fanout_admin", "pass1234", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "Evaluated").await;
    app.db
        .execute_unprepared(&format!(
            "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) VALUES \
             ('evaluator-off', FALSE, 1, NOW(), \
              '{{\"visibility\": false, \"contest_types\": [], \"problem_types\": [\"evaluated-x\"], \"checker_formats\": [], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}}'); \
             UPDATE problem SET problem_type = 'evaluated-x' WHERE id = {problem_id}"
        ))
        .await
        .unwrap();
    server::plugin_lifecycle::reconcile(&app.state)
        .await
        .unwrap();

    let res = app
        .post_with_token(
            routes::ADMIN_FAN_OUT_SUBMISSION,
            &serde_json::json!({
                "problem_id": problem_id,
                "language": "cpp",
                "files": [{ "filename": "main.cpp", "content": "int main() {}" }],
                "target_worker_ids": ["fanout-worker"],
            }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 503, "{}", res.text);
    assert_eq!(res.body["code"], "PLUGIN_DISABLED");
    assert_eq!(submission::Entity::find().count(&app.db).await.unwrap(), 0);
}

/// A fan-out to a contest is judged under the contest's type, like every
/// other submission of the contest: naming another type is refused.
#[tokio::test]
async fn admin_fan_out_to_a_contest_cannot_name_another_contest_type() {
    let redis = common::test_util::redis_image()
        .start()
        .await
        .expect("failed to start Redis container");
    let port = redis
        .get_host_port_ipv4(6379)
        .await
        .expect("failed to get Redis port");
    let redis_url = format!("redis://127.0.0.1:{port}");
    let worker_id = "rjv-fanout-type-worker";
    seed_live_worker_heartbeat(&redis_url, worker_id).await;
    let app = TestApp::spawn_with_options(SpawnOptions {
        redis_url: Some(redis_url),
        ..Default::default()
    })
    .await;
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
    let admin_token = app
        .create_user_with_role("rjv_fanout_type_admin", "pass1234", "admin")
        .await;
    let problem_id = app.insert_public_problem("Fan-out Type Problem").await;
    let contest_id = app.create_contest(&admin_token, "C", true, true).await;
    app.add_problem_to_contest(contest_id, problem_id, &admin_token)
        .await;

    let fan_out = |contest_type: Option<&str>| {
        serde_json::json!({
            "problem_id": problem_id,
            "contest_id": contest_id,
            "contest_type": contest_type,
            "language": "cpp",
            "files": [{ "filename": "main.cpp", "content": "int main() { return 0; }" }],
            "target_worker_ids": [worker_id],
        })
    };
    let res = app
        .post_with_token(
            routes::ADMIN_FAN_OUT_SUBMISSION,
            &fan_out(Some("other")),
            &admin_token,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "VALIDATION_ERROR");

    let res = app
        .post_with_token(
            routes::ADMIN_FAN_OUT_SUBMISSION,
            &fan_out(None),
            &admin_token,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let submission_id = res.body["submissions"][0]["id"].as_i64().unwrap() as i32;
    let stored = submission::Entity::find_by_id(submission_id)
        .one(&app.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.contest_type, "standard");
}
