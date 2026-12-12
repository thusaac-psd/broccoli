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
missing is listed: a contest with no problems, a contest type no enabled
plugin provides, settings the plugins find wrong, and, problem by problem,
what each one lacks. A problem lacks test cases, a plugin for its problem
type or checker format (none installed, disabled, or loaded on no server), or
a checker source its checker can compile. The same list for one problem shows
at the top of its editor.

Each item names what to fix. Judging finds the same faults only when the
first submission arrives, so clear the list before the contest starts.
