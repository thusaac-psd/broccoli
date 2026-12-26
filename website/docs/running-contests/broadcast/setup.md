---
title: Setting up a broadcast
sidebar_label: Setting up
sidebar_position: 1
---

# Setting up a broadcast

Broccoli can run a contest's live stream. OBS shows Broccoli's overlays as a
browser source, a director cuts between scenes from the director console, and
the MC follows along on a tablet. Everything on air reads what the public
scoreboard shows, so a frozen board stays frozen on the stream.

You need the `contest:manage` permission for the contest. Open the contest,
choose **Studio** in its staff sidebar, then **Setup** to reach **Broadcast
setup**. Set up from Broccoli's network address, the one OBS and tablets will
use. A page opened at `localhost` warns you, because the addresses it makes
work on that machine alone.

## Make a key for OBS

A broadcast key lets a machine with no account open the contest's overlays.
It reads only what the public can see, never live results during the freeze and
never the desk notes.

1. Choose **New key for OBS** at the top of the page.
2. Give it a name, such as the machine it is for, and choose **Make key**.
3. Choose what the file is for: **Main OBS** or **Backup OBS**, the system the
   OBS computer runs, how many cameras the desk has and whether it has a mic.
4. Choose **Download OBS scene collection**.
5. In OBS, open **Scene Collection**, choose **Import**, pick the file, then
   switch to the new collection.
6. Open the properties of each camera and pick its device once.

Download a file for each OBS. The main and the backup carry different
addresses, so the director console can tell the two apart.

The collection holds these scenes:

| Scene             | What it holds                                                                          |
| ----------------- | -------------------------------------------------------------------------------------- |
| Program           | The overlay, full screen, and the desk mic.                                            |
| Program with desk | The overlay with the first camera in a corner, and the desk mic. Needs a camera.       |
| Desk              | The first camera full screen under the overlay, and the desk mic.                      |
| Desk two-shot     | Two cameras side by side under the overlay, and the desk mic. Needs two cameras.       |
| Break             | The overlay and break music, with no mic. The music has no file and starts muted.      |
| Check             | A card that shows whether the page reached the server and receives live updates.       |

Keep the scene names, since the OBS dock finds the scenes by them. A third
camera comes as a source in no scene, for you to place. Look at **Check** first
on each OBS machine.

Set OBS itself to 60 frames a second too: in **Settings → Video**, choose
**60** under **Common FPS Values**. The overlay's motion is planned for 60
frames a second. At 30, a long climb on the board moves a whole row between
frames, and the rows look to stand still while only their text flickers. The
OBS dock warns, and tells Operations, when OBS or a Broccoli browser source
draws under 60.

60 frames a second takes about half again the bitrate of 30 for the same
picture, and twice the encoding work. In **Settings → Output**, with
**Output Mode** set to **Advanced**, use these for a 1080p60 stream:

| Setting           | Value                                                                    |
| ----------------- | ------------------------------------------------------------------------ |
| Encoder           | The machine's hardware H.264 encoder (NVENC, QuickSync, AMF or Apple VT) |
| Rate control      | CBR                                                                      |
| Bitrate           | 6000 Kbps; up to 8000 if the upload holds it                             |
| Keyframe interval | 2 s                                                                      |

Streamers' guides for Bilibili give 8000 Kbps as the most to send and a 2
second keyframe interval; check your room's limits in Bilibili's live centre
before the day. At
30 frames a second the same picture needs about 4000 Kbps. Keep the upload
link at least twice the bitrate.

The key is shown only once. Download the scene collections or copy the
addresses before you close the dialog.

## Add the OBS dock

The Broccoli dock sits inside OBS. It switches OBS to the scene that goes with
each take in the console, and tells Operations if the stream stops.

1. In OBS, open **Docks → Custom Browser Docks**.
2. Give the dock a name and paste **OBS dock address (main OBS)** from the key's
   dialog. On the backup machine paste the backup's address.
3. In **Tools → WebSocket Server Settings**, tick **Enable WebSocket server**.
   If the dock asks for the server's password, copy it from **Show Connect
   Info**.

