---
name: broccoli-ci-failures
description:
  Use to find out why CI failed on a commit or pull request and read the failing
  job's log with `gh api` (REST only), then reproduce the failing step locally.
---

# Read a CI failure

Every call is REST through `gh api`; set `REPO` to the `owner/name` of the
repository (`git remote get-url origin` names it).

## 1. Which checks failed

```bash
SHA=$(git rev-parse HEAD)                       # or the PR's head sha
gh api "repos/$REPO/commits/$SHA/check-runs?per_page=100" \
  --jq '.check_runs[] | [.id, .name, .status, .conclusion] | @tsv'
```

For a pull request, its head is `gh api repos/$REPO/pulls/<n> --jq .head.sha`. A
check still `in_progress` has no verdict yet: wait for it rather than guessing.

## 2. Why it failed

The annotations name the failing step or file, often enough on their own:

```bash
gh api "repos/$REPO/check-runs/<check_run_id>/annotations" \
  --jq '.[] | [.path, .start_line, .message] | @tsv'
```

The job log (a GitHub Actions check run's id is its job id):

```bash
gh api "repos/$REPO/actions/jobs/<check_run_id>/logs" > /tmp/job.log
grep -nE '##\[error\]|^error(\[|:)|panicked|FAILED|not ok|✖' /tmp/job.log | head -40
```

Read the lines above the first error: a cargo test failure prints the test's
`stdout` block and its assertion; an ESLint failure prints file, line and rule.
`##[group]<step>` lines mark which step of `.github/workflows/*.yml` ran.

## 3. Reproduce locally

Run the step's own command from the workflow (`.github/workflows/ci.yml` lists
each), narrowed to the failing test:

| Job           | Local command                                                                               |
| ------------- | ------------------------------------------------------------------------------------------- |
| Rust          | `cargo test -p <crate> --test <file> <test_name>`, `just clippy`, `cargo fmt --all --check` |
| Rust, plugins | `just test-plugin plugins/<name>`, `just clippy-plugins`                                    |
| Sandbox       | the `broccoli-isolate-suites` skill                                                         |
| Frontend      | `pnpm lint`, `pnpm typecheck`, `pnpm test`, `pnpm --filter @broccoli/web test:e2e`          |
| Guards        | `cargo test -p repo-guards`; the failure prints each finding and its fix                    |

A failure that does not reproduce is not "flaky" until you know why: compare the
runner's toolchain and the step's environment variables with yours, and read the
test for sleeps, wall-clock reads or ordering of concurrent tasks (AGENTS.md:
deterministic tests only).

## 4. Re-run

Only after the cause is fixed or shown to be outside the change:

```bash
gh api -X POST "repos/$REPO/actions/runs/<run_id>/rerun-failed-jobs"
```

`<run_id>` is the number after `/actions/runs/` in the check run's
`details_url`. Never push an empty commit to trigger CI.

## Release workflows

Most of the release pipeline does not run on an ordinary pull request, so its
failures surface after a merge or at the tag. `release.yml` runs on a tag, and
as a dry run only on pull requests that change the pipeline itself;
`release-clients.yml` and `images.yml` run on master (the image build also on
pull requests that touch Dockerfiles, `Cargo.lock` or `release/`), and
`mirror-release-cos.yml` runs from the release. Before cutting a release, check
that the latest master runs of these finished green, and read the tag's run as
soon as the tag is pushed.
