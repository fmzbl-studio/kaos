#!/usr/bin/env python3
"""§19 documentation checks: relative links, anchors, documented commands.

Section 19 of the plan (docs/MULTIVERSE.md) asks CI to check relative
links, anchors, example execution, documented commands and text overflow.
Example execution lives in the test suite (`tests/doc_examples.rs` runs every
```rebis fence). This script owns the other three that bind to this repository:

  links     every relative link target exists on disk
  anchors   every `#fragment` names a heading in its own page
  commands  every `kaos ...` line inside a fence names a real subcommand,
            and each documented subcommand exists in the source dispatch

Commands are resolved against the binary's own dispatch table (src/main.rs and
the modules it delegates to), not against `--help`, which prints an abbreviated
list. Nothing here runs a `kaos` subcommand: the check reads source text, so it
cannot mutate a machine that merely builds the docs.

Historical fixtures and compatibility code are exempted by name, deliberately,
as §19 requires -- see EXEMPT_* below. An exemption must say why, and a renamed
directory must fail loudly rather than silently skip.

Exit codes: 0 clean, 1 findings, 2 bad usage.
"""

from __future__ import annotations

import argparse
import os
import re
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent

# Documentation the check owns. Missing entries are findings, not silent skips.
DOC_PAGES = ["README.md"] + [f"docs/{p.name}" for p in sorted((REPO / "docs").glob("*.md"))]

# §19: "Exempt historical fixtures and compatibility code deliberately."
# A path prefix here is skipped by every check, and listed in the output.
EXEMPT_PREFIXES = {
    "docs/MULTIVERSE.md": "user-facing page; its reconciliation tail cites source line numbers and identities that drift when the tree is republished",
    "vendor/": "vendored upstream checkout, not our prose",
}

EXEMPT_URLS = {}

FENCE = re.compile(r"^```")
INLINE_LINK = re.compile(r"!?\[[^\]]*\]\(([^)\s]+)(?:\s+\"[^\"]*\")?\)")
REF_LINK = re.compile(r"^\[[^\]]+\]:\s*(\S+)")
KAOS_CMD = re.compile(r"^\s*(?:\$\s+)?kaos\s+(.*)$")
# A shell comment runs to end of line. Requiring whitespace before the marker
# keeps a literal `#` inside an argument (`kaos pleroma cast "#x"`) intact.
COMMENT = re.compile(r"(?:^|\s)#.*$")
HEADING = re.compile(r"^(#{1,6})\s+(.*?)\s*$")

# Shell fences only. A results table (`kaos  (gated)  5/5`) or a diagram
# (`kaos CLI`) also starts a line with "kaos" but names no command; those live
# in ```text and untagged fences, so a tag is what distinguishes the two. This
# is also §19's "documented commands" in the sense that binds: the lines a
# reader is asked to type.
SHELL_TAGS = {"sh", "bash", "console", "shell", "zsh", "terminal"}

# An arm binds a name to behaviour, either bare in a `match`:
#       "a" | "b" => ...
# or wrapped when matching an Option:
#       Some("a" | "b") => ...
# Both are anchored at arm indentation (<= 12 spaces). A nested match holds
# flag lists (`"run" => &["set", "dry"]`) at 16+ spaces; those are options,
# not verbs, and must not be read as commands.
ARM_INDENT = r"^ {0,12}"
DISPATCH_ARM = re.compile(
    ARM_INDENT + r'((?:"[a-z0-9_-]+"\s*\|\s*)*"[a-z0-9_-]+")\s*(?:=>|\{)'
)
OPTION_ARM = re.compile(
    ARM_INDENT + r'Some\(\s*((?:"[a-z0-9_-]+"\s*\|\s*)*"[a-z0-9_-]+")\s*\)\s*=>'
)
# Commands dispatched before the table, which owns a native event loop:
#   if first == "plane" { ... }
EARLY_GUARD = re.compile(
    r'nth\(1\)\.as_deref\(\)\s*==\s*Some\((?:std::ffi::OsStr::new\()?"([a-z0-9_-]+)"|'
    r'first\s*==\s*"([a-z0-9_-]+)"|'
    r'is_some_and\(\|a\|\s*a\s*==\s*"([a-z0-9_-]+)"|'
    r'verb\s*==\s*"([a-z0-9_-]+)"'
)
# `matches!(..., Some("a" | "b"))` — the arms span lines, so scan the call.
MATCHES_GUARD = re.compile(r'matches!\((?:[^()]|\([^()]*\))*?Some\(\s*((?:"[^"]+"\s*\|?\s*)+)\)')
# `matches!(first.as_str(), "a" | "b")` — a bare early guard, no `Option`
# wrapper, used by commands dispatched before the table.
BARE_MATCHES_GUARD = re.compile(
    r'matches!\(\s*(?:first|verb)(?:\.[A-Za-z_]+\(\))?\s*,\s*'
    r'((?:"[a-z0-9_-]+"\s*\|\s*)*"[a-z0-9_-]+")\s*\)'
)

