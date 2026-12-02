#include <stdio.h>

int main(void) {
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
    return 0;
}
