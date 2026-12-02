from itertools import accumulate

prefix = []


def init(a):
    global prefix
    prefix = [0, *accumulate(a)]


def query(l, r):
    return prefix[r] - prefix[l - 1]
