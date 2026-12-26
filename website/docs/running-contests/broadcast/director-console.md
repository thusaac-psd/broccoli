---
title: Directing the broadcast
sidebar_label: Director console
sidebar_position: 2
---

# Directing the broadcast

The director console decides what the stream shows. Open the contest and choose
**Studio** in its staff sidebar. You need the `contest:manage` permission.

The console reads the contest the way the overlays do, through a broadcast key
of its own, so what you see in it is what goes on air. A frozen board stays
frozen here even when your account could see live results.

## Preview, then Take

The console has two monitors. **Program** shows what is on air now. **Preview**
shows the shot you are building. Pick a scene, fill in its fields, check
Preview, then choose **Take** to put it on air. Every overlay follows within a
moment.

With team feeds, leave a team in Preview for a second or two before you take it.
The overlay connects to its feeds meanwhile, out of sight, so the cut opens on
moving video instead of the team's photo. While Auto drives, the overlay does
the same for the team Auto is likely to show next.

**Undo** puts the previous shot back on air. **Hold frame** freezes the overlays
on what they show now, contest data included, while the clock keeps running. Use
it when something on the board should not go out yet. **Release frame** lets
them move again. A team's live video keeps playing on a held frame: to take a
team off air, cut to **Paused** or a **Hold card**.

Consoles share one Preview. When someone sets it on another console, yours
follows and says **Preview set by** with their name, so check who set it before
you take. An edit you have not finished typing stays yours. When two people
move at once, the first move wins and the other console says the show changed.

A move the server does not answer within five seconds may or may not have
reached the air. The console says so, drops any move you made after it, and
reads the show again. Check Program before you go on.

## Scenes

| Key | Scene         | What it shows                                                                                        |
| --- | ------------- | ---------------------------------------------------------------------------------------------------- |
| 1   | Board         | The standings. Centre the board on a team, or turn its pages.                                         |
| 2   | Team card     | One team, with its photo, rank, school and logo, members, problems and latest runs.                  |
| 3   | Split         | Up to eight teams at once, chosen by hand or stepping down the board.                                          |
| 4   | Problem stats | How many teams solved and tried each problem, and who solved it first. Mark one problem if you like. |
| 5   | First solve   | The first team to solve a problem. The board stays up until the public board shows the solve.        |
| 6   | Lower third   | A name and a role, for whoever is on camera.                                                         |
| 7   | Paused        | The contest is paused, with a reason and what happens next.                                          |
| 8   | Hold card     | A full screen card with your text, **Back shortly** by default.                                      |
| 9   | Clear         | Nothing. OBS shows only its own sources.                                                             |
|     | Ceremony      | The awards ceremony. Offered only in a contest that has one.                                         |
|     | Slates        | Opens the **Slates** tab, to pick a full screen card you designed.                                   |

Every scene but the hold card, Clear and a slate carries a bar along the bottom with the
contest clock. Add a **Notice on the bar** to put a line of text there. The
console offers a few ready lines, such as **One hour to go**.

A team card or first solve that has nothing to show keeps the board up. A team
that is not on the public board, or a problem nobody has solved there yet, never
reaches the stream.

## Finding a team

The area under the monitors shows the standings, the feed wall, or both. Search
either by team, school, member or seat.

- **Standings**: the board as the stream shows it. Click a team to put its card
  in Preview, or a problem's letter for its stats. While you build a split, a
  click adds the team or removes it.
- **Feed wall**: the teams' live feeds in a grid, which you can narrow to the top
  teams, one school or the teams suggested now. Click a picture to put that team
  in Preview, then **Take** on the picture.
- **Side by side**: the standings and the wall next to each other. A wide window
  opens this way.

## Slates

The **Slates** tab lists the cards made for the contest, such as a welcome or a
sponsor page. Click one to put it in Preview, then take it. To draw or change
one, choose **Slates** at the top of the console.

## Keys

The console works from the keyboard. Keys do nothing while you type in a field
or have a menu open. **Enter** or **Esc** leaves a field, and the keys work
again.

| Key                | Does                                             |
| ------------------ | ------------------------------------------------ |
| Space              | Take. Holding it down takes once.                |
| U                  | Undo.                                            |
| H                  | Hold frame, or release it.                       |
| R                  | Put the offered replay in Preview.               |
| 1 to 5             | Put that suggestion's shot in Preview.           |
| /                  | Search for a team on the board or the team card. |
| Shift+1 to Shift+9 | Pick a scene, in the order of the table above.   |
| Esc                | Turn Auto off.                                   |

## Suggestions

**Suggestions** lists up to five shots worth taking right now, most newsworthy
first. They come from the suggestions engine, which reads the public board and
the runs, and works beside the relay or on its own (see
[Setting up a broadcast](./setup.md)). Each one says why in a plain sentence:

