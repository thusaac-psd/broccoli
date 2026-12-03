---
name: broccoli-isolate-suites
description:
  Use to run the suites that judge real programs under isolate (the worker's
  isolate suite and the server e2e tests marked ignored) in a privileged
  container, with nothing installed on the host. Run it after any change to the
  worker, the sandbox, operations or judging.
---

# Run the isolate suites in a privileged container

CI runs these in the two `Sandbox (isolate, …)` jobs. Locally, a privileged container
holds isolate, the toolchains the tests compile with, and a private Docker
daemon for testcontainers, so the host needs only:

- Linux with cgroup v2: `stat -fc %T /sys/fs/cgroup` prints `cgroup2fs`.
- Docker.

Behind a restricted network, point apt, rustup, cargo and npm at your mirrors
through their usual environment variables or config files.

## 1. Build the image (once)

Write these two files to a scratch directory outside the repository. The isolate
tag, `num_boxes` and the uid range are the ones `Dockerfile.worker` and
`.github/actions/setup-isolate` use; the Node and pnpm versions are
`package.json`'s `engines.node` and `packageManager`.

```dockerfile
# Dockerfile
FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl git xz-utils libcap-dev libsystemd-dev libseccomp-dev \
      pkg-config make gcc g++ python3 default-jdk-headless cmake clang libclang-dev \
      libssl-dev docker.io docker-cli procps && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo PATH=/usr/local/cargo/bin:$PATH
# rust-toolchain.toml installs the pinned nightly on the first cargo call.
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain none
ARG NODE_VERSION=24.14.0
ARG PNPM_VERSION=10.33.0
RUN curl -fsSL "https://nodejs.org/dist/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-x64.tar.xz" \
      | tar -xJ -C /usr/local --strip-components=1 && npm i -g "pnpm@${PNPM_VERSION}"
ARG ISOLATE_VERSION=v2.0
RUN git clone --depth 1 --branch "$ISOLATE_VERSION" https://github.com/ioi/isolate.git /tmp/isolate \
 && make -C /tmp/isolate install && rm -rf /tmp/isolate \
 && sed -i -e 's/^#\? *num_boxes *=.*/num_boxes = 10000/' \
           -e 's/^#\? *first_uid *=.*/first_uid = 1900000000/' \
           -e 's/^#\? *first_gid *=.*/first_gid = 1900000000/' /usr/local/etc/isolate
COPY entrypoint.sh /entrypoint.sh
ENTRYPOINT ["sh", "/entrypoint.sh"]
```

The entrypoint delegates the cgroup subtree the way
`docker-entrypoint-worker.sh` does, then starts a private dockerd:

```sh
# entrypoint.sh
set -eu
R=/sys/fs/cgroup; P=$R/isolate; W=$P/worker
mkdir -p "$P" "$W" /run/isolate
while read -r pid; do echo "$pid" > "$P/cgroup.procs" 2>/dev/null || true; done < "$R/cgroup.procs"
for c in memory cpu pids; do echo "+$c" > "$R/cgroup.subtree_control"; done
while read -r pid; do echo "$pid" > "$W/cgroup.procs" 2>/dev/null || true; done < "$P/cgroup.procs"
for c in memory cpu pids; do echo "+$c" > "$P/cgroup.subtree_control"; done
echo "$P" > /run/isolate/cgroup
(dockerd > /var/log/dockerd.log 2>&1 &)
for i in $(seq 60); do docker info > /dev/null 2>&1 && break; sleep 1; done
# Optional: images saved with `docker save` (postgres:17-alpine, redis:7-alpine).
for f in /images/*.tar; do [ -f "$f" ] && docker load -q -i "$f"; done
exec "$@"
```

```bash
docker build -t broccoli-isolate-test <scratch-dir>
```

## 2. Run the suites

From the repository root. The named volumes keep the toolchain, crates, build
and images between runs.

```bash
docker run --rm --privileged --cgroupns=private \
  -v "$PWD:/src" -v broccoli-cargo-registry:/usr/local/cargo/registry \
  -v broccoli-rustup:/usr/local/rustup -v broccoli-target:/src/target \
  -v broccoli-dockerd:/var/lib/docker -v broccoli-box-ids:/var/lib/broccoli/box-ids \
  -e BROCCOLI__WORKER__BOX_ID_LOCK_DIR=/var/lib/broccoli/box-ids -w /src broccoli-isolate-test \
  bash -lc 'pnpm install --frozen-lockfile && ./scripts/build-plugins.sh &&
    cargo test -p worker --locked --test worker_isolate_sandbox -- --ignored --test-threads=1 &&
    E2E_SANDBOX_BACKEND=isolate cargo test -p server --locked --test e2e -- --ignored --test-threads=1'
```

Narrow to one test by appending its name after `--ignored`. Add `--cpus` and
`--memory` to fit the machine.

## Pitfalls

1. Run the tests as the container's main command, never through `docker exec`:
   once the root cgroup has controllers enabled, a process added to it breaks
   cgroup v2's no-internal-processes rule.
2. `--cgroupns=private` is required; without it the entrypoint writes to the
   host's cgroup tree.
3. One such container per host at a time. Box uids (`first_uid + N`) are
   host-wide and `RLIMIT_NPROC` counts per uid across the kernel; for the same
   reason a `prlimit --nproc=1` probe as `nobody` fails while any `nobody`
   process runs on the host. The in-process e2e workers lock their box ids as a
   worker does: in a container on isolate they refuse to start unless
   `BROCCOLI__WORKER__BOX_ID_LOCK_DIR` names a mounted directory. Mount the same
   volume in every container on the host that judges on isolate, worker
   containers included, so their box ids never overlap. `E2E_SANDBOX_BACKEND`
   left unset selects isolate on Linux; set it to `mock` for a run that must
   stay off isolate's boxes.
4. `--test-threads=1`: box ids are shared by every test.
5. isolate deletes special files inside a box before every `--run`, so a FIFO
   that joins two steps is a declared channel outside the box, never a file in
   it.
6. The `utoipa-swagger-ui` build script downloads Swagger UI. Offline, set
   `SWAGGER_UI_DOWNLOAD_URL=file:///path/to/swagger-ui.zip`: a zip whose top
   directory holds `dist/` (the version is in that crate's `build.rs`; the
   `swagger-ui-dist` npm package of that version, repacked under
   `swagger-ui-<version>/dist/`, works).
7. Testcontainers reach their containers on `127.0.0.1`: dockerd runs in the
   test container's own network namespace.
