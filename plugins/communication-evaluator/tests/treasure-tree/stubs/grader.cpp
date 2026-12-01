// Gives the contestant's find_treasure the tree and answers its questions
// through standard input and output.
#include <cstdio>
#include <cstdlib>
#include <utility>
#include <vector>

int find_treasure(int n, std::vector<std::pair<int, int>> edges);

int ask(int v) {
    printf("? %d\n", v);
    fflush(stdout);
    int reply;
    if (scanf("%d", &reply) != 1 || reply < 0) exit(0);
    return reply;
}

int main() {
    int n;
    if (scanf("%d", &n) != 1) return 0;
    std::vector<std::pair<int, int>> edges(n - 1);
    for (auto& [u, v] : edges)
        if (scanf("%d %d", &u, &v) != 2) return 0;
    int found = find_treasure(n, edges);
    printf("! %d\n", found);
    fflush(stdout);
}
