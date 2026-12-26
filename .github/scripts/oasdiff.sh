#!/usr/bin/env bash
set -euo pipefail

version=1.46.0
sum=f426537c8798109d096d2b72e63b02bfcc1de03f3b732c215032b872f76b39c9
asset="oasdiff_${version}_linux_amd64.tar.gz"
bin="${CARGO_HOME:-$HOME/.cargo}/bin"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
curl -fsSL --retry 3 -o "$work/$asset" "https://github.com/oasdiff/oasdiff/releases/download/v$version/$asset"
echo "$sum  $work/$asset" | sha256sum --check --quiet
tar -xzf "$work/$asset" -C "$work" oasdiff
mkdir -p "$bin"
install -m 755 "$work/oasdiff" "$bin/oasdiff"
echo "installed $bin/oasdiff"
