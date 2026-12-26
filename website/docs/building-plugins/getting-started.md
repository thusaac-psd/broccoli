---
title: Getting started
sidebar_label: Getting started
sidebar_position: 1
---

# Getting started

A Broccoli plugin is a WebAssembly module that runs inside the Broccoli server,
plus an optional React bundle that runs in the web frontend. The backend module
reaches the platform through host functions for the database, configuration, and
logging, gated by the permissions it declares. This page builds a plugin end to
end, using the shipped `cooldown` plugin as the worked example.

## The contract

Your backend code runs as a sandboxed WASM module. It does not open sockets or
touch the filesystem. It talks to the host through declared host functions, and
its HTTP handlers return a JSON value, never a file or a stream. That is why a
plugin coordinates and stores data while anything binary, like a rendered PDF,
has to live in a separate native client. Knowing this up front saves you from
designing against the grain.

A plugin can add two kinds of behavior:

- Backend routes and hooks, written in Rust and compiled to WASM.
- Frontend components, written in React and mounted into named UI slots.

## Prerequisites

- Rust with the `wasm32-wasip1` target. A plugin scaffolded on its own gets a
  `rust-toolchain.toml` that selects stable Rust with that target. A plugin
  scaffolded inside a project that already pins a toolchain, such as the
  Broccoli repository, builds with that project's pin instead.
- The Broccoli CLI. The crate is `broccoli-dev-cli` and the installed binary is
  `broccoli-dev`.
- `pnpm`, if your plugin has a frontend.
- A running Broccoli server to upload to.

Install the CLI from a Broccoli checkout, or use `cli/broccoli-dev` from an
air-gap release bundle:

```bash
cargo install --path packages/dev-cli
```

## Scaffold a plugin

```bash
broccoli-dev plugin new my-plugin --full
```

Use `--backend`, `--frontend`, or `--full` to pick what gets generated. Without
one of those flags the command asks. The scaffold lands in `./my-plugin`; pass
`-o plugins/my-plugin` to create it elsewhere. The directory is always named
after the plugin, since a plugin's id is its directory's name, and the command
refuses any other.

The scaffold depends on the Broccoli SDKs through a local directory, so they
are never fetched from anywhere. `--sdk <DIR>` names it: the `packages/`
directory of a Broccoli checkout or the `sdk/` directory of a release bundle.
Without `--sdk` the CLI looks above the plugin directory, then above its own
executable, for either one. A plugin created inside a checkout uses that
checkout, as does a CLI built and run from one, and `cli/broccoli-dev` from a
bundle uses the bundle's `sdk/`. When none is found, the command stops and asks
for `--sdk`.

A frontend that is a member of the checkout's pnpm workspace depends on the web
SDK as `workspace:*`. Any other frontend needs the package as published, since
pnpm resolves the SDK's `catalog:` versions only inside the checkout's
workspace. From a bundle it depends on `sdk/web-sdk`, which is staged that way.
From a checkout, the scaffold runs `pnpm pack` on `packages/web-sdk` and
depends on the tarball it writes next to the frontend's `package.json`, so
build the web SDK first (`pnpm install`, then
`pnpm --filter @broccoli/web-sdk build`).

## Anatomy

Three files define a backend plugin.

### plugin.toml

The manifest. It names the plugin, declares what the backend may do, and maps
events and routes to exported functions. Here is the `cooldown` manifest, trimmed
to its backend:

```toml
name = "cooldown"
version = "0.1.0"
description = "Submission cooldown timer"

[server]
entry = "cooldown_plugin.wasm"
permissions = ["logger", "sql", "config:read"]

[[server.hooks]]
topic = "before_submission"
function = "check_cooldown"
scope = "resource"

[[server.routes]]
method = "GET"
path = "/api/plugins/cooldown/problems/{problem_id}/status"
problem = "{problem_id}"
handler = "get_cooldown_status_standalone"
```

- `entry` is the WASM filename the build produces.
- `permissions` gate host access. Without `sql` the database host functions are
  not available, and so on.
- With `sql`, the plugin's tables land in its own schema, and host tables are
  read-only to it. Contestant source, test data, program output and message
  bodies stay unreadable unless `[server.sql] read` names the columns, for
  example `read = ["submission.files"]`; the admin sees them when installing
  the plugin. See [Plugin database access](../internals/plugin-database.md).
- A hook subscribes a function to a platform event, here `before_submission`.
  With `scope = "resource"` (the default) it runs only where the plugin
  applies: in a contest or problem whose settings turn the plugin on, and in
  every contest of a type the plugin itself registered. With
  `scope = "global"` it runs for every submission on the server.
- A `before_submission` hook that reserves something for an attempt, such as
  a slot in a quota, releases it on `submission_attempt_abandoned`. The host
  sends that event in the background, as it answers the request, for an
  attempt that ends without a submission because a later hook rejected it, its
  insert failed or the request was dropped.
- A contest plugin lists in `[server] practice_contest_types` the contest
  types it registers that also judge practice, a submission to a problem
  outside any contest, for example `practice_contest_types = ["icpc"]`. Only
  such a type can be a problem's default contest type, and the host refuses a
  practice submission under any other (`PRACTICE_NOT_JUDGED`) before queuing
  it, so leave out a type whose judging needs a contest.
- A route maps an HTTP method and path to an exported function. `problem`
  names the path parameter that addresses a problem: the server checks the
  caller may read that problem before the handler runs and hands the handler
  its id. See [Routes](routes.md) for access rules, contests and errors.
