---
title: Pausing a contest
sidebar_label: Pausing a contest
sidebar_position: 6
---

# Pausing a contest

Pause a running contest when contestants cannot work, after a network or
judging outage for example. Open the contest and press Pause contest under
Actions. You can give a reason: contestants see it next to the Contest
paused line, and the record of the pause keeps it.

While the contest is paused

- contestants cannot submit or run code, and the server answers that the
  contest is paused
- every page of the contest shows a Contest paused line, with the reason
  if you gave one
- the countdown stops where it was

Contestants' pages hear of a pause, and of the resume, within about ten
seconds, or at once when they try to submit.

Press Resume contest when contestants can work again. The contest then runs
for the time it had left, so its end moves later by exactly the time it was
paused. A pause that starts close to the end keeps the contest running past
its scheduled end until it is resumed.

## What moves with a pause

| What | After a pause of 20 minutes |
| --- | --- |
| End time | 20 minutes later |
| Deactivate time | 20 minutes later |
| Elapsed time of later submissions and ICPC penalty | counted without the 20 minutes |
| Start of an ICPC scoreboard freeze | 20 minutes later on the wall clock, if the pause came before it |
| IOI token regeneration | waits out the pause |

A submission made before the pause keeps its time. A pause during the
scoreboard freeze keeps the board frozen and moves only the end.

Only a running contest can be paused, and a paused contest cannot be paused
again. A contest whose type keeps its own time, such as a bracket whose games
have their own deadlines, cannot be paused at all: the server answers that
its type keeps its own time. The server answers the same while the plugin of
the contest's type is not loaded. The admin API lists every pause of a
contest with who paused and resumed it and why, at
`GET /api/v1/contests/{id}/pauses`.
