# Categorical types and effectful contracts

## Executable bicartesian closed core

`(__ T t)` checks a closed pure term `t` at type `T`, then evaluates it without
model calls. `(__ T left right certificate)` checks an equality proof and
returns `(__ 1 (.))`. Both forms are enforced by `typecheck` and the
interpreter, including macro expansions. Kaos bundles this same kernel.

The core implements a bicartesian closed equational calculus: finite
products and coproducts, exponentials, initial and terminal objects, their
beta/eta equations, and equational reasoning. Model-mediated squares and arbitrary predicate gates belong to
effectful Rebis and are outside the pure core's equality theory.

| Term | Meaning |
|---|---|
| `(.)` | unit, of type `1` |
| `"text"` | literal data of type `$`; no model call inside `__` |
| `([Tag] a b ...)` | product introduction, of type `([Tag] A B ...)` |
| `(.< i tuple)` | zero-based product projection |
| `(* Tag value)` | introduction of `(* Tag A)` |
| `(.>> value)` | elimination of a tagged wrapper |
| `(.: x A body)` | function `(-> A B)`, binding `x : A` in its body |
| `(.:: function argument)` | typed application |
| `(.> S Tag value)` | injection into the declared variant of sum `S` |
| `(.. sum ([Tag] x body) ...)` | exhaustive case analysis with payload binders |
| `(.0 A impossible)` | elimination from `0` to `A` |
| `(__ A term)` | nested explicit annotation |

Names are bound variables, object generators or user-defined tags; no word
is a core keyword. Every operator is ASCII. `(? A)` is parametric and held
fixed during checking. Aliases declared with `_`, including imported ones,
expand identically during checking and execution. The standalone Rust APIs
`check_categorical` and `normalize_categorical` take self-contained terms;
runtime results expand their aliases and retain their typed syntax.

Host macro parameters and bindings cannot rewrite a closed `__` form's
variables, type names or tags, including in quoted macro templates. An
unquote inside the core is rejected; its terms must be closed when checked.
Product and sum labels can be quoted strings, with escaping preserved by
normalization. Labels are data, not operators.

Every case must provide exactly the declared tags, with no duplicates or
extra branches. Payload types and branch result types must agree. Branch
order is immaterial. Empty sums have no constructors. Unknown names, host
calls, recursion and effectful forms are errors in the core.

```rebis
(_ Result (.. (* Ok $) (* Failed 1)))
(__ $ (.. (.> Result Ok "answer")
          ([Ok] value value)
          ([Failed] unused "unavailable")))
```

This returns `(__ $ "answer")` without firing a model. Products, sums and
functions also retain their structure in the returned syntax.

### Equality certificates

| Certificate | Rule |
|---|---|
| `(.)` | reflexivity, including alpha-renaming |
| `(..)` | beta/eta or initial/terminal uniqueness |
| `(.< proof)` | symmetry |
| `(.> middle first second)` | transitivity through a typed intermediate |
| `(. proof ...)` | congruence, one proof per immediate term child |

Congruence enters a lambda or case branch's bound context. Intermediate
terms can refer to bound variables as `(.< 0)`, `(.< 1)`, etc., counting
outward. Case children follow the scrutinee, ordered by tag. Every endpoint
and intermediate is type checked.

```rebis
(__ (-> ([Pair] A B) ([Pair] A B))
    (.: p ([Pair] A B) ([Pair] (.< 0 p) (.< 1 p)))
    (.: p ([Pair] A B) p)
    (..))
```

