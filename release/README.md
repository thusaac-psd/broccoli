# Broccoli Platform Bundle

This bundle contains the Broccoli server image, base/ICPC/full worker images,
PostgreSQL, Redis, optional SeaweedFS object storage, Caddy, default plugins,
the role-aware installer, and the stress-test smoke binary.

## Pick a Path

| Your setup                                         | Use                                                                        |
| -------------------------------------------------- | -------------------------------------------------------------------------- |
| One machine, for a small contest                   | `./install.sh infra server worker` (below)                                 |
| Separate infra, server and judge machines on a LAN | the roles below, one per machine                                           |
| Several servers behind one address, HTTP or HTTPS  | add a `gateway` ("Several servers behind a gateway")                       |
| A venue with no internet that needs HTTPS          | the air-gap bundle: [docs/airgap-deployment.md](docs/airgap-deployment.md) |
| Machines with no Docker (live-boot lab PCs)        | the native bundle (`release/native/README.md` in the repo)                 |

Every machine needs Docker Engine with the Compose plugin, `gzip`, `openssl` and
`curl`. Nothing is downloaded during an install: the images come from this
bundle's `images/` directory.

## Roles

- `infra`: PostgreSQL, Redis and SeaweedFS object storage, on one machine.
- `server`: one Broccoli server (web app and API, port 3000) per machine.
- `worker`: one judge per machine. Add machines to judge faster.
- `gateway`: optional Caddy in front of several servers, with HTTPS when it has
  a domain.
- `single-host`: everything in one Compose project, for demos and release
  rehearsals.

## One Machine

```bash
./install.sh infra server worker
```

Each role asks only what it cannot work out, shows the settings it will use
(press `e` to edit them first), starts, waits until it is healthy, and then
prints what to do next: the address to open, the admin username, and where the
generated admin password is (`BROCCOLI_BOOTSTRAP_ADMIN_PASSWORD` in
`.env.server`). Judging on the server's machine shares its CPUs; for a contest
of any size, put workers on machines of their own.

## Several Machines

1. On the infra machine: `./install.sh infra`. It writes `connection.env` and
   `server-secrets.env`.
2. Copy `connection.env` into the bundle directory on every server and worker
   machine, and `server-secrets.env` on server machines only (it holds the
   database and admin passwords).
3. On each server machine: `./install.sh server`.
4. On each judge machine: `./install.sh worker` (or
   `./contest/bring-up-worker.sh` for a fleet, non-interactive).

Keep the infra ports (5432, 6379, 8333) open to the servers and workers and
closed to contestants. Infra picks this machine's first address for the others
to use, and says so when it has several; set `BROCCOLI_INFRA_HOST` to choose.

The storage menu offers `object_storage` (SeaweedFS, the default, for any
contest) and `database` (blobs in PostgreSQL: a demo with no S3 only, since
every blob fetch holds a database connection). The worker image menu offers
`icpc` (C, C++, Java, Python), `full` (also Node.js, Go, Rust, Pascal, Kotlin),
`base` (for your own derived image, `examples/Dockerfile.worker.custom`) or a
custom tag.

