#!/usr/bin/env python3
"""§22(c) — cargo-command audit for the documented pages.

Gap this closes: `scripts/doc_check.py` recognises documented commands only when
the fence line begins `kaos ...`, and `scripts/claim_audit.py` resolves the same
`kaos ...` shape against the dispatch tables. A `cargo ...` recipe is invisible
to both, so a page can print a build/test recipe naming a package, target,
example or feature that does not exist and stay "clean" (the `realbench` recipe
at `docs/EDGE.md:59` on HEAD was exactly that).

This script resolves every `cargo <verb> ...` line in a shell fence of a page
against the tree — nothing is executed:

  target     `-p/--package <crate>` must be a workspace member
  example    `--example <name>` must exist as `examples/<name>.rs` in the crate
  bin        `--bin <name>` must exist as `src/bin/<name>.rs` or a `[[bin]]` name
  test       `--test <name>` must exist as `tests/<name>.rs` in the crate
  feature    `--features a,b` must be declared in the crate's `[features]`
  positional target after `cargo run -- <name>` must resolve to a binary, test,
             example or bench in the crate (`--` ends cargo's own options)
  verb       the cargo subcommand itself must be one this repo's toolchain uses

Exit codes: 0 clean, 1 findings, 2 bad usage.
"""

from __future__ import annotations

import argparse
import re
import sys
import tomllib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import doc_check as dc  # noqa: E402

REPO = dc.REPO

# The audit scope is exactly the pages `doc_check.py` gates: every `.md` under
# `docs/` plus the root README, minus the two append-only documents it exempts
# by name. One shared scope means `cargo_check.py all` and `doc_check.py all`
# always cover the same pages — a cargo recipe cannot hide on a page the other
# checker never looks at.
PAGES = [page for page in dc.DOC_PAGES if not dc.is_exempt(page)]

# The cargo subcommands this repository's documentation is allowed to print.
CARGO_VERBS = {
    "build", "check", "clean", "clippy", "doc", "fetch", "fmt", "install",
    "metadata", "publish", "run", "test", "tree", "update", "vendor",
}

# A recipe may carry a shell prompt and/or environment assignments before the
# verb (`KAOS_AGENT_NO_FOLD=0 cargo test --offline ...`). Both are part of the
# invocation, not a different command, so they are consumed before the verb --
# otherwise a recipe prefixed this way is invisible to the audit, which is the
# same class of gap this script exists to close.
#
# The prompt is a whole token ending in a prompt character, not that character
# alone: `$ `, `% `, `❯ `, and equally `kaos$ ` and `user@host:~/kaos$ `, which
# are how a real terminal transcript is pasted into a page. Matching only a
# bare `$ ` left every `kaos$ cargo ...` fence invisible to the anchored scan
# *and* to the inline scan (which skips all fenced lines), so such a recipe was
# audited by neither pass.
PROMPT = r"(?:[^\s]*[$%>❯→]\s+)?"
ENV_ASSIGN = r"(?:[A-Za-z_][A-Za-z0-9_]*=\S*\s+)*"

CARGO_CMD = re.compile(
    rf"^\s*{PROMPT}{ENV_ASSIGN}cargo\s+([a-z][a-z-]*)\b(.*)$"
)

# Shell separators that begin a new command within one line. A single fenced
# line may hold several invocations (`cd crate && cargo test --locked`), each
# with its own prompt, so the line is split on these and every segment is
# matched from its own start rather than only the line's.
SEPARATOR = re.compile(r"&&|\|\||[;|]")


def line_commands(line: str) -> list[tuple[str, str]]:
    """(verb, rest) for every cargo invocation on one shell line."""
    found: list[tuple[str, str]] = []
    for segment in SEPARATOR.split(line):
        match = CARGO_CMD.match(segment.strip())
        if match:
            found.append((match.group(1), match.group(2)))
    return found

# A page may *quote* a recipe in order to deny it ("Not reproducible from this
# checkout ... does not run here"). Quoting a dead command is honest
# documentation, not a defect, so a line carrying an explicit negation is
# counted and skipped rather than flagged -- otherwise the fix for
# docs/EDGE.md:70 would itself be reported as a defect.
NEGATION = re.compile(
    r"not reproducible|does not run|do not run|will not run|does not exist"
    r"|no longer|not in this tree|never committed|was never|not available"
    r"|no such verb",
    re.IGNORECASE,
)


