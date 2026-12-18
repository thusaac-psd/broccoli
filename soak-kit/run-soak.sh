#!/bin/bash
# The 1x soak in one command, from a folder holding this kit and the
# contest export's manifest.tsv. Needs Docker and git; nothing else.
#   ./run-soak.sh [minutes=300] [teams=213] [commit=master]
# The repository is cloned into .broccoli beside this script (set
# BROCCOLI_CHECKOUT to use a checkout of your own instead). Results and
# logs go to ./soak-out-<UTC time>.
set -euo pipefail
KIT=$(cd "$(dirname "$0")" && pwd)
MINUTES=${1:-300}; TEAMS=${2:-213}; COMMIT=${3:-master}
[ -f "$KIT/manifest.tsv" ] || { echo "put the contest export's manifest.tsv in $KIT first" >&2; exit 1; }
if [ -n "${BROCCOLI_CHECKOUT:-}" ]; then
  CHECKOUT=$(cd "$BROCCOLI_CHECKOUT" && pwd)
else
  CHECKOUT="$KIT/.broccoli"
  [ -d "$CHECKOUT/.git" ] || git clone -q https://github.com/thusaac-psd/broccoli.git "$CHECKOUT"
  git -C "$CHECKOUT" fetch -q origin "$COMMIT"
  git -C "$CHECKOUT" checkout -q --detach FETCH_HEAD
fi
OUT="$KIT/soak-out-$(date -u +%Y%m%dT%H%M%SZ)"; mkdir -p "$OUT"
export KIT CHECKOUT OUT MINUTES TEAMS
git -C "$CHECKOUT" rev-parse HEAD > "$OUT/commit.txt"
echo "commit $(cut -c1-9 "$OUT/commit.txt"), $MINUTES minutes, $TEAMS teams, output $OUT"
DC="docker compose -p broccoli-soak -f $KIT/compose.soak.yaml"
# A fresh database each run: the soak's contest ids and timings start clean.
$DC down -v --remove-orphans > /dev/null 2>&1 || true
$DC build soak
status=0
$DC up --abort-on-container-exit --exit-code-from soak db redis soak || status=$?
$DC down -v > /dev/null 2>&1 || true
if [ $status = 0 ]; then echo "done: $OUT/soak-summary.md"
else echo "stopped early (exit $status): the last lines of $OUT/soak-health.log say why"; fi
exit $status
