import sys
from collections import deque
data = sys.stdin.buffer.read().split()
n, m = int(data[0]), int(data[1])
adj = [[] for _ in range(n + 1)]
for i in range(m):
    a, b = int(data[2 + 2 * i]), int(data[3 + 2 * i])
    adj[a].append(b)
    adj[b].append(a)
dist = [-1] * (n + 1)
dist[1] = 0
queue = deque([1])
while queue:
    v = queue.popleft()
    for w in adj[v]:
        if dist[w] < 0:
            dist[w] = dist[v] + 1
            queue.append(w)
print(dist[n])
