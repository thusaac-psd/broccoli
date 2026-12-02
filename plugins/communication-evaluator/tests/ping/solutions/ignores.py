# Answers the first number wrongly, then ignores the jury's -1 and keeps answering.
import sys

sys.stdin.readline()
x = int(sys.stdin.readline())
print(x, flush=True)
while True:
    print(1, flush=True)
