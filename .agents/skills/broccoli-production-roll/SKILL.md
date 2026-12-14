---
name: broccoli-production-roll
description:
  Use to put a new Broccoli build onto a running deployment, cloud or air-gapped
  lab - a release, a server hotfix, or a plugin fix - and confirm it took.
  Trigger on deploy, roll out, upgrade, hotfix, 上线, 热修复, "get this fix onto
  prod", plugin publish, or rolling back a deployment.
---

# Rolling a build onto a deployment

The procedures are in the repository; follow them rather than improvising:

- `release/docs/upgrade.md`: which upgrades can roll, standard upgrade,
  hotfixes, offline bundle upgrade, the China mirror, rollback.
- `release/docs/operator-runbook.md`, "Plugin Updates".
- `release/docs/airgap-deployment.md`, "Upgrading a deployment", for a lab.

This skill is the judgement around them.

## Pick the smallest lever

1. **A plugin-only change**: publish the plugin (`broccoli-dev plugin publish`,
   or Upload on the admin Plugins page). No restart, every server loads it
   within seconds. Works the same in a lab, because it only needs the server's
   HTTP address.
2. **A server change**: `release/hotfix.sh <image>` with the deployment's
   `hotfix.env`. It brings the image and its bundled plugins to every node,
   restarts one node at a time and waits for each to be ready. In a lab with no
   registry set `HOTFIX_DELIVERY=copy`; the image travels from your machine over
   SSH.
3. **A full release**: the standard upgrade, or for a lab a new bundle and
   `install.sh` with the old env files carried over.

## Before

- The build is one CI finished green on: every check, not only the required
  ones. A merge before checks complete can ship a build that never passed.
- Read the release's migrations. Back up first if there is one; stop every
  server (`--stop-all`) if one is not additive ("Which Upgrades Can Roll").
- Know the rollback path before starting: `hotfix.sh --rollback`, the previous
  image tag, or the dump.
- Save the scoreboard if a contest is live, and agree the go/no-go time.

## Getting the image there

- **Cloud with a registry**: pull by the CI tag. From a network where the
  registry is slow or blocked, pull through a mirror or the release bucket
  (`upgrade.md`, "Downloading one image from the China mirror") and check the
  digest or `sha256sum` matches before loading.
- **Lab**: the image comes on the bundle or over SSH from a machine that has it.
  Verify bundles with `load-bundle.sh --verify-only` before installing. Nothing
  on a target node may pull.

## During

- A server is ready only when `/readyz` passes, not when the container is up or
  `/livez` answers; rolling the next node before that drops requests.
- Servers and their plugins move together. A server whose plugin files differ
  from the published version shows **Different files** or answers
  `PLUGIN_OUTDATED_HERE`; `hotfix.sh` carries the bundled plugins with the
  image, a manual roll must copy `./plugins` to every node as well.
- Workers roll separately and can stay on the previous release when the change
  is server-only. Check the Workers tab for mixed releases after.

## After

Confirm on the deployment itself, not on CI:

- every server reports the new version, and every plugin is the same version on
  every server (admin Plugins page);
- the Operations page is All clear;
- one known submission judges to its known verdict, and if a contest is live,
  the scoreboard matches the snapshot apart from new results.

## Gotchas

- Do not reuse an image tag for different content; nodes that already pulled it
  keep the old one.
- An uploaded plugin overrides the bundled one until removed; remove the upload
  once a release that bundles the fix is installed.
- A rollback after a migration means restoring the dump; submissions since are
  lost. Say so before the person chooses it.
