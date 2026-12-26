#!/usr/bin/env bash
# release/install.sh dry runs: values passed at install time reach every env
# file, each role gets its own Compose project, and BROCCOLI_PLUGINS enables
# optional plugins.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
# The image answers the installer's node id question (bin/docker).
export PATH="$here/bin:$PATH"
T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT
cp -r "$here/../." "$T/"
cd "$T"
for name in codelink-bracket codelink-qualifier; do
  mkdir -p plugins "plugins-available/$name"
  printf 'name = "%s"\n' "$name" > "plugins-available/$name/plugin.toml"
done

fail() { echo "FAIL: $*"; exit 1; }
# shellcheck source=../lib/env.sh
. ./lib/env.sh
run() { BROCCOLI_DRY_RUN=1 ./install.sh "$@" </dev/null >/dev/null 2>&1; }

BROCCOLI__STORAGE__OBJECT_STORAGE__PATH_STYLE=false \
  BROCCOLI__STORAGE__OBJECT_STORAGE__REGION=ap-shanghai \
  BROCCOLI_INFRA_HOST=10.0.0.10 run infra || fail "infra dry run"
for f in .env.infra connection.env; do
  grep -qx "BROCCOLI__STORAGE__OBJECT_STORAGE__PATH_STYLE='false'" "$f" || fail "$f ignored PATH_STYLE"
  # A hosted store such as COS signs for its own region, not the default.
  grep -qx "BROCCOLI__STORAGE__OBJECT_STORAGE__REGION='ap-shanghai'" "$f" || fail "$f ignored REGION"
done
# Generated env files hold only what a node needs: no line restates a default.
for f in .env.infra connection.env server-secrets.env; do
  ! grep -q 'MAX_CONNECTIONS\|RATE_LIMIT\|LOG_FORMAT\|SECURE_COOKIES' "$f" || fail "$f restates a default"
done
grep -qx "COMPOSE_PROJECT_NAME='broccoli-infra'" .env.infra || fail "infra has no project name"
# The database password stays off worker machines: with object storage the
# database URL is in server-secrets.env, not the connection.env workers get.
! grep -q '^BROCCOLI__DATABASE__URL=' connection.env || fail "connection.env carries the database URL to workers"
grep -q '^BROCCOLI__DATABASE__URL=' server-secrets.env || fail "server-secrets.env has no database URL"

BROCCOLI_PLUGINS="codelink-bracket" run server || fail "server dry run"
grep -qx "COMPOSE_PROJECT_NAME='broccoli-server'" .env.server || fail "server has no project name"
grep -qx "BROCCOLI_ENV_FILE='.env.server'" .env.server || fail "server env file does not name itself for env_file"
grep -qx "BROCCOLI__STORAGE__OBJECT_STORAGE__REGION='ap-shanghai'" .env.server || fail "server did not take REGION from connection.env"
[ -f plugins/codelink-bracket/plugin.toml ] || fail "BROCCOLI_PLUGINS did not enable codelink-bracket"

# The env file remembers them, and a newer bundle it is carried into enables
# them again, with any enabled since by enable-plugin.sh.
[ "$(env_get .env.server BROCCOLI_PLUGINS)" = codelink-bracket ] || fail "the env file does not remember the enabled plugin"
bash ./enable-plugin.sh codelink-qualifier >/dev/null || fail "enable-plugin.sh"
rm -rf plugins/codelink-bracket plugins/codelink-qualifier
run server || fail "server re-run from a newer bundle"
[ -f plugins/codelink-bracket/plugin.toml ] && [ -f plugins/codelink-qualifier/plugin.toml ] \
  || fail "a newer bundle lost the enabled plugins"

