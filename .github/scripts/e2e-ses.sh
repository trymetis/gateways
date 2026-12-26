#!/usr/bin/env bash
set -euo pipefail

: "${DOMAIN:?}" "${FLOCI_VERSION:?}" "${DATABASE_URL:?}"
source "$(dirname "$0")/e2e-lib.sh"

case "$(uname -m)" in
  x86_64) floci=floci-aws-linux-amd64 ;;
  aarch64) floci=floci-aws-linux-arm64 ;;
  *) echo "Floci has no build for $(uname -m)" >&2; exit 1 ;;
esac
target="$(musl_target)"
state="$e2e_state/ses"
floci_url=http://localhost:4566

rustup target add "$target"
cargo build --release --locked -p metis-gateway-ses --target "$target"
mkdir -p "$state"
cp "target/$target/release/metis-gateway-ses" "$state/bootstrap"
(cd "$state" && rm -f function.zip && zip -9 function.zip bootstrap)

(
  cd "$e2e_state"
  release="https://github.com/floci-io/floci/releases/download/$FLOCI_VERSION"
  curl -fsSLO "$release/$floci"
  curl -fsSLO "$release/sha256sums.txt"
  grep " $floci\$" sha256sums.txt | sha256sum -c -
  chmod +x "$floci"
)
FLOCI_SERVICES_LAMBDA_EXECUTOR=process "$e2e_state/$floci" > "$e2e_logs/floci.log" 2>&1 &
wait_for "Floci's health check" 60 curl -fs "$floci_url/_floci/health"

serve_release ses metis-gateway-ses-arm64-postgres-s3.zip "$state/function.zip"

gateway() {
  AWS_ENDPOINT_URL="$floci_url" AWS_REGION=us-east-1 AWS_ACCESS_KEY_ID=test AWS_SECRET_ACCESS_KEY=test \
    HTTPS_PROXY="http://$release_proxy" SSL_CERT_FILE="$release_ca" \
    target/debug/metis-gateway "$@" --domain "$DOMAIN" --json
}

(umask 077 && gateway add ses --region us-east-1 > "$state/added.json")
admin_key="$(jq -r .adminKey "$state/added.json")"
secret "$admin_key"
gateway set DRIVE_MAX_BYTES=1000 > /dev/null
gateway add ses --region us-east-1 > /dev/null

target/debug/local-ses --floci-url "$floci_url" --domain "$DOMAIN" --added "$state/added.json" \
  --control-listen 127.0.0.1:4021 > "$e2e_logs/local.log" 2>&1 &
wait_for "the SES local's control API" 60 curl -fs http://127.0.0.1:4021/features

emit ADMIN_KEY "$admin_key"
emit GATEWAY_URL "$(jq -r .gateway.url "$state/added.json")"
emit CONTROL_URL http://127.0.0.1:4021
