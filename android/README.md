# Caius for Android

Controls Caius on your computer. The work happens there; the phone shows it and sends your answers.

1. On the computer: **Settings → Capabilities → Remote control → Show a QR code**.
2. On the phone: open Caius, press **Scan the QR code**, compare the six digits, confirm on the computer.

The app shows the same interface as the desktop, in a web view that can only load files from the app itself. The connection is Caius's own encrypted one (iroh), from `rust/apps/caius-android`.

**Keys.** The phone's identity and your Composio key are encrypted with a key that Android Keystore creates and never gives out. Signing in to apps goes from the phone straight to Composio. What a tool may do is decided on the computer, because it runs there; chats can use connected apps once the computer has the same Composio key.

## Build

```bash
cd rust && cargo xtask ui ../public/caius
cargo ndk -t arm64-v8a -P 26 -o ../android/app/src/main/jniLibs build --release -p caius-android
cd ../android && ./gradlew assembleDebug
```

Needs JDK 17, the Android SDK with an NDK, and `cargo install cargo-ndk`. Android 8 or newer.

OpenMausBot was the model for pairing by QR code with a six-digit check. Its repository holds no Android source, so no code comes from it.
