import os
import sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "common"))
from gen_common import rng, size, write

index = int(sys.argv[1])
r = rng("sum", index)
n = size(index, 70, 180_000)
bound = 10**9 if index % 2 == 0 else 1000
numbers = [r.randint(-bound, bound) for _ in range(n)]
write(f"{n}\n{' '.join(map(str, numbers))}\n")
