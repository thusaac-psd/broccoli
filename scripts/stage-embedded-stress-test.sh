#!/usr/bin/env bash
# Stages the release's stress-test downloads where the server's
# `bundled-stress-test` feature include_bytes! them
# (packages/server/embedded/stress-test/), with the manifest.json the
# server's /downloads routes serve.
#
#   scripts/stage-embedded-stress-test.sh ARTIFACT_DIR TAG REPO
#
# ARTIFACT_DIR holds the release-clients stress-test artifacts
# (broccoli-stress-test-<platform>), TAG is the release tag and REPO the
# owner/name the downloads are published under.
set -euo pipefail

artifacts="${1:?usage: $0 ARTIFACT_DIR TAG REPO}"
tag="${2:?usage: $0 ARTIFACT_DIR TAG REPO}"
repo="${3:?usage: $0 ARTIFACT_DIR TAG REPO}"

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
out_dir="${ROOT_DIR}/packages/server/embedded/stress-test"
mkdir -p "${out_dir}"
cp "${artifacts}/broccoli-stress-test-linux-x86_64" "${out_dir}/linux-x86_64"
cp "${artifacts}/broccoli-stress-test-linux-aarch64" "${out_dir}/linux-aarch64"
cp "${artifacts}/broccoli-stress-test-windows-x86_64.exe" "${out_dir}/windows-x86_64.exe"
cp "${artifacts}/broccoli-stress-test-macos-universal" "${out_dir}/macos-universal"

TAG="${tag}" REPO="${repo}" OUT_DIR="${out_dir}" python3 - <<'PY' > "${out_dir}/manifest.json"
import hashlib, json, os, pathlib

tag = os.environ["TAG"]
repo = os.environ["REPO"]
base_url = f"https://github.com/{repo}/releases/download/{tag}"
files = {
    "linux-x86_64": "linux-x86_64",
    "linux-aarch64": "linux-aarch64",
    "windows-x86_64": "windows-x86_64.exe",
    "macos-universal": "macos-universal",
}
out_dir = pathlib.Path(os.environ["OUT_DIR"])
manifest = {
    "version": tag.lstrip("v"),
    "platforms": {},
}
for platform, local_name in files.items():
    data = (out_dir / local_name).read_bytes()
    release_name = f"broccoli-stress-test-{local_name}"
    manifest["platforms"][platform] = {
        "url": f"{base_url}/{release_name}",
        "sha256": hashlib.sha256(data).hexdigest(),
        "size_bytes": len(data),
    }
print(json.dumps(manifest, indent=2))
PY
