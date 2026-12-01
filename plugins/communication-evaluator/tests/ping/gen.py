"""Test `index` of Ping: k, the jury's seed, and the jury's own fault
(`python3 gen.py <index> [fault]`, `none` by default) with the round it
strikes in."""

import sys

index = int(sys.argv[1])
fault = sys.argv[2] if len(sys.argv) > 2 else "none"
k = [1, 10, 1000, 10000][(index - 1) % 4]
print(k, 6364136223846793005 + index, fault, min(k, 3))
