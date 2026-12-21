#!/usr/bin/env bash
# shellcheck shell=bash

e2e_state="${RUNNER_TEMP:-${TMPDIR:-/tmp}}/metis-e2e"
e2e_logs="${GITHUB_WORKSPACE:-$PWD}"
mkdir -p "$e2e_state"

emit() {
  printf '%s=%s\n' "$1" "$2" >> "${GITHUB_ENV:-/dev/stdout}"
}

secret() {
  if [[ -n "${GITHUB_ACTIONS:-}" ]]; then
    echo "::add-mask::$1"
  fi
}

wait_for() {
  local what="$1" seconds="$2"
  shift 2
  for _ in $(seq "$seconds"); do
    "$@" > /dev/null 2>&1 && return 0
    sleep 1
  done
  echo "$what did not happen within $seconds seconds" >&2
  return 1
}
