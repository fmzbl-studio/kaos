# Release Review — Rebis coordination library

A release-review workflow written ONLY in Rebis coordination modules, plus the
one program that runs it. **Publishing is never taken by this workflow**: the
last value it answers is a decision, a held record or a refusal, and publishing
stays a separate host decision. Host-specific policy (which model answers a
cell, what a capability grant is, where digests come from, what publishing
requires) lives OUTSIDE the language, in the host.

## Layout (frozen contract)

| File | Purpose |
|---|---|
| `examples/release.rebis` | the single release-review program: binds the three host ports and starts the run |
| `src/std/regulation.rebis` | run header, budget profile, digests, idempotency key, the seven states |
| `src/std/signals.rebis` | typed records: request, receipt, decision, event, held; the field reader |
| `src/std/roles.rebis` | the four cells — investigator, reviewer, mediator, author — and the `rr-ask` edge |
| `src/std/pathways.rebis` | the workflow graph: capability gate, plan, fresh run, ask-once, bounded retry, review close |
| `docs/RELEASE_REVIEW.md` | this document |

Fixtures are owned by a separate worker and are referenced by name only
(`missing-log`, `unmatched-request`, `unresolved-branch`, `desktop-capability`);
this library creates no fixture files.

## Run header

```
schema_version, run_id, program_digest, module_digests, input_digest,
runtime_version, budget_profile, parent_run
budget_profile = {queued_ms, held_ms, working_ms, max_attempts, max_cells}
```

`parent_run` is present only when this run resumes a held run; its absence is
the fresh-run marker. `module_digests` is a map `module_path -> digest`, one
digest per module, so a resumption that finds a change can name the module that
changed. `std/regulation.rebis` writes the header as a form (`rr-header`) and
guards the top of every run with `rr-header-required`: an incomplete header
refuses before any cell is woken.

## Records (JSON snake_case; absent fields omitted)

- `request{operation_id,parent_step,scope,capability,arguments,attempt,deadline,max_allowance}`
- `decision{outcome in allowed|held|refused, policy_revision, approved_scope, actor, expires_at}`
- `receipt{operation_id, attempt, outcome, value_ref|artifact_ref, diagnostic, usage, started_at, finished_at}`
- `event{seq, causal_parent, payload_version, durability_status}`
- plus `rr-held{header, request, question, asks: 1}` — the incomplete-evidence answer.

Digests are SHA-256 over canonical JSON (sorted keys), lowercase hex, prefixed
`sha256:`. Idempotency key: `sha256:{operation_id}:{attempt}:{input_digest}`.
Records are held syntax — quoted forms, inert; the `_` declarations pin the
shape in the language. A `receipt` carries `value_ref` **or** `artifact_ref`,
never both. `rr-receipt-match` requires the receipt to name the request's
`operation_id` and `attempt`.

## Workflow semantics

State machine: `ready -> requested -> held -> authorized -> running ->
succeeded | failed | cancelled | uncertain`.

1. **Investigator** inspects the failing test and the patch summary; reports
   one defect, proposes no fix (`rr-investigator`, attempt 1).
2. **Reviewer** reviews independently *by construction*: its request is built
   only from the test and the patch summary, so no pathway can hand it the
   investigator's account without editing the module (which shows in the module
   digest) (`rr-reviewer`, attempt 1).
3. **Mediator** checks whether both accounts support the same defect
   (`rr-mediator`). `allowed` → the run answers an `allowed` decision and ends.
   `held` → incomplete evidence.
4. **Incomplete evidence asks ONCE** for the missing log and enters a held
   state (`rr-ask-once`): the branch contains the question and the close, so a
   second ask cannot fire. The run answers an `rr-held` record — a run the host
   can still answer, not an error.
5. **One bounded retry** returns to the author (`rr-resumed-run` →
   `rr-bounded-retry` → `rr-author`, attempt 2). The gate reads
   `max_attempts` from the header's budget profile; there is no third attempt.
6. **Second failure ends in review** with both attempts attached
   (`rr-review-close`): a `refused` decision, scope `review-only`, an event
   naming `author-retry`, both receipts in the trace.

The whole graph is `rr-release-review` (`std/pathways.rebis`): header check →
four per-module digest checks (mismatch stops the run **before resumption**)
→ capability gate (denial wakes no cell) → fresh run or resumed run by
`parent_run`.

## Diagnostics (stable substrings, stderr and `diagnostic` field)

| Substring | Raised by |
|---|---|
| `missing-receipt` | a cell was asked and answered nothing |
| `unmatched-request` | a receipt does not name this request's operation_id/attempt |
| `digest-mismatch` | a module changed after recording |
| `capability-denied` | the run was not granted the requested capability |

## Plan output

`rebis plan` prints a `branches` array. The `missing-log` branch serializes as
`{"status":"unresolved"}` and is **never answered by invention** — only the
host's answer to the held ask turns it.

## Simulation and replay

`rebis simulate examples/release.rebis --fixture missing-log` writes
`runs/release-17/` containing `run.json`, `receipts/000001-<operation_id>-<attempt>.json`
and `events/000001.json`. Replay re-derives the run from the trace and compares
digests. Exit codes: `0` pass, `1` fixture/plan failure, `2` replay failure,
`3` capability denial. Offline is default; `--offline` is accepted as a no-op.

## What the host owns (kept outside the language)

Digest computation and clock, capability grants, provider/model selection and
metering, fixture resolution, publication. The program binds three host ports
(`rr-run-header`, `rr-now-digests`, `rr-evidence`) and reads nothing else.

## Command lines

From the repo root `vendor/rebis-lang/`:

```sh
rebis check examples/release.rebis
rebis plan examples/release.rebis
rebis simulate examples/release.rebis --fixture missing-log
rebis replay runs/release-17/
```

## Status

The release gate is **not proven** here; the gate acceptance exercises
(a)–(g) belong to the gate harness owner. This library satisfies the frozen
record/header/state contract and the workflow semantics above.
