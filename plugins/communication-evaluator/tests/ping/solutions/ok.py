import sys

k = int(sys.stdin.readline())
for _ in range(k):
    x = int(sys.stdin.readline())
    if x < 0:
        sys.exit(0)
    print(x + 1, flush=True)
