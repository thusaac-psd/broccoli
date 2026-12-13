# Team-feed spike

Measures the team-feed chain the finals broadcast depends on: a contest machine
publishes its webcam and screen to a MediaMTX relay, and a browser page (as an
OBS browser source is) plays them over WebRTC. The results and what they decide
are in `docs/benchmarks/2026-12-13-team-feed-chain.md`.

Needs `ffmpeg`, Node 22 with Playwright's Chromium (`NODE_PATH` pointing at a
`node_modules` that holds `playwright` works), and a MediaMTX binary
(<https://github.com/bluenviron/mediamtx/releases>, one file, no install).
Nothing here reaches the internet.

```bash
# On the relay machine
mediamtx scripts/broadcast-spike/mediamtx.yml

# Latency, relay to page: a stamped test picture, played over WHEP.
# --gop sets the keyframe interval; --readers/--stagger join several pages
# at random moments to measure time to first frame.
node scripts/broadcast-spike/latency-probe.mjs --relay <relay> --seconds 60
node scripts/broadcast-spike/latency-probe.mjs --relay <relay> --readers 8 --stagger 3000 --gop 1

# CPU a contest machine spends publishing (run ON the lab machine, with its
# real screen and webcam; try its hardware encoders too)
ENCODERS="libx264 h264_vaapi h264_qsv" scripts/broadcast-spike/agent-cost.sh <relay> 30

# 200 teams for 20 minutes, with a latency probe under load; RECORD=yes on
# the relay (MTX_PATHDEFAULTS_RECORD=yes) records every feed
scripts/broadcast-spike/soak.sh 200 20 <relay>
```

Recording 200 teams writes about 64 MB/s: give the relay's recording disk 1.2 TB
for a five-hour contest, or turn recording off for a short soak.
