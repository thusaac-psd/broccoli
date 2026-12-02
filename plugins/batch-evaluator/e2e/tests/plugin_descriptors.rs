//! A server's plugin instances hold descriptors of their own (wasmtime's
//! `memfd:wasm-memory-image`, one per instance) only while the server that
//! loaded them lives. This test is a binary of its own, so the descriptors it
//! counts are its server's alone.

use plugin_e2e_support::{CPP_SUM, E2eTestApp, stack};
use std::sync::Arc;
use std::time::Duration;

/// The open descriptors of this process that are plugin memory images.
fn memory_images() -> usize {
    std::fs::read_dir("/proc/self/fd")
        .expect("read /proc/self/fd")
        .filter_map(|entry| std::fs::read_link(entry.ok()?.path()).ok())
        .filter(|target| target.to_string_lossy().contains("wasm-memory-image"))
        .count()
}

#[tokio::test]
async fn a_server_that_is_gone_leaves_no_plugin_descriptor_open() {
    let before = memory_images();

    let app = E2eTestApp::start(stack()).await;
    let admin = app
        .create_user_with_role("descriptors_admin", "pass1234", "admin")
        .await;
    let problem_id = app.create_public_problem(&admin, "Descriptors").await;
    app.create_test_case(problem_id, &admin).await;
    let id = app
        .create_submission(problem_id, &admin, "cpp", CPP_SUM)
        .await;
    let judged = app.wait_for_submission_terminal(id, &admin, 120).await;
    assert!(judged.text.contains("Accepted"), "{}", judged.text);
    assert!(
        memory_images() > before,
        "judging runs plugin instances, each with its memory image"
    );

    // The server's tasks let go of its state as they stop; the plugin
    // manager is the last to go.
    let manager = Arc::downgrade(&app.state().plugins);
    drop(app);
    for _ in 0..600 {
        if manager.strong_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        manager.strong_count(),
        0,
        "the plugin manager outlived its server"
    );

    assert_eq!(memory_images(), before);
}
