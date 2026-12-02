/* Answers the first number wrongly, then ignores the jury's -1 and keeps answering. */
#include <stdio.h>

int main(void) {
    long long k, x;
    if (scanf("%lld %lld", &k, &x) != 2) return 0;
    printf("%lld\n", x);
    fflush(stdout);
    for (;;) {
        printf("1\n");
        fflush(stdout);
    }
}
