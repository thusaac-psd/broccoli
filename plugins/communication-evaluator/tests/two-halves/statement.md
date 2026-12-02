# Two Halves

An array is split between two machines. Together they must find its maximum and
how many times it occurs, though neither may see the other's half.

## Interaction

Two copies of your program run at once; the last command-line argument is your
machine's number, 0 or 1. Both read and write through standard input and output.

1. Read m (1 ≤ m ≤ 10^5), then your m numbers (each 1 ≤ v ≤ 10^9).
2. Print the maximum of your numbers.
3. Read the other machine's maximum.
4. Print how many of your numbers equal the larger of the two maxima.

Flush after every line you print.
