---
title: Ceremony feeds
sidebar_label: Ceremony feeds
sidebar_position: 5
---

# Ceremony feeds

An awards ceremony reveals a frozen board one result at a time. A contest
plugin that runs one can serve it to broadcast overlays in one shape, beside its
[board feed](./board-feeds.md), so the stream shows each result the moment the
presenter reveals it on stage. The shape is
`broccoli_server_sdk::ceremony_feed::CeremonyFeed`, served as the JSON body of a
`GET` route.

## The shape

```json
{
  "started": true,
  "ended": false,
  "problems": [{ "id": 12, "label": "A" }],
  "rows": [
    {
      "user_id": 57,
      "username": "team_ana",
      "display_name": "Team Ana",
      "solved": 1,
      "penalty_minutes": 41,
      "cells": [{ "status": "pending", "pending": 1 }],
      "position": 2
    },
    {
      "rank": 3,
      "user_id": 58,
      "username": "team_bo",
      "display_name": "Team Bo",
      "solved": 1,
      "penalty_minutes": 60,
      "cells": [{ "status": "solved", "solved_minute": 40 }],
      "position": 3,
      "award": { "id": "bronze", "tier": 3, "label_key": "icpc.ceremony.award.bronze" }
    }
  ],
  "focus": { "user_id": 57, "moment": "armed", "problem": 0 }
}
```

| Field      | Type            | Meaning                                                                                                    |
| ---------- | --------------- | ---------------------------------------------------------------------------------------------------------- |
| `started`  | bool            | A presenter has started the ceremony. Until then `rows` is the board the viewer reads, with no `rank`.     |
| `ended`    | bool            | Every result is revealed: `rows` is the final board.                                                       |
| `problems` | array           | The problems in board order, as in a board feed.                                                           |
| `rows`     | array           | Every team taking part, in the order the board stands at now. Each is a board feed row, plus `award`.      |
| `rank`     | integer, optional | The team's final place. Left out until its place is final.                                               |
| `position` | integer, optional | Where the team stands on the board as revealed so far, 1-based, teams level by your contest's rules sharing it, as your live board ranks them. Before the start, its place on the board. Left out for a team with no place. |
| `award`    | object, optional | The award the final place earns, once it is announced: `id`, `tier` (1 is the highest) and `label_key`, the plugin's translation key for its name. An `awarded` moment needs one for its team. |
| `focus`    | object, optional | The team the last press was about: `user_id`, `moment` and, for a cell, `problem` (its index in `problems`). |

A focus's `moment` is one of:

| `moment`   | Meaning                                                   |
| ---------- | --------------------------------------------------------- |
| `armed`    | A cell is about to open: it is still pending on the board. |
| `revealed` | The cell opened, and the team moved to its new place.      |
| `placed`   | The team's place is final.                                 |
| `awarded`  | The team's award is announced.                             |

## Serving one

Build the feed from the presenter's last press and nothing past it: a row has
no `rank` or `award`, and a cell opens, only once the press that reveals it has
been made. Keep the ceremony's steps as they were when it started, so a rejudge
during it never reshuffles the board on air. Declare the route with your
board's own access, and announce a change on the topic `T.ceremony`
([live updates](./live-updates.md)). The event carries nothing; the overlay
reads the feed again, so it shows each viewer only what the route allows.

## Where overlays look for it

As for the board, a contest whose type is `T` is read from the plugin whose id
is `T`, at `GET /api/v1/p/T/api/plugins/T/contests/{contest_id}/ceremony`. An
overlay that finds no route there offers no ceremony scene.

## The shipped feed

The ICPC plugin serves the ceremony its results presentation runs. The
presenter's page starts it, which pins the board and steps it reveals, and
moves it with each press. With `public_standings` off a broadcast key reads no
rows. Its awards are `gold`, `silver` and `bronze`, as many of each as the
presenter set, for teams that solved a problem. While it announces a team with
no medal the award is `first_solve`, or `champion` where there are no gold
medals.
