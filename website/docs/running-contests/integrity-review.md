---
title: Reviewing a contestant's activity
sidebar_label: Integrity review
sidebar_position: 6
---

# Reviewing a contestant's activity

When a contestant appeals a verdict or someone reports cheating, the
**Integrity review** page shows who logged in from which IP and what they
submitted. Open it from the contest's sidebar. Admins have it by default. Give
it to anyone else through a role with the `contest:review_activity` permission.
Contestants never see it.

Broccoli keeps the record for 365 days. It covers each login, wrong password,
logout and revoked session, the IP and browser or CLI behind each session, and
the IP and session of every submission.

## Find the contestant

Type part of a username or display name into the search box at the top and pick
the person. Start here when you already know who appealed or who was reported.

## Work through the flags

The **Flagged** tab lists every participant with something worth checking, the
most serious first, a page at a time. A flag is a reason to look, not proof.
Narrow the list to one kind with the chips above it, and choose **Open** to see
the contestant.

| Flag | What it means | An innocent reason |
| --- | --- | --- |
| Concurrent IPs | Two sessions of the account were active at the same time from two different networks | A phone on mobile data next to a laptop on the venue network |
| Shared IP | The account used an IP that at most 4 participants used | Teammates or siblings at home, or strangers on one VPN or proxy exit |
| Failed logins | Someone gave the wrong password for the account during the contest | A contestant who forgot their password |
| Session revoked | A session was ended because a refresh token was used again after its replacement had been used | A browser restored from a backup or another profile copy |

A browser and the CLI logged in from one network, or one session that moves to
a new IP, is not flagged. IPs are compared by network (the same /24 for IPv4,
/64 for IPv6), and two sessions ever seen on one network count as one place,
because a VPN or proxy hands out a different exit IP from one connection to the
next. A refresh does not depend on the IP either. A contestant whose VPN
changes exit stays logged in, and the change shows only as **IP changed** on
the timeline. The **Shared IPs** tab lists every IP that 2 to 4
participants used. An IP used by more than 4, such as a venue or school
network, is listed under **Shared networks** and raises no flag.

## Read the timeline

Open a contestant to see their timeline from an hour before the contest to an
hour after it, 100 entries a page. Each entry shows the time in your time zone
and the time from the contest's start. **All history** widens the login record
to everything kept for the account. The chips above the timeline hide logins,
submissions or clarifications.

Beside the timeline (above it on a phone), **Flags** lists the contestant's
flags and **Devices** lists each session as a device, with its browser or CLI,
how it logged in and every IP it used. A device's colour marks its entries in
the timeline. Click an IP anywhere on the page to show only what happened
there, and **Show** on a flag to jump to that moment in the timeline.

Once a [similarity check](./similarity-check.md) has run, a submission whose
code resembles someone else's shows that contestant's name under it, marked
**≈**, or **AI reference** when it matches one of the AI solutions. Click the
name to compare the two programs. The button beside it jumps to the other
submission when it is on this timeline, or puts the other contestant on the
timeline to compare their activity.

## Compare two contestants

Choose **Compare…** to put a second contestant on the same timeline. **In
common** lists the IPs both used and the problems both solved, with how far
apart their first accepted submissions were. **Compare** on a pair in **Shared
IPs** opens this view directly.

## Compare two submissions

To see what changed between two programs, open the contest's submission list
and choose **Compare**, pick two submissions, then choose **Compare** again.
**Compare code** on a submission's page does the same from there, and its
search finds a submission by contestant, problem or `#ID`. Narrow a long list
first by verdict, by contestant, or with the search box.

The comparison shows both programs **Side by side** or **Unified**. **Hide
unchanged** folds the lines they share, **Ignore whitespace** skips spacing
changes, and **Previous change** and **Next change** step through the
differences. When both submissions come from one contestant on one problem,
**Older pair** and **Newer pair** walk through their attempts in order.

## Keep a record

**Export CSV** saves the whole timeline as it is filtered, with the time in UTC,
the time from the contest's start, the person, what happened, the verdict, the
IP and the device. Attach it to the appeal's decision.

## Disqualify a contestant

Choose **Disqualify** on a contestant's page, or beside their name under
**Manage contestants**, and give a reason. It needs the `contest:manage`
permission. A disqualified contestant stays enrolled and keeps their
submissions. On the ICPC, IOI and Codelink qualifier scoreboards they are
listed last, with **DQ** in place of a rank, and their results count toward no
rank, medal, first solve, scoring slot or problem total, so the contestants
below them move up. Contestants and the public ranklist see the mark; only
organizers see the reason. They take no part in the results presentation, and
the balloon desk is asked to fetch back balloons they already have. The contest
report counts them apart. They can't be removed from the contest, so the mark
stays until someone reinstates them.

**Reinstate** undoes it, again with a reason. Every disqualification and
reinstatement is kept with who made it and when, and the contest's archive
holds the log. A disqualified contestant shows **DQ** on the roster too.

### Disqualify from a script

To disqualify several contestants at once, send their user ids to the
contest's disqualification route as a user with `contest:manage`. A reason is
required, up to 500 characters. Send `"disqualified": false` to reinstate them.

```bash
curl -X POST \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  "$BROCCOLI/api/v1/contests/$CONTEST/participants/disqualification" \
  -d '{"disqualified": true, "reason": "Copied code on problem B", "user_ids": [7, 9]}'
```

The change applies to every contestant named or to none, and a contestant
already in the state asked for is left as they are. The answer says how many
changed. `GET /api/v1/contests/$CONTEST/participants/disqualification-log`
lists the history.