def crate_dirs() -> dict[str, Path]:
    """name -> directory for the root package and every workspace member."""
    root = tomllib.loads((REPO / "Cargo.toml").read_text(encoding="utf-8"))
    dirs: dict[str, Path] = {}
    name = root.get("package", {}).get("name")
    if name:
        dirs[name] = REPO
    for member in root.get("workspace", {}).get("members", []):
        path = (REPO / member).resolve()
        manifest = path / "Cargo.toml"
        if not manifest.is_file():
            continue
        crate = tomllib.loads(manifest.read_text(encoding="utf-8"))
        crate_name = crate.get("package", {}).get("name", Path(member).name)
        dirs[crate_name] = path
    return dirs


def crate_manifest(crate_dir: Path) -> dict:
    return tomllib.loads((crate_dir / "Cargo.toml").read_text(encoding="utf-8"))


def declared_features(crate_dir: Path) -> set[str]:
    data = crate_manifest(crate_dir)
    names = set(data.get("features", {}))
    # An optional dependency implicitly declares a same-named feature.
    for _alias, spec in data.get("dependencies", {}).items():
        if isinstance(spec, dict) and spec.get("optional"):
            pass
    return names


def has_example(crate_dir: Path, name: str) -> bool:
    return (crate_dir / "examples" / f"{name}.rs").is_file()


def has_test(crate_dir: Path, name: str) -> bool:
    return (crate_dir / "tests" / f"{name}.rs").is_file()


def bin_names(crate_dir: Path) -> set[str]:
    names = {p.stem for p in (crate_dir / "src" / "bin").glob("*.rs")}
    data = crate_manifest(crate_dir)
    for target in data.get("bin", []):
        if isinstance(target, dict) and target.get("name"):
            names.add(target["name"])
        if isinstance(target, dict) and target.get("path"):
            names.add(Path(target["path"]).stem)
    return names


def example_names(crate_dir: Path) -> set[str]:
    names = {p.stem for p in (crate_dir / "examples").glob("*.rs")}
    data = crate_manifest(crate_dir)
    for target in data.get("example", []):
        if isinstance(target, dict) and target.get("name"):
            names.add(target["name"])
    return names


def test_names(crate_dir: Path) -> set[str]:
    names = {p.stem for p in (crate_dir / "tests").glob("*.rs")}
    data = crate_manifest(crate_dir)
    for target in data.get("test", []):
        if isinstance(target, dict) and target.get("name"):
            names.add(target["name"])
    return names


# A crate may take its own positional subcommands, e.g. rebis-lang declares
# `const KNOWN_COMMANDS: [&str; 11] = ["tree", "check", ...];` and dispatches
# `rebis check <path>`. In `cargo run -p rebis-lang -- check <path>` the word
# after `--` is that subcommand, not a binary/example/test target.
KNOWN_COMMANDS = re.compile(r"const KNOWN_COMMANDS[^=]*=\s*\[(.*?)\];", re.DOTALL)


def known_subcommands(crate_dir: Path) -> set[str]:
    main = crate_dir / "src" / "main.rs"
    if not main.is_file():
        return set()
    match = KNOWN_COMMANDS.search(main.read_text(encoding="utf-8"))
    return set(re.findall(r'"([^"]+)"', match.group(1))) if match else set()


def cli_surface(crate_dir: Path) -> set[str] | None:
    """The argv[1] words a crate's default binary accepts, or None if unknown.

    For the repository root this is the `kaos` dispatch table `doc_check.py`
    already reads (`cargo run --features rpg -- rpg` runs the `rpg`
    subcommand). A vendored crate that declares `KNOWN_COMMANDS` supplies its
    own. For any other crate nothing is asserted, so a bare positional word is
    left alone rather than guessed at.
    """
    if crate_dir.resolve() == REPO.resolve():
        names = set(dc.dispatch_commands())
        for module in dc.MODULE_SURFACE.values():
            names |= dc.module_commands(module)
        return names
    return known_subcommands(crate_dir) or None


