#include <cstdio>
int main() {
    int first = getchar();
    volatile int* nowhere = nullptr;
    *nowhere = first;
    printf("%d\n", first);
}
