#!/usr/bin/env bash
# Rolls a server image onto the server nodes of one deployment, one node at a
# time: the hotfix path, which needs no release bundle. Run it from any
# machine that can SSH to the nodes (and, to copy the image, has Docker).
#
#   release/hotfix.sh [-c FILE] [--stop-all] [--dry-run] IMAGE
#   release/hotfix.sh [-c FILE] --rollback
#
# IMAGE is a server image, for example the one CI builds for every master
# commit: ghcr.io/thusaac-psd/broccoli/broccoli-server:sha-<commit>.
#
# The deployment is described by an env file (default ./hotfix.env; see
# release/examples/hotfix.env.example), so a new contest's servers or a lab
# need only a new file:
#
#   HOTFIX_HOSTS         SSH targets of the server nodes, space separated, in
#                        roll order.
#   HOTFIX_DIR           The install directory on every node (the one with
#                        the compose file, the env file and ./plugins).
#   HOTFIX_COMPOSE       The compose command there, e.g.
#                        "docker compose --env-file .env.server -f docker-compose.server.yaml".
#   HOTFIX_ENV_FILE      The env file that sets BROCCOLI_SERVER_IMAGE.
#   HOTFIX_SERVICE       The compose service (default: server).
#   HOTFIX_DELIVERY      pull: each node pulls the image (through
#                        HOTFIX_PULL_MIRROR when set, e.g. ghcr.nju.edu.cn).
#                        copy: this machine streams it over SSH, for nodes
#                        with no registry access (a lab LAN).
#   HOTFIX_PULL_MIRROR   Optional registry host that mirrors the image's.
#   HOTFIX_SSH_OPTS      Optional extra ssh options.
#   HOTFIX_HEALTH_TIMEOUT  Seconds a node may take to turn healthy (default 180).
#   HOTFIX_ADMIN_TOKEN   An access token with plugin:manage. Better set in the
#                        environment than in the file. See below.
#
# Every node gets the image first, and the bundled plugins in ./plugins are
# refreshed from the image's /plugins (optional plugins the node enabled are
# taken from the image's /plugins-available), so nothing restarts until every
# node is ready. Then each node restarts on the new image and must report
# healthy before the next one starts. A node that does not turns back to what
# it ran, and the roll stops. --stop-all stops every node first and starts
# them in turn, for a release whose migrations are not additive
# (release/docs/upgrade.md, "Which Upgrades Can Roll"). --rollback puts every
# node back on the image and plugins it ran before the last roll.
#
# A server compares the bundled plugins on its disk with the version the
# fleet published (each plugin's content hash in the database), and serves a
# plugin whose files differ as a mismatched copy. So when the image changes a
# bundled plugin, the first node to restart reloads every plugin
# (/api/v1/admin/plugins/reload-all, sent to that node itself), which
# publishes its files; the nodes still on the old image serve the old copy as
# mismatched until they restart moments later. Without HOTFIX_ADMIN_TOKEN the
# roll stops after the first node and says to press Reload All on that
# node's admin Plugins page before running it again.
#
# The roll does not back up the database. Take a dump first when the image
# brings migrations (release/docs/upgrade.md, "Back Up Before Upgrading").
set -euo pipefail

config=./hotfix.env
stop_all=false
dry_run=false
rollback=false
image=""

usage() {
  sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'
  exit 2
}

while [ $# -gt 0 ]; do
  case "$1" in
    -c) config="${2:?-c needs a file}"; shift 2 ;;
    --stop-all) stop_all=true; shift ;;
    --dry-run) dry_run=true; shift ;;
    --rollback) rollback=true; shift ;;
    -h|--help) usage ;;
    -*) echo "unknown option: $1" >&2; usage ;;
    *) image="$1"; shift ;;
  esac
done

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
[ -f "$config" ] || { echo "no deployment file $config: copy $here/examples/hotfix.env.example there and fill it in, or pass -c FILE" >&2; exit 2; }
# shellcheck disable=SC1090
. "$config"
: "${HOTFIX_HOSTS:?set HOTFIX_HOSTS in $config}"
: "${HOTFIX_DIR:?set HOTFIX_DIR in $config}"
: "${HOTFIX_COMPOSE:?set HOTFIX_COMPOSE in $config}"
: "${HOTFIX_ENV_FILE:?set HOTFIX_ENV_FILE in $config}"
HOTFIX_SERVICE="${HOTFIX_SERVICE:-server}"
HOTFIX_DELIVERY="${HOTFIX_DELIVERY:-pull}"
HOTFIX_PULL_MIRROR="${HOTFIX_PULL_MIRROR:-}"
HOTFIX_HEALTH_TIMEOUT="${HOTFIX_HEALTH_TIMEOUT:-180}"
HOTFIX_ADMIN_TOKEN="${HOTFIX_ADMIN_TOKEN:-}"
read -r -a hosts <<<"$HOTFIX_HOSTS"
if ! $rollback && [ -z "$image" ]; then usage; fi
case "$HOTFIX_DELIVERY" in
  pull|copy) ;;
  *) echo "HOTFIX_DELIVERY must be pull or copy, not '$HOTFIX_DELIVERY'" >&2; exit 2 ;;
