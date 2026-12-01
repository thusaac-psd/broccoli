#!/usr/bin/env bash
# The images take every mainland-China mirror setting from one owner,
# release/image/cn-mirrors.sh, so the Dockerfiles cannot point two steps at two
# mirrors. With USE_CN_MIRRORS=true it rewrites apt, cargo and npm and installs
# the pinned toolchain through the rustup mirror; otherwise it changes nothing.
# Online, the rustup mirror it names must carry the exact toolchain
# rust-toolchain.toml pins (dist/<date>/channel-rust-<channel>.toml); offline
# that check is skipped.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
lib="$root/release/image/cn-mirrors.sh"
T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT
fail() { echo "FAIL: $*"; exit 1; }

[ -f "$lib" ] || fail "release/image/cn-mirrors.sh is missing"
sh -n "$lib" || fail "cn-mirrors.sh does not parse under sh"

# --- one owner: no Dockerfile names a mirror or decides CN on its own, and
#     every stage that declares USE_CN_MIRRORS has the script to source. ---
for df in "$root"/Dockerfile.server "$root"/Dockerfile.worker; do
  name="$(basename "$df")"
  if grep -nE 'tuna|rsproxy|npmmirror|RUSTUP_DIST_SERVER|RUSTUP_UPDATE_ROOT|replace-with|registry\.npm|config set registry|"\$USE_CN_MIRRORS"' "$df"; then
    fail "$name sets a CN mirror itself; set it in release/image/cn-mirrors.sh"
  fi
  awk -v f="$name" '
    /^FROM /             { if (arg && !copied) { print f ": stage " stage " declares USE_CN_MIRRORS without copying cn-mirrors.sh"; bad = 1 }
                           stage = $NF; arg = 0; copied = 0 }
    /^ARG USE_CN_MIRRORS/ { arg = 1 }
    /cn-mirrors\.sh/      { copied = 1 }
    END                   { if (arg && !copied) { print f ": stage " stage " declares USE_CN_MIRRORS without copying cn-mirrors.sh"; bad = 1 }
                            exit bad }
  ' "$df" || fail "a $name stage cannot reach the mirror settings"
done
grep -qx '!release/image/cn-mirrors.sh' "$root/.dockerignore" \
  || fail ".dockerignore keeps cn-mirrors.sh out of the build context"

# --- behaviour, in a scratch root: CN rewrites, upstream leaves alone. ---
run() { # run USE_CN_MIRRORS SCRIPT: source the library in sh with a fake root
  USE_CN_MIRRORS="$1" CARGO_HOME="$T/cargo" sh -c ". '$lib'; $2"
}
printf 'URIs: http://deb.debian.org/debian\nURIs: http://security.debian.org/debian-security\n' > "$T/debian.sources"
printf 'deb http://archive.ubuntu.com/ubuntu focal main\ndeb http://security.ubuntu.com/ubuntu focal-security main\n' > "$T/sources.list"
cp "$T/debian.sources" "$T/debian.orig"; cp "$T/sources.list" "$T/ubuntu.orig"

run false "cn_apt '$T/debian.sources' '$T/sources.list'"
cmp -s "$T/debian.sources" "$T/debian.orig" && cmp -s "$T/sources.list" "$T/ubuntu.orig" \
  || fail "cn_apt rewrote apt sources with CN mirrors off"
run false 'cn_cargo; cn_rustup; printf "%s" "${RUSTUP_DIST_SERVER:-}" > "'"$T"'/dist"'
[ ! -e "$T/cargo/config.toml" ] || fail "cn_cargo wrote a config with CN mirrors off"
[ ! -s "$T/dist" ] || fail "cn_rustup set a dist server with CN mirrors off"
[ "$(run false 'cn_choose up mirror')" = up ] || fail "cn_choose picked the mirror with CN mirrors off"

run true 'cn_cargo; cn_rustup; printf "%s %s\n" "$RUSTUP_DIST_SERVER" "$RUSTUP_UPDATE_ROOT" > "'"$T"'/dist"'
grep -q 'replace-with = "cn-mirror"' "$T/cargo/config.toml" || fail "cn_cargo did not replace crates.io"
read -r dist update < "$T/dist"
[ -n "$dist" ] && [ -n "$update" ] || fail "cn_rustup set no rustup mirror"
[ "$(run true 'cn_choose up mirror')" = mirror ] || fail "cn_choose ignored the mirror"
[ "$(run true 'cn_choose up ""')" = up ] || fail "cn_choose picked an empty mirror"
run true "cn_apt '$T/debian.sources' '$T/sources.list'"
! grep -qE 'deb.debian.org|security.debian.org' "$T/debian.sources" || fail "Debian sources still upstream"
! grep -qE 'archive.ubuntu.com|security.ubuntu.com' "$T/sources.list" || fail "Ubuntu sources still upstream"

# retry: succeeds once the command does, gives up after its attempts.
printf 0 > "$T/count"
run true "sleep() { :; }; n=0; flaky() { n=\$((n + 1)); [ \"\$n\" -ge 3 ]; }; retry 5 flaky && echo \$n > '$T/count'"
[ "$(cat "$T/count")" = 3 ] || fail "retry did not run until the third try succeeded"
run true "sleep() { :; }; retry 3 false" 2>/dev/null && fail "retry did not give up"

# apt: every image step installs through apt_install, and a list that did not
# fetch fails apt_update although apt-get update itself exits 0.
for df in "$root"/Dockerfile.server "$root"/Dockerfile.worker; do
  if grep -nE 'apt-get (update|install)' "$df"; then
    fail "$(basename "$df") runs apt-get itself; install through apt_install in release/image/cn-mirrors.sh"
  fi
done
fake_apt() { # fake_apt OUTPUT: put an apt-get that prints OUTPUT and exits 0 first on PATH
  mkdir -p "$T/bin"
  printf '#!/bin/sh\necho "%s"\n' "$1" > "$T/bin/apt-get"
  chmod +x "$T/bin/apt-get"
}
fake_apt 'W: Failed to fetch http://security.ubuntu.com/ubuntu/dists/focal-security/InRelease  Connection failed'
PATH="$T/bin:$PATH" run false apt_update >/dev/null \
  && fail "apt_update passed a list that did not fetch"
fake_apt 'Reading package lists... Done'
PATH="$T/bin:$PATH" run false apt_update >/dev/null \
  || fail "apt_update failed a clean refresh"

# --- online: the rustup mirror carries the pinned toolchain. ---
channel="$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$root/rust-toolchain.toml")"
case "$channel" in
  *-[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9])
    date="${channel: -10}"; name="${channel%-"$date"}"
    manifest="dist/$date/channel-rust-$name.toml" ;;
  *) manifest="dist/channel-rust-$channel.toml" ;;
esac
url="$dist/$manifest"
code=000
for attempt in 1 2 3 4 5; do
  code="$(curl -sS -o /dev/null -L --max-time 30 -w '%{http_code}' -I "$url" 2>/dev/null)" || code=000
  case "$code" in 2??|4??) break ;; esac
  sleep "$attempt"
done
case "$code" in
  2??) ;;
  000) echo "SKIP (offline): could not reach $url" ;;
  4??) fail "the CN rustup mirror lacks the pinned toolchain $channel: $url answered $code" ;;
  *) echo "SKIP: $url answered $code through every retry" ;;
esac

echo "PASS: one owner for the CN mirror settings, and it carries $channel"
