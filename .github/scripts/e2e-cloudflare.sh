#!/usr/bin/env bash
set -euo pipefail

: "${DOMAIN:?}" "${WRANGLER_VERSION:?}" "${GATEWAY_ADMIN_KEY_SHA256:?}" "${GATEWAY_TOKEN_KEY:?}" "${GATEWAY_SIGNING_KEYS:?}"
source "$(dirname "$0")/e2e-lib.sh"

root="$(git rev-parse --show-toplevel)"
gateway_url=http://localhost:8787

cargo install -q worker-build --version 0.10.0 --locked
(
  cd "$root/crates/gateway-cloudflare"
  NODE_EXTRA_CA_CERTS="$root/crates/e2e/tls/ca.crt" \
    npx --yes "wrangler@$WRANGLER_VERSION" dev --port 8787 --persist-to "$e2e_state/wrangler" \
    --var "GATEWAY_DOMAIN:$DOMAIN" \
    --var "GATEWAY_URL:$gateway_url" \
    --var "DRIVE_MAX_BYTES:1000" \
    --var "GATEWAY_ADMIN_KEY_SHA256:$GATEWAY_ADMIN_KEY_SHA256" \
    --var "GATEWAY_TOKEN_KEY:$GATEWAY_TOKEN_KEY" \
    --var "GATEWAY_SIGNING_KEYS:$GATEWAY_SIGNING_KEYS" > "$e2e_logs/gateway.log" 2>&1 &
)
target/debug/local-cloudflare --worker-url "$gateway_url" --domain "$DOMAIN" \
  --saved "$root/crates/gateway-cloudflare/.wrangler" --control-listen 127.0.0.1:4031 > "$e2e_logs/local.log" 2>&1 &

emit GATEWAY_URL "$gateway_url"
emit CONTROL_URL http://127.0.0.1:4031
