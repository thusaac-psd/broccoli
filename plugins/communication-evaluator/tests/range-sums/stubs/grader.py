"""Calls the contestant's init and query: argv[1] is the file the questions
come from, argv[2] the one the answers go to."""

import sys

import solution

questions = open(sys.argv[1], "r")
answers = open(sys.argv[2], "w")
n = int(questions.readline())
a = list(map(int, questions.readline().split()))
q = int(questions.readline())
solution.init(a)
for _ in range(q):
    line = questions.readline()
    if not line:
        break
    l, r = map(int, line.split())
    answers.write(f"{solution.query(l, r)}\n")
    answers.flush()
