//! Plugin lifecycle across server replicas: two `TestApp`s on one database
//! stand in for two replicas behind the gateway. Each test drives the peer's
//! reconcile directly (`plugin_lifecycle::reconcile`) instead of waiting for
//! the 5s poll, so it is deterministic.

use std::path::{Path, PathBuf};

use plugin_core::registry::PluginStatus;
use serde_json::json;
use server::plugin_lifecycle;

use crate::common::{SpawnOptions, TestApp, routes};

const PLUGIN: &str = "server-plugin";

fn fixtures_dir() -> PathBuf {
    test_support::require_built_plugins(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures"),
    )
}

fn status(app: &TestApp, plugin_id: &str) -> Option<PluginStatus> {
    app.state
        .plugins
        .list_plugins()
        .unwrap()
        .into_iter()
        .find(|p| p.id == plugin_id)
        .map(|p| p.status)
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &dest);
        } else {
            std::fs::copy(entry.path(), dest).unwrap();
        }
    }
}

async fn admin(app: &TestApp) -> String {
    app.create_user_with_role("fleet_admin", "securepass", "admin")
        .await
}

/// What a plugin's manifest declares of what it governs (its visibility
/// query, its hooks, its judging inputs) is recorded from the copy the fleet
/// publishes when a replica registers it, not only when one loads it: a
/// disabled plugin no replica loads, or a row an upgrade reset, still names
/// them, while what it provides stays as recorded.
#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_no_replica_loads_still_records_what_its_manifest_declares() {
    use sea_orm::ConnectionTrait;
    let a = TestApp::spawn_with_plugins().await;
    let token = admin(&a).await;
    let res = a
        .post_with_token(&routes::admin_plugin_disable(PLUGIN), &json!({}), &token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    a.db.execute_unprepared(&format!(
        "UPDATE plugin SET governs = jsonb_set(jsonb_set(governs, '{{visibility}}', 'false'), \
                                     '{{contest_types}}', '[\"kept-x\"]') \
          WHERE id = '{PLUGIN}'"
    ))
    .await
    .unwrap();

    let _b = a.spawn_replica(SpawnOptions::default()).await;
    let row =
        a.db.query_one_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Postgres,
            format!(
                "SELECT (governs->>'visibility')::boolean AS visibility, \
                        governs->'contest_types' AS contest_types, is_enabled \
                   FROM plugin WHERE id = '{PLUGIN}'"
            ),
        ))
        .await
        .unwrap()
        .unwrap();
    assert!(
        !row.try_get::<bool>("", "is_enabled").unwrap(),
        "still disabled"
    );
    assert!(
        row.try_get::<bool>("", "visibility").unwrap(),
        "its manifest's visibility query is recorded from its registration"
    );
    assert_eq!(
        row.try_get::<serde_json::Value>("", "contest_types")
            .unwrap(),
        json!(["kept-x"]),
        "what it provides stays as recorded"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn disable_and_enable_through_one_replica_reach_the_other() {
    let a = TestApp::spawn_with_plugins().await;
    let b = a.spawn_replica(SpawnOptions::default()).await;
    let token = admin(&a).await;
    assert_eq!(status(&b, PLUGIN), Some(PluginStatus::Loaded));

    let res = a
        .post_with_token(&routes::admin_plugin_disable(PLUGIN), &json!({}), &token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    plugin_lifecycle::reconcile(&b.state).await.unwrap();
    assert_eq!(
        status(&b, PLUGIN),
        Some(PluginStatus::Unloaded),
        "a disable served by A must unload the plugin on B"
    );

    let res = a
        .post_with_token(&routes::admin_plugin_enable(PLUGIN), &json!({}), &token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let failures = plugin_lifecycle::reconcile(&b.state).await.unwrap();
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(
        status(&b, PLUGIN),
        Some(PluginStatus::Loaded),
        "an enable served by A must load the plugin on B"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn replicas_booting_together_both_come_up() {
    let a = TestApp::spawn_with_plugins().await;
    // Wipe the rows so both replicas discover the plugins as new at once.
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    a.db.execute_raw(Statement::from_string(
        DbBackend::Postgres,
        "DELETE FROM plugin",
    ))
    .await
    .unwrap();
    let (b, c) = tokio::join!(
        a.spawn_replica(SpawnOptions::default()),
        a.spawn_replica(SpawnOptions::default())
    );
    assert_eq!(status(&b, PLUGIN), Some(PluginStatus::Loaded));
    assert_eq!(status(&c, PLUGIN), Some(PluginStatus::Loaded));
}

/// B was deployed without the plugin's files. It must report itself not
/// ready, must not touch fleet-wide state, and must pick the plugin up once
/// the files arrive and someone clicks Reload on any replica.
#[tokio::test(flavor = "multi_thread")]
async fn a_replica_missing_a_plugin_reports_it_and_converges_after_reload() {
    let a = TestApp::spawn_with_plugins().await;
    let b_dir = tempfile::tempdir().unwrap();
    let b = a
        .spawn_replica(SpawnOptions {
            plugins_dir: Some(b_dir.path().to_path_buf()),
            allow_plugin_activation_failures: true,
            ..Default::default()
        })
        .await;
    let token = admin(&a).await;

    let res = b.get_without_token("/healthz").await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["plugins"], "degraded", "{}", res.text);
    // The public body says only that something is wrong, never which plugin
    // or why (errors carry paths and database messages)...
    assert!(!res.text.contains(PLUGIN), "{}", res.text);
    assert!(res.body.get("plugins_not_ready").is_none(), "{}", res.text);
    // ...which the authenticated admin API reports instead, whichever
    // replica serves it: B lists the plugin it lacks the files for, too.
    let res = b.get_with_token(routes::ADMIN_PLUGINS, &token).await;
    assert_eq!(find(&res.body, PLUGIN)["enabled"], true, "{}", res.text);
    let res = b
        .get_with_token(&routes::admin_plugin_details(PLUGIN), &token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["fleet"]["state"], "failed", "{}", res.text);
    let res = a.get_with_token(routes::ADMIN_PLUGINS, &token).await;
    let fleet = &find(&res.body, PLUGIN)["fleet"];
    let b_entry = fleet["replicas"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["server_id"] == b.state.config.server.id.as_str())
        .unwrap();
    assert_eq!(b_entry["status"], "not_installed", "{b_entry}");
    let res = a.get_without_token("/healthz").await;
    assert_eq!(res.body["plugins"], "ok", "{}", res.text);

    copy_dir(&fixtures_dir().join(PLUGIN), &b_dir.path().join(PLUGIN));
    let res = a
        .post_with_token(&routes::admin_plugin_reload(PLUGIN), &json!({}), &token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    plugin_lifecycle::reconcile(&b.state).await.unwrap();
    assert_eq!(status(&b, PLUGIN), Some(PluginStatus::Loaded));
    assert!(
        !plugin_lifecycle::not_ready(&b.state)
            .iter()
            .any(|p| p.id == PLUGIN)
    );
}

/// A plugin that fails to load on one replica must not cost the fleet its
/// pending timers: a healthy peer is still delivering them.
#[tokio::test(flavor = "multi_thread")]
async fn a_local_load_failure_keeps_fleet_timers() {
    let a = TestApp::spawn_with_plugins().await;
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    a.db.execute_raw(Statement::from_string(
        DbBackend::Postgres,
        format!(
            "INSERT INTO plugin_timer (plugin_id, key, fire_at, payload, attempts, created_at) \
             VALUES ('{PLUGIN}', 'k', NOW() + interval '1 hour', '{{}}', 0, NOW())"
        ),
    ))
    .await
    .unwrap();

    // B's copy of the plugin has a manifest but no WASM: loading fails there.
    let b_dir = tempfile::tempdir().unwrap();
    let broken = b_dir.path().join(PLUGIN);
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::copy(
        fixtures_dir().join(PLUGIN).join("plugin.toml"),
        broken.join("plugin.toml"),
    )
    .unwrap();
    let b = a
        .spawn_replica(SpawnOptions {
            plugins_dir: Some(b_dir.path().to_path_buf()),
            allow_plugin_activation_failures: true,
            ..Default::default()
        })
        .await;

    assert!(matches!(status(&b, PLUGIN), Some(PluginStatus::Failed(_))));
    let row =
        a.db.query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!("SELECT COUNT(*)::bigint AS n FROM plugin_timer WHERE plugin_id = '{PLUGIN}'"),
        ))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        row.try_get::<i64>("", "n").unwrap(),
        1,
        "B's local load failure must not delete the fleet's timers"
    );
    assert!(
        plugin_lifecycle::not_ready(&b.state)
            .iter()
            .any(|p| p.id == PLUGIN),
        "the failure must be visible in readiness"
    );
}

/// Any replica may claim a due timer. One that does not have the plugin
/// loaded must leave it for one that does, instead of dropping it.
#[tokio::test(flavor = "multi_thread")]
async fn a_replica_without_the_plugin_leaves_due_timers_for_one_that_has_it() {
    use server::dispatcher::plugin_timer::{TimerConfig, tick_once};

    let a = TestApp::spawn_with_plugins().await;
    let b_dir = tempfile::tempdir().unwrap();
    let b = a
        .spawn_replica(SpawnOptions {
            plugins_dir: Some(b_dir.path().to_path_buf()),
            allow_plugin_activation_failures: true,
            ..Default::default()
        })
        .await;
    let fire_at_ms = chrono::Utc::now().timestamp_millis();
    let res = a
        .post_without_token(
            &routes::plugin_proxy(PLUGIN, "timer/schedule"),
            &json!({ "key": "k", "fire_at_ms": fire_at_ms, "payload": "{}" }),
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    let config = TimerConfig::default();
    let on_b = tick_once(&b.state, &config).await.unwrap();
    assert_eq!(on_b.claimed, 0, "B cannot deliver it, so must not claim it");
    let on_a = tick_once(&a.state, &config).await.unwrap();
    assert_eq!(on_a.claimed, 1, "A still finds the timer and delivers it");
}

/// The claim fiber of a replica that has no handler for a submission's
/// contest type leaves the submission `Queued` for a replica that has one,
/// instead of claiming it only to fail it with `PLUGIN_NOT_LOADED`.
#[tokio::test(flavor = "multi_thread")]
async fn a_replica_without_the_contest_type_leaves_queued_work_for_one_that_has_it() {
    use common::SubmissionStatus;
    use sea_orm::{EntityTrait, Set};
    use server::entity::submission;

    let a = TestApp::spawn().await;
    let b = a.spawn_replica(SpawnOptions::default()).await;
    let token = admin(&a).await;
    let problem_id = a.create_problem(&token, "Fleet claim").await;
    let user_id = {
        use sea_orm::{ColumnTrait, QueryFilter};
        server::entity::user::Entity::find()
            .filter(server::entity::user::Column::Username.eq("fleet_admin"))
            .one(&a.db)
            .await
            .unwrap()
            .unwrap()
            .id
    };
    // Only A can judge this contest type (B's plugin set lacks it).
    a.state
        .registries
        .contest_type_registry
        .write()
        .await
        .insert(
            "fleet-only".into(),
            server::registry::ContestTypeHandlers {
                plugin_id: "stand-in".into(),
                submission_fn: "noop".into(),
                code_run_fn: "noop".into(),
                submission_admission: false,
                follows_contest_clock: false,
            },
        );
    // A publishes what it can judge (its report row).
    plugin_lifecycle::reconcile(&a.state).await.unwrap();
    let queued = |contest_type: &'static str| submission::ActiveModel {
        files: Set(json!([{ "filename": "main.cpp", "content": "int main() {}" }])),
        language: Set("cpp".into()),
        user_id: Set(user_id),
        problem_id: Set(problem_id),
        contest_id: Set(None),
        contest_type: Set(contest_type.into()),
        status: Set(SubmissionStatus::Queued),
        judge_epoch: Set(0),
        // Long queued (a backlog, or a rejudge keeping its original
        // created_at): no age makes B take work A can judge.
        created_at: Set(chrono::Utc::now() - chrono::Duration::hours(2)),
        ..Default::default()
    };
    let row = a.insert_submission(queued("fleet-only")).await;
    // A type no live replica can judge: someone must take it and fail it.
    let orphan = a.insert_submission(queued("nobody-has-this")).await;

    server::dispatcher::claim::claim_once(&b.state, "replica-b", 32, 0)
        .await
        .unwrap();
    let after_b = a.current_judgement(row.id).await;
    assert_eq!(after_b.status, SubmissionStatus::Queued);
    assert_eq!(after_b.owner_server_id, None, "B must not claim it");
    let orphan = a.current_judgement(orphan.id).await;
    assert_eq!(
        orphan.owner_server_id.as_deref(),
        Some("replica-b"),
        "work no replica can judge is still taken (and failed visibly)"
    );

    server::dispatcher::claim::claim_once(&a.state, "replica-a", 32, 0)
        .await
        .unwrap();
    let after_a = a.current_judgement(row.id).await;
    assert_eq!(after_a.owner_server_id.as_deref(), Some("replica-a"));
}

fn find<'a>(list: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == id)
        .unwrap_or_else(|| panic!("{id} listed: {list}"))
}

/// The admin plugin list reports a plugin failing on one replica as failing
/// fleet-wide, with that replica's error, whichever replica serves the
/// request; a reload through any replica is the retry, and a plugin broken on
/// the serving replica can still be turned off.
#[tokio::test(flavor = "multi_thread")]
async fn admin_list_aggregates_each_replicas_load_state() {
    let a = TestApp::spawn_with_plugins().await;
    let b_dir = tempfile::tempdir().unwrap();
    let broken = b_dir.path().join(PLUGIN);
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::copy(
        fixtures_dir().join(PLUGIN).join("plugin.toml"),
        broken.join("plugin.toml"),
    )
    .unwrap();
    let b = a
        .spawn_replica(SpawnOptions {
            plugins_dir: Some(b_dir.path().to_path_buf()),
            allow_plugin_activation_failures: true,
            ..Default::default()
        })
        .await;
    let token = admin(&a).await;
    // A reports before B's failure existed; let it re-report.
    plugin_lifecycle::reconcile(&a.state).await.unwrap();

    for (via, app) in [("A", &a), ("B", &b)] {
        let res = app.get_with_token(routes::ADMIN_PLUGINS, &token).await;
        assert_eq!(res.status, 200, "{}", res.text);
        let p = find(&res.body, PLUGIN);
        assert_eq!(p["enabled"], true, "via {via}: {p}");
        let fleet = &p["fleet"];
        assert_eq!(fleet["state"], "failed", "via {via}: {fleet}");
        assert_eq!(fleet["replicas_total"], 2, "via {via}: {fleet}");
        assert_eq!(fleet["replicas_failed"], 1, "via {via}: {fleet}");
        assert_eq!(fleet["replicas_loaded"], 1, "via {via}: {fleet}");
        let b_entry = fleet["replicas"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["status"] == "failed")
            .unwrap_or_else(|| panic!("a failed replica: {fleet}"));
        assert_eq!(b_entry["server_id"], b.state.config.server.id.as_str());
        assert!(
            b_entry["error"].as_str().is_some_and(|e| !e.is_empty()),
            "{b_entry}"
        );
        assert!(b_entry["retry_at"].is_string(), "{b_entry}");
    }
    let detail = a
        .get_with_token(&routes::admin_plugin_details(PLUGIN), &token)
        .await;
    assert_eq!(detail.body["fleet"]["state"], "failed", "{}", detail.text);

    // Fix B's files, then retry through A: the reload bumps the generation,
    // so B retries at once instead of waiting out its backoff.
    copy_dir(&fixtures_dir().join(PLUGIN), &broken);
    let res = a
        .post_with_token(&routes::admin_plugin_reload(PLUGIN), &json!({}), &token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    plugin_lifecycle::reconcile(&b.state).await.unwrap();
    let res = a.get_with_token(routes::ADMIN_PLUGINS, &token).await;
    let fleet = &find(&res.body, PLUGIN)["fleet"];
    assert_eq!(fleet["state"], "loaded", "{fleet}");
    assert_eq!(fleet["replicas_loaded"], 2, "{fleet}");
}

/// Disable is keyed on the desired state, so it works through a replica
/// where the plugin failed to load.
#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_broken_on_the_serving_replica_can_still_be_disabled() {
    let a = TestApp::spawn_with_plugins().await;
    let b_dir = tempfile::tempdir().unwrap();
    let b = a
        .spawn_replica(SpawnOptions {
            plugins_dir: Some(b_dir.path().to_path_buf()),
            allow_plugin_activation_failures: true,
            ..Default::default()
        })
        .await;
    let token = admin(&a).await;
    let res = b
        .post_with_token(&routes::admin_plugin_disable(PLUGIN), &json!({}), &token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    plugin_lifecycle::reconcile(&a.state).await.unwrap();
    assert_eq!(status(&a, PLUGIN), Some(PluginStatus::Unloaded));
}

/// A reload published by a peer must never turn a working plugin into a
/// failed one: if the new version cannot load here, the old one keeps serving
/// and the replica reports itself outdated.
#[tokio::test(flavor = "multi_thread")]
async fn a_peer_reload_that_fails_here_keeps_the_previous_version_serving() {
    let a = TestApp::spawn_with_plugins().await;
    let b_dir = tempfile::tempdir().unwrap();
    copy_dir(&fixtures_dir().join(PLUGIN), &b_dir.path().join(PLUGIN));
    let b = a
        .spawn_replica(SpawnOptions {
            plugins_dir: Some(b_dir.path().to_path_buf()),
            allow_plugin_activation_failures: true,
            ..Default::default()
        })
        .await;
    let token = admin(&a).await;
    assert_eq!(status(&b, PLUGIN), Some(PluginStatus::Loaded));

    // B's copy breaks (say, a half-finished file sync), then A reloads.
    std::fs::remove_file(b_dir.path().join(PLUGIN).join("server_plugin.wasm")).unwrap();
    let res = a
        .post_with_token(&routes::admin_plugin_reload(PLUGIN), &json!({}), &token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    plugin_lifecycle::reconcile(&b.state).await.unwrap();

    assert_eq!(
        status(&b, PLUGIN),
        Some(PluginStatus::Loaded),
        "B must keep the version it had"
    );
    let route = routes::plugin_proxy_with_query(PLUGIN, "reflect/123", "page=1");
    let res = b.get_without_token(&route).await;
    assert_eq!(
        res.status, 200,
        "the old version still serves on B: {}",
        res.text
    );

    let res = a.get_with_token(routes::ADMIN_PLUGINS, &token).await;
    let fleet = &find(&res.body, PLUGIN)["fleet"];
    assert_eq!(fleet["state"], "failed", "{fleet}");
    let b_entry = fleet["replicas"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["server_id"] == b.state.config.server.id.as_str())
        .unwrap();
    assert_eq!(b_entry["status"], "outdated", "{b_entry}");
    assert!(
        b_entry["error"].as_str().is_some_and(|e| !e.is_empty()),
        "{b_entry}"
    );
}

/// A Reload served by a replica that has not yet seen another admin's
/// disable must not quietly re-enable the plugin fleet-wide.
#[tokio::test(flavor = "multi_thread")]
async fn a_reload_never_re_enables_a_plugin_disabled_through_a_peer() {
    let a = TestApp::spawn_with_plugins().await;
    let b = a.spawn_replica(SpawnOptions::default()).await;
    let token = admin(&a).await;

    let res = a
        .post_with_token(&routes::admin_plugin_disable(PLUGIN), &json!({}), &token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    // B has not reconciled yet: it still has the plugin loaded and enabled.
    let res = b
        .post_with_token(&routes::admin_plugin_reload(PLUGIN), &json!({}), &token)
        .await;
    assert_eq!(res.status, 409, "{}", res.text);

    use sea_orm::EntityTrait;
    let row = server::entity::plugin::Entity::find_by_id(PLUGIN.to_string())
        .one(&a.db)
        .await
        .unwrap()
        .unwrap();
    assert!(!row.is_enabled, "the disable must stand");
}

/// Peers reload whatever is on their own disk, so each publish records what
/// the serving replica loaded. A replica whose files differ is flagged, and
/// never swaps a running version for them.
#[tokio::test(flavor = "multi_thread")]
async fn a_replica_with_different_files_is_flagged_and_keeps_its_running_version() {
    let a = TestApp::spawn_with_plugins().await;
    let token = admin(&a).await;
    // Publish A's files as the fleet's version.
    let res = a
        .post_with_token(&routes::admin_plugin_reload(PLUGIN), &json!({}), &token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    // B's copy loads fine but is not the same plugin build.
    let b_dir = tempfile::tempdir().unwrap();
    let b_plugin = b_dir.path().join(PLUGIN);
    copy_dir(&fixtures_dir().join(PLUGIN), &b_plugin);
    let manifest = std::fs::read_to_string(b_plugin.join("plugin.toml")).unwrap();
    let patched = manifest.replacen("version = \"", "version = \"9", 1);
    assert_ne!(manifest, patched, "the fixture declares a version");
    std::fs::write(b_plugin.join("plugin.toml"), patched).unwrap();
    let b = a
        .spawn_replica(SpawnOptions {
            plugins_dir: Some(b_dir.path().to_path_buf()),
            allow_plugin_activation_failures: true,
            ..Default::default()
        })
        .await;
    let b_id = b.state.config.server.id.clone();
    let b_status = |body: &serde_json::Value| {
        find(body, PLUGIN)["fleet"]["replicas"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["server_id"] == b_id.as_str())
            .cloned()
            .unwrap()
    };

    // Nothing was running on B, so it serves its files, flagged.
    assert_eq!(status(&b, PLUGIN), Some(PluginStatus::Loaded));
    plugin_lifecycle::reconcile(&a.state).await.unwrap();
    let res = a.get_with_token(routes::ADMIN_PLUGINS, &token).await;
    let entry = b_status(&res.body);
    assert_eq!(entry["status"], "mismatched", "{entry}");
    assert!(
        entry["error"].as_str().unwrap().contains("differ"),
        "{entry}"
    );
    assert_eq!(find(&res.body, PLUGIN)["fleet"]["state"], "failed");

    // Another reload of A's version: B keeps what it runs, now outdated.
    let res = a
        .post_with_token(&routes::admin_plugin_reload(PLUGIN), &json!({}), &token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    plugin_lifecycle::reconcile(&b.state).await.unwrap();
    assert_eq!(status(&b, PLUGIN), Some(PluginStatus::Loaded));
    let res = a.get_with_token(routes::ADMIN_PLUGINS, &token).await;
    assert_eq!(b_status(&res.body)["status"], "outdated");

    // Bring B's files in line: the next retry picks the version up.
    copy_dir(&fixtures_dir().join(PLUGIN), &b_plugin);
    let res = b
        .post_with_token(&routes::admin_plugin_reload(PLUGIN), &json!({}), &token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    plugin_lifecycle::reconcile(&a.state).await.unwrap();
    let res = a.get_with_token(routes::ADMIN_PLUGINS, &token).await;
    assert_eq!(
        find(&res.body, PLUGIN)["fleet"]["state"],
        "loaded",
        "{}",
        res.text
    );
}

/// A visibility plugin that is enabled but cannot run on this replica (here:
/// its files are missing, so there is no manifest) fails closed for what it
/// governs, as recorded by the replica that loaded it, and only for that:
/// those contests' submissions are withheld as unavailable, contests of other
/// types are untouched.
#[tokio::test(flavor = "multi_thread")]
async fn a_missing_visibility_plugin_fails_closed_only_for_its_contest_types() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    let a = TestApp::spawn_with_plugins().await;
    let b_dir = tempfile::tempdir().unwrap();
    let b = a
        .spawn_replica(SpawnOptions {
            plugins_dir: Some(b_dir.path().to_path_buf()),
            allow_plugin_activation_failures: true,
            ..Default::default()
        })
        .await;
    let token = admin(&a).await;
    let outsider = a.create_authenticated_user("outsider", "pass1234").await;
    let governed = a.create_contest(&token, "Governed", true, true).await;
    let other = a.create_contest(&token, "Other", true, true).await;

    // The plugin, when it last loaded, registered the `fleet-only` type.
    for sql in [
        format!(
            "UPDATE plugin SET governs = '{{\"visibility\": true, \"contest_types\": [\"fleet-only\"], \"problem_types\": [], \"checker_formats\": [], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}}' \
             WHERE id = '{PLUGIN}'"
        ),
        // The replica that loaded the plugin registered the type, so it
        // reports the type loaded.
        format!(
            "UPDATE plugin_replica SET provides = jsonb_set(\
               COALESCE(provides::jsonb, '{{\"contest_types\": {{}}}}'::jsonb), \
               '{{contest_types,fleet-only}}', '[\"{PLUGIN}\"]') \
             WHERE plugins::jsonb -> '{PLUGIN}' ->> 'status' = 'loaded'"
        ),
        format!("UPDATE contest SET contest_type = 'fleet-only' WHERE id = {governed}"),
    ] {
        a.db.execute_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .unwrap();
    }
    plugin_lifecycle::reconcile(&b.state).await.unwrap();

    let res = b
        .get_with_token(&routes::contest(governed), &outsider)
        .await;
    assert_eq!(res.status, 200, "a contest is a host record: {}", res.text);
    // Replica a serves the plugin: b lacks it, by name.
    assert_eq!(
        res.body["plugin_outage"],
        json!({"state": "not_loaded_here", "plugin_id": PLUGIN})
    );
    let res = b.get_with_token(&routes::contest(other), &outsider).await;
    assert_eq!(res.status, 200, "outside the plugin's scope: {}", res.text);
}

/// A disabled visibility plugin still governs the contest types it
/// registered: their contests' submissions are listed with their outcome
/// withheld, never served without the plugin's masks (a frozen scoreboard's
/// verdicts). Contests of other types stay readable.
#[tokio::test(flavor = "multi_thread")]
async fn a_disabled_visibility_plugin_fails_closed_for_its_contest_types() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    let a = TestApp::spawn_with_plugins().await;
    let token = admin(&a).await;
    let outsider = a.create_authenticated_user("outsider", "pass1234").await;
    let governed = a.create_contest(&token, "Governed", true, true).await;
    let other = a.create_contest(&token, "Other", true, true).await;
    let res = a
        .post_with_token(&routes::admin_plugin_disable(PLUGIN), &json!({}), &token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    for sql in [
        format!(
            "UPDATE plugin SET governs = '{{\"visibility\": true, \"contest_types\": [\"fleet-only\"], \"problem_types\": [], \"checker_formats\": [], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}}' \
             WHERE id = '{PLUGIN}'"
        ),
        // The replica that loaded the plugin registered the type, so it
        // reports the type loaded.
        format!(
            "UPDATE plugin_replica SET provides = jsonb_set(\
               COALESCE(provides::jsonb, '{{\"contest_types\": {{}}}}'::jsonb), \
               '{{contest_types,fleet-only}}', '[\"{PLUGIN}\"]') \
             WHERE plugins::jsonb -> '{PLUGIN}' ->> 'status' = 'loaded'"
        ),
        format!("UPDATE contest SET contest_type = 'fleet-only' WHERE id = {governed}"),
    ] {
        a.db.execute_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .unwrap();
    }
    plugin_lifecycle::reconcile(&a.state).await.unwrap();

    let res = a
        .get_with_token(&routes::contest(governed), &outsider)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body["plugin_outage"],
        json!({"state": "disabled", "plugin_id": PLUGIN})
    );
    let res = a
        .get_with_token(&routes::contest_submissions(other), &outsider)
        .await;
    assert_eq!(res.status, 200, "outside the plugin's scope: {}", res.text);
}

/// A contest type stays served while any plugin that provides it is enabled,
/// by one rule for submissions, the claim and reads: a disabled visibility
/// plugin of the type withholds nothing once another provider is enabled.
#[tokio::test(flavor = "multi_thread")]
async fn a_type_another_enabled_plugin_provides_is_not_withheld_by_a_disabled_one() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    let a = TestApp::spawn_with_plugins().await;
    let token = admin(&a).await;
    let outsider = a.create_authenticated_user("outsider", "pass1234").await;
    let governed = a.create_contest(&token, "Governed", true, true).await;
    let problem_id: i32 =
        a.db.query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "INSERT INTO problem (title, content, time_limit, memory_limit, problem_type, \
             default_contest_type, checker_format, is_public, show_test_details, created_at, updated_at) \
             VALUES ('p', 'c', 1000, 262144, 'standard', 'standard', 'exact', TRUE, FALSE, NOW(), NOW()) \
             RETURNING id",
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "id")
        .unwrap();
    a.add_problem_to_contest(governed, problem_id, &token).await;
    let res = a
        .post_with_token(&routes::admin_plugin_disable(PLUGIN), &json!({}), &token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    for sql in [
        format!(
            "UPDATE plugin SET governs = '{{\"visibility\": true, \"contest_types\": [\"fleet-only\"], \"problem_types\": [], \"checker_formats\": [], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}}' \
             WHERE id = '{PLUGIN}'"
        ),
        // Another plugin provides the same type and is enabled.
        "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) VALUES \
         ('second-provider', TRUE, 1, NOW(), '{\"visibility\": false, \"contest_types\": [\"fleet-only\"], \"problem_types\": [], \"checker_formats\": [], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}')"
            .to_string(),
        // The replica that loaded the plugin registered the type, so it
        // reports the type loaded.
        format!(
            "UPDATE plugin_replica SET provides = jsonb_set(\
               COALESCE(provides::jsonb, '{{\"contest_types\": {{}}}}'::jsonb), \
               '{{contest_types,fleet-only}}', '[\"{PLUGIN}\"]') \
             WHERE plugins::jsonb -> '{PLUGIN}' ->> 'status' = 'loaded'"
        ),
        format!("UPDATE contest SET contest_type = 'fleet-only' WHERE id = {governed}"),
    ] {
        a.db.execute_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .unwrap();
    }
    // ...and serves it on this replica.
    a.state
        .registries
        .contest_type_registry
        .write()
        .await
        .insert(
            "fleet-only".into(),
            server::registry::ContestTypeHandlers {
                plugin_id: "second-provider".into(),
                submission_fn: "noop".into(),
                code_run_fn: "noop".into(),
                submission_admission: false,
                follows_contest_clock: false,
            },
        );
    plugin_lifecycle::reconcile(&a.state).await.unwrap();

    assert_eq!(
        a.state
            .plugin_lifecycle
            .disabled_provider(server::providers::Provided::ContestType, "fleet-only"),
        None
    );
    let res = a
        .get_with_token(&routes::contest(governed), &outsider)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(
        res.body["plugin_outage"].is_null(),
        "nothing withheld: {}",
        res.text
    );
    let res = a
        .get_with_token(&routes::contest_problem(governed, problem_id), &outsider)
        .await;
    assert_eq!(res.status, 200, "readable, not withheld: {}", res.text);
    let res = a
        .post_with_token(
            &routes::contest_problem_submissions(governed, problem_id),
            &json!({
                "files": [{"filename": "main.cpp", "content": "int main() {}"}],
                "language": "cpp",
            }),
            &outsider,
        )
        .await;
    assert_ne!(
        res.body["code"], "CONTEST_TYPE_DISABLED",
        "the type is open: {}",
        res.text
    );
}

/// What depends on a plugin comes from the contest types it recorded fleet-wide
/// when it last loaded, so the answer is the same whether it is enabled or
/// disabled.
#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_lists_its_running_contests_while_disabled() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    let a = TestApp::spawn_with_plugins().await;
    let token = admin(&a).await;
    let running = a.create_contest(&token, "Running", true, true).await;
    for sql in [
        format!(
            "UPDATE plugin SET governs = '{{\"visibility\": false, \"contest_types\": [\"fleet-only\"], \"problem_types\": [], \"checker_formats\": [], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}}' \
             WHERE id = '{PLUGIN}'"
        ),
        format!("UPDATE contest SET contest_type = 'fleet-only' WHERE id = {running}"),
    ] {
        a.db.execute_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .unwrap();
    }
    plugin_lifecycle::reconcile(&a.state).await.unwrap();
    let dependents = async || {
        let res = a
            .get_with_token(&routes::admin_plugin_dependents(PLUGIN), &token)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        res.body["running_contests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(dependents().await, vec![i64::from(running)]);

    let res = a
        .post_with_token(&routes::admin_plugin_disable(PLUGIN), &json!({}), &token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(dependents().await, vec![i64::from(running)]);
}

/// A contest submission served by a replica with no handler for the contest's
/// type is rejected with a retryable 503, never inserted without the
/// plugin's admission check (the handler owns admission).
#[tokio::test(flavor = "multi_thread")]
async fn a_contest_submission_without_a_local_handler_is_a_retryable_503() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    let a = TestApp::spawn().await;
    let token = admin(&a).await;
    let problem_id = a.create_problem(&token, "No handler here").await;
    let contest_id = a.create_contest(&token, "Unhandled", true, true).await;
    a.add_problem_to_contest(contest_id, problem_id, &token)
        .await;
    a.db.execute_raw(Statement::from_string(
        DbBackend::Postgres,
        format!("UPDATE contest SET contest_type = 'not-on-this-replica' WHERE id = {contest_id}"),
    ))
    .await
    .unwrap();

    let res = a
        .post_with_token(
            &routes::contest_problem_submissions(contest_id, problem_id),
            &json!({
                "files": [{"filename": "main.cpp", "content": "int main() {}"}],
                "language": "cpp",
            }),
            &token,
        )
        .await;
    assert_eq!(res.status, 503, "{}", res.text);
    assert_eq!(res.body["code"], "CONTEST_TYPE_UNAVAILABLE", "{}", res.text);
    assert!(res.headers.contains_key("retry-after"));
    use sea_orm::{EntityTrait, PaginatorTrait};
    assert_eq!(
        server::entity::submission::Entity::find()
            .count(&a.db)
            .await
            .unwrap(),
        0,
        "nothing was inserted"
    );
}

/// What a visibility plugin a peer enforces and this replica lacks governs
/// includes resources reached outside its contests' routes: a problem that
/// belongs to a governed contest is just as unavailable through the
/// standalone problem route. A problem in no governed contest stays readable.
#[tokio::test(flavor = "multi_thread")]
async fn a_missing_visibility_plugin_also_hides_its_contests_problems_outside_the_contest() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    // No plugin loads on these two (so plain problems can be created); the
    // fleet has the plugin enabled, recorded as governing `fleet-only`, and a
    // live peer serves it.
    let a = TestApp::spawn().await;
    let b_dir = tempfile::tempdir().unwrap();
    let b = a
        .spawn_replica(SpawnOptions {
            plugins_dir: Some(b_dir.path().to_path_buf()),
            allow_plugin_activation_failures: true,
            ..Default::default()
        })
        .await;
    let token = admin(&a).await;
    let outsider = a.create_authenticated_user("outsider", "pass1234").await;
    let governed = a.create_contest(&token, "Governed", true, true).await;
    let in_contest = a.create_problem(&token, "In a governed contest").await;
    a.add_problem_to_contest(governed, in_contest, &token).await;
    let standalone = a.create_problem(&token, "Standalone").await;

    for sql in [
        format!(
            "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) VALUES \
             ('{PLUGIN}', TRUE, 1, NOW(), \
              '{{\"visibility\": true, \"contest_types\": [\"fleet-only\"], \"problem_types\": [], \"checker_formats\": [], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": [\"problem\"]}}')"
        ),
        // The replica that loaded the plugin registered the type, so it
        // reports the type loaded.
        format!(
            "UPDATE plugin_replica SET provides = jsonb_set(\
               COALESCE(provides::jsonb, '{{\"contest_types\": {{}}}}'::jsonb), \
               '{{contest_types,fleet-only}}', '[\"{PLUGIN}\"]') \
             WHERE plugins::jsonb -> '{PLUGIN}' ->> 'status' = 'loaded'"
        ),
        format!("UPDATE contest SET contest_type = 'fleet-only' WHERE id = {governed}"),
        format!(
            "INSERT INTO plugin_replica (server_id, plugins, provides, state_at, heartbeat_at) \
             VALUES ('a-peer', '{{\"{PLUGIN}\": {{\"status\": \"loaded\", \"generation\": 1}}}}', \
                     '{{\"contest_types\": {{\"fleet-only\": [\"{PLUGIN}\"]}}}}', NOW(), NOW())"
        ),
    ] {
        a.db.execute_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .unwrap();
    }
    plugin_lifecycle::reconcile(&b.state).await.unwrap();

    let res = a
        .get_with_token(&routes::problem(standalone), &outsider)
        .await;
    assert_eq!(
        res.status, 200,
        "control: problems are readable here: {}",
        res.text
    );
    let res = b
        .get_with_token(&routes::problem(in_contest), &outsider)
        .await;
    assert_eq!(res.status, 503, "the plugin governs it: {}", res.text);
    let res = b
        .get_with_token(&routes::problem(standalone), &outsider)
        .await;
    assert_eq!(res.status, 200, "outside the plugin's scope: {}", res.text);
}

/// A dispatch refused because this server is shutting down is not a judging
/// failure: the submission stays in flight (no verdict, no retry spent) and
/// is released for a peer to re-dispatch.
#[tokio::test(flavor = "multi_thread")]
async fn a_dispatch_refused_at_shutdown_leaves_the_submission_for_a_peer() {
    use common::SubmissionStatus;
    use sea_orm::{EntityTrait, Set};
    use server::entity::submission;

    let a = TestApp::spawn_with_plugins().await;
    let token = admin(&a).await;
    let user_id = a.get_with_token(routes::ME, &token).await.id();
    // A contest type judged by a real plugin call (through the call gate).
    a.state
        .registries
        .contest_type_registry
        .write()
        .await
        .insert(
            "gated".into(),
            server::registry::ContestTypeHandlers {
                plugin_id: PLUGIN.into(),
                submission_fn: "reflect".into(),
                code_run_fn: "reflect".into(),
                submission_admission: false,
                follows_contest_clock: false,
            },
        );
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    a.db.execute_raw(Statement::from_string(
        DbBackend::Postgres,
        "INSERT INTO problem (title, content, time_limit, memory_limit, problem_type, \
         default_contest_type, checker_format, is_public, show_test_details, created_at, updated_at) \
         VALUES ('p', 'c', 1000, 262144, 'standard', 'standard', 'exact', TRUE, FALSE, NOW(), NOW())",
    ))
    .await
    .unwrap();
    let problem_id: i32 =
        a.db.query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT MAX(id) AS id FROM problem",
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "id")
        .unwrap();
    let row = a
        .insert_submission(submission::ActiveModel {
            files: Set(json!([{ "filename": "main.cpp", "content": "int main() {}" }])),
            language: Set("cpp".into()),
            user_id: Set(user_id),
            problem_id: Set(problem_id),
            contest_id: Set(None),
            contest_type: Set("gated".into()),
            created_at: Set(chrono::Utc::now()),
            ..Default::default()
        })
        .await;

    // Shutdown has begun: the gate refuses new plugin calls.
    a.state
        .plugins
        .call_gate()
        .expect("server manager gates calls")
        .close();
    server::dispatcher::claim::claim_once(&a.state, "stopping", 32, 0)
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;

    let sub = submission::Entity::find_by_id(row.id)
        .one(&a.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        sub.status,
        SubmissionStatus::Pending,
        "still in flight: {sub:?}"
    );
    assert_eq!(sub.error_code, None, "no failure recorded: {sub:?}");
    let released = server::services::judging::release_leases(&a.db, "stopping")
        .await
        .unwrap();
    assert_eq!(released.judgements, 1, "requeued for a peer to claim");
}

/// Any live replica's stuck-job detector recovers stuck work, whatever it has
/// loaded: taking work back to the queue runs nothing, and the claim, not the
/// recovery, leaves it to a replica that can judge it. Here B, which has no
/// provider of the work's contest type, recovers it.
#[tokio::test(flavor = "multi_thread")]
async fn the_stuck_detector_recovers_work_any_replica_can_run() {
    use common::SubmissionStatus;
    use sea_orm::Set;
    use server::entity::submission;

    let a = TestApp::spawn().await;
    let b = a.spawn_replica(SpawnOptions::default()).await;
    let token = admin(&a).await;
    let problem_id = a.create_problem(&token, "Stuck").await;
    let user_id = a.get_with_token(routes::ME, &token).await.id();
    a.state
        .registries
        .contest_type_registry
        .write()
        .await
        .insert(
            "fleet-only".into(),
            server::registry::ContestTypeHandlers {
                plugin_id: "stand-in".into(),
                submission_fn: "noop".into(),
                code_run_fn: "noop".into(),
                submission_admission: false,
                follows_contest_clock: false,
            },
        );
    plugin_lifecycle::reconcile(&a.state).await.unwrap();
    // Owned by a dead server and dispatched long ago: past the in-flight cap,
    // so the detector recovers it directly.
    let long_ago = chrono::Utc::now() - chrono::Duration::hours(5);
    let row = a
        .insert_submission(submission::ActiveModel {
            files: Set(json!([{ "filename": "main.cpp", "content": "int main() {}" }])),
            language: Set("cpp".into()),
            user_id: Set(user_id),
            problem_id: Set(problem_id),
            contest_id: Set(None),
            contest_type: Set("fleet-only".into()),
            created_at: Set(long_ago),
            ..Default::default()
        })
        .await;
    a.put_in_flight(
        row.id,
        SubmissionStatus::Running,
        "dead-server",
        Some(long_ago),
        Some(long_ago),
    )
    .await;
    let dlq = a.state.config.mq.dlq.clone();
    let reload = async || a.current_judgement(row.id).await;

    server::dlq::detect_stuck_jobs_once(&b.state, &dlq)
        .await
        .unwrap();
    let after_b = reload().await;
    assert_ne!(after_b.judge_epoch, 0, "B recovers it: {after_b:?}");
    assert_eq!(after_b.status, SubmissionStatus::Queued);
    assert_eq!(after_b.owner_server_id, None);
}

/// Once shutdown has retired this replica's row, nothing may write it back
/// (a ghost replica would count as live for a minute).
#[tokio::test(flavor = "multi_thread")]
async fn a_retired_replica_row_stays_retired() {
    use sea_orm::{EntityTrait, PaginatorTrait};

    let a = TestApp::spawn().await;
    let id = a.state.config.server.id.clone();
    let rows = || async {
        server::entity::plugin_replica::Entity::find()
            .count(&a.db)
            .await
            .unwrap()
    };
    plugin_lifecycle::reconcile(&a.state).await.unwrap();
    assert_eq!(rows().await, 1);

    // Shutdown order: stop the lifecycle, then retire the row.
    plugin_lifecycle::stop(&a.state).await;
    server::plugin_fleet::retire(&a.db, &id).await.unwrap();
    // A reconcile tick that would otherwise write (the report changed).
    a.state
        .registries
        .contest_type_registry
        .write()
        .await
        .insert(
            "late".into(),
            server::registry::ContestTypeHandlers {
                plugin_id: "stand-in".into(),
                submission_fn: "noop".into(),
                code_run_fn: "noop".into(),
                submission_admission: false,
                follows_contest_clock: false,
            },
        );
    plugin_lifecycle::reconcile(&a.state).await.unwrap();
    assert_eq!(rows().await, 0, "no ghost row after retire");
}

/// During a SIGTERM, an evaluator's running call can make a nested host call
/// (language resolution) back into a plugin; refusing it would fail the
/// judgement. A call made from inside an admitted call
/// (the same blocking thread, bridged with `block_on`, as host functions do)
/// is admitted after close; a fresh call is refused with `ShuttingDown`.
#[tokio::test(flavor = "multi_thread")]
async fn a_nested_plugin_call_is_admitted_while_shutdown_drains() {
    use plugin_core::call_gate::ThreadInCall;
    use plugin_core::error::PluginError;

    let a = TestApp::spawn_with_plugins().await;
    let plugins = a.state.plugins.clone();
    let gate = plugins
        .call_gate()
        .expect("server manager gates calls")
        .clone();
    let input = || serde_json::to_vec(&json!({})).unwrap();

    let nested = tokio::task::spawn_blocking({
        let plugins = plugins.clone();
        let gate = gate.clone();
        move || {
            // The outer call's blocking closure: admitted, then shutdown begins.
            let _outer = gate.enter().expect("admitted before close");
            let _in_call = ThreadInCall::enter();
            gate.close();
            tokio::runtime::Handle::current().block_on(plugins.call_raw(
                PLUGIN,
                "reflect",
                input(),
                plugins.get_config().background_call(),
            ))
        }
    })
    .await
    .unwrap();
    assert!(
        !matches!(nested, Err(PluginError::ShuttingDown)),
        "the nested call must not be refused: {nested:?}"
    );

    let fresh = plugins
        .call_raw(
            PLUGIN,
            "reflect",
            input(),
            plugins.get_config().background_call(),
        )
        .await;
    assert!(matches!(fresh, Err(PluginError::ShuttingDown)), "{fresh:?}");
}

/// The heartbeat keeps a replica's row live without rewriting its report,
/// and never brings back a row shutdown retired.
#[tokio::test(flavor = "multi_thread")]
async fn the_heartbeat_touches_only_the_rows_liveness() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    let a = TestApp::spawn_with_options(SpawnOptions {
        no_heartbeat: true,
        ..Default::default()
    })
    .await;
    let id = a.state.config.server.id.clone();
    plugin_lifecycle::reconcile(&a.state).await.unwrap();
    a.db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE plugin_replica SET heartbeat_at = NOW() - INTERVAL '1 hour', \
                state_at = NOW() - INTERVAL '1 hour' WHERE server_id = $1",
        [id.clone().into()],
    ))
    .await
    .unwrap();
    let ages = || async {
        let row =
            a.db.query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT heartbeat_at > NOW() - INTERVAL '1 minute' AS live, \
                        state_at > NOW() - INTERVAL '1 minute' AS state_fresh \
                   FROM plugin_replica WHERE server_id = $1",
                [id.clone().into()],
            ))
            .await
            .unwrap()?;
        Some((
            row.try_get::<bool>("", "live").unwrap(),
            row.try_get::<bool>("", "state_fresh").unwrap(),
        ))
    };
    assert_eq!(ages().await, Some((false, false)));

    server::plugin_fleet::heartbeat(&a.db, &id).await.unwrap();
    assert_eq!(ages().await, Some((true, false)), "live, report untouched");

    server::plugin_fleet::retire(&a.db, &id).await.unwrap();
    server::plugin_fleet::heartbeat(&a.db, &id).await.unwrap();
    assert_eq!(ages().await, None, "a retired row stays retired");
}

