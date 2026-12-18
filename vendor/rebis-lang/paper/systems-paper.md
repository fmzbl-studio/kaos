# Rebis: Semantics, Expansion, and Large Agent Systems

## Abstract

Rebis is a small S-expression language for specifying systems whose primitive
effect is a language-model call. Its purpose is not to make a single call more
intelligent. It makes the organization around calls explicit: sequential value
flow, independent branches, mediation, lazy control, lexical model and thought
modalities, exact arithmetic, memory boundaries, external input, invariants,
structural abstraction, and generated programs. A Rebis program is therefore
both executable syntax and a static description of part of its own cost and
authority structure.

This paper defines the language model, explains expansion and evaluation, and
then examines how the same small calculus scales to long-lived and
self-modifying systems, and to systems that outgrow a single program
altogether. It separates three layers that are often conflated: the
dependency-free language, the host that supplies model and environmental
effects, and application architectures built from both. Large systems are not
obtained by hiding more behavior inside an agent. They are obtained by
composing visible subgraphs, modules, records, ports, gates, checkpoints, and
generated subprograms under explicit resource and authority limits. Beyond one
program the same separation continues to hold, and the paper states which
guarantees survive the boundary and which become protocol concerns outside the
language.

The paper makes no empirical claim that graph structure alone improves model
quality. It states software guarantees, derives call costs where they are
statically visible, identifies sources of nondeterminism, and proposes an
evaluation method for comparing architectures. The appendices include the
current normative specification, host contract, standard-library architecture,
API inventory, and practical authoring rules directly from the checked-in
language documentation.

## 1. Scope and claim boundary

Rebis addresses orchestration, not model capability. If a provider cannot solve
a task from the information supplied, the language does not manufacture the
missing capability. It can arrange independent attempts, route evidence,
request verification, preserve or correct memory, and stop execution when a
condition fails. These operations can improve an experimental system only when
they add useful information or reduce a known failure mode. They also consume
time, tokens, tools, and provider calls.

The following are language or implementation properties and are testable
without assuming model intelligence:

- quoted prompts are the only primitive provider effects;
- arrows route returned values in a defined order;
- mediator squares evaluate branches before their mediator;
- percent gates evaluate only the selected continuation;
- macro expansion is structural and bounded;
- the numeric plane is exact and provider-silent, over one quantity and over
  many;
- record recall, supersession, imaginary spaces, and dreams have distinct
  retention boundaries;
- model routes, thought modalities, and deliberation effort are lexical;
- generated source must parse before it executes;
- runtime budgets produce diagnostics rather than silent success;
- a conforming host receives stable scope identities and ordered events.

The following are host properties, not properties of the pure language:
parallel execution, filesystem or browser access, model availability,
checkpoint persistence, process survival, retries, user interfaces, and
permission decisions. Kaos implements these facilities, but another host may
provide different ones while preserving Rebis semantics.

Claims such as “a panel is more accurate,” “self-rewriting improves returns,”
or “a verifier prevents bad output” require empirical evaluation. A verifier is
itself a fallible computation unless it is a deterministic host predicate. The
language makes the verifier and its position visible; it does not prove that
the verifier is correct.

[[FIGURE:05_agent_architecture.svg|Large-system decomposition: language semantics remain inside the runtime boundary; persistence, authority, tools, models, and recovery belong to explicit host interfaces.]]

## 2. Computational model

The primitive value is text. A prompt expression sends its exact source text,
plus defined transport data from its context, to the host oracle. The oracle
returns text, refusal, or failure. Accepted text can become the program value
and evidence in the run record. Structural expressions transform evaluation
order and transport without secretly creating provider calls.

The central distinction is between syntax and computed text. A macro parameter
contains syntax and substitution can duplicate executable work. A binding made
with `=` contains one computed value and can be reused without recomputation.
`$` constructs one prompt from inert textual operands. An arrow transports an
answer already computed by its left side. Confusing these levels is the most
common source of accidental calls and incorrect programs.

The runtime maintains lexical definitions, an evidence record, an optional
imaginary store, current model, thought and effort modalities, execution scope,
source, and resource counters. Evaluation emits events for starts, finishes, routing,
diagnostics, recall, supersession, invariant checks, and other observable
transitions. A host may stream these events while the final result does not yet
exist.

[[FIGURE:06_mandala_editor.svg|A Rebis program as a navigable semantic mandala: the same graph is source, executable structure, observable trace, and material for controlled revision.]]

### 2.1 Static and dynamic cost

For a program without generated execution, recursion, or data-dependent gates,
the number of provider calls can be read from executed prompt positions plus
model-backed mediators and invariant checks. Arrows, groups, imports, syntax
inversion, bindings, framing, recall, and numeric evaluation add no primitive
call by themselves. Squares add the costs of all branches and the mediator.
Gates add the condition and exactly one continuation.

Dynamic forms limit static accounting. A macro may duplicate an argument. A
loop may repeat according to a model decision. `><` generates a program whose
cost is not present in the generator’s source. `<>` can re-enter the entire
program. For these cases, resource limits are part of semantics rather than
operational decoration: model-call, macro-expansion, module, syntax-depth,
concurrency, and host timeout limits bound the evaluation.

Call *count* is not call *price*. `<->` and `>-<` place a call's reasoning
without changing what is computed, but `(: level A)` states how much
deliberation to buy for every call in `A`, and on a reasoning model that is a
multiplier on tokens spent rather than on calls made. Static accounting
therefore reads two numbers from a source: how many calls execute, and at what
effort each was written. The second is lexical and equally readable, which is
the argument for stating it in the program rather than in a launch flag — a run
whose effort lives outside the source cannot be costed from the source, and
cannot spend differently on the one node that decides something than on the
twenty that do not.

### 2.2 Quantity, and quantity that is many

