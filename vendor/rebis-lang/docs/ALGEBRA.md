# The algebraic structure of Rebis

Cost readability — the claim that a program's price can be counted by
reading it, stated throughout `docs/SPEC.md` — depends on knowing which
rewrites of a program are safe and which change what it does. That is an
algebraic question: does this operator associate, does it have an identity,
is this form the dual of that one. Some of these properties were already
implicit in the interpreter; this file states them explicitly, proves each
one against the actual runtime (not the intention), and points at the test
that keeps the proof honest as the code changes.

Every claim below was checked against `src/agents/mod.rs`'s real evaluator —
not `src/eval.rs`, the pure record calculus used only for deterministic
mediator scoring — using the same `ScriptedOracle` test infrastructure
`tests/conformance.rs` already relies on, so a claim reported here as
"proven" produced the asserted behavior from an actual orchestrated run, not
from reading the code and assuming.

## Scope of the runtime examples

The traces and tests below describe specific evaluator paths. They do not
establish unrestricted equations for effectful programs. Active `@` invariants
observe written arrow boundaries, regrouping can change those observations,
and traces retain routing events. `^` is a syntax involution, not a typed
inverse from `B` to `A` for every `A` to `B` program. For checked categorical
beta/eta and universal-property equations, use the closed `__` core described
in [CATEGORY](CATEGORY.md#executable-bicartesian-closed-core).

## `$` — a monoid

`(agents::mod.rs`'s own comment on `Expr::Concat`): "`$` is the monoid
operation of whatever it is given. Over text it concatenates; over quantity
it adds; over lists it appends, with `'()` as the identity."

- **Associative.** String concatenation, numeric addition, and list
  append are all associative operations independent of Rebis; `$` inherits
  whichever one applies to what it is given, so `($ a ($ b c))` and
  `($ ($ a b) c)` (and the flat `($ a b c)`, which `Expr::Concat` already
  stores as one variadic list rather than a binary chain) all interpolate to
  the same text.
- **Identity.** The empty string for text, `0` for quantity, `'()` for
  lists — folding it into a `$` composition changes nothing.
- **Not commutative.** `($ a b) ≠ ($ b a)` in general — string
  concatenation and list append are not commutative operations, and neither
  is `$` over them. Order matters and is the caller's to choose.

## `->` and `<-` — the same operation, opposite argument order

`run_flow`'s own implementation settles this exactly: `Expr::Forward(a, b)`
calls `run_flow(producer: a, consumer: b, Forward)`; `Expr::Backflow(a, b)`
calls `run_flow(producer: b, consumer: a, Backflow)`. `direction` affects
only the emitted trace event — nothing about which prompts fire, what input
threads where, or what the final answer is.

**`(<- a b) ≡ (-> b a)`** — not merely equivalent in effect, the identical
computation under swapped argument order. Proven in
`tests/conformance.rs::backflow_is_forward_with_its_operands_swapped`:
scripted with the same answers, `(<- "a" "b")` and `(-> "b" "a")` fire the
exact same prompts in the exact same order and produce the exact same
output.

This is also why `docs/SPEC.md`'s own vocabulary for `^` — "the orientation
dual" — is precise rather than poetic: dualizing is not a separate concept
bolted onto arrows, it is asking which of the two identical-up-to-argument-
order forms a given arrow currently is, and switching.

## `->` — a monoid: associative, with `(.)` as its identity

The parser folds a written chain left (`(-> a b c d)` parses to
`(-> (-> (-> a b) c) d)` — `tests/conformance.rs::
arrow_chains_are_left_associative`), but unlike `$`'s left-vs-right grouping
question this one has no observable consequence: `run_flow` routes only the
producer's own top-level answer (`produced.text()`) to the consumer, never
everything fired along the way. A producer that is itself an arrow hands
its own single answer forward exactly the same as a producer that is one
prompt — there is no "everything fired since some start" to accumulate, so
there is nothing for grouping to change.

- **`(-> (-> a b) c)`**: the outer flow's producer is `(-> a b)`, whose own
  answer is `b`'s answer (by the same rule, one level down). `c` receives
  exactly `b`'s answer.
- **`(-> a (-> b c))`**: `a` runs, hands its answer to the inner flow, whose
  producer is `b`; the inner flow's own answer is `b`'s answer. `c` receives
  exactly `b`'s answer — the same value, reached the same way.

Proven in `tests/conformance.rs::arrow_composition_is_associative`: same
three scripted answers, both groupings, and `c`'s received prompt text is
identical between them — `assert_eq!`, not merely a structural equivalence
of the parsed `Expr`.

**`(.)` is the identity.** `Expr::Identity` fires nothing and answers with
exactly `input`, `None` included — `run_identity`'s entire body is
`output: input.map(...)`. `(-> a .) ≡ a` and `(-> . a) ≡ a` for every `a`,
proven in `tests/conformance.rs::arrow_has_a_real_identity`: routing through
`(.)` on either side reproduces the bare program's own prompts and output
exactly, including the case where nothing precedes `(.)` at all — the
absence of a value survives the hop as `None`, not as an empty string, which
is what makes the identity law hold in the fully general case and not just
when something already produced text.

Together this makes `(->, (.))` a genuine monoid on Rebis programs — the
same structure `$` already has (associative, identity), acting on running
programs instead of on values.

**Practical consequence**: `(-> a b c)` associates however it is grouped,
so a caller never has to choose a grouping to get a particular routing
behavior — but this also means an arrow chain cannot express "let a later
stage see everything a whole prior subgraph produced," only "see what the
stage immediately before it answered." A `[]` mediator square remains the
tool for gathering several independent answers into one; `(.)` used as a
square's mediator (`src/std/parallel.rebis`'s `std-reduced`) is how that
gathered value then threads forward through `->` for free, with no
mediation call.

