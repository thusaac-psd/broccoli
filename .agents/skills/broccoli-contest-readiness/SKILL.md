---
name: broccoli-contest-readiness
description:
  Use in the days before a contest on a Broccoli deployment, cloud or air-gapped
  lab, to check that it is ready to run - problems judge right with fair time
  limits, accounts can sign in, the fleet is big enough, and contestants know
  the judging environment. Trigger on readiness checks, dry runs, 赛前检查,
  试机, 时限, rehearsal, "is the contest ready", or sizing workers for a
  contest.
---

# Contest readiness

The deployment under check is the one contestants will use. Measure there, not
on a staging copy: staging and production drift apart (plugin versions,
settings, worker machine type), and every gap below was found only on the real
deployment.

Read the topology first, because the checks run differently on each:

- **Cloud**: servers behind a load balancer, workers on cloud machines, images
  from a registry.
- **Air-gapped lab**: everything from one bundle on a LAN with no internet
  (`release/docs/airgap-deployment.md`); nothing can be fetched on contest day,
  so anything missing must be in the bundle now.

## What to check

Work through these with the person; report each as ready, not ready (with the
fix), or unknown (with what would settle it).

**The contest's own readiness list.** The contest page shows administrators what
is missing (`website/docs/running-contests/contest-setup.md`, "Check that the
contest is ready before it starts"). Clear it first; it catches missing tests,
checkers and plugins.

**Every problem accepts its reference solution on the real workers.** Submit
each setter solution (and the known wrong ones, which must fail) as a staff
account. A problem with no accepted run on the current data is not ready, even
if it passed on staging.

**Time limits fit the real worker machines.** Workers of another machine type,
CPU generation or core count run the same code at a different speed; a limit
tuned elsewhere is a guess.

- Read the setter's intended limit and margin from the solution's header or the
  problem notes before changing anything.
- A run that stops at the limit says nothing about its real time. To measure,
  raise the limit well above it on the problem, judge, read the real time, and
  set the limit back, all before contestants can submit.
- Aim for about twice the slowest reference solution's real time unless the
  setter wants a tight limit on purpose. Workloads differ: heavy 64-bit
  arithmetic or memory-bound code can slow down far more than the average.
- Judge one fixed submission on every worker host. Hosts of one type still
  differ by around 10%; a slow outlier should be replaced or drained, and the
  first run on a cold host is slower, so prewarm.

**Statements and attachments are on the problem pages.** A statement that exists
only in a PDF, or a placeholder page, fails contestants the moment the PDF
cannot be opened. A password for an encrypted PDF must not sit in any contest
description, attachment or staging contest that contestants can reach.

**Nothing leaks answers.** Check what contestants see of test data: a test
detail policy that shows inputs or expected output can hand over the answer on
problems whose tests are the answer. Decide the policy per problem.

**Accounts.** Every contestant account is enrolled in the contest itself, not
only in a trial or warm-up contest, can sign in, and has the right role. Sign in
as one contestant end to end: see the contest, open a problem, submit, see the
verdict and the scoreboard.

**Facts contestants will ask for.** Read them off this deployment, never from
memory or another contest, and draft one announcement the person can pin:

- compilers and interpreters with versions, from the worker image variant in use
  (run `--version` inside a worker container);
- compile and run flags, from the language plugin's settings;
- the worker CPU model;
- the code size limit, time and memory limits per problem;
- freeze time and the test detail policy, from the contest settings.

**Fleet size.** See [capacity.md](capacity.md). Size for the peak plus rejudge
bursts, and keep test batches and load tests off a live fleet: they queue ahead
of contestants and push verdict times into minutes.

**Air-gapped extras.** Infra node clock set once (operator runbook, "Time on an
Offline LAN"); every node loaded from the same bundle and
`load-bundle.sh --verify-only` passes; contestant machines trust the internal
CA; nothing in the lab expects the internet (alert webhooks, font or CDN
fetches, a registry). Anything that needs one is either inside the bundle or
turned off.

**A rehearsal on the real deployment.** A short contest with real accounts on
real machines, judged by the real fleet, then reset. Run it after the last
change, not before.

## Gotchas

- A fix applied to staging is not applied to production. After any fix, check it
  on production again.
- Changing a limit or test after contestants submit means a rejudge; settle
  limits before the contest opens.
- A problem that judged once on a warm machine can still time out on a cold one.
  Measure after a restart too.
- Do not run load tests or bulk rejudges against a fleet contestants are using.
