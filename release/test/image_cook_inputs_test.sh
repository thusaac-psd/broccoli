#!/usr/bin/env bash
# cargo chef's recipe carries only the workspace members' manifests, so a path
# the root Cargo.toml names outside them (a [patch] crate under third_party/)
# must be copied into the builder before `cargo chef cook`, or cook fails with
# "patch location ... does not contain packages". Every image that cooks
# copies each such path first.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
fail() { echo "FAIL: $*"; exit 1; }

# The paths [patch.*] tables point at.
paths="$(awk '
  /^\[/                      { in_patch = ($0 ~ /^\[patch\./) }
  in_patch && /path *= *"/   { match($0, /path *= *"[^"]+"/); p = substr($0, RSTART, RLENGTH)
                               sub(/^path *= *"/, "", p); sub(/"$/, "", p); print p }
' "$root/Cargo.toml")"
[ -n "$paths" ] || { echo "PASS: no [patch] paths to copy"; exit 0; }

for df in "$root"/Dockerfile.server "$root"/Dockerfile.worker; do
  name="$(basename "$df")"
  grep -q 'cargo chef cook' "$df" || continue
  for p in $paths; do
    top="${p%%/*}"
    awk -v top="$top" -v f="$name" -v p="$p" '
      /^FROM /                                   { copied = 0 }
      /^COPY / && ($2 == top || $2 == p || $2 == ".") { copied = 1 }
      /cargo chef cook/ && !copied               { print f ": cargo chef cook runs before " p " is copied"; bad = 1 }
      END                                        { exit bad }
    ' "$df" || fail "$name cooks without the [patch] crate at $p"
  done
done
echo "PASS: every image copies the [patch] crates ($paths) before cargo chef cook"
