# Rebis

```rebis
(~ solve (x) '(-> ,x "Verify the answer"))

(["Ship one result"] (solve "Find the bug") (solve "Design the fix"))
```

In two forms this defines a reusable agent graph, fires two instances, routes
each real answer through verification, and mediates both verified results into
the program's returned value.

Rebis is a structural expression language for programming LLM-agent systems.
Quoted strings are raw prompts, bare atoms are Lisp-like symbols, `~` defines
structural macro abstractions, arrows route actual answers, and squares contain
executable mediator code.

## Select the run's context

```rebis
(= saved ?< (origin output) <"retry" <"queue">>>
   (-> saved ?< (children) <"timeout" <(parent)>> >))
```

`?< ... >` reads charged token trees from archived source, inputs, outputs and
host-supplied chat history. Nested selectors refine a scope; sibling branches
combine nodes. Navigation, provenance/charge/span filters and `(take n)` are
local operations. Bindings and arrows retain immutable tree values; `$`
renders bounded excerpts for a model. Query strings are data and fire nothing.
`?` still recalls accepted evidence; `?~` is the compatible excerpt search.
See the [selection contract](docs/SPEC.md#structural-context-selection) and
[complete incident example](examples/context-investigation.rebis).

## A live image

Rebis runs in a long-lived image, like a Lisp. `rebis repl` opens one at the
terminal: `~` forms define or redefine macros, every other form runs, and a
redefinition reaches the next call of any program already running. With no
model attached you answer each prompt yourself, or `:echo` dry-runs them.
Hosts embed the same thing as `rebis_lang::Image`: compiled modules, checked
programs and global definitions shared across runs, so a handler that imports a
large framework reuses compilation and checks after its first run. A host
benchmark (`examples/image_bench.rs`) runs standalone with `cargo run --release
--example image_bench`, or takes a directory of `name.rebis` modules as its first
argument. One measured Kaos workload took about 25 ms plain and 66-90 us warm;
results depend on the framework and machine. See [hosting](docs/HOSTS.md#live-images).

## Learned functions

```rebis
(-> case (' (-> "Classify the case" "Check the classification")))
```

`(' …)` — a quote, then whitespace — wraps a block so the host can learn it.
The block is the teacher: until the host trusts what it has learned, the block
runs as written and the host sees the input and the answer; afterwards the
host answers for it and the block does not run. A function is named by its
canonical source, so the same block anywhere is the same function. A host that
learns nothing makes the wrapper the identity. See
[learned functions](docs/SPEC.md#learned-functions) and the
[host contract](docs/HOSTS.md#learned-functions).

## Documentation map

- [Writing excellent Rebis](docs/AGENT_GUIDE.md) — practical, creative,
  expanding, and self-rewriting programs for humans and agents.
- [25-slide philosophy presentation](presentation/rebis-philosophy.pdf) — the
  language and one program expanded into its visible agent graph.
- [Large systems technical paper](paper/rebis-systems-paper.pdf) — semantics,
  generated subsystems, self-healing, transactional rewriting, code, and
  normative appendices.
- [Guide](docs/GUIDE.md) — tutorial from first prompt to advanced forms.
- [Specification](docs/SPEC.md) and [form reference](docs/REFERENCE.md).
- [Algebraic structure](docs/ALGEBRA.md) — which rewrites are provably safe:
  associativity, identities, and dualities, each proven against the real
  interpreter rather than asserted from reading it.
- [Categorical types and effectful contracts](docs/CATEGORY.md), and the
  [type-system paper](paper/category-paper.md). The pure `__` kernel checks
  finite products, tagged sums, functions and equality certificates. Effectful
  macros have structural contracts and rank-one inference; named model answers
  remain assumed contracts, not proofs about generated prose. Type operators
  are keyword-free ASCII: `(? A)`, `(.. (* Tag A) ...)`, `0`, `1`, `->`, `[]`,
  `*` and `_`. `=` binds a runtime value and carries its inferred type.
  Cost analysis gives componentwise lower bounds on calls and weighted work;
  runtime limits enforce actual spending. Use `rebis typecheck FILE` to inspect
  solved signatures, or `kaos rebis check FILE` for strict import-aware offline
  validation. A program can fail type checking even without `_` declarations.
- [Standard library](docs/STD.md), [API index](docs/STD_API.md), [context applications](docs/STD_CONTEXT.md), and
  [host contract](docs/HOSTS.md).
- [Symbolic memory](docs/SYMBOLIC_MEMORY.md) — host-neutral ASCII dictionaries,
  dependency-aware compaction, recoverable archives and typed model-call input
  projection; backend integration with no new language keywords.
- The Kaos/Rebis compressor paper lives in the Kaos repository's documentation
  bundle.

```text
program := expr+ EOF
expr := primary
primary := context | prompt | symbol | numeral | '<>' | '\'' primary | '`' primary | ',' primary
         | '(' form ')' | '{' expr+ '}' | '|' expr+ '|'
context := '?<' expr context-branch* '>'
context-branch := '<' expr context-branch* '>'
form := '~' symbol '(' symbol* ')' expr
      | '#' module | '[' expr ']' expr+
      | '$' expr+
      | '?' expr+
      | '?~' expr
      | '*' expr expr+
      | '@' expr expr+
      | '!' expr
      | '=' symbol expr expr+
      | '&' | '&:' expr
      | '+' expr expr+
      | '/' model expr+
      | '^' expr
      | '%' expr expr expr
      | '%?' expr expr
      | '</>' expr*
      | '\'' expr+          ; quote then whitespace: a learned function
      | '?#' expr+
      | '><' expr+
      | '->' expr expr+ | '<-' expr expr+
      | symbol expr* | expr+
model := host-defined selector, e.g. ollama:qwen4:4b
```

As in Lisp source files, a program may contain multiple top-level forms without
an extra pair of parentheses. They share one lexical definition scope and
execute in source order; the parser retains that boundary as an implicit
program node.

`| … |` is the numeric plane: the other pole, where values are quantities and
the operators read as arithmetic — `$` adds, `[M]` folds, `^` inverts, `/` is a
modulus. Nothing inside fires, so it is free, and quantities are integers and
rationals rather than floats. Text becomes quantity through a crossing such as
`([gematria] …)` or `([calls] <>)`, which is how a program measures its own run.

A quantity there may be **many** quantities. A quoted list is a vector and a
list of those is a matrix, so linear algebra is what the same operators mean
over many — and it needed no glyph:

```rebis
|([product] '('(1 2) '(3 4)) '(1 1))|      (3 7)   — a matrix meets a vector
|([solve] '('(2 1) '(1 3)) '(5 10))|       (1 3)   — a·x = b, exactly
|([determinant] '('(1 2) '(2 4)))|         0       — exactly, or exactly not
```

`$` adds side by side, `[product]` scales, contracts, maps and composes, and
`[reciprocal]` — still the inverse under this plane's multiplication — inverts a
matrix. Five mediations name what arrangement has that arithmetic does not:
`[transpose]`, `[determinant]`, `[rank]`, `[solve]`, `[identity]`. Everything is
exact, so a determinant is zero or it is not and a solved system is the answer
rather than a residual; what has no exact answer — an irrational size, an
eigenvalue — says so instead of rounding. `std/linear` is the vocabulary on top,
sixty-four macros of it, and all of it free.

Three forms are about memory and about the program itself. `{A B …}` is an
imaginary space: everything inside it runs and is traced, and only the space's
own answer becomes evidence — so a program can explore without remembering the
exploration. A `!` inside a space keeps its answer for the *plane* rather than
the run, readable by every later space, which is how a search remembers its own
dead ends without recording them. `<>` is the program itself, as syntax:
interpolated it contributes its canonical text, in an executable position it
re-enters. `(>< A …)` fires a prompt and parses the answer as Rebis and runs it, so a
program can write the program it needs — and with `<>` it can read itself,
write a better self, and run it. `(>< :minimal A …)` asks with a scoped-down
authoring context — the core forms only, nothing about generated subsystems
or self-rewrite — for a firing that only needs to write something small.
`(>< '("->" "%") A …)` names exactly which forms instead, a context assembled
from only those forms' own explanations.

Four forms close the gaps a program kept handing to a model. `(</> A)` is the
closing tag of `<>`: it answers `A` and ends the enclosing `{ }` space or the
run, so a loop leaves the moment its gate says done and nothing after it is paid
for. `(%? A B)` runs `A`, and only when `A` answered nothing runs `B` with the
failure as its input — a repair that reads what it is repairing. `(?# A)` reads
a model's numbered or bulleted answer as a list of held text `'"…"`, items that
answer their own words and never fire, so the program can spread, frame, count
and fan out over what the model found. And `` `(…) `` is a quote whose `,name`
holes fill where it runs: a lambda built with one captures its surroundings,
and every captured name is marked on the page.

```rebis
(= draft (%? (.) "Write the first draft")
   (% (-> draft "Is this finished? 1 or 0")
      (</> draft)
      (-> draft "Improve it once" <>)))
```

The central form is `([M] A B ...)`. Branches run first; their actual answers
become `RESULT 1`, `RESULT 2`, and so on in source order, then enter mediator
program `M`. A host may evaluate mutually isolated branches concurrently while
preserving that source-ordered join.

`M` may itself be `><`: a mediator that writes and runs a program instead of
only choosing one, judging branches that agree with the cheapest program that
says so and branches that disagree with a whole verification or repair stage:

```rebis
([(>< "Decide which result is correct and write a program that returns it")]
  (solve "Find the bug") (solve "Design the fix"))
```

`std/escalate` builds the harness-shaped conveniences on top of this
composition — the same attempt-and-judge shapes `std/harness` builds on a
fixed judge.

## Per-subtree model routing

A `/` form routes every model call in its body through a model other than the
host default:

```rebis
(/ openrouter:anthropic/claude-opus-4
  (["Judge both answers"]
    (/ ollama:qwen4:4b "Draft locally")
    (/ claude:opus5 (-> "Investigate" "Write the report"))))
```

The outer binding applies to the mediator and every otherwise-unbound branch.
The two inner bindings override it only for their own expressions; after either
subtree finishes, the outer model is restored. A binding changes routing, not
the expression's value or geometry, and does not itself make a model call.
Without a binding, execution uses the host's configured default.

The `/` heads a parenthesized form; its selector is the next bare word. A slash
inside ordinary symbols and module paths such as `std/loops` remains part of
that word. Selectors are opaque to Rebis and may contain
ASCII letters, digits, `.`, `-`, `_`, `:`, and `/`; the host decides which
providers and model names they mean.

## Parallel square hosts

`orchestrate_parallel` evaluates every eligible `[]` child concurrently, bounded
by `RuntimeLimits::with_max_concurrency`. `orchestrate_parallel_with_inlet` adds
a thread-shareable input seam. Groups, arrows, gates, and the mediator remain
sequential; branch answers, events, and diagnostics rejoin in source order.

An `Oracle` may override `begin_parallel`, `try_fire_routed`, and
`finish_parallel`. The routed call includes both the stable
`ExecutionScope` and the optional model selector. Those lifecycle
callbacks give hosts a stable `ExecutionScope` for branch-local resources and
put reconciliation immediately
before the mediator. Returning `Ok(false)` from `begin_parallel` safely falls
that square back to ordinary sequential execution. Rebis itself remains
zero-dependency and filesystem-free; a host can supply containers, copies, Git
worktrees, or no external isolation at all.

Lazy control is explicit: `(% condition when-one when-zero)` evaluates the
condition first, requires exactly `1` or `0`, and evaluates only the chosen
continuation. A square is never conditional; `[]` always mediates all of its
branches. The embedded `std-binary` protocol uses `$` to ask for one exact
decision token before the gate validates it.

```rebis
([(->
    "Compare all reports"
    "Resolve disagreements"
    "Write one verified fix")]
  "Inspect the code and reproduce the failure"
  "Trace the execution and find the root cause")
```

Macro abstractions use `(~ name (parameter ...) body)` and ordinary Lisp-style
calls:

```rebis
(
  (~ inspect (target)
    (-> target "Write a detailed report"))
  (inspect "Inspect the parser"))
```

Application substitutes argument expressions structurally. It never changes
text inside quoted prompts. Quoted prompts fire agents when executed; strings inside context selectors are data.

## Composition and variables

The string is the language's fundamental value. `($ A B ...)` is the one
operator that transforms it: it **interpolates** its operands into one string
and yields that string — pure text construction, nothing inside `$` fires or
runs. An operand contributes its text: a prompt its characters, a symbol its
bound value, a macro its expanded text (not fired), a nested `$` its assembled
text. The assembled string is a prompt in the position the `$` sits, so it fires
there, once. Because it is an operator, not in-string interpolation, it never
peeks inside a quoted string — `"it cost $100"` stays literal.

**Variables are macro parameters.** A macro binds names; a call supplies the
values, which `$` weaves in as text — reused freely, with no extra model call
per use:

```rebis
(~ case (self rival)
  ($ "Make the strongest case that " self " beats " rival " in hip-hop."))

(["Deliver the verdict: who has the greater hip-hop legacy, and why?"]
  (case "Jay-Z" "Kanye West")
  (case "Kanye West" "Jay-Z"))
```

This fires exactly two advocates and one mediator: `self` and `rival` are
text, so reusing them does not multiply model calls.

A **text constant** is just a macro whose body is a prompt — `$` interpolates
its text without firing it, so no quoting is needed:

```rebis
(~ topic () "the fall of Rome")
($ "Write a short explainer on " (topic) ".")
; one model call — (topic) is woven in as text, not fired on its own.
```

To carry a model-*computed* value into a prompt, use `->` (it flows the answer
in as `INPUT:`); `$` builds text, `->` carries results.

## Input ports

`&` receives an external input. Bind it with `=` when later forms need a name:

```rebis
(= input (&) (-> input "Summarize this"))
; `input` yields the host value and flows into the prompt as its INPUT:
```

The host decides what fills the port — a prior run's answer, another running
agent's output, a line typed at a terminal. Using the port name where a value
flows (an arrow producer, a `$` operand) yields that value; no model fires for
the port itself. The core stays pure: the value is fixed for the run. A host may
**block** inside its input seam until the value arrives, so `&` is the
language's *"stop until it receives input"* — the building block for one agent
feeding another and for long-lived, supervised agents.

## Thought

A model call answers two things and only one of them was asked for: the
**answer**, and the **reasoning** that produced it. They want opposite
treatment. Reasoning is longer than the answer and is about how the answer was
reached rather than about the subject, so a record that keeps it answers every
later flashback with deliberation instead of findings — while discarding it is
how a system stops being able to say why it did what it did.

Two wrappers say which:

```rebis
(<-> (audit the-patch))          ; deliberate, and keep the deliberation apart
(>-< (std-binary (ready? work))) ; a gate wants one token, not a page
```

`(<-> A)` asks for reasoning and keeps it in its own context: the answer
crosses into the record as it always would, the thinking is kept beside it
where a later question can find it and a later prompt does not pay for it.
`(>-< A)` closes deliberation — a reasoning model shares one budget between
thinking and answering, so three hundred tokens spent deciding to say `1` are
three hundred the reply did not get.

Both are modalities over a subtree, exactly as `/` is for routing: the wrapper
says how, the body says what, and closing the body restores whatever held
before it. An inner wrapper overrides an outer one, which is what lets the
thinking stop precisely where a protocol begins:

```rebis
(<-> (-> (research the-failure) (>-< (still-broken?))))
```

Both cost exactly what their body costs — like a dream and an imaginary space,
they change where thinking is kept, never how much work is done, and the
prompts a model receives are untouched. A host with no notion of reasoning runs
the program unchanged; that is what makes these wrappers rather than stores.
`std/thought` names the common shapes.

## How hard to think

`<->` and `>-<` are the ends of a ladder: one asks for the model's own
deliberation, the other for none. `(: level A)` names the steps between —
`low`, `medium`, `high`, `max`, and only those.

```rebis
(: max
  (["Judge both answers"]
    (: low "Draft the obvious one")
    (<-> (-> "Investigate" "Write the report"))))
```

It is shaped like a `/` route rather than like a thought wrapper, because it is
the same kind of thing: an inner effort overrides the outer one, closing the
body restores what held before it, and several body forms are one body. And it
composes with the wrappers rather than replacing them — the two are different
questions. `(: max (<-> A))` asks for a lot of reasoning AND for it to be kept
apart.

`(: ,name A)` takes the rung from a value a run decided, exactly as `(/ ,m A)`
takes a model, so a loop can raise its own effort as it closes on an answer.

This is the one wrapper in the language that changes how much work is done —
that is the whole point of it. What it does not change is what is computed: the
same calls, in the same order, on byte-identical prompts. A host that has never
heard of the form still runs the program, and it still means the same thing.

## Syntax inversion

`(^ E)` takes the orientation dual of Rebis syntax without calling a model. It
recursively exchanges `->` and `<-`, preserves written operand order, and
leaves prompts, symbols, imports, and the complete contents of `$` fixed:

```rebis
(^ (-> "gather evidence" (<- "write report" "challenge evidence")))
; becomes (<- "gather evidence" (-> "write report" "challenge evidence"))
```

It is an involution: `(^ (^ E))` is exactly `E`. Groups, squares, and quotes
retain their shape while their children are dualized. Macro definitions stay
fixed; a call expands first and its resulting graph is inverted, so a local
definition and its call are dualized exactly once.

Macros are higher-order: a named macro symbol can be passed as an
argument and substituted in call-head position.

```rebis
(
  (~ apply (worker target) (worker target))
  (~ inspect (target) (-> target "Write a report"))
  (apply inspect "Inspect the parser"))
```

Repeated parameters may duplicate model work, so hosts should enforce expanded
call, size, token, and time budgets.

For explicit Scheme/Common-Lisp-style construction, quote holds output syntax
and comma splices caller syntax:

```rebis
(~ twice (work) '(-> ,work ,work))
```

A quote is also a **value**, so a program can hold a program:

```rebis
(= plan '(-> "Investigate this" "Write it up")
   ((plan) ($ "That was produced by: " plan)))
```

Holding one fires nothing, and neither does interpolating it — so a run can
weigh what it is about to spend before spending it. Calling the name runs it,
which is `eval` without an `eval` operator, and `'()` is the empty list.

What no program can do is turn text into structure: a model's answer, bound and
called, is an undefined macro rather than an execution. Syntax has exactly two
written constructors, `'` and `<>`, plus `><`, which fires — so the prompts a
run can produce stay bounded by what was written plus what was paid for, and a
program's price is still countable by reading it.

Macros may call themselves. The `%` binary gate evaluates its condition as an
exact `1`/`0` decision and runs only the selected branch. This provides loops
without a separate recursion operator;
the reference runtime caps expansion at 256 macro calls.

## Modules, abstraction, and expansion

`(# module)` imports the top-level macro definitions of a host-resolved Rebis
module. Kaos resolves modules from saved hypersigils in `~/.kaos/sigils`; names
may be qualified, such as `std/loops`. The crate embeds twenty-six modules under
that reserved namespace: import one leaf with `(# std/loops)`, or the complete
folder with `(# std)`. Hosts may apply the same definition-only expansion to
their own folders; Kaos recursively imports a saved folder such as `(# team)`.
Module bodies are definition-only and may re-export other modules with `#`.

For example, save this as the hypersigil `engineering.rebis`:

```rebis
(
  (~ investigate (issue)
    '(->
      ,issue
      "Reproduce the failure"
      (["Choose the strongest causal explanation"]
        (<- "Challenge the trace" "Trace state backward from the symptom")
        (-> "Inspect the relevant code" "Propose the earliest wrong state"))))

  (~ repair (issue)
    '(->
      (investigate ,issue)
      "Implement the smallest root-cause fix"
      (<- "Return the reviewed patch" "Run tests and search for regressions"))))
```

Then a program can import and expand it twice:

```rebis
(
  (# engineering)

  ([(->
      "Compare both repairs"
      "Resolve contradictory evidence"
      "Write the final design and patch plan")]
    (repair "Tower middleware lacks ad-hoc span metadata")
    (repair "Future cancellation can lose the closing event")))
```

The compact call:

```rebis
(repair "Future cancellation can lose the closing event")
```

structurally expands into the full nested `->`, `<-`, mediator, and
`investigate` graph from the module. Arguments remain syntax throughout the
expansion; no prompt text is interpolated or reparsed.

```bash
kaos rebis run --allow-tools examples/incident.rebis
kaos rebis run --dry '(["Combine reports"] "Inspect code" "Trace failure")'
kaos rebis tree '(["synthesize"] "Inspect code" "Trace failure")'
```

Kaos provides a direct editor plus an optional Vim-like mode with
normal/insert/visual modes and `%` bracket matching. `ctrl /` opens Kaos commands
(`/run`, `/tree`, `/mandala`, `/format`,
`/panel`, `/graph`); `:` remains reserved for Vim file commands. See [the specification](docs/SPEC.md),
[guide](docs/GUIDE.md), [symbol reference](docs/REFERENCE.md),
[standard library](docs/STD.md), and [host notes](docs/HOSTS.md).
