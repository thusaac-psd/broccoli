// Asks the centroid of the vertices still possible: the answer leaves at
// most half of them, so at most floor(log2 n) + 1 questions.
#include <utility>
#include <vector>

int ask(int v);

int find_treasure(int n, std::vector<std::pair<int, int>> edges) {
    std::vector<std::vector<int>> adjacent(n + 1);
    for (auto [u, v] : edges) {
        adjacent[u].push_back(v);
        adjacent[v].push_back(u);
    }
    std::vector<bool> removed(n + 1);
    std::vector<int> size(n + 1), parent(n + 1), order;
    int root = 1;
    while (true) {
        order.assign(1, root);
        parent[root] = 0;
        for (size_t i = 0; i < order.size(); i++)
            for (int next : adjacent[order[i]])
                if (!removed[next] && next != parent[order[i]]) {
                    parent[next] = order[i];
                    order.push_back(next);
                }
        for (size_t i = order.size(); i-- > 0;) {
            size[order[i]] = 1;
            for (int next : adjacent[order[i]])
                if (!removed[next] && next != parent[order[i]]) size[order[i]] += size[next];
        }
        int total = order.size(), centroid = root;
        for (int v : order) {
            int largest = total - size[v];
            for (int next : adjacent[v])
                if (!removed[next] && next != parent[v] && size[next] > largest) largest = size[next];
            if (2 * largest <= total) {
                centroid = v;
                break;
            }
        }
        int reply = ask(centroid);
        if (reply == 0) return centroid;
        removed[centroid] = true;
        root = reply;
    }
}