## `^` — an involution over the whole tree

`syntax::invert_syntax`'s own doc: "This transformation is involutive:
applying it twice returns the original expression." Confirmed structurally:
`Expr::Invert(inner) => inner.as_ref().clone()` is `invert_syntax`'s own
literal cancellation rule when it is asked to invert an already-inverted
expression, and `Expr::Forward(l, r) => Expr::Backflow(invert(l), invert(r))`
/ the mirror rule for `Backflow` recurse through the entire tree, exchanging
every arrow's orientation while leaving text, symbols, imports, `$`, `?`,
numeric quantities, and macro definitions fixed (documented per-variant in
`invert_syntax`'s own match, and exercised by
`tests/syntax_edge_cases.rs`/`src/syntax.rs`'s own test module — e.g.
`syntax_inverter_parses_formats_and_is_involutive`,
`syntax_inversion_dualizes_every_structural_orientation`).

`^(^(E)) = E` for every `E` — this makes `^` a group of order 2 (together
with the identity, "do nothing") acting on the set of Rebis syntax trees,
generated by the single involution "exchange every arrow's orientation."
Combined with the `<-`/`->` identity above: `^` applied to a single arrow is
exactly "swap its two operands" — `invert_syntax` is what lets a whole
*program*, not just one arrow, be swapped this way in one operation.

Calls are the one deferred case: `invert_syntax` cannot see through a macro
name to the arrows inside it, so `Expr::Call{..}` wraps itself in
`Expr::Invert` rather than guessing, and the runtime (`run_invert`) expands
the call first and dualizes the *result* — `docs/SPEC.md`'s own comment on
this: "Preserve a deferred inverter so the runtime can expand the macro
before taking its dual." The involution law still holds once expansion
happens; it simply cannot be checked at parse time for an unexpanded call.

## `[]` — branches form an unordered, isolated set

`run_square`'s own comment, stated twice in the source (once at the
dispatch site, once on `Expr::Square` itself): "Square branches are
semantically unordered and mutually isolated" — each evaluates against its
own branch-scoped definition table and, under a shareable oracle, a
snapshot of the record, so no branch can observe another's answer or
intermediate state. What changes with branch order is bookkeeping, not
content: the *set* of answers the mediator receives is the same regardless
of how the branches were written, and their labeling (`RESULT 1`,
`RESULT 2`, …) tracks *position*, not identity — permuting two branches
permutes which label their answers carry, not what those answers are.

