# Upgrade Guide

Use pinned image tags. Do not use `latest` for contest deployments.

## How the Database Schema Upgrades

An upgrade keeps every contest, account, problem and submission. The server owns
the database schema as an ordered list of migrations, and the table
`seaql_migrations` records the ones a database has applied. Workers never change
the schema.

When a server starts it takes the boot lock (a Postgres advisory lock), applies
the migrations the database lacks, oldest first, each in its own transaction,
and releases the lock. Servers that start together wait for the lock; the first
applies the migrations and the others find nothing left to apply.

A server refuses to start, and changes nothing, when the database:

- records a migration this build does not know. A newer build migrated it. The
  log names the unknown migration and the newest one this build has.
- holds tables but no migration record, so it is not a Broccoli database.

## Backups

`backup.sh` saves everything a deployment needs to come back: the database, the
uploaded files (test data, attachments, archives) and the env files with their
passwords. Run it on the infra node, or the single host, from the bundle
directory:

```bash
./backup.sh                  # everything, into ./broccoli-backup-<time>/
./backup.sh --database-only  # the database and the env files
```

`--database-only` is safe during a contest. A full backup pauses the object
store while its files are copied, so uploads and judging wait: take it outside
contest hours. Copy the backup to another machine, and keep it as safe as the
servers: it holds every password. With `storage.backend = "database"` the
database dump holds the uploaded files too.

`restore.sh` puts a backup back, with every server and worker stopped:

```bash
./restore.sh broccoli-backup-<time>          # the database
./restore.sh --files broccoli-backup-<time>  # the uploaded files too
```

It keeps the database it replaces under another name until you drop it, and puts
it back by itself when the restore fails. Do not restore with `pg_restore`
alone: a dump does not carry the database roles that own the plugins' tables,
and restoring over a migrated database leaves a mix of both.

To move to a new infra machine:

1. Extract the same bundle there and run `./install.sh infra`. It makes its own
   passwords.
2. Stop every server and worker, take a full backup on the old machine and copy
   it over.
3. Run `./restore.sh --files <backup>` on the new machine.
4. Copy the new `connection.env` (and `server-secrets.env` to servers) to every
   node and run `./install.sh <role>` there again. Sign-in sessions end, since
   the new machine signs them with its own key; to keep them, set the old
   `BROCCOLI__AUTH__JWT_SECRET` on every server.

These scripts are for the Docker installs. On a native (no Docker) install, back
up with `sudo -u postgres pg_dump -Fc broccoli` and a copy of the SeaweedFS data
directory.

## Back Up Before Upgrading

Run `./backup.sh --database-only` on the infra node right before upgrading a
server; the new bundle's copy works on the running deployment too. A migration
has no undo: the backup is how you return to the previous version (see
"Rollback"). Stored files are named by their content and never change, so the
restored database finds the ones it refers to.

## Which Upgrades Can Roll

A server keeps working against a database that a newer build migrated as long as
each new migration is additive: a new table, a new nullable or defaulted column,
a new index. A release whose migrations are all additive rolls server by server
(see "Standard Upgrade" and "Rolling-Upgrade Rehearsal").

Any other change (renaming or dropping a column, changing its type, a new
`NOT NULL` without a default, a tighter constraint, a grant taken away) breaks
the servers still running the previous release. A release with such a migration
is upgraded with every server stopped: stop all of them, then start the first
server of the new release, which applies the migrations, then the rest. The
release notes say which kind a release is.

This release is one of them. Its migrations that are not additive:

- `m0011_plugin_diagnostics_hidden`: takes plugin SQL's grant on failure
  diagnostics away.
- `m0012_refresh_token_session_required`: makes a refresh token's session
  required.
- `m0013_device_approval_session`: drops a column of device-code approvals.
- `m0017_plugin_governs_shape`: adds a check on what a plugin governs, which
  rows the previous release writes do not meet.
- `m0019_replica_provides`: renames a column of the server replica table.
- `m0025_plugin_governs_declarations`: adds three keys to what a plugin governs,
  which rows the previous release writes lack.
