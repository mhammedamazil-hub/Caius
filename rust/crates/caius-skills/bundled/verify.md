---
name: verify
description: Proves a change works. Use before saying any coding task is finished.
---

1. Find how this project builds and tests (look for Cargo.toml, package.json, Makefile, CI files).
2. Run the narrowest relevant test, then the full suite if it is cheap.
3. For UI changes, take a screenshot if a tool for it exists; otherwise say it was not checked visually.
4. Report the command, exit code and result. Name anything you did not verify.
5. Never delete, skip or loosen a test to make it pass.
