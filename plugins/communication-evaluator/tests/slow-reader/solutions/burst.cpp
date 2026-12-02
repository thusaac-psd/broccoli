// Reads n, then writes 1..n at once, before the jury reads any of it.
#include <cstdio>

int main() {
    long long n;
    if (scanf("%lld", &n) != 1) return 0;
    for (long long i = 1; i <= n; i++) printf("%lld\n", i);
    fflush(stdout);
}
