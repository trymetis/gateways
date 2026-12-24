#!/usr/bin/env bash
set -euo pipefail

: "${DOMAIN:?}" "${FLOCI_VERSION:?}" "${DATABASE_URL:?}" "${GATEWAY_ADMIN_KEY_SHA256:?}" "${GATEWAY_TOKEN_KEY:?}" "${GATEWAY_SIGNING_KEYS:?}"
source "$(dirname "$0")/e2e-lib.sh"

target=x86_64-unknown-linux-musl
floci=floci-aws-linux-amd64
release="https://github.com/floci-io/floci/releases/download/$FLOCI_VERSION"

rustup target add "$target"
cargo build --release --locked -p metis-gateway-ses --target "$target"
mkdir -p "$e2e_state/ses"
cp "target/$target/release/metis-gateway-ses" "$e2e_state/ses/bootstrap"
(cd "$e2e_state/ses" && rm -f function.zip && zip -9 function.zip bootstrap)

(
  cd "$e2e_state"
  curl -fsSLO "$release/$floci"
  curl -fsSLO "$release/sha256sums.txt"
  grep " $floci\$" sha256sums.txt | sha256sum -c -
  chmod +x "$floci"
)
FLOCI_SERVICES_LAMBDA_EXECUTOR=process "$e2e_state/$floci" > "$e2e_logs/floci.log" 2>&1 &
wait_for "Floci's health check" 60 curl -fs http://localhost:4566/_floci/health

rm -f "$e2e_state/ses/url"
target/debug/local-ses \
  --floci-url http://localhost:4566 --zip "$e2e_state/ses/function.zip" \
  --domain "$DOMAIN" --database-url "$DATABASE_URL" \
  --control-listen 127.0.0.1:4021 --url-file "$e2e_state/ses/url" \
  --gateway-env "GATEWAY_DOMAIN=$DOMAIN" \
  --gateway-env "DRIVE_MAX_BYTES=1000" \
  --gateway-env "GATEWAY_ADMIN_KEY_SHA256=$GATEWAY_ADMIN_KEY_SHA256" \
  --gateway-env "GATEWAY_TOKEN_KEY=$GATEWAY_TOKEN_KEY" \
  --gateway-env "GATEWAY_SIGNING_KEYS=$GATEWAY_SIGNING_KEYS" > "$e2e_logs/local.log" 2>&1 &
wait_for "the SES gateway's deployment" 120 test -s "$e2e_state/ses/url"

emit GATEWAY_URL "$(cat "$e2e_state/ses/url")"
emit CONTROL_URL http://127.0.0.1:4021
