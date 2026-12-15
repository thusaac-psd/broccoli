# Release Operations

Platform releases are cut from git tags matching `vX.Y.Z` or prerelease tags
such as `vX.Y.Z-rc.1`.

## Distribution

A release is one set of files, built once from a tag and published in two
places. Every install path uses the platform bundle, which carries every image,
so installing never pulls from a registry.

| Where                                        | What                                                       | For                                                |
| -------------------------------------------- | ---------------------------------------------------------- | -------------------------------------------------- |
| GitHub Release                               | The bundle, client downloads, `manifest.json`, checksums   | The canonical copy                                 |
| COS, `releases/<tag>/` in the release bucket | A byte-for-byte copy of the GitHub Release, plus `images/` | Hosts in mainland China, which cannot reach GitHub |
| GHCR                                         | The server and worker images                               | The bundle build; `docker pull` outside China      |

`release.yml` builds and publishes the GitHub Release, and
`mirror-release-cos.yml` copies the same files to COS in two steps: the files go
up while the bundle's smoke test runs, and their checksums (the files a host
looks for first) once the GitHub Release is published. Run that workflow by hand
with a tag to mirror a release again. Whichever copy a host downloads, check it
against the `.sha256` on GitHub.

The CI suite gates the publish job only. A tag on a master commit uses master's
own CI run of that commit: if the run is still going, the release waits for it
instead of starting the suite again, and it runs the suite itself only when
master's run failed or never ran. So a tag whose CI fails can still leave its
images on GHCR, but it never gets a GitHub Release.

The server binary compiles in a job of its own from the start of the run, while
the plugins and the downloads (the stress-test tool, and the studio capture
agent for Linux) build; the server image job then puts the binary, the plugins,
the web app and the downloads (which the server reads from `/srv/downloads`, a
directory per tool, at startup) together without compiling Rust. The worker
images start from the beginning too.

A release builds on what master has already built: the image builds read the
layers `images.yml` keeps in the registry (`broccoli-build-cache`), the client
builds restore the caches `release-clients.yml` saves on master, and the plugin
assets come from the archive master's CI cached (when master's Plugins job is
still running, the release waits for it). A tag on a commit that is not on
master builds all of these itself.

## Required GitHub Settings

`GITHUB_TOKEN`, which GitHub Actions provides, publishes the images to GHCR and
creates the GitHub Release. The publish job runs in a `release` environment, so
you can add reviewer approval there to gate it.

The COS mirror needs:

- Variables `COS_RELEASE_BUCKET` (a bucket kept only for releases, public read,
  private write, with global acceleration on) and `COS_RELEASE_REGION`.
- Secrets `COS_SECRET_ID` and `COS_SECRET_KEY`, for a CAM key allowed only
  `PutObject`, `DeleteObject` and the multipart-upload actions on that bucket.

Without them the `Mirror to COS` job fails at "Check the settings"; the GitHub
Release and the GHCR images are already published by then.

### Setting up the COS mirror

Do this once, in the Tencent Cloud console of the account that runs the
production servers.

1. **Bucket.** In COS, create a bucket named `broccoli-releases` in the same
   region as the servers (COS appends the account's APPID, giving
   `broccoli-releases-<APPID>`). Access: public read, private write. In the
   bucket's settings, turn on **global acceleration** (全球加速): the GitHub
   runner uploads from outside China through it.
2. **CAM key.** In CAM, create a sub-user with programmatic access only and
   attach a custom policy that allows only uploads and deletes in this bucket:

   ```json
   {
     "version": "2.0",
     "statement": [
       {
         "effect": "allow",
         "action": [
           "name/cos:PutObject",
           "name/cos:InitiateMultipartUpload",
           "name/cos:UploadPart",
           "name/cos:CompleteMultipartUpload",
           "name/cos:AbortMultipartUpload",
           "name/cos:ListMultipartUploads",
           "name/cos:ListParts",
           "name/cos:DeleteObject"
         ],
         "resource": [
           "qcs::cos:<region>:uid/<APPID>:broccoli-releases-<APPID>/releases/*"
         ]
       }
     ]
   }
   ```

