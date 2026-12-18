# Rebis language paper

For current syntax and practice, start with the repository [README](../README.md)
and [agent authoring guide](../docs/AGENT_GUIDE.md). This paper explains the
design argument; it is not the normative syntax reference.
For a concise visual introduction, use the
[25-slide presentation](../presentation/rebis-philosophy.pdf).

To see the language used rather than described, read
[Rebis by Example](rebis-by-example.pdf): illustrated systems and a
retained-context investigation, ranging from a single model call to a 3,778-line
architecture search that designs AI inference accelerators from the physics up.
Every listing is parser-checked as part of the build, and the three largest are
also in `examples/` under the run-time checks that cover every shipped example.

The comprehensive treatment is
[Rebis: Semantics, Expansion, and Large Agent Systems](rebis-systems-paper.pdf),
a generated technical monograph with parser-checked worked systems and the
normative language, host, library, API, and authoring appendices.

This directory is the editable, reproducible source for the Rebis paper.
Everything is local and code-native: semantic HTML, print CSS, and SVG figures.
No rasterized whiteboard image or remote web asset is required to build it.

## Build

From the repository root:

```bash
./paper/build.sh
./paper/build-examples-paper.sh
./paper/build-systems-paper.sh
./paper/build-category-paper.sh
```

The default output is `paper/paper.pdf`. To write elsewhere:

```bash
./paper/build.sh /tmp/rebis-paper.pdf
```

The script prefers `WEASYPRINT` when set, then a `weasyprint` on `PATH`, then
the local research-environment renderer at
`/home/facu/code/ra/.venv/bin/weasyprint`. Chromium and Google Chrome are
fallbacks. The known local renderer is WeasyPrint 66.0.

To force a renderer:

```bash
WEASYPRINT=/path/to/weasyprint ./paper/build.sh
```

## Sources

- `paper.html` — semantic paper source and formal specification narrative.
- `paper.css` — screen and A4 print styles, running headings, and page layout.
- `assets/05_agent_architecture.svg` — scouts, mediator, and arrow judge.
- `assets/06_mandala_editor.svg` — integrated editor and mandala projection.
- `assets/07_subsystem_mandala.svg` — recursive production and authority rings.
- `assets/08_healing_cycle.svg` — bounded fault recovery state machine.
- `assets/09_rewrite_transaction.svg` — isolated rewrite and adoption boundary.
- `assets/10_federation.svg` — programs past the size one program can hold.
- `assets/11_alphabet.svg` — every written form on one page.
- `assets/12_cost_from_the_page.svg` — which forms add calls and which are free.
- `assets/13_modalities.svg` — route, thought placement, and effort as three axes.
- `assets/14_four_marks.svg` — the four shapes the notation is built from.
- `assets/15_purity_contract.svg` — exactly what a model receives.
- `assets/16_two_readings.svg` — the calculus and the execution over one syntax.
- `assets/17_escalation.svg` — the twelve systems by size and by what each adds.
- `assets/18_first_three.svg` — a call, a pipeline, and a fan-out drawn.
- `assets/19_gate_and_loop.svg` — the only lazy form, and what depends on it.
- `assets/20_memory_crossing.svg` — what crosses out of an imaginary space.
- `assets/21_measurement_path.svg` — where a number that decides comes from.
- `assets/23_protected_set.svg` — what a system may and may not rewrite.
- `assets/24_cost_ladder.svg` — calls per run across the twelve systems.
- `assets/25_independence.svg` — why three readings must not see each other.
- `assets/26_failure_kinds.svg` — five faults, five different right answers.
- `assets/27_holdout.svg` — the split that is spent when it is selected on.
- `assets/28_program_bounds.svg` — the three limits that end one program.
- `assets/29_recurring_moves.svg` — six decisions that appear in every listing.
- `assets/30_invariant.svg` — a rule stated once and checked at every step.
- `assets/31_oracle_system.svg` — the whole on-call responder on one page.
- `assets/32_co_optimization.svg` — what the model and the compression exchange.
- `assets/33_ouroboros_system.svg` — the whole self-compressing lineage.
- `assets/34_roofline.svg` — three ceilings, and which one binds.
- `assets/35_gate_stack.svg` — fourteen gates in ascending order of cost.
- `assets/36_silicon_system.svg` — the whole accelerator search.
- `examples-paper.md` — escalating systems and a structural-context case study.
- `examples-paper.css` — the same page design without appendix rules.
- `build-examples-paper.py` — assembles the examples paper.
- `mdpaper.py` — the markdown subset both papers are written in.
- `rebis-by-example.pdf` — generated examples paper.
- `systems-paper.md` — technical monograph source with executable listings.
- `systems-paper.css` — full-page A4 diagrams and monograph typography.
- `build-systems-paper.py` — assembles the paper and normative appendices.
- `check-listings.py` — checks every fenced Rebis listing in the three Markdown papers, standalone or bundled in a Cargo workspace.
- `rebis-systems-paper.pdf` — generated technical monograph.
- `category-paper.md` / `category-paper.pdf` — pure categorical terms and equations, effectful contracts, cost floors and offline import validation.
- `assets/58_structural_context.svg` — Fibonacci regions, navigation and the rendering boundary.
- `paper.pdf` — derived print artifact; regenerate after source changes.

