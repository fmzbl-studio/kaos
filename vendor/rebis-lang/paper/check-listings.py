#!/usr/bin/env python3
"""Extract every Rebis listing in either paper and parse it with the CLI."""
from pathlib import Path
import json, re, subprocess, tempfile

root = Path(__file__).resolve().parents[1]
papers = ["systems-paper.md", "examples-paper.md", "category-paper.md"]
programs = []
for name in papers:
    found = re.findall(r"```rebis\n(.*?)\n```", (root / "paper" / name).read_text(), flags=re.S)
    if not found:
        raise SystemExit(f"{name} contains no Rebis listings")
    programs += [(name, program) for program in found]
for relative in ["docs/STD_CONTEXT.md"]:
    found = re.findall(r"```rebis\n(.*?)\n```", (root / relative).read_text(), flags=re.S)
    programs += [(relative, program) for program in found]
subprocess.run(["cargo", "build", "--quiet", "-p", "rebis-lang", "--bin", "rebis"], cwd=root, check=True)
metadata = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--no-deps", "--format-version", "1"], cwd=root))
binary = Path(metadata["target_directory"]) / "debug" / "rebis"
with tempfile.TemporaryDirectory(prefix="rebis-paper-") as tmp:
    for index, (name, program) in enumerate(programs, 1):
        path = Path(tmp) / f"listing-{index:02}.rebis"
        path.write_text(program)
        result = subprocess.run([binary, "check", path], cwd=root,
                                stdout=subprocess.DEVNULL)
        if result.returncode:
            raise SystemExit(f"{name}: listing {index} does not parse")
for name in [*papers, "docs/STD_CONTEXT.md"]:
    count = sum(1 for source, _ in programs if source == name)
    print(f"{name}: {count} Rebis listings parse")
