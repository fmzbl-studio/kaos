# Rebis symbol reference

Every symbol in the language, what it means, how it renders, and how the
symbols combine into patterns. The narrative manual is [`GUIDE.md`](GUIDE.md);
the formal grammar and semantics are in [`SPEC.md`](SPEC.md); host
integration is in [`HOSTS.md`](HOSTS.md). With Kaos, the reference host, any
example can be tried directly:

```bash
kaos rebis run --dry '<program>'   # execute without a model (answers are "nothing")
kaos rebis tree '<program>'        # structural AST
kaos rebis mandala '<program>'     # whiteboard Rebis projection
kaos rebis run <file-or-program>   # live, with the bound model
```

Complete programs below run as-is; snippets that reference undefined names
(`draft`, `branch-a`, …) illustrate shape and want surrounding definitions.

The full token set: `(` `)` `[` `]` `{` `}` `|` `~` `#` `'` `` ` `` `,` `$` `?` `?~` `?<` `?#` `>` `!` `*` `=` `&` `&:`
`+` `@` `^` `%` `%?` `/` `<>` `</>` `><` `->` `<-` `;` and the double quote. `;` starts a line comment (whitespace to the language; literal
inside quoted prompts). There are no infix operators; `/` heads a routing form, like every
annotation on a complete expression.

---

## The symbols

### `"…"` — prompt

In executable position, a quoted string fires one model call. Inside
`?< ... >` it is inert query data; inside `$` it contributes to one composed
prompt. Everything inside the quotes belongs to the text — spaces, punctuation, casing. Escaped quotes, backslashes, `\n`, `\t`,
and `\r` are supported.

```rebis
"Fix parser.rs: preserve UTF-8, brackets, and quoted text!"
```

When an arrow or mediator supplies data, the runtime appends an `INPUT:`
section to the effective prompt. The quoted source text is **never**
interpolated or rewritten — a macro parameter named `target` does not alter
the string `"describe target"`.

Renders as `○` in the tree, `o "prompt"` in the mandala.

### `?< selector <refinement> ... >` — structural context

Select immutable charged subtrees from the full host-supplied run archive.
`?< "asd" <"fgh">>` requires both lexical tokens in the same selected entry.
A text match keeps the whole current subtree. Nested branches operate within
that scope; siblings form an ordered union with identical nodes deduplicated.

| Selector | Meaning |
| --- | --- |
| `.` or `(.)` | Keep the current scope. |
| `(children)` / `(parent)` | Descend / ascend one Fibonacci level within an entry. |
| `(origin output)` | Filter provenance; also source, input, prompt, imagined-output, refusal, diagnostic, trace, chat-user, chat-assistant. |
| `(charge min max)` | Filter inclusive total charge. |
| `(span min max)` | Filter inclusive occupied token count, including whitespace. |
| `(take n)` | Explicitly keep the first n nodes. |
| A bound context value | Intersect with that value's nodes. |

```rebis
(= held ?< (origin input) <"retry" <"queue">>>
   (-> held ?< (children) <"timeout" <(parent)>> >))
```

The output is a tree value, including when empty. `=` and `->` preserve it;
`$` renders at most 1597 UTF-8 bytes of excerpts, with provenance. The operation
and its selector strings make zero model calls. Charge is a stored retrieval
weight; Fibonacci capacities describe partitioning, not semantic relevance.
Work/result limits fail explicitly. See [SPEC](SPEC.md#structural-context-selection).
`(?~ query)` retains the compatible text-only archive search. `(? topic)`
continues to recall accepted evidence. Neither archive operator promotes its
results to evidence.

### bare word — symbol

A Lisp-like atom. Never sent to a model. Symbols name macro parameters, macro
heads, and modules; inside a macro body a parameter symbol is substituted with
the caller's syntax.

```rebis
target
inspect
std/loops
```

Renders as `◇`.

### `/provider:model` — model binding

Routes every model call in a body through a chosen model instead of the host
default:

```rebis
(/ ollama:qwen4:4b "Review this quickly")
(/ claude:opus5 (-> "Inspect the evidence" "Write the verdict"))
```

The `/` heads the parenthesized form. A slash inside a bare symbol such as
`std/loops` remains part of that symbol.

Bindings inherit through groups, flows, square branches and mediators, macro
calls, and composed prompts. A nested binding overrides its parent only for
that subtree; leaving it restores the parent. The form makes no call of its own
and does not alter the body's value. With no active binding, the host's default
model is used.

Routing decides WHERE a firing goes, never whether one happens, so the count is
still exactly what is written and cost readability is untouched. What it costs
is that the page no longer says which model ran a subtree — so the choice is
emitted as an event and appears in the trace: `routed \`m\` → ollama:llama3.2`.

A name standing for nothing, or for something that is not a selector, is
refused rather than guessed at. The host also has the last word on a model a
RUN chose — see `KAOS_ROUTE_ALLOW` — because a program that can pick its own
backend can pick an expensive one nobody agreed to. A selector written on the
page is never put to the host: a person already chose it.

Rebis validates only a safe ASCII selector and leaves provider meaning to the
host — including where it is served from. Kaos reads `\` as the machine a model
lives on, so one program can reach several:

```rebis
(/ ollama:qwen3:14b\192.168.1.20:11434 "the volume work")
(/ ollama:the-judge\192.168.1.21:11434 "the verdict")
```

The selector outranks `OLLAMA_HOST`, which outranks localhost — a program that
names a machine means that machine. Renders as `/ selector` around the body, not as another executable call;
visual hosts can keep it as metadata on that form rather than inventing
geometry.

### `<->` and `>-<` — where thinking goes

```rebis
(<-> (audit the-patch))          ; deliberate, and keep the deliberation apart
(>-< (std-binary (ready? work))) ; a gate wants one token, not a page
```

`(<-> A)` asks for reasoning and keeps it in its own context: the answer crosses
into the record as it always would, the thinking is kept beside it where a later
question can find it and a later prompt does not pay for it. `(>-< A)` closes
deliberation — a reasoning model shares one budget between thinking and
answering, so three hundred tokens spent deciding to say `1` are three hundred
the reply did not get.

Each takes **exactly one** expression; group several with `( )`. Both are
modalities over the subtree: an inner wrapper overrides the outer one, and
closing the body restores what held before it. Both are fixed points of `^` —
thought has no direction to exchange. Both cost exactly what their body costs.

### `:` — effort (how hard to think)

```rebis
(: max
  (["Judge both answers"]
    (: low "Draft the obvious one")
    (<-> (-> "Investigate" "Write the report"))))
```

The rung between the two wrappers. `low`, `medium`, `high`, `max` — and only
those. `off` is not a rung because `>-<` already closes deliberation, and there
is no rung for the model's own default because `<->` already asks for exactly
that; the wrappers are the ends of the ladder and `:` names the steps between.

Shaped like `/` rather than like a thought wrapper, and scoped like it: an inner
effort overrides the enclosing one, leaving it restores the parent, and
**several body forms are one body**, as under `/`, `=` and `+`.

Effort and thought modality are different axes and compose in either order.
`(: max (<-> A))` thinks hard AND keeps the reasoning apart; neither wrapper
discards the other. Where they conflict the narrower wins: `>-<` asked for no
deliberation, and no effort overrides that.

`(: ,name A)` takes the rung from a value a run decided, exactly as `(/ ,m A)`
takes a model — so a macro can be handed an effort, and a loop can raise its own
as it closes on an answer. A name standing for nothing, or for something that is
not a rung, is declined with a diagnostic and **the body still runs** at whatever
effort was already in scope. That is the one place `:` departs from `/`: a
refused route skips its body because guessing a backend spends money nobody
agreed to, while the ambient effort is exactly what the subtree would have had
anyway.

This is the only wrapper in the language that changes how much work is done —
that is its purpose. It does not change what is computed: the same calls, in the
same order, with byte-identical prompts. `^` inverts the body and leaves the
rung.

The `:` heads a parenthesized form. A colon anywhere else is an ordinary word
character, which is what keeps `claude:opus5` a single selector.

### `( )` — group

A structural and abstraction boundary. Children execute one abstraction level
above their containing node (the firing trace shows this as `abstraction N`),
**in source order** — a group is the sequential composition form. But a group
is not a pipeline: children run independently, and if answers must flow, use
an arrow.

```rebis
(
  "Inspect the parser"
  "Inspect the tokenizer"
  "Inspect the tests")
```

Definitions (`~`, `#`) inside a group are registered before the group's
executable forms run, so order of definition versus use does not matter within
one group. Renders as `◌ group`.

### `->` — forward arrow

Routes actual answers left to right. Each stage's accepted answer becomes the
next stage's `INPUT:`. The arrow itself never calls a model — only the prompts
at its stages do. The value of the whole expression is the **last** stage (the
consumer).

```rebis
(->
  "Reproduce the bug"
  "Trace the failing execution path"
  "Write a root-cause report")
```

Renders as `→`.

### `<-` — backflow arrow

The same routing with the consumer written first. The governing equivalence:

```text
(-> A B) = (<- B A)
```

The right side runs first and flows into the left; the value is the **left**
operand. Use it to pin the deliverable's phrasing up front and hang the
grounding work behind it — the shape downstream mediators judge is then the
goal you wrote, not whatever a pipeline's tail happened to say.

```rebis
(<-
  "Write a root-cause report"
  "Trace the failing execution path")
```

Renders as `←`.

### `^` — syntax inverter

`(^ E)` is the recursive orientation dual of `E`. It exchanges every forward
arrow with backflow and every backflow arrow with forward, keeping written
operand order:

```rebis
(^ (-> a (<- b c)))
; dual: (<- a (-> b c))
```

Atoms, imports, macro definitions, and the complete contents of `$` are fixed.
Groups, squares, and quotes keep their structure while their children are
dualized. A macro call expands before its resulting graph is inverted, which
also prevents a definition and its call in one scope from being dualized twice.
The operation is pure and involutive—`(^ (^ E))` is `E`—and does not claim to
undo the semantic work named by a prompt. Renders as `^ syntax inverter`.

### `([M] A B …)` — mediator square

Convergence. `M` is **executable Rebis code**, not a special string, and the
remaining expressions are branches. Execution order:

1. every branch runs, in source order;
2. absent answers and the refusal `nothing` are dropped;
3. accepted answers are labeled `RESULT 1`, `RESULT 2`, … in execution order;
4. `M` executes with those results as its `INPUT:`;
5. the square's value is `M`'s result.

There is no hidden mediator prompt. `M` may be a single prompt or a whole
program:

```rebis
([(->
    "Compare every branch result"
    (<- "Resolve contradictions"
        "Check each claim against the supplied evidence")
    "Write the final decision")]
  "Inspect the code"
  "Trace the failure"
  "Run the tests")
```

Squares nest freely. The `RESULT n` labels preserve ordering but are not
variables reachable from source. Renders as `□ mediator square`; the mandala
shows `[M: code]`.

Branches are semantically **unordered and mutually isolated** — no branch can
observe a sibling's answers or definitions. Under `orchestrate_parallel`
(which Kaos uses) they evaluate concurrently, bounded by
`with_max_concurrency`; results, events, and `RESULT n` labels always merge in
source order, so the structure is deterministic regardless of schedule. Groups
and arrows stay sequential — in Rebis, ordering is expressed by arrows.

### A generative mediator

`><` (Meta, below) is an ordinary expression, so it may fill a mediator's
bracket like any other: `[(>< A B …)]`. The mediator's own firing then
answers with Rebis, and that answer runs, its result becoming the square's
value — a judge that may write and run a program instead of only choosing
one.

```rebis
([(>< "Decide which result is correct and write a program that returns it")]
  "Inspect the code"
  "Trace the failure")
```

The branches' `RESULT n` transport is unaffected: it reaches the generated
program's own firing as `INPUT`, the same as it would reach an ordinary
prompt or program mediator. The value this buys over a fixed judge: a
mediator facing branches that agree can write the cheapest program that says
so, while one facing real disagreement can write a whole verification or
repair stage instead of being limited to a judgment in prose. Both cost the
one firing every mediator costs at minimum — `std/escalate` builds the
harness-shaped conveniences (`std-arbitrated-attempt`, `std-arbitrated-solve`,
…) on top of this composition the way `std/harness` builds them on a fixed
judge.

### `([symbol] A B …)` — deterministic mediation

A mediator of **pure symbols** fires no model: the calculus judges the
branches. Each accepted answer is reflected to its content tokens and
round-tripped onto the mediator's tokens through the answers' own record;
the best-closing answer becomes the square's value (ties → source order;
an answer that cannot round-trip is refused; all refused → no output).