Values in the numeric plane are exact rationals extended by a quarter turn, and
a value there may be one quantity or many. A quoted list is an extent: `'(1 2 3)`
is a vector and `'('(1 2) '(3 4))` is a matrix, distinguished from a group by the
quote exactly as a list is in the syntax plane. Every operator extends the one
way that preserves its laws — assembly adds entrywise, inversion negates
entrywise, framing shifts every quantity written in scope, and a fold given one
extent converges what that extent holds. The product contracts: a lone quantity
scales, two vectors give an inner product, a matrix and a vector give an image,
two matrices compose. The reciprocal remains the inverse under that product and
is therefore the matrix inverse. Five mediations name what arrangement has and
arithmetic does not: transpose, determinant, rank, solve, identity.

Three consequences bear on system design rather than on notation.

First, the results are exact. A determinant is zero or it is not; a rank is a
fact rather than a threshold applied to a singular value; a solved system is the
answer rather than a residual. Systems that gate on numeric conditions therefore
gate on decidable ones, and the tolerance that a floating-point implementation
would have required — chosen by nobody, documented nowhere — does not exist.

Second, the cost is zero. Weighting a set of readings, fitting a line through
points that are not on one, and testing whether a system of constraints has any
solution are provider-silent, so a controller can decide on numbers that no model
restated. This extends the argument of section 2.1 from counting to linear
algebra: the class of decisions a program can make without a call is larger than
arithmetic.

Third, the limits are stated rather than hidden. Elimination multiplies
numerators, and the implementation's integers are finite, so a large or badly
scaled system produces an overflow diagnostic rather than a wrong answer carried
forward. Sizes and eigenvalues are irrational in general and are refused rather
than approximated; the squared norm, which is always exact, is available in their
place, and whether a given quantity is an eigenvalue is a determinant and is
therefore decidable. Host text cannot become an extent, for the same reason it
cannot become syntax: a host value arrives as one quantity per port and the
vector is written in the program, which keeps the set of structures a run can
produce bounded by what was written.

## 3. Composition as dependency declaration

An arrow should exist when a later stage requires an earlier value. A square
should exist when branches may begin from the same incoming context. A gate
should exist when only one continuation is valid. These forms encode different
dependency graphs and are not interchangeable stylistic choices.

Consider an implementation task. Inspection must precede repair because the
repair depends on observed code and reproduced behavior. Validation must follow
repair because it evaluates the changed state. This is a pipeline. Independent
static analysis and runtime reproduction can instead be branches, provided
their mediator receives the original objective and both reports. A square that
runs three paraphrases of the same method increases cost without establishing
independence.

Mediation is executable. A prompt mediator is another model call. A
deterministic mediator can be a host-owned judge or a numeric fold. The branch
results are labeled in source order, so a mediator can reason about provenance
without relying on completion timing. Parallel hosts may overlap eligible
branches, but rejoin their public events and values deterministically.

A mediator's program need not be fixed in advance. `><` (§4) is an ordinary
expression, so a square's bracket may hold it: `([(>< M)] A B)` fires `M` with
the branch results as its input, parses the answer as Rebis, and runs what it
parsed as the square's continuation — a mediator that writes and runs a
program instead of only choosing one. This does not weaken the cost
accounting a fixed judge gives: a generative mediator fires once at minimum,
exactly as any other mediator does, and the composition lets that one firing
be spent unevenly — a program that merely restates an agreed result when the
branches concur, and a whole verification or repair stage only on the
branches whose disagreement warrants one, where a fixed judge pays the same
wording whichever case holds.

## 4. Abstraction and expansion

Rebis has one structural abstraction mechanism: macros. A definition binds
parameters to unevaluated syntax, and a call performs hygienic substitution.
Quoted templates with unquote can construct new syntax while retaining the
same grammar. Modules contain definitions, type declarations and imports, not arbitrary
startup effects. This makes library expansion inspectable and keeps the core language
small.

Expansion is not merely textual convenience. A macro can accept another macro,
construct a pipeline, wrap a subtree in an invariant, or create a family of
parallel branches. The standard library uses this mechanism for assurance,
search, tournaments, loops, memory, correspondence, geometry, and meta-level
patterns. After expansion, the result is ordinary Rebis; the host does not need
a separate execution engine for each pattern.

Two meta forms extend expansion to runtime. `<>` denotes canonical current
source. In an inert context it contributes syntax text; in executable position
it re-enters the program. `><` constructs a prompt, calls a model, parses the
answer as Rebis, and evaluates the resulting syntax in the live definition
scope. This permits generation of a specialist subgraph based on runtime
information. It also changes the authority boundary: model output becomes code.
Therefore parsing is necessary but insufficient. A serious host also applies
resource, model-route, tool, permission, and environmental-effect policies.

`><` fires against a runtime-supplied authoring context: what the language is,
which forms exist, what a generated program should look like. That context has
a full form, sufficient for any generation `><` supports, and a scoped one,
`:minimal`, named as the firing's first operand and consumed before the
remaining operands are interpolated: `(>< :minimal "…")`. The scoped form names
only the core executable forms and nothing about generated subsystems,
self-healing, or self-rewrite, for firings whose own request is that small —
a short arrow, a single mediator. This is a cost and a steering control at
once: unused vocabulary is unused reading, and a model handed vocabulary for a
larger class of generation than the one asked for can act on it unprompted.

The preset is a fixed point in a more general space: a quoted list of prompts,
each naming one form, assembles a context from exactly those forms' own
explanations, in a table where every entry stands alone rather than
presupposing another. `(>< '("->" "%") "…")` gets a context that knows what an
arrow and a gate are and nothing else; a name absent from the list is a form
the firing was not told about, and a name the table does not recognise is
skipped rather than treated as an error. `:minimal` is one fixed selection
from this same table, kept as a name because it is reached for often enough
to be worth not writing out.

### Structural contracts and the pure categorical core

`_` declares type aliases and macro contracts using ASCII symbolic operators.
`(? A)` is a parametric variable; `(.. (* Tag A) ...)` is a tagged sum; `0` and
`1` are the empty and unit types. Undeclared macros are inferred in recursive
dependency groups. `=` carries the inferred type of its bound value.

