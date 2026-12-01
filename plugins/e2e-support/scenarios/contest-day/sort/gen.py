import os
import sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "common"))
from gen_common import rng, size, write

index = int(sys.argv[1])
r = rng("sort", index)
n = size(index, 60, 150_000)
numbers = [r.randint(-10**9, 10**9) for _ in range(n)]
write(f"{n}\n{' '.join(map(str, numbers))}\n")
