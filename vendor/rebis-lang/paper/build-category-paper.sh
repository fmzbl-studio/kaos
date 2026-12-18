#!/usr/bin/env bash
set -euo pipefail
paper_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
output="${1:-$paper_dir/category-paper.pdf}"
python3 "$paper_dir/check-listings.py"
python3 "$paper_dir/build-category-paper.py" "$paper_dir/category-paper.html" >/dev/null
browser="${CHROMIUM:-$(find "$HOME/.kaos/browser" -type f \( -name chromium -o -name chrome -o -name chrome-headless-shell \) -perm -111 2>/dev/null | head -1 || true)}"
if [[ -z "$browser" ]]; then echo "category paper: set CHROMIUM=/path/to/chromium" >&2; exit 1; fi
"$browser" --headless --disable-gpu --no-sandbox --allow-file-access-from-files \
  --no-pdf-header-footer --print-to-pdf="$output" "file://$paper_dir/category-paper.html"
test -s "$output"
echo "category paper: wrote $output"
