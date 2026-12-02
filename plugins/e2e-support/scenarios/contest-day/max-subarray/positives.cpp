#include <cstdio>
// Adds up every positive number, as if they were adjacent.
int main() {
    int n;
    if (scanf("%d", &n) != 1) return 0;
    long long total = 0, x;
    for (int i = 0; i < n; i++) {
        scanf("%lld", &x);
        if (x > 0) total += x;
    }
    printf("%lld\n", total);
}