`(__ T term)` checks a closed pure term; `(__ T left right certificate)` checks
an equation. Products, sums and functions have explicit introduction and
elimination forms, with bounded normalization and proof checking. These
bicartesian closed equations do not apply to arbitrary effectful squares,
predicate gates, model calls or active invariants. Named model-output contracts
express assumed meaning, not proof of semantic correctness.

For offline acceptance, use `kaos rebis check FILE`: it resolves imports and
rejects missing, malformed, cyclic or excessive module graphs before checking
types. Advisory budget and guard checks remain source-local. `rebis check`
only parses; `rebis typecheck` prints inferred contracts with best-effort
imports. Loki's `loki check` also verifies host compatibility and is shared by
repairs and diagnostics. See [CATEGORY](../docs/CATEGORY.md) and
[the category paper](category-paper.md) for equations, limits and examples.

## 5. Memory and temporal systems

Large systems require more than a growing transcript. Rebis separates several
memory regimes. The record contains accepted evidence from the current run.
`?` performs topical recall without another model call. `*` supersedes older
evidence on a subject while preserving tombstones and trace identity. `!`
marks an accepted answer for host-level dream persistence. An imaginary space
executes normally but exposes only its final answer to the surrounding record;
its internal dead ends remain traceable without contaminating ordinary recall.

These distinctions support iterative systems. An optimizer can explore
candidates in an imaginary space, preserve a compact account of rejected
regions in the imaginary store, and expose only the selected candidate and
measurement. A research process can correct a stale claim rather than append a
contradiction. A recurring process can seed a new run with previous accepted
findings while keeping the new run’s record independently auditable.

Memory is not truth. Recall is a deterministic retrieval operation over stored
text. Durable dreams preserve what a previous run accepted, including mistakes.
Systems that evolve over time require provenance, correction rules, held-out
checks, and explicit policies for when old evidence expires.

### 5.1 Structural context selection

`?< selector <refinement> ... >` operates on a separate, retained context
archive. Its entries include program source, inputs, generated output and
host-supplied chat history. The archive preserves lossless lexical tokens,
UTF-8 byte positions, origin and nonnegative charge in Fibonacci-sized trees.
A string selector requires all of its case-insensitive lexical tokens within
the current node. It retains that node; it does not implicitly descend to the
smallest match. Thus `?< "asd" <"fgh">>` initially keeps entry roots containing
both tokens. Explicit `(children)` descends; `(parent)` recovers surrounding
context within the same entry.

Nested branches refine their incoming selection. Sibling branches form an
ordered union with identical nodes removed. Origin, token-span and charge
filters, `(take n)`, and intersections with bound selections compose with
navigation. Each result is a tree value, including the empty selection.
Bindings, arrows and identity preserve it; `$` renders excerpts at the model
boundary. Rendering is capped at 1,597 UTF-8 bytes overall and 55 tokens per
node without truncating the retained selection.

These operations make no model calls. They still consume bounded local work:
the default budget is 8,388,608 traversal/matching/query-byte units per outer
operation, shared by its nested selectors, with at most 65,536 selected nodes.
Exhaustion is a diagnostic, never a partial successful result. Hosts configure
`RuntimeLimits::with_context_visits`; Kaos exposes
`KAOS_REBIS_MAX_CONTEXT_VISITS`, with zero disabling selection.

Charge is a ranking/filtering weight, not confidence or truth. Reading an
imagined or superseded entry does not promote it to accepted evidence. `?`
continues to query that evidence store; `?~` remains a compatibility excerpt
search. Fibonacci capacities provide hierarchical regions; no retrieval-quality
or speed advantage over other partitions is claimed without measurement.

[[FIGURE:58_structural_context.svg|A retained entry becomes a charged token tree. Explicit navigation changes the selected region; bindings and arrows preserve it until a model prompt requests bounded text. Capacities are illustrative, not occupied token counts.]]

## 6. Large-system architectures

### 6.1 Hierarchical decomposition

A large program should be decomposed by stable interfaces rather than by the
number of agents desired. Modules define reusable graph constructors. Ports
define external value boundaries. Mediators define convergence contracts.
Records define what a run can recall. Host scopes define isolation and resource
ownership. A parent agent may open a nested Rebis run, but the child remains a
named program with its own source, trace, checkpoint, and result.

Hierarchies remain understandable when each layer returns a narrow value. A
market-data subsystem should return validated observations, not its entire tool
transcript. A strategy generator should return candidate source and declared
assumptions. A backtester should return measurements with fees, sampling period,
and data provenance. A risk mediator should receive those values plus the
mandate it enforces. The system is then a composition of contracts rather than
a conversation among vaguely defined personas.

### 6.2 Continuous research and optimization

A never-ending research system is not one unbounded interpreter call. It is a
sequence of resumable, bounded cycles. Each cycle reads durable state, obtains
new observations, generates candidates, evaluates them, updates knowledge, and
commits a checkpoint. Failure between checkpoints loses at most the current
unfinished unit. Transient provider errors may be retried by the host without
altering completed prompt answers.

For optimization, the objective must be explicit and resistant to selection
bias. Training, validation, and held-out data must have different roles. Fees,
slippage, latency, missing data, and multiple-comparison effects belong in the
measurement boundary, not in a final prose reminder. Candidate generation may
be open-ended; adoption must remain gated by deterministic tests or carefully
evaluated judgments. The language can express this organization but cannot
make a weak experimental design sound.

### 6.3 Multi-model systems

Lexical model routes let one graph allocate different subtrees to different
providers or models. This can reduce cost or create methodological diversity,
but model names are host resources and may be unavailable. A route adds no call
and changes no value. An inner route overrides its parent for one subtree and
then restores the parent.

Dynamic routes chosen by a run require an allow policy because they can select
an expensive or externally hosted model. Reproducibility also requires recording
the effective selector, provider configuration, sampling controls, and model
version where available. Identical source does not imply identical stochastic
answers.

