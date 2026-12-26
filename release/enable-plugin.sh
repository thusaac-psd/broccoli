#!/usr/bin/env bash
# Enable optional plugins shipped with this bundle, for example
#   ./enable-plugin.sh codelink-qualifier codelink-bracket
# Run it on each server node, then select Reload All once on
# the admin Plugins page: every server replica picks it up within a few
# seconds. Without arguments, lists the optional plugins in this bundle.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib/plugins.sh
. "$here/lib/plugins.sh"
# shellcheck source=lib/env.sh
. "$here/lib/env.sh"

dir="$here"
[ -d "$dir/plugins-available" ] || dir="$here/compose"
[ -d "$dir/plugins-available" ] || { echo "no plugins-available directory next to $0" >&2; exit 2; }

if [ $# -eq 0 ]; then
  echo "Optional plugins in this bundle:"
  list_optional_plugins "$dir" | sed 's/^/  /'
  exit 0
fi
enable_bundle_plugins "$dir" "$@"
# The node's env file remembers them for the next bundle.
for env_file in "$dir/.env.server" "$dir/.env.single-host"; do
  [ ! -f "$env_file" ] || remember_plugins "$env_file" "$@"
done
if [ -f "$here/install-native.sh" ]; then
  echo "run ./install-native.sh infra-server to install them, then select Reload All"
fi
