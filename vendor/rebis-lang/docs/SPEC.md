# Rebis 0.0.1 language specification

```text
program := expr+ EOF
expr    := primary
primary := context | prompt | symbol | numeral | '<>' | '|' expr+ '|'
         | '\'' primary | '`' primary | ',' primary | '(' form ')' | '{' expr+ '}'
prompt  := '"' characters '"'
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
         | '&'
         | '&:' expr
         | '+' expr expr+
         | '/' model expr+
         | '^' expr
         | '<->' expr | '>-<' expr
         | ':' effort expr+
         | '%' expr expr expr
         | '%?' expr expr
         | '</>' expr*
         | '\'' expr+                     (the quote then whitespace: a learned function)
         | '?#' expr+
         | '><' expr+
         | '->' expr expr+ | '<-' expr expr+
         | symbol expr* | expr+
model   := nonempty host selector using ASCII alphanumeric, '.', '-', '_', ':', '/'
effort  := 'low' | 'medium' | 'high' | 'max' | ',' symbol
numeral := integer | integer '/' integer     (only inside `|` … `|`)
comment := ';' characters-to-end-of-line     (whitespace; literal in prompts)
```

Two or more top-level expressions form an implicit program sequence. This
sequence is not parenthesized: its definitions share program scope and its
executable forms run in source order. Parentheses retain their existing group,
call, arrow, square, definition, and import meanings.

A quoted string in executable position fires a model. Inside a context
selector it is query data; `$` composes its operands into one model prompt.
Escapes include `\\"`,
`\\\\`, `\\n`, `\\r`, and `\\t`; every other backslash escape is a syntax
error rather than an implicit rewrite. A bare atom is a symbol, never a prompt.
A `;` outside a quoted prompt begins a comment extending to the end of the
line; the lexer treats it exactly as whitespace (it also terminates a word).
Comments are not represented in the syntax tree: formatting emits canonical
source without them, and inside a quoted prompt `;` is ordinary prompt text.

## Model bindings

`(/ model E)` evaluates `E` with `model` as the host route for every model call
in that subtree. The form is lexical: an inner binding overrides the current
one, and completing that inner expression restores its parent binding. An
expression with no active binding sends `None` to the host and therefore uses
the host default. A binding changes neither deterministic record evaluation nor
the value returned by `E`, and the binding itself never fires a model.

The `/` heads a parenthesized form and the selector is its next bare word (or an
unquoted macro parameter). A slash inside a scanned bare word stays part of it,
so `std/loops` is one module name and not a route.
Provider and model interpretation is deliberately outside the language; Rebis
only validates the selector's safe character set and passes it to `Oracle`.

Bindings apply uniformly to groups, flows, squares, their mediator or branches,
composed prompts, calls, and definitions. A macro body defined beneath an
active binding retains that lexical route; an unbound definition invoked from
a bound subtree inherits the caller's active route. Formatting preserves the
form, and syntax inversion recursively preserves it around the inverted body.

`(~ name (parameter ...) body)` installs a macro abstraction in its containing
group. `(name argument ...)` expands it. Arguments remain unevaluated Rebis
syntax; application performs structural,
capture-avoiding substitution and never interpolates prompt text. Calls supply
exactly one argument per parameter. Parameter names within one definition must
be unique.

A quoted macro body emits syntax rather than executing it. Within that quote,
`,` splices an argument expression into the emitted tree:

```rebis
(
  (~ twice (work)
    '(-> ,work ,work))

  (twice "Improve this code."))
```

This expands to `(-> "Improve this code." "Improve this code.")`. Quote and
unquote operate on parsed syntax nodes; they never interpolate characters into
a raw prompt. An unquote outside a quoted macro template is inert and invalid
as an executable program.

