// Correct, but keeps a 1 GiB table it touches, over the 256 MiB limit.
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

static int ask(int i, int j) {
    printf("? %d %d\n", i, j);
    fflush(stdout);
    int r;
    if (scanf("%d", &r) != 1 || r < 0) exit(0);
    return r;
}

int main() {
    static const size_t bytes = size_t(1) << 30;
    char* table = (char*)malloc(bytes);
    if (table) memset(table, 1, bytes);
    int n;
    if (scanf("%d", &n) != 1) return 0;
    std::vector<int> p(n + 1);
    int a = 1;
    for (int i = 2; i <= n; i++) {
        int x = ask(a, i), y = ask(i, a);
        if (x > y) {
            p[a] = x;
            a = i;
        } else {
            p[i] = y;
        }
    }
    p[a] = n + (table ? table[n] - 1 : 0);
    std::string line = "!";
    for (int i = 1; i <= n; i++) line += " " + std::to_string(p[i]);
    puts(line.c_str());
    fflush(stdout);
}
