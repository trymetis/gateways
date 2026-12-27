#!/usr/bin/env bash
set -euo pipefail

crate="$1" out="$2"
version=0.9.3
sum=3ad1e94ea1e63d69d1961f4fb15ccbbe9575d906111f96d2cb4dce6df48f71b4
name="cargo-about-$version-x86_64-unknown-linux-musl"

root="$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
curl -fsSL --retry 3 -o "$work/$name.tar.gz" \
  "https://github.com/EmbarkStudios/cargo-about/releases/download/$version/$name.tar.gz"
echo "$sum  $work/$name.tar.gz" | sha256sum --check --quiet
tar -xzf "$work/$name.tar.gz" -C "$work"
"$work/$name/cargo-about" generate --locked --fail --all-features \
  --config "$root/about.toml" --manifest-path "$root/crates/$crate/Cargo.toml" \
  --output-file "$work/libraries.txt" "$root/about.hbs"
cat "$root/NOTICE" "$work/libraries.txt" > "$out"
