# Writing excellent Rebis

This is the practical authoring guide for humans and agents. The formal truth
is [SPEC.md](SPEC.md), the form encyclopedia is [REFERENCE.md](REFERENCE.md),
and reusable vocabulary is indexed in [STD_API.md](STD_API.md). This guide asks:
how do you turn an intention into Rebis that is correct, creative, inspectable,
and able to extend itself?

## Write a program, not an answer

A quoted string is an instruction sent to a model, not a literal answer:

```rebis
"Greet the reader warmly and ask what they want to build."
```

Writing `"Hello!"` asks a model to respond to “Hello!”. Every model call is
visible as a quoted prompt; every other form arranges, transforms, remembers,
routes, or checks those calls.

Before writing source, name the value the program must return, the evidence
needed to trust it, which work is sequential or independent, what must cross
each stage, and what can be deterministic or remembered instead of asked again.
Choose the smallest graph that makes those facts visible.

## Working vocabulary

```text
"prompt"              fire one model call
(-> a b c)            route each answer into the next stage
(<- a b)              reverse written flow: exactly (-> b a)
([m] a b ...)         run independent branches; mediate labeled results
(% c yes no)          lazy binary branch; c yields one 0-or-1 token
(%? try repair)       try; if it answered nothing, repair reads why as INPUT
(</> a)               answer a and end the enclosing {} or the run, now
(?# text)             a model's numbered/bulleted list as a free list of items
($ a b ...)           compose one prompt from inert text/values; fire once
(= x a body...)       compute once, bind the answer, continue
(+ context body...)   frame every prompt below; context does not fire
(? topic...)          recall topical evidence; no model call
(* topic body)        supersede older evidence with a correction
(! body)              keep the answer in durable dream memory
{ body... }           explore; only the final answer reaches the record
(@ check body...)     enforce check after every arrow below
(~ f (x...) body)     define a structural macro
(# module)            import definitions
'expr and ,name       quote a macro template and splice caller syntax
`expr                 quote with ,name holes filled here: capture, visibly
'"text"               held text: answers its words, never fires
&                     receive host input; bind it with `(= port (&) body)`
<>                    the current program as canonical syntax
(>< prompt...)        generate Rebis, parse it, and execute it
(^ expr)              invert arrow orientation without a model call
(<-> expr)            request reasoning, stored apart from evidence
(>-< expr)            suppress reasoning for terse protocols and gates
(: level expr...)     think at low/medium/high/max over a subtree
(/ provider:model e)  route a subtree through a host model
| ... |               exact, free numeric plane; '(1 2) is a vector in it
```

Multiple top-level forms share scope and run in order. Bare atoms are symbols,
not prompts. `nothing` is absence, not the string `"nothing"`.

## Select context before asking a model

`?< selector <refinement> ... >` reads the whole retained archive. A text
selector keeps subtrees containing all query tokens; nesting refines a scope,
siblings combine nodes, and `(origin output)` separates run results from source
or chat. Use `(children)` / `(parent)` for Fibonacci navigation, inclusive
`(span min max)` and `(charge min max)` filters, and `(take n)` for explicit
selection limits. A charge is retrieval weight, not authority.

```rebis
(= evidence ?< (origin output) <"retry" <"queue" <(take 4)>>>>
   ($ "Explain these observations and identify missing evidence:
" evidence))
```

This makes one model call, at `$`. Selector strings are data; input/file loads
and executable forms are refused inside selectors. Bound selections and arrows
retain complete immutable tree values; prompt rendering is limited to 1597
UTF-8 bytes per selection. State missing evidence when a selection is empty.
`?` continues to recall accepted evidence, and `?~` returns compatible excerpts.
Only the host's archive is accessible; selection grants no new capabilities.

## Shape follows dependency

Use arrows only when the next stage needs the previous answer:

```rebis
(-> "Inspect the failure and identify its first reproducible symptom."
    "Trace that symptom to a root cause."
    "Implement the smallest complete fix and run the relevant checks.")
```

Use a square only when branches can begin independently. Its mediator receives
`RESULT 1`, `RESULT 2`, and so on in source order:

```rebis
(["Reconcile the reports against the original request. Resolve disagreements,
   preserve supported details, and return one verified answer."]
 "Solve from first principles."
 "Try to falsify the obvious answer and report counterexamples."
 "Check every constraint and edge case independently.")
```

Do not create branches that merely paraphrase one another. Diversity should
come from different evidence, methods, assumptions, tools, sources, or failure
models. Give the mediator the original objective; “pick the best” without it is
not verification.

Use `=` when an expensive answer is reused. Use `$` for inert prompt
construction, never to transport a computed answer: arrows carry results.
Macros substitute syntax, so repeating a parameter repeats an executable
argument and may multiply calls.

## Reliable patterns

For implementation, make the graph do the work rather than discuss it:

```rebis
(-> "Inspect the repository, reproduce the behavior, and locate the responsible
     code. Do not edit yet."
    "Implement the fix in the workspace and preserve unrelated changes."
    "Run focused validation, inspect failures, repair the implementation, and
     return the completed result with concrete verification.")
```

For current research, separate gathering from synthesis. Gatherers should use
web/browser tools, record dates and primary URLs, and distinguish observation
from inference. A challenger should test freshness, provenance, or coverage.

For exact work, use `| ... |` and crossings such as `[length]`, `[lines]`,
`[calls]`, `[atoms]`, `[gematria]`, `[abs]`, and `[round]`. Do not spend a model
call on arithmetic the numeric plane can perform exactly. When external tools
are needed, use independent calculation and substitution-checking branches.

A value in that plane may be many quantities: `'(1 2 3)` is a vector and
`'('(1 2) '(3 4))` is a matrix, `[product]` scales, contracts, maps and
composes, and `[solve]`, `[determinant]`, `[rank]`, `[transpose]` and
`[identity]` are exact. Weighting a set of readings, fitting a line through
points, testing whether a system has an answer at all — these are free, and a
model asked to do them instead will be approximately right and confidently so.
`(# std/linear)` is the vocabulary. Sizes are usually irrational and the plane
refuses them rather than rounding: compare `[norm]`, not `[abs]`.

Let the language hold the control flow a model would otherwise be asked to
narrate. A loop that improves until a gate says done is
`(= d (%? (.) "Draft") (% (-> d "Done? 1 or 0") (</> d) (-> d "Improve" <>)))`
— the state rides the re-entry, `</>` leaves the moment the verdict lands, and
nothing after it is paid for. Wrap anything that may fail — a `><`, a strict
gate, a load — in `(%? attempt repair)` so the repair reads the failure instead
of the run ending on it. When a model returns a list, `(?# answer)` makes it a
list: spread it into a square to fan out one branch per item, frame every item
with `+`, count it in `| |`. When a worker should remember what it was built
for, build it with a backtick: `` `(~ (x) ($ ,finding x)) ``.

For long-lived work, use `&` for external input, `!` for knowledge that should
survive, `?` for evidence already learned, and `*` when later evidence corrects
earlier belief. Use `{}` for experiments whose dead ends should not pollute
ordinary recall. An awaiting port is healthy suspension, not failure.

## Creative Rebis

Creativity is new structure that earns its cost:

- rotate a pipeline with `^` and compare the orientations;
- explore in `{}` and retain only a distilled discovery;
- use macros as graph combinators, not merely text aliases;
- route cheap exploration and expensive judgment to different models;
- measure the running program and adapt on real call or atom counts;
- construct a critic tailored to another branch's method;
- generate a bounded specialist with `><`, then verify it before durable effects;
- use `@` to enforce a property at every transition.

A strange glyph is not creativity by itself. The reader should be able to say
why each branch exists, what crosses each edge, and why the returned value is
more trustworthy or expressive because of the shape.

## Expanding and self-rewriting Rebis

Prefer macros and modules when the structure is known:

```rebis
(~ verify (work)
  '(-> ,work
       "Test the incoming result against the original requirements. Repair it
        if needed and return only the verified result."))
(verify "Produce the first complete draft.")
```

Use `><` only when the graph cannot be known until runtime. Generated source is
executable authority: bound it with a lazy gate, imaginary space, expansion
budget, supervisor port, or invariant. A self-improving program needs a
measurable objective, held-out checks, preserved checkpoints or rollback, and
an explicit stop/await condition. “Rewrite yourself until better” is not a
specification.

`<>` reads canonical current source but supplies no base case. Executing it
recursively or generating unbounded `><` programs consumes expansion limits;
make progress and termination visible.

### Producing subsystems and healing them

A parent may expand a known child with a macro, open explicit nested Rebis, or
generate an unknown specialist with `><`. State each child’s ports, returned
value, model/tool authority, resource budget, validation, lineage, persistence,
and retirement rule. Parse and dry-run generated source; bound generation depth.

Self-healing is an evidence pipeline: detect, classify, contain, diagnose,
propose, validate in isolation, adopt atomically, observe. Retry only transient
failures. Preserve the last accepted state. One unchanged fault needs bounded
attempts before backoff, rollback, quarantine, or supervisor escalation.

A self-rewrite is a transaction over versioned source. Generate away from
accepted state, parse and expand under limits, test on regression and held-out
cases, compare quality and cost, then let an independent gate adopt it. Keep
parsing, budgets, checkpoint integrity, authority, and adoption in an immutable
or independently supervised trust base.

## Type contracts and pure terms

Use only ASCII operators in types: `(_ Name TYPE)` aliases a type;
`(_ f DOMAIN CODOMAIN [MAX [FIRES]])` declares a macro contract; `(? A)` is a
parametric variable, `(.. (* Tag A) ...)` a tagged sum, `0` the empty type and
`1` unit. Budgets are unsigned integers or `*` for no declared ceiling.
Names and tags are identifiers, not type keywords. `=` binds a value and its
inferred type; `!` retains a result and is not a type-variable constructor.

`(__ T term)` checks a closed pure term; `(__ T left right certificate)`
checks an equation. Use `.:` for functions, `.::` for application, `[]` for
products, `.<` for projection, `.>` for sum injection and `..` for exhaustive
cases. Host calls and effects cannot occur inside this core. `%` outside it
is a predicate gate, not exhaustive matching. `(? A)` is rigid in definitions;
use a concrete interface such as `Topic` when a callee requires one.

Check with `kaos rebis check FILE` before adopting a program, or `loki check`
for Loki's full source tree. Imports participate in the check, and missing
modules fail it. Undeclared macros are inferred. Contracts on model prose
remain assumptions about its meaning; the pure kernel's equations do not
justify rearranging effectful calls or bypassing runtime limits.

## Final review

1. Parse with `rebis check FILE` or the host parser and format the source.
2. Count visible prompt firings, invariant checks, and repeated macro arguments.
3. Confirm every arrow carries a useful value and square branches are independent.
4. Confirm the final expression returns the requested value, not a plan or log.
5. Put terse gates under `>-<`; use `<->` where retained reasoning matters.
   Spend `(: max …)` on the few nodes that decide something and leave the rest
   alone — an effort on every form is the same as an effort on none.
6. Spell routing `(/ provider:model expr)` and effort `(: level expr)`.
7. Import standard-library names instead of inventing functions.
8. Make retries safe with idempotence, checkpoints, validation, and correction.
9. Keep permissions and irreversible effects outside generated text unless the
   host explicitly grants them.
10. Read the graph. If its purpose is not visible, the program is not finished.
11. If several macros must compose a specific way and getting it wrong would
    be expensive to discover at run time, declare it: `(_ f A B)` for each,
    then run `kaos rebis check FILE` (use `rebis typecheck FILE` to inspect
    inferred signatures with best-effort imports). A violated
    declaration refuses the whole run before anything fires — see
    `docs/CATEGORY.md`. Skip this for anything smaller; declaring a type for
    every macro in a short program adds ceremony a reviewer has to read
    without adding a mismatch it would have caught.

Common failures are writing answer text as a prompt, assuming groups carry
values, using a square as a conditional, asking an arbiter to choose without
the objective, confusing topical `?` with the previous value, polluting memory
with discarded candidates, and using unbounded `><`. The obsolete
`expr/model` postfix routing is not current Rebis; use `(/ model body)`.

A complete Rebis program makes its execution inspectable: the source states who
works, what each call knows, how evidence moves, where disagreement is resolved,
what is remembered, and what must be true before the result may leave.

## Standard context applications

Capture a tree once with `(# std/archive)` and `(= scope (std-archive) body)`.
Use `std/retrieve` for limited AND/OR queries and lazy fallback, `std/provenance`
to separate output, user requirements, advice and speculative attempts, and
`std/investigate` to pass those views to caller-defined workers. Scope arguments
are bound trees; bind nested computations before passing them onward. `std/measure`
reads exact context counts, tokens and charge; `std/list` exposes charge/span
vectors for `std/linear` and `std/sample`. Empty context is data, errors propagate.
All existing modules expose a context API; [STD_CONTEXT](STD_CONTEXT.md) maps them.