/// A problem type whose every evaluator plugin is disabled fleet-wide closes
/// its problems as a disabled contest type closes its contests: a new
/// submission or code run is refused with `PLUGIN_DISABLED`, since accepting
/// it would only park it, and the overview counts the parked work.
#[tokio::test(flavor = "multi_thread")]
async fn work_on_a_problem_type_whose_evaluator_is_disabled_is_refused_and_parked() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    let a = TestApp::spawn().await;
    let token = admin(&a).await;
    let user = a
        .create_authenticated_user("evaluator_user", "pass1234")
        .await;
    let problem_id = a.create_problem(&token, "Evaluated").await;
    for sql in [
        "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) VALUES \
         ('evaluator-off', FALSE, 1, NOW(), \
          '{\"visibility\": false, \"contest_types\": [], \"problem_types\": [\"evaluated-x\"], \"checker_formats\": [], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}')"
            .to_string(),
        format!(
            "UPDATE problem SET problem_type = 'evaluated-x', is_public = TRUE WHERE id = {problem_id}"
        ),
    ] {
        a.db.execute_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .unwrap();
    }
    plugin_lifecycle::reconcile(&a.state).await.unwrap();

    let files = json!([{"filename": "main.cpp", "content": "int main() {}"}]);
    let res = a
        .post_with_token(
            &routes::problem_submissions(problem_id),
            &json!({"files": files, "language": "cpp"}),
            &user,
        )
        .await;
    assert_eq!(res.status, 503, "{}", res.text);
    assert_eq!(res.body["code"], "PLUGIN_DISABLED", "{}", res.text);
    let res = a
        .post_with_token(
            &routes::problem_code_runs(problem_id),
            &json!({"files": files, "language": "cpp", "custom_test_cases": [{"input": "", "expected_output": null}]}),
            &user,
        )
        .await;
    assert_eq!(res.status, 503, "{}", res.text);
    assert_eq!(res.body["code"], "PLUGIN_DISABLED", "{}", res.text);

    // Work already queued for it waits, counted as parked.
    let user_id: i32 =
        a.db.query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT id FROM \"user\" WHERE username = 'evaluator_user'",
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "id")
        .unwrap();
    a.insert_submission(server::entity::submission::ActiveModel {
        files: sea_orm::Set(json!([])),
        language: sea_orm::Set("cpp".into()),
        user_id: sea_orm::Set(user_id),
        problem_id: sea_orm::Set(problem_id),
        contest_id: sea_orm::Set(None),
        contest_type: sea_orm::Set("standard".into()),
        status: sea_orm::Set(common::SubmissionStatus::Queued),
        judge_epoch: sea_orm::Set(0),
        created_at: sea_orm::Set(chrono::Utc::now()),
        ..Default::default()
    })
    .await;
    let res = a.get_with_token(routes::SYSTEM_OVERVIEW, &token).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["submissions_parked"], 1, "{}", res.text);
}

