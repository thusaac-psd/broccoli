//! The guessing game as Codeforces runs it: a testlib interactor
//! (`registerInteraction`) reads the test from its input file, talks to the
//! contestant on its own stdin and stdout, and gives its verdict by testlib's
//! exit codes, a partial score through `quitp`.

use super::guess::{
    CPP_EXITS_EARLY, CPP_HALF, CPP_NO_FLUSH, CPP_OK, CPP_OVER_LIMIT, CPP_SEGFAULT,
    CPP_WRONG_ANSWER, PY_OK, case,
};
use super::{Case, Mode, Problem};
use crate::judging::testlib_checker::TESTLIB_H;

pub const INTERACTOR: &str = r#"
#include "testlib.h"
#include <iostream>
#include <string>

int main(int argc, char* argv[]) {
    registerInteraction(argc, argv);
    long long n = inf.readLong();
    long long secret = inf.readLong();
    long long limit = inf.readLong();
    std::cout << n << " " << limit << std::endl;
    long long used = 0;
    while (true) {
        std::string op = ouf.readToken();
        long long x = ouf.readLong();
        if (op == "!") {
            if (x != secret) quitf(_wa, "the answer %lld is wrong", x);
            if (used <= limit) quitf(_ok, "correct in %lld queries", used);
            quitp(0.5, "correct, but %lld queries is over %lld", used, limit);
        }
        if (op != "?" || x < 1 || x > n || ++used > 2 * limit) {
            std::cout << -1 << std::endl;
            quitf(_wa, "invalid or excess query");
        }
        std::cout << (secret < x ? "<" : ">=") << std::endl;
    }
}
"#;

pub const PROBLEM: Problem = Problem {
    title: "Guess the number (testlib)",
    mode: Mode::Redirect,
    num_processes: 1,
    manager: INTERACTOR,
    protocol: "testlib",
    manager_files: &[("testlib.h", TESTLIB_H)],
    stubs: &[],
    inputs: &["1000000 777777 20", "1000000 1 20"],
    time_limit_ms: 1000,
    memory_limit_kb: 262144,
    manager_time_limit_s: None,
};

pub const CASES: &[Case] = &[
    case("binary search", "cpp", CPP_OK, "Accepted"),
    case("binary search", "python3", PY_OK, "Accepted"),
    Case {
        score: Some(0.5),
        ..case("twice the queries", "cpp", CPP_HALF, "WrongAnswer")
    },
    case("no flush", "cpp", CPP_NO_FLUSH, "TimeLimitExceeded"),
    case("exits early", "cpp", CPP_EXITS_EARLY, "WrongAnswer"),
    case("wrong answer", "cpp", CPP_WRONG_ANSWER, "WrongAnswer"),
    case("over the query limit", "cpp", CPP_OVER_LIMIT, "WrongAnswer"),
    case("segfault", "cpp", CPP_SEGFAULT, "RuntimeError"),
];

#[tokio::test(flavor = "multi_thread")]
async fn a_testlib_interactor_judges_every_case_to_its_verdict() {
    let app = super::corpus_app(4).await;
    let mut admin = super::Admin::new(&app, "comm_testlib_admin").await;
    let mismatches = super::judge_corpus(&app, &PROBLEM, CASES, super::runs(), &mut admin).await;
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}
