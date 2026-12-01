"""Shared by the generators: a deterministic generator per test index and the
size of test `index` of `count`, growing to `top` so the last tests are the
largest (up to about 2 MB of input)."""
import random
import sys


def rng(problem, index):
    return random.Random(f"{problem}:{index}")


def size(index, count, top, low=2):
    return max(low, round(top * (index / count) ** 2))


def write(text):
    sys.stdout.write(text)
