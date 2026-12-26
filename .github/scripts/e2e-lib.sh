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

musl_target() {
  echo "$(uname -m)-unknown-linux-musl"
}

release_version() {
  sed -n 's/^version = "\(.*\)"$/\1/p' "crates/gateway-$1/Cargo.toml"
}

serve_release() {
  local gateway="$1" name="$2" file="$3" certificate="$e2e_state/github"
  release_proxy=127.0.0.1:4041
  release_ca="$certificate.crt"
  openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj "/CN=api.github.com" \
    -addext "subjectAltName=DNS:api.github.com" -addext "basicConstraints=critical,CA:FALSE" \
    -keyout "$certificate.key" -out "$release_ca" 2> /dev/null
  target/debug/local-github --listen "$release_proxy" --cert "$release_ca" --key "$certificate.key" \
    --tag "gateway-$gateway-v$(release_version "$gateway")" --name "$name" --file "$file" \
    > "$e2e_logs/github.log" 2>&1 &
  wait_for "the release on this machine" 30 curl -fs --proxy "http://$release_proxy" --cacert "$release_ca" \
    https://api.github.com/repos/trymetis/gateways/releases
}

expect() {
  if [[ "$2" != "$3" ]]; then
    echo "$1: found $2, expected $3" >&2
    exit 1
  fi
  echo "ok      $1"
}

start_resend_gateway() {
  local answer="$1" settings="$e2e_state/gateway.env"
  (umask 077 && jq -r '.run.environment | to_entries[] | "\(.key)=\(.value)"' "$answer" > "$settings")
  docker rm -f metis-gateway-e2e > /dev/null 2>&1 || true
  docker run -d --pull never --name metis-gateway-e2e --network host --env-file "$settings" \
    -v "metis-gateway-e2e:$(jq -r '.run.volume' "$answer")" -v /etc/ssl/certs:/etc/ssl/certs:ro \
    "$2" > /dev/null
  docker logs -f metis-gateway-e2e >> "$e2e_logs/gateway.log" 2>&1 &
  wait_for "the gateway's start" 30 curl -fs http://localhost:8080/v2/health
}
