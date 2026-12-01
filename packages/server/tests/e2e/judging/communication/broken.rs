//! A problem setter's broken managers: one that crashes, one that never
//! ends and one that prints no score. Each fails whatever the submission
//! does, so it stands as the problem's failure for staff to fix, and is
//! never judged again.

use super::guess::{CPP_OK, case};
use super::{Case, Mode, Problem};

/// The test's first number picks how the manager breaks once it has read
/// the contestant's first query.
pub const MANAGER: &str = r#"
#include <csignal>
#include <cstdio>
#include <cstdlib>

int main(int argc, char** argv) {
    signal(SIGPIPE, SIG_IGN);
    FILE* to = fopen(argv[1], "w");
    FILE* from = fopen(argv[2], "r");
    int how;
    if (scanf("%d", &how) != 1) return 1;
    fprintf(to, "1000000 20\n");
    fflush(to);
    char op[16];
    long long x;
    if (fscanf(from, "%15s %lld", op, &x) != 2) return 0;
    if (how == 0) abort();
    if (how == 1) { volatile unsigned long long spin = 0; for (;;) spin++; }
    printf("no score here\n");
    return 0;
}
"#;

const fn broken(title: &'static str, input: &'static [&'static str]) -> Problem {
    Problem {
        title,
        mode: Mode::Redirect,
        num_processes: 1,
        manager: MANAGER,
        protocol: "cms",
        manager_files: &[],
        stubs: &[],
        inputs: input,
        time_limit_ms: 1000,
        memory_limit_kb: 262144,
        manager_time_limit_s: Some(2.0),
    }
}

pub const CRASHES: Problem = broken("Broken manager (crashes)", &["0"]);
pub const SPINS: Problem = broken("Broken manager (spins)", &["1"]);
pub const NO_SCORE: Problem = broken("Broken manager (no score)", &["2"]);

pub const CASES: &[Case] = &[Case {
    problem_failure: true,
    ..case("a correct solution", "cpp", CPP_OK, "SystemError")
}];

/// A spinning manager runs out of its own CPU time, which only a real sandbox
/// enforces: on the mock the waiting contestant reaches its wall time first.
pub const SPINS_CASES: &[Case] = &[Case {
    problem_failure: true,
    needs_isolate: true,
    ..case("a correct solution", "cpp", CPP_OK, "SystemError")
}];

#[tokio::test(flavor = "multi_thread")]
async fn a_broken_manager_stands_as_the_problems_failure() {
    let app = super::corpus_app(4).await;
    let mut admin = super::Admin::new(&app, "comm_broken_admin").await;
    let mut mismatches = Vec::new();
    for (problem, cases) in [(&CRASHES, CASES), (&SPINS, SPINS_CASES), (&NO_SCORE, CASES)] {
        mismatches
            .extend(super::judge_corpus(&app, problem, cases, super::runs(), &mut admin).await);
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}
