---
title: Finding and changing records
sidebar_label: Finding and changing records
sidebar_position: 3
---

# Finding and changing records

Every list in the admin area finds records the way you know them, by title,
label, name or username; an id works too, but you never need to look one up. Where an
action applies to more than one record, tick the ones you want, or the box in
the header for the whole page, and act on all of them at once.

## Search and filter each list

| List | Search by | Filter by |
| --- | --- | --- |
| Problems | title or id | visibility: public or hidden |
| A contest's problems | label, title or id | |
| Contests | title or id | phase: draft, upcoming, running, ended or deactivated |
| Users | username, display name or id | role |
| Plugins | name or id | enabled, disabled, or needing attention (failing, or not yet applied on every server) |
| Submissions | text | contest, problem and user, each picked by name; inside a contest, its problems by label |
| Dead letter queue | | contest, problem and user, picked the same way |

The filters of the problem, contest, user, plugin and submission lists live in
the page address, so a filtered list can be bookmarked or shared.

## Act on many records at once

| List | Actions |
| --- | --- |
| Problems | delete; add to a contest, each one taking the next free label |
| A contest's problems | remove from the contest; the problems stay in the library |
| Contests | delete |
| Users | delete; give or take a role |
| Plugins | enable, disable or reload |
| A problem's test cases | delete |
| Submissions | rejudge the ones you tick, or every one the filters match |

Each action asks you to confirm first and then says what it did. What it could
not do is kept and named with the reason: a problem that is part of a contest
is not deleted from the library, a problem already in the contest is not added
twice, and your own account cannot be selected for deletion.
