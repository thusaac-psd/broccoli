---
title: Setting up a contest
sidebar_label: Setting up a contest
sidebar_position: 1
---

# Setting up a contest

Create a contest from the admin area under Contests. Four times decide who
sees it and when it accepts submissions, and the contest type decides how it
is judged and ranked.

## Activation decides who sees the contest

| Time | What it does |
| --- | --- |
| Activate time | contestants see the contest from this time on |
| Start time | submissions open |
| End time | submissions close |
| Deactivate time | contestants stop seeing the contest from this time on |

The times must come in this order. Activate and deactivate time are optional,
and they work differently when you leave them empty.

A contest without an activate time is a draft. Only people who manage contests
see it, whatever its start and end time say, so a contest that is never
activated is never visible to contestants. The contest list in the admin area
marks it as Draft (not activated). Use this while you prepare problems and
settings, then set an activate time, or press Activate now in the contest
form, when contestants should see it.

A contest with an activate time in the future shows as Scheduled until then.
A contest without a deactivate time stays visible after it ends.

## Share the scoreboard with people who cannot sign in

Turn on **Public Results** in the contest's settings to let anyone see its
scoreboard without an account, for example on a hall screen or for coaches and
audiences at an onsite contest. The settings then show the link to hand out,
`/public/contests/<id>/ranking` on your server. It shows the scoreboard and
the contest's title and clock, never its description, problems or
submissions.

The link works only while the contest is active, between its activate and
deactivate times, and only while the setting is on. Anyone else who opens it
reads that the contest's results are not public. The contest type's own
scoreboard settings still apply. On an ICPC contest, a board that is not a
public live board shows nobody's rows until the contest ends, and a frozen
board stays frozen until you reveal it.

## The contest type is fixed at the first submission

The contest type picks the plugin that judges and ranks the contest, such as
ICPC or IOI. You can change it until the contest receives its first
submission. From then on the contest form shows it read only, and the server
refuses a change, because every submission of a contest is judged and ranked
under the same rules.

## Set up each problem on its editor page

Edit problem, in a problem's actions menu, opens the problem's editor, one
page with everything the problem needs, in the order you fill it in:

| Section | What it holds |
| --- | --- |
| Statement and limits | the title, statement, limits, problem type and checker format |
| Attachments | public files the statement can show, such as images and PDFs |
| Test cases | the input and expected output each submission is judged against |
| Grader and header files | files compiled with each submission that contestants never see |
| Plugin settings | every setting judging reads for the problem, its value, and the level it comes from, including files a plugin takes, such as a testlib checker's source |

What the problem still lacks is listed above the sections. Creating a problem
opens its editor once the problem is saved. In a contest's problem list, the
same menu also opens the problem's settings in that contest.

## Order and label the problems

**Contest problems**, in a contest's actions, holds its problem list. Search
for a problem by title or ID to add it, move problems with the arrows, and
type in a label to change it. Moving a problem keeps its label, so problems
that contestants already know by letter keep it. **Relabel in order** gives
every problem the letter of its position, starting at A.

## Attach files to the whole contest

A file that belongs to the contest rather than to one problem, such as one PDF
with every statement or a rules sheet, goes under Attachments on the contest
page. People who manage contests drop files there, and delete them with the
button beside each file; uploading a file with the name of one already there
replaces it.

Contestants see the attachments on the contest page once the contest has
started, and a contestant who starts late from their own start, the same rule
as for the problems. Before that, and while there are none, they see nothing.
Organizers see and download them at any time. An archive of the contest keeps
them under `attachments/`.

## Check that the contest is ready before it starts

The contest page shows administrators whether the contest is ready to run.
When it is not, the line opens the contest's problems, where everything still
missing is listed. That covers a contest with no problems, a contest without an
activate time (it stays a draft no contestant sees, even past its start), a
private contest with no contestants, a contest type no enabled plugin provides, settings the plugins find wrong, and, problem by problem,
what each one lacks. A problem lacks test cases, a plugin for its problem
type or checker format (none installed, disabled, or loaded on no server), or
a checker source its checker can compile. The same list for one problem shows
at the top of its editor.

Each item names what to fix. Judging finds the same faults only when the
first submission arrives, so clear the list before the contest starts.

## Run a contest again

**Copy contest**, in a contest's actions, makes a new contest from it. Pick a
title and a start time: the end, activation and deactivation keep their
distance from the start. It takes the right to create contests as well as the
right to manage them.

| Copied | Left behind |
| --- | --- |
| Description, contest type and options | Contestants, their seats and extra time |
| Problems, their labels and their order | Submissions, rulings and results |
| Plugin settings of the contest and of its problems there | Questions, announcements and judge assignments |
| Which plugins are switched off | Attachments |

The copy is private and its results are not public, even when the original's
are. Its problems are the
same problems, so an edit to one shows in both contests.

Passwords and tokens in plugin settings, such as a print station's token, are
never copied. The dialog names the plugins that need theirs set again.
