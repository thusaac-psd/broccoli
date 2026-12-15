---
title: Live updates
sidebar_label: Live updates
sidebar_position: 8
---

# Live updates

Pages poll. With live updates on, each tab also holds one `text/event-stream`
connection, `GET /api/v1/events`, that says when something it shows changed.
The page reads it again then and polls ten times as seldom. The code is
`services::live_events` (publishing and fan-out) and `handlers::live` (the
stream routes and the switch).

## Channels

One stream carries every channel the tab listens to, as socket.io namespaces
share one socket:

- The site: events outside any contest, such as an admin list or the
  viewer's own submission outside a contest. Every signed-in tab hears it.
- Each contest named in `?contests=1,2` (at most 4) that the viewer may read.
  `ready` lists the contests joined, so a contest asked for and missing is
  refused and its views poll.

The joined contests and the viewer's permissions are fixed when the stream
opens, and hold until its token expires (it then ends with `reauth`). Every
read that an event prompts checks visibility again, so a change in between
can delay a hint but never show more. Host code publishes site events to a
`Permission` or `User` audience: a `Contest` audience on a site event wakes
every signed-in tab.

A `change` names its contest (`contest`) when it has one. Every channel shares
one id space, the Redis stream's, so a tab that joins or leaves a contest
reconnects with `Last-Event-ID` and misses nothing.

`GET /api/v1/contests/{id}/events` is one contest's stream alone. Broadcast
keys use it (overlays in OBS), since a key reads one contest and no site
events.

## An event is a hint

A `LiveEvent` names a topic, its scope (a contest, or the site) and an
audience, and nothing else:

| Topic | Published when | Audience |
| --- | --- | --- |
| `clarifications` | a question, reply, announcement, visibility toggle or resolve | the contest if the thread is public, else staff, its author and its recipient |
| `contest` | the contest or its problem list is edited, or the contest is paused or resumed | the contest |
| `submission` | a submission's result is in (`subject` is its id), in its contest or, outside one, on the site | its author |
| `submissions` | a contest submission is made or its result is in | viewers holding `submission:view_all` |
| `<plugin_id>.<name>` | a plugin calls `live.publish` (the ICPC and IOI boards after every result, and the ICPC reveal; the balloon board after every result and runner's move, to `contest:assist`; a print job's move, to its author) | as the plugin says |

An audience is everyone the scope admits (`Contest`: a contest's viewers, or
every signed-in viewer for a site event), contest staff, one user, or the
viewers whose token holds a permission (`Permission`). A broadcast key is no
user and holds no permission.

A page that hears an event reads the change through the same route, with the
same visibility checks, as its poll. So the stream never shows a viewer
anything the route would not, a frozen board included. The only id an event
carries, `subject`, is one its audience can already read.

Every live view keeps polling, so a lost event (a full buffer, Redis down, a
write path that publishes none) delays a change until the next poll and never
hides it. A view whose every change is heard polls `LIVE_POLL_FACTOR` times
as seldom while live; a view that also follows what moves with time and no
event tells (a contest's phase, a judgement's progress, another contestant's
row) keeps its usual pace.

## Fan-out across servers

`LiveEvents::publish` appends to one Redis stream, `<queue namespace>:live`,
trimmed to about 20,000 entries. Every server reads that stream from its own
cursor (`live_events::run`) and passes each entry through a broadcast channel
to the streams open on it, so a write on any replica reaches every page on
every replica. The Redis entry id is the SSE `id`.

A page that reconnects sends `Last-Event-ID` and is replayed what it missed,
up to 1,000 events. When those are gone (trimmed, or Redis came back empty)
the page is told `ready {reset: true}` and reads everything again. A stream that falls behind its server's buffer is sent `reset` the same way.
A server that cannot read Redis ends its streams, and answers new ones
`503 QUEUE_UNAVAILABLE` until it can, so its pages poll at their usual paces
meanwhile.

Identical events from one server within 250 ms are coalesced, and the last of
a burst is always sent, so a board announced after every judgement costs a
few events per burst.

## The stream

- It opens with `ready`, then sends `change` (`{topic, subject?}` with an
  `id`) and `reset`.
- A comment goes out every 15 seconds so proxies keep the connection.
- It ends with `reauth` when the access token that opened it expires; the
  page reconnects with a fresh token at a random moment within 2 seconds.
- It ends with `off` when an admin turns live updates off.
- It ends with `reauth` too when the server shuts down, so its pages move to
  another server at once.
- On `GET /events`, a contest the viewer may not read is left out of
  `ready.contests`; with no session the route answers 401 `TOKEN_MISSING`,
  and the page does not ask again while it stays shown.
- On `GET /contests/{id}/events`, a contest the viewer may not read answers
  404, and the page does not ask again while it stays shown.

The page counts a stream that has not said `ready` within 10 seconds as held
back by a proxy that buffers it (`buffered`): its views poll at their usual
pace, and it asks again only every two minutes or so. Once open, it counts a
stream silent for 45 seconds as dead and asks again. A tab
in the background holds no stream: it closes it when hidden and reconnects,
replaying what it missed, when shown again. So a shown tab holds one
connection, and a contestant with many tabs open holds one or two in all,
which matters over HTTP/1.1, where a browser opens at most six connections to
one server across every tab.

The response sets `Cache-Control: no-cache, no-transform` and
`X-Accel-Buffering: no`, which nginx honours as `proxy_buffering off` for this
response. Compression skips `text/event-stream`. Behind nginx, keep
`proxy_read_timeout` above 15 seconds (its default of 60 is fine). A
Cloudflare tunnel passes event streams through unbuffered.

## The switch

Live updates are on on a fresh install. A user with `system:admin` turns them
off or on on the Infrastructure tab of the Operations page, or with
`PUT /api/v1/admin/settings/live-updates {"on": false}`. The setting lives in
`platform_setting.live_updates` and applies to every server: each rereads it
every 5 seconds. While off, nothing is published, the stream route answers
`503 LIVE_UPDATES_OFF` with `Retry-After: 600`, and pages poll at their usual
paces. Turning it off ends every open stream on the server that took the
change at once, and on the others within about 10 seconds.

## The client

`@broccoli/web-sdk/live` holds the tab's one `LiveConnection`. Views read
through `useLiveQuery`, which pairs a TanStack query with the topics that
change it, and a guard (`eslint-rules/no-direct-poll.test.ts`) keeps any view
from setting `refetchInterval` or calling `pollInterval` itself. Views that
mount together are joined in one reconnect. Each channel reports its state
(`useLiveStatus`): live, or polling because it is connecting, reconnecting,
down, buffered, off, refused or hidden. `LiveIndicator` shows it.
