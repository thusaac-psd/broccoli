//! A manager that takes its time: it thinks for 0.3 seconds before each of
//! its five replies, 1.5 seconds in all, longer than the contestant's whole
//! time limit. A contestant's time is its own CPU time, so the waiting counts
//! for nothing and a contestant that only waits is accepted well within it.

use super::{Case, Mode, Problem};

pub const MANAGER: &str = r#"
#include <csignal>
#include <cstdio>
#include <unistd.h>

int main(int argc, char** argv) {
    signal(SIGPIPE, SIG_IGN);
    FILE* to = fopen(argv[1], "w");
    FILE* from = fopen(argv[2], "r");
    for (int round = 0; round < 5; ++round) {
        usleep(300000);
        fprintf(to, "%d\n", round);
        fflush(to);
        int got;
        if (fscanf(from, "%d", &got) != 1 || got != round) {
            printf("0\n");
            fprintf(stderr, "round %d went wrong\n", round);
            return 0;
        }
    }
    printf("1\n");
    return 0;
}
"#;

pub const PROBLEM: Problem = Problem {
    title: "A manager that takes its time",
    mode: Mode::Redirect,
    num_processes: 1,
    manager: MANAGER,
    protocol: "cms",
    manager_files: &[],
    stubs: &[],
    inputs: &["0"],
    time_limit_ms: 1000,
    memory_limit_kb: 262144,
    manager_time_limit_s: None,
};

const CPP_ECHO: &str = r#"
#include <cstdio>
int main() {
    int x;
    while (scanf("%d", &x) == 1) {
        printf("%d\n", x);
        fflush(stdout);
    }
}
"#;

const PY_ECHO: &str = r#"
import sys
for line in sys.stdin:
    print(line.strip(), flush=True)
"#;

pub const CASES: &[Case] = &[
    super::guess::case("echo", "cpp", CPP_ECHO, "Accepted"),
    super::guess::case("echo", "python3", PY_ECHO, "Accepted"),
];

#[tokio::test(flavor = "multi_thread")]
async fn waiting_on_a_slow_manager_costs_a_contestant_no_time() {
    let app = super::corpus_app(2).await;
    let mut admin = super::Admin::new(&app, "comm_waiting_admin").await;
    let mismatches = super::judge_corpus(&app, &PROBLEM, CASES, super::runs(), &mut admin).await;
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}
