#!/usr/bin/env bash
set -euo pipefail

gateway="$1" target="$2" name="$3"
built="target/$target/release/metis-gateway-$gateway"

if [[ "$gateway" == ses ]]; then
  work="$(mktemp -d)"
  cp "$built" "$work/bootstrap"
  (cd "$work" && zip -9 "$OLDPWD/$name.zip" bootstrap)
  rm -r "$work"
  file="$name.zip"
else
  tar -czf "$name.tar.gz" -C "$(dirname "$built")" "metis-gateway-$gateway"
  file="$name.tar.gz"
fi
printf 'FILE=%s\n' "$file" >> "${GITHUB_ENV:-/dev/stdout}"
