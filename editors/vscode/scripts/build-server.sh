#!/usr/bin/env bash
# Build clearcode-lsp in release mode and copy it into server/, where the
# extension looks for a bundled server. Pass a Rust target triple to
# cross-compile (for example x86_64-pc-windows-gnu); the default is the host.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
root="$(cd "$here/../.." && pwd)"
target="${1:-}"
args=(build --release -p clearcode-lsp --manifest-path "$root/Cargo.toml")
dir="$root/target/release"
if [ -n "$target" ]; then
  args+=(--target "$target")
  dir="$root/target/$target/release"
fi
cargo "${args[@]}"
mkdir -p "$here/server"
exe=clearcode-lsp
case "$target" in *windows*) exe=clearcode-lsp.exe ;; esac
cp "$dir/$exe" "$here/server/$exe"
echo "Copied $exe to $here/server/"
