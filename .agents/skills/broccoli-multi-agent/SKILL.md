---
name: broccoli-multi-agent
description:
  Use when coordinating several agents on Broccoli at once (a release round, a
  batch of fixes across areas), to split the work into streams, review it, merge
  it in order and decide what blocks a release.
---

# Run several agents on Broccoli

The repository and GitHub are the only shared state: branches, draft pull
requests and issues. Keep no status files; they go stale the moment two agents
write them.

## When to split

One agent does one area's work from start to finish, its own tests included.
Split when areas are independent (judging, web, release, a plugin) and each is
big enough to repay an agent reading its way in. Two changes to the same files,
or a change that waits on another's types, are one stream.

Give each agent the goal, what is already known or ruled out, the files or issue
to start from, which files it owns, and what done means. It knows nothing else
about the work.

## Roles

- **Fix streams.** One agent per area, each on its own branch from the current
  `master`, one pull request per area. When two streams must touch one file (a
  guard file, an `AGENTS.md`), the coordinator names who edits it and the other
  sends its change to that stream.
- **QA, black box.** Drives the running stack (`broccoli-run-stack`,
  `broccoli-web-screenshots`, `broccoli-load-test`) as a contestant, a volunteer
  and an admin would, without reading the diff. Reports what broke, with steps;
  fixes nothing.
- **Code review.** One reader per pull request sees the diff and the `AGENTS.md`
  files that cover it, but not the author's reasoning, and looks for wrong
  behavior and for the class each fix should have closed. It reports; the stream
  fixes.
- **Integrator.** Merges the pull requests in a stated order (shared foundations
  first: types, the SDK, guards; then the areas), resolves the seams between
  them, and reads CI on the merged result.

A finding from another agent is a claim: check it against the code before acting
on it, and answer it with a commit or a reason.

## Merging

Squash-merge in order, rebasing the next stream on each merge, and only once
every check on the pull request has finished green, not only the required ones:
a merge while checks still run can ship a build that never passed.

## The release bar

- **Blocks:** every HIGH finding; a MEDIUM in a core contest flow (sign-in,
  submit, judging, results, the scoreboard) or in security.
- **Everything else** becomes a GitHub issue with steps to reproduce and the
  area's label, and does not hold the release.

## Handing off

What the next agent needs is in the repository: the `AGENTS.md` files for the
rules, `.agents/skills/` for the recipes, GitHub issues for open work and
`docs/plans/` for designs in progress. Anything about a particular machine or
account stays out of the repository.