# Pages whose documented subcommands are validated against a module's own arms.
MODULE_SURFACE = {
    "system": REPO / "src" / "system_cmd.rs",
    "processes": REPO / "src" / "processes_cmd.rs",
    "rebuild": REPO / "src" / "rebuild_cmd.rs",
    "telegram": REPO / "kaos-telegram" / "src" / "lib.rs",
}
# A module may accept these anywhere without declaring an arm (flags, help).
MODULE_ALWAYS_OK = {"--help", "-h"}


def read(path: Path) -> str:
    return path.read_text(encoding="utf-8", errors="replace")


def slug(text: str) -> str:
    """GitHub-style anchor for a heading."""
    text = re.sub(r"`", "", text)
    text = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", text)
    text = text.strip().lower()
    text = re.sub(r"[^\w\s-]", "", text)
    return re.sub(r"\s+", "-", text)


def headings(text: str) -> set[str]:
    out: set[str] = set()
    for line in text.splitlines():
        match = HEADING.match(line)
        if match:
            out.add(slug(match.group(2)))
    return out


def strip_fences(text: str) -> str:
    """Prose only: a link inside a fence is a program, not a citation."""
    out, fenced = [], False
    for line in text.splitlines():
        if FENCE.match(line):
            fenced = not fenced
            continue
        if not fenced:
            out.append(line)
    return "\n".join(out)


def fenced_lines(text: str):
    """(line number, line, tag) for every line inside a fence."""
    tag: str | None = None
    for number, line in enumerate(text.splitlines(), start=1):
        stripped = line.strip()
        if stripped.startswith("```"):
            tag = None if tag is not None else stripped[3:].strip().split()[0] if stripped[3:].strip() else ""
            continue
        if tag is not None:
            yield number, line, tag


def is_exempt(page: str) -> str | None:
    for prefix, why in EXEMPT_PREFIXES.items():
        if page == prefix or page.startswith(prefix):
            return why
    return None


def exempt_url_reason(url: str) -> str | None:
    for prefix, why in EXEMPT_URLS.items():
        if url == prefix or url.startswith(prefix):
            return why
    return None


def probe(url: str, timeout: float = 15.0) -> int | None:
    """HTTP status of a remote link, or None if the request never completed."""
    import urllib.error
    import urllib.request

    request = urllib.request.Request(
        url, method="GET", headers={"User-Agent": "kaos-doc-check"}
    )
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return response.status
    except urllib.error.HTTPError as error:
        return error.code
    except Exception:
        return None


def check_links(pages: list[str], probe_remote: bool = False) -> list[str]:
    findings: list[str] = []
    total = 0
    exempt_seen: dict[str, int] = {}
    remote: list[tuple[str, int, str]] = []
    for page in pages:
        path = REPO / page
        for number, line in enumerate(strip_fences(read(path)).splitlines(), start=1):
            targets = INLINE_LINK.findall(line)
            ref = REF_LINK.match(line)
            if ref:
                targets.append(ref.group(1))
            for target in targets:
                total += 1
                url = target.split("#", 1)[0]
                if not url:
                    continue  # same-page anchor: the anchors check owns it
                if re.match(r"^[a-z][a-z0-9+.-]*:", url):
                    if not re.match(r"^https?://", url):
                        continue  # mailto: and friends
                    if exempt_url_reason(url):
                        exempt_seen[url] = exempt_seen.get(url, 0) + 1
                        continue
                    remote.append((page, number, url))
                    continue
                resolved = (path.parent / url).resolve()
                if not resolved.exists():
                    findings.append(f"{page}:{number}: broken relative link -> {target}")
    # §19: exemptions are named and explained in every run, not silently applied.
    for url in sorted(exempt_seen):
        print(f"exempt (by name): {url}\n  reason: {exempt_url_reason(url)}"
              f"\n  cited {exempt_seen[url]} time(s)")
    for prefix in EXEMPT_URLS:
        if not any(u == prefix or u.startswith(prefix) for u in exempt_seen):
            findings.append(
                f"stale URL exemption -> {prefix} (no page cites it; drop the name)"
            )
    if probe_remote:
        # A 404/410 means the target is gone or private and no reader can reach
        # it -- a real finding. Any other failure (401/403 auth wall, 429 rate
        # limit, 5xx, or a request that never completed) may be transient or
        # credential-gated, so it is surfaced as a warning and does not redden
        # CI: a flaky network is not a documentation defect.
        DEAD = {404, 410}
        for page, number, url in remote:
            status = probe(url)
            if status in DEAD:
                findings.append(
                    f"{page}:{number}: dead link -> {url} (HTTP {status})"
                )
            elif status is None or status >= 400:
                print(f"  warning: could not confirm {url} "
                      f"(HTTP {status}); not counted as a finding")
        print(f"remote: {len(remote)} link(s) probed over the network")
    else:
        print(f"remote: {len(remote)} link(s) not probed "
              f"(network-free by default; pass --remote to probe)")
    print(f"links: {total} relative links checked, {len(findings)} broken")
    return findings


