#!/bin/sh
# Installs Broccoli studio's capture agent on this contestant machine, which
# then sends its team's screen and webcam to the contest's media relay. The
# setup page's Team machines tab gives the command that runs it:
#
#   curl -fsSL SERVER/assets/studio/capture-install.sh | sudo sh -s -- SERVER
#
# It downloads the agent and the static ffmpeg it sends feeds with from
# SERVER (the contest's own server: nothing comes from the internet), checks
# each against the digest SERVER lists, and runs
# `broccoli-feeds capture install`, which asks for the enrolment code on the
# terminal (or reads BROCCOLI_CAPTURE_CODE) and starts the service. The code
# is never written to disk. The digest comes from the same server as this
# script, so it catches a damaged download, not a tampered server.
#
# BROCCOLI_CAPTURE_ROOT installs under another directory, starting nothing.
#
# Everything runs from main, called on the last line, so a script cut short
# in transit does nothing.
set -eu

fail() {
  echo "broccoli capture install: $*" >&2
  exit 1
}

# fetch URL FILE: URL's body into FILE.
fetch() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsS --retry 3 -o "$2" "$1"
  elif command -v wget >/dev/null 2>&1; then
    wget -q -O "$2" "$1"
  else
    fail "neither curl nor wget is installed"
  fi
}

# digest FILE: FILE's SHA-256 in hex.
digest() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

# verified PATH FILE WHAT: SERVER's /downloads/PATH into $work/FILE, checked
# against the digest SERVER lists for it.
verified() {
  fetch "$server/downloads/$1" "$work/$2" ||
    fail "could not download $3 from $server/downloads/$1"
  fetch "$server/downloads/$1.sha256" "$work/sum" ||
    fail "could not download the digest of $3"
  expected="$(cut -d' ' -f1 "$work/sum")"
  actual="$(digest "$work/$2")"
  [ -n "$expected" ] && [ "$expected" = "$actual" ] ||
    fail "the download of $3 is damaged (SHA-256 $actual, the server lists $expected); run the command again"
}

# download TOOL FILE WHAT: SERVER's TOOL for this platform into $work/FILE,
# checked and made executable.
download() {
  verified "$1/$platform" "$2" "$3"
  chmod 0755 "$work/$2"
}

main() {
  server="${1:-}"
  [ -n "$server" ] || fail "usage: sh install.sh SERVER, such as http://10.0.0.2:3000"
  server="${server%/}"
  root="${BROCCOLI_CAPTURE_ROOT:-/}"

  [ "$(uname -s)" = Linux ] || fail "this installs on Linux; $(uname -s) is not supported yet"
  case "$(uname -m)" in
    x86_64 | amd64) platform=linux-x86_64 ;;
    aarch64 | arm64) platform=linux-aarch64 ;;
    *) fail "no capture agent is built for $(uname -m)" ;;
  esac
  if [ "$root" = / ] && [ "$(id -u)" != 0 ]; then
    fail "run it with sudo: ... | sudo sh -s -- $server"
  fi

  # Downloaded beside where it is installed, not to /tmp, which a lab image
  # may mount noexec.
  lib="${root%/}/usr/local/lib"
  mkdir -p "$lib" || fail "cannot write $lib"
  work="$(mktemp -d "$lib/.broccoli-capture.XXXXXX")"
  trap 'rm -rf "$work"' EXIT INT TERM
  download feeds broccoli-feeds "the agent"
  # A server with no ffmpeg to hand out leaves the machine's own to the
  # agent, which checks it can send feeds.
  if fetch "$server/downloads/ffmpeg/manifest.json" "$work/ffmpeg.json" 2>/dev/null; then
    download ffmpeg ffmpeg "ffmpeg"
    # Its licence, the full GNU GPL, is installed beside it.
    verified ffmpeg/LICENSE.txt FFMPEG-LICENSE.txt "the licence of ffmpeg"
  else
    command -v ffmpeg >/dev/null 2>&1 ||
      fail "$server hands out no ffmpeg and this machine has none. Debian or Ubuntu: apt install ffmpeg; Fedora: dnf install ffmpeg from RPM Fusion (not ffmpeg-free); Arch: pacman -S ffmpeg"
  fi

  # The agent copies itself, and the ffmpeg and its licence beside it, to its
  # own place and installs its service.
  "$work/broccoli-feeds" capture install --server "$server" --root "$root"
}

main "$@"
