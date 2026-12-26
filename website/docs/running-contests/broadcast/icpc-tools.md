---
title: Serving ICPC tools
sidebar_label: ICPC tools
sidebar_position: 5
---

# Serving ICPC tools

The ICPC tools (the resolver, the CDS, the presentation client) read a contest
through the CLICS Contest API. The CLICS bridge serves a Broccoli contest to
them in that API, version 2026-01, from the same board and run feeds the
overlays read. Any contest type that serves those feeds works, and every rank,
count and time comes from the contest's own board.

The bridge is part of `broccoli-feeds`, the program that runs the media relay.
Run it on a machine on the contest network, such as the streaming machine. Run
the commands on this page from the release bundle's `tools/studio` folder.

## Two views

The bridge serves two views of the contest, each behind its own account:

- **frozen** sees what the public scoreboard shows. During the freeze it holds
  back the result of every run made in the freeze, as the overlays do. Give
  this account to anything that shows on air or in the hall.
- **full** sees through the freeze, as staff do. It answers only while a staff
  member of the contest is signed in to the bridge. The resolver needs it to
  reveal the frozen results at the awards.

Both accounts use HTTP Basic sign-in over plain HTTP. Keep the bridge on the
closed contest network: by default it listens on this machine only
(`127.0.0.1:8090`), and `--bind` opens it to the network you name.

## Install the bridge

1. In **Broadcast setup**, make a new key for OBS and name it after the bridge,
   such as `CLICS bridge`. The bridge reads the contest and reports its health
   with it.
2. On the machine, install the bridge as a service:

   ```bash
   sudo ./broccoli-feeds clics install --server http://10.0.0.2:3000 --contest 4 --bind 10.0.0.5:8090
   ```

   Paste the key when asked. The service starts at boot and starts again when
   it exits. It prints the two accounts and their passwords.

3. Point the ICPC tools at `http://10.0.0.5:8090/api` with the account they
   need.

`sudo ./broccoli-feeds clics accounts --contest 4` prints the accounts again.
`sudo ./broccoli-feeds clics rotate --contest 4` gives both new passwords, which the
bridge takes when it next starts.

## Sign in for the full view

The full view reads as a staff member of the contest. Sign one in on the
bridge's machine:

```bash
sudo ./broccoli-feeds clics login --server http://10.0.0.2:3000 --contest 4
```

Open the address it shows, sign in, and enter the code. The bridge keeps the
sign-in in its own file, readable by root only, and keeps it fresh by itself
for the whole contest day. A running bridge picks the sign-in up at its next
read, with no restart.

On a machine with no browser at hand, save a staff member's access token, for
example one copied from the web UI, in a file and pass `--token-file <file>`,
or set `BROCCOLI_TOKEN`. The bridge takes no token on its command line, where
the process list and the shell's history would keep it.

The bridge's directory and every file in it are readable by root only: the
full view's log holds every result the freeze hides.

The full view answers 503 with the reason, while the frozen view goes on
working, when:

- no one is signed in;
- the account signed in is not staff of the contest, so it sees the board
  frozen;
- the sign-in has ended. Sign in again.

`sudo ./broccoli-feeds clics logout --server http://10.0.0.2:3000 --contest 4` signs
the bridge out, and the full view stops at its next read. The bridge's log
says when the full view is first read, then at most once a minute how many
reads it served.

## Watch the bridge

The bridge reports to Broccoli every 2 seconds with its key, as a source of kind
`clics` in the contest's broadcast sources. Its line says which views it
serves, who the full view reads as, and how many event feeds are open. It shows
as degraded while a read fails, and the failure is listed among its issues.
Operations watches it: 30 seconds without a report raises an alert.

## What it serves

The `access` endpoint lists exactly what the bridge serves. It serves the
contest, its state, judgement types, languages, problems (once the contest has
started), organizations, teams, submissions, judgements, the scoreboard and the
event feed, which resumes after a `since_token`. It leaves out what Broccoli's
feeds do not carry: submission files, the start of judging, test data counts
and limits, clarifications and per-test runs.

A disqualified team is left out with its submissions: CLICS 2026-01 has no mark
for a team that does not rank, and a tool that works out ranks by itself would
rank it.

CLICS has no pause, so the bridge shows one by moving the contest's start.
Paused for ten minutes, the contest starts ten minutes later as the tools see
it, and its start plus its duration is still when it ends. While a pause goes
on, the start moves with it, so a tool's countdown stands still as the
contest's clock does.
