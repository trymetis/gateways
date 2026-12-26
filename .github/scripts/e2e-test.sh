#!/usr/bin/env bash
set -euo pipefail

: "${DOMAIN:?}" "${GATEWAY_ADMIN_KEY_SHA256:?}" "${GATEWAY_TOKEN_KEY:?}" "${GATEWAY_SIGNING_KEYS:?}"
source "$(dirname "$0")/e2e-lib.sh"

gateway_url=http://localhost:8080

cargo build --release --locked -p metis-gateway-test
GATEWAY_DOMAIN="$DOMAIN" \
GATEWAY_URL="$gateway_url" \
TEST_LISTEN=127.0.0.1:8080 \
DRIVE_MAX_BYTES=1000 \
  target/release/metis-gateway-test > "$e2e_logs/gateway.log" 2>&1 &

emit GATEWAY_URL "$gateway_url"
emit CONTROL_URL "$gateway_url/control"