With **Follow the console** on, a slate or a hold card goes to **Program**,
whose mic is live. To mute the desk for a break, switch OBS to **Break**
yourself. It stays there until the next take.

## Make a key for the MC tablet

The MC's tablet needs a key of its own. Choose **Key for the MC tablet**, then
**Make key**, and scan the QR code on the tablet. It opens the MC crib with no
sign in. A tablet key also reads how to say each team's name and, once the
contest starts, the desk notes. Keep the QR code off camera, and never put a
tablet key in OBS.

See [The MC tablet](./mc-tablet.md) for what the tablet shows.

## Open the console on a tablet

The director can run the console from a tablet. Open the **Preflight** tab, scan
the code under **Console on a tablet** and sign in there with a staff account.

## Write desk notes

**Desk notes** holds a one line idea and a longer note for each problem, for
the people talking on air. The MC tablet shows them beside the problem on air.
They never reach the stream. An idea holds up to 200 characters and a note up
to 2,000. Clear both fields to remove a problem's notes.

## Run the preflight

**Preflight**, the first tab, checks what must hold before you go live and says
how to fix whatever does not. The dot on the tab shows the result while you work
in another one.

| Check                           | What it wants                                                                                                                                       |
| ------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| A broadcast key for OBS         | At least one live key made for OBS.                                                                                                                 |
| Overlays connected              | At least one overlay open in OBS.                                                                                                                   |
| Overlays live and on Program    | Every overlay reporting, up to date and showing what is on air.                                                                                     |
| Overlays on this release        | No overlay left on an older release. Refresh its browser source.                                                                                    |
| Board feed for broadcast        | The contest's format serves a board the overlays can read.                                                                                          |
| Teams on the board              | The board is public and lists teams.                                                                                                                |
| Run feed for broadcast          | The contest's format serves the runs behind first solves. Before the start the feed is hidden, and the line says so as fine.                        |
| Team feeds relay                | The relay is reporting, and the overlays reach it at the address you set. Shown once a relay is in use.                                             |
| Results held while the contest runs | Shown when the contest keeps results from the public. It says until when team screens stay off the air.                                         |
| Enrolment code still works      | Shown when the contest has started and the code still enrols machines. Revoke it.                                                                   |
| Team machines capturing         | Every enrolled machine sends its feeds. Shown once a machine has enrolled.                                                                          |
| Director (Auto and suggestions) | The director is posting. It posts from before the start, so this checks its key and machine in the pre-show; only Auto and the suggestions need it. |
| Something on air                | Program is not blank.                                                                                                                               |

The broadcast shows no standings while contestants see only their own row.
For an ICPC contest, turn on **Public Live Scoreboard** in the contest's
settings to show them.

## Revoke a key

Choose **Revoke** beside a key. Every overlay opened with it stops at its last
frame, and the key cannot be restored. Hide the overlay in OBS if that frame
must leave the stream. Make a new key and open the overlays with it to bring
them back. **Show revoked keys** lists the keys you have revoked. The list also
shows when each key was last used.

The director console makes a key of its own the first time a browser opens it
and lists it as **Console**. Revoke it to sign that browser's console out of
the broadcast. The console makes a new one the next time it opens.

A Suggestions key belongs to a program that proposes shots. Beyond what an
overlay key reads, it can do one thing: propose shots for its own contest. It
cannot take a shot, hold the show, change a setting or reach another contest.
Its proposals go to the contest's staff and never reach air on their own. If
Auto is set to follow them, a leaked Suggestions key can steer what goes on
air: turn Auto off, or revoke the key, and it stops at once.

With a relay, the relay runs the suggestions: **New relay key** makes their key
too, and the relay's install asks for both. With no relay, as in an online
round, choose **Key for suggestions** instead and run the command its dialog
shows, with `sudo` from the release bundle's `tools/studio` folder, on any
machine that reaches the server. They then run as a service that starts at
boot. Either way they show in the contest's sources as `director`.
