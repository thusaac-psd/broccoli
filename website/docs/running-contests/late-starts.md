---
title: Letting a contestant start late
sidebar_label: Late starts
sidebar_position: 7
---

# Letting a contestant start late

Give a contestant a start offset when they start after everyone else, for
example when their machine failed or they arrived late with a valid reason.
They then get the contest's full length from their own start.

Open the contest, choose Manage participants, and find the contestant on the
Enrolled tab. Click the value in the Start offset column, type the minutes
they start late, press Enter, and confirm. Escape leaves it unchanged. Set it
back to 0 to remove the offset. An offset is at most a day.

Set the offset before the contestant submits or runs code. Once they have,
the server refuses to change it: their results already count from their
start, and a new offset would move them. It also refuses once the contest has
ended for the contestants who started on time, even while a late starter is
still going, and refuses an offset that would start the contestant at or after
that end.

For a contestant who starts 30 minutes late

- they can submit from 30 minutes after the start until they have had the
  contest's full length, and the server refuses a submission outside that
  window
- their countdown and their schedule show their own start and end
- their submission times, their ICPC penalty and their IOI token
  regeneration count from their own start
- the contest keeps running until they are done, so it ends for everyone
  else's pages at the same time as before but its phase stays running until
  30 minutes after the end

An offset is for a contestant who arrives late, not a sealed later sitting.
Problems are visible to every contestant from the contest's start.

The scoreboard freezes at the same minute of each contestant's own time. A
contestant who starts 30 minutes late has their submissions frozen from 30
minutes after everyone else's, so every team's last stretch is hidden alike.
Their submissions stay frozen on the board until the reveal, which waits
until they are done.

On an ICPC board, a first solve shows only once every contestant's clock
has passed its time, since a contestant who started later could still solve
the problem sooner on their own clock. Setting a larger offset during the
contest can hide a first solve that was already shown, until the new late
starter's clock passes it. Set offsets before the start, or as soon as the
contestant arrives, and hold first-solve balloons for solves that could
still be beaten.

A pause still stops every contestant's clock at once. A pause before a late
contestant's start moves the contest's end, but not theirs; a pause after
their start moves both.

The admin API sets an offset with
`PUT /api/v1/contests/{id}/participants/{user_id}/start-offset` and lists the
participants with their offsets, a page at a time, at
`GET /api/v1/contests/{id}/participants/roster`.
