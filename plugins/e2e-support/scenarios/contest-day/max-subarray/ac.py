import sys
data = list(map(int, sys.stdin.buffer.read().split()[1:]))
best = current = data[0]
for x in data[1:]:
    current = x if current < 0 else current + x
    if current > best:
        best = current
print(best)
