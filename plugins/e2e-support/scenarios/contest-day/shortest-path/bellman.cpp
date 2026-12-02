#include <cstdio>
#include <vector>
// Relaxes every edge n times: O(n m).
int main() {
    int n, m;
    if (scanf("%d %d", &n, &m) != 2) return 0;
    std::vector<int> a(m), b(m);
    for (int i = 0; i < m; i++) scanf("%d %d", &a[i], &b[i]);
    const int inf = 1 << 30;
    std::vector<int> dist(n + 1, inf);
    dist[1] = 0;
    for (int round = 0; round < n; round++)
        for (int i = 0; i < m; i++) {
            if (dist[a[i]] + 1 < dist[b[i]]) dist[b[i]] = dist[a[i]] + 1;
            if (dist[b[i]] + 1 < dist[a[i]]) dist[a[i]] = dist[b[i]] + 1;
        }
    printf("%d\n", dist[n] == inf ? -1 : dist[n]);
}
