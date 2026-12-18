# The 1x soak, in one command

Runs the five-hour finals replay at real speed through the real server. The director engine (`broccoli-feeds director run`) posts its suggestions with a director key, and Auto, turned on once through the API, cuts on the server as they arrive. The director console stays open beside it, as on the day, but drives nothing; its memory is logged. The program overlay is recorded. At the end the run is scored with scorecard v7's rules.

## What you need

- Docker Desktop with at least 8 GB of memory and 30 GB of free disk for the image and the run. No image is amd64 only: `rust:bookworm`, `postgres:17-alpine`, `redis:7-alpine`, Node and Playwright's Chromium all have arm64 builds, so on Apple silicon nothing runs under emulation. The kit was checked on amd64 Linux; it has not yet run on arm64.
- git, signed in to GitHub with access to `thusaac-psd/broccoli`.
- This folder, with the contest export's `manifest.tsv` (THUPC 2027 初赛, anonymized) copied into it. Nothing else from the export is needed: the replay judges stand-in programs from each verdict.
- The machine awake for about six hours: run it as `caffeinate -i bash run-soak.sh`.

## Run it

```bash
cd soak-kit
cp ~/Downloads/contest5/manifest.tsv .
caffeinate -i bash run-soak.sh
```

The script clones the repository into `.broccoli` here, at master, and builds the image from it: the server, the workers, the director engine, the plugins and the web app. The first build takes 20 to 40 minutes. Then the soak runs for about 5 hours 10 minutes:

- 3 minutes before the start;
- the 300-minute contest;
- 3 minutes after it ends, then scoring.

Arguments, all optional: `bash run-soak.sh [minutes=300] [teams=213] [commit=master]`. A short check first is `bash run-soak.sh 15 213`. To use a checkout you already have, set `BROCCOLI_CHECKOUT=~/code/broccoli`.

Nothing is installed on the machine. The run has its own database and Redis, in a Compose project named `broccoli-soak` with no ports on the host, so a local Broccoli keeps running. They are removed when it ends.

## It stops early

Every minute the run checks that:

- every process is up (the server, the replay, the director engine, the relay stand-in, the recorder, the browser);
- Auto is still on;
- the director posted within the last 20 s.

If any check fails, it writes `FAIL` and the reason to `soak-health.log`, scores what it has, and exits with status 1. Auto is turned on only once the director has posted, after the contest starts: before then the run feed is hidden, the director cannot post, and Auto would lapse a minute later.

## What it leaves

A folder `soak-out-<UTC time>` here holds:

| File | What it is |
|---|---|
| `soak-summary.md` | The run on one page: scorecard v7's rows, then cuts to an unshowable team, the show log by action, what the overlay drew and the gaps in what the server heard |
| `soak-scorecard.json` | Scorecard v7 in full: stakes are first solves and top-ten accepts, with the older definition as an appendix row; each window (before the freeze, the freeze hour, the last ten minutes) |
| `soak-extras.json` | The show log by action (auto-cut, auto-return, auto-page, auto-lapsed and moves by hand), cuts to a team the relay stand-in did not have, the overlay's timings, and each Auto switch (on, off, lapsed) the console showed more than 3 s after the show log has it |
| `soak-gaps.txt` | Gaps between the relay stand-in's reports, the director's posts and the console's relay reads |
| `soak-health.log` | A line every 10 minutes, and `FAIL` with the reason if the run stopped early |
| `soak-mem.log` | Every 3 minutes: the memory of the browser's renderers (console and overlay) and of the server |
| `soak-tape.jsonl`, `soak-overlay.jsonl`, `soak-log-export.json`, `soak-timeline.json`, `soak-built.json` | The raw run, for rescoring |
| `server.log`, `worker*.log`, `vite.log`, `soak-director.log`, `soak-watch.log` | The stack's own logs; `soak-watch.log` has each change of the state the console's Auto switch shows |
| `commit.txt` | The commit the run used |

Send the whole folder back, or at least `soak-summary.md`, the two JSON score files, the health log and the memory log.

## What it doesn't show

- Judging times follow the whole contest's spread (p50 1.8 s, p90 4.7 s), capped at 10 s. The real final's slowest run took 38 s, and its freeze hour ran slower (p50 2.6 s, p90 6.4 s). Verdict-to-air is timed from the verdict and is not affected. What changes is how long a run stands pending in the freeze hour, which is the window waiting and about-to-pass stories have, and it is shorter here than at a real final.
- Team feeds come from a stand-in relay that reports to the server as the real one does, from a seeded timeline: 3% of teams never send, 2% send no screen, and the rest drop out for 30 s to 4 minutes now and then. No video moves.
- A run shorter than 300 minutes keeps the export's freeze share: its last fifth is frozen.

## If something goes wrong

- **The build fails:** the error is in the terminal. Docker Hub rate limits show up as a failed `rust:bookworm` pull; `docker login` fixes that.
- **It stops early:** the last line of `soak-health.log` says why; the named process's own log in the same folder has the detail.
- **To stop it:** press Ctrl-C, then run `docker compose -p broccoli-soak down -v`.

## The 15-minute proof

`proof-15min/` holds a `bash run-soak.sh 15 213` run of this kit, done on amd64 Linux at master c341c41af from a folder that held only the kit and `manifest.tsv`. The only difference was one added Dockerfile step for that environment's HTTPS proxy certificate. It ran clean: Auto stayed on, the director posted every 2.3 s, no cut went to an unshowable team, and the overlay drew all 35 moves. Its console flips to "waiting" 71 times because that master predates the fix for it.
