import sys
sys.path.insert(0, ".")
from gen_common import rng, size, write

index = int(sys.argv[1])
r = rng("max-subarray", index)
n = size(index, 60, 180_000)
numbers = [r.randint(-10**4, 10**4) for _ in range(n)]
if index % 7 == 0:
    numbers = [-abs(x) - 1 for x in numbers]
write(f"{n}\n{' '.join(map(str, numbers))}\n")