/// Every plugin a submission needs is reported where it is submitted from:
/// a problem whose evaluator plugin is disabled names it and what it
/// provides, on its own and under a contest, as its parked submissions do.
#[tokio::test(flavor = "multi_thread")]
async fn a_problem_whose_evaluator_is_disabled_names_what_closes_its_submissions() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    let a = TestApp::spawn().await;
    let token = admin(&a).await;
    let contest_id = a.create_contest(&token, "Evaluated", true, true).await;
    let problem_id = a.create_problem(&token, "Closed").await;
    a.add_problem_to_contest(contest_id, problem_id, &token)
        .await;
    for sql in [
        "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) VALUES \
         ('off-evaluator', FALSE, 1, NOW(), '{\"visibility\": false, \"contest_types\": [], \"problem_types\": [\"closed-type\"], \"checker_formats\": [], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}')"
            .to_string(),
        format!("UPDATE problem SET problem_type = 'closed-type' WHERE id = {problem_id}"),
    ] {
        a.db.execute_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .unwrap();
    }
    plugin_lifecycle::reconcile(&a.state).await.unwrap();

    let closed =
        json!({"plugin_id": "off-evaluator", "provides": "problem_type", "reason": "disabled"});
    for route in [
        routes::problem(problem_id),
        routes::contest_problem(contest_id, problem_id),
    ] {
        let res = a.get_with_token(&route, &token).await;
        assert_eq!(res.status, 200, "{route}: {}", res.text);
        assert_eq!(res.body["closed_by"], closed, "{route}: {}", res.text);
    }
}

