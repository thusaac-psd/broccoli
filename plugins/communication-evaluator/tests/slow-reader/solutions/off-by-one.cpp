// Reads n, then writes 0..n-1: every number is one short.
#include <cstdio>

int main() {
    long long n;
    if (scanf("%lld", &n) != 1) return 0;
    for (long long i = 0; i < n; i++) printf("%lld\n", i);
    fflush(stdout);
}
