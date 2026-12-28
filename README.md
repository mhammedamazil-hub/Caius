# Caius

One assistant for chat and code that runs on your own computer, with a phone app to control it.

| Folder | What it holds |
|---|---|
| [`rust/`](rust/README.md) | The assistant: daemon, terminal app, desktop app and the interface (Rust, WebAssembly) |
| [`android/`](android/README.md) | The phone app |
| `src/`, `public/` | The web version: the same interface as WebAssembly, and a server written in Rust that Next.js hosts |
| `packaging/`, `.github/` | Releases, see [`docs/RELEASING.md`](docs/RELEASING.md) |
| `tests/` | A mock of Composio and of a model, and the browser test |
