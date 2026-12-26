# Configuration Reference

A contest needs only what a node cannot work out for itself: where the database,
Redis and object storage are, and the secrets. `install.sh` asks for those and
writes them to the role's env file. Everything else is derived from the machine
and the request, or has a default that suits a contest.

Every setting reads from the config file as `section.key` or from the
environment as `BROCCOLI__SECTION__KEY`, and the environment wins. The server
and the worker find the config file the same way: `BROCCOLI_CONFIG` names it
without its extension (`/srv/broccoli/config/worker` reads `worker.toml`) and
the binary refuses to start when that file is missing; unset, they read
`config/config.toml` from the working directory when it exists. In a Compose
deployment, add an override to the role's env file (`.env.server`,
`.env.worker`, ...) and restart the role: the whole env file reaches the
container. A single-host install keeps every secret in `.env.single-host`, which
no container gets whole; its overrides go in `.env.single-host.server` and
`.env.single-host.worker`. A key no Broccoli binary reads, for example one that
has been removed or is misspelled, is logged at boot as
`Ignoring an unknown configuration key` and has no effect. So is an environment
variable shaped like a setting but with one underscore after the prefix
(`BROCCOLI_WORKER__TOOLS__DIR`): settings take two. A server key given to a
worker, or the other way round, is ignored without a warning, so one config file
can serve both.

## Required

| Setting                                                                    | Server         | Worker         | What it is                                   |
| -------------------------------------------------------------------------- | -------------- | -------------- | -------------------------------------------- |
| `database.url`                                                             | yes            | database blobs | Postgres URL of the app role (see below)     |
| `mq.url`                                                                   | yes            | yes            | Redis URL                                    |
| `auth.jwt_secret`                                                          | yes            |                | Token signing key, at least 32 bytes         |
| `bootstrap.admin_username`, `bootstrap.admin_password`                     | first boot     |                | The first admin account                      |
| `storage.backend`                                                          | yes            | yes            | `object_storage`, `database` or `filesystem` |
| `storage.object_storage.endpoint`, `.access_key`, `.secret_key`, `.bucket` | object storage | object storage | The S3 store                                 |

A worker reaches the database only to keep blobs there
(`storage.backend = "database"`): it keeps its step cache in Redis and reads the
platform clock through Redis as the servers relay it, so with object storage it
needs no `database.url` and no database credentials.

A required setting has no default: when one is missing, or `auth.jwt_secret` is
shorter than 32 bytes, the binary exits at once with the name of the setting and
its environment variable. At boot a node waits for Postgres and Redis, logging
each attempt with the URL (password redacted) and the cause, and exits instead
when the answer is one no retry fixes, such as a rejected password or a missing
database.

### The database role

`database.url` logs in as the app role: a role with `LOGIN` and `CREATEROLE` and
no other attribute, which owns the database. It must not be a superuser. The
server creates the database's plugin group role and, for each plugin that runs
SQL, a login role and a schema of its own, so plugin SQL runs with that plugin's
rights only. The superuser only initializes the database. The installers, the
Docker templates and the airgap bundle create the app role as `BROCCOLI_DB_USER`
(default `broccoli`) with the password `BROCCOLI_DB_PASSWORD`. For a database
you provision yourself:

```sql
CREATE ROLE broccoli LOGIN CREATEROLE PASSWORD '...';
CREATE DATABASE broccoli OWNER broccoli;
```

`pg_hba.conf` must admit the plugin roles on the server's address as well as the
app role. They are members of the database's plugin group role, which
`server --plugin-group-role <database>` prints, so one line covers them:

```bash
echo "host broccoli +$(server --plugin-group-role broccoli) 10.0.0.0/24 scram-sha-256" \
  >> /etc/postgresql/17/main/pg_hba.conf
```

Without `CREATEROLE` the server boots, but plugin SQL fails with 503.

## Derived

These have no setting.

| What                                                          | How                                                                                                                                                                                                                                                                                                          |
| ------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Wall time (contest phases, token expiry, rate limits, `Date`) | The database clock, sampled every 30 to 60 s                                                                                                                                                                                                                                                                 |
| Server database pools                                         | Handlers: 4 per CPU, 16 to 40. Plugin host functions: one per plugin CPU token, 4 to 16. Plugin SQL: one per token, 2 to 12, shared by every plugin's own pool, plus 8 kept while plugin calls use them. Shrunk at boot to the server's share of `max_connections` (see Database connections in the runbook) |
| Worker database pool (database blobs only)                    | `worker.max_concurrency` + 2                                                                                                                                                                                                                                                                                 |
| Claim loop                                                    | Notification driven, with a 1 s fallback tick and 32 rows per statement                                                                                                                                                                                                                                      |
| In-flight cap per server                                      | 8 per live worker slot, at least 256                                                                                                                                                                                                                                                                         |
| Queue cap (queued units at which new submissions get 503)     | 200 per live worker slot, at least 5000                                                                                                                                                                                                                                                                      |
| `Secure` session cookie                                       | Set when the request arrived over HTTPS, as a trusted proxy reports it                                                                                                                                                                                                                                       |
| Log format                                                    | `pretty` on a terminal, JSON otherwise                                                                                                                                                                                                                                                                       |
| Server and worker IDs                                         | From the machine ID (`install.sh` writes them)                                                                                                                                                                                                                                                               |