# Re-running a role after infra moved (rehearsal -> venue) keeps the env file
# but takes the infra node's new connection settings.
env_set server-secrets.env BROCCOLI__DATABASE__URL 'postgres://postgres:pw@10.9.9.9:5432/broccoli'
env_set server-secrets.env BROCCOLI__AUTH__JWT_SECRET 'rotated-jwt-secret-rotated-jwt-secret'
server_id="$(env_get .env.server BROCCOLI__SERVER__ID)"
run server || fail "server re-run"
[ "$(env_get .env.server BROCCOLI__DATABASE__URL)" = 'postgres://postgres:pw@10.9.9.9:5432/broccoli' ] \
  || fail "server re-run kept the old database URL"
[ "$(env_get .env.server BROCCOLI__AUTH__JWT_SECRET)" = 'rotated-jwt-secret-rotated-jwt-secret' ] \
  || fail "server re-run kept the old JWT secret"
[ "$(env_get .env.server BROCCOLI__SERVER__ID)" = "$server_id" ] || fail "server re-run changed its own id"
# Only what must follow the infra node is refreshed: an advanced override the
# operator added to this server's env file survives a re-run.
env_set .env.server BROCCOLI__SERVER__LEASE_TTL_SECS 90
run server || fail "server re-run with its own override"
[ "$(env_get .env.server BROCCOLI__SERVER__LEASE_TTL_SECS)" = 90 ] || fail "a re-run reverted the server's own override"
# A value the operator passes for this run wins over the shared file, on a
# re-run and on a first run alike.
BROCCOLI__DATABASE__URL='postgres://postgres:pw@10.7.7.7:5432/broccoli' run server || fail "server re-run with an operator URL"
[ "$(env_get .env.server BROCCOLI__DATABASE__URL)" = 'postgres://postgres:pw@10.7.7.7:5432/broccoli' ] \
  || fail "a re-run preferred connection.env over the operator's database URL"
mv .env.server .env.server.kept
BROCCOLI__MQ__URL='redis://:pw@10.6.6.6:6379' run server || fail "first server run with an operator URL"
[ "$(env_get .env.server BROCCOLI__MQ__URL)" = 'redis://:pw@10.6.6.6:6379' ] \
  || fail "a first run preferred connection.env over the operator's MQ URL"
mv .env.server.kept .env.server

# Behind a gateway, a server trusts exactly the gateway for X-Forwarded-For,
# and the gateway install says what to pass.
BROCCOLI_GATEWAY_HOSTS='10.0.0.5 10.0.0.6' run server || fail "server run with gateway hosts"
[ "$(env_get .env.server BROCCOLI__SERVER__TRUSTED_PROXIES)" = '["10.0.0.5/32","10.0.0.6/32"]' ] \
  || fail "server does not trust exactly the gateways"
if BROCCOLI_GATEWAY_HOSTS='10.0.0.5;rm' run server; then fail "a malformed gateway address was accepted"; fi
BROCCOLI_UPSTREAMS='10.0.0.21:3000' BROCCOLI_DRY_RUN=1 \
  ./install.sh gateway </dev/null >"$T/gateway.log" 2>&1 || fail "gateway dry run"
grep -q "BROCCOLI_GATEWAY_HOSTS='.*' ./install.sh server" "$T/gateway.log" \
  || fail "gateway install does not say how to trust it on the servers"
grep -q 'runs on this machine' "$T/gateway.log" && fail "a LAN upstream was taken for one on the gateway host"
# A server on the gateway's own host sees the gateway by its bridge address,
# so the LAN address printed would not match; say so.
rm -f .env.gateway
BROCCOLI_UPSTREAMS='127.0.0.1:3000' BROCCOLI_DRY_RUN=1 \
  ./install.sh gateway </dev/null >"$T/gateway.log" 2>&1 || fail "gateway dry run with a local upstream"
grep -q 'runs on this machine' "$T/gateway.log" || fail "no warning about a server on the gateway host"