- A team solves a problem first, or takes the lead. Either stays news for ten
  minutes.
- A team in the top ten passes or draws level with the team above it, or climbs
  into the top ten.
- The board freezes in five minutes or less.
- In the freeze, a team at the top, or one level with the team above it, waits
  for a run that could change the order.
- A team keeps trying a problem after five rejected runs.
- Any solve in the last three minutes. A top-ten team's solve is among the
  biggest stories, and says how many rejected runs came first when there were
  four or more.
- A team that sent a run in the last three minutes is at work on a problem,
  whatever its result.

Click a suggestion, or press its number, to put its shot in Preview, then take
it with Space. The biggest stories, such as a first solve, a new leader or a
move into the top three, read a little bolder. When results are held and a
team's feed would play its webcam alone, the suggestion says so. Disqualified
teams are never suggested.

Once a suggestion's shot goes on air, whether you took it or **Auto** did, the
suggestion leaves the list and the next one moves up.

When the engine is not set up, the list says so and links to setup. When it
stops answering, the list says how long ago it last did, and **Auto** stops
following it until it is back.

## Auto

**Auto** cuts from the suggestions for you. Any console turns it on or off, and
**Esc** turns it off. It runs on the server as the suggestions arrive, so it
keeps going with every console closed.

| Story                                                                                       | When Auto puts it on air                                                                            |
| ------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| The biggest: a first solve, a new leader, a move into the top three, a top-ten team's solve | Within 3 s, over the standings or another story. Over another of the biggest, after it has run 8 s. |
| Other stories                                                                               | Once the standings, or a minor story's shot, have been on air 12 s. Never over another story.       |
| Minor stories: a team at work, a solve outside the top ten                                  | Once the standings have been on air 30 s, the team shown longest ago first.                         |

Auto goes back to the standings after a minute on a story, or 30 seconds on a
minor one. With nothing to show, it turns a page of the standings each minute, unless you
centred them on a team.
It shows a team again only 90 seconds later for one of the biggest stories, and
4 minutes later for any other.

- **A move by hand** keeps Auto quiet for 20 seconds. After that, Auto may move
  on from **Board**, **Team card** or **First solve**, whoever put it on air.
- **Pin this shot**, beside the switch, keeps the shot on air until you choose
  **Unpin** or put another shot on air yourself. A replay over it returns to it,
  still pinned.
- Auto never leaves any other scene, such as **Hold card**, **Paused**, a slate
  or the ceremony, and never moves while the frame is held.
- While Auto waits for one of these, the switch says which.
- When the suggestions stop, the switch says **Waiting for suggestions** and
  Auto makes no move. After a minute without them, Auto turns itself off and
  every console says so.

## Replays

With **Replays only** or **Full** recording, the console offers a replay of the
last big story that went on air, by Auto or by hand, for two minutes after its
verdict. **Replay** appears beside Auto with the story; press it or **R** to put
it in Preview, then Take. The replay plays the team's webcam from 3 s before the
verdict to 7 s after, under a **REPLAY** mark, with the moment and its contest
time beneath, then the shot it replaced comes back by itself.

- It may be taken before the clip's end is recorded: the button counts down
  (**Ready in 5 s**), and the stream shows the team photo until it plays.
- When nothing can be replayed, the row says why: no story on air yet, the last
  one is over 2 minutes old, results were hidden, webcams are not recorded, the
  webcam dropped, or the team's machine did not have the clip.
- A story is offered only when the team's webcam was up through the clip, and
  never for a verdict given while results were hidden.
- If the clip cannot play (the webcam dropped inside it), the stream keeps the
  team photo and goes back at once. The log says **Replay could not play**.
- Venue screens following the program show the team photo and the mark, never
  the clip.

## Overlay health

**Overlays** lists every overlay page that has reported to Broccoli, and the
status strip along the top counts them. **Other pages** below lists the MC
tablets, OBS docks and venue screens, which the strip does not count.

| Status         | Means                                                             |
| -------------- | ----------------------------------------------------------------- |
| Live           | Reporting, up to date and showing Program.                        |
| Not on Program | Live, but still showing something else five seconds after a take. |
| Behind         | Its data is more than two seconds older than the server's.        |
| Silent         | No report for ten seconds. It still shows its last frame.         |

A silent overlay usually means its OBS machine lost the network or the browser
source was hidden. Refresh the source in OBS. If the page was closed for good,
choose **Forget** on its row; a page that reports again comes back.

## Log

**Log** lists every move, newest first, with the team or problem it showed, who
made it and when. Edits to Preview are left out until you turn on **Show Preview
edits**.
