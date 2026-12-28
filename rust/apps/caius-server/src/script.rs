//! The small scripts that fetch and start Caius Link on a visitor's computer.

/// `None` for an unknown system or a code that is not one of ours.
pub fn write(os: &str, origin: &str, code: &str) -> Option<String> {
    let plain = |s: &str, more: &str| {
        !s.is_empty() && s.len() <= 200 && s.bytes().all(|b| b.is_ascii_alphanumeric() || more.as_bytes().contains(&b))
    };
    if !plain(code, "-") || !plain(origin, ":/.-") {
        return None;
    }
    let fill = |s: &str| Some(s.replace("@ORIGIN@", origin).replace("@CODE@", code));
    match os {
        "unix" => fill(UNIX),
        // Both files do the same: one is opened with a double click, one is pasted.
        "windows" => fill(WINDOWS).map(|s| s.replace('\n', "\r\n")),
        "powershell" => fill(POWERSHELL),
        _ => None,
    }
}

const UNIX: &str = r#"#!/bin/sh
# Caius Link: a small helper that sets up OmniRoute and lets this browser page use it.
# It listens on this device only and answers only @ORIGIN@.
set -e
os=$(uname -s) arch=$(uname -m)
case "$arch" in x86_64|amd64) arch=x86_64 ;; arm64|aarch64) arch=aarch64 ;; *) echo "Caius Link does not support $arch yet."; exit 1 ;; esac
case "$os" in Darwin) os=macos ;; Linux|Android) os=linux ;; *) echo "Caius Link does not support $os yet."; exit 1 ;; esac
dir="$HOME/.caius/link"; mkdir -p "$dir"; chmod 700 "$HOME/.caius" "$dir"
echo "Downloading Caius Link for $os ($arch)..."
curl -fsSL "@ORIGIN@/caius/link/caius-link-$os-$arch" -o "$dir/caius-link.new"
chmod 755 "$dir/caius-link.new"; mv -f "$dir/caius-link.new" "$dir/caius-link"
"$dir/caius-link" --origin "@ORIGIN@" --code "@CODE@" --background
echo "Done. Go back to Caius in your browser: it shows what happens next."
"#;

const WINDOWS: &str = r#"@echo off
rem Caius Link: a small helper that sets up OmniRoute and lets your browser page use it.
rem It listens on this computer only and answers only @ORIGIN@.
title Caius setup
echo Setting up Caius Link...
powershell -NoProfile -ExecutionPolicy Bypass -Command "irm '@ORIGIN@/setup/powershell?code=@CODE@' | iex"
if errorlevel 1 ( echo Something went wrong. You can close this window and try again. & pause & exit /b 1 )
echo Done. Go back to Caius in your browser: it shows what happens next.
timeout /t 6 >nul
"#;

const POWERSHELL: &str = r#"$ErrorActionPreference = 'Stop'
$dir = Join-Path $env:LOCALAPPDATA 'Caius\link'
New-Item -ItemType Directory -Force $dir | Out-Null
$exe = Join-Path $dir 'caius-link.exe'
Get-Process caius-link -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 300
Write-Host 'Downloading Caius Link...'
Invoke-WebRequest -UseBasicParsing '@ORIGIN@/caius/link/caius-link-windows-x86_64.exe' -OutFile $exe
Start-Process $exe -ArgumentList '--origin','@ORIGIN@','--code','@CODE@' -WindowStyle Hidden
Write-Host 'Done. Go back to Caius in your browser.'
"#;

#[cfg(test)]
mod tests {
    use super::write;

    #[test]
    fn scripts_take_only_harmless_words() {
        let s = write("unix", "https://caius.example:8443", "ab12-cd34").unwrap();
        assert!(s.contains("--code \"ab12-cd34\"") && !s.contains('@'));
        for bad in ["$(rm)", "a;b", "a b", "", "a\"b"] {
            assert!(write("unix", "https://a.b", bad).is_none(), "{bad}");
        }
        assert!(write("unix", "https://a.b/$(x)", "a").is_none());
        assert!(write("windows", "https://a.b", "a").unwrap().contains("\r\n"));
        assert!(write("beos", "https://a.b", "a").is_none());
    }
}
