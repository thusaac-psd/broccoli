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
they start late, and press Enter. Escape leaves it unchanged. Set it back to
0 to remove the offset. An offset is at most a day.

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

A pause still stops every contestant's clock at once. A pause before a late
contestant's start moves the contest's end, but not theirs; a pause after
their start moves both.

The admin API sets an offset with
`PUT /api/v1/contests/{id}/participants/{user_id}/start-offset` and lists the
participants with their offsets, a page at a time, at
`GET /api/v1/contests/{id}/participants/roster`.
