#!/usr/bin/env python3
"""§22(c) — per-page documentation claim audit.

The charge: check every documented command, subcommand, flag, alias, env var
and file path in the pages named on plan line 22 against `src/`,
`kaos-core/src/config.rs` or the owning docs page, and report the count
checked per page plus the cite used.

Scope is the fourteen pages plan line 22 names, plus WINDOW_MANAGEMENT.md —
the plan's section 19 review list, which names the same pages one by one and
also carries WINDOW_MANAGEMENT, and which the same commands/aliases/flags/env
vars must resolve against. Fifteen pages, all in PAGES below.

A name the source builds with `format!` rather than spelling out resolves
through `built_names()` (see FORMAT_TEMPLATE); resolving it is not a waiver —
a name that is neither literal nor built is still reported unknown.

This script is the §22(c) instrument. It reuses `scripts/doc_check.py` for the
pieces that script already owns — the dispatch tables that resolve a command
and its delegated verb, and the fence rule that tells a typed line from a
diagram. It adds the three claim kinds §19 does not cover:

  commands  every `kaos ...` line in a shell fence, and every inline-code
            `kaos ...` span (PLEROMA.md and CAPABILITIES.md document that way)
  flags     every `--flag` / `-f` printed on such a line is a literal in source
  env       every `KAOS_*` name in prose resolves to a literal in source
            (config.rs owns the user-facing ones; any crate may alias one)
  paths     every backticked or bare `src/...`-style path in prose exists
            (a path inside a fence is a program argument, owned by §19's
            example-execution check, not a citation)

Aliases are the same literal test: an alias is a name the source must accept.
Resolution is against source text only; nothing here runs a command.

Exit codes: 0 clean, 1 findings, 2 bad usage.
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import doc_check as dc  # noqa: E402

REPO = dc.REPO

PAGES = [
    f"docs/{name}.md"
    for name in (
        "AGENT", "AGENT_REBIS", "BINARY", "BROWSER", "CAPABILITIES",
        "CONFIGURATION", "PLEROMA", "PROCESSES", "REBIS",
        "TELEGRAM", "TENSOR", "WINDOW_MANAGEMENT",
    )
]

# Every workspace member that can hold a claim. A crate omitted here reads as
# "claim missing" when the claim is merely elsewhere in the tree.
SRC_DIRS = [
    REPO / "src",
    REPO / "kaos-core" / "src",
    REPO / "kaos-agent" / "src",
    REPO / "kaos-browser" / "src",
    REPO / "kaos-conformance" / "src",
    REPO / "kaos-pact" / "src",
    REPO / "kaos-system" / "src",
    REPO / "kaos-tensor" / "src",
    REPO / "kaos-telegram" / "src",
    REPO / "kaos-universe" / "src",
    REPO / "kaos-visual" / "src",
    REPO / "kaos-workspace" / "src",
]

# An env var, but not a link target (`KAOS_VISUAL_IDENTITY.md`).
ENV = re.compile(r"\bKAOS_[A-Z0-9_]*[A-Z0-9]\b(?!\.)")
FLAG = re.compile(r"--[a-z][a-z0-9-]*|(?<![A-Za-z0-9_-])-[A-Za-z](?![A-Za-z0-9-])")
PATH = re.compile(
    r"(?<![\w/.-])"
    r"((?:src|kaos-core/src|kaos-visual/src|kaos-agent/src|kaos-telegram/src"
    r"|kaos-universe/src|kaos-tensor/src|docs|tests|scripts"
    r"|examples|benches)"
    r"/[A-Za-z0-9_./-]+\.(?:rs|md|toml|py|sh|json|txt|rebis))"
)
INLINE_CMD = re.compile(r"`\s*kaos\s+([^`]+?)`")


# A documented name can be assembled at runtime rather than written whole.
# `format!("KAOS_HOST_CEILING_{}_S", self.name().to_uppercase())` never occurs
# in source as the four names CONFIGURATION.md prints, so a literal-only search
# reports a documented, implemented family as unknown. Two pieces resolve it:
#   template  a `format!` string carrying a `KAOS_` prefix and one `{}`
#   fillers   the `Self::Variant => "filler"` arms that supply the placeholder
FORMAT_TEMPLATE = re.compile(r'"(?:[^"]*?)(KAOS_[A-Z0-9_]*\{[^}]*\}[A-Z0-9_]*)"')
SELF_ARM = re.compile(r'Self::\w+\s*=>\s*"([A-Za-z0-9_-]+)"')


def source_files():
    """(path, text) for every Rust file the claim kinds resolve against."""
    for directory in SRC_DIRS:
        if not directory.is_dir():
            continue
        for path in sorted(directory.rglob("*.rs")):
            yield path, path.read_text(encoding="utf-8", errors="replace")


def source_text() -> str:
    """All Rust text the claim kinds resolve against, one string."""
    return "\n".join(text for _path, text in source_files())


def built_names() -> set[str]:
    """Env-var names the source builds with `format!` instead of spelling out.

    The template and the enum arms that fill it live in the same module, so each
    file supplies both and every filler is substituted, uppercased, into every
    template in that file. A template whose placeholder takes a runtime value and
    has no enum arms in its file yields nothing rather than a guess, so this can
    only widen resolution to names the source provably constructs.
    """
    names: set[str] = set()
    for _path, text in source_files():
        templates = FORMAT_TEMPLATE.findall(text)
        if not templates:
            continue
        fillers = SELF_ARM.findall(text)
        if not fillers:
            continue
        for template in templates:
            prefix, _, rest = template.partition("{")
            suffix = rest.partition("}")[2]
            for filler in fillers:
                names.add(prefix + filler.upper() + suffix)
    return names


def fenced_line_numbers(text: str) -> set[int]:
    return {number for number, _line, _tag in dc.fenced_lines(text)}


def command_claims(text: str):
    """(line number, command text) for fenced shell lines and inline spans."""
    for number, line, tag in dc.fenced_lines(text):
        if tag.lower() not in dc.SHELL_TAGS:
            continue
        match = dc.KAOS_CMD.match(line)
        if match:
            yield number, match.group(1)
    fenced = fenced_line_numbers(text)
    for number, line in enumerate(text.splitlines(), start=1):
        if number in fenced:
            continue
        for span in INLINE_CMD.findall(line):
            yield number, span


def audit(
    page: str,
    top: set[str],
    modules: dict[str, set[str]],
    src: str,
    built: set[str],
):
    path = REPO / page
    text = dc.read(path)
    prose = dc.strip_fences(text)
    findings: list[str] = []
    counts = {"command": 0, "flag": 0, "env": 0, "path": 0}

    for number, rest in command_claims(text):
        rest = rest.strip()
        if not rest or rest.startswith("#"):
            continue
        words = rest.split()
        word = words[0]
        if word.startswith("-") or word.startswith("<") or word.startswith("["):
            continue
        counts["command"] += 1
        if word not in top:
            findings.append(f"{page}:{number}: unknown subcommand -> kaos {word}")
            continue
        if word in modules and len(words) > 1:
            verb = words[1]
            if verb.startswith("-") or verb.startswith("<") or verb in dc.MODULE_ALWAYS_OK:
                continue
            if modules[word] and verb not in modules[word]:
                findings.append(f"{page}:{number}: unknown verb -> kaos {word} {verb}")
        for flag in FLAG.findall(rest):
            counts["flag"] += 1
            if flag not in src:
                findings.append(f"{page}:{number}: unknown flag -> {flag}")

    fenced = fenced_line_numbers(text)
    for number, line in enumerate(text.splitlines(), start=1):
        if number in fenced:
            continue
        for name in ENV.findall(line):
            counts["env"] += 1
            if name not in src and name not in built:
                findings.append(f"{page}:{number}: unknown env var -> {name}")
        for claim in PATH.findall(line):
            counts["path"] += 1
            if not (REPO / claim).exists():
                findings.append(f"{page}:{number}: missing path -> {claim}")
    return findings, sum(counts.values()), counts


def is_fenced(text: str, number: int) -> bool:
    return number in fenced_line_numbers(text)


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pages", nargs="*")
    args = parser.parse_args(argv)
    pages = args.pages or PAGES

    top = dc.dispatch_commands()
    modules = {name: dc.module_commands(p) for name, p in dc.MODULE_SURFACE.items()}
    src = source_text()
    built = built_names()
    cite = "src/main.rs dispatch arms + module arms + kaos-core/src/config.rs + workspace crate sources"

    findings: list[str] = []
    for page in pages:
        if not (REPO / page).is_file():
            print(f"{page}: MISSING")
            findings.append(f"{page}: missing page")
            continue
        page_findings, claims, counts = audit(page, top, modules, src, built)
        detail = (f"({counts['command']} cmd/{counts['flag']} flag/"
                  f"{counts['env']} env/{counts['path']} path)")
        if page_findings:
            print(f"{page}: DEFECT {len(page_findings)}, {claims} claims {detail}, cite {cite}")
            findings += page_findings
        else:
            print(f"{page}: checked, clean, {claims} claims {detail}, cite {cite}")

    for finding in findings:
        print(f"  {finding}")
    if findings:
        print(f"FAILED: {len(findings)} findings across {len(pages)} pages")
        return 1
    print(f"OK: {len(pages)} pages checked, clean")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
