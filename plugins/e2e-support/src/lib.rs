//! The shipped judging stack, for the plugins' own end-to-end tests.
//!
//! Each plugin keeps its host-side tests in a native crate next to it,
//! `plugins/<plugin>/e2e`, a member of the root workspace that boots a server
//! through [`test_support::e2e`]. A plugin that judges, or that needs a
//! contest judged, loads the plugins it needs with this crate's [`stack`]:
//! the contest type, evaluator, checkers and languages the shipped plugins
//! judge a standard problem with.

pub use test_support::TestResponse;
pub use test_support::e2e::*;

/// The plugins a standard problem is judged with: the host's language packs,
/// its contest type, its evaluator, its checker formats and its languages.
pub const STACK: [&str; 6] = [
    "broccoli-en",
    "broccoli-zh-cn",
    "icpc",
    "batch-evaluator",
    "standard-checkers",
    "standard-languages",
];

/// The identifiers the stack judges a standard problem with: ICPC rules,
/// a batch problem, the byte-exact checker, and the languages'
/// conventional source file names.
pub fn stack_profile() -> JudgingProfile {
    JudgingProfile::new("icpc", "batch", "exact")
        .source_file("cpp", "main.cpp")
        .source_file("c", "main.c")
        .source_file("java", "Main.java")
        .source_file("python3", "solution.py")
}

/// The server with the [`STACK`] and `also`, judged by one healthy worker.
pub fn stack_with(also: &[&str]) -> E2eOptions {
    let mut plugins: Vec<&str> = STACK.to_vec();
    plugins.extend(also.iter().filter(|plugin| !STACK.contains(plugin)));
    E2eOptions::new(PluginSet::repo(plugins), stack_profile())
}

/// The server with the [`STACK`] alone.
pub fn stack() -> E2eOptions {
    stack_with(&[])
}

/// A C++ program that prints the sum of `n` numbers, the answer to
/// [`E2eTestApp::create_test_case`].
pub const CPP_SUM: &str = r#"
#include <iostream>
int main() {
    int n;
    std::cin >> n;
    long long sum = 0;
    for (int i = 0; i < n; i++) {
        int x;
        std::cin >> x;
        sum += x;
    }
    std::cout << sum << std::endl;
    return 0;
}
"#;
