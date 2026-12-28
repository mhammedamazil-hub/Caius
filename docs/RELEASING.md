# Making a release

`.github/workflows/release.yml` builds the 58 files in `packaging/assets.txt` and fails if one is missing.

**Try it first.** Actions → Release → Run workflow. It builds everything, signs with keys made for that run, and publishes nothing. Download the result under *Artifacts → release*. It also pushes test container images to `ghcr.io`.

**Real releases need these secrets** (Settings → Secrets and variables → Actions):

| Secret | What it is |
|---|---|
| `RELEASE_GPG_KEY` | `gpg --armor --export-secret-keys <id>` of a signing key without a passphrase |
| `ANDROID_KEYSTORE_BASE64` | `base64 -w0 caius.jks` |
| `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` | for that keystore; add `ANDROID_KEY_PASSWORD` if the key has its own |
| `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | optional; without them macOS warns before opening the app |

Make the Android key once and keep a copy. Phones only accept updates signed with the same key:

```bash
keytool -genkeypair -keystore caius.jks -alias caius -keyalg RSA -keysize 4096 -validity 10000
```

Then set `version` in `rust/Cargo.toml` and `rust/apps/caius-app/tauri.conf.json`, commit, and push a tag:

```bash
git tag v0.1.0 && git push origin v0.1.0
```

Windows files are not signed, so SmartScreen may warn.

**Check a download:** `gpg --import release-signing-key.asc && gpg --verify SHA256SUMS.txt.asc && sha256sum -c SHA256SUMS.txt --ignore-missing`
