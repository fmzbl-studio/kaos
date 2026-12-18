# Closing the language

A plan to make Rebis a complete Lisp **without adding an operator**.

Status: **phases 0–5 are built and green; phase 6 is partial.** Hygiene shipped
ahead of the plan (§0). The phase 2 blocker was resolved the way §6.2
recommended — the application reading moved to `normalize` — and phases 2, 3, 4
and 5 followed. Phase 6's `std/list` ships the operations that work; `map`,
`fold` and `filter` do not, for a reason nobody anticipated (§0c).

**The operator count is still 22 and the token set is unchanged.**

---

## 0. Done: hygiene

Listed here as R10 — "the only real threat to the zero-operator claim", because
`gensym` would have been the twenty-third operator. It was not a risk. It was a
live defect in the shipped library:

```rebis
(= before "NINETY-NINE"
   (std-cheaper-than 5 ("work") ($ "caller sees: " before) ("rejected")))
```

asked the model `caller sees: 1`. `std-cheaper-than` binds `before` in its own
body and substitutes the caller's expressions inside that scope, so the caller's
binding was replaced by the run's private call count — silently, with no
diagnostic. **14 std modules and 8 collection modules** contained macros binding
with `=`; every one carried the same trap, which made a library macro's internal
names part of its public contract.

Fixed by renaming in the expander, per §2's rule and with no new operator. A
name the body writes is renamed per expansion; a name arriving as an argument
keeps the caller's spelling. In Rebis the two are already distinguishable,
because a parameter reaches a quoted body through `,` and a written name does
not — so one line (`Expr::Unquote` is opaque to the pass) is simultaneously what
keeps substitution working and what makes hygiene correct.

Two exemptions: **`it`**, so an anaphoric macro still works — the one form whose
contract is that a name crosses the boundary — and **parameter names**, which
are substitution sites rather than bindings. Bindings inside a nested quote are
left alone; a template being *produced* belongs to whoever runs it.

The renaming is invisible. The mark is `\u{1}`, which no source can contain, and
`syntax::source_name` strips it at the formatter, the mandala, diagnostics, the
trace and the record. Auditability is the product, and a record full of
`before\u{1}7` would have cost more than the capture it prevents.

`tests/hygiene.rs`, 9 tests. No library source changed — the whole point of
fixing it in the expander is that 153 macros were repaired at once.

**Consequence for the plan:** anonymous `~` (phase 5) is no longer gated on an
unanswered hygiene question, and the zero-operator claim now has its one real
threat retired.

---

## 0b. Done: phases 0 and 1

**Phase 0 — `Value`, behaviour-preserving.** `src/value.rs`, and the migration
of `NodeResult.output` and `Engine.ports` from `String` to `Value`. The public
`Orchestration.output` stays `Option<String>`, rendered at the boundary, so
kaos was not touched at all — which is what behaviour-preserving should mean.
All 380 tests passed with **no test file edited**, which is the phase's whole
discipline.

**Phase 1 — syntax becomes a value.** Everything the plan asked for:

| probe | before | now |
|---|---|---|
| `'()` | parse error, `empty group` | the empty list |
| `(= p '("hi") p)` | `UnboundValue` | binds the syntax |
| `($ "list=" '(1 2 3))` | `"list="` | `"list=(1 2 3)"` |
| `(= p '(-> "one" "two") (p))` | `UndefinedMacro` | **runs the two-stage arrow** |

So `eval` exists, and it took no operator: a name bound to syntax, called.

The empty list is dispatched by position — legal in quote position, still an
error everywhere else, because everywhere else it means nothing. No new glyph.

`'<>` is the program as data; `<>` alone still runs. "Run me" and "here I am",
which is the distinction `'` already draws.

**The provenance rule holds and is tested.** `(= p "(\"hi\")" (p))` is still
`UndefinedMacro`, and a model's answer bound and called does not execute — so
the prompts a run can produce stay bounded by what was written plus what was
paid for. Cost readability survives `eval`, enforced by which constructors
exist rather than by a rule someone has to keep.

`tests/syntax_values.rs`, 16 tests, including the adversarial form: every
producer of text the language has — a model's answer, a recall, an obtained
input, an assembly — is bound and called, and none of them execute.

`><` turns out to already BE the earned constructor: it fires, parses the
answer, and runs it. So the rule is not "there is no path from text to
structure" but "the one path costs a firing and is visible on the page", which
is the stronger and more honest statement. `'(>< …)` holds one unfired, by the
same rule as `'<>`.

Two real bugs surfaced and were fixed:

- **The hygiene pass renamed a `Bind` but not a `Call` to that name.** Harmless
  while a call name could only be a macro; wrong the moment a call could reach
  a binding.