- An optional `[bundle]` section says how release bundles ship the plugin.
  `mode = "default"` (the default) ships it and loads it. `mode = "optional"`
  ships it in `plugins-available/`, where operators enable it with
  `enable-plugin.sh`; use this for plugins only some events need.
  `mode = "none"` never ships it, for test fixtures.

### Cargo.toml

```toml
[package]
name = "cooldown-plugin"
version = "0.1.0"
edition = "2024"

[lib]
crate-type = ["cdylib", "rlib"]

[dependencies]
broccoli-server-sdk = { path = "../../packages/server-sdk", features = ["guest"] }
extism-pdk = "1.0"
serde = { version = "1.0", features = ["derive"] }
serde_json = "1.0"
```

The `cdylib` crate type produces the WASM module. The `guest` feature on
`broccoli-server-sdk` turns on the host function wrappers your code calls.

### src/lib.rs

Exported functions are marked with `#[plugin_fn]`. A route handler takes the
request as a string and returns a JSON string. `run_api_handler` decodes the
request and hands you a typed `Host` and `PluginHttpRequest`:

```rust
use broccoli_server_sdk::prelude::*;
use extism_pdk::{plugin_fn, FnResult};

#[plugin_fn]
pub fn get_cooldown_status_standalone(input: String) -> FnResult<String> {
    run_api_handler(&input, handle_status)
}

fn handle_status(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let user_id = req.require_user_id()?;
    let problem_id = req.problem_id()?;

    let eff = host.config.get_effective("cooldown", problem_id, None)?;

    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::json!({
            "enabled": eff.is_enabled,
            "user_id": user_id,
        })),
        per_viewer: false,
    })
}
```

The response `body` is a `serde_json` value. That is the JSON-only contract in
practice.

A hook returns a small JSON decision instead of an HTTP response. The cooldown
hook reads its config, checks the last submission time through `host.db`, and
returns either `{"action": "pass"}` or a rejection:

```rust
#[plugin_fn]
pub fn check_cooldown(input: String) -> FnResult<String> {
    let host = Host::new();
    let event: BeforeSubmissionEvent = serde_json::from_str(&input)?;

    let eff = host
        .config
        .get_effective("cooldown", event.problem_id, event.contest_id)?;
    if !eff.is_enabled {
        return Ok(serde_json::to_string(&serde_json::json!({"action": "pass"}))?);
    }

    // ... query host.db for seconds since the last submission ...

    Ok(serde_json::to_string(&serde_json::json!({"action": "pass"}))?)
}
```

## Build and install

```bash
broccoli-dev plugin build my-plugin
```

Because the manifest has a `[server]` section, the CLI runs
`cargo build --target wasm32-wasip1` and copies the artifact to the `entry` path
inside the plugin directory. Add `--release` for an optimized module. If the
manifest has a `[web]` section, the CLI also runs the frontend build, first
installing the frontend's dependencies when `node_modules` is missing;
`--install` runs the install command even when it exists. A server loads the
plugin from its plugins directory, or from an upload, which `plugin watch` does
for you.

## Build without internet access

A release bundle carries the SDKs in `sdk/`: `server-sdk/`, `broccoli-types/`
and a packed, built `web-sdk/`, plus `vendor/`, every crates.io crate a
scaffolded backend needs. `cli/broccoli-dev` in the air-gap bundle finds
`sdk/` on its own; another `broccoli-dev` takes `--sdk <bundle>/sdk`. Then
tell cargo to read crates from `vendor/`:

```bash
<bundle>/cli/broccoli-dev plugin new my-plugin
mkdir -p my-plugin/.cargo
sed 's|^directory = "vendor"|directory = "<bundle>/sdk/vendor"|' \
  <bundle>/sdk/.cargo/config.toml > my-plugin/.cargo/config.toml
CARGO_NET_OFFLINE=true broccoli-dev plugin build my-plugin --install
```

Write `<bundle>` as an absolute path. The `wasm32-wasip1` target must already
be installed for the toolchain. A frontend's build tools (`tsdown`,
`tailwindcss`, `typescript`) still come from npm, so build a frontend where a
registry or a LAN mirror is reachable.

## Iterate against a running server

Sign in once, then watch the directory. The CLI rebuilds on every edit and
uploads the new bundle, replacing what the server publishes under the plugin's
id. A failed build or upload waits for your next edit instead of retrying:

```bash
broccoli-dev login --server http://localhost:3000
broccoli-dev plugin watch my-plugin --server http://localhost:3000
```

`broccoli-dev login` stores credentials in `credentials.json` in the `broccoli`
folder of your platform's config directory (`~/.config/broccoli` on Linux) and
prints the exact path. On a machine without a browser, save a token copied from
the web UI with `broccoli-dev login --server <URL> --token <TOKEN>`. You can
override the saved login with `BROCCOLI_URL` and `BROCCOLI_TOKEN`, or with
`--server` and `--token` on `plugin watch`. Uploading needs the `plugin:manage`
permission and a server with plugin uploads switched on.

## Where to go next

- The host surface lives behind `host`. Use `host.db` with the `Params` builder
  for parameterized SQL, `host.config.get_effective` for layered configuration,
  and `host.log` for logging.
- Declare a `[config.<namespace>]` block in `plugin.toml` to get a settings form
  in the admin UI, scoped to a problem, a contest, or a contest problem. See
  [Configuration](./configuration.md).
- Mount frontend components into named slots with the web SDK. See the
  `[web]` and `[[web.slots]]` sections of a full plugin manifest. For work that
  waits on a contest's staff, put an `AttentionItem` from
  `@broccoli/web-sdk/ui` in the `contest-overview.attention` slot, and render
  nothing while nothing waits.
