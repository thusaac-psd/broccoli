# Relay

Alice knows a number x (0 ≤ x < 2^60); Bob must learn it. Alice may send Bob one
string of bits per number, through the jury.

## Implementation

Two copies of your program run at once, one as Alice and one as Bob. Implement:

- `encode(x)`: called in Alice's run; returns a string of 1 to 4000 characters,
  each `0` or `1`.
- `decode(bits)`: called in Bob's run with the string Alice returned for the
  same x; returns x.

Each test holds k numbers (1 ≤ k ≤ 100), handed out one at a time: Bob decodes a
number before Alice encodes the next.

## Scoring

Let L be the longest string Alice returns in a test. The test scores 100% if L ≤
60, 50% if 60 < L ≤ 64 and nothing otherwise, or when Bob decodes a wrong
number.
