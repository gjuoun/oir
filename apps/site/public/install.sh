#!/bin/sh
# Installs oir from GitHub Releases on Linux and macOS.
# Windows is not handled by this POSIX script: download
# oir-windows-x64.exe from the GitHub Release and put it on PATH.
#
#   curl -fsSL https://oir.qqntt.com/install.sh | sh
#   curl -fsSL https://oir.qqntt.com/install.sh | sh -s -- --uninstall
#
# Environment:
#   OIR_VERSION       version to install, e.g. 0.0.16 (default: the latest release)
#   OIR_INSTALL_DIR   directory for the binary (default: ~/.local/bin)
#   OIR_RELEASES_URL  release base URL (default: https://github.com/gjuoun/oir/releases)
set -eu

REPO="gjuoun/oir"
DIR="${OIR_INSTALL_DIR:-$HOME/.local/bin}"

err() { printf 'oir install: %s\n' "$*" >&2; exit 1; }

usage() {
  printf 'usage: install.sh [--uninstall]\n' >&2
  exit 1
}

if [ "$#" -gt 1 ]; then usage; fi
case "${1:-}" in
  "") ;;
  --uninstall)
    if [ -e "$DIR/oir" ]; then
      "$DIR/oir" serve stop >/dev/null 2>&1 || true
      rm -f "$DIR/oir"
      printf 'Removed %s\n' "$DIR/oir"
    else
      printf 'oir is not installed at %s; nothing to remove\n' "$DIR/oir"
    fi
    printf 'Config and session data are left in place in %s (other profiles live under %s); delete it yourself if you want a clean slate.\n' "$HOME/.oir/profile/default" "$HOME/.oir/profile"
    exit 0
    ;;
  *) usage ;;
esac

case "$(uname -s)" in
  Linux) os=linux ;;
  Darwin) os=darwin ;;
  MINGW* | MSYS* | CYGWIN*)
    err "Windows: download oir-windows-x64.exe from https://github.com/$REPO/releases and put it on PATH (this script is for Linux/macOS)"
    ;;
  *) err "unsupported OS: $(uname -s)" ;;
esac
case "$(uname -m)" in
  x86_64 | amd64) arch=x64 ;;
  arm64 | aarch64) arch=arm64 ;;
  *) err "unsupported CPU: $(uname -m)" ;;
esac
if [ "$os" = darwin ] && [ "$arch" = x64 ]; then
  err "there is no Intel macOS build; on an Apple silicon Mac, run this from a native (not Rosetta) terminal"
fi
if [ "$os" = linux ] && [ "$arch" = arm64 ]; then
  err "there is no Linux arm64 build; download the Linux x64 build or build from source"
fi
asset="oir-$os-$arch"

releases="${OIR_RELEASES_URL:-https://github.com/$REPO/releases}"
if [ -n "${OIR_VERSION:-}" ]; then
  base="$releases/download/v${OIR_VERSION#v}"
else
  base="$releases/latest/download"
fi

if command -v curl >/dev/null 2>&1; then
  fetch() { curl -fsSL --retry 3 -o "$2" "$1"; }
elif command -v wget >/dev/null 2>&1; then
  fetch() { wget -q -O "$2" "$1"; }
else
  err "needs curl or wget"
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

printf 'Downloading %s\n' "$base/$asset"
fetch "$base/$asset" "$tmp/$asset" || err "download failed: $base/$asset"
fetch "$base/checksums.txt" "$tmp/checksums.txt" || err "download failed: $base/checksums.txt"

want=$(awk -v a="$asset" '$2 == a || $2 == "*"a { print $1 }' "$tmp/checksums.txt")
[ -n "$want" ] || err "checksums.txt has no entry for $asset"
if command -v sha256sum >/dev/null 2>&1; then
  got=$(sha256sum "$tmp/$asset" | awk '{ print $1 }')
else
  got=$(shasum -a 256 "$tmp/$asset" | awk '{ print $1 }')
fi
[ "$got" = "$want" ] || err "checksum mismatch for $asset"

mkdir -p "$DIR"
chmod 755 "$tmp/$asset"
mv -f "$tmp/$asset" "$DIR/oir"
printf 'Installed %s to %s\n' "$("$DIR/oir" --version 2>/dev/null || echo oir)" "$DIR/oir"
printf 'Next: run `oir init` to write a template config, fill in your provider, model, and API key, or write config.json yourself.\n'

case ":$PATH:" in
  *":$DIR:"*) ;;
  *) printf '\n%s is not on your PATH. Add this to your shell profile:\n  export PATH="%s:$PATH"\n' "$DIR" "$DIR" ;;
esac