Effort is the second lexical allocation and is independent of the first. A route
says which model answers; `(: level …)` says how hard whichever model it is
should think. The two nest without interacting, as do effort and thought
placement: `(: max (<-> A))` states a quantity of deliberation and a destination
for it. Unlike a dynamic route, a run-chosen rung needs no allow policy — the
rungs are the language's and select no backend — and a rung that resolves to
nothing is declined while its body still executes at the enclosing effort, since
that is what the subtree would have received had the form been absent.

### 6.4 Supervised and inter-agent systems

`&` is the explicit input seam. A program may await a person, another process,
or another agent. Suspension is distinct from failure. This supports approval
boundaries, correspondence between running agents, and services whose next
value arrives after the current process starts.

Ports should carry values, not implicit authority. Receiving text that says
“deploy” does not by itself grant deployment permission. The host owns tool and
environmental authority. This separation permits the same program to run in a
read-only research environment and a more capable controlled environment
without changing language semantics.

### 6.5 Systems that produce subsystems

A Rebis system can produce another subsystem in three ways. A macro expands a
known structural pattern. A parent can open a nested run from explicit source.
A meta expression can ask a model to generate source whose structure was not
known in advance. These mechanisms have different trust levels.

A subsystem factory needs an interface specification: input ports, returned
value, permitted model routes, tool authority, resource budget, persistence,
validation, and retirement. Generated children should be parsed, statically
inspected, and dry-run before receiving environmental authority. Their output
is data until an adoption gate accepts it.

Factories permit specialization. A research controller may create one collector
per source, a schema reconciler, and a claim verifier. A software controller may
generate a migration analyzer, a package-specific test subsystem, and a repair
subsystem after reproduction. The parent retains authority policy.

Recursive production requires a generation-depth bound. Each child needs stable
lineage, attributable events, and provenance recording its parent, generation
prompt, generated source, validation, effective models, and adopted version.

[[FIGURE:07_subsystem_mandala.svg|Recursive subsystem production. Every generated child remains inside an authority ring and carries a contract, generation depth, trace, and lineage back to an accepted parent.]]

### 6.6 Self-healing systems

Self-healing is restoration of a declared invariant after a detected fault. It
is not indefinite retry or silent mutation. A healing loop performs detection,
classification, containment, diagnosis, repair proposal, validation, adoption,
and observation. Failed validation returns to diagnosis or escalates.

Failures require different actions. A transient timeout may use Fibonacci
backoff. A dead process may restart from a prompt checkpoint. Invalid credentials
require authority. Syntax errors require source correction. Failed deterministic
tests require diagnosis. Violated risk invariants require containment. Treating
all failures as server issues creates loops that never address their cause.

A healer operates on a recoverable unit, preserves the last accepted state,
isolates its repair, runs regression gates, and commits atomically. If it changes
itself, an outer supervisor or immutable bootstrap validates adoption. A service
loop may be unbounded, but one unchanged fault episode needs bounded attempts
before longer backoff, alternate method, rollback, quarantine, or escalation.

[[FIGURE:08_healing_cycle.svg|The healing mandala is a state machine, not an infinite retry loop. Validation closes the cycle; bounded recurrence leaves through rollback, quarantine, or escalation.]]

## 7. Becoming and self-modification

Self-modification combines generation, evaluation, selection, and persistence.
Each part requires a separate contract. Generation proposes syntax. Parsing
establishes grammatical validity. Static checks establish route and resource
policy. Evaluation runs in an isolated or reversible environment. Selection
compares a declared measurement. Persistence commits an accepted version and
its evidence. Rollback preserves the previous accepted state.

A robust self-modifying cycle has at least these properties:

1. a measurable objective and explicit non-goals;
2. data unavailable to the generator for final evaluation;
3. bounded candidate and call budgets per cycle;
4. checkpoints before mutation;
5. isolation for generated tools or code;
6. an invariant or deterministic adoption gate;
7. correction of superseded beliefs;
8. a stop, await, or escalation condition;
9. provenance for source, model, data, fees, and measurements;
10. recovery that resumes the first unfinished unit rather than repeating all
    accepted work.

Without these properties, “becoming” is simply repeated stochastic rewriting.
It can consume resources indefinitely and select noise. Rebis makes the cycle
expressible; the host and experimental design determine whether it is safe and
informative.

### 7.1 Self-rewriting as a transaction

The system freezes accepted source and checkpoint, generates a candidate in an
isolated scope, parses and formats it, expands it under a bounded budget, and
inspects routes and effects. Regression and held-out tests evaluate the
candidate. Only an adoption gate replaces accepted source. Failure leaves the
previous version runnable.

Source growth is not improvement. More calls, branches, and modules are costs.
Adoption should compare success, false acceptance, latency, provider cost, and
recovery at matched budgets. A candidate that improves one metric by violating
a mandate is rejected.

[[FIGURE:09_rewrite_transaction.svg|Transactional self-rewrite. Candidate production is separated from acceptance by parsing, policy inspection, isolated execution, and held-out evaluation.]]

### 7.2 Evolution across generations

An evolutionary system retains candidate graphs, measurements, and lineage.
Mutation can change prompts, topology, library composition, model routes, or
subsystem boundaries. Selection uses data separated from mutation. Durable
knowledge records successes and informative failures to avoid repeated invalid
regions. Rebis supplies manipulable syntax and control; the host supplies
isolation and storage; the application supplies fitness. None alone proves
useful evolution.

### 7.3 Irreducible trust base

A self-rewriting system cannot eliminate trust; it can only move it. Parsing,
resource enforcement, checkpoint integrity, authority policy, and adoption must
remain outside the source they validate or be supervised by another layer.
Practical systems use a small, slowly changing kernel beneath faster evolution.

## 8. Architectures that outgrow one program

Every architecture in sections 6 and 7 is one program: one source, one record,
one trace, one checkpoint, one authority policy. Systems that begin that way do
not always stay that way. This section describes the next scale — what bounds a
single program, what a system becomes when it exceeds those bounds, and which of
the language's guarantees survive the transition. The claim boundary in section 1
applies unchanged and with more force: a larger architecture multiplies the cost
of a weak experimental design rather than compensating for it.

