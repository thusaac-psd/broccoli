# Reads n, then writes 1..n at once, before the jury reads any of it.
import sys

n = int(sys.stdin.readline())
sys.stdout.write("".join(f"{i}\n" for i in range(1, n + 1)))
sys.stdout.flush()
