// Narrows the first game down, then dereferences null instead of answering.
#include <cstdio>

int main() {
    int t;
    long long n;
    if (scanf("%d %lld", &t, &n) != 2) return 0;
    long long lo = 1, hi = n;
    while (lo < hi) {
        long long mid = (lo + hi + 1) / 2;
        printf("? %lld\n", mid);
        fflush(stdout);
        char reply[4];
        if (scanf("%3s", reply) != 1 || reply[0] == '-') return 0;
        if (reply[0] == '>') lo = mid; else hi = mid - 1;
    }
    volatile int* null = nullptr;
    return *null + (int)lo;
}
