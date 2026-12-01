"""Test `index` of XOR Stream: q and the questions' seed."""

import sys

index = int(sys.argv[1])
SIZES = {1: 1, 2: 10, 3: 1000, 4: 3000, 5: 5000, 6: 10000, 7: 10000}
print(SIZES[index], 88172645463325252 + index)
