#!/usr/bin/env bash
# Some GitHub-hosted Ubuntu runner images ship with only the Microsoft apt
# repository configured (ubuntu-26.04 image 20261207.23.1), so apt cannot find
# any Ubuntu package. Adds the Ubuntu archive when no source names it.
set -euo pipefail

if grep -rqsE 'archive\.ubuntu\.com|ports\.ubuntu\.com|security\.ubuntu\.com' \
  /etc/apt/sources.list /etc/apt/sources.list.d/; then
  exit 0
fi

. /etc/os-release
case "$(dpkg --print-architecture)" in
  amd64 | i386) mirror=http://archive.ubuntu.com/ubuntu security=http://security.ubuntu.com/ubuntu ;;
  *) mirror=http://ports.ubuntu.com/ubuntu-ports security=$mirror ;;
esac

echo "No Ubuntu apt source is configured; adding $mirror for $VERSION_CODENAME"
sudo tee /etc/apt/sources.list.d/ubuntu-archive.sources >/dev/null <<SOURCES
Types: deb
URIs: $mirror
Suites: $VERSION_CODENAME $VERSION_CODENAME-updates $VERSION_CODENAME-backports
Components: main restricted universe multiverse
Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg

Types: deb
URIs: $security
Suites: $VERSION_CODENAME-security
Components: main restricted universe multiverse
Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg
SOURCES
