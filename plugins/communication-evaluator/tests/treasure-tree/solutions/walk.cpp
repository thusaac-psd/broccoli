// Walks from vertex 1 toward the treasure, one question a step: full marks
// only where the treasure is near vertex 1.
#include <utility>
#include <vector>

int ask(int v);

int find_treasure(int n, std::vector<std::pair<int, int>> edges) {
    int v = 1;
    while (true) {
        int next = ask(v);
        if (next == 0) return v;
        v = next;
    }
}
