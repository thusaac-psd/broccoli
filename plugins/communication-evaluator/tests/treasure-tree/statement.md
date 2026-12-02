# Treasure

A treasure lies at one vertex h of a tree with n vertices (1 ≤ n ≤ 2·10^5),
numbered 1 to n. Find it with as few questions as you can.

## Implementation

Implement `find_treasure(n, edges)`, which returns h. `edges` holds the n − 1
edges as pairs (u, v). You may call `ask(v)`, which returns 0 when v = h and
otherwise the neighbour of v on the path from v to h.

In C++, include nothing of the grader's: declare `int ask(int v);` and define
`int find_treasure(int n, std::vector<std::pair<int, int>> edges);`. In Python,
define `find_treasure(n, edges)` in the module `solution` and call `ask(v)`.

## Scoring

Let L = ⌊log₂ n⌋ + 1 and Q the questions you asked. A test scores 100% if Q ≤ L,
50% if Q ≤ 2L, 20% if Q ≤ n, and nothing for a wrong vertex. A question past the
n-th answers −1 and ends the test with nothing.

## Subtasks

1. (10 points) n ≤ 10.
2. (30 points) The tree is a path.
3. (60 points) No further constraints.
