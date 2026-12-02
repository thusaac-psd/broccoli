import os
import sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "common"))
from gen_common import rng, size, write

index = int(sys.argv[1])
r = rng("shortest-path", index)
n = size(index, 76, 100_000)
m = min(2 * n, size(index, 76, 200_000, low=1))
edges = []
if index % 4 == 0:
    edges = [(i, i + 1) for i in range(1, n)]
while len(edges) < m:
    a, b = r.randint(1, n), r.randint(1, n)
    if a != b:
        edges.append((a, b))
r.shuffle(edges)
write(f"{n} {len(edges)}\n" + "".join(f"{a} {b}\n" for a, b in edges))
