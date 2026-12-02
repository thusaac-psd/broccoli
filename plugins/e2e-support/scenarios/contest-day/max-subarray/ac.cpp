#include <algorithm>
#include <cstdio>
int main() {
    int n;
    if (scanf("%d", &n) != 1) return 0;
    long long best, current, x;
    scanf("%lld", &x);
    best = current = x;
    for (int i = 1; i < n; i++) {
        scanf("%lld", &x);
        current = std::max(x, current + x);
        best = std::max(best, current);
    }
    printf("%lld\n", best);
}
