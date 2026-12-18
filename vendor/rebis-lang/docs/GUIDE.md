# The Rebis Guide

Rebis is a compact S-expression language for constructing systems of
language-model agents. Its source is simultaneously an execution plan, an agent
hierarchy, and a graph that Kaos can visualize.

Its central ideas are:

1. Quoted strings are raw model prompts.
2. Bare atoms are Lisp-like symbols.
3. `~` defines named macro abstractions by structural substitution.
4. `->` and `<-` route actual answers between programs.
5. `[M]` runs branches and executes mediator program `M` over their results;
   `%` is the separate lazy control gate.
6. `(# module)` imports reusable abstractions without giving the core I/O.
7. `^` takes a pure, involutive orientation dual of syntax.
8. `(/ provider:model E)` optionally routes one expression subtree through a model
   other than the host default.
9. `|...|` performs exact deterministic work without a model call.
10. Memory, correction, invariants, ports, thought modes, and meta-execution
    make long-lived and self-expanding programs explicit rather than magical.

## 1. Grammar

```text
program := expr+ EOF
expr    := primary
primary := context | prompt | symbol | numeral | '<>' | '\'' primary | '`' primary | ',' primary
         | '(' form ')' | '{' expr+ '}' | '|' expr+ '|'
prompt  := quoted string
context := '?<' expr context-branch* '>'
context-branch := '<' expr context-branch* '>'
form    := '~' symbol '(' symbol* ')' expr
         | '#' module
         | '[' expr ']' expr+
         | '$' expr+
         | '?' expr+
      | '?~' expr
         | '*' expr expr+
         | '@' expr expr+
         | '!' expr
         | '=' symbol expr expr+
         | '&' symbol expr+ | '&:' expr
         | '+' expr expr+
         | '/' model expr+
         | '^' expr
         | '<->' expr | '>-<' expr
         | ':' effort expr+
         | '%' expr expr expr
         | '%?' expr expr
         | '</>' expr*
         | '\'' expr+          ; quote then whitespace: a learned function
         | '?#' expr+
         | '><' expr+
         | '->' expr expr+ | '<-' expr expr+
         | symbol expr* | expr+
model   := host-defined provider/model selector
effort  := 'low' | 'medium' | 'high' | 'max' | ',' symbol
```

Whitespace separates forms but otherwise has no meaning. Like a Lisp source
file, a program may contain multiple top-level forms without a surrounding
group. Those forms share one lexical definition scope and execute in source
order. Programs may span as many lines as needed. A `;` outside a quoted prompt starts a comment that runs
to the end of the line and is treated as whitespace; inside a prompt, `;` is
prompt text. Comments are not part of the syntax tree, so the formatter's
canonical output omits them. Rebis has no infix operators; `/model` is a
a form like any other, so a drawing can show which
part of a program runs on which model. Its structural
tokens include `(`, `)`, `[`, `]`, `{`, `}`, `~`, `#`, `'`, `` ` ``, `,`, `$`,
`?`, `?#`, `!`, `=`, `&`, `&:`, `+`, `^`, `%`, `%?`, `<>`, `</>`, `->`, `<-`,
`/`, `;`, and the double quote.

## 2. Prompts and symbols

Only a quoted string fires a model agent:

```rebis
"Inspect the parser and identify the first incorrect state"
```

Spaces and punctuation inside the quotes belong to the prompt:

```rebis
"Fix parser.rs: preserve UTF-8, brackets, and quoted text!"
```

Prompt strings support escaped quotes, backslashes, newlines, tabs, and carriage
returns. When an arrow or mediator supplies data, the runtime appends an
`INPUT:` section to the effective prompt. It never interpolates or rewrites the
quoted source text.

A bare atom is a symbol and is never sent to a model:

```rebis
target
worker
inspect
```

Symbols name macros and lexical parameters. Thus `problem` is a symbol,
whereas `"problem"` is a model prompt.

### Per-subtree models

A routing form optionally overrides the host's default model for one whole
expression:

```rebis
(/ ollama:qwen4:4b "Summarize locally")

(/ claude:opus5 (-> "Research the issue" "Write the decision"))

(/ openrouter:anthropic/claude-opus-4
  (["Choose the strongest result"] "Try one approach" "Try another approach"))
```

The binding is inherited by model calls anywhere below that expression,
including square branches and their mediator. A nested route temporarily
overrides its parent; execution restores the parent after that nested subtree.
An unbound expression uses the host default. The form only chooses the route:
it does not add a call, change the returned value, or add a node to the graph.

Write `/` as the head of a parenthesized form. A slash inside symbols such as
`std/loops` stays inside the word. Rebis treats the selector as opaque; the host decides
whether names such as `ollama:qwen4:4b` or `claude:opus5` are available.

## 3. Groups and abstraction

Parentheses create a structural and abstraction boundary:

```rebis
("Inspect the code")
```

A group can contain independent expressions:

```rebis
(
  "Inspect the parser"
  "Inspect the tokenizer"
  "Inspect the tests")
```

Children execute one abstraction level above their containing node. Nested
groups remain meaningful even with one expression. Kaos exposes this depth in
its firing trace. A group is not an implicit pipeline; use an arrow when answers
must flow between expressions.

