"""Test `index` of Relay: k, then k numbers below 2^60."""

import random
import sys

index = int(sys.argv[1])
rng = random.Random(index * 65537)
fixed = {1: [0], 2: [2**60 - 1], 3: [1, 2, 3, 2**59]}
if index in fixed:
    xs = fixed[index]
else:
    k = 100 if index > 10 else rng.randint(1, 100)
    xs = [rng.randrange(2 ** rng.randint(1, 60)) for _ in range(k)]
    xs[rng.randrange(k)] = rng.randrange(2**59, 2**60)
print(len(xs))
print("\n".join(map(str, xs)))
