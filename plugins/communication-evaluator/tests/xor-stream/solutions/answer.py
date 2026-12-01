import sys

readline = sys.stdin.buffer.readline
write = sys.stdout.write
flush = sys.stdout.flush

q = int(readline())
for _ in range(q):
    a, b = map(int, readline().split())
    write(f"{a ^ b}\n")
    flush()
