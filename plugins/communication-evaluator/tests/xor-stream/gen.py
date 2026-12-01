"""Test `index` of XOR Stream: q and the questions' seed."""

import sys

index = int(sys.argv[1])
SIZES = {1: 1, 2: 10, 3: 1000, 4: 100000, 5: 200000, 6: 300000, 7: 300000}
print(SIZES[index], 88172645463325252 + index)
