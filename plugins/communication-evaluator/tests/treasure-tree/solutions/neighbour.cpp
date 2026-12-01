// Returns the answer to its first question instead of the vertex it asked.
#include <utility>
#include <vector>

int ask(int v);

int find_treasure(int n, std::vector<std::pair<int, int>> edges) {
    int reply = ask(1);
    return reply == 0 ? 1 : reply;
}
