// CMS manager: argv[1] is the FIFO to the contestant, argv[2] the one from
// it; stdin is the test input; stdout's first line is the score and stderr
// the message the contestant sees.
#include <csignal>
#include <cstdio>

static unsigned long long state;

static unsigned long long next() {
    state ^= state << 13;
    state ^= state >> 7;
    state ^= state << 17;
    return state & ((1ULL << 60) - 1);
}

int main(int argc, char** argv) {
    signal(SIGPIPE, SIG_IGN);
    if (argc < 3) return 1;
    FILE* to = fopen(argv[1], "w");
    FILE* from = fopen(argv[2], "r");
    long long q;
    if (scanf("%lld %llu", &q, &state) != 2 || !to || !from) return 1;
    fprintf(to, "%lld\n", q);
    fflush(to);
    unsigned long long last = 0;
    for (long long k = 1; k <= q; k++) {
        unsigned long long a = next() ^ (last & 0xffff), b = next();
        fprintf(to, "%llu %llu\n", a, b);
        fflush(to);
        unsigned long long got;
        if (fscanf(from, "%llu", &got) != 1) {
            printf("0\n");
            fprintf(stderr, "no answer to question %lld\n", k);
            return 0;
        }
        if (got != (a ^ b)) {
            printf("0\n");
            fprintf(stderr, "question %lld: %llu xor %llu is not %llu\n", k, a, b, got);
            return 0;
        }
        last = got;
    }
    printf("1\n");
    fprintf(stderr, "%lld answers\n", q);
    return 0;
}
