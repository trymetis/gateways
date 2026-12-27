#!/usr/bin/env bash
set -euo pipefail

root="$(git rev-parse --show-toplevel)"
receiver=hooks.kilnworks.test

sudo cp "$root/crates/e2e/tls/ca.crt" /usr/local/share/ca-certificates/metis-gateways-e2e.crt
sudo update-ca-certificates
if ! grep -q " $receiver\$" /etc/hosts; then
  echo "127.0.0.1 $receiver" | sudo tee -a /etc/hosts > /dev/null
fi
