#!/usr/bin/env python3
"""Tokenize the real-Multiverse Rebis compression benchmark output offline."""
import json
import sys
from pathlib import Path

import tiktoken

enc = tiktoken.get_encoding("o200k_base")
rows = []
for line in Path(sys.argv[1]).read_text().splitlines():
    if line.startswith("REAL "):
        rows.append(json.loads(line[5:]))
if not rows:
    raise SystemExit("no REAL benchmark lines")
row = rows[-1]
before = len(enc.encode_ordinary(row["original"]))
after = len(enc.encode_ordinary(row["rendered"]))
print(json.dumps({
    "files": row["files"],
    "receipt": row.get("receipt", ""),
    "original_bytes": len(row["original"]),
    "rendered_bytes": len(row["rendered"]),
    "original_tokens": before,
    "rendered_tokens": after,
    "saved_pct": round(100 * (1 - after / before), 2) if before else 0,
}, indent=2))