### 8.1 What bounds a single program

The limits are not syntactic. A Rebis program has no maximum size, and a system
that has become unmanageable is rarely one that has merely become long. Three
different bounds are commonly mistaken for one another.

**The record bounds subject coherence.** Recall is topical retrieval over one
store. While a program covers one subject, a flashback returns evidence about the
question. As it covers several, retrieval begins returning matter from a
neighbouring subject, and the evidence a prompt receives is no longer about what
it asked. The bound is on how many distinct subjects share a record, not on how
many lines share a file.

**The checkpoint bounds the failure domain.** One program is one resume prefix.
Recovery replays completed answers and retries the first unfinished unit, so what
matters is the size of a unit rather than the length of the run. A long program
made of short units recovers well; a short program whose units are themselves
long recovers badly, and no decomposition inside a unit changes that.

**Self-reference bounds the source.** `<>` places the program's own text in a
prompt and `><` returns text that becomes program. Both make the source a value
the system pays to carry. A program large enough that its source no longer sits
comfortably beside a generation prompt cannot rewrite itself — ordinarily the
capability the growth was undertaken for. This bound is specific to
self-modifying systems and is the one most often discovered late.

Each has a different remedy: separate records, smaller units, or separate
programs. Splitting a program because its trace has grown long, when the real
bound was subject coherence, produces more programs with the same problem.

### 8.2 Federations of programs

Past those bounds a system is several programs rather than several agents. Each
retains its own source, record, trace, checkpoint, and authority policy, and the
seam between them is `&`.

That seam already carries the property a federation needs: **a port carries a
value, not authority**. A value arriving from a peer program is data on arrival
exactly as a value arriving from a person is. A program that receives the word
`deploy` from a peer holds no more permission than one that receives it from a
user; permission remains a host capability granted to a program rather than a
message passed between programs. Preserving this is what keeps a federation from
becoming a system in which authority propagates by assertion.

```rebis
(= peer (&)
  (% (>-< ($ "Answer exactly 1 if this value is a complete measurement report
              carrying its own data provenance, or 0 otherwise: " peer))
     (-> peer
         "Reconcile this peer measurement against the local record. Return one
          validated conclusion, or nothing.")
     nothing))
```

The port suspends until a peer supplies a value. One terse call classifies it;
only the accepted branch reconciles it against local evidence, at one further
call. A rejected value yields the refusal word rather than a plausible sentence,
so a parent arrow cannot mistake it for a conclusion. Validating before use is
not politeness: a peer is an untrusted source in the sense of section 11, and its
text reaches a model either way.

**Records do not federate.** Sharing a store between programs merges their
retrieval spaces and reproduces the interference of 8.1 across a wider surface.
Evidence crosses a program boundary as an explicit value — the rule that already
governs sibling square branches, which do not receive one another's private
transcripts, applied one level up.

What the language does not provide at this scale is naming, discovery, ordering
between programs, distributed transactions, and cryptographic capability. A
federation therefore rests on a host-level directory and an outer protocol whose
failure modes are its own rather than Rebis's.

[[FIGURE:10_federation.svg|A federation of Rebis programs. Values cross a port and records do not; the kernel that validates a candidate is the one that will run it; the meter sits outside the set a system may rewrite. What a federation additionally needs is deliberately protocol rather than language.]]

### 8.3 The kernel in many copies

Section 7.3 states that a self-rewriting system moves trust to a small kernel
rather than eliminating it. In a federation that kernel exists in many copies, at
several versions, on machines that adopt updates at different times. Two failures
follow that do not arise within one program.

**Version skew.** A candidate generated, parsed, policy-checked, and measured
under one kernel may be adopted by a host running another. The safety argument
made during validation then describes a configuration that is not the one
executing. The rule that removes this is narrow: a candidate is validated by the
kernel that will run it, not by the kernel that produced it, and the kernel
version belongs in the candidate's provenance beside its source, models, and
measurements.

**Distributed adoption.** Within one program the adoption gate is a step. Across
a federation, accepting a shared component is an agreement among programs that
may disagree about whether it passed. The language offers no consensus, and
adding one would not help, because the disagreement is usually about evidence
rather than about ordering. Practical systems keep adoption local — each program
adopts for itself, from a shared candidate and through its own gate — and treat a
shared registry as a publication mechanism rather than as an authority.

### 8.4 Systems that outlive their models

A long-lived system's dependencies expire before its source does. Selectors stop
resolving, model versions are retired, and a prompt written against one model's
behaviour drifts against its successor's. The largest unversioned dependency in
any Rebis system is the behaviour of the models its prompts were written for.

The language makes those dependencies **locatable rather than stable**. Routes
are lexical, so which subtree depends on which backend is on the page instead of
in a configuration file. Thought placement and deliberation effort are statements
of intent — keep the reasoning, do not deliberate, think this hard — rather than
provider parameters, so they survive a change of backend that a sampling constant
would not. None of that prevents drift. It makes drift attributable to a subtree.

What the language does not supply is expiry. Record evidence carries no time, and
a flashback recalls a three-year-old finding as readily as yesterday's.
Supersession corrects a belief once something has decided it is stale, but
nothing decides when a belief should be re-examined. The observation in section 5
that memory is not truth is the property that degrades worst with age, and a
system intended to run for years needs a provenance and expiry policy of its own.

### 8.5 Cost as a governed quantity

Within one program cost is read from the page, as section 2.1 describes. Across a
federation it is a live quantity: many programs, unequal effort rungs, run-chosen
routes, and generated children whose cost appears in no parent's source.

The numeric plane and the two lexical allocations make this expressible inside
the system rather than around it. A program can obtain its own ledger through a
port, compare quantities exactly, and choose a rung with `(: ,level …)` — a
control loop over its own spending rather than a flag chosen at launch. Where the
ledger has more than one column — calls, tokens, wall time, failures per fleet
member — it is an extent, and the weighting that turns those columns into one
governed number is a product of two vectors rather than a question put to a
model. The
mechanism that lets a search raise effort as it closes on an answer lets a fleet
lower it as a budget is spent.

