#!/usr/bin/env bash
# Judges every problem of the communication corpus on isolate: every
# solution, those needing isolate's CPU time and memory limits included,
# COMM_CORPUS_RUNS times each (3 unless set), all of a problem's submissions
# in flight at once over as many workers as the CPUs allow. Needs isolate
# (cgroup v2), Docker for the test database, and every language's toolchain at
# the paths the languages plugin names; a solution whose toolchain is missing
# fails.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "${root}"

./scripts/build-plugins.sh
E2E_SANDBOX_BACKEND=isolate COMM_CORPUS_EVERY_LANGUAGE=1 COMM_CORPUS_RUNS="${COMM_CORPUS_RUNS:-3}" \
  cargo test -p communication-evaluator-e2e --locked -- --include-ignored --test-threads=1 --nocapture "$@"