Nodes do not need synchronized clocks: servers keep time by the database clock
(see
[docs/operator-runbook.md](docs/operator-runbook.md#time-on-an-offline-lan)).

Each role runs as its own Compose project
(`COMPOSE_PROJECT_NAME=broccoli-<role>` in its env file), so roles on one host
get separate networks, just as they would on separate machines. A role's
volumes, including the database, are named after its project, so keep the name
unchanged once the role is running.

Re-running `./install.sh <role>` is safe: it keeps the env file and its secrets,
takes changed settings from `connection.env` and `server-secrets.env`, and
restarts only what changed.

## Several Servers Behind a Gateway

Install the gateway on a machine of its own, naming the servers:

```bash
BROCCOLI_UPSTREAMS='10.0.0.21:3000 10.0.0.22:3000' ./install.sh gateway
```

Add `BROCCOLI_DOMAIN=judge.example.com` to serve HTTPS with a Let's Encrypt
certificate, once DNS points at the gateway and ports 80 and 443 are open
([docs/tls-with-caddy.md](docs/tls-with-caddy.md)).

Each server must then trust the gateway's address for `X-Forwarded-For`;
otherwise every contestant's login counts against the gateway's single rate
limit. The gateway install prints the command to run on each server, for
example:

```bash
BROCCOLI_GATEWAY_HOSTS='10.0.0.5' ./install.sh server
```

This sets `BROCCOLI__SERVER__TRUSTED_PROXIES` to exactly those addresses, also
on a server that is already installed. A server on the gateway's own machine
sees the gateway's Docker bridge address rather than its LAN address, so the
printed command would not cover it; the gateway install warns when an upstream
is on its own machine.

## Upgrades, Hotfixes and Rollbacks

- A new release: extract the new bundle, copy each role's env file (and
  `connection.env`, plus `server-secrets.env` on servers) into it, and run
  `./install.sh <role>` there. It loads the new images and points the env file
  at them. Read [docs/upgrade.md](docs/upgrade.md) first: back up with
  `./backup.sh`, and check whether the release rolls server by server or needs
  every server stopped.
- A fix to the server between releases: `./hotfix.sh` rolls one image onto every
  server node over SSH, one node at a time
  ([docs/upgrade.md](docs/upgrade.md#hotfixes)).
- Going back: `./hotfix.sh --rollback` after a hotfix, or the "Rollback" section
  of [docs/upgrade.md](docs/upgrade.md#rollback) after an upgrade.

## Optional Plugins

Plugins for particular events, such as the Codelink contest formats, ship in
`plugins-available/` and load only once enabled. Enable them at install time:

```bash
BROCCOLI_PLUGINS="codelink-qualifier codelink-bracket" ./install.sh server
```

or on a running install:

```bash
./enable-plugin.sh codelink-qualifier codelink-bracket
```

The node's env file remembers them (`BROCCOLI_PLUGINS`), so an upgrade to a
newer bundle enables them again.

Run `./enable-plugin.sh` with no arguments to list the optional plugins. Enable
a plugin on every server node first, then select **Reload All** once: it reaches
every server replica within a few seconds, not only the one that served the
click. A replica that is missing an enabled plugin, or failed to load one, keeps
retrying and reports `"plugins": "degraded"` in `/healthz`; the admin Plugins
page shows which server and why.

To install or update a plugin without touching the nodes, select **Upload
plugin** on the admin Plugins page and choose a `.tar.gz` archive with one
top-level folder named after the plugin id. The page shows the version and the
host permissions the plugin requests before you publish. The archive is stored
in the shared blob storage and every server loads it within a few seconds, from
its own writable `plugin_cache` volume; the bundle's `./plugins` stays
read-only. An uploaded version takes precedence over a bundled copy of the same
plugin, and the Plugins page shows each plugin's source. **Remove upload** in a
plugin's details returns every server to the bundled version, or removes the
plugin when there is none. Workers run no plugin code, so uploads never need to
reach them.

For locked-down venues, set `BROCCOLI__PLUGIN__UPLOADS_ENABLED=false` in every
server's `.env`: uploads are refused, and a server refuses to run a previously
uploaded version, so only bundled plugin code runs. See
`docs/operator-runbook.md` for the details.

## Files

- `install.sh`: the role installer. `./install.sh` with no role asks for one.
- `docker-compose.<role>.yaml.template`: each role's services; `install.sh`
  copies the role's template to `docker-compose.<role>.yaml`.
- `.env.<role>.example`: the settings each role needs; every other setting is in
  `docs/configuration-reference.md`. `install.sh` writes the real `.env.<role>`.
- `connection.env`, `server-secrets.env`: written by the infra (or single-host)
  install, for the other machines (see "Several Machines").
- `hotfix.sh`: rolls a server image onto the server nodes over SSH
  (`examples/hotfix.env.example` describes the nodes).
- `enable-plugin.sh`: enables optional plugins on a server node.
- `backup.sh`, `restore.sh`: back up the infra node's database, uploaded files
  and settings, and put them back, on the same machine or a new one
  ([docs/upgrade.md](docs/upgrade.md#backups)).
- `contest/`: offline contest helpers: problem export/import and worker bring-up
  (see `contest/README.md`).
- `images/`: the server, worker, PostgreSQL, Redis, SeaweedFS and Caddy images.
- `plugins/`: plugins loaded by default. `plugins-available/`: optional plugins,
  loaded once enabled.
- `stress-test/`: the load and smoke test client (`stress-test/README.md`).
- `tools/`: native programs some plugins run beside the platform, such as the
  studio media relay.
- `sdk/`: the plugin SDKs and the crates.io crates a plugin backend needs, for
  `broccoli-dev plugin new --sdk <bundle>/sdk` with no internet (see the plugin
  getting-started guide, "Build without internet access").
- `docs/`: upgrade, HTTPS, configuration and operations guides.
- `examples/`: the gateway's Caddyfile, a custom worker image, hotfix settings
  and sample problems.
- `THIRD-PARTY-NOTICES.md`, `FFMPEG-LICENSE.txt`: the licences of the
  third-party programs the bundle hands out.
