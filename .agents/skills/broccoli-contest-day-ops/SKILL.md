---
name: broccoli-contest-day-ops
description:
  Use while a contest is running on a Broccoli deployment, cloud or air-gapped
  lab, to watch its health, triage what contestants report, and decide whether a
  fix can go in during the contest. Trigger on contest day, 比赛中, 答疑, live
  monitoring, alerts, system errors, a stuck queue, "contestants say...", the
  scoreboard freeze, or a hotfix during a contest.
---

# Contest-day operations

The Operations page is the source of truth on contest day; read
`website/docs/running-contests/contest-day-operations.md` for what each alert
and tab means. Your job is to watch it continuously, separate real trouble from
noise, and hand the person a short, decided answer.

## Watching

Poll the server with an admin token rather than scraping pages:

- `GET /api/v1/admin/system/overview` (workers, queue, servers' readiness,
  alerts) and `GET /api/v1/admin/system/alerts`;
- `GET /api/v1/admin/system/system-errors`, `/queue`, `/client-issues` and
  `/logs` for the detail; the server's `/swagger-ui` lists every route.

Run a small watcher that checks every 30 seconds and writes a digest every few
minutes: what changed, what needs the person, and nothing else. Tell the person
only about changes they must act on. On an air-gapped lab, run the watcher from
a machine on the LAN; nothing outside can reach the server.

## Telling noise from trouble

- **Many contestants at once** usually means the network or a server; **one**
  usually means their machine. The client-issues tab groups by contestant.
- Brief disconnects are normal at scale (a few percent of contestants dropping
  for seconds). Alert on a rising count or long gaps, not on every drop.
- Browser errors from extensions, translation tools or a page left open
  overnight are not platform faults. Look for the same error on many machines
  before calling it a bug.
- System errors that share one problem point at that problem's checker,
  interactor or tests, not the platform. Hold judging on that problem
  (Operations, "Holding judging") while it is fixed, so no wrong verdict goes
  out.

## Triage of contestant questions

Sort each report before answering:

- **Platform** (cannot submit, page broken, wrong verdict state): investigate
  with the tabs above.
- **Problem setter** (statement unclear, test suspected wrong): route to the
  setters; if tests are wrong, hold the problem, fix, rejudge.
- **Organiser** (rules, time, environment): answer from the announcement drafted
  during readiness, and pin it if the same question repeats.

Draft replies for the person; they or the judges send them.

## Changing anything during the contest

Every change mid-contest is a trade between the bug and the risk of the fix.

- Prefer the smallest lever: a setting, a judging hold, a plugin publish (a
  plugin swap reaches every server in seconds, no restart) before a server image
  roll (see `broccoli-production-roll`).
- Agree a go/no-go time before the freeze. After it, only fixes that stop wrong
  results go in.
- Before any change, save the current scoreboard (public and admin) so it can be
  compared after.
- After a change, browsers that were open keep the old frontend until they
  reload or their session renews; expect stale-page reports and say in the
  announcement that a refresh is safe.

## The freeze

At the freeze, the public scoreboard stops showing new results. Check it: the
public and admin boards should differ only by solves made after the freeze. Any
other difference is a bug to raise at once.

## After the contest

Nothing scales down by itself. Keep one or two workers for rejudges and appeals,
then archive (`broccoli-contest-archive`) before tearing anything down.

## Gotchas

- An interactive problem's custom-run (自测) may behave differently from
  judging; test it during readiness, and if it fails on the day, say so in an
  announcement rather than fixing mid-contest.
- Alert webhooks (WeCom and the like) need the server to reach the internet; in
  an air-gapped lab they cannot work, so rely on the Alerts tone on the
  operations desk.
- Never run load tests, bulk rejudges or test batches on the live fleet without
  the person's go-ahead; they queue ahead of contestants.