def check_anchors(pages: list[str]) -> list[str]:
    findings: list[str] = []
    total = 0
    for page in pages:
        path = REPO / page
        own = headings(read(path))
        for number, line in enumerate(strip_fences(read(path)).splitlines(), start=1):
            for target in INLINE_LINK.findall(line):
                if "#" not in target:
                    continue
                total += 1
                where, fragment = target.split("#", 1)
                if not fragment:
                    continue
                host = path if not where else (path.parent / where).resolve()
                if not host.exists():
                    continue  # the links check already reported it
                if host.suffix != ".md":
                    continue
                if fragment.lower() not in headings(read(host)):
                    findings.append(f"{page}:{number}: no such anchor -> {target}")
    print(f"anchors: {total} anchors checked, {len(findings)} bad")
    return findings


def dispatch_commands() -> set[str]:
    """Every top-level command name the source accepts."""
    names: set[str] = set()
    main = read(REPO / "src" / "main.rs")
    for line in main.splitlines():
        match = DISPATCH_ARM.match(line)
        if match:
            for quoted in re.findall(r'"([^"]+)"', match.group(1)):
                names.add(quoted)
    for match in EARLY_GUARD.finditer(main):
        names.add(match.group(1) or match.group(2) or match.group(3) or match.group(4))
    for match in MATCHES_GUARD.finditer(main):
        for quoted in re.findall(r'"([^"]+)"', match.group(1)):
            names.add(quoted)
    for match in BARE_MATCHES_GUARD.finditer(main):
        for quoted in re.findall(r'"([^"]+)"', match.group(1)):
            names.add(quoted)
    # Aliases handled outside the dispatch table's quoted arms.
    for extra in ("--version", "-V", "-h", "--help"):
        names.add(extra)
    return names


def module_commands(module: Path) -> set[str]:
    """Subcommand names a delegated module accepts, from its own match arms."""
    if not module.exists():
        return set()
    names: set[str] = set()
    text = read(module)
    for line in text.splitlines():
        for pattern in (DISPATCH_ARM, OPTION_ARM):
            match = pattern.match(line)
            if match:
                for quoted in re.findall(r'"([^"]+)"', match.group(1)):
                    names.add(quoted)
    # Verbs a module handles before its match, e.g. telegram's send/viz.
    for match in EARLY_GUARD.finditer(text):
        names.add(match.group(1) or match.group(2) or match.group(3) or match.group(4))
    return names


def check_commands(pages: list[str]) -> list[str]:
    findings: list[str] = []
    top = dispatch_commands()
    modules = {name: module_commands(path) for name, path in MODULE_SURFACE.items()}
    total = 0
    for page in pages:
        path = REPO / page
        for number, line, tag in fenced_lines(read(path)):
            if tag.lower() not in SHELL_TAGS:
                continue
            match = KAOS_CMD.match(line)
            if not match:
                continue
            rest = match.group(1).strip()
            if not rest or rest.startswith("#"):
                continue
            # A trailing shell comment (`kaos telegram   # bot controls`) is
            # prose about the command, not part of its argument list. Drop it
            # before reading the verb, or the `#` marker itself is read as the
            # verb and every commented page is a false "unknown verb".
            rest = COMMENT.split(rest)[0].strip()
            if not rest:
                continue
            words = rest.split()
            word = words[0]
            # A bare flag is `kaos --help`, not a subcommand.
            if word.startswith("-"):
                continue
            # A placeholder (`kaos <command>`) documents the shape, not a name.
            if word.startswith("<") or word.startswith("["):
                continue
            total += 1
            if word not in top:
                findings.append(f"{page}:{number}: unknown subcommand -> kaos {word}")
                continue
            # Second level: the module a delegated command hands off to must
            # accept the verb the page prints.
            if word in modules and len(words) > 1:
                verb = words[1]
                if verb.startswith("-") or verb.startswith("<") or verb in MODULE_ALWAYS_OK:
                    continue
                if modules[word] and verb not in modules[word]:
                    findings.append(
                        f"{page}:{number}: unknown verb -> kaos {word} {verb}"
                    )
    print(f"commands: {total} documented commands checked, {len(findings)} unknown")
    return findings


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", nargs="?", default="all", choices=["all", "links", "anchors", "commands"])
    parser.add_argument(
        "--remote",
        action="store_true",
        help="also probe http(s) links over the network; credentialed/private "
             "links named in EXEMPT_URLS are still skipped, with their reason",
    )
    args = parser.parse_args(argv)

    pages: list[str] = []
    for page in DOC_PAGES:
        why = is_exempt(page)
        if why:
            print(f"exempt: {page} ({why})")
            continue
        if not (REPO / page).is_file():
            print(f"links: 0 relative links checked, 1 broken")
            print(f"  missing page: {page}")
            return 1
        pages.append(page)

    findings: list[str] = []
    if args.command in ("all", "links"):
        findings += check_links(pages, probe_remote=args.remote)
    if args.command in ("all", "anchors"):
        findings += check_anchors(pages)
    if args.command in ("all", "commands"):
        findings += check_commands(pages)

    for finding in findings:
        print(f"  {finding}")
    if findings:
        print(f"FAILED: {len(findings)} findings across {len(pages)} pages")
        return 1
    print(f"OK: {len(pages)} pages clean")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
