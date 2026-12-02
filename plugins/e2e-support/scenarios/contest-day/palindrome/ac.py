import sys
s = sys.stdin.readline().strip()
u = s + "#" + s[::-1]
pi = [0] * len(u)
for i in range(1, len(u)):
    k = pi[i - 1]
    while k and u[i] != u[k]:
        k = pi[k - 1]
    if u[i] == u[k]:
        k += 1
    pi[i] = k
count, k = 0, pi[-1]
while k:
    count += 1
    k = pi[k - 1]
print(count)