rm -f .env.worker
run worker || fail "worker dry run"
! grep -q '^BROCCOLI__DATABASE__URL=' .env.worker || fail "an object-storage worker was given the database URL"
# An older connection.env still carrying the database URL hands it on no more.
env_set connection.env BROCCOLI__DATABASE__URL 'postgres://postgres:pw@10.9.9.9:5432/broccoli'
run worker || fail "worker re-run with an older connection.env"
! grep -q '^BROCCOLI__DATABASE__URL=' .env.worker || fail "a worker re-run took the database URL from an older connection.env"
rm -f .env.worker
if BROCCOLI_PLUGINS="no-such-plugin" run worker; then
  fail "an unknown plugin in BROCCOLI_PLUGINS was accepted"
fi

# Operator passwords survive as themselves: single-quoted in env files (no
# Compose interpolation, no ' #' comment) and percent-encoded inside URLs.
mkdir quoting && cp -r install.sh lib docker-compose.*.template quoting/ && cd quoting
POSTGRES_PASSWORD='p@ss #1/$x?' BROCCOLI_DB_PASSWORD='a@pp #2/$y?' REDIS_PASSWORD='r%d' BROCCOLI_ADMIN_PASSWORD='Adm$n #1' \
  BROCCOLI_INFRA_HOST=10.0.0.10 run infra || fail "infra dry run with punctuated passwords"
[ "$(env_get .env.infra POSTGRES_PASSWORD)" = 'p@ss #1/$x?' ] || fail "POSTGRES_PASSWORD not kept verbatim"
[ "$(env_get .env.infra BROCCOLI_DB_PASSWORD)" = 'a@pp #2/$y?' ] || fail "BROCCOLI_DB_PASSWORD not kept verbatim"
[ "$(env_get server-secrets.env BROCCOLI_BOOTSTRAP_ADMIN_PASSWORD)" = 'Adm$n #1' ] || fail "admin password not kept verbatim"
[ "$(env_get server-secrets.env BROCCOLI__DATABASE__URL)" = 'postgres://broccoli:a%40pp%20%232%2F%24y%3F@10.0.0.10:5432/broccoli' ] \
  || fail "database URL password not percent-encoded"
[ "$(env_get connection.env BROCCOLI__MQ__URL)" = 'redis://:r%25d@10.0.0.10:6379' ] || fail "redis URL password not percent-encoded"
# Re-running infra with a new address (rehearsal to venue) hands out the new
# address with the same credentials.
BROCCOLI_INFRA_HOST=10.0.0.20 run infra || fail "infra re-run with a new address"
[ "$(env_get server-secrets.env BROCCOLI__DATABASE__URL)" = 'postgres://broccoli:a%40pp%20%232%2F%24y%3F@10.0.0.20:5432/broccoli' ] \
  || fail "infra re-run kept the old database address: $(env_get server-secrets.env BROCCOLI__DATABASE__URL)"
[ "$(env_get connection.env BROCCOLI__MQ__URL)" = 'redis://:r%25d@10.0.0.20:6379' ] || fail "infra re-run kept the old MQ address"
[ "$(env_get connection.env BROCCOLI__STORAGE__OBJECT_STORAGE__ENDPOINT)" = 'http://10.0.0.20:8333' ] \
  || fail "infra re-run kept the old S3 address"
[ "$(env_get .env.infra BROCCOLI_DB_PASSWORD)" = 'a@pp #2/$y?' ] || fail "infra re-run changed the database password"
cd ..

# A value no env-file reader agrees on is refused, and no env file is left.
mkdir refused && cp -r install.sh lib docker-compose.*.template refused/ && cd refused
if BROCCOLI_ADMIN_PASSWORD="it's" run infra; then fail "a single quote in a value was accepted"; fi
[ ! -e .env.infra ] && [ ! -e .env.infra.tmp ] || fail "a refused value left a partial .env.infra"
if BROCCOLI__STORAGE__OBJECT_STORAGE__SECRET_KEY='a"b' run infra; then fail "a quote in an S3 key was accepted"; fi
cd ..

# An env file copied from an example still holds change-me placeholders.
cp .env.server.example refused/.env.server
cd refused
if run server; then fail "a server env file full of change-me placeholders was accepted"; fi
cd ..