## Advanced overrides

Leave these alone unless a measurement says otherwise.

### Server (`server.*`)

| Setting                                                                                         | Default               | Effect                                                                                                                                                                                    |
| ----------------------------------------------------------------------------------------------- | --------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `host`, `port`                                                                                  | `127.0.0.1`, `3000`   | Listen address                                                                                                                                                                            |
| `id`                                                                                            | from the machine ID   | This replica's identity: its reply stream and the in-flight work it owns. Unique per replica, including two replicas on one host; a second live replica with the same id refuses to start |
| `public_base_url`                                                                               | from the request      | Origin for links the server hands out                                                                                                                                                     |
| `trusted_proxies`                                                                               | none                  | CIDRs whose `X-Forwarded-*` headers are trusted (`install.sh` sets the gateway)                                                                                                           |
| `cors.allow_origins`, `cors.max_age`                                                            | none, `3600`          | Cross-origin frontend                                                                                                                                                                     |
| `max_queued_submissions`                                                                        | derived               | A fixed queue cap; `0` turns it off                                                                                                                                                       |
| `dispatcher_semaphore_enabled`, `dispatcher_concurrency`, `dispatcher_admission_queue_max`      | `true`, `16`, `1000`  | In-process dispatch admission; the queue is above the in-flight floor so the in-flight cap governs                                                                                        |
| `dispatcher_lease_steal_enabled`                                                                | `true`                | Servers take over the in-flight work of a server that stopped renewing its leases                                                                                                         |
| `lease_ttl_secs`, `lease_refresh_interval_secs`, `steal_scan_interval_secs`, `steal_batch_size` | `60`, `10`, `15`, `8` | Lease recovery timing; `steal_batch_size` is rows per steal transaction, and a scan repeats them until it has taken every lapsed unit                                                     |
| `max_dispatch_retries`, `max_system_error_retries`                                              | `5`, `10`             | Retry budgets; a system error the platform caused (the queue unreachable or losing an operation) spends neither                                                                           |
| `cancel_primitive_enabled`                                                                      | `false`               | Redis-backed operation cancellation                                                                                                                                                       |
| `claim_fiber_enabled`                                                                           | `true`                | Turn off to stop a server from dispatching while debugging                                                                                                                                |
| `plugin_timer_tick_interval_secs`, `plugin_timer_batch`, `plugin_timer_max_attempts`            | `1`, `64`, `5`        | Plugin timer delivery                                                                                                                                                                     |
| `batch_max_age_secs` (top level)                                                                | `7200`                | Age at which an unfinished evaluate batch is reaped                                                                                                                                       |

### Database (`database.*`)

| Setting                  | Default | Effect                                                                                                                                                                                                                                                                 |
| ------------------------ | ------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `statement_timeout_secs` | `60`    | Per-statement timeout; `0` turns it off                                                                                                                                                                                                                                |
| `tcp_keepalives`         | `true`  | Behind a PgBouncer, set this to `false` and `statement_timeout_secs` to `0`: the server then sends no startup options and stops a plugin statement cut at its deadline by cancelling its backend. The rest of a PgBouncer setup is in the runbook's _Behind PgBouncer_ |

### Accounts and submissions

| Setting                                                      | Default    | Effect                                                                                                                                                                                                                                                                          |
| ------------------------------------------------------------ | ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `auth.login_failure_limit`, `auth.login_failure_window_secs` | `10`, `60` | Failed sign-ins per account and client address in any window, counted across every server; `0` turns the quota off                                                                                                                                                              |
| `bootstrap.reset_admin`                                      | `false`    | Reset the bootstrap admin on the next boot (see the runbook)                                                                                                                                                                                                                    |
| `submission.max_size`                                        | 2 MiB      | Largest source upload                                                                                                                                                                                                                                                           |
| `submission.rate_limit_per_minute`                           | `600`      | Submissions and code runs per user per minute, counted across every server in Redis, an abuse guard nobody typing reaches; contest attempt limits belong to the `submission-limit` and `cooldown` plugins; `0` turns it off. While Redis is down the check admits every request |

### Queue (`mq.*`)

