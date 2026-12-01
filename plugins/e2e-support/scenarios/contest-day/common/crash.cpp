#include <cstdio>
int main() {
    int n;
    if (scanf("%d", &n) != 1) return 0;
    volatile int* nowhere = nullptr;
    *nowhere = n;
    printf("%d\n", n);
}
