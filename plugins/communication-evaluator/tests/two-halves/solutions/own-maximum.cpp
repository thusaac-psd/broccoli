// Counts its own maximum, ignoring the other machine's.
#include <algorithm>
#include <cstdio>
#include <vector>

int main() {
    int m;
    if (scanf("%d", &m) != 1) return 0;
    std::vector<long long> v(m);
    for (auto& x : v) scanf("%lld", &x);
    long long mine = *std::max_element(v.begin(), v.end()), theirs;
    printf("%lld\n", mine);
    fflush(stdout);
    if (scanf("%lld", &theirs) != 1) return 0;
    printf("%ld\n", (long)std::count(v.begin(), v.end(), mine));
    fflush(stdout);
}
