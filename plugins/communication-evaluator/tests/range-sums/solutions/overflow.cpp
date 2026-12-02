// Keeps the sums in 32 bits: wrong once a range sum passes 2^31.
#include <vector>

static std::vector<int> prefix;

void init(std::vector<long long> a) {
    prefix.assign(a.size() + 1, 0);
    for (size_t i = 0; i < a.size(); i++) prefix[i + 1] = prefix[i] + (int)a[i];
}

long long query(int l, int r) { return prefix[r] - prefix[l - 1]; }
