# Third-party code

## Copied code

No source was copied from any project listed in section 3 of the spec, and none of those repositories were opened during this build. Their licenses were therefore not checked. Check them before reusing anything (REF-01).

`Twigpine/openclaude` and its mirrors were not opened (section 3.3).

The interface also contains:

- Icon paths from Lucide (https://lucide.dev), ISC licence, in `apps/caius-ui/src/icons.rs`. Some come from Feather, MIT licence.
- The Google Sans and Source Serif 4 fonts, SIL Open Font License 1.1, in `apps/caius-ui/fonts` with their licence texts.
- The hand on the empty Projects page is Lucide's `hand-grab`, ISC licence.

## Libraries

Rust crates are listed with exact versions in `Cargo.lock`. `deny.toml` holds the allowed licenses. `cargo deny check` runs in CI.

The desktop app links to the system's web view (WebKitGTK on Linux, WebView2 on Windows, WKWebView on macOS).

The speech engine in `public/caius/voice` is Transformers.js 4.3.2 (Apache-2.0) with ONNX Runtime Web (MIT). It downloads OpenAI's Whisper models (`onnx-community/whisper-tiny` or `whisper-base`) from Hugging Face. `scripts/vendor-voice.mjs` updates it.

The Android app reads QR codes with ZXing Android Embedded (Apache-2.0).

## Formats and protocols

- Exa's hosted MCP server, for web search without a key: https://exa.ai/docs/get-started/exa-mcp
- Composio REST API v3.1: https://docs.composio.dev/reference

- Agent Skills format: https://agentskills.io/specification
- Model Context Protocol, through the official Rust SDK `rmcp`

## Bundled skills

The seven skills in `crates/caius-skills/bundled` were written for Caius.
- Composio Connect (MCP) and the public list of its apps: https://docs.composio.dev/docs/composio-connect, https://docs.composio.dev/data/toolkits.json
- OmniRoute (MIT), installed on request from npm: https://github.com/cheaper-inference/OmniRoute
- Encryption: RustCrypto `aes-gcm`, `hkdf`, `sha2` (MIT or Apache-2.0)

