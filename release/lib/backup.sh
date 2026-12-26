# shellcheck shell=bash
# What backup.sh and restore.sh share.

die() { echo "error: $*" >&2; exit 1; }

# service_container SERVICE VARIABLE: the id of the running container of the
# Compose service SERVICE, or nothing without one. VARIABLE names the
# environment variable that picks one of several.
service_container() {
  local service="$1" variable="$2" found
  if [ -n "${!variable:-}" ]; then
    docker inspect -f '{{.Id}}' "${!variable}" 2>/dev/null || die "$variable names no container: ${!variable}"
    return
  fi
  found="$(docker ps -q --filter "label=com.docker.compose.service=$service")"
  case "$found" in
    *$'\n'*)
      docker ps --filter "label=com.docker.compose.service=$service" --format '  {{.Names}}' >&2
      die "several \"$service\" services run here: set $variable to the one to use"
      ;;
  esac
  printf '%s' "$found"
}
