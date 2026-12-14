# Sizing the judging fleet

Each worker judges one test at a time (`worker.max_concurrency` is 1; the
operator runbook's "Capacity Planning" explains why). A submission occupies one
worker from its first test to its last, so count machine-seconds per submission,
not tests.

## The default

**24 judge machines is the default for a contest of around 600 accounts.** It is
well above the steady load of such a contest and only falls behind in bursts:
the last half hour, the minute after an announcement, or a rejudge. Start from
it and scale with the formula below only when the contest is much larger, has
unusually long tests, or the person asks.

## The formula

```
judges ≈ peak submissions per minute × machine-seconds per submission ÷ 60
```

- **Peak submissions per minute**: from a past contest of the same kind if one
  exists (the contest report's submissions-over-time); otherwise ask the person
  for a past contest's figures rather than guess.
- **Machine-seconds per submission**: measure, do not multiply tests by the time
  limit. Most submissions fail, and a failing submission stops at its first
  failing test, so the average is far below the worst case (5 to 10 seconds is
  typical for limits of a few seconds). Judge the reference and wrong solutions,
  read the real times, and weight by the expected verdict mix.
- **Rejudge bursts**: a rejudge of one problem queues every submission to it at
  once. Its drain time is `submissions × machine-seconds ÷ judges`. If that is
  longer than the person can accept, add machines for the day or rejudge in
  batches.

## Checking the sizing

On the Operations page, "Verdicts take up to" and "Judging is falling behind"
show whether the fleet keeps up. Look at them during the rehearsal, not first on
contest day.
