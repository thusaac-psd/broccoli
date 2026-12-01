# Range Sums

Implement a structure over an array a_1, …, a_n that answers range sums online.

## Implementation

Implement two functions (in Java, the methods of a class `Solution`; in Python,
functions of the module `solution`):

- `init(a)`: called once with the array, 1 ≤ n ≤ 5·10^5, 0 ≤ a_i ≤ 10^9.
- `query(l, r)`: called q times (1 ≤ q ≤ 10^5), with 1 ≤ l ≤ r ≤ n; returns
  a_l + … + a_r. Each call comes only after the previous one returned.

The grader you are linked with (`grader.cpp`, `grader.py`, `Grader.java`) reads
the array and the questions from the files it is given and writes your answers
back. Do not read or write anything yourself.

## Subtasks

1. (30 points) n, q ≤ 1000.
2. (70 points) No further constraints.
