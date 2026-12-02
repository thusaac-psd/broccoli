import sys

m = int(sys.stdin.readline())
v = list(map(int, sys.stdin.readline().split()))
mine = max(v)
print(mine, flush=True)
theirs = int(sys.stdin.readline())
print(v.count(max(mine, theirs)), flush=True)
