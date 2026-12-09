#!/bin/sh
# Point the Homebrew formula at a release tag: scripts/update_formula.sh v0.5.0
# Then copy packaging/homebrew/codesculpt.rb to Formula/codesculpt.rb in AmChuri/homebrew-codesculpt.
set -eu
tag="${1:?usage: scripts/update_formula.sh vX.Y.Z}"
url="https://github.com/AmChuri/codesculpt/archive/refs/tags/${tag}.tar.gz"
sha=$(curl -fsSL "$url" | shasum -a 256 | cut -d' ' -f1)
f="$(dirname "$0")/../packaging/homebrew/codesculpt.rb"
sed -i.bak -e "s|^  url \".*\"|  url \"${url}\"|" -e "s|^  sha256 \".*\"|  sha256 \"${sha}\"|" "$f"
rm -f "$f.bak"
echo "formula -> ${tag} (${sha})"
