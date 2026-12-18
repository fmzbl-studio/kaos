
This is the per-macro contract sheet for the embedded Rebis standard library.
The implementation remains the authority, but each entry below states what
the arguments mean, what kind of expression each higher-order argument should
be, and where repeated syntax spends model calls.

Module paths stay under `std/...`; public macro symbols always use the
`std-` prefix so importing standard modules cannot silently collide with
collection or user macros.

Most macros in this library now carry a type declaration in their own
source. `rebis typecheck src/std/<module>.rebis` prints every signature the
checker solved, and `((# std) (.))` checked as one program prints the whole
library's — declared and inferred alike, each with the model calls it
provably spends. Where a signature and this sheet disagree, the signature
is the one the checker enforces.

A signature here reads in Rebis's own object grammar: a bare name is a
leaf, `(-> A B)` is a morphism passed rather than called, `([Tag] A B)` is
an ordered tuple, `(? A)` is generic. A domain written as a product of
the macro's own arity describes its PARAMETER LIST — which is the common
shape in this library, because a structural combinator names its subject
through parameters and leaves what an arrow routes in free.

Structural macros do not contain prompt text. The examples use placeholder
symbols such as inspect or task; define those in a surrounding program before
running an example. A worker, judge, merger, or stop argument is normally a
bare macro symbol. A branch or continuation argument is a complete expression
when the entry says so.

## Structural context is built in

