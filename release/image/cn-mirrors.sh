# The one owner of the mainland-China mirror settings the images build with
# (`--build-arg USE_CN_MIRRORS=true`). Dockerfile.server and Dockerfile.worker
# source it in every step that fetches; each function changes nothing unless
# USE_CN_MIRRORS is "true", so an upstream build never contacts a CN mirror.
#
# POSIX sh: the build stages run it under dash.
#
#   . /usr/local/lib/broccoli/cn-mirrors.sh
#   cn_apt [SOURCES...]           # Debian or Ubuntu apt sources -> TUNA
#   cn_cargo                      # crates.io -> rsproxy sparse index
#   install_pinned_toolchain ...  # rust-toolchain.toml's toolchain via rsproxy
#   cn_npm                        # npm, pnpm and corepack -> npmmirror
#   cn_choose UPSTREAM MIRROR     # MIRROR when it is set and CN is on
#   apt_install PACKAGE...        # apt-get update + install, retried
#   fetch URL FILE                # download, failing on a stalled transfer
#   fetch_git ARGS...             # git clone, failing on a stalled transfer

# rustup reads both: the channel manifests and toolchain archives from the dist
# server, rustup itself from the update root. rsproxy carries dated nightlies
# (dist/<date>/channel-rust-nightly.toml); TUNA's rustup mirror does not, so a
# pinned nightly can only come from rsproxy.
CN_RUSTUP_DIST_SERVER=https://rsproxy.cn
CN_RUSTUP_UPDATE_ROOT=https://rsproxy.cn/rustup
CN_CRATES_INDEX=sparse+https://rsproxy.cn/index/
CN_APT_MIRROR=mirrors.tuna.tsinghua.edu.cn
CN_NPM_REGISTRY=https://registry.npmmirror.com

cn_enabled() {
  [ "${USE_CN_MIRRORS:-false}" = "true" ]
}

# retry ATTEMPTS CMD...: run CMD until it succeeds, at most ATTEMPTS times,
# waiting 2, 4, 8... seconds between tries. A mirror that answers 5xx for a
# moment (rsproxy does) costs a retry, not the build.
retry() {
  attempts=$1
  shift
  try=1
  delay=2
  while ! "$@"; do
    if [ "$try" -ge "$attempts" ]; then
      echo "giving up after $attempts attempts: $*" >&2
      return 1
    fi
    echo "attempt $try of $attempts failed, retrying in ${delay}s: $*" >&2
    sleep "$delay"
    try=$((try + 1))
    delay=$((delay * 2))
  done
}

# Point apt at the mirror: Debian's deb822 sources or Ubuntu's sources.list,
# whichever the image has (or the SOURCES files given).
cn_apt() {
  cn_enabled || return 0
  [ "$#" -gt 0 ] || set -- /etc/apt/sources.list.d/debian.sources /etc/apt/sources.list
  for sources in "$@"; do
    [ -f "$sources" ] || continue
    sed -i \
      -e "s|deb.debian.org|$CN_APT_MIRROR|g" \
      -e "s|security.debian.org|$CN_APT_MIRROR|g" \
      -e "s|archive.ubuntu.com|$CN_APT_MIRROR|g" \
      -e "s|security.ubuntu.com|$CN_APT_MIRROR|g" \
      "$sources"
  done
}

# Replace crates.io with the mirror's sparse index in cargo's home config.
cn_cargo() {
  cn_enabled || return 0
  cargo_home=${CARGO_HOME:-/usr/local/cargo}
  mkdir -p "$cargo_home"
  printf '[source.crates-io]\nreplace-with = "cn-mirror"\n\n[source.cn-mirror]\nregistry = "%s"\n' \
    "$CN_CRATES_INDEX" > "$cargo_home/config.toml"
}

# Export the rustup mirror for the rest of the calling shell.
cn_rustup() {
  cn_enabled || return 0
  export RUSTUP_DIST_SERVER="$CN_RUSTUP_DIST_SERVER"
  export RUSTUP_UPDATE_ROOT="$CN_RUSTUP_UPDATE_ROOT"
}

# Install the toolchain rust-toolchain.toml (in the working directory) pins,
# with its components and targets, plus any TARGET given, retrying the
# download. Run it once a stage has the file, so no later cargo call installs
# a toolchain on its own without the mirror or a retry.
install_pinned_toolchain() {
  [ -f rust-toolchain.toml ] || {
    echo "install_pinned_toolchain: no rust-toolchain.toml in $(pwd)" >&2
    return 1
  }
  cn_rustup
  retry 5 rustup toolchain install
  for target in "$@"; do
    retry 5 rustup target add "$target"
  done
}

# Point npm, pnpm and the pnpm corepack downloads at the mirror. Corepack
# reads COREPACK_NPM_REGISTRY, not npm's registry, so both are set.
cn_npm() {
  cn_enabled || return 0
  export COREPACK_NPM_REGISTRY="$CN_NPM_REGISTRY"
  npm config set registry "$CN_NPM_REGISTRY"
  if command -v pnpm >/dev/null 2>&1; then
    pnpm config set registry "$CN_NPM_REGISTRY"
  fi
}

# cn_choose UPSTREAM MIRROR: the source to fetch from, MIRROR when CN mirrors
# are on and one is given, else UPSTREAM.
cn_choose() {
  if cn_enabled && [ -n "$2" ]; then
    printf '%s\n' "$2"
  else
    printf '%s\n' "$1"
  fi
}

# fetch URL FILE: download URL to FILE, failing when the connection takes over
# 30 seconds or the transfer moves under 1 KiB/s for FETCH_SPEED_TIME seconds
# (60 by default), so the retry around it runs instead of the build hanging on
# a route that connects and then stalls.
fetch() {
  curl -fsSL --connect-timeout 30 --speed-limit 1024 --speed-time "${FETCH_SPEED_TIME:-60}" \
    -o "$2" "$1"
}

# fetch_git ARGS...: `git clone ARGS...`, failing like fetch on a stalled
# transfer.
fetch_git() {
  git -c http.lowSpeedLimit=1024 -c http.lowSpeedTime="${FETCH_SPEED_TIME:-60}" clone "$@"
}

# apt_update: refresh the package lists, failing when any list did not fetch.
# apt-get update exits 0 when a list fails to download and leaves the lists
# stale or missing, so a retry or a fallback that tests its exit status would
# never run, and the install after it fails as "Unable to locate package".
apt_update() {
  apt_log=$(mktemp)
  apt-get update -o Acquire::Retries=5 > "$apt_log" 2>&1
  apt_status=$?
  cat "$apt_log"
  if grep -qE '^(W|E): (Failed to fetch|Some index files failed)' "$apt_log"; then
    apt_status=1
  fi
  rm -f "$apt_log"
  return "$apt_status"
}

# apt_install PACKAGE...: refresh the lists and install PACKAGEs without
# recommends, retrying a mirror or archive that drops connections. When the
# lists still do not fetch, the release may have left the archive for
# old-releases (an end-of-life Ubuntu), so the sources move there once.
apt_install() {
  if ! retry 3 apt_update; then
    [ -f /etc/apt/sources.list ] || return 1
    sed -i -e 's|archive.ubuntu.com|old-releases.ubuntu.com|g' \
      -e 's|security.ubuntu.com|old-releases.ubuntu.com|g' /etc/apt/sources.list
    retry 3 apt_update || return 1
  fi
  retry 3 apt-get install -y --no-install-recommends -o Acquire::Retries=5 "$@"
}
