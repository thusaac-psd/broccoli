mod common {
    pub use plugin_e2e_support::*;

    /// The plugins these tests boot the server with: the shipped stack, the
    /// plugins whose keys and settings a package's plan names, and this one.
    pub fn stack() -> E2eOptions {
        plugin_e2e_support::stack_with(&["ioi", "communication-evaluator", "problem-importers"])
    }
}

mod import;
