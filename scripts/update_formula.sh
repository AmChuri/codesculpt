#!/usr/bin/env bash
# Point the Homebrew formula at a release: scripts/update_formula.sh v0.5.0
# Reads the sha256 of each prebuilt tarball from the GitHub release, then copy
# packaging/homebrew/codesculpt.rb to Formula/codesculpt.rb in AmChuri/homebrew-codesculpt.
# Every tarball is downloaded and hashed before the formula is touched: a missing or empty
# asset stops the script with an error instead of writing the empty-file hash.
set -euo pipefail
tag="${1:?usage: scripts/update_formula.sh vX.Y.Z}"
ver="${tag#v}"
f="$(dirname "$0")/../packaging/homebrew/codesculpt.rb"
base="https://github.com/AmChuri/codesculpt/releases/download/${tag}"
assets=(codesculpt-macos-aarch64 codesculpt-macos-x86_64 codesculpt-linux-aarch64-musl codesculpt-linux-x86_64-musl)
# sha256 of zero bytes: what a failed download piped into shasum would give
empty_sha=e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855

die() {
  echo "ERR: $*" >&2
  exit 1
}

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

shas=()
for asset in "${assets[@]}"; do
  file="$tmp/${asset}.tar.gz"
  curl -fsSL --retry 3 -o "$file" "${base}/${asset}.tar.gz" || die "cannot download ${base}/${asset}.tar.gz"
  [ -s "$file" ] || die "${asset}.tar.gz is empty"
  sha="$(shasum -a 256 "$file" | cut -d' ' -f1)"
  [[ "$sha" =~ ^[0-9a-f]{64}$ ]] || die "no sha256 for ${asset}.tar.gz (got '${sha}')"
  [ "$sha" != "$empty_sha" ] || die "${asset}.tar.gz hashed as the empty file"
  # the release's own .sha256, when it has one, must agree
  want="$(curl -fsSL --retry 3 "${base}/${asset}.tar.gz.sha256" 2>/dev/null)" || want=""
  want="${want%%[[:space:]]*}"
  [ -z "$want" ] || [ "$want" = "$sha" ] || die "${asset}.tar.gz is ${sha}, but its .sha256 says ${want}"
  shas+=("$sha")
done

sed -i.bak -e "s|^  version \".*\"|  version \"${ver}\"|" -e "s|/releases/download/v[^/]*/|/releases/download/${tag}/|" "$f"
rm -f "$f.bak"
for i in "${!assets[@]}"; do
  asset="${assets[$i]}"
  sha="${shas[$i]}"
  # the sha256 line follows the url line of that asset
  awk -v a="${asset}.tar.gz" -v s="${sha}" '{ if (hit) { sub(/sha256 "[^"]*"/, "sha256 \"" s "\""); hit=0 } if (index($0, a)) hit=1; print }' "$f" > "$f.tmp"
  mv "$f.tmp" "$f"
  grep -q "sha256 \"${sha}\"" "$f" || die "the formula has no sha256 line after the ${asset}.tar.gz url"
  echo "${asset}: ${sha}"
done