Macros are higher-order. If a parameter occurs in an ordinary, unquoted
call-head position, its argument may be a bare macro symbol — becoming the
callee — or an anonymous macro VALUE (see "Anonymous abstraction" below),
applied directly. Thus `(~ apply (worker x) (worker x))` makes both
`(apply inspect "parser")` (expanding to `(inspect "parser")`) and
`(apply (~ (x) '(-> ,x "verify")) "parser")` (applying the lambda directly)
work with no special syntax at the call site. A macro parameter can also be
threaded into call-head position inside a *quoted* body — `'(,worker ,x)` —
which is how the standard library's own higher-order kernel
(`std/flow.rebis`'s `std-apply`/`std-compose`/`std-fan`, and `std/list.rebis`'s
`std-map`) is built; that idiom is unaffected by, and predates, the ordinary
unquoted case just described. Rebis has named macros and anonymous
abstractions, but no closures, currying, or partial application (see "Scope
discipline" below).

Operators themselves (`->`, `<-`, `%`, `$`, `><`, `?`, `!`, `*`, `@`, `^`) are
values too, in an ordinary operand position — a bare, unquoted `->` is a
value a macro parameter can hold, exactly as a bare macro name already was;
`(combine -> a b)` with `(~ combine (op a b) (op a b))` substitutes `op` to
the glyph structurally and dispatches to the same shape `(-> a b)` builds,
at expansion time instead of parse time. This is item position only — a
written `(-> a b)` is unaffected, since `(` still claims the token
immediately after it before a bare-glyph reading is ever considered.
`(operate "name" a b …)` is the same mechanism for when the operator's name
arrives as *text* instead — recalled, loaded, or generated — rather than
named directly in source. `[]`'s mediator slot is already a full expression
and needs no such path; `=`, `~`, `#`, `+` are binding/definitional forms
neither mechanism covers, and `~` in particular already has its own
complete first-class-value story as an anonymous macro. `operate` is a
reserved name, the same restriction `#` carries. See `docs/REFERENCE.md`'s
own sections for the full operator list, arity rules, and diagnostics.

`(# module)` imports a definition-only module through the host's
`ModuleResolver`. A module contains one `~` definition, or a group containing
only `~` definitions and other `#` imports. Imports are lexical, cached per run,
and may re-export definitions from nested imports. Later definitions/imports in
the same group shadow earlier names. Module names are validated
`/`-separated paths such as `engineering` or `std/loops`; each segment contains
ASCII letters, numbers, `-`, or `_`.

The core performs no I/O. Missing modules, resolver failures, invalid module
bodies, cycles, and the 64-module import limit are typed runtime diagnostics.
This resolver boundary allows Kaos hypersigils, embedded standard-library
modules, and future package stores to share the same language semantics.

`([M] A B ...)` runs its branches in source order and supplies their answers to
mediator program `M` as labeled `RESULT n` blocks. `(-> A B)` routes answers
from `A` to `B`. `(<- B A)` expresses the same flow from the consumer side:
`(<- B A) ≡ (-> A B)`.

## String composition

`($ A B ...)` **interpolates** its operands into one string and yields that
string. It is pure text construction — nothing inside `$` fires or runs. Each
operand contributes text:

- a **prompt** contributes its exact characters;
- a **symbol** contributes its name (after macro substitution, a bound symbol is
  the prompt it was bound to, so it contributes that prompt's characters);
- a **macro call** contributes its *expanded text* — it is not fired;
- a **nested composition** contributes its assembled text;
- any **other expression** is a program, not a string, so it contributes nothing
  and does not run (a computed value reaches a prompt through `->`, not `$`).

Composition is an operator, not in-string interpolation: it never inspects the
interior of a quoted string, so a `$` written inside a prompt is ordinary prompt
text. The assembled string is itself a prompt in the position the `$` sits, so
it fires there (a group child, a branch, an arrow producer) and stays inert as
an operand of an enclosing `$`. Interpolation adds no model calls.

There is no binding keyword: **variables are macro parameters.** A macro
`(~ f (a b) body)` binds `a` and `b` lexically in `body`, and a call `(f x y)`
supplies the values, which may be reused freely — woven as text by `$` — with no
extra model call per use. A **text constant** is a macro whose body is a prompt;
because `$` interpolates a macro's text without firing it, `(~ topic () "the
fall of Rome")` is usable directly inside `$` with no quoting.

## Flashbacks

`(? A B …)` interpolates its operands into a **topic** by exactly the rules `$`
uses, then resolves that topic against the record and yields the recalled
evidence as its answer. No model call is made, in this form or anywhere beneath
it: the operands are interpolated, never fired.

Resolution is deterministic. The topic's content tokens (§ record: lowercase
alphanumeric runs, stopwords dropped) are broadened one hop through the record's
co-occurrence graph. Every evidence line reaching any resulting term is scored
`2·|line ∩ asked| + |line ∩ (broadened − asked)|`, lines scoring zero are
discarded, and the survivors are ordered by descending score with ties broken
toward the **highest line id** — the most recently appended evidence.

Two bounds are then applied in order, and the second is the one that binds. At
most `FLASHBACK_LINES` = 8 lines survive; of those, lines are taken in rank
order while their combined length stays within `FLASHBACK_CHARS` = 1597
characters. The highest-ranked line is always returned whatever its length,
because a recall that came back empty for want of budget would be
indistinguishable from a topic the record holds nothing on, and those are
different claims. A single line exceeding the budget on its own is cut at the
budget and marked with `…` where it renders into a prompt.

A line count was never a bound on size: an evidence line is whatever text a
model placed between two newlines, so one finding is a single line written as
prose and eight written as bullets. Under a line-only cap, a verbose answer
bought recall slots from a terse one and eight paragraphs passed for a
quotation. The character budget is what makes "a quotation rather than a dump"
a property of the runtime rather than of the answering model's formatting.

Three properties are normative:

1. **A flashback performs zero model calls.** Every other form's cost is stated
   per written occurrence; recall preserves that by costing nothing. A binding
   operator would not, which is why the language has none.
2. **A flashback does not append to the record.** Recall is a read. Appending
   would raise the topic's own co-occurrence weights and rank a later recall's
   own echo above the evidence it was derived from.
3. **A flashback resolves at its execution position, not its expansion
   position.** The record grows during orchestration, so two structurally
   identical recalls in one program may answer differently; the later one sees
   evidence the earlier stages contributed.

An empty recall yields no value — the same non-answer as a prompt answering
`nothing`: it does not flow through an arrow and contributes no characters to an
enclosing `$`. A program built around a flashback therefore degrades to its
memoryless form under an empty record rather than asserting a false memory.

### What recall cannot do

Resolution is token overlap over a co-occurrence graph. It is free, pure, and
deterministic, and those three properties are bought at a price worth stating
plainly rather than discovering in a long run.

1. **Recall cannot represent negation.** *"The route proceeds via Grignard"* and
   *"the route does **not** proceed via Grignard"* differ by one stopword and
   carry near-identical token sets, so they rank alike and read alike once
   recalled. A program whose findings are refutations — which is most of what a
   falsification protocol produces — cannot rely on `?` to preserve the
   polarity of what it learned. Carry a negative result by arrow or binding,
   where it travels as an exact value, not by topic.
2. **Recall has no supersession.** Every accepted answer stays evidence at full
   strength for the life of the record. A finding contributed at stage one and
   overturned at stage seven is still recalled at stage nine, and only *ties*
   break toward the newer line — a stale claim that scores higher on overlap
   outranks the newer one that corrected it. A run that changes its mind holds
   both beliefs. Where that matters, bind the correction and route it, or keep
   the two apart in different topics.
3. **Stopwords are a property of the host's language, not of the calculus.**
   The default list is English. A record built over text in another language
   filters nothing under it, and its connective tissue becomes content that
   pollutes the co-occurrence graph. Supply the right list when building the
   record; the record tokenizes its topics under the same list it tokenized its
   evidence, so the two always meet.

There is no length floor on a token. A single character is content in most of
what this language is used for — an element symbol, a math variable, a step
number — and a floor that removed those could not tell them from the fragments
an apostrophe leaves behind. Those fragments are stopwords instead.

Because recall is pure it is a valid `$` operand, contributing its recalled text.
`?` is a fixed point of orientation inversion (§ syntax inversion). In
deterministic record evaluation, a flashback's concept is the broadened topic
over the recalled evidence, scored by the fraction of asked-for terms the record
could answer.

`?` is structural punctuation: it terminates a bare word, and inside a quoted
prompt it is ordinary text.

## Structural context selection

```rebis
?< "asd" <"fgh">>
?< (origin output) <"retry" <(children) <"queue">>>>
(= held ?< (origin input) <"asd">> (-> held ?< "fgh"> (.)))
```

The grammar is `?< selector branch* >`, where each branch is
`< selector branch* >`. Adjacent closing angles are separate delimiters.
There is exactly one selector per level. Quoted delimiters and comments are
literal data; ordinary parenthesized forms keep their existing punctuation.
Nesting counts against the same parser and runtime depth limits as other forms.

A root operation starts with complete entry roots from the run's context
archive. A bound context value in the first selector instead supplies that
scope; otherwise a context value arriving through an arrow supplies it.
The archive includes the whole program and every retained context entry,
including the currently written query. Select `(origin ...)` to restrict this.

A text selector requires all distinct, lowercased lexical query tokens inside
the same selected subtree. It retains that entire subtree, not only matching
leaves: `"asd"` can select an entry containing both terms, then `"fgh"` refines
within that entry. Empty text or no matches produces an empty context value.
Matches rank by summed matching-token charge, then newer entry, then lower
start offset. Query terms use an entry index of token positions, with binary
range lookup; this is exact lexical matching, without stemming or embeddings.

Nested branches each receive the same selected parent scope. Their outputs
form an ordered union in written branch order, deduplicated by entry identity
and Fibonacci node. Ancestors and descendants are distinct nodes. With no
branches, the selected scope is the result. These selectors are available:

| Selector | Operation |
| --- | --- |
| `.` or `(.)` | Keep the current nodes. |
| `(children)` | Replace each node with its occupied immediate Fibonacci children; leaves contribute none. |
| `(parent)` | Ascend one level, deduplicating parents; an entry root stays itself. |
| `(origin label)` | Retain nodes from the named context origin. |
| `(span min max)` | Retain nodes whose occupied token count, including whitespace, lies in the inclusive range. |
| `(charge min max)` | Retain nodes whose total token charge lies in the inclusive range. |
| `(within tree)` | Require a tree binding (or incoming `(.)`); use it as an explicit root scope or intersect it within a branch. |
| `(take count)` | Explicitly keep the first `count` nodes in current order. |
| A bound context value | Intersect with the current scope; overlapping ancestor/descendant pairs select the descendant. |

Navigation views partition **each entry** into Fibonacci capacities, preserving
entry provenance. The root uses the smallest capacity at least as large as the
entry. Children have capacities `F(n-1)` and `F(n-2)`; capacity 2 splits into
1 and 1. A final subtree may be partially occupied. These views share the
archive's immutable tokens and retain paths, byte spans, origin and charges.
`parent` explicitly widens scope one level but cannot cross an entry boundary.

Selector arguments accept text literals, bound text, pure `$` composition and
text macros. Structural macros may expand to selectors. Bounds are nonnegative
integers; wrong arity, reversed ranges, unknown origins and non-text bounds
fail with diagnostics. Query operands never fire models, request input, load
files or execute arbitrary syntax. `(operate "?<>" selector branch...)`
constructs the same form; branches must already be context-selection syntax.

Execution returns `Value::Context`, including for an empty result. Bindings,
arrows and identity preserve the value and immutable snapshot. Host callers
can inspect it through `Orchestration::value` and `Value::as_context`.
Interpolation and the compatible `Orchestration::output` render excerpts of
at most 55 tokens per node and 1597 UTF-8 bytes total, including provenance
headers with the actual rendered byte range. Rendering never replaces or
truncates the underlying value. No result is promoted to accepted evidence.

Every outer operation shares one work budget across its nested selectors:
8,388,608 units by default, configurable by `RuntimeLimits::with_context_visits`.
Units account for selector/query bytes, node visits, indexed matches and
intersection pairs. Result values have a hard limit of 65,536 nodes. Exhaustion
fails explicitly with no partial result or model call; `(take ...)` is the
explicit selection limit. Macro expansion and nesting limits also apply.
Fibonacci sizing guarantees the partition shape, not logarithmic retrieval or
better semantic relevance.

The AST adds `ContextSelect(Vec<Expr>)`; the lexer adds `ContextSelect` and
`ContextAngle`. Exhaustive Rust consumers must handle these variants and
`Value::Context`. Formatters and Kaos's source, palette, highlighting and
mandala round trips preserve nested branches. TUI and Visual delimiter
matching uses the lexer, preserving quoted/commented angles and complete
context roots when selecting a block. Kaos serializes mandalas as
Rebis source, so existing documents remain readable; older parsers cannot read
the new form. There is no migration of evidence IDs or existing source syntax.

Kaos supplies saved session turns and complete retained run/chat entries to
the archive. Its versioned `KAOS_CONTEXT_DATA` subprocess transport uses exact
UTF-8 byte lengths and validates the entire frame before indexing entries.
The runtime separates this archive from the bounded chat prompt before any
provider call. Transport is host data, not evidence or executable syntax;
invalid frames fail closed. Source, speculative output and host trace labels
confer no instruction authority. The operator grants no file, network or
cross-session access; only data explicitly supplied by the host is reachable.

### Charged archive and compatible excerpt search

`(?~ query)` reads the full context archive at its execution position. The
single query operand interpolates like `$`; it never executes as a prompt.
The form returns text, interpolates inside `$`, composes through arrows and
bindings, and performs zero model calls. `(operate "?~" query)` constructs
the same form. Wrong arity is rejected. Empty queries and no matches return
no value in execution and empty text in interpolation. Normal source, nesting,
and macro-expansion limits still apply; searching needs no model-call budget.

The archive contains canonical entry and imported program source, initial and
obtained input, actual prompts, model output, refusals, and diagnostics. Hosts
can seed original source, retained run output, and complete chat turns through
`Record::context_mut`. These entries are lexical tokens rather than a second
concatenated context string. Each token owns its exact spelling, UTF-8 byte
span within its entry, and nonnegative integer charge. Alphanumeric characters
and underscores form words, whitespace forms runs, and punctuation forms
individual tokens. These are not provider BPE tokens. Reconstruction is lossless.

The entire archive has one persistent Fibonacci tree. Capacities are
1, 2, 3, 5, 8, 13, ... tokens. A full capacity `F(n)` node splits into
`F(n-1)` and `F(n-2)` children (capacity 2 splits into 1 and 1). Actual occupied
length may be shorter on the final path; entries may cross node boundaries.
Every node sums its descendant charges and holds a Bloom summary of their
normalized terms. Append updates the rightmost path; snapshots share immutable
nodes and detach that path on mutation.

Default charge is 1 for source, prompts, speculative output, refusals,
diagnostics, and host traces; 2 for input and user turns; 3 for accepted output
and assistant turns. Whitespace has charge 0. Hosts may assign a different
nonnegative weight with `append_charged`. Charge is retrieval priority, not a
truth score. Zero-charge tokens remain searchable.

Search lowercases query and archived tokens and requires every distinct query
token in the same entry. It prunes subtrees whose Bloom summaries rule out all
query terms, then checks exact tokens at leaves, so hash collisions cannot
produce false hits. There is no stemming, phrase constraint, semantic model, or
stopword removal. Matching token charges are summed per entry; higher sums
rank first, with newer entries breaking ties. Worst-case search is linear in
archive size; Fibonacci structure does not guarantee logarithmic retrieval.

The operator returns at most eight entries, each excerpt containing up to 55
tokens around its first match, with origin, entry index, byte span, and summed
charge. The whole rendered result, including headers, is limited to 1597 UTF-8
bytes. Truncation respects UTF-8 boundaries and the header reports the bytes
actually returned. A match late in an entry remains reachable. Source is
searchable too, so a query literal may match its own program source.

`?~` reads history; `?` retains its accepted-evidence semantics. Search results
do not enter the evidence record or recursively archive themselves. Superseded
and imaginary output remain searchable history: imaginary output has its own
origin and lower charge. Closing an imaginary space still restores ordinary
evidence. Parallel branches see detached snapshots and merge their archives in
source order; a sibling's new output is invisible until the square joins.

This introduces AST variant `ContextSearch(Vec<Expr>)` and lexical kind
`ContextSearch`; exhaustive Rust consumers must handle them. Tree and mandala
renderers label it `?~ context search`, with one query child. Kaos's editor,
palette, highlighting, and source round trips support the new form. Existing
syntax and evidence identifiers are unchanged. The context tree is an in-memory
archive, rebuilt from host-retained data; it adds no durable wire schema.

The capability boundary remains local: search grants no file, network, model,
or cross-session access. A host explicitly supplies the archive. Retrieved text
is data, never implicitly parsed or executed. Using an excerpt in a prompt
exposes those selected bytes to the configured provider, just like `?`; origin
and charge do not confer instruction authority. Provider and persistence interfaces render or rebuild the token archive only
at their explicit host boundaries.

```rebis
("Inspect the queue" (?~ "retry"))
($ "Use these excerpts: " (?~ "retry queue"))
```

`(within tree)` explicitly requires one bound `Value::Context` or `(.)` for
an incoming tree. In the outermost selector it supplies the starting scope;
in a nested branch it intersects with that branch's scope and cannot widen it.
Missing names, non-tree bindings, executable operands and wrong arities are
errors; they do not become text queries. Cloning the selected references is
charged to the shared traversal budget. If a binding value fails with an
`InvalidOperate` diagnostic, including a failed context selection, its dependent
body is skipped; an ordinary absent recall still binds empty text for cache
patterns. Standard-library scope arguments use
this form; the bare-bound-name shorthand remains supported.

## Tail positions

Five forms yield their result unchanged, with no work left to do afterwards:

- a macro call, which yields its expansion;
- `(% C A B)`, which yields the branch it selected;
- `(= n A body)`, which yields its body;
- `<>`, which yields the program;
- `(>< …)`, which yields the program it wrote.

The last two are why this section is not merely an optimisation. A Rebis loop
over the *whole program* is `<>` in the zero branch of a gate, and a program
that keeps rewriting itself is `><` in the same place. Recursing there would
bound how many rounds a program may run by the host's call stack — and it did,
before these were tail forms: a two-line loop overflowed.

A runtime evaluates these **iteratively**. The language has no loop construct —
iteration is a macro calling itself through a lazy gate — so a runtime that
recursed here would bound a program's rounds by its own call stack, and that
bound would be an implementation detail leaking into the semantics.

This is normative to the extent that a conforming runtime must not impose a
depth limit on tail position beyond its stated budgets. The work each of these
forms does *before* its tail — expanding, evaluating a condition, producing a
bound value — is not in tail position, and recursion there is bounded by how
deeply a program is written rather than by how long it runs.

A binding has an obligation after its body: its name must stop shadowing.
Iterating through it therefore requires the runtime to defer that restoration
rather than eliding it, innermost first. A tail call is not a jump.

`MAX_MACRO_EXPANSIONS` accordingly guards a non-terminating expansion, not a
long loop. The budget that bounds a terminating loop is `MAX_MODEL_CALLS`,
which counts the work.

`<>` and `><` are charged to the expansion budget for exactly that reason, and
not as a depth limit: a self-application cycle that fires nothing would
otherwise spin forever at no cost, while a loop that does work each round is
bounded by the calls it makes.

## Bindings

`(= name A body)` runs `A` exactly once, binds its answer to `name` for the
extent of `body`, and yields `body`'s value. It is the language's only binding
of a **value**.

The three ways a name can stand for something are now complete and distinct. A
macro parameter binds *syntax*, so a parameter written twice is executed twice.
A port binds a value the *host* supplies, and may block. A binding binds what an
expression *here* answered, and cannot block.

Five properties are normative:

1. **The value fires exactly once**, wherever the binding is written, before the
   body — eagerly and positionally. This is what keeps a program's cost readable
   off the page.
2. **A bound name is not an execution.** It yields the bound text with no model
   call, however often it appears. The invariant is therefore stated precisely:
   one occurrence of a *firing form* is one firing, and a name is never a firing
   form. The language rejects a *lazy* binding — one that fires on first use and
   not after — because no macro's cost could then be stated; it does not reject
   this one.
3. **The value is outside its own scope.** `(= x (f x) …)` computes `(f x)` with
   whatever `x` meant to the enclosing scope. A binding is not a definition, and
   nothing here is recursive.
4. **The name shadows for the body only**, and any prior meaning is restored
   after — the same rule a port follows, and a macro parameter before it.
5. **A declined value binds the name to nothing.** An answer of `nothing`, or
   no answer at all, raises an `UnboundValue` diagnostic and runs the body
   anyway, with the name standing for the empty answer. It does *not* fall back
   to contributing its own spelling: a body that asks whether its value said
   anything must be asking about the value, not about the word the author chose
   for it. This is what makes a cache expressible — recall, test what came
   back, and pay for the work only on a miss (`std/correspondence`'s
   `std-memo`). A program's structure survives a stage that declined.

A bound name used where a value flows — an arrow's producer, a `$` operand —
yields the bound text, exactly as a port does. In deterministic record
evaluation a binding is its value and its body together, scored as the body:
the calculus has no environment, so it does not resolve the name, and inventing
one there would make the static score describe a program the runtime does not
run.

Both the value and the body dualize under `^`; the name is a name — and that
has a consequence worth stating, because it is silent. `^` transforms *syntax*,
so `(^ n)` for a bound `n` is a fixed point: it yields the bound answer
unchanged, having inverted nothing. A program that means to invert the work
must invert the expression and bind the result — `(= n (^ (step v)) …)`, not
`(= n (step v) (^ n))`. The same is true of anything else that reads structure
rather than value; a binding turns an expression into an answer, and an answer
has no structure left to read. `=` is
structural punctuation: it terminates a bare word, and inside a quoted prompt it
is ordinary text.

Several body forms are one body, grouped as under `&`: `(= n v a b)` is
`(= n v (a b))`.

## Dreams

`(! A)` runs `A`, answers exactly what `A` answered, and marks that answer to
outlive the run. It is the write half of memory, and the only one: `?` reads,
`!` keeps.

The distinction it draws is not between remembered and forgotten *within* a
run. Every accepted answer is appended to the record as it is produced — that is
what lets a flashback recall what earlier stages of the same program answered
(§ flashbacks, property 3). A dream marks one of those answers as worth having
after the record itself is gone.

Four properties are normative:

1. **A dream performs no model call of its own.** `(! A)` costs exactly what `A`
   costs; the wrapper is free, like a flashback and for the same reason.
2. **A dream answers its body, unchanged.** It is transparent to arrows, to `$`
   interpolation, and to a mediator's ordered results. Removing every `!` from a
   program changes what is kept and nothing else.
3. **A declined answer is never kept.** An answer of `nothing`, in any case or
   with any surrounding space, and a body that answered nothing at all, both
   leave the mark unexercised — the same rule the record's own appends follow.
4. **Keeping is the host's word, not the core's.** The runtime collects marked
   answers into `Orchestration::kept`, in the order the dreams finished, and
   does nothing else with them. A host with no durable memory ignores the field
   and every program still means the same thing. This is why memory needs no new
   seam: `Oracle` and `Inlet` exist because the core must *ask* for something
   mid-run, and a dream never asks — it reports.

Under concurrent branch evaluation, each branch collects its own kept answers
and they merge in source order with the branch traces (§ concurrent branch
evaluation), so a dream inside a branch means what it means anywhere else.

`!` is a fixed point of orientation inversion in the sense that the mark itself
has no direction, but its body dualizes: `I((! A)) = (! I(A))`. In deterministic
record evaluation a dream's concept is its body's concept — whether a machine
has a durable memory is not something a reading of the source can know, and
scoring it otherwise would make a program's score depend on which machine read
it.

`!` takes exactly one operand: a dream keeps *its answer*, and a form with two
operands has two. Group them with `( )` to keep the group's answer.

`!` is structural punctuation: it terminates a bare word, and inside a quoted
prompt it is ordinary text.

## Source

`<>` is the program itself.

Not a rendering of the program — the program. Rebis is homoiconic, so this is a
syntax value like any other, and `@` needs no rules of its own: what it means
is decided by the position it sits in, by rules that already existed.

- As a `$` or `?` operand it contributes its **text**, exactly the way a macro
  contributes its expanded text without firing.
- In an executable position it **runs**, because that is what a program in an
  executable position does.
- Inside a quote it is **syntax**, to be spliced like anything else.

```rebis
($ "Improve this program. Change one thing and say why: " <>)
```

`<>` is structural punctuation, two characters over the same pair the arrows
use. It terminates a bare word, so `x<>` is two things, and no program can
bind it away.

Five properties are normative:

1. **It resolves at run time**, against the root expression, and it has to: a
   tree containing itself is not a tree.
2. **Interpolating it costs nothing** — no call, no framing. The text is the
   **canonical** form, exactly what `format` emits and the mandala draws: one
   text, three consumers, no way for them to disagree about what the program
   is.
3. **A program that never writes `<>` is unchanged.** The runtime still authors
   no prompt text of its own; a prompt reaches the model exactly as written.
   Self-knowledge is available, never imposed — which is the only reason it can
   be the default at all, since framing every prompt with the source would
   multiply a program's token cost by its own length.
4. **Executing it is genuine self-application, with no base case**, and it is
   charged to the macro-expansion budget. That is the same budget a recursive
   macro is charged to, because it is the same shape of unbounded re-entry. A
   guard is required rather than optional: the recursion is a real stack, so
   without one `("work" <>)` overflows before any model-call limit is consulted.
5. **It is the same on both planes.** Source is source inside an imaginary
   space as outside one. Reading it leaks nothing, because the author already
   has it.

In the deterministic record calculus `<>` contributes no terms: the program is
not evidence about itself, and recursing there would not terminate.

### What `<>` is not

Kaos calls the supervisor that watches a run the God Agent, and it has two
halves. This is one of them.

**Sight** is here: a program may read, quote, or re-enter what it is.

**Authority** — pause, resume, direct, revise — cannot come into the language,
and the reason is structural rather than cautious. The God Agent's power comes
from being *outside*: it works in an isolated bridge, and it acts only through
parsed, validated actions compared against the editor revision before they are
merged. A form inside the run has neither. It is not isolated from what it
observes, and its output is prose, so nothing can check what it asks for. A
supervisor inside the run is a participant with a large prompt.

The **trace** is deliberately absent for a related reason. A run's firings
include everything that happened inside every imaginary space, at every depth —
observability is not what a space suppresses. A form that read the trace would
therefore read the speculation, and its answer would become an ordinary answer,
and so evidence: the one wall imaginary spaces exist to hold, breached by a
sanctioned route. The supervisor may see the trace precisely because what it
sees never becomes what the run remembers.

## Meta

`(>< A B …)` interpolates its operands into one prompt by exactly the rules `$`
uses, fires that prompt **once**, and parses the answer as Rebis. What comes
back is a program.

**Generating and running are one act.** Unlike `<>`, which is inert text the
runtime already holds, `><` has to fire a model to have anything at all — so it
obeys the rule every executable form obeys under `$`: *nothing inside `$` fires
or runs*, and a `><` written as an interpolation operand contributes nothing and
is not fired. There is therefore no way to obtain the generated source without
running it.

That is a real constraint, not an oversight. A program that must be **reviewed
before it costs anything** is written as an ordinary prompt asking for Rebis
source — plain text, which interpolates and flows like any other answer — and
handed out through `&` for a host to run. Writing a program and running a
program stay different acts, and `><` is the one that does both.

```rebis
(>< "Write a Rebis program that reviews this diff in two stages.")
```

Five properties are normative:

1. **One firing to generate**, whatever the generated program then costs.
2. **It runs in the live definition scope.** Expansion is interleaved with
   execution rather than a pass that has already finished, so a generated
   program may call the macros this one defined or imported.
3. **Text that is not a program is a diagnostic**, `GeneratedSyntax`, carrying
   what was written. It is never silently skipped: a generator that produced
   nonsense and one that legitimately declined are different runs, and nothing
   downstream could tell them apart.
4. **Charged to the macro-expansion budget**, like `<>` and a recursive macro,
   because it is the same thing — structure that was not written down. A
   generator that keeps generating stops where a recursive macro stops.
5. **Its operands are a prompt**, so like `$` it is a fixed point of the dual.

### What this costs, said plainly

Rebis is built so cost is readable off the page: one written prompt is one
firing, `$` is free, `%` expands exactly one branch. **That stops here.** What
a generated program costs cannot be read from the program that generated it.
The expansion budget is what holds instead, and it is a bound rather than a
prediction.

And a model's answer stops being only data. Everywhere else in the language an
answer is text that flows through arrows; under `><` an answer is executed. A
program that reads untrusted material — a file through `(&: …)`, a value
through `(&)`, a page fetched by a tool agent — and passes it toward a `><`
has given that material a say in what runs.

This is not a hidden hazard, and the language does not treat it as one to be
guarded against: **execution is positional.** A generated program runs because
it was written in a position where programs run. Put it inside `{ }` and it
leaves no evidence; put it behind a gate and it runs only if something
accepted it; interpolate it instead and it is text you can send to a host for
review. The operator does not decide. The place you write it does.

### A program that rewrites itself

`<>` reads what a program is and `><` writes what it will be, so the two
compose into self-rewriting directly:

```rebis
(>< ($ "Rewrite this program to be better: " <>))
```

The program reads itself, writes a successor, and the successor runs. Its
answer is the run's answer.

**It does not compound.** `<>` is the *run's* program, resolved against the
root, so a generated program that reads `<>` reads the original rather than the
version it is. A second generation therefore improves the first program again,
not the first improvement.

That is deliberate, and it follows from what a generated program is: it shares
this run's record, this run's budget, and this run's trace. It is not a new
run, so `<>` does not become a new thing. A program may **propose** its
successor; it does not **become** one — the same line `<>` already draws
between sight and authority.

Chains therefore accumulate across runs rather than within one: a run writes
its successor, a host keeps it, and the next run's `<>` is that successor. The
host is where a revision is reviewed before it costs anything, which is the
property the collection's `pr-program` was written to preserve.

### What it cannot do

Quote and unquote compose syntax **written in the source**. A program that
arrives at run time cannot be spliced into a macro template, because the
template's arguments come from the program text, and Rebis has no
destructuring — no way to take a generated form apart and rebuild it.

So metaprogramming here is *wrapping the generator*, not transforming its
output: `{(>< …)}`, `(+ context (>< …))`, `(% gate (>< …) fallback)`. That is
most of the value, and it is less than a Lisp reader will expect.

### Choosing the authoring context

The runtime prepends an authoring context ahead of every `><` request — what
Rebis is, which forms exist, what a generated program is expected to look
like. By default that is the full context: enough to write anything `><` can
be asked to write, including a generated subsystem with its own self-healing
and self-rewrite machinery.

A leading `:minimal` or `:full` operand chooses which context this firing
gets:

```rebis
(>< :minimal "Write a two-stage program: work it out, then check it.")
```

`:minimal` names only the core executable forms — a quoted prompt, `$`,
`->`, `<-`, `[m]`, `%` — and says nothing about generated subsystems,
self-healing, or self-rewrite. Neither marker is itself interpolated into
the request; both are consumed before the remaining operands are joined the
way `$` joins them. Any other leading operand, including no marker at all,
keeps the full context exactly as before — this is additive, not a new
requirement on existing `><` calls.

The reason to reach for `:minimal`: the full context is vocabulary for the
biggest thing `><` can be asked to do, and a firing that only ever needs to
write a short arrow pays for reading past all of it regardless. Worse than
the wasted tokens, a model handed vocabulary for a bigger job than the one
asked can reach for it unprompted — a two-stage plan does not need to know
what a self-rewrite transaction is.

A third shape names exactly which forms rather than picking a preset size: a
quoted list of prompts, each one a form's name, assembles a context from only
those forms' own explanations.

```rebis
(>< '("->" "%") "Write a two-stage program: work it out, then check it.")
```

A single name may be quoted alone, `'("->")`, rather than as a one-item list.
Every name is looked up independently — there is no explanation here that
silently requires another to make sense — so any subset composes into a
coherent, if partial, context; a name that matches nothing is skipped rather
than refused. This is the general form `:minimal` is a fixed shorthand for:
reach for the list when the two preset sizes do not fit what a specific
firing needs, and for `:minimal` when they do.

### As a mediator

`><` is an ordinary expression, so it may sit in a square's bracket like any
other mediator:

```rebis
([(>< "Decide which result is correct and write a program that returns it")]
  (attempt-one task)
  (attempt-two task))
```

Nothing about deterministic mediation applies — `><` is not pure symbols — so
this always fires a model and always runs what it wrote, receiving the
branches' accepted answers as `INPUT` in the same `RESULT n:` transport every
other mediator reads. The generated program's answer becomes the square's
result: a judge that decided the branches agree can write the cheapest thing
that says so — a single quoted prompt restating the answer — while a judge
facing real disagreement can write a whole verification or repair stage
instead. Both cost the one firing every mediator costs at minimum; only the
second one's generated program costs more, and only because it asked for
more. `std/escalate` builds the harness-shaped conveniences on this
composition — the same attempt-and-judge shapes `std/harness` builds on a
fixed judge.

## Close

`(</> A …)` is the program's exit. `<>` opens the program again; `</>` closes
it. The operands run in source order exactly as a group's do, and their answer
becomes the answer of the **boundary** the close sits in: the innermost
enclosing imaginary space, or the run itself when there is none.

```rebis
(= draft (%? (.) "Write the first draft")
   (% (-> draft "Is this finished? 1 or 0")
      (</> draft)
      (-> draft "Improve it once" <>)))
```

Seven properties are normative:

1. **Nothing after the close runs inside its boundary.** Every form between the
   close and its boundary is skipped — groups, arrows, gates, bindings, squares,
   and re-entries through `<>` or a self-calling macro alike. Skipping is not a
   failure, so it raises no diagnostic.
2. **A space is the boundary.** `{… (</> A) …}` answers `A`, the space's usual
   crossing rules apply to it, and the space's own continuation runs as it
   would have.
3. **The run is the outermost boundary.** A close no space catches ends the run
   with its answer.
4. **Dynamic extent.** A macro expands in place, so a close in a macro body
   closes the caller's boundary. This is what lets a library offer an early
   exit.
5. **Squares.** A close inside a branch ends the square before its mediator.
   Branches evaluating concurrently finish, their answers are discarded, and the
   first close in source order is the one that closes — the order everything
   else in a square merges in, so the answer does not depend on scheduling.
6. **`(</>)` closes with nothing.** A stop, distinct from not closing.
7. **It fires nothing and only lowers cost.** The checker's cost floor stops
   counting at any form that may close — a close, a call whose body may, a
   `><` whose program might — so a floor never charges for work a close can
   skip. A `{ }` catches, so what follows one is still charged.

A close passes through a `%?` rescue: it is the program meaning to stop, not
a failure to repair.

`</>` is **not authority**, and does not breach what `<>` draws: a run that ends
itself directs nothing outside itself. Pause, resume and revision remain the
supervisor's.

## Values

A Rebis expression answers with **text** or with **syntax**. Four properties are
normative:

1. **`'A` answers with `A` as syntax, and fires nothing.** Quoting is the
   operator that says *this is syntax, not work*; holding syntax is not work.
   The quote is stripped, so `'A` answers with `A` rather than with `'A`.
2. **`'()` is the empty list**, and quote position is the only place an empty
   group is legal. Elsewhere it stays an error, because elsewhere it denotes
   nothing. Dispatched by position, like the two planes — no new glyph.
3. **A name bound to syntax runs when it is called.** `(= p '(…) (p))` is
   `eval`, and it requires no operator. Macros resolve first, so nothing
   written before this existed can change meaning.
4. **Text may fill a hole in syntax. Text may never become structure.** Syntax
   has exactly three written constructors, `'`, `` ` `` and `<>`, and one
   earned constructor, `><`, which fires. No path turns text into operators: a
   backtick fills a text hole with held text, which is a leaf.

(4) is what keeps (3) compatible with cost readability. The set of prompts a run
can produce is bounded by what was written plus what was paid for — the
invariant stated precisely, and enforced by which constructors exist rather than
by a discipline a programmer maintains. A model's answer is text, and stays
text.

A run also has a **nesting limit**, distinct from the expansion budget. The
budget bounds how much re-entry a program does; the limit bounds how much of it
is on the stack at one moment. They are not the same and one does not imply the
other: `("work" <>)` re-enters its own root, so every expansion is also a frame.

Three properties are normative:

1. **Exceeding it is a diagnostic**, like every other exhausted budget. A
   runtime that aborted the process would end the run it was supposed to make
   auditable.
2. **Tail positions cost no frames.** They are trampolined, so a terminating
   loop of any length runs at constant depth and this limit does not bind it.
   Operand-position recursion costs one frame per level, which is true of every
   Lisp.
3. **The limit is the host's to set.** The default is sized for the smallest
   stack a caller is likely to have, and a host that gives the interpreter a
   real stack raises it — Kaos runs on 256 MiB and sets 32768. A limit declared
   above what the stack can honour is not a limit; it is a crash with a number
   written next to it.

### Lists

A quoted group is a **list**, and a list is a value like any other. Five
properties are normative:

1. **`'(a b c)` is a sequence, whatever its head is.** The application reading
   is applied by `normalize` at expansion, not by the parser, so a list of
   numerals is a list and not a call to its first element. Unquoted, a group
   headed by a symbol is still a call — nothing outside a quote moved.
2. **`$` appends, with `'()` as the identity.** Every operand must be a list;
   a mixed assembly is the text construction `$` has always been, because `$`
   reads its operands rather than running them and cannot ask which was meant.
3. **`^` reverses**, and remains an involution: `(^ (^ E))` is `E` on text,
   quantity, and lists alike.
4. **`+` frames the elements.** A framing reaches everything inside its scope,
   and a list's insides are its elements — the same sentence as "every prompt
   sees it" and "every quantity is shifted".
5. **`,` gathers where a name is bound and spreads where one is called.** Its
   meaning is *a list goes here*; the position decides the direction. A
   gathering parameter is written last, makes arity a floor rather than an
   equality, and is itself a request to spread — a list handed to one arrives
   as its elements.

`[count]` and `[empty]` read a list as readily as they read branches.

`car` and `cdr` are not operators and never needed to be: a parameter list
already destructures, so a head and a tail are what `(a ,more)` gives.

### Held text

`'"…"` — a quoted prompt — is **held text**: a prompt that is not asked. Three
properties are normative:

1. **Executed, it answers its characters** and fires nothing. It is traced like
   a bound name, with no prompt and no cost, so a mediator over held items reads
   them as its `RESULT` blocks.
2. **Interpolated, it contributes its characters**, without quotes.
3. **It is a leaf.** It is the one quote that answers text rather than syntax,
   because a prompt's syntax *is* its characters; there is nothing structural
   in it to hold.

It is the element `?#` builds its lists from and what a backtick fills a text
hole with, and it is how a literal string is written where a prompt would fire.

### Quasiquote

`` `A `` is a quote whose `,name` holes are filled **when the backtick runs**,
from what those names are bound to at that moment. Six properties are
normative:

1. **Otherwise it is `'`.** It fires nothing, answers syntax, and `` `() `` is
   the empty list. `` `<> `` is the program.
2. **Syntax splices as itself.** A hole bound to a syntax value is replaced by
   that syntax.
3. **Text arrives held.** A hole bound to text — or to a context selection,
   rendered — is replaced by `'"…"`. Property 4 above is preserved.
4. **An unbound hole stays a hole**, for a macro or a lambda's own parameters
   to fill later. `` `(~ (x) ($ ,k ,x)) `` fills `k` and leaves `,x` to the
   lambda.
5. **It reaches through nested `'` quotes** — capture is its purpose — and stops
   at a nested backtick, which owns its own holes one level down.
6. **A macro parameter fills it at expansion**, like a template's; hygiene
   renames follow into it, so `,k` over a name the macro body bound captures
   that binding and not a caller's.

`'` fills nothing, ever. That is what keeps every program written before the
backtick meaning what it meant.

### Anonymous abstraction

`~` may omit its name — a list after it opens a parameter list, a word names
the macro — and what it produces is a **value**, not a definition. `=` names
one and a call site runs it, which is the path a quoted program already takes.

An anonymous `~` is inert syntax carrying no environment, so a free name in its
body resolves where it is applied rather than where it was written. **Capture is
written, with a backtick**: `` `(~ (x) ($ ,k x)) `` fills `k` where the backtick
runs, so the lambda carries it — and every captured name is marked on the page
where it is used. That is lexical capture without a hidden environment, which
is the one form of it compatible with cost readability.

Quantities are deliberately **not** a third kind. A quantity crossing out of the
numeric plane is its decimal text and a numeral crossing back in reads as
itself, which is what lets `|($ n 1)|` compose with a `(= n …)` written in the
text plane. An extent is not a fourth: many quantities cross out as the list
they are, and a list is syntax, which is a kind that already existed. That is
why a vector a run computed spreads with `,`, destructures into a parameter
list, and counts with `[count]` without anything being taught about it.

Syntax renders through the one formatter the mandala and the record use, so a
value shows the same text on the page, in a trace, and in evidence.

## Macro hygiene

A macro body's own bindings are renamed at each expansion. Three properties are
normative:

1. **A name the body writes with `=` is private to that expansion.** It cannot
   capture a name the caller wrote, and two expansions of the same macro — including
   a recursive one — never share it.
2. **A name arriving as an argument is never renamed.** The caller's spelling is
   the caller's; substitution is unaffected. In Rebis the two cases are already
   distinguishable by syntax, because a parameter reaches the body through `,`
   and a written name does not.
3. **The renaming is invisible.** Every place a name is shown — formatter,
   mandala, diagnostics, trace, record — shows what was written. Auditability is
   the language's claim, and a trace full of generated names would cost more
   than the capture it prevents.

Two exemptions, both deliberate. **`it`** is never renamed, so an anaphoric
macro — the one form whose contract is that a name crosses the boundary — still
works. **Parameter names** are never renamed, because a parameter is a
substitution site rather than a binding.

Bindings inside a nested quote are left alone: a `=` in a template being
*produced* belongs to whoever eventually runs it, not to this expansion.

This needs no operator. `gensym` would have been the twenty-third, and the
reason it is not needed is that the expander can tell a written name from a
substituted one without being told.

## The numeric plane

`|A B …|` is the other pole. Inside it the values are quantities and every
operator means what its abstract sense becomes when applied to one.

**Nothing inside fires.** A prompt cannot be asked here, only read, so the plane
costs zero model calls — which is what keeps cost readable off the page: you see
the boundary, and you know it spends nothing. `(>< …)` is the single exception,
because it must ask to have anything at all.

| operator | text plane | numeric plane |
|---|---|---|
| `$` | assemble text | **the monoid operation** — addition, entrywise over many |
| `[M]` | branches converge | **fold**, with `M` the operation; one extent is itself a many |
| `^` | orientation dual | **inverse** — negation |
| `%` | choice from `0`/`1` | unchanged; a comparison answers `0` or `1` |
| `/` | route to a model | **the regime** — modulus |
| `+` | frame every prompt inside | **frame every quantity written inside** — a shift |
| `( )` | ordered boundary | a sequence; the value is the last |
| `=` | name one answer | name one quantity, computed once |
| `->` | feed forward | composition; the stage reads `it` |
| `?` `<>` `!` `{ }` `~` `#` `'` `,` | as written | the same meaning over quantities |

Ten properties are normative:

1. **Quantities are integers and rationals; never floats.** A third added three
   times is exactly one. A language whose pitch is that a run can be audited
   must not put `0.30000000000000004` in a trace and ask a reader to accept it.
2. **Overflow, division by zero, and a regime of zero are diagnostics**, not
   saturated values. A budget that silently became negative is worse than a run
   that stopped and said so.
3. **A quantity crossing out is its decimal form, and a numeral crossing back in
   reads as itself.** This is what lets the planes compose: a value bound by `=`
   in one is usable in the other.
4. **Text becomes quantity only through a crossing.** A bare prompt in the plane
   is refused rather than given a default reading — `([gematria] …)` and
   `([length] …)` are readings the caller chose, and the runtime chooses none.
5. **`-` exists here and nowhere else.** It is an ordinary word character in the
   text plane, where 256 of 257 library macro names are hyphenated; inside the
   boundary there are no macro names, so the glyph is free. It is also not
   needed: `^` is the inverse and `$` assembles.
6. **Arithmetic has no orientation**, so the plane is a fixed point of the dual
   entire — `^` inside it negates, and `(^ (^ E))` is `E` in both readings.
7. **A framing reaches the leaves of its scope, never the scope's answer.** In
   the text plane `+` reaches every prompt in the subtree; here it reaches every
   quantity *written* in the subtree, which is the same statement with this
   plane's values in it. So `|(+ 10 ([sum] 1 2 3))|` is `36`. Applying a shift
   to a result once is `$`, and needs no second operator.

   Two consequences fix the meaning of "written". A **name is not a literal** —
   it stands for a quantity settled elsewhere, so it is not shifted, exactly as
   a port's value in the text plane arrives worded and is not framed a second
   time. And a framing's own quantity is **read outside the framings in scope**,
   so nested framings accumulate without compounding; the text plane agrees,
   because a framing is interpolated rather than fired and only a firing
   consults the enclosing context.

   A framing shifts and does nothing else. Applying an arbitrary function to
   each element of a scope is not expressible, and the plane does not pretend
   otherwise.
8. **Rounding is requested at a grid the caller names**, never applied
   silently. Exactness compounds under iteration, so a plane with no way onto a
   coarser grid eventually answers something unreadable; `([round] value limit)`
   bounds the denominator and gives the best rational within that bound. A
   rounding the runtime performed at a precision nobody chose would place an
   unstated assumption inside every answer, which is the same objection as (1)
   from the other side.
9. **A quantity is a flat part and a turned part.** `^` is an involution, so it
   is a half turn; `i` is the quantity whose square is `^1`, and a quantity is
   therefore `flat + turn·i`. Every operator above extends to it in the one way
   that keeps its laws, and what does not extend — order, a regime, an
   irrational magnitude — is a diagnostic rather than an invented answer. See
   below.
10. **A value here is one quantity, or many.** A quoted list is an *extent*:
    `'(1 2 3)` is a vector, `'('(1 2) '(3 4))` is a matrix, and the quote is
    what tells either from `(1 2 3)`, which is a group answering its last —
    the same distinction the syntax plane already draws. Every operator above
    extends to many in the one way that keeps its laws, and five mediations
    name what arrangement has that arithmetic does not. See below.

### The quarter turn

`^` negates, and negating twice is the original. That makes `^` a half turn of
the plane, and asking what a *quarter* turn is gets no rational answer — so the
plane holds one more kind of quantity. `i` squares to `^1`.

It needs no operator of its own, because the operators it needs were already
here: `$` assembles and `[product]` multiplies, so `($ 2 ([product] 3 i))` is
`2+3i` out of glyphs nobody had to add. `i` is a numeral, exactly like `42` and
`3/4`, which is the whole of the new syntax.

```rebis
|([product] i i)|                          -1     — the reason it exists
|($ 2 ([product] 3 i))|                    2+3i
|([product] ($ 2 ([product] 3 i)) i)|      -3+2i  — a quarter turn applied
|([reciprocal] ($ 1 i))|                   1/2-1/2i
|([conjugate] ($ 2 ([product] 3 i)))|      2-3i
|([flat] ($ 2 ([product] 3 i)))|           2
|([turned] ($ 2 ([product] 3 i)))|         3      — how far, as a flat quantity
|([norm] ($ 3 ([product] 4 i)))|           25     — a² + b², always exact
|([abs] ($ 3 ([product] 4 i)))|            5
```

Four rules are normative:

1. **A flat quantity is unchanged in every respect.** The turn is invisible
   until there is one: `|($ 1/3 1/3 1/3)|` still prints `1`, and a turned part
   that cancels prints as a plain number rather than as one with `+0i` after it.
   Every program written before the turn existed answers exactly what it did.
2. **Exact or refused, as everywhere else in the plane.** Multiplication crosses
   the parts over and division goes through the conjugate, so both stay exact —
   a turned denominator becomes flat and never needs approximating. A magnitude
   is the square root of the norm and is usually irrational; `[abs]` answers when
   it is exact and otherwise refuses and names `[norm]`, which always is. This is
   (8) again: the plane does not approximate at a precision nobody asked for.
3. **What has no order says so.** There is no arrangement of the turned
   quantities that multiplication respects, so `[less]`, `[more]`, `[max]` and
   `[min]` are diagnostics on one, and `/` is too — a remainder needs a sign to
   carry. Answering `0` would be a wrong answer in the shape of a right one, and
   `%` reads `0`, so a branch would then be taken on it. `[same]` is structural
   and needs no line to sit on, so it reads a turn as readily as a number.
4. **A bound name still wins over the numeral.** `i` is looked up before it is
   read, so a program with its own `i` — a loop counter, a macro parameter — is
   unaffected. A word that merely ends in the unit is a word: `pi` and `std-i`
   are names, because the coefficient is parsed rather than assumed.

The written form `2+3i` is what a turned quantity crosses out as, and it reads
back in — which is (3) holding for the two-part form. `+` is an operator in
source, so a *literal* in a program is written with `$`; the joined form is what
a quantity prints as, and therefore what a binding has to be able to re-read.

This is not the imaginary *space* of `{ }`, which is a modality of memory and
shares nothing with it but a word mathematics chose badly.

### Extent

A quantity may be many quantities. The written form is the one lists already
had, so nothing was added to say it:

```rebis
|'(1 2 3)|                                 (1 2 3)   — a vector
|'('(1 2) '(3 4))|                         ('(1 2) '(3 4))   — a matrix
|($ '(1 2) '(3 4))|                        (4 6)     — the monoid, with a shape
|(^ '(1 2))|                               (-1 -2)
|([product] 3 '(1 2))|                     (3 6)     — scaling
|([product] '(1 2) '(3 4))|                11        — the inner product
|([product] '('(1 2) '(3 4)) '(1 1))|      (3 7)     — an image
|([product] '('(1 2) '(3 4)) ([identity] 2))|  ('(1 2) '(3 4))
|([transpose] '('(1 2 3) '(4 5 6)))|       ('(1 4) '(2 5) '(3 6))
|([determinant] '('(1 2) '(3 4)))|         -2        — exactly, or exactly not
|([reciprocal] '('(1 2) '(3 4)))|          ('(-2 1) '(3/2 -1/2))
|([solve] '('(2 1) '(1 3)) '(5 10))|       (1 3)     — a·x = b, exactly
|([rank] '('(1 2) '(2 4)))|                1
|([norm] '(3 4))|                          25        — always exact
|([abs] '(3 4))|                           5         — when its root is
```

Six rules are normative:

1. **The quote is what makes it many.** `'(…)` is an extent wherever it is
   written; `(…)` remains a sequence answering its last. Its elements are
   quantity forms rather than inert syntax — nothing in this plane costs
   anything to evaluate — so `'(x ([sum] a b))` builds a vector out of what a
   run worked out. What is written inside `'(…)` is data, though: a group
   headed by a symbol there is a list rather than a call, and a `,` there is
   one quote deeper than a macro's own template. So a call or a parameter that
   belongs in a written vector is bound outside it with `=` and reaches it as a
   name.
2. **Every operator extends the one way that keeps its laws.** `$` adds side by
   side, `^` negates entrywise and is still an involution, `/` and `[round]`
   and the parts of the turn reach the leaves, and `[M]` folds. A fold given
   one extent converges what that extent holds, which is why `([sum] '(2 4 9))`
   is `15` and `([sum] u v)` is a vector.
3. **`[product]` is the product, whichever product the shapes mean.** A lone
   quantity scales, two vectors contract to their inner product, a matrix and a
   vector give an image, two matrices compose. It is one operation of which the
   plane previously knew only the one-by-one case, and `[reciprocal]` remains
   its inverse — which is therefore the matrix inverse.
4. **Addition needs agreeing shapes; multiplication does not.** That asymmetry
   is the subject's own: scalar multiplication is part of what a vector space
   is and scalar addition is not. A uniform shift is `+`, which already reaches
   every quantity written in its scope, so `(+ 10 '(1 2))` is `(11 12)`.
5. **What needs one quantity says so.** A gate, a regime, a framing's shift and
   an order all want one, and each refuses many rather than reading the first
   entry — a wrong answer in the shape of a right one. `[same]` is structural
   and reads an extent as readily as a number.
6. **An extent crosses out as the list it is.** Property 3 for many: a lone
   quantity crosses out as its figures, an extent as syntax the rest of the
   language already carries — `,` spreads it, a parameter list destructures it,
   `[count]` counts it, and a name bound to it reads back here as the same
   extent.

Exactness is the point of it. A determinant is exactly zero or exactly not, a
solved system is the answer rather than a residual, and an inverse has no
condition number because nothing was ever rounded — which is the same argument
(1) made about floats, arriving at its use. What that costs is room: elimination
multiplies numerators together, so a large or badly scaled matrix ends in an
overflow diagnostic rather than a wrong answer carried quietly forward.

Eigenvalues are absent for the reason `[abs]` sometimes refuses: the roots of a
characteristic polynomial are irrational in general, and a plane that will not
invent a square root will not invent those either. Whether a *given* quantity is
an eigenvalue is a determinant, and that is exact — `std/linear` writes it out.

`[root]` is here for the same reason: the exact square root where the plane has
one, including a negative quantity's, whose root is turned. Irrational, it
refuses.

### Why this is enough for all of arithmetic

Addition is the plane's own, and every level above it is a fold of the level
below — so one higher-order macro reaches all of them:

```rebis
(~ hyper (op unit n x)
  '|(% ([same] ,n 0) ,unit (,op ,x (hyper ,op ,unit ($ ,n (^ 1)) ,x)))|)
```

Hand it addition and it multiplies; hand it that and it raises to a power, and
onward without end. Recursion is a macro calling itself through a gate, exactly
as every Rebis loop already is, and bounded by the same expansion budget.

### Measuring the run

`<>` is the program; in this plane it is the program **measured**. The crossings
`[calls]`, `[atoms]`, `[record]` and `[lines]` read what a run has done — how
many model calls it has made, how large it is, how much the record holds on a
subject.

`[calls]` counts actual oracle-start events, including failed or refused attempts,
not free trace steps. Isolated parallel branches count their own starts; the
parent includes branch events after merging.

The numeric crossings `[context-count]`, `[context-tokens]`, `[context-charge]`,
`[context-charges]` and `[context-spans]` each require exactly one context tree.
They return respectively node count, total occupied tokens (including whitespace),
total charge, an ordered vector of node charges, or an ordered vector of occupied
token counts. Empty selections yield zero totals or empty vectors. Totals count
per selected node, including overlap when an ancestor and descendant both occur.
These are full-selection readings, independent of excerpt rendering.

A tree operand may be a bound value, `(.)` for an incoming tree, `?< ... >`, or
pure macro expansion into those forms. Other operands are diagnostics and must
not execute prompts, host reads, imports or generated programs. Operand traversal
and the reading share one `context_visits` budget; existing nesting and expansion
limits also apply. A zero work budget disables these observations. Charge is a
retrieval weight, not confidence. Standard wrappers and application contracts
are specified in [STD_CONTEXT](STD_CONTEXT.md).

That is the reflective pole, and it is what a program needs to judge its own
cost without asking a model whether it improved.

## Supersession

`(* topic A)` runs `A`, answers exactly what `A` answered, and between the two
buries what the record held on the topic. The topic interpolates by the rules
`$` uses and never fires.

It exists because the record otherwise cannot be corrected. Every accepted
answer stays evidence at full strength for the life of the run, and only *ties*
break toward the newer line — so a finding contributed at stage one and
overturned at stage seven is still recalled at stage nine, at full weight. A run
that changes its mind holds both beliefs and cannot say which it means.

Five properties are normative:

1. **Burying is a tombstone, not a removal.** A line's id is its index, and both
   `Flashback` and `Concept` carry ids; deleting from the middle would renumber
   everything after it and invalidate ids already handed out. Buried lines keep
   their ids, the record keeps its append order, and a flashback that has
   already resolved cannot change its mind.
2. **Only lines OLDER than the form are eligible.** The mark is taken before `A`
   runs, so the correction — appended by whichever prompt produced it — is never
   buried by its own supersession.
3. **Direct token matches only; the topic is not broadened.** Broadening exists
   so a recall can *find* related evidence. Using it to destroy evidence would
   let a supersession about the parser bury lines about the tokenizer merely
   because the two co-occur. The cost is real and accepted: a lower-ranked
   near-miss may survive and resurface.
4. **A declined answer buries nothing.** `nothing`, in any case, leaves the
   record exactly as it was — otherwise a failed correction would delete the old
   belief and leave none.
5. **What was buried is reported**, in an `ExecutionEvent::Superseded` carrying
   the raw text. This is the only operation in the language that makes evidence
   unreachable, and one that did it quietly would be worse than not having it.

Buried text remains in the trace. Invisible to memory, visible in the run's
account of itself — the same split an imaginary space draws.

Inside `{ }` a supersession needs no rule: the record is already a clone, and
the burial is discarded with everything else when the boundary closes.

## Invariants

`(@ check A)` holds a rule across every arrow inside `A`. After each stage the
check runs with the pair as `INPUT:`, carried by the same `RESULT n:`
transport a square uses — `RESULT 1` is what flowed in, `RESULT 2` is what the
stage answered — and must answer with exactly one `0`-or-`1` token, read
exactly as `%` reads a condition.

The labels are the documented transport rather than any of this form's own: an
edge handed to a check is structurally what a square hands a mediator, two
values in order, and the runtime authors no prompt text anywhere.

It scopes like `+`: over the whole subtree, at any depth, including arrows
inside macros the body merely calls. The resemblance ends there, and the
difference is the expensive one. `+` **modifies** what is asked and is free —
the framing interpolates and fires nothing. `@` **inserts a call** at every
arrow and can stop the run. One is a change of wording; the other is work.

It cannot be a macro, and that is why it is an operator: a macro wraps a form,
but it cannot reach into a chain the caller wrote and instrument the arrows
between its stages.

Four properties are normative:

1. **A refusal stops the scope.** Everything remaining inside the `@` is
   skipped, and the form itself answers nothing. An invariant that reported and
   carried on would be a comment that costs a model call.
2. **A returned value is not enough to stop a chain.** A refused arrow's own
   answer is already `None` — see `docs/ALGEBRA.md`'s note that absence
   survives a hop as `None`, not as empty text — so the very next stage sees
   nothing, but nothing stops a *later* stage two or more arrows down from
   producing a fresh answer of its own and the chain quietly continuing past
   the refusal. The refusal is therefore a state of the run, cleared when the
   declaring scope closes, not merely an absent value one hop can swallow.
3. **Invariants do not apply inside their own check.** Otherwise checking an
   edge would check the check's edges, and theirs, without end.
4. **An answer that is neither `0` nor `1` is the failure `%` reports**, for the
   same reason: a rule that answered prose decided nothing.

Cost is one check per arrow, and it is the caller's to weigh. With a model judge
that is a call per edge; through `std/seam`'s port it is free, which is the
shape a mechanical invariant wants anyway.

A subtree containing no arrows costs nothing at all.

## Imaginary spaces

`{A B …}` is a boundary identical to a parenthesised composition in nesting,
operand order, and value. Its operands run in source order and the last one's
answer is the space's answer. The one difference is **what becomes evidence**.

The body is evaluated against the record as it stands, so every append an inner
stage makes is visible to the stages after it — a flashback inside a space
reaches what that space itself has just learned, and an arc inside one behaves
exactly as it does outside. When the boundary closes, the record is restored to
the state it held when the boundary opened, and the space's own answer is
appended as an ordinary accepted answer.

Four properties are normative:

1. **An imaginary space performs no model call of its own.** `{A}` costs
   exactly what `A` costs; the boundary is free, like a dream and a flashback
   and for the same reason.
2. **Exactly one answer crosses.** Everything the body produced is discarded
   with the restored record; the space's own answer is appended in its place,
   under the same rule every append follows — an answer of `nothing`, in any
   case or with any surrounding space, appends nothing.
3. **The crossing is a production, not an insertion.** The answer enters the
   record at the moment the boundary closes, in ordinary append order. Nothing
   is written retroactively, so the record remains ordered by production and a
   flashback that has already resolved can never change its mind.
4. **A dream inside a space keeps for the PLANE, not the run.** `(! A)` under a
   boundary leaves `Orchestration::kept` untouched — a mark to outlive the run,
   made inside something that did not happen, is the one leak the boundary
   exists to prevent — and instead joins the run's **imaginary store**. This is
   silent rather than fatal, so a macro carrying a dream stays callable in both
   positions.

### The imaginary store

Every space reads the store on the way in and commits its own marks on the way
out. It is neither the record nor `kept`: it is the plane's own memory, and it
is what keeps a space from being amnesiac.

Without it a space cannot learn. Three explorations of one subject explore the
same dead ends three times, because the record that would have told the second
one is exactly the record a space discards. A dream inside a space says *this
much of what I tried is worth the next attempt knowing*, and the next space
reads it through an ordinary flashback at no cost.

Four rules:

1. **Entry injects.** On opening a boundary, every line the store holds that
   the working record does not already hold is appended to that working copy.
   A flashback inside the space therefore reaches real evidence and the plane
   together, with no change to how recall resolves.
2. **Exit commits.** Marks made inside a space join the store when the boundary
   closes, not when they are made. A mark is already in its own space's working
   record as an ordinary answer; committing it immediately would let entry
   inject it again and rank a duplicate above what it was compared against.
3. **The store never becomes evidence.** It lives beside the record, is
   injected only into copies that are discarded, and reaches
   `Orchestration::kept` never. Outside a space it is unreadable.
4. **One store per run, read as of the reader's own opening.** Nesting
   relativizes the *record*, not the store. A mark is readable by everything
   imaginary that runs after the space that made it closed — a later sibling,
   a later top-level space, and the enclosing space itself, which read the
   store before its child existed and is injected with the child's marks when
   that child closes. Depth does not scope the store; only the real plane is
   outside it.

The store is dropped when the run ends. A plane mark outlives the space it was
made in and nothing more — which is exactly the guarantee `kept` makes about
the run, one level down.

Nesting makes the modality relative. An inner space restores its *enclosing*
space's record and appends into that, so its answer is real only with respect
to the frame it crossed into. Only the outermost crossing reaches the run's own
record.

The work still happened. Every firing inside a space appears in the trace and
in `Orchestration::firings`, because a run must show what it speculated as
plainly as what it concluded. A space suppresses evidence, never observability.

A space is one-way for *authorship*, not for *content*. A flashback inside one
may reach real evidence, and the space's answer may carry that text back out as
the crossing. What a space cannot do is make something evidence that it
invented; it can re-emit what it read. This is intended — a private
deliberation that could not quote what the run already knew would be useless —
but it means a space is not a confinement boundary for text.

`{}` is a fixed point of orientation inversion in the sense that the boundary
itself is untouched: the dual recurses through it and exchanges the arrows
inside, so a route written in a space still inverts into its retrograde and
`(^ (^ E))` is still exactly `E`. Modality is not orientation.

An empty space is a syntax error: there is nothing to imagine.

### What a space does not isolate

A space isolates the **record**. It does not isolate the world.

Nothing in the language reaches a filesystem, a network, or a process, so
nothing in the language can withdraw what a host's tool agent did while a space
was open. A host that lets prompts act — editing files, running commands,
calling services — and wants those effects to be discardable too must supply
that isolation itself, and must say plainly when it cannot. The language's
guarantee is exactly this: what happened inside is not remembered. Whether it
also un-happened is the host's word, not the core's.

## Obtaining

`(&)` obtains a value from outside and answers with it. `(&: source)` obtains
the value of a source the program named. Both are **expressions**: they take no
body, bind no name, and go wherever an expression goes.

That is the whole operator. Naming what it obtained is `=`; framing a block
with it is `+`. One job each, which is why obtaining needs no port names —
and port names were the previous design's defect, because a name the program
declared and the host had to recognise made every program depend on a set of
host-known words that appeared nowhere in the source.

The seam is `Inlet`, and its two methods are the two forms:

- `ask(label)` — no source is named, so the host chooses one, and may block
  until a value arrives. This is the language's "stop until it receives input".
  `label` is the name an enclosing `(= name …)` will bind the value to, when
  there is one, so a host that must ask a person can say what it is asking
  for. It is a courtesy: nothing routes on it.
- `load(source)` — the program named something. **Defaulted to nothing**, so a
  host grants access by writing the method rather than by forgetting to forbid
  it. A program may *name* a file; it cannot open one.

Three properties are normative:

1. **Obtaining fires no model.** It appears in the trace like a flashback —
   no prompt, no cost — because a run must show what it was handed as plainly
   as what it asked, and because an arrow reads its producer's value out of the
   trace.
2. **The obtained value enters the record**, as every accepted answer does, and
   is available to later recall.
3. **Nothing obtained leaves the name unbound**, diagnosed, and the program
   continues — a program's structure survives a host that wires nothing.

`&:`'s operand interpolates exactly as a `$` operand does, so a source may be
built from parts and nothing fires while building it.

## Framing

`(+ context body)` runs `body` with `context` in front of every prompt inside
it.

The context interpolates as a `$` operand does — nothing fires — so `+` costs
exactly what its body costs. A prompt inside receives, in order: the framing,
its own text, then whatever an arrow delivered as `INPUT:`. This is the one
place the runtime puts anything ahead of a program's own words, and even here
the words are the program's.

Four properties are normative:

1. **Framings accumulate, outermost first.** Nesting is narrowing — the same
   thing indentation means everywhere else in the language. This is unlike the
   model selector, which overrides: two selectors are a contradiction, two
   framings are a paragraph.
2. **The context is interpolated once**, where the `+` is written, not once per
   prompt. A framing that re-read its source for every prompt would be a
   different framing each time, and the point of framing is that it does not
   move.
3. **The framing does not enter the record.** Framing is not evidence. Appended,
   it would appear in every later recall on any overlapping topic and drown the
   findings — and the more carefully a program framed itself, the worse its
   recall would get.
4. **Attachments are in scope where the framing is.** A value obtained with
   `&:` may carry files; they reach a model when a `+` puts that value in
   scope, and they leave when it does. Scope is the whole addressing scheme,
   so a reader can point at exactly the prompts that see a picture: the ones
   written inside the block.

Global framing is `+` at the outermost level. There is deliberately no
"from here on" form: every scope in this language is a boundary, a boundary is
something a drawing can show, and a context that applied to the rest of a file
would be a scope with no shape.

Several body forms are one body, grouped as under `=`.
## Syntax inversion

`(^ E)` computes the orientation dual `I(E)` as a pure syntax transformation:

```text
I((-> A B)) = (<- I(A) I(B))
I((<- A B)) = (-> I(A) I(B))
I((^ E))    = E
```

`I` maps recursively over programs, groups, mediator squares (mediator and
branches), quotes, and unquotes without reordering their children. Prompts,
symbols, imports, macro definitions, and an entire `$` composition or `?`
flashback are fixed
points; in particular, arrow-looking syntax inside `$` remains inert text
structure and is not transformed. Calls are the macro inversion boundary, so a
definition and its use in one inverted scope are not dualized twice. The
definition is involutive for every syntax tree: `I(I(E)) = E`.

A macro call beneath `^` is deferred until its structural expansion is
available, then the expanded result is dualized. This applies recursively to
calls revealed by another expansion and consumes the ordinary macro-expansion
budget. `%` itself is dualized recursively without swapping its 1/0
continuations. In deterministic evaluation, where no macro scope exists, an
unresolved call is a fixed point. Syntax inversion authors no prompt, performs
no model call, preserves branch/source order, and is an orientation dual rather
than a semantic inverse of arbitrary work described by prompts.

## Quote

Quote (`'`) marks a macro body as an output **template**: the quoted syntax is
returned by expansion instead of executing during it, and `,` (unquote) splices
caller syntax into it. The expanded template then runs. This is `'`'s only role;
there is no separate "data string" — a text constant is an ordinary prompt-bodied
macro (see *String composition*).

Definitions and arrows do not invoke a model themselves. An arrow always has at
least two operands; a one-operand arrow is a syntax error rather than a no-op.
Hosts must bound calls, generated text, and time.
Repeated parameters can duplicate model firings, so expanded call count must be
treated as a host-controlled resource. The reference orchestrator permits at
most 256 macro expansions per run. The reference parser accepts at most 1 MiB
of source and 256 levels of structural or prefix nesting.

## Learned functions

`(' E ...)` — an opening parenthesis, a quote, **whitespace**, then one or more
expressions — makes the block `E` a *learned function*. The whitespace is the
whole distinction: `('x y)`, with the quote attached, is still a group whose
first item is the quoted `x`. Several operands are one block, as under `*` and
`@`; `(' )` with nothing to learn is a syntax error.

The block is the function's **definition and its teacher**:

- Its **identity** is its canonical source after macro expansion (what
  `rebis fmt` prints), named `lf-` and the 16 hex digits of the FNV-1a 64-bit
  hash of that text. The same block written in any program, by hand or by a
  macro, is the same function; a different block is a different one. The
  identity never depends on the argument and never changes between releases.
- Its **argument** is the value an arrow routes into it — the same input its
  prompts would receive — or nothing.

At run time the orchestrator asks the host to **recall** the function's answer
for that argument (`Oracle::try_recall`). If the host returns an answer, the
block does not run: the answer enters the record exactly as the block's own
answer would have (as evidence and output context) and flows on through
arrows, squares and `?` unchanged. If the host declines, the block runs exactly
as if it were unwrapped, and when it produces an answer the host is shown the
argument and the answer (`Oracle::observe`). A block that answers nothing is not
observed; a recalled answer is never observed.

The language decides *what* is learnable and *what counts as its argument*; the
host decides what learning means — memorising, training a model, deferring to a
person — and when an answer is trustworthy enough to recall. A host that learns
nothing declines every recall, and the wrapper is then the identity: `(' E)`
fires exactly `E`'s prompts and answers exactly what `E` answers. A failing
learner is a runtime diagnostic (`OracleFailure`) and the block runs, so a
broken learner never loses an answer.

Each call emits a typed event: `LearnRecalled { function, input, answer }` when
the host answered, `LearnObserved { function, input, answer }` when the block
taught it. Recalls fire no model and claim no model-call budget; a taught call
fires and claims exactly what its block does. `(^ (' E))` is `(' (^ E))`: the
dual of a learned function is the learned dual. Static tools treat the wrapper
as its block: the tree draws `(' ) learned function` around it and type and
cost checking see the block.

The block's structure is also handed to the host as a **model graph**
(`LearnCall::graph`, s-expressions): each prompt or macro call is a learnable
module named by its text, `(-> A B …)` and `(<- B A)` are one chain in data-flow
order (nested arrows flatten), `([M] A B …)` is a gate whose mediator combines
the branches, a group is parallel parts, `|…|` is a numeric node, `?<…>` is a
data node, `(<-> B)` is a **think** node (B deliberated: a learner may run B's
model several times on its own state, with shared weights), `{A B …}` is an
**imagine** node (parts that model what the block is not given, which a learner
trains to predict), and any other form is one opaque module named by its source.
Unthought, effort, routes, quotes and nested `(' …)` are transparent. How many
times a learner deliberates and what it imagines are its settings. Every node has a path
id (`"0"`, `"0.1"`, …) that is the same on every run. When the block teaches,
the host receives with the answer what each module answered on the way
(`Oracle::observe_trace`), matched to modules by name in source order.

A block also says **how it is trained**, for any trainer and any kind of
student, in forms it already has; the graph carries it as `:training`
(`ModelGraph::training`, `Training`):

- the outermost route `(/ S …)` names the **student**, and `key_value` parts of
  its selector are the trainer's **settings**, kept as text:
  `(/ lora:qwen4:4b:epochs_3:rank_16 …)` is the student `lora:qwen4:4b` with
  `epochs` = `3` and `rank` = `16`;
- the outermost effort rung `(: R …)` is the student's **capacity**;
- a leading chain stage of data selectors and numeric planes —
  `(-> (?<"lm"> |(* lm tau)|) …)` — declares the **inputs**.

A block that writes none of these has an empty training section and the
learner's defaults. The route and effort still run as written when the block
teaches; what the trainer does with each setting and rung is the trainer's.
The teacher's trace is the training data for any student: each module's input
and answer is one supervised example for that stage — a network head, or a
fine-tuning pair for a language model.

Write the argument as an input, not as text inside the block. `(-> case (' "Classify the case"))`
is one function applied to many cases; a macro that splices the case into the
block's own prompt defines a new function per case, which can never be
recalled for a different one.

## Runtime diagnostics and events

Syntactically valid programs may still fail at runtime. The reference
orchestrator reports typed diagnostics for undefined macros, arity mismatches,
macro-expansion exhaustion, invalid conditional results, and host oracle
failures. These are never silently converted into successful `nothing` values.

Execution also emits typed events for prompt start/completion, routed arrow
values, mediator starts, conditional branch selection, macro expansion, syntax
inversion, and diagnostics. `orchestrate_with_observer` delivers each event synchronously so a
host can render live progress. The returned `Orchestration` retains the same
events and diagnostics for reproducibility.

`RuntimeLimits` lets a host set macro-expansion, module-import, and model-call
budgets. The reference defaults are 256 expansions, 64 distinct module loads,
and 1,024 model calls. A call is rejected before crossing the `Oracle` boundary
when its budget is exhausted.

## Percent control and loops

`%` is the only core lazy control form:

```rebis
(% condition when-one when-zero)
```

The condition runs first. Its final model answer must **contain exactly one**
`0`-or-`1` token. `1` selects `when-one`; `0` selects `when-zero`. Only the
selected branch is executed. The form always has exactly three operands, so the
branches are explicit continuations rather than an overloaded square shape.

A token is a whitespace-separated word with non-alphanumeric characters trimmed
from its ends, matched exactly. So `0`, ` 1 `, `0.`, `**1**`, and
`The correct result is 0.` all decide, and `10`, `1.000`, and `0/1` do not —
trimming only the ends leaves those as themselves, and none of them equals `0`
or `1`.

The gate reads a verdict out of the answer rather than requiring the answer to
be nothing else, because a model told to return one character routinely returns
the right verdict wearing a sentence, and refusing it spends two calls to decide
nothing. **Uniqueness is what keeps the reading honest**: `I found 0 issues, so
the answer is 1` holds two verdict tokens and its leading digit is the wrong
one, so it decides nothing and emits an `AmbiguousCondition` diagnostic. An
answer holding no verdict token at all, or none at all, emits
`InvalidCondition`. Both run neither branch.

Two things the reading deliberately does not do. It does not read words, so
`Yes` is `InvalidCondition` — matching English would be endless and untrue of
the next language. And no reading detects negation: `The answer is not 1.`
holds one token and decides `1`. A gate is the cheapest call in a program and
therefore the right place to spend a compliant model or a constrained sampler;
this reading is what makes the ordinary case cost nothing.

The same reading governs an invariant's verdict, which is a binary gate under
another name.

## Rescue

`(%? A B)` runs `A`. When `A` answers, that is the form's answer and `B` never
runs. When `A` answers nothing — `None`, blank text, or `nothing` — `B` runs
with the diagnostics `A` raised, rendered one per line, as its `INPUT:`. When
`A` declined without raising any, `B` receives exactly the input `A` was given —
so `(%? (.) seed)` reads *the value this form was handed, or the seed*, and the
runtime authors no text of its own.

Five properties are normative:

1. **Caught diagnostics are handled.** They leave the run's diagnostics and are
   carried by a `Rescued` event instead, so the trace still shows every one and
   a host does not count them against the run.
2. **Syntax and context answers are answers.** Only absent or declining text is
   a failure.
3. **A close or a refused invariant passes through.** Both mean the program
   stopped on purpose.
4. **Cost is readable.** The attempt, plus the repair at most. The checker
   prices the floor at the attempt.
5. **It is a coproduct.** The attempt and the repair must answer the same
   object, since whatever composes after the rescue receives one of them. The
   repair's domain is the failure it reads.

`(%? A (.))` answers the failure itself: the identity passes its input through.

## Items

`(?# A …)` interpolates its operands exactly as `$` does — nothing fires — and
reads the text for its items. It answers a list of held text. The reading is
deterministic:

1. When any line, trimmed, opens with an item marker — `-`, `*`, `+` or `•`
   followed by a space; one to three digits then `.` or `)` and a space; or
   `(`, digits, `)` and a space — the items are those lines with the marker
   removed. An unmarked line after an item continues it, joined by a space; a
   blank line ends it; unmarked lines before the first marker are dropped.
2. Otherwise every non-blank line is an item.
3. Items are trimmed; empty items are dropped. Text with none reads as `'()`.

Interpolated, `?#` contributes its items renumbered one per line (`1. …`). As a
spread operand, `,(?# name)` denotes its list without running anything when its
operands are names or text; any other operand is bound with `=` first.

This is the path by which a model's list becomes a list the program can spread,
count and fold over — free, and without text ever becoming structure: every
item is held text, which answers itself and never fires.

## Thought

`(<-> A)` and `(>-< A)` are wrappers that set a **thought modality** over their
body. `<->` asks that reasoning be produced and **kept in a context separate
from the record**, so only the answer becomes evidence. `>-<` asks that no
reasoning be produced at all.

Both are lexical over the subtree, exactly as a `/` route is: an inner wrapper
overrides the enclosing one, and completing that inner expression restores its
parent modality. A program that writes neither says nothing, and the host uses
whatever default it would have used.

Each takes **exactly one** expression; several are grouped with `( )`, as under
`!`. Both are fixed points of orientation inversion — thought has no direction
to exchange — so `^` inverts the body and leaves the wrapper as it is.

Neither changes what is computed. `(<-> A)` and `(>-< A)` fire exactly what `A`
fires, in the same order, with byte-identical prompts: the runtime authors no
text for either, and `tests/purity.rs` covers them with every other form. What
they change is where deliberation goes, which is why they are wrappers rather
than stores.

The host learns of the modality through `Oracle::try_fire_thinking`, whose
default implementation ignores it. An adapter with no notion of reasoning
therefore runs the program unchanged and it means the same thing.

### Effort

`(: level A)` sets an **effort** over its body: `low`, `medium`, `high` or
`max`. These are the only rungs. `off` is not among them because `>-<` already
closes deliberation, and there is no rung for the model's own default because
`<->` already asks for exactly that — the two wrappers are the ends of this
ladder and `:` names the steps between.

The form is shaped like a `/` route rather than like a thought wrapper, and
scopes like one: an inner effort overrides the enclosing one, completing that
inner expression restores its parent, and **several body forms are one body**,
as under `/`, `=` and `+`. A program that writes no effort says nothing, and the
host spends whatever it would have spent.

Effort and thought modality are **orthogonal** and compose in either order:
`(: max (<-> A))` asks for a lot of reasoning and for it to be kept apart.
Neither wrapper discards the other. Where they conflict the narrower wins —
`>-<` asked for no deliberation at all, and no effort overrides that.

`(: ,name A)` takes the rung from a value the run decided, exactly as `(/ ,m A)`
takes a model, and with the same layering: at macro expansion `,name` is a
parameter, and whatever survives expansion is a name the run looks up. A name
standing for nothing, or for something that is not a rung, is **declined with a
diagnostic and the body still runs** at whatever effort was already in scope.
This is the one place `:` deliberately departs from `/`: a refused route skips
its body because guessing a backend spends money nobody agreed to, while the
ambient effort is exactly what the subtree would have had had the form not been
written, so declining loses the rung rather than the work.

Unlike every other wrapper in this section, `:` **does** change how much work is
done — that is its entire purpose. What it does not change is what is computed:
`(: level A)` fires exactly what `A` fires, in the same order, with
byte-identical prompts. `^` inverts the body and leaves the rung as it is.

The host learns of the effort through `Oracle::try_fire_effort`, the last rung
of the same defaulted ladder, which also receives the thought modality beside
it. Its default implementation drops the effort and calls
`Oracle::try_fire_thinking`, so a host that has never heard of the form runs the
program unchanged.

The colon heads a form **only where a form can start** — immediately after `(`.
Everywhere else it is an ordinary word character, which is what keeps a model
selector such as `claude:opus5` a single word.

`[]` is only the eager mediator square. Its branches run first, then the
mediator receives their ordered results, even when the mediator is a macro
call. This keeps mediation and control flow independent.

Because a `~` body may call its own name, a `%` gate is enough to express
runtime loops without a recursion operator:

```rebis
(~ loop (value step stop)
  (% (stop value)
    value
    (loop (step value) step stop)))
```

The embedded `std/control` module builds `std-if`, `std-when`,
`std-unless`, and `std-guard` on this primitive. Those wrappers route their
condition through `std-binary`; the canonical protocol uses `$` to assemble a
single instruction prompt and the runtime still validates the exact `0`/`1` answer.

## Deterministic mediation

A square whose bracketed mediator is **pure symbols** — a symbol, or a compose
of symbols, containing at least one symbol and no other effective node — does
not run its mediator as a program and fires no model for mediation. `^` wrappers
around that symbol tree do not change the classification because symbols are
fixed points. The calculus judges instead:

1. Branches run as usual and their accepted answers are collected in source
   order (absent answers and `nothing` are dropped).
2. The mediator's symbols, tokenized by the calculus, are the judged task.
   The idiomatic spelling is a single hyphenated symbol
   (`[verified-root-cause]`), since the tokenizer splits on non-alphanumeric
   characters; a multi-word head such as `[(check value)]` parses as an
   ordinary call mediator, never as a conditional.
3. Each accepted answer is reflected to its content tokens and transported
   back onto the task through a record built from the accepted answers'
   own lines. The result is the answer's holonomy in `0..=1`.
4. The lowest holonomy wins; ties resolve to source order. An answer at
   exactly `1.0` cannot round-trip and is refused. The winning answer is the
   square's result and a `MediatorResolved` event reports its 1-based index
   and holonomy percentage. When every answer is refused the square yields
   no output.

The runtime authors no prompt text anywhere: a model only ever receives
quoted program prompts, plus the documented `INPUT:` / `RESULT n:` transport
labels that carry routed answers. Those two labels are the complete list, and
a form needing to hand a model several values uses them rather than inventing
its own — an invariant receives an edge as `RESULT 1` and `RESULT 2`, because
that is structurally what a square hands a mediator.

This is normative and checked: `tests/purity.rs` runs every form that fires and
proves each prompt is a string the program wrote plus transport and nothing
else. It is the kind of property that is broken one operator at a time, for a
good local reason each time.

## Concurrent branch evaluation

Ordering in Rebis is expressed by arrows, and only by arrows. The branches of
an ordinary square are therefore semantically unordered and mutually isolated:
each evaluates against a snapshot of the record with a branch-scoped
definition table, and no branch can observe a sibling's answers or
definitions. A runtime may evaluate them concurrently.

The reference runtime exposes this through `orchestrate_parallel`, bounded by
`RuntimeLimits::with_max_concurrency` (default 4, applied per square). The
orchestration's observable structure is independent of the schedule: firings,
events, diagnostics, and the mediator's `RESULT n` labels always merge in
branch source order, and a concurrency bound of `1` is byte-identical to
sequential evaluation. Model-call, expansion, and module budgets are shared
across concurrent branches.

Sequential forms stay sequential: arrow stages (each consumes the previous
answer), group children (source order), and `%` (condition first, then only the
selected branch).

Which of these rewrites are actually safe — is `->` associative, does `$`
have an identity, is `<-` really `->` with its operands swapped — is answered
precisely, and proven against the real interpreter, in
`docs/ALGEBRA.md`.

`_` declares structural contracts and aliases using ASCII type operators;
undeclared macros are inferred. `orchestrate` checks types before model work.
The pure `(__ TYPE term)` and `(__ TYPE left right certificate)` forms check
bicartesian closed terms and equations independently of effectful model calls.
Model-mediated `[]` and predicate `%` are outside that pure equality theory;
`^` reverses syntax and is not a typed dagger. Cost floors are lower bounds,
while runtime limits constrain actual expenditure. See
[the type reference](CATEGORY.md), [operator reference](REFERENCE.md) and
[type-system paper](../paper/category-paper.md) for scope and examples.

## Scope discipline

**Rebis is dynamically scoped, and this is a decision rather than an omission.**

An anonymous `~` produces a syntax value, and a syntax value is inert: it
carries no environment. So a macro constructed in one scope and applied in
another resolves its free names *where it is applied*, not where it was written.
That is dynamic scope — the thing Lisp spent a decade removing — and a
programmer arriving from Scheme will trip on it if it is not stated.

Lexical closure is buildable without an operator, by giving the value kind an
environment: `Closure { params, body, env }` beside `Text` and `Syntax`.
Currying and partial application sit behind that rather than beside it.

**It is not built, and the reason is the language's central claim.** A captured
environment makes what a run carries into a firing invisible on the page. Cost
readability says a program's price can be counted by reading it; a closure means
the text a prompt is assembled from may come from a scope the reader cannot see
from where the call is written. That is a real tension, not a stylistic
preference, and it deserves evidence rather than a default.

So capture is **written, not implicit**. A backtick fills its `,name` holes
where it runs — see "Quasiquote" — so a lambda built with one carries exactly
the values marked on the page, and nothing it carries is invisible. The
evidence the earlier position asked for is the generated-probe pattern: a
program that builds a worker per finding, each worker needing the finding it
was built for, which `=` alone cannot hand to a lambda that travels. A plain
`(~ (x) …)` keeps dynamic scope, documented as such.

## The empty list

`'()` is the empty list, and it is the only place an empty group is legal.

The parser refuses `()` everywhere else, because everywhere else it means
nothing: `([M])` is a mediator square with no branches and `($ )` is a
composition with no operands, and both are errors worth keeping. In quote
position an empty group means something exact — the list with no elements — so
the exception is carved there and nowhere else.

This is position dispatch, which is how the rest of the language already decides
what a form means, so it costs no glyph and no reserved word. It is still an
exception, and it is worth one paragraph rather than a footnote because
**nothing recursive can be written without it**: `'()` is the base case, and
without a base case no list recursion terminates.

`([count] '())` answers `0` rather than hitting the at-least-one-branch rule,
so emptiness is testable from both sides. `'()` prints and re-parses as itself,
like every other form.

## `$` does not run its operands

`$` **interpolates** its operands. It does not evaluate them, and this is
load-bearing: a text constant is a macro whose body is a prompt, and `$` has to
be able to read one without firing it. A composition costs one firing — its own
— rather than one per operand, and that is the property that makes a program's
price countable.

The consequence is that **Rebis has no `map`, `fold` or `filter`**, and the
mediator square is the fan-out instead.

### Why, precisely

Building a list compositionally means consing onto a recursive result:
`($ (f head) (map f tail))`. That asks `$` whether its second operand is going
to be a list, and `$` cannot know: it sees a call, falls back to text, and
fires. Lifting a lone scalar so `($ 1 '(2 3))` would cons was tried and
reverted — it makes `($ "list=" '(1 2 3))` append instead of interpolate, and
writing a list *into* a prompt is much the commoner thing.

What `$` over syntax does do, and does exactly:

```rebis
($ '(1 2) '(3))            ; (1 2 3)      — two quoted operands
(= xs '(3 4) ($ '(1 2) xs))  ; (1 2 3 4)  — a NAME bound to syntax
($ '() '(1))               ; (1)          — the empty list is the identity
```

All three are free. The one shape that falls back to text is a **macro call in
operand position**, which is exactly the shape recursion needs.

### The decision

**Leave `$` alone.** The alternatives were:

1. Leave it, and document that the mediator square is the fan-out.
2. **Position dispatch** — `$` conses in list position and interpolates in text
   position. Rejected: "list position" would have to be defined, and it changes
   what **every text-plane program costs**. That is a cost-model change and needs
   evidence, not preference; `tests/costs.rs` is the instrument if anyone brings
   some.
3. **A fold mediator over syntax** — extend `[M]`'s syntax reading past `[count]`
   and cover the need without touching `$`.

(3) was tried, and it does not cover the cases. Attempting `map`, `fold` and
`filter` with the existing forms runs into two obstacles *past* `$`:

- **A bound syntax value is applied in tail position.** `(= r (wrap 7) r)`
  reports `undefined macro 7` — the list `(7)` is normalized to a call, which is
  correct for `eval` and wrong for a list of data being returned.
- **`([empty] more)` over a gathered parameter does not gate**, reporting
  `binary gate must return 0 or 1`.

Neither is about `$`, and neither is obviously unfixable. But the gap is not one
decision away, which is what (3) was proposed on the strength of — so the
question closes at (1) rather than staying open indefinitely on a maybe.

**What this costs, stated plainly:** eleven list macros ship without the three
best-known ones, and a program that wants to transform every element of a list
writes a square with the elements written out. The square is countable and the
`map` would not have been, which is a consolation rather than a justification.
Reopen this with a program that wants `map` and a measurement of what (2) would
do to what everything else costs.
