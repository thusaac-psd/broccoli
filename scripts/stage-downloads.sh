#!/usr/bin/env bash
# Stages the release's tool downloads in OUT_DIR as the server's /downloads
# routes read them (`server.downloads_dir`): a directory per tool holding one
# binary per platform and manifest.json.
#
#   scripts/stage-downloads.sh ARTIFACT_DIR TAG REPO OUT_DIR
#
# ARTIFACT_DIR holds the release-clients download artifacts
# (broccoli-<tool>-<platform>[.exe], and broccoli-<tool>-LICENSE.txt for a
# tool under its own licence), TAG is the release tag and REPO the
# owner/name the downloads are published under. A tool with no artifact in
# ARTIFACT_DIR, as in a release older than the tool, is left out.
set -euo pipefail

artifacts="${1:?usage: $0 ARTIFACT_DIR TAG REPO OUT_DIR}"
tag="${2:?usage: $0 ARTIFACT_DIR TAG REPO OUT_DIR}"
repo="${3:?usage: $0 ARTIFACT_DIR TAG REPO OUT_DIR}"
out_dir="${4:?usage: $0 ARTIFACT_DIR TAG REPO OUT_DIR}"
mkdir -p "${out_dir}"

ARTIFACTS="${artifacts}" TAG="${tag}" REPO="${repo}" OUT_DIR="${out_dir}" python3 - <<'PY'
import hashlib, json, os, pathlib, shutil

artifacts = pathlib.Path(os.environ["ARTIFACTS"])
tag = os.environ["TAG"]
base_url = f"https://github.com/{os.environ['REPO']}/releases/download/{tag}"
out_dir = pathlib.Path(os.environ["OUT_DIR"])
# Each tool and the platforms the release builds it for.
tools = {
    "stress-test": ["linux-x86_64", "linux-aarch64", "windows-x86_64", "macos-universal"],
    "feeds": ["linux-x86_64", "linux-aarch64"],
    "ffmpeg": ["linux-x86_64", "linux-aarch64"],
}
for tool, platforms in tools.items():
    if not any((artifacts / f"broccoli-{tool}-{p}").exists() for p in platforms):
        print(f"no {tool} artifacts: left out")
        continue
    tool_dir = out_dir / tool
    tool_dir.mkdir(parents=True, exist_ok=True)
    manifest = {"version": tag.lstrip("v"), "platforms": {}}
    for platform in platforms:
        local_name = platform + (".exe" if platform.startswith("windows") else "")
        release_name = f"broccoli-{tool}-{local_name}"
        shutil.copyfile(artifacts / release_name, tool_dir / local_name)
        data = (tool_dir / local_name).read_bytes()
        manifest["platforms"][platform] = {
            "url": f"{base_url}/{release_name}",
            "sha256": hashlib.sha256(data).hexdigest(),
            "size_bytes": len(data),
        }
    license = artifacts / f"broccoli-{tool}-LICENSE.txt"
    if license.exists():
        shutil.copyfile(license, tool_dir / "LICENSE.txt")
    (tool_dir / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(f"staged {tool}")
PY
