#!/usr/bin/env bash
set -euo pipefail

presentation_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
input="$presentation_dir/presentation.html"
output="${1:-$presentation_dir/rebis-philosophy.pdf}"

browser="${CHROMIUM:-}"
if [[ -z "$browser" ]]; then
  browser="$(find "$HOME/.kaos/browser" -type f \( -name chromium -o -name chrome -o -name chrome-headless-shell \) -perm -111 2>/dev/null | head -1 || true)"
fi
if [[ -z "$browser" ]]; then
  browser="$(command -v chromium 2>/dev/null || true)"
fi
if [[ -z "$browser" ]]; then
  echo "rebis presentation: Chromium not found; set CHROMIUM=/path/to/chromium" >&2
  exit 1
fi

mkdir -p "$(dirname "$output")"
"$browser" --headless --disable-gpu --no-sandbox --allow-file-access-from-files \
  --print-to-pdf-no-header --print-to-pdf="$output" "file://$input"

if [[ ! -s "$output" ]]; then
  echo "rebis presentation: renderer created no PDF" >&2
  exit 1
fi
echo "rebis presentation: wrote $output"
