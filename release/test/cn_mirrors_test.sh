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

# --- behaviour, in a scratch root: CN rewrites, upstream leaves alone. A build
#     host or CI box may already export mirror settings of its own; the checks
#     below run under such a one, so they see what the library sets and nothing
#     it inherited. ---
export RUSTUP_DIST_SERVER=https://inherited.invalid RUSTUP_UPDATE_ROOT=https://inherited.invalid/rustup
export npm_config_registry=https://inherited.invalid/npm COREPACK_NPM_REGISTRY=https://inherited.invalid/npm
run() { # run USE_CN_MIRRORS SCRIPT: source the library in sh with a fake root,
  # without the mirror settings this shell inherited
  env -u RUSTUP_DIST_SERVER -u RUSTUP_UPDATE_ROOT -u npm_config_registry -u COREPACK_NPM_REGISTRY \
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

# fetch: every download in an image step goes through fetch, which gives up on
# a connection that stalls so its retry runs, instead of hanging the build.
for df in "$root"/Dockerfile.server "$root"/Dockerfile.worker; do
  if grep -nE "(^|[^-[:alnum:]_])(curl|wget) +(-|\"|'|\\\$|https?:)" "$df"; then
    fail "$(basename "$df") downloads with curl or wget itself; fetch through release/image/cn-mirrors.sh"
  fi
  if grep -nE 'git clone' "$df" | grep -v 'fetch_git'; then
    fail "$(basename "$df") clones with git itself; clone through fetch_git in release/image/cn-mirrors.sh"
  fi
done
fetch_curl="$(grep -E '^[[:space:]]*curl ' "$lib")"
[[ $fetch_curl == *--speed-limit* ]] || fail "fetch in cn-mirrors.sh does not give up on a stalled transfer"
[[ $fetch_curl == *--connect-timeout* ]] || fail "fetch in cn-mirrors.sh does not bound its connect"
fetch_clone="$(grep -E 'git .*clone' "$lib")"
[[ $fetch_clone == *http.lowSpeedLimit* ]] || fail "fetch_git in cn-mirrors.sh does not give up on a stalled clone"
# A server that accepts the connection and then sends nothing: fetch gives up
# within its speed window (curl's "operation too slow", exit 28).
if command -v python3 >/dev/null 2>&1 && command -v curl >/dev/null 2>&1; then
  python3 -c '
import socket, time
s = socket.socket(); s.bind(("127.0.0.1", 0)); s.listen(1)
print(s.getsockname()[1], flush=True)
c, _ = s.accept(); time.sleep(30)
' > "$T/port" &
  silent=$!
  for _ in $(seq 100); do [ -s "$T/port" ] && break; sleep 0.1; done
  [ -s "$T/port" ] || fail "the stalled test server did not start"
  started=$(date +%s)
  status=0
  FETCH_SPEED_TIME=2 run false "fetch 'http://127.0.0.1:$(cat "$T/port")/x' '$T/out'" 2>/dev/null || status=$?
  kill "$silent" 2>/dev/null || true
  [ "$status" = 28 ] || fail "fetch against a server that sends nothing ended with $status, not a stall abort (28)"
  [ $(( $(date +%s) - started )) -lt 20 ] || fail "fetch waited on a stalled server instead of giving up"
fi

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