### Source

`<>` is the program itself — as syntax, not as a string:

```rebis
($ "Improve this program. Change one thing and say why: " <>)
```

Rebis is homoiconic, so `@` needs no rules of its own. Interpolated it
contributes its text; in an executable position it runs, which is genuine
self-application; inside a quote it is syntax to splice. It costs nothing to
read, because the runtime already holds it, and a program that never writes it
is completely unaffected — prompts still reach the model exactly as written.

The text is the *canonical* form, so what a program sees of itself is what the
formatter prints and the mandala draws.

`<>` is punctuation, so it terminates a bare word and no program can bind it
away. Running it has no base case: `("work" <>)` re-enters the whole program
and spends the macro-expansion budget, exactly as a recursive macro does.

### Meta

`(>< …)` is the other half. It builds a prompt the way `$` does, fires it once,
and parses the answer as Rebis — so a program can write the program it needs:

```rebis
(>< "Write a Rebis program that reviews this diff in two stages.")
```

Where `<>` reads what a program is, `><` writes what it will be. Generating and
running are one act: `><` has to fire a model to have anything, so under `$` it
contributes nothing and does not fire, like every other executable form. If you
want to see a program before paying for it, ask for source with an ordinary
prompt — that is text — and hand it to a host through `&`.

Two things to know. Cost stops being readable off the page — what a generated
program costs cannot be read from the one that generated it, and the
macro-expansion budget is the bound instead. And a model's answer stops being
only data: under `><` it is executed, so material the program did not write has
a say in what runs. Execution is positional, so where you write it is the
control: inside `{ }` it leaves no evidence, behind a gate it runs only if
something accepted it.

### The numeric plane

`| … |` is the other pole of the language. Inside it values are quantities and
the operators read as arithmetic:

```rebis
|($ 2 3)|          5        `$` assembles, and assembling quantity is adding it
|($ 10 (^ 3))|     7        `^` is the inverse, so subtraction needs no glyph
|([max] 3 9 4)|    9        `[M]` folds
|(/ 9 38)|         2        `/` is the regime — a modulus here, a model there
```

Nothing inside fires, so the whole block is free. That is the point: counting,
comparing and reducing used to cost a model call each, and the answer came back
as prose from something with an interest in the outcome.

Quantities are integers and rationals, never floats — a third added three times
is exactly one.

They also have a quarter turn. `^` negates, and negating twice is the original,
so `^` is a *half* turn; `i` is the quantity whose square is it, and it needs no
operator of its own because `$` and `[product]` were already here:

```rebis
|([product] i i)|              -1     the reason it exists
|($ 2 ([product] 3 i))|        2+3i
|([norm] ($ 3 ([product] 4 i)))|   25     a² + b², always exact
```

A flat quantity behaves exactly as it did — the turn is invisible until there is
one — and what a turn has no answer for says so rather than guessing: there is no
order on it, so `[less]` and `[max]` refuse, and a magnitude that would be
irrational names `[norm]` instead. `[flat]`, `[turned]` and `[conjugate]` take one
apart. This is not the imaginary *space* of `{ }`, which is about memory.

A comparison answers `0` or `1`, which is what `%` already reads, so numbers
steer ordinary programs with no new control flow:

```rebis
(% |([less] (std-spent) 20)| (carry-on) (stop-here))
```

Text becomes quantity through a **crossing** — `([gematria] …)`, `([length] …)`,
`([lines] (? topic))`, `([calls] <>)` — and a bare prompt in the plane is
refused rather than given a reading nobody chose.

### Many quantities

A value in the plane may be many. A quoted list is a vector, a list of those is
a matrix, and the quote is what tells either from `(1 2 3)`, which is a group
answering its last — the same distinction lists already made:

```rebis
|($ '(1 2) '(3 4))|                        (4 6)     `$` is still the monoid
|([product] 3 '(1 2))|                     (3 6)     a lone quantity scales
|([product] '(1 2) '(3 4))|                11        two vectors contract
|([product] '('(1 2) '(3 4)) '(1 1))|      (3 7)     a matrix maps
|([sum] '(2 4 9))|                         15        one extent is itself a many
```

The elements are quantity forms rather than inert syntax — nothing here costs
anything to evaluate — so `'(x ([sum] a b))` builds a vector out of what a run
worked out. What arrangement has that arithmetic does not is named:

```rebis
|([transpose] '('(1 2 3) '(4 5 6)))|       ('(1 4) '(2 5) '(3 6))
|([determinant] '('(1 2) '(3 4)))|         -2
|([reciprocal] '('(1 2) '(3 4)))|          ('(-2 1) '(3/2 -1/2))
|([solve] '('(2 1) '(1 3)) '(5 10))|       (1 3)
|([rank] '('(1 2) '(2 4)))|                1
```

`[reciprocal]` is the inverse under this plane's multiplication, whatever that
multiplication is — `1/a` for one quantity, the matrix inverse for many. All of
it is exact: a determinant is zero or it is not, and a solved system is the
answer rather than a residual. A size usually is not exact, and says so —
`([norm] '(1 1))` is `2`, `([abs] '(1 1))` refuses — which is worth knowing
before you reach it. Compare squares.

