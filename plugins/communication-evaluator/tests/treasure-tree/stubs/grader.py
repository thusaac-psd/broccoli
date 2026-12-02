"""Gives the contestant's find_treasure the tree and answers its questions
through standard input and output."""

import sys

import solution


def ask(v):
    sys.stdout.write(f"? {v}\n")
    sys.stdout.flush()
    reply = int(sys.stdin.readline())
    if reply < 0:
        sys.exit(0)
    return reply


solution.ask = ask
n = int(sys.stdin.readline())
edges = []
for _ in range(n - 1):
    u, v = map(int, sys.stdin.readline().split())
    edges.append((u, v))
found = solution.find_treasure(n, edges)
sys.stdout.write(f"! {found}\n")
sys.stdout.flush()
