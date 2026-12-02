// Correct, but spends 130% of the time limit of its own CPU time first.
#include <cstdio>
#include <ctime>

static void burn() {
    // CPU time, not wall time: the limit charges only the program's own.
    volatile unsigned long long sink = 0;
    while (clock() < (clock_t)(1.3 * 3.0 * CLOCKS_PER_SEC)) sink = sink + 1;
}

int main() {
    burn();
    int t;
    if (scanf("%d", &t) != 1) return 0;
    while (t--) {
        long long n;
        if (scanf("%lld", &n) != 1) return 0;
        long long lo = 1, hi = n;
        while (lo < hi) {
            long long mid = (lo + hi + 1) / 2;
            printf("? %lld\n", mid);
            fflush(stdout);
            char reply[4];
            if (scanf("%3s", reply) != 1 || reply[0] == '-') return 0;
            if (reply[0] == '>') lo = mid; else hi = mid - 1;
        }
        printf("! %lld\n", lo);
        fflush(stdout);
        int verdict;
        if (scanf("%d", &verdict) != 1 || verdict != 1) return 0;
    }
}
