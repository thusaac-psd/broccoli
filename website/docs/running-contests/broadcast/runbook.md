---
title: Broadcast day checklist
sidebar_label: Day checklist
sidebar_position: 7
---

# Broadcast day checklist

This page puts the broadcast pages in the order a contest needs them: what to do
the day before, what to do on the day, and what to do when something fails. Each
step links to the page that explains it. Leave out the parts your broadcast does
not use, such as team feeds or danmaku.

## The day before

### Lab image

- [ ] Contestant machines sign in to an **Xorg** session, not Wayland. The
      capture agent cannot read a Wayland screen and reports
      `sign in to an Xorg session` for each such machine.
- [ ] The webcam on each machine is plugged in and not used by another program.
- [ ] Contestant machines have `notify-send` (the `libnotify-bin` package on
      Ubuntu and Debian). While capture is on, the agent shows a notice on the
      desktop that the screen and webcam are being sent, which stays until the
      contestant closes it.
- [ ] Copy the image to the machines first, then run the install command on
      each one. An image copied after it enrolled gives every machine the same
      enrolment: the page marks it **Now used by another machine, or renamed**,
      and from the start of the contest it sends nothing until you confirm it.
      Enrol the copies one by one instead. A machine you renamed shows the same
      mark, and **It is ours** clears it.

### Team machines

1. In **Broadcast setup**, open **Team machines** and choose **Make code**. The
   code works for a limited time, shown beside it, and machines that enrolled
   stay enrolled after it ends.
2. Run the command from **Install on each machine** on every contestant machine.
   It downloads the agent and ffmpeg from your server, so the machines need no
   internet. For a scripted rollout, pass the code in `BROCCOLI_CAPTURE_CODE`
   instead of typing it:

   ```bash
   curl -fsSL http://10.0.0.2:3000/assets/studio/capture-install.sh \
     | sudo BROCCOLI_CAPTURE_CODE=<code> sh -s -- http://10.0.0.2:3000
   ```

3. Give each team its machine's hostname in the contest's seat plan, then
   choose **Assign from seat plan**, so each machine captures its own team.
   A machine that enrols after that gets its team as it enrols. If you change
   the seat plan later, a machine whose team it now puts elsewhere says so on
   its row and in the preflight, and keeps its team until you choose **Assign
   from seat plan** again.
4. Running the command again on an enrolled machine only updates the agent:
   press Enter when it asks for a code. A machine you reinstalled from scratch enrols again under its name, and sends
   nothing from the start of the contest until you confirm it, on its row or
   with **Confirm all**.
5. Once every machine shows up in the list, choose **Revoke** on the code. A
   code left working during the contest lets anyone holding it enrol a machine.

### Screen activity

**Screen activity**, under **Team machines**, is off by default. Turned on,
each machine counts how much its screen changes, as one number every few
seconds, read off the small copy it already sends for the feed wall. The
program overlay then marks a team **Working** over the corner of its feed once
it has been at work for 20 seconds, and keeps the mark for 20 seconds after it
stops. The mark shows only while screens may go on air, so it is gone while
the freeze holds screens back. Nothing else uses the number, and nothing of
the screen is kept: no picture, no keystroke, no history.

- It needs **Small copies for the feed wall** on, and they stay on until it is
  off again.
- Switching it restarts every machine's capture, as the small copies' switch
  does. Set it before the contest.
- Contestants are told: the notice atop the contest's pages and the desktop
  notice on each machine both say the screen's amount of change is counted.
- It adds well under 1% of one core to capture. Check it on one lab machine
  before turning it on for a contest (see the tech check).
- Machines measure under Xorg on Linux, and on Windows. Windows is checked
  in CI on Windows; not yet on a lab machine, so check one in the tech check
  before turning it on for a contest whose team machines run Windows. A Mac
  sends no number, and a team with no number is never marked.

### Full feeds only when shown

**Send full feeds only when they may be shown**, under **Team machines**, is
off by default. Turned on, each machine sends its small copies all the time,
and a feed at full rate only while it is recorded, on air or in preview, on a
venue screen, on Auto's list, in the top ten of the board, or rested on or
picked on the console's feed wall, and for 30 seconds after. At most 40 teams
are warm at once. The relay then takes in a small part of what it takes with
every feed at full rate.

- A cut to a cold team shows its small copy scaled up for about a second, and
  the full feed fades in over it once it arrives. A player of your own pointed
  at a cold feed waits up to 4 seconds while the machine warms it.
- A full feed that drops on air holds its last picture for up to a second,
  then fades to the team's small copy or photo. Nothing on air cuts.
- Auto cuts only to a team whose full feed is up. On the feed wall a filled dot
  marks a team a cut plays at full rate at once, and a ring a team that shows
  its small copy first.
- It needs **Small copies for the feed wall** on, and they stay on until it is
  off again.
- Switching it restarts every machine's capture and every feed on the relay,
  so every feed blinks once, the one on air too. Set it before the show. Once
  the contest has started the page asks before it switches.
