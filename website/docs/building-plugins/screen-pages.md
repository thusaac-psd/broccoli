---
title: Screen pages
sidebar_label: Screen pages
---

# Screen pages

Some pages are not made for a person at a browser. A broadcast overlay is
loaded by streaming software as a browser source and drawn over video. A
venue display shows the board on a projector all day. Such a page needs
the plugin's content alone: no sidebar, no sign-in, no banners, and a
transparent background.

A screen page is a plugin page that the host draws nothing around. Declare
it with `frame = "none"`, under `/screen/`:

```toml
[[web.routes]]
path = "/screen/contests/:contestId/board"
component = "BoardScreen"
title = "myplugin.screen.board"
frame = "none"
```

The host decides a page's frame from its address before any plugin has
loaded, so a screen never flashes the app first. That is why the rule goes
both ways. A page with `frame = "none"` must live under `/screen/`, and a page
under `/screen/` must have `frame = "none"`. The server refuses to load a
manifest that breaks it.

## What the host does and does not do

On a screen page the host:

- paints no background and applies no light or dark theme, so the page is
  see-through wherever your component paints nothing and sets its own colours;
- loads your plugin and its translations, and names the browser tab after
  the route's `title`;
- never signs anyone in and never shows a sign-in prompt;
- never shows anything of its own on screen. While plugins load, it shows
  nothing. An address no plugin serves shows nothing and logs a warning to
  the browser console. A page that crashes shows nothing, logs the crash
  on the server, and reloads by itself once the server answers, at most once a
  minute.

With nobody signed in, a crash reaches the server's log but no operator's
page. A screen that operators must watch reports its own health, as the
broadcast overlays do with their heartbeats. Your component decides
everything else, including what the screen shows
while its data loads or while the server cannot be reached. A screen that
goes on air should keep its last good frame rather than go blank.

## Reading data without a session

A screen page has no signed-in user, so it reads with a key it gets from its
address. Put what the page needs in the address's fragment, after `#`. The
browser never sends the fragment to a server, so it never lands in a server
or proxy log, and the host leaves it out of every error report it sends.
Leave the key in the address: a reload needs it. An address looks like this:

```text
https://contest.example/screen/contests/12/board#key=bk_…&lang=zh-CN
```

The web SDK reads it:

```ts
import { screenKey, screenParams } from '@broccoli/web-sdk/screen';

const key = screenKey(); // `#key=`, or null
const side = screenParams().get('side'); // any parameter of your own
```

Send the key with each request as the header your route accepts. A
contest's broadcast key goes in `X-Broadcast-Key`, and it reads exactly what
a spectator of that contest may read.

`#lang=` sets the page's language whatever the browser prefers. Streaming
software usually runs in English while the broadcast does not. Without
`#lang=`, the page follows the browser's languages, as any page does.
