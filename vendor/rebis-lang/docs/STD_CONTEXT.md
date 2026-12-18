# Context applications in the standard library

The library contains 47 embedded modules and 400 macros. All 40 existing
modules expose a context API, and four new modules provide reusable archive,
retrieval, provenance and investigation operations. Imports only define macros;
they neither search nor call a model. [STD_API](STD_API.md#context-application-apis)
documents every argument and callback, and [SPEC](SPEC.md#structural-context-selection)
defines the underlying `?< ... >` operator.

## Capture once, refine explicitly

```rebis
((# std/archive) (# std/retrieve)
 (= archive (std-archive)
   (= relevant (std-retrieve archive "retry queue" 8)
     (std-context-children relevant))))
```

`std-archive` captures the incoming tree, or the retained archive's entry roots
when no tree is flowing. Capture it before an arrow narrows the context if later
stages need that wider scope. Every scope argument in the structural APIs must
be an **already-bound tree**. Bind a nested selection before passing it to another
helper. Helpers assert `(within scope)`, so missing bindings, text and syntax
values are errors. An explicit bound scope overrides the incoming flow; the library never
silently resets a selection to the whole archive.

Bindings preserve complete immutable selections, including charge, origin,
entry identity, occupied token spans and byte positions. Later appends do not
change a captured snapshot. `$` and `+` render bounded excerpts at a text boundary;
their rendering does not replace the tree stored in its binding. Passing a tree
to a worker preserves it until that worker explicitly renders or transforms it.

Queries match all distinct, case-insensitive lexical tokens within the same
selected node. They are not phrases, substrings, semantic similarity or regular
expressions. Query matches use the operator's deterministic rank, then newest
entry and token position. `take` keeps that order. Sibling branches concatenate
their ordered results and deduplicate identical nodes; they do not globally
rerank the combined result.

## The four dedicated modules

| Module | Applications | Main entry points |
|---|---|---|
| `std/archive` | Capture and reuse a tree; inspect children and parents; filter and combine selections | `std-archive`, `std-select`, `std-context-children`, `std-context-parent`, `std-context-origin`, `std-context-span`, `std-context-charged`, `std-context-take`, `std-context-union`, `std-context-intersection` |
| `std/retrieve` | Bounded retrieval, alternative queries, contextual windows | `std-retrieve`, `std-retrieve-both`, `std-retrieve-any`, `std-retrieve-either`, `std-retrieve-window` |
| `std/provenance` | Separate user requirements, output, advice, speculative attempts and failures | `std-user-requirements`, `std-run-findings`, `std-prior-advice`, `std-attempt-history`, `std-failure-context`, `std-conversation-context` |
| `std/investigate` | Incident diagnosis, comparing subjects, investigating failed attempts | `std-investigate`, `std-compare-context`, `std-investigate-failures` |

`std-retrieve-any` combines two query branches and applies one global limit
after deduplication. `std-retrieve-both` requires both queries in the same node.
`std-retrieve-either` evaluates its alternative only when the first selection
is empty. Invalid selectors, missing bindings and exhausted budgets propagate
as diagnostics; they do not trigger the alternative. A failed structural
operation in a binding skips its dependent body, so a worker is not called with
a fabricated empty tree. Ordinary absent evidence retains its existing cache
semantics. Independent later sequence stages follow the usual language rules.

`std-retrieve-window` descends one Fibonacci level, matches there, widens to
the parent and deduplicates recovered parents. A query whose terms straddle
children can fail at that scale; use `std-retrieve` to search the wider node.
Leaves have no children. Navigation respects entry boundaries. Set intersection
keeps the descendant when an ancestor and descendant overlap. Set union removes
identical nodes but can retain overlapping ancestors and descendants.

Origin is provenance, not truth or permission. `std-run-findings` returns
ordinary generated output; it does not certify that output as an observation.
The host decides which chat and tool entries it supplies. `std-conversation-context`
combines the user branch followed by the assistant branch, rather than reconstructing
chronological dialogue. Other origins, including `trace` and `prompt`, remain
available through `std-context-origin`.

## Exact measurements for decisions

`std/measure` exports `std-context-count`, `std-context-tokens`, and
`std-context-charge`. `std/list` exports ordered `std-context-charges` and
`std-context-spans` vectors. `std/linear` provides `std-context-weighted` for
the dot product of a caller's weights and per-node charges; vector lengths must
agree. `std/sample` provides `std-context-mean-charge`, the exact mean total
charge per selected node. An empty mean is a division-by-zero diagnostic.

These wrappers use five native numeric crossings:

```rebis
(= tree ?< (origin input)>
  |([context-count] tree)|)
```

| Crossing | Exact result |
|---|---|
| `[context-count]` | Number of selected nodes |
| `[context-tokens]` | Sum of occupied lexical token counts, including whitespace |
| `[context-charge]` | Sum of node charges |
| `[context-charges]` | Vector of charges in selection order |
| `[context-spans]` | Vector of occupied token counts in selection order |

Each crossing requires exactly one tree operand: a bound tree, `(.)` for an
incoming tree, a literal selection, or a pure macro expanding to one of these.
An arbitrary computed expression must be evaluated and bound first. The numeric
crossings never execute prompts, obtains, imports or generated programs in their
operands. Empty selections yield zero totals and empty vectors. Overlap is
counted per selected node: selecting both parent and child counts their shared
tokens twice. Charge is a retrieval weight, not probability or confidence.

The readings use full node metadata, so truncation in a displayed excerpt does
not change their values. Each observation shares the host's `context_visits`
budget with its operand traversal. Node and nesting limits still apply. Every
separate selection or observation gets its own work budget; this is not a
cumulative per-run quota. Runtime model-call and macro-expansion limits bound
the surrounding strategies. No helper changes a host limit.

`std-spent` now counts actual oracle starts, including refused and failed
attempts. Free context selection, bindings, recall, dreams and numeric readings
do not increase it. It observes the current execution scope's events: an isolated
parallel branch sees its own calls; the parent sees branch calls after merging.

## An incident investigation

The shipped [std-context-investigation example](../examples/std-context-investigation.rebis)
imports the shared retrieval and investigation APIs. The worker receives findings
and user requirements as separate trees, narrows failures within the findings,
and submits one model request with exact selection counts and provenance.
It runs without network access under the test oracle. Real model use requires
the host to have supplied relevant history.

Keep computed callback values explicit. A macro used inside `$` contributes
text; that position does not evaluate arbitrary nested work. Bind the result of
a worker before handing it to a critic or another transformation. The context-orbit and
restart strategies follow this rule when reusing judged or transformed values.

`std/context`, `std/memory`, and `std/imaginary` retain their evidence policies.
Selecting archive text never accepts it as evidence or creates a dream. A space
or `std-forgotten` can suppress evidence and plane-memory crossings, while its
retained output remains searchable as `imagined-output`. None of these macros
deletes the archive or undoes host side effects.

## Integration by module

The following APIs use each module's existing strategy and callback conventions.
Model costs come from those callbacks; selection adds no model calls.

| Existing module | Context API |
|---|---|
| `std/amend` | `std-corrected-from-context` |
| `std/assurance` | `std-review-context` |
| `std/canon` | `std-context-answer` |
| `std/category` | `std-context-join` |
| `std/committee` | `std-context-panel` |
| `std/context` | `std-context-briefed` |
| `std/control` | `std-if-context` |
| `std/correspondence` | `std-shared-context` |
| `std/debate` | `std-debate-context` |
| `std/dialectic` | `std-context-refined` |
| `std/divine-geometry` | `std-context-section` |
| `std/escalate` | `std-arbitrate-context` |
| `std/evolve` | `std-evolve-context` |
| `std/flow` | `std-context-apply` |
| `std/gate` | `std-gate-context` |
| `std/geometry` | `std-context-radial` |
| `std/grimoire` | `std-draft-context` |
| `std/group` | `std-context-orbit` |
| `std/harness` | `std-context-attempt` |
| `std/imaginary` | `std-reconsidered` |
| `std/linear` | `std-context-weighted` |
| `std/list` | `std-context-charges`, `std-context-spans` |
| `std/loops` | `std-context-loop` |
| `std/map` | `std-map-context` |
| `std/measure` | `std-context-count`, `std-context-tokens`, `std-context-charge` |
| `std/memory` | `std-context-informed` |
| `std/meta` | `std-drafted-context` |
| `std/mirror` | `std-context-reflection` |
| `std/parallel` | `std-context-paired` |
| `std/reflexion` | `std-reflexion-context` |
| `std/sample` | `std-context-mean-charge` |
| `std/seam` | `std-context-from-input` |
| `std/search` | `std-search-context` |
| `std/shape` | `std-context-report` |
| `std/sieve` | `std-sieve-context` |
| `std/source` | `std-source-context` |
| `std/spiral` | `std-restart-context` |
| `std/spread` | `std-best-context` |
| `std/thought` | `std-considered-context` |
| `std/tournament` | `std-context-tournament` |

## Audit changes and regression coverage

- Corrected the library inventory and checked unique exports, definition-only
  imports, parameter documentation, prompt-free structural modules and combined
  typechecking.
- Corrected `std-spent` to count oracle starts instead of all trace records.
- Bound `std-restart` attempts once so the returned attempt is the one judged;
  only rejected attempts are distilled for the next rung.
- Bound intermediate values in `std-context-orbit`, ensuring repeated actions
  consume actual prior results even when a callback uses `$`. Existing
  std-orbit-three/four retain their syntax-transformation semantics.
- Repaired stale cost comments, the phrasal-module count and archive-versus-evidence
  descriptions. Updated grimoire generation guidance and versioned its phrasing
  in the changelog.
- Added deterministic runtime cases for every existing module's context API,
  origin separation, lazy fallbacks, errors, scope reuse, navigation, exact
  readings beyond excerpt limits, callback costs and bounded observations.

These are execution and semantic regressions, not retrieval-quality benchmarks.
The Fibonacci representation does not itself establish better retrieval quality.
