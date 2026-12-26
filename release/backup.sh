#!/usr/bin/env bash
# Backs up this node's database, uploaded files and settings into a new
# directory, which restore.sh reads on this machine or another.
#
#   ./backup.sh [--database-only] [DIR]
#
# Run it on the infra node (or the single host). DIR defaults to
# ./broccoli-backup-<time>. It holds:
#
#   database.dump   the database (pg_dump's custom format)
#   files.tar       the object store: test data, attachments, archives.
#                   Absent with --database-only, or when the files are kept
#                   in the database.
#   settings/       this node's env files, passwords included: keep the
#                   backup as safe as the machine itself.
#
# Contests keep running while the database is dumped. The object store is
# paused while its files are copied, so uploads and judging wait until it is
# done: take a full backup outside contest hours, and --database-only at any
# time.
#
# The database and object store are the running Compose services "db" and
# "seaweedfs". With more than one deployment on the machine, name theirs in
# BROCCOLI_DB_CONTAINER and BROCCOLI_FILES_CONTAINER.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib/backup.sh
. "$here/lib/backup.sh"

files=true
dir=""
while [ $# -gt 0 ]; do
  case "$1" in
    --database-only) files=false ;;
    -h | --help) sed -n '2,7p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    -*) die "unknown option: $1" ;;
    *) [ -z "$dir" ] || die "one directory only"; dir="$1" ;;
  esac
  shift
done
dir="${dir:-./broccoli-backup-$(date -u +%Y%m%dT%H%M%SZ)}"
[ ! -e "$dir" ] || die "$dir exists already: name a new directory"

db="$(service_container db BROCCOLI_DB_CONTAINER)"
[ -n "$db" ] || die "no running database here: run this on the infra node or the single host"
store=""
! $files || store="$(service_container seaweedfs BROCCOLI_FILES_CONTAINER)"

umask 077
mkdir -p "$dir/settings"

echo "Dumping the database..."
docker exec "$db" sh -c 'pg_dump -U "$POSTGRES_USER" -Fc "$POSTGRES_DB"' > "$dir/database.dump.partial"
mv "$dir/database.dump.partial" "$dir/database.dump"

# After the dump: a file is stored before the row that names it, so every row
# in the dump finds its file.
if [ -n "$store" ]; then
  echo "Copying the object store (paused meanwhile)..."
  trap 'docker unpause "$store" >/dev/null 2>&1 || true' EXIT
  docker pause "$store" >/dev/null
  docker cp "$store:/data" - > "$dir/files.tar.partial"
  docker unpause "$store" >/dev/null
  trap - EXIT
  mv "$dir/files.tar.partial" "$dir/files.tar"
fi

for file in "$here"/.env.* "$here"/compose/.env.* "$here/connection.env" "$here/server-secrets.env"; do
  case "$file" in *.example) continue ;; esac
  [ ! -f "$file" ] || cp "$file" "$dir/settings/"
done

echo "Backed up to $dir ($(du -sh "$dir" | cut -f1)):"
ls "$dir"
[ -n "$store" ] || ! $files || echo "No object store runs here, so there is no files.tar: files kept in the database are in the dump."
echo "Copy it to another machine. ./restore.sh puts it back."
