# print: contest code printing

On-demand printing for ICPC-style contests. Contestants print a contest
submission, or pasted code where the contest allows it (`allow_arbitrary`),
within a per-contestant job quota (`max_jobs_per_user`); staff oversee a live
queue; one or more **print stations** (near the printers) pick up jobs, render
pretty syntax-highlighted PDFs, and print them.

```
 contestant / staff (web)            print station(s)  (plugins/print/client)
        │  JSON over HTTP (JWT)              │  Authorization: PrintStation <token>
        ▼                                    ▼  (polls, claims, prints, reports)
 ┌──────────────────────────────────────────────────────────────┐
 │  broccoli server  ──  print plugin (this dir, WASM)            │
 │   • print_job / print_station tables (created on startup)      │
 │   • atomic claim → correct across many servers & stations      │
 └──────────────────────────────────────────────────────────────┘
```

Because plugin HTTP responses are JSON only, **PDF rendering and physical
printing live in the native client** (`client/`), not the plugin. The plugin is
the queue + coordination layer.

## Layout

| Path        | What                                                                |
| ----------- | ------------------------------------------------------------------- |
| `src/`      | WASM plugin: queue persistence, station coordination, HTTP handlers |
| `frontend/` | React UI: contestant print buttons, staff print-queue dashboard     |
| `client/`   | Native cross-platform print-station binary (`print-client`)         |

## Build

```bash
just build-plugin plugins/print --install      # WASM + web bundle
just build-print-client                         # native client (release)
just test-plugin plugins/print                  # plugin unit tests
```

## Configure a contest (staff)

In the contest's admin config, open **Printing**:

- **Enable printing**: master switch.
- **Require staff approval**: when on, jobs wait as _Awaiting approval_ until a
  staff member approves them on the contest's **Print Queue** page
  (`/contests/:id/print`).
- **Max pages per job**: jobs whose estimated page count exceeds this are
  rejected at submit time.
- **Header banner**: optional text shown on every printout (e.g. the contest
  name).
- **Print stations**: one entry per station, a name and an opaque token. A
  station presents its token as `Authorization: PrintStation <token>`, and the
  server records its claims, heartbeats and reports under that entry's name, so
  give every station its own token.

A **plugin-scoped** (global) station serves every contest on the deployment; a
**contest-scoped** station is limited to that contest. The queue shows a station
qualified by where it is configured, `global/<name>` or `contest-<id>/<name>`,
so a contest's station can never act as a global one of the same name. A
contest-scoped station's `[[server]]` entry sets `contest = <id>`, and the
client sends it as `?contest_id=` on every station request so the server checks
the token against that contest's list.

## Run a print station

On the machine attached to a printer, grab the `broccoli-print-client` binary
for your platform from the GitHub release (or `just build-print-client`), then:

```bash
print-client setup     # interactive: detects printers, asks for server URL(s) + token
print-client doctor    # verifies connectivity + sends an optional test page
print-client run       # poll, claim, render, print
```

`print-client.toml` supports **multiple servers** (independent deployments or
one load-balanced URL) and **multiple printers** driven by one station:

```toml
poll_interval_secs = 3
paper = "A4"
font_size = 9.0
banner = "Regionals 2026"           # used when the contest sets no banner
cooldown_secs = 60                # rest after a printer recovers from trouble

[[server]]
url   = "http://judge.local:3000"
token = "PRINTSTATION-xxxxxxxx"
# contest = 12                    # for a token listed in contest 12's Printing section

[[printer]]
name  = "main"
os_id = "HP_LaserJet_Room_A"      # CUPS / Windows queue name
# command = "lp -d {printer} {file}"   # optional override
# command = "folder:/var/spool/contest" # or a folder sink (no real printer)
```

### Printing backends

- **macOS / Linux:** CUPS via `lp` (printers enumerated with `lpstat`). CUPS
  prints silently to any installed printer, including USB and driverless queues.