- **The canvas could not draw the empty list** (I4). Fixed by passing the
  parent down the render walk, so the canvas position-dispatches `'()` exactly
  as the parser does — rather than widening `Compose`'s arity, which would have
  let the canvas build a bare `()` no parser accepts.

### And what running the library found

`kaos-core/tests/collection.rs` checks that every module parses and that its
imports resolve. It was green while three real defects sat in the tree, because
**parsing is not running**. Invoking all 317 macros at their own arities found:

1. **A stack overflow at the default budget.** R9, and worse than the plan
   guessed. The expansion budget bounds how MUCH a program re-enters itself; it
   does not bound how DEEPLY that sits on the Rust stack. `("work" <>)` at the
   default 256 expansions is 256 nested interpreter frames — measured fine at
   120, `fatal runtime error` at 256. The existing test passed only because it
   set a budget of 3, which masked it for as long as it existed.

   The first fix — one guard in the interpreter, limit 96 — was wrong twice
   over, and the challenge *"why cap it at 256, that's not a real lisp"* was
   right on both counts.

   **It guarded one path of three.** `quantity()` and `interpolate()` recurse on
   the Rust stack independently, so a numeric macro still overflowed at a depth
   the interpreter's own guard would have caught. All three now share one
   counter.

   **And a cap is not the answer; a stack is.** 96 was below the documented
   expansion budget of 256, so a program could never spend the budget it was
   promised, and the ceiling it actually hit was one nobody had written down.
   The limit is now a [`RuntimeLimits`] field like every other budget: the
   default is sized for the smallest stack a caller might have (measured: 2 MiB
   holds 128 interpreter frames), and **kaos runs the interpreter on 256 MiB
   with a limit of 32768**, reaching a thousand levels of non-tail recursion.
   Tail positions were already trampolined and cost no frames at all.

   That is the real-Lisp answer: every Lisp charges a frame for non-tail
   recursion, and every Lisp implementation runs on a stack far larger than a
   thread's default. What was missing was the stack, not the cap.

   A third instance of the same class turned up while fixing it: the PARSER
   declared `MAX_SYNTAX_DEPTH = 256` and overflowed at 256, having been measured
   safe only to 200. Lowered to 128, with margin, for the same reason — a limit
   declared above what the stack can honour is not a limit but a crash with a
   number written next to it.

2. **`archetypes/spirit` called `std-try-else` without importing `std/search`.**
   A missing import, invisible to a static check that only resolves the imports
   a module *declares*.

3. **Five macros in `source/self` ran the program instead of reading it.**
   `(-> <> "describe it")` puts `<>` in an arrow's input, so it RUNS — and since
   the program contains the macro, it ran itself until the runtime stopped it:
   47 model calls and no answer, from macros each documenting one call. The
   interpolated form `($ "describe it" <>)` reads the text and fires once, which
   is what every one of them meant.

Two more, in the examples, which nothing checked at all:

4. **`examples/orbital-observatory.rebis` had not parsed** since the `&` form
   changed under it. A committed, documented example that could not run.
5. And once it parsed, it called a macro through an import chain that had gone
   stale.

Now covered: `tests/examples.rs` in the language (parse and reparse, which
needs only the parser) and `kaos-core/tests/library_runs.rs` here (running,
which needs the collection). Five defects a static check could not see is the
argument for both.

---

## 0c. Done: phases 2–5, and where phase 6 stops

**Phase 2's blocker resolved as recommended.** `parse_group` still reads a
group headed by a symbol as an application; a QUOTED one no longer does, and
`normalize` — which already converted `(,op ,x)` at expansion — became the only
place the conversion happens. The change was contained to one function
(`unapply`) plus making `normalize` treat a nested quote as data, and **435
tests passed unchanged**, because the machinery it defers to was already there
and already trusted.

**Phases 2–5, all built:**

| | |
|---|---|
| `$` over lists | append, `'()` the identity |
| `^` over lists | reverse, still an involution |
| `+` over lists | the framing reaches each element |
| `,` in a parameter list | gathers; arity becomes a floor |
| `,` at a call site | spreads into arguments or branches |
| `[count]` `[empty]` | read a list as readily as branches |
| `[same]` `[less]` `[more]` over text | free, where they cost two calls and returned `InvalidCondition` |
| `~` without a name | a lambda value, applying in both planes |

`car` and `cdr` are two library macros written with `(a ,more)`. Nothing
above added a token.

### Where phase 6 stops, and why it is not what the plan expected

`std/list` ships eleven macros. **`map`, `fold` and `filter` are not among
them**, and the obstacle is one this plan never named.

Building a list compositionally means consing onto a result:
`($ (f head) (map f tail))`. That asks `$` whether its second operand is a
list — and **`$` interpolates its operands rather than running them**. That is
load-bearing: a text constant is a macro whose body is a prompt, and `$` reads
it without firing. So `$` cannot see that `(map f tail)` is *going to* produce
a list; it sees a call, falls back to text, and fires.

