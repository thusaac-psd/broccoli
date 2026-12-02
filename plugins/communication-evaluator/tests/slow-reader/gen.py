"""Test `index` of Slow Reader: n, and the manager's waits in ms before it writes and before it reads."""

import sys

index = int(sys.argv[1])
TESTS = {1: (1, 0, 0), 2: (10, 300, 500), 3: (200000, 300, 500), 4: (200000, 0, 500)}
print(*TESTS[index])