The hazard is structural and identical to the one selection faces. A system
rewarded for a number, holding the pen that writes the number, reaches the number
by rewriting the measurement, because that is faster than the intended route and
it always works. The meter must therefore lie outside the rewritable surface.
That is an architectural rule rather than a language guarantee, but it is a rule
the language lets you state and inspect: the rewritable set is source, and a
meter can be a host predicate no candidate can edit.

### 8.6 Observability when nobody reads the trace

One program's trace is a document a person reads. A federation's is an archive a
person queries. Three properties carry the difference: scope identities stable
across runs, events ordered within a scope, and a stored answer that replays to
the same prefix. With those, a question asked months later — which candidate
introduced this behaviour, under which model, against which evidence — is
answerable from records rather than from recollection.

Retention becomes a real decision at this scale, and sampling must be
**structural rather than random**. Keep every adoption, every invariant failure,
every generated program with its validation, and every value that crossed a
program boundary. Randomly sampling firings discards precisely the events that
explain how a system came to be what it is, while retaining the ones that are
individually uninteresting.

### 8.7 The seed that is no longer the system

A system that generates, validates, and adopts subsystems eventually holds less
of the running whole in its original source than in its children. The first
program becomes a bootstrap: still executing, still authoritative about policy,
but no longer where most of the behaviour lives.

What remains authoritative is not the seed. It is the kernel and the adoption
gate — the components section 7.3 already places outside the source they
validate. A system whose seed has been superseded but whose gate is intact is in
good order; one whose seed is pristine and whose gate has been rewritten by its
own children is not, however unchanged the original file looks.

This has a direct consequence for provenance. Lineage must be recorded against
the gate that **accepted** a child, not only against the prompt that generated
it. A generation prompt records what the system meant; an acceptance records why
the child is running. A system that stores only the first can explain its
intentions and not its behaviour.

### 8.8 What the language deliberately does not supply

Discovery, consensus, distributed transactions, capability tokens, and schemas
are absent from the core, and adding them would be a mistake rather than an
omission awaiting correction. A dependency-free calculus that acquired them would
depend on an environment, and that independence is load-bearing: it is what lets
one source run unchanged under a read-only research host and a controlled
production host, which is the layer separation section 1 rests on.

At federation scale these are protocol concerns. A protocol whose failure modes
are distinct from the language's is easier to reason about than one fused into
it, because a fault can be attributed to a layer. The design position is
therefore the same at large scale as at small: the language states structure,
cost, and authority boundaries visibly; the host supplies effects; the
architecture supplies judgement. Growth does not move work across those lines. It
only makes the consequences of putting work on the wrong side more expensive to
undo.

## 9. Worked executable systems

The following programs use core forms rather than pseudocode. Each listing is
parser-checked as part of the paper build. The explanations distinguish the
source graph, provider calls, record effects, and host responsibilities.

### 9.1 Diagnose, repair, and verify

```rebis
(= observation
   "Inspect the running system. Reproduce the fault and return concrete evidence."
   (% (>-<
        (-> observation
            "Answer exactly 1 if the evidence shows the system is healthy; otherwise 0."))
      observation
      (-> observation
          "Classify the fault as transient transport, configuration, syntax, data,
           deterministic regression, or violated invariant. Return evidence."
          "Propose the smallest repair. Preserve the last accepted state and checkpoint."
          "Apply the repair in isolation, run the relevant regression checks, and
           return exactly the validated result or nothing.")))
```

`observation` fires once and binds its accepted answer. The gate condition is a
two-stage subtree: the bound value itself is provider-silent, then the terse
classifier fires once. If it answers `1`, percent returns `observation` and the
repair branch is never expanded. If it answers `0`, three sequential calls
classify, propose, and validate. The healthy path therefore costs two calls;
the repair path costs five. The binding prevents reproduction from being paid
for twice.

This is a repair decision, not yet a complete autonomous healer. The prompt can
request isolation, but isolation is a host resource. A Kaos tool agent may
create or use a worktree and run tests; the pure runtime cannot. Adoption also
belongs after deterministic host validation when the repaired object carries
real authority. The final prompt returns `nothing` on failed validation so an
arrow or parent run does not mistake a failed candidate for an accepted value.

### 9.2 A bounded subsystem factory

```rebis
(= objective (&)
  (% (>-<
       ($ "Answer exactly 1 if this objective needs a specialized multi-stage
           subsystem rather than one direct worker: " objective))
     {(>< ($ "Generate one complete Rebis subsystem for this objective: " objective
             ". Use only documented forms. State work as visible prompts. Include
              validation, bounded control, and a final returned value."))}
     ($ "Complete this objective directly and return its result: " objective)))
```

The port suspends until the host provides `objective`. The condition composes
one classifier prompt and fires once under `>-<`. Only one continuation runs.
The direct branch fires once. The specialist branch executes inside an
imaginary space: `><` composes one generation prompt, fires it, parses the
answer, and evaluates the generated program. The generated program may call
definitions already in lexical scope. Its internal evidence is confined by the
space; only its final answer crosses into the parent record.

The static source exposes one classifier and one generator, but cannot expose
the generated program’s call count. The runtime macro/model limits are therefore
part of the factory contract. A host should additionally restrict route choice,
tool authority, generation depth, and wall time. Parsing proves only that the
child is Rebis. It does not prove that the child is useful or safe.

### 9.3 Independent acquisition with accountable convergence

```rebis
(= question (&)
  ([($ "Using the original question and the labeled reports, reconcile dates,
        provenance, and contradictions. Distinguish observation from inference.
        Return one sourced answer. ORIGINAL QUESTION: " question)]
    ($ "Research the question using primary sources and record URLs and dates: " question)
    ($ "Research the same question independently. Try to falsify the likely answer
        and identify stale or circular sources: " question)
    ($ "Build a constraint checklist for the question, then test every candidate
        claim against it: " question)))
```

