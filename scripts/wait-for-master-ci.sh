#!/usr/bin/env bash
# Waits for master's CI run on a commit and prints how it ended, so a release
# of that commit can use the run instead of repeating it.
#
#   scripts/wait-for-master-ci.sh SHA [JOB]
#
# With JOB (a job's display name, e.g. "Plugins"), waits only for that job
# of the run. Prints one word: success, failure (or another conclusion), or
# none when master never ran CI on the commit. Gives up after
# WAIT_MINUTES (default 45) and prints timeout. Needs GH_TOKEN and
# GITHUB_REPOSITORY.
set -euo pipefail

sha="${1:?usage: $0 SHA [JOB]}"
job="${2:-}"
repo="${GITHUB_REPOSITORY:?}"
deadline=$(($(date +%s) + ${WAIT_MINUTES:-45} * 60))

log() { echo "$*" >&2; }

while :; do
  # Newest first. A run master already passed settles it; otherwise the
  # newest run is the one to wait for.
  runs="$(gh api "repos/${repo}/actions/workflows/ci.yml/runs?head_sha=${sha}&event=push&branch=master&per_page=20" \
    --jq '[.workflow_runs[] | {id, status, conclusion}]')"
  if [[ "$(jq 'length' <<<"${runs}")" -eq 0 ]]; then
    echo none
    exit 0
  fi
  if [[ -z "${job}" ]] && jq -e 'any(.[]; .conclusion == "success")' <<<"${runs}" >/dev/null; then
    echo success
    exit 0
  fi
  run_id="$(jq -r '.[0].id' <<<"${runs}")"
  state=""
  if [[ -n "${job}" ]]; then
    state="$(gh api "repos/${repo}/actions/runs/${run_id}/jobs?per_page=100" \
      --jq "[.jobs[] | select(.name == \"${job}\")][0] | if . == null then \"\" else \"\(.status) \(.conclusion)\" end")"
  fi
  # No such job (yet): the run's own state decides.
  if [[ -z "${state:-}" ]]; then
    state="$(jq -r '.[0] | "\(.status) \(.conclusion)"' <<<"${runs}")"
  fi
  read -r status conclusion <<<"${state}"
  if [[ "${status}" == completed ]]; then
    echo "${conclusion}"
    exit 0
  fi
  if (($(date +%s) >= deadline)); then
    echo timeout
    exit 0
  fi
  log "master's CI run ${run_id}${job:+ (job ${job})} is ${status}; waiting"
  sleep 20
done
