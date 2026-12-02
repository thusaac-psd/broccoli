# Guess the Number

The jury thinks of an integer x with 1 ≤ x ≤ n. Find it.

This problem is interactive, and the jury may be adaptive: it does not fix x in
advance, it only guarantees that every answer it gives is consistent with some
x.

## Interaction

First read t (1 ≤ t ≤ 10^4), the number of games. Each game starts with a line
holding n (1 ≤ n ≤ 10^9).

To ask, print `? y` (1 ≤ y ≤ n): the jury answers `<` when x < y and `>=`
otherwise. You may ask at most ⌈log₂ n⌉ + 1 questions per game.

To answer, print `! y`. The jury answers `1` when y is x, and the next game
starts. Otherwise, or when you ask too many questions or print something
malformed, the jury answers `-1` and stops: your program must exit at once, or
it may be judged anything.

Flush after every line you print. The sum of ⌈log₂ n⌉ + 1 over all games is at
most 10^5.
