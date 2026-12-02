---
title: Reviewing a contestant's activity
sidebar_label: Integrity review
sidebar_position: 6
---

# Reviewing a contestant's activity

When a contestant appeals a verdict or someone reports cheating, the
**Integrity review** page shows who signed in from where and what they sent. Open
it from the contest's sidebar. Admins have it by default. Give it to anyone else
through a role with the `contest:review_activity` permission. Contestants never
see it.

Broccoli keeps the record for 365 days. It covers each time an account signs in,
fails to sign in, signs out or has a session ended, the network address and
browser or CLI behind each session, and the address and session of every
submission.

## Find the contestant

Type part of a username or display name into **Find a contestant** and pick the
person. Start here when you already know who appealed or who was reported.

## Work through the leads

**Needs a look** lists every participant with something worth checking, the
most serious first. Each lead is a reason to look, not proof. Filter the list by
kind with the chips above it.

| Lead | What it means | An innocent reason |
| --- | --- | --- |
| Two places at once | Two sessions of the account were active at the same time from two different addresses | A phone on mobile data next to a laptop on the venue network |
| Shared address | The account used an address that at most 4 participants used | Teammates or siblings at home |
| Wrong passwords | Someone gave the wrong password for the account during the contest | A contestant who forgot their password |
| Session ended | A session was ended because its sign in was used again after it was replaced | Two browser tabs racing to refresh |

A browser and the CLI signed in from one address, or one session that moves to
a new address, is not a lead. An address used by more than 4 participants, such
as a venue or school network, is listed under **Shared addresses** as a shared
network and raises no lead.

## Read the timeline

Open a contestant to see their timeline from an hour before the contest to an
hour after it. Each entry shows the time in your time zone and the time from the
contest's start. **All history** widens the sign in record to everything kept
for the account.

**Devices** lists each session as a device, with its browser or CLI, how it
signed in and every address it used. Its colour marks its entries in the
timeline. Click an address anywhere on the page to show only what happened
there.

## Compare two contestants

Choose **Compare with…** to put a second contestant on the same timeline. **In
common** lists the addresses both used and the problems both solved, with how
far apart their first accepted submissions were. A pair from **Shared
addresses** opens this view directly with **Compare the two**.

## Keep a record

**Download CSV** saves the timeline as a table with the time in UTC, the time
from the contest's start, the person, what happened, the verdict, the address
and the device. Attach it to the appeal's decision.