/// A problem whose every language is provided only by a disabled plugin is
/// closed by that plugin, on its own and under a contest, and lists each
/// closed language, so the page says so before any code is written.
#[tokio::test(flavor = "multi_thread")]
async fn a_problem_whose_languages_are_all_disabled_names_the_language_plugin() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    let a = TestApp::spawn().await;
    let token = admin(&a).await;
    let contest_id = a.create_contest(&token, "Languages", true, true).await;
    let problem_id = a.create_problem(&token, "No language").await;
    a.add_problem_to_contest(contest_id, problem_id, &token)
        .await;
    for sql in [
        "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) VALUES \
         ('off-languages', FALSE, 1, NOW(), '{\"visibility\": false, \"contest_types\": [], \"problem_types\": [], \"checker_formats\": [], \"languages\": [\"closed-lang\"], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}')"
            .to_string(),
        format!(
            "UPDATE problem SET submission_format = '{{\"closed-lang\": [\"main.x\"]}}' \
             WHERE id = {problem_id}"
        ),
    ] {
        a.db.execute_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .unwrap();
    }
    plugin_lifecycle::reconcile(&a.state).await.unwrap();

    let closed =
        json!({"plugin_id": "off-languages", "provides": "language", "reason": "disabled"});
    for route in [
        routes::problem(problem_id),
        routes::contest_problem(contest_id, problem_id),
    ] {
        let res = a.get_with_token(&route, &token).await;
        assert_eq!(res.status, 200, "{route}: {}", res.text);
        assert_eq!(res.body["closed_by"], closed, "{route}: {}", res.text);
        assert_eq!(
            res.body["closed_languages"],
            json!([{"language": "closed-lang", "closed_by": closed}]),
            "{route}: {}",
            res.text
        );
    }
}

