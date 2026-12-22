---
title: Bilibili danmaku
sidebar_label: Bilibili danmaku
sidebar_position: 5
---

# Bilibili danmaku

When the stream goes out on Bilibili, the director can pick a viewer's danmaku
and put it on air. Danmaku is off until you turn it on, and a broadcast without
it, or with Bilibili out of reach, runs as before.

A small agent on the streaming machine reads the live room through Bilibili's
live open platform and posts what arrives to the contest. Danmaku only reach the
director console. Nothing goes on air until the director puts one in Preview and
takes it.

## What you need from Bilibili

The agent signs in to the live open platform as a developer app, and finds the
live room by the streamer's 身份码.

1. Sign in to the [live open platform](https://open-live.bilibili.com/) with a
   Bilibili account and apply to become a developer. Once approved, the
   platform gives the account an **access key id** and an **access key
   secret**.
2. Create an app (创建应用) on the platform. Its **app id** (项目ID) is what the
   agent starts sessions with. An app that is not published works for its own
   developer's rooms only, which is enough for one contest's stream.
3. Have the streamer, signed in to the account that streams, open
   [互动玩法](https://play-live.bilibili.com/) and copy the **身份码** shown
   there. A new 身份码 makes the old one stop working, so take it close to the
   contest.

Keep these values out of chats and tickets: anyone holding them can read the
room as your app.

## Turn danmaku on

1. In **Broadcast setup**, open the **Danmaku** tab and turn on **Bilibili
   danmaku**.
2. Under **Broadcast keys**, make a key for the agent, such as `Danmaku agent`.
   The agent reports its health to Operations with it.
3. Back on the **Danmaku** tab, choose **Issue inbox token**. The dialog shows
   the token once, with the commands for the streaming machine. The token only
   posts danmaku to this contest and reads nothing.

## Install the agent

The agent is part of `broccoli-feeds`, the program that runs the media relay.
Run it on the streaming machine, which needs both the contest network and the
internet.

1. Run the first command from the dialog:

   ```bash
   sudo ./broccoli-feeds danmaku init --contest 4
   ```

   It asks for the app id, the access key id and secret, the 身份码, the inbox
   token and the broadcast key, without showing what you type, and keeps them in
   a file only root reads. It reads them from a file with `--from` or from the
   `BROCCOLI_DANMAKU_*` variables instead, for a scripted setup.

2. Install the agent as a service:

   ```bash
   sudo ./broccoli-feeds danmaku install --server http://10.0.0.2:3000 --contest 4
   ```

The service starts at once and on every boot. When Bilibili or the server is
unreachable, it retries on its own, and it ends the last session it ran before
it starts a new one, so a restart never leaves the room busy.

The **Danmaku** tab shows the agent's state and the live room it reads. When the
agent is silent for 30 seconds, the tab and the console say so and Operations
raises an issue. A wrong 身份码, refused keys or a clock Bilibili does not
accept raise their own issue, in plain words, and each clears once the agent
recovers.

## Put a danmaku on air

The director console shows a **Danmaku** tab while danmaku is on, with the
latest ones first. Choose **To preview** on one to add it to the shot in
Preview, then **Take** as usual. It shows over the program, with the sender's
name as Bilibili gives it, as text only and cut short if long. It comes off by
itself after 12 seconds, and **Take off** removes it sooner.

## Turn it off

Turn off **Bilibili danmaku** on the **Danmaku** tab. The danmaku kept so far
are deleted and one on air comes off. The agent's posts are refused until it is
on again. To stop the agent too:

```bash
sudo ./broccoli-feeds danmaku uninstall --contest 4
```

To cut off an agent you no longer trust, choose **Issue a new token**. The old
token stops working at once. To give a running agent the new token, run
`danmaku init` and `danmaku install` again: the service restarts with it.