| Setting                                                          | Default              | Effect                                                        |
| ---------------------------------------------------------------- | -------------------- | ------------------------------------------------------------- |
| `enabled`                                                        | `true`               | Run without Redis (development only)                          |
| `operation_queue_name`                                           | `operation_tasks`    | Prefix of every queue key                                     |
| `dlq.max_retries`, `dlq.base_delay_ms`, `dlq.max_delay_ms`       | `3`, `1000`, `60000` | Dead-letter retry policy                                      |
| `dlq.stuck_job_timeout_secs`, `dlq.stuck_job_scan_interval_secs` | `21600`, `60`        | Stuck-job detection                                           |
| `dlq.max_idle_secs`                                              | `3600`               | Takes back work that starts or finishes nothing for this long |
| `dlq.retry_cleanup_interval_secs`, `dlq.retry_max_age_secs`      | `300`, `7200`        | Retry bookkeeping                                             |

### Storage (`storage.*`)

| Setting                                                                         | Default                           | Effect                                                    |
| ------------------------------------------------------------------------------- | --------------------------------- | --------------------------------------------------------- |
| `data_dir`                                                                      | `./data`                          | Filesystem backend root                                   |
| `max_blob_size`                                                                 | 2 GiB                             | Largest stored blob                                       |
| `object_storage.region`, `object_storage.path_style`, `object_storage.temp_dir` | `us-east-1`, `false`, system temp | S3 details (`install.sh` sets `path_style` for SeaweedFS) |

### Worker (`worker.*`, `storage.cache_*`)

| Setting                                                                                                                                                             | Default                               | Effect                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `id`                                                                                                                                                                | from the machine ID                   | This worker's identity in the worker list and its private task stream. Unique per worker, including two workers on one host                                                                                                                                                                                                                                                                                                                                                                                                         |
| `max_concurrency`                                                                                                                                                   | `1`                                   | Keep at 1: see Capacity Planning in the runbook. Scale by adding worker machines                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `sandbox_backend`, `isolate_bin`, `enable_cgroups`, `allow_insecure_no_cgroups`                                                                                     | `isolate`, `isolate`, `true`, `false` | Sandbox                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `box_id_lock_dir`                                                                                                                                                   | system temp                           | One lock file per isolate box id; every worker container on one host must mount the same volume here. A worker in a container with `isolate` refuses to start when it is unset or not a mount (see below)                                                                                                                                                                                                                                                                                                                           |
| `isolate_config`                                                                                                                                                    | `/usr/local/etc/isolate`              | Read for `num_boxes`, the box ids every worker on the host shares                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `metrics_addr`                                                                                                                                                      | `0.0.0.0:9091`                        | Prometheus `/metrics` bind; one port per worker on a host                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `tools.dir`                                                                                                                                                         | derived                               | Platform tools such as `broccoli-compare` and `broccoli-source-guard`. Unset, the first of `tools/` beside the worker binary, `../../tools` from it (the native bundle) and the binary's own directory (a cargo build) that holds `broccoli-compare`. A worker without one logs it at boot, lists it as missing on the System page and takes no judging work until it is in place, so submissions wait for a worker that has it; only the names of the platform tools (`broccoli-compare`, `broccoli-source-guard`) resolve from it |
| `cache_leader_election_enabled`, `cache_leader_ttl_secs`, `cache_leader_heartbeat_interval_secs`, `cache_follower_poll_interval_ms`, `cache_follower_max_wait_secs` | `true`, `60`, `5`, `250`, `30`        | Test data download coordination between workers on one host                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `storage.cache_dir`, `storage.max_cache_size`                                                                                                                       | `./data/cache`, 32 GiB                | Local test data cache                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |

Isolate box `N` runs as host uid `first_uid + N`, so worker containers on one
host that lock their box ids in private directories judge in the same boxes: a
program's exec then fails with EAGAIN while another container runs one in that
box, and the worker reports `guest exec failed with EAGAIN` and warns that the
box keeps failing. A worker in a container with the `isolate` sandbox therefore
refuses to start unless `box_id_lock_dir` is set and lies on a mount of its own.
The shipped compose templates mount the `worker_box_ids` volume at
`/var/lib/broccoli/box-ids`. The check cannot tell two different volumes apart,
so mount the same host directory or named volume in every worker container on
the host. Native workers share the host's temp dir and need no setting.

### Logs and tracing (`observability.*`)

| Setting                              | Default         | Effect                                     |
| ------------------------------------ | --------------- | ------------------------------------------ |
| `log_format`                         | `auto`          | `json` or `pretty` to force one            |
| `log_filter`                         | `info`          | `tracing` filter; `RUST_LOG` wins when set |
| `otlp.endpoint`, `otlp.service_name` | off, per binary | OpenTelemetry export                       |

Plugin settings (`plugin.*`) are described in the runbook's plugin pool section.
