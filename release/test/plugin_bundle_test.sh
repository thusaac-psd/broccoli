#!/usr/bin/env bash
# A plugin's wasm module and web bundle are build output, git-ignored, so a
# bundle or image staged from a tree where scripts/build-plugins.sh has not run
# would ship plugins that fail to load at boot. stage_bundle_plugins refuses
# instead, naming each missing file and the fix; a plugin never shipped needs
# no build.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
# shellcheck source=../lib/plugins.sh
. "$root/release/lib/plugins.sh"
T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT
fail() { echo "FAIL: $*"; exit 1; }

# plugin NAME MODE: a plugin under $T/src with a server entry and a web bundle,
# neither built.
plugin() {
  mkdir -p "$T/src/$1"
  {
    printf 'name = "%s"\nversion = "0.1.0"\n\n[server]\nentry = "%s.wasm"\n\n' "$1" "$1"
    printf '[web]\nroot = "frontend/dist"\nentry = "index.js"\n\n'
    printf '[bundle]\nmode = "%s"\n' "$2"
  } > "$T/src/$1/plugin.toml"
}
built() { # built NAME: what scripts/build-plugins.sh leaves in the plugin
  : > "$T/src/$1/$1.wasm"
  mkdir -p "$T/src/$1/frontend/dist"
  : > "$T/src/$1/frontend/dist/index.js"
}

plugin shipped default
plugin later optional
plugin fixture none

# Nothing built: both shipped plugins are named, with every file they lack.
if stage_bundle_plugins "$T/src" "$T/out" 2> "$T/err"; then
  fail "staged plugins that were never built"
fi
for missing in shipped/shipped.wasm shipped/frontend/dist/index.js later/later.wasm \
  later/frontend/dist/index.js; do
  grep -qF "$missing" "$T/err" || fail "the refusal does not name $missing: $(cat "$T/err")"
done
grep -qF scripts/build-plugins.sh "$T/err" || fail "the refusal does not say to run scripts/build-plugins.sh"
grep -qF fixture "$T/err" && fail "a plugin never shipped was asked to be built"

# One file still missing is enough to refuse.
built shipped
built later
rm "$T/src/later/frontend/dist/index.js"
rm -rf "$T/out"
stage_bundle_plugins "$T/src" "$T/out" 2> "$T/err" && fail "staged a plugin without its web bundle"
grep -qF later/frontend/dist/index.js "$T/err" || fail "the refusal does not name the missing web bundle"

# Built: staged by mode, as before.
built later
rm -rf "$T/out"
stage_bundle_plugins "$T/src" "$T/out" || fail "refused plugins that are built"
[ -f "$T/out/plugins/shipped/shipped.wasm" ] || fail "the default plugin is not in plugins/"
[ -f "$T/out/plugins-available/later/later.wasm" ] || fail "the optional plugin is not in plugins-available/"
if [ -e "$T/out/plugins/fixture" ] || [ -e "$T/out/plugins-available/fixture" ]; then
  fail "a plugin never shipped was staged"
fi

# A build that only checks the packaging says so explicitly: it stages the
# plugins anyway and still names what is missing. No release path says so.
rm "$T/src/later/later.wasm"
rm -rf "$T/out"
BROCCOLI_STAGE_UNBUILT_PLUGINS=true stage_bundle_plugins "$T/src" "$T/out" 2> "$T/err" \
  || fail "BROCCOLI_STAGE_UNBUILT_PLUGINS=true still refused"
grep -qF later/later.wasm "$T/err" || fail "staging unbuilt plugins does not name what is missing"
[ -f "$T/out/plugins-available/later/plugin.toml" ] || fail "BROCCOLI_STAGE_UNBUILT_PLUGINS=true staged nothing"
for shipping in .github/workflows/release.yml scripts/build-bundle.sh release/native/build-native-bundle.sh \
  release/airgap/build-bundle.sh; do
  if grep -n BROCCOLI_STAGE_UNBUILT_PLUGINS "$root/$shipping"; then
    fail "$shipping ships a bundle or image yet stages unbuilt plugins"
  fi
done

# The server image stages its plugins through it.
grep -q 'stage_bundle_plugins /src/plugins /out' "$root/Dockerfile.server" \
  || fail "Dockerfile.server does not stage its plugins through stage_bundle_plugins"

echo "PASS: a bundle refuses plugins that were never built, naming what to build"
