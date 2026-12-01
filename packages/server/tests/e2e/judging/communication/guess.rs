//! Guess the hidden number with "less than" queries under a query limit, in
//! the Codeforces single-process style: the manager answers `<` or `>=`, a
//! malformed or excess query gets `-1` and ends the interaction, and the
//! answer is `! x`. Up to twice the limit still scores half, so the case
//! carries a fractional score and a message for the contestant.

use super::{Case, Mode, Problem};

pub const MANAGER: &str = r#"
#include <csignal>
#include <cstdio>
#include <cstring>

int main(int argc, char** argv) {
    signal(SIGPIPE, SIG_IGN);
    FILE* to = fopen(argv[1], "w");
    FILE* from = fopen(argv[2], "r");
    long long n, secret, limit;
    if (scanf("%lld %lld %lld", &n, &secret, &limit) != 3) return 1;
    fprintf(to, "%lld %lld\n", n, limit);
    fflush(to);
    long long used = 0;
    char op[16];
    long long x;
    while (true) {
        if (fscanf(from, "%15s %lld", op, &x) != 2) {
            printf("0\n");
            fprintf(stderr, "the program stopped before it answered\n");
            return 0;
        }
        if (strcmp(op, "!") == 0) {
            if (x != secret) {
                printf("0\n");
                fprintf(stderr, "the answer %lld is wrong\n", x);
            } else if (used <= limit) {
                printf("1\n");
                fprintf(stderr, "correct in %lld queries\n", used);
            } else {
                printf("0.5\n");
                fprintf(stderr, "correct, but %lld queries is over %lld\n", used, limit);
            }
            return 0;
        }
        if (strcmp(op, "?") != 0 || x < 1 || x > n || ++used > 2 * limit) {
            fprintf(to, "-1\n");
            fflush(to);
            printf("0\n");
            fprintf(stderr, "invalid or excess query\n");
            return 0;
        }
        fprintf(to, secret < x ? "<\n" : ">=\n");
        fflush(to);
    }
}
"#;

pub const PROBLEM: Problem = Problem {
    title: "Guess the number",
    mode: Mode::Redirect,
    num_processes: 1,
    manager: MANAGER,
    protocol: "cms",
    manager_files: &[],
    stubs: &[],
    inputs: &["1000000 777777 20", "1000000 1 20", "1000000 1000000 20"],
    time_limit_ms: 1000,
    memory_limit_kb: 262144,
    manager_time_limit_s: None,
};

pub(super) const CPP_OK: &str = r#"
#include <iostream>
#include <string>
int main() {
    long long n, limit;
    std::cin >> n >> limit;
    long long lo = 1, hi = n;
    while (lo < hi) {
        long long mid = (lo + hi + 1) / 2;
        std::cout << "? " << mid << std::endl;
        std::string r;
        std::cin >> r;
        if (r == "-1") return 0;
        if (r == ">=") lo = mid; else hi = mid - 1;
    }
    std::cout << "! " << lo << std::endl;
}
"#;

const C_OK: &str = r#"
#include <stdio.h>
#include <string.h>
int main(void) {
    long long n, limit;
    if (scanf("%lld %lld", &n, &limit) != 2) return 0;
    long long lo = 1, hi = n;
    char r[8];
    while (lo < hi) {
        long long mid = (lo + hi + 1) / 2;
        printf("? %lld\n", mid);
        fflush(stdout);
        if (scanf("%7s", r) != 1 || strcmp(r, "-1") == 0) return 0;
        if (strcmp(r, ">=") == 0) lo = mid; else hi = mid - 1;
    }
    printf("! %lld\n", lo);
    fflush(stdout);
    return 0;
}
"#;

pub(super) const PY_OK: &str = r#"
import sys
n, limit = map(int, sys.stdin.readline().split())
lo, hi = 1, n
while lo < hi:
    mid = (lo + hi + 1) // 2
    print("?", mid, flush=True)
    r = sys.stdin.readline().strip()
    if r == "-1":
        sys.exit(0)
    if r == ">=":
        lo = mid
    else:
        hi = mid - 1
print("!", lo, flush=True)
"#;

