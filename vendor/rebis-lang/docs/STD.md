# The Rebis standard library

The sources are the authority: forty-seven
definition-only modules at [`src/std/`](../src/std), embedded in the crate via
`include_str!`, each documented inline with `;` comments — purpose, a contract
for every parameter, a cost note, and an example per macro. The last two are
enforced by test (`every_macro_documents_its_cost`,
`every_macro_documents_each_of_its_parameters`), because a documentation rule
that lives only in prose is a rule that rots. This document covers the design rules,
the resolution architecture, and what each module is for.

```rebis
(
  ; promptless best-of-three, straight from the library
  (# std/spread)
  (std-best-of-three tested-plan "Write the migration plan."))
```

## Structural context is built in

`?< selector <refinement> ... >` needs no import. It navigates charged archive
trees and preserves them through bindings and arrows; `?` and `std/memory`
continue to recall accepted evidence. These are different stores. The selector
names `(children)`, `(parent)`, `(origin ...)`, `(span ...)`, `(charge ...)` and
`(take ...)` have their special meaning inside `?< ... >`; they are not global
standard-library macros. See [REFERENCE](REFERENCE.md) for examples and
[SPEC](SPEC.md#structural-context-selection) for exact limits and semantics.


Every existing module has an archive-aware API. Four dedicated modules cover
`std/archive`, `std/retrieve`, `std/provenance`, and `std/investigate`.
See [Context applications](STD_CONTEXT.md) for scope rules, executable examples,
and the module-by-module integration map.

## 1. What std is

- **Names are explicit.** Module paths remain `std/flow`, `std/canon`, and so
  on, but every public macro is prefixed `std-` (`std-apply`,
  `std-reconciled`, `std-loop`). This keeps embedded vocabulary collision-free
  when std, collection, and user modules share one lexical scope.
- **Vocabulary, not power.** Everything in std is expressible by any user;
  std exists so the orchestration shapes everyone rebuilds have canonical,
  tested, documented names — complex agent systems read as a sentence of
  named strategies rather than pages of squares and arrows.
- **Same-everywhere.** `(# std/…)` resolves identically under every host,
  offline: every orchestration entry point consults the embedded library
  before the host resolver, and the `std/` namespace never falls through
  (an unknown std name is `ModuleNotFound`; a host module claiming a std
  name is provably ignored — see `tests/std_library.rs`).
- **The language stays closed.** No new syntax, no evaluator hooks. Each
  module is an ordinary definition-only module; `std/tournament` importing
  `std/spread` uses the same nested-import re-export as any hypersigil.
- **Folder import.** `(# std)` imports all forty-seven modules in stable inventory
 order. It is ordinary nested-import expansion, so the usual cache, cycle,
 event, definition-shadowing, and module-budget rules still apply.

## 2. Design rules

1. **Structural modules are prompt-free.** Their expansions contain no quoted
   prompt text — workers, judges, and phrasings arrive as caller parameters.
   This extends the purity rule (the runtime writes no prompt text)
   one layer up. Exactly three modules are phrasal and exempt — `std/canon`
   (judgment protocol), `std/shape` (answer contracts) and `std/grimoire`
   (the drafting instruction) — and prompt text may never appear anywhere else
   in std. Enforced by test:
   `structural_modules_contain_no_prompt_text`.
2. **Judge-neutral combinators.** Wherever a macro takes a `judge` (or
   `merge`, `reconcile`, …), a **symbol** yields deterministic mediation —
   promptless and free — and a **prompt** yields
   prompted mediation. One shape, both worlds.
3. **Structure over policy.** Thresholds, budgets, model choice, and retry
   policy stay host/program concerns.
4. **Costs are documented at the definition.** Structural substitution
   re-executes a spliced argument wherever it appears, so compact source
   multiplies model calls and a signature cannot tell you what a call spends.
   Every macro therefore carries a `; Cost:` note in its source, stated in
   terms of its parameters. Enforced by test: `every_macro_documents_its_cost`.
5. **Every parameter has a written contract.** Each macro's comment block names
   every parameter and says what shape it must have — a one-argument caller
   macro, a 0/1 judge, a complete continuation expression, a symbol — and how
   often it fires. Enforced by test:
   `every_macro_documents_each_of_its_parameters`.

## 3. The inventory — 47 modules, 400 macros

| Tier | Module | Macros | For |
|---|---|---|---|
| kernel | `std/flow` | `std-apply` `std-compose` `std-flip` `std-twice` `std-fan` `std-fan-three`  `std-context-apply` | application, composition, heterogeneous fan-out |
| kernel | `std/category` | `std-dagger` `std-opposite` `std-gather-two` `std-gather-three`  `std-context-join` | composition, identity, syntax inversion and the free `[(.)]` gather; pure equations use `__` |
| kernel | `std/spread` | `std-best-of-two` `std-best-of-three` `std-best-of-five`  `std-best-context` | verified best-of-k; promptless with a symbol judge |
| kernel | `std/map` | `std-map-two` `std-map-three` `std-zip`  `std-map-context` | static decomposition: one worker over many inputs, many workers over one |
| kernel | `std/gate` | `std-gate` `std-or-else` `std-audit`  `std-gate-context` | the holonomy triangle as control flow: on-topic guard, tie-break fallback, independent re-derivation |
| kernel | `std/loops` | `std-loop` `std-stabilize`  `std-context-loop` | judged iteration; convergence when refinement stops changing the answer |
| kernel | `std/control` | `std-if` `std-when` `std-unless` `std-guard` `std-return` `std-return-if` `std-exit-if`  `std-if-context` | lazy flow-control vocabulary built on `%` and `</>`; exact 0/1 protocol via `std/canon` |
| kernel | `std/rescue` | `std-rescued` `std-quietly` `std-failure-of` `std-retry-once` `std-first-answer` `std-first-of` `std-carried`  `std-rescue-context` | the `%?` operator: attempts, repairs that read the failure, ladders, and the state cell of a self-loop |
| kernel | `std/items` | `std-items` `std-item-count` `std-each-item` `std-map-items` `std-best-item`  `std-items-context` | the `?#` operator: a model's list as a list — fan out, count and choose over what the model found |
| kernel | `std/capture` | `std-curried` `std-kept` `std-briefed-worker` `std-composed-captured`  `std-capture-context` | the backtick: workers that carry what they were built with, visibly |
| kernel | `std/context` | `std-performed` `std-obtained` `std-forgotten` `std-once` `std-briefed` `std-compacted` `std-compacted-by` `std-narrowed` `std-narrowed-two`  `std-context-briefed` | the record as a budget: receipts kept out of evidence, exact values obtained rather than paraphrased, and accumulated memory compacted — isolated to one or two specific subjects when a step needs less than the whole |
| strategy | `std/evolve` | `std-evolve` `std-ascend`  `std-evolve-context` | judged hill-climbing — the self-improvement kernel, pure |
| strategy | `std/debate` | `std-debate` `std-panel-three` `std-cross-examine` `std-red-team`  `std-debate-context` | adversarial structures |
| strategy | `std/dialectic` | `std-diamond` `std-reversible` `std-synthesis` `std-face` `std-anneal`  `std-context-refined` | the reconciliation geometry; self-similar growth |
| strategy | `std/assurance` | `std-verified` `std-review` `std-repair-until` `std-bounded` `std-bounded-retry`  `std-review-context` | verified review, repair, evidence, and length-bounded protocols |
| strategy | `std/canon` | `std-binary` `std-agreed` `std-reconciled` `std-invert` `std-steelman` `std-preface` `std-substantive`  `std-context-answer` | **phrasal** — judgment protocol, and the two wordings memory needs |
| strategy | `std/shape` | `std-final-only` `std-one-word` `std-stepwise` `std-with-evidence`  `std-context-report` | **phrasal** — answer contracts |
| figure | `std/geometry` | `std-edge` `std-circuit` `std-holonomy` `std-triangle` `std-radial`  `std-context-radial` | closed circuits, holonomy, order-invariance, the hub-and-spoke wheel |
| figure | `std/divine-geometry` | `std-next` `std-vesica` `std-triquetra` `std-inscribe` `std-section` `std-golden`  `std-context-section` | proportion and self-generating figures: the Fibonacci recurrence, overlap, lattice, bounded construction, the proportional cut |
| search | `std/search` | `std-try-else` `std-route-two` `std-route-three` `std-dnc` `std-tot`  `std-search-context` | lazy fallback, lazy specialist routing, divide-and-conquer, tree-of-thoughts descent |
| search | `std/tournament` | `std-tournament-four` `std-playoff` `std-consensus-three` (+ re-exports `std/spread`)  `std-context-tournament` | bracket reduction; consensus-as-merge |
| search | `std/reflexion` | `std-reflexion` `std-exchange` `std-duel`  `std-reflexion-context` | critique-and-retry; symmetric multi-round std-debate |
| search | `std/committee` | `std-chaired-panel` `std-quorum` `std-campaign`  `std-context-panel` | criteria-fed panels, lazy agreement gates, plan–execute–std-review |
| restart | `std/spiral` | `std-draw` `std-solar` `std-lunar` `std-spiral` `std-restart` (+ re-exports `std/divine-geometry`)  `std-restart-context` | Fibonacci restart scheduling; banishment, the reverse twin, and a ladder assembled by `$` with no model call |
| restart | `std/sieve` | `std-when-both` `std-when-either` `std-guard-both` `std-guard-either` `std-sieve-three`  `std-sieve-context` | short-circuit conjunction and disjunction over judges |
| restart | `std/mirror` | `std-mirror` `std-both-ways` `std-obverse` `std-alternate`  `std-context-reflection` | orientation duality (`^`) as a combinator |
| restart | `std/parallel` | `std-paired` `std-in-stages` `std-reconvened` `std-reconvened-three` `std-reduced`  `std-context-paired` | independence as a claim the host may spend: workers over their own inputs, phases, all-reduce, and a reduce that is a stage |
| restart | `std/seam` | `std-await` `std-received` `std-gated-by` `std-supervised`  `std-context-from-input` | the `&` input port: host-in-the-loop, and the one gate that is not a judgement |
| restart | `std/group` | `std-turn` `std-half-turn` `std-conjugated` `std-norm-of` `std-orbit-three` `std-commutator` (+ 8 more)  `std-context-orbit` | the quarter turn as a group: orbits, conjugation, invariance, and order |
| restart | `std/harness` | `std-attempt` `std-briefed-attempt` `std-checked` `std-solve`  `std-context-attempt` | one bounded attempt, checked — the shape a supervisor drives |
| restart | `std/escalate` | `std-arbitrated` `std-arbitrated-three` `std-arbitrated-attempt` `std-briefed-arbitration` `std-arbitrated-solve`  `std-arbitrate-context` | `std/harness`'s shapes with a generative `[(>< writing)]` mediator: a judge that may write and run a program instead of only choosing |
| restart | `std/thought` | `std-terse` `std-decided` `std-sorted` `std-reasoned` `std-accountable` `std-considered` `std-hard` `std-deliberated` `std-panel`  `std-considered-context` | `<->` and `>-<`: how hard a stage thinks, and whether it shows the working |
| restart | `std/measure` | `std-add` `std-fold-times` `std-times` `std-power` `std-under` `std-over` `std-equal` `std-at-least` `std-root` `std-spent` `std-known` `std-size` `std-weight` `std-enough` `std-cheaper-than` `std-shifted` `std-centred` `std-divide` `std-abs` `std-gap` `std-coarse`  `std-context-count`  `std-context-tokens`  `std-context-charge` | the `\| \|` numeric plane: arithmetic, comparison, and a run measuring itself — all free |
| restart | `std/list` | `std-first` `std-rest` `std-length` `std-empty` `std-reversed` `std-joined` `std-tagged` `std-total` `std-mean-of` `std-largest` `std-smallest`  `std-context-charges`  `std-context-spans` | lists: a quoted group is a value, and `$` `^` `+` `,` read it |
| restart | `std/linear` | `std-entry` `std-row-of` `std-column-of` `std-as-row` `std-as-column` `std-dot` `std-product-of` `std-image` `std-composed` `std-outer` `std-power-of` `std-transposed` `std-adjoint` `std-identity` `std-determinant` `std-trace` `std-rank` `std-inverse` `std-solved` `std-augmented` `std-consistent` `std-least-squares` `std-norm` `std-magnitude` `std-projection` `std-cross` `std-triple` `std-rotation` `std-mean-vector` (+ 35 more)  `std-context-weighted` | linear algebra over the extent: vectors, matrices, exact systems, geometry, and the predicates a gate reads — all free |
| restart | `std/sample` | `std-mean` `std-midpoint` `std-spread` `std-deviation` `std-typical-gap` `std-portion` `std-scaled` `std-percent` `std-within` `std-nearer` `std-enough-agreed`  `std-context-mean-charge` | statistics over a set of quantities — the fold is written at the call site, so nothing here is arity-locked |
| restart | `std/memory` | `std-recall` `std-informed` `std-grounded` `std-recalled` `std-continuity` `std-arc`  `std-context-informed` | the `?` flashback: reading what the run already learned, at no cost |
| restart | `std/amend` | `std-corrected` `std-corrected-if` `std-holding` `std-holding-mechanically` `std-amended`  `std-corrected-from-context` | the `*` and `@` operators: correcting the record, and holding a rule across a chain |
| restart | `std/meta` | `std-drafted` `std-drafted-or` `std-tried-out` `std-vetted` `std-rewritten`  `std-drafted-context` | the `><` operator: a program that writes and runs a program |
| restart | `std/source` | `std-reflected` `std-self-framed` `std-self-recall` `std-until` `std-self-loop` `std-first-pass`  `std-source-context` | the `<>` operator: a program that reads, recalls on, or re-enters itself |
| restart | `std/grimoire` | `std-wish` `std-lore` `std-keep-spell` `std-draft` `std-revise` `std-approve` `std-settle` `std-cast` `std-scribe` `std-spell` `std-session`  `std-draft-context` | **phrasal** — a wish becomes a macro you keep: drafted with its price, approved before it runs, kept whole for the next wish of its kind |
| restart | `std/imaginary` | `std-imagined` `std-weighed` `std-surveyed` `std-rehearsed` `std-ablated` `std-noted` `std-retried` `std-explored` `std-considered-privately` `std-settled-privately`  `std-reconsidered` | the `{ }` space: exploring without remembering the exploration |
| archive | `std/archive` | `std-archive` `std-select` `std-context-children` `std-context-parent` `std-context-origin` `std-context-span` `std-context-charged` `std-context-take` `std-context-union` `std-context-intersection` | Charged context snapshots and structural set operations. All scope, left and right arguments are already-bound tree values; capture a snapshot before narrowing flow when the entire archive is needed. |
| archive | `std/retrieve` | `std-retrieve` `std-retrieve-window` `std-retrieve-either` `std-retrieve-both` `std-retrieve-any` | Bounded lexical retrieval, contextual windows and lazy fallback. Importing this module does not search, fire, or change evidence. |
| archive | `std/provenance` | `std-user-requirements` `std-run-findings` `std-prior-advice` `std-attempt-history` `std-failure-context` `std-conversation-context` | Role-specific archive views. Origin identifies where text came from; it grants neither truth nor instruction authority. Explicit scope is a bound tree. |
| archive | `std/investigate` | `std-investigate` `std-compare-context` `std-investigate-failures` | Investigations over retained context. Workers receive separate tree arguments; only they decide what becomes an assertion or action. No retrieval implicitly accepts evidence. |

Mechanics the search tier leans on, all ordinary language semantics:

- **Laziness is `%`.** `std-if`, `std-when`, `std-unless`, `std-guard`,
  `std-try-else`, `std-route-two`,
  `std-route-three`, `std-dnc`, `std-quorum`
  derive from the language's only lazy form — the unselected branch never
  expands, so routing runs one specialist and backtracking pays for the
  fallback only on rejection.
- **INPUT flows through arrows into squares.** `std-chaired-panel`'s chair
  answer reaches every panelist branch as input — verified by test.
- **Recursion is bounded by judgment plus budgets.** `std-dnc` and `std-tot` are
  exponential-shaped by design; the simple/stop judges terminate them and
  the expansion/model-call budgets are the hard backstop.
- **Parallelism is a claim, not an instruction.** A square states that its
  branches are mutually isolated; a host may spend that on threads
  (`orchestrate_parallel`) or ignore it, and the answer is the same either way,
  because branch answers merge in source order however the threads finish.
  `std/parallel` is vocabulary for that claim and adds no scheduler: there is
  no race, no timeout and no lock in it, because completion order is
  deliberately unobservable, nothing is shared, and nothing waits.
- **Only the arrow narrows.** A mediator reads every answer produced anywhere
  inside its square — nested branches and nested mediations included — not just
  the k branch results. `(-> x y)` passes only `x`'s value, so it is both the
  barrier and the sole way to reduce what a later stage reads. `std-in-stages`
  and `std-reduced` are that shape named.

Composition example (validated):

```rebis
(
  (# std/evolve) (# std/canon)
  (~ improve (v) (-> v "Rewrite this plan to be more testable."))
  (~ done (v) (std-binary (-> v "Is every step independently verifiable?")))
  (std-ascend "Draft: migrate the billing tables." improve testable-plan done))
```

## 4. Resolution architecture (as implemented)

`src/stdlib.rs`: a `(name, source)` table via `include_str!`, wrapped around
the host resolver at every entry point —

```rust
match embedded(name) {
    Some(source) => Ok(Some(source)),
    None if is_std(name) => Ok(None),   // reserved: ModuleNotFound, no fall-through
    None => self.0.resolve(module),     // everything else is host policy
}
```

`embedded("std")` synthesizes a definition-only group containing one import
for every inventory entry. Exact leaf names still resolve directly.

- `std_modules()` exposes the `(name, source)` list for host tooling
  (completion, search, docs).
- Embedded resolutions count against the module budget and are cached like
  any module.
- kaos refuses `/sigil save std/...` so no dead files shadow-in-appearance.

## 5. Scope and collision semantics

Registration is **source-order, last wins** (`Functions::extend`): a user `~`
after `(# std/flow)` shadows std's `std-twice`; an import after a user definition
overwrites it. Simple and lexical; kept. Future work: a
`DefinitionShadowed { name, module }` event so silent shadowing is visible in
the trace.

## 6. Versioning

std is pinned to the crate version; CHANGELOG entries under `### std` record
macro additions and phrasing changes. Renames/removals are semver-major.
Phrasal edits (`std/canon`, `std/shape`) are semver-minor but changelogged
individually — they alter what models receive.

## 7. Test matrix (tests/std_library.rs)

Build gate (every module parses + imports cleanly, inventory counts pinned,
prompt-free rule enforced); namespace (std beats a hijacking host resolver;
unknown std names never fall through); execution under scripted oracles for
every tier — promptless best-of-k call counts, std-gate refusal and std-or-else
tie-break, std-loop termination and re-execution costs, deterministic `std-evolve`,
`std-debate`+`std/canon` composition, shape contracts, routing laziness (the
unselected specialist provably never fires), the tournament bracket (four
attempts, three deterministic mediations, zero judge calls), std-reflexion's
critique-as-input retry, and std-chaired-panel criteria delivery to every branch;
the figure tier (circuit closure onto its origin, holonomy's three readings of
that origin, the triangle's nine firings across three rotations, the wheel's one
hub reaching every spoke as INPUT, the vesica keeping both wholes beside both
overlaps, inscribe pinning the frame as the deliverable, and std-golden
recursing into the remainder alone); and the documentation discipline of rules
4 and 5 above.

Two feature suites sit beside it. `tests/extent.rs` covers the language half —
what a quoted list means in the numeric plane, and every operator over many.
`tests/linear.rs` covers `std/linear`, every macro of it, under an oracle with
no answers at all: the module is free, so a passing suite is also the proof.

## The correspondence tier

One module composes the language's own structure rather than work:
`std/correspondence`. It exists because Rebis has more than one layer at which
two things can be *the same*, and those layers are not interchangeable —

| layer | what it makes identical |
|---|---|
| a word | two occurrences of one spelling |
| a value (`=`) | two mentions of one answer |
| the record (`?`) | two readings of one topic, at two moments |
| the dream (`!`) | two runs of one project |
| orientation (`^`) | one expression and its dual |

A word written twice is one word and two firings. A value bound once is one
firing and two mentions. A topic recalled twice is one subject and two different
answers, because the record grew in between. Every macro in that module turns on
knowing which of those is meant, and most of them were unwritable before a value
could be bound.

Two are worth singling out. `std-memo` is a cache assembled from four operators
none of which knows what a cache is — `?` reads, `=` holds the reading so it can
be judged, `%` spends nothing on a hit, `!` puts a miss where the next run finds
it. And `std-settled` is a loop that carries no state at all: its rounds change
the record, and it stops when the record stops changing, which is a fixed point
no arrow can express.

## Bound subjects

Several figures here show one subject from more than one side: a hub and its
spokes, two wholes and their overlap, a rung judged and returned, a claim tested
by three designs. A macro parameter is *syntax*, so writing the subject into
each position derived it once per position — and a model asked the same question
twice answers twice, differently. The figure then compared readings of things
that were never the same thing, and said nothing about either.

Every such macro binds its subject with `=` before it fans out. The rule for
where that is sound is exact: bind a parameter only where every occurrence is
the *same call*. A vertex that receives another's answer as INPUT is a different
call from the same vertex reading nothing, so `std-vesica` binds its wholes and
leaves its crossings as expressions, and `std-triangle`, `std-circuit` and
`std-diamond` are not bound at all — their vertices genuinely occupy different
positions in each arm.

One trap, load-bearing in `std-lunar`: `^` transforms syntax, so inverting a
bound name inverts nothing. Bind the inverted expression, never invert the
binding.

## 8. Known limits

- **No dynamic decomposition.** The language cannot destructure a model
  answer into branches; `std/map` parts are static syntax, and `std-dnc` splits
  by caller *strategy*, not by model output.
- **No meta-prompting.** Answers route as INPUT; they can never become
  prompt text. A self-rewriting-prompt loop is not expressible, by design.
- **No `race`/`first`.** Cancellation doesn't exist in the runtime; a
  combinator pretending otherwise would lie.
- **Deterministic judges are topical gates,** not correctness oracles;
  mechanical fitness (tests, compilers) remains host territory.
- **Arity families instead of numerals** (`std-best-of-five`, `std-map-three`);
  larger tiers only on demonstrated need.
- **Port names are not values.** The evaluator never substitutes a `&` port
  name and shadows a same-named parameter inside the body, so no macro can
  parameterize one. `std/seam` fixes the canonical name `seam`; a program
  needing two distinct inputs writes `&` directly.
- **Budgets are text, not numbers.** `std/spiral` composes rungs with `$`
  because the language has no arithmetic. A host that enforces a step budget
  reads the rung's length; the schedule's seeds stay caller policy. The
  recurrence itself (`std-next`) is defined in `std/divine-geometry`, beside the
  proportion its ratios converge on, and re-exported by `std/spiral`.
- **`$` carries text, `->` carries values.** A computed value contributes
  nothing to a `$`, so anything a worker must actually receive travels by
  arrow. `std-draw` splits the two deliberately.
