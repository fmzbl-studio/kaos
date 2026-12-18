# Portable release-review fixtures

Owner: agent 24 (Fixtures Owner). Everything here is a fixture artifact; no
library source is owned or modified by this directory.

## Why this location

`docs/AGENT_GUIDE.md` and the rest of the `vendor/rebis-lang` tree are silent on
where fixtures live — `grep -rn -- "--fixture" vendor/rebis-lang` matches
nothing outside this directory. The plan names the flag but not a directory:

    rebis simulate examples/release.rebis --fixture missing-log

(`docs/MULTIVERSE.md`, section 05, "A standalone execution profile")

Because the Rebis docs are silent, the assignment's fallback applies:
**`vendor/rebis-lang/fixtures/`**, one directory per fixture, referenced by name
only. `--fixture <name>` therefore resolves to `fixtures/<name>/fixture.json`,
and for the desktop case the program beside it is
`fixtures/<name>/program.rebis`.

## Resolution rules used here

| Reference | Path |
| --- | --- |
| `--fixture missing-log` | `fixtures/missing-log.json` |
| `--fixture unmatched-request` | `fixtures/unmatched-request.json` |
| `--fixture unresolved-branch` | `fixtures/unresolved-branch.json` |
| `--fixture desktop-capability` | `fixtures/desktop-capability.json` (program: `examples/desktop-access.rebis`) |

Layout note (2026-12-15): the fixtures are **flat JSON files** in this
directory, one per fixture, named `<fixture>.json`; the recorded run lives in
`recorded/release-17-complete/`. There is no per-fixture subdirectory.

These are **the fixture side's declared contract**. The library side
(`rebis simulate`, `rebis plan`, `rebis replay`) does not exist in
`vendor/rebis-lang/src/main.rs` yet — see "Status" below. The names are chosen to
match the two spellings the release-gate harness already assumes, so the author
can adopt them without renaming: `missing-log` (verbatim from the plan) and
`unmatched-request`.

## Fixture schema (`rebis.fixture/1`)

Field names follow the record contracts in `docs/MULTIVERSE.md` section 06
("Request, receipt and event contracts"): a run header with schema version, run
ID, program and module digests, input digest, runtime version, budget profile
and parent run; requests with a stable operation ID, parent step, scope,
capability, typed arguments, attempt number, deadline and maximum resource
allowance; decisions recording allowed / held / refused; receipts identifying
the operation and attempt, outcome, value, diagnostic and usage; events carrying
a monotonic sequence, causal parent, payload version and durability status.

```json
{
  "fixture": "<name>",                  // must equal the directory name
  "version": 1,
  "schema": "rebis.fixture/1",
  "program": "examples/release.rebis",  // referenced BY NAME, never by content
  "intent": "<one line: what the fixture is for>",
  "run_header": { ... },
  "world": { "capabilities": [...], "external_actions": 0, "offline": true },
  "requests":  [ ... ],
  "decisions": [ ... ],
  "receipts":  [ ... ],
  "events":    [ ... ],
  "expect":    { ... }                  // the assertion the fixture makes
}
```

`expect.outcome` is one of `succeeded`, `held`, `failed`, `unresolved`.

## The four fixtures

1. **`missing-log`** — incomplete evidence. The investigator's account lacks the
   missing log, so the workflow asks **once** for it and enters a **held** state.
   `expect.asks_for_missing_log == 1`, `expect.outcome == "held"`, no receipt for
   the missing-log request.
2. **`unmatched-request`** — a request with no matching handler and no receipt.
   The fixture **must fail**: `expect.outcome == "failed"`.
3. **`unresolved-branch`** — a branch whose next choice depends on a model. It is
   **preserved** and **never invented**: `expect.invented == false`.
4. **`desktop-capability`** — a module requiring desktop access. In standalone mode
   it must yield an **explicit capability diagnostic** with
   **zero external actions**: `expect.external_actions == 0`.

## Status (measured, not assumed)

- `rebis simulate|plan|replay` are **not implemented** in
  `src/main.rs`; the CLI dispatch table has `check`, `typecheck`, `mandala`,
  `fmt`, `repl`, `run`, `tree` and a fallback `eval_cmd`. So
  `rebis simulate ... --fixture missing-log` cannot be executed against the
  library today. That is reported as a library gap, not worked around.
- `fixtures/check_fixtures.py` validates these artifacts **offline** against the
  schema above and asserts each fixture's declared expectation. It is the check
  that can actually run until the library implements `simulate`.

Run it with:

    python3 fixtures/check_fixtures.py

## Actual `simulate` behavior (measured 2026-12-15T00:11-03:00)

Run: `cargo run --offline --quiet -- simulate examples/release.rebis --fixture <name>`
from `vendor/rebis-lang/`, captured verbatim in
`artifacts/agent24-fixture-runs/simulate-<name>.txt`. For every one of the four
fixtures the CLI **exits 0** and prints the generic eval scorer instead of
simulating, e.g.:

```
score    1.000
terms    --fixture examples/release.rebis missing-log simulate
evidence 0 line(s)
```

LIBRARY BUG REPORT (for agent 22, not a fixture defect): `src/main.rs` dispatch
(around line 296) knows only `tree|check|typecheck|mandala|fmt|repl|run` and
falls through to `eval_cmd(&rest.join(" "))`, so `simulate`, `plan` and `replay`
silently score the whole command line and exit 0 instead of failing loudly.
`tests/release_gate.sh` exercise (b) already treats exactly this fallback shape
as a failure. No fixture was changed to mask this.

Re-measured 2026-12-15T00:17-03:00 after agent 22 landed `examples/release.rebis`,
`examples/desktop-access.rebis` and `portable/release-review/`: identical result —
all four `simulate examples/release.rebis --fixture <name>` runs still exit 0 with
the eval scorer (transcript:
`artifacts/agent24-fixture-runs/simulate-fresh-20261215T0017.txt`). The examples
now exist; the missing piece is the `simulate`/`plan`/`replay` dispatch in
`src/main.rs`, still absent as of this measurement.
