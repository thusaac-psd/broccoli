pub use plugin_e2e_support::*;

/// The plugins these tests boot the server with.
pub fn stack() -> E2eOptions {
    plugin_e2e_support::stack_with(&["dolos"])
}

/// Shortest paths from city 1, the program the copy is made from.
pub const CPP_ORIGINAL: &str = r#"
#include <iostream>
#include <vector>
#include <queue>
#include <utility>
using namespace std;

const long long INF = (long long)4e18;

vector<long long> dijkstra(int source, const vector<vector<pair<int, int>>> &graph) {
    vector<long long> dist(graph.size(), INF);
    priority_queue<pair<long long, int>, vector<pair<long long, int>>, greater<>> pq;
    dist[source] = 0;
    pq.push({0, source});
    while (!pq.empty()) {
        auto [d, u] = pq.top();
        pq.pop();
        if (d != dist[u]) continue;
        for (auto [v, w] : graph[u]) {
            if (dist[u] + w < dist[v]) {
                dist[v] = dist[u] + w;
                pq.push({dist[v], v});
            }
        }
    }
    return dist;
}

int main() {
    int n, m;
    std::cin >> n >> m;
    vector<vector<pair<int, int>>> graph(n + 1);
    for (int i = 0; i < m; i++) {
        int a, b, c;
        std::cin >> a >> b >> c;
        graph[a].push_back({b, c});
        graph[b].push_back({a, c});
    }
    vector<long long> dist = dijkstra(1, graph);
    for (int i = 1; i <= n; i++) {
        if (dist[i] == INF) cout << -1 << '\n';
        else cout << dist[i] << '\n';
    }
    return 0;
}
"#;
