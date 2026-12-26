#!/usr/bin/env bash
# release/hotfix.sh against two compose "nodes" on the local engine, reached
# through an ssh stand-in that runs the script here in the node's directory:
# a roll moves both nodes to the new image and refreshes their bundled
# plugins (keeping an enabled optional one), stops after the first node when
# the plugins changed and no admin token is set, puts a node that does not
# turn healthy back on what it ran, and --rollback restores the previous
# image and plugins. Skips unless a busybox image is local or can be pulled.
set -euo pipefail
unset HOTFIX_TEST_FAILURES
here="$(cd "$(dirname "$0")" && pwd)"
script="$(cd "$here/.." && pwd)/hotfix.sh"
fail() { echo "FAIL: $*"; exit 1; }

if ! docker image inspect busybox >/dev/null 2>&1 && ! docker pull -q busybox >/dev/null 2>&1; then
  echo "PASS (SKIP: no busybox image)"
  exit 0
fi

work="$(mktemp -d)"
tag="hotfix-test-$$"
cleanup() {
  for n in node1 node2; do
    (cd "$work/$n" 2>/dev/null && docker compose -p "$tag-$n" down -v >/dev/null 2>&1) || true
  done
  docker image rm -f "$tag:v1" "$tag:v2" "$tag:bad" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

# Images: /plugins holds the default plugins a and b, /plugins-available the
# optional plugin opt; each file names its image.
declare -A images previous
for v in v1 v2 bad; do
  d="$work/img/$v"
  mkdir -p "$d/plugins/a" "$d/plugins/b" "$d/plugins-available/opt"
  for f in plugins/a plugins/b plugins-available/opt; do echo "$v" > "$d/$f/ver"; done
  check="test -f /plugins/a/ver"
  [ "$v" = bad ] && check=false
  cat > "$d/Dockerfile" <<DOCKERFILE
FROM busybox
COPY plugins /plugins
COPY plugins-available /plugins-available
HEALTHCHECK --interval=1s --timeout=1s --retries=2 CMD $check
CMD ["sleep", "100000"]
DOCKERFILE
  docker build -q -t "$tag:$v" "$d" >/dev/null
  images[$v]="$(docker image inspect -f '{{.Id}}' "$tag:$v")"
done

# Nodes on v1, with plugin a and the optional plugin opt enabled.
for n in node1 node2; do
  mkdir -p "$work/$n/plugins"
  cat > "$work/$n/docker-compose.yaml" <<'YAML'
services:
  server:
    image: ${BROCCOLI_SERVER_IMAGE}
    volumes: ["./plugins:/plugins:ro"]
YAML
  echo "BROCCOLI_SERVER_IMAGE=$tag:v1" > "$work/$n/.env.server"
  cp -a "$work/img/v1/plugins/a" "$work/img/v1/plugins-available/opt" "$work/$n/plugins/"
  (cd "$work/$n" && docker compose -p "$tag-$n" --env-file .env.server up -d --wait >/dev/null 2>&1)
done

# Look up the original project independently of the compose command under test.
# Include stopped containers so a stale server cannot hide behind a healthy one.
server_state() {
  local cid format
  cid="$(docker ps -aq --no-trunc --filter "label=com.docker.compose.project=$1" \
    --filter label=com.docker.compose.service=server)" || return 1
  [ -n "$cid" ] || { echo "$1: no server container" >&2; return 1; }
  [[ "$cid" != *$'\n'* ]] || { echo "$1: multiple servers: $cid" >&2; return 1; }
  format='{{.Id}} {{.Image}} {{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{else}}none{{end}}'
  format+=' {{.State.StartedAt}} {{range .Mounts}}{{if eq .Destination "/plugins"}}{{.Type}} {{.RW}} {{.Source}}{{end}}{{end}}'
  docker container inspect -f "$format" "$cid"
}

# ssh runs the script it is sent in the node's directory; curl answers like
# a ready server.
mkdir -p "$work/bin"
cat > "$work/bin/ssh" <<SSH
#!/usr/bin/env bash
$(declare -f server_state)
n="\$1"; shift
if [ "\$*" != "bash -s" ]; then exec bash -c "\$*"; fi
sed "s#/srv/node#$work/\$n#g;s#NODE_PROJECT#$tag-\$n#g" | bash -s || {
  rc=\$?
  # The next ssh call can replace the unhealthy container during rollback.
  if [ -n "\${HOTFIX_TEST_FAILURES:-}" ]; then
    state="\$(server_state "$tag-\$n")" || state=error
    echo "\$n \$state" >> "\$HOTFIX_TEST_FAILURES"
  fi
  exit "\$rc"
}
SSH
cat > "$work/bin/curl" <<'CURL'
#!/usr/bin/env bash
echo '{"reloaded":["a","b","opt"],"new":[],"failed":[]}'
CURL
chmod +x "$work/bin/ssh" "$work/bin/curl"
cat > "$work/hotfix.env" <<ENV
HOTFIX_HOSTS="node1 node2"
HOTFIX_DIR=/srv/node
HOTFIX_COMPOSE="docker compose -p NODE_PROJECT --env-file .env.server -f docker-compose.yaml"
HOTFIX_ENV_FILE=.env.server
HOTFIX_DELIVERY=copy
HOTFIX_HEALTH_TIMEOUT=30
ENV
export PATH="$work/bin:$PATH"
image_of() { sed -n 's/^BROCCOLI_SERVER_IMAGE=//p' "$work/$1/.env.server"; }
ver() { cat "$work/$1/plugins/$2/ver"; }

assert_node() {
  local stage="$1" n="$2" version="$3" state cid image status health started mount plugin actual
  local label="$stage $tag-$n" plugins=(a opt)
  local log="${out:+: $out}"
  state="$(server_state "$tag-$n")" || fail "$label: expected one inspectable server$log"
  read -r cid image status health started mount <<<"$state"
  [ "$image" = "${images[$version]}" ] \
    || fail "$label: expected $version (${images[$version]}), got $image on $cid$log"
  [ "$status $health" = "running healthy" ] || fail "$label: expected running healthy, got $status $health$log"
  [ "$mount" = "bind false $work/$n/plugins" ] \
    || fail "$label: expected read-only bind from $work/$n/plugins, got '${mount:-<none>}'$log"

  if [ "${4:-}" = unchanged ]; then
    [ "$cid $started" = "${previous[$n]}" ] \
      || fail "$label: expected unchanged server ${previous[$n]}, got $cid $started$log"
  fi
  if [ "$version" = v2 ]; then
    plugins+=(b)
  else
    docker exec "$cid" test ! -e /plugins/b || fail "$label: expected /plugins/b absent, test exited $?$log"
  fi
  for plugin in "${plugins[@]}"; do
    actual="$(docker exec "$cid" cat "/plugins/$plugin/ver")" \
      || fail "$label: expected plugin $plugin $version, read failed (exit $?)$log"
    [ "$actual" = "$version" ] || fail "$label: expected plugin $plugin $version, got '$actual'$log"
  done
  previous[$n]="$cid $started"
  echo "$label: $version $image $status $health server=$cid started=$started plugins=${plugins[*]}"
}

out=''
assert_node initial node1 v1
assert_node initial node2 v1

# Without a token, a roll that changes plugins stops after the first node.
out="$(HOTFIX_ADMIN_TOKEN='' "$script" -c "$work/hotfix.env" "$tag:v2" 2>&1)" \
  && fail "a plugin change without a token rolled every node: $out"
grep -q '\[node1\].*press Reload All' <<<"$out" || fail "expected node1 to pause for reload: $out"
[ "$(image_of node1)" = "$tag:v2" ] || fail "node1 not on v2"
[ "$(image_of node2)" = "$tag:v1" ] || fail "node2 moved without the plugins published"
assert_node pause node1 v2
assert_node pause node2 v1 unchanged

# With one, it finishes, and node1 is not restarted again.
out="$(HOTFIX_ADMIN_TOKEN=t "$script" -c "$work/hotfix.env" "$tag:v2" 2>&1)" || fail "roll to v2: $out"
grep -q '\[node1\] already on this image' <<<"$out" || fail "node1 restarted twice"
for n in node1 node2; do
  [ "$(image_of "$n")" = "$tag:v2" ] || fail "$n not on v2"
  [ "$(ver "$n" a)" = v2 ] || fail "$n plugin a not refreshed"
  [ "$(ver "$n" b)" = v2 ] || fail "$n did not get the new default plugin b"
  [ "$(ver "$n" opt)" = v2 ] || fail "$n lost or kept an old optional plugin"
done
assert_node resume node1 v2 unchanged
assert_node resume node2 v2

# A node that does not turn healthy goes back, and the roll stops.
out="$(HOTFIX_TEST_FAILURES="$work/failures" HOTFIX_ADMIN_TOKEN=t "$script" -c "$work/hotfix.env" "$tag:bad" 2>&1)" \
  && fail "an unhealthy image rolled: $out"
grep -Fq '[node1] did not turn healthy; putting it back' <<<"$out" || fail "expected node1 to roll back: $out"
grep -Fq '[node1] going back failed too' <<<"$out" && fail "unhealthy $tag-node1: automatic rollback failed: $out"
# A version mismatch also returns nonzero, so require the failed health check itself.
failures="$(cat "$work/failures")" || fail "unhealthy $tag-node1: expected server state before rollback, got no record: $out"
grep -q ' error$' <<<"$failures" && fail "unhealthy $tag-node1: cannot inspect server before rollback: $failures: $out"
grep -E "^node1 [0-9a-f]+ ${images[bad]} running unhealthy " <<<"$failures" \
  || fail "unhealthy $tag-node1: expected bad (${images[bad]}) running unhealthy, got $failures: $out"
[ "$(image_of node1)" = "$tag:v2" ] || fail "node1 not put back on v2"
[ "$(ver node1 a)" = v2 ] || fail "node1 plugins not put back"
actual="$(ver node1 b)" || actual='<unreadable>'
[ "$actual" = v2 ] || fail "unhealthy $tag-node1: expected host plugin b v2, got '$actual': $out"
actual="$(ver node1 opt)" || actual='<unreadable>'
[ "$actual" = v2 ] || fail "unhealthy $tag-node1: expected host plugin opt v2, got '$actual': $out"
[ "$(image_of node2)" = "$tag:v2" ] || fail "node2 touched after node1 failed"
assert_node unhealthy node1 v2
assert_node unhealthy node2 v2 unchanged

# --rollback returns to what ran before the last completed roll.
out="$(HOTFIX_ADMIN_TOKEN=t "$script" -c "$work/hotfix.env" --rollback 2>&1)" || fail "rollback: $out"
for n in node1 node2; do
  [ "$(image_of "$n")" = "$tag:v1" ] || fail "$n not rolled back to v1"
  [ "$(ver "$n" a)" = v1 ] || fail "$n plugins not rolled back"
  actual="$(ver "$n" opt)" || actual='<unreadable>'
  [ "$actual" = v1 ] || fail "rollback $tag-$n: expected host plugin opt v1, got '$actual': $out"
  [ ! -e "$work/$n/plugins/b" ] || fail "rollback $tag-$n: expected host plugin b absent, found $work/$n/plugins/b: $out"
done
assert_node rollback node1 v1
assert_node rollback node2 v1

# A node whose env file install.sh wrote (the image single-quoted) is seen as
# already on that image, not restarted.
for n in node1 node2; do echo "BROCCOLI_SERVER_IMAGE='$tag:v1'" > "$work/$n/.env.server"; done
out="$(HOTFIX_ADMIN_TOKEN=t "$script" -c "$work/hotfix.env" "$tag:v1" 2>&1)" || fail "roll to the image the nodes run: $out"
for n in node1 node2; do
  grep -q "\[$n\] already on this image" <<<"$out" || fail "$n's quoted image was not recognised"
done
assert_node quoted node1 v1 unchanged
assert_node quoted node2 v1 unchanged

# What this machine lacks is said before any node is touched.
sed 's/^HOTFIX_DELIVERY=.*/HOTFIX_DELIVERY=scp/' "$work/hotfix.env" > "$work/bad.env"
out="$("$script" -c "$work/bad.env" "$tag:v2" 2>&1)" && fail "an unknown delivery was accepted"
grep -q 'HOTFIX_DELIVERY must be pull or copy' <<<"$out" || fail "an unknown delivery is not named: $out"
out="$("$script" -c "$work/hotfix.env" "$tag:missing" 2>&1)" && fail "copy rolled an image this machine lacks"
grep -q 'which does not have it' <<<"$out" || fail "a missing image to copy is not named: $out"
out="$("$script" -c "$work/none.env" "$tag:v2" 2>&1)" && fail "a missing deployment file was accepted"
grep -q 'examples/hotfix.env.example' <<<"$out" || fail "a missing deployment file does not point at the example: $out"
echo "PASS"