- `m0026_task_cache_removed`: drops the workers' step cache table; workers keep
  it in Redis.
- `m0036_plugin_enablement`: moves whether a plugin runs at a problem or contest
  off its config rows onto a record of its own, and drops the config column the
  previous release reads and writes.
- `m0042_participant_time`: replaces the contest's largest start offset with its
  contestants' time bounds (late starts, extra time, pauses of one contestant),
  dropping the column the previous release reads.

Stop every server before the first one of this release starts.

Upgrade the workers with the servers. This release's worker heartbeat carries a
field the previous release's does not (the database connections a worker holds),
so a server of this release cannot read a worker of the previous one: it counts
no such worker as capacity, claims nothing while no worker it reads takes work,
and submissions wait `Queued`. The server logs an error naming each such worker
and its version once a minute, and the system page lists it under incompatible
workers. Stop the old workers, upgrade them, and start them again along with the
servers.

A server of the previous release computes a contest's phase without the start
offsets this release adds, so during a roll it refuses a contestant who started
late once the contest's own end has passed. Do not upgrade while a contest with
a late starter is running.

An old server that restarts after a new one has migrated the database refuses to
start (it does not know the new migration). Once the first upgraded server is
up, finish the upgrade instead of restarting old servers.

A migration that builds an index blocks writes to its table while it runs, so
never upgrade during a contest. This release builds an index on the refresh
tokens, which every sign-in and refresh writes, and the table keeps each rotated
token for a week. On a large table, build the index without blocking before the
upgrade, and the migration then has nothing to do:

```sql
CREATE INDEX CONCURRENTLY IF NOT EXISTS "idx-refresh_tokens-user_id"
    ON public.refresh_tokens USING btree (user_id);
```

A `CREATE INDEX CONCURRENTLY` that fails or is cancelled partway, for example by
a deadlock, a unique violation or a lost connection, still leaves the index
behind, marked invalid. Postgres never uses an invalid index, and
`IF NOT EXISTS` counts it as existing, so neither the statement above nor the
migration builds it again. Check that the index is valid before you upgrade:

```sql
SELECT i.indisvalid
FROM pg_index i
JOIN pg_class c ON c.oid = i.indexrelid
WHERE c.relname = 'idx-refresh_tokens-user_id';
```

If it answers `f`, drop the index without blocking and build it again:

```sql
DROP INDEX CONCURRENTLY IF EXISTS "idx-refresh_tokens-user_id";
CREATE INDEX CONCURRENTLY "idx-refresh_tokens-user_id"
    ON public.refresh_tokens USING btree (user_id);
```

Run each statement on its own, outside a transaction: neither runs inside one.

## Standard Upgrade

From a new release bundle, follow "Upgrading from a new bundle offline" below:
`./install.sh <role>` in the new bundle does the image switch on each node. The
steps here are the same switch by hand, for images you pulled or loaded
yourself.

Infra images are upgraded only during a maintenance window. For normal platform
releases, upgrade application roles first:

1. Upgrade each worker node by editing `BROCCOLI_WORKER_IMAGE` in that node's
   `.env.worker`, then:

```bash
docker compose --env-file .env.worker -f docker-compose.worker.yaml up -d --no-deps worker
docker compose --env-file .env.worker -f docker-compose.worker.yaml ps worker
```

