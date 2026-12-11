#!/bin/sh
# Point the Homebrew formula at a release: scripts/update_formula.sh v0.5.0
# Reads the sha256 of each prebuilt tarball from the GitHub release, then copy
# packaging/homebrew/codesculpt.rb to Formula/codesculpt.rb in AmChuri/homebrew-codesculpt.
set -eu
tag="${1:?usage: scripts/update_formula.sh vX.Y.Z}"
ver="${tag#v}"
f="$(dirname "$0")/../packaging/homebrew/codesculpt.rb"
base="https://github.com/AmChuri/codesculpt/releases/download/${tag}"
sed -i.bak -e "s|^  version \".*\"|  version \"${ver}\"|" -e "s|/releases/download/v[^/]*/|/releases/download/${tag}/|" "$f"
for asset in codesculpt-macos-aarch64 codesculpt-macos-x86_64 codesculpt-linux-aarch64-musl codesculpt-linux-x86_64-musl; do
  sha=$(curl -fsSL "${base}/${asset}.tar.gz" | shasum -a 256 | cut -d' ' -f1)
  # the sha256 line follows the url line of that asset
  awk -v a="${asset}.tar.gz" -v s="${sha}" '{ if (hit) { sub(/sha256 "[^"]*"/, "sha256 \"" s "\""); hit=0 } if (index($0, a)) hit=1; print }' "$f" > "$f.tmp" && mv "$f.tmp" "$f"
  echo "${asset}: ${sha}"
done
rm -f "$f.bak"
