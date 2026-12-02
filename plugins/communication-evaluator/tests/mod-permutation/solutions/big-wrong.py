# Asks nothing and answers p_i = i + 1 (and p_n = 1) in one line of up to 600 KB: wrong, and the interactor stops reading at the first wrong value.
import sys

n = int(sys.stdin.readline())
sys.stdout.write("! " + " ".join(str(i % n + 1) for i in range(1, n + 1)) + "\n")
sys.stdout.flush()