```rebis
([verified-root-cause]
  "Trace the failure backward from the symptom"
  "Inspect recent changes for the earliest wrong state")
```

Spell the mediator as a **single hyphenated symbol** — the tokenizer splits
`verified-root-cause` into three tokens, whereas `[(check value)]` parses as
an ordinary call mediator. The trace reports the choice as a
`MediatorResolved` event with the winner's index and holonomy percentage.

### `(% condition when-one when-zero)` — the binary gate

`%` is an explicit core form with exactly three operands. It evaluates the
condition first; its final answer must contain exactly one `0`-or-`1` token;
only the selected branch then expands and executes. `1` selects the second
operand and `0` selects the third. An answer carrying no verdict token emits
`InvalidCondition`; one carrying several emits `AmbiguousCondition`. Both run
neither branch. See `docs/SPEC.md` for what counts as a token.

```rebis
(% (settled draft)
  draft
  (revise draft))
```

The laziness is the point: the unselected branch never expands, which is what
makes recursive macros terminate (see Patterns → the loop). `[]` is never
conditional; it always runs all branches before its mediator. The embedded
`std/control` module builds `std-if`, `std-when`, `std-unless`, and `std-guard`
on `%`, while `std-binary` uses `$` to compose its exact-answer instruction.

### `(%? attempt repair)` — rescue

`%` chooses on a verdict; `%?` chooses on whether there was an answer at all.
The attempt runs. If it answered, that is the answer and the repair never runs.
If it answered nothing — a refused gate, an unbound value, a generator that
wrote nonsense, a model that declined — the repair runs with the diagnostics
the attempt raised as its `INPUT:`, so it reads the failure it is repairing.
When the attempt declined without a diagnostic, the repair receives the input
the attempt was given, which makes `(%? (.) seed)` the idiom for *what I was
handed, or a seed*.

```rebis
(%? (>< "Write the migration")
    (-> "That program failed. Write a safer one." (.)))
(%? (% "Is this safe? 0 or 1" (ship) (hold))
    "The safety check could not decide. Say why, then hold.")
(%? (fragile) (.))        ; answers the failure itself, firing nothing more
```

Caught diagnostics are **handled**: they leave the run's diagnostics and are
reported as a `Rescued` event, so the trace still shows every one and a host
no longer counts them against the run. A `</>` or a refused `@` inside the
attempt is not a failure — both mean *stop* — and passes straight through.

Cost is readable: the attempt, plus the repair at most. The checker prices the
floor at the attempt alone and requires both halves to answer the same object,
since whatever composes after the rescue receives one or the other. Renders as
`%?`.

### `~` — macro definition

`(~ name (parameter …) body)` defines a named abstraction by **structural
substitution**: arguments are syntax trees, never strings. Parameters are
positional and may be any expression — prompts, arrows, squares, groups,
symbols, other calls.

```rebis
(
  (~ inspect (target)
    (-> target "Analyze the evidence" "Write a report"))
  (inspect "Inspect the parser"))
```

A parameter may occur more than once in the body; each occurrence substitutes
and executes, so compact source multiplies model calls:

```rebis
(~ examine-twice (task)
  (["Compare both attempts"]
    (-> task "Use a static-analysis perspective")
    (-> task "Use a testing perspective")))
```

Renders as `λ function` in the tree, `~[f(x)]` in the mandala; a call site is
`@ call` / `[f]`.

**A macro's own bindings are private.** If a body binds a name with `=`, that
name is renamed per expansion, so it cannot swallow a name the caller wrote:

```rebis
(~ shadow (work) '(= n "MACRO" ,work))
(= n "CALLER" (shadow ($ "n is " n)))     ; n is CALLER's
```

Without this, `std/measure`'s `std-cheaper-than` — which binds `before` and then
substitutes the caller's expressions inside that scope — silently replaced a
caller's `before` with the run's call count, and the prompt that reached the
model was built from a number the caller never mentioned. Every macro binding
with `=` carried the same trap, which made a library macro's private names part
of its public contract.

The rule is the one Scheme uses, and it costs no operator: a name the **body**
writes is renamed; a name arriving as an **argument** keeps the caller's
spelling. The renaming is invisible — the formatter, the mandala, the trace and
the record all show what was written, because a record full of machine-generated
names would cost more than the capture it prevents.

Two exemptions:

- **`it`** is never renamed, so an *anaphoric* macro still works — the one form
  whose contract is that a name crosses the boundary, where a caller writes
  `it` knowing the body will bind it.
- **Parameter names** are never renamed; a parameter is a substitution site, not
  a binding.

### `'` — quote (macro templates)

`'` marks a macro body as an output **template**: the quoted syntax is returned
by expansion instead of executing during it, and `,` (unquote) splices caller
syntax into it.

```rebis
(~ twice (work)
  '(-> ,work ,work))
```

`(twice "Inspect and improve this code.")` expands to the two-stage arrow with
the prompt duplicated, which then runs. Renders as `' quoted syntax`.