This certifies product eta. The kernel also checks function beta/eta,
tagged-wrapper beta/eta, sum beta, contextual sum eta, and uniqueness for
`0` and `1`. Contextual sum eta relates `t[z]` to a case on `z` whose
branches substitute the appropriate injection for `z`; this includes
the commuting conversions required by categorical sums. See
[Altenkirch, Dybjer, Hofmann and Scott, Section 2](https://people.cs.nott.ac.uk/psztxa/publ/lics01.pdf)
for the strong-sum equational presentation.

The rule set supports finite equational derivations through reflexivity,
symmetry, transitivity and congruence. It is not an automatic proof-search
algorithm: normalization performs beta reduction and local eta contraction;
certificates provide remaining equational reasoning. Substitution uses de
Bruijn indices to prevent capture. Checking/reduction has a shared budget of
200,000 work units and a depth limit of 128, plus the parser's source limits.
The budget counts term visits, expanded type nodes, copied environments and
64-byte blocks of labels or text; short aliases do not hide large types.
Exhaustion is a diagnostic, never a successful proof or a declaration of
inequality. Regression tests also compare computation and certificates
against all four function tables on a two-element set; this finite check
does not constitute a proof of the implementation's metatheory.

## Effectful Rebis contracts

The type grammar uses only ASCII symbolic operators: `_`, `?`, `..`, `*`,
`[]`, `->`, and `<-`, with `0` and `1` for the empty sum and product.
Names such as `Report` are user-defined objects, aliases, or variable names;
none is a type keyword. An omitted budget or `*` means no declared ceiling.
For example: `(_ f ([Input] (? A) 1) (.. (* Ok (? A)) (* Failed 0)) * 3)`.

The implementation provides structural contracts and rank-one inference for
an effectful, dynamically extensible macro language. Named model answers are
assumed contracts; the checker cannot prove their semantic content. Its cost
pair is a lower bound on successful executions, not a certified upper bound.
An accepted firing declaration only means that this lower bound does not
already refute the ceiling. Runtime limits remain necessary.

Recursive definitions are solved as strongly connected groups and generalized
together, excluding variables free in the surrounding environment. Alias
expansion is bounded by 128 levels and 16,384 work units per read (nodes and
64-byte label blocks); malformed,
duplicate-tag, cyclic, and excessive aliases produce diagnostics, even unused.
Cost comparison is componentwise: one call at weight eight and two calls at
weight two are incomparable. Sequential composition saturates each component;
choice takes each component's minimum. Numeric expressions, loads, and
possible list concatenations do not acquire fictitious model-call floors.

Effectful typing pairs a structural object contract with a lower cost bound.
The runtime carries text, syntax and charged context values. A named object
on a model response expresses the author's contract; it is not evidence
that the response inhabits a pure core type.

`->` passes the producer's returned value to the consumer, and `(.)`
preserves that value. `<-` gives the same composition with its operands
written in reverse order. The conformance tests check identity and
associativity for selected flows. These are not unrestricted equational
rewrite rules for effectful programs: active `@` invariants inspect each
written edge, and execution traces expose the routing operations. For
example, regrouping three stages changes whether an outer invariant sees
the first stage's answer or the second stage's answer. Pure categorical
certificates therefore cannot be used to reorder or regroup such effects.

## Offline checking and imports

| Interface | Scope |
|---|---|
| `rebis check FILE` | Parse syntax only. |
| `rebis typecheck FILE` | Infer and print signatures/costs with best-effort imports. |
| `kaos rebis check FILE` | Resolve top-level imports and their dependencies, then check types; fail on missing, unreadable, malformed, cyclic or excessive imports. |
| `loki check` | Verify the selected Kaos host and check every Loki Rebis source, including imported contracts. |

`resolve_modules_checked` returns either the merged type-checking input or
module diagnostics, with a fresh cache and at most 64 distinct loads. Hosts
must check those diagnostics before calling `typecheck`; the latter accepts an
AST and does not itself fetch modules. `resolve_modules` remains the
best-effort inspection API and may omit unresolved modules.

Kaos's type pass reads the merged graph. Its optional context-budget and
advisory generation-guard passes inspect the submitted source: imported macro
templates may depend on their caller's guard. `check` exits nonzero for parsing,
resolution, type or enabled advisory-check failures, without executing terms.
This differs from `run --dry`, which interprets the program with model work disabled.

Loki uses `LOKI_KAOS`, then its adjacent Kaos release build, then PATH. Its
check rejects hosts that accept an invalid pure term or ignore an imported
contract. Repair adoption and diagnostics use the same check; validation uses
temporary host state. In Loki's contracts, conversation and recurrence subjects
are `Topic`; scheduled branches that skip with `nothing` preserve their input
and are inferred accordingly. See the Loki project's type-checking guide for
the host-side contract.

## Context values and cost

The runtime also carries syntax and `Value::Context`; an answer need not come
from a model. `?< ... >` produces immutable charged tree selections with a zero
model-call floor, even when its selectors contain quoted strings. For example,
`(= held ?< (origin output)> ($ "Summarize: " held))` costs one call at `$`.
Bindings and arrow identity preserve the tree carrier. Named object contracts
do not statically prove selection cardinality, relevance or provenance; those
are governed by the selector and checked runtime limits. Traversal has a
separate work budget and is not assigned a fictional model cost.

## The other composition shape: `[]` as a product

An effectful square runs branches and passes their results to a mediator.
Given branch contracts `X -> A` and `X -> B`, and a mediator contract
`([Pair] A B) -> C`, its resulting contract is `X -> C`. Isolation of the
branches does not establish a categorical product's universal property.
The projections, pairing and uniqueness equations of actual products are
implemented inside `__`.

**Every branch is handed the same input**, so their domains are one
object and the checker unifies them. A square whose branches wanted
different things used to pass silently — and the square then reported its
*mediator's* product as its own domain, which is the shape it hands the
mediator, not the shape it asks a caller for. It now answers `X → C`,
where `X` is what the branches agree they consume.

Three kinds of branch constrain that input not at all, and are passed
over: `(.)`, which consumes whatever it is handed; a bare **name**, which
is a morphism passed to the mediator *unrun* (`std/category`'s own
`arbitrate` declares exactly those positions as arrows); and a bare
**parameter**, which is syntax substituted afresh at each call site — so
`'([(.)] ,a ,b)` legitimately gathers two branches that consume different
objects, and unifying them would invent a constraint the language does not
have.

## `^` and typed arrows

`invert_syntax` is a syntactic involution that exchanges arrow orientation.
That property alone does not supply a typed dagger: a dagger would also
need to map each morphism `A -> B` to a morphism `B -> A` and respect typed
composition. Neither the structural host checker nor the pure kernel
assigns `^` that meaning. Function inversion is not an operation of the
bicartesian closed calculus.

## The type system: `src/category.rs`

A category with unnamed objects checks nothing — "every program composes
with every other program" is true but useless. `src/category.rs` adds
**objects** that a macro can be declared against, and a checker,
[`typecheck`], that walks a parsed program and reports every `->`/`<-`
composition or `[]` product whose declared objects do not line up.

```rebis
(_ classify Incident Severity)
(_ triage Severity Plan)
(~ classify (report) (-> report "What severity is this?"))
(~ triage () "What is the response plan?")

(-> (classify "disk full on db-3") (triage))
```

`classify : Incident -> Severity` and `triage : Severity -> Plan` compose
cleanly — `typecheck` reports nothing, and `orchestrate` runs the program
normally. Swap `triage`'s declared domain to `Plan` by mistake and
`orchestrate` **refuses to run the program at all**: no engine is
constructed, nothing fires, and `Orchestration::diagnostics` carries exactly
one `RuntimeDiagnostic::TypeMismatch`, naming both sides, in place of any
output. This is enforcement, not advice — a program that opted into `_`
declarations is held to them.

### Objects are Rebis expressions, recursively

An object is not a flat tag — [`Object`] is a real recursive enum, and a
`_` declaration's domain/codomain slot is read as an actual, arbitrarily
nested Rebis expression, reusing the language's own operators rather than
inventing a parallel type grammar:

| Written | `Object` | Notation | Meaning |
|---|---|---|---|
| `A` | `Named("A")` | `A` | a plain object — the leaf case |
| `(-> A B)` | `Arrow(A, B)` | `A → B` | the type of a **morphism itself**, from `A` to `B` — for a macro parameter or answer that IS a macro, not a value |
| `(<- B A)` | `Arrow(A, B)` | `A → B` | the same, `<-`'s own dual reading (`docs/ALGEBRA.md`) |
| `([Tag] A B)` | `Product("Tag", [A, B])` | `Tag⟨A, B⟩` | a tagged product — `[]`'s own shape, reused: a mediator declared this way is checked branch-by-branch against `A`, `B` |
| `(* Tag A)` | `Tagged("Tag", A)` | `Tag A` | `A`, marked by `Tag` — `*`'s "corrected belief" reading, reused for "this object, qualified" |
| `(.. (* X A) (* Y B))` | `Coproduct([("X",A),("Y",B)])` | `X A + Y B` | a tagged sum with unique labels, independent of declaration order |
| `(? A)` | `Var(id)` | `?a` | a universally quantified variable, fresh at each use and rigid when checking a definition |
| `0` or `(..)` | `Coproduct([])` | `0` | the empty sum |
| `1` | `Unit` | `1` | the empty product |

## Typing a macro's parameters

A macro's parameters are bound to its own declared type, so using a
parameter inside the body says something about the macro rather than being
opaque. Two rules, by arity.

**One parameter** is bound to the whole domain. This is the same
identification the call check already makes from the other side — `(f arg)`
checks `arg` against `f`'s domain — and it is what lets a domain be
*inferred* rather than left as an unconstrained variable:

```rebis
(_ g Verdict Report)
(~ g (x) '(-> ,x "g"))
(~ f (x) '(g ,x))        ; f is never declared
```

`f`'s parameter flows straight into `g`, so `f` solves to `Verdict →
Report` — both halves, with no `_` line for `f` at all.

**Several parameters** are bound positionally against a product domain of
matching arity. A parameter list is an ordered tuple of what a macro is
handed, which is exactly what `[]`'s product shape already describes:

```rebis
(_ std-gate ([Gate] Topic (? A)) (? A))
(~ std-gate (topic work) '([,topic] ,work))
```

The first parameter is a `Topic`, the second is a working answering `A`,
and the macro answers that same `A`. Call sites are checked the same way,
naming the position that disagrees:

```
type mismatch in call: `std-gate` is declared to consume `Topic` at
position 1 (counting from 1), but this argument answers `Finding`
```

Without this, every multi-parameter macro is untypeable — which is most of
a structural standard library.

### Two channels, and which one a domain describes

Rebis feeds a macro two ways, and they are not the same channel:

- **arguments** — `(f a b)` substitutes them into the body;
- **routed input** — `(-> p (f))` hands `f` whatever `p` answered.

Most macros use one or the other and the distinction never comes up. Some
use both differently, and for those one domain cannot describe both. An
effort rung is the clearest case:

```rebis
(~ l-considered (work) '(: high ,work))
```

It answers whatever `work` answers and ignores what an arrow routes in.
Declared `(_ l-considered (? A) (? A))` it claims the *routed* value is
the answer, so `(-> shape (l-considered ...))` is refused for producing
something other than a shape — and the macros downstream get blamed for a
promise the rung's own declaration was misdescribing.

So the **shape** of a domain says which channel it describes, and a caller
chooses:

| Written | Describes | Arrow into it |
|---|---|---|
| `(_ f A B)` — a plain domain | what f consumes, by whichever channel | checked against A |
| `(_ f ([Tag] A) B)` — a product of f's own arity | f's parameter list | free |

The product reading applies at arity one as much as at arity three, which
is what makes a rung expressible: `(_ l-considered ([Rung] (? A)) (?
A))` says exactly what it does. Checking an arrow against a parameter
product would demand a caller route in the whole tuple, which is never what
such a macro means.

An **inferred** domain is read as describing the parameter too, because
that is what the solver solved it from — it had nothing else to go on. Only
a domain written by hand, plainly, is a statement about what an arrow may
deliver. Codomains are unaffected either way, so an inferred macro's answer
is still checked wherever it composes.

This is also why arrows used purely for *sequencing* are not refused:

```rebis
(~ c-remember (outcome)
  '(-> (r-ledger ,outcome) (a-learn ,outcome) (l-checkpoint "keep")))
```

Three stages, each naming its own subject by argument, chained to run in
order. Nothing here claims the ledger's answer is what the lesson consumes.

**A mediator macro is unaffected.** It takes one parameter (the gathered
reports) while declaring a product domain over its *branches*, so the
arities do not match and the whole-domain rule applies instead. Anything
else gets fresh variables, which commit to nothing.

**Declared parameters must satisfy every use.** A parameter declared `A`
cannot be passed to a consumer of `B`; a universal `(? A)` cannot be
specialized by the body. Undeclared syntax parameters retain gradual
inference because their eventual expansion depends on their caller.
Zero-parameter definitions are checked against both their routed input
and their output: an identity cannot implement a declaration `A -> B`.

**One tag, one shape.** Because a tag is part of the type, the same tag may
not name products of different arities — `([Sieve] a b c)` and `([Sieve] a
b c d)` are a kind mismatch, reported as one. Give each shape its own name.



The "Notation" column is what a diagnostic actually prints (`Object`'s
[`fmt::Display`]) — see "## Notation," below, for why and for the full
correspondence, including `^`'s reading, which is not part of the object
grammar but is part of the same picture. [`Object::to_rebis`] renders the
same value back as the literal, parseable source in the "Written" column,
for a message that needs to show what to *type* rather than what a shape
*means*.

These compose freely, so a signature can describe something genuinely
complex in one line:

```rebis
(_ route
   (-> Incident ([Escalation] Severity Owner))
   Plan)
```

`route`'s domain is itself a function type: `route` does not take an
`Incident` directly, it takes a *worker* — a morphism — that turns an
`Incident` into a tagged `Severity`/`Owner` pair. `Object` derives
`PartialEq`, so two objects match only when their *entire* nested shape
matches — `([Escalation] Severity Owner)` and `([Bundle] Severity Owner)`
are different objects even though their factors agree, exactly as two
differently-named leaf objects would be; a tag is part of the type, not
decoration on it. See `src/category.rs`'s
`a_deeply_nested_type_expression_is_read_correctly` and its neighboring
tests for more worked cases, and `examples/typed-review.rebis` for a full
program built on a tagged product.

A tagged-product mediator that actually synthesizes an answer (rather than
judging deterministically between branches unchanged) must be written as a
call — `[(synthesize)]`, not `[synthesize]` — since a bare symbol mediator
is always `run_square`'s free, deterministic judge and never dispatches to
a macro at all. `typecheck` reads a declared product signature the same way
regardless of which shape the mediator was written in.

`typecheck` also checks a declared macro against its own promise, not only
against its call sites: given `(_ f A B)` and `(~ f (x) body)`, if
`body`'s own inferred type is knowable, its codomain must actually be `B`.
A macro declared to answer `Verdict` whose body structurally composes
through to something declared `Report` is reported at the definition, the
same way a bad call site is — a definition that cannot deliver what it
promised is exactly as real a mismatch.

**Every expression gets a type — totality, not partial coverage.** Where a
type is not yet known the checker uses a *fresh unification variable*,
never a silent "do not check here": an unknown composes by being **solved**,
not by being skipped. `(-> (known-stage) (undeclared-wrapper …))` gives the
wrapper a variable, which the surrounding composition then binds — so the
chain is checked *through* the wrapper instead of going dark at it. A fresh
variable can never cause a false positive; it can only be filled in.

**One root cause, one diagnostic.** A failed unification reports once and
yields `Object::Error`, which unifies with everything silently thereafter.
Without it, a single bad boundary early in a four-stage chain would report
at every stage after it, and one mistake would read as four. See
`one_root_cause_does_not_cascade_into_every_stage_after_it`.

**Wrappers are read through, not around.** An effort rung, a model
binding, a context prefix, an invariant, a dream — none of them change
*what* a body answers, only how it runs, so each passes its body's type
straight through. This is what lets a declared macro whose real work sits
inside `(: low …)` still be checked against its own promise.

A `[]` square with a declared mediator has its own output type too, not
only its branches: `infer` resolves the mediator's declared signature (the
same lookup `check_square` uses to check the branches) and reports the
square as an object of that signature's `(domain, codomain)` — so a `->`
placed right after a `[]` gets the same boundary check any other two
stages get, rather than treating the square's own answer as unknowable.
See `a_squares_declared_codomain_is_checked_against_the_next_stage`.

**Design constraints, deliberately narrow:**

- **Inference is automatic; declarations add contracts.** Undeclared macros,
  argument counts and closed `__` terms still participate in checking. Removing
  `_` does not disable the checker. Rejected programs stop before model calls;
  the check itself performs bounded local computation.
- **Declarations are parsed as ordinary calls.** `_` is reserved; a
  declaration performs no model call. Its metadata remains significant:
  aliases expand in types and pure terms, and character ceilings are enforced
  after results exist. Deleting declarations can change program behavior.
- **Structural unification with rank-one polymorphism.** Concrete shapes
  must agree. Inferred macros are generalized by dependency group; explicit
  `(? A)` parameters remain rigid while checking their definition. There is
  no subtyping, higher-kinded or dependent polymorphism, or polymorphic recursion.
- **Products, for `[]`.** `(_ merge ([Pair] A B) C)` declares `merge : (A ×
  B) -> C`, tagged `Pair`; a `[]` square whose mediator is declared this way
  is checked branch-by-branch, in source order, against the corresponding
  factor — the same order `run_square` already labels branches' `RESULT n`
  blocks in.
- **`(.)` is polymorphic**, exactly as its proof requires: it composes with
  any object on either side without being declared at all, since `(-> a .)
  ≡ a` and `(-> . a) ≡ a` hold for every `a`, not merely a declared one.

## The enrichment: cost is part of the type

The effectful checker tracks costs alongside structural object contracts.
The following rules describe lower bounds derived from runtime behavior;
they do not make effectful programs interchangeable by pure equations:

| Form | Cost | Why |
|---|---|---|
| `(.)` | `0` | `run_identity` fires nothing. The identity of the morphism monoid is the identity of the cost monoid too. |
| `"a prompt"` | `1` | One model call. |
| `(-> a b)` | `cost(a) + cost(b)` | Composition runs both stages, in order. |
| `([m] a b …)` | `cost(m) + Σ cost(branch)` | A product runs **every** branch — `[]`'s proven isolation means all of them, independently. |
| `(% c y n)` | `cost(c) + min(cost(y), cost(n))` | A coproduct runs **exactly one** branch, lazily. The other never fires. |
| `($ a b …)` | `0` or `1` | A list concatenation is free; an unknown bound list has a zero floor. Otherwise, `$` assembles its operands into ONE string — nothing inside it fires — and that string fires once. |
| `(>< a b …)` | `1` | `><` interpolates the same way and fires once to generate; what it generates does not exist yet to be counted. |
| `(? …)`, `(+ ctx …)`, `(* topic …)`'s topic | `0` | Recall answers from the record; a context prefix frames; a supersede topic interpolates. None of them fire. |
| `(%? a r)` | `cost(a)` | The repair runs only when the attempt answered nothing, which is not knowable before the run. Typed as a coproduct: `a` and `r` must answer the same object. |
| `(</> a …)` | `Σ cost(a …)`, and nothing after it | A close ends its boundary, so the floor of every sequence stops at a form that **may** close — a close, a call whose body may, a `><` whose program might. A `{ }` catches every close inside it, so what follows a space is still charged. |
| `(?# …)`, `` `x ``, `'"…"` | `0` | Reading items, filling holes and holding text fire nothing. |
| `(f a b …)` | `cost(expansion)` | A macro call is priced by *expanding* it — substituting the arguments into `f`'s body — because that is what the evaluator does with it. See below: an argument has no price of its own. |

An interpolating form costs **one**, not one per operand. Summing them would
be an *over*-count, and a floor that over-counts is not a floor — it refuses
a program a budget for spending the program never does.

**A product sums; a coproduct mins.** That is not decoration on top of the
categorical duality — it *is* the duality, now carrying weight. The
construct that runs everything accumulates; the construct that chooses one
commits to only what every choice must spend. `[]` and `%` were already
dual in their objects; they are dual in their prices for exactly the same
reason, and for once the mathematics is telling you something about your
bill.

### A floor, never a guess

Cost inference computes a **provable lower bound**: the model calls this
program cannot avoid firing. Anything the checker cannot see through — a
host builtin, what a `><` generates, an unresolved module, a recursive
self-reference — contributes `0` rather than an invented number, so the
floor is always sound. (The floor describes executions that run to
completion. Every call is claimed from a runtime budget, and an exhausted
budget stops a program wherever it stands; reading that as "any program may
fire zero times" would make the floor vacuous and is not what is meant.)

### An argument has no price of its own

The row for a call above is the one that cannot be written as a sum, and
the reason is worth stating because it is easy to get wrong twice.

Rebis expands a macro by **substituting** its parameters, not by evaluating
its arguments. So what an argument costs is decided entirely by where its
parameter sits in the body:

```
(~ ignore (x) "fixed")        (ignore ($ "a" "b"))   fires 1
(~ use    (x) ($ "wrap" x))   (use    ($ "a" "b"))   fires 1
(~ stage  (x) (-> "first" x)) (stage  ($ "a" "b"))   fires 2
```

Same argument, three prices. In the first the parameter is never
mentioned, so the argument is never inserted anywhere and vanishes with
the expansion — it is not deferred, it does not exist. In the second the
parameter sits inside a `$`, which assembles its operands into one prompt,
so the argument becomes text and still does not fire. Only in the third
does it land in a position that runs.

Charging an argument what it would cost standing alone gets the first two
wrong, and gets them wrong in the **unsound** direction: the floor claims
two firings for a program that can only make one. Since a declared budget
is refused when the floor already exceeds it, that made a false alarm
reachable — and "a refusal can never be a false alarm" is the whole of
what this enrichment promises.

So a call is expanded and the expansion is priced. This is not an
approximation of the evaluator; it calls the evaluator's own `substitute`,
so it cannot drift from it.

**Recursion stops on a cycle, not on a depth.** A macro already being
expanded on the current path contributes `0`. Stopping at a depth limit
instead would make the floor a property of the checker rather than of the
program — a self-calling macro expanded twelve times would be reported at
thirteen firings, a number about the traversal.

### One call is not one price

Counting calls alone understates exactly the programs that spend most: a
`(: max …)` deliberation and a one-token classification both fire once. The
effort ladder is written in the source, so the difference is statically
visible, and the enrichment is taken over a **product quantale** carrying
two numbers:

- `fires` — the model calls;
- `weight` — the same calls, each multiplied by its enclosing rung: `low` 1, `medium` 2, `high` 4, `max` 8.

For the quantale interpretation, use reversed numerical order: `0` is top,
the saturated maximum is bottom, and componentwise minimum is a join.
This is the order convention of the
[Lawvere quantale](https://drops.dagstuhl.de/storage/00lipics/lipics-vol337-fscd2025/html/LIPIcs.FSCD.2025.15/LIPIcs.FSCD.2025.15.html).
The Rust `PartialOrd` instead uses ordinary componentwise numerical order
for budget comparisons. Saturating addition and minimum act componentwise
in either description. A rung named at run time
(`,name`), and a call under no rung at all, are charged the cheapest rung —
a floor may under-count, never over-count. With no effort declared anywhere
`weight` equals `fires`, so the second component costs nothing to a program
that never asked for it.

**A declared budget is checked against `weight`**, which is what makes it a
claim about spending rather than about arithmetic:

```
budget exceeded in `costly`: declared to fire at most 3 model call(s),
but its own structure guarantees at least 24 weighted (3 call(s),
deliberating above the lowest rung)
```

That soundness is what makes the check worth enforcing. A fifth operand
declares a firing ceiling:

```rebis
(_ triage Severity Plan * 2)
(~ triage () ([judge] "plan A?" "plan B?" "plan C?"))
```

```
rebis: budget exceeded in `triage`: declared to fire at most 2 model
call(s), but its own structure guarantees at least 3 — hint: this is a
floor, not an estimate; the program cannot avoid spending it. Lower the
work, or raise the declared ceiling (docs/CATEGORY.md)
```

Refused before anything runs. Unlike `MAX`'s character ceiling — which
cannot be known until an answer exists — a firing ceiling *is* knowable
ahead of the run, so this is enforcement at the same moment a type
mismatch is: no engine constructed, nothing fired.

Because the floor never over-counts, laziness is respected exactly:

```rebis
(_ maybe A B * 2)
(~ maybe (x) (% "which?" ([judge] "a" "b" "c" "d" "e") "cheap"))
```

Five calls sit in the expensive branch, but only one branch ever runs, so
the floor is the condition plus the *cheap* branch — 2, within budget, and
accepted. A checker that summed a coproduct would refuse a program that is
genuinely within its means. This is `RuntimeLimits`' own "measure before
you spend" discipline, moved ahead of the spending.

### Seeing it

`rebis typecheck` prints what was solved rather than only that nothing was
wrong — an inference engine's most useful output is the signature it
worked out on its own, and a cost floor is worth reading before paying it:

```
  classify : Incident → Severity  ·  1 call
  summarise ? : ?a → ?b  ·  1 call
  triage : Severity → Plan  ·  3 calls
ok (2 declared, 1 inferred; this program fires at least 6 calls)
```

A `?` marks a type the checker inferred rather than one a caller wrote.
`rebis mandala` draws the same information onto the Rebis circuit itself,
each stage carrying its promise and its price:

```
Rebis   ⊢ this program fires at least 6 calls
◌ group
├─ ⊢[classify : Incident → Severity]
├─ ⊢[triage : Severity → Plan  (≤ 4 calls)]
├─ ~[classify(report)] template  ⊢ Incident → Severity  ·  1 call
├─ ~[triage()] template  ⊢ Severity → Plan  ·  3 calls
└─ ~[summarise()] template  ⊢ ?a → ?b  ·  1 call
```

## Notation

Rebis's own grammar is deliberately, entirely ASCII — no glyph in the
language needs a keyboard layout wider than the one every terminal already
has. The type checker's diagnostics are the one place this document departs
from that on purpose: `Object`'s [`fmt::Display`] renders real
category-theory notation, because a person reading *why* a program was
refused is reading mathematics, not writing source, and the standard
symbols say it more directly than another ASCII rendering of the same
shape would. This is a deliberate choice for this checker specifically —
not a claim that Rebis's source syntax should look any different, and not
a change to it: `(-> A B)` is still exactly how a caller *writes* the type,
in the same ASCII the rest of the language uses.

| Rebis source | Notation | Read as |
|---|---|---|
| `(-> A B)` | `A → B` | the type of a morphism from `A` to `B` |
| `(<- B A)` | `A → B` | the same object, `<-`'s dual spelling |
| `([Tag] A B)` | `Tag⟨A, B⟩` | a tagged categorical product |
| `(* Tag A)` | `Tag A` | `A` under a unary type-level marker (prefix application, as in `Maybe A`) |
| `(.. (* X A) (* Y B))` | `X A + Y B` | a tagged categorical sum |
| `(? A)` | `?a` | a universally quantified type variable, generalized at the declaration and freshly instantiated at every use |
| `A → B → C` | — | reads right-associatively, the standard convention: `A → (B → C)`. A domain that is itself an arrow (a genuinely higher-order parameter) is the one case that needs its own parentheses to say so, and `Display` adds them automatically: `(A → B) → C`. |
| `^` (not an `Object` constructor) | `†` | a syntactic involution, not a typed dagger or a signature constructor |

Every diagnostic follows a Rust-compiler-shaped pattern — what was
expected, what was actually found, and a one-line hint pointing back here —
rather than a single flat sentence:

```
type mismatch in `->`: expected `Report` (what the next stage consumes),
found `Verdict` (what the producer answers) — hint: the two sides of a
composition must name the same object; declare a matching signature, or
route through a stage that converts one into the other (docs/CATEGORY.md)
```

`kaos rebis check --help` (or `-h`) prints a condensed version of this
table and a worked example from the terminal, for a reader who has the
binary but not this file open.

### A hypercomplex signature

Every constructor nested inside every other one, twice over, in a single
declaration — `src/category.rs`'s own
`a_hypercomplex_signature_parses_and_a_matching_call_typechecks` and
`a_mismatch_five_levels_deep_inside_a_hypercomplex_signature_is_still_caught`:

```rebis
(_ arbitrate
   ([Panel]
     (-> Evidence (* PeerReviewed ([Finding] Claim Confidence)))
     (-> Evidence (* PeerReviewed ([Finding] Claim Confidence)))
     (* Certified ([Verdict] Ruling Rationale)))
   (* Notarized ([Receipt] Signature Timestamp)))
```

In notation: `arbitrate : Panel⟨(Evidence → PeerReviewed
Finding⟨Claim, Confidence⟩), (Evidence → PeerReviewed
Finding⟨Claim, Confidence⟩), Certified Verdict⟨Ruling, Rationale⟩⟩ →
Notarized Receipt⟨Signature, Timestamp⟩`.

`arbitrate`'s domain is a `Panel`-tagged product of three factors: two
identical *morphisms* (not values — a reviewer worker, passed by name,
unapplied, exactly the way `(-> Incident (...))`'s domain earlier in this
document is itself a function type) from `Evidence` to a
`PeerReviewed`-tagged `Finding` pair, and one already-produced
`Certified`-tagged `Verdict` pair. Calling it correctly means passing the
two reviewer macros bare, by name, and calling the third:

```rebis
([(arbitrate)] review review (pre-certify evidence))
```

Break the *second* reviewer's own declared answer three levels down —
`Confidence` to `Certainty` — and `typecheck` still finds exactly the one
factor that disagrees, buried inside an `Arrow` inside a `Tagged` inside
the declared domain's own `Product`: nothing about the signature being
large hides the leaf that does not match.

## Naming a type: `(_ Name TYPE)`

An operand count decides which kind of declaration a `_` is. Three operands
declare a morphism; **two** declare a **type alias**:

```rebis
(_ CodedCase   (* Coded ([Case] Narrative ([Reaction] Term Seriousness))))
(_ ScoredCause (* Scored ([Causality] Score Rationale)))
(_ Method      (-> CodedCase ScoredCause))

(_ adjudicate ([Assessment] Method Method CodedCase) ScoredCause)
```

Without the three aliases, `adjudicate`'s declaration is eight lines that
repeat the same nested object four times. No new head and no grammar change
were needed: `(_ f A B)` says what `f` consumes and answers, `(_ Name TYPE)`
says `Name` *is* `TYPE`.

**Transparent, not nominal.** An alias and the type it names are the *same
object* — a macro declared over `CodedCase` composes with one declared over
the written-out form, in either direction, and equality is still equality of
the fully expanded shape. Naming a type here is for not repeating it, not
for making it incompatible with itself.

**Aliases nest, including through arrows.** `Method` above names a morphism
type, so it can sit in a product factor where a higher-order parameter is
expected.

**Diagnostics fold back**, at every depth, by exact shape:

```
type mismatch in `[]`: mediator `adjudicate`'s product
Assessment⟨Method, Method, CodedCase⟩ expects `Method` at position 2
(counting from 1), found `CodedCase → Scored Causality⟨Score, Certainty⟩`
```

The asymmetry is useful rather than accidental: the expected factor *is*
`Method`, so it prints as `Method`; the found one matches no alias — it is
precisely the thing that drifted — so it prints expanded, showing the
disagreement at the leaf where it happened. An alias says what was wanted;
the expansion says what went wrong.

**A recursive alias is refused**, not expanded forever: `(_ Loop (* Wrap
Loop))` reports `recursive type alias`. The object grammar has no
fixed-point operator. `(.. (* Tag A) ...)` describes finite alternatives;
it does not encode recursive types or make recursive aliases valid.

`rebis mandala` draws an alias as the definition it is — `Name := TYPE` —
and a morphism as the promise it is, `f : A → B`.

## Generics: `(? Name)`, explicit and inferred

`(? A)` writes an explicit, universally quantified type variable into a
declaration — an ordinary call, read specially only where a `_`
declaration's domain or codomain is being parsed, so this needed no grammar
change at all. Two uses of `(? A)` *inside the same declaration* name the
same variable; a different declaration's `(? A)` is unrelated, even if it
reuses the letter:

```rebis
(_ echo (? A) (? A))
(~ echo (x) x)
```

`echo` consumes and answers the same object, whatever it is — and because
it is *declared*, every reference to it is checked against a **fresh
instantiation** of its variable, not the same one shared everywhere. Two
compositions elsewhere in the same program can use `echo` at two different
concrete objects without either use interfering with the other:

```rebis
(echo (produce-number 1))   ; A is Number, here
(echo (produce-report 1))   ; A is Report, here — unrelated
```

(Written as calls, not as `(-> … (echo))`. A macro's parameter is filled
by an **argument**; what an arrow routes in is the other channel, reaching
the prompts inside the body. So a one-parameter macro called with no
arguments is an `ArityMismatch` the evaluator refuses — see "Arity",
below.)

This is ordinary let-polymorphism (Hindley–Milner's own discipline, not
unrestricted polymorphism): a variable is generalized once, at the
declaration, and instantiated fresh at every use — never left free inside
a body, and never inferred as a default for a plain, non-generic
declaration. See `src/category.rs`'s
`a_generic_declaration_is_reused_at_two_different_concrete_types` and
`a_generic_declaration_still_catches_a_genuine_mismatch` (a shared variable
still enforces a real constraint — `echo`'s domain and codomain are the
*same* object, so composing its answer into something that expects a
different one is still caught).

**An undeclared `~` macro is inferred, not merely skipped.** Before this
session, a macro with no `_` line was entirely invisible to the checker.
Now it gets a *provisional* signature — a fresh variable for what it
answers, solved by checking its own body the same way a declared macro's
body is checked against its promise, plus a fresh variable for what it
consumes when it has exactly one parameter. Composition sites elsewhere
that use it see whatever got solved:

```rebis
(_ g Verdict Report)
(~ f (x) (g x))     ; f is never declared — inferred as Verdict -> Report
(~ g (x) "g")

(_ h Report Summary)
(~ h (x) "h")
(-> (f 1) (h 2))     ; checked, using f's INFERRED signature
```

This inferred signature is **monomorphic across the whole program** — one
shared, best-effort type, not a fresh instantiation per use. That is the
deliberate line between "checked at all" (free, automatic) and "reusable
generically at different concrete types" (write the `_` line): an
undeclared macro used at two genuinely different types in two different
places has its variable bound by the *first* use encountered, and a second,
incompatible use is reported as a real mismatch — see
`an_inferred_macros_type_is_shared_monomorphically_across_the_program`.
Promoting a macro from inferred to declared (adding a plain `_` line, or a
`(? ...)`-generic one) is what turns that shared binding into a per-use
fresh one.

Macros are solved in **dependency order** — callees before callers, by a
post-order walk of the call graph — so a macro's own body decides its type
before any caller's use of it can. Source order does not matter. A
recursive cycle has no callee-first order to find, so its members are
solved where they stand and a self-reference contributes nothing.

**A plain call's single argument is now checked, too.** Previously,
`domain` was only ever consulted through composition (`->`/`<-`, a `[]`
mediator's branches, a `%` conditional's own agreement) — an ordinary call
`(f x)` was never checked against `f`'s declared domain at all. It now is,
for the one unambiguous shape: exactly one argument, whose own type is
itself knowable:

```rebis
(_ f Number Verdict)
(_ produce X Report)
(f (produce 1))    ; produce answers Report, f wants Number — refused
```

Several arguments are checked **positionally** against a product domain of
matching arity — see "Typing a macro's parameters", below, which is the
same reading from the caller's side. A domain that is not such a product
describes what the macro consumes as a whole, and then only the
single-argument shape is checked against it; guessing which of several
arguments a plain domain meant is the guess this module refuses to make.

### Arity

A call whose argument count cannot bind is refused before the program
runs, mirroring `apply`'s own rule exactly: equality for an ordinary
macro, and a floor for a gathering one (`(~ f (a b ,rest) …)` takes two or
more). This is a runtime `ArityMismatch` the checker can prove, and
anything it can prove it should refuse before the first model call.

One shape is deliberately **not** checked: a **spread**. `,name`, where
`name` is not one of the body's own parameters, hands a list to `apply`,
which takes it apart into arguments — so one written argument may become
five, and neither the count nor the positions are knowable here. The
distinction is the evaluator's own: inside a macro body a `,x` on a
parameter is consumed by substitution and never reaches the call as a
comma, while a `,x` on anything else survives and spreads.

### A declared universal is rigid while its definition is checked

`(? A)` means two opposite things depending on which side of a
declaration you are standing on, and the checker keeps them apart.

At a **use** site it means "the caller picks" — a solvable hole, freshly
instantiated, which is the let-polymorphism above. At a **definition**
site it means "this body must work for every A a caller might pick", so
the body may pick *none*. There, the variable is **rigid**: it unifies
with itself and with nothing else.

```rebis
(_ double Number Number)
(~ double (n) ($ "double" n))
(_ ident (? A) (? A))
(~ ident (x) (double x))       ; refused
```

`ident` promises to work for every object; `double` only works for
`Number`. Without rigidity this was accepted — and worse, the solved
substitution was then read back over the declaration, so the checker
reported `ident : Number → Number`, which is not what the author wrote. It
accepted a lie and then told one. A declared scheme is now restored
exactly as written, and a rigid variable prints as `!A` so a mismatch
reads as a broken promise rather than as two objects that happen to
differ.

## `=` binds a type, and the checker enters its scope

`(= name value body)` runs `value` once and names its answer for `body`,
so the name carries that answer's type — and a use of it that disagrees is
a real mistake, not an ambiguity:

```rebis
(_ mk A Number)
(_ want Text Text)
(= v (mk "q") (want v))    ; refused: mk answers Number, want consumes Text
```

A `=` binding is kept in its own environment, separate from macro
parameters, and the difference is not bookkeeping. A parameter is *syntax*
substituted afresh at every call site, so a conflict between two of its
uses is not the author's mistake and is deliberately not reported. A `=`
binding is the opposite: one expression runs once and its answer is named,
so the name has exactly one type. Sharing one map would extend the
parameter's silence to bindings, and the silence is the only thing that
made this gap survive.

The binding is popped after its body, restoring any outer name it
shadowed, so a scope does not leak into its siblings — and the top-level
walk now visits a `=` as **one** expression. It used to descend through it
into the value and the body as unrelated siblings, which is how the name
connecting them carried nothing: the checker's scopes and the evaluator's
disagreed exactly where a binding is what makes two halves one program.

A related fix fell out of this. `(&: source)` — a **read** — was typed as
a pass-through wrapper, so it answered its own path rather than what the
source contains. Nothing caught it while `=` lost the type on the way
through; `std/seam`'s `std-reading` then handed a path where the contents
were meant to go.

## Tagged sums and conditional branches

`(.. (* Tag1 A1) (* Tag2 A2) ...)` declares a finite tagged sum. Tags must
be distinct. Their order does not affect type equality; the checker compares
payloads by tag. `0` and `(..)` denote the empty sum; `1` denotes the empty
product. These objects have constructors and eliminators inside the pure `__` core.

`%` checks agreement between branch inputs and outputs. A predicate tree's
number of leaves does not establish tag coverage: predicates may overlap,
repeat, or ignore the input. The checker therefore does not report tag
exhaustiveness from leaf counts. The pure `__` core provides exhaustive tagged elimination with
`(.. value ([Tag] x body) ...)`.

## The budget operands: `(_ f A B MAX FIRES)`

A declaration may name two more things about `f`: how long its own answer
may be, in characters, and how many model calls it may fire. They are
checked at opposite moments, for a reason worth stating plainly — a
*length* cannot be known until an answer exists, but a *firing count* is
computable from the program's own structure before anything runs. So `MAX`
is enforced at run time and `FIRES` at check time, and that difference is
not an inconsistency but the whole point of the enrichment above.

**A malformed declaration is refused, never ignored.** Every
syntactically present `_` leaves either a signature or a diagnostic:
`(_ f)`, a target that is not a bare name, a domain or codomain that is
not a type, a ceiling that is not a number, and a ceiling too large for
its counter are all reported. They used to be discarded silently, and the
program then ran with no ceiling at all — the author sees an accepted
program and believes a budget is being enforced.

That asymmetry is deliberate and worth naming, because the opposite habit
is right everywhere else here. Declining to *infer* an unrecognized shape
is conservative: the checker knows less and says less. Declining to *read
a ceiling the author wrote* is not conservative at all, because the author
already said what they wanted. A contract that fails open is worse than no
contract, since it is the one thing in this module that can refuse a run.

```rebis
(_ headline Report Summary 80)
(~ headline (r) (-> r "Write a one-line headline."))
(headline "Q3 numbers came in ahead of plan across every region.")
```

`typecheck` cannot enforce this the way it enforces domain/codomain — a
composition's shape is known before anything runs, but an answer's length
is not knowable until the answer exists. So this is the one part of the
`_` system checked at *run* time rather than parse time: once `headline`'s
call resolves to a value, `Engine::run_node` compares its length (in
characters, the free and exact `[length]` reading, not a token estimate)
against `80`. Within budget, nothing changes. Over budget, `headline`'s
answer becomes nothing — the same "declined" reading an unbound `=` value
already gets — and `RuntimeDiagnostic::OverBudget` names the macro, the
declared ceiling, and the actual length.

**Declined, never truncated.** This module refuses to guess at what a
caller did not ask for — `[round]` never picks a precision nobody named,
`check_square` never guesses which factor an unrecognized shape was meant
to be, and cutting a model's own words at an arbitrary character is
exactly that kind of guess, made worse by how naturally it lands mid-word
or mid-token. A caller who wants a *shorter* answer instead of a *declined*
one reaches for `std-bounded` (`std/assurance.rebis`, next section)
explicitly, which revises in the caller's own words rather than mutilating
the model's.

### The fifth operand: a firing ceiling

```rebis
(_ pipeline Repo Verdict * 4)
```

`*` in the fourth slot declares a firing ceiling without also declaring a
character one. `FIRES` is checked against the provable cost floor described
in "## The enrichment" above: refused only when the program's own structure
*already* guarantees more calls than were promised, which cannot be a false
alarm.

**Only ever additive.** A `(_ f A B)` declaration — three operands, no
budget — is never budget-checked; nothing about existing programs changes.
A budget operand that is neither a bare unsigned integer nor `*` produces
a diagnostic. Invalid contracts are never silently dropped.

`crate::category::signatures(program)` exposes every declared `Signature`
(including `max_chars`) to a host that wants to enforce or inspect the
same budgets outside `orchestrate` — `run_orchestration` itself is just
its first, built-in caller.

## Bounding an answer without declaring a type: `std-bounded`

A caller who wants a length ceiling without committing to `_`'s
composition checking at all has a second, standard-library route:
`std-bounded`/`std-bounded-retry` (`std/assurance.rebis`). Where `(_ f A B
MAX)` *declines* an over-budget answer, `std-bounded` *retries* — a
caller-supplied `reviser` gets the over-budget draft as `INPUT` and
returns a shorter attempt, checked again with the same free `[length]`
comparison, until one actually fits:

```rebis
(# std/assurance)
(~ draft () "Write a product announcement.")
(~ shorten (text) (-> text "Rewrite this to fit the limit, keeping the meaning."))
(std-bounded draft shorten 280)
```

No interpreter changes were needed for this — it is ordinary Rebis, a
`%` gate over a `[length]` comparison recursing through itself, the same
shape every other unbounded library recursion (`std-repair-until`,
`std/linear`'s `std-power-of`) already relies on the runtime's
`macro_expansions` limit to bound. Pick `_`'s `MAX` when an answer that
cannot be shortened should refuse rather than loop; pick `std-bounded`
when a caller-supplied revision is an acceptable, even expected, part of
reaching a valid answer.

## The other resource: `src/borrow.rs`

A category answers "does this composition make sense." It says nothing
about **size** — how many words, how much fan-in, one prompt's `INPUT:`
section actually receives, which is what turns directly into tokens and
cost. Nothing in the interpreter bounds this statically; `RuntimeLimits`
(`model_calls`, `macro_expansions`, module imports) only bounds it at run
time, after the model has already been asked. `src/borrow.rs`'s
[`check_budget`] moves a piece of that earlier: given a [`Budget`] (a word
ceiling per prompt, a branch-fan-in ceiling per `[]`), it walks a program's
static shape and reports every site that would exceed it, before anything
runs.

This is named for what it is doing, not for a literal transplant of Rust's
borrow checker — Rebis has no aliasing problem for one to find. `[]`
branches are already proven isolated (`docs/ALGEBRA.md`), so there is no
live-reference conflict this module needs to catch; what it tracks instead
is the one un-bounded resource Rebis actually has: how much text a written
program's own shape can pile into one place. "Borrowing," here, is a
program borrowing against a token budget, and the checker is exactly as
conservative as `_`'s: a macro call whose body is not visible
contributes an unknown, never a guessed number, and an unbounded `Budget`
reports nothing at all.

```rebis
(+ "Answer in one word only."
   (["merge these findings"] finding-a finding-b finding-c finding-d))
```

`check_budget` sums the four branches' literal word counts (when they are
themselves literal, or otherwise stops honestly at "unknown"), adds the
active framing's words, and reports the mediator's fan-in against whatever
`Budget` a caller supplies — the same shape of check `kaos-core::cost`
already does for firing *counts*, extended here to context *size*, and
moved into the language itself rather than staying a downstream tool's
concern.

## A third static reader: `src/guard.rs`

A category answers "does this composition make sense" and a budget answers
"is this too big." Neither says anything about **risk** — specifically, the
one place Rebis lets a model's own words become executable structure: `><`.
`docs/AGENT_GUIDE.md` already says what to do about it in prose ("bound it
with a lazy gate, imaginary space, expansion budget, supervisor port, or
invariant"); `src/guard.rs`'s [`check_generation_guards`] makes three of
those five checkable rather than merely written down — a `%` gate (lazy: the
branch never even fires unless chosen), a `{}` imaginary space (bounded: a
bad generation's blast radius is contained to the space), and an `@`
invariant (checked: every arrow the generation's output might route through
is verified). An expansion budget and a supervisor port are runtime concepts
with no shape in the parse tree, so this module does not claim to check
them — only what a static reader can actually see.

```rebis
(% "is the plan settled?"
   (>< "write the next step as a program")
   "not yet")
```

Guarded: the generation only fires if the gate selects that branch. Remove
the `%` and call `><` bare at the top level, and `check_generation_guards`
reports it — the same diagnostic `kaos rebis check`'s `guards` line prints.

**Purely advisory, like `check_budget`, not enforced like `typecheck`.** An
unguarded `><` is a real risk, not a broken promise the way a type mismatch
is — a caller may have already bounded it some other way (an expansion
limit, a supervisor inlet) this module cannot see, and refusing to run on a
static heuristic alone would be exactly the false confidence `docs/SPEC.md`'s
"Scope discipline" warns against building. `check_generation_guards` is
never called from `run_orchestration`; a program with an unguarded `><` runs
exactly as it always did unless a host chooses to call this and act on it.

## What each module changes about a running program

`check_budget` (`src/borrow.rs`) and `check_generation_guards`
(`src/guard.rs`) change nothing: both are pure functions from `&Expr` to a
list of diagnostics, called or not, entirely outside `orchestrate`'s own
path. A program that never calls either behaves exactly as it did before
they existed.

`typecheck` (`src/category.rs`) gates orchestration and also checks inferred
macros and pure `__` terms. Runtime checking uses the resolved declarations;
closed categorical terms and certificates are checked at execution too,
including after expansion. Static diagnostics are not proofs of the semantic
content of model output. See the pure-core scope at the start of this document.

`(_ f A B MAX)`'s runtime half touches one more place, deliberately
small: `Engine::run_node` reads `f`'s declared `max_chars` (if any) off
the same signature map `typecheck` already built, once, before `Engine`
is constructed, and compares it against the actual answer after a call
resolves. A program with no fourth operand anywhere is unaffected — the
comparison is only ever made when a signature declares one.
