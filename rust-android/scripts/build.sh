#!/usr/bin/env bash
# Builds the Rust core of the on-device Caius app for the three Android ABIs
# and places the shared libraries in app/src/main/jniLibs for Gradle.
#
# cargo-ndk selects the NDK clang linkers for each target from the NDK location,
# which is why .cargo/config.toml leaves the linkers unset.
#
# Requires: rustup targets aarch64-linux-android armv7-linux-androideabi
# x86_64-linux-android, cargo-ndk 4.1.2, and an NDK (ANDROID_NDK_HOME, or
# ANDROID_NDK_LATEST_HOME on GitHub-hosted runners).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RA_DIR="$(dirname "$SCRIPT_DIR")"

export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-${ANDROID_NDK_LATEST_HOME:-}}"
if [ -z "$ANDROID_NDK_HOME" ] || [ ! -d "$ANDROID_NDK_HOME" ]; then
  echo "Set ANDROID_NDK_HOME to an installed Android NDK." >&2
  exit 1
fi

cd "$RA_DIR"
# Only the cdylib is packaged into the APK; the desktop helper binary is not needed on the phone.
cargo ndk \
  -t arm64-v8a -t armeabi-v7a -t x86_64 \
  -P 26 \
  -o app/src/main/jniLibs \
  build --locked --release --lib

echo "Native libraries written to $RA_DIR/app/src/main/jniLibs"