esac

# The tools this machine runs the roll with, checked before any node is
# touched: ssh to reach the nodes; docker to read (and, with copy, send) the
# image; jq and docker buildx to read a registry's manifest.
need() { command -v "$1" >/dev/null 2>&1 || { echo "this machine needs $1: $2" >&2; exit 2; }; }
need ssh "install an OpenSSH client"
if ! $rollback; then
  need docker "install Docker Engine"
  if [ "$HOTFIX_DELIVERY" = pull ]; then
    need jq "install jq with your OS package manager"
    docker buildx version >/dev/null 2>&1 \
      || { echo "this machine needs docker buildx to read the image's digest from its registry: install the Docker buildx plugin" >&2; exit 2; }
  fi
  if [ "$HOTFIX_DELIVERY" = copy ] && ! docker image inspect "$image" >/dev/null 2>&1; then
    echo "HOTFIX_DELIVERY=copy sends $image from this machine, which does not have it: docker load or pull it here first" >&2
    exit 2
  fi
fi

log() { printf '%s %s\n' "$(date -u +%H:%M:%S)" "$*" >&2; }

# Runs one of the remote_* steps below on a node, in HOTFIX_DIR, with the
# deployment's settings and every remote_* function sent along.
remote() {
  local host="$1" step="$2"
  if $dry_run; then
    log "[$host] would run $step"
    return 0
  fi
  local prelude
  prelude="$(printf 'set -euo pipefail; cd %q; COMPOSE=%q; ENV_FILE=%q; SERVICE=%q; HEALTH_TIMEOUT=%q; IMAGE=%q; MIRROR=%q; TOKEN=%q' \
    "$HOTFIX_DIR" "$HOTFIX_COMPOSE" "$HOTFIX_ENV_FILE" "$HOTFIX_SERVICE" "$HOTFIX_HEALTH_TIMEOUT" "$image" \
    "$HOTFIX_PULL_MIRROR" "$HOTFIX_ADMIN_TOKEN")"
  # Expanded here on purpose: the node gets the settings and the functions.
  # shellcheck disable=SC2086,SC2087,SC2046
  ssh ${HOTFIX_SSH_OPTS:-} "$host" bash -s <<EOS
$prelude
$(declare -f $(compgen -A function remote_))
$step
EOS
}

# The digests of the image's layers, joined by commas, which every node must
# end up with. They name an image's content the same way everywhere. An image
# ID does not: it is the config's digest in one of Docker's image stores and
# the manifest's in the other (containerd's, the default of a fresh install).
expected_layers() {
  if [ "$HOTFIX_DELIVERY" = copy ]; then
    docker image inspect -f '{{join .RootFS.Layers ","}}' "$image"
    return
  fi
  # A multi-platform image answers with one config for each platform.
  docker buildx imagetools inspect "$image" --format '{{json .Image}}' |
    jq -er '(.["linux/amd64"] // .).rootfs.diff_ids | join(",")'
}

# --- remote steps (defined here, sent to each node) -------------------------
# They read the settings remote() sets on the node: COMPOSE, ENV_FILE,
# SERVICE, HEALTH_TIMEOUT, IMAGE and MIRROR.
# shellcheck disable=SC2153

remote_pull() {
  local from="$IMAGE"
  if [ -n "${MIRROR:-}" ]; then
    from="$MIRROR/${IMAGE#*/}"
  fi
  docker pull -q "$from" >/dev/null  # offline-ok: HOTFIX_DELIVERY=pull, for nodes that reach a registry
  [ "$from" = "$IMAGE" ] || docker tag "$from" "$IMAGE"
}

remote_image_layers() {
  docker image inspect -f '{{join .RootFS.Layers ","}}' "$IMAGE"
}

