#include <stdio.h>

int main(void) {
    long long q;
    if (scanf("%lld", &q) != 1) return 0;
    while (q--) {
        unsigned long long a, b;
        if (scanf("%llu %llu", &a, &b) != 2) return 0;
        printf("%llu\n", a ^ b);
        fflush(stdout);
    }
    return 0;
}
