#!/usr/bin/env bash
# Compare a folder with the list of files every release must have.
set -euo pipefail
folder=$(cd "$1" && pwd)   # resolve before moving into packaging/, or a relative path breaks
cd "$(dirname "$0")"
if diff <(sort assets.txt) <(cd "$folder" && find . -maxdepth 1 -type f -size +0 -printf '%f\n' | sort); then
  echo "All $(wc -l < assets.txt) files are there."
else
  echo "Lines with < are missing or empty, lines with > are not on the list." >&2
  exit 1
fi
