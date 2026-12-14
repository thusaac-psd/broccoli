---
name: broccoli-contest-archive
description:
  Use after a contest on a Broccoli deployment, cloud or air-gapped lab, to keep
  a complete, verified record of it and then, only if the person wants, tear the
  deployment down. Trigger on archiving, backup after a contest, 归档, 赛后备份,
  teardown, 释放资源, shutting down contest servers, or "can we delete the
  servers now".
---

# Archiving a contest and tearing down

Two different things are kept, and both are needed:

- **The readable archive**: the in-app export
  (`website/docs/running-contests/archives.md`), one zip per contest day with
  submissions, sources, judgements, clarifications and problems, readable
  without Broccoli. Download the contest report with it.
- **The restorable backup**: a database dump (`release/docs/upgrade.md`, "Back
  Up Before Upgrading") plus a copy of the object store (the SeaweedFS volume or
  bucket). Files live in the object store under their content hash, not in the
  dump; a dump alone restores a database whose test data, sources and
  attachments read as missing.

Take both after judging has finished, including late rejudges and appeals.

## Where it goes

Write everything under one folder per contest, for example
`contests/<series>/<year>/<stage>/`, with:

- the archives and reports;
- the dump and the object store copy;
- the deployment's config and env files with every secret blanked;
- server and worker logs for the contest window, if the person wants them;
- a `MANIFEST.sha256` over every file.

On a cloud deployment that is usually a storage bucket; in an air-gapped lab it
is removable media carried out, so make two copies on separate media. Ask the
person where; never choose an account or bucket yourself.

## Verify before anything is deleted

- `sha256sum -c` on each archive's `SHA256SUMS` and on the manifest.
- Restore the dump into a scratch Postgres and compare row counts of the main
  tables (submissions, judgements, test results, users, contests) with the live
  database. Check that a sample of the content hashes the restored database
  references exist in the object store copy.
- Open one archive and spot-check a contestant's submissions against the live
  site.

## Teardown

Only after verification, and only with the person's typed confirmation naming
what will be deleted. Deleting machines and databases cannot be undone, and on a
shared cloud account a wrong selection removes someone else's resources.

Order, so nothing is left writing to something already gone and contestants
never reach a half-removed site:

1. workers;
2. load balancer or gateway and DNS;
3. servers;
4. Redis;
5. Postgres and the object store (into the provider's recycle bin where it has
   one, so a mistake can still be undone for a few days);
6. networks and security groups.

In a lab, teardown is wiping the machines; confirm the copies left the room
first.

## Gotchas

- An archive is a snapshot; a rejudge after it is not in it. Re-export after any
  change.
- Cloud bills arrive late (storage and traffic can post a day after deletion).
  Check the bill a few days after teardown for anything still charging.
- Do not delete the release images or the bundle; the next contest may need to
  restore this one with the same build.
