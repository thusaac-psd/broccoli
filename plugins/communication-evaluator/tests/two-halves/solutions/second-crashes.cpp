// Machine 1 aborts after it reads its half; machine 0 is right.
#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <vector>

int main(int argc, char** argv) {
    int m;
    if (scanf("%d", &m) != 1) return 0;
    std::vector<long long> v(m);
    for (auto& x : v) scanf("%lld", &x);
    if (atoi(argv[argc - 1]) == 1) abort();
    long long mine = *std::max_element(v.begin(), v.end()), theirs;
    printf("%lld\n", mine);
    fflush(stdout);
    if (scanf("%lld", &theirs) != 1) return 0;
    printf("%ld\n", (long)std::count(v.begin(), v.end(), std::max(mine, theirs)));
    fflush(stdout);
}
