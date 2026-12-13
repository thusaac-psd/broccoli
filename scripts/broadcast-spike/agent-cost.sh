#!/usr/bin/env bash
# What publishing its webcam and screen costs a contest machine: runs the
# encodes a capture agent would run, for SECONDS each, and prints the CPU
# they took as a share of one core and of the whole machine.
#
#   ./agent-cost.sh [relay-host] [seconds]
#
# On a lab machine it captures the real screen (x11grab on $DISPLAY) and the
# real webcam (/dev/video0) when they exist, and a synthetic picture of the
# same size otherwise. Set ENCODERS to try hardware encoders, for example
# ENCODERS="libx264 h264_vaapi h264_qsv h264_nvenc".
set -euo pipefail

RELAY=${1:-127.0.0.1}
SECONDS_EACH=${2:-30}
ENCODERS=${ENCODERS:-libx264}
CORES=$(nproc)

screen_input() {
	if [[ -n "${DISPLAY:-}" ]] && xdpyinfo >/dev/null 2>&1; then
		echo "-f x11grab -framerate 5 -video_size 1920x1080 -i $DISPLAY"
	else
		echo "-re -f lavfi -i testsrc2=size=1920x1080:rate=5"
	fi
}

webcam_input() {
	if [[ -e /dev/video0 ]]; then
		echo "-f v4l2 -framerate 30 -video_size 1280x720 -i /dev/video0"
	else
		echo "-re -f lavfi -i testsrc2=size=1280x720:rate=30"
	fi
}

encoder_args() {
	case "$1" in
	libx264) echo "-c:v libx264 -preset ultrafast -tune zerolatency" ;;
	libx264-veryfast) echo "-c:v libx264 -preset veryfast -tune zerolatency" ;;
	h264_nvenc) echo "-c:v h264_nvenc -preset p1 -tune ull" ;;
	h264_vaapi) echo "-vaapi_device /dev/dri/renderD128 -vf format=nv12,hwupload -c:v h264_vaapi" ;;
	h264_qsv) echo "-c:v h264_qsv -preset veryfast" ;;
	*) echo "unknown encoder $1" >&2 && exit 1 ;;
	esac
}

# Runs one ffmpeg for SECONDS_EACH and prints user+system CPU seconds.
measure() {
	local name=$1
	shift
	local user sys TIMEFORMAT='%U %S'
	# shellcheck disable=SC2068
	read -r user sys < <({ time timeout -s INT "$SECONDS_EACH" ffmpeg -hide_banner -loglevel error -nostdin $@ >/dev/null 2>&1 || true; } 2>&1)
	awk -v n="$name" -v u="$user" -v s="$sys" -v t="$SECONDS_EACH" -v c="$CORES" \
		'BEGIN { pct = 100 * (u + s) / t; printf "%-40s %6.1f%% of a core  %5.1f%% of %d cores\n", n, pct, pct / c, c }'
}

echo "machine: $(nproc) cores, $(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2 | xargs)"
# The synthetic picture costs CPU to draw that a real capture does not; this
# line is that cost, to subtract from the lines below it.
measure "source only, screen" "$(screen_input) -f null -"
measure "source only, webcam" "$(webcam_input) -f null -"
for enc in $ENCODERS; do
	E=$(encoder_args "$enc")
	measure "screen 1080p 5 fps ($enc)" \
		"$(screen_input) $E -g 5 -bf 0 -b:v 1500k -maxrate 1500k -bufsize 750k -pix_fmt yuv420p -f rtsp -rtsp_transport tcp rtsp://$RELAY:8554/cost-screen"
	measure "webcam 720p 30 fps ($enc)" \
		"$(webcam_input) $E -g 30 -bf 0 -b:v 1M -maxrate 1M -bufsize 500k -pix_fmt yuv420p -f rtsp -rtsp_transport tcp rtsp://$RELAY:8554/cost-webcam"
done
