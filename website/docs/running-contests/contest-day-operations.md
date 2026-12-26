---
title: Contest-day operations
sidebar_label: Contest-day operations
sidebar_position: 5
---

# Contest-day operations

On contest day, keep **Admin → Operations** open. It answers three questions
in order. Does anything need you? What do contestants feel right now? Who ran
into what? It refreshes every 5 seconds.

You need the system view permission to open it. Placing a judging hold needs
the rejudge permission, and seeing who each system error hit needs permission
to view all submissions.

## Does anything need you

The top of the page is either **All clear** or a list of what needs
attention, the critical ones first. Each entry says what is wrong, what it
means, and has a button that takes you where you act on it. The server
decides the alerts, so every admin sees the same list.

| Alert | What it means |
| --- | --- |
| Verdicts take up to … | 95% of contestants got a verdict within this time over the last 5 minutes. Warning at 1 minute, critical at 3. |
| A submission has waited … | The oldest submission still waiting. Warning at 2 minutes, critical at 5. |
| Judging is falling behind | More arrives each minute than is judged: the queue grew for 5 minutes. |
| Workers went offline | A worker seen in the last 12 hours stopped sending heartbeats. |
| No worker is connected / No worker takes work | Nothing can be judged. Submissions wait; none fail. |
| System errors | System errors in the last 15 minutes; critical at 10. |
| Contestants could not reach the server | Browsers that lost the server in the last 3 minutes, when well above the contest's usual rate. A browser reports it once it is connected again. |
| Submissions waiting on an unavailable plugin | They need a plugin that is disabled or not installed, and are judged once it is available. |
| Unresolved dead letters | Work that failed every retry. Retry it once the cause is fixed. |
| Workers on a different version | They take no work until they run this release. |
| Can't reach the message queue | The server lost Redis, so nothing is sent to the workers. |
| Servers not ready / Servers have different plugins | A server gets no traffic, or lacks a plugin another one has. |
| Broadcast alerts | A source on air went silent, falls behind or isn't streaming. |
| Technical problem reports are waiting | Contestants reported a problem themselves. |
| Questions waiting for an answer | Contestants' Q&A questions no judge has answered yet, in every active contest, with how long the oldest has waited. Critical at 15 minutes. |

The alert count also shows in the sidebar next to **Operations** and in the
browser tab's title, on every page of the app.

### Being told about a new alert

Open **Alerts** at the top of the page to have this browser play a tone, show
a desktop notification, or both, when a new alert appears. The choice is kept
per browser, so the laptop on the operations desk can beep while your phone
stays quiet. It works on any page of the app while the app is open.

An alert counts as new when it appears, when it turns critical, and when
something new arrives behind it. Another question while questions already
wait, another technical report, or another worker going offline. A stream of
dead letters counts once, until 10 minutes pass without one.

Judges, who don't see the Operations page, get the same alerts for the
questions waiting. The **Alerts** menu is also at the top of a contest's Q&A
desk, and the count shows in the tab title on every page.

### Posting alerts to a WeCom group

System admins can have the server post new alerts to WeCom (企业微信) group
bots, so the people running a venue hear of them on their phones with no
Broccoli page open. In WeCom, add a group bot to the group and copy its
webhook address. Then open **Group bots** at the top of the Operations page,
add the bot, and choose what it takes:

- **System alerts** for the operators' group, about workers, judging, servers and
  what contestants' browsers ran into or reported.
- **Q&A** for the judges' and setters' group, with the questions waiting.

A group can take both. Each bot's messages are in the language you choose for
it. Use **Test** to check that the server can reach WeCom. The server posts
from its own network, so on a lab network with no internet access nothing
reaches the group, while the alerts in the app work as before.

Each message shows what arrived. That is every new question or follow-up with the
contestant, the problem and the first 150 characters of what they wrote, and
every new technical report with its text, up to five of each, the rest
counted. A question links straight to it on the Q&A desk, and reports link to
the **Contestant issues** tab. Because the group sees what contestants wrote,
keep it to staff. The links use the address you reached Broccoli at when you
added the bot, last changed it or tested it, or `server.public_base_url` when
that is set.

Desktop notifications need the site to be served over HTTPS. On a contest
network served over plain HTTP, use the tone; the tab title still shows the
count.

## What waits in one contest

Operations covers the whole platform. For one contest, open its **Overview**,
which also works for organizers and runners who can't open Operations.

**Needs attention** has one line for each thing that waits, and each line
opens the place that handles it:

- Questions waiting for an answer, with the longest wait. It turns red at 15
  minutes. Only organizers see it, and a judge assigned to some problems sees
  the questions they answer.
- Contestants who haven't signed in, from an hour before the start until the
  end. Open it for their rooms and seats. A contestant who signed out counts
  as not signed in, and a disqualified one isn't counted.
- What plugins add, such as balloons waiting, a stalled printer, print jobs no
  working printer takes, prints that failed, similar code nobody has reviewed,
  or, once an ICPC contest has ended with a frozen board, final results not
  released yet.

