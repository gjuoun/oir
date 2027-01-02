#!/usr/bin/env bash
# Rebuild the WASM SDK core from crates/oir-sdk and copy it into packages/sdk/wasm.
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
pkg_dir="$(cd "$script_dir/.." && pwd)"
repo_root="$(cd "$pkg_dir/../.." && pwd)"
target_dir="${CARGO_TARGET_DIR:-$repo_root/target}"

export RUSTC_BOOTSTRAP=1

(
  cd "$repo_root"
  cargo build -p oir-sdk --target wasm32-unknown-unknown --profile wasm-release
)

artifact="$target_dir/wasm32-unknown-unknown/wasm-release/oir_sdk.wasm"
if [ ! -f "$artifact" ]; then
  echo "build-wasm: missing artifact $artifact" >&2
  exit 1
fi

mkdir -p "$pkg_dir/wasm"
cp "$artifact" "$pkg_dir/wasm/oir_sdk_core.wasm"
echo "build-wasm: wrote $pkg_dir/wasm/oir_sdk_core.wasm ($(wc -c < "$pkg_dir/wasm/oir_sdk_core.wasm") bytes)"
