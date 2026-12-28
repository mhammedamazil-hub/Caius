# Setting up Caius on a development machine

This guide is for people who want to build Caius or change it. To just use Caius, see the [README](../README.md).

## 1. What you need

| Tool | For | Notes |
|---|---|---|
| Git | Getting the code | |
| Rust | The core, the terminal app, the desktop app | The repo pins its toolchain in `rust/rust-toolchain.toml`. `rustup` installs it on first use. |
| A C compiler | Rust dependencies | `build-essential` on Debian/Ubuntu, Xcode command line tools on macOS |
| `wasm32-unknown-unknown` target | The shared interface | `rustup target add wasm32-unknown-unknown` |
| Node.js 22 and npm | The web version, the `caius-code` package | |
| Java 17 and the Android SDK with NDK | The Android apps | Only for Android work |
| `cargo-ndk` | Android builds | `cargo install cargo-ndk` |
| `zig` and `cargo-zigbuild` | Caius Link for every system | Only for Caius Link |

### Linux packages for the desktop app

```bash
sudo apt install libwebkit2gtk-4.1-dev librsvg2-dev libayatana-appindicator3-dev libxdo-dev
```

On conda, install `rust-std-wasm32-unknown-unknown` instead of the `rustup` target.

## 2. Get the code

```bash
git clone https://github.com/mr-open-dev/Caius.git
cd Caius
```

## 3. Build the core (terminal and background service)

```bash
cd rust
cargo build --release
```

This makes `target/release/caius` (the terminal program) and `target/release/caiusd` (the background service). Put them on your `PATH`.

If you have no Rust at all on Linux x86_64, `rust/setup.sh` installs it.

## 4. Build the desktop app

```bash
cd rust
cargo xtask ui                              # builds the shared interface
cargo build --release -p caius-app          # makes target/release/caius-app
```

Run `cargo xtask ui` again after you change anything in `apps/caius-ui`.

## 5. Build the web version

```bash
cd rust
cargo xtask ui ../public/caius              # the interface, as WebAssembly
cargo xtask server ../src/server            # the server code that Next.js loads

cd ..
npm install
npm run dev                                 # or the build script in package.json
```

For a production run, see [`packaging/WEB.md`](../packaging/WEB.md).

## 6. Build the phone apps

### Remote control (Android)

```bash
cd rust && cargo xtask ui ../public/caius
cargo ndk -t arm64-v8a -P 26 -o ../android/app/src/main/jniLibs build --release -p caius-android
cd ../android && ./gradlew assembleDebug
```

### Caius on the phone

The phone app lives in `rust-android/`: a Rust library plus an Android project. Its build scripts are in `rust-android/scripts/`. For the Android details, see [`rust/docs/ANDROID.md`](../rust/docs/ANDROID.md).

## 7. Build the npm package locally

The npm package is built from release files, not from source. To check the script that does it, build the release files first (or download them from a release), then run:

```bash
npm/scripts/assemble.sh <folder with the release files> <version>
```

It writes the packages to `npm/out/`, which is not committed.

## 8. Settings you may want

- Your own model: see [Models](../README.md#models).
- Keys: stored in the OS keychain or read from an environment variable. Never put a key in a file in the repository.
- Config and data locations: see [Where your data lives](../README.md#where-your-data-lives).

## Project layout

```
Caius/
├── README.md                 the front page
├── docs/
│   ├── SETUP.md              this guide
│   ├── RELEASING.md          how a release is made, and the secrets it needs
│   └── screenshots/          pictures for the README
├── rust/                     the core. Most of the work happens here
│   ├── apps/
│   │   ├── caius-cli/        the `caius` terminal program
│   │   ├── caiusd/           the background service
│   │   ├── caius-app/        the desktop app (Tauri), icons in icons/
│   │   ├── caius-ui/         the interface, shared by the desktop app and the web version
│   │   ├── caius-server/     the web version's server, as WebAssembly
│   │   ├── caius-link/       a small helper for the web version
│   │   ├── caius-android/    the Android remote-control library
│   │   └── xtask/            build helper (`cargo xtask ...`)
│   ├── crates/               shared libraries (agent, tools, policy, sandbox, providers, store, ...)
│   ├── docs/                 design decisions, error codes, status, handoff notes
│   ├── Cargo.toml            the workspace
│   └── rust-toolchain.toml   the pinned Rust version
├── android/                  the Android remote-control app (Gradle)
├── rust-android/             the Caius phone app
├── src/                      the Next.js web server
├── public/caius/             the built interface for the web version
├── npm/                      the caius-code npm package and its build script
├── packaging/                installers, the asset list, the signing script
├── scripts/                  helper scripts
└── .github/workflows/        CI, releases, npm, phone builds
```

### Where things go

- **A new tool the AI can use:** `rust/crates/caius-tools`. Its permission rules are in `rust/crates/caius-policy`.
- **A new model provider:** `rust/crates/caius-provider` and `rust/crates/caius-wire`.
- **A change to the chat screen:** `rust/apps/caius-ui/src`. The desktop app and the web version both use this.
- **A change to the terminal:** `rust/apps/caius-cli/src`.
- **A new release file:** add it to `packaging/assets.txt` and to the matching job in `.github/workflows/release.yml`. The release fails if the list and the files differ.

### Conventions

- The core is Rust. Keep Rust crates free of `unsafe` where you can; the sandbox is built that way on purpose.
- Anything the AI can do goes through a tool. Tools go through the policy check, so the same rules apply everywhere.
- Secrets never go in the repository. Use the OS keychain or an environment variable.

## Making a release

See [`docs/RELEASING.md`](RELEASING.md).