- Team machines take their orders from the relay on TCP port 8890, and the
  program overlay plays some replays from it. Open that port on the relay
  machine to the lab network and the OBS machines, besides the port the
  machines send their feeds to.
- With **Replays only** recording, each team machine keeps the last three
  minutes of its webcam in memory, about 25 MB, and sends the relay ten seconds
  of it when a replay is offered. Nothing is written to its disk. A machine
  sends its webcam at full rate for its first two minutes, until it has kept
  enough, and again after its capture restarts. Operations counts those
  machines.
- Size the relay's network for every feed at full rate all the same. A machine
  that hears nothing from the relay for a few seconds sends everything, and
  after a relay restart the machines go back to sending only what may be shown
  one by one over half a minute. At 213 teams everything at full rate is about
  560 Mbps, which a 1 Gbps link holds.
- Machines on Linux follow it. Windows and Mac machines send everything and
  say so under **Team machines**.
- Operations shows how many feeds go at full rate and how many machines take
  orders from the relay, and the preflight names the machines that send
  everything and why.

### Media relay

1. Under **Broadcast keys**, choose **New relay key**, then run the install
   command it shows on the relay machine and paste the two keys it asks for.
   The relay starts at boot, restarts by itself and runs the suggestions.
   Install it from the same release as the server, and update the two
   together: a server older than its relay refuses the relay's suggestions.
   Running the install again restarts the relay: every feed blinks and shows
   its team's photo for a few seconds. Do it before the show or in a break.
   A machine runs one relay: if a practice contest's relay is still installed
   there, the install stops and prints the command that removes it.
2. Under **Team feeds**, set the **Media relay address**, or choose the address
   the relay reports.
3. Under **Recording**, choose what the relay keeps, from half an hour before
   the start to half an hour after the end. **Replays only**, the default once
   a relay is set, keeps the last 10 minutes of webcams for replays on air.
   **Full** keeps webcams, screens or both for the days you choose. **Off**
   keeps nothing. A change that shortens what is kept asks first, since the
   relay deletes the rest at once.

### Broadcast machine