3. **GitHub.** In the repository's Settings > Secrets and variables > Actions,
   set the variables `COS_RELEASE_BUCKET=broccoli-releases-<APPID>` and
   `COS_RELEASE_REGION=<region>` (for example `ap-beijing`), and the secrets
   `COS_SECRET_ID` and `COS_SECRET_KEY` from step 2.
4. **Billing alert.** The bucket is public read, so anyone with a URL can make
   the account pay for internet downloads (about 0.5 CNY/GB). Add a budget or
   traffic alert on COS.
5. Run **Mirror release to COS** by hand with the latest tag and check that its
   summary shows the download commands.

What it costs: storage is about 0.12 CNY/GB a month, an accelerated upload about
0.5 to 1.25 CNY/GB, so roughly 1 to 3 CNY a release, and keeping a release
(about 1.8 GB) costs about 0.2 CNY a month. The mirror keeps every final release
and the newest three release candidates (`KEEP_PRERELEASES` in the workflow); it
deletes older candidates after each upload. To roll back to a deleted candidate,
run the workflow by hand with its tag first. Servers in the bucket's region
download over Tencent's internal network for free; see
`release/docs/upgrade.md`. Check current prices in the COS pricing page before
relying on these.

## Release Checklist

1. Confirm `cargo test --workspace --locked` passes.
2. Confirm `pnpm build` passes.
3. Build and lint Dockerfiles in CI.
4. Push a candidate tag:

```bash
git tag v0.3.0-rc.1
git push origin v0.3.0-rc.1
```

5. If the `release` environment requires approval, approve it before the GitHub
   Release is published.
6. Rehearse the role topology below before marking the GitHub Release as
   non-prerelease.

## Production Topology

LAN and cloud deployments use the same roles. The network addresses and firewall
rules differ, but the service shape does not:

- Infra machine: PostgreSQL, Redis, and SeaweedFS object storage.
- Server machines: one `server` container per machine.
- Worker machines: one `worker` container per judge host.
- Optional gateway machine: Caddy load balancer across server machines.

Do not use `docker compose --scale worker=N` for production. Each worker needs a
stable unique `BROCCOLI__WORKER__ID`, isolated cgroup state, and its own host
CPU/memory budget.

## Manual Role Rehearsal

Use at least three fresh Linux+Docker VMs for the production rehearsal: one
infra node, one server node, and one worker node. Add a second server plus a
gateway node for the redundancy rehearsal.

For a guided terminal setup, run `./install.sh` without arguments. The installer
will ask for this machine's role and, on worker nodes, which worker image to
use. The scripted examples below are the non-interactive equivalent.

On the infra node:

```bash
tar -xzf broccoli-platform-v0.3.0-rc.1.tar.gz
cd broccoli-platform-v0.3.0-rc.1
BROCCOLI_INFRA_HOST=10.0.0.10 ./install.sh infra
docker compose -f docker-compose.infra.yaml ps
```

Record the generated values from `.env`:

- `BROCCOLI__DATABASE__URL`
- `BROCCOLI__MQ__URL`
- `BROCCOLI__AUTH__JWT_SECRET`
- `BROCCOLI_BOOTSTRAP_ADMIN_PASSWORD`
- `BROCCOLI__STORAGE__OBJECT_STORAGE__*`

On each server node, provide those values and run:

