"""Test `index` of Two Halves: each half as m and its m numbers."""

import random
import sys

index = int(sys.argv[1])
rng = random.Random(index * 271828)
for half in range(2):
    m = [1, 3, 1000, 100000][min(index, 4) - 1] if index <= 4 else rng.randint(1, 100000)
    top = rng.choice([1, 5, 10**9])
    print(m)
    print(" ".join(str(rng.randint(1, top)) for _ in range(m)))