2. Upgrade server nodes with `hotfix.sh` (see "Hotfixes"), with `--stop-all` for
   a release whose migrations are not all additive (see "Which Upgrades Can
   Roll"). Do not edit `BROCCOLI_SERVER_IMAGE` alone: the node's `./plugins`
   directory is mounted over the image's own, so the new server would run the
   previous release's plugins. `hotfix.sh` changes both.

3. If a gateway is present, keep it running while server nodes roll. Restart it
   only after all upstream server health checks pass.

### One frontend version per browser

Each server serves the web app it was built with: an `index.html` that is never
cached and content-hashed chunks under `/assets/` that are cached for good.
While servers of two releases run behind one gateway, a browser must not load
the page from one and its chunks from the other. The shipped gateways
(`examples/Caddyfile.gateway`, and `airgap/caddy/Caddyfile.airgap`) see to it:
they pin each browser to one server with the `broccoli_upstream` cookie, so it
keeps loading the page and every chunk from the same build. A browser without
the cookie, or whose server is down, is sent to the next server round robin and
pinned to it. The cookie names its server by a hash of the server's address and
nothing else, so a gateway that restarts, or a second gateway in front of the
same servers, keeps every browser on the server it had.

The command-line clients are not pinned, and need not be: they read only the
API, which both releases of a roll answer, and never load the web app's chunks.

A browser switches builds only when its own server stops for the upgrade. Its
open page is still the old build; the next chunk it loads comes from a new
server, which does not have the old chunk, and the page reloads itself once and
continues on the new build. That one automatic reload is all a contestant sees.
A release upgraded with every server stopped (see "Which Upgrades Can Roll")
never mixes builds: the first page after the restart is the new one.

A gateway of your own that sends each request to any server can mix builds
during a roll. Give it the same stickiness by cookie (not by client address: a
venue shows one address for all its contestants), or upgrade every server
together: stop them all, then start them.

Servers share the `idempotency_key` table, and a server only recognises the key
states its own version writes, so a client retry that lands on a server of
another version can run a request the first one already recorded (for example,
create the same users twice). When the release notes say a release adds
idempotency key states, upgrade every server node in one step outside contest
hours instead of one at a time.

## Hotfixes

A fix merged to master can reach the servers without a release. CI builds the
server image for every pull request and every master commit while the tests run,
so the image of a merged commit is already in the registry as
`ghcr.io/thusaac-psd/broccoli/broccoli-server:sha-<commit>`.

A change to plugins only needs no restart. Publish the plugin to the running
servers, and every replica loads it within seconds:

```bash
broccoli-dev plugin publish plugins/<plugin> --server https://<contest host> --token <admin token>
```

An uploaded plugin takes precedence over the copy bundled with the nodes until
the upload is removed on the admin Plugins page; remove it once a release that
bundles the fix is installed.

A change to the server rolls the image onto the server nodes with `hotfix.sh`
(in the bundle, and at `release/hotfix.sh` in the repository), from any machine
that can SSH to them. That machine needs `ssh` and Docker, and with
`HOTFIX_DELIVERY=pull` also `jq` and the Docker buildx plugin; the script checks
for them before it touches a node. Describe the nodes once per deployment in a
`hotfix.env` (copy `examples/hotfix.env.example`), then:

```bash
export HOTFIX_ADMIN_TOKEN=<token with plugin:manage>
./hotfix.sh ghcr.io/thusaac-psd/broccoli/broccoli-server:sha-<commit>
```

It brings the image and its bundled plugins to every node first, checks the
image is the one the registry holds, then restarts one node at a time and waits
for each to be healthy and ready before the next. A node that does not come up
goes back to what it ran and the roll stops. `./hotfix.sh --rollback` puts every
node back on what it ran before the last roll. On a lab network with no
registry, set `HOTFIX_DELIVERY=copy`: the script sends the image from your
machine over SSH, so only your machine needs the image (`docker pull` it, or
`docker load` a tarball).

The rules of this guide still hold: back up first when the image brings a
migration, and pass `--stop-all` when a migration is not additive (see "Which
Upgrades Can Roll").

## Rolling-Upgrade Rehearsal

Rehearse a rolling upgrade, for a release whose migrations are all additive, on
the same role topology as production: infra node, server node or nodes, and one
worker per judge host.

```bash
export OLD_VERSION=v0.2.0
export NEW_VERSION=v0.3.0-rc.1
```

Install the old version first, then update worker nodes:

```bash
sed -i.bak \
  "s#^BROCCOLI_WORKER_IMAGE=.*#BROCCOLI_WORKER_IMAGE=ghcr.io/thusaac-psd/broccoli/broccoli-worker:${NEW_VERSION}-icpc#" \
  .env.worker
docker compose --env-file .env.worker -f docker-compose.worker.yaml up -d --no-deps worker
docker compose --env-file .env.worker -f docker-compose.worker.yaml ps worker
```

Run correctness through a server or gateway URL. Then update server nodes one at
a time, from a machine that can SSH to them:

```bash
./hotfix.sh "ghcr.io/thusaac-psd/broccoli/broccoli-server:${NEW_VERSION}"
```

During the window, submissions should complete successfully.

## Upgrading from a new bundle offline

To move a node to a newly extracted bundle without a registry:

1. Copy the role's env file (and `connection.env`, plus `server-secrets.env` on
   server nodes) from the old bundle directory into the new one.
2. Run `./install.sh <role>` in the new directory. It loads the bundled images
   (`images/*.tar.gz`), keeps the env file's secrets, takes any changed settings
   from `connection.env` and `server-secrets.env`, and points
   `BROCCOLI_SERVER_IMAGE`, `BROCCOLI_WORKER_IMAGE` (same variant) or
   `CADDY_IMAGE` at the images it just loaded. It leaves infra image tags alone,
   and enables the optional plugins the env file remembers.
3. Once every server runs the new release, select **Reload All** on the admin
   Plugins page. The fleet runs the plugin version it last published, so until
   then a plugin the release changed can show "Different files": it keeps
   working, but its settings cannot be read or saved.

To load the images by hand instead, then edit the image tag in the env file:

```bash
for f in images/*.tar.gz; do gzip -dc "$f" | docker load; done
```

## Downloading one image from the China mirror

Every release is mirrored to the release COS bucket (see
[docs/release.md](https://github.com/thusaac-psd/broccoli/blob/master/docs/release.md)
in the repository), and each application image is there on its own under
`images/`, so a node inside mainland China upgrades without reaching GitHub or
GHCR. From a CVM in the bucket's region, the bucket's normal
`cos.<region>.myqcloud.com` address goes over Tencent's internal network, which
is fast and free.

```bash
VERSION=v0.3.0-rc.8
BASE="https://<bucket>.cos.<region>.myqcloud.com/releases/$VERSION/images"
IMAGE=server   # or worker-base, worker-icpc, worker-full
curl -fLO "$BASE/$IMAGE.tar.gz" -fLO "$BASE/images.sha256"
sha256sum -c --ignore-missing images.sha256
gzip -dc "$IMAGE.tar.gz" | docker load
```

The loaded image keeps its GHCR name, for example
`ghcr.io/thusaac-psd/broccoli/broccoli-server:v0.3.0-rc.8`, so set that in
`BROCCOLI_WORKER_IMAGE` for a worker, or pass it to `hotfix.sh` for the servers,
as in "Standard Upgrade" above; compose finds the image locally and pulls
nothing. Download once and copy the file to the other nodes with `scp` if they
share no region with the bucket.

## Rollback

After a hotfix, `./hotfix.sh --rollback` returns every server node to the image
and plugins it ran before.

After an upgrade to a new bundle, go back to the previous one: run
`./install.sh <role>` in the previous bundle's directory on each node. Its env
file still names the previous image, and its `./plugins` are that release's. Do
one server at a time when a gateway is present, workers before servers when both
were upgraded, then check each role's health and the logs for failed
submissions.

Once the new release has applied a migration, the previous servers refuse the
database, so a server rollback also restores the backup taken before the
upgrade. Submissions made since then are lost.

1. Stop every server and worker.
2. On the infra node, `./restore.sh broccoli-backup-<time>`.
3. Start the previous release's servers as above, then its workers.

## Worker Image Variants

Use the `-icpc` worker for normal contests. Use `-base` only when deriving a
custom image with your own toolchains. Use `-full` for open-format contests that
need Node.js, Rust, Go, Pascal, or Kotlin.
