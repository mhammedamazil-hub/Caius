#!/usr/bin/env bash
# Downloads the interface fonts (Google Sans and Source Serif 4, SIL Open Font License) into
# rust/apps/caius-ui/fonts, unless they are already there. The repository keeps their licences,
# not the font files, so every build that packs the interface runs this first.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIR="$ROOT/rust/apps/caius-ui/fonts"
mkdir -p "$DIR"
ua="Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36"

for pair in "google-sans:Google+Sans:wght@400..700" "source-serif:Source+Serif+4:opsz,wght@8..60,400..600"; do
  name="${pair%%:*}"
  family="${pair#*:}"
  if [ -s "$DIR/$name.woff2" ]; then
    continue
  fi
  echo "Downloading the $name font..."
  css="$(curl -fsSL -A "$ua" "https://fonts.googleapis.com/css2?family=$family&display=swap")"
  url="$(printf '%s\n' "$css" | awk '/\/\* latin \*\//{on=1} on && /url\(https:/{print; exit}' | sed -E 's/.*url\((https:[^)]+)\).*/\1/')"
  if [ -z "$url" ]; then
    echo "Could not find the $name font in the stylesheet." >&2
    exit 1
  fi
  curl -fsSL "$url" -o "$DIR/$name.woff2"
done
