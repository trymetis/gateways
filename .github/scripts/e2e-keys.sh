#!/usr/bin/env bash
set -euo pipefail

: "${DOMAIN:?DOMAIN is the mail domain of the gateway}"
source "$(dirname "$0")/e2e-lib.sh"

admin_key="mgk_$(openssl rand -hex 32)"
token_key="$(openssl rand 32 | basenc --base64url | tr -d '=\n')"
seed="$(openssl rand 32 | basenc --base64url | tr -d '=\n')"
webhook_secret="whsec_$(openssl rand -base64 32 | tr -d '\n')"
for value in "$admin_key" "$token_key" "$seed" "$webhook_secret"; do
  secret "$value"
done

emit ADMIN_KEY "$admin_key"
emit GATEWAY_DOMAIN "$DOMAIN"
emit GATEWAY_ADMIN_KEY_SHA256 "$(printf %s "$admin_key" | sha256sum | cut -d' ' -f1)"
emit GATEWAY_TOKEN_KEY "$token_key"
emit GATEWAY_SIGNING_KEYS "$seed"
emit WEBHOOK_SECRET "$webhook_secret"
