---
title: ICPC format
sidebar_label: ICPC
sidebar_position: 1
---

# ICPC format

This format ranks teams by problems solved and breaks ties by time penalty.
Every test is judged all or nothing.

## Settings

All five settings below are set per contest. The defaults follow the ICPC
rules, with a public live board, the last hour frozen, 20 minutes per
rejected attempt and compile errors free.

:::note[Settings a contest never saved]

Upgrading changes contests that never saved these settings. They get a public
live board with the last hour frozen. To keep a private board or no freeze,
save `public_standings` or `freeze_minutes` on the contest. The default freeze
applies only when it is at most half the contest; a saved one applies as set.

:::

| Key                   | Default | Meaning                                                              |
| ---------------------- | ------- | --------------------------------------------------------------------- |
| `penalty_minutes`      | 20      | minutes added per rejected attempt made before the accepted one       |
| `count_compile_error`  | false   | whether a compile error counts as a rejected attempt                  |
| `show_test_details`    | false   | whether contestants see each test's verdict and time during the contest; off, a team sees only its overall result until the end |
| `public_standings`     | true    | whether contestants see every team's rows during the contest, instead of only their own row until it ends |
| `freeze_minutes`       | 60      | minutes before the end when the standings stop updating publicly; 0 turns the freeze off |

These settings decide the public ranking too, when the contest's results are
public (see [Setting up a contest](../contest-setup.md)). A spectator sees what
a contestant sees of other teams, so with `public_standings` off the public
ranking shows no rows until the contest ends, and it freezes with the board.

## How submissions are judged

A submission is Accepted only when every test passes. Judging stops at the
first failing test, so a submission that fails an early test never runs the
tests after it.

A problem with no tests is a System Error, not a free solve, so a
misconfigured problem cannot hand every team an accidental solve.

## How the standings rank

A problem counts as solved once a submission earns an Accepted verdict. Its
penalty in minutes is `floor(solve_time_ms / 60000) + attempts_before_solve * penalty_minutes`, and it is zero for an unsolved problem.

Teams rank by problems solved, high to low, then by penalty, low to high.
Teams still tied rank by the time of their last accepted submission, earlier
first, then by the time of the one before it, and so on, as the ICPC World
Finals rules and DOMjudge do. Solve times compare in whole minutes from the
contest start, as the board shows them. Teams tied on all of these share a
rank, the next rank skips past them, and the board lists them by username.

Only a rejected attempt costs penalty. That means a wrong answer, a time or
memory limit, a runtime error or a custom rejection verdict. A compile error costs
penalty only with `count_compile_error` on. A system error, a skipped or
cancelled run and every submission after the first accepted one cost
nothing. A rejudge changes the board once its new judgement is final. Until
then the board keeps the earlier result.

The team that solves a problem first has a solid green cell on the board. The
highlight waits while another team's earlier submission on that problem is
still being judged, since that one may turn out to be the first solve, as in
DOMjudge. On a frozen board only solves before the freeze count for it, until
the board is revealed. A submission still being judged is no attempt yet. It
counts once it has a verdict.

A contestant who sees only their own row, with `public_standings` off, sees
no rank on it, since one row cannot be placed among the others.

## Reading the board

The row under the problem letters, **Accepted / Attempted**, counts for each
problem the teams that solved it and the teams that tried it. It counts the
whole board whatever page you are on, and on a frozen board a try after the
freeze counts as a try and never as a solve. A contestant who sees only their
own row sees no counts.

Each team's school stands beside its name, and the search box finds a team by
its name, username or school. A problem's letter links to the problem for
anyone in the contest.

Click a team's name to see its school, members, rank, solved problems and
penalty.
Organizers, and anyone on the public ranklist, can also click a cell to list
that team's tries on the problem, each with its minute and verdict. On a
frozen board, tries since the freeze stay pending until the reveal.

## Freezing the standings

With `freeze_minutes` set, the standings a contestant sees stop updating that
many minutes before the contest ends. The contest page says how long the freeze
is, and a frozen board says since when. A submission made during that window
shows as pending rather than its real verdict, until the board is revealed.
The pending count covers every such submission, whatever its result. A
compile error counts even while `count_compile_error` is off, as in DOMjudge,
so the frozen board never tells one result from another. Whether it cost a try
shows at the reveal. A submission still being judged also shows as pending,
whenever it was made.
In the submission list another team's frozen submission shows only when it
was submitted. It reads as running, with no verdict or compile result, and a
list filtered or sorted by status leaves it out. A team always sees the
verdicts of its own submissions in its submission list, and organizers always
see the real board, frozen or not. On the frozen board a team's own row is
frozen like every other, as on DOMjudge's team scoreboard. Its submissions
inside the window show as pending, and its solved count, penalty and rank all
come from the submissions made before the freeze, so a row never shows a solve
its rank does not count.

While contestants read a frozen board, an organizer's standings page says
since when, and its export button reads **Export live CSV**. That board and
its export hold the live results, so do not project or publish them before
the reveal.

Freezing matters whatever `public_standings` says. With public standings off,
a contestant sees only their own row while the contest runs, but once it ends
every contestant sees the whole board, and that board stays frozen until it is
revealed.

:::note[Reveal after the freeze]

Once the contest has ended, an organizer can reveal the board from the
standings page; before the end the server refuses with 409. Revealing plays
every frozen submission back to its real verdict. A reveal covers the freeze
window that was in effect when it was made. If you later change the contest's
start or end time or `freeze_minutes`, the board freezes again until you reveal
it once more.

:::

## Presenting the results

At an awards ceremony you can reveal the frozen board team by team instead of
all at once. Open **Present results**, from the contest's admin actions or
beside the reveal button on the standings page, once the contest has ended.
The page previews the final standings, which only organizers see, so you can
check them before the ceremony. Set the number of gold, silver and bronze
medals and the place to start revealing live; the preview shows both.

With a projector, choose **Open audience screen**. It opens a window that
shows only the board. Drag it to the projector and press **F** for full
screen. Your own tab becomes the presenter view, with a copy of what the
audience sees, the controls, and the next few results in words, so you know
what is coming before the room does. Without a second screen, choose
**Present on this screen**. The board fills the screen and the controls hide
while the mouse rests.

Each press opens one pending result, starting from the team in last place.
The cell is highlighted, the next press shows its verdict, and a team that
solves it climbs to its new place. Once a team has nothing left pending its
place is final, and medal winners, the champion and (if you choose) every
team that solved a problem first get a card of their own to announce. A
presentation clicker works, as do the arrow keys and the space bar. Press
**?** for every shortcut, including auto-play, jumping to a team and blacking
out the screen. The presentation remembers where it was, so a reload resumes
it.

To show the reveal on the broadcast overlays too, turn on **Show on the stream**
before you start, or choose **Go on air** in the presenter view. Every press then
moves the stream as well. The medal counts are locked while it is on the stream.
If your computer fails, open the page on another one and choose **Take over**: it
goes on from what the stream shows, with the same medals.

A late verdict, a rejudge or a disqualification never changes a board you are
already presenting. The presenter view tells you the results changed. To reveal
the new ones, choose **Exit**, then **Start over**, and jump to the team you were
at.

Presenting reveals nothing to contestants. Their board stays frozen until you
choose **Reveal final board** at the end, which is the same reveal as on
the standings page.