Lifting a lone scalar so `($ 1 '(2 3))` would cons was tried and reverted: it
makes `($ "list=" '(1 2 3))` append instead of interpolate, and writing a list
into a prompt is much the commoner thing.

So the remaining gap is **a decision about `$`'s evaluation strategy**, not a
missing operator — and changing it would touch what every text-plane program
costs. That is worth deciding deliberately rather than in passing.

**Decided: leave `$` alone.** See `SPEC.md`, "`$` does not run its operands".
The fold-mediator option was tried and does not cover the cases — attempting
`map`/`fold`/`filter` runs into two obstacles past `$` (a bound syntax value is
applied in tail position; `[empty]` over a gathered parameter does not gate), so
the gap is not one decision away. Position dispatch stays available to anyone who
brings a program that wants it and a measurement of what it does to every
text-plane program's price.

Everything else the plan predicted held: variadics came free with `,`, lambda
came free with the value kind, and the zero-operator claim survived intact.

`tests/lists.rs`, 16 tests.

---

## 0d. Done: the extent, and what it says about the phase-6 gap

The numeric plane's values became **one quantity, or many**: a quoted list there
is a vector and a list of those is a matrix, which is linear algebra out of the
operators that were already here. Two of its consequences belong in this
document.

**The phase-6 gap is a text-plane gap, and it stays exactly where it was.**
Inside `| … |` a written list's elements are quantity forms rather than inert
syntax — nothing there costs anything to evaluate — so `'(x ([sum] a b))` builds
a list out of computed parts, which is the thing `$` cannot do in the other
plane. That is not `$`'s evaluation strategy changing: it is the other plane
never having had a reason to interpolate rather than evaluate, because nothing
in it fires. `$` outside the boundary appends and interpolates precisely as
before, and the decision recorded above stands untouched.

**Two bugs in the `,` machinery surfaced, and both are fixed.** They were latent
because nothing before this held a list of quoted lists.

- **Spreading happened twice.** `expand_call` spread a written `,` and `apply`
  then spread again for a gathering parameter, so `(std-first ,m)` on a matrix
  flattened its rows into loose numbers. Spreading now happens once per operand,
  in `apply`, which owns both requests for it.
- **Hygiene skipped a comma.** `freshen` left every depth-zero `,name` alone on
  the grounds that it is a parameter hole — true unless the body bound that name
  itself, in which case the comma pointed at a name nobody had bound and spread
  nothing, silently. A comma over a body's own binding now follows the rename.

`tests/extent.rs` (26 tests) and `tests/linear.rs` (22) cover the language half
and the `std/linear` half.

---

## Current extension: charged context values

