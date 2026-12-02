# Asks the centroid of the vertices still possible.
def find_treasure(n, edges):
    adjacent = [[] for _ in range(n + 1)]
    for u, v in edges:
        adjacent[u].append(v)
        adjacent[v].append(u)
    removed = [False] * (n + 1)
    parent = [0] * (n + 1)
    size = [0] * (n + 1)
    root = 1
    while True:
        order = [root]
        parent[root] = 0
        for u in order:
            for w in adjacent[u]:
                if not removed[w] and w != parent[u]:
                    parent[w] = u
                    order.append(w)
        for u in reversed(order):
            size[u] = 1 + sum(size[w] for w in adjacent[u] if not removed[w] and w != parent[u])
        total = len(order)
        centroid = root
        for u in order:
            largest = total - size[u]
            for w in adjacent[u]:
                if not removed[w] and w != parent[u] and size[w] > largest:
                    largest = size[w]
            if 2 * largest <= total:
                centroid = u
                break
        reply = ask(centroid)
        if reply == 0:
            return centroid
        removed[centroid] = True
        root = reply