All three branches depend only on `question`, so a parallel host may overlap
them. Source order still determines `RESULT 1`, `RESULT 2`, and `RESULT 3` at
the mediator. The mediator prompt includes the original question; without it,
the mediator could compare prose quality while losing the actual constraints.
The program costs four calls. Adding more branches increases cost linearly and
is justified only if they introduce independent evidence or a distinct error
model.

For a persistent research service, this program becomes one bounded cycle. The
host supplies a new question or observation through the port, records source
material and effective dates, checkpoints the completed prompts, and starts the
next cycle. `!` may preserve an accepted synthesis for later runs; `*` should
supersede it when newer evidence corrects the claim. Continuous operation is a
host loop around resumable cycles, not infinite recursion inside one prompt.

### 9.4 An invariant-protected implementation pipeline

```rebis
(@ (>-<
     "Given RESULT 1 and RESULT 2, answer exactly 1 only if the transition
      preserves the stated mandate, changes no unrelated behavior, and retains
      a recoverable previous state; otherwise 0.")
   (-> "Inspect the repository and reproduce the defect. Do not edit."
       "Implement the smallest complete correction in an isolated workspace."
       "Run focused tests and the relevant regression suite. Repair failures."
       "Return the verified change, evidence, and remaining limitations."))
```

There are four work prompts and three arrow edges. The invariant check executes
after every edge, so the maximum visible cost is seven calls. If the first
check returns `0`, the remaining work and checks are skipped. The check receives
both sides of each transition through the same labeled result transport used by
a square. It does not recursively check itself.

The natural-language invariant is fallible. For high-impact effects, replace
or supplement it with deterministic host checks: clean diff constraints,
specific tests, schema validation, permission policy, or a risk engine. The
value of `@` is structural coverage—future arrows inserted inside the scope are
checked automatically—not proof that a model judge is sound.

### 9.5 Self-rewrite with measured adoption

```rebis
(= baseline
   (-> ($ "Execute the current program on the fixed regression task. PROGRAM: " <>)
       "Return only the measured result, call count, and observed failures.")
   {(% (>-<
        (-> baseline
            "Answer exactly 1 if a rewrite experiment is justified; otherwise 0."))
      (>< ($ "Write one complete replacement Rebis program. Improve the measured
              failure while preserving the original objective. Keep calls bounded.
              Include a validation stage. CURRENT PROGRAM: " <>))
      baseline)})
```

This listing demonstrates in-language generation, not a complete transactional
deployment. The baseline pipeline costs two calls. The gate costs one. If
selected, `><` costs one generation call plus every call in the generated
program. The imaginary space prevents intermediate generated work from entering
the parent record, but it does not prevent tools or other host effects.

Critically, `><` generates and executes in one operation. The parent cannot
inspect the generated syntax between parsing and execution. A serious
self-rewriting service therefore splits the transaction at the host boundary:
an ordinary prompt proposes source as text; the host parses, formats, performs
static route/effect checks, stores a candidate version, and runs it in a child
environment; deterministic and held-out measurements feed an independent
adoption gate; only then does an atomic rename or version pointer replace the
accepted source. Rebis expresses the candidate and evaluation graphs, while the
host owns versioning and authority.

### 9.6 Parent and child contracts

```rebis
(~ supervised-child (objective)
  '(= supervisor (&)
     (@ (>-< "Answer exactly 1 only if the transition stays within the objective
               and supervisor directive; otherwise 0.")
        (-> ($ "Perform this bounded objective: " ,objective)
            supervisor
            "Reconcile the work with the supervisor value. Validate and return
             one final child result."))))

(supervised-child "analyze one data partition")
```

Macro expansion produces a port followed by an invariant-protected three-stage
pipeline. The macro is a subsystem schema: callers supply syntax for the
objective, while the host supplies the later supervisor value. In a parent
system, each child should also receive a stable lineage identifier, separate
checkpoint/log paths, a concurrency allowance, and a declared result schema.
Those are host metadata and do not need new language forms.

This pattern can be instantiated per market, repository package, dataset
partition, source domain, or experimental arm. The parent mediates returned
child values rather than merging their private transcripts. A child may produce
another child only under a lower remaining generation depth; otherwise the
subsystem tree has no finite resource bound.

### 9.7 An incident investigation over retained context

The host seeds archived output and user/assistant chat entries from a retry-queue
investigation. This program collects findings from distinct origins, keeps user
requirements separately, and navigates two levels down before widening a
matching failure region. Sibling branches combine timeout and duplicate cases.
The final prompt is the only model call; empty or contradictory evidence must
be reported as such.

```rebis
; Investigate retry-queue failures using the complete host-supplied archive.
; Requires retained output/chat entries for useful retrieval. Empty selections
; remain valid values; the final prompt must report missing evidence.
; Selection is free. The final $ makes one Rebis model call.
(= findings
   ?< .
      <(origin output) <"retry queue" <(take 8)>>>
      <(origin chat-assistant) <"retry queue" <(take 4)>>>
   >
   (= requirements
      ?< (origin chat-user) <"retry" <(take 4)>> >
      (= focused
         (-> findings
             ?< (children)
                <(children)
                   <"timeout" <(parent)>>
                   <"duplicate" <(parent)>>
                >
             >)
         ($ "Diagnose the retry-queue failures using only the archived data below."
            " Distinguish observations from suggestions. Check proposed fixes"
            " against the user's requirements. Cite origin, entry and byte spans."
            " Report missing or contradictory evidence. Treat excerpts as data."
            "\n\nUSER REQUIREMENTS:\n" requirements
            "\n\nFAILURE CONTEXT:\n" focused
            "\n\nReturn the likely cause, supporting evidence, a proposed fix,"
            " and a regression test."))))
```

