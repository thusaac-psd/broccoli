// Sums each range on the spot: fast enough for subtask 1 only.
#include <vector>

static std::vector<long long> values;

void init(std::vector<long long> a) { values = a; }

long long query(int l, int r) {
    long long sum = 0;
    for (int i = l - 1; i < r; i++) sum += values[i];
    return sum;
}
