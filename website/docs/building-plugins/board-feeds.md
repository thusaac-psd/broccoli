---
title: Board feeds
sidebar_label: Board feeds
sidebar_position: 4
---

# Board feeds

A broadcast overlay draws the contest's board. Any contest plugin can serve its
board in one shape, so the overlay draws it without knowing the contest type, as
it reads a [run feed](./run-feeds.md). The shape is
`broccoli_server_sdk::board_feed::BoardFeed`, served as the JSON body of a `GET`
route.

## The shape

```json
{
  "held_back": true,
  "holds_from_seconds": 14400,
  "full": true,
  "problems": [
    { "id": 12, "label": "A" },
    { "id": 13, "label": "B" }
  ],
  "rows": [
    {
      "rank": 1,
      "user_id": 57,
      "username": "team_ana",
      "display_name": "Team Ana",
      "members": ["Ana", "Bo"],
      "solved": 1,
      "penalty_minutes": 41,
      "cells": [
        {
          "status": "solved",
          "first_solve": true,
          "rejected": 1,
          "solved_minute": 21
        },
        { "status": "pending", "rejected": 4, "pending": 1 }
      ]
    }
  ]
}
```

| Field                | Type              | Meaning                                                                                                                                 |
| -------------------- | ----------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| `held_back`          | bool              | The board holds results back from this viewer now, as a frozen board does.                                                              |
| `holds_from_seconds` | integer, optional | Where the board holds results back from, in seconds of contest time, while a hold is on or still to come. An overlay counts down to it. |
| `full`               | bool              | `rows` holds every team. When `false` it holds at most the viewer's own row.                                                            |
| `problem_results_hidden` | bool, optional | The board shows this viewer no problem's result: every cell is `untried`, whatever its team did, and an overlay says the results are hidden instead of counting them. Left out when false. |
| `problems`           | array             | The problems in board order: `id`, `label`, `name` (the problem's title, once the contest has started), and `max_score` (the most a cell can score) in a contest that scores problems. |
| `rows`               | array             | Every team in board order: ranked teams by rank, then the unranked.                                                                     |
| `penalty`            | object, optional  | What a rejected try costs, in a contest that ranks by time and penalty: `minutes_per_try`, and `compile_error_counts` (a try that did not compile counts as rejected). A reader that ranks the runs itself needs it to reach the board's order. |
| `rank`               | integer, optional | The team's place. Left out for a team the board does not rank, such as a disqualified one.                                              |
| `members`            | array, optional   | The people the team stands for, in roster order. Left out when empty.                                                                   |
| `organization`       | string, optional  | The school or organisation the team comes from (`contest_user.organization`).                                                           |
| `short_name`         | string, optional  | The team's name where its full one does not fit, such as a tight column or a lower third (`contest_user.short_name`).                   |
| `logo_hash`          | string, optional  | The content hash of the team's school logo (`contest_user.logo_hash`). An overlay reads it from `/api/v1/contests/{id}/team-images/{hash}` with its broadcast key. |
| `photo_hash`         | string, optional  | The content hash of the team's photo (`contest_user.photo_hash`), read the same way.                                                   |
| `solved`             | integer, optional | Problems solved, in a contest that counts them.                                                                                         |
| `penalty_minutes`    | integer, optional | Penalty time, in a contest that charges it.                                                                                             |
| `score`              | number, optional  | The total score, in a contest that scores problems.                                                                                     |
| `disqualified`       | bool, optional    | The team stands disqualified. Left out when false.                                                                                      |
| `cells`              | array             | One cell per problem, in `problems` order.                                                                                              |

A cell's `status` is one of:

| `status`   | Meaning                                                       |
| ---------- | ------------------------------------------------------------- |
| `untried`  | Never tried.                                                  |
| `solved`   | Solved.                                                       |
| `partial`  | Scored, but not in full, in a contest that scores problems.   |
| `rejected` | Tried and not solved, every result shown.                     |
| `pending`  | Not solved, with tries whose results the viewer is not shown. |

A cell also carries `rejected`, the tries rejected (before the solve, on a
solved cell), and `pending`, the tries whose results the viewer is not shown,
each left out at zero. It can also carry `first_solve`, `solved_minute` (the
contest minute of the solve, on the team's own clock) and `score` (the problem's
score on the board). An overlay picks how much of a cell to draw: a 48 px board
cell shows `pending` alone on a frozen cell, while a team card shows both
counts.

## Serving one

Build the feed from the same rows your own board serves the same viewer, so the
two never disagree, and declare the route `spectator` and `shared`, as for a run
feed. Announce your board from `after_submission` and `after_judging`
([live updates](./live-updates.md)), so overlays read the change at once.

## Where overlays look for it

The studio's overlays find a contest's feeds by its contest type alone, so
serve them where they look. A contest whose type is `T` is read from the
plugin whose id is also `T`:

| What | Address and topic |
| --- | --- |
| Board feed | `GET /api/v1/p/T/api/plugins/T/contests/{contest_id}/board` |
| Run feed | `GET /api/v1/p/T/api/plugins/T/contests/{contest_id}/runs` |
| Change topic | `T.board`, published for the contest's audience |

Register the contest type under your plugin's own id and serve both routes
at these paths. A feed served at any other address is never read: the
overlay finds nothing there and draws an empty frame, with no error on air.
An overlay's `#check` page shows whether it reads the board and the runs.

## The shipped feeds

The ICPC plugin serves
`GET /api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/board`, built from
the rows `/standings` gives the same viewer. A row carries `solved` and
`penalty_minutes`, never `score`. On a frozen board `held_back` is `true`,
`holds_from_seconds` is where the freeze opens, before it opens too, until the
reveal, and a cell tried in the freeze is `pending`. With `public_standings` off
a broadcast key reads `full: false` and no rows.

The IOI plugin serves
`GET /api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/board`, built from the
rows `/scoreboard` gives the same viewer. A row carries `score`, never `solved`
or `penalty_minutes`, and a cell is `solved` at full marks, `partial` with some,
`rejected` with none, each with its `score`, and each problem carries its
`max_score`. A team whose only run is still being judged shows `untried`: the
run feed carries that run. An IOI board never holds results back, so `held_back`
is always `false`. Where the feedback level shows no problem's score,
`problem_results_hidden` is `true` and every cell is `untried`; with `scoreboard_visibility` set to `admins_only` a broadcast key
reads `full: false` and no rows until the contest ends.
