---
title: ICPC format
sidebar_label: ICPC
sidebar_position: 1
---

# ICPC format

This format ranks teams by problems solved and breaks ties by time penalty.
Every test is judged all or nothing.

## Settings

All five settings below are set per contest. The defaults are the ICPC
rules: a public live board, the last hour frozen, 20 minutes per rejected
attempt and compile errors free.

:::note[Settings a contest never saved]

Upgrading changes contests that never saved these settings: they get a public
live board with the last hour frozen. To keep a private board or no freeze,
save `public_standings` or `freeze_minutes` on the contest. The default freeze
applies only when it is at most half the contest; a saved one applies as set.

:::

| Key                   | Default | Meaning                                                              |
| ---------------------- | ------- | --------------------------------------------------------------------- |
| `penalty_minutes`      | 20      | minutes added per rejected attempt made before the accepted one       |
| `count_compile_error`  | false   | whether a compile error counts as a rejected attempt                  |
| `show_test_details`    | false   | advisory only, not enforced by the plugin                             |
| `public_standings`     | true    | whether contestants see every team's rows during the contest, instead of only their own row until it ends |
| `freeze_minutes`       | 60      | minutes before the end when the standings stop updating publicly; 0 turns the freeze off |

## How submissions are judged

A submission is Accepted only when every test passes. Judging stops at the
first failing test, so a submission that fails an early test never runs the
tests after it.

A problem with no tests is a System Error, not a free solve, so a
misconfigured problem cannot hand every team an accidental solve.

## How the standings rank

A problem counts as solved once a submission earns an Accepted verdict. Its
penalty in minutes is `floor(solve_time_ms / 60000) + attempts_before_solve * penalty_minutes`, and it is zero for an unsolved problem.

Teams rank by problems solved, high to low, then by penalty, low to high.
Teams still tied rank by the time of their last accepted submission, earlier
first, then by the time of the one before it, and so on, as the ICPC World
Finals rules and DOMjudge do. Solve times compare in whole minutes from the
contest start, as the board shows them. Teams tied on all of these share a
rank, the next rank skips past them, and the board lists them by username.

Only a rejected attempt costs penalty: a wrong answer, a time or memory
limit, a runtime error or a custom rejection verdict. A compile error costs
penalty only with `count_compile_error` on. A system error, a skipped or
cancelled run and every submission after the first accepted one cost
nothing. A rejudge changes the board once its new judgement is final: until
then the board keeps the earlier result.

The team that solves a problem first is highlighted on the board. On a frozen
board only solves before the freeze count for it, until the board is
revealed.

A contestant who sees only their own row, with `public_standings` off, sees
no rank on it, since one row cannot be placed among the others.

## Freezing the standings

With `freeze_minutes` set, the standings a contestant sees stop updating that
many minutes before the contest ends. A submission made during that window
shows as pending rather than its real verdict, until the board is revealed.
In the submission list another team's frozen submission shows only when it
was submitted: it reads as running, with no verdict or compile result, and a
list filtered or sorted by status leaves it out. A team always sees the
verdicts of its own submissions in its submission list, and organizers always
see the real board, frozen or not. On the frozen board a team's own row is
frozen like every other, as on DOMjudge's team scoreboard: its submissions
inside the window show as pending, and its solved count, penalty and rank all
come from the submissions made before the freeze, so a row never shows a solve
its rank does not count.

While contestants read a frozen board, an organizer's standings page says
since when, and its export button reads **Export live CSV**. That board and
its export hold the live results, so do not project or publish them before
the reveal.

Freezing matters whatever `public_standings` says. With public standings off,
a contestant sees only their own row while the contest runs, but once it ends
every contestant sees the whole board, and that board stays frozen until it is
revealed.

:::note[Reveal after the freeze]

Once the contest has ended, an organizer can reveal the board from the
standings page; before the end the server refuses with 409. Revealing plays
every frozen submission back to its real verdict. A reveal covers the freeze
window that was in effect when it was made: if you later change the contest's
start or end time or `freeze_minutes`, the board freezes again until you reveal
it once more.

:::
