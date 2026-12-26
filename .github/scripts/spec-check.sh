#!/usr/bin/env bash
set -euo pipefail

tag="$1"
spec="$(git rev-parse --show-toplevel)/spec/openapi.json"

refuse() {
  echo "::error::$1" >&2
  exit 1
}

[[ "$tag" =~ ^spec-v((0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-rc\.[1-9][0-9]*)?)$ ]] ||
  refuse "$tag is not spec-v and a version, with -rc.N for a pre-release"
version="${BASH_REMATCH[1]}" major="${BASH_REMATCH[2]}" minor="${BASH_REMATCH[3]}" patch="${BASH_REMATCH[4]}"
candidate="${BASH_REMATCH[5]}"

declared="$(jq -r .info.version "$spec")"
[[ "$declared" == "$version" ]] || refuse "$tag is version $version, but spec/openapi.json declares $declared"

paths="$(jq -r '[.paths | keys[] | capture("^/v(?<n>[0-9]+)/").n] | unique | join(" ")' "$spec")"
[[ "$paths" == "$major" ]] || refuse "$tag has the major version $major, but the paths of the spec have ${paths:-none}"

if [[ -n "$candidate" ]]; then
  echo "$tag is a pre-release, so it is not compared with an earlier one"
  exit 0
fi
if [[ "$minor" == 0 && "$patch" == 0 ]]; then
  echo "$tag is a major version, so it is not compared with an earlier one"
  exit 0
fi

last="$(
  { gh release list --limit 1000 --exclude-drafts --exclude-pre-releases --json tagName --jq '.[].tagName | select(startswith("spec-v"))'; echo "$tag"; } |
    sort -uV | awk -v tag="$tag" '$0 == tag { print last } { last = $0 }'
)"
[[ "$last" == "spec-v$major."* ]] || refuse "no earlier release of version $major to compare $tag with"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
gh release download "$last" --pattern openapi.json --dir "$work"
echo "comparing $tag with $last"
oasdiff breaking "$work/openapi.json" "$spec" --fail-on ERR || refuse "$tag breaks $last, so it needs a new path version"
