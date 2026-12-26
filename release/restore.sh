#!/usr/bin/env bash
# Puts back what backup.sh saved, on the same machine or on a new one.
#
#   ./restore.sh [--files] BACKUP
#
# BACKUP is a backup directory, or one database dump. Run it on the infra
# node (or the single host), with every server and worker stopped. On a new
# machine, install the infra role first.
#
# The database is replaced whole. The one it replaces is kept under another
# name, and comes back by itself when the restore fails, so a failed restore
# changes nothing.
#
# --files also replaces the object store with the backup's files.tar. A new
# machine needs it. Going back on the same machine does not: stored files are
# named by their content and never change.
#
# A plain pg_restore is not enough. Each plugin's tables belong to a database
# role of its own, which no dump carries, and an older dump restored over a
# migrated database leaves a mix of the two.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib/backup.sh
. "$here/lib/backup.sh"

files=false
backup=""
while [ $# -gt 0 ]; do
  case "$1" in
    --files) files=true ;;
    -h | --help) sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    -*) die "unknown option: $1" ;;
    *) [ -z "$backup" ] || die "one backup only"; backup="$1" ;;
  esac
  shift
done
[ -n "$backup" ] || die "usage: ./restore.sh [--files] BACKUP"
dump="$backup"
[ ! -d "$backup" ] || dump="$backup/database.dump"
[ -f "$dump" ] || die "no database dump at $dump"
! $files || [ -f "$backup/files.tar" ] || die "--files needs $backup/files.tar"

db="$(service_container db BROCCOLI_DB_CONTAINER)"
[ -n "$db" ] || die "no running database here: install the infra or single-host role first"
store=""
if $files; then
  store="$(service_container seaweedfs BROCCOLI_FILES_CONTAINER)"
  [ -n "$store" ] || die "no running object store here to put the files in"
fi

env_of() { docker exec "$db" printenv "$1" || die "the database container does not set $1"; }
superuser="$(env_of POSTGRES_USER)"
name="$(env_of POSTGRES_DB)"
app="$(env_of BROCCOLI_DB_USER)"
# psql in the maintenance database, so the restored one can be renamed.
admin_sql() { docker exec -i "$db" psql -qAt -v ON_ERROR_STOP=1 -U "$superuser" -d postgres -v name="$name" -v app="$app" "$@"; }
from_dump() { docker exec -i "$db" pg_restore "$@" < "$dump"; }

# A plugin's role is named after the database, so its tables would belong to
# no plugin in a database of another name.
dumped="$(from_dump -l | sed -n 's/^; *dbname: //p')" || die "$dump is not a database dump"
[ "$dumped" = "$name" ] || die "the dump is of a database named \"$dumped\", and this node's is \"$name\": install with POSTGRES_DB=$dumped"

open="$(admin_sql <<<"SELECT count(*) FROM pg_stat_activity WHERE datname = :'name';")"
[ "$open" = 0 ] || die "$open connections to the database are open: stop every server and worker first"

# The plugin roles the dump's tables belong to: the group, and each plugin's
# own. The app role creates them, since it manages them from then on.
echo "Creating the plugins' database roles..."
roles="$(from_dump -a -t plugin_group_role -t plugin_login_secret -f - |
  awk -F'\t' '/^COPY /{ rows = 1; next } /^\\\.$/{ rows = 0 } rows { print $1 }')"
while IFS= read -r role; do
  [ -n "$role" ] || continue
  admin_sql -v role="$role" <<'SQL'
SET ROLE :"app";
SELECT format('CREATE ROLE %I NOLOGIN', :'role')
  WHERE NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = :'role') \gexec
SQL
done <<<"$roles"

old="${name}_before_$(date -u +%Y%m%dT%H%M%SZ)"
put_back() {
  echo "The restore failed; putting the previous database back." >&2
  admin_sql -v old="$old" <<'SQL'
DROP DATABASE IF EXISTS :"name";
ALTER DATABASE :"old" RENAME TO :"name";
SQL
}
echo "Restoring the database..."
admin_sql -v old="$old" <<<'ALTER DATABASE :"name" RENAME TO :"old";'
trap put_back EXIT
admin_sql <<<'CREATE DATABASE :"name" OWNER :"app" TEMPLATE template0;'
from_dump -U "$superuser" -d "$name" --exit-on-error
trap - EXIT

if $files; then
  echo "Restoring the object store..."
  image="$(docker inspect -f '{{.Image}}' "$store")"
  docker stop "$store" >/dev/null
  docker run --rm --volumes-from "$store" --entrypoint sh "$image" -c 'find /data -mindepth 1 -delete'
  docker cp - "$store:/" < "$backup/files.tar"
  docker start "$store" >/dev/null
fi

cat <<EOF
Restored. Start the servers of the release the backup was taken with (or a
newer one), then the workers.
The database it replaced is kept as $old. Once all is well, drop it:
  docker exec ${db:0:12} dropdb -U $superuser $old
EOF