# The infra address is never guessed silently: no address stops an infra
# install, several make it name the one it picked.
mkdir -p fakebin addr && cp -r install.sh lib docker-compose.*.template addr/
printf '#!/bin/sh\n[ "$1" = -I ] && printf "%%s\\n" "$FAKE_ADDRS"\n' > fakebin/hostname
chmod +x fakebin/hostname
cd addr
if FAKE_ADDRS="" PATH="$T/fakebin:$PATH" run infra; then fail "infra install guessed 127.0.0.1"; fi
FAKE_ADDRS="192.168.1.5 10.0.0.7" PATH="$T/fakebin:$PATH" BROCCOLI_DRY_RUN=1 \
  ./install.sh infra </dev/null >"$T/addr.log" 2>&1 || fail "infra dry run with two addresses"
grep -q 'several addresses (192.168.1.5 10.0.0.7)' "$T/addr.log" || fail "no warning about the guessed infra address"
[ "$(env_get connection.env BROCCOLI__STORAGE__OBJECT_STORAGE__ENDPOINT)" = 'http://192.168.1.5:8333' ] \
  || fail "infra address not taken from the first address"
cd ..

# A gateway takes a domain for HTTPS and checks what reaches its Caddyfile:
# upstreams are HOST[:PORT] (names resolved here, since the container cannot
# read this host's /etc/hosts) and the domain is one DNS name.
mkdir gw && cp -r install.sh lib docker-compose.*.template gw/ && cd gw
BROCCOLI_UPSTREAMS='localhost:3000 10.0.0.22' BROCCOLI_DOMAIN=judge.example.com run gateway || fail "gateway dry run with a domain"
[ "$(env_get .env.gateway BROCCOLI_DOMAIN)" = judge.example.com ] || fail "gateway did not record its domain"
[ "$(env_get .env.gateway BROCCOLI_UPSTREAMS)" = '127.0.0.1:3000 10.0.0.22:3000' ] \
  || fail "gateway upstreams not resolved and given ports: $(env_get .env.gateway BROCCOLI_UPSTREAMS)"
if BROCCOLI_DOMAIN='https://judge.example.com' run gateway; then fail "a domain with a scheme was accepted on a re-run"; fi
rm -f .env.gateway
if BROCCOLI_UPSTREAMS='10.0.0.21:3000;rm' run gateway; then fail "a malformed upstream was accepted"; fi
if BROCCOLI_UPSTREAMS='10.0.0.21' BROCCOLI_DOMAIN='judge.example.com:443' run gateway; then fail "a domain with a port was accepted"; fi
cd ..

# A server or worker missing what the infra node hands over says to copy it.
mkdir bare && cp -r install.sh lib docker-compose.*.template bare/ && cd bare
BROCCOLI_DRY_RUN=1 ./install.sh server </dev/null >"$T/bare.log" 2>&1 && fail "a server with no connection settings installed"
grep -q 'copy connection.env and server-secrets.env from the infra node' "$T/bare.log" \
  || fail "a server missing connection.env does not say to copy it"
BROCCOLI_DRY_RUN=1 ./install.sh worker </dev/null >"$T/bare.log" 2>&1 && fail "a worker with no connection settings installed"
grep -q 'copy connection.env from the infra node' "$T/bare.log" || fail "a worker missing connection.env does not say to copy it"
cd ..

# An image the bundle did not load is named, with how to load it, before any
# container starts: containers start with --pull never.
if docker info >/dev/null 2>&1 && docker compose version >/dev/null 2>&1; then
  rm -f .env.server
  BROCCOLI_SERVER_IMAGE=broccoli-test/no-such-server:none BROCCOLI__SERVER__ID=s1 BROCCOLI_NONINTERACTIVE=1 \
    ./install.sh server </dev/null >"$T/img.log" 2>&1 && fail "a server started without its image"
  rm -f .env.server
  grep -q 'not on this machine' "$T/img.log" && grep -q 'broccoli-test/no-such-server:none' "$T/img.log" \
    || { cat "$T/img.log"; fail "a missing image is not named"; }
fi
echo PASS
