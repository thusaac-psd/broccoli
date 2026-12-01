"""Test `index` of Range Sums: n, the array, q and the questions' seed.
Tests 1-10 are subtask 1 (n, q <= 1000), 11-30 subtask 2."""

import random
import sys

index = int(sys.argv[1])
rng = random.Random(index * 31337)
if index <= 10:
    n = [1, 2, 1000, 1000][index - 1] if index <= 4 else rng.randint(1, 1000)
    q = 1000 if index >= 3 else 5
elif index >= 28:
    n, q = 500000, 100000
else:
    n, q = rng.randint(10000, 200000), rng.randint(20000, 100000)
top = 10**9 if index % 3 else rng.choice([0, 1, 10**9])
a = [rng.randint(0, top) for _ in range(n)]
print(n)
print(" ".join(map(str, a)))
print(q, rng.randint(1, 2**62))
