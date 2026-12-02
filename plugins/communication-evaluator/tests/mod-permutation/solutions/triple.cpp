// Asks a redundant third question per pair: 3(n - 1) questions, over 2n.
#include <cstdio>
#include <cstdlib>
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
    int n;
    if (scanf("%d", &n) != 1) return 0;
    std::vector<int> p(n + 1);
    int a = 1;
    for (int i = 2; i <= n; i++) {
        int x = ask(a, i), y = ask(i, a);
        ask(a, i);
        if (x > y) {
            p[a] = x;
            a = i;
        } else {
            p[i] = y;
        }
    }
    p[a] = n;
    std::string line = "!";
    for (int i = 1; i <= n; i++) line += " " + std::to_string(p[i]);
    puts(line.c_str());
    fflush(stdout);
}
