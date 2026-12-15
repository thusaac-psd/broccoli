---
title: Live updates
sidebar_label: Live updates
sidebar_position: 3
---

# Live updates

A contest page polls what it shows. When an admin turns live updates on, the
page also keeps one connection open to the server and hears when something
changed, so it reads it again at once and polls only rarely. Your plugin can
tell pages that one of its views changed, and your frontend can listen.

An event carries no content, only a topic. The page reads the change through
your plugin's own routes, so every viewer sees what those routes show them
and nothing more. Pages keep polling either way, so an event is a hint: a
lost one delays a change until the next poll, it never hides one.

## Publish from the server

Add the `live` permission in `plugin.toml`:

```toml
[server]
permissions = ["live"]
```

Then publish a topic name for a contest, or with `publish_site` for the
site's pages outside any contest (an admin or station page):

```rust
use broccoli_server_sdk::prelude::*;

let host = Host::new();
host.live.publish(contest_id, "board", LiveAudience::Contest)?;
host.live.publish_site(
    "stations",
    LiveAudience::Permission { permission: "print:manage".into() },
)?;
```

Pages hear it as `<plugin_id>.<name>`, here `icpc.board` for the ICPC plugin.
The name is 1 to 40 characters of `a-z`, `0-9`, `_` and `-`. The audience says
who hears it:

| Audience | Who hears it |
| --- | --- |
| `LiveAudience::Contest` | every page of the contest, or for a site event every signed-in page |
| `LiveAudience::Staff` | contest staff only |
| `LiveAudience::User { user_id }` | that user's pages only |
| `LiveAudience::Permission { permission }` | the pages of viewers holding `permission` |

Nothing is sent while live updates are off. One server sends an identical
event at most once every 250 ms, and the last publish of a burst is always
sent, so a burst after every judgement costs a few events, not one each.

### After every result

A view that any result may change, such as a board, can announce itself from
an `after_judging` hook. Declare the hook in `plugin.toml`:

```toml
[[server.hooks]]
topic = "after_judging"
function = "announce_board"
mode = "notify"
```

and answer it with `announce_after_judging`, which publishes to the whole
contest when the submission belongs to one:

```rust
#[plugin_fn]
pub fn announce_board(input: String) -> FnResult<String> {
    Ok(Host::new().live.announce_after_judging(&input, "board")?)
}
```

A view that also shows a submission while it waits for its result, such as a
board's pending cells or a run feed, announces itself from an
`after_submission` hook the same way, with `announce_after_submission`.

## Listen in the frontend

`useLiveTopic` from `@broccoli/web-sdk/live` runs a callback for every event
of a topic, and returns whether the page hears events now. Add
`@broccoli/web-sdk/live` to your frontend's `neverBundle` list, so your
plugin shares the host's one connection instead of opening its own.

```tsx
import { liveBoardPace, SEAT_PACE } from '@broccoli/web-sdk/contest';
import { useLiveTopic } from '@broccoli/web-sdk/live';

const queryClient = useQueryClient();
const heard = useLiveTopic(
  contestId,
  'icpc.board',
  () => {
    void queryClient.invalidateQueries({ queryKey: ['icpc-standings', contestId] });
  },
  {
    spreadMs: SEAT_PACE.liveBoardPollMs,
    minIntervalMs: SEAT_PACE.liveBoardPollMs,
    minDelayMs: 2_500,
  },
);
// Poll only as a safety net while events arrive.
const pace = liveBoardPace(contest, live, serverNow(), SEAT_PACE, heard);
```

The callback runs only while the page is visible, spread over up to
`spreadMs` (2 seconds by default) so a hall of contestants does not read the
same change in the same instant. A view every contestant reads after every
result, such as a board, spreads over its whole poll pace: in a busy contest
the reads then arrive as evenly as polls would, where a short spread sends
every seat at once after each result and slows the server for everyone.
`minIntervalMs` caps how often it runs:
events in between are taken together by the next run. `minDelayMs` waits
before every run, which a route declared `shared` needs: wait longer than its
`max_age_ms`, or the read may return the copy cached before the change. A
broadcast key's reads are the exception: when a server hears one of a
plugin's events, it drops the plugin's shared answers about that contest to
broadcast keys before any page hears the event, so an overlay reads the change
at once (at most one computation every 250 ms).

For a view that does not follow a board, slow its poll with `livePace`:

```ts
import { livePace } from '@broccoli/web-sdk/live';

const pace = livePace(heard, 30_000); // 300 seconds while heard, 30 otherwise
```

`useLiveRefresh(contestId, topic, queryKey, options)` is the short form that
invalidates `queryKey` on every event.
