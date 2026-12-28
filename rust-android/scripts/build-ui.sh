#!/usr/bin/env bash
# Builds the Leptos Rust interface to WebAssembly and packs it into the Android app's assets.
# No JavaScript framework or npm build runs: the interface is Rust, compiled to WASM.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RA_DIR="$(dirname "$SCRIPT_DIR")"
REPO="$(dirname "$RA_DIR")"
UI_SRC="$REPO/rust/apps/caius-ui"
RUST_DIR="$REPO/rust"
OUT="$RA_DIR/app/src/main/assets/ui"

# Keep fonts present even if someone built from a checkout where woff2 files were not committed.
fetch_fonts() {
  local ua="Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36"
  local name family
  for pair in "google-sans:Google+Sans:wght@400..700" "source-serif:Source+Serif+4:opsz,wght@8..60,400..600"; do
    name="${pair%%:*}"
    family="${pair#*:}"
    if [ ! -f "$UI_SRC/fonts/$name.woff2" ]; then
      echo "Downloading the $name font..."
      local css url
      css="$(curl -fsSL -A "$ua" "https://fonts.googleapis.com/css2?family=$family&display=swap")"
      url="$(printf '%s\n' "$css" | awk '/\/\* latin \*\//{on=1} on && /url\(https:/{print; exit}' | sed -E 's/.*url\((https:[^)]+)\).*/\1/')"
      [ -n "$url" ] && curl -fsSL "$url" -o "$UI_SRC/fonts/$name.woff2"
    fi
  done
}
fetch_fonts

# The speech engine file is large; restore it with the repo's own script if it is not on disk.
if [ ! -f "$REPO/public/caius/voice/ort-wasm-simd-threaded.wasm" ] && command -v npm >/dev/null; then
  (cd "$REPO" && node scripts/vendor-voice.mjs)
fi

WB_VER="$(awk '/^name = "wasm-bindgen"$/{getline; gsub(/version = |"/, ""); print; exit}' "$RUST_DIR/Cargo.lock")"
export PATH="${HOME}/.cargo/bin:${PATH:-/usr/local/bin:/usr/bin:/bin}"
if ! command -v wasm-bindgen >/dev/null || ! wasm-bindgen --version | grep -q "$WB_VER"; then
  if command -v cargo-binstall >/dev/null; then
    cargo binstall --no-confirm wasm-bindgen-cli --version "$WB_VER"
  else
    cargo install --locked wasm-bindgen-cli --version "$WB_VER"
  fi
fi

cd "$RUST_DIR"
rustup target add wasm32-unknown-unknown || true
# Use the workspace's own pinned toolchain (rust-toolchain.toml) so Cargo.lock never changes.
cargo build --release --locked -p caius-ui --target wasm32-unknown-unknown

TARGET_DIR="${CARGO_TARGET_DIR:-$RUST_DIR/target}"
TMP_WB="$(mktemp -d)"
trap 'rm -rf "$TMP_WB"' EXIT
wasm-bindgen --target web --no-typescript --out-dir "$TMP_WB" "$TARGET_DIR/wasm32-unknown-unknown/release/caius-ui.wasm"
# Keep the interface small so phones start quickly, without changing behaviour.
if command -v wasm-opt >/dev/null 2>&1; then
  wasm-opt -O2 --all-features "$TMP_WB/caius-ui_bg.wasm" -o "$TMP_WB/caius-ui_bg.opt.wasm" && mv "$TMP_WB/caius-ui_bg.opt.wasm" "$TMP_WB/caius-ui_bg.wasm" || true
fi

mkdir -p "$OUT/fonts" "$OUT/voice"
cp "$TMP_WB/caius-ui.js" "$TMP_WB/caius-ui_bg.wasm" "$OUT/"
cp "$UI_SRC/style.css" "$UI_SRC/boot.js" "$UI_SRC/host.js" "$UI_SRC/voice.js" "$OUT/"
cp "$UI_SRC"/fonts/*.woff2 "$UI_SRC"/fonts/*license.txt "$OUT/fonts/"
cp "$REPO/public/caius"/voice/* "$OUT/voice/"
cp "$REPO/public/caius/apps.json" "$REPO/public/caius/icon.svg" "$OUT/"
date -u +%Y-%m-%dT%H:%M:%SZ > "$OUT/stamp.txt"
echo "Interface packed into $OUT"
