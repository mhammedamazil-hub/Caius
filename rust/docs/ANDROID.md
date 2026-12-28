# Caius on Android

There are two distinct Android deliverables:

- **Caius Remote APK:** the native Kotlin/JNI remote-control client in
  [`../../android`](../../android/README.md). It pairs with a computer running
  `caiusd`; it is not a terminal and does not run the standalone backend on the
  phone. Releases carry it as `caius-*-signed.apk`.
- **Termux binaries:** the native `aarch64-linux-android` builds of
  `caius` (terminal assistant) and `caiusd` (local daemon). This is the historical
  CLI-oriented guide below.

The APK and Termux packages have different security and runtime assumptions.
Do not treat a successful APK cross-build as verification on a physical phone.

## Termux guide

This guide explains how to run the native `aarch64-linux-android` builds of
`caius` (terminal assistant) and `caiusd` (local daemon) on an Android phone or
tablet using [Termux](https://termux.dev). No root is required.

> The binaries in `caius-android-aarch64.zip` are built with the Android NDK and
> link against Android's system C library (bionic). They run directly inside
> Termux because the Linux kernel on the device loads them through
> `/system/bin/linker64`.

## Prerequisites

- An arm64 Android device (most modern phones/tablets).
- Android 7.0+ (API 24+). The binaries target the NDK's `android-21` baseline.
- **Termux from F-Droid**, not the Play Store (the Play build is deprecated and
  cannot install packages): https://f-droid.org/packages/com.termux/
- A model provider API key (e.g. OpenAI / Anthropic / a self-hosted OpenAI-
  compatible server) or a model reachable over the local network.

## 1. Download the zip

Open the green Actions run, expand **Artifacts**, and download
`caius-android-aarch64.zip`. Inside Termux you can also pull it directly:

```bash
pkg update && pkg install -y curl unzip
mkdir -p ~/caius && cd ~/caius
curl -L -o caius-android-aarch64.zip "https://.../caius-android-aarch64.zip"
unzip caius-android-aarch64.zip
```

(Replace the URL with the artifact download link shown on the Actions run.
Artifacts are retained by GitHub for the repository's configured retention
period.)

## 2. Make the binaries executable

```bash
cd ~/caius
chmod +x caius caiusd
# Optional: place on PATH so you can call `caius` from anywhere in Termux.
ln -s "$PWD/caius"  "$PREFIX/bin/caius"
ln -s "$PWD/caiusd" "$PREFIX/bin/caiusd"
```

## 3. Provide secrets through the environment

Android has **no OS keychain backend**, so Caius resolves secrets only from
environment variables. Use the `env:NAME` reference form in your config:

```bash
export CAIUS_ANTHROPIC="sk-ant-..."
# then, in ~/.config/caius/config.toml, reference it as:
#   [providers.mine]
#   api_key = "env:CAIUS_ANTHROPIC"
```

Put the `export` lines in `~/.bashrc` (or Termux's `$PREFIX/etc/profile.d/`)
so they persist across sessions.

## 4. Run

```bash
caius            # interactive terminal UI
caius -p         # print mode
caiusd &         # run the daemon in the background
```

To keep the daemon (or a long task) alive while the screen is off, take a
wake lock first:

```bash
termux-wake-lock
caiusd &
```

## 5. Pairing another device

`caiusd` exposes the local HTTP/gRPC endpoint used by the desktop app and by
other computers acting as a remote. On Android this is bound to the device's
local interfaces; reach it from a laptop on the same Wi‑Fi, or expose it through
a tunnel of your choice. The phone itself can act as the "remote" device — no
separate phone app is required.

## Known limitations on Android (unverified)

These items are **not verified** on a real device in CI:

- **No OS keychain.** Secrets must use `env:NAME`. The `keychain:` reference
  form is rejected on Android by design.
- **Network sandbox (Landlock) is Linux-only** and depends on the device
  kernel. On many Android kernels Landlock is unavailable, so only the approval
  step protects you from network access; UDP is never blocked.
- **Runtime behaviour** (TUI rendering, daemon pairing, model streaming) has
  not been exercised on a physical device — only the cross-compile is verified
  in CI. Please report what works and what does not.
- The binaries are built for `aarch64` only. They will not run on 32-bit
  (`armv7`) or x86 Android.
