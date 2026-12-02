"""Test `index` of Remainders: n, then the hidden permutation."""

import random
import sys

index = int(sys.argv[1])
rng = random.Random(index * 104729)

SIZES = {1: 1, 2: 2, 3: 3, 4: 10, 5: 1000, 6: 50000, 7: 100000, 8: 100000, 9: 100000, 10: 99999}
n = SIZES[index]
p = list(range(1, n + 1))
if index == 8:
    p.reverse()
elif index != 9:
    rng.shuffle(p)
print(n)
print(" ".join(map(str, p)))
