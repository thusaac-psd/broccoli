/* Asks nothing and answers p_i = i + 1 (and p_n = 1) in one line of up to 600 KB: wrong, and the interactor stops reading at the first wrong value. */
#include <stdio.h>

int main(void) {
    int n;
    if (scanf("%d", &n) != 1) return 0;
    printf("!");
    for (int i = 1; i <= n; i++) printf(" %d", i % n + 1);
    printf("\n");
    fflush(stdout);
    return 0;
}