- [ ] Make a key for OBS and import the scene collection on the main OBS and
      the backup. See [Make a key for OBS](./setup.md#make-a-key-for-obs).
- [ ] Add the dock to each OBS. See
      [Add the OBS dock](./setup.md#add-the-obs-dock).
- [ ] Look at the **Check** scene on each OBS machine.
- [ ] On each OBS machine, **Settings → Video → Common FPS Values** is **60**.
      See [Make a key for OBS](./setup.md#make-a-key-for-obs).
- [ ] Make the MC tablet's key and scan it on the tablet. See
      [Make a key for the MC tablet](./setup.md#make-a-key-for-the-mc-tablet).
- [ ] Make the slates and set the logos and colours. See
      [Slates and venue screens](./slates-and-screens.md).
- [ ] Write desk notes for each problem.
- [ ] If the stream goes to Bilibili with danmaku, set up the agent and its
      token. See [Bilibili danmaku](./danmaku.md).
- [ ] If the awards use the ICPC tools, install the CLICS bridge. See
      [Serving ICPC tools](./icpc-tools.md).

### Venue screens

Open the screen address from **Venue screens** on each projector or TV, full
screen. Each screen shows a code. Enter it under **Pair a screen**, give the
screen a name and a group, and check that the name appears on that screen. See
[Slates and venue screens](./slates-and-screens.md) for groups and what each
screen shows.

A floor map on a venue screen shows the seats but no balloons. Balloons serves
its deliveries only to overlay, desk and director keys and to the contest's
staff, since everyone in the hall can see a venue screen. The map draws no
marks there and shows no error.

## The tech check

Run it with the teams at their machines, before the contest starts.

- [ ] **Team machines** shows every machine as **Capturing**. Choose **Only
      those needing attention** to list the rest, with what each one lacks.
- [ ] The console's feed wall shows each team's screen and webcam.
- [ ] **Team feeds** shows no warning that the relay checks no feed tokens. That
      warning means the relay has not connected with its key yet.
- [ ] **Preflight** in Broadcast setup shows no red checks.
- [ ] With **Screen activity** on, on one lab machine: capture uses under 1%
      of a core more than with it off (`top`, the agent's `ffmpeg`); an idle
      desktop with a blinking cursor and a clock gets no **Working** mark; a
      minute of typing gets one.
- [ ] On one lab machine, fill every core (`stress-ng --cpu $(nproc)`, or as
      many busy loops as cores) for a minute: its feeds stay smooth in the
      console and its row in **Team machines** stays **Capturing**. Also note
      whether `/sys/fs/cgroup/cgroup.subtree_control` lists `cpu`.
- [ ] Every venue screen shows **Live**.
- [ ] A test take in the console reaches OBS and the venue screens.
- [ ] On the broadcast machine, with OBS streaming or recording, put the
      **Ceremony** scene on air for a rehearsal contest and reveal a team that
      climbs from near the foot of the board to the top. The climb runs
      smoothly, and in OBS's **Stats** dock (**Docks → Stats**), neither
      **Frames missed due to rendering lag** nor **Skipped frames due to
      encoding lag** rises. Encoding 60 frames a second takes twice the work
      of 30: if the encoder falls behind, switch to the hardware encoder or a
      faster preset. If the board stutters, report it before the contest: a
      slower climb fixes it.
- [ ] On each slate, a line that belongs before the start (such as "Starting
      soon") has **Shown: Until the contest starts** in the slate editor, so it
      leaves at the start.
- [ ] Put the audio check slate on air and hear its tone through OBS, stepping
      left, right and both, on OBS's meters at −18 dBFS. The program browser
      source has **Control audio via OBS** on; the scene collection from
      Broadcast setup sets it.

## On the day

1. Thirty minutes before the start, check **Preflight** again and put the
   starting-soon slate on air.
2. Open the director console on the director's machine and the MC crib on the
   tablet.
3. Start the stream from OBS.
4. During the contest, keep **Operations** open. The overlays and the broadcast
   agents report there, and one that goes silent raises an issue.
5. From the freeze, the overlays and team feeds hold back what the public board
   holds back. Leave **Screens on air while results are hidden** off unless you
   accept that a team's screen can show its own verdicts. Broccoli's own
   pages do the hiding: the program overlay, the console and the venue screens
   play webcams while results are held, or while they cannot read the board.
   The relay does not know about the freeze, so a player of your own pointed at
   it with an OBS or console key still gets screens. A venue screen's key plays
   no screens until the contest has ended.
6. For the awards, put the **Ceremony** scene on air and present the results the
   way the contest's format offers, such as **Present results** for an ICPC
   contest. The stream shows each result as it is revealed on stage. If the
   ceremony shows team feeds, turn on **Keep capturing after the contest** under
   **Team machines**: otherwise machines stop 30 minutes after the end.

## When something fails

| What you see                                        | What to do                                                                                                                                                                                                                  |
| --------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A team's machine is **Silent** or **Not capturing** | Open its details under **Team machines** for the reason. A Wayland desktop needs an Xorg sign-in; a machine without a webcam shows **Screen only** and **No webcam found**. The feed shows the team photo until it is back. |
| A team's machine shows **Dropping frames**          | A feed's ffmpeg cannot keep up with its frame rate. With the CPU near 100% busy, the team's own programs fill every core; the feed runs at their priority, so this is rare and needs nothing from you. With the CPU not busy, open its details and check its last error and its network to the relay. |
| Every feed shows team photos                        | Check the relay machine is up and that **Team feeds** has its address. The relay restarts by itself.                                                                                                                        |
| Operations shows machines off the hub that send everything | Check that the lab network reaches the relay machine on TCP port 8890. Those machines keep every feed at full rate until they reach it, so nothing goes dark. |
| **Recording stopped: disk full**                    | Free space on the relay or delete recordings. Live feeds keep running.                                                                                                                                                      |
| Operations shows **Too many suggestions**           | The relay is newer than the server. Update the server to the relay's version.                                                                                                                                               |
| The console header says "No live connection"        | The live stream failed, so the console reads the show every second instead. The overlays keep what they last read. Check the director machine's network.                                                                    |
| The console header says "Live updates off"          | The server has live updates turned off, and the console reads the show every second. Nothing is wrong.                                                                                                                      |
| The console header says **This console** in red     | The console has had no answer from the server for a few seconds, so what it shows may be old. Check the director machine's network.                                                                                         |
| An overlay in OBS is silent                         | See [Overlay health](./director-console.md#overlay-health). Refresh its browser source.                                                                                                                                     |
| A venue screen shows **Server unreachable**         | It holds its last frame and reconnects by itself. Check that screen's network.                                                                                                                                              |
| A venue screen shows **Lost its key**               | Forget it under **Venue screens** and pair it again.                                                                                                                                                                        |
| The danmaku tab says the agent is silent            | Check the danmaku service on the streaming machine. The broadcast runs on without danmaku.                                                                                                                                  |
| Bilibili refuses the 身份码                         | Ask the streamer for the current 身份码, then run `danmaku init` and `danmaku install` again. The agent reads it only when it starts, and the install restarts it.                                                                                                                                                       |
| A key may have leaked                               | Revoke it in Broadcast setup and make a new one. Its overlays stop at their last frame, so open them again with the new key.                                                                                                                                      |

## After the contest

- Team machines stop capturing 30 minutes after the contest ends, and start
  again by themselves if you extend it. If you turned on **Keep capturing after
  the contest**, turn it off after the ceremony.
- Remove the agent from every contestant machine:

  ```bash
  sudo /usr/local/lib/broccoli-capture/broccoli-feeds capture uninstall
  ```

- Revoke the broadcast keys you no longer need.
- Turn danmaku off, which deletes the danmaku kept.
- Full recordings are deleted on the date shown under **Recording**. Replays
  keep only their last 10 minutes on the relay, and what team machines keep in
  memory goes when capture stops.
- Removing the relay leaves its recordings on the relay machine's disk, and
  prints where they are and how to delete them. If the contest ran on more than
  one relay, **Recording** names those that still hold recordings.
