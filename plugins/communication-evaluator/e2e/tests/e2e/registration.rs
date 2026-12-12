//! The problem types the plugin judges.

use crate::common::E2eTestApp;

/// Interactive and communication problems are two names for one evaluator:
/// both run `evaluate_communication` with the same `communication` settings,
/// so a problem keeps its settings when its type switches between them.
#[tokio::test(flavor = "multi_thread")]
async fn interactive_and_communication_problems_share_one_evaluator() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let evaluators = app.state().registries.evaluator_registry.read().await;
    for problem_type in ["communication", "interactive"] {
        let evaluator = evaluators
            .get(problem_type)
            .unwrap_or_else(|| panic!("no evaluator registered for {problem_type}"));
        assert_eq!(evaluator.plugin_id, "communication-evaluator");
        assert_eq!(evaluator.functions.entry(), "evaluate_communication");
    }
}
