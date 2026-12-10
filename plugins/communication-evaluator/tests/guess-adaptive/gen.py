"""Test `index` of Guess the Number: `t`, then a line `n kind x` per game,
where kind is `fixed` (x is the number) or `adaptive` (x is unused)."""

import random
import sys

index = int(sys.argv[1])
rng = random.Random(index * 7919)

# (games, largest n, adaptive share) per test.
PLAN = {
    1: (1, 1, 0.0),
    2: (3, 2, 0.0),
    3: (5, 10, 0.5),
    4: (100, 1000, 0.0),
    5: (100, 1000, 1.0),
    6: (1000, 10**6, 0.5),
    7: (1000, 10**9, 1.0),
    8: (2000, 10**9, 1.0),
    9: (2000, 10**9, 0.0),
    # 5000 games keep Java's round trips (about 44k) within those of tests
    # 8, 9 and 12: at 10**4 games a busy CI runner charged it the whole 3 s.
    10: (5000, 500, 0.5),
    11: (10**4, 2, 0.5),
    12: (2000, 10**9, 0.5),
}
games, largest, adaptive = PLAN[index]
lines = [str(games)]
for game in range(games):
    n = largest if game == 0 else rng.randint(1, largest)
    kind = "adaptive" if rng.random() < adaptive else "fixed"
    x = rng.choice([1, n, rng.randint(1, n)])
    lines.append(f"{n} {kind} {x}")
print("\n".join(lines))
