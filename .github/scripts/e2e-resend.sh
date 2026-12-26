#!/usr/bin/env bash
set -euo pipefail

: "${DOMAIN:?}"
source "$(dirname "$0")/e2e-lib.sh"

export RESEND_API_KEY=re_kiln_e2e_key RESEND_BASE_URL=http://127.0.0.1:4010
target="$(musl_target)"
state="$e2e_state/resend"
image="ghcr.io/trymetis/metis-gateway-resend:v$(release_version resend)-sqlite-local"

rustup target add "$target"
cargo build --release --locked -p metis-gateway-resend --target "$target"
for architecture in amd64 arm64; do
  mkdir -p "$state/dist/$architecture"
  cp "target/$target/release/metis-gateway-resend" "$state/dist/$architecture/"
done
docker build -q -t "$image" -f crates/gateway-resend/Dockerfile "$state" > /dev/null

serve_release resend metis-gateway-resend.tar.gz crates/gateway-resend/Cargo.toml
target/debug/local-resend --api-listen 127.0.0.1:4010 --control-listen 127.0.0.1:4011 \
  --api-key "$RESEND_API_KEY" > "$e2e_logs/local.log" 2>&1 &
wait_for "the Resend local's control API" 30 curl -fs http://127.0.0.1:4011/features

gateway() {
  HTTPS_PROXY="http://$release_proxy" SSL_CERT_FILE="$release_ca" \
    target/debug/metis-gateway "$@" --domain "$DOMAIN" --json
}

umask 077
gateway add resend --url http://localhost:8080 > "$state/added.json"
admin_key="$(jq -r .adminKey "$state/added.json")"
secret "$admin_key"
mapfile -t settings < <(jq -r '.run.environment | to_entries[] | "\(.key)=\(.value)"' "$state/added.json")
env "${settings[@]}" target/debug/metis-gateway set --domain "$DOMAIN" --json DRIVE_MAX_BYTES=1000 > "$state/run.json"
start_resend_gateway "$state/run.json" "$(jq -r .run.image "$state/added.json")"

emit ADMIN_KEY "$admin_key"
emit GATEWAY_URL "$(jq -r .gateway.url "$state/added.json")"
emit CONTROL_URL http://127.0.0.1:4011
emit GATEWAY_IMAGE "$(jq -r .run.image "$state/added.json")"
