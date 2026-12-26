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

#[tokio::test]
#[ignore = "needs isolate; the sandbox CI job runs it (see the module docs)"]
#[serial]
async fn shared_memory_never_leaves_the_box() {
    sandbox_cases::shared_memory_never_leaves_the_box::<Isolate>().await;
}

#[tokio::test]
#[ignore = "needs isolate; the sandbox CI job runs it (see the module docs)"]
#[serial]
async fn a_channels_directory_is_not_the_programs_to_change() {
    sandbox_cases::a_channels_directory_is_not_the_programs_to_change::<Isolate>().await;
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

/// Up to two of the CPUs this test may run on, the highest first, as the
/// judging cores a pinned manager hands out.
fn judging_cores() -> worker::cpu_pinning::JudgingCores {
    let allowed = worker::cpu_pinning::linux::current_affinity().unwrap();
    let cpus: Vec<usize> = allowed.iter().rev().take(2).copied().collect();
    worker::cpu_pinning::JudgingCores::new(&cpus).unwrap()
}

/// Every shared case again with every run pinned to a judging core, so steps
/// joined by FIFOs (channels, fused checks, an arbiter) run pinned on cores
/// of their own as an interactive problem's do.
mod pinned {
    use super::*;

    struct PinnedIsolate;

    impl Backend for PinnedIsolate {
        fn manager() -> Box<dyn SandboxManager + Send + Sync> {
            assert!(isolate_available(), "isolate is not available");
            Box::new(IsolateSandboxManager::default().with_judging_cores(Some(judging_cores())))
        }

        fn mounted(path: &str) -> String {
            Isolate::mounted(path)
        }
    }

    sandbox_suite!(
        PinnedIsolate;
        all: [
            #[ignore = "needs isolate; the sandbox CI job runs it (see the module docs)"],
            #[serial],
        ];
    );
}

/// The program isolate runs keeps the judging core its `isolate --run` was
/// pinned to: the pin survives isolate's fork into the box, its namespaces
/// and its control group, with cgroups off and on. A run takes the core the
/// fewest live runs hold, so the partner of a run already live gets the other.
#[tokio::test]
#[ignore = "needs isolate with cgroup v2 delegation; the sandbox CI job runs it"]
#[serial]
async fn a_judged_program_runs_on_its_judging_core() {
    use worker::models::operation::sandbox::RunOptions;

    assert!(isolate_available(), "isolate is not available");
    let cores = judging_cores();
    let cpus = cores.cpus();
    const BOX: &str = "9997";
    for cgroups in [false, true] {
        let mgr = IsolateSandboxManager::new(isolate_bin(), cgroups)
            .with_judging_cores(Some(cores.clone()));
        let pinned_to = async || {
            mgr.create_sandbox(Some(BOX)).await.unwrap();
            let argv = ["/bin/grep", "Cpus_allowed_list", "/proc/self/status"]
                .map(String::from)
                .to_vec();
            let result = mgr.execute(BOX, argv, &RunOptions::default()).await;
            let _ = mgr.remove_sandbox(BOX).await;
            let stdout = result.unwrap().stdout;
            let list = stdout
                .trim()
                .rsplit(':')
                .next()
                .unwrap_or_default()
                .to_string();
            worker::cpu_pinning::parse_cpu_list(&list).unwrap()
        };

        assert_eq!(
            pinned_to().await,
            [cpus[0]].into(),
            "cgroups={cgroups}: a lone run takes the first judging core"
        );
        let live = cores.lease();
        let partner = cpus.get(1).copied().unwrap_or(cpus[0]);
        assert_eq!(
            pinned_to().await,
            [partner].into(),
            "cgroups={cgroups}: a run beside a live one on CPU {}",
            live.cpu()
        );
    }
}
