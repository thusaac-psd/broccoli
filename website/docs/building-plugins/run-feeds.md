---
title: Run feeds
sidebar_label: Run feeds
sidebar_position: 3
---

# Run feeds

A broadcast overlay shows a ticker of the latest runs. Any contest plugin can
serve a run feed in one shape, so an overlay reads it without knowing the
contest type: the same ticker works on an ICPC contest and an IOI contest. The
shape is `broccoli_server_sdk::run_feed::RunFeed`, and the plugin serves it as
the JSON body of a `GET` route.

## The shape

```json
{
  "held_back": false,
  "runs": [
    {
      "id": 4182,
      "user_id": 57,
      "username": "team_ana",
      "display_name": "Team Ana",
      "problem_id": 12,
      "label": "B",
      "contest_seconds": 13800,
      "at_seconds": 13800,
      "status": "judged",
      "accepted": true,
      "verdict": "Accepted",
      "first_solve": true
    }
  ]
}
```

`held_back` is `true` while the board is holding results back from this viewer
right now: a frozen board with runs made in the freeze, or a feedback level
that shows the viewer no problem's score. `runs` holds the latest runs, latest
first, or one page of them ([pages](#pages)).

Each run has these fields. A field the plugin does not know, or the viewer may
not see, is left out of the JSON, never sent as `null`.

| Field | Type | Meaning |
| --- | --- | --- |
| `id` | number | The submission's id, a key that tells one run from another as its result arrives. |
| `user_id`, `username`, `display_name` | number, string, string | The contestant. `display_name` falls back to `username`. |
| `problem_id`, `label` | number, string | The problem and its label in the contest. |
| `language` | string, optional | The language the run is written in, as the contest names it. |
| `contest_seconds` | number | When the run was made, in whole seconds on the contestant's own contest clock, so a late start or a pause of their own moves it. |
| `at_seconds` | number | When the run was made, in whole seconds on the contest's own clock, with only the whole contest's pauses taken out. Readers age a run by it. |
| `status` | `"pending"` or `"judged"` | `pending` while the run is judged, and also while its result is held back from this viewer. |
| `accepted` | bool, optional | The run solved the problem. Only on a judged run. |
| `verdict` | string, optional | The judged verdict, on a judged run of a contest that shows one. |
| `score` | number, optional | The problem's score on the board once this run counted, on a judged run of a contest that scores problems. |
| `first_solve` | bool, optional | The run is the problem's first solve. Left out when false. |
| `disqualified` | bool, optional | The contestant stands disqualified: the run is shown, marked, and counts for nothing on the board. Left out when false. |

A pending run never carries `accepted`, `verdict`, `score` or `first_solve`,
so an overlay that draws whatever the run carries never shows a result the
board hides.

## Serve one

Build the feed with the SDK types and return it as the route's body:

```rust
use broccoli_server_sdk::prelude::*;
use broccoli_server_sdk::run_feed::{FeedRun, RunFeed, RunStatus};

let feed = RunFeed {
    held_back: false,
    runs: vec![FeedRun {
        id: 4182,
        user_id: 57,
        username: "team_ana".into(),
        display_name: "Team Ana".into(),
        problem_id: 12,
        label: "B".into(),
        contest_seconds: 13_800,
        at_seconds: 13_800,
        status: RunStatus::Judged,
        accepted: Some(true),
        verdict: Some(Verdict::Accepted),
        score: None,
        first_solve: true,
        disqualified: false,
    }],
    more: false,
};
Ok(PluginHttpResponse {
    status: 200,
    body: Some(serde_json::to_value(&feed)?),
    per_viewer: false,
})
```

Declare the route `spectator`, so a broadcast key reads it, and `shared`, so
every viewer of one class shares one answer:

```toml
[[server.routes]]
method = "GET"
path = "/api/plugins/icpc/contests/{contest_id}/runs"
contest = "{contest_id}"
contest_type = "icpc"
handler = "api_runs"
access = "spectator"
shared = { max_age_ms = 2000, query = ["user_id", "after"] }
```

Show each run exactly as your board shows it to the same viewer, and refuse
the feed to a viewer who cannot read the full board, since the feed names every
contestant who submitted. Announce your board from an `after_submission` hook
as well as `after_judging` ([live updates](./live-updates.md)), so an overlay
shows a new run, pending, as it arrives. Keep the feed's cost bounded by its
length rather than the contest's size: read the latest runs first, then only
what those runs need. A broadcast key may read it four times a second.

## Holding results back

Load the results your board may hold back as `broccoli_server_sdk::sealed::Sealed`.
A sealed result does not serialize, and the only way to read it is
`open`, which asks the viewer's `ResultsGate`. A route that forgets the freeze
then does not compile, rather than leaking on air:

```rust
struct Row {
    id: i32,
    created_ms: i64,
    verdict: Sealed<Verdict>,
}

// `gate` implements `ResultsGate<i64>`: it shows runs made before the freeze.
let shown: Option<&Verdict> = row.verdict.open(&gate, &row.created_ms);
```

Build the gate in one place, from the contest's phase, the viewer and the
freeze, and pass it to every route that reads results. The ICPC plugin's
`BoardGate` is an example.

## Pages

A reader that needs every run, such as an export, pages the feed with
`?after=<run id>`: the runs whose ids are above it, lowest id first, at most
`PAGE_RUNS` (500) of them. It starts at `after=0` and asks again after the last
id it got while the page says `"more": true`. Each run on a page shows exactly
as it does on the latest-first feed, so a page never shows a viewer a result
the feed holds back.

Read the cursor with `run_feed::after_of(&req.query)`, refusing a value it
rejects with `400`. Build the feed over every run past the cursor, at least one
more than a page, then cut the page with `RunFeed::page_after(after)`, which
sorts, bounds and sets `more`. Declare `after` in the shared read's `query`, or
the host drops it before your handler sees it:

```toml
shared = { max_age_ms = 2000, query = ["user_id", "after"] }
```

Overlays read a contest's run feed at
`/api/v1/p/T/api/plugins/T/contests/{contest_id}/runs`, where `T` is the
contest type and your plugin's id, and refetch it on the `T.board` topic; see
[where overlays look for it](./board-feeds.md#where-overlays-look-for-it).

## The shipped feeds

The ICPC plugin serves
`GET /api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/runs`. A judged run
carries `accepted` and `verdict`, and the first solve of each problem carries
`first_solve`. On a frozen board a run made in the freeze stays pending until
the reveal, and `held_back` is `true` while one does. No run carries `score`.

The IOI plugin serves
`GET /api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/runs`. A judged run
carries `score`, the problem's score on the board once the run counted, never
the run's own, and `accepted` when that score is the problem's full score. No
run carries `verdict` or `first_solve`. At a feedback level that shows no
problem's score, every run is pending and `held_back` is `true`.

Both page with `after`.

The IOI feed opens to whoever reads the full IOI scoreboard. With
`scoreboard_visibility = admins_only` that is only staff until the contest
ends, so a broadcast key gets `403` there, and an IOI broadcast shows nothing
during such a contest.
