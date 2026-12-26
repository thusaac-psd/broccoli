---
title: Archiving contests
sidebar_label: Archiving contests
sidebar_position: 6
---

# Archiving contests

An archive is one `.zip` file that holds everything a contest left behind. Make
one after each contest day, keep it with your records, and open it on any
computer without Broccoli.

You need the contest export permission. The admin role has it.

## Export

1. Open **Archives** in the admin sidebar.
2. Click **Export contests**.
3. Tick the contests to include. The newest contests are listed first, and the
   search box finds older ones. One archive holds up to 50 contests, so a day
   with several contests fits in one file.
4. To keep the record staff use to settle appeals and integrity reports, tick
   **Include sign-in activity**. The option shows only to accounts that may
   review activity (the admin role can).
5. Click **Export**.

The export runs on the server in the background. The list shows how far it
has got, and you can leave the page while it runs. A contest with thousands of
contestants takes a minute or so. When the status reads **Ready**, click
**Download**.

An archive is a copy taken at one moment. Submissions judged after the export
started are not in it, so export once judging has finished.

## Before you tear down a contest's servers

**Contest report**, in the contest's staff sidebar, shows what the contest's
participants submitted. It shows how many people tried and solved each problem, its
first solve, its submissions by verdict, and the submissions over the
contest's time. Submissions still being judged are shown apart, and disqualified
contestants are left out of every number but their own count. It works for every contest format, online or onsite. You need
the contest manage permission.

**Export report and archive** saves `contest-<id>-report.zip` and starts an
archive of the contest in the same click. The report holds:

```text
summary.csv                   the contest, its times and its totals
verdicts.csv                  each problem's submissions by verdict, with a totals row
submissions-over-time.csv     submissions per slice of contest time: accepted, not accepted, judging
submissions-over-time.svg     the chart, and a .png of it
ranking.csv                   the final scoreboard, when the contest format has one
```

The report is built in the browser, so it works on a lab network with no
internet. Without the contest export permission the button exports the report
only. Wait for the archive to read **Ready** and download it before you shut
the servers down.

## What is inside

```text
README.txt
contests/<id>-<title>/
    contest.json              settings, plugins switched on or off, plugin settings, the problem list and attachments
    participants.csv          the roster, with each account's roles
    problems.csv              label, title and folder of each problem
    submissions.csv           one line per submission, as it was judged last
    clarifications.jsonl      questions and announcements, with their replies
    pauses.jsonl              each pause: when, who paused and resumed it, and why
    participant_pauses.jsonl  each pause of one contestant's own clock
    time_adjustments.jsonl    each change of a contestant's time
    disqualifications.jsonl   each disqualification and reinstatement: who, when and why
    data/participants.jsonl   every participant's full record
    data/submissions.jsonl    every submission's full record
    data/judgements.jsonl     every judging of every submission, rejudges included
    data/test_results.jsonl   every test result of every judging
    data/code_runs.jsonl      custom runs, with their sources and inputs
    data/code_run_results.jsonl
    data/submission_feedback.jsonl
    data/clarification_templates.jsonl
    sources/<user>/<submission>-<problem>/<file>
    plugins/<plugin>/         what each plugin keeps for the contest
    attachments/              files attached to the contest as a whole
problems/<id>-<title>/
    problem.json              settings, plugins switched on or off, plugin settings, tests and attachments
    statement.md
    tests/001-<label>.in, .out
    checker/
    attachments/
    additional-files/
manifest.json
SHA256SUMS
```

The CSV files open in Excel and other spreadsheet programs. A `.jsonl` file
holds one JSON record per line. Times are in UTC.

Passwords and plugin settings marked secret are left out. The manifest lists
every secret it withheld.

### Sign-in activity

An archive exported with **Include sign-in activity** also holds, for each
contest:

```text
contests/<id>-<title>/activity/
    account_events.jsonl        sign-ins, failed sign-ins, sign-outs, ended sessions and
                                address changes of everyone who took part, from an hour
                                before the start to an hour after the end, with the
                                address and browser of each
    submission_addresses.jsonl  the address and session each submission came from
```

These are the records the contest's activity review shows. They are personal
data, so only accounts that may review activity can download such an archive,
and the list marks it **With sign-in activity**. An archive without it holds no
addresses at all. Server and worker logs are not in any archive: they stay on
each machine, so keep them with the deployment's backup.

A plugin adds its own records under `plugins/`. The
[similarity check](./similarity-check.md) keeps its results and the reviewers'
decisions there. The scoreboard is not in the archive: save it with **Export
report and archive**, which writes `ranking.csv`. If a plugin could not answer,
or is not running on the server that made the archive, the archive is still
made and the list shows a warning that names the plugin.

## Check an archive

`SHA256SUMS` holds the checksum of every file. After unzipping, run this in
the archive's folder.

```bash
sha256sum -c SHA256SUMS
```

Every line should end in `OK`. `manifest.json` holds the same checksums and
sizes, along with the format version, the server version and who made the
archive.

## Delete an archive

Click the bin icon on its row. This removes the file from the server and keeps
the copies you downloaded. Deleting an export that is still running stops it.
