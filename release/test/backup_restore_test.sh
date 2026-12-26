#!/usr/bin/env bash
# backup.sh and restore.sh against the infra template's own services:
#   - a backup restored on a new machine (empty volumes, other passwords)
#     brings back the rows, the uploaded files and each plugin's tables,
#     owned by that plugin's role, which the app role can still manage;
#   - restoring over a database a newer release migrated leaves nothing of
#     the newer schema;
#   - a restore refuses while a server is connected, and one that fails
#     leaves the database as it was.
# Skips unless Docker and both images are local or can be pulled.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
rel="$(cd "$here/.." && pwd)"
template="$rel/docker-compose.infra.yaml.template"
image_of() { grep -oE -m1 "$1:-[^}]+" "$template" | cut -d- -f2-; }

docker compose version >/dev/null 2>&1 || { echo "PASS (SKIP: no docker compose)"; exit 0; }
for image in "$(image_of POSTGRES_IMAGE)" "$(image_of SEAWEEDFS_IMAGE)"; do
  docker image inspect "$image" >/dev/null 2>&1 || docker pull -q "$image" >/dev/null 2>&1 \
    || { echo "PASS (SKIP: no $image image)"; exit 0; }
done

T="$(mktemp -d)"
p="broccoli-backup-test-$$"
dc() { local n="$1"; shift; docker compose -p "$p-$n" --env-file "$T/$n.env" -f "$template" "$@"; }
cleanup() { for n in old new; do dc "$n" down -v >/dev/null 2>&1 || true; done; rm -rf "$T"; }
trap cleanup EXIT
fail() { echo "FAIL: $*"; exit 1; }

for n in old new; do
  cat > "$T/$n.env" <<EOF
POSTGRES_USER=postgres
POSTGRES_PASSWORD=super-$n
POSTGRES_DB=broccoli
BROCCOLI_DB_USER=broccoli
BROCCOLI_DB_PASSWORD=app-$n
POSTGRES_SHARED_BUFFERS=32MB
REDIS_PASSWORD=unused
BROCCOLI__STORAGE__OBJECT_STORAGE__ACCESS_KEY=access$n
BROCCOLI__STORAGE__OBJECT_STORAGE__SECRET_KEY=secret$n
BROCCOLI__STORAGE__OBJECT_STORAGE__BUCKET=broccoli-blobs
POSTGRES_BIND=127.0.0.1:0
SEAWEEDFS_MASTER_BIND=127.0.0.1:0
SEAWEEDFS_S3_BIND=127.0.0.1:0
EOF
  dc "$n" up -d --wait db seaweedfs >/dev/null 2>&1 || fail "the $n machine did not start"
  dc "$n" run --rm seaweedfs-init >/dev/null 2>&1 || fail "no bucket on the $n machine"
done
# SQL on machine $1 as role $2, over TCP with its password as a server does.
sql() {
  local n="$1" role="$2" pw="app-$1"
  [ "$role" != postgres ] || pw="super-$1"
  [ -z "${3:-}" ] || pw="$3"
  dc "$n" exec -T -e PGPASSWORD="$pw" db psql -qAt -v ON_ERROR_STOP=1 -h 127.0.0.1 -U "$role" -d broccoli
}
on() { # on MACHINE COMMAND...: run one of the scripts against that machine.
  local n="$1"; shift
  BROCCOLI_DB_CONTAINER="$(dc "$n" ps -q db)" BROCCOLI_FILES_CONTAINER="$(dc "$n" ps -q seaweedfs)" "$@"
}
filer() { local n="$1"; shift; dc "$n" exec -T seaweedfs "$@"; }

# What the server's boot leaves: the plugin group, one plugin's role and its
# schema (packages/server/src/plugin_db/schema.rs).
provision="
  GRANT broccoli_group TO broccoli_demo;
  GRANT broccoli_demo TO CURRENT_USER;
  CREATE SCHEMA IF NOT EXISTS plugin_demo AUTHORIZATION broccoli_demo;
  ALTER ROLE broccoli_demo WITH LOGIN INHERIT NOCREATEROLE PASSWORD 'plugin-pw';"
