#include <stdio.h>

int main(void) {
    long long k, x;
    if (scanf("%lld", &k) != 1) return 0;
    while (k--) {
        if (scanf("%lld", &x) != 1 || x < 0) return 0;
        printf("%lld\n", x + 1);
        fflush(stdout);
    }
    return 0;
}
