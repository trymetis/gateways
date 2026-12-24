#!/usr/bin/env bash
set -euo pipefail

: "${DOMAIN:?}" "${WEBHOOK_SECRET:?}" "${GATEWAY_ADMIN_KEY_SHA256:?}" "${GATEWAY_TOKEN_KEY:?}" "${GATEWAY_SIGNING_KEYS:?}"
source "$(dirname "$0")/e2e-lib.sh"

api_key=re_kiln_e2e_key
gateway_url=http://localhost:8080

cargo build --release --locked -p metis-gateway-resend
target/debug/local-resend \
  --api-listen 127.0.0.1:4010 --control-listen 127.0.0.1:4011 \
  --gateway-url "$gateway_url" --domain "$DOMAIN" \
  --api-key "$api_key" --webhook-secret "$WEBHOOK_SECRET" > "$e2e_logs/local.log" 2>&1 &

GATEWAY_DOMAIN="$DOMAIN" \
GATEWAY_URL="$gateway_url" \
RESEND_API_KEY="$api_key" \
RESEND_BASE_URL=http://127.0.0.1:4010 \
RESEND_WEBHOOK_SECRET="$WEBHOOK_SECRET" \
RESEND_LISTEN=127.0.0.1:8080 \
DATABASE_PATH="$e2e_state/gateway.db" \
BLOB_DIRECTORY="$e2e_state/blobs" \
DRIVE_MAX_BYTES=1000 \
  target/release/metis-gateway-resend > "$e2e_logs/gateway.log" 2>&1 &

emit GATEWAY_URL "$gateway_url"
emit CONTROL_URL http://127.0.0.1:4011
