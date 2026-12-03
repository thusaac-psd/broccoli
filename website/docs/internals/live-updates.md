---
title: Live updates
sidebar_label: Live updates
sidebar_position: 8
---

# Live updates

Contest pages poll. With live updates on, each page also holds one
`text/event-stream` connection, `GET /api/v1/contests/{id}/events`, that says
when something it shows changed. The page reads it again then and polls ten
times as seldom. The code is `services::live_events` (publishing and fan-out)
and `handlers::live` (the stream route and the switch).

## An event is a hint

A `LiveEvent` names a topic, the contest and an audience, and nothing else:

| Topic | Published when | Audience |
| --- | --- | --- |
| `clarifications` | a question, reply, announcement, visibility toggle or resolve | the contest if the thread is public, else staff, its author and its recipient |
| `contest` | the contest or its problem list is edited, or the contest is paused or resumed | the contest |
| `submission` | a contest submission's result is in (`subject` is its id) | its author |
| `<plugin_id>.<name>` | a plugin calls `live.publish` (the ICPC and IOI boards after every result, and the ICPC reveal) | as the plugin says |

A page that hears an event reads the change through the same route, with the
same visibility checks, as its poll. So the stream never shows a viewer
anything the route would not, a frozen board included. The only id an event
carries, `subject`, is one its audience can already read.

Every live view keeps polling at its slow pace, so a lost event (a full
buffer, Redis down, a write path that publishes none) delays a change until
the next poll and never hides it.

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
- A contest the viewer may not read answers 404, and the page does not ask
  again while it stays shown.

The page counts a stream silent for 45 seconds as dead and asks again. A tab
in the background holds no stream: it closes it when hidden and reconnects,
replaying what it missed, when shown again. So a contestant with many tabs
open holds one or two connections, not one per tab, which matters over
HTTP/1.1, where a browser opens at most six connections to one server.

The response sets `Cache-Control: no-cache, no-transform` and
`X-Accel-Buffering: no`, which nginx honours as `proxy_buffering off` for this
response. Compression skips `text/event-stream`. Behind nginx, keep
`proxy_read_timeout` above 15 seconds (its default of 60 is fine). A
Cloudflare tunnel passes event streams through unbuffered.

## The switch

Live updates are off on a fresh install. A user with `system:admin` turns them
on or off on the Infrastructure tab of the Operations page, or with
`PUT /api/v1/admin/settings/live-updates {"on": true}`. The setting lives in
`platform_setting.live_updates` and applies to every server: each rereads it
every 5 seconds. While off, nothing is published, the stream route answers
`503 LIVE_UPDATES_OFF` with `Retry-After: 600`, and pages poll at their usual
paces. Turning it off ends every open stream on the server that took the
change at once, and on the others within about 10 seconds.
