#!/bin/bash
# Inside the soak container: starts the stack, replays the export at 1x with
# the director engine posting and Auto on the server, checks the run every
# minute, and scores it when the contest ends. Everything lands in /out.
#   soak.sh [minutes=300] [teams=213]
# Exits 1, scoring what it has, as soon as a process stops, Auto goes off
# or the director stops posting.
set -uo pipefail
MIN=${1:-300}; TEAMS=${2:-213}
OUT=/out; S=soak; API=http://127.0.0.1:3000; WEB=http://127.0.0.1:5174
mkdir -p $OUT; cd /src
log() { echo "$(date -u +%H:%M:%S) $*" | tee -a $OUT/$S-health.log; }

export BROCCOLI__DATABASE__URL=postgres://broccoli:broccoli_app_secret@db:5432/broccoli
export BROCCOLI__MQ__URL=redis://:broccoli_redis_secret@redis:6379
export BROCCOLI__BOOTSTRAP__ADMIN_USERNAME=admin
export BROCCOLI__BOOTSTRAP__ADMIN_PASSWORD=admin-password-123

target/debug/server > $OUT/server.log 2>&1 &
for i in $(seq 1 300); do curl -fsS $API/readyz > /dev/null 2>&1 && break; sleep 2; done
curl -fsS $API/readyz > /dev/null || { log "FAIL: the server never came up; see server.log"; exit 1; }
log "server ready"
for i in $(seq 1 8); do
  BROCCOLI__WORKER__SANDBOX_BACKEND=mock BROCCOLI__WORKER__ID=mockw$i \
    target/debug/worker > $OUT/worker$i.log 2>&1 &
done
# A worker without every platform tool stays up but judges nothing, and the
# run would replay a contest with no verdicts: stop here instead.
sleep 15
if grep -l 'takes no judging work' $OUT/worker*.log > /dev/null 2>&1; then
  log "FAIL: a worker takes no judging work; see worker1.log"; exit 1
fi
pnpm --filter @broccoli/web dev --port 5174 --strictPort --host 127.0.0.1 > $OUT/vite.log 2>&1 &
for i in $(seq 1 120); do curl -fsS $WEB > /dev/null 2>&1 && break; sleep 2; done
log "web ready"

# The replay makes the contest, which starts in 3 minutes: time to warm the
# console and the overlay and set the relay. The freeze keeps the export's
# share of the contest, its last 60 of 300 minutes, so a short run is not
# frozen from its first minute.
FREEZE=$(( MIN * 60 / 300 ))
target/debug/broccoli-stress-test replay --url $API \
  --admin-username admin --admin-password admin-password-123 \
  --export /export --contest-type icpc --problem-type batch \
  --minutes $MIN --top $TEAMS --speed 1 --start-in 180 \
  --config "icpc/contest={\"freeze_minutes\":$FREEZE,\"penalty_minutes\":20}" \
  --out $OUT/$S-replay.json > $OUT/$S-replay.log 2>&1 &
C=""
for i in $(seq 1 300); do
  C=$(grep -o 'contest [0-9]* starts' $OUT/$S-replay.log | grep -o '[0-9]*' || true)
  [ -n "$C" ] && break; sleep 1
done
[ -n "$C" ] || { log "FAIL: the replay made no contest; see $S-replay.log"; exit 1; }
log "contest $C"
echo "$C" > $OUT/contest.txt

# The admin's token lapses within the run: each check signs in again.
token() {
  curl -fsS -X POST $API/api/v1/auth/login -H 'content-type: application/json' \
    -d '{"username":"admin","password":"admin-password-123"}' | jq -r .token
}
T=$(token)
STUDIO=$API/api/v1/p/studio/api/plugins/studio/contests/$C
get() { curl -fsS -H "authorization: Bearer $T" "$STUDIO/$1"; }
post() { curl -fsS -H "authorization: Bearer $T" -H 'content-type: application/json' -X POST -d "$2" "$STUDIO/$1"; }
key() { curl -fsS -X POST -H "authorization: Bearer $T" -H 'content-type: application/json' \
  -d "{\"label\":\"$S $1\",\"scope\":\"$1\"}" $API/api/v1/contests/$C/broadcast-keys | jq -r .key; }
RELAY=$(key relay); OV=$(key overlay); DIRECTOR=$(key director)
echo "$DIRECTOR" > /tmp/director.key
curl -fsS -o /dev/null -X PUT -H "authorization: Bearer $T" -H 'content-type: application/json' \
  -d '{"relay_url":"http://127.0.0.1:18889"}' $STUDIO/feeds
# The board on air before the start, as a director starts the show.
V=$(get show | jq .version)
post preview "{\"version\":$V,\"shot\":{\"scene\":\"board\",\"params\":{}}}" > /dev/null
post take "{\"version\":$((V + 1))}" > /dev/null
log "board on air"

cd /tape
node warm.mjs $WEB $C >> $OUT/$S-watch.log 2>&1 || true
START=$(curl -fsS -H "authorization: Bearer $T" $API/api/v1/contests/$C | jq -r .start_time)
START_S=$(date -u -d "$START" +%s)
END=$((START_S + (MIN + 3) * 60))
STOP=$(date -u -d @$END +%Y-%m-%dT%H:%M:%SZ)
/src/target/debug/broccoli-feeds director run --server $API --contest $C \
  --key-file /tmp/director.key > $OUT/$S-director.log 2>&1 &
