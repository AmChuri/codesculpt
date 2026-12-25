#!/bin/sh
# Install the CodeSculpt CLI and MCP server from a GitHub release.
#
#   curl -fsSL https://raw.githubusercontent.com/AmChuri/codesculpt/main/install.sh | sh
#
# Options (environment variables):
#   CODESCULPT_VERSION      release tag to install, e.g. v0.8.0 (default: the latest release)
#   CODESCULPT_INSTALL_DIR  where codesculpt and codesculpt-mcp go (default: ~/.local/bin)
#
# Supports macOS (Apple silicon, Intel) and Linux (x86_64, aarch64; static musl builds).
# The download is checked against its published SHA-256 before anything is installed.
set -eu

REPO="AmChuri/codesculpt"
VERSION="${CODESCULPT_VERSION:-latest}"
DIR="${CODESCULPT_INSTALL_DIR:-$HOME/.local/bin}"

say() { printf '%s\n' "$*"; }
die() { printf 'codesculpt install: %s\n' "$*" >&2; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || die "needs '$1' on PATH"; }

need curl
need tar
need uname

os=$(uname -s)
arch=$(uname -m)
case "$os" in
  Darwin) plat=macos ;;
  Linux) plat=linux ;;
  *) die "no prebuilt binary for $os; use npm (npx -y codesculpt) or build with cargo (see README)" ;;
esac
case "$arch" in
  arm64 | aarch64) cpu=aarch64 ;;
  x86_64 | amd64) cpu=x86_64 ;;
  *) die "no prebuilt binary for $arch; use npm (npx -y codesculpt) or build with cargo (see README)" ;;
esac
if [ "$plat" = linux ]; then
  asset="codesculpt-linux-$cpu-musl.tar.gz"
else
  asset="codesculpt-macos-$cpu.tar.gz"
fi

if [ "$VERSION" = latest ]; then
  base="https://github.com/$REPO/releases/latest/download"
  api="https://api.github.com/repos/$REPO/releases/latest"
else
  base="https://github.com/$REPO/releases/download/$VERSION"
  api="https://api.github.com/repos/$REPO/releases/tags/$VERSION"
fi

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | cut -d' ' -f1
  else
    die "needs sha256sum or shasum to check the download"
  fi
}

tmp=$(mktemp -d 2>/dev/null || mktemp -d -t codesculpt)
trap 'rm -rf "$tmp"' EXIT INT TERM

say "Downloading $asset ($VERSION) ..."
curl -fsSL --retry 3 -o "$tmp/$asset" "$base/$asset" || die "download failed: $base/$asset"

# expected checksum: the release's .sha256 file, else the digest GitHub records for the asset
want=""
if curl -fsSL --retry 3 -o "$tmp/$asset.sha256" "$base/$asset.sha256" 2>/dev/null; then
  want=$(cut -d' ' -f1 <"$tmp/$asset.sha256")
else
  want=$(curl -fsSL --retry 3 "$api" 2>/dev/null |
    tr ',' '\n' | awk -v a="\"$asset\"" 'index($0, "\"name\"") && index($0, a) { f = 1 } f && /"digest"/ { print; exit }' |
    grep -o 'sha256:[0-9a-f]\{64\}' | cut -d: -f2) || true
fi
[ -n "$want" ] || die "no published SHA-256 for $asset; not installing an unchecked binary"
got=$(sha256 "$tmp/$asset")
[ "$got" = "$want" ] || die "SHA-256 mismatch for $asset (expected $want, got $got)"
say "SHA-256 ok"

tar -xzf "$tmp/$asset" -C "$tmp"
[ -f "$tmp/codesculpt" ] || die "archive has no codesculpt binary"

mkdir -p "$DIR"
for bin in codesculpt codesculpt-mcp; do
  [ -f "$tmp/$bin" ] || continue
  # remove first: copying over a binary in place makes macOS kill the new one (code signature cache)
  rm -f "$DIR/$bin"
  cp "$tmp/$bin" "$DIR/$bin"
  chmod 755 "$DIR/$bin"
done

installed=$("$DIR/codesculpt" --version 2>/dev/null) || die "installed, but $DIR/codesculpt does not run on this machine"
say "Installed $installed to $DIR"

case ":$PATH:" in
  *":$DIR:"*) ;;
  *)
    say ""
    say "$DIR is not on your PATH. Add it, then open a new terminal:"
    case "${SHELL:-}" in
      */zsh) say "  echo 'export PATH=\"$DIR:\$PATH\"' >> ~/.zshrc" ;;
      */bash) say "  echo 'export PATH=\"$DIR:\$PATH\"' >> ~/.bashrc" ;;
      */fish) say "  fish_add_path $DIR" ;;
      *) say "  export PATH=\"$DIR:\$PATH\"" ;;
    esac
    ;;
esac
say ""
say "Next: connect your coding agent, e.g. Claude Code:"
say "  claude mcp add codesculpt -- \"$DIR/codesculpt-mcp\" --terse"
