//! The e2e tree's view of the shared harness ([`test_support::e2e`]).

pub use test_support::TestResponse;
pub use test_support::e2e::*;

/// Every plugin under `plugins/`, with the identifiers the judging tests
/// create with.
pub fn stack() -> E2eOptions {
    let plugins = std::fs::read_dir(repo_root().join("plugins"))
        .expect("read plugins/")
        .map(|entry| entry.expect("plugins/ entry").path())
        .filter(|dir| dir.join("plugin.toml").is_file());
    E2eOptions::new(
        PluginSet::dirs(plugins),
        JudgingProfile::new("icpc", "batch", "exact")
            .source_file("cpp", "main.cpp")
            .source_file("c", "main.c")
            .source_file("java", "Main.java")
            .source_file("python3", "solution.py"),
    )
}