node fake-relay.mjs $API $C $RELAY $OV 1 $OUT/$S-timeline.json > $OUT/$S-relay.log 2>&1 &
node record.mjs $API $C $OV $OUT/$S-tape.jsonl 100 > $OUT/$S-record.log 2>&1 &
node watch.mjs $WEB $C $OV $OUT/$S-overlay.jsonl $STOP >> $OUT/$S-watch.log 2>&1 &
log "contest starts $START; running until $STOP"

# Auto goes on once the director has posted: before the start the run feed
# is hidden, the director posts nothing, and Auto turned on then would lapse
# a minute later.
T=$(token)
for i in $(seq 1 600); do
  heard=$(get suggestions | jq -r '.heard_ms_ago // empty')
  [ -n "$heard" ] && [ "$heard" -lt 10000 ] && break
  sleep 1
done
[ -n "$heard" ] || { log "FAIL: the director never posted; see $S-director.log"; FAILED=1; }
if [ -z "${FAILED:-}" ]; then
  V=$(get show | jq .version)
  on=$(post auto/on "{\"version\":$V}" | jq -c .auto.driver)
  log "Auto on: $on"
fi

# Every minute: every process up, Auto on, the director heard within 20 s.
# A line of health every 10 minutes; every 3 minutes the memory of the
# console's renderer (the first started), the overlay's and the server's.
fail() { log "FAIL: $*"; FAILED=1; }
next_line=0; next_mem=0
while [ -z "${FAILED:-}" ] && [ "$(date -u +%s)" -lt "$END" ]; do
  now=$(date -u +%s)
  down=""
  for p in "stress-test replay" "broccoli-feeds director" fake-relay.mjs record.mjs watch.mjs target/debug/server; do
    pgrep -f "$p" > /dev/null || down="$down $p"
  done
  # The replay ends with the contest, the recorder a minute after it and
  # the relay stand-in two.
  past=$(( now > START_S + MIN * 60 ))
  [ $past = 1 ] && down=$(echo "$down" | sed 's/stress-test replay//; s/record.mjs//; s/fake-relay.mjs//' | xargs)
  [ -n "$(echo $down)" ] && { fail "stopped:$down"; break; }
  T=$(token)
  auto=$(get show | jq -c '.auto.driver // empty')
  [ -z "$auto" ] && { fail "Auto went off: $(get log/export | jq -c '[.moves[] | select(.action | startswith("auto"))] | last')"; break; }
  heard=$(get suggestions | jq -r '.heard_ms_ago // 999999')
  [ $past = 0 ] && [ "$heard" -gt 20000 ] && { fail "the director last posted $((heard / 1000)) s ago; see $S-director.log"; break; }
  if [ $now -ge $next_mem ]; then
    BROWSER=$(pgrep -o -f 'chrome-headless-shell|chromium' || true)
    if [ -n "$BROWSER" ]; then
      PIDS=$(pstree -p $BROWSER | grep -o '([0-9]*)' | tr -d '()' | paste -sd,)
      ps -o pid=,rss=,args= -p $PIDS 2>/dev/null | grep -- '--type=renderer' \
        | awk -v t=$(date -u +%H:%M:%S) '{print t, "renderer", $1, $2, "kB"}' >> $OUT/$S-mem.log || true
    fi
    echo "$(date -u +%H:%M:%S) server $(ps -o rss= -p $(pgrep -o -f target/debug/server)) kB" >> $OUT/$S-mem.log
    next_mem=$((now + 180))
  fi
  if [ $now -ge $next_line ]; then
    lines() { [ -f "$1" ] && wc -l < "$1" || echo 0; }
    stuck=$(grep -c 'did not reach a terminal status' $OUT/$S-replay.log || true)
    [ "${stuck:-0}" -gt 0 ] && stuck=" UNJUDGED:$stuck" || stuck=""
    log "tape=$(lines $OUT/$S-tape.jsonl) overlay=$(lines $OUT/$S-overlay.jsonl) director heard ${heard} ms ago, Auto on$stuck"
    next_line=$((now + 600))
  fi
  sleep 60
done

T=$(token)
get log/export > $OUT/$S-log-export.json
pkill -f "broccoli-feeds director" || true
pkill -f fake-relay.mjs || true
pkill -f watch.mjs || true
pkill -f record.mjs || true
sleep 2
log "${FAILED:+stopped early; }scoring"
cd /tape
node built.mjs $OUT/$S-tape.jsonl $OUT/$S-log-export.json $OUT/$S-built.json > $OUT/$S-score.log 2>&1
node scorecard7.mjs $OUT/$S-built.json $TEAMS > $OUT/$S-scorecard.json 2>> $OUT/$S-score.log
node extras.mjs $OUT/$S-built.json $OUT/$S-log-export.json $OUT/$S-timeline.json \
  $OUT/$S-overlay.jsonl $OUT/$S-tape.jsonl $TEAMS $OUT/$S-watch.log > $OUT/$S-extras.json 2>> $OUT/$S-score.log
python3 gaps.py $OUT/server.log $OUT/$S-timeline.json $C $OUT/$S-watch.log > $OUT/$S-gaps.txt 2>> $OUT/$S-score.log
node summary.mjs $OUT/$S-scorecard.json $OUT/$S-extras.json $OUT/$S-gaps.txt > $OUT/$S-summary.md 2>> $OUT/$S-score.log
log "done: $S-summary.md"
[ -z "${FAILED:-}" ]
