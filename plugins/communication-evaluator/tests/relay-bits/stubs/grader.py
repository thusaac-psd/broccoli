"""Runs Alice (argv[3] is 0) or Bob (1): argv[1] is the file numbers or bits
come from, argv[2] the one the bits or numbers go to."""

import sys

import solution

source = open(sys.argv[1], "r")
sink = open(sys.argv[2], "w")
alice = sys.argv[3] == "0"
k = int(source.readline())
for _ in range(k):
    line = source.readline().strip()
    if not line:
        break
    sink.write(f"{solution.encode(int(line)) if alice else solution.decode(line)}\n")
    sink.flush()