- **Windows:** a bundled copy of **SumatraPDF**, a silent command-line printer.
  It ships inside the client and is extracted to
  `%LOCALAPPDATA%\broccoli-print\` on first use, so there is no separate install
  and no print dialog to click. SumatraPDF is GPLv3; see
  `client/assets/windows/SumatraPDF-LICENSE.txt`.
- **Configurable command template** (`{printer}`, `{file}`) for anything else.
- **Folder sink** (`folder:/path`) writes the PDF to a directory, a universal
  fallback, great for testing.

### Pacing and printer health

Each tick the station asks the system about every printer: CUPS through `lpstat`
(state, alerts such as `media-jam`, and the jobs in its queue), Windows through
`Get-Printer` (status and job count). Folder and command printers cannot be
asked and are always used. The heartbeat sends each printer's `state` (`ready`,
`busy`, `error`, `unknown`), `reason` and `os_queue`.

- **Even spread, no pause while healthy.** A printer takes a new job while fewer
  than two of the station's jobs wait in its queue, and the least busy printer
  picks first, so the work follows each printer's real speed and a slow or
  jammed printer never swallows the queue.
- **Done means printed.** On CUPS a job is reported `printing` once sent and
  `done` once it leaves the printer's queue. Elsewhere it is `done` once sent.
- **Back off only on trouble.** A printer the system reports jammed, out of
  paper, offline or stopped, or whose oldest job makes no progress for two
  minutes plus fifteen seconds a page, leaves rotation at once. After 30 seconds
  of trouble its waiting jobs are cancelled in CUPS and reported `returned`, so
  another printer takes them; a job that cannot be cancelled is reported
  `failed` for staff to check. Once the printer is ready again it rests
  `cooldown_secs` (60) before it takes work.
- The server refuses a claim onto a printer whose last heartbeat says `error`,
  and keeps when that error began (`error_since`).

### Rooms

A station in the plugin settings may list `rooms`, spelled as on the seat plan
(compared trimmed and case-folded). It prints the unpinned jobs of contestants
in those rooms. A station that lists none prints every room no other station in
its list (and the deployment-wide list) names, and the jobs of contestants with
no room: one or two stations with no rooms serve a whole venue.

Render a local file to verify output without a server:

```bash
print-client test-print solution.cpp --out preview.pdf   # write PDF
print-client test-print solution.cpp --printer main      # actually print
```

### Fonts & Unicode

The client embeds **Sarasa Fixed SC** (`client/assets/`, SIL OFL), a fixed-width
font where Latin is half-width and CJK is full-width. Combined with
display-width-aware layout, it prints **Chinese/Japanese/Korean**, Greek,
Cyrillic, and accented Latin with correct monospace alignment, plus per-token
syntax highlighting. The embedded font adds ~25 MB to the binary; rendered PDFs
are written to a local temp file and sent straight to the printer (never over
the network), so their size is not a concern. Characters the font lacks (e.g.
emoji) print as a missing-glyph box rather than vanishing.

## Job lifecycle

`pending_approval` → `pending` → `claimed` → `printing` → `done` / `failed`, and
`canceled` from any state before `done`. The moves are:

| Move     | Who                    | From                                                 | To         |
| -------- | ---------------------- | ---------------------------------------------------- | ---------- |
| approve  | staff                  | `pending_approval`                                   | `pending`  |
| cancel   | staff                  | any state except `done` / `canceled`                 | `canceled` |
| reprint  | staff                  | `done`, `failed`, or `printing` on a stalled printer | `pending`  |
| pin      | staff                  | `pending`, `done`, `failed`                          | `pending`  |
| claim    | any station            | `pending`, or `claimed` past the 10-min lease        | `claimed`  |
| printing | the station holding it | `claimed`                                            | `printing` |
| done     | the station holding it | `claimed`, `printing`                                | `done`     |
| failed   | the station holding it | `claimed`, `printing`                                | `failed`   |
| returned | the station holding it | `claimed`, `printing`                                | `pending`  |

A job pinned to a printer prints only on that printer: a station's job listing
offers only unpinned jobs and jobs pinned to a printer its last heartbeat
listed, filtered before the listing's limit, and a claim onto any other printer
answers 409. A move from any other state answers 409 too. Concurrent stations
are serialized by an atomic SQL claim, so a job is never printed twice. A
station that crashes after claiming a job but before reporting `printing` loses
it after the 10-minute claim lease: another station may then claim it, after
which the first station's reports are refused. Until that happens, the holding
station may still report however late. A job that reported `printing` has
reached a printer and is never claimed again: if its station goes quiet, it
waits for staff to cancel it or, once its printer is stalled, send it again. A
printer is stalled when it reports an error, its station has not checked in for
45 seconds, a job has been printing on it for 5 minutes, or the lease has
passed. The staff queue offers each job only the moves it allows now. The client
reports `printing` before it prints and does not print a job whose `printing`
report is refused. Requeueing and claiming clear the previous run's claim, page
count and error; a `returned` job keeps the station's reason in `error` until it
is claimed again, and keeps its pin.

`GET admin/stations` lists each station with its `rooms` and each printer's
health and work: `pages_printed`, `jobs_done`, `jobs_in_printer`,
`last_printed_at`, and `stalled` with `stalled_since` (in error, holding a job
printing for over five minutes, or on a station gone offline with jobs).
`pending_jobs` counts the jobs waiting for a printer. With `contest_id` the
counts are that contest's, and `unserved_rooms` names its rooms no station
prints.