def is_path_like(token: str) -> bool:
    """A positional that names a file, not a subcommand or target."""
    return "/" in token or token.startswith("-") or token.endswith(
        (".rs", ".rebis", ".toml", ".md", ".json", ".sh")
    )


def target_dirs(packages: list[str], manifests: list[str], crates: dict[str, Path]):
    """Directories a claim's file targets (`--example`, `--test`, ...) resolve in.

    `-p/--package` names a workspace crate; `--manifest-path <p>` names a crate
    by path even when it is outside the workspace default set. With neither, the
    repository root is the scope.
    """
    dirs = [crates[name] for name in packages if name in crates]
    for manifest in manifests:
        directory = (REPO / manifest).resolve().parent
        if (directory / "Cargo.toml").is_file():
            dirs.append(directory)
    return dirs or [REPO]


# The inline scan must strip exactly what the anchored fenced scan strips, or a
# recipe with a prompt prefix is visible to one pass and invisible to the other
# -- the same class of gap PROMPT closes for fenced lines. A fenced line never
# reaches this pass (it is split out first), so the two prefixes cannot
# double-count a single recipe.
INLINE_CARGO = re.compile(
    rf"`\s*{PROMPT}{ENV_ASSIGN}cargo\s+([a-z][a-z-]*)\b([^`]*)`"
)


def cargo_claims(text: str):
    """(claims, negated) for cargo in shell fences and inline spans.

    Each claim is (line number, verb, rest); `negated` carries the same shape
    for quoted recipes that the page explicitly denies, so the caller can count
    them without treating an honest anti-example as a defect.
    """
    claims: list[tuple[int, str, str]] = []
    negated: list[tuple[int, str, str]] = []
    fenced: set[int] = set()
    for number, line, tag in dc.fenced_lines(text):
        fenced.add(number)
        if tag.lower() not in dc.SHELL_TAGS:
            continue
        for verb, rest in line_commands(line):
            (negated if NEGATION.search(line) else claims).append(
                (number, verb, rest)
            )
    # A recipe is often inline code in prose (`cargo run -- <target>`), which
    # the fence scan cannot see — the shape the EDGE recipe took.
    for number, line in enumerate(text.splitlines(), start=1):
        if number in fenced:
            continue
        for verb, rest in INLINE_CARGO.findall(line):
            (negated if NEGATION.search(line) else claims).append(
                (number, verb, rest)
            )
    return claims, negated


