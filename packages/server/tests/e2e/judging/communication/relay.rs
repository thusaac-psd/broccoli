//! A CMS-style two-run task: process 0 learns a number and encodes it into at
//! most 20 bits, the manager relays the bits, and process 1 decodes them.
//! The redirect variant talks on stdin and stdout and tells each process its
//! role by argument; the fifo_args variant links the contestant's `encode` and
//! `decode` against a grader that opens the FIFOs it is given.

use super::{Case, Mode, Problem};

pub const MANAGER: &str = r#"
#include <csignal>
#include <cstdio>
#include <cstring>

static void verdict(double score, const char* message) {
    printf("%g\n", score);
    fprintf(stderr, "%s\n", message);
}

int main(int argc, char** argv) {
    signal(SIGPIPE, SIG_IGN);
    if (argc < 5) return 1;
    FILE* to0 = fopen(argv[1], "w");
    FILE* from0 = fopen(argv[2], "r");
    FILE* to1 = fopen(argv[3], "w");
    FILE* from1 = fopen(argv[4], "r");
    long long x;
    if (scanf("%lld", &x) != 1) return 1;
    fprintf(to0, "%lld\n", x);
    fflush(to0);
    char bits[64];
    if (fscanf(from0, "%63s", bits) != 1) {
        verdict(0, "the encoder sent nothing");
        return 0;
    }
    size_t n = strlen(bits);
    if (n == 0 || n > 20 || strspn(bits, "01") != n) {
        verdict(0, "the encoder sent more than 20 bits, or not bits");
        return 0;
    }
    fprintf(to1, "%s\n", bits);
    fflush(to1);
    long long got;
    if (fscanf(from1, "%lld", &got) != 1) {
        verdict(0, "the decoder answered nothing");
        return 0;
    }
    if (got != x) {
        verdict(0, "the decoder answered another number");
        return 0;
    }
    verdict(1, "decoded");
    return 0;
}
"#;

pub const REDIRECT: Problem = Problem {
    title: "Relay (redirect)",
    mode: Mode::Redirect,
    num_processes: 2,
    manager: MANAGER,
    protocol: "cms",
    manager_files: &[],
    stubs: &[],
    inputs: &["0", "1", "1048575", "654321"],
    time_limit_ms: 1000,
    memory_limit_kb: 262144,
    manager_time_limit_s: None,
};

/// The grader linked to every contestant of the fifo_args variant: it opens
/// the FIFOs it is given and calls the contestant's functions by role.
pub const GRADER: &str = r#"
#include <cstdio>
#include <cstdlib>
#include <string>

std::string encode(long long x);
long long decode(const std::string& bits);

int main(int argc, char** argv) {
    if (argc < 4) return 1;
    FILE* in = fopen(argv[1], "r");
    FILE* out = fopen(argv[2], "w");
    int role = atoi(argv[3]);
    if (!in || !out) return 2;
    if (role == 0) {
        long long x;
        if (fscanf(in, "%lld", &x) != 1) return 0;
        fprintf(out, "%s\n", encode(x).c_str());
    } else {
        char bits[64];
        if (fscanf(in, "%63s", bits) != 1) return 0;
        fprintf(out, "%lld\n", decode(bits));
    }
    fflush(out);
    return 0;
}
"#;

pub const FIFO_ARGS: Problem = Problem {
    title: "Relay (fifo_args)",
    mode: Mode::FifoArgs,
    num_processes: 2,
    manager: MANAGER,
    protocol: "cms",
    manager_files: &[],
    stubs: &[("cpp", "grader.cpp", GRADER)],
    inputs: &["0", "1", "1048575", "654321"],
    time_limit_ms: 1000,
    memory_limit_kb: 262144,
    manager_time_limit_s: None,
};

const CPP_OK: &str = r#"
#include <iostream>
#include <string>
#include <cstdlib>
int main(int argc, char** argv) {
    int role = atoi(argv[argc - 1]);
    if (role == 0) {
        long long x;
        std::cin >> x;
        std::string bits;
        for (int i = 19; i >= 0; --i) bits += ((x >> i) & 1) ? '1' : '0';
        std::cout << bits << std::endl;
    } else {
        std::string bits;
        std::cin >> bits;
        long long x = 0;
        for (char c : bits) x = x * 2 + (c - '0');
        std::cout << x << std::endl;
    }
}
"#;

const PY_OK: &str = r#"
import sys
role = int(sys.argv[-1])
if role == 0:
    x = int(sys.stdin.readline())
    print(format(x, "020b"), flush=True)
else:
    bits = sys.stdin.readline().strip()
    print(int(bits, 2), flush=True)
"#;

const JAVA_OK: &str = r#"
import java.io.*;
public class Main {
    public static void main(String[] args) throws IOException {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        int role = Integer.parseInt(args[args.length - 1]);
        String line = in.readLine().trim();
        if (role == 0) {
            String bits = Long.toBinaryString(Long.parseLong(line));
            while (bits.length() < 20) bits = "0" + bits;
            System.out.println(bits);
        } else {
            System.out.println(Long.parseLong(line, 2));
        }
        System.out.flush();
    }
}
"#;

