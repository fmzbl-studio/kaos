"""Collect Cargo license evidence for review. Requires Python 3.11+."""

import csv
import json
import re
import subprocess
import tomllib
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED

ROOT = Path(__file__).resolve().parents[1]
NOTICE = re.compile(r"^(licen[cs]e|copying|notice|copyright|unlicense|authors)|"
                    r"[-_]licen[cs]e[.]|^(ofl|ufl|Hack-Regular)[.]txt$", re.I)


def main():
    data = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--all-features", "--format-version", "1"],
        cwd=ROOT,
    ))
    locked = tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]
    key = lambda p: (p["name"], p["version"], p.get("source"))
    packages = {key(p): p for p in data["packages"] if p["source"]}
    if packages.keys() != {key(p) for p in locked if p.get("source")}:
        raise SystemExit("Cargo metadata and lockfile dependency sets differ")
    out = ROOT / "artifacts/licensing"
    out.mkdir(parents=True, exist_ok=True)
    missing = 0
    with (out / "inventory.csv").open("w", newline="") as stream, ZipFile(
        out / "evidence.zip", "w", ZIP_DEFLATED, strict_timestamps=False
    ) as archive:
        rows = csv.writer(stream)
        rows.writerow(["crate", "version", "declared license", "repository", "notice candidates"])
        for (name, version, _), p in sorted(packages.items()):
            root = Path(p["manifest_path"]).parent
            files = sorted(f for f in root.rglob("*") if NOTICE.search(f.name)
                           and f.is_file() and f.resolve().is_relative_to(root))
            if not files or not p["license"]:
                missing += 1
            rows.writerow([name, version, p["license"], p["repository"],
                           " | ".join(str(f.relative_to(root)) for f in files)])
            for f in files + [root / "Cargo.toml"]:
                archive.write(f, f"{name}-{version}/{f.relative_to(root)}")
    print(f"{len(packages)} dependencies, {missing} missing declaration or notice candidate")


if __name__ == "__main__":
    main()
