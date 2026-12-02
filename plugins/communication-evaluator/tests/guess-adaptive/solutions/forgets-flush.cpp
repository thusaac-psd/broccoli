// Never flushes, so the jury never sees a question and both wait forever.
#include <cstdio>

int main() {
    int t;
    long long n;
    if (scanf("%d %lld", &t, &n) != 2) return 0;
    printf("? %lld\n", (n + 1) / 2);
    char reply[4];
    scanf("%3s", reply);
}
