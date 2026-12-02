// CMS manager: argv[1] is the FIFO to the contestant, argv[2] the one from
// it; stdin is the test input (n, the edges, the treasure); stdout's first
// line is the score and stderr the message.
#include <csignal>
#include <cstdio>
#include <vector>

static int verdict(double score, const char* message, long long asked) {
    printf("%g\n", score);
    fprintf(stderr, "%s (%lld questions)\n", message, asked);
    return 0;
}

int main(int argc, char** argv) {
    signal(SIGPIPE, SIG_IGN);
    if (argc < 3) return 1;
    FILE* to = fopen(argv[1], "w");
    FILE* from = fopen(argv[2], "r");
    int n;
    if (scanf("%d", &n) != 1 || !to || !from) return 1;
    std::vector<std::vector<int>> adjacent(n + 1);
    fprintf(to, "%d\n", n);
    for (int i = 1; i < n; i++) {
        int u, v;
        if (scanf("%d %d", &u, &v) != 2) return 1;
        adjacent[u].push_back(v);
        adjacent[v].push_back(u);
        fprintf(to, "%d %d\n", u, v);
    }
    fflush(to);
    int treasure;
    if (scanf("%d", &treasure) != 1) return 1;
    // toward[v]: v's neighbour on the path to the treasure.
    std::vector<int> toward(n + 1, 0), queue{treasure};
    std::vector<bool> seen(n + 1);
    seen[treasure] = true;
    for (size_t head = 0; head < queue.size(); head++)
        for (int next : adjacent[queue[head]])
            if (!seen[next]) {
                seen[next] = true;
                toward[next] = queue[head];
                queue.push_back(next);
            }
    long long levels = 0;
    while ((2LL << levels) <= n) levels++;
    long long L = levels + 1, asked = 0;
    while (true) {
        char op[2];
        int v;
        if (fscanf(from, "%1s %d", op, &v) != 2) return verdict(0, "the program stopped", asked);
        if (op[0] == '!') {
            if (v != treasure) return verdict(0, "that is not the treasure", asked);
            if (asked <= L) return verdict(1, "found", asked);
            if (asked <= 2 * L) return verdict(0.5, "found, with more than L questions", asked);
            return verdict(0.2, "found, with more than 2L questions", asked);
        }
        if (op[0] != '?' || v < 1 || v > n || ++asked > n) {
            fprintf(to, "-1\n");
            fflush(to);
            return verdict(0, "a malformed question, or more than n", asked);
        }
        fprintf(to, "%d\n", v == treasure ? 0 : toward[v]);
        fflush(to);
    }
}