/// `/readyz` fails on a replica while it lacks an enabled plugin a live
/// peer serves, whatever the plugin provides (here a route-only plugin, no
/// key at all), so a gateway that health-checks it moves the browsers pinned
/// there to a replica that has the plugin; `/livez` keeps answering. The
/// public body names no plugin; the admin overview says, per server, what it
/// lacks, and that the fleet is misconfigured. A peer whose heartbeat went
/// stale no longer counts.
#[tokio::test(flavor = "multi_thread")]
async fn a_replica_lacking_a_plugin_a_fresh_peer_serves_is_not_ready() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    let app = TestApp::spawn().await;
    let token = admin(&app).await;
    let here = app.state.config.server.id.clone();
    app.db
        .execute_raw(Statement::from_string(
            DbBackend::Postgres,
            "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) VALUES \
             ('route-plugin', TRUE, 1, NOW(), '{\"visibility\": false, \"contest_types\": [], \"problem_types\": [], \"checker_formats\": [], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}')",
        ))
        .await
        .unwrap();
    plugin_lifecycle::reconcile(&app.state).await.unwrap();
    // A peer serving all this replica serves, and the route plugin too.
    app.db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO plugin_replica (server_id, plugins, provides, state_at, heartbeat_at) \
             SELECT 'peer', plugins || '{\"route-plugin\": {\"status\": \"loaded\", \"generation\": 1}}', \
                    provides, NOW(), NOW() \
               FROM plugin_replica WHERE server_id = $1",
            [here.clone().into()],
        ))
        .await
        .unwrap();
    plugin_lifecycle::reconcile(&app.state).await.unwrap();

    let res = app.get_without_token("/readyz").await;
    assert_eq!(res.status, 503, "{}", res.text);
    assert_eq!(res.body["status"], "not_ready", "{}", res.text);
    assert!(!res.text.contains("route-plugin"), "{}", res.text);
    assert_eq!(app.get_without_token("/livez").await.status, 200);

    let res = app.get_with_token(routes::SYSTEM_OVERVIEW, &token).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let server = |id: &str| {
        res.body["servers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["server_id"] == id)
            .cloned()
            .unwrap_or_else(|| panic!("{id} missing: {}", res.text))
    };
    assert_eq!(server(&here)["ready"], false, "{}", res.text);
    assert_eq!(
        server(&here)["missing"],
        json!(["route-plugin"]),
        "{}",
        res.text
    );
    assert_eq!(server("peer")["ready"], true, "{}", res.text);
    assert_eq!(server("peer")["missing"], json!([]), "{}", res.text);
    assert_eq!(
        res.body["servers_mixed"], true,
        "a misconfigured fleet: {}",
        res.text
    );

    app.db
        .execute_raw(Statement::from_string(
            DbBackend::Postgres,
            "UPDATE plugin_replica SET heartbeat_at = NOW() - INTERVAL '45 seconds' \
              WHERE server_id = 'peer'",
        ))
        .await
        .unwrap();
    plugin_lifecycle::reconcile(&app.state).await.unwrap();
    let res = app.get_without_token("/readyz").await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app.get_with_token(routes::SYSTEM_OVERVIEW, &token).await;
    assert!(
        !res.text.contains("\"peer\""),
        "a stale peer is not listed: {}",
        res.text
    );
}

