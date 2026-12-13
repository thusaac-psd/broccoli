#!/usr/bin/env bash
# Loads a media relay with TEAMS synthetic teams, each publishing a webcam
# (720p 30 fps, about 1 Mbps, with audio) and a screen (1080p 5 fps, about
# 1.5 Mbps), for MINUTES, and samples the relay every 10 seconds: its CPU,
# its memory, how many paths are ready, and the bytes it received. While it
# runs, latency-probe.mjs plays four feeds over WebRTC from the loaded relay.
#
#   ./soak.sh [teams] [minutes] [relay-host]
#
# Publishers copy two pre-encoded clips (made once, below), so they cost the
# load machine little and the relay sees the bitrates real agents send. Run
# the publishers on another machine than the relay to measure its network
# port as well. Set RECORD=yes to record every feed on the relay.
set -euo pipefail

TEAMS=${1:-200}
MINUTES=${2:-10}
RELAY=${3:-127.0.0.1}
HERE=$(cd "$(dirname "$0")" && pwd)
WORK=${WORK:-/tmp/broadcast-soak}
mkdir -p "$WORK"
cd "$WORK"

if [[ ! -f webcam.mkv ]]; then
	ffmpeg -hide_banner -loglevel error -y \
		-f lavfi -i testsrc2=size=1280x720:rate=30 -f lavfi -i sine=frequency=440:sample_rate=48000 -t 60 \
		-c:v libx264 -preset veryfast -tune zerolatency -g 30 -bf 0 -b:v 1M -maxrate 1M -bufsize 500k \
		-pix_fmt yuv420p -c:a libopus -b:a 32k webcam.mkv
fi
if [[ ! -f screen.mkv ]]; then
	ffmpeg -hide_banner -loglevel error -y \
		-f lavfi -i testsrc2=size=1920x1080:rate=5 -t 60 \
		-c:v libx264 -preset veryfast -tune zerolatency -g 5 -bf 0 -b:v 1500k -maxrate 1500k -bufsize 750k \
		-pix_fmt yuv420p screen.mkv
fi

pids=()
cleanup() { kill "${pids[@]}" 2>/dev/null || true; }
trap cleanup EXIT

publish() {
	ffmpeg -hide_banner -loglevel error -nostdin -re -stream_loop -1 -i "$1" -c copy \
		-f rtsp -rtsp_transport tcp "rtsp://$RELAY:8554/$2" >/dev/null 2>&1 &
	pids+=($!)
}

for i in $(seq -w 1 "$TEAMS"); do
	publish webcam.mkv "team$i/webcam"
	publish screen.mkv "team$i/screen"
	# Agents start over a minute in a lab; a short spread avoids every
	# publisher announcing in the same millisecond.
	sleep 0.02
done

relay_pid=$(pgrep -x mediamtx | head -1 || true)
bytes_in() { curl -s "http://$RELAY:9998/metrics" | awk '/^paths_bytes_received/ { s += $2 } END { printf "%.0f", s }'; }
ready() { curl -s "http://$RELAY:9997/v3/paths/list?itemsPerPage=10000" | grep -o '"ready":true' | wc -l; }

echo "time_s ready_paths relay_cpu_pct relay_rss_mb in_mbps"
start=$(date +%s)
last_bytes=$(bytes_in)
last_cpu=0
[[ -n "$relay_pid" ]] && last_cpu=$(awk '{ print $14 + $15 }' "/proc/$relay_pid/stat")
ticks=$(getconf CLK_TCK)
probe_started=0
probe_pid=
while (($(date +%s) - start < MINUTES * 60)); do
	sleep 10
	now=$(($(date +%s) - start))
	bytes=$(bytes_in)
	rate=$(awk -v a="$last_bytes" -v b="$bytes" 'BEGIN { printf "%.0f", (b - a) * 8 / 10 / 1e6 }')
	last_bytes=$bytes
	cpu="-" rss="-"
	if [[ -n "$relay_pid" ]]; then
		total=$(awk '{ print $14 + $15 }' "/proc/$relay_pid/stat")
		cpu=$(awk -v a="$last_cpu" -v b="$total" -v t="$ticks" 'BEGIN { printf "%.0f", 100 * (b - a) / t / 10 }')
		last_cpu=$total
		rss=$(awk '/VmRSS/ { printf "%.0f", $2 / 1024 }' "/proc/$relay_pid/status")
	fi
	echo "$now $(ready) $cpu $rss $rate"
	if ((probe_started == 0 && now >= 60)); then
		probe_started=1
		node "$HERE/latency-probe.mjs" --relay "$RELAY" --seconds 60 --readers 4 --stagger 3000 --gop 1 \
			--path soak-probe >"$WORK/probe.json" 2>&1 &
		probe_pid=$!
	fi
done
[[ -n "${probe_pid:-}" ]] && wait "$probe_pid"
echo "probe under load: $(tail -1 "$WORK/probe.json")"