Adding a lone quantity to a vector is refused, and that is deliberate: scaling
belongs to a vector space and shifting does not. A uniform shift is `+`, which
already reaches every quantity written in its scope, so `(+ 10 '(1 2))` is
`(11 12)`.

A vector a run computed crosses out as the list it is, so it spreads with `,`,
destructures into a parameter list, and counts with `[count]` — nothing had to
be taught about it. `std/linear` is the vocabulary: a trace, a cross product,
projections, least squares, exact rotations, and the predicates a gate reads.

### Correcting the record

`(* topic A)` runs `A` and buries what the record held on that topic:

```rebis
(* "retry queue" (-> new-evidence "Restate what we now believe."))
```

A later `(? "retry queue")` returns the correction, not what it replaced.
Without it a run that changes its mind keeps both beliefs, and the older one
often wins — recall breaks only *ties* toward the newer line.

It buries a tombstone rather than deleting, so ids stay stable and the buried
text is still in the trace; it never buries its own correction; it matches the
topic directly rather than broadening, so it cannot evict a neighbour for
co-occurring; and a declined answer buries nothing.

### Rules across a chain

`(@ check A)` applies a rule to every arrow inside `A`:

```rebis
(@ balanced (-> molecule (add-group) (protect) (couple)))
```

After each stage the check sees both sides as `RESULT 1` and `RESULT 2` and
answers `0` or `1`.
A refusal stops the scope and names the edge, instead of letting a broken step
produce a plausible wrong answer three stages later.

It scopes the way `+` does — the whole subtree, at any depth. What differs is
the cost: `+` rewords what is asked and fires nothing, while `@` adds a call at
every arrow and can stop the run.

It cannot be a macro, because a macro wraps a form but cannot instrument the
arrows inside a chain the caller wrote.

### Imaginary spaces### Imaginary spaces

Braces make the same boundary as parentheses, with one difference: what happens
inside is not remembered.

```rebis
(= route {([cheapest-correct]
            "Plan the migration through the queue."
            "Plan it through the cache."
            "Plan it through the index.")}
   (-> route "Write the runbook."))
```

Three plans are drawn up and one is chosen. Afterwards the record holds the
chosen plan and nothing about the two that lost, so a later `(? "the
migration")` recalls a decision rather than a debate. Written with ordinary
parentheses, all three plans would be evidence — and the two rejected ones are
usually the longer, more argued answers, so they would tend to win the eight
lines a recall returns.

The boundary is free: it fires nothing, and the body costs exactly what it would
have cost outside. Everything inside is still traced, so the run's own account
of itself is complete; it is memory, and only memory, that the boundary
narrows.

Inside a space, memory works normally — a flashback reaches what that space's
earlier stages answered, so multi-stage work can live in one. Nesting is
relative: an inner space's answer becomes real to the space around it, and only
the outermost crossing reaches the run.

A dream inside a space never reaches the run: you do not get to keep a promise
you made in a dream. It reaches the **plane** instead — a memory every later
space can read and nothing outside one can:

```rebis
({(! "Try the first route and report what failed.")}
 {(-> (? route) "Try again, avoiding what is already known to fail.")})
```

The second space recalls the first one's mark at no cost, and the record ends
up holding neither attempt. Without that, a program that explores three times
explores the same dead ends three times, because the record that would have
told it is the record a space throws away. To keep something past the *run*,
put the dream outside the brace: `(! { … })` marks what crossed.

A space isolates the record, not the world. If prompts are allowed to edit
files, a space does not undo the edits — it only declines to remember them.

### Navigating the complete context

The archive holds lossless tokens from program source, inputs, outputs and
host-supplied chat history. `?< "retry" <"queue">>` selects entry roots
containing both tokens. Matching is lowercase lexical matching: it does not
require a phrase or infer synonyms. Source includes the written query itself;
restrict provenance when looking only for observations.

```rebis
(= selected
   ?< .
      <(origin output) <"retry queue" <(take 4)>>>
      <(origin chat-assistant) <"retry queue" <(take 2)>>>
   >
   (-> selected
       ?< (children) <"timeout" <(parent)>> >))
```

Sibling selections combine nodes in written branch order. An arrow here
carries an immutable tree selection; the next operation uses it as its scope.
`children` splits an entry into Fibonacci subtrees; `parent` restores a larger
region of the same entry. `(span min max)` and `(charge min max)` filter
occupied token count and stored charge, with inclusive bounds. Empty results
remain valid tree values. These steps do not call a model or alter evidence.

To send a selection to a model, interpolate it with `$`. The model receives
bounded excerpts, while the bound value retains the complete selection.
[The incident investigation](../examples/context-investigation.rebis) combines
run findings, chat requirements, two levels of navigation and one final call.

## 4. Arrows

`->` sends actual answers from left to right:

```rebis
(->
  "Reproduce the bug"
  "Trace the failing execution path"
  "Write a root-cause report")
```

The first prompt runs, its accepted answer is labeled as a result and supplied
to the second prompt, and the second result is supplied to the third. The arrow
itself never calls a model.

