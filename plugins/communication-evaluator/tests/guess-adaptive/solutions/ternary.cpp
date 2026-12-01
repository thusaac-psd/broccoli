// Splits at a third instead of the middle: against the adaptive jury that
// takes about log_{3/2} n questions, more than the limit.
#include <cstdio>

int main() {
    int t;
    if (scanf("%d", &t) != 1) return 0;
    while (t--) {
        long long n;
        if (scanf("%lld", &n) != 1) return 0;
        long long lo = 1, hi = n;
        while (lo < hi) {
            long long mid = lo + (hi - lo + 2) / 3;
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