# Fills plugins.next from the image: every plugin ./plugins has, in the
# image's version.
remote_stage_plugins() {
  rm -rf plugins.next plugins.image
  local cid
  cid="$(docker create "$IMAGE")"
  mkdir plugins.image
  docker cp "$cid:/plugins" plugins.image/default
  docker cp "$cid:/plugins-available" plugins.image/optional 2>/dev/null || true
  docker rm "$cid" >/dev/null
  mkdir plugins.next
  local p name
  for p in plugins/*/; do
    [ -d "$p" ] || continue
    name="$(basename "$p")"
    if [ -d "plugins.image/default/$name" ]; then
      cp -a "plugins.image/default/$name" plugins.next/
    elif [ -d "plugins.image/optional/$name" ]; then
      cp -a "plugins.image/optional/$name" plugins.next/
    else
      echo "keeping $name: the image does not have it" >&2
      cp -a "$p" plugins.next/
    fi
  done
  # A plugin the image newly bundles as default is enabled from now on.
  for p in plugins.image/default/*/; do
    name="$(basename "$p")"
    [ -d "plugins.next/$name" ] || cp -a "$p" plugins.next/
  done
  rm -rf plugins.image
}

# KEY's value in the env file, unquoted: install.sh writes KEY='...', a roll
# writes the image bare.
remote_env() {
  sed -n "s/^$1=//p" "$ENV_FILE" | tail -1 | sed "s/^'\\(.*\\)'\$/\\1/"
}

remote_current_image() {
  remote_env BROCCOLI_SERVER_IMAGE
}

remote_wait_healthy() {
  local cid status deadline=$((SECONDS + HEALTH_TIMEOUT))
  while [ $SECONDS -lt $deadline ]; do
    cid="$($COMPOSE ps -q "$SERVICE")"
    if [ -n "$cid" ]; then
      status="$(docker inspect -f '{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}' "$cid")"
      case "$status" in
        healthy) return 0 ;;
        unhealthy|exited|dead) break ;;
      esac
    fi
    sleep 2
  done
  $COMPOSE logs --tail=60 "$SERVICE" >&2 || true
  return 1
}

remote_switch() {
  # What this node ran, to go back to if it does not come up. Once it does,
  # remote_commit keeps it for --rollback.
  rm -rf plugins.undo .hotfix-undo-image
  remote_current_image > .hotfix-undo-image
  cp -a plugins plugins.undo
  rm -rf plugins.old
  mv plugins plugins.old
  mv plugins.next plugins
  rm -rf plugins.old
  if grep -q '^BROCCOLI_SERVER_IMAGE=' "$ENV_FILE"; then
    sed -i "s|^BROCCOLI_SERVER_IMAGE=.*|BROCCOLI_SERVER_IMAGE=$IMAGE|" "$ENV_FILE"
  else
    echo "BROCCOLI_SERVER_IMAGE=$IMAGE" >> "$ENV_FILE"
  fi
}

remote_start() {
  $COMPOSE up -d --pull never --no-deps "$SERVICE" >/dev/null
  remote_wait_healthy
}

# Whether this roll changes the node's bundled plugins.
remote_plugins_changed() {
  ! diff -rq plugins.undo plugins >/dev/null
}

remote_on_image() {
  [ "$(remote_current_image)" = "$IMAGE" ]
}

# The node's own HTTP address, from the env file's BROCCOLI_HTTP_BIND.
remote_url() {
  local port
  port="$(remote_env BROCCOLI_HTTP_BIND)"
  port="${port##*:}"
  echo "http://127.0.0.1:${port:-3000}"
}

# Waits until the node answers /readyz, the probe the gateways route by, so
# it takes browsers again before the next node goes down.
remote_wait_ready() {
  local deadline=$((SECONDS + HEALTH_TIMEOUT))
  while [ $SECONDS -lt $deadline ]; do
    if curl -fsS -o /dev/null --max-time 2 "$(remote_url)/readyz"; then  # offline-ok: the node's own server
      return 0
    fi
    sleep 1
  done
  echo "not ready after ${HEALTH_TIMEOUT}s" >&2
  return 1
}

# Publishes this node's plugin files to the fleet (see the header).
remote_reload_plugins() {
  curl -fsS -o /dev/null -X POST -H "Authorization: Bearer $TOKEN" "$(remote_url)/api/v1/admin/plugins/reload-all"  # offline-ok: the node's own server
}

remote_stop() {
  $COMPOSE stop "$SERVICE" >/dev/null
}