`?< selector <refinement> ... >` needs no import. It navigates charged archive
trees and preserves them through bindings and arrows; `?` and `std/memory`
continue to recall accepted evidence. These are different stores. The selector
names `(children)`, `(parent)`, `(origin ...)`, `(span ...)`, `(charge ...)` and
`(take ...)` have their special meaning inside `?< ... >`; they are not global
standard-library macros. See [REFERENCE](REFERENCE.md) for examples and
[SPEC](SPEC.md#structural-context-selection) for exact limits and semantics.


## Kernel

### std/assurance

std-verified(judge, worker, verifier, task) compares an independent worker result
with the same worker result passed through a verifier. The judge receives two
branches. Cost: worker twice, verifier once.

    (std-verified verified-plan design verify migration-task)

std-review(judge, worker, critic, repairer, task) preserves an untouched attempt
beside a sequential worker-to-critic-to-repairer attempt. Cost: worker twice,
critic once, repairer once.

    (std-review safest-plan design attack repair retry-queue-task)

std-repair-until(worker, critic, repairer, stop, value) repeats the three-stage
repair pipeline until stop returns yes. Cost: one stop plus one full pipeline
per non-terminal round; runtime budgets are the hard bound.

    (std-repair-until improve attack repair settled draft)

std-bounded(worker, reviser, max) fires worker, then hands the answer to
reviser and rechecks, until the answer's `[length]` actually fits max
characters — the check is free, so a round costs exactly the revision.
Runtime budgets are the hard bound; there is no separate attempt counter.

    (std-bounded draft-summary shorten-summary 280)

std-bounded-retry(reviser, max, previous) is std-bounded's own loop, exposed
for a caller that already has a first draft in hand (say, one a `[]` mediator
just produced) and wants to bound it without paying for a redundant first
firing.

    (std-bounded-retry shorten-summary 280 first-draft)

### std/flow

std-apply(worker, value) calls one higher-order worker on one value. Cost: the
worker's own cost.

    (std-apply inspect task)

std-compose(outer, inner, value) runs inner on value and routes that result into
outer. It is the three-argument form of function composition.

    (std-compose summarize verify task)

std-flip(worker, a, b) calls a binary worker with its two arguments reversed.

    (std-flip compare expected actual)

std-twice(work) sends the result of work back through the same work expression.
Cost: work twice.

    (std-twice inspect-task)

std-fan(judge, left, right) evaluates two complete branch expressions and
mediates them. A symbol judge is deterministic; a prompt or program judge
executes normally.

    (std-fan strongest-plan plan-a plan-b)

std-fan-three(judge, a, b, c) is the three-branch form of std-fan. Cost: one
evaluation of each branch.

    (std-fan-three strongest-plan plan-a plan-b plan-c)

### std/category

Names for effectful composition and syntax transformations (docs/CATEGORY.md) — `->`
and `<-` are already a category, `^` already a dagger; this module adds
vocabulary, not new runtime behavior, plus one new combinator.

std-dagger(work) is `(^ work)`, named.

    (std-dagger (-> "gather evidence" "write the verdict"))

std-opposite(consumer, producer) is `(<- consumer producer)`, named:
composition read from the consumer's side, in Rebis^op.

    (std-opposite "Deliver a verdict" "List the riskiest changes")

std-gather-two(a, b) converges two branches with `[(.)]`, the free identity as
mediator: no model call, and both branches' own answers survive as `RESULT
1`/`RESULT 2`, unlike a symbol judge's single pick.

    (-> (std-gather-two (read-the-logs) (read-the-diff))
        "Write one report citing both.")

std-gather-three(a, b, c) is the three-branch form. Cost: one firing per
branch; the gather itself is free.

### std/spread

std-best-of-two(judge, work) evaluates work std-twice and selects through judge.

    (std-best-of-two verified-plan (design task))

std-best-of-three(judge, work) evaluates work three times. Use a symbol judge for
three attempts with no additional model call.

    (std-best-of-three verified-plan (design task))

std-best-of-five(judge, work) evaluates work five times. This is intentionally
explicit rather than a numeric variadic form because Rebis has no numerals or
variadic macro parameters.

    (std-best-of-five verified-plan (design task))

### std/map

std-map-two(merge, worker, a, b) runs one worker over two static inputs and
mediates the results.

    (std-map-two std-reconciled inspect left-input right-input)

std-map-three(merge, worker, a, b, c) is the three-input form. Cost: worker three
times.

    (std-map-three std-reconciled inspect first second third)

std-zip(merge, left-worker, right-worker, value) applies two different workers to
one value and mediates their results.

    (std-zip std-reconciled inspect operate task)

When the inputs are ones a model listed rather than ones the caller wrote, use
`std/items`: `std-map-items` fans one worker out per item.

### std/gate

std-gate(topic, work) accepts one work result only when its content round-trips
onto the deterministic topic. It yields no output when the result is off-topic.

    (std-gate parser-benchmark (inspect task))

std-or-else(topic, primary, fallback) evaluates both branches and deterministically
keeps the answer that best closes on topic; ties prefer primary. This is eager,
unlike std-try-else.

    (std-or-else rollback-plan (primary task) (fallback task))

std-audit(judge, work, redo) evaluates two independent derivations and gives both
to the judge.

    (std-audit strongest-plan (design task) (design task))

### std/control

These wrappers expose the core lazy gate without changing its semantics. `%`
evaluates one condition, accepts only `0` or `1`, and evaluates one of two
explicit continuations. `std/control` imports `std/canon`, so each condition
is routed through `std-binary`; its `$`-composed instruction asks for one token
before the runtime validates the answer.

std-if(condition, when-one, when-zero) is the direct three-way form.

    (std-if (ready task) (ship task) (hold task))

std-when(condition, body) runs body only for 1; the 0 path is the inert
`nothing` symbol. std-unless(condition, body) mirrors it for 0.

    (std-when (approved patch) (deploy patch))
    (std-unless (healthy service) (open-incident service))

std-guard(condition, success, failure) names the same two-continuation seam
when the gate is part of a larger policy.

    (std-guard (valid input) (accept input) (reject input))

The close half of control flow, on `</>`. std-return(value) answers value and
closes the enclosing `{ }` or run — nothing after it there executes; a macro
expands in place, so wrap the region it should end in `{ }`.
std-return-if(condition, value) closes with value only when the condition
(routed through std-binary) answers 1, and otherwise continues. std-exit-if(gate)
is a pipeline stage: it reads the flowing value through `(.)` and closes with it
when gate accepts, else passes it on. Cost: one gate per guarded stage; nothing
after an accepted gate is paid for.

    {(std-return (cached-answer key)) (expensive-derivation key)}
    {(-> first-draft (std-exit-if good-enough) tighten (std-exit-if good-enough) polish)}

### std/loops

std-loop(value, step, stop) repeats step until stop returns yes. step and stop are
macro symbols; value is the current complete expression. The current value is
reused in the stop check and selected continuation.

    (std-loop task improve settled)

std-stabilize(value, step, same) repeats refinement until same says the current
and next values agree. Cost: the step may run in the comparator, selected
branch, and next round.

    (std-stabilize task improve std-agreed)

## Strategy

### std/evolve

std-evolve(judge, improver, value) places the current value beside one improved
candidate and lets judge select. Cost: improver once.

    (std-evolve strongest-plan improve draft)

std-ascend(value, improver, judge, stop) repeatedly evolves the value until stop
returns yes. It is a bounded hill-climbing topology, not a correctness oracle.

    (std-ascend draft improve strongest-plan settled)

### std/debate

std-debate(judge, advocate, critic, claim) evaluates advocate and critic on one
claim and mediates them.

    (std-debate strongest-case advocate critic claim)

std-panel-three(judge, lens-a, lens-b, lens-c, task) runs three perspective
workers over one task and mediates them.

    (std-panel-three strongest-plan engineer operator customer task)

std-cross-examine(worker, examiner, value) routes a worker result into its
examiner. The examiner receives the worker output as INPUT.

    (std-cross-examine draft attack task)

std-red-team(judge, builder, attacker, repairer, task) compares the original build
with a repairer result produced after the attacker sees the build. Cost:
builder twice, attacker once, repairer once.

    (std-red-team safest-plan build attack repair task)

### std/dialectic

std-diamond(reconcile, premise, consequence) reads one relation forward and in
backflow, then mediates both orientations.

    (std-diamond std-reconciled premise consequence)

std-reversible(claim, inverter) sends the inverted claim back into the original
claim frame. The inverter is a one-argument macro symbol.

    (std-reversible claim std-invert)

std-synthesis(synthesizer, thesis, antithesis) mediates the thesis beside an
antithesis grounded back into the thesis.

    (std-synthesis std-reconciled thesis antithesis)

std-face(name, reconcile, a, b, c) creates a three-edge doubled-direction
relationship under a named invariant. Cost: six directional readings and
four mediations.

    (std-face invariant std-reconciled a b c)

std-anneal(structure, deepen, settled) recursively deepens a whole structure
until settled returns yes. Cost: the structure and its deepener re-fire each
round; bound both expansion and model budgets.

    (std-anneal lattice deepen settled)

### std/canon

std-binary(question) appends the exact 0/1 answer contract and is the standard
condition wrapper.

    (std-binary (-> task classifier-question))

std-agreed(left, right) is the canonical phrasal comparator for two results.

    (std-agreed left right)

std-reconciled(left, right) asks for one account that preserves the useful
distinctions between two results.

    (std-reconciled left right)

std-invert(claim) asks for the strongest opposite claim and its prediction.

    (std-invert claim)

std-steelman(claim) asks for the strongest possible opposite position.

    (std-steelman claim)

### std/shape

std-final-only(work) requests only the deliverable, without a preamble.

    (std-final-only task)

std-one-word(work) constrains the result to one word.

    (std-one-word classification-task)

std-stepwise(work) requests a visible sequence of reasoning steps and a result.

    (std-stepwise task)

std-with-evidence(work) requires every claim to carry its supporting evidence.

    (std-with-evidence report)

The shape macros are phrasal and therefore intentionally cost one additional
prompt stage each.

## Search and control

### std/search

std-try-else(accept, primary, fallback) runs accept on primary and lazily expands
fallback only when accept returns no. The three arguments are macro symbols or
complete expressions as appropriate to their use.

    (std-try-else std-binary primary fallback)

std-route-two(first-kind, specialist-a, specialist-b, task) classifies once and
expands only the selected specialist.

    (std-route-two parser-kind parser-specialist runtime-specialist task)

std-route-three(first-kind, second-kind, a, b, c, task) nests std-route-two for a
three-way lazy dispatch. The second classifier only runs when its branch is
selected.

    (std-route-three parser-kind runtime-kind parser runtime integration task)

std-dnc(task, simple, direct, left, right, merger) solves simple tasks directly;
otherwise it splits into left and right tasks, recursively solves both, and
mediates them. Cost is exponential in depth unless simple returns yes.

    (std-dnc task simple direct split-left split-right std-reconciled)

std-tot(value, expand, judge, stop) makes three expansions, selects one, and
recurses until stop returns yes. Cost: three expansions per non-terminal round
plus the judge and stop work.

    (std-tot draft expand strongest-plan settled)

### std/tournament

std-tournament-four(judge, work) builds four attempts as two semifinals and a
final. Cost: work four times and judge three times when judge is a prompt.

    (std-tournament-four strongest-plan (design task))

std-playoff(judge, semi-a, semi-b) mediates two prepared semifinal expressions.

    (std-playoff strongest-plan semifinal-a semifinal-b)

std-consensus-three(reconciler, work) evaluates work three times and merges all
three results instead of selecting one.

    (std-consensus-three std-reconciled (design task))

This module re-exports std/spread, so std-best-of-two, std-best-of-three, and
std-best-of-five are also available after importing std/tournament.

### std/reflexion

std-reflexion(worker, critic, task) attempts the task, critiques the attempt, and
retries with the critique as INPUT. Cost: worker twice, critic once.

    (std-reflexion solve critic task)

std-exchange(advocate, critic, claim) alternates advocate, critic, advocate in a
sequential arrow.

    (std-exchange advocate critic claim)

std-duel(judge, advocate, critic, claim) runs two exchanges with opposite final
speakers and mediates them.

    (std-duel strongest-case advocate critic claim)

### std/committee

std-chaired-panel(chair, judge, a, b, c, task) routes the chair's criteria into
three independent panel branches before judging them.

    (std-chaired-panel chair strongest-plan engineer operator customer task)

std-quorum(agree, proceed, abort, left, right) runs agree as a lazy condition and
expands exactly one complete continuation expression. proceed and abort are
not implicit zero-argument calls.

    (std-quorum std-agreed (ship task) (hold task) left right)

std-campaign(planner, executor, reviewer, task) routes a plan into execution and
the execution into review. Cost: one call graph for each stage.

    (std-campaign plan execute std-review task)

## Restart, gating, duality, and the host seam

### std/spiral

Fibonacci restart scheduling. Budgets are lengths of text, not numerals, so the
recurrence is concatenation and the whole ladder is assembled during expansion
with no model call. The gate stops the ladder; runtime budgets are the hard
backstop.

std-next(a, b) is the recurrence: the successor of two rungs is the two rungs
written next to each other. Cost: nothing fires.

    (std-next eight thirteen)

std-draw(frame, work, budget, crossing) is one banished working. frame is a
one-argument macro composing the directive from the budget; work is a
one-argument worker. The crossing arrives as INPUT through an arrow, never
through frame — a crossing is a computed value and `$` interpolates only inert
text. Cost: crossing once, worker once.

    (std-draw directive repair eight opening-verdict)

std-solar / std-lunar(frame, distil, work, gate, crossing, budget, grown) are the
two universes. distil is a one-argument macro producing the verdict that
survives banishment; gate is a one-argument 0/1 judge. std-lunar wraps the
working in `^`, so the twin is the same intent drawn backwards rather than the
same prompt retried; the two macros are mutually recursive, which carries the
polarity with no state. Cost: one drawing per rung. The attempt is bound before
it is judged, so the rung the gate accepted is the rung the ladder returns —
written into both positions, the two were separate drawings and the ladder
handed back one no gate had ever seen.

std-spiral(frame, distil, work, gate, crossing, seed, grown) enters the ladder
solar-first. seed and grown are the first two rungs, so an ablation against a
doubling schedule is a change of arguments.

    (std-spiral directive verdict-of repair accepted opening eight thirteen)

std-restart(...) is the same ladder without polarity, for the ablation and for
workers whose orientation carries no meaning.

### std/sieve

Short-circuit gating over several judges. The language cannot synthesize a bare
0 or 1, so these compose control rather than conditions: each nests `%` so a
later judge expands only when an earlier one left the decision open. A rejected
sieve pays for one judge, not all of them — order the cheapest, most decisive
judge first.

std-when-both(first, second, value, body) runs body only when both judges accept.
std-when-either(first, second, value, body) runs body when either accepts.
std-guard-both / std-guard-either(first, second, value, accepted, rejected) add an
explicit rejection continuation. std-sieve-three(first, second, third, value, body)
chains three gates.

    (std-when-both compiles tested patch (ship patch))

### std/mirror

Orientation duality as a combinator. `^` changes a working's meaning without
firing anything.

std-mirror(work) is the dual reading. std-both-ways(judge, work) runs both
orientations and converges them; std-obverse(judge, worker, value) is the same
for a worker applied to a value. Cost: the working fires twice.
std-alternate(value, step, stop) iterates with each round's result inverted, so
consecutive rounds approach from opposite directions.

    (std-both-ways strongest-reading (-> evidence claim))

### std/seam

Host-in-the-loop, through the `&` input port — the only place a value reaches a
program from outside it, and the only gate in the library that is not a
judgement. A port symbol used where a value flows yields the host's value with
no model call, so mechanical fitness (tests, a compiler, a proof checker, a
supervisor) reaches a program here or nowhere.

A port name is not a value: the evaluator never substitutes it and shadows a
same-named parameter inside the body, so no macro can parameterize one. These
macros fix the canonical port name `seam`; nested uses share it, and a program
needing two distinct inputs writes `&` directly.

std-await(body) receives the port and runs body with it bound. std-received(work)
runs work and takes the host's delivered value as the result.
std-gated-by(work, accepted, rejected) runs work and lets the host decide — the
decision costs nothing and no answer can argue with it.
std-supervised(work, follow) continues under the host's direction.

    (std-gated-by (repair task) (ship task) (banish task))

### std/measure

Arithmetic, comparison, and the questions a run can answer about itself —
everything the numeric plane's five operators do not do directly.

Every macro here is **free**. The plane fires nothing, so counting, folding,
comparing and reducing spend no model calls. That is the whole reason to have
it: asking whether there was enough evidence, or whether something got cheaper,
used to cost a firing each, and the answer came back as prose from something
with an interest in the outcome.

std-add(a, b) is the monoid operation named, and std-less-one(n) is the
predecessor — subtraction never needed a glyph, because `^` is the inverse and
`$` assembles. std-fold-times(op, unit, n, x) is the whole ladder in one macro:
hand it addition and it multiplies (std-times), hand it that and it raises to a
power (std-power), and it does not stop. Recursion here is a macro calling
itself through a gate, exactly as every Rebis loop already is.

std-under, std-over, std-equal and std-at-least all answer 0 or 1, which is the
protocol `%` already reads — so a quantity decides and a text-plane program
branches on it, with no control flow added to either side. std-at-least is the
shape most gates actually want and the one a yes/no judge cannot express at all:
not whether there is any, but whether there is enough.

std-root(n) is the digital root, and it needs no loop — repeated digit-summing
has a closed form, one plus the predecessor modulo nine. A regime is WRITTEN
rather than passed, because `/` takes a bare selector fixed at parse time; there
is no macro here taking a modulus as an argument.

std-spent(), std-known(topic), std-size() and std-weight(text) are the
reflective pole: how many calls the run has made, how much the record holds on a
subject, how large the program is, and the numeric reading of a text. Each is a
crossing, and each is free.

std-enough(topic, floor, known, unknown) is what std/memory's std-recalled
wanted to be — it costs no call and asks the question a run actually has.
std-cheaper-than(old, work, accepted, rejected) is the mechanical gate for
self-improvement: a model asked whether its own rewrite is better says yes;
asked whether it made fewer calls, it is not asked at all, because the run
counts.

    (std-enough the-retry-queue 3 (build-on-it) (investigate-it))

The division of labour, since it decides what belongs here: numbers settle
QUANTITATIVE questions — enough, cheaper, how many, do enough agree. They settle
nothing qualitative, and whether a plan is testable still costs a call.

### std/linear

Linear algebra over the extent. A quoted list in the numeric plane is many
quantities — `'(1 2 3)` a vector, `'('(1 2) '(3 4))` a matrix — and this module
is the vocabulary a person doing linear algebra already has, spelled the way the
rest of the library spells things.

Every macro here is **free**, which is the reason to reach for it. A program can
invert a matrix, solve a system, weigh a set of readings and decide on the result
without spending a single model call.

**Shape.** std-entries(v) is how many entries a vector has or rows a matrix has;
std-rows(m) and std-columns(m) name the two dimensions, the second read off the
transpose because that is what a transpose is for; std-square(m) answers 0 or 1.

**Taking one apart.** std-entry(k, xs) is the k-th element counting from one,
recursion through the gate rather than an indexing operator — a matrix's
elements are its rows, so it serves both. std-row-of(k, m) and
std-column-of(k, m) name the two readings. std-as-row(v) and std-as-column(v)
give a vector the orientation it does not otherwise have: which side of a
product it sits on normally says which it is, and these are for when something
genuinely needs the matrix.

**Arithmetic.** std/measure's std-add already adds extents; std-minus(a, b),
std-negated(a) and std-scaled-by(k, a) complete it. std-dot(u, v),
std-image(m, v), std-composed(a, b) and std-product-of(a, b) are four names for
`[product]`, whose reading the shapes decide. std-outer(u, v) is the one product
of two vectors that keeps them many, and its rank is one. std-power-of(m, k)
applies a matrix to itself k times, `0` giving the identity. std-zeroed(m) is
the same shape, emptied.

**Structure.** std-transposed(m) reflects the arrangement, std-adjoint(m)
reflects the arrangement and each entry — two reflections about different
things. std-identity(n), std-determinant(m), std-rank(m), std-inverse(m) and
std-solved(a, b) are the five mediations named. std-trace(m) walks the diagonal
by taking minors, which is dropping a row and a column and doing it again.

**Predicates**, all answering 0 or 1 so a gate reads them unchanged:
std-singular, std-invertible, std-independent, std-symmetric, std-hermitian,
std-orthonormal, std-perpendicular, std-parallel, std-coplanar, std-consistent.

    (% (std-invertible m) (std-solved m b) (report-the-rank m))

**Systems.** std-solved(a, b) is the exact answer where there is one;
std-augmented(a, b) places the target as a column (the first one — `$` adds in
this plane rather than appending, so a column is placed by a shift and an outer
product rather than stuck on the end); std-consistent(a, b) is the Rouche-Capelli
test, the question `[solve]` cannot answer because a solvable system with a
dependent matrix has infinitely many answers rather than none; and
std-least-squares(a, b) solves the normal equations for an overdetermined system,
exactly — the rational minimiser rather than whatever an elimination converged
to.

    (std-least-squares '('(1 0) '(1 1) '(1 2)) '(1 3 4))    ; (7/6 3/2)

**Size and geometry.** std-norm(v) is the squared size and is always exact;
std-magnitude(v) is the size and refuses when its root is irrational, which is
most of the time — compare squares. std-distance and std-distance-squared are
the pair again. std-unit-vector(v) exists and mostly refuses, for the same
reason. std-projection(u, v) and std-rejection(u, v) split a vector along a
direction and are exact even where that direction's size is not, because the
division is by the squared norm. std-cosine-squared(u, v) is what survives of
the angle: `1` for parallel, `0` for perpendicular, comparable between pairs.
std-cross(u, v) and std-triple(u, v, w) are the facts about three dimensions.

**Transforms.** std-quarter-turn(), std-reflection(), std-scaling(x, y),
std-shear(k) and std-rotation(a, b) are exact matrices. Rotation by a named angle
is deliberately absent: the cosine of a rational angle is almost never rational,
and a matrix of approximations would be a lie about a plane that refuses floats.
A rotation given by a rational point on the circle is exact, and there is one for
every Pythagorean triple.

    |(std-orthonormal (std-rotation 3/5 4/5))|    ; 1

**The turn.** std-flat-of, std-turned-of and std-conjugate-of reach every entry.

**Measurement.** std-ones(n) and std-basis(n, k) build the two vectors a
program cannot write when it does not know the size until it runs.
std-mean-vector(m) averages a matrix's rows, std-centred-rows(m) subtracts that
mean from each, std-added-to-columns(m, v) is the broadcast the plane declines to
guess at, and std-weighted(ws, vs) is a weighted total of rows — a row vector
against a matrix, which is what that already was.

**Eigenvalues are absent**, and std-eigen-test(m, x) is why: the roots of a
characteristic polynomial are irrational in general, so the plane will not invent
them, but whether a *given* quantity is one is a determinant, and a determinant
here is exact.

### std/memory

Flashbacks, through the `?` operator — the only read of memory in the language,
and the only form that costs nothing. Every accepted answer becomes evidence in
the record; `(? topic)` returns the evidence that topic reaches, broadened one
hop through the record's co-occurrence graph, strongest first and newest breaking
a tie. Nothing fires, and the recalled text is never appended back, so recall
cannot feed on its own echo.

Recall is topical, not addressed: it answers what the run has learned about a
subject, never what a particular stage returned. Use an arrow for the previous
stage's exact value, a square for several values at once, and `?` for accumulated
knowledge. A recall is evaluated where it sits, so two identical recalls answer
differently once a stage between them has added evidence — memory accumulates
during the run. A topic the record holds nothing on answers with nothing, which
does not flow and adds no characters, so a program degrades to its memoryless
form rather than to a false memory.

std-recall(topic) is the bare flashback, named. std-informed(topic, work) hands
work the recalled evidence as input. std-grounded(topic, work) runs work on a
prompt that contains the evidence, prefaced by `std/canon`'s std-preface.
std-recalled(topic, remembered, forgotten) branches on whether there is any
memory of the topic at all — one call for the gate, via std-substantive.
std-continuity(topic, work) runs work twice, the second pass grounded in what the
first established: std/reflexion's retry paid for with memory instead of a
critic, one firing cheaper and correspondingly weaker. std-arc(topic, first,
second, third) runs three stages each reading the whole record on the topic — the
shape `(-> a b c)` cannot express, since there `c` never sees `a`.

Every cost note counts the recall as free and the working once, which holds when
the working interpolates its argument; a working that puts its argument in a
firing position fires it too, as everywhere else in the library.

    (std-arc the-retry-queue reproduce diagnose repair)

### std/amend

Changing your mind, through `*`, and holding a line while you do, through `@`.

The record is append-only and recall breaks only **ties** toward the newer line,
so an overturned finding keeps beating its own correction — it scores higher on
overlap. A long run that learns is a long run that accumulates contradictions
and cannot say which side it is on. `(* topic work)` ends that: the work runs,
and every line the topic reaches directly and that is older than the form is
buried, so a later flashback returns the correction.

std-corrected(topic, work) is the bare operator named, for handing
correct-this to a higher-order macro. std-corrected-if(judge, topic, work) is
the guard worth having: `*` is the one mistake a run cannot undo, so a gate
before it is cheap by comparison, and a correction that merely rephrases the old
belief buries evidence to replace it with the same thing. The work is bound
before the judge, so the answer judged is the answer kept.

std-holding(rule, work) applies a rule to every arrow in a scope.
std-holding-mechanically(work) is the version to reach for: an invariant checked
by a model costs a call per arrow AND asks the thing that produced the answer
whether the answer is sound, while the port costs nothing and cannot be argued
with by the step it judges. std-amended(topic, rule, work) is the pairing, and
where the two belong — a result worth REPLACING an earlier belief with is a
result whose derivation was checked. A refused invariant answers nothing and a
`nothing` buries nothing, so a broken chain leaves the old belief standing,
which is the correct failure.

Two warnings the module cannot remove. A supersession aimed at the wrong topic
buries the wrong evidence, and that is not recoverable inside the run — correct
on the same topic you were wrong about, and the same topic a later `?` will use.
And the topic is matched directly rather than broadened, so a near-miss can
survive and resurface.

    (std-amended the-route balanced (-> subject (step) (step-again)))

### std/meta

A program that writes a program, through the `><` operator: it fires a prompt,
parses the answer as Rebis, and the parsed program runs. `std/source` is the
reading half; this is the writing half.

One fact shapes the module. **Generating and running are one act.** `><` must
fire a model to have anything at all, so unlike `<>` it cannot appear as an
inert operand — under `$` it contributes nothing and does not fire, the rule
every executable form follows — and there is no form that hands back generated
source without executing it. A program meant to be read before it costs
anything is asked for with an ordinary prompt, which is text, and handed to a
host through `&`. These macros are for the other case, where running it is the
point.

That makes containment the first question rather than an afterthought, and it
is why most of the module is `{ }`: a generated program's prompts are evidence
like any others, and nobody wrote them.

std-drafted(writing) runs a written program inside a space, so only what the
whole thing answered becomes evidence; its working remains in the archive. std-tried-out(writing)
goes one further and keeps no accepted evidence — what the written program produced
is marked to the imaginary plane, readable by the next generation, and the
record is untouched. That is the turn of the ratchet, and note what does not
move while it turns: `<>` is the run's own program, so every attempt writes
from the same reviewed base rather than from an unreviewed descendant.
std-vetted(writing, accepted, rejected) hands the verdict to the host, because
what can be judged is what the program DID — it cannot be vetted before it runs
— and a model asked whether the program it just wrote is good will say yes.
std-rewritten(gate, writing) is the loop: write, run, judge, write again.

Each attempt's ANSWER is evidence in that loop, and cannot not be — a verdict
has to be passed on something, and an attempt that crosses `nothing` leaves the
gate with an unbound name. What is contained is each attempt's working. To
exclude rejected answers from accepted evidence, put the whole loop in a space.
Retained attempts remain searchable as imagined-output; this is not archive
deletion.

Two costs no macro here removes. What a generated program costs cannot be read
off the page, and only the expansion budget bounds it. And a model's answer
stops being only data: under `><` it is executed, so untrusted material routed
toward one has a say in what runs.

    (std-rewritten it-worked (a-program-for the-task))

std-drafted-or(writing, fallback) is std-drafted with a `%?` rescue: when the
written program answered nothing — it did not parse, or it ran and declined —
the fallback runs with those diagnostics as INPUT. Cost: one call to write, the
written program's own, and the fallback only on failure.

    (std-drafted-or (a-program-for the-task) (do-the-task-by-hand the-task))

`><` is an ordinary expression, so it may also sit in a mediator's bracket:
`[(>< writing)]`. See `std/escalate` for the harness-shaped conveniences
built on that composition — a panel judged by a mediator that may
write and run a program instead of only choosing one.

### std/imaginary

Imaginary spaces, through the `{ }` boundary — work that leaves no evidence. A
space is a group in every respect but one: everything inside it runs, is traced,
and costs what it costs, and only the boundary's own answer becomes evidence
when it closes. The boundary itself fires nothing, so every macro here costs
exactly what its parts cost.

The problem it addresses is a cost that is paid twice. A program that considers
six routes spends six model calls, and then goes on spending: all six answers
are in the record, so a later flashback on the subject returns the five dead
ends ranked against the one finding, competing for the same eight lines — and
often winning, because a rejected idea is argued at greater length than an
accepted one. A program that explores should not have to remember the
exploration.

std-imagined(work) is the bare boundary, named, for handing do-this-privately to
a higher-order macro. std-weighed(judge, left, right) and std-surveyed(judge, a,
b, c) consider two or three options and keep only the verdict — the arguments a
decision was made from are not the decision, and after it they are the noisiest
thing in the record. std-rehearsed(work, judge) does a thing in order to learn
from having done it, binding the attempt so the judge reads that attempt rather
than deriving a second one, and keeps the lesson instead of the attempt.
std-ablated(work, judge) is the same shape making a different claim: not how the
work went, but what the run would have concluded had something been missing.
std-considered-privately(question, yes, no) deliberates inside a space and branches
outside one, because reaching a verdict can take an argument and that argument
becomes evidence the moment it is spoken — while the branch actually taken is
the work the decision was for, and is meant to be remembered.
std-settled-privately(judge, work) is std/spread's best-of-three with the losers
forgotten; use the spread version when the drafts are worth recalling and this
one when only the result is.

Two limits worth stating. A dream inside a space is not kept — a mark to outlive
the run, made inside something that did not happen, is the leak the boundary
exists to prevent — so a macro carrying `!` still composes, silently keeping
nothing. And a space isolates the record, not the world: it does not undo a file
a host's tool agent wrote while it was open.

    (std-considered-privately (is-the-repair-safe) (repair-in-place) (rebuild-it))

### std/correspondence

Figures that hold one thing steady across the language's layers, and measure
where a layer fails to correspond. Every macro here turns on knowing which
sameness is meant: one spelling, one answer (`=`), one topic at two moments
(`?`), one project across runs (`!`), or one structure drawn two ways (`^`).

std-share(judge, first, second, third, subject) shows ONE answer to three
readers. The subject fires once and each reader once; a square cannot draw this,
because its branches are isolated and a subject written into three of them is
derived three times. Cost: four firings plus the mediation if the judge is a
prompt.

    (std-share agreed-risk assess-blast-radius assess-detection assess-rollback
      (diagnose the-incident))

std-memo(topic, work) recalls the topic and pays for the work only on a miss,
keeping what it computes. The cache, composed rather than built in: `?` reads,
`=` holds the reading so it can be judged and returned as one value, `%` spends
nothing on a hit, `!` puts a miss where the next run finds it. No operator here
knows what a cache is. Recall is topical, so a hit means the project has said
something substantive on the subject — never that this value was computed
before. Cost: one judge on a hit; one judge and the work on a miss.

    (std-memo the-retry-queue diagnose)

std-settled(topic, work, same) iterates until what the PROJECT knows about the
subject stops changing. It carries no state: each round's answer enters the
record, so the next recall answers differently, and the loop stops when it
stops. The fixed point is of the record, not of a value — which no arrow can
express, since an arrow carries one answer and this carries everything the run
has learned. Cost: one work and one comparator per round; both recalls free.

    (std-settled the-migration investigate std-agreed)

std-invariant(judge, work) runs the orientation law: a working, and its double
dual, mediated. `^` inverting twice is a fact about syntax the parser could
assert alone; that the two then DO the same thing is a fact about the host, and
worth a firing. Under a model it measures the law plus the model's variance —
read it against a sci-rerun of the same working. Cost: two firings.

std-through(wrap, step, stop, value) is open iteration: the caller stands
between rounds. `wrap` sees each round's result and its answer is what the next
round receives, so a policy can be inserted without writing another loop and
another termination argument — std-keep-if to curate, std-with-evidence to force
working, std-final-only to strip commentary. The step is bound before the wrap
sees it, so the wrap receives an answer rather than an expression. Cost: one
step, one wrap, one stop per round.

    (std-through std-with-evidence tighten short-enough rough-draft)

std-descend(topic, outer, inner) gives the inner stage both its predecessor's
answer and the record. An arrow gives only the first, a flashback only the
second; a long program with only arrows forgets its beginning, and one with only
recall cannot act on the step it just took. Cost: two firings.

std-corresponds(judge, topic, work) runs one working knowing only its subject,
then again knowing what the project recorded, and mediates the two. Agreement
means memory added nothing the working needed; disagreement says the project
knows something that changes the answer, which is when a long body of work has
earned its memory. This is holonomy applied to a layer rather than a loop.
Cost: two firings.

### std/rescue

The `%?` operator by name. An attempt runs; only when it answers nothing does
its repair run, reading the attempt's diagnostics as INPUT — or, when the
attempt declined without one, the attempt's own input. Caught failures are
handled: they move from the run's diagnostics to a Rescued event.

std-rescued(attempt, repair) is `%?` itself. std-quietly(attempt) answers the
attempt or nothing, handling its failure. std-failure-of(attempt) answers the
attempt or the failure text, through the identity. std-retry-once(attempt) runs
the attempt again, reading why it failed. std-first-answer(a, b, c) and the
variadic std-first-of(first, ,rest) are ladders: each rung runs only when every
rung above it answered nothing. std-carried(seed) is `(%? (.) seed)` — the value
this form was handed, or a seed — the state cell of a self-re-entering loop.
Cost: the attempt, plus each repair only when everything before it failed.

    (std-first-of (from-cache key) (from-index key) (from-source key))
    (= draft (std-carried write-the-first-draft) (refine draft))

### std/items

The `?#` operator: a model's list, read as a list of held text that answers its
own words and never fires. Each macro fires its answer once and then only the
caller's workers and judges.

std-items(answer) is the list; std-item-count(answer) counts it in the numeric
plane. std-each-item(worker, answer) applies the worker to every item — framing
the list with `+` makes each item a call — and gathers the results free through
`[(.)]`. std-map-items(merge, worker, answer) mediates them instead.
std-best-item(judge, answer) lets a judge choose among the items themselves,
costing exactly the judge. Cost: the answer, the worker once per item, and the
merge or judge when it is a prompt.

    (std-map-items merge-the-reviews review-module list-the-touched-modules)
    (std-best-item pick-the-safest-plan list-three-plans)

### std/capture

The backtick: `` `(…) `` fills its `,name` holes where it runs, so a lambda built
with one carries exactly what the page marks. Each macro runs what it captures
once and answers a lambda; applications cost their worker and the captured
value is free every time.

std-curried(worker, first) captures a two-argument worker's first argument.
std-kept(value) is a thunk answering a captured answer. std-briefed-worker(brief,
worker) frames every application with a brief read once. std-composed-captured(
first, second) builds `second ∘ first` once, at expansion, as a value.

    (= check (std-curried compare-against the-spec) (check draft))
    (= auditor (std-briefed-worker read-the-policy audit) (auditor change-one))

## Composition rules

Choose a square when independent readings should be preserved for one
mediator. Choose an arrow when a later stage must receive the previous answer.
Choose `%` when exactly one continuation should expand. `[]` is never a
conditional: all branches run before mediation. Choose a symbol mediator when
a record-based topical gate is sufficient; choose a prompt or program
mediator when semantic synthesis is required.

The standard library does not hide resource use. Repeated parameters are
intentional and are called out above and inline in the source. Before running
recursive macros, set expansion, model-call, and concurrency limits in the
host. A deterministic judge can remove a model call, but it cannot replace
tests, compilers, or other mechanical evidence.

### std/thought

Deliberation, where it is kept, and how much of it to buy. `<->`, `>-<` and `:`
are the operators; this is the vocabulary so a program says what it means rather
than which glyph it wants.

| Macro | Shape | Cost |
| --- | --- | --- |
| `(std-terse work)` | run without deliberating | what `work` costs |
| `(std-decided question)` | a 0/1 verdict, deliberation closed | two firings |
| `(std-sorted judge left right)` | a comparison, deliberation closed | two firings + mediation |
| `(std-reasoned work)` | run, and keep the reasoning | what `work` costs |
| `(std-accountable work)` | a decision that must be explainable later | what `work` costs |
| `(std-considered work gate)` | think on the work, not on the gate | two firings |
| `(std-panel judge a b c)` | three considered readings, one terse verdict | three firings + mediation |
| `(std-hard work)` | spend all the deliberation the model will | what `work` costs |
| `(std-deliberated work)` | think as hard as possible, and keep why | what `work` costs |

**Closed** belongs wherever the answer is a token rather than a judgement: a `%`
condition, a classifier, a comparator, a format normalisation. A reasoning model
shares one budget between deliberating and replying, and `std/canon`'s protocol
asks for exactly one character back — so `std-binary` and `std-agreed` now close
deliberation themselves, and every gate in the library inherits it.

**Kept** belongs wherever a person will later ask why: adopting a candidate,
rewriting the system's own code, refusing to start. A self-rewriting system that
cannot say why it changed something is one nobody can audit.

`std-considered` is the composition the pair exists for — `(<-> (-> work (>-<
gate)))` — where the thinking goes where the thinking is and stops where the
protocol begins.

**How much** is a different question from where, and `:` answers it: `low`,
`medium`, `high`, `max`. Reach for a rung rarely — an effort stated on every
form states nothing, and the reason to state one is to spend differently on the
node a run turns on than on the twenty that surround it. `std-deliberated` is
the pairing worth having by name: buying a page of deliberation and then
discarding it is the expensive way to learn nothing.

## Context application APIs

These additions bring the inventory to **47 modules and 400 macros**.
`scope` is an already-bound tree unless an exact observer explicitly accepts
a pure selection. A worker name is a macro symbol; a complete expression is
required wherever the entry says branch or continuation. The structural helpers
add zero model calls; costs below count callback invocations, which may be pure
or may make multiple calls. Errors propagate; they never select a fallback.
See [Context applications](STD_CONTEXT.md) for runtime limits and worked uses.

### std/amend: context APIs

`(std-corrected-from-context scope query topic worker)` — Correct accepted evidence under topic using worker over selected archive data. The archive itself remains unchanged.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **topic**: caller text or prompt composition; interpolated by the enclosing operation. **worker**: one-argument worker macro; receives the selected tree unless the strategy describes a later directive/result.

Cost: One invocation of worker.

### std/archive: context APIs

`(std-archive )` — Capture the incoming tree scope, or all retained entry roots when no tree is flowing.



Cost: Zero model calls. Snapshot work is bounded.

`(std-select scope query)` — Keep nodes in scope containing all lexical terms in query.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired.

Cost: Zero model calls.

`(std-context-children scope)` — Descend one occupied Fibonacci level in scope.

**scope**: already-bound context tree; bind a selection before passing it here.

Cost: Zero model calls.

`(std-context-parent scope)` — Widen scope one level within each entry; duplicate parents collapse.

**scope**: already-bound context tree; bind a selection before passing it here.

Cost: Zero model calls.

`(std-context-origin scope origin)` — Keep only the requested origin in scope.

**scope**: already-bound context tree; bind a selection before passing it here. **origin**: one of the documented archive origin labels.

Cost: Zero model calls.

`(std-context-span scope low high)` — Keep scope nodes with occupied token counts in the inclusive low/high range.

**scope**: already-bound context tree; bind a selection before passing it here. **low**: inclusive nonnegative integer lower bound. **high**: inclusive nonnegative integer upper bound.

Cost: Zero model calls.

`(std-context-charged scope low high)` — Keep scope nodes with total charge in the inclusive low/high range.

**scope**: already-bound context tree; bind a selection before passing it here. **low**: inclusive nonnegative integer lower bound. **high**: inclusive nonnegative integer upper bound.

Cost: Zero model calls.

`(std-context-take scope limit)` — Keep the first limit nodes in the current scope order.

**scope**: already-bound context tree; bind a selection before passing it here. **limit**: nonnegative integer text or a bound integer; applies to node count, not rendered bytes.

Cost: Zero model calls.

`(std-context-union scope left right)` — Union left and right within their explicitly supplied common scope. Keeps branch order and removes identical nodes.

**scope**: already-bound context tree; bind a selection before passing it here. **left**: already-bound context tree to combine within scope. **right**: already-bound context tree to combine within scope.

Cost: Zero model calls.

`(std-context-intersection scope other)` — Intersect scope with other; overlapping ancestor/descendant pairs keep the descendant.

**scope**: already-bound context tree; bind a selection before passing it here. **other**: already-bound context tree to combine within scope.

Cost: Zero model calls.

### std/assurance: context APIs

`(std-review-context scope query judge worker critic repairer)` — Run the review strategy against one immutable context selection.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **judge**: mediator expression; a symbol judges locally, an executable mediator may call models. **worker**: one-argument worker macro; receives the selected tree unless the strategy describes a later directive/result. **critic**: one-argument macro; receives the subject or previous result as specified by the strategy. **repairer**: one-argument macro; receives the subject or previous result as specified by the strategy.

Cost: The existing review strategy: two worker invocations, critic, repairer, and judge mediation.

### std/canon: context APIs

`(std-context-answer question scope)` — Answer question from scope, retaining explicit provenance and uncertainty in the response contract.

**question**: caller text or prompt composition; interpolated by the enclosing operation. **scope**: already-bound context tree; bind a selection before passing it here.

Cost: One model call; question and scope interpolate without firing.

### std/category: context APIs

`(std-context-join scope first second)` — An ordered union of two query branches. This joins selections; it does not serialize a mediator product into text.

**scope**: already-bound context tree; bind a selection before passing it here. **first**: pure lexical query text; all its terms must match within one node. **second**: pure lexical query text; all its terms must match within one node.

Cost: Zero model calls.

### std/committee: context APIs

`(std-context-panel scope query judge first second third)` — Give three panelists the same archived snapshot.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **judge**: mediator expression; a symbol judges locally, an executable mediator may call models. **first**: one-argument worker macro; receives the selected tree. **second**: one-argument worker macro; receives the selected tree. **third**: one-argument worker macro; receives the selected tree.

Cost: One invocation per panelist, plus judge mediation.

### std/context: context APIs

`(std-context-briefed scope query body)` — Frame body with bounded excerpts from the selected scope. Bindings retain the complete tree.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **body**: complete expression evaluated under the selected context framing.

Cost: Exactly the cost of body; framing adds zero calls.

### std/control: context APIs

`(std-if-context scope query present absent)` — Choose present or absent from exact selection cardinality, without asking a model.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **present**: complete lazy continuation for nonempty context. **absent**: complete lazy continuation for empty context.

Cost: Only the chosen continuation runs.

### std/correspondence: context APIs

`(std-shared-context scope query judge first second third)` — Compare three readings of the same snapshot instead of three fresh retrievals.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **judge**: mediator expression; a symbol judges locally, an executable mediator may call models. **first**: one-argument worker macro; receives the selected tree. **second**: one-argument worker macro; receives the selected tree. **third**: one-argument worker macro; receives the selected tree.

Cost: One invocation per reading, plus judge mediation.

### std/debate: context APIs

`(std-debate-context scope query judge advocate critic)` — Give advocate and critic the same selected record.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **judge**: mediator expression; a symbol judges locally, an executable mediator may call models. **advocate**: one-argument macro; receives the tree or the preceding computed value. **critic**: one-argument macro; receives the subject or previous result as specified by the strategy.

Cost: One advocate and one critic invocation, plus judge mediation.

### std/dialectic: context APIs

`(std-context-refined scope first second)` — Refine first by second in the same structural region.

**scope**: already-bound context tree; bind a selection before passing it here. **first**: pure lexical query text; all its terms must match within one node. **second**: pure lexical query text; all its terms must match within one node.

Cost: Zero model calls.

### std/divine-geometry: context APIs

`(std-context-section scope)` — Expose the occupied Fibonacci children of each node in scope. These are structural partitions, not semantic chunks.

**scope**: already-bound context tree; bind a selection before passing it here.

Cost: Zero model calls.

### std/escalate: context APIs

`(std-arbitrate-context scope query writing left right)` — Frame generative arbitration with archived context while retaining its ordinary generation limits.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **writing**: caller text or prompt composition; interpolated by the enclosing operation. **left**: complete independently evaluated branch expression. **right**: complete independently evaluated branch expression.

Cost: Costs left and right, generation, and whatever generated code executes.

### std/evolve: context APIs

`(std-evolve-context scope query judge improver)` — Use one selected snapshot as the initial value for an improvement round.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **judge**: mediator expression; a symbol judges locally, an executable mediator may call models. **improver**: one-argument macro; receives the tree or the preceding computed value.

Cost: One improver invocation, plus judge mediation.

### std/flow: context APIs

`(std-context-apply scope query worker)` — Pass a selected tree as an explicit worker argument, independent of nested arrow input.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **worker**: one-argument worker macro; receives the selected tree unless the strategy describes a later directive/result.

Cost: One invocation of worker.

### std/gate: context APIs

`(std-gate-context scope query worker missing)` — Call worker only for nonempty context; otherwise run missing. Errors do not trigger missing.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **worker**: one-argument worker macro; receives the selected tree unless the strategy describes a later directive/result. **missing**: complete lazy continuation for missing or rejected context.

Cost: One chosen continuation; no model gate.

### std/geometry: context APIs

`(std-context-radial scope query judge first second third)` — Use a selected tree as the common input of three complete branch expressions.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **judge**: mediator expression; a symbol judges locally, an executable mediator may call models. **first**: complete branch expression; receives the selected tree through INPUT. **second**: complete branch expression; receives the selected tree through INPUT. **third**: complete branch expression; receives the selected tree through INPUT.

Cost: Costs first, second, third and judge mediation.

### std/grimoire: context APIs

`(std-draft-context scope query wish)` — Draft a spell with bounded archived context in its prompt; does not cast it.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **wish**: caller text or prompt composition; interpolated by the enclosing operation.

Cost: One drafting call.

### std/group: context APIs

`(std-context-orbit scope query judge act)` — Compare a selected tree with one and two applications of act. Act can be a pure tree transformation.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **judge**: mediator expression; a symbol judges locally, an executable mediator may call models. **act**: one-argument macro; receives the tree or the preceding computed value.

Cost: Three invocations of act through structural substitution, plus judge mediation.

### std/harness: context APIs

`(std-context-attempt scope query judge first second third task)` — Frame all three attempt prompts with the same archived selection.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **judge**: mediator expression; a symbol judges locally, an executable mediator may call models. **first**: pure lead-in text interpolated into one attempt prompt. **second**: pure lead-in text interpolated into one attempt prompt. **third**: pure lead-in text interpolated into one attempt prompt. **task**: caller text or prompt composition; interpolated by the enclosing operation.

Cost: Three attempt calls, plus judge mediation.

### std/imaginary: context APIs

`(std-reconsidered scope query worker)` — Reconsider speculative history inside a fresh imaginary scope. Reading it alone adds no evidence.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **worker**: one-argument worker macro; receives the selected tree unless the strategy describes a later directive/result.

Cost: One invocation of worker; its final result crosses the space normally.

### std/investigate: context APIs

`(std-investigate scope query limit worker)` — Give worker two tree arguments: observations and user requirements. Empty trees remain explicit inputs.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **limit**: nonnegative integer text or a bound integer; applies to node count, not rendered bytes. **worker**: two-argument macro: findings tree, then user-requirements tree.

Cost: One invocation of worker; retrieval adds zero model calls.

`(std-compare-context scope first second limit worker)` — Give worker two independently selected subjects, without flattening either.

**scope**: already-bound context tree; bind a selection before passing it here. **first**: pure lexical query text; all its terms must match within one node. **second**: pure lexical query text; all its terms must match within one node. **limit**: nonnegative integer text or a bound integer; applies to node count, not rendered bytes. **worker**: two-argument macro: first subject tree, then second subject tree.

Cost: One invocation of worker.

`(std-investigate-failures scope query limit worker)` — Give worker three trees: failures, speculative attempts, and ordinary output.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **limit**: nonnegative integer text or a bound integer; applies to node count, not rendered bytes. **worker**: three-argument macro: failures, imagined attempts, ordinary output.

Cost: One invocation of worker.

### std/linear: context APIs

`(std-context-weighted scope weights)` — Contract weights with the selected-node charge vector in selection order. Requires equal vector lengths.

**scope**: bound tree, pure selection expression, or pure selection macro. **weights**: numeric vector aligned to the selected node order.

Cost: Zero model calls; exact quantity arithmetic.

### std/list: context APIs

`(std-context-charges scope)` — Expose per-node charge as an exact numeric list, without rendering text.

**scope**: bound tree, pure selection expression, or pure selection macro.

Cost: Zero model calls.

`(std-context-spans scope)` — Expose occupied token counts as an exact numeric list in selection order.

**scope**: bound tree, pure selection expression, or pure selection macro.

Cost: Zero model calls.

### std/loops: context APIs

`(std-context-loop scope query step stop)` — Seed a judged loop from one selected tree. Step and stop receive the current value.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **step**: one-argument macro producing the next value of the loop. **stop**: one-argument gate macro over the current value; 1 stops before the next step.

Cost: The existing loop cost; selection adds no calls.

### std/map: context APIs

`(std-map-context scope first second merge worker)` — Run the same worker over two explicitly selected tree arguments.

**scope**: already-bound context tree; bind a selection before passing it here. **first**: pure lexical query text; all its terms must match within one node. **second**: pure lexical query text; all its terms must match within one node. **merge**: mediator expression for ordered branch results. **worker**: one-argument worker macro; receives the selected tree unless the strategy describes a later directive/result.

Cost: Two worker invocations, plus merge mediation.

### std/measure: context APIs

`(std-context-count scope)` — Read exact selected-node cardinality, including zero for an empty tree.

**scope**: bound tree, pure selection expression, or pure selection macro.

Cost: Zero model calls.

`(std-context-tokens scope)` — Sum occupied lexical tokens, including whitespace, over selected nodes. Overlapping nodes count their shared tokens twice.

**scope**: bound tree, pure selection expression, or pure selection macro.

Cost: Zero model calls.

`(std-context-charge scope)` — Sum stored charge over selected nodes. Overlap is counted per node; charge is not truth.

**scope**: bound tree, pure selection expression, or pure selection macro.

Cost: Zero model calls.

### std/memory: context APIs

`(std-context-informed scope query worker)` — Read retained archive data separately from accepted-evidence recall. No automatic dream or acceptance.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **worker**: one-argument worker macro; receives the selected tree unless the strategy describes a later directive/result.

Cost: One invocation of worker.

### std/meta: context APIs

`(std-drafted-context scope query writing)` — Generate and run within an imaginary boundary with explicit archived context. This executes generated code under normal budgets.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **writing**: caller text or prompt composition; interpolated by the enclosing operation.

Cost: One generation call plus generated-program cost.

### std/mirror: context APIs

`(std-context-reflection scope query judge worker)` — Compare normal and syntax-inverted worker graphs over the same snapshot. The tree itself is not inverted.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **judge**: mediator expression; a symbol judges locally, an executable mediator may call models. **worker**: one-argument worker macro; receives the selected tree unless the strategy describes a later directive/result.

Cost: Two worker invocations, plus judge mediation.

### std/parallel: context APIs

`(std-context-paired scope first second merge left-worker right-worker)` — Give independent workers their own selected trees before the square starts.

**scope**: already-bound context tree; bind a selection before passing it here. **first**: pure lexical query text; all its terms must match within one node. **second**: pure lexical query text; all its terms must match within one node. **merge**: mediator expression for ordered branch results. **left-worker**: one-argument macro; receives the tree or the preceding computed value. **right-worker**: one-argument macro; receives the tree or the preceding computed value.

Cost: One call to each worker, plus merge mediation.

### std/provenance: context APIs

`(std-user-requirements scope query limit)` — Retrieve prior user turns matching query, within scope and limit.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **limit**: nonnegative integer text or a bound integer; applies to node count, not rendered bytes.

Cost: Zero model calls.

`(std-run-findings scope query limit)` — Retrieve generated run output matching query. Findings still require verification.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **limit**: nonnegative integer text or a bound integer; applies to node count, not rendered bytes.

Cost: Zero model calls.

`(std-prior-advice scope query limit)` — Retrieve prior assistant advice separately from observations.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **limit**: nonnegative integer text or a bound integer; applies to node count, not rendered bytes.

Cost: Zero model calls.

`(std-attempt-history scope query limit)` — Inspect archived speculative attempts without accepting them as evidence.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **limit**: nonnegative integer text or a bound integer; applies to node count, not rendered bytes.

Cost: Zero model calls.

`(std-failure-context scope query limit)` — Combine refusals and diagnostics, then cap the combined result.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **limit**: nonnegative integer text or a bound integer; applies to node count, not rendered bytes.

Cost: Zero model calls.

`(std-conversation-context scope query limit)` — Combine user turns then assistant turns with a single limit. This is branch order, not a chronological merge.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **limit**: nonnegative integer text or a bound integer; applies to node count, not rendered bytes.

Cost: Zero model calls.

### std/reflexion: context APIs

`(std-reflexion-context scope query worker critic)` — Bind draft before criticism and deliver the critique to the second worker attempt.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **worker**: one-argument worker macro; receives the selected tree unless the strategy describes a later directive/result. **critic**: one-argument macro; receives the subject or previous result as specified by the strategy.

Cost: Two worker invocations and one critic invocation.

### std/retrieve: context APIs

`(std-retrieve scope query limit)` — Select query matches from bound scope and retain at most limit nodes.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **limit**: nonnegative integer text or a bound integer; applies to node count, not rendered bytes.

Cost: Zero model calls.

`(std-retrieve-window scope query limit)` — Search one level below scope, then recover matching parents. A term split between children does not match; use std-retrieve for the wider scale.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **limit**: nonnegative integer text or a bound integer; applies to node count, not rendered bytes.

Cost: Zero model calls.

`(std-retrieve-either scope query alternative limit)` — Use alternative only if query returns an empty selection. An error propagates; it is not an empty result.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **alternative**: pure lexical query text; all its terms must match within one node. **limit**: nonnegative integer text or a bound integer; applies to node count, not rendered bytes.

Cost: Zero model calls; the fallback query is lazy.

`(std-retrieve-both scope first second limit)` — Require both first and second query matches within the same scope node.

**scope**: already-bound context tree; bind a selection before passing it here. **first**: pure lexical query text; all its terms must match within one node. **second**: pure lexical query text; all its terms must match within one node. **limit**: nonnegative integer text or a bound integer; applies to node count, not rendered bytes.

Cost: Zero model calls.

`(std-retrieve-any scope first second limit)` — Union first and second matches, then apply one global limit after deduplication.

**scope**: already-bound context tree; bind a selection before passing it here. **first**: pure lexical query text; all its terms must match within one node. **second**: pure lexical query text; all its terms must match within one node. **limit**: nonnegative integer text or a bound integer; applies to node count, not rendered bytes.

Cost: Zero model calls.

### std/sample: context APIs

`(std-context-mean-charge scope)` — Mean total charge per selected node. Empty scope is an explicit division-by-zero diagnostic.

**scope**: bound tree, pure selection expression, or pure selection macro.

Cost: Zero model calls.

### std/seam: context APIs

`(std-context-from-input scope query)` — Inspect retained host input matching query; no new input is requested.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired.

Cost: Zero model calls and no host reads.

### std/search: context APIs

`(std-search-context scope first second limit)` — Use lazy exact archive retrieval before more expensive search strategies.

**scope**: already-bound context tree; bind a selection before passing it here. **first**: pure lexical query text; all its terms must match within one node. **second**: pure lexical query text; all its terms must match within one node. **limit**: nonnegative integer text or a bound integer; applies to node count, not rendered bytes.

Cost: Zero model calls.

### std/shape: context APIs

`(std-context-report scope query worker)` — Run worker on archived context, then apply the existing evidence-report contract.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **worker**: one-argument worker macro; receives the selected tree unless the strategy describes a later directive/result.

Cost: One worker invocation and one formatting call.

### std/sieve: context APIs

`(std-sieve-context scope query first second worker missing)` — Require nonempty context and two exact 0/1 checks, short-circuiting missing cases.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **first**: one-argument gate macro over the tree; must return exactly 0 or 1. **second**: one-argument gate macro over the tree; must return exactly 0 or 1. **worker**: one-argument worker macro; receives the selected tree unless the strategy describes a later directive/result. **missing**: complete lazy continuation for missing or rejected context.

Cost: At most two judge invocations and worker once; missing runs only on rejection.

### std/source: context APIs

`(std-source-context scope query limit)` — Inspect retained program source without executing it.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **limit**: nonnegative integer text or a bound integer; applies to node count, not rendered bytes.

Cost: Zero model calls.

### std/spiral: context APIs

`(std-restart-context scope query frame distil worker gate seed grown)` — Start a restart schedule with the selected tree as the initial crossing.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **frame**: one-argument macro producing directive text from the rung allowance; interpolated. **distil**: one-argument macro evaluating a rejected attempt into the next crossing. **worker**: one-argument worker macro; receives the selected tree unless the strategy describes a later directive/result. **gate**: one-argument gate macro over an evaluated attempt; returns exactly 0 or 1. **seed**: pure text for the first or second rung allowance; recurrence concatenates it. **grown**: pure text for the first or second rung allowance; recurrence concatenates it.

Cost: The restart strategy cost; selection adds zero calls.

### std/spread: context APIs

`(std-best-context scope query judge worker)` — Run three independent attempts over one immutable selection.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **judge**: mediator expression; a symbol judges locally, an executable mediator may call models. **worker**: one-argument worker macro; receives the selected tree unless the strategy describes a later directive/result.

Cost: Three worker invocations, plus judge mediation.

### std/thought: context APIs

`(std-considered-context scope query worker gate)` — Run a reasoned worker on archived context, then the caller-supplied closing gate.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **worker**: one-argument worker macro; receives the selected tree unless the strategy describes a later directive/result. **gate**: complete closing-gate expression.

Cost: Worker cost plus gate cost.

### std/tournament: context APIs

`(std-context-tournament scope query judge worker)` — Compare four attempts over a single snapshot using the existing bracket.

**scope**: already-bound context tree; bind a selection before passing it here. **query**: pure lexical query text; interpolated, never fired. **judge**: mediator expression; a symbol judges locally, an executable mediator may call models. **worker**: one-argument worker macro; receives the selected tree unless the strategy describes a later directive/result.

Cost: Four worker invocations and three judge mediations.