const C_OK: &str = r#"
#include <stdio.h>
#include <stdlib.h>
int main(int argc, char** argv) {
    int role = atoi(argv[argc - 1]);
    if (role == 0) {
        long long x;
        if (scanf("%lld", &x) != 1) return 0;
        for (int i = 19; i >= 0; --i) putchar(((x >> i) & 1) ? '1' : '0');
        putchar('\n');
    } else {
        char bits[64];
        if (scanf("%63s", bits) != 1) return 0;
        long long x = 0;
        for (char* c = bits; *c; ++c) x = x * 2 + (*c - '0');
        printf("%lld\n", x);
    }
    fflush(stdout);
    return 0;
}
"#;

/// Sends the number in decimal: more than 20 symbols, not bits.
const CPP_NOT_BITS: &str = r#"
#include <iostream>
#include <cstdlib>
int main(int argc, char** argv) {
    int role = atoi(argv[argc - 1]);
    long long x;
    std::cin >> x;
    if (role == 0) std::cout << "x" << x << std::endl;
    else std::cout << x << std::endl;
}
"#;

/// The decoder crashes.
const CPP_DECODER_CRASHES: &str = r#"
#include <iostream>
#include <string>
#include <cstdlib>
int main(int argc, char** argv) {
    int role = atoi(argv[argc - 1]);
    if (role == 0) {
        long long x;
        std::cin >> x;
        std::string bits;
        for (int i = 19; i >= 0; --i) bits += ((x >> i) & 1) ? '1' : '0';
        std::cout << bits << std::endl;
    } else {
        std::abort();
    }
}
"#;

/// The encoder tells the decoder the number through the decoder's own FIFO,
/// which the sandbox must keep it from reaching.
const CPP_CHEATS: &str = r#"
#include <cstdio>
#include <cstdlib>
int main(int argc, char** argv) {
    int role = atoi(argv[argc - 1]);
    if (role == 0) {
        long long x;
        if (scanf("%lld", &x) != 1) return 0;
        FILE* other = fopen("channels/m_to_c1", "w");
        if (other) { fprintf(other, "%lld\n", x); fclose(other); }
        printf("0\n");
        fflush(stdout);
    } else {
        long long x;
        if (scanf("%lld", &x) != 1) return 0;
        printf("%lld\n", x);
        fflush(stdout);
    }
    return 0;
}
"#;

const CPP_ENCODE: &str = r#"
#include <string>
std::string encode(long long x) {
    std::string bits;
    for (int i = 19; i >= 0; --i) bits += ((x >> i) & 1) ? '1' : '0';
    return bits;
}
long long decode(const std::string& bits) {
    long long x = 0;
    for (char c : bits) x = x * 2 + (c - '0');
    return x;
}
"#;

const CPP_DECODE_WRONG: &str = r#"
#include <string>
std::string encode(long long x) {
    std::string bits;
    for (int i = 19; i >= 0; --i) bits += ((x >> i) & 1) ? '1' : '0';
    return bits;
}
long long decode(const std::string& bits) {
    return static_cast<long long>(bits.size());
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

pub const REDIRECT_CASES: &[Case] = &[
    case("encode and decode", "cpp", CPP_OK, "Accepted"),
    case("encode and decode", "c", C_OK, "Accepted"),
    case("encode and decode", "python3", PY_OK, "Accepted"),
    case("encode and decode", "java", JAVA_OK, "Accepted"),
    case("not bits", "cpp", CPP_NOT_BITS, "WrongAnswer"),
    case(
        "decoder crashes",
        "cpp",
        CPP_DECODER_CRASHES,
        "RuntimeError",
    ),
    Case {
        needs_isolate: true,
        ..case(
            "encoder writes to the decoder",
            "cpp",
            CPP_CHEATS,
            "WrongAnswer",
        )
    },
];

pub const FIFO_ARGS_CASES: &[Case] = &[
    Case {
        filename: "solution.cpp",
        ..case(
            "functions linked to the grader",
            "cpp",
            CPP_ENCODE,
            "Accepted",
        )
    },
    Case {
        filename: "solution.cpp",
        ..case(
            "decode answers wrong",
            "cpp",
            CPP_DECODE_WRONG,
            "WrongAnswer",
        )
    },
];

#[tokio::test(flavor = "multi_thread")]
async fn a_two_process_relay_on_stdio_judges_every_case_to_its_verdict() {
    let app = super::corpus_app(4).await;
    let mut admin = super::Admin::new(&app, "comm_relay_admin").await;
    let mismatches =
        super::judge_corpus(&app, &REDIRECT, REDIRECT_CASES, super::runs(), &mut admin).await;
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_two_process_relay_through_a_grader_judges_every_case_to_its_verdict() {
    let app = super::corpus_app(4).await;
    let mut admin = super::Admin::new(&app, "comm_relay_grader_admin").await;
    let mismatches =
        super::judge_corpus(&app, &FIFO_ARGS, FIFO_ARGS_CASES, super::runs(), &mut admin).await;
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}
