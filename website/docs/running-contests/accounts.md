---
title: Accounts and sign-up
sidebar_label: Accounts and sign-up
sidebar_position: 2
---

# Accounts and sign-up

Contestants need an account before they can sign in. Admins create accounts
by default; self-registration is opened only when a contest wants it.

## Creating accounts

An admin with the user manage permission creates accounts on the **Users**
page, one at a time or as a bulk import of up to 10,000 from a CSV or JSON
roster. For a contest's teams, [importing them in the contest](#importing-teams-into-a-contest)
creates the accounts too. Each batch of a bulk import is all or nothing. When any username in it
is already taken, none of the batch is created and the error lists every taken
username.

A username names one account whatever its case. `Alice` and `alice` are the
same account, so the second cannot be created, and either spelling signs in.
The account keeps the case it was created with for display.

After an import, **Download credentials** saves the new accounts as a CSV file
with the columns `username`, `display_name` and `password`, the same columns
the import reads, so it opens in a spreadsheet for a mail merge or a printout.
The file starts with a byte-order mark, so names in any script survive, and a
display name a spreadsheet would run as a formula is kept as text. Passwords
are written exactly as they are; generated ones start with a letter or a
digit.

A large import is sent in batches of 500. The dialog reports success only
when every batch created its accounts. Otherwise it shows the credentials of
the batches that did, and lists the others by their place in the roster. A
batch the server refused created nothing, a batch whose answer was lost (a
dropped connection or a timeout) may have created its accounts, and a batch
after one of those was not sent. **Retry the users not created** sends exactly
those batches again. If a retry answers that a username is already taken, the
batch was created after all, but its passwords were never shown. Reset those
accounts' passwords in the user list before handing out credentials.

## Importing teams into a contest

One sheet sets a contest's teams up. Open the contest's **Manage
Participants** dialog, choose **Import teams**, and drop in a CSV with a row
per team. Only `username` is required.

```text
username,display_name,password,room,seat,hostname
team001,Team One,,Hall A,A01,hall-a-01
team002,Team Two,,Hall A,A02,hall-a-02
```