(There is no separate "data string" form. A text constant is just a macro whose
body is a prompt — `(~ topic () "the fall of Rome")` — because `$` interpolates
a macro's text without firing it; see `$` below.)

**A quote is also a VALUE.** Outside a macro body, `'A` answers with `A` as
syntax: a name can hold it, `$` can interpolate it, and calling that name runs
it.

```rebis
(= p '("hi") p)              answers ("hi") — nothing fires
($ "list=" '(1 2 3))         asks "list=(1 2 3)"
(= p '(-> "one" "two") (p))  RUNS the two-stage arrow
```

That last line is `eval`, and it needed no operator. Nothing fires to obtain a
quote: quoting is the operator that says *this is syntax, not work*, and holding
syntax is not work either.

**A quoted group is a LIST**, and the operators read it the way they read
everything else:

```rebis
($ '(1 2) '(3))        (1 2 3)   — append, with '() the identity
(^ '(1 2 3))           (3 2 1)   — reverse, still an involution
(+ 'tag '(a b))        ((tag a) (tag b))
|([count] '(4 9 2))|   3
|([empty] '())|        1
```

**`,` gathers where a name is bound and spreads where one is called.** One
meaning — *a list goes here* — and the position says which way it points:

```rebis
(~ std-first (a ,more) a)      ; gathers: `,more` takes what is left
(std-first '(7 8 9))           ; 7 — a gathering parameter asks for elements
|([sum] ,'(2 4 9))|            ; 15 — spread into a fold
```

A gathering parameter is written last and makes arity a floor. `car` and `cdr`
are two one-line library macros, not operators.

**`~` may omit its name.** `(~ (v) body)` is a value: `=` names it, a call site
runs it, and it applies directly in operator position like a Lisp lambda.

```rebis
(= f (~ (v) ($ "got " ,v)) (f "x"))
|((~ (n) |([product] ,n ,n)|) 5)|      25
```

A plain lambda carries no environment — its free names resolve where it is
applied. To **capture**, build it with a backtick: `` `(~ (v) ($ ,k v)) ``
fills `k` where the backtick runs, visibly.

**`[same]`, `[less]` and `[more]` compare text, free.** Previously
`([same] "a" "a")` fired both branches and answered `InvalidCondition`.

**`'()` is the empty list** — the one position where an empty group is legal.
Everywhere else it is still an error, because everywhere else it means nothing:
an empty composition has no forms to run and an empty fold has nothing to fold.
Quoted, it is data, and it is the base case a list recursion ends at.

**Text may fill a hole in syntax; text may never become structure.** A name
bound to text and called is an undefined macro, however much that text looks
like a program — and a model's answer is text. That is what keeps cost readable
with `eval` in the language: `Value::Syntax` has exactly three written
constructors, `'`, `` ` `` and `<>`, plus one earned one, `><`, which fires. A
backtick fills text holes with held text, never with operators. So the
prompts a run can produce stay bounded by what was written plus what was paid
for. The guarantee is enforced by which constructors exist, not by a rule you
have to remember.

Macros are looked up before bound names, so nothing written before this existed
changes meaning.

### `(' …)` — learned function (a block that learns to answer)

```rebis
(-> the-trade (' (-> "Judge this trade" "Check the judgement")))
```

`(' E)` — the quote **then whitespace** — makes the block `E` a function the
host can learn. While the host has nothing it trusts, `E` runs exactly as
written and the host is shown the argument (the routed input) and the answer.
Once it has learned, the host answers directly and `E` does not run at all: no
prompt fires, and the recalled answer flows on exactly as `E`'s would.

The function is named by `E`'s canonical source (`lf-` + a stable hash), so the
same block anywhere is the same function. Pass what varies as the **input**, not
inside the block's text. A host that learns nothing makes `(' E)` behave as `E`.
Renders as `(' ) learned function`. `('x y)` — quote attached — is unchanged: a
group whose first item is the quoted `x`. See the specification's *Learned
functions* and the host contract (`Oracle::try_recall`, `Oracle::observe`).

### `` ` `` — quasiquote (capture, visibly)

A backtick is a quote whose `,name` holes are filled **where it runs**, from
what those names are bound to there. Everything else about it is `'`: it fires
nothing, answers syntax, and `` `() `` is the empty list.

```rebis
(= k "Name the subsystem"
   (= probe `(~ (x) ($ "Investigate " ,k " for " x))
      (probe "timeouts")))
```

`probe` is a lambda that carries `k` with it — lexical capture — and the page
says so: every captured name is marked `,` exactly where it is used. There is no
hidden environment, which is why Rebis can have capture without giving up cost
readability.

- A hole bound to **syntax** splices as itself.
- A hole bound to **text** arrives as held text `'"…"` — text may fill a hole,
  and it never becomes structure.
- A hole that names nothing bound stays a hole, for a macro or the lambda's own
  parameters to fill later.
- A macro parameter fills a backtick at expansion:
  `` (~ asker (topic) `(~ (x) ($ ,topic ": " x))) `` answers a lambda.

`'` fills nothing, ever, so every program written before the backtick means what
it meant. Renders as `` ` ``.

### `'"…"` — held text

A quoted prompt is **held text**: a prompt that is not asked. Executed it
answers its characters; interpolated it contributes them without quotes; it
never fires. It is the element `?#` builds lists from and what a backtick fills
a text hole with, and it is how to write a literal string where a prompt would
otherwise fire:

```rebis
(-> '"the retry queue drops on restart" "Explain why this matters")
```

### `,` — unquote

Inside a quoted template, `,x` splices the caller's syntax for `x` — always a
complete parsed expression, never characters inside a prompt string. An
unquote in call-head position enables higher-order macros:

```rebis
(~ apply (worker value)
  '(,worker ,value))
```

Renders as `, unquote`.

### `$` — string composition

`($ A B …)` **interpolates** its operands into one string and yields that
string. It is pure text construction — nothing inside `$` fires or runs:

- a prompt contributes its characters;
- a symbol contributes its name (after substitution, a bound parameter's value);
- a macro call contributes its **expanded text** — it is *not* fired;
- a nested `$` contributes its assembled text;
- any other operand is a program, not a string, so it contributes nothing
  (a computed value reaches a prompt through `->`, not `$`).

It is an operator, not in-string interpolation — it never looks inside a quoted
string, so a `$` in a prompt (`"it cost $100"`) is literal. The assembled string
is itself a prompt in the position the `$` sits, so it fires there, once.

```rebis
(~ case (self rival)
  ($ "Make the case that " self " beats " rival "."))
```

Variables are macro parameters: `case` binds `self` and `rival`, and a call
supplies the values — reused freely, woven as text, with no extra model call:

```rebis
(["Deliver the verdict on the greater hip-hop legacy."]
  (case "Jay-Z" "Kanye West")
  (case "Kanye West" "Jay-Z"))
```

A text constant is just a macro whose body is a prompt; `$` weaves its text in
without firing it:

```rebis
(~ era () "the streaming era")
($ "Rank the rappers of " (era) ".")   ; one call — (era) is text here, not fired
```

Renders as `$ composition`.

### `?` — flashback (memory)

`(? A B …)` builds a **topic** exactly as `$` builds a string, then answers with
what the record already holds on that topic. No model fires. It is the only form
in the language that reads memory, and the only one that is free.

```rebis
("What broke the retry queue?"          ; establishes a finding — one call
 (-> (? "retry queue") propose-a-fix))  ; recalls it — no call
```

Recall is **topical, not addressed**. The topic's content tokens are broadened
one hop through the record's co-occurrence graph, and the lines they reach come
back strongest first (a term asked for outweighs one merely associated, 2:1),
newest breaking a tie, capped at eight lines **and at 1597 characters between
them** — the strongest line always comes back, cut and marked `…` if it exceeds
the budget alone. The character bound is the one that binds: a line is only
whatever a model put a newline after, so counting lines alone let a bulleted
answer buy slots from a terse one. So a flashback answers *what has this run
learned about X*, never *what did stage 3 return* — for an exact value from a
known place, use an arrow.

Two things it will not do, both in § "What recall cannot do" of the spec: it
cannot tell a claim from its negation (they share almost every token), and it
has no supersession, so a finding overturned later is still recalled at full
strength. Carry a refutation or a correction by arrow or binding, not by topic.

| you need | use |
| --- | --- |
| the previous stage's value, exactly | `->` |
| several values at once, for one step | `[M]` |
| whatever the run learned about a subject | `?` |

Four properties make it safe to sprinkle in:

- **it costs nothing** — zero model calls, so every other form keeps the
  property that one written occurrence is one execution. This is why `?` is a
  recall and not a binding operator: a name bound to a value would fire on
  first use and not after, and no macro's cost could be stated;
- **it does not grow the record** — the recalled text is never appended back, so
  recall cannot rank its own echo above the evidence;
- **it is evaluated where it sits** — two identical recalls answer differently
  when a stage between them added evidence, so memory accumulates during a run;
- **an unremembered topic answers `nothing`** — which does not flow and
  contributes no characters, so the program degrades to its memoryless form
  rather than to a claim about what was remembered.

Because recall is pure, it interpolates inside `$` — which is how a prompt gets
written around its own memory:

```rebis
($ "Given what we found: " (? "retry queue") " — now propose a fix.")
```

`?` is a fixed point of `^`: recall has no orientation to exchange. `?` is
structural punctuation, so it terminates a bare word; inside a quoted prompt
(`"does this hold?"`) it is ordinary text. See `std/memory` for the shapes built
on it, and `std/canon`'s `std-preface` and `std-substantive` for the two
phrasings they use.

Renders as `? flashback`.

### `?#` — items (a model's list, as a list)

`(?# A …)` interpolates its operands exactly as `$` does — nothing fires — and
reads the text for its **items**: the numbered or bulleted lines when it has any
(`1.` `1)` `(1)` `-` `*` `+` `•`), every non-blank line when it has none. An
unmarked line after an item continues it; prose before the first item is
dropped. It answers a **list of held text**:

```rebis
(= found "List the five likeliest causes, one per line"
   (= causes (?# found)
      (["Rank these by likelihood"] ,causes)))   ; one branch per cause
|([count] (?# found))|                           ; how many, for free
($ "Check each of: " (?# found))                 ; renumbered 1. 2. 3.
```

Each item answers its own text and never fires, so spreading causes into a
square costs exactly its mediator. `,(?# name)` spreads where it is written
when it reads a name or text; bind anything else with `=` first. Renders as
`?#`.

### `=` — binding (naming one answer)

`(= name A body)` runs `A` once, names its answer, and runs the body with that
name available. It is the only way to mention one answer more than once.

```rebis
(= finding (research "the retry queue")
   (("write the fix from " finding)
    ("write the test from " finding)))
```

Until this existed, that program fired the research twice — and got two
different answers, because a model is not a function. That is not only a cost:
it is why `std-stabilize` used to judge one draft and return another.

| you need | use |
| --- | --- |
| the previous stage's value, exactly | `->` |
| one exact answer, in several later places | `=` |
| whatever the run learned about a subject | `?` |
| what a later run should still know | `!` |

Four properties:

- **the value fires once**, where the binding is written, however often the name
  appears;
- **a name is free** — the invariant is "one occurrence of a *firing form* is
  one firing", and a name is not one. The lazy kind of binding, which fires on
  first use and not after, is what the language still refuses;
- **the value cannot see its own name** — `(= x (f x) …)` uses the enclosing
  `x`, so a binding is never accidentally recursive;
- **a declined value is reported, not fatal** — `UnboundValue`, and the body
  runs with the name standing for nothing, so it can test what came back.

A bound name also carries a **type**: whatever the value answered, checked
wherever the body uses it. `(= v (mk "q") (want v))` is refused when `mk`
answers a `Number` and `want` consumes a `Text`. This is unlike a macro
parameter, deliberately — a parameter is syntax substituted afresh at each
call site, so a disagreement between two of its uses is not the author's
mistake and is not reported; a `=` value runs once and has exactly one
type, so a disagreement is one.

A bound name interpolates inside `$` as its value, which is how a prompt is
written around an answer:

```rebis
(= draft "write it" ($ "Tighten this: " draft))
```

One trap, and it is silent: `^` inverts **syntax**, so `(^ n)` for a bound `n`
does nothing at all — the answer comes back unchanged. Invert the expression and
bind the result instead:

```rebis
(= n (^ (step v)) (judge n))      ; yes — the inverted step's answer
(= n (step v) (judge (^ n)))      ; no  — `^` has nothing to invert
```

`=` is structural punctuation, so it terminates a bare word; inside a quoted
prompt (`"a = b"`) it is ordinary text. Several body forms are one body, as
under `&`.

Renders as `=[name]`.

### `!` — dream (keeping)

`(! A)` runs `A`, answers exactly what `A` answered, and marks that answer to
outlive the run. `?` reads memory; `!` is the only form that writes it.

```rebis
(! (research "retry queues"))    ; this answer is still here tomorrow
(? "retry queues")               ; any later run recalls it
```

The thing it does *not* do is make an answer rememberable — every accepted
answer already enters the record as it is produced, which is exactly why a
flashback can recall what an earlier stage of the same program answered. What a
dream changes is what happens when the run ends. **Forgetting is the default**,
and it has to be: a memory that keeps every answer of every run forever is a
memory recall cannot find anything in, because `?` scores topical overlap and
every stale line makes the next recall noisier. `!` is how one answer opts out
of being forgotten.

| you need | use |
| --- | --- |
| what this run has learned | `?` — nothing to mark, it is already there |
| what tomorrow's run should still know | `(! A)` |
| a value from an exact place | `->` |

Four properties:

- **it costs nothing of its own** — `(! A)` is exactly as many model calls as
  `A`, so the "one occurrence, one firing" rule survives;
- **it is transparent** — the answer flows on unchanged, so `!` can be dropped
  anywhere without changing what a program computes, only what it keeps;
- **a declined answer is never kept** — `nothing`, in any case, and a body that
  answered nothing at all, leave the mark unexercised;
- **keeping is the host's word** — the runtime reports marked answers in
  `Orchestration::kept` and does nothing else with them. A host with no durable
  memory ignores the field, and the program still means the same thing.

It takes exactly one operand, because a dream keeps *its answer* and a form with
two operands has two. Group them to keep the group's answer:

```rebis
(! (("first finding") ("second finding")))
```

`(! A)` dualizes as `(! I(A))` under `^`: the mark has no orientation, its body
does. `!` is structural punctuation, so it terminates a bare word; inside a
quoted prompt (`"ship it!"`) it is ordinary text.

Renders as `! dream`.

### `<>` — source (the program itself)

`<>` is this program. Not a string of it — the program, as syntax. Rebis is
homoiconic, so `@` needs no rules of its own; what it means is decided by where
it sits:

```rebis
($ "Improve this program. Change one thing and say why: " <>)  ; its text
("work" <>)                                                    ; runs it again
```

- as a `$` or `?` operand it contributes its **text**, the way a macro
  contributes its expanded text without firing;
- in an executable position it **runs** — genuine self-application;
- inside a quote it is **syntax**, to splice like anything else.

Every program is a god program: self-knowledge is ambient and free. No call, no
extra prompt, no framing. A program that never writes `<>` is byte-for-byte
unchanged — the runtime still authors no prompt text of its own.

| you need | use |
| --- | --- |
| what this program IS | `<>` |
| what this run has learned | `?` |
| what a stage answered | `->` |

The text it gives is the **canonical** form — what the formatter prints and the
mandala draws, not the file's spacing.

`<>` is punctuation, not a name — two characters over the pair the arrows use.
It terminates a bare word (`x<>` is two things) and no program can bind it away.

**Running it has no base case.** `("work" <>)` re-enters the whole program, and
that is charged to the macro-expansion budget — the same budget a recursive
macro spends, because it is the same shape of unbounded re-entry. Bound it with
a gate the way you would bound any recursion.

**What it is not:** Kaos's God Agent both *sees* a run and *acts on* it —
pause, direct, revise. Only the sight is here. Authority needs the isolated
bridge and validated actions the supervisor has and a form inside the run
cannot: a supervisor inside what it supervises is a participant with a large
prompt. The **trace** is absent for a sharper reason — it holds every firing
inside every imaginary space, so a form that read it would turn speculation
into evidence and breach the one wall `{ }` exists to hold.

Renders as its own glyph, `<>`.

### `</>` — close (the program's exit)

`<>` opens the program again; `</>` closes it. `(</> A …)` runs its operands as a
group, and their answer becomes the answer of the **innermost enclosing `{ }`
space**, or of **the whole run** when there is none. Nothing written after it
inside that boundary runs.

```rebis
(= draft (%? (.) "Write the first draft")      ; what re-entry handed in, or a start
   (% (-> draft "Is this finished? 1 or 0")
      (</> draft)                              ; done: leave with it
      (-> draft "Improve it once" <>)))        ; not done: go round, carrying it
```

`(.)` answers the input the program was re-entered with; on the first pass
there is none, so `%?` supplies the draft. Every later pass carries the last
improvement in and the close carries the finished one out — a loop with state
and an exit, and no recursive macro.

- `(</>)` closes with nothing — a stop, not an answer.
- A close inside a macro closes the **caller's** boundary; macros expand in
  place, so a library can offer an early exit.
- A close inside a square branch ends the square: siblings already in flight
  finish, their answers are discarded, and the first close in source order wins.
- A `{ }` catches every close inside it and its own continuation runs, so
  `{… (</> found) …}` is an early return from an exploration.

It fires nothing of its own, so it can only **lower** what a program spends:
the checker's cost floor stops counting at a form that may close, and cost read
off the page stays an upper bound. It is not authority — a run finishing itself
directs nothing outside itself. Renders as `</>`, and the canvas draws a circle
wearing it.

### `>< ` — meta (a prompt whose answer is a program)

`(>< A B …)` builds a prompt from its operands the way `$` does, fires it once,
and **parses the answer as Rebis**. What comes back is a program.

```rebis
(>< "Write a Rebis program that reviews this diff in two stages.")
```

**Generating and running are one act.** `><` must fire a model to have anything
at all, so under `$` it obeys the rule every executable form obeys — nothing
inside `$` fires or runs — and contributes nothing. There is no way to get the
generated source without running it.

To review a program before it costs anything, ask for Rebis source with an
**ordinary prompt**: that is text, it interpolates and flows normally, and a
host can run it through `&`. Writing and running stay separate there; `><` is
the form that does both at once.

The generated program runs in the **live** definition scope, so it may call the
macros you defined or imported — expansion is interleaved with execution, not a
pass that already finished.

| you need | use |
| --- | --- |
| what this program IS | `<>` |
| what the next program should be | `><` |

**Text that is not a program is a diagnostic**, carrying what was written —
never a silent skip, because a generator that wrote nonsense and one that
declined are different runs.

**It is charged to the macro-expansion budget**, like `<>` and a recursive
macro. Same reason: structure that was not written down.

**Cost stops being readable here.** Everywhere else one written prompt is one
firing; what a generated program costs cannot be read from the program that
generated it. The budget is a bound, not a prediction.

**And an answer stops being only data.** Under `><`, what a model wrote is
executed. If a program reads untrusted material — `(&: …)`, `(&)`, a page a
tool agent fetched — and routes it toward a `><`, that material has a say in
what runs. Execution is *positional*, so this is yours to place: inside `{ }`
it leaves no evidence, behind a gate it runs only if something accepted it,
interpolated it is text you can send out for review.

**What it cannot do:** quote and unquote compose syntax written in the source,
and Rebis has no destructuring, so a generated program cannot be taken apart
and rebuilt. Macro work here means *wrapping the generator*, not transforming
its output.

**Choosing the context:** a leading `:minimal` or `:full` operand picks what
authoring context this firing gets — `:minimal` names only the core
executable forms and says nothing about generated subsystems, self-healing,
or self-rewrite; `:full`, or no marker at all, is the complete context every
`><` has always had. Neither name is itself interpolated into the request.

```rebis
(>< :minimal "Write a two-stage program: work it out, then check it.")
```

Reach for `:minimal` when the firing only needs the small vocabulary — a
short arrow, a mediator — and the full context would be unused reading at
best and, at worst, vocabulary for a bigger job than the one asked.

A quoted list of prompts, each naming one form, names exactly which forms
instead of picking a preset size — `'("->" "%")` builds a context from only
the arrow's and the gate's own explanations, in the order named, unrelated
names simply absent. A lone name may be quoted by itself, `'("->")`. A name
that does not match anything is skipped, not refused.

Renders as a circle wearing `><`.

It is an ordinary expression, so it may fill a mediator's bracket like any
other — see "A generative mediator" above, under the mediator square.

### `| |` — the numeric plane

The other pole. Inside it the values are quantities, and every operator means
what its abstract sense becomes when applied to one.

```rebis
|($ 2 3)|              5
|([sum] 1 2 3)|        6
|($ 10 (^ 3))|         7      — `^` is the inverse, so subtraction needs no glyph
|(/ 9 38)|             2      — `/` is the regime: 38 mod 9
|([less] 2 3)|         1      — comparisons answer the protocol `%` reads
```

**It costs nothing.** Nothing inside fires, so a program that counts, folds,
compares and reduces spends no model calls doing it. You can see the boundary,
so cost stays readable off the page.

| operator | here |
|---|---|
| `$` | addition — the monoid operation of this plane |
| `[M]` | fold: `[sum]` `[product]` `[max]` `[min]`, and the crossings |
| `^` | negation, and still an involution — a half turn |
| `i` | the quarter turn, whose square is `^1` |
| `/` | the regime — modulus |
| `+` | framing — the shift reaches every quantity written inside |
| `%` | unchanged: a comparison answers `0` or `1` |
| `=` `?` `!` `->` `~` | as they read elsewhere, over quantities |

**`+` frames here too, and framing has never applied to a result.** It reaches
each thing inside, and the answer is whatever that then makes:

```rebis
|(+ 10 ([sum] 1 2 3))|         36 — 11 + 12 + 13, not 16
|(+ (^ 5) ([sum] 3 5 7))|      0  — a sample centred on its mean
```

Shifting the answer once is `$`, which already exists and needed no second
operator. Two rules follow from framing being *written*:

- **A name is not a literal.** It stands for a quantity settled elsewhere, so
  `|(+ 10 (= x 5 ($ x x)))|` is `30` — the `5` takes the shift once, where it
  is written, and both uses of `x` read what it settled to. A measure of the
  run is read rather than written, so `|(+ 10 ([calls] <>))|` is untouched too.
- **Framings accumulate but do not compound.** An inner `+` adds to the outer
  one, and its own quantity is read *outside* the framings in scope — so
  `|(+ 2 (+ 3 …))|` shifts each leaf by five, not seven. The text plane says
  the same: a framing is interpolated, not fired, so it never sees the framing
  around it.

What `+` will **not** do is apply a function to each element. A framing shifts;
squaring each deviation is not a shift. Variance over an n-element sample still
has to be written out.

**Quantities are exact.** Integers and rationals, never floats — `|($ 1/3 1/3
1/3)|` is `1`, not `0.9999999999999999`. Overflow and division by zero are
diagnostics rather than silently wrong numbers.

**`i` is the quarter turn.** `^` negates, and negating twice is the original — so
`^` is a *half* turn of the plane, and `i` is the quantity whose square is it:

```rebis
|([product] i i)|                        -1       — the reason it exists
|($ 2 ([product] 3 i))|                  2+3i
|([product] ($ 2 ([product] 3 i)) i)|    -3+2i    — a quarter turn applied
|([reciprocal] ($ 1 i))|                 1/2-1/2i — exact, through the conjugate
|([conjugate] ($ 2 ([product] 3 i)))|    2-3i
|([flat] ($ 2 ([product] 3 i)))|         2
|([turned] ($ 2 ([product] 3 i)))|       3        — how far, as a flat quantity
|([norm] ($ 3 ([product] 4 i)))|         25       — a² + b², always exact
|([abs] ($ 3 ([product] 4 i)))|          5
```

There is no new operator, because the ones it needs were already here: `$`
assembles and `[product]` multiplies, so `($ 2 ([product] 3 i))` is `2+3i` out of
glyphs nobody had to add. `i` is a numeral like `42` and `3/4` — and a *bound*
name is still looked up first, so a program with its own `i` is unaffected, and a
word that merely ends in the unit (`pi`, `std-i`) is a word.

Four things follow:

- **A flat quantity is unchanged in every respect.** The turn is invisible until
  there is one. A turned part that cancels prints as a plain number rather than
  one with `+0i` after it, and every program written before the turn answers what
  it always did.
- **Exact or refused, as everywhere else here.** Division goes through the
  conjugate, so a turned denominator becomes flat and nothing is approximated. A
  magnitude is the square root of the norm and is usually irrational — `[abs]`
  gives it when it is exact and otherwise names `[norm]`, which always is. Same
  rule as `[round]`: no precision the caller did not ask for.
- **What has no order says so.** No arrangement of the turned quantities
  respects multiplication, so `[less]`, `[more]`, `[max]`, `[min]` and `/` are
  diagnostics on one. Answering `0` would be a wrong answer in the shape of a
  right one, and `%` reads `0` — a branch would be taken on it. `[same]` is
  structural and reads a turn as readily as a number.
- **`2+3i` is the crossing, not the source form.** `+` is an operator in a
  program, so a literal is written with `$`; the joined form is what a quantity
  prints as when it crosses into text, and it reads back in — which is what keeps
  `(= z |($ 2 ([product] 3 i))| |([norm] z)|)` working.

This is not the imaginary space of `{ }`, which is a modality of memory and
shares nothing with it but a word mathematics chose badly.

**A quoted list is many quantities** — an *extent*. `'(1 2 3)` is a vector,
`'('(1 2) '(3 4))` is a matrix, and the quote is what tells either from
`(1 2 3)`, which is a group answering its last. Every operator already here
means over many what it meant over one:

```rebis
|($ '(1 2) '(3 4))|                        (4 6)     — the monoid, with a shape
|(^ '(1 2))|                               (-1 -2)   — still an involution
|(+ 10 '(1 2))|                            (11 12)   — a framing reaches leaves
|([product] 3 '(1 2))|                     (3 6)     — scaling
|([product] '(1 2) '(3 4))|                11        — the inner product
|([product] '('(1 2) '(3 4)) '(1 1))|      (3 7)     — an image
|([product] '('(1 2) '(3 4)) '('(0 1) '(1 0)))|  ('(2 1) '(4 3))  — composed
|([sum] '(2 4 9))|                         15        — one extent is a many
|([sum] '(1 2) '(3 4))|                    (4 6)     — two are two
|([count] '('(1 2) '(3 4)))|               2         — rows
|([norm] '(3 4))|                          25        — always exact
|([abs] '(3 4))|                           5         — when its root is
```

and five mediations name what arrangement has that arithmetic does not:

```rebis
|([transpose] '('(1 2 3) '(4 5 6)))|       ('(1 4) '(2 5) '(3 6))
|([determinant] '('(1 2) '(3 4)))|         -2        — exactly, or exactly not
|([rank] '('(1 2) '(2 4)))|                1         — independent rows
|([solve] '('(2 1) '(1 3)) '(5 10))|       (1 3)     — a·x = b, exactly
|([identity] 3)|                           ('(1 0 0) '(0 1 0) '(0 0 1))
|([reciprocal] '('(1 2) '(3 4)))|          ('(-2 1) '(3/2 -1/2))  — the inverse
|([root] 16)|                              4         — exact, or refused
```

Five things follow:

- **`[product]` is the product, whichever one the shapes mean** — scale, inner
  product, image, composition. One operation of which the plane previously knew
  only the one-by-one case, which is why `[reciprocal]`, still its inverse, is
  the matrix inverse.
- **Addition needs agreeing shapes and multiplication does not.** That is the
  subject's own asymmetry: scaling belongs to a vector space and shifting does
  not. `(+ 10 '(1 2))` is how you shift, and it is the framing that was already
  there.
- **A fold given one extent converges what it holds.** `([sum] '(2 4 9))` is
  `15`; `([sum] m)` over a matrix converges its rows and answers a vector.
- **What needs one quantity refuses many** — a gate, a regime, a framing's
  shift, an order — rather than reading the first entry. `[same]` is
  structural and reads an extent as readily as a number.
- **An extent crosses out as the list it is**, so `,` spreads it, a parameter
  list destructures it, and a name bound to it reads back in as itself.

Everything is exact, which is the point: a determinant is exactly zero or
exactly not, and a solved system is the answer rather than a residual. What has
no exact answer says so — an irrational size, an eigenvalue — rather than
rounding at a precision nobody chose. `std/linear` is the vocabulary on top: a
trace, a cross product, projections, least squares, exact rotations, and the
predicates a gate reads.

**Text becomes quantity only through a crossing**, and the crossing is a
mediator because that is what `Rebis` says a crossing is:

```rebis
|([gematria] "the parser")|    a numeric reading of text
|([length] "abc")|             3
|([lines] (? parser))|         how much the record holds
|([calls] <>)|                 how many model calls this run has made
|([atoms] <>)|                 how large this program is
|([count] 4 9 2)|              3 — how many branches, without reading them
|([abs] ($ 3 (^ 10)))|         7
|([round] value 100)|          the nearest quantity with a denominator ≤ 100
```

Tree observations use `[context-count]`, `[context-tokens]`, `[context-charge]`,
`[context-charges]` and `[context-spans]` with one bound tree or pure selection.
They read complete node metadata and share the context traversal budget with
operand evaluation; no model calls occur. See [STD_CONTEXT](STD_CONTEXT.md) for
empty selections, overlapping spans, scope capture and the standard wrappers.
`[calls]` counts oracle starts, including refusal/failure, and excludes free steps.

`[count]` is the one measure a fold cannot give you: `[sum]` over a sample is
the total, and a mean needs the size as well. With no variadic macros a caller
would otherwise write the size in by hand and be wrong the moment the sample
changed.

`[round]` is how you get back down. Quantities are exact, and exactness
compounds — Newton's method on nine converges to a value that *is* three to
eleven figures and prints as a ratio of eleven-digit integers. The grid is
named by the caller, never chosen by the plane; a silent rounding at a
precision nobody picked would put an unstated assumption inside every answer.
It gives the *best* rational on the grid rather than merely a near one: for π,
`10` gives `22/7` and `99` gives `311/99`.

A bare prompt inside the plane is refused, not given a default reading — which
reading you want is a decision, and the runtime does not make it for you.

**`-` exists here and nowhere else.** It is an ordinary word character in the
text plane, where nearly every library macro name is hyphenated. Inside the
boundary there are no macro names, so the glyph is free — and it turns out not
to be needed anyway.

**The planes compose** because a quantity crossing out is its decimal form and a
numeral crossing back in reads as itself:

```rebis
(= n |($ 2 3)| |($ n 1)|)      6
```

and a quantity written into a prompt is the crossing back out — the mediators
carry text in, this is the only way a computed number reaches what gets asked:

```rebis
($ "keep it under " |([product] 2 3)| " lines")     keep it under 6 lines
```

Nothing fires, so this costs no call — the same reason `?` and `&:` interpolate.
A form that will not read as a quantity contributes nothing and reports why,
rather than stopping the run.

**Arithmetic emerges rather than being enumerated.** Addition is the plane's
own; every level above it is a fold of the one below, so a single higher-order
macro reaches all of them — see `std/measure`'s `std-fold-times`.

Renders as a boundary at the opposite pole; selected on the canvas, it is red.

**Where you write `<>` decides whether it runs.** In an interpolation it
contributes the program's text and fires nothing:

```rebis
($ "This is a Rebis program. Say what it does.\n\n" <>)     one call
```

In a position that RUNS — an arrow's input, a square's branch, a tail — it
re-enters the whole program, which is the point of the operator and also the
trap:

```rebis
(-> <> "Say what it does.")     runs the program, which runs this, which …
```

The runtime stops that at a nesting depth the host sets and says so, rather
than running out of stack. Under kaos that depth is in the thousands; the
language's own default is deliberately small, because a library cannot know how
much stack it was given. But the diagnostic is the second-best outcome; the first
is writing the reading you meant. `source/self` got this wrong in five macros,
each documenting one call and costing forty-seven.

**`'<>` is the program as data.** `<>` alone runs — that is what makes a
self-driving loop work — so the three readings are *here is my text* (`$`),
*here I am* (`'<>`), and *run me* (`<>`):

```rebis
(= me '<> ($ "I am " me))    one firing; reading yourself is free
```

### `*` — supersede (correcting the record)

`(* topic A)` runs `A`, answers what `A` answered, and buries what the record
held on that topic in between.

```rebis
(* "retry queue" (-> new-evidence "Restate what we now believe."))
```

Afterwards `(? "retry queue")` returns the correction and not the thing it
corrected. Without it, a run that changes its mind holds both beliefs: the
record has no supersession, and only *ties* break toward the newer line, so an
overturned finding keeps winning recalls it should have lost.

| you need | use |
| --- | --- |
| what this run has learned | `?` |
| this answer kept past the run | `!` |
| this answer to REPLACE what came before | `*` |

Five things to know:

- **It is a tombstone, not a deletion.** Ids stay stable, append order stays
  intact, and the buried text is still in the trace — invisible to memory,
  visible in the account.
- **It never buries its own correction.** Only lines older than the form are
  eligible.
- **The topic is not broadened.** Direct token matches only, so a supersession
  about the parser cannot bury the tokenizer for co-occurring. A near-miss may
  survive; that is the safer failure.
- **A declined answer buries nothing** — otherwise a failed correction would
  leave you with no belief at all.
- **What it buried is reported**, with the text. The only operation that makes
  evidence unreachable does not do it quietly.

Inside `{ }` it needs no special rule: the record is already a clone.

Renders as a circle wearing `*`.

### `@` — invariant (a rule across every arrow)

`(@ check A)` applies `check` to every arrow inside `A`. After each stage the
check sees both sides as `RESULT 1` and `RESULT 2` — the same transport a
square uses — and must answer with exactly one `0`-or-`1` token, the same
reading `%` uses.

```rebis
(@ balanced (-> molecule (add-group) (protect) (couple)))
```

Every `->` in there is checked. Break the rule at the second step and the run
says which edge, instead of producing a plausible wrong answer three stages
later.

It scopes like `+` — the whole subtree, any depth, arrows inside macros the
body calls. But `+` **modifies** what is asked and is free, while `@`
**inserts a call** at every arrow and can stop the run. The symmetry is in the
scoping, not the cost.

**It cannot be a macro**, and that is why it exists: a macro wraps a form, but
cannot reach into a chain the caller wrote and instrument the arrows between its
stages.

- **A refusal stops the scope** — the rest of the `@` is skipped and it answers
  nothing. An invariant that carried on would be a comment that costs a call.
- **Invariants do not apply inside their own check**, or checking an edge would
  check the check's edges forever.
- **Neither `0` nor `1` is the failure `%` reports** — a rule that answered prose
  decided nothing.
- **Cost is one check per arrow.** With a model judge that is a call per edge;
  through `std/seam`'s port it is free, which is the shape a mechanical
  invariant wants. No arrows, no cost.

Renders as a circle wearing `@`.

### `{ }` — imaginary space (work that leaves no evidence)

`{A B …}` is a group in every respect but one: what happens inside it does not
become evidence. The operands run in source order, the last one's answer is the
space's answer, and **only that answer is remembered**.

```rebis
(= chosen {([pick-the-cheapest-route]
             (plan "via the queue")
             (plan "via the cache")
             (plan "via the index"))}
   (write-up chosen))
```

Three plans are drawn up and one is picked. Afterwards the record holds the
chosen plan and nothing about the two that lost — so `(? "the route")` later in
the run recalls a decision, not a debate.

Without the braces all three plans are evidence, and a flashback on the subject
returns the losers ranked against the winner, competing for the same eight
lines. That is the problem the form exists for: **a program that explores
should not have to remember the exploration.**

| you need | use |
| --- | --- |
| this answer kept past the run | `!` |
| this answer kept for the run | nothing — that is the default |
| this answer and nothing that produced it | `{ }` |
| this answer kept for the next exploration only | `!` inside `{ }` |

Five things to know:

- **It is free.** `{A}` costs exactly what `A` costs. The boundary fires
  nothing, like `!` and `?`.
- **It remembers itself while it runs.** A flashback inside a space reaches what
  that space's own earlier stages answered, so `std-arc` and every other
  memory-carrying shape works inside one. Isolation is from the outside.
- **A dream inside keeps for the plane.** `(! A)` under a brace never reaches
  the run — you do not get to keep a promise you made in a dream — but it does
  reach the **imaginary store**, which every later space reads. That is what
  lets a search remember its own dead ends without putting them in the record:

  ```rebis
  ({(! "Try the first route and report what failed.")}
   {(-> (? route) "Try again, avoiding what is already known to fail.")})
  ```

  The second space recalls the first space's mark, for free, and the record
  ends up holding neither attempt. Marks commit when a space closes, so a space
  cannot read its own mark back and count it twice. To keep something past the
  *run*, put the dream outside: `(! { … })` marks the crossing.
- **Nesting is relative.** An inner space's answer becomes real to the space
  around it, not to the run. Only the outermost crossing reaches the record.
- **The trace still shows everything.** A space hides work from *memory*, never
  from the run's own account of itself.

`{ }` is untouched by `^`: the dual recurses through it and swaps the arrows
inside, so a route written in a space still inverts and `(^ (^ E))` is still
`E`. Modality is not orientation.

`{}` with nothing in it is a syntax error — there is nothing to imagine.

**What it does not do:** a space isolates the record, not the world. If a host
lets prompts edit files or run commands, a space does not undo them. What
happened inside is not remembered; whether it also un-happened is the host's
word.

Renders as a box whose four sides are each drawn as a brace.

### `&` and `&:` — obtaining

`(&)` obtains a value from outside. `(&: "source")` obtains one the program
named. Both are expressions — no body, no name, placeable anywhere:

```rebis
(-> (&) "Summarize what was just handed to you.")
(-> (&: "./failing.log") "What broke?")
```

Naming it is `=`'s job and framing with it is `+`'s, which is why there are no
port names:

```rebis
(= brief (&)                                   ; ask, and call it brief
   (-> brief "Draft a plan from this."))

(= spec (&: "./spec.md")                       ; load, name, and frame with it
   (+ spec (audit-security) (audit-cost)))
```

**`&` blocks; `&:` does not.** A bare obtain has no source, so the host chooses
one and may wait — that is what makes `&` "stop until it receives input". A
named one is available immediately or not at all.

**A host grants file access by writing the method.** `Inlet::load` defaults to
nothing, so a program may *name* a file but cannot open one. Kaos resolves the
name under the run's own directory and refuses anything that climbs out of it,
because a Rebis program is a thing people share.

**Pictures come back as attachments.** A text file's value is its contents; an
image's value is its *name*, with the bytes travelling beside the prompt rather
than described into it. They reach a model where a `+` puts them in scope.

Neither fires a model. Both appear in the trace, and the obtained value enters
the record like any accepted answer. Nothing obtained is diagnosed and the
program continues.

Renders as `&[input]` and `&:[load]`.

### `+` — framing

`(+ context body)` puts `context` in front of every prompt in `body`:

```rebis
(+ (&: "./CONTEXT.md")

   (# std/memory)
   (~ diagnose (topic) (-> topic "Find the cause."))
   (std-arc the-retry-queue diagnose repair))
```

A prompt inside receives the framing, then its own text, then its `INPUT:`.

| | |
|---|---|
| costs | nothing — the context interpolates like `$` and fires nothing |
| read | once, where the `+` is written, not once per prompt |
| nesting | **accumulates**, outermost first — nesting is narrowing |
| the record | untouched: framing is not evidence, and would drown recall |

Global framing is `+` at the outermost level. There is no "from here on" form
on purpose: every scope here is a boundary, and a context that applied to the
rest of a file would be a scope with no shape on the canvas.

```rebis
(+ (&: "./CONTEXT.md")
   (audit-the-whole-thing)
   (+ (&: "./payments/INVARIANTS.md")     ; narrower: sees both
      (audit-payments)
      (audit-refunds)))
```

Renders as `+[context]`.

### `(f arg …)` — macro call, including higher-order

Calling a macro substitutes and executes its expansion. A named macro symbol
can itself be an argument and be invoked through a parameter in call-head
position — separating orchestration topology from worker strategy:

```rebis
(
  (~ apply-to-both (worker left right)
    (["Combine both worker results"]
      (worker left)
      (worker right)))
  (~ investigate (task)
    (-> task "Find the root cause" "Propose a safe fix"))
  (apply-to-both
    investigate
    "Inspect the parser failure"
    "Inspect the tokenizer regression"))
```

A parameter in call-head position may also be bound to an anonymous macro
**value** (see "`~` with no name — anonymous abstraction" above) rather than
a bare symbol, and is applied directly with no special syntax required —
`(apply-to-both (~ (task) (-> task "check it")) "a" "b")` works exactly like
passing `investigate` above. Passing a macro *value* (as opposed to a bare
name) into call-head position *inside a quoted body* — `'(,worker ,x)` — is a
distinct, older idiom the standard library's own higher-order kernel is built
on (`std/flow.rebis`, `std/list.rebis`'s `std-map`); it still works and is
unaffected by the direct-application case just described.

Rebis has named macro symbols and anonymous abstractions as arguments, but
**no** closures, currying, partial application, mutable variables, or pattern
matching (see "Scope discipline" above).

### An operator as a value

Everything above passes a *macro* into call-head position. Operators
themselves (`->`, `<-`, `%`, `$`, `><`, `?`, `!`, `*`, `@`, `^`) can too — a
bare, unquoted glyph is a value in an ordinary operand position, exactly the
way a bare macro name already was:

```rebis
(
  (~ combine (op a b) (op a b))
  (combine -> "Draft the migration" "Review it for safety"))
```

`op` substitutes to the glyph structurally, no different from substituting a
macro name — and `(op a b)`, once `op` is `->`, is `(-> a b)`: identical
cost, identical arity checking, identical diagnostics, decided at expansion
time instead of parse time. This only changes *item* position — `(-> a b)`
written directly is completely unaffected; `parse_group` still claims the
token immediately after `(` before a bare-glyph reading is ever considered,
so a written operator form parses exactly as it always has.

Only the same "run these operands" combinators accept this reading —
`->`/`<-` (two or more operands, folded left-to-right as a written chain
would be), `%` (exactly three), `$`/`><`/`?` (one or more), `!`/`^` (exactly
one), `*`/`@` (a topic/rule plus the body it applies to), `.` (exactly
zero). Deliberately
excluded: `[]` (the mediator square) has no single token to mean "the form,
unapplied" — but needs no such path anyway, since its mediator slot is
already a full expression, so `([m] a b)` with `m` bound to any value,
including an anonymous macro, already works with no gap to close. `=`, `~`,
`#`, `+` are binding/definitional forms that do not fit a flat operand list —
the same reasoning "Scope discipline" gives for leaving closures unbuilt —
and `~` in particular already has its own complete first-class-value story:
`(~ (params) body)` is an anonymous macro, already a value, with no grammar
change needed.

### `(.)` — the free identity

`(.)` fires nothing and answers with exactly whatever it was handed as
input, unchanged — `None` included, not an empty string, so an identity at
the head of a chain with nothing before it stays a true absence rather than
a real, if empty, value. It is `->`'s neutral element: `(-> a .) ≡ a` and
`(-> . a) ≡ a` for every `a`, proven in `docs/ALGEBRA.md`. `.` is reserved
the same way `operate` is (see just below): it cannot be redefined with `~`
or rebound with `=`.

A mediator square's non-symbol mediator runs with the branches' own reports
as its INPUT, so `[(.)]` is a mediator that gathers every branch's answer
and passes it on unchanged, at zero cost — no model call, no judgement —
which is how `src/std/parallel.rebis`'s `std-reduced` threads a square's
whole gather forward through `->` for free.

### `(_ f DOMAIN CODOMAIN [MAX [FIRES]])` — declaring a morphism's promise and its price

`_` declares that macro `f` consumes `DOMAIN` and answers `CODOMAIN`. It is
read by `typecheck` (`rebis_lang::typecheck`, or `kaos rebis check` /
`rebis typecheck` from a shell), which walks every `->`/`<-` composition and
`[]` product `f` appears in and reports a diagnostic wherever the declared
objects do not line up — and it is **enforced**: `orchestrate` calls
`typecheck` before running anything, and a program whose own declarations
disagree is refused before model execution. Undeclared macros are inferred,
and `__` terms are checked even without `_` declarations. Static checking
uses bounded local work and makes no model call. For strict import validation,
use `kaos rebis check`; `rebis check` only parses, and standalone
`rebis typecheck` uses best-effort import resolution (see [HOSTS](HOSTS.md#offline-type-checking)).

```rebis
(_ classify Incident Severity)
(_ triage Severity Plan)
(~ classify (report) (-> report "What severity is this?"))
(~ triage () "What is the response plan?")

(-> (classify "disk full on db-3") (triage))
```

`DOMAIN`/`CODOMAIN` are not a separate type language — they are ordinary
Rebis expressions, read recursively:

| Written | Means |
|---|---|
| `A` | a plain object — the leaf case |
| `(-> A B)` | the type of a **morphism itself**, from `A` to `B` — for a parameter or answer that IS a macro, passed by name, not a value |
| `([Tag] A B)` | a tagged product — `[]`'s own shape, reused: a mediator declared this way is checked branch-by-branch against `A`, `B` |
| `(* Tag A)` | `A`, marked by `Tag` — `*`'s reading, reused for "this object, qualified" |
| `(.. (* X A) (* Y B))` | an n-ary tagged sum with distinct, order-independent tags; `%` checks branch agreement, not tag coverage |
| `(? A)` | a generic variable, scoped to this declaration, fresh at uses and rigid in its definition |
| `0` / `1` | empty sum / unit product |

These nest freely — `(_ route (-> Incident ([Escalation] Severity Owner))
Plan)` is one declaration, checked in full. `.` is polymorphic: `(-> a .)`
and `(-> . a)` both equal `a`, so `.` composes with any declared object
without itself being declared. See `docs/CATEGORY.md` and
`paper/category-paper.md` for the categorical grounding, real-notation
diagnostics, and worked examples up to five constructors deep.

**Two** operands instead of three declares a **type alias** rather than a
morphism: `(_ CodedCase (* Coded ([Case] Narrative Term)))` makes
`CodedCase` stand for that object anywhere a type is read. Aliases are
transparent — the alias and the type it names are the same object, so they
compose interchangeably — they nest, including through arrows, and
diagnostics fold back through them at every depth. A self-referential alias
is refused. See `docs/CATEGORY.md`'s "Naming a type".

A macro with **no** `_` line is not invisible: the checker infers a
signature for it from its own body, solving macros in dependency order
(callees before callers) so source order does not decide the outcome, and
generalizing the result exactly as it generalizes a declared `(? …)`
generic. `rebis typecheck` prints every signature it solved, marking an
inferred one with `?`.

**Parameters are typed.** A macro with one parameter has it bound to the
macro's whole domain, so using it inside the body infers what the macro
consumes. A macro with several parameters has them bound positionally
against a product domain of matching arity — `(_ f ([Args] A B) C)` with
`(~ f (x y) ...)` binds `x:A` and `y:B` — and call sites are checked the
same way, naming the position that disagrees. A parameter passed bare to
two stages that consume different objects is not an error: a parameter is
syntax substituted per call site, so the first use solves the domain and a
real disagreement surfaces at the composition that owns it.

**Cost is part of the type.** Every expression also carries a provable
*floor* on the model calls it cannot avoid firing: `(.)` is free, a prompt
costs one, `->` sums its stages, a `[]` product **sums** its branches
because every branch runs, and a `%` coproduct **mins** them because
exactly one does. A macro **call** costs whatever its expansion costs —
the callee's body with the arguments substituted — because Rebis
substitutes rather than evaluates, so an argument has no price of its own
and where its parameter sits decides it: unmentioned it never runs, inside
a `$` it becomes text and still does not fire. A fifth operand declares a
ceiling on that floor —
`(_ pipeline Repo Verdict * 4)`, where `*` skips the character ceiling
— and a program whose structure already guarantees more calls than it
promised is refused before making the first. See `docs/CATEGORY.md`'s
"The enrichment".

Two further checks come from the same table. A `(? A)` in a declaration
is **rigid** while `f`'s own body is checked — it promised to work for
every object a caller might choose, so the body may pick none — and a
call's **argument count** must be one `apply` can bind: exactly the
parameter count, or at least the parameters before a gathering `,rest`. A
spread (`,name` on something that is not one of the body's parameters) is
exempt from both, because it hands over a list whose length is not
knowable here.

`_` is reserved the same way `operate` and `.` are: it cannot be redefined
with `~` or rebound with `=`. Left inside a program that passes its check,
`(_ ...)` is genuinely inert at run time — it expands to the free identity,
firing and costing nothing.

An optional fourth operand, a bare unsigned integer, declares a character
ceiling on `f`'s own answer: `(_ headline Report Summary 80)`. Unlike
`DOMAIN`/`CODOMAIN`, this cannot be checked by `typecheck` — an answer's
length is not knowable before the answer exists — so it is checked at
*run* time, once `f`'s call resolves to a value. Within budget, nothing
changes; over budget, the answer becomes nothing (the same "declined"
reading an unbound `=` value gets) and `RuntimeDiagnostic::OverBudget`
reports the name, the declared ceiling, and the actual length — never a
silent truncation. A three-operand declaration is never budget-checked,
and a fourth operand that is not a bare unsigned integer is **refused**
with a diagnostic — it used to be dropped in silence, which left the
program running with no ceiling while its author believed one was being
enforced. Every malformed `_` is now reported rather than ignored: a wrong
operand count, a target that is not a bare name, a domain or codomain that
is not a type, and a ceiling too large for its counter. See `docs/CATEGORY.md`'s "A fourth
operand" section, and `std/assurance.rebis`'s `std-bounded` for the
*retry*-instead-of-*decline* alternative when a caller wants a shorter
answer rather than a refused one.

### `(operate "name" a b …)` — an operator by name, when the name is text

The bare-glyph reading above is for an operator named directly in source.
`operate` is the complementary case: the name arrived as *text* — recalled
from memory, read from a loaded source, or a model's own generated answer —
and needs interpreting as an operator choice rather than substituted as one.
The mechanics are the same underneath (`combine`'s body could equally be
`(operate op a b)`, called as `(combine "->" a b)`), and the same arity rules
and exclusions apply. A name `operate` does not recognize, or an operand
count that does not fit the name given, is a typed `InvalidOperate`
diagnostic — never a panic and never a silent no-op.

`operate` is a reserved name: it cannot be redefined with `~` or rebound
with `=`, the same restriction `#` carries.

### `#` — module import (hypersigils)

`(# name)` imports a definition-only module: its top-level `~` definitions
join the containing lexical scope; nested imports re-export. Imports never
execute prompts, and module source is cached for the run. The host resolves
the symbolic name — Kaos maps `name` to the saved hypersigil
`~/.kaos/sigils/name.rebis` (`/sigil save name`); qualified paths like
`std/loops` are valid. A resolver may also treat a name as a folder by returning
a definition-only module of child imports. Kaos does this recursively for
saved-sigil folders, while the core resolves `(# std)` to all sixteen embedded
standard-library modules. An exact module takes precedence over a same-named
folder. Cycles, missing modules, executable module bodies, and the 64-module
bound produce typed diagnostics.

```rebis
(
  (# engineering)
  (repair "Fix the cancellation lifecycle"))
```

A module is one `~` definition or a group containing only definitions and
nested imports.

### `nothing` — the refusal word

Not a token but a protocol convention: an oracle answering exactly `nothing`
(case-insensitive) — or not answering — is a refusal. Refusals stay visible in
the firing trace but are dropped by arrows and mediators; they are never
forwarded as answers. A provider failure (auth, transport, timeout) is **not**
a refusal — it surfaces as a typed diagnostic instead.

---

## The value path

Every form has a defined result, which is what `output` follows and what an
enclosing arrow or square consumes:

| Form | Value |
|---|---|
| `"prompt"` | its accepted answer |
| `($ A B …)` | the accepted answer to the composed prompt |
| `(&)` / `(&: src)` | the obtained value |
| `(+ context body)` | `body`'s value, with every prompt in it framed |
| `(! A)` | `A`'s value, unchanged — and marked to outlive the run |
| `(= n A body)` | `body`'s value, with `n` bound to `A`'s answer |
| `(-> A B)` | `B`, the right consumer |
| `(<- B A)` | `B`, the left consumer |
| `([M] A B …)` | the mediator `M`'s result |
| `([symbol] A B …)` deterministic | the best round-tripping branch answer |
| `(% C A B)` | only the selected branch |
| `(f …)` | its expansion's value |
| `( … )` group | its final executable form |

---

## Combinations and patterns

### The pipeline — work first, deliverable last

```rebis
(-> "Reproduce" "Diagnose" "Repair" "Verify")
```

Plain sequence. The value is the last stage. Use when the interesting phrasing
is naturally at the end.

### The pinned deliverable — goal first, grounding behind

```rebis
(<- "Deliver a verdict: ship or hold, with the one controlling reason"
  (-> "List the riskiest changes"
      "State the failure each could cause"))
```

`(-> A B) = (<- B A)`, so this is the same routing as the pipeline — but the
deliverable prompt is written (and judged) first-class. The dominant idiom for
anything a mediator will compare.

### Fan out, converge

```rebis
(["Fuse the accounts into one explanation"]
  "Inspect the implementation"
  "Run the relevant tests"
  "Search for related regressions")
```

Independent branches, ordered results, one mediator. Nest squares for
sectioned reports (a square of squares).

### The program-mediator

The judge itself can be an arrow chain ending in a pinned verdict:

```rebis
([(-> "Reconcile the branches"
      (<- "Write the decision as one paragraph"
          "List what would change the decision"))]
  branch-a branch-b)
```

### The diamond — direction as semantics

The same two thoughts flowed in both orientations, then reconciled. Only
expressible because flow direction is first-class syntax:

```rebis
(~ diamond (premise consequence)
  '(["Do both orientations tell the same story? Reconcile them"]
    (-> ,premise ,consequence)
    (<- ,premise ,consequence)))
```

### The reversal guard

A claim asserted only after its own inversion backflows into it:

```rebis
(~ reversible (claim)
  '(<- ,claim
     (-> "Invert the claim"
         "Derive what the inversion would predict")))
```

### The loop — recursion + `%`

There is no loop form and no recursion operator; there are recursive macros
whose unselected branch never expands:

```rebis
(
  (~ improve (current)
    (-> current "Improve this implementation once."))
  (~ finished (current)
    (-> current "Is it finished? Answer exactly 0 or 1."))
  (~ loop (current step stop)
    (% (stop current)
      current
      (loop (step current) step stop)))
  (loop "The original implementation" improve finished))
```

`loop` is higher-order: `step` and `stop` are strategies passed by name. The
model's own answer is the termination condition; the 256-expansion budget is
the hard bound behind it.

The same loop without a recursive macro, as a program that re-enters itself and
closes when it is done:

```rebis
(= current (%? (.) "The original implementation")
   (% (-> current "Is it finished? Answer exactly 0 or 1.")
      (</> current)
      (-> current "Improve this implementation once." <>)))
```

### The rescue ladder — try, then repair from the failure

```rebis
(%? (>< "Write the migration")
    (%? (-> "The migration failed; write a smaller one." (.))
        "Both attempts failed. Report what is known and stop."))
```

Each rung reads why the rung above it failed. `std/rescue` names the shapes.

### Fan over a model's own list

```rebis
(= found "List the modules this change touches, one per line"
   (= each (?# found)
      (["Merge the per-module reviews"]
        ,(+ '"Review this module for the change: " each))))
```

`?#` turns the answer into items, `+` frames every item, and the square fans
out one branch per module — the width decided by the model, the cost still the
squares' own.

### Self-similar growth — the graph decides its own depth

Combine the loop with a structure-producing macro and the *whole structure*
becomes the loop variable — a fixed, finite text describing a runtime-decided
topology:

```rebis
(~ anneal (structure)
  (% (settled structure)
    structure
    (anneal (deepen structure))))
```

Each round, `deepen` wraps the entire lattice built so far; `anneal` re-enters
until the model reports it settled.

### The deterministic gate

Fan out, then let the calculus keep the answer that stays on task — no judge
prompt, no mediation call, unfoolable by rhetorical framing:

```rebis
(
  (~ attempt (task)
    '([staged-rollback-plan]
      (-> ,task "Write the plan, stating each stage explicitly")
      (-> ,task "Write the plan, working backward from the rollback")))
  (attempt "Design the migration for the billing tables"))
```

Both drafts fire; whichever round-trips onto `staged-rollback-plan` more
faithfully is the square's value. Compose with `spread`-style repetition
(repeat the branch) for promptless best-of-k.

### Topology / strategy separation

Keep the shape of collaboration in one macro and the worker's method in
another, and combine them at the call site (`apply-to-both` above). Swap the
worker without touching the topology; swap the topology without touching the
worker.

### The hypersigil library

Factor stable macros into definition-only modules, save them as sigils
(`/sigil save base`), and import per program — here assuming a saved
`~/.kaos/sigils/base.rebis` defining `twice`:

```rebis
(
  (# base)
  (~ verify (work) '(-> ,work "Verify the result"))
  (verify (twice "Draft the summary")))
```

Modules re-export their nested imports, so a project can build a layered
standard library of orchestration patterns. When the host supports folder
resolution, importing the folder name is shorthand for importing all of its
definition-only leaves; `(# std)` is the portable built-in example.

---

## Operational limits

Small source expands into many calls — repeated parameters and higher-order
macros multiply firings, and recursion multiplies them again. `RuntimeLimits`
configures the budgets; the defaults, and the environment overrides Kaos
exposes for them:

| Budget | Default | Kaos override |
|---|---|---|
| macro expansions | 256 | `KAOS_REBIS_MAX_EXPANSIONS` |
| module imports | 64 | `KAOS_REBIS_MAX_MODULES` |
| model calls | 1024 | `KAOS_REBIS_MAX_CALLS` |
| concurrent branches per square | 4 | `KAOS_REBIS_MAX_CONCURRENCY` |

Exhausting a budget produces a typed diagnostic (`ExpansionLimit`, …), never a
silent return.

---

## Mandala and tree alphabet

| Tree glyph | Mandala | Meaning |
|---|---|---|
| `○` | `o "prompt"` | prompt / value terminal |
| `◇` | `◇ symbol` | symbol |
| `/` | `(/ provider:model body)` | route every call in the body |
| `◌` | — | group |
| `→` / `←` | `─→─` / `─←─` | forward / backflow answer routing |
| `□` | `[M: code]` | mediator square |
| `λ` | `~[f(x)]` | macro definition (template) |
| `@` | `[f]` | macro call (expanded) |
| `'` | `'` | quoted syntax |
| `,` | `,` | unquote |
| `^` | `^` | syntax inverter |
| `<->` | `<->` | thought kept apart |
| `>-<` | `>-<` | thought closed |
| `:` | `(: level body)` | effort — how hard to think |
| `</>` | `</> close` | close the enclosing space or run |
| `%?` | `%? attempt, or repair its failure` | rescue |
| `?#` | `?# items` | an answer's items as a list |
| `` ` `` | `` ` quasiquoted syntax `` | quasiquote |

`/tree` shows the structural AST; `/mandala` the whiteboard projection; the
firing trace shows prompts, routed values, expansions, branch selections, and
diagnostics as they happen.

---

## Gotchas

- **Comments vanish under `/format`.** `;` comments are whitespace, not
  syntax — the formatter emits canonical source without them. Keep commentary
  you must preserve in module doc headers you don't reformat.
- **`;` inside a prompt is prompt text.** Only a `;` outside quotes starts a
  comment.
- **A group is not a pipeline.** Sibling prompts in a group run independently;
  routing requires an arrow.
- **`%` is the binary gate.** It always has one condition and two explicit
  continuations. The condition's answer must hold exactly one `0`-or-`1` token.
- **`[]` is always eager mediation.** Even a call-shaped mediator does not
  turn a square into control flow; all branches run before mediation.
- **Multi-word bracket heads are calls, not symbol lists.** `[(parser
  benchmark)]` parses as the ordinary call `(parser benchmark)`, not as two
  symbols or a conditional. For deterministic mediation write one
  hyphenated symbol: `[parser-benchmark]` (the tokenizer splits it).
- **Prompts are opaque.** Parameters substitute expressions around prompts,
  never text inside them.
- **`RESULT n` labels are not variables.** They order the mediator's input;
  source code cannot reference them.
- **Quoted templates need `,`.** In a `'` body a bare parameter name stays a
  literal symbol; only `,name` splices the argument.
- **`'` never captures; `` ` `` does.** A `,k` inside `'(…)` outside a macro
  stays `,k`. Write a backtick when the lambda should carry `k` with it.
- **A `'"…"` does not fire.** It is held text. Drop the quote to ask.
- **`</>` closes the nearest `{ }`, not the nearest `( )`.** To return early
  from part of a program, put that part in a space.
- **`%?` rescues nothing that answered.** An attempt that answered badly is
  a judgement for `%` or `@`, not a failure.
- **Budget the blast radius.** `(spread …)` does not exist in Rebis — but a
  repeated parameter is a quiet multiplier, and recursion compounds it; set
  the `KAOS_REBIS_MAX_*` limits in production.


`?< (within scope) <query>>` explicitly requires a tree binding, while bare
selector words can be text queries. Nested `(within other)` intersects with
its current scope. Standard-library context helpers use this assertion to
reject misspelled or non-tree scope arguments without firing a model.

### Pure categorical terms and equations

`(__ TYPE term)` is the checked bicartesian closed core. `(__ TYPE left
right certificate)` checks a categorical equation. Both execute without
model calls and return typed syntax. Products, projections, functions,
application, tagged sums, exhaustive cases, `0`, `1`, and beta/eta
certificates are documented in [CATEGORY.md](CATEGORY.md#executable-bicartesian-closed-core).
