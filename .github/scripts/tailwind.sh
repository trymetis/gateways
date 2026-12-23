#!/usr/bin/env bash
set -euo pipefail

root="$(git rev-parse --show-toplevel)"
version="$(< "$root/crates/api/tailwind-version")"
name="tailwindcss-$version"
bin="${CARGO_HOME:-$HOME/.cargo}/bin"
release="https://github.com/tailwindlabs/tailwindcss/releases/download/v$version"

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) asset=tailwindcss-linux-x64 ;;
  Linux-aarch64) asset=tailwindcss-linux-arm64 ;;
  Darwin-x86_64) asset=tailwindcss-macos-x64 ;;
  Darwin-arm64) asset=tailwindcss-macos-arm64 ;;
  *) echo "Tailwind CSS has no build for $(uname -s) $(uname -m)" >&2; exit 1 ;;
esac

if command -v "$name" > /dev/null; then
  exit 0
fi
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
curl -fsSL --retry 3 -o "$work/$asset" "$release/$asset"
expected="$(curl -fsSL --retry 3 "$release/sha256sums.txt" | awk -v name="./$asset" '$2 == name { print $1 }')"
if command -v sha256sum > /dev/null; then
  actual="$(sha256sum "$work/$asset" | cut -d' ' -f1)"
else
  actual="$(shasum -a 256 "$work/$asset" | cut -d' ' -f1)"
fi
if [[ -z "$expected" || "$actual" != "$expected" ]]; then
  echo "the checksum of $asset $version does not match its release" >&2
  exit 1
fi
mkdir -p "$bin"
install -m 755 "$work/$asset" "$bin/$name"
echo "installed $bin/$name"
