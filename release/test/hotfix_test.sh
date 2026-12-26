#!/usr/bin/env bash
# release/hotfix.sh against two compose "nodes" on the local engine, reached
# through an ssh stand-in that runs the script here in the node's directory:
# a roll moves both nodes to the new image and refreshes their bundled
# plugins (keeping an enabled optional one), stops after the first node when
# the plugins changed and no admin token is set, puts a node that does not
# turn healthy back on what it ran, and --rollback restores the previous
# image and plugins. Skips unless a busybox image is local or can be pulled.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
script="$(cd "$here/.." && pwd)/hotfix.sh"
fail() { echo "FAIL: $*"; exit 1; }

if ! docker image inspect busybox >/dev/null 2>&1 && ! docker pull -q busybox >/dev/null 2>&1; then
  echo "PASS (SKIP: no busybox image)"
  exit 0
fi

work="$(mktemp -d)"
tag="hotfix-test-$$"
cleanup() {
  for n in node1 node2; do
    (cd "$work/$n" 2>/dev/null && docker compose -p "$tag-$n" down -v >/dev/null 2>&1) || true
  done
  docker rm -f "$tag-registry" >/dev/null 2>&1 || true
  docker image rm -f "$tag:v1" "$tag:v2" "$tag:bad" ${pulled:+"$pulled"} >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

# Images: /plugins holds the default plugins a and b, /plugins-available the
# optional plugin opt; each file names its image.
for v in v1 v2 bad; do
  d="$work/img/$v"
  mkdir -p "$d/plugins/a" "$d/plugins/b" "$d/plugins-available/opt"
  for f in plugins/a plugins/b plugins-available/opt; do echo "$v" > "$d/$f/ver"; done
  check="test -f /plugins/a/ver"
  [ "$v" = bad ] && check=false
  cat > "$d/Dockerfile" <<DOCKERFILE
FROM busybox
COPY plugins /plugins
COPY plugins-available /plugins-available
STOPSIGNAL SIGKILL
HEALTHCHECK --interval=1s --timeout=1s --retries=2 CMD $check
CMD ["sleep", "100000"]
DOCKERFILE
  docker build -q -t "$tag:$v" "$d" >/dev/null
done

# Nodes on v1, with plugin a and the optional plugin opt enabled.
for n in node1 node2; do
  mkdir -p "$work/$n/plugins"
  cat > "$work/$n/docker-compose.yaml" <<'YAML'
services:
  server:
    image: ${BROCCOLI_SERVER_IMAGE}
    volumes: ["./plugins:/plugins:ro"]
YAML
  # The bind quoted, as install.sh writes it.
  printf '%s\n' "BROCCOLI_SERVER_IMAGE=$tag:v1" "BROCCOLI_HTTP_BIND='0.0.0.0:3999'" > "$work/$n/.env.server"
  cp -a "$work/img/v1/plugins/a" "$work/img/v1/plugins-available/opt" "$work/$n/plugins/"
  (cd "$work/$n" && docker compose -p "$tag-$n" --env-file .env.server up -d --wait >/dev/null 2>&1)
done

# ssh runs the script it is sent in the node's directory; curl answers like
# a ready server on the port the env file names, and refuses the reload while
# $work/reload-refused exists.
mkdir -p "$work/bin"
cat > "$work/bin/ssh" <<SSH
#!/usr/bin/env bash
host="\$1"; shift
if [ "\$*" = "bash -s" ]; then sed "s#/srv/node#$work/\$host#g" | bash -s; else bash -c "\$*"; fi
SSH
cat > "$work/bin/curl" <<CURL
#!/usr/bin/env bash
case "\$*" in
  *http://127.0.0.1:3999/readyz*) exit 0 ;;
  *http://127.0.0.1:3999/api/v1/admin/plugins/reload-all*) [ ! -e "$work/reload-refused" ]; exit ;;
esac
echo "no server at: \$*" >&2
exit 7
CURL
chmod +x "$work/bin/ssh" "$work/bin/curl"
cat > "$work/hotfix.env" <<ENV
HOTFIX_HOSTS="node1 node2"
HOTFIX_DIR=/srv/node
HOTFIX_COMPOSE="docker compose -p $tag-\$(basename \$PWD) --env-file .env.server -f docker-compose.yaml"
HOTFIX_ENV_FILE=.env.server
HOTFIX_DELIVERY=copy
HOTFIX_HEALTH_TIMEOUT=30
ENV
export PATH="$work/bin:$PATH"
image_of() { sed -n 's/^BROCCOLI_SERVER_IMAGE=//p' "$work/$1/.env.server"; }
ver() { cat "$work/$1/plugins/$2/ver"; }

# Without a token, a roll that changes plugins stops after the first node.
HOTFIX_ADMIN_TOKEN='' "$script" -c "$work/hotfix.env" "$tag:v2" >/dev/null 2>&1 \
  && fail "a plugin change without a token rolled every node"
[ "$(image_of node1)" = "$tag:v2" ] || fail "node1 not on v2"
[ "$(image_of node2)" = "$tag:v1" ] || fail "node2 moved without the plugins published"

# A refused publish stops the roll there too.
HOTFIX_ADMIN_TOKEN=t "$script" -c "$work/hotfix.env" --rollback >/dev/null 2>&1 && fail "node2 has nothing to go back to yet"
[ "$(image_of node1)" = "$tag:v1" ] || fail "node1 not rolled back before the refused publish"
touch "$work/reload-refused"
out="$(HOTFIX_ADMIN_TOKEN=t "$script" -c "$work/hotfix.env" "$tag:v2" 2>&1)" && fail "a refused publish rolled every node"
grep -q 'its plugins were not published' <<<"$out" || fail "a refused publish is not named: $out"
[ "$(image_of node2)" = "$tag:v1" ] || fail "node2 moved after a refused publish"
rm "$work/reload-refused"

# With one, it finishes, and node1 is not restarted again.
out="$(HOTFIX_ADMIN_TOKEN=t "$script" -c "$work/hotfix.env" "$tag:v2" 2>&1)" || fail "roll to v2: $out"
grep -q '\[node1\] already on this image' <<<"$out" || fail "node1 restarted twice"
for n in node1 node2; do
  [ "$(image_of "$n")" = "$tag:v2" ] || fail "$n not on v2"
  [ "$(ver "$n" a)" = v2 ] || fail "$n plugin a not refreshed"
  [ "$(ver "$n" b)" = v2 ] || fail "$n did not get the new default plugin b"
  [ "$(ver "$n" opt)" = v2 ] || fail "$n lost or kept an old optional plugin"
done

# --stop-all onto the image they run starts them again and keeps what
# --rollback goes back to (checked by the rollback below).
out="$(HOTFIX_ADMIN_TOKEN=t "$script" -c "$work/hotfix.env" --stop-all "$tag:v2" 2>&1)" || fail "--stop-all again: $out"
for n in node1 node2; do
  [ -n "$(cd "$work/$n" && docker compose -p "$tag-$n" --env-file .env.server ps -q --status running server)" ] \
    || fail "$n left stopped by --stop-all"
done

# A node that does not turn healthy goes back, and the roll stops.
HOTFIX_ADMIN_TOKEN=t "$script" -c "$work/hotfix.env" "$tag:bad" >/dev/null 2>&1 \
  && fail "an unhealthy image rolled"
[ "$(image_of node1)" = "$tag:v2" ] || fail "node1 not put back on v2"
[ "$(ver node1 a)" = v2 ] || fail "node1 plugins not put back"
[ "$(image_of node2)" = "$tag:v2" ] || fail "node2 touched after node1 failed"

# --rollback returns to what ran before the last completed roll.
HOTFIX_ADMIN_TOKEN=t "$script" -c "$work/hotfix.env" --rollback >/dev/null 2>&1 || fail "rollback"
for n in node1 node2; do
  [ "$(image_of "$n")" = "$tag:v1" ] || fail "$n not rolled back to v1"
  [ "$(ver "$n" a)" = v1 ] || fail "$n plugins not rolled back"
done

# A node whose env file install.sh wrote (the image single-quoted) is seen as
# already on that image, not restarted.
for n in node1 node2; do
  printf '%s\n' "BROCCOLI_SERVER_IMAGE='$tag:v1'" "BROCCOLI_HTTP_BIND='0.0.0.0:3999'" > "$work/$n/.env.server"
done
out="$(HOTFIX_ADMIN_TOKEN=t "$script" -c "$work/hotfix.env" "$tag:v1" 2>&1)" || fail "roll to the image the nodes run: $out"
for n in node1 node2; do
  grep -q "\[$n\] already on this image" <<<"$out" || fail "$n's quoted image was not recognised"
done

# HOTFIX_DELIVERY=pull takes the image from its registry, whatever image store
# the engine uses. Skipped without the registry image.
if docker image inspect registry:2 >/dev/null 2>&1 || docker pull -q registry:2 >/dev/null 2>&1; then
  docker run -d --name "$tag-registry" -p 127.0.0.1::5000 registry:2 >/dev/null
  pulled="localhost:$(docker port "$tag-registry" 5000/tcp | sed 's/.*://')/hotfix:v2"
  docker tag "$tag:v2" "$pulled"
  for _ in $(seq 1 20); do docker push -q "$pulled" >/dev/null 2>&1 && pushed=true && break; sleep 0.5; done
  [ "${pushed:-}" = true ] || fail "could not push to the test registry"
  docker image rm "$pulled" >/dev/null
  sed 's/^HOTFIX_DELIVERY=.*/HOTFIX_DELIVERY=pull/' "$work/hotfix.env" > "$work/pull.env"
  out="$(HOTFIX_ADMIN_TOKEN=t "$script" -c "$work/pull.env" "$pulled" 2>&1)" || fail "roll by pull: $out"
  for n in node1 node2; do [ "$(image_of "$n")" = "$pulled" ] || fail "$n did not take the pulled image"; done
fi

# What this machine lacks is said before any node is touched.
sed 's/^HOTFIX_DELIVERY=.*/HOTFIX_DELIVERY=scp/' "$work/hotfix.env" > "$work/bad.env"
out="$("$script" -c "$work/bad.env" "$tag:v2" 2>&1)" && fail "an unknown delivery was accepted"
grep -q 'HOTFIX_DELIVERY must be pull or copy' <<<"$out" || fail "an unknown delivery is not named: $out"
out="$("$script" -c "$work/hotfix.env" "$tag:missing" 2>&1)" && fail "copy rolled an image this machine lacks"
grep -q 'which does not have it' <<<"$out" || fail "a missing image to copy is not named: $out"
out="$("$script" -c "$work/none.env" "$tag:v2" 2>&1)" && fail "a missing deployment file was accepted"
grep -q 'examples/hotfix.env.example' <<<"$out" || fail "a missing deployment file does not point at the example: $out"
echo "PASS"
