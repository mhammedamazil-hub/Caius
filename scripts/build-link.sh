#!/usr/bin/env bash
# Builds Caius Link for every system into public/caius/link, where the setup scripts fetch it.
# Needs zig and cargo-zigbuild. The programs are not signed: Windows warns about them once.
set -euo pipefail
cd "$(dirname "$0")/../rust"
export CARGO_PROFILE_RELEASE_OPT_LEVEL=z CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_STRIP=symbols
export CARGO_PROFILE_RELEASE_PANIC=abort CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target/link}"
mkdir -p ../public/caius/link
build() {
  rustup target add "$1"
  cargo zigbuild --release -p caius-link --target "$1"
  cp "$CARGO_TARGET_DIR/$1/release/caius-link${3:-}" "../public/caius/link/caius-link-$2${3:-}"
}
build x86_64-unknown-linux-musl linux-x86_64
build aarch64-unknown-linux-musl linux-aarch64
build x86_64-apple-darwin macos-x86_64
build aarch64-apple-darwin macos-aarch64
build x86_64-pc-windows-gnu windows-x86_64 .exe
