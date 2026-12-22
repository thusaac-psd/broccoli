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

Read data that changes with `useLiveQuery` from `@broccoli/web-sdk/live`. It
takes the options of TanStack's `useQuery`, except `refetchInterval`, plus a
pace and where its changes are heard. Add `@broccoli/web-sdk/live` to your
frontend's `neverBundle` list, so your plugin shares the tab's one connection
instead of opening its own.

```tsx
import { liveBoardPace, SEAT_PACE } from '@broccoli/web-sdk/contest';
import { contestChannel, LiveIndicator, useLiveQuery } from '@broccoli/web-sdk/live';

const standings = useLiveQuery({
  queryKey: ['icpc-standings', contestId, page],
  queryFn: () => api.getStandings(contestId, page),
  // How often to read while the tab is not live.
  pace: (board) => liveBoardPace(contest, board?.live ?? true, serverNow(), SEAT_PACE),
  live: {
    channel: contestChannel(contestId),
    topics: 'icpc.board',
    // Every page of the board, not only this one.
    invalidates: ['icpc-standings', contestId],
    spreadMs: SEAT_PACE.liveBoardPollMs,
    minIntervalMs: SEAT_PACE.liveBoardPollMs,
    minDelayMs: 2_500,
  },
});

<LiveIndicator channel={contestChannel(contestId)} pollMs={5_000} />
```

The query reads again on every event of its topics, and polls only ten times
as seldom while the tab hears events, as a safety net (`livePace` sets
another slow pace). A pace that also follows what moves with time and no
event tells, such as a contest's phase, keeps its pace with `livePace: null`;
a pace function's second argument says whether the channel is live. Views
that read one query on one topic, with the same `spreadMs`, `minIntervalMs`
and `minDelayMs`, share one subscription, so one change reads it once however
many views show it. While the stream is connecting, down, held back by a
proxy, refused or off, it polls at its pace. `subject` filters events by the
id they name, such as one submission.

A page outside any contest listens on `SITE_CHANNEL`, for topics your server
publishes with `publish_site`. Data that moves with time rather than with
events your server can name, such as a queue's depth or a log tail, polls
always: pass `live: { pollOnly: 'why it only polls' }`.

A server-paged table (`DataTable`, `useServerTable`) keeps its page current
with `poll`: the pace, and where its changes are heard or why it only polls.

```tsx
<DataTable
  queryKey={['print', 'jobs', contestId]}
  fetchFn={fetchJobs}
  poll={{
    everyMs: 10_000,
    live: {
      channel: SITE_CHANNEL,
      topics: 'print.jobs',
      // Every page of the table.
      invalidates: ['print', 'jobs'],
      minIntervalMs: 10_000,
    },
  }}
/>
```

Reads of one change are spread over up to `spreadMs` (2 seconds by default)
and run only while the page is visible, so a hall of contestants does not read
the same change in the same instant. A `reset` after a server restart is
spread the same way. A view every contestant reads after every result, such
as a board, spreads over its whole poll pace: in a busy contest the reads then
arrive as evenly as polls would, where a short spread sends every seat at once
after each result and slows the server for everyone. `minIntervalMs` caps how
often it reads: events in between are taken together by the next read.
`minDelayMs` waits before every read, which a route declared `shared` needs:
wait longer than its `max_age_ms`, or the read may return the copy cached
before the change. A broadcast key's reads are the exception: when a server
hears one of a plugin's events, it drops the plugin's shared answers about
that contest to broadcast keys before any page hears the event, so an overlay
reads the change at once (at most one computation every 250 ms).

`LiveIndicator` shows the channel's state: "Live", "Connecting",
"Reconnecting", or how often the page reads, with the reason on hover. Use it
wherever a page shows how it updates. `useLiveStatus(channel)` gives the same
state to a view that draws its own.

For a side effect that is not a query, `useLiveTopic(channel, topics,
onChange, options)` runs `onChange` for every event, spread and throttled the
same way, and returns whether the channel is live.

## Tell the page what you changed

When your plugin changes something the web app shows, such as revealing a
contest's next problem, announce it with `useAnnounceChange` from
`@broccoli/web-sdk/live`. Every query that shows it is read again. Never name
the web app's own query keys.

```tsx
const announceChange = useAnnounceChange();
void announceChange('contest-problems', { contest: contestId });
```