`<-` expresses the same relationship while keeping the consumer first:

```rebis
(<-
  "Write a root-cause report"
  "Trace the failing execution path")
```

The right side runs first and flows into the left. The governing equivalence is:

```text
(-> A B) = (<- B A)
```

Nested arrows execute normally:

```rebis
(->
  "Inspect the repository"
  (<-
    "Explain the violated assumption"
    (->
      "Read the tests"
      "Compare tests with implementation"))
  "Design the smallest safe fix")
```

### Syntax inversion

`(^ E)` recursively exchanges the two arrow orientations while preserving
written operand order:

```rebis
(^ (-> a (<- b c)))
; becomes (<- a (-> b c))
```

The transform is pure and involutive: `(^ (^ E))` is exactly `E`. It maps
through groups, squares, and quotes, but leaves atoms, imports, macro
definitions, and all of `$` fixed. If it reaches a macro call, Rebis expands
that call before inverting the graph it returns. This changes syntax
orientation; it does not reverse the meaning of arbitrary natural-language
instructions in prompts.

### Input ports

`&` receives an external input. Bind it with `=` when later forms need a name:

```rebis
(= input (&)
  (-> input "Summarize this"))
```

The binding names a value the *host* wires in — a prior run's answer, another
running agent's output, a line typed at a terminal. Inside `body`, using the
port name where a value flows (an arrow's producer, a `$` operand) yields that
value; no model fires for the port itself. It reuses the arrow transport, so
the received value reaches a prompt as its `INPUT:` section exactly like any
routed answer.

`&` is the language's *"stop until it receives input."* The core stays pure —
the value is fixed for the run, so evaluation against the record is unchanged —
but a host may **block** inside its input seam until the value arrives, parking
the run. In Kaos a run that reaches a port with no value yet suspends in an
`awaiting input` state; delivering a value resumes it from exactly where it
stopped. This is what lets one agent feed another, and what lets a program wait
for a supervisor's direction before continuing — the building block for
long-lived, self-revising agents.

### Learned functions

An arrow's consumer can be made learnable. Wrap it in `(' …)` — a quote and a
space:

```rebis
(-> "Describe the incident" (' (-> "Name the root cause" "Check it against the description")))
```

The first times this runs, the wrapped block runs exactly as written: two
prompts, the second checking the first. Each time, the host sees the input (the
incident description) and the checked answer. A host with a learner trains on
those pairs; once it trusts its answer for an input, it answers for the block
and neither prompt fires. The answer then flows on exactly as the block's would.

Two habits make learned functions useful:

- **Pass what varies as the input.** The block's own text is the function's
  name. `(-> incident (' "Name the root cause"))` is one function over many
  incidents; splicing the incident into the prompt would make a new function
  for every incident.
- **Wrap the checked result, not the draft.** Put verification inside the
  block, so what the host learns from is the answer the program already trusts.

With no learner attached, `(' X)` is just `X`. And `('x y)` — quote attached —
is still a group whose first item is a quoted `x`.

A block can also say how its student is trained, with forms you already know:

```rebis
(' (/ lora:qwen4:4b:epochs_3:rank_16      ; student and trainer settings
      (: high                             ; capacity
         (-> "Draft the reply" "Check the facts"))))

(' (/ fool:epochs_8:lr_0.01
      (: low (-> (?<"lm"> ?<"lf"> |(* lm tau)|) "Up or Down?"))))   ; inputs first
```

The route names the student and carries `key_value` settings, the effort rung
is its capacity, and a leading stage of `?<…>` and `|…|` is what it reads. The
trainer decides what each setting means; every stage's answers in the teacher's
trace are its training examples.

## 5. Mediator squares

The square form is `([M] A B ...)`. `M` is executable Rebis code and the
remaining expressions are branches.

```rebis
(["Combine the reports into one verified conclusion"]
  "Inspect the implementation"
  "Run the relevant tests"
  "Search for related regressions")
```

Execution is ordered:

1. Run every branch in source order.
2. Ignore absent answers and the conventional refusal `nothing`.
3. Preserve accepted answers as `RESULT 1`, `RESULT 2`, and so forth.
4. Execute `M` with those results as input.
5. Return the mediator program's result as the square's result.

There is no hidden mediator prompt. The mediator can itself be a program:

```rebis
([(->
    "Compare every branch result"
    (<-
      "Resolve contradictions"
      "Check each claim against the supplied evidence")
    "Write the final decision")]
  "Inspect the code"
  "Trace the failure"
  "Run the tests")
```

Squares can be nested:

```rebis
(["Produce the final incident report"]
  (["Summarize the technical investigation"]
    "Inspect the parser"
    "Trace the tokenizer regression")
  (["Summarize customer impact"]
    "Inspect support tickets"
    "Check affected releases"))
```

### Deterministic mediation

Quoted prompts describe work; symbols describe structure. A mediator of
**pure symbols** therefore asks for no work — it names what the answers must
be about, and the calculus judges deterministically. No model fires for the
mediation:

```rebis
([verified-root-cause]
  "Trace the failure backward from the symptom"
  "Inspect recent changes for the earliest wrong state")
```

Each accepted answer is reflected to its content tokens and transported back
onto the mediator's tokens through the answers' own record; the best
round-trip wins and becomes the square's result (ties resolve to source
order, and an answer that cannot round-trip at all is refused — if every
answer is refused the square yields nothing). Write the mediator as a single
hyphenated symbol: the tokenizer splits `verified-root-cause` into its three
tokens, while a multi-word head like `(check value)` would parse as a call.
The full contract, including the `MediatorResolved` event, is in the
specification.

## 6. Percent control

`(% condition when-one when-zero)` is the core lazy flow-control form. It runs
the condition first, accepts only `0` or `1` (with outer whitespace ignored),
and runs exactly one continuation. A malformed decision
emits `InvalidCondition` and runs neither continuation.

```rebis
(% (ready task)
   (ship task)
   (hold task))
```

The square never takes this meaning: `([M] A B)` always evaluates all of its
branches and then mediates them. The embedded `std/control` module provides
`std-if`, `std-when`, `std-unless`, and `std-guard` on top of `%`. They pass
their condition through `std-binary`, whose `$`-composed instruction asks for
one exact `0`/`1` token before the core gate validates the answer.

### Rescue: an attempt, or a repair that reads its failure

`%` chooses on a verdict. `(%? attempt repair)` chooses on whether the attempt
answered at all. When it did, the repair never runs. When it answered nothing —
a gate that could not decide, a generator that wrote nonsense, a value that
declined — the repair runs with the failure as its `INPUT:`:

```rebis
(%? (>< "Write a Rebis program that triages this incident")
    (-> "The generated triage failed. Triage it by hand, briefly." (.)))
```

Caught failures are handled: they leave the run's diagnostics and appear in the
trace as a `Rescued` event. `(%? A (.))` answers the failure itself, for a
program that wants to report it. The attempt and the repair must answer the
same kind of thing, and the checker says so if they do not.

### Close: leave as soon as the answer is known

`<>` re-enters the program; `</>` leaves it. `(</> A)` answers `A` and ends the
innermost enclosing `{ }` space — or the whole run — without running anything
after it. Together with `(.)`, which answers whatever the program was re-entered
with, they make a loop that carries its state and exits on its own verdict, with
no recursive macro:

```rebis
(= draft (%? (.) "Write the first draft")
   (% (-> draft "Is this finished? 1 or 0")
      (</> draft)
      (-> draft "Improve it once" <>)))
```

The first pass has no input, so `%?` supplies the draft; each later pass
carries the last improvement in. A close fires nothing, so it can only make a
program cheaper than its page says.

## 7. Named macro abstractions

Define a macro abstraction with `(~ name (parameter ...) body)`:

```rebis
(~ inspect (target)
  (->
    target
    "Analyze the evidence"
    "Write a detailed report"))
```

Call it like Lisp:

```rebis
(
  (~ inspect (target)
    (-> target "Analyze the evidence" "Write a report"))
  (inspect "Inspect the parser"))
```

Definitions in a group are registered before that group's executable forms run.
Macro application substitutes syntax trees, not strings. Given:

```rebis
(~ inspect (target) (-> target "Write a report"))
```

this call:

```rebis
(inspect
  (["Choose the strongest finding"]
    "Inspect the parser"
    "Inspect the tokenizer"))
```

expands structurally to:

```rebis
(->
  (["Choose the strongest finding"]
    "Inspect the parser"
    "Inspect the tokenizer")
  "Write a report")
```

Arguments may be any Rebis expression: prompts, arrows, squares, groups,
symbols, or other calls. Parameters are positional. Prompt text is opaque: a
parameter named `target` does not alter the string `"describe target"`.

### Quote and unquote

Quote (`'`) marks a macro body as an output **template**: the quoted syntax is
returned by expansion instead of executing during it, and `,` inserts syntax
supplied by the caller:

```rebis
(
  (~ twice (work)
    '(-> ,work ,work))

  (twice "Inspect and improve this code."))
```

This expands to:

```rebis
(->
  "Inspect and improve this code."
  "Inspect and improve this code.")
```

Quote prevents the template from executing during expansion. Unquote inserts
complete parsed expressions, never characters or fragments inside a prompt. An
unquote may also produce a call head, enabling higher-order macros:

```rebis
(~ apply (worker value)
  '(,worker ,value))
```

Multiple parameters work normally:

```rebis
(
  (~ compare (left right)
    (["Compare the analyses and explain the difference"] left right))
  (compare
    (-> "Inspect version A" "Summarize version A")
    (-> "Inspect version B" "Summarize version B")))
```

A parameter may occur more than once:

```rebis
(
  (~ examine-twice (task)
    (["Compare both attempts"]
      (-> task "Use a static-analysis perspective")
      (-> task "Use a testing perspective")))
  (examine-twice "Inspect the parser"))
```

This executes the substituted argument twice. Compact source can therefore
expand into several model calls.

### Composition and variables

The string is the language's fundamental value, and `($ A B ...)` is the one
operator that transforms it. It **interpolates** its operands into one string
and yields that string — pure text construction, nothing inside `$` fires or
runs. An operand contributes its text: a prompt its characters, a symbol its
bound value, a **macro its expanded text** (it is not fired), a nested `$` its
assembled text. The assembled string is a prompt in the position the `$` sits,
so it fires there, once:

```rebis
(~ case (self rival)
  ($ "Make the case that " self " beats " rival "."))
```

Because it is an operator, `$` never looks inside a quoted string: a `$` written
in a prompt (`"it cost $100"`) is ordinary text. Interpolating text fires no
model, so weaving a value into a prompt costs nothing extra.

**Variables are macro parameters** — there is no separate binding keyword. The
`case` macro above binds `self` and `rival`; a call supplies the values, reused
freely and woven as text:

```rebis
(["Deliver the verdict on the greater hip-hop legacy."]
  (case "Jay-Z" "Kanye West")
  (case "Kanye West" "Jay-Z"))
```

Because the woven-in values are text, reusing them does not multiply model
calls — this fires two advocates and one mediator, no more.

A **text constant** is just a macro whose body is a prompt. Since `$`
interpolates a macro's text without firing it, no quoting is needed:

```rebis
(~ topic () "the fall of Rome")
($ "Write a short explainer on " (topic) ".")
; one model call — (topic) is woven in as text, not fired on its own.
```

To carry a model-*computed* value into a prompt, use `->` (it flows an agent's
answer in as `INPUT:`); `$` builds text, `->` carries results.

## 7. Higher-order macros

A macro can receive a named macro symbol and invoke it through a parameter
in call-head position:

```rebis
(
  (~ apply (worker target)
    (worker target))

  (~ inspect (target)
    (-> target "Write a report"))

  (apply inspect "Inspect the parser"))
```

The call binds `worker` to the symbol `inspect` and `target` to the quoted
prompt. `(worker target)` becomes `(inspect "Inspect the parser")`, which then
expands to the `inspect` body.

A reusable multi-agent combinator:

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

This separates orchestration topology (`apply-to-both`) from worker strategy
(`investigate`). Rebis supports named macro symbols as arguments. It does
not yet define anonymous abstractions, closures, currying, partial application,
mutable variables, or pattern matching.

A quote is a value, so a program can hold a program:

```rebis
(= plan '(-> "Investigate this" "Write it up")
   ((plan) ($ "That was produced by: " plan)))
```

Holding one costs nothing — `'` fires nothing, and neither does interpolating
what it holds — so a run can weigh what it is about to spend before spending it.
Calling the name runs it, which is `eval`; `'()` is the empty list. What you
cannot do is turn text into a program: a model's answer bound and called is an
undefined macro, which is what keeps a program's price countable by reading it.

Macros **are** hygienic: a name a body binds with `=` is private to that
expansion and cannot capture one the caller wrote, while a name arriving as an
argument keeps the caller's spelling. You do not have to pick unlikely names
for a macro's internal bindings, and you do not have to know a macro's internals
to call it safely. `it` is the exemption, so an anaphoric macro — one that
deliberately offers a name to the expression it was given — still works.

### Foundational modules and hypersigils

`#` imports a definition-only Rebis module as an S-expression:

```rebis
(
  (# engineering)
  (repair "Fix the cancellation lifecycle"))
```

The host resolves the symbolic name — with one exception: the `std/`
namespace is reserved for the **embedded standard library** (sixteen
documented modules of orchestration macros compiled into the crate; see
`docs/STD.md`). `(# std/spread)` resolves identically under every host and
never consults host storage. `(# std)` imports the complete embedded library in
stable module-name order. Everything else is host policy: Kaos maps
`engineering` to the saved hypersigil `~/.kaos/sigils/engineering.rebis`,
and qualified paths outside `std/` remain ordinary host names. Kaos also
resolves a saved-sigil folder name recursively, so `(# engineering)` can import
every `.rebis` leaf below `~/.kaos/sigils/engineering/`; an exact
`engineering.rebis` module wins when both exist.

A module is either one `~` definition or a group containing only definitions
and nested imports:

```rebis
(
  (# std/base)
  (~ twice (work) '(-> ,work ,work))
  (~ verify (work) '(-> ,work "Verify the result")))
```

Imports never execute prompts. Their top-level macros are added to the
containing lexical scope, nested imports are re-exported, and module source is
cached for the run. Cycles, missing modules, invalid executable module bodies,
storage failures, and the 64-module bound produce typed diagnostics. This
keeps the core deterministic and capability-free: filesystem, embedded
standard-library, and package resolvers remain host policy.

### Loops from macros

There is no recursion operator. A macro may call itself, and a lazy `%` gate
decides whether that call executes:

```rebis
(
  (~ improve (current)
    (-> current "Improve this implementation once."))

  (~ finished (current)
    (-> current
        "Is the result at least 25% faster with no regressions?\nAnswer exactly 0 or 1."))

  (~ loop (current step stop)
    (% (stop current)
      current
      (loop (step current) step stop)))

  (loop "The original implementation" improve finished))
```

`(% (stop current) one-branch zero-branch)` first expands and executes the
condition. Its final answer must contain exactly one `0`-or-`1` token, so a
verdict wearing a sentence still decides. Only the corresponding branch
executes. This is what
prevents the recursive call from expanding before it is needed.
The reference runtime caps each run at 256 macro expansions. Exhausting that
budget produces an `ExpansionLimit` diagnostic instead of silently returning.

### A model's list, as a list

A model asked for "one per line" answers text. `(?# text)` reads that text for
its items — numbered or bulleted lines when there are any, every line when not —
and answers a list of **held text** `'"…"`: items that answer their own words
and never fire. So a list the model wrote can be spread, framed, counted and
fanned out over for free:

```rebis
(= found "List the modules this change touches, one per line"
   (= modules (?# found)
      (["Merge the per-module reviews into one"]
        ,(+ '"Review this module for the change: " modules))))
```

`+` frames every item, `,` spreads the framed list into the square, and the
square's width is whatever the model found. `|([count] (?# found))|` counts them
without a call.

### Capture with a backtick

A lambda `(~ (x) …)` carries no environment. When it should carry a value from
where it was built, build it with a backtick: `` `(…) `` is a quote whose
`,name` holes are filled where it runs.

```rebis
(= subsystem "Name the subsystem most likely at fault"
   (= probe `(~ (symptom) ($ "Investigate " ,subsystem " for " symptom))
      (["Summarize what the probes found"]
        (probe "timeouts") (probe "memory growth"))))
```

Each probe says which subsystem it was built for, and so does the page: the one
`,subsystem` is the whole capture. Text fills a hole as held text, so a captured
answer is never asked again and never becomes structure. `'` fills nothing, so
nothing written with it changes meaning.

## 8. Refusal and result transport

An oracle may return no answer. The exact textual response `nothing`, compared
without case, is also treated as a refusal when arrows and mediators collect
results. Refusals stay visible in the firing trace but are not forwarded as
useful answers.

A provider failure is not a refusal. Production hosts override
`Oracle::try_fire`; authentication, transport, and timeout errors become typed
`OracleFailure` diagnostics.

Accepted answers are labeled in execution order:

```text
RESULT 1:
first answer

RESULT 2:
second answer
```

The orchestration result also exposes `output: Option<String>`. This follows
the program's value path: `->` returns its right consumer, `<-` returns its left
consumer, a normal square returns its mediator, `%` returns only
the selected branch, a macro call returns its expansion, and a group returns
its final executable form. Hosts should display this separately from the full
firing trace.

The receiver sees those blocks beneath `INPUT:`. Labels preserve ordering but
are not variables accessible from Rebis source.

## 9. A complete bug-fixing program

```rebis
(
  (~ investigate (task)
    (->
      task
      "Identify the earliest incorrect state"
      "Explain the root cause with evidence"))

  (~ validate (proposal)
    ([(->
        "Compare all validation results"
        "List unresolved risks"
        "Return implementation instructions")]
      (-> proposal "Check whether it fixes the root cause")
      (-> proposal "Search for regressions")
      (-> proposal "Design focused regression tests")))

  (~ solve-with (worker problem)
    (->
      (validate
        (->
          (worker problem)
          "Design the smallest safe patch"))
      "Implement the approved patch"))

  (solve-with
    investigate
    "The parser rejects mediator programs containing nested arrows"))
```

This combines quoted prompts, reusable macros, a macro passed as an
argument, nested arrows, executable mediator code, and calls used as pipeline
stages.

## 10. Record compatibility

The crate retains an optional deterministic `Record` calculus used by legacy
Kaos reflection and scoring paths. A record contains evidence lines and their
content-token associations. Expressions can be evaluated against it without
network calls.

This layer is separate from orchestration:

- orchestration chooses prompts and transports model answers;
- record evaluation derives deterministic terms, evidence, and scores;
- model prose never assigns its own deterministic score.

The `score`, `terms`, and `evidence` lines printed by some CLI paths are
compatibility output. New agent programs should primarily inspect their firing
trace and final routed answer.

## 11. Running programs with Kaos

Kaos adapts its selected Claude, OpenAI, OpenRouter, or Ollama model to the Rebis
oracle.

```bash
kaos rebis run --allow-tools program.rebis
kaos rebis run --dry program.rebis
kaos rebis tree '(["Combine"] "Inspect A" "Inspect B")'
kaos rebis mandala '(["Combine"] "Inspect A" "Inspect B")'
```

`run --dry` traverses and expands the real program while every prompt returns
`nothing`. It is useful for inspecting execution order without network access.

Rebis is the default Kaos screen. `/chat` switches to chat mode; `/chat!`
explicitly discards an unsaved Rebis buffer. A specific file can also be opened
with `kaos rebis edit <file>`. The workspace provides:

- Vim-like normal, insert, and command modes;
- automatic pairs for `()`, `<>`, and double quotes;
- highlighting for prompts, symbols, arrows, squares, and `~`;
- `%` matching for parentheses and square brackets;
- `/format` for canonical formatting;
- `/run` for execution through the selected model;
- `/tree` for the expression hierarchy;
- `/mandala` for the `Rebis` circuit;
- `:w file.rebis` for saving.
- `:q` to return to Kaos (`:q!` discards unsaved edits).

Pressing `/` enters Kaos command mode; pressing `:` enters Vim command mode.
They are deliberately separate. The slash palette filters live while typing;
Up/Down scroll its results, Tab completes, and Enter executes. Use `/graph` to focus the scrollable mandala,
then `hjkl`, arrows, Page Up/Down, `Home`, and `g` to move through it. `Esc`
returns to source focus. `/panel hide`, `/panel show`, and `/panel` control panel
visibility.
The mandala uses real rows for groups, branches, macro templates, calls, mediators,
and arrow stages, so both vertical and horizontal scrolling expose structure.

The editor implements normal, insert, character-visual (`v`), and line-visual
(`V`) modes. Visual selections accept standard motions and `y`, `d`, `x`, or
`c`; normal-mode `p` pastes the visual yank.

Normal mode includes `i/a/I/A`, `o/O`, `hjkl`, arrows, `w/b`, `0/$`, `gg/G`,
`%`, `x`, `dd`, `yy`, `D`, `C`, `s`, `p/P`, `u`, and `Ctrl-R`. It intentionally
does not claim complete Vim compatibility: plugins, registers, marks, macros,
counts, search, and the full Ex language remain outside this embedded core.

Terminal bracketed paste is atomic and preserves every line, normalizing CRLF
and CR endings to LF. After a long paste the cursor remains at its end, so the
top of the buffer may be outside the viewport; press `gg` to return there.

The mandala preserves one visual alphabet as macros are added:

```text
o "prompt"       prompt or result terminal
[M: code]        mediator square
~[f(x)]          macro template
[f]              expanded-call square
→ / ←            answer flow
```

A call such as `(inspect "parser")` is rendered as
`(o "parser") ─[inspect]─o`; the definition is rendered as a named `~[inspect]`
template containing its body circuit.

## 12. Formatting and diagnostics

The formatter preserves prompt escapes, macro definitions, call order,
arrows, mediator structure, and significant parentheses. Parser diagnostics
include UTF-8 byte offsets so hosts can highlight the source location.
The parser rejects sources larger than 1 MiB or deeper than 256 structural or
quote levels before recursive descent.

Runtime diagnostics are also typed: `UndefinedMacro`, `ArityMismatch`,
`ExpansionLimit`, `InvalidCondition`, and `OracleFailure`. They are retained in
`Orchestration::diagnostics` and emitted live as `ExecutionEvent::Diagnostic`.
Hosts can use `orchestrate_with_observer` to stream prompt, flow, macro,
mediator, branch-selection, and diagnostic events while execution is active.

A common mistake is writing unquoted prose:

```rebis
(Inspect the parser)
```

This is parsed as a call to symbol `Inspect`; it is not a prompt. Write:

```rebis
"Inspect the parser"
```

A square needs exactly one mediator expression and at least one branch:

```rebis
(["Combine"] "branch")
```

An arrow needs a producer and a consumer; `(-> "only one")` is invalid.

A macro needs a name, parameter list, and one body:

```rebis
(~ inspect (target) (-> target "Write a report"))
```

Calls currently require exact positional arity. Unknown callees and arity
mismatches do not produce model calls and emit typed runtime diagnostics.

## 13. Operational limits

Rebis deliberately leaves provider policy to its host. A production host should
limit:

- expanded expression size and macro-expansion depth;
- imported module count and resolver storage access;
- total and concurrent model firings;
- prompt and answer tokens;
- elapsed time, retries, and spending;
- tool access granted to underlying models;
- persistence and disclosure of firing traces.

Higher-order macros and repeated parameters make these limits important:
small source programs can expand into many calls.
`RuntimeLimits` configures macro, module, model-call, concurrency and context
traversal budgets. `with_context_visits` bounds each outer `?< ... >` operation,
including all nested selectors: the default is 8,388,608 work units. Selections
are limited to 65,536 nodes; neither limit silently truncates a tree value.
Convenience entry points default to 256 expansions, 64 distinct module loads,
and 1,024 model calls per orchestration.

Square branches are semantically unordered, so under `orchestrate_parallel`
they evaluate concurrently — up to `with_max_concurrency` at once (default 4),
each against a snapshot of the record with branch-scoped definitions, with
answers and events merged back in source order. A bound of 1 reproduces
sequential evaluation exactly; arrows, group children, and `%` conditionals
are always sequential. See the specification for the full
contract.

## 14. Language equations

```text
"prompt"               one model prompt
(/ provider:model E)    run E with that host model route
(-> A B)               run A and route its answers into B
(<- B A)               the same flow, consumer written first
(^ E)                  recursively exchange -> and <-; applying twice is E
([M] A B ...)          run branches, then M over ordered answers
(% C A B)               run C, then only A for 1 or B for 0
(~ f (x ...) 'body)    define a macro with quoted output syntax
,x                     splice syntax x into a quoted macro body
(f argument ...)       expand the macro and execute its result
(apply f x)            higher-order use when f reaches call-head position
```

Quoted prompts describe work. Symbols describe reusable structure. Arrows move
answers. Squares converge branches. Macros turn orchestration patterns into
composable programs.