A line goes away once nothing waits behind it. The problem list below it shows
organizers how many contestants tried and solved each problem so far. A solved
count of 0 turns amber once five have tried, because the problem's tests or
statement may be wrong. The **Contest report** has the full breakdown.

## Jump to a team, seat or page

**Ctrl+K** (**⌘K** on a Mac), or **Search** at the top of the sidebar, finds
things by name from any page. Press Enter to open the first match.

| Type | It finds |
| --- | --- |
| `A7`, `lab1a7` or `Lab 1 A07` | Who sits there; Enter opens their submissions |
| A team, a member, a school or a machine | The contestants, each with their seat |
| `B`, or part of a title | The contest's problem |
| `qualifier b` | Problem B of another contest |
| Words of a question or announcement | That thread in Q&A |
| `#1234` | Submission 1234 |
| `freeze`, `seat plan`, `copy` | A contest setting or action |
| Part of a page's name | Any page your sidebar lists, those of plugins too |

Chinese names are found by pinyin, whole or by initials: `qinghua`, `qhdx` and
`qhuadx` all find 清华大学. When nothing matches as typed, the closest names
are listed, so `bianry` finds Binary Beans. A number is never guessed at:
`team23` does not find team21.

Contestants, questions, settings and actions are those of the contest you are
in. Everything is listed only as far as your permissions reach.

## What contestants feel

Six tiles give the figures contestants feel. They show how long verdicts take, how many
submissions wait, how many are judged per minute, how many workers take work,
system errors, and how many contestants ran into trouble. A tile turns amber
or red when an alert concerns it. Under them, **The last hour** charts
submissions against verdicts per minute, and the verdict wait per minute
against the warning line.

## Who ran into what

The tabs at the bottom are where you look someone up.

- **Queue** lists each submission and "Run" waiting to be judged, the longest
  waiting first, and says why one is not judged yet, such as a hold that covers it,
  a plugin it needs being unavailable, or a retry it is scheduled for. **Judging**
  lists what is being judged, the longest running first, with the server
  running it. A row that has waited or run far longer than the rest is the
  one stuck. Search by submission number, contestant or problem.
- **Contestant issues** lists what contestants' browsers ran into, such as a page
  that crashed, a request the server failed, a stretch without the server, an
  outdated copy of the app, and reports contestants sent themselves. Search
  by name when a proctor tells you who raised a hand. You see what happened
  on their machine, the page they were on, their browser and address, their
  latest submission, and what went wrong shortly before, without walking to
  the classroom first. Many contestants at once usually means the network or
  the server; one usually means their own machine. Mark an issue handled once
  you have dealt with it.
- **System errors** lists every system error in the window, with who it hit, the
  problem, the error code and message, and whether the contestant sees it or
  it is still being retried. The codes on top show at a glance whether one
  cause hits everyone, for example one problem's broken checker.
- **Workers** lists the workers gone offline first, then any that run another
  release, then the live ones. Forget a machine you took out on purpose.
- **Logs** shows the latest lines a server or a worker logged, what
  `docker compose logs` shows on that machine, without signing in to it. Pick
  the machine (or open **Logs** on a worker's row), then narrow by level or
  text; it follows new lines until you pause it. Each machine keeps only its
  latest 2,000 lines in memory and is asked only while you read, so this is
  for what just happened; a machine that is down does not answer, and its
  history is on the machine itself. Only system administrators read logs.
- **Infrastructure** shows the message queues and each server's readiness.

### Contestants reporting a problem

Every signed-in user can open **Report a technical problem** from their
account menu. The report reaches this page at once with the page they were
on, their browser and their recent errors attached. Questions about a
problem's statement belong in the contest's Q&A, and the dialog says so.

## Holding judging

When a problem's tests turn out wrong, or the workers misbehave, hold
judging instead of letting wrong verdicts out. Choose **Hold judging**, then
either all judging or one problem, found by its title or ID (pick a contest
first to search only its problems), and give a reason. While a contest is
running, **Hold judging** on its overview page opens the same dialog on that
contest's problems, so a judge without access to this page can hold judging
too.

While a hold lasts, submissions are still accepted and wait in the queue.
Nothing is lost, and anything already being judged finishes. Everyone
who may release the hold sees it, its reason, who placed it and how many
submissions wait, at the top of every admin page, so nobody forgets it. **Release** judges the
waiting submissions in the order they arrived.

Contestants see their submissions as waiting. To tell them why, post an
announcement.

## Pinning an announcement

An announcement that holds for the whole contest, such as an FAQ or a rule
contestants keep asking about, can stay on top. Open it on the Q&A desk under
**Announcements** and choose **Pin**. Every contestant then sees it first in
Q&A, marked **Pinned**, and a pinned announcement for the contest in general
also leads the clarifications panel on every problem's statement. The most
recently pinned comes first. **Unpin** puts it back in date order.
