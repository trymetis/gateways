#!/usr/bin/env bash
set -euo pipefail

: "${RECEIVER_HOST:?RECEIVER_HOST names the notification receiver}"
root="$(git rev-parse --show-toplevel)"

sudo cp "$root/crates/e2e/tls/ca.crt" /usr/local/share/ca-certificates/metis-gateways-e2e.crt
sudo update-ca-certificates
if ! grep -q " $RECEIVER_HOST\$" /etc/hosts; then
  echo "127.0.0.1 $RECEIVER_HOST" | sudo tee -a /etc/hosts > /dev/null
fi
