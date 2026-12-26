# shellcheck shell=bash
# How release bundles ship plugins. Sourced by every bundle builder, by the
# server image build, and by every installer, so they all agree.
#
# A plugin says how it ships in its own plugin.toml:
#
#   [bundle]
#   mode = "default"    # shipped in plugins/ and loaded (also when absent)
#   mode = "optional"   # shipped in plugins-available/, loaded once enabled
#   mode = "none"       # never shipped (test fixtures)
#
# The host ignores this section; only packaging reads it.

# plugin_bundle_mode DIR: print the [bundle] mode of the plugin in DIR.
plugin_bundle_mode() {
  local mode
  mode="$(awk '
    /^[[:space:]]*\[/ { in_bundle = ($0 ~ /^[[:space:]]*\[bundle\][[:space:]]*$/); next }
    in_bundle && /^[[:space:]]*mode[[:space:]]*=/ {
      sub(/^[^=]*=[[:space:]]*"/, ""); sub(/".*/, ""); print; exit
    }' "$1/plugin.toml")"
  echo "${mode:-default}"
}

# copy_plugin SRC_PARENT NAME DEST_PARENT: copy one plugin, without build
# caches and dependencies.
copy_plugin() {
  mkdir -p "$3"
  tar -C "$1" \
    --exclude='.git' --exclude='.DS_Store' --exclude='target' \
    --exclude='node_modules' --exclude='.cache' --exclude='build' \
    -cf - "$2" | tar -C "$3" -xf -
}

# plugin_unbuilt DIR: print, one per line, the build outputs the plugin in DIR
# names but lacks: its [server] wasm entry and its [web] bundle entry. Both are
# git-ignored output of scripts/build-plugins.sh.
plugin_unbuilt() {
  local dir="${1%/}" file
  awk '
    /^[[:space:]]*\[/ { section = $0; gsub(/^[[:space:]]*\[|\][[:space:]]*$/, "", section); next }
    /^[[:space:]]*(entry|root)[[:space:]]*=/ {
      key = $0; sub(/[[:space:]]*=.*/, "", key); gsub(/[[:space:]]/, "", key)
      value = $0; sub(/^[^=]*=[[:space:]]*"/, "", value); sub(/".*/, "", value)
      if (section == "server" && key == "entry") server = value
      if (section == "web" && key == "entry") web = value
      if (section == "web" && key == "root") root = value
    }
    END {
      if (server != "") print server
      if (web != "") print (root != "" ? root "/" : "") web
    }' "$dir/plugin.toml" | while IFS= read -r file; do
    [ -f "$dir/$file" ] || echo "$dir/$file"
  done
}

# stage_bundle_plugins SRC DEST: copy every plugin under SRC into
# DEST/plugins or DEST/plugins-available according to its mode. Refuses,
# naming every missing file, when a plugin it would ship was never built, so
# no bundle or image ships plugins that fail to load at boot. A build that only
# checks the packaging, and never ships, says so with
# BROCCOLI_STAGE_UNBUILT_PLUGINS=true: the missing files are then listed and
# the plugins staged without them.
stage_bundle_plugins() {
  local src="$1" dest="$2" dir name mode unbuilt=""
  for dir in "$src"/*/; do
    [ -f "$dir/plugin.toml" ] || continue
    [ "$(plugin_bundle_mode "$dir")" = none ] && continue
    unbuilt="$unbuilt$(plugin_unbuilt "$dir")"$'\n'
  done
  unbuilt="$(printf '%s' "$unbuilt" | sed '/^$/d')"
  if [ -n "$unbuilt" ] && [ "${BROCCOLI_STAGE_UNBUILT_PLUGINS:-false}" = true ]; then
    echo "staging plugins that were never built (BROCCOLI_STAGE_UNBUILT_PLUGINS=true);" \
      "the result cannot load them. Missing:" >&2
    printf '%s\n' "$unbuilt" | sed 's/^/  /' >&2
  elif [ -n "$unbuilt" ]; then
    echo "plugins to bundle were never built; these files are missing:" >&2
    printf '%s\n' "$unbuilt" | sed 's/^/  /' >&2
    echo "run scripts/build-plugins.sh before bundling or building the server image" >&2
    return 1
  fi
  mkdir -p "$dest/plugins" "$dest/plugins-available"
  for dir in "$src"/*/; do
    [ -f "$dir/plugin.toml" ] || continue
    name="$(basename "$dir")"
    mode="$(plugin_bundle_mode "$dir")"
    case "$mode" in
      default) copy_plugin "$src" "$name" "$dest/plugins" ;;
      optional) copy_plugin "$src" "$name" "$dest/plugins-available" ;;
      none) ;;
      *) echo "plugins/$name: unknown [bundle] mode \"$mode\"" >&2; return 1 ;;
    esac
  done
}

# enable_bundle_plugins DIR NAME...: copy optional plugins from
# DIR/plugins-available into DIR/plugins. Enabling one that is already
# enabled replaces it with the bundled copy.
enable_bundle_plugins() {
  local dir="$1" name
  shift
  for name in "$@"; do
    if [ ! -f "$dir/plugins-available/$name/plugin.toml" ]; then
      echo "no optional plugin \"$name\" in $dir/plugins-available" >&2
      echo "available: $(list_optional_plugins "$dir" | tr '\n' ' ')" >&2
      return 1
    fi
    rm -rf "${dir:?}/plugins/$name"
    copy_plugin "$dir/plugins-available" "$name" "$dir/plugins"
    echo "enabled plugin $name"
  done
}

# list_optional_plugins DIR: names of the optional plugins shipped in DIR.
list_optional_plugins() {
  local d
  for d in "$1"/plugins-available/*/; do
    [ -f "$d/plugin.toml" ] && basename "$d"
  done
  return 0
}

# enable_requested_plugins DIR ENV_FILE: enable the plugins named in
# BROCCOLI_PLUGINS (space or comma separated), and those ENV_FILE remembers
# from earlier runs, so a node keeps its optional plugins when its env file
# moves to a newer bundle. Installers call this before starting services.
enable_requested_plugins() {
  local dir="$1" env_file="$2" names name
  names="$(printf '%s' "${BROCCOLI_PLUGINS:-}" | tr ',' ' ')"
  if [ -n "${names// /}" ]; then
    # shellcheck disable=SC2086
    enable_bundle_plugins "$dir" $names || return 1
    # shellcheck disable=SC2086
    remember_plugins "$env_file" $names
  fi
  for name in $(env_get "$env_file" BROCCOLI_PLUGINS); do
    case " $names " in *" $name "*) continue ;; esac
    if [ -f "$dir/plugins-available/$name/plugin.toml" ]; then
      enable_bundle_plugins "$dir" "$name"
    elif [ ! -d "$dir/plugins/$name" ]; then
      echo "warning: this bundle has no plugin \"$name\", which $env_file enables" >&2
    fi
  done
}

# remember_plugins ENV_FILE NAME...: add the plugins to the ones ENV_FILE
# enables (its BROCCOLI_PLUGINS line). Needs lib/env.sh.
remember_plugins() {
  local file="$1" all name
  shift
  all="$(env_get "$file" BROCCOLI_PLUGINS)"
  for name in "$@"; do
    case " $all " in *" $name "*) ;; *) all="${all:+$all }$name" ;; esac
  done
  env_set "$file" BROCCOLI_PLUGINS "$all"
}
