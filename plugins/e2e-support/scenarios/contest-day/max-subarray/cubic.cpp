#include <cstdio>
#include <vector>
// Tries every subarray, summing each from scratch.
int main() {
    int n;
    if (scanf("%d", &n) != 1) return 0;
    std::vector<long long> a(n);
    for (auto& x : a) scanf("%lld", &x);
    long long best = a[0];
    for (int i = 0; i < n; i++)
        for (int j = i; j < n; j++) {
            long long s = 0;
            for (int k = i; k <= j; k++) s += a[k];
            if (s > best) best = s;
        }
    printf("%lld\n", best);
}
