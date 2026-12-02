"""Test `index` of Treasure: n, the n - 1 edges, then the treasure.
Tests 1-8 are subtask 1 (n <= 10), 9-20 subtask 2 (paths), 21-40 the rest."""

import random
import sys

index = int(sys.argv[1])
rng = random.Random(index * 1000003)

if index <= 8:
    n, shape = [1, 2, 3, 10][index - 1] if index <= 4 else rng.randint(4, 10), "random"
elif index <= 20:
    n, shape = (200000 if index >= 19 else rng.randint(2, 50000)), "path"
else:
    n = 200000 if index >= 38 else rng.randint(2, 50000)
    shape = ["random", "star", "binary", "caterpillar", "broom"][index % 5]

parent = [0] * (n + 1)
for v in range(2, n + 1):
    if shape == "path":
        parent[v] = v - 1
    elif shape == "star":
        parent[v] = 1
    elif shape == "binary":
        parent[v] = v // 2
    elif shape == "caterpillar":
        parent[v] = v - 1 if v % 2 == 0 or v < 3 else v - 2
    elif shape == "broom":
        parent[v] = v - 1 if v <= n // 2 else rng.randint(max(1, n // 2 - 5), n // 2)
    else:
        parent[v] = rng.randint(max(1, v - 5), v - 1) if index % 2 else rng.randint(1, v - 1)

label = list(range(1, n + 1))
rng.shuffle(label)
label = [0] + label
edges = [(label[v], label[parent[v]]) for v in range(2, n + 1)]
rng.shuffle(edges)
treasure = label[rng.choice([1, n, rng.randint(1, n)])]
out = [str(n)]
out += [f"{u} {v}" for u, v in edges]
out.append(str(treasure))
print("\n".join(out))
