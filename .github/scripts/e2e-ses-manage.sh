#!/usr/bin/env bash
set -euo pipefail

: "${DOMAIN:?}" "${ADMIN_KEY:?}" "${GATEWAY_URL:?}"

export AWS_ENDPOINT_URL=http://localhost:4566 AWS_REGION=us-east-1
export AWS_ACCESS_KEY_ID=test AWS_SECRET_ACCESS_KEY=test
export METIS_GATEWAY_ADMIN_KEY="$ADMIN_KEY"

gateway() {
  target/debug/metis-gateway "$@" --domain "$DOMAIN" --json
}

expect() {
  if [[ "$2" != "$3" ]]; then
    echo "$1: found $2, expected $3" >&2
    exit 1
  fi
  echo "ok      $1"
}

refusal() {
  { gateway "$@" || true; } | jq -r .error.code
}

expect "the gateway is found by its domain" "$(gateway status | jq -r .gateway.url)" "$GATEWAY_URL"

gateway set GATEWAY_LOG_LEVEL=debug > /dev/null
expect "a changed setting leaves the gateway running" "$(gateway status | jq -r .gateway.provider)" ses
expect "a value the gateway would not start with is refused" "$(refusal set GATEWAY_LOG_LEVEL=loud)" setting

new_key="$(gateway rotate admin-key | jq -r .adminKey)"
expect "the old admin key ends" "$(refusal status)" wrong_admin_key
export METIS_GATEWAY_ADMIN_KEY="$new_key"
expect "the new admin key works" "$(gateway status | jq -r .gateway.provider)" ses

gateway rotate signing-key > /dev/null
expect "the last signing key stays beside the new one" \
  "$(curl -fsS "$GATEWAY_URL/.well-known/jwks.json" | jq '.keys | length')" 2

gateway remove ses --purge --yes > /dev/null
expect "a removed gateway is not found" "$(refusal status)" not_deployed
