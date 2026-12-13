# Team-feed chain: latency, cost and a 200-team soak

The finals broadcast plays contest machines' webcams and screens from a MediaMTX
relay over WebRTC (WHEP) inside the overlay page. This spike measured that chain
before anything is built on it. The relay carries 200 teams (400 feeds) on about
one core, a feed reaches a browser page in 50 to 70 ms on an idle relay and
under 260 ms at the 99th percentile on a fully loaded one, and publishing both
feeds costs a contest machine about 15% of one core with x264. The chain meets
the plan's 0.5 s target. Recording and preview stills set two constraints for
the build: 1.2 TB of disk for a five-hour contest, and stills made by the
capture agent, not the relay.

The harness is `scripts/broadcast-spike/`; its README says how to run each step
on the lab machines.

## Setup

- One VM: 4 vCPU (Intel Xeon, 2.3 GHz), 16 GB, Linux. Relay, publishers,
  Chromium and the probe all ran on it, so every number under load includes
  their contention for four cores.
- MediaMTX 1.22.1 built from source, `scripts/broadcast-spike/mediamtx.yml`:
  RTSP over TCP in, WebRTC out, no STUN.
- Publishers: ffmpeg. The latency probe encodes a stamped test picture live
  (x264 `veryfast`, `zerolatency`, 1280x720, 30 fps, 1 Mbps, no B-frames). The
  soak's 400 publishers copy two pre-encoded clips: a webcam (720p, 30 fps, 1
  Mbps, Opus audio, keyframe every 1 s) and a screen (1080p, 5 fps, 1.5 Mbps,
  keyframe every 1 s).
- Player: Playwright's Chromium, headless, a plain `RTCPeerConnection` WHEP
  client. Each decoded frame's stamp (40 bits of milliseconds drawn as blocks)
  is read from a canvas and subtracted from the page's clock. Publisher and page
  share one clock, so the figure is capture to decoded frame, encoder included.

## Results

### Latency, relay to page

| Condition                                       | Frames | p50          | p95           | p99           | max    |
| ----------------------------------------------- | ------ | ------------ | ------------- | ------------- | ------ |
| Idle relay, one reader, 20 s                    | 578    | 52 ms        | 69 ms         | 70 ms         | 75 ms  |
| 200 teams, no recording, 4 readers, 60 s        | 7,230  | 63 to 71 ms  | 88 to 92 ms   | 188 to 208 ms | 256 ms |
| 200 teams recording every feed, 4 readers, 60 s | 6,646  | 77 to 130 ms | 289 to 330 ms | 416 to 494 ms | 587 ms |

Ranges are across the four readers. The recording run's tail comes from the VM:
it was writing 64 MB/s to disk while running 400 publishers and Chromium on four
cores. On separate machines the relay alone does the writing.

### Time to first frame

A page that joins a feed waits for its next keyframe. Eight pages joining at
random moments over 3 s, on an idle relay:

| Keyframe interval | First frame, each page (ms)               |
| ----------------- | ----------------------------------------- |
| 2 s               | 66, 211, 745, 790, 1236, 1323, 1789, 1846 |
| 1 s               | 27, 160, 178, 255, 418, 515, 604, 804     |
| 0.5 s             | 46, 85, 112, 308, 320, 345, 402, 448      |

Under the 200-team load with a 1 s interval the first frames came at 98 to 806
ms.

### The relay under 200 teams

| Run                                | Feeds ready              | Received | Relay CPU        | Relay memory             |
| ---------------------------------- | ------------------------ | -------- | ---------------- | ------------------------ |
| 20 min, no recording               | 400 of 400, every sample | 524 Mbps | 91% of one core  | 118 to 150 MB, no growth |
| 5 min, recording every feed (fMP4) | 400 of 400, every sample | 517 Mbps | 126% of one core | 233 to 262 MB            |

Recording wrote 64 MB/s, about 100 MB per team per five minutes: 1.16 TB for a
five-hour contest. The recording run stopped at five minutes because the VM had
52 GB free.

### What publishing costs a contest machine

x264 on the same VM, idle, 20 s each. The test source costs CPU to draw that a
real capture does not; it is listed so it can be subtracted.

| Stream                                  | x264 `ultrafast`      | x264 `veryfast` |
| --------------------------------------- | --------------------- | --------------- |
| Synthetic source alone, screen / webcam | 1.4% / 3.6% of a core | same            |
| Screen, 1080p 5 fps, 1.5 Mbps           | 5.3% of a core        | 11.0%           |
| Webcam, 720p 30 fps, 1 Mbps             | 14.7% of a core       | 25.8%           |

The `veryfast` row ran while the soak loaded the VM, so it overstates; it still
shows `ultrafast` is the preset to use without a hardware encoder. Both feeds
with `ultrafast` cost about 15% of one core net of the source, under 4% of a
four-core machine.

### Preview stills for the director's wall

| Way                                                       | Cost                                                                              |
| --------------------------------------------------------- | --------------------------------------------------------------------------------- |
| Relay grabs one frame per feed on demand                  | 0.08 to 0.15 CPU s and 1 to 2 s per grab: 200 feeds every 5 s needs about 5 cores |
| Relay keeps a keyframe-only decoder per feed              | 1.4% of a core per feed: about 2.7 cores for 200 webcams                          |
| Capture agent writes the still from frames it already has | no decode; a 320 px JPEG every few seconds                                        |

## What this decides for the build

- **Encoder settings for the capture agent:** H.264, no B-frames, `zerolatency`,
  a keyframe every 1 s on both feeds; a hardware encoder where the lab image has
  one, x264 `ultrafast` otherwise. Webcam 720p 30 fps at 1 Mbps with Opus audio,
  screen 1080p 5 fps at 1.5 Mbps, published over RTSP on TCP.
- **Switching is instant on air:** with a 1 s interval a feed shows within about
  0.8 s of being asked for, so the console loads it into preview (showing its
  still meanwhile) and Take cuts to a feed already playing.
- **One relay is enough for 200 teams** on CPU. 520 Mbps is half a gigabit port:
  a dedicated 1 GbE port works with headroom for playback, and 10 GbE or one
  relay per room adds margin for more teams.
- **Recording needs 1.2 TB per five-hour contest** on the relay, and the relay's
  disk alarm (plan: past 80%) is needed from the start.
- **Stills come from the capture agent,** which posts a small JPEG every few
  seconds; the relay never decodes for the wall.
- **WebRTC H.264 plays in Chromium** with no flags, so the overlay page can play
  feeds itself.

## Not measured here

- A real lab machine: its operating system, its hardware encoders, a real webcam
  and screen capture. Run `agent-cost.sh` and `latency-probe.mjs` there with
  `ENCODERS` set to what it has.
- OBS's own browser source (CEF), which can behave differently from Chromium;
  the plan's fallback is OBS reading the feed as an RTSP or SRT media source.
  Run the probe page inside OBS on the production machine.
- Separate machines and a real switch: every byte here crossed loopback.
- Five hours: the soak ran 20 minutes without recording and 5 with.