/// A problem's checker source belongs to its checker format's fleet-wide
/// provider, found through the `checker_source` namespace the fleet recorded
/// for it: a server that does not serve that plugin refuses every route of
/// the source by the plugin's name, never as a format without a source.
#[tokio::test(flavor = "multi_thread")]
async fn a_checker_source_routes_by_its_fleet_wide_provider() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    let app = TestApp::spawn().await;
    let token = admin(&app).await;
    let problem = app.create_problem(&token, "Checked elsewhere").await;
    for sql in [
        "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) VALUES \
         ('far-checkers', TRUE, 1, NOW(), \
          '{\"visibility\": false, \"contest_types\": [], \"problem_types\": [], \"checker_formats\": [\"far-format\"], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \
            \"config_namespaces\": [{\"namespace\": \"source\", \"scopes\": [\"problem\"], \"checker_source\": true}], \"outside_contest\": []}')"
            .to_string(),
        "INSERT INTO plugin_replica (server_id, plugins, provides, state_at, heartbeat_at) \
         VALUES ('a-peer', '{\"far-checkers\": {\"status\": \"loaded\", \"generation\": 1}}', \
                 '{\"checker_formats\": {\"far-format\": [\"far-checkers\"]}}', NOW(), NOW())"
            .to_string(),
        format!("UPDATE problem SET checker_format = 'far-format' WHERE id = {problem}"),
    ] {
        app.db
            .execute_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .unwrap();
    }
    let path = format!("{}/checker-source", routes::problem(problem));
    let refused = |res: &crate::common::TestResponse, code: &str, what: &str| {
        assert_eq!(res.status, 503, "{what}: {}", res.text);
        assert_eq!(res.body["code"], code, "{what}: {}", res.text);
        assert_eq!(
            res.body["details"]["plugin_id"], "far-checkers",
            "{what}: {}",
            res.text
        );
    };
    let body = json!({ "files": [{ "filename": "checker.cpp", "content": "int main() {}" }] });
    for (code, retire) in [
        ("PLUGIN_NOT_LOADED_HERE", false),
        ("PLUGIN_NOT_LOADED", true),
    ] {
        if retire {
            server::plugin_fleet::retire(&app.db, "a-peer")
                .await
                .unwrap();
        }
        plugin_lifecycle::reconcile(&app.state).await.unwrap();
        refused(&app.put_with_token(&path, &body, &token).await, code, "PUT");
        refused(&app.get_with_token(&path, &token).await, code, "GET");
        refused(&app.delete_with_token(&path, &token).await, code, "DELETE");
    }
}

