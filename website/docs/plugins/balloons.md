---
title: Balloons
sidebar_label: Balloons
sidebar_position: 2
---

# Balloons

At an onsite contest a team gets a balloon in the problem's color each time it
solves a problem. The Balloons page is where volunteers see which balloons are
waiting, take them to the right desk, and mark them delivered, from a phone
while walking the room.

This page is for the people who run balloons on the day. The balloon desk
volunteer sets things up once before the contest, and runners only need the
[Run balloons](#run-balloons) section.

## Before the contest

### Give runners access

Runners need the `contest:assist` permission. It lets them work the balloon
queue and nothing else, so they cannot change the contest or read submissions.
Admins have it already. For volunteers, open **Users**, then **Roles &
Permissions**, create a role such as `runner` with `contest:assist`, and give it
to each runner's account.

### Turn on balloons

Open the contest, then **Balloons** in the contest sidebar, then the **Setup**
tab. Switch on **Use balloons**. Until you do, runners do not see the page.

**Hold balloons in the last** keeps balloons for late solves back until the
contest ends. Set it to the length of your scoreboard freeze, so nobody reads
the frozen standings off the balloons going round the room. Held balloons show
on the queue as **On hold** and move into the queue by themselves when the
contest ends. Leave it at 0 to send every balloon out straight away.

### Give every problem a color

Under **Balloon colors**, pick each problem's color from the palette. Palette
colors are named in each runner's own language, so a runner reads Red or 红色
instead of a color code. For a color the palette does not have, pick **Other
color** and give it a short name.

If two problems share a color, the page warns you, because runners would then
tell those balloons apart by the problem letter alone. **Print color sheet**
gives you a one page list of problems and colors to tape up at the balloon desk.

### Seat the contestants

Runners find a team by its seat, so every card leads with it. The **Seats**
part of Setup shows how many contestants have a seat. Use **Open
participants** to set them, one by one or all at once from the venue's seat
plan, as [Accounts and sign-up](../running-contests/accounts.md#seating-contestants)
explains. A team with no seat still gets its balloons, and its card shows the
team name instead.

## Run balloons

Open **Balloons** in the contest sidebar. The number next to it is how many
balloons are waiting.

### Take balloons from the queue

The **Queue** tab shows one card per team, the team that has waited longest
first. A card shows the seat in large type, the room, the team, the balloons it
is owed and how long it has waited. The wait turns amber after 5 minutes and red
after 10. **Already has** lists the balloons the team was given before, so you
can check you are bringing the right ones.

If you cover one room, pick it under **Room**. The page remembers your choice.

When many teams are waiting, a search box appears above the cards. Type a
seat, a team name or a username to find one team. Each list shows 12 cards at
a time, and **Show more** brings up the next ones.

Tap **Take** on a card. The card moves to your **Mine** tab and no other runner
can take it. If someone took it a moment before you, the page tells you who.

### Fetch and deliver

**Mine** lists what you carry, sorted room by room and seat by seat in the order
you walk them. At the top, **Pick up at the desk** counts how many balloons of
each color to collect, so you make one trip to the desk.

At the team's desk, tap **Delivered**. If you tapped it by mistake, tap **Undo**
on the message that appears. If you cannot deliver a balloon, tap **Give back**
and it returns to the queue for someone else.

### First solves

When a team is the first to solve a problem, its card has a gold border and a
star, with the line **First to solve**. Tell the desk, since many contests mark
first solves with a special balloon or an announcement.

### Balloons to fetch back

Sometimes a judge rejudges a problem and a solve no longer counts. If a runner
already took or delivered that balloon, it appears under **Balloons to fetch
back** with the name of whoever last had it. Collect it from the team, then tap
**Fetched back**. A balloon nobody had taken yet leaves the queue by itself.

## At the balloon desk

The **Desk** tab is for the volunteer at the desk.

**Out with runners** lists every runner carrying balloons and for how long. A
runner out for 10 minutes or more is highlighted so you can check on them. For
any balloon you can **Put back in the queue**, when the runner is not coming
back with it, or **Mark delivered**, when the team already has it and the runner
forgot to tap Delivered.

**Delivered** lists recent deliveries with who delivered them and when. Use
**Undo** there to correct a wrong tap.

## Questions volunteers ask

**A team solved a problem but no balloon showed up.** The balloon appears within
a few seconds of the accepted verdict. If it does not, check that the team is a
participant of the contest, and whether the solve came during the hold, in which
case it is under **On hold**.

**Do runners see the scoreboard?** No. The Balloons page shows only the balloons
owed, and during the hold window the late ones stay back with the rest of the
frozen results.

**Two runners tapped Take at the same time.** Only one of them gets the card.
The other sees who took it.
