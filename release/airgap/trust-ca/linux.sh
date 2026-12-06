#!/usr/bin/env bash
# Install the broccoli LAN root CA into the Linux system trust store, on
# Debian/Ubuntu (update-ca-certificates), SUSE (update-ca-certificates with
# /etc/pki/trust/anchors) and RHEL/Rocky/Fedora/Arch (update-ca-trust).
# Runs as root directly, or through sudo otherwise. Idempotent. TARGET-SIDE:
# no network.
set -euo pipefail
CRT="${1:?usage: linux.sh <root.crt>}"
name="broccoli-lan-root.crt"

as_root() {
  if [ "$(id -u)" = 0 ]; then "$@"; else sudo "$@"; fi
}

if command -v update-ca-certificates >/dev/null 2>&1 && [ -d /usr/local/share/ca-certificates ]; then
  dir=/usr/local/share/ca-certificates refresh=(update-ca-certificates)
elif command -v update-ca-certificates >/dev/null 2>&1 && [ -d /etc/pki/trust/anchors ]; then
  dir=/etc/pki/trust/anchors refresh=(update-ca-certificates)
elif command -v update-ca-trust >/dev/null 2>&1 && [ -d /etc/pki/ca-trust/source/anchors ]; then
  dir=/etc/pki/ca-trust/source/anchors refresh=(update-ca-trust extract)
elif command -v update-ca-trust >/dev/null 2>&1 && [ -d /etc/ca-certificates/trust-source/anchors ]; then
  dir=/etc/ca-certificates/trust-source/anchors refresh=(update-ca-trust extract)
else
  echo "error: no system CA store found (need update-ca-certificates or update-ca-trust); trust $CRT manually" >&2
  exit 1
fi

as_root install -m 0644 "$CRT" "$dir/$name"
as_root "${refresh[@]}"
echo "installed root CA -> $dir/$name"

# Browsers do not read the system store on Linux. Chrome and Chromium trust
# only the user's NSS database, and Firefox only its profile's and its
# enterprise policy. Without these a contestant's browser refuses the site.
nick="broccoli LAN root"

# Run "$@" as user $1: directly for ourselves, through runuser as root.
as_user() {
  local user="$1"; shift
  if [ "$(id -un)" = "$user" ]; then "$@"
  elif [ "$(id -u)" = 0 ] && command -v runuser >/dev/null 2>&1; then runuser -u "$user" -- "$@"
  else return 1
  fi
}

# Every login account's name and home (uid 1000 and up), or just our own
# when not root.
accounts() {
  if [ "$(id -u)" = 0 ] && command -v getent >/dev/null 2>&1; then
    getent passwd | awk -F: '$3 >= 1000 && $3 < 60000 && $7 !~ /(nologin|false)$/ { print $1 ":" $6 }'
  else
    echo "$(id -un):$HOME"
  fi
}

nss_added=0
if command -v certutil >/dev/null 2>&1; then
  while IFS=: read -r user home; do
    [ -n "$user" ] && [ -d "$home" ] || continue
    dbs=()
    # Chrome/Chromium: ~/.pki/nssdb (used whenever it exists, also by
    # M146+, which otherwise uses ~/.local/share/pki/nssdb), the snap's own.
    for db in "$home/.pki/nssdb" "$home/.local/share/pki/nssdb" "$home/snap/chromium/current/.pki/nssdb"; do
      [ -f "$db/cert9.db" ] && dbs+=("$db")
    done
    if [ "${#dbs[@]}" = 0 ]; then
      # No browser has run yet: create the database every Chrome reads.
      as_user "$user" mkdir -p "$home/.pki/nssdb" 2>/dev/null \
        && as_user "$user" certutil -d "sql:$home/.pki/nssdb" -N --empty-password 2>/dev/null \
        && dbs+=("$home/.pki/nssdb")
    fi
    # Firefox profiles, the deb's and the snap's.
    for db in "$home"/.mozilla/firefox/*/ "$home"/snap/firefox/common/.mozilla/firefox/*/; do
      [ -f "${db}cert9.db" ] && dbs+=("${db%/}")
    done
    for db in "${dbs[@]}"; do
      if as_user "$user" certutil -d "sql:$db" -A -t "C,," -n "$nick" -i "$CRT" 2>/dev/null; then
        nss_added=$((nss_added + 1))
      fi
    done
  done < <(accounts)
  echo "trusted the root CA in $nss_added browser certificate database(s)"
else
  echo "warning: certutil (package libnss3-tools on Debian/Ubuntu, nss-tools on RHEL/Fedora) is not installed," >&2
  echo "  so Chrome and Chromium will not trust the site until $CRT is imported in" >&2
  echo "  chrome://settings/certificates (Authorities), per user." >&2
fi

# Firefox, also for profiles not created yet: its enterprise policy, read by
# the deb, the tarball and the snap from /etc/firefox/policies.
if [ "$(id -u)" = 0 ] || command -v sudo >/dev/null 2>&1; then
  pol_dir=/etc/firefox/policies pol="$pol_dir/policies.json" pol_crt="$pol_dir/$name"
  as_root mkdir -p "$pol_dir"
  as_root install -m 0644 "$CRT" "$pol_crt"
  if as_root test -f "$pol"; then
    if command -v python3 >/dev/null 2>&1; then
      as_root python3 -I - "$pol" "$pol_crt" <<'PY'
import json, sys
path, crt = sys.argv[1], sys.argv[2]
with open(path) as f:
    doc = json.load(f)
install = doc.setdefault("policies", {}).setdefault("Certificates", {}).setdefault("Install", [])
if crt not in install:
    install.append(crt)
with open(path, "w") as f:
    json.dump(doc, f, indent=2)
PY
      echo "added the root CA to Firefox's policy in $pol"
    else
      echo "warning: $pol exists and python3 is missing to merge it; add \"$pol_crt\" to policies.Certificates.Install there for Firefox" >&2
    fi
  else
    printf '{\n  "policies": {\n    "Certificates": {\n      "Install": ["%s"]\n    }\n  }\n}\n' "$pol_crt" \
      | as_root tee "$pol" >/dev/null
    echo "wrote Firefox's policy to trust the root CA: $pol"
  fi
fi
