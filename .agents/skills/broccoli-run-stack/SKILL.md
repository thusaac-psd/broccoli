---
name: broccoli-run-stack
description:
  Use to run the whole Broccoli stack locally (Postgres, Redis, SeaweedFS,
  server, worker, web app) and confirm a change works in the running app, not
  only in tests. Covers the mock sandbox for machines without isolate.
---

# Run the full stack locally

Every step is a command; run them from the repository root. The services bind to
loopback only.

## 1. Dependencies

```bash
docker compose up -d                 # Postgres :5433, Redis :6379, SeaweedFS :8333
[ -f config/config.toml ] || cp config/config.example.toml config/config.toml
pnpm install
pnpm --filter @broccoli/web-sdk build
./scripts/build-plugins.sh           # every plugin's WASM and frontend
```

The example config needs no edits for local work. Every key can also be set as
an environment variable with the `BROCCOLI__` prefix
(`BROCCOLI__DATABASE__URL`).

## 2. Server

```bash
BROCCOLI__BOOTSTRAP__ADMIN_USERNAME=admin \
BROCCOLI__BOOTSTRAP__ADMIN_PASSWORD=admin-password-123 \
cargo run -p server
```

Boot applies pending migrations and loads the plugins under `./plugins`. It
listens on `http://127.0.0.1:3000`. Check it:

```bash
curl -fsS http://127.0.0.1:3000/livez      # the process serves
curl -fsS http://127.0.0.1:3000/readyz     # ready for traffic (plugins loaded)
curl -fsS http://127.0.0.1:3000/healthz    # deep check: database, Redis, storage
```

## 3. Worker

With isolate installed (Linux, cgroup v2), `just worker`. Without it (macOS),
`just up-worker` runs the worker image, isolate included, in a privileged
container on the compose network (the `worker` profile); it shares the database,
Redis and blob store with the server on the host. For a quick check without
building that image, run the mock sandbox, which runs programs unsandboxed and
is for local checks only:

```bash
cargo build -p broccoli-compare
BROCCOLI__WORKER__SANDBOX_BACKEND=mock cargo run -p worker
```

A worker that lacks a platform tool stays live but takes no work, and
submissions wait `Queued`; its heartbeat names what is missing (admin, System).

## 4. Web app

```bash
pnpm --filter @broccoli/web dev      # http://localhost:5173
```

Sign in as the bootstrap admin. To see the change, use the page it touches; to
capture it, follow the `broccoli-web-screenshots` skill.

## 5. Drive it from the command line

```bash
TOKEN=$(curl -fsS -X POST http://127.0.0.1:3000/api/v1/auth/login \
  -H 'content-type: application/json' \
  -d '{"username":"admin","password":"admin-password-123"}' | jq -r .token)
curl -fsS -H "authorization: Bearer $TOKEN" http://127.0.0.1:3000/api/v1/auth/me
```

The full API is in the OpenAPI document: `cargo run -p server -- --openapi`.

## Realistic data

An empty stack hides what a real contest shows (long lists, hundreds of teams,
old submissions). To look at a change against real data, restore a contest's
database dump into the local Postgres before starting the server, and copy its
object store into the local SeaweedFS if the pages read test data or sources:

```bash
docker compose exec -T db pg_restore -U postgres -d broccoli --clean --if-exists --no-owner < contest.dump
```

The server migrates an older dump at boot. Never point a local stack at a
production database.

## Stop and reset

```bash
docker compose down        # keep the data
docker compose down -v     # drop the databases and blobs too
```