sql old broccoli <<SQL
CREATE TABLE contest (id int PRIMARY KEY, title text);
INSERT INTO contest VALUES (1, 'before');
CREATE TABLE plugin_group_role (name text NOT NULL);
CREATE TABLE plugin_login_secret (role text PRIMARY KEY, password text NOT NULL);
CREATE ROLE broccoli_group NOLOGIN;
CREATE ROLE broccoli_demo NOLOGIN;
INSERT INTO plugin_group_role VALUES ('broccoli_group');
INSERT INTO plugin_login_secret VALUES ('broccoli_demo', 'plugin-pw');
GRANT USAGE ON SCHEMA public TO broccoli_group;
GRANT SELECT ON contest TO broccoli_group;
$provision
SQL
sql old broccoli_demo plugin-pw <<<"CREATE TABLE plugin_demo.score (n int); INSERT INTO plugin_demo.score VALUES (7);"
filer old sh -c 'echo stored > /tmp/blob && weed filer.copy /tmp/blob http://127.0.0.1:8888/buckets/broccoli-blobs/ab/ >/dev/null' \
  || fail "the test could not store a file"

on old "$rel/backup.sh" "$T/backup" >"$T/log" 2>&1 || fail "backup: $(cat "$T/log")"
[ -s "$T/backup/database.dump" ] && [ -s "$T/backup/files.tar" ] || fail "the backup lacks a part: $(ls "$T/backup")"
[ "$(stat -c %a "$T/backup")" = 700 ] || fail "others can read the backup"
[ "$(docker inspect -f '{{.State.Paused}}' "$(dc old ps -q seaweedfs)")" = false ] || fail "the object store was left paused"

# On a new machine.
on new "$rel/restore.sh" --files "$T/backup" >"$T/log" 2>&1 || fail "restore on a new machine: $(cat "$T/log")"
[ "$(sql new broccoli <<<'SELECT title FROM contest')" = before ] || fail "the rows did not come back"
sql new broccoli <<<"$provision" || fail "the app role cannot manage the plugin's role"
[ "$(sql new broccoli_demo plugin-pw <<<'INSERT INTO plugin_demo.score VALUES (8); SELECT count(*) FROM plugin_demo.score, contest')" = 2 ] \
  || fail "the plugin cannot use its own table and read the host's"
dc new up -d --wait seaweedfs >/dev/null 2>&1 || fail "the object store did not come back"
for _ in $(seq 1 40); do
  got="$(filer new wget -q -O - http://127.0.0.1:8888/buckets/broccoli-blobs/ab/blob 2>/dev/null || true)"
  [ "$got" = stored ] && break
  sleep 0.5
done
[ "$got" = stored ] || fail "the uploaded file did not come back"

# Over a database a newer release migrated: a new table refers to an old one.
sql old broccoli <<'SQL'
UPDATE contest SET title = 'after';
CREATE TABLE broadcast_key (contest_id int REFERENCES contest (id));
SQL
# A server still connected.
dc old exec -d db psql -U postgres -d broccoli -c 'SELECT pg_sleep(600)'
for _ in $(seq 1 40); do
  [ "$(sql old postgres <<<"SELECT count(*) FROM pg_stat_activity WHERE query LIKE '%pg_sleep(600)%' AND pid <> pg_backend_pid()")" = 1 ] && break
  sleep 0.25
done
on old "$rel/restore.sh" "$T/backup" >"$T/log" 2>&1 && fail "restored under a connected server"
grep -q 'stop every server and worker first' "$T/log" || fail "a connected server is not named: $(cat "$T/log")"
[ "$(sql old postgres <<<"SELECT count(pg_terminate_backend(pid, 5000)) FROM pg_stat_activity WHERE query LIKE '%pg_sleep(600)%' AND pid <> pg_backend_pid()")" = 1 ] || fail "could not end the test's session"

# A damaged dump changes nothing.
head -c "$(($(stat -c %s "$T/backup/database.dump") - 40))" "$T/backup/database.dump" > "$T/cut.dump"
on old "$rel/restore.sh" "$T/cut.dump" >"$T/log" 2>&1 && fail "a damaged dump restored"
[ "$(sql old broccoli <<<'SELECT title FROM contest')" = after ] || fail "a failed restore changed the database: $(cat "$T/log")"

on old "$rel/restore.sh" "$T/backup/database.dump" >"$T/log" 2>&1 || fail "restore over a migrated database: $(cat "$T/log")"
[ "$(sql old broccoli <<<"SELECT title, to_regclass('broadcast_key') IS NULL FROM contest")" = 'before|t' ] \
  || fail "something of the newer release is left"
echo "PASS"
