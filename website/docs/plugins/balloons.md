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

Runners need the `contest:assist` permission. It lets them find every open
contest in the contest list, open its overview, and work its balloon and print
queues under **Staff** in the contest sidebar. They cannot change the contest,
read its problems or submissions, or ask questions in it.
Admins have it already. For volunteers, open **Users** and give each runner's
account the built-in `runner` role, which holds `contest:assist` and nothing
more. Whoever sets balloons up needs `contest:manage` as well. The built-in
`judge` role has both. Permissions are not per contest, so a judge can manage
every contest on the server.

### Turn on balloons

Open the contest, then **Balloons** in the contest sidebar, then the **Setup**
tab. Switch on **Use balloons** and save. Until you do, runners do not see the
page.

**Hold balloons in the last** keeps balloons for late solves back until the
contest ends. Set it to the length of your scoreboard freeze, so nobody reads
the frozen standings off the balloons going round the room. Held balloons move
into the queue by themselves when the contest ends for everyone. Until you
save a value it holds the last 60 minutes, the same as the ICPC scoreboard
freeze's default, and none on a contest shorter than two hours, where the
freeze is off by default too. Set it to 0 to send every balloon out straight
away. A pause moves the held window and the
end along with it, and a contestant who starts late has both later, by their
own clock.

If you extend the contest before the hold opens, the hold moves with the end.
Once it has opened it stays open from the same moment: extending the contest or
entering a shorter hold does not release the balloons it is holding. Only
setting it to 0 does.

If you enter the wrong number while the contest is running, such as 300 for 30,
and it opens the hold early, save 0 first and then the right number. The hold
then opens where the right number says. Saving 0 releases every held balloon
until you save again, so do one right after the other.

### Give every problem a color

Under **Colors**, tap each problem's dot and pick its color. Palette colors are
named in each runner's own language, so a runner reads Red or 红色 instead of a
color code. For a color the palette does not have, pick **Other color** and
give it a short name. **Fill missing colors** gives every problem without one a
color no other problem uses. The palette has 15 colors, so on a longer contest
you pick the rest by hand. Saving changes only the problems you edited, so two
people can set colors at the same time.

Copying a contest does not copy its balloon colors. Set them again in the copy.

If two problems share a color, the page says so, because runners would then
tell those balloons apart by the problem letter alone. **Print color sheet**
gives you a one page list of problems and colors to tape up at the balloon desk.

### Seat the contestants

Runners find a team by its seat, so every row leads with it. The **Seats** box
in Setup shows how many contestants have a seat, and names a few who have no
seat or have a seat but no room.
**Set seats** opens the participants, where you set them one by one or all at
once from the venue's seat plan, as
[Accounts and sign-up](../running-contests/accounts.md#seating-contestants)
explains. A team with no seat still gets its balloons, and its row shows
**No seat**. A team with no room shows up in every room, marked **No room**, so
that somebody takes its balloons.

## Run balloons

Open the contest from the contest list, then **Balloons** under **Staff** in the
contest sidebar. The list shows runners every open contest, including private
ones they are not registered in. The number next to **Balloons** is how many
balloons are waiting. If you cover one room, pick it at the top right. The page
remembers your choice, and tells you if that room is no longer in the seat plan.

### Take balloons from the queue

The **Queue** tab lists one row per team, the team that has waited longest
first. When many balloons arrive at once, such as when the hold ends, switch to
**By seat** to work through the room in walking order. Each row shows the seat
in large type with the room under it, the team, the balloons it is owed, and how long it has waited, in amber after 5 minutes and red after 10.
Small dots after a check mark are the balloons the team already has, so you
can check you are bringing the right ones.

Tick every team you can carry in one trip, then tap **Take** in the bar at the
bottom. The balloons become yours and the page opens **Mine**. If another
runner took one a moment before you, the page tells you who.

Lists longer than a page have a search box. Type a seat, a room, a team name, a
username or a problem letter. A page holds 20 rows, with the pager under the
list.

### Fetch and deliver

**Mine** lists what you carry, room by room and seat by seat, in the order you
walk them. **Pick up** at the top names each color and counts how many to
collect, so you make one trip to the desk.

At the team's desk, tap the green check (**Delivered**). If you tapped it by
mistake, tap **Undo** on the message that appears. If you cannot deliver a
balloon, tap the arrow (**Give back**) and it returns to the queue. **Undo** on
the message takes it again.

### First solves

When a team is the first to solve a problem, its row has a gold edge and a
star on that balloon. The star waits while another team's earlier submission to
the problem is still being judged, since that one may turn out to be first. Tell the desk, since many contests mark first solves
with a special balloon or an announcement.

### Balloons on hold

During the hold window, a line above the queue says how many balloons are on
hold. They are not listed and cannot be taken yet; they join the queue when
the contest ends. A balloon a runner already took before the window grew can
still be delivered.

### Balloons to fetch back

Sometimes a solve no longer counts: a judge rejudged the problem, the team was
disqualified, or the team or the problem was removed from the contest. If a runner already took or delivered
that balloon, a **Fetch back** tab appears with a red count, listing each
balloon in every room, why it comes back and where it is: delivered, so take it
from the team, or not delivered, so the runner who took it still has it. A team
that was removed is shown at the seat its balloon went to. Collect it, then tap **Fetched back**. A runner carrying such a balloon sees
a red notice at the top of **Mine**: do not deliver it, bring it back to the
desk. A balloon nobody had taken yet leaves the queue by itself.

## At the balloon desk

The **Desk** tab is for the volunteer at the desk. Switch between **Out** and
**Delivered** at the top, and search by seat, room, team, problem or runner.

**Out** lists every balloon a runner is carrying, the longest out first, with
the runner and the minutes out. A balloon out for 10 minutes or more is
highlighted so you can check on the runner. For any balloon you can **Put back
in queue**, when the runner is not coming back with it, or **Mark delivered**,
when the team already has it and the runner forgot to tap Delivered. It is still
recorded as that runner's delivery.

**Delivered** lists every delivery, newest first, with who delivered it and
when. Use **Undo** there to correct a wrong tap. The balloon goes back to the
runner who delivered it, so the page asks first when that was not you.

## Questions volunteers ask

**A team solved a problem but no balloon showed up.** The balloon appears within
a few seconds of the accepted verdict. If it does not, check that the team is a
participant of the contest, and whether the solve came during the hold, in which
case it is counted on hold above the queue. Only a final verdict earns a
balloon, so a submission still being judged shows nothing yet.

**Do runners see the scoreboard?** No. The Balloons page shows only the balloons
owed, and during the hold window the late ones stay back with the rest of the
frozen results.

**Two runners tapped Take at the same time.** Only one of them gets the
balloon. The other sees who took it.
