#!/usr/bin/env bash
set -euo pipefail

: "${GATEWAY_URL:?GATEWAY_URL is the base URL of the gateway}"
source "$(dirname "$0")/e2e-lib.sh"

wait_for "the gateway's health check" 300 curl -fs "$GATEWAY_URL/v2/health"
