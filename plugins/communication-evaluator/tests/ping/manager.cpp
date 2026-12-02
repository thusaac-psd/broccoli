// CMS manager: argv[1] is the FIFO to the contestant, argv[2] the one from
// it; stdin is the test input (k, a seed, and the jury's own fault for the
// corpus's broken-manager problems: none, crash, kill, spin or silent,
// after which round, or fragile: it keeps SIGPIPE and aborts on a failed
// read, as a manager that asserts on its input does); stdout's first line is
// the score and stderr the message.
#include <csignal>
#include <cstdio>
#include <cstdlib>
#include <cstring>

static unsigned long long state;

static unsigned long long next() {
    state ^= state << 13;
    state ^= state >> 7;
    state ^= state << 17;
    return state % 1000000000ULL;
}

int main(int argc, char** argv) {
    signal(SIGPIPE, SIG_IGN);
    if (argc < 3) return 1;
    FILE* to = fopen(argv[1], "w");
    FILE* from = fopen(argv[2], "r");
    long long k, at;
    char fault[16];
    if (scanf("%lld %llu %15s %lld", &k, &state, fault, &at) != 4 || !to || !from) return 1;
    bool fragile = strcmp(fault, "fragile") == 0;
    if (fragile) signal(SIGPIPE, SIG_DFL);
    fprintf(to, "%lld\n", k);
    fflush(to);
    for (long long round = 1; round <= k; round++) {
        if (round == at) {
            if (strcmp(fault, "crash") == 0) {
                volatile int* null = nullptr;
                return *null;
            }
            if (strcmp(fault, "kill") == 0) raise(SIGKILL);
            if (strcmp(fault, "spin") == 0)
                for (volatile unsigned long long sink = 0;; sink = sink + 1) {}
            if (strcmp(fault, "silent") == 0) return 0;
        }
        unsigned long long x = next();
        fprintf(to, "%llu\n", x);
        fflush(to);
        unsigned long long got;
        if (fscanf(from, "%llu", &got) != 1) {
            if (fragile) abort();
            printf("0\n");
            fprintf(stderr, "no answer in round %lld\n", round);
            return 0;
        }
        if (got != x + 1) {
            fprintf(to, "-1\n");
            fflush(to);
            printf("0\n");
            fprintf(stderr, "round %lld: %llu is not %llu + 1\n", round, got, x);
            return 0;
        }
    }
    printf("1\n");
    fprintf(stderr, "%lld rounds\n", k);
    return 0;
}