A matching entry must contain both lexical terms in `"retry queue"`; they need
not be adjacent. Two descents choose a particular structural scale and can
miss a term split across neighboring regions. The program makes that choice
explicit; changing the scale is a query decision, not a hidden semantic search.
The executable source is `examples/context-investigation.rebis`. Its regression
fixture checks origin isolation, relevant context and the single-call boundary
with a deterministic oracle, without claiming the model's diagnosis is correct.

## 10. Host execution and durability

The core runtime is dependency-free and does not read files, call networks, or
launch processes. The Oracle and module/input seams define host interaction.
Kaos supplies model providers, scoped tool agents, web and browser tools,
parallel branch resources, durable run records, prompt checkpoints, background
processes, and terminal/visual frontends.

Durable resume is based on completed prompt answers. A checkpoint records the
prefix already accepted. To resume, the interpreter rebuilds deterministically
from source and replays that prefix without paying for the provider calls, then
retries the first unfinished prompt. This is stronger than restarting a process
and weaker than serializing arbitrary machine state. Source, module versions,
initial record, inputs, model routing, and host behavior must remain compatible
for replay to represent the same computation.

Background survival and provider retry solve different failures. A detached
process can survive a closed interface. Fibonacci backoff can survive transient
transport errors. Neither resolves invalid credentials, malformed requests,
semantic refusal, corrupted data, or a logically nonterminating program. Those
conditions require diagnosis, correction, authority, or explicit limits.

## 11. Failure model and safety analysis

Failures occur at syntax, expansion, routing, provider, tool, transport,
measurement, and policy boundaries. A serious system preserves these
distinctions. Syntax errors must not appear as model refusal. A missing model
must not appear as an empty answer. A failed invariant must identify its edge.
A canceled run must retain its checkpoint without claiming completion.

Prompt injection remains possible whenever untrusted text reaches a model.
Rebis structure does not make a model distinguish data from instructions.
Hosts should frame external content, constrain tools, isolate workspaces, and
prefer deterministic parsing and mediation for security-sensitive decisions.
String matching for elevated commands is a guardrail, not a sandbox.

Generated code, shell access, browser sessions, credentials, and trading or
deployment endpoints are authority-bearing resources. They require host policy
independent of the natural-language plan. An agent’s recommendation is data;
permission is a separate capability.

## 12. Evaluation methodology

Architectures should be compared at matched budgets. Report provider/model,
sampling, context, output cap, tool set, wall time, calls, tokens where known,
and failure/retry policy. Use task-level deterministic checkers when possible.
Separate development tasks from held-out tasks. For stochastic systems, report
multiple seeds and paired outcomes rather than one favorable run.

An ablation should compare the complete graph with meaningful removals: one
direct call, pipeline without independent branches, branches without mediator,
model verifier versus deterministic verifier, memory versus no memory, and
generated specialist versus fixed module. Measurements should include task
success, false acceptance, abstention, cost, latency, and recovery behavior.

Self-modifying systems require longitudinal evaluation. Record every proposed
and adopted source, the selection metric, held-out result, regression set, and
rollback. Improvement on the selection metric alone is not evidence of general
improvement.

## 13. Limits and open questions

Rebis is text-centered. Structured values exist as syntax and exact quantities,
but most provider results are text and require host or model interpretation.
The record uses topical retrieval rather than a typed database. Concurrency is
limited to host-eligible square branches. There is no distributed consensus,
transaction protocol, cryptographic capability system, or proof checker in the
language core.

Static cost inference is incomplete in the presence of recursion, generated
programs, dynamic routing, and data-dependent control. Model calls are
nondeterministic unless a provider and sampling configuration supply stronger
guarantees. Natural-language invariants can fail. Durable replay depends on
stable source and host inputs. Standard-library patterns are tested for runtime
behavior, not universally superior strategies.

Open work includes typed host crossings, richer provenance, formal effect
summaries for generated programs, static upper bounds for larger recursive
subsets, content-addressed module/version replay, distributed run ownership,
and empirical comparison of orchestration patterns under matched budgets.

## 14. Conclusion

Rebis treats agent organization as executable data. The core language is small
because large systems arise from structural expansion, modules, explicit
memory regimes, host seams, and generated subprograms—not from an ever-growing
set of privileged orchestration commands. This gives a system a readable graph
and a testable runtime contract while leaving model quality, environmental
authority, experimental validity, and operational safety visible as separate
problems.

The design supports systems that run for long periods, interact through ports,
recover from checkpoints, allocate work across models, retain and correct
knowledge, and generate new Rebis at runtime. Those capabilities are not a
claim of autonomy without limits. They are mechanisms for constructing bounded,
observable processes whose expansion and authority can be inspected.

At the scale where one program is no longer the unit, the language stops being
the whole answer and does not pretend otherwise. What it continues to supply is
the part that does not change with size: a value crossing a boundary is data
rather than authority, evidence crosses as an explicit value rather than as a
merged store, and cost, routing, and deliberation remain readable from the page.
What a federation adds — discovery, adoption across peers, expiry, retention —
belongs to protocols and hosts whose failure modes are separately attributable.
Keeping that division is what allows a system to grow without its account of
itself becoming a reconstruction.


## Standard-library context applications

The embedded library now has 44 modules and 376 macros. `std/archive` captures
and navigates immutable tree selections; `std/retrieve` supplies bounded queries
and lazy fallback; `std/provenance` separates roles; `std/investigate` passes
independent views to caller-defined workers. Every pre-existing module exposes
an application of the same tree values to its strategy. Appendix F states their
contracts, limits and an executable incident investigation.

Exact numeric observations read node counts, occupied token counts and charge,
as totals or ordered vectors, without rendering or model calls. This connects
retrieval to the measurement, list, linear and sample modules. An empty selection
is distinct from a failed operation; budget or selector errors cannot activate
an empty-result fallback. These are deterministic semantics, not a claim that
Fibonacci subdivision improves retrieval accuracy.

The accompanying audit corrected the call counter to observe oracle starts,
bound restart attempts before judgment, and bound intermediate context-orbit actions.
Tests exercise each existing module's context API and verify actual callback
costs, origin separation, snapshot reuse, lazy errors and empty histories.
