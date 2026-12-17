#!/usr/bin/env bash
# env_follow_bundle_image (release/lib/env.sh): an env file carried from an
# older bundle into a newer one moves to the image the new bundle ships, so
# an upgrade never starts the old release again; an operator's own image
# stays. The air-gap installer runs it for the server and the worker.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
rel="$(cd "$here/.." && pwd)"
# shellcheck source=../lib/env.sh
. "$rel/lib/env.sh"
fail() { echo "FAIL: $*"; exit 1; }
T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT

printf "BROCCOLI_SERVER_IMAGE='broccoli-server:v0.4.0'\n" > "$T/example"

printf "BROCCOLI_SERVER_IMAGE='broccoli-server:v0.3.0'\nBROCCOLI__SERVER__ID='s1'\n" > "$T/env"
out="$(env_follow_bundle_image "$T/env" BROCCOLI_SERVER_IMAGE "$T/example")"
[ "$(env_get "$T/env" BROCCOLI_SERVER_IMAGE)" = broccoli-server:v0.4.0 ] || fail "an older bundle's image was kept"
[ "$(env_get "$T/env" BROCCOLI__SERVER__ID)" = s1 ] || fail "the rest of the env file changed"
grep -q 'updated BROCCOLI_SERVER_IMAGE' <<<"$out" || fail "the change is not said"

out="$(env_follow_bundle_image "$T/env" BROCCOLI_SERVER_IMAGE "$T/example")"
[ -z "$out" ] || fail "an env file already on the bundle's image was rewritten"

printf "BROCCOLI_SERVER_IMAGE='registry.lan/own-server:v9'\n" > "$T/env"
env_follow_bundle_image "$T/env" BROCCOLI_SERVER_IMAGE "$T/example" >/dev/null
[ "$(env_get "$T/env" BROCCOLI_SERVER_IMAGE)" = registry.lan/own-server:v9 ] || fail "an operator's own image was replaced"

grep -q 'env_follow_bundle_image "$server_env" BROCCOLI_SERVER_IMAGE' "$rel/airgap/install.sh" \
  || fail "the air-gap server install does not follow the bundle's image"
grep -q 'env_follow_bundle_image "$worker_env" BROCCOLI_WORKER_IMAGE' "$rel/airgap/install.sh" \
  || fail "the air-gap worker install does not follow the bundle's image"
echo "PASS: carried env files follow the bundle's images"
