import sys
data = list(map(int, sys.stdin.buffer.read().split()[1:]))
best = current = data[0]
for x in data[1:]:
    current = max(x, current + x)
    best = max(best, current)
print(best)