| Column         | What the import does with it                                              |
| -------------- | ------------------------------------------------------------------------- |
| `username`     | Creates the account when none has this username, then enrols it.          |
| `display_name` | Names the account, the name scoreboards show. Blank keeps the name it has. |
| `password`     | The password of a new account. Blank generates one. An account that exists keeps its own. |
| `room`, `seat` | Where the team sits. See [Seating contestants](#seating-contestants).     |
| `hostname`     | The hostname of the team's machine.                                       |

The [team details](#team-details) columns are read too. A blank cell clears
what it names, and a column the sheet leaves out keeps what each team has.
Columns the import does not know, such as a coach or an email, are skipped
and named in the preview. A JSON array of usernames or of objects with the
same keys works as well.

A block copied from Excel or WPS can be pasted as it is, and a file separated
by semicolons or tabs reads like one with commas. Headers may also be in
Chinese or in a venue's own words:

| Column         | Also read as                                    |
| -------------- | ----------------------------------------------- |
| `username`     | `用户名`, `账号`, `帐号`                        |
| `display_name` | `队名`, `队伍名称`, and `team`, `team_name`, `name`, `队伍`, `名称` or `姓名` when it is the only name column |
| `password`     | `密码`                                          |
| `room`         | `教室`, `赛场`, `机房`, `考场`, `房间`          |
| `seat`         | `座位`, `座位号`                                |
| `hostname`     | `主机名`, `机器`, `机器名`                      |
| `members`      | `队员`, `成员`                                  |
| `organization` | `school`, `学校`, `单位`                        |
| `short_name`   | `简称`                                          |

A sheet with no header row is read as `username`, `display_name` and
`password`, in that order. Any other sheet without a username header is
refused, so a room never becomes a password.

Nothing changes until you confirm the preview. It counts the accounts it will
create and enrol, lists every team with what happens to it and where it will
sit, says what blank cells would clear for teams already in the contest, and
has a **Seat chart** tab that draws each room as the sheet leaves it.
Rows it cannot import, such as an invalid username, a repeated one or a row
with more cells than the header, are listed under **Skipped** and the other
rows still go in.

After the import, **Download credentials** saves the sign-ins of the accounts
it created, each with its room and seat, ready to print and put on desks.
Passwords are shown only then, so the dialog asks before it closes without
the download. Importing the same sheet again is safe. Teams already enrolled
stay enrolled and only what the sheet changes is changed.

The **Users** page reads the same sheet when you only want the accounts. It
takes `username`, `display_name` and `password` and names the columns it
leaves out.

## Seating contestants

At an onsite contest, give each contestant a room and a seat so balloon runners
and printouts go straight to their desk. Only people who manage the contest see
seats; contestants do not.

Seats come from the `room` and `seat` columns of the team sheet. A sheet of
only `username`, `room` and `seat` moves teams without touching anything
else. To fix a single seat, click it in the **Seat** column of the
participant list. The same editor holds the team's machine hostname, and warns
when another team already has that seat or machine. With
more than one room, the list's room filter shows one room's teams, or those
with no room yet.

The **Seating** view draws each room from its seat labels. A label is read as
a row and a number, so `A12` is seat 12 of row A, `3-14` is seat 14 of row 3,
and plain numbers make one row. Name seats that way and the chart matches the
room. The view also warns about what would send a runner to the wrong desk.

- Two teams on one seat, however it is written. `A1`, `a01` and `A-1` are the
  same seat.
- One hostname given to two teams.
- A room spelled two ways, such as `Hall A` and `hall a`, which everything
  else treats as two rooms.

Type in **Find a team or seat** to light up one team. Each room shows how many
teams match, and the first room with a match opens. Click a seat to see the
team's username, school, members and machine. **Print** makes a chart of one
room or of every room, with each seat's team and school, for the balloon desk
and the room's volunteers. A room more than 12 seats wide goes on in a second
block of rows, and teams without a seat are listed under their room. **Download seat plan** gives you the
seats as a sheet to edit and import again.

## Changing many contestants at once

Tick contestants in the participant list. To pick them by username instead,
choose **Select from list** and paste one username per line, or a CSV whose
first column holds them. The bar that appears offers **Move to room**, **Clear
seats** and **Remove from contest**, and **Change time** as described in
[Changing one contestant's time](./contestant-time.md).

Moving, clearing and removing open a preview first. It lists who **Will change**, who is
**Already done**, and who is **Kept** as they are and why. Nothing changes
until you choose **Apply**. Removing a contestant keeps anyone who has
submitted, run code or had their time changed, so no work is lost. The remove
button on a contestant's own row works the same way. A move or an undo that puts
two teams on one seat says so in its preview. Clearing seats clears the machine hostnames
too.

**Batch changes**, beside the participant list, records every batch with who
made it and when. **Undo** puts each contestant back as they were before it.
A contestant changed again since, such as one moved again or enrolled again
after a removal, is kept as they are and listed in the result.

## Team details

Each contestant can also carry its team's details, which scoreboards and
broadcast overlays show:

| Column          | What it is                                                     |
| --------------- | -------------------------------------------------------------- |
| `members`       | The team's members, separated by `;`, `、` or `，`.            |
| `organization`  | The school or organisation the team comes from.                |
| `short_name`    | The team's name where its full one does not fit, at most 32 characters. |
| `pronunciation` | How to say the team's name, for whoever announces it.          |

Add any of these columns to the team sheet. A blank cell
clears it, and a column the sheet leaves out keeps what each team has. To edit
one team, click its members, or the school under its display name, in the
participant list.
Members, school and short name are public wherever the contest's board is
public. On its scoreboard and on the broadcast feeds overlays read. The
pronunciation is shown only to people who manage the contest, and on a
broadcast's presenter screens, which open with a broadcast key made for the
desk; an overlay's key never reads it.

### Logos and photos

A team can also have its school's logo and a team photo, which boards and
broadcast overlays show. To add them for many teams at once, choose **Logos
and photos** above the participant list, pick **Logos** or **Photos**, and
choose the files:

- A logo file named after a school, spelled as in the roster (`Tsinghua
  University.png`), goes to every team of that school.
- A file named after a team's username (`team042.jpg`), or its short or
  display name when only one team has it, goes to that team.

The list shows where each file goes before anything is sent, and files that
match no school or team are left out. To change one team's pictures, click the
square beside its name in the participant list.

Pictures are PNG, JPEG or WebP, at most 1 MiB and 4096 pixels a side. Larger
files, SVG logos and other images the browser can open are scaled down before
they are sent. Pictures are public wherever the team's school is.

## Self-registration

Self-registration is closed on a fresh install. While it is closed, the sign-up
page tells visitors to ask the organisers for an account, and
`POST /api/v1/auth/register` answers `403 REGISTRATION_CLOSED`.

To open or close it, an admin with the user manage permission uses the
**Self-registration** switch on the **Users** page. The change applies to every
server at once, with no restart, so registration can be closed in the middle of
a contest. The same switch is `PUT /api/v1/admin/settings/registration` with
`{"open": true}` or `{"open": false}`, and `GET /api/v1/auth/registration`
reports the current state.

## Sign-in limits

One account may fail to sign in 10 times in any minute from one client address
(`auth.login_failure_limit` and `auth.login_failure_window_secs`), counted
across all servers. Only that account's own failures count against it, and a
successful sign-in clears them, so a venue whose contestants all reach the
server through one NAT address signs every one of them in, however many of them
mistype a password, with no setting changed. Each address may register 30 times
a minute. CLI
device codes have no rate. Each address may have at most 1000 device codes that
a CLI is still waiting on. A code a contestant approves is collected at once,
and a code whose CLI was stopped or gave up stops counting a minute after its
last poll, so a whole venue can run `broccoli login` together, and run it again.
A client over a limit gets `429 RATE_LIMITED` with a `Retry-After` header that
gives the wait until a place opens; retrying sooner does not extend the wait.
