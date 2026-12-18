#!/usr/bin/env python3
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from mdpaper import markdown  # noqa: E402

root = Path(__file__).resolve().parents[1]
paper = root / "paper"
parts = [
    paper / "systems-paper.md",
    root / "docs" / "SPEC.md",
    root / "docs" / "HOSTS.md",
    root / "docs" / "STD.md",
    root / "docs" / "STD_API.md",
    root / "docs" / "AGENT_GUIDE.md",
    root / "docs" / "STD_CONTEXT.md",
]

sections=[]
for i,p in enumerate(parts):
    text=p.read_text()
    if i:
        label={1:'Appendix A · Normative language specification',2:'Appendix B · Host contract',3:'Appendix C · Standard-library architecture',4:'Appendix D · Standard-library API',5:'Appendix E · Authoring large programs',6:'Appendix F · Context applications'}[i]
        sections.append(f'<div class="appendix-label">{label}</div>')
    sections.append(markdown(text))

body='\n'.join(sections)
document=f'''<!doctype html><html lang="en"><head><meta charset="utf-8">
<title>Rebis: Semantics, Expansion, and Large Agent Systems</title>
<link rel="stylesheet" href="systems-paper.css"></head><body><article>{body}</article></body></html>'''
output=Path(sys.argv[1]) if len(sys.argv)>1 else paper/'systems-paper.html'
output.write_text(document)
print(output)
