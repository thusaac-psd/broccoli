//! The problem types the plugin judges.

use crate::common::E2eTestApp;

/// Interactive and communication problems are two names for one evaluator:
/// both judge by the same `communication` settings, so a problem keeps its
/// settings when its type switches between them. Each has a function of its
/// own, since the type decides the manager protocol that is left unset.
#[tokio::test(flavor = "multi_thread")]
async fn interactive_and_communication_problems_share_one_evaluator() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let evaluators = app.state().registries.evaluator_registry.read().await;
    for (problem_type, function) in [
        ("communication", "evaluate_communication"),
        ("interactive", "evaluate_interactive"),
    ] {
        let evaluator = evaluators
            .get(problem_type)
            .unwrap_or_else(|| panic!("no evaluator registered for {problem_type}"));
        assert_eq!(evaluator.plugin_id, "communication-evaluator");
        assert_eq!(evaluator.functions.entry(), function);
    }
}
