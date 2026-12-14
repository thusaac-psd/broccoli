#!/usr/bin/env bash
# Upgrades a database from one server image to another, the way a contest
# host does, and fails unless the newer server comes up with every plugin
# loaded.
#
#   scripts/upgrade-check.sh OLD_IMAGE NEW_IMAGE
#
# A server of OLD_IMAGE sets up an empty database with every plugin its image
# bundles enabled, the optional ones included, so each plugin creates its
# tables. It stops, and a server of NEW_IMAGE starts on the same database and
# Redis with the plugins NEW_IMAGE bundles. The check passes once the newer
# server's /healthz reports every enabled plugin loaded. A migration or a
# plugin schema that cannot upgrade what the older release left fails it,
# with the server's log.
#
# It runs the release's own Compose files (the infra node's database and
# Redis, the server role), so the database roles and ownership are the ones
# a deployment has. Needs Docker with Compose, curl and jq.
set -euo pipefail

if [ $# -ne 2 ]; then
  echo "usage: $0 OLD_IMAGE NEW_IMAGE" >&2
  exit 2
fi
old_image=$1
new_image=$2

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work="$(mktemp -d)"
project="broccoli-upgrade-check-$$"
port="${BROCCOLI_UPGRADE_CHECK_PORT:-3199}"
# How long a server has to report every plugin loaded.
ready_secs="${BROCCOLI_UPGRADE_CHECK_READY_SECS:-240}"

compose() {
  docker compose -p "$project" --project-directory "$work" --env-file "$work/.env" \
    -f "$repo/release/docker-compose.infra.yaml.template" \
    -f "$repo/release/docker-compose.server.yaml.template" "$@"
}

cleanup() {
  compose down -v --remove-orphans >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

# Writes the Compose env for a server of image $1.
write_env() {
  cat > "$work/.env" <<EOF
BROCCOLI_SERVER_IMAGE=$1
POSTGRES_USER=postgres
POSTGRES_PASSWORD=upgrade-check-superuser
POSTGRES_DB=broccoli
BROCCOLI_DB_USER=broccoli
BROCCOLI_DB_PASSWORD=upgrade-check-app
POSTGRES_BIND=127.0.0.1:0
POSTGRES_SHARED_BUFFERS=128MB
POSTGRES_EFFECTIVE_CACHE_SIZE=256MB
REDIS_PASSWORD=upgrade-check-redis
REDIS_BIND=127.0.0.1:0
REDIS_MAXMEMORY=256mb
BROCCOLI_HTTP_BIND=127.0.0.1:$port
BROCCOLI__DATABASE__URL=postgres://broccoli:upgrade-check-app@db:5432/broccoli
BROCCOLI__MQ__URL=redis://:upgrade-check-redis@redis:6379
BROCCOLI__AUTH__JWT_SECRET=upgrade-check-jwt-secret-of-at-least-32-bytes
BROCCOLI__STORAGE__BACKEND=database
BROCCOLI__STORAGE__OBJECT_STORAGE__ENDPOINT=
BROCCOLI__STORAGE__OBJECT_STORAGE__ACCESS_KEY=
BROCCOLI__STORAGE__OBJECT_STORAGE__SECRET_KEY=
BROCCOLI__SERVER__ID=
BROCCOLI_BOOTSTRAP_ADMIN_PASSWORD=upgrade-check-admin
EOF
}

# Stages every plugin image $1 bundles, default and optional, as the server's
# plugins directory: all of them load at boot.
stage_plugins() {
  rm -rf "$work/plugins"
  mkdir -p "$work/plugins"
  local cid
  cid="$(docker create "$1")"
  docker cp "$cid:/plugins/." "$work/plugins/"
  docker cp "$cid:/plugins-available/." "$work/plugins/" 2>/dev/null || true
  docker rm "$cid" >/dev/null
  # The server runs as uid 65532 and only reads them.
  chmod -R a+rX "$work/plugins"
  echo "plugins: $(find "$work/plugins" -mindepth 1 -maxdepth 1 -type d -printf '%f ' | sort)"
}

# Waits until the server reports every enabled plugin loaded; prints its log
# and fails if it exits or runs out of time first.
wait_ready() {
  local label=$1 body="" deadline=$((SECONDS + ready_secs))
  while [ "$SECONDS" -lt "$deadline" ]; do
    body="$(curl -s --max-time 5 "http://127.0.0.1:$port/healthz" || true)"
    if [ "$(jq -r '.status + "/" + .plugins' <<<"$body" 2>/dev/null)" = "ok/ok" ]; then
      echo "$label: ready ($(jq -c '{version, git_sha}' <<<"$body"))"
      return 0
    fi
    # The role restarts a server that exits, so a failed boot shows as a
    # restart as well as a stopped container.
    if [ "$(docker inspect -f '{{.State.Running}}/{{.RestartCount}}' "$(compose ps -aq server)" 2>/dev/null)" != true/0 ]; then
      echo "::error::$label: the server exited before it was ready" >&2
      compose logs --no-color --tail=300 server >&2 || true
      return 1
    fi
    sleep 2
  done
  echo "::error::$label: not ready after ${ready_secs}s; last /healthz: ${body:-no answer}" >&2
  compose logs --no-color --tail=300 server >&2 || true
  return 1
}

echo "== $old_image sets up the database"
write_env "$old_image"
stage_plugins "$old_image"
compose up -d --wait db redis
compose up -d --no-deps server
wait_ready "$old_image"
compose stop server >/dev/null
compose rm -f server >/dev/null

echo "== $new_image upgrades it"
write_env "$new_image"
stage_plugins "$new_image"
compose up -d --no-deps server
wait_ready "$new_image"
echo "upgrade check passed: $old_image -> $new_image"
