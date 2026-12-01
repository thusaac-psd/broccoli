// CMS manager: argv[1] is the FIFO to the contestant, argv[2] the one from
// it; stdin is the test input (n, the array, q, a seed, and 1 when every
// question spans almost the whole array); stdout's first line is the score
// and stderr the message.
#include <csignal>
#include <cstdio>
#include <vector>

static unsigned long long state;

static unsigned long long next() {
    state ^= state << 13;
    state ^= state >> 7;
    state ^= state << 17;
    return state;
}

int main(int argc, char** argv) {
    signal(SIGPIPE, SIG_IGN);
    if (argc < 3) return 1;
    FILE* to = fopen(argv[1], "w");
    FILE* from = fopen(argv[2], "r");
    int n, q;
    if (scanf("%d", &n) != 1 || !to || !from) return 1;
    std::vector<long long> prefix(n + 1);
    fprintf(to, "%d\n", n);
    for (int i = 1; i <= n; i++) {
        long long a;
        if (scanf("%lld", &a) != 1) return 1;
        prefix[i] = prefix[i - 1] + a;
        fprintf(to, i == n ? "%lld\n" : "%lld ", a);
    }
    int wide;
    if (scanf("%d %llu %d", &q, &state, &wide) != 3) return 1;
    // A wide question starts in the array's first hundredth and ends in its
    // last.
    int span = wide ? n / 100 + 1 : n;
    fprintf(to, "%d\n", q);
    fflush(to);
    long long last = 0;
    for (int k = 1; k <= q; k++) {
        int l = (int)((next() ^ (unsigned long long)last) % span) + 1;
        int r = wide ? n - (int)(next() % (unsigned long long)span)
                     : l + (int)(next() % (unsigned long long)(n - l + 1));
        if (r < l) r = l;
        fprintf(to, "%d %d\n", l, r);
        fflush(to);
        long long got;
        if (fscanf(from, "%lld", &got) != 1) {
            printf("0\n");
            fprintf(stderr, "no answer to question %d\n", k);
            return 0;
        }
        if (got != prefix[r] - prefix[l - 1]) {
            printf("0\n");
            fprintf(stderr, "question %d: the sum of [%d, %d] is not %lld\n", k, l, r, got);
            return 0;
        }
        last = got;
    }
    printf("1\n");
    fprintf(stderr, "%d answers\n", q);
    return 0;
}
