---
title: Changing one contestant's time
sidebar_label: Contestant time
sidebar_position: 7
---

# Changing one contestant's time

An organizer can time a contestant apart from the rest of the contest. There
are three tools, and they combine:

| Tool       | Use it when                                                                                   | What moves                                     |
| ---------- | --------------------------------------------------------------------------------------------- | ---------------------------------------------- |
| Late start | They arrive late with a valid reason                                                          | Their start and their end, by the same amount  |
| Extra time | They need more time: an accessibility allowance, or minutes lost to a problem that is now fixed | Only their end                                 |
| Pause      | Their machine fails during the contest and you need time to fix it                            | Their clock stops until you resume it          |

Open the contest, choose Manage participants, and stay on the Enrolled tab.
The Time column shows each contestant's late start, extra time and whether
they are paused. Click it to change one contestant's time, or tick several
contestants and choose Change time to change them all at once. Every change
takes an optional reason.

The Time log tab lists every change, with who it was for, what changed, who made
it, when and why.

## Late start

A contestant who starts 30 minutes late gets the contest's full length from
their own start:

- they see the problems and can submit from 30 minutes after the start until
  they have had the full length
- their countdown and schedule show their own start and end
- their submission times, their ICPC penalty and their IOI token
  regeneration count from their own start
- until their own start they see the contest as not started yet, with no
  problems, nobody's results on the scoreboard or submissions list, and no
  clarifications or announcements, and they cannot ask a question

Set a late start before the contestant submits or runs code. Once they have,
the server refuses to change it, since their results already count from their
start. It also refuses once the contest has ended for the contestants who
started on time, and a start at or after that end. A late start is at most a
day.

A late start is for a contestant who arrives late, not a sealed later sitting.

## Extra time

Extra time moves only the contestant's end. Add it in minutes (the quick
buttons add 5, 10, 15 or 30), take some back with a negative amount, or set
it outright; 0 removes it. Extra time is at most a day. You can add it before
the contest, for an allowance known in advance, or during it.

Extra time for a contestant whose time has already run out lets them submit
and run code again. The page asks you to confirm before it sends such a
change.

## Pause and resume

Pausing a contestant stops their clock now. Until you resume them they
cannot submit or run code, and they see that an organizer has paused their
time. When you resume them their end has moved by the time they stood
paused, so they keep the time they had left.

A pause is the tool for a failure near the end. You can pause a contestant
while they still have time, and resume them after everyone else has finished.
You can resume a contestant after the contest has ended for everyone; every
other change is refused then, since it would reopen the contest.

The whole contest's pause still stops every contestant's clock at once. A
contest pause before a late contestant's start moves the contest's end, but
not theirs; one after their start moves both. Time that a contestant and the
contest were paused at once counts once.

## The contest waits for them

The contest keeps running until its last contestant is done, including a
contestant who is paused. Pages show the contest ended at its usual time for
everyone else, but its phase stays running, the reveal of a frozen
scoreboard waits, and so do the final results and the balloons a later
solve could still change.

The scoreboard freezes at the same minute of each contestant's own time, so
every team's last stretch is hidden alike. On an ICPC board, a first solve
shows only once every contestant's clock has passed its time, since a
contestant timed apart could still solve the problem sooner on their own
clock. A change during the contest can hide a first solve that was already
shown, until that contestant's clock passes it. Give late starts as soon as
the contestant arrives, and hold first-solve balloons for solves that could
still be beaten.

## API

`POST /api/v1/contests/{id}/participants/time` changes the time of the
contestants in `user_ids` with one `change` (`add_extra_time`,
`set_extra_time`, `set_late_start`, `pause` or `resume`) and a `reason`.
`GET /api/v1/contests/{id}/participants/time-log` pages through the log, and
`GET /api/v1/contests/{id}/participants/roster` lists the contestants with
their own time.