This is weaker than a full commutativity law and deliberately stated that
way. A **symbol** mediator (`resolve_mediation`, deterministic, no model
call) picks the answer with the lowest round-trip holonomy against the
mediator's own tokens, computed per-answer independently of position — so
which answer wins is order-independent *except at an exact tie*, where
"ties resolve to source order" makes the pick position-dependent by
definition. A **prompt** mediator is a real model call handed the answers
as labeled `RESULT n` blocks in source order; nothing in the language
prevents a model from being influenced by which position an answer arrived
in, so order-independence there is a property a *fair* judge should have,
not one this document can certify a specific model has.

## `?` and `!` — read and write, not yet given algebraic treatment here

`(? topic)` reads the record and fires nothing (`docs/std/memory.rebis`'s
own doc: "A flashback is always zero firings"); two identical recalls with
nothing kept between them answer identically, since nothing wrote to the
record in between — an idempotence that follows trivially from `?` being a
pure read, not stated as its own law here because it needs no proof beyond
that. `(! a)` keeps `a`'s answer by appending to `self.kept`
(`run_dream`) — keeping the same value twice appends it twice, not once, so
`!` is *not* idempotent in the set-membership sense; whether that should
change, and what recall's own broadening-by-co-occurrence does with a
duplicate entry, is open and not resolved by this document.

## Structural context values

`?< ... >` is a pure read of an immutable archive snapshot. Text selectors
preserve whole matching nodes; nested selectors receive that selected scope.
Sibling results use ordered union, so repeated identical nodes appear once,
but ordering still matters to `(take n)` and bounded rendering. The union is
not interchangeable with an unordered set when observing order.

`children` and `parent` preserve tokens, charges and provenance. They are not
general inverses: leaves have no children, and parent deduplicates ancestors.
A parent cannot cross an entry root. `=` and `->` preserve the `Value::Context`
carrier; converting to text is an explicit rendering boundary. These operations
have zero model-call cost but consume bounded traversal work. See the
[selection tests](../tests/context_select.rs) and normative [SPEC](SPEC.md).

## `</>`, `%?`, `?#` and `` ` `` — laws the runtime pins

Each law below is exercised by `tests/close_rescue_items_quasi.rs` against the
real interpreter.

- **A close is a right zero within its boundary.** `(A (</> B) C)` ≡
  `(A (</> B))`: nothing after a close runs, so anything appended after one is
  unobservable. Inside a space the zero stops at the brace:
  `(-> {(</> B) C} D)` ≡ `(-> B D)`.
- **A space catches exactly one level.** `{(</> B)}` answers what `B`
  answers; `{…}` is the close's unit.
- **Rescue is left-biased choice.** `(%? A B)` ≡ `A` whenever `A` answers; so
  `(%? A (%? B C))` and `(%? (%? A B) C)` run the same attempts in the same
  order and answer the same, and `%?` is associative up to what the repair of
  a repair reads as its input. `(%? A (.))` answers `A` or `A`'s failure.
- **Items are idempotent on their own rendering.** Interpolating `(?# t)`
  renumbers its items one per line, and reading that text again yields the
  same items.
- **A backtick with no holes is a quote.** `` `A `` ≡ `'A` when `A` contains no
  `,name` bound in scope; the dual passes through both: `(^ (^ `A))` ≡ `` `A ``.

## What this changes going forward

Most of this document states properties the interpreter already had. One
did not: `->`/`<-` used to route `answers_since` a shared start — everything
fired since the producer began, not merely its own answer — which made
`->` provably *not* associative and left it with no identity at all. That
routing was rewritten (`run_flow` now routes `produced.text()`, the
producer's own top-level answer) so that `->` is a genuine monoid instead,
with `(.)` as the identity a caller can write. Nothing was kept under a
second glyph for the old behavior — a caller who wants a later stage to see
several independent answers gathers them explicitly with a `[]` mediator,
which is what `[]` is for.

The properties are stated here, proven against scripted runs rather than
asserted from reading, and guarded by tests
(`backflow_is_forward_with_its_operands_swapped`,
`arrow_composition_is_associative`, `arrow_has_a_real_identity`, plus the
pre-existing involution and left-associativity tests this file cites) that
fail loudly if a future change to `run_flow`, `invert_syntax`, or
`run_square` breaks one of them.
