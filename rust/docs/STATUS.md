# Build / CI status — 2026-12-27

## Verified in GitHub Actions

Commit `fe26c7f` was verified by run
[`52061714894`](https://github.com/mr-open-dev/Caius/actions/runs/52061714894).
All four jobs passed:

- Linux formatting, clippy with warnings denied, and tests.
- Linux desktop UI build and desktop-app clippy/build.
- `cargo deny` and `cargo audit` supply-chain checks.
- Android `aarch64-linux-android` clippy and release builds of `caius` and
  `caiusd`, followed by ZIP creation and upload.

The Android package step also checks that both executables are AArch64 ELF
binaries and that the ZIP contains `caius`, `caiusd`, `README.md`, and
`TERMUX.md` with a valid ZIP integrity check.

The downloadable artifact is named **`caius-android-aarch64`** and is available
from the **Artifacts** section of that run. Its artifact ID is `17955929474`;
GitHub reported it as unexpired when checked. The Termux guide is
[`ANDROID.md`](ANDROID.md), and is included in the ZIP as both `README.md` and
`TERMUX.md`.

## Backlog completed in this pass

- **LOG-05:** added [`ERRORS.md`](ERRORS.md), documenting the provider, run, and
  client error codes and retry behavior.
- **Round-2 CLI headers:** `caius mcp add --url URL --header NAME=VALUE` now
  supports repeated headers, values containing `=`, duplicate rejection, and
  rejection of headers for stdio servers. Parser tests were added.
- **BG-03 and folder skills:** the source already contains a per-folder writer
  lock and project-origin folder-skill discovery. These were not rewritten;
  no new concurrent-run test was added, so the lock timing is not claimed as
  newly verified.

The other entries in [`HANDOFF.md`](HANDOFF.md) remain open. In particular,
this pass did **not** implement MCP OAuth, project-scoped MCP servers/switches,
artifact compare/restore, measurable evaluation goals, non-Linux sandboxing,
phone-app/keystore/offline-queue features, the eval corpus, or desktop
attachments.

## Why the remaining HANDOFF items are not claimed complete

`HANDOFF.md` says that `docs/SPEC.md` is not in the uploaded folder. It is not
present in this checkout either. The requirement IDs therefore do not have
their original detailed semantics available here. Implementing those features
by guessing could change security, permission, or compatibility behavior.
The missing spec is needed to finish them accurately.

## Unverified

- **Android runtime:** only cross-compilation, packaging, and artifact upload
  are verified. The binaries have not been executed on a physical Android
  device. TUI rendering, daemon pairing, model streaming, Landlock behavior on
  device kernels, and Termux integration remain unverified.
- **Android secrets:** Android cross-builds use environment-variable secret
  references only; there is no OS keychain backend. This is a compile-time
  design check, not an on-device test.
- **macOS and Windows:** not run in this session. The Linux desktop job does
  not verify those platforms.
- **Live models and external services:** no real model, OAuth provider, MCP
  OAuth server, Composio account, or phone device was available. Scripted
  tests and mock servers are the limit of this verification.
- **Performance measurements:** the original HANDOFF measurements were not
  rerun; no new latency, memory, token-savings, or eval-corpus claim is made.
