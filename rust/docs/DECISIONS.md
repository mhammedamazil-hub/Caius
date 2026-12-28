# Decisions

Format: what was chosen, what was rejected, and why. All dated 2026-12-26 and active unless noted.

## Spec conflicts and how they were settled

| Spec | Problem | Choice |
|---|---|---|
| 10.3 | Puts memories and the date *before* the conversation. Any change there would break the cache for the whole conversation. | Volatile context is stored inside each user message. The prefix stays byte-stable, and a test checks it. |
| 13.2 | Step 4 says risky actions ask "unless a user allow rule matches exactly"; POL-03 says they always ask. | An allow rule for a risky action counts only when it has no wildcards and equals the whole command. |
| 13.1 | `full` in a config file would skip the typed confirmation (POL-02). | `full` in a file is read as `auto`, with a warning. |
| 23.5 | Press-and-hold does not work in a terminal, which cannot see a held key reliably. | The desktop app uses press-and-hold. The terminal asks for the typed word `yes`. |
| 4.3 | No place for config, paths and keychain code; `caius-types` may do no I/O. | Extra crates: `caius-config`, `caius-client` (shared by terminal and desktop) and `apps/xtask`. |
| 7.2 | The schema has no place for the event log, folder trust, artifacts, project files or skill approvals. | Migration 1 follows the spec's schema. Migration 2 adds the rest. |
| 26.1 | `caius` opens "in the current folder", while the config default mode is `chat`. | The terminal starts in code mode, or in chat mode in the home folder or with `--chat`. `general.default_mode` is read but not used yet. |
| 5 | Lists `tauri` 2, while 3.0 is in alpha. | Tauri 2, the stable line. |

## Architecture

- **Sandbox through a helper process.** `caius __sandbox` confines itself with Landlock, then runs the shell. Rejected: `pre_exec`, which needs `unsafe`. Result: no `unsafe` in any Caius crate. If confinement fails, the command does not run.
- **No seccomp yet.** Landlock covers file writes. Network blocking needs Linux 6.7 or newer.
- **Events are stored and numbered.** A client resumes from the last number it saw. Rejected: in-memory replay, which loses events on restart.
- **WebSocket with token, Host and Origin checks.** Rejected: a Unix socket plus a Windows pipe, which means two code paths for the same protection.
- **Unlisted requests need the `admin` right**, so a new message type is closed to remote devices until someone decides otherwise.
- **The desktop interface talks only through one typed command.** It cannot reach files or the network itself.
- **wasm-bindgen as a library in `xtask`.** Its version then always matches `Cargo.lock`. Rejected: Trunk, one more tool to install.

## Safety

- **Own shell lexer.** It is small and cautious: anything it does not fully understand is "unclear" and asks. Rejected: a full shell parser, because understanding more syntax would also mean trusting more of it.
- **Unknown programs ask**, even at `auto`.
- **MCP tools count as outbound**, because their reach is unknown. "Allow for this session" covers one MCP tool, or one web domain, or one exact command.
- **Memory needs the user's own words.** The model must quote them; the engine checks the quote against the user's messages. Without a match the user is asked. This blocks a web page from planting a memory, without trusting the model.
- **Plans are enforced by the engine.** Writing a second file, or a file the approved plan does not name, is refused until a plan is approved.
- **Evidence is built from tool results** and goes stale when a file changes later.
- **Tokens in tool output are hidden from the model; `password = ...` lines are not**, because in source code those are mostly variable names and hiding them would break edits.
- **Remote devices may only open folders already used on the computer.**

## Storage

- Chosen: SQLite with FTS5. Rejected: Postgres (needs a server; offline use matters).
- `VACUUM` must never run on the live database, because the search tables use implicit row numbers.
- Git checkpoints use a private index and `refs/caius/checkpoints/<id>`. Ignored files are not in them.

## Dependencies added beyond section 5

| Crate | Why |
|---|---|
| `landlock`, `nix` | Sandbox, and stopping a whole process tree |
| `croner` | Maintained cron parser |
| `jiff` | Dates and time zones. `chrono` was used first and dropped: RUSTSEC-2026-0543 marks it unmaintained |
| `serde_yaml_ng` | Maintained YAML crate for skill headers |
| `toml_edit` | Changes the user's config without losing comments |
| `jsonschema` | Checks tool arguments |
| `html2text` | Web pages as readable text |
| `qrcode` | Pairing code in the terminal and desktop app |
| `directories` | Platform folders |
| `tokio-tungstenite` | WebSocket client |
| `unicode-width` | Correct wrapping of wide characters |
| `regex`, `url`, `uuid`, `base64`, `tokio-util`, `async-trait` | Small, standard helpers |
| `wasm-bindgen`, `web-sys`, `js-sys`, `gloo-timers` | Needed by the Leptos interface |

No tokenizer crate: counts come from the provider, and estimates use bytes / 4 and are labelled as estimates.

## Web version (2026-12-27)

- **Composio through its MCP server, not its REST API.** Only the MCP server lets a person sign in with their own account and no developer key. Rejected: a key of ours, or asking people to paste one.
- **Plans only through the makers' programs.** Anthropic does not allow other apps to offer its login or to hold its tokens, and OpenAI does not allow Codex sign-in on hosted sites. Caius Link starts the unmodified programs, which keep the sign-in to themselves. Rejected: copying their OAuth clients.
- **The key of the vault comes from the cookie.** A stolen database opens nothing. The price: clearing cookies means connecting again.
- **Artifacts travel in tags inside the answer.** This works with every model, also those without tools.
- **Caius Link passes OmniRoute's pages on.** OmniRoute forbids frames. The helper allows exactly one site, the one it was set up for, and binds OmniRoute to this device, which it does not do by itself.

