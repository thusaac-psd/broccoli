//! Operation execution on the real isolate sandbox: the shared cases in
//! `sandbox_cases`, plus isolate-only probes. Every test is `#[ignore]`d,
//! because it needs isolate installed with cgroup v2 delegation; the `sandbox`
//! CI job runs them with
//! `cargo test -p worker --test worker_isolate_sandbox -- --ignored`. They are
//! `#[serial]` because isolate box ids are a host-wide resource.

mod sandbox_cases;

use sandbox_cases::Backend;
use serial_test::serial;
use worker::WorkerAppConfig;
use worker::models::operation::sandbox::SandboxManager;
use worker::models::operation::sandbox::isolate::IsolateSandboxManager;

fn isolate_bin() -> String {
    WorkerAppConfig::load()
        .map(|cfg| cfg.worker.isolate_bin)
        .unwrap_or_else(|_| "isolate".to_string())
}

fn isolate_available() -> bool {
    std::process::Command::new(isolate_bin())
        .arg("--version")
        .output()
        .is_ok()
}

struct Isolate;

impl Backend for Isolate {
    fn manager() -> Box<dyn SandboxManager + Send + Sync> {
        assert!(isolate_available(), "isolate is not available");
        Box::new(IsolateSandboxManager::default())
    }

    // isolate binds mounts at their absolute in-box path.
    fn mounted(path: &str) -> String {
        format!("/{path}")
    }
}

sandbox_suite!(
    Isolate;
    all: [
        #[ignore = "needs isolate; the sandbox CI job runs it (see the module docs)"],
        #[serial],
    ];
);

// The boot self-test: an over-limit allocation inside isolate surfaces as
// `cg-oom-killed`, so the batch evaluator renders MemoryLimitExceeded instead of
// a silent RuntimeError. Unlike the other tests here (which use
// `IsolateSandboxManager::default()`, cgroups off), this enables cgroups, since
// isolate reports `cg-oom-killed` only under `--cg`.
#[tokio::test]
#[ignore = "needs isolate with cgroup v2 delegation; the sandbox CI job runs it"]
#[serial]
async fn boot_probe_reports_oom_when_cgroups_enabled() {
    assert!(isolate_available(), "isolate is not available");
    let mgr = IsolateSandboxManager::new(isolate_bin(), true);
    let ids = tempfile::tempdir().unwrap();
    let box_ids = worker::models::operation::handler::BoxIds::open(ids.path(), 4).unwrap();
    let outcome = worker::sandbox_preflight::probe_isolate_oom(&mgr, &box_ids).await;
    assert!(
        matches!(outcome, worker::sandbox_preflight::ProbeOutcome::Ok),
        "expected Ok, got {outcome:?}"
    );
}

#[tokio::test]
#[ignore = "needs isolate; the sandbox CI job runs it (see the module docs)"]
#[serial]
async fn the_default_limit_holds_a_step_to_one_process() {
    sandbox_cases::the_default_limit_holds_a_step_to_one_process::<Isolate>().await;
}

/// A box a previous process left initialised in the other control group mode
/// (it stopped before its removals finished, or ran with the other `--cg`
/// setting) is taken over: isolate refuses `--init` on it until it is cleaned
/// up in its own mode, and the manager does that instead of failing every
/// operation that reserves the box id.
#[tokio::test]
#[ignore = "needs isolate with cgroup v2 delegation; the sandbox CI job runs it"]
#[serial]
async fn a_box_left_in_the_other_cgroup_mode_is_taken_over() {
    assert!(isolate_available(), "isolate is not available");
    const BOX: &str = "9999";
    for left_with_cgroups in [false, true] {
        let left = IsolateSandboxManager::new(isolate_bin(), left_with_cgroups);
        left.create_sandbox(Some(BOX)).await.unwrap();

        let taking_over = IsolateSandboxManager::new(isolate_bin(), !left_with_cgroups);
        let created = taking_over.create_sandbox(Some(BOX)).await;
        let _ = taking_over.remove_sandbox(BOX).await;

        assert!(
            created.is_ok(),
            "a box left with cgroups={left_with_cgroups}: {created:?}"
        );
    }
}
