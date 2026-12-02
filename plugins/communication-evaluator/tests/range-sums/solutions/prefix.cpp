#include <vector>

static std::vector<long long> prefix;

void init(std::vector<long long> a) {
    prefix.assign(a.size() + 1, 0);
    for (size_t i = 0; i < a.size(); i++) prefix[i + 1] = prefix[i] + a[i];
}

long long query(int l, int r) { return prefix[r] - prefix[l - 1]; }
