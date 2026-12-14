---
slug: /
title: Broccoli
sidebar_label: Overview
sidebar_position: 1
---

# Broccoli

Broccoli is an online judge for running ICPC and IOI contests, from the first
submission to the awards ceremony. Teams submit from the browser or a terminal,
judges answer questions, volunteers deliver balloons and printouts, a live
stream goes out, and the results are revealed at the end. Submissions are
judged in an [isolate](https://github.com/ioi/isolate) sandbox. Contest
formats, languages, checkers and most features are plugins that extend both
the server and the web app.

Find your role below and start there.

## Taking part

- **[The contestant CLI](./cli/contestant.md)** logs in, tests against the
  samples, submits and follows the contest from a terminal.
- **[Printing](./plugins/printing.md)** sends code to a print station from the
  browser.
- **[Balloons](./plugins/balloons.md)** gives runners a queue on their phone
  and a seat plan.

## Running a contest

- **[Contest setup](./running-contests/contest-setup.md)** and
  **[contest formats](./running-contests/contest-formats/icpc.md)** cover
  creating a contest and choosing its rules.
- **[Accounts](./running-contests/accounts.md)** covers creating accounts,
  enrolling and seating teams, and changing many of them at once.
- **[Contest day operations](./running-contests/contest-day-operations.md)**
  covers alerts, holding judging and pinned announcements.
  **[Pausing a contest](./running-contests/pausing-a-contest.md)** and
  **[contestant time](./running-contests/contestant-time.md)** move the clock.
- **[Integrity review](./running-contests/integrity-review.md)** and the
  **[similarity check](./running-contests/similarity-check.md)** help you
  handle appeals and find copied or AI written code.
- **[The broadcast](./running-contests/broadcast/setup.md)** puts overlays in
  OBS, a director console in front of the director and a crib on the MC's
  tablet.
- **[Archives](./running-contests/archives.md)** keep the contest report and
  everything the contest left behind in one file.

## Building plugins

[Getting started](./building-plugins/getting-started.md) walks through a first
plugin. The pages after it cover HTTP routes, run and board feeds, settings,
translations and screen pages for venue displays and OBS.

## Internals

The [Internals](./internals/judging.md) section explains how the server judges,
queues and isolates work, for people working on Broccoli itself.

:::note[Languages]

This documentation is available in English and 简体中文. Use the language
selector in the top navigation to switch.

:::
