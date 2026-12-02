import os
import sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "common"))
from gen_common import rng, size, write

index = int(sys.argv[1])
r = rng("palindrome", index)
n = size(index, 60, 400_000)
if index % 5 == 0:
    s = "a" * n
elif index % 5 == 1:
    half = "".join(r.choice("ab") for _ in range(n // 2))
    s = half + half[::-1]
else:
    s = "".join(r.choice("ab") for _ in range(n))
write(f"{s}\n")
