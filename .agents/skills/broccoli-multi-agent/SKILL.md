---
name: broccoli-multi-agent
description:
  Use when coordinating several agents on Broccoli at once (a release round, a
  batch of fixes across areas): how to split the work into streams, review it,
  merge it in order and decide what blocks a release.
---

# Run several agents on Broccoli

The repository and GitHub are the only shared state: branches, draft pull
requests and issues. Keep no status files; they go stale the moment two agents
write them.

## Roles

- **Fix streams.** One agent per area (judging, web, release, a plugin), each on
  its own branch from the current `master`, one pull request per area. A stream
  owns its area's files; when two streams must touch one file (a guard file,
  `AGENTS.md`), the coordinator names who edits it and the other sends its
  change to that stream.
- **QA, black box.** Drives the running stack (`broccoli-run-stack`,
  `broccoli-web-screenshots`, `broccoli-load-test`) as a contestant, a volunteer
  and an admin would, without reading the diff. Reports what broke, with steps;
  fixes nothing.
- **Code reviewers.** Read a stream's diff cold, without its author's reasoning,
  for correctness, AGENTS.md's rules and the class each fix should have closed.
  Report only; the stream fixes.
- **Integrator.** Merges the streams' pull requests in a stated order (shared
  foundations first: types, the SDK, guards; then the areas), resolves the seams
  between them, and reruns CI on the merged result.

## Flow

1. Each stream opens a **draft** pull request as soon as it has a commit, so CI
   runs on every push (`broccoli-ci-failures` reads it).
2. Each fix starts with a failing test, and fixes the class: a guard, a type or
   a single rule, not the one instance (AGENTS.md).
3. Reviewers and QA report on the pull request or in issues. The stream answers
   each finding with a commit or a reason.
4. The integrator squash-merges in order, rebasing the next stream on each
   merge, and only once every check on the pull request has finished green, not
   only the required ones: a merge while checks still run can ship a build that
   never passed.

## The release bar

- **Blocks:** every HIGH finding; a MEDIUM in a core contest flow (sign-in,
  submit, judging, results, the scoreboard) or in security.
- **Everything else** becomes a GitHub issue with steps to reproduce and the
  area's label, and does not hold the release.

## Handing off

What the next agent needs is in the repository: `AGENTS.md` for the rules,
`.agents/skills/` for the recipes, GitHub issues for open work and `docs/plans/`
for designs in progress. Anything about a particular machine or account stays
out of the repository.
