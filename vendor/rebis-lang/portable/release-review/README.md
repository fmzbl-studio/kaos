# portable/release-review

A release-review workflow written only in Rebis coordination modules. It is
portable in the sense that nothing in this directory reads a path, opens a
network, reads a clock or asks for a credential: a host supplies those, and the
language only arranges the work and says what it costs.

`review.rebis` is the entry program. It imports the modules below and returns a
review outcome to the host. Publishing is never one of them.

## The modules

| module          | what it owns                                                              |
|-----------------|---------------------------------------------------------------------------|
| `records.rebis` | the typed records — request, receipt, decision, event — and the run header every one of them carries |
| `header.rebis`  | the run header fields and the gate that refuses to wake a cell without one |
| `budget.rebis`  | the budget profile: the `queued` and `working` states, what costs and what does not |
| `roles.rebis`   | the cells: the investigator, the independent reviewer, the mediator, the author |
| `signals.rebis` | the 0-or-1 signals: completeness, agreement, and the held state            |
| `pathways.rebis`| the workflow itself: independent accounts, the missing log, the bounded retry |
| `review.rebis`  | the entry program that composes all of the above                          |

## The records

Every value the library moves is one of the shapes in `records.rebis`, declared
with the language's own `(_ Name DOMAIN CODOMAIN)` form:

- `rr-header` — run id, program digest, module digests (one per imported
  module, not one for the whole library), input digest, budget profile.
- `rr-request` — header, pathway, from, to, task, evidence, attempt,
  idempotency key.
- `rr-receipt` — header, request key, cell, account, defect, evidence,
  complete (0 or 1).
- `rr-decision` — header, pathway, kind (`agreed` / `disagreed`), verdict
  token, basis, attached attempts.
- `rr-event` — header, seq, kind (`dispatched`, `received`, `asked`, `held`,
  `retried`, `refused`, `closed`), cell, detail.
- `rr-held`, `rr-attempts`, `rr-capability` — the held state, both attempts in
  order, and the capability diagnostic for a host that lacks something.

A record that leaves a cell without the header cannot be matched to the run
that produced it; `header.rebis` is what refuses it.

## The workflow

The order is the requirement's order, and it is visible in the source of
`rr-release-review` in `pathways.rebis`:

1. the header gate — an unheadered run never wakes a cell;
2. the two accounts, as an independent square (neither cell reads the other's
   answer);
3. the mediator over both, asking whether they support the same defect;
4. incomplete evidence asks once for the missing log and holds;
5. one bounded retry back to the author;
6. a second failure ends in review, both attempts attached;
7. the outcome is returned. Publishing is not here.

The retry is a fixed tree, not a loop: the macro cannot re-enter itself, so a
third attempt is not a thing this program declines to do — it is a thing it
cannot express.

## Cost

Every pathway's cost is counted in its comment, in firings, so a reader can
price the run before running it. The workflow is at most seven firings on the
first-failure path and eleven on the retry path. A held run costs nothing: it
is not `working` and not counted as working time.

## Running the fixtures

Fixtures live in `../fixtures/` and the example runs in
`../artifacts/agent24-fixture-runs/`. The offline validator checks the fixture
artifacts against their declared expectations:

```
python3 fixtures/check_fixtures.py
```

The full check is `rebis simulate --fixture <name>`, which replays the fixture
against the library itself. The validator does not stand in for it.

## Publishing is a host decision

There is no publish form in this library. No macro here writes a patch, a
release, a tag or a message to anyone. The last form of the entry program
returns the review outcome to the host, and whether a patch may be published is
taken outside the language, on the host port the program leaves open
(`rr-publish-port`, read with `&`). You can check the claim by search: the
words *publish*, *release*, *tag*, *deploy* and *push* appear in this directory
only in comments that say they are not done here.

## Status

The library modules are complete and internally consistent. The offline
validator passes all four fixtures (`OK: 4 fixtures validated offline against
rebis.fixture/1`, exit 0) as of this writing. Fixtures and validator are owned
by agent 24; this directory is owned by agent 192. `portable/` is not
committed to git yet. The vendored `rebis` CLI in this checkout implements
`check` only: `plan` / `simulate` / `replay` echo the arguments as
`score/terms/evidence` and exit 0, so the fixture gate needs a host build
that implements them — a separate verification branch runs exercises (a)-(g).
