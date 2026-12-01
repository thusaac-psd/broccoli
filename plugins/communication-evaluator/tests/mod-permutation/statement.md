# Remainders

The jury holds a permutation p of 1, 2, …, n. Find it.

## Interaction

First read n (1 ≤ n ≤ 10^5).

To ask, print `? i j` with 1 ≤ i, j ≤ n and i ≠ j: the jury answers p_i mod p_j.
You may ask at most 2n questions.

To answer, print `! p_1 p_2 … p_n` on one line. This ends the interaction.

When a question is malformed or over the limit, the jury answers `-1` and stops:
exit at once. Flush after every line you print.