```bash
BROCCOLI__SERVER__ID=server-1 \
BROCCOLI__DATABASE__URL='postgres://postgres:...@10.0.0.10:5432/broccoli' \
BROCCOLI__MQ__URL='redis://:...@10.0.0.10:6379' \
BROCCOLI__AUTH__JWT_SECRET='...' \
BROCCOLI_BOOTSTRAP_ADMIN_PASSWORD='...' \
BROCCOLI__STORAGE__OBJECT_STORAGE__ENDPOINT='http://10.0.0.10:8333' \
BROCCOLI__STORAGE__OBJECT_STORAGE__ACCESS_KEY='...' \
BROCCOLI__STORAGE__OBJECT_STORAGE__SECRET_KEY='...' \
./install.sh server
curl -fsS http://127.0.0.1:3000/healthz
```

On each worker node, use the same infra and storage values:

```bash
BROCCOLI__WORKER__ID=worker-1 \
BROCCOLI__DATABASE__URL='postgres://postgres:...@10.0.0.10:5432/broccoli' \
BROCCOLI__MQ__URL='redis://:...@10.0.0.10:6379' \
BROCCOLI__STORAGE__OBJECT_STORAGE__ENDPOINT='http://10.0.0.10:8333' \
BROCCOLI__STORAGE__OBJECT_STORAGE__ACCESS_KEY='...' \
BROCCOLI__STORAGE__OBJECT_STORAGE__SECRET_KEY='...' \
./install.sh worker
docker compose -f docker-compose.worker.yaml ps
```

Node clocks do not need to agree. Servers keep wall time by the database clock:
each one measures its offset to Postgres every 30 to 60 s and serves contest
phases, token expiry, rate limits and the HTTP `Date` header from it. The queue
measures idle times and TTLs on the Redis clock, and workers compare no wall
clocks at all. A server whose own clock is more than a second off logs a warning
at boot, because its log timestamps are off by that much.

Every database connection sends a 60 s `statement_timeout` and server-side TCP
keepalives as startup options. A PgBouncer in front of Postgres rejects those
unless its `ignore_startup_parameters` lists `options`; otherwise set
`BROCCOLI__DATABASE__STATEMENT_TIMEOUT_SECS=0` and
`BROCCOLI__DATABASE__TCP_KEEPALIVES=false` on servers and workers and configure
the timeout on the Postgres role instead.

For server redundancy, add another server node with a different
`BROCCOLI__SERVER__ID`, then install a gateway:

```bash
BROCCOLI_UPSTREAMS='10.0.0.21:3000 10.0.0.22:3000' ./install.sh gateway
curl -fsS http://127.0.0.1/healthz
```

## Single-Host Rehearsal

The single-host role is only a packaging smoke or tiny demo path:

```bash
BROCCOLI_ADMIN_PASSWORD='replace-this-password' ./install.sh single-host
curl -fsS http://127.0.0.1:3000/healthz
```

Do not use this as the production reference architecture.

## Load Rehearsal

After infra, at least one server, and at least one worker are healthy, run a
small judged check (the same one `install.sh` runs on single-host installs),
then bounded load, through the server or gateway URL:

```bash
./stress-test/broccoli-stress-test \
  --url http://10.0.0.21:3000 \
  --admin-username admin \
  --admin-password "$BROCCOLI_BOOTSTRAP_ADMIN_PASSWORD" \
  --total 20 \
  --rate 5 \
  --concurrency 5 \
  --p95-budget-ms 60000

./stress-test/broccoli-stress-test \
  --url http://10.0.0.21:3000 \
  --admin-username admin \
  --admin-password "$BROCCOLI_BOOTSTRAP_ADMIN_PASSWORD" \
  --total 200 \
  --rate 10 \
  --concurrency 30 \
  --p95-budget-ms 20000 \
  --json
```

For a gateway rehearsal, use the gateway URL and restart one server node during
the test window. The request path should stay healthy through Caddy while the
remaining server receives traffic.

## Evidence To Keep

- `docker compose -f docker-compose.infra.yaml ps` from the infra node.
- `docker compose -f docker-compose.server.yaml ps` from each server node.
- `docker compose -f docker-compose.worker.yaml ps` from each worker node.
- `/healthz` result from every server and the gateway if present.
- Stress-test JSON output with VM sizes, server count, and worker count.
