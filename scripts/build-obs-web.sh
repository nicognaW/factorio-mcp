#!/usr/bin/env bash
# Rebuilds the Rune WebAssembly OBS Browser Source bundle (`factorio-mcp-obs-web`)
# into `crates/factorio-mcp/web/obs-rune/` so `factorio-mcp --obs-port <PORT>`
# embeds the exact same Rune GPU-shader Command Deck as `factorio-mcp-gui`.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/crates/factorio-mcp/web/obs-rune"
export PATH="$HOME/.cargo/bin:$PATH"

CARGO_PROFILE_RELEASE_OPT_LEVEL=s \
CARGO_PROFILE_RELEASE_LTO=thin \
CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 \
CARGO_PROFILE_RELEASE_DEBUG=0 \
CARGO_PROFILE_RELEASE_STRIP=debuginfo \
cargo build \
  --manifest-path "$ROOT/Cargo.toml" \
  -p factorio-mcp-obs-web \
  --target wasm32-unknown-unknown \
  --release \
  --lib

rm -rf "$OUT"
mkdir -p "$OUT"
wasm-bindgen \
  --target web \
  --out-dir "$OUT" \
  --out-name app \
  "$ROOT/target/wasm32-unknown-unknown/release/factorio_mcp_obs_web.wasm"

if command -v wasm-opt >/dev/null 2>&1; then
  wasm-opt -Os --enable-bulk-memory --enable-nontrapping-float-to-int "$OUT/app_bg.wasm" -o "$OUT/app_bg.wasm"
fi

echo "Built Rune WASM OBS bundle into $OUT:"
find "$OUT" -type f -exec ls -lh {} +