The Kaos bundle carries these sources and generated papers under
`vendor/rebis-lang/paper/`. Its compiled-in model reference includes the updated
systems and category text; large example listings and PDF/HTML assets remain
local documentation rather than being attached to every model prompt.

## Structural-context coverage

All four papers describe `?< ... >`, distinguish retained context from accepted
evidence, and separate zero model calls from bounded local traversal. The
systems and examples papers share the executable incident investigation in
`examples/context-investigation.rebis`. Normative selectors, diagnostics and
limits are in [SPEC](../docs/SPEC.md); host APIs and transport are in
[HOSTS](../docs/HOSTS.md). Changes to either appendix require rebuilding the
systems paper. The systems paper also includes the complete standard-library
context application guide as Appendix F: 44 modules, 376 macros and the executable
`examples/std-context-investigation.rebis` example. Its two guide listings are
included in the paper listing check.

## Claim discipline

The paper distinguishes software guarantees from planned measurements. It does
not invent benchmark results. Worked set calculations are derivations from the
listed finite fixtures; any host transcript that cannot yet be produced by the
reference binary is explicitly labeled illustrative.

The normative names are Rebis, `rebis_lang`, and the `rebis` command. “Mirror”
appears only for the compatible KAOS command and myth gate spelling.

## Validation

The build script checks that every source asset exists and that the renderer
produces a non-empty PDF. Repository checks should additionally include:

```bash
cargo test --all-features
python3 - <<'PY'
import xml.etree.ElementTree as ET
from pathlib import Path
for svg in sorted(Path("paper/assets").glob("*.svg")):
    ET.parse(svg)
    print("valid XML:", svg)
PY
```

HTML and CSS are the source of truth even when renderer metadata makes two PDF
files differ byte-for-byte.

## Type-system coverage

The category paper separates the executable `__` calculus from effectful
contracts and cost analysis, with runnable pure examples and explicit inference,
proof-work and module limits. `docs/CATEGORY.md` is the current rule reference.
The systems paper's normative appendices carry the same syntax and host checks.

`check-listings.py` validates syntax; it does not establish type correctness of
all illustrative or deliberately invalid programs. Use `kaos rebis check FILE`
for strict imported-contract validation. The standalone `rebis check` is a
parser check, and `rebis typecheck` prints types using best-effort imports.

`src/reference.rs` embeds these Markdown sources in the linked library.
Synchronize the edited sources and generated papers into Kaos's vendored copy,
then rebuild Kaos to refresh the optional `KAOS_REBIS_KNOWLEDGE` attachment.
An existing executable retains its old reference until rebuilt.
