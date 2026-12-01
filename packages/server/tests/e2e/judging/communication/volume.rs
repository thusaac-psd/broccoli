//! High-volume interaction: a hundred thousand round trips, each flushed,
//! then one megabyte-long line each way, far past a pipe's buffer.

use super::{Case, Mode, Problem};

pub const MANAGER: &str = r#"
#include <csignal>
#include <cstdio>
#include <string>

int main(int argc, char** argv) {
    signal(SIGPIPE, SIG_IGN);
    FILE* to = fopen(argv[1], "w");
    FILE* from = fopen(argv[2], "r");
    long long rounds, big;
    if (scanf("%lld %lld", &rounds, &big) != 2) return 1;
    fprintf(to, "%lld %lld\n", rounds, big);
    fflush(to);
    for (long long i = 0; i < rounds; ++i) {
        fprintf(to, "%lld\n", i * 7 + 3);
        fflush(to);
        long long got;
        if (fscanf(from, "%lld", &got) != 1 || got != i * 7 + 4) {
            printf("0\n");
            fprintf(stderr, "round %lld went wrong\n", i);
            return 0;
        }
    }
    std::string line(big, 'x');
    fprintf(to, "%s\n", line.c_str());
    fflush(to);
    long long length;
    if (fscanf(from, "%lld", &length) != 1 || length != big) {
        printf("0\n");
        fprintf(stderr, "the long line's length is wrong\n");
        return 0;
    }
    long long count = 0;
    int c;
    while ((c = fgetc(from)) != EOF && c != '\n') {
        if (c == 'y') ++count;
        else if (c != ' ') { count = -1; break; }
    }
    if (count != big) {
        printf("0\n");
        fprintf(stderr, "the long reply is wrong (%lld)\n", count);
        return 0;
    }
    printf("1\n");
    return 0;
}
"#;

pub const PROBLEM: Problem = Problem {
    title: "Echo plus one",
    mode: Mode::Redirect,
    num_processes: 1,
    manager: MANAGER,
    protocol: "cms",
    manager_files: &[],
    stubs: &[],
    inputs: &["100000 1048576"],
    time_limit_ms: 4000,
    memory_limit_kb: 262144,
    manager_time_limit_s: None,
};

const CPP_OK: &str = r#"
#include <cstdio>
#include <string>
#include <iostream>
int main() {
    long long rounds, big;
    if (scanf("%lld %lld", &rounds, &big) != 2) return 0;
    for (long long i = 0; i < rounds; ++i) {
        long long x;
        scanf("%lld", &x);
        printf("%lld\n", x + 1);
        fflush(stdout);
    }
    std::string line;
    std::cin >> line;
    std::cout << line.size() << ' ' << std::string(line.size(), 'y') << std::endl;
}
"#;

const C_OK: &str = r#"
#include <stdio.h>
#include <stdlib.h>
int main(void) {
    long long rounds, big;
    if (scanf("%lld %lld", &rounds, &big) != 2) return 0;
    for (long long i = 0; i < rounds; ++i) {
        long long x;
        if (scanf("%lld", &x) != 1) return 0;
        printf("%lld\n", x + 1);
        fflush(stdout);
    }
    char* line = malloc(big + 2);
    if (scanf("%s", line) != 1) return 0;
    printf("%lld ", big);
    for (long long i = 0; i < big; ++i) putchar('y');
    putchar('\n');
    fflush(stdout);
    return 0;
}
"#;

const PY_OK: &str = r#"
import sys
rounds, big = map(int, sys.stdin.readline().split())
out = sys.stdout
inp = sys.stdin
for _ in range(rounds):
    x = int(inp.readline())
    out.write(f"{x + 1}\n")
    out.flush()
line = inp.readline().strip()
out.write(f"{len(line)} {'y' * len(line)}\n")
out.flush()
"#;

const JAVA_OK: &str = r#"
import java.io.*;
public class Main {
    public static void main(String[] args) throws IOException {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in), 1 << 16);
        PrintWriter out = new PrintWriter(new BufferedWriter(new OutputStreamWriter(System.out), 1 << 16));
        String[] first = in.readLine().trim().split(" ");
        long rounds = Long.parseLong(first[0]);
        for (long i = 0; i < rounds; i++) {
            long x = Long.parseLong(in.readLine().trim());
            out.println(x + 1);
            out.flush();
        }
        String line = in.readLine().trim();
        StringBuilder reply = new StringBuilder(line.length() + 16);
        reply.append(line.length()).append(' ');
        for (int i = 0; i < line.length(); i++) reply.append('y');
        out.println(reply);
        out.flush();
    }
}
"#;

/// Answers every round, then reads only half the long line and leaves.
const CPP_STOPS_READING: &str = r#"
#include <cstdio>
int main() {
    long long rounds, big;
    if (scanf("%lld %lld", &rounds, &big) != 2) return 0;
    for (long long i = 0; i < rounds; ++i) {
        long long x;
        scanf("%lld", &x);
        printf("%lld\n", x + 1);
        fflush(stdout);
    }
    for (long long i = 0; i < big / 2; ++i) getchar();
}
"#;

/// Answers off by one on the last round.
const CPP_OFF_BY_ONE: &str = r#"
#include <cstdio>
int main() {
    long long rounds, big;
    if (scanf("%lld %lld", &rounds, &big) != 2) return 0;
    for (long long i = 0; i < rounds; ++i) {
        long long x;
        scanf("%lld", &x);
        printf("%lld\n", i + 1 == rounds ? x : x + 1);
        fflush(stdout);
    }
    for (;;) if (getchar() == EOF) break;
}
"#;

const fn case(
    name: &'static str,
    language: &'static str,
    source: &'static str,
    verdict: &'static str,
) -> Case {
    super::guess::case(name, language, source, verdict)
}

pub const CASES: &[Case] = &[
    case("round trips and long lines", "cpp", CPP_OK, "Accepted"),
    case("round trips and long lines", "c", C_OK, "Accepted"),
    case("round trips and long lines", "python3", PY_OK, "Accepted"),
    case("round trips and long lines", "java", JAVA_OK, "Accepted"),
    case(
        "stops reading the long line",
        "cpp",
        CPP_STOPS_READING,
        "WrongAnswer",
    ),
    case("off by one", "cpp", CPP_OFF_BY_ONE, "WrongAnswer"),
];

#[tokio::test(flavor = "multi_thread")]
async fn high_volume_interaction_judges_every_case_to_its_verdict() {
    let app = super::corpus_app(4).await;
    let mut admin = super::Admin::new(&app, "comm_volume_admin").await;
    let mismatches = super::judge_corpus(&app, &PROBLEM, CASES, super::runs(), &mut admin).await;
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}