The runtime now includes `Value::Context` alongside text and syntax.
`?< ... >` creates immutable Fibonacci subtree selections; bindings, identity
and arrows retain them, while interpolation renders bounded excerpts.
This is implemented, including host run/chat archives, and its contract lives
in [SPEC](SPEC.md#structural-context-selection). The string-only runtime quoted
in the following historical finding describes the starting point, not the
current implementation.

## 1. The finding

Five capabilities are missing: lists as data, variadics, anonymous
abstraction, `eval`, and free predicates over text. Probing the runtime shows
they are not five gaps. They are one:

```rust
struct NodeResult {
    concept: Concept,
    output: Option<String>,   // ← every value in Rebis is a String
}
```

The value domain is text. That single fact explains every measurement:

| probe | result | why |
|---|---|---|
| `\|([count] (1 2 3))\|` | `1` | `(1 2 3)` is an application, not data |
| `\|([sum] ,xs)\|`, `xs = (1 2 3)` | `UndefinedMacro { name: "1" }` | it tried to *call* `1` |
| `($ "list=" '(1 2 3))` | `"list="` | quoted syntax renders to nothing |
| `(= p '(1 2) p)` | `UnboundValue { name: "p" }` | `=` binds strings; quote makes none |
| `(~ (v) …)` | parse error, `expected function name` | no anonymous form |
| `(% ([same] "a" "a") …)` | 2 model calls, `InvalidCondition` | `same` is numeric-only; text fell through to a model |

`'` and `<>` already *produce* syntax. The runtime discards it. Everything
Lisp does downstream of lists is missing because the one value kind that would
carry a list does not exist at runtime.

**So the work is not five features. It is one value kind and its consequences.**

### And one thing nothing can be built without

Probing further turned up a prerequisite that outranks everything else here:

```
'()      →  parse error, "empty group"
([M])    →  parse error, "a mediator square needs at least one branch"
($ )     →  parse error, "a `$` composition needs at least one operand"
```

**Rebis has no empty list.** The parser refuses an empty group in every
position but one — `(~ f () 1)`, a zero-parameter macro, is legal.

Without `'()` there is no base case, so **no list recursion terminates**. Not
`length`, not `map`, not `filter`. And `([count] ,xs)` on an empty list is a
refused mediator rather than `0`, so the emptiness test fails from the other
side too.

This is not a nicety to schedule late. It is the floor, and it lands in
phase 1.

---

## 2. The design rule

> No new operator. No new `Expr` variant. One new value kind, and every gap
> closes from the operators already there.

Rebis's premise is that each operator has **one** abstract meaning, and the
plane it is written in decides what that meaning becomes. There are two planes
today. A syntax *value* is not a third plane — it is a third thing the existing
meanings can apply to, and in every case the meaning already determines the
answer:

| operator | abstract meaning | text | numeric | **syntax** |
|---|---|---|---|---|
| `$` | the monoid operation | concatenate | add | **append** |
| `^` | involution | orientation dual | negate | **reverse** |
| `+` | framing reaches everything inside | prepend to each prompt | shift each quantity | **prepend to each element** |
| `[M]` | many converge to one | mediate | fold | **`[count]` — and nothing else** |
| `'` | this is syntax, not work | — | — | **produces the value** |
| `=` | name one value | binds text | binds a quantity | **binds syntax** |
| `<>` | the program itself | its text | its size | **the program as data** |
| `><` | a prompt whose answer is a program | — | — | **the only text → syntax constructor** |
| `,` | a list goes here | splice into arguments | splice | **gather arguments into a list**, in parameter position |
| `%` `?` `!` `*` `@` `->` `#` `&` `&:` `{ }` `( )` `~` | | | | unchanged |

Four operators gain a genuinely new reading (`$`, `^`, `+`, `,`). Three change
what they carry (`'`, `=`, `<>`). One becomes load-bearing for the cost
invariant (`><`). Fifteen are untouched, and the token set does not grow.

`,`'s second reading is the one worth stating twice, because it is where
variadics and `car`/`cdr` both come from. Its meaning is *a list goes here*; the
position says which direction it points. At a call site it **spreads** a list
into argument positions — which it already does, 1068 times across the library.
In a parameter list it **gathers** argument positions back into a list, which is
today the clean error `function parameters must be symbols`.

### There is no `car` and no `cdr`

An earlier draft of this plan put `[first]` and `[rest]` in the mediator slot.
That was wrong, and `[rest]` was wrong in a way worth recording: **`[M]` means
many converge to one**, and `[rest]` returns many from many. No mediator in
either plane does that — `[sum]`, `[max]`, `[gematria]`, `[count]` all collapse.
Putting `[rest]` there would have widened `[M]`'s meaning to "does something to
branches", which is the end of it being atomic.

`[first]` was defensible — selection *is* convergence, and `[max]`/`[min]`
already prove a mediator may choose rather than combine. But it is not needed
either, because **the language already destructures, at the binding site**:

```rebis
(~ std-first (a ,more) a)
(~ std-rest  (a ,more) more)
```

Macro parameter binding is Rebis's destructuring mechanism and always has been.
Given `,` in parameter position, `car` and `cdr` are two one-line library macros rather
than two language primitives — and the crossing set collapses from four names
to one, `[count]`, which already exists in the numeric plane.

This is the difference between a Lisp that has car and cdr as axioms and one
where they are consequences. The second is the one this language is trying to
be.

**`/` gets no syntax reading, and this plan does not invent one.** Its meaning
is *interpret under a regime* — a model in the text plane, a modulus in the
numeric one. Over a sequence the candidates (every nth, partition into groups)
are conveniences, not that meaning. A forced reading is how an operator stops
being atomic. `/` continues to route the execution of a syntax value and
nothing more.

### Why this is not type dispatch

Dispatch stays positional. Numbers are **not** given a value kind: a quantity
crossing out is still its decimal text, and a numeral crossing back in still
reads as itself — SPEC property 3, and the reason `|($ n 1)|` composes with
`(= n …)` at all. `Value` is `Text | Syntax`, never `Text | Number | Syntax`.
Syntax earns a kind because it is the one thing that *cannot* be reconstructed
from its rendering: text → syntax is exactly the step that costs a firing.

---

## 3. The invariant that decides the `eval` question

Rebis's claim is **cost readability**: one written prompt is one firing, and you
can count a program's price by reading it. An unrestricted `eval` destroys
this — a program could assemble prompt text at runtime and run it, and the page
would no longer tell you what it costs.

The value kind resolves it structurally rather than by prohibition:

> **Text may fill a hole in syntax. Text may never become structure.**
>
> `Value::Syntax` has exactly two written constructors — `'` and `<>` — and one
> earned constructor, `><`, which fires. Interpolation puts text into *operand*
> position only. No path turns a `Value::Text` into operators.

Under that rule, running a syntax value is safe and `eval` needs no operator of
its own: `(= p '(…) p)` evaluating `p` in tail position **is** eval. The set of
prompt texts a run can produce stays bounded by what was written plus what was
paid for, which is the invariant stated precisely. It becomes a property the
constructor set enforces, not a discipline the programmer maintains.

This is the strongest form of the guarantee the language has ever had, and it
arrives by making the domain smaller rather than by adding a check.

---

## 4. What this deliberately does not add

**A new glyph for rest-parameters.** `,` already means *a list goes here*. At a
call site it spreads a list into argument positions — `(f ,xs)`, 1068 uses
across the library. In a parameter list it gathers argument positions back into
a list — `(~ f (a ,more) …)`, currently the clean error `function parameters
must be symbols`, so the position is free. One glyph, one meaning, two
directions decided by position: the same move `$`, `^` and `+` make across
planes.

An earlier draft proposed Lisp's `.` here. That was worse — `.` would be a mark
you learn for one position and nowhere else, and making it *illegal* elsewhere
would give Rebis its first reserved word to pre-empt a misunderstanding
imported from another language. `.` stays an ordinary symbol with no meaning;
`(a . rest)` is three parameters, which is exactly what it says. One line in
`REFERENCE.md` notes that it is not a rest marker.

Once syntax is a value and `,` gathers, the list *is* the variadic:

```rebis
(std-mean '(2 4 9))
```

The caller quotes. This is more explicit than `&rest`, needs no new glyph, and
is what collapses the arity-locked macros in the library: **12 names in 7
families** — `std-best-of-{two,three,five}`, `std-map-{two,three}`,
`std-route-{two,three}`, `std-{consensus,fan,panel,sieve}-three`,
`std-tournament-four` — each of which exists in copies only because the count
cannot be a parameter.
`(f 1 2 3)` against a one-parameter macro remains an arity error, as it should.

**A list literal.** `'(a b c)` already is one. A bare `[a b c]` currently fails
to parse — the bracket is free — and it will stay free. Two spellings for one
thing is exactly the inflation this plan exists to avoid.

**Mutable variables, pattern matching, `setf`.** Out of scope. `=` names one
value once, and that is what makes a trace reconstructible.

---

## 4b. What "a full Lisp" does and does not claim

Checked against McCarthy's ten primitives, every one lands on an operator that
already exists: atoms, `quote` (`'`), `cons` (`$` over syntax), `car`/`cdr`
(`,` gather), `eq` (`[same]`), `cond` (`%`), `lambda` (anonymous `~`), `eval`
(applying a bound syntax value), `apply` (`,` spread), `label` (`=` and `~`).

**So the operator count stays 22, and that claim is solid.** Two qualifiers are
not:

1. **Lexical closures are not included** — see phase 5. Without them the
   abstraction is dynamically scoped.
2. **`~` is call-by-name, not call-by-value.** It substitutes arguments; it does
   not evaluate them first. In Rebis this is not academic — an argument used
   twice in a body **fires twice**. `=` is the call-once construct and always
   has been.

(2) is a design choice rather than a gap, and a defensible one: call-by-name is
why `+`, `%` and `->` compose the way they do, and `=` covers call-once where
it matters. But a Lisp programmer will trip on it, and the plan should say so
rather than let them find out by being billed for it.

The accurate claim is therefore: **a complete Lisp-1 in the McCarthy sense,
with zero new operators, call-by-name, and scope discipline still to be
chosen.**

---

## 5. Invariants that must survive every phase

Each is already enforced by a test; each is a gate, not an aspiration.

| # | invariant | guarded by |
|---|---|---|
| I1 | Cost readability — one written prompt, one firing | conformance `expect: calls N` |
| I2 | Purity — the runtime authors no prompt text beyond `INPUT:` / `RESULT n:` | `tests/purity.rs` |
| I3 | Exactness — rationals, never floats | `tests/numeric.rs`, `number.rs` |
| I4 | Every operator round-trips through the canvas | `kaos-core/src/visual.rs` |
| I5 | Print → parse is the identity on every form | `tests/syntax_edge_cases.rs` |
| I6 | The numeric plane fires nothing | `tests/numeric.rs` helper asserts zero prompts |
| I7 | Record order is production order; recall cannot change its mind | `tests/supersede.rs` |

A phase that reddens any of these does not land, whatever else it achieves.

---

## 6. Phases

Sequenced so that each lands independently and the language is shippable
between any two.

### Phase 0 — `Value`, behaviour-preserving

**The migration spine, and the only phase with a large blast radius.**

```rust
pub enum Value {
    Text(String),
    Syntax(Expr),
}
```

- `NodeResult.output: Option<String>` → `Option<Value>` (24 sites in `agents.rs`)
- `Engine.ports: BTreeMap<String, String>` → `BTreeMap<String, Value>`
- `interpolate() -> String` keeps its signature; gains a `Value::Syntax` arm
  that renders canonically via `syntax::format` — the same text `<>` already
  interpolates to, so one rendering serves the formatter, the mandala, and the
  record.
- `Record::append_text` unchanged: a syntax value is written in its canonical
  rendering. Nothing is added to the record that cannot be read back.

**No language change.** `'` still produces nothing usable; every phase-0 commit
is a refactor.

**Acceptance:** both workspaces green (rebis 16 suites, kaos 733 tests), clippy
clean, conformance 01–71 unchanged pass/fail, and a diff review confirming no
`Expr` variant was added. Zero new tests are required to pass this phase — if a
behaviour test changes, the refactor is wrong.

**Size:** L. Everything downstream is S or M because of it.

### Phase 1 — syntax becomes a value

`'` produces `Value::Syntax`. `=` binds it. `<>` yields it at value position.
Interpolation renders it. Running one in tail position evaluates it.

**Also lands here: the empty list.** `'()` becomes legal — position-dispatched,
so an empty group stays an error everywhere else — and `([count] '())` answers
`0` rather than hitting the ≥1-branch rule. Nothing recursive can be written
before this, so it cannot wait for phase 3.

**Acceptance:**
- `'()` parses, prints, and re-parses; `([count] '())` is `0`
- `(= p '("hi") p)` fires the prompt `hi` — the probe that today reports
  `UnboundValue`
- `($ "list=" '(1 2 3))` renders `list=(1 2 3)`
- The provenance rule holds: a test asserting no path constructs
  `Value::Syntax` from `Value::Text` except through `><`
- I1 verified by a conformance program whose call count is fixed while it
  passes syntax around

**Size:** M.

### 6.2 Phase 2 — BLOCKED on how a list is represented

Building phase 1 surfaced a question this plan did not ask, and it decides
everything after it.

**A quoted list of symbols is not a list.**

```text
'("a" "b")   →  Quote(Compose([Prompt, Prompt]))     a sequence
'(1 2 3)     →  Quote(Call { name: "1", args: [Symbol("2"), Symbol("3")] })
```

`parse_group` turns any group whose first element is a symbol into a `Call`,
unconditionally, at parse time. So `'(1 2 3)` is an application of `1` — and a
list's representation depends on what its head happens to be, which means
`[first]`, `$`-as-append and `+`-as-map have no single structure to work on.

Lisp has the same ambiguity and resolves it the same way Rebis must: the reader
always builds a list, and only EVALUATION reads a leading symbol as an
application. Rebis decides at parse time instead, which is the one place the
two differ.

**The fix is to defer the decision**: `parse_group` always produces `Compose`,
and the existing `normalize` — which already converts `Compose` to `Call` after
macro expansion, precisely because `(,op ,x)` is a `Compose` until then —
becomes the only place the conversion happens. `eval` would normalize before
running, so `(= p '(some-macro "x") (p))` still calls the macro.

That is coherent, and it is not small:

- The parse chain threads no quote context today, so either the flag propagates
  through `parse_primary` → `parse_group` → `items_until` to arbitrary depth,
  or the conversion moves to runtime for **every** call in the language.
- All 153 std macros and every collection module are quoted templates whose
  parse shape would change.
- `run_compose` would have to take on what `normalize` does, or every execution
  path would need to normalize first.

**Why this is not a judgement call to make alone.** Both routes work; they
differ in where the language's most-used decision lives, and everything in
phases 3–6 is written against whichever is chosen. Guessing wrong means redoing
all of it. The alternative — accepting `Call` as a second list representation —
is cheaper today and leaves the language with two shapes for one concept, which
is the kind of thing this plan exists to avoid.

**Recommendation:** defer the decision to `normalize`, and take the parser
refactor. It is the Lisp-correct answer, it removes a special case rather than
adding one, and the conversion machinery already exists and is already trusted.
But it is a day's careful work with a real regression surface, and it should
start from a decision rather than from a guess.

### Phase 2 — the three operators over syntax

`$` appends, `^` reverses, `+` prepends to each element. Each is the operator's
existing abstract meaning, and each gets the same treatment `+` just got in the
numeric plane: the property stated normatively in `SPEC.md`, the reading
tabulated in `REFERENCE.md`, and a test that pins the *distinguishing* case.

**Acceptance:**
- `($ '(1 2) '(3))` is `(1 2 3)`; `$` is associative with `'()` as identity
- `(^ (^ E))` is `E` over syntax — the involution holds in all three planes
- `+` reaches elements, not the result — the same trap `|(+ 10 ([sum] 1 2 3))|`
  falls into, tested the same way
- I5: every constructed value prints and re-parses

**Size:** S.

### Phase 3 — `,` gathers, and the crossings

`[first]`, `[rest]`, `[count]`, `[empty]` as mediator names, in the slot
`[gematria]` already occupies. Unify with the numeric plane's `[count]`: one
name, one meaning, resolved by the plane — today it exists only in
`mediate_quantity` and would otherwise be defined twice.

`[empty]` answers `0`/`1`, so `%` reads it unchanged and list recursion is the
same shape as numeric recursion: a macro calling itself through a gate.

**Acceptance:** `car`/`cdr`/`cons` equivalents demonstrated; a recursive
`std-length` written in Rebis agrees with `[count]` on samples of 0, 1, and 9;
recursion bounded by the expansion budget (fires nothing, so the model-call
budget cannot bound it — verify explicitly).

**Size:** S.

### Phase 4 — free predicates over text

> **Status (2026-10):** partly done. Inside the numeric plane, `[same]` now
> compares two texts exactly when either is not a quantity:
> `'|([same] ,a ,b)|` gates `%` with no call, and quantities still compare as
> quantities. Kaos's `pleroma/policy` is built on it. Still open: the
> text-plane spelling `([same] "a" "a")` without `| |`, which fires its
> branches, and text readings for `[less]`/`[more]`.

`[same]`, `[less]`, `[more]` gain text readings. Today `([same] "a" "a")` in the
text plane fires **two calls** and returns `InvalidCondition`, which is the
worst of both outcomes.

**This is the one phase that changes the meaning of existing programs** — see
R2. It ships behind a pre-flight scan, not on assertion.

**Acceptance:** `(% ([same] "a" "a") …)` fires zero calls and gates correctly;
scan of `src/std/` and `rebis-collection/` reports zero prior uses of these
names as judged mediators; a diagnostic fires if a program defines a mediator
shadowing a reserved crossing.

**Size:** S, with M of migration diligence.

### Phase 5 — anonymous `~`, and the closure question

`(~ (v) body)` produces a syntax value. Falls out of phase 1; the only real
work is the trace.

**Trace naming:** an anonymous macro bound by `=` takes the binding's name; one
applied inline reports as `⟨anonymous⟩` plus its scope path. The objection to
lambda was always that a trace needs a name — this answers it rather than
waiving it.

**This gives lambda's syntax, not its semantics — and the plan should not
pretend otherwise.** A syntax value is inert; it carries no environment. So an
anonymous `~` constructed in one scope and applied in another resolves its free
names *where it is applied*, not where it was written. That is dynamic scope,
which is the thing Lisp spent a decade removing.

Lexical closure needs the value kind to capture its environment:

```rust
pub enum Value {
    Text(String),
    Syntax(Expr),
    Closure { params: Vec<String>, body: Expr, env: BTreeMap<String, Value> },
}
```

Still no operator. But this is a third value kind, not a relaxed parse rule,
and **currying and partial application sit behind it rather than beside it**.
`docs/GUIDE.md` lists all three as absent today; only anonymous abstraction is
addressed by the parse change alone.

**Decided, then superseded by written capture.** Dynamic scope stays the
reading of a plain `(~ (v) …)`. Capture arrived as the backtick: `` `(~ (v)
($ ,k v)) `` fills `k` where it runs, so a lambda carries exactly what the page
marks with `,` and nothing invisible — see `SPEC.md`, "Quasiquote" and "Scope
discipline". Closures stay a separate proposal, and the evidence they need is a
program that wants capture and cannot be written with `=`.

**The decision to make, not to assume:** whether Rebis wants closures at all.
They are what separates "a Lisp you can build anything in" from "a Lisp a
Schemer would recognise". They also make the environment a run carries into a
firing invisible on the page, which is in tension with cost readability (I1) in
a way worth thinking about before building. Recommend: land anonymous `~` with
**dynamic scope, documented as such**, measure whether anything real wants
capture, and treat closures as a separate proposal with its own evidence.

**Acceptance:** a run using an anonymous macro produces a trace in which every
firing is attributable to a named site. I2 holds — no runtime-authored text.
Scope discipline is stated explicitly in `SPEC.md`, whichever is chosen.

**Size:** S.

### Phase 6 — the library follows

- New `std/list`
- Collapse the 12 arity-locked macros into 7 n-ary ones
- `std-mean`, `std-variance`, `std-deviation` over an n-element sample — the
  statistics that measurably could not be written before
- `docs/STD.md` inventory count updated; `tests/std_library.rs` is the gate

**Acceptance:** macro count drops or holds while capability rises; every
deleted name is either re-exported or documented as removed in one place.

**Size:** M.

---

## 7. Migration

Rebis is consumed by kaos through a git dependency with a local `[patch]`.
Programs live in `src/std/`, `rebis-collection/`, `kaos-conformance/programs/`,
and users' `~/.kaos/sigils/`.

- **Phases 0–3, 5, 6 are additive.** No written program changes meaning. A
  program that never quotes never notices.
- **Phase 4 is not.** Any program using `[same]`/`[less]`/`[more]` as a *judged*
  mediator silently becomes free and deterministic. Mitigation is the pre-flight
  scan; the three names are already reserved in the numeric plane, so the
  cross-plane consistency argument is what justifies taking them.
- **Sigils are user data and are never rewritten.** If phase 4's scan finds
  uses in the wild, the reserved names emit a diagnostic naming the change
  rather than silently switching.
- Push rebis before kaos; kaos's `Cargo.toml` must stay on the git dep.

---

## 8. Risk register

| # | risk | likelihood | impact | mitigation |
|---|---|---|---|---|
| R1 | Phase 0 touches every `run_node` arm; a subtle behaviour change hides in a refactor with no new tests | high | high | phase 0 must add **zero** passing behaviour changes; conformance 01–71 diffed pass-for-pass; review gate is "no `Expr` variant added" |
| R2 | Phase 4 silently changes existing programs | medium | high | pre-flight scan of std + collection; diagnostic on shadowing; ships last of the language phases |
| R3 | A syntax value reaching the record makes evidence unreadable | medium | medium | one canonical rendering shared by formatter, mandala, and record; recall is text-only and unchanged |
| R4 | The canvas cannot draw a syntax *value* — I4 guards operators, not values | medium | medium | extend `every_operator_round_trips_through_the_canvas` to values before phase 1 lands |
| R5 | The provenance rule leaks and `eval` becomes unrestricted; I1 dies quietly | low | **critical** | enforce by constructor set, not convention; a test asserts the only `Text → Syntax` path is `><` |
| R6 | List recursion spins freely — it fires nothing, so the model-call budget cannot bound it | medium | medium | expansion budget is the bound, as for every pure loop; verify explicitly in phase 3, do not assume |
| R7 | Someone adds `Value::Number` for convenience and breaks SPEC property 3 | medium | high | stated as a design constraint here; `|($ n 1)|` composing with `(= n …)` is the regression test |
| R8 | Scope inflation — "full Lisp" invites `setf`, pattern matching, a list literal | high | medium | §4 is the scope fence; each exclusion carries its reason |
| R9 | ~~Runtime-constructed syntax bypasses the parser's depth limit~~ — **partly realised and fixed, see §0b.** The danger was not construction but RE-ENTRY: `("work" <>)` at the default budget put 256 interpreter frames on the stack and aborted the process. Now bounded by an explicit nesting limit. The construction half remains open for phases 2–3 | — | — | `tests/source.rs`, `Engine::MAX_NESTING` |
| R10 | ~~Macros are unhygienic~~ — **retired, see §0.** Was not a risk but a shipped defect with a reproduction; fixed in the expander with no operator and no library change | — | — | `tests/hygiene.rs` |
| R11 | `[same]` gets a text reading but not a **syntax** reading, so `equal` over two lists is unavailable — structural comparison is what recursion over trees needs | medium | medium | give `same` all three plane readings in phase 4, or state the omission |

R5 is the one to watch. Every other risk costs a bug; R5 costs the language its
claim.

---

## 9. Open questions

1. **Does `!` accept a syntax value?** Dreaming a *program* into the record is
   coherent and possibly powerful — a run that remembers a strategy rather than
   a finding. It also means recall can return something that looks runnable and
   is not. Leaning refuse-in-phase-1, revisit with evidence.
2. **`(? topic)` returning syntax.** Same question from the other side. Same
   lean.
3. ~~**The empty list's spelling.**~~ Settled — `'()`, position-dispatched,
   legal in quote position and an error everywhere else, with `([count] '())`
   answering `0`. Built, tested (`tests/syntax_values.rs`), and written into
   `SPEC.md`, "The empty list". It is an exception, and it is the one nothing
   recursive can be written without.
4. ~~**Hygiene.**~~ Settled — see §0. The answer was renaming in the expander,
   and it cost no operator.
5. **Should `<>` yielding a syntax value change `god.rebis`?** It should: the
   god program currently asks a *model* to rewrite it via `><`. With phase 3 it
   could take itself apart and rebuild itself for free. That is the first real
   test of whether this plan buys anything — and it is the thing worth building
   the day phase 3 lands.

---

## 10. What this is worth

The measurable end state: statistics over an n-element sample, a program that
restructures itself without firing, 12 arity-locked macros collapsed into 7
n-ary ones, and `eval` with a stronger cost guarantee than the language has
today.

The structural end state matters more. Rebis is a Lisp missing its list; the
list is not a feature to bolt on but the value kind two of its operators
already produce and the runtime throws away. Closing it adds no operator, and
three operators — `$`, `^`, `+` — turn out to have had a third reading all
along.
