#!/usr/bin/env bash
# Build clearcode-lsp for one platform and package a platform-specific .vsix
# that bundles it. Pass a Rust target triple to cross-compile (for example
# aarch64-apple-darwin); the default is this machine.
#
# A bundled server only runs on its own platform, so it must never go into
# the universal package (`npm run package`). This script removes server/
# again when it is done.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
root="$(cd "$here/../.." && pwd)"
triple="${1:-$(rustc -vV | sed -n 's/^host: //p')}"

case "$triple" in
  x86_64-unknown-linux-*) vsce_target=linux-x64 ;;
  aarch64-unknown-linux-*) vsce_target=linux-arm64 ;;
  x86_64-apple-darwin) vsce_target=darwin-x64 ;;
  aarch64-apple-darwin) vsce_target=darwin-arm64 ;;
  x86_64-pc-windows-*) vsce_target=win32-x64 ;;
  aarch64-pc-windows-*) vsce_target=win32-arm64 ;;
  *) echo "No VS Code platform for Rust target '$triple'" >&2; exit 1 ;;
esac
exe=clearcode-lsp
case "$triple" in *windows*) exe=clearcode-lsp.exe ;; esac

cargo build --release -p clearcode-lsp --target "$triple" --manifest-path "$root/Cargo.toml"
trap 'rm -rf "$here/server"' EXIT
mkdir -p "$here/server"
cp "$root/target/$triple/release/$exe" "$here/server/$exe"
cd "$here"
npx vsce package --target "$vsce_target"
