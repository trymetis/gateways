#!/usr/bin/env bash
set -euo pipefail

out="$1"
spec="$(git rev-parse --show-toplevel)/spec/openapi.json"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$out" "$work/package"
cp "$spec" "$work/package/openapi.json"
jq '{
  name: "@metis/gateway-spec",
  version: .info.version,
  description: .info.description,
  license: .info.license.identifier,
  exports: { "./openapi.json": "./openapi.json" }
}' "$spec" > "$work/package/package.json"
tar -czf "$out/gateway-spec.tgz" -C "$work" package
cp "$spec" "$out/openapi.json"
