#!/usr/bin/env python3
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from mdpaper import markdown  # noqa: E402

root = Path(__file__).resolve().parents[1]
paper = root / "paper"

text = (paper / "category-paper.md").read_text()
body = markdown(text)
document = f'''<!doctype html><html lang="en"><head><meta charset="utf-8">
<title>Categorical Types and Cost Contracts in Rebis</title>
<link rel="stylesheet" href="category-paper.css"></head><body><article>{body}</article></body></html>'''
output = Path(sys.argv[1]) if len(sys.argv) > 1 else paper / "category-paper.html"
output.write_text(document)
print(output)