const JAVA_OK: &str = r#"
import java.io.*;
import java.util.*;
public class Main {
    public static void main(String[] args) throws IOException {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        PrintWriter out = new PrintWriter(new BufferedWriter(new OutputStreamWriter(System.out)));
        StringTokenizer st = new StringTokenizer(in.readLine());
        long n = Long.parseLong(st.nextToken());
        long lo = 1, hi = n;
        while (lo < hi) {
            long mid = (lo + hi + 1) / 2;
            out.println("? " + mid);
            out.flush();
            String r = in.readLine().trim();
            if (r.equals("-1")) return;
            if (r.equals(">=")) lo = mid; else hi = mid - 1;
        }
        out.println("! " + lo);
        out.flush();
    }
}
"#;

/// Asks every number twice: 40 queries, over the limit but within twice it.
pub(super) const CPP_HALF: &str = r#"
#include <iostream>
#include <string>
int main() {
    long long n, limit;
    std::cin >> n >> limit;
    long long lo = 1, hi = n;
    std::string r;
    while (lo < hi) {
        long long mid = (lo + hi + 1) / 2;
        std::cout << "? " << mid << std::endl;
        std::cin >> r;
        std::cout << "? " << mid << std::endl;
        std::cin >> r;
        if (r == ">=") lo = mid; else hi = mid - 1;
    }
    std::cout << "! " << lo << std::endl;
}
"#;

/// Never flushes: its query waits in its buffer while it waits for the reply.
pub(super) const CPP_NO_FLUSH: &str = r#"
#include <cstdio>
int main() {
    long long n, limit;
    scanf("%lld %lld", &n, &limit);
    printf("? %lld\n", n / 2);
    char r[8];
    scanf("%7s", r);
    printf("! 1\n");
}
"#;

