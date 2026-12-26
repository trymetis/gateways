#!/usr/bin/env bash
set -euo pipefail

: "${DOMAIN:?}" "${ADMIN_KEY:?}" "${GATEWAY_URL:?}" "${GATEWAY_IMAGE:?}"
source "$(dirname "$0")/e2e-lib.sh"

export RESEND_API_KEY=re_kiln_e2e_key RESEND_BASE_URL=http://127.0.0.1:4010
export METIS_GATEWAY_ADMIN_KEY="$ADMIN_KEY"
answer="$e2e_state/resend/answer.json"
umask 077

running() {
  local settings
  mapfile -t settings < "$e2e_state/gateway.env"
  env "${settings[@]}" HTTPS_PROXY=http://127.0.0.1:4041 SSL_CERT_FILE="$e2e_state/github.crt" \
    target/debug/metis-gateway "$@" --domain "$DOMAIN" --json
}

refusal() {
  { "$@" || true; } | jq -r .error.code
}

setting() {
  jq -r --arg name "$1" '.run.environment[$name]' "$answer"
}

expect "the gateway is found by its settings" "$(running status | jq -r .gateway.url)" "$GATEWAY_URL"

token_key="$(sed -n 's/^GATEWAY_TOKEN_KEY=//p' "$e2e_state/gateway.env")"
running add resend --url "$GATEWAY_URL" > "$answer"
expect "an update answers no new admin key" "$(jq -r .adminKey "$answer")" null
expect "an update keeps the other keys" "$(setting GATEWAY_TOKEN_KEY)" "$token_key"
expect "an update keeps a changed setting" "$(setting DRIVE_MAX_BYTES)" 1000
start_resend_gateway "$answer" "$GATEWAY_IMAGE"
expect "the updated gateway takes the same admin key" "$(running status | jq -r .gateway.provider)" resend

expect "a gateway without its settings is not given new keys unasked" \
  "$(refusal target/debug/metis-gateway add resend --domain "$DOMAIN" --url "$GATEWAY_URL" --json)" unconfirmed

running rotate admin-key > "$answer"
start_resend_gateway "$answer" "$GATEWAY_IMAGE"
expect "the old admin key ends" "$(refusal running status)" wrong_admin_key
METIS_GATEWAY_ADMIN_KEY="$(jq -r .adminKey "$answer")"
expect "the new admin key works" "$(running status | jq -r .gateway.provider)" resend

running rotate signing-key > "$answer"
start_resend_gateway "$answer" "$GATEWAY_IMAGE"
expect "the last signing key stays beside the new one" \
  "$(curl -fsS "$GATEWAY_URL/.well-known/jwks.json" | jq '.keys | length')" 2

running remove resend --yes > /dev/null
expect "Resend no longer tells the gateway about mail" \
  "$(curl -fsS -H "Authorization: Bearer $RESEND_API_KEY" "$RESEND_BASE_URL/webhooks" | jq '.data | length')" 0
docker rm -f metis-gateway-e2e > /dev/null
docker volume rm metis-gateway-e2e > /dev/null
