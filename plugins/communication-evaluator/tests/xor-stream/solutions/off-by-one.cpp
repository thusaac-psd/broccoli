// Answers a xor b xor 1 on the last question of each test.
#include <cstdio>

int main() {
    long long q;
    if (scanf("%lld", &q) != 1) return 0;
    while (q--) {
        unsigned long long a, b;
        if (scanf("%llu %llu", &a, &b) != 2) return 0;
        printf("%llu\n", (a ^ b) ^ (q == 0 ? 1 : 0));
        fflush(stdout);
    }
}