/// A contest type judges practice only when the manifest of its fleet-wide
/// provider declares it (`[server] practice_contest_types`): only such a type
/// is offered (`RegistriesResponse::practice_contest_types`) and accepted as a
/// problem's default contest type, refused otherwise as a bad field, and a
/// practice submission under a type that judges none is refused before it is
/// queued, naming the type, never left to end in a system error.
#[tokio::test(flavor = "multi_thread")]
async fn a_contest_type_judges_practice_only_when_its_provider_declares_it() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    let a = TestApp::spawn().await;
    let token = admin(&a).await;
    let governs = |contest_type: &str, practice: bool| {
        json!({
            "visibility": false, "contest_types": [contest_type], "problem_types": [],
            "checker_formats": [], "languages": [], "unchecked_problem_types": [],
            "hooks": [], "judging_inputs": [], "checker_languages": [],
            "practice_contest_types": if practice { vec![contest_type] } else { vec![] },
            "config_namespaces": [], "outside_contest": [],
        })
    };
    for (id, contest_type, practice) in [
        ("practice-judge", "practice-type", true),
        ("contest-judge", "contest-only", false),
    ] {
        a.db.execute_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "INSERT INTO plugin (id, is_enabled, generation, updated_at, governs) \
                 VALUES ('{id}', TRUE, 1, NOW(), '{}')",
                governs(contest_type, practice)
            ),
        ))
        .await
        .unwrap();
        a.state
            .registries
            .contest_type_registry
            .write()
            .await
            .insert(
                contest_type.into(),
                server::registry::ContestTypeHandlers {
                    plugin_id: id.into(),
                    submission_fn: "noop".into(),
                    code_run_fn: "noop".into(),
                    submission_admission: false,
                    follows_contest_clock: false,
                },
            );
    }
    plugin_lifecycle::reconcile(&a.state).await.unwrap();

    let registries = a.get_with_token("/api/v1/plugins/registries", &token).await;
    assert_eq!(registries.status, 200, "{}", registries.text);
    let practice = registries.body["practice_contest_types"].clone();
    assert!(
        practice
            .as_array()
            .unwrap()
            .contains(&json!("practice-type")),
        "{practice}"
    );
    assert!(
        !practice
            .as_array()
            .unwrap()
            .contains(&json!("contest-only")),
        "{practice}"
    );

    let create = |contest_type: &str| {
        json!({
            "title": "Practice", "content": "## Description\nSolve this.",
            "time_limit": 1000, "memory_limit": 262144, "problem_type": "standard",
            "default_contest_type": contest_type, "checker_format": "exact", "is_public": true,
        })
    };
    let refused = a
        .post_with_token(routes::PROBLEMS, &create("contest-only"), &token)
        .await;
    assert_eq!(refused.status, 400, "{}", refused.text);
    assert!(
        refused.text.contains("default_contest_type"),
        "a field error: {}",
        refused.text
    );
    let created = a
        .post_with_token(routes::PROBLEMS, &create("practice-type"), &token)
        .await;
    assert_eq!(created.status, 201, "{}", created.text);
    let problem_id = created.id();
    let update = a
        .patch_with_token(
            &format!("{}/{problem_id}", routes::PROBLEMS),
            &json!({"default_contest_type": "contest-only"}),
            &token,
        )
        .await;
    assert_eq!(update.status, 400, "{}", update.text);

    // A problem stored with a type that judges no practice (it was chosen
    // before its plugin said so) takes no practice submission.
    a.db.execute_raw(Statement::from_string(
        DbBackend::Postgres,
        format!("UPDATE problem SET default_contest_type = 'contest-only' WHERE id = {problem_id}"),
    ))
    .await
    .unwrap();
    let submitted = a
        .post_with_token(
            &routes::problem_submissions(problem_id),
            &json!({
                "files": [{"filename": "main.cpp", "content": "int main() {}"}],
                "language": "cpp",
            }),
            &token,
        )
        .await;
    assert_eq!(submitted.status, 409, "{}", submitted.text);
    assert_eq!(
        submitted.body["code"], "PRACTICE_NOT_JUDGED",
        "{}",
        submitted.text
    );
    let queued: i64 =
        a.db.query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!("SELECT count(*) AS n FROM submission WHERE problem_id = {problem_id}"),
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "n")
        .unwrap();
    assert_eq!(queued, 0, "nothing is queued");
}