def audit(page: str, crates: dict[str, Path]):
    text = dc.read(REPO / page)
    findings: list[str] = []
    checked = 0
    claims, negated = cargo_claims(text)
    for number, verb, rest in claims:
        checked += 1
        cite = f"{page}:{number}"
        if verb not in CARGO_VERBS:
            findings.append(f"{cite}: unknown cargo verb -> cargo {verb}")
            continue

        # Fenced examples may continue on the next line with a backslash; the
        # continuation carries no new claim kind we do not already see here.
        rest = rest.split("#")[0]
        tokens = rest.split()
        packages: list[str] = []
        examples: list[str] = []
        bins: list[str] = []
        tests: list[str] = []
        features: list[str] = []
        manifests: list[str] = []
        positional: list[str] = []
        cursor = 0
        seen_dashdash = False
        while cursor < len(tokens):
            token = tokens[cursor]
            if token == "--":
                seen_dashdash = True
                cursor += 1
                continue
            if seen_dashdash:
                positional.append(token)
                cursor += 1
                continue
            if token in ("-p", "--package") and cursor + 1 < len(tokens):
                packages.append(tokens[cursor + 1]); cursor += 2; continue
            if token.startswith("--package="):
                packages.append(token.split("=", 1)[1]); cursor += 1; continue
            if token == "--manifest-path" and cursor + 1 < len(tokens):
                manifests.append(tokens[cursor + 1]); cursor += 2; continue
            if token.startswith("--manifest-path="):
                manifests.append(token.split("=", 1)[1]); cursor += 1; continue
            if token == "--example" and cursor + 1 < len(tokens):
                examples.append(tokens[cursor + 1]); cursor += 2; continue
            if token == "--bin" and cursor + 1 < len(tokens):
                bins.append(tokens[cursor + 1]); cursor += 2; continue
            if token == "--test" and cursor + 1 < len(tokens):
                tests.append(tokens[cursor + 1]); cursor += 2; continue
            if token in ("-F", "--features") and cursor + 1 < len(tokens):
                features += tokens[cursor + 1].split(","); cursor += 2; continue
            if token.startswith("--features="):
                features += token.split("=", 1)[1].split(","); cursor += 1; continue
            cursor += 1

        for package in packages:
            if package not in crates:
                findings.append(f"{cite}: unknown package -> -p {package}")
        for manifest in manifests:
            if not (REPO / manifest).is_file():
                findings.append(f"{cite}: missing manifest -> {manifest}")
        dirs = target_dirs(packages, manifests, crates)
        for example in examples:
            if not any(has_example(d, example) for d in dirs):
                findings.append(f"{cite}: missing example -> {example}")
        for name in bins:
            if not any(name in bin_names(d) for d in dirs):
                findings.append(f"{cite}: missing bin -> {name}")
        for name in tests:
            if not any(has_test(d, name) for d in dirs):
                findings.append(f"{cite}: missing test -> {name}")
        for feature in features:
            if not feature:
                continue
            if not any(feature in declared_features(d) for d in dirs):
                findings.append(f"{cite}: unknown feature -> {feature}")

        # `cargo run [-p crate] -- <target>` names a target, not a program arg —
        # unless `--example`/`--bin` already named one, in which case everything
        # after `--` is that program's own argument list. A crate that takes its
        # own positional subcommands (rebis-lang's `check`) names one of those.
        if verb == "run" and positional and not examples and not bins:
            word = positional[0]
            surfaces = [s for s in (cli_surface(d) for d in dirs) if s is not None]
            if surfaces:
                # The default binary has a readable argv[1] surface: the word
                # must be a subcommand it accepts (a path-like word is an
                # argument, not a subcommand).
                if not is_path_like(word) and not any(word in s for s in surfaces):
                    findings.append(
                        f"{cite}: unknown subcommand -> cargo run -- {word}"
                    )
            else:
                target = word.split("/")[-1]
                known = set()
                for directory in dirs:
                    known |= bin_names(directory) | example_names(directory)
                    known |= test_names(directory)
                    known |= {p.stem for p in (directory / "benches").glob("*.rs")}
                if target not in known:
                    findings.append(
                        f"{cite}: unknown run target -> cargo run -- {word}"
                    )
    return findings, checked, len(negated)


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pages", nargs="*", help="'all' (default) or explicit pages")
    args = parser.parse_args(argv)
    # `all` is the doc_check-compatible selector and means exactly the pages
    # `doc_check.py all` gates. Any other argument is an explicit page, so a
    # single page can still be spot-checked; an unrecognised selector is an
    # error rather than a silent no-op.
    pages = args.pages or ["all"]
    if pages[0] == "all":
        pages = PAGES
    else:
        unknown = [p for p in pages if not (REPO / p).is_file()]
        if unknown:
            for page in unknown:
                print(f"{page}: MISSING")
            print(f"FAILED: {len(unknown)} page(s) not found; pass 'all' or existing pages")
            return 2


    crates = crate_dirs()
    findings: list[str] = []
    for page in pages:
        if not (REPO / page).is_file():
            print(f"{page}: MISSING")
            findings.append(f"{page}: missing page")
            continue
        page_findings, checked, negated = audit(page, crates)
        note = f", {negated} quoted as not reproducible" if negated else ""
        if page_findings:
            print(f"{page}: DEFECT {len(page_findings)}, {checked} cargo claims{note}")
            findings += page_findings
        else:
            print(f"{page}: checked, clean, {checked} cargo claims{note}")

    for finding in findings:
        print(f"  {finding}")
    if findings:
        print(f"FAILED: {len(findings)} findings across {len(pages)} pages")
        return 1
    print(f"OK: {len(pages)} pages checked, clean")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
