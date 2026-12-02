// Guesses 1 at once, then ignores the jury's -1 and keeps asking forever.
#include <cstdio>

int main() {
    int t;
    long long n;
    if (scanf("%d %lld", &t, &n) != 2) return 0;
    printf("! 1\n");
    fflush(stdout);
    while (true) {
        printf("? 1\n");
        fflush(stdout);
    }
}
