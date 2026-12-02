import sys

readline = sys.stdin.readline
write = sys.stdout.write
flush = sys.stdout.flush


def ask(i, j):
    write(f"? {i} {j}\n")
    flush()
    r = int(readline())
    if r < 0:
        sys.exit(0)
    return r


n = int(readline())
p = [0] * (n + 1)
a = 1
for i in range(2, n + 1):
    x = ask(a, i)
    y = ask(i, a)
    if x > y:
        p[a] = x
        a = i
    else:
        p[i] = y
p[a] = n
write("! " + " ".join(map(str, p[1:])) + "\n")
flush()