remote_commit() {
  rm -rf plugins.prev
  mv plugins.undo plugins.prev
  mv .hotfix-undo-image .hotfix-previous-image
}

# Puts the node back on an image and plugins kept by remote_switch:
# remote_back_to .hotfix-undo-image plugins.undo (this roll) or
# remote_back_to .hotfix-previous-image plugins.prev (--rollback).
remote_back_to() {
  if [ ! -f "$1" ] || [ ! -d "$2" ]; then
    echo "nothing to go back to" >&2
    return 1
  fi
  local previous
  previous="$(cat "$1")"
  rm -rf plugins
  cp -a "$2" plugins
  sed -i "s|^BROCCOLI_SERVER_IMAGE=.*|BROCCOLI_SERVER_IMAGE=$previous|" "$ENV_FILE"
  $COMPOSE up -d --pull never --no-deps "$SERVICE" >/dev/null
  remote_wait_healthy
}

# --- the roll ---------------------------------------------------------------

if $rollback; then
  for host in "${hosts[@]}"; do
    log "[$host] rolling back"
    remote "$host" "remote_back_to .hotfix-previous-image plugins.prev"
    log "[$host] healthy on the previous image"
  done
  exit 0
fi

want="$(expected_layers)"
[ -n "$want" ] || { echo "cannot read the layers of $image" >&2; exit 1; }
log "image $image"

# 1. Every node gets the image and its plugins before anything restarts.
pids=()
for host in "${hosts[@]}"; do
  (
    if [ "$HOTFIX_DELIVERY" = copy ]; then
      log "[$host] copying the image"
      if ! $dry_run; then
        # shellcheck disable=SC2086
        docker save "$image" | gzip -1 | ssh ${HOTFIX_SSH_OPTS:-} "$host" 'gunzip | docker load -q' >/dev/null
      fi
    else
      log "[$host] pulling the image${HOTFIX_PULL_MIRROR:+ through $HOTFIX_PULL_MIRROR}"
      remote "$host" remote_pull
    fi
    if ! $dry_run; then
      got="$(remote "$host" remote_image_layers)"
      if [ "$got" != "$want" ]; then
        log "[$host] has another image under the name $image: refusing to roll"
        exit 1
      fi
    fi
    remote "$host" remote_stage_plugins
    log "[$host] image and plugins staged"
  ) &
  pids+=("$!")
done
for pid in "${pids[@]}"; do
  wait "$pid" || { log "a node could not take the image; nothing restarted"; exit 1; }
done

# 2. Restart, one node at a time (or all stopped first).
if $stop_all; then
  for host in "${hosts[@]}"; do
    log "[$host] stopping"
    remote "$host" remote_stop
  done
fi
for host in "${hosts[@]}"; do
  if ! $dry_run && remote "$host" remote_on_image; then
    log "[$host] already on this image"
    # Only started again after --stop-all, never switched: what it ran before
    # this image stays what --rollback goes back to.
    if $stop_all && ! { remote "$host" remote_start && remote "$host" remote_wait_ready; }; then
      log "[$host] did not come back; stopping here"
      exit 1
    fi
    continue
  fi
  log "[$host] restarting on the new image"
  remote "$host" remote_switch
  if ! remote "$host" remote_start; then
    log "[$host] did not turn healthy; putting it back"
    remote "$host" "remote_back_to .hotfix-undo-image plugins.undo" ||
      log "[$host] going back failed too: look at it now"
    exit 1
  fi
  log "[$host] healthy"
  changed=false
  if ! $dry_run && remote "$host" remote_plugins_changed; then changed=true; fi
  remote "$host" remote_commit
  if [ "$host" = "${hosts[0]}" ] && $changed; then
    if [ -z "$HOTFIX_ADMIN_TOKEN" ]; then
      log "[$host] the image changes bundled plugins: press Reload All on this node's admin"
      log "Plugins page, then run this again to roll the other nodes"
      exit 1
    fi
    log "[$host] publishing its plugins"
    if ! remote "$host" remote_reload_plugins; then
      log "[$host] its plugins were not published: press Reload All on this node's admin"
      log "Plugins page, then run this again to roll the other nodes"
      exit 1
    fi
  fi
  # A node serving a mismatched copy is not ready, so this comes after the
  # publish above.
  if ! remote "$host" remote_wait_ready; then
    log "[$host] is healthy but not ready (see the admin System page); stopping here"
    exit 1
  fi
  log "[$host] ready for traffic"
done
log "done: ${#hosts[@]} node(s) on $image"
