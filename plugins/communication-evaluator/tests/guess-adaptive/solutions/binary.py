import sys

readline = sys.stdin.readline
write = sys.stdout.write
flush = sys.stdout.flush

t = int(readline())
for _ in range(t):
    n = int(readline())
    lo, hi = 1, n
    while lo < hi:
        mid = (lo + hi + 1) // 2
        write(f"? {mid}\n")
        flush()
        reply = readline().strip()
        if reply == "-1":
            sys.exit(0)
        if reply == ">=":
            lo = mid
        else:
            hi = mid - 1
    write(f"! {lo}\n")
    flush()
    if readline().strip() != "1":
        sys.exit(0)