const PY_NO_FLUSH: &str = r#"
import sys
n, limit = map(int, sys.stdin.readline().split())
print("?", n // 2)
r = sys.stdin.readline()
print("! 1")
"#;

const JAVA_NO_FLUSH: &str = r#"
import java.io.*;
public class Main {
    public static void main(String[] args) throws IOException {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        PrintWriter out = new PrintWriter(new BufferedWriter(new OutputStreamWriter(System.out)));
        in.readLine();
        out.println("? 1");
        in.readLine();
        out.println("! 1");
        out.flush();
    }
}
"#;

/// Asks one question and leaves.
pub(super) const CPP_EXITS_EARLY: &str = r#"
#include <iostream>
int main() {
    long long n, limit;
    std::cin >> n >> limit;
    std::cout << "? 5" << std::endl;
}
"#;

const CPP_GARBAGE: &str = r#"
#include <iostream>
int main() {
    long long n, limit;
    std::cin >> n >> limit;
    std::cout << "hello there" << std::endl;
    std::string r;
    std::cin >> r;
}
"#;

pub(super) const CPP_WRONG_ANSWER: &str = r#"
#include <iostream>
int main() {
    long long n, limit;
    std::cin >> n >> limit;
    std::cout << "! 2" << std::endl;
}
"#;

/// Linear search: runs out of queries, gets -1 and ignores it, writing on
/// after the manager has gone.
pub(super) const CPP_OVER_LIMIT: &str = r#"
#include <iostream>
#include <string>
int main() {
    long long n, limit;
    std::cin >> n >> limit;
    for (long long x = n; x >= 1; --x) {
        std::cout << "? " << x << std::endl;
        std::string r;
        if (!(std::cin >> r)) r = "";
    }
}
"#;

/// Queries forever without reading a single reply.
const CPP_NEVER_READS: &str = r#"
#include <cstdio>
int main() {
    for (;;) {
        printf("? 1\n");
        fflush(stdout);
    }
}
"#;

const CPP_EXIT_CODE: &str = r#"
#include <iostream>
#include <cstdlib>
int main() {
    long long n, limit;
    std::cin >> n >> limit;
    std::exit(3);
}
"#;

pub(super) const CPP_SEGFAULT: &str = r#"
#include <iostream>
int main() {
    long long n, limit;
    std::cin >> n >> limit;
    volatile int* p = nullptr;
    *p = 1;
}
"#;

/// Spins while the manager waits for its first query.
const CPP_SPINS: &str = r#"
#include <iostream>
int main() {
    long long n, limit;
    std::cin >> n >> limit;
    volatile unsigned long long x = 0;
    for (;;) x++;
}
"#;

/// Sleeps without reading or writing.
const CPP_IDLE: &str = r#"
#include <unistd.h>
int main() {
    for (;;) sleep(1);
}
"#;

/// Answers wrongly, closes its output and keeps running.
const CPP_CLOSES_AND_LINGERS: &str = r#"
#include <cstdio>
#include <unistd.h>
int main() {
    printf("! 2\n");
    fflush(stdout);
    fclose(stdout);
    for (;;) sleep(1);
}
"#;

/// Solves the problem while a child it forked holds its pipes open.
const CPP_FORKS: &str = r#"
#include <iostream>
#include <string>
#include <unistd.h>
int main() {
    if (fork() == 0) {
        for (int i = 0; i < 1000; ++i) sleep(1);
        return 0;
    }
    long long n, limit;
    std::cin >> n >> limit;
    long long lo = 1, hi = n;
    while (lo < hi) {
        long long mid = (lo + hi + 1) / 2;
        std::cout << "? " << mid << std::endl;
        std::string r;
        std::cin >> r;
        if (r == ">=") lo = mid; else hi = mid - 1;
    }
    std::cout << "! " << lo << std::endl;
}
"#;

/// Touches 512 MiB, twice the memory limit.
const CPP_MEMORY: &str = r#"
#include <cstdlib>
#include <cstring>
#include <iostream>
int main() {
    long long n, limit;
    std::cin >> n >> limit;
    size_t size = 512u << 20;
    char* p = static_cast<char*>(std::malloc(size));
    std::memset(p, 1, size);
    std::cout << "! " << int(p[size - 1]) << std::endl;
}
"#;

pub(super) const fn case(
    name: &'static str,
    language: &'static str,
    source: &'static str,
    verdict: &'static str,
) -> Case {
    Case {
        name,
        language,
        filename: match language.as_bytes() {
            b"c" => "main.c",
            b"python3" => "main.py",
            b"java" => "Main.java",
            _ => "main.cpp",
        },
        source,
        verdict,
        score: None,
        needs_isolate: false,
        problem_failure: false,
    }
}

pub const CASES: &[Case] = &[
    case("binary search", "cpp", CPP_OK, "Accepted"),
    case("binary search", "c", C_OK, "Accepted"),
    case("binary search", "python3", PY_OK, "Accepted"),
    case("binary search", "java", JAVA_OK, "Accepted"),
    Case {
        score: Some(0.5),
        ..case("twice the queries", "cpp", CPP_HALF, "WrongAnswer")
    },
    case("no flush", "cpp", CPP_NO_FLUSH, "TimeLimitExceeded"),
    case("no flush", "python3", PY_NO_FLUSH, "TimeLimitExceeded"),
    case("no flush", "java", JAVA_NO_FLUSH, "TimeLimitExceeded"),
    case("exits early", "cpp", CPP_EXITS_EARLY, "WrongAnswer"),
    case("garbage", "cpp", CPP_GARBAGE, "WrongAnswer"),
    case("wrong answer", "cpp", CPP_WRONG_ANSWER, "WrongAnswer"),
    case("over the query limit", "cpp", CPP_OVER_LIMIT, "WrongAnswer"),
    case("never reads", "cpp", CPP_NEVER_READS, "WrongAnswer"),
    case("exit code", "cpp", CPP_EXIT_CODE, "RuntimeError"),
    case("segfault", "cpp", CPP_SEGFAULT, "RuntimeError"),
    case("spins", "cpp", CPP_SPINS, "TimeLimitExceeded"),
    case("idle", "cpp", CPP_IDLE, "TimeLimitExceeded"),
    // A program must end: one that outlives its interaction runs out of time,
    // as under CMS and Codeforces.
    case(
        "closes and lingers",
        "cpp",
        CPP_CLOSES_AND_LINGERS,
        "TimeLimitExceeded",
    ),
    case("forks", "cpp", CPP_FORKS, "Accepted"),
    Case {
        needs_isolate: true,
        ..case("memory", "cpp", CPP_MEMORY, "MemoryLimitExceeded")
    },
];

#[tokio::test(flavor = "multi_thread")]
async fn the_guessing_game_judges_every_case_to_its_verdict() {
    let app = super::corpus_app(4).await;
    let mut admin = super::Admin::new(&app, "comm_guess_admin").await;
    let mismatches = super::judge_corpus(&app, &PROBLEM, CASES, super::runs(), &mut admin).await;
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}
