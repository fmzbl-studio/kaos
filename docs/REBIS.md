# Rebis in Kaos

Open a Rebis run in **Runs**. In the **Program** panel each stone marks
one recorded step. Follow the path across each row, reversing direction on
the next. Select a stone to see the operation and its estimated source
location. Use **Back** and **Next** for single steps, **Replay** to play
from the start and **Latest** to return to the live run. Playback only
moves the cursor. It sends no requests and leaves the run untouched.

[Language specification (PDF)](https://github.com/fmzbl/rebis/blob/main/docs/rebis.pdf) · [Rebis in chat](AGENT_REBIS.md)

Kaos hosts Rebis through the currently selected model. Quoted strings are raw
prompts, bare atoms are Lisp-like symbols, `~` defines structural macros, arrows route
answers, `[M]` contains executable mediator code, and `(% C A B)` is the lazy
binary gate that evaluates only `A` or `B` from an exact `1`/`0` decision.
`($ ...)` interpolates a string from
the text of its operands (nothing inside it fires); standard control macros use
that form to tell a decision prompt to reply with exactly one `0` or `1`
token. `(? ...)` builds a topic the same way and answers it from the run's own
record instead of firing a model — a **flashback** over accepted evidence. It is topical rather than addressed: it returns
what the run has learned about a subject, where an arrow returns the previous
stage's exact value. Variables are macro parameters, and a text constant is simply a macro
whose body is a prompt.
`(^ E)` purely dualizes syntax orientation by recursively exchanging `->` and
`<-`; it makes no model call and applying it twice returns `E`.

The complex, nested examples in [`REBIS_CHAT_CONTEXT.md`](REBIS_CHAT_CONTEXT.md)
are an explicit authoring reference for people and documentation tooling. Kaos
does not inject that prose into `/chat` or an executing Rebis node. Every direct
chat turn is instead one quoted Rebis prompt, and every provider-backed node
receives a visible `KAOS_REBIS_AGENT_CONTEXT` data envelope containing the
branch scope, model, workspace, attachments, and exact node prompt. Rebis's own
`+`, arrows, squares, ports, and flashbacks remain the mechanisms that carry
program context; sibling branches do not receive one another's private answers.

**The program source and the initial record go to `><` only.** That form's
answer is parsed as Rebis and executed, so it is the one call that works *from*
the program rather than merely inside it; `rebis_lang::generates_source`
recognises it by the mark the runtime writes ahead of the request. Every other
node gets those two fields empty, at `PROGRAM_BYTES=0`.

They used to go to every node, and that was wrong twice over. It was
repetition — a tool agent told to run one command was handed the whole program
first, on every call of every round, which for a 7 KB program over ~30 calls is
200 KB of identical prefix nobody asked for. And it took a decision away from
the program: Rebis has `<>` for a node that wants the source and `?` for the
record, so *which* nodes see them is the author's choice, expressed where the
author made it. A host that supplies both regardless makes those forms
redundant and makes the cost a reader counts off the page a fiction.

Rebis is the default Kaos screen. Press `Ctrl-K` to open the command palette.
The legacy `Ctrl-/` chord is still recognized too (including the `Ctrl-_` and
unit-separator encodings that older terminals emit). The
list filters as you type; Up/Down scroll it, Tab completes, and Enter executes.
A Rebis file may contain multiple top-level forms like a Lisp file. Kaos parses
them as one implicit program scope, so a top-level `~` definition is available
to later forms without a redundant outer group.
A new unnamed workspace initially shows only the transient green Chaos Star in
the left source pane while the normal right-hand panel remains visible. The
first key, paste, click, or wheel event dismisses it; that event is consumed, so
it inserts no text and performs no command, motion, mode change, or other
action. The editor underneath is empty—there is no hidden starter source. The
star is not source text and can never be parsed, executed, parked, or saved.
`/chat` switches to chat mode without saving or discarding anything. The complete
Rebis workspace is suspended in memory while chat is open; `/rebis` restores the
buffer (including unsaved edits), cursor, undo history, panel selection, graph
scroll, and run output. Chat keeps its own conversation state while Rebis keeps
its editor state, so you can move between them without losing either one. An
approved run is owned by the app rather than the visible panel: it keeps
streaming and advances the shared FIFO while chat, the mandala, the tree, the
sigil explorer, or a hidden panel is on screen. From chat, `/runs` restores the
Rebis workspace directly to the active run browser without waiting behind that
run.

Session-level Kaos commands are also available without leaving Rebis. `/model`
shows the current model, `/model MODEL` changes it and remembers the selection
in the Kaos config for later sessions. A program can optionally override that
default for one expression subtree with a routing form:

```rebis
(/ ollama:qwen4:4b "Draft locally")
(/ anthropic:claude-opus-5 (-> "Investigate" "Write the report"))
(/ openrouter:anthropic/claude-opus-4 (["Judge both"] "one" "two"))
```

Nested routes override the surrounding selector only until their subtree
finishes; unbound forms use the session model. Kaos resolves the selector with
the same provider registry and credentials as `/model`. It changes routing
only—no extra model call or prompt is introduced. Provider readiness is checked
per effective call, so an unavailable session default does not prevent a
program whose model-calling subtrees all have usable bindings.

`/config` opens that complete file in the editor (`:w` saves and `:q` returns);
`/config restore` restores all non-secret
defaults without touching provider credentials. Restart Kaos to apply edits.
`/new` starts a fresh
conversation sigil, `/clear` clears its visible transcript, and `/quit` exits
Kaos. Model
choices use the same filtered Up/Down, Tab, and Enter autocomplete as chat mode.
In the source editor, `/` is ordinary source input rather than a palette
command. The parser recognizes `/` at the head of a parenthesized routing form;
slashes inside qualified imports such as `(# std/loops)` remain part of the
module name. `Ctrl-V` still inserts the next
character literally. Chat keeps bare `/` as its command prefix.

```rebis
(
  (~ investigate (target)
    (-> target "Write a verified report"))

  (["Combine both reports"]
    (investigate "Inspect the oven")
    (investigate "Analyze the refunds")))
```

Run and visualize programs:

```bash
kaos rebis run program.rebis
kaos rebis run --allow-tools program.rebis
kaos rebis run --chaos --allow-tools program.rebis
kaos rebis run --dry '(["Combine reports"] "Inspect code" "Trace failure")'
kaos rebis tree '(["synthesize"] "Inspect code" "Trace failure")'
kaos rebis mandala '(["synthesize"] "Inspect code" "Trace failure")'
kaos rebis check program.rebis
```

`check` performs three offline passes without executing program terms:

- Resolve top-level imports and their dependencies, then check inferred types,
  `_` contracts and closed `__` terms. Missing, unreadable, malformed, cyclic
  or excessive imports fail; resolution allows at most 64 distinct loads.
- Check source-local context budgets when `KAOS_REBIS_CHECK_MAX_WORDS` or
  `KAOS_REBIS_CHECK_MAX_BRANCHES` is set.
- Report source-local unguarded `><` generation. Imported macro templates may
  rely on their caller's guard; this advisory pass does not inspect them in isolation.

Errors exit nonzero, including parse errors. Undeclared macros are inferred;
no `_` declaration is needed for a type error to be found. The standalone
`rebis check` command only parses, while `rebis typecheck` prints inferred
signatures with best-effort imports. Kaos uses the strict
`resolve_modules_checked` API for offline acceptance.

Types have only ASCII symbol operators. `(_ Name T)` defines an alias;
`(_ f A B [MAX [FIRES]])` declares a macro contract; `(? A)` is a parametric
variable; `(.. (* Tag A) ...)` is a tagged sum; `0`/`1` are empty/unit types.
Budget slots accept unsigned integers or `*`. Names are identifiers, not
keywords. `=` binds a value with its inferred type; `!` retains a result.

```rebis
(_ Result (.. (* Ok $) (* Failed 1)))
(__ $ (.. (.> Result Ok "answer")
          ([Ok] value value)
          ([Failed] unused "unavailable")))
```

Inside `__`, text is literal data, products/sums/functions are structurally
checked, and equations require checked certificates. The pure core has
bounded normalization and proof work; its laws do not justify rearranging
model calls or active invariants. Named effectful contracts assume semantic
content; cost floors can refute ceilings but do not certify upper bounds.
See [the bundled type reference](../vendor/rebis-lang/docs/CATEGORY.md).

Loki uses `loki check` to verify host capabilities and check all its sources,
including imported contracts. Repairs and diagnostics use the same selected
host (`LOKI_KAOS`, adjacent release binary, then PATH).

`KAOS_REBIS_KNOWLEDGE` optionally attaches the linked library's Markdown
reference, including the type guide and category paper. It is compiled at build
time, so source updates require rebuilding Kaos. Rendered PDFs and HTML are
local documentation and are not added to model prompts. The toggle remains
off by default, with a per-conversation override.

The integrated editor uses direct mode by default: each quoted prompt receives
exactly one tool agent that can inspect the launch directory and perform
requested file edits and commands after the run-level authority gate — a native
Claude agent when the selected model is the Claude CLI, a single node-scoped
Conductor agent on every other backend. A routing form chooses that same
execution path with its local model for every prompt beneath it. `/chaos on`
gives each prompt a full Kaos pipeline agent instead; `/chaos off` returns to
direct mode. The non-interactive CLI is completion-only by default:
`--allow-tools` enables direct tool agents, and adding `--chaos` selects the
pipeline. `--dry` performs no model work and needs no permission.

`/chaos` is no longer a setting on runs alone. It is one stance the host adopts,
and it also changes what a **chat** is: in chaos mode a typed line is composed
into a Rebis program rather than answered, and the program is registered as a
queued run. The reason is cost readability — a program states its price on the
page, an agent discovers it by running. `KAOS_CHAOS = true` in the config makes
the stance the default, and every child process inherits it.

Every composed program is shown as a named section, `chaos · composed Rebis
program`, carrying its complete source: opened rather than collapsed in the
terminal app, painted as Rebis in the visual editor, printed flat through a
pipe, and present on every surface that composes one — a chat turn, each prompt
of a `--chaos` run, a sigil stack. It is never truncated and never gated on a
trace setting, because a price stated on a page nobody is shown is not stated.
It is also never delivered as the model's reply: a program is the artifact of a
turn, not the answer to one.

Open the integrated editor directly with `kaos rebis edit <file>`, or enter
`/rebis <file>` at the main Kaos command line. It supports paired `()` and `[]`,
quote highlighting, `%` matching, and Vim visual modes. `/search TEXT` moves to
the next case-sensitive literal source match and wraps at the end; `/search`
repeats the previous query. Press `Ctrl-K` for Kaos commands such as `/search`,
`/format`, `/run`, `/tree`, and `/mandala`. Vim `:` remains
reserved for `:w`, `:e`, `:q`, `:q!`, and `:wq`.
The top bar shows the complete Rebis punctuation set horizontally—symbols only:
`( ) [ ] { } | ~ # ' , $ ? ! * = & &: + @ / % ^ <> >< -> <- ; "`. Structural operators
and delimiters use one shared
operator color in both that legend and source text.
Semicolons begin line comments only outside quoted prompts. Inside `"..."`, a
semicolon is ordinary prompt text, including in multiline strings and after an
escaped quote; the parser and editor highlighter follow the same rule.

The editor also manages a personal sigil library in `~/.kaos/sigils`:

```text
/sigil save repair-loop    save the current valid Rebis program
/sigil save team/reviews   folders work: saved to team/reviews.rebis
/sigils repair             search saved names in the right panel
/sigil open team/reviews   load a saved sigil into the editor
/sigil chat                supervise and revise this sigil in the right panel
```

Saving also writes the last successful returned value to a neighboring
`.output` sidecar. When an unfinished run exists, a `.run` sidecar retains its
record/input, exact execution source, mode, trace, elapsed time and pause reason;
the atomic prompt journal is copied to `.checkpoint`. Opening the sigil restores
that execution as a paused run. Use `/runs`, then `p`, to rebuild the interpreter
from its identical completed prompt prefix and retry the first unfinished prompt.
Manual pauses, automatic timeouts/allowance pauses, and unexpected child exits
refresh the durable snapshot. A successful result clears `.run` and
`.checkpoint`, while `.output` remains the saved returned value. A plain `/run`
still starts fresh (or uses `/record FILE`).

A run that reaches a `(& port …)` input with no value stops in an **awaiting
input** state — a healthy pause, not a failure, like a program waiting for a
message. In `/runs`, select the awaiting run and press `Enter` to open an input
line; type the value and `Enter` delivers it to the port and resumes the run
from exactly where it stopped (`Esc` leaves it paused). This is how one agent's
output can feed another, and how a program waits for a supervisor's direction
before continuing.

The visual Chat tab shows the model's work as it arrives rather than only its
finished answer: a turn is a child process streaming into a retained log, so the
reply is on screen while it is still being written, with a running timer beside
it. After delivery, the model/tool trace remains below the answer as collapsed,
independently expandable sections; reopening the durable session restores those
folds. You can keep typing while that is happening. A message written mid-answer does
not stop the turn in flight and does not open a second one beside it: it waits,
shown under the stream as queued, and goes out as the next turn the moment the
current one lands. Several of them go out together as one turn, in the order
they were written. Nothing queued is in the transcript until it is actually
asked.

A chat can also work in the library directly. Given a sigil toolset, it reads
and edits sigils by emitting the same `<act>` blocks the Rebis conductor uses:

```text
<act tool="sigil_list"><arg name="query">repair</arg></act>
<act tool="sigil_read"><arg name="name">team/reviews</arg></act>
<act tool="sigil_edit"><arg name="name">team/reviews</arg>
  <arg name="find">exact text</arg><arg name="replace">new text</arg></act>
<act tool="sigil_write"><arg name="name">team/reviews</arg>
  <arg name="source">(complete Rebis program)</arg></act>
```

Three rules hold, and they are the whole safety story.

**Everything in the catalog is readable** — the embedded `std/` modules and the
vendored collection included, because a model asked to improve a sigil should
be able to read what it imports.

**Only personal sigils are writable.** `std/` and the collection are read-only
and a write there is refused by name, rather than failing in a way that reads
like a bug.

**A write must parse as Rebis first.** This is the rule with teeth. Kaos will
save unparseable source for a person — a half-finished edit is a legitimate
thing to keep, and the editor shows the error — but a model writing into the
library unattended is different: an unparseable sigil is one that can never be
imported, and it would fail later, in whichever program merely mentions it. The
parse error goes back to the model instead, and nothing is written.

`sigil_edit` replaces one exact passage and requires it to appear **exactly
once**: a passage that matches twice is refused rather than guessed at, and one
that matches nothing is reported rather than silently doing nothing. A refused
edit leaves the sigil byte-for-byte unchanged. Prefer it to `sigil_write` when
changing part of a sigil — rewriting a whole file is where parts get dropped.

Every outcome, including every refusal, is reported back to the model in the
next turn. A chat that failed silently would have the model assume its edit
landed.

`/sigil chat` is distinct from ordinary `/chat`: it does not suspend the Rebis
workspace. It opens a durable God Agent transcript in the right panel and binds
to the selected unfinished run (or the newest unfinished run when the selection
is complete). Each turn places the entire editor source and a live-refreshed
snapshot of every nonterminal bot into an isolated bridge. Every entry includes
its source, record/input, state, mode, pause reason, current directive, checkpoint
journal, and undropped trace.

A turn is up to two small subagent calls, never one large one. A **plan** call
reads the turn and decides, cheaply, whether anything needs to change at all —
most turns are a question or a status check, and end here with a direct
answer, at a fraction of the cost of an open-ended call that reads everything
and does whatever it takes. Only when the plan names one specific change does
an **act** call follow, scoped to carrying out exactly that one instruction —
it does not re-read or re-decide anything the plan already settled. The
supervisor may revise only the bound source copy. Explicit user requests may
additionally produce validated per-run `PAUSE`, `RESUME`, `APPLY_DIRECTIVE`,
and `CLEAR_DIRECTIVE` actions, written by the act call. A directive remains
attached to that bot's unfinished model prompts until replaced or cleared;
checkpoint replays remain immutable. God-channel cancellation and deletion are
not supported. Kaos
parses the act call's proposal and compares it with the editor revision before
merging it, so invalid output or concurrent human edits cannot overwrite the
buffer.

When a bound run is live, the turn takes a coherent process pause. An unchanged
source continues in place. A changed valid source retires only the old
interpreter process and immediately reconstructs it from the same prompt journal:
the exact unchanged prompt prefix replays locally, and checkpoint logic truncates
only from the first changed prompt. The record, completed answers, transcript,
timers, and run-tree identity survive. Runs already paused before the conversation
stay paused so the user remains in control; `/runs` followed by `p` resumes them.

Names take `/`-separated folders, the same shape as module paths — a sigil
saved as `team/reviews` is importable as `(# team/reviews)`. Search walks the
folders and lists qualified names. Import the folder itself with `(# team)` to
load every `.rebis` module below it recursively in stable qualified-name order.
Exact `team.rebis` modules take precedence over a same-named folder.

The explorer is the panel's first view when the workspace opens, and it is
interactive. Folders (like `std`) show collapsed; `j`/`k` (or arrow keys) move
the selection, `Tab` expands or collapses the folder under it, and `Enter`
opens the selected sigil. Clicking a folder toggles it; clicking a leaf opens
it (with the mouse captured — see `/mouse`).

`/sigils <QUERY>` also works from the main Kaos screen; a query auto-expands
the folders that contain matches. The source editor stays visible while
results occupy the scrollable visualization panel.

The embedded standard library appears as the `std` folder. Expand it (Tab, or
`/sigils std/`) to see its forty-eight modules, then Enter (or
`/sigil open std/spread`) loads one into the editor as a copy — its inline
comments are the documentation, and they carry a contract for every parameter,
a cost note, and an example per macro. The `std/` name itself stays read-only:
`/sigil save std/...` is refused, so edits are saved under a new name.
The visual Sigils tab reads the same catalog: `std/` modules can be drawn,
opened as read-only source copies, searched, and attached to chat, but never
deleted.

Saved sigils are also foundational Rebis modules. `#` imports all
top-level `~` definitions without executing the module:

```rebis
(
  (# repair-tools)
  (repair "Fix the cancellation lifecycle"))
```

Kaos resolves `(# repair-tools)` from
`~/.kaos/sigils/repair-tools.rebis`. Qualified paths such as `std/loops` are
supported by the same mechanism. `(# std)` imports all forty-eight embedded
standard-library modules; `(# std/flow)` still imports only that exact module.
Modules may contain only top-level macro definitions and nested `#` imports;
missing modules, cycles, parse failures, and executable module bodies are
reported in the live run diagnostics.

Opening a saved sigil no longer sacrifices an edited buffer. Kaos parks dirty
source in memory and shows it in the sigil panel as, for example,
`temp:1 * untitled (unsaved)`. Restore it with `/sigil open temp:1`. It remains
available across `/chat` until that restored temporary sigil is saved, or until
the Rebis workspace is deliberately discarded/exited.

## Structural context selection

`?< "asd" <"fgh">>` retains entry roots containing both lexical tokens.
Nested selectors work inside the selected scope; sibling branches combine
nodes in source order, deduplicating identical nodes. Matching is lowercase
lexical matching, not a phrase or semantic query. Source can match its own
query literal, so use `(origin output)` or another provenance filter as needed.

```rebis
(= held ?< .
             <(origin output) <"retry queue" <(take 4)>>>
             <(origin chat-assistant) <"retry queue" <(take 2)>>>
          >
   (-> held ?< (children) <"timeout" <(parent)>> >))
```

Each entry has Fibonacci subtree capacities. `(children)` descends one level,
`(parent)` ascends inside the same entry, `(span min max)` filters occupied
token count including whitespace, and `(charge min max)` filters total charge.
These are selector operations, not global callable macros. Bindings, arrows
and identity retain `Value::Context`; `$` renders bounded excerpts when a model
needs text. Empty selections are valid values, and retrieval adds no evidence
or model calls. `?` still recalls accepted evidence; `?~` returns compatible
archive excerpts.

The shared [symbolic context backend](MEMDEX.md) compacts history for
Kaos chats, Abraxas, agents and run chats without introducing language keywords
or operators. Rebis program calls also project large runtime-delivered input:
the evaluator supplies its exact byte span through `OracleCall`, and the Kaos
host replaces only that data in the provider view. Authored prompts and framing,
runtime values, archives and checkpoint identity keep their original bytes.
Literal `INPUT:` text cannot trigger projection. Agents receive ASCII symbols
with definitions and source keys, not unexplained aliases.

Portable hosts opt in through `Oracle::try_fire_call`; its default preserves
the existing full-prompt behavior. Hosts can also compact selected trees with
[`memory::SymbolicMemory`](../vendor/rebis-lang/docs/SYMBOLIC_MEMORY.md).
`?`, `?~` and structural context selections retain their existing behavior.
Projection is lossy: use explicit source selection or deterministic tools for
work requiring every byte. Compression makes no additional model calls.

Kaos indexes complete retained run output and the selected session's saved
turns, including material omitted from provider history windows. Run-chat
subprocesses receive a validated `KAOS_CONTEXT_DATA` archive separate from the
provider prompt. No additional files, sessions or network sources are read by
the operator. Configure `KAOS_REBIS_MAX_CONTEXT_VISITS` for the shared nested
work budget (default 8,388,608; zero disables traversal). A value is limited to
65,536 nodes; exhaustion fails explicitly rather than returning partial data.

`kaos rebis run` also accepts the same `KAOS_CONTEXT_DATA` transport on stdin.
Host integrations can supply UTF-8 byte-framed source, input, output,
`chat-user`, and `chat-assistant` entries followed by a short
`KAOS_RUN_CHAT_DATA` prompt. Only that prompt seeds ordinary evidence; the
archive stays available to structural selection. Plain stdin remains ordinary
input. Malformed framed input exits before evaluation. Loki uses this seam to
retain each conversation locally without copying its full transcript into
every model prompt.

```bash
printf '%s\n' 'asd fgh' | kaos rebis run --dry '?< (origin input) <"asd" <"fgh">>>'
kaos rebis run --dry vendor/rebis-lang/examples/context-investigation.rebis
```

The complete [selection specification](../vendor/rebis-lang/docs/SPEC.md#structural-context-selection)
is built into the language reference. TUI and Visual share the syntax palette,
lexing/highlighting, tree representation, source round trips and free-call cost.

The bundled standard library has **48 modules and 408 macros**, including a
context API in every existing module. `std/archive` captures and navigates tree
values; `std/retrieve` provides bounded queries and lazy fallback;
`std/provenance` separates history by origin; `std/investigate` passes distinct
views to caller-defined workers. These modules appear in the normal read-only
sigil catalog and resolve through `(# std)` or an individual import.

Bind a scope once before narrowing flow, then pass that bound tree to helpers.
Helpers use `(within scope)` to reject missing or non-tree bindings; a failed
selection skips its dependent worker.
`std/measure` reads exact context counts, tokens and charge; `std/list` exposes
charge/span vectors for `std/linear` and `std/sample`. Numeric context observations
use the same `KAOS_REBIS_MAX_CONTEXT_VISITS` limit as selections. `std-spent`
counts actual oracle attempts, excluding free context and memory operations.

See [context application contracts](../vendor/rebis-lang/docs/STD_CONTEXT.md)
and the [standard investigation example](../vendor/rebis-lang/examples/std-context-investigation.rebis).
The example can be inspected locally with
`kaos rebis run --dry vendor/rebis-lang/examples/std-context-investigation.rebis`.
Dry mode declines model prompts, so this inspection produces no diagnosis and
may exit with “the run produced no answer.” The example's complete one-call
behavior is covered by the bundled `std_context` tests with a scripted oracle.

## Higher-order macros

`~` defines a macro over raw Rebis syntax. A leading `'` quotes its output
template and `,` inserts caller syntax:

```rebis
(
  (~ twice (work)
    '(-> ,work ,work))
  (twice "Inspect and improve this code."))
```

Named macros can be passed as arguments:

```rebis
(
  (~ apply-to-both (worker left right)
    '(["Combine both results"]
      (,worker ,left)
      (,worker ,right)))
  (~ inspect (target)
    '(-> ,target "Write a verified report"))
  (apply-to-both inspect "Inspect parser" "Inspect tokenizer"))
```

Kaos executes the structurally expanded program using the selected model. Since
macros can repeat arguments and worker calls, production configurations
should retain model-call, token, cost, and time limits. The complete setting
reference, including provider, agent, transcript, and visual-editor options,
is in [`CONFIGURATION.md`](CONFIGURATION.md).

## Macro loops

Macros may call themselves. A `%` gate evaluates its condition first and
executes only the selected branch:

```rebis
(
  (~ step (value) (-> value "Improve once."))
  (~ done (value)
    (-> value "Is it finished? Answer exactly 0 or 1."))
  (~ loop (value work stop)
    (% (stop value) value (loop (work value) work stop)))
  (loop "Initial implementation" step done))
```

This supplies loops without adding a dedicated loop form. The runtime bounds
recursive macro expansion.

The complete language manual is in the vendored Rebis repository at
`vendor/rebis-lang/docs/GUIDE.md`, alongside `vendor/rebis-lang/docs/REFERENCE.md`
— a per-symbol dictionary with semantics,
examples, the value path, combination patterns, limits, and gotchas.

## Mandala notation

Kaos keeps functions inside the whiteboard `Rebis` visual alphabet:

```text
⬡ "prompt"       prompt terminal with fitted text inside
[M: code]        executable mediator
( )              one indentation — every ( ) in the source is one circle
(~ f (x) …)      named macro template — a circle marked `~ f (x)`
(f …)            expanded macro call — a circle marked with the callee's name
(& port …)       input port — a circle marked `& port`
(^ …)            syntax inverter — a circle marked `^`
{ }              an imaginary space — a box whose four sides are each drawn as
                 a brace curve, so a boundary at a glance and a DIFFERENT
                 boundary on a second look
<>               the program itself — its own glyph, an at-shaped ring
(>< …)           meta, a prompt whose answer is a program — a circle marked
                 `><`
{ … }            an imaginary space — a brace-box whose ends meet, drawn
                 dash-dotted: its working is real while it runs and leaves no
                 evidence behind, so it is not part of the finished object
| … |            the numeric plane — a boundary at the opposite pole, drawn as
                 the other circle; selected, it takes the alarm tone rather than the accent
(* topic …)      supersede — a circle marked `*`, holding the topic it corrects
                 and the work that corrects it
(@ check …)      an invariant over every arrow inside — a circle marked `@`,
                 holding the rule and the scope it holds over
(-> A B)         answer flow — a plain untitled circle around the two forms it
                 routes between, with the arrow drawn between them inside it
```

For example, `(inspect "parser")` appears as:

```text
(o "parser") ─[inspect]─o
```

The definition appears as a reusable template:

```text
~[inspect(target)] ≔ (◇ target) ─→─ (o "Write a report")
```

Use `/mandala` to open this projection and `/tree` for the structural AST.

The projection also runs backwards. `kaos visual` opens a canvas where every
Rebis form is drawn rather than read, and the Rebis source is generated
from the drawing — see [mandala notation](#mandala-notation).
`kaos visual FILE` and `/visual` load an existing program onto that canvas, so
the projection round-trips: source to drawing and back to the same source. It
is built on `kaos::visual`, which owns the mapping between the shapes and the
language.

### Exact visual AST rules

The mandala is a one-to-one visual abstraction of Rebis forms. Every parsed
base expression becomes exactly one selectable visual node. A model route is
shown as metadata around that node, preserving
the source/visual correspondence without inventing executable geometry.
Select any form to edit its optional **MODEL OVERRIDE**; blank inherits the run
default. Accented `/provider:model` badges remain visible on forms, and on the
rendered edge for a complete `->` or `<-` flow. Every visual node generates
exactly one base expression plus its optional route. Kaos does not
insert invisible `nothing` operands, quoted cycle markers, groups, calls, or
program roots.

A circle or square is an indentation boundary, and crossing that boundary is
the compositional gesture. Dropping `B` into `A` makes `B` the next ordered
operand of `A`; moving it within the same boundary changes only coordinates;
pulling it out detaches it; moving it into another boundary reparents its whole
subtree. Children receive one-based positions `1..=n` per block. Drop order
supplies the default, while the selected form's `CHILD ORDER` controls can
change the numbers without moving cells. Operand order is never inferred from
screen position.

There is no separate `father of` tool and no gray parent line. The boundary
already expresses nesting, so another edge would duplicate the same fact.
Source auto-drawing follows delimiters literally: every compose operand starts
inside its circle, while a square contains its complete mediator expression
and every branch. Nested boundaries retain their nearer content.

The only link tool is `connect flow`. Click one circle/square block and
then another to create one real `Forward(A, B)` expression node; reversing the
direction loads and writes one explicit `Backflow` node. A loose hexagon or sigil
is not a flow endpoint, so drawn arrows occur only between indentation blocks. Coordinates, scale, movement within one boundary, panning,
marquee bounds, camera projection, and 3D piece offsets remain presentation.

A mediator square is the one form drawn as a box. It grows around its mediator
and branches. Circle and square boundaries carry no interior `( )` or `[ ]`
caption; their outlines already express indentation. Every standalone symbol
can also be scaled by hand: hovering reveals a green dashed scale outline, and
dragging that outline changes its stored half-extents. The **drag** tool in the palette turns the pointer into a hand: with it chosen,
dragging anywhere — over a form or not — moves the view instead of the drawing,
and a click does nothing. Dragging with the **middle button** does the same
without changing tool.

The grab band is a fixed number of pixels wide, so a wall is equally reachable
at every zoom, and the centre stays put. Only the square sizes its two walls
independently — a side changes one axis and a corner changes both — because a
box is the one outline whose proportions carry no meaning. Every other form
scales whole: one factor, taken from whichever axis was dragged further, applied
to both, so a circle stays round and a hexagon stays a hexagon at any size.
Resizing a form changes that form alone; what a boundary holds keeps its own
position and its own size. The wall still stops at its contents, which cannot be
pushed outside their box, so it widens freely and closes only as far as they
allow. Dragging elsewhere on the box moves the box and its content together, and
a block dropped across a wall is still grabbed as a block. While a piece inside
is being dragged, the boundary holds the size it had, so it neither chases the
piece nor collapses under it.

Placing a form on top of a boundary draws it INSIDE, as that boundary's newest
content, in the next place on its spiral rather than on top of whatever is
already there — a click inside a circle is how you fill one in. Any form works,
not only another boundary. Holding **Shift** while placing a circle or square
draws it AROUND the boundary under the pointer instead, keeping that boundary's
contents and taking its exact place in its parent's operand order. Both are one
edit.

A compose form is the only *unmarked* circle: visually, each circle is one
indentation.
It has the same nesting behaviour as the square, but dragging anywhere along
its border changes one shared radius so it never becomes an oval. Its content
is the minimum radius. Resizing scales the
actual glyph, hit target, caption, edge clearance, 2D layout footprint, and 3D
projection together. Hand-set size and positions are presentation; crossing a
boundary is the deliberate structural edit. An indentation carries the sigil
that opened it on its ring, keeping its interior clear for what it holds.
`'` and `,` open no parentheses and take no place of their own: they are drawn
on the front of the form they mark, so `,worker` is one symbol reading `,worker`
rather than a loose comma somewhere near a loose diamond. Stacked prefixes read
outermost first, as written. A form shows one token on the canvas — the operator that opened it, or the
first word of its text — and the panel beside the canvas holds the whole of it,
editable. Nothing is lost by that: it is a smaller view of text that is still
there, one click away. Sizing a form's complete payload to its own outline is
what made its text grow with the form until it covered what was nested inside.
Labels and outlines are therefore sized by the view, not by how much a boundary
encloses. The implicit `program` form is drawn as the compose it is — the language
draws no distinction between them, and nothing tells them apart but position: a
program is the boundary nothing else holds. `$`, `?`, `~`, `#`, `'`, `,`, `^`, and
`%` appear as their own marks rather than circles.

Drawing parsed source winds the syntax tree onto a spiral. Boundaries are packed
from the innermost outward, so an outer arm sees the final size of every circle
and square within it; each boundary then arranges its own contents along its own
arm — a circle on the spiral, a box on the golden grid — and the outermost level
does the same, as though the program itself were the boundary holding
everything. On the arm, each form advances by what it and its neighbour actually
need rather than by a constant step, at the smallest turn spacing that separates
every resized bound. Formatting sets every form to the
least size it may honestly be drawn at — its own outline, or whatever its
contents occupy — dropping any size set by hand, and closes each boundary onto
what that needs. Formatting twice leaves the drawing exactly where formatting
once put it. Connections route as
right-angle traces only for flow operators between circle/square blocks, like a
board wired stage to stage. This layout changes coordinates only.

Selecting a node thickens every attached flow. Flow arrows keep their flow
under selection because that color carries direction. Connections default to the 90°
routing; holding **Shift** while you complete a connection draws that one as a
straight angled line instead (a per-edge, presentation-only choice). A flow form
can be selected from any point along its rendered line, not only its midpoint
handle. Copying a visual selection retains exactly its nodes and internal links.
Pasting assigns fresh node IDs and offsets the copied block without inventing
links to unselected forms; the paste is one undoable edit.

Two format controls sit above the source panel. **format** reparses what is
written and rewrites it in canonical indented form; it acts only on source that
parses, so a half-typed program is left alone. **format drawing** re-lays the
mandala with the standard layout — repacking every circle and square from the
inside out on its compact golden spiral — so a hand-dragged graph returns to the
size-aware drawing. It changes coordinates only, never structure or generated
source, and is one undoable edit.

A drawing is executable and can open as source only when it is one exact AST:

1. It has one result/root. Multiple disconnected roots require an explicit
   `program` or compose node.
2. Every form has exactly the arity declared by Rebis.
3. Every non-root node has one parent. A shared visual child is rejected because
   emitting it twice would break the one-node/one-expression rule.
4. The graph is finite and acyclic, and a `program` node occurs only at the
   top level.
5. Source-bearing names, payloads, and optional model selectors produce syntax
   accepted by the Rebis parser.

The side panel reports `exact · 1:1` only when all five invariants hold.
Otherwise it shows the structural or parser error and preserves the drawing so
the links or payload can be corrected.

Right-drag draws a marquee in world space and replaces the current selection.
It selects every touched node; crossing a rendered flow line selects that
arrow's actual `Forward` or `Backflow` node. Hold `Ctrl` while dragging to
add to the set, or `Ctrl`-click a form/arrow handle to toggle it. Delete removes
the complete set as one undoable edit. **Run selection** builds the induced
subgraph containing exactly the selected nodes and internal links, then runs it
as a block only if that subgraph is itself an exact Rebis AST.

The faint green eight-rayed chaos star in the lower-right canvas is chrome
only. It is not a node, cannot be selected, never appears in generated Rebis,
and has no runtime effect.

### PDF export

The visual header's **export PDF** action opens a native save dialog and writes
the complete 2D mandala to one A4 page. Export uses vector paths and embedded
text rather than a screenshot, fits the whole drawing independently of the
current pan/zoom, and preserves the active theme, resized geometry, nesting
paint order, full fitted captions, model bindings, and each operator's straight
or right-angle route. The program's own circle remains unnamed, matching its canvas
state.

### Structural 3D projection

Choose `3D · STRUCTURE` from the header's `VIEW` dropdown. It is a deterministic
projection of the same `Mandala`; it is not another graph and cannot diverge
from the `2D · MANDALA` drawing.

1. Position is derived from the syntax, not from the 2D drawing: the 3D reading
   is a **cone tree**, not the flat mandala extruded. Each nesting layer is its
   own plane, and every form fans its operands onto a ring around itself in the
   next plane. A child's angular share of that ring is proportional to the
   subtree it carries, and each layer draws its cone a golden step tighter, so a
   subtree nests inside its parent's cone and the figure occupies real volume.
2. Results—nodes with no structural parent—start at depth 0. A lone program
   sits on the axis; several independent roots share a ring.
3. Each ordered operand is one structural layer deeper, and the layer supplies
   Z. An invalid shared form remains one diagnostic node at its deepest reached
   layer; exact source generation rejects it.
4. An invalid closed recursive component has no ordinary result, so its
   earliest-created node is a stable synthetic depth-0 inspection entry.
5. Reaching an ancestor marks the actual ordered-child relation as a recursive back-edge.
   Participating nodes receive a stable helical offset based on creation order;
   renderers draw those back-edges as lifted Bézier arcs.
6. Every form remains represented. A complete `->` or `<-` is projected as its
   operator connection between the same circle/square blocks in 2D and 3D,
   rather than as a second midpoint object.

Each structural depth receives a faint neutral plane. Compose boundaries are
shaded spheres; mediator squares are extruded boxes with distinct front, back,
and side faces. Pieces and operator connections cast clear screen-space
shadows onto the planes; deeper forms cast a longer, softer shadow, while
painter order still lets nearer forms cover farther ones. The light remains
fixed as the camera orbits, making the structure's rotation easier to read.
These are rendering cues only and carry no Rebis meaning.

Dragging empty space orbits (yaw and pitch); dragging a piece moves its
presentation-only 3D offset. The on-object gizmo exposes world X/Y/Z axes, and
the `free`, `X`, `Y`, `Z` toolbar controls or `G`/`X`/`Y`/`Z` keys constrain the
move. The arrow keys move through the space, the wheel changes perspective
zoom, click selects, **reset view** restores the camera, and **reset pieces**
clears all hand-set offsets. Piece motion is undoable but changes neither exact
source nor the 2D arrangement. Camera operations remain outside undo history.

The mandala is scrollable. Enter `/graph`, then use `hjkl`, arrow keys, Page Up,
Page Down, `Home`, or `g`. `Esc` returns to source focus. `/panel hide` removes
the panel, `/panel show` restores it, and `/panel` or `/panel toggle` toggles
it.
Vim window motions work too: `Ctrl-W l` focuses the right mandala/result panel,
and `Ctrl-W h` returns to the source editor.
The mouse wheel scrolls whichever pane is under the pointer: source on the left
and mandala/results on the right. Shift-wheel scrolls that pane horizontally.
Source-wheel review stays at the chosen viewport instead of snapping back to
the stationary edit cursor; the next source key or `/search` follows the cursor
again. Vertical wheel scrolling is clamped to the real source, projection, or
run-log bounds, preventing blank overscroll.
Mouse capture is enabled by default. A drag selects and copies only text from
the pane where it began, clipped at that pane's boundaries instead of selecting
the terminal's whole row. `Ctrl-Shift-C` copies the highlighted pane selection
again without cancelling the active run or leaving the editor. `/mouse off`
restores raw terminal selection;
`/mouse on` restores pane-local selection.
With panel focus, `hjkl`, arrow keys, Page Up/Down, `Home`, and `g` provide
keyboard scrolling.
Groups, branches, macro templates, calls, and arrow stages occupy real rows;
the program is not compressed into a single circuit line.

Source editing includes normal, insert, character-visual (`v`), line-visual
(`V`), and rectangular block-visual (`Ctrl-V`) modes. Visual selections support
motions plus `y`, `d`, `x`, and `c`; `p`/`P` replace the selection from the
unnamed register in one undo step. Block yanks and puts retain their columns and
pad short rows when necessary.

The terminal workspace and the visual Source tab call the same typed editor
state machine. Counts, motions, operators, Unicode cursor offsets, paired
insertion, grouped insert undo, registers, and selection ranges cannot drift
between the two frontends. Visual mode additionally provides pointer caret
placement, drag selection, syntax-coloured text, OS clipboard copy, and its own
Vim command line. `:w`, `:w FILE`, `:e FILE`, `:q`, `:q!`, and `:wq` have the
same dirty-buffer protections as the terminal. `Ctrl-[` is accepted as Escape
in both.

Direct editing is the default: typing inserts text immediately and the usual
arrow, Home, End, Backspace, and Delete keys work without Vim modes. Bare `/`
inserts source text; `Ctrl-K` opens the Kaos command palette. Enable Vim for the
current workspace with `/vim on`, flip it with `/vim toggle`, and disable it
with `/vim off`. To persist the preference, use `/vim always` or `/vim never`.
The visual Source tab exposes the same session control as a clear
**Vim mode · ON/OFF** toggle. Persistence updates the `vim_mode` entry
in the complete startup config at
`~/.config/kaos/config` (or under `$XDG_CONFIG_HOME`):

```text
vim_mode = true
```

The command palette displays required parameters as `<NAME>` and optional
parameters as `[NAME]`; placeholders are documentation and are never inserted
as literal arguments.

The normal-mode editing subset also includes `i`, `a`, `I`, `A`, `o`, `O`,
`hjkl`, arrows, `w`/`W`, `e`/`E`, `b`/`B`, `0`, `^`, `$`, `gg`, `G`, `%`,
`x`, `D`, `C`, `s`, `p`, `P`, `u`, and `Ctrl-R`. Counts compose before either
an operator or its motion (`2dw`, `d2w`, `3dd`, `2e`, `3x`). The `d`, `c`, and
`y` operators accept character, word, line, document, and end-of-line motions,
including `cw`, `cc`, `d$`, `yG`, and the `iw`/`aw`/`iW`/`aW` text objects.
One insert/change session is one undo unit, linewise yanks paste as lines, and
Escape returns the cursor to the final inserted character. This is a deliberate
embedded Vim editing core; Vim plugins, arbitrary Ex commands, named registers,
marks, recorded macros, and search are not emulated.

Multiline terminal paste uses bracketed-paste mode and is inserted as one
Unicode-safe undo step. CRLF and bare CR line endings are normalized to LF. The
cursor follows the pasted text, so earlier lines may scroll above the viewport;
they remain in the buffer and `gg` returns to the top.

## Returned program output

`/run` renders the program's returned value under `RESULT` before the complete
`TRACE`. This follows the structural value path rather than guessing from the
last model call: arrows return their consumer, squares return their mediator,
`%` gates return the selected branch, and macro calls return their expanded
program.

Execution starts appearing in the right panel immediately: prompt starts and
answers, arrow routing, macro expansion, module loads, mediator starts,
conditional selection, and typed diagnostics stream as they occur. Provider
failures are distinct from an intentional `nothing`; a run containing runtime
diagnostics exits unsuccessfully while retaining the trace in the panel.
Plain `/run` and `/run block` capture their source and record input into the
same FIFO used by chat messages whenever any working is active. Use
`/run parallel` for the whole program (or the current visual selection), or
`/run block parallel` for the form at the cursor, to start a separate job immediately
without waiting for that FIFO. Several parallel jobs may execute at once; each
uses an isolated model session and retains its own execution tree, output stream,
timer, and completion status. Parallel headers carry `∥`. The status bar shows
the ordered queue depth as `⧗N`; queued runs start in order and do not clear the
active trace until they reach the head of the queue. Every submitted run appears
in a durable right-panel tree: click it or use `Ctrl-W l`, choose a
run with `j`/`k`, and press `Tab` to expand or collapse its captured text stream.
Up/Down and the mouse wheel scroll through output rows; Page Up/Down move
faster, Shift-Up or Home returns to the start, and Shift-Down or End reaches
the latest retained output.
Stream lines retain the agent's complete text; nothing is shortened with an
ellipsis, and model/code lines wider than the panel wrap onto continuation rows
without changing the retained stream. Finished runs remain available until `u` or
`Delete` removes them. Those keys also unqueue a waiting run while leaving chat
messages and every other run intact. An active run cannot be removed while it
is running.
`Ctrl-C` is stop-first on both screens. In the Rebis workspace it terminates
every serial and parallel working, scatters every queued item, drops any
pending authority question, and ends any run left claiming to run with no
subprocess behind it. Only with nothing in flight does it ask to quit: the
first idle `Ctrl-C` arms the question, a second confirms it, and any other key
answers "stay". (The chat screen is the same, with a typed draft as one more
thing to clear before the ask.)
Every header includes a live `WAIT` duration while queued or permission-gated
and a `TIME` duration after execution starts. Completion and cancellation freeze
that final duration in the retained run history; suspended time is excluded.
Press `p` on a run to suspend or resume it. Failed or empty model prompts,
timeouts, clean step/model-call allowance boundaries, and vanished child
processes all become pauses rather than failed exits. A live child retains the
interpreter stack directly. If it vanished, `p` starts a replacement that
replays atomically checkpointed prompt answers locally, rebuilds the stack, and
retries the first unfinished prompt. `Ctrl-C` remains explicit cancellation and
terminates the child process group.

An expanded run contains a numbered `AGENT` section for every quoted Rebis
prompt. Each agent uses the same activity stream as a chat coding working:
visible model narration, file reads and observations, edits and writes, shell
commands and their results, verification, finish messages, and the final model
value that flows into the next Rebis node. Nested `STEP` sections preserve the
detailed form emitted by chat instead of reducing the run to only its final
answer or structural Rebis trace. A `generating turn` row is flushed before
each blocking provider call, and every returned raw response is retained in
full in a nested `MODEL` branch even when it does not contain a valid tool
action; the surrounding execution tree remains the primary view.

Use `/runs` after switching to `/mandala`, `/tree`, another panel view, or chat.
It reveals the run browser, focuses it, selects the currently running agent
when one exists, and otherwise selects the newest retained run. Panel commands
change only the visible projection; they never clear, pause, cancel, or reclaim
the retained background stream.

Before any direct or chaos run starts, Kaos asks before its agents receive file
and command tools. Parallel requests keep their jobs independent while authority prompts
are presented one at a time. Press `y` to approve one run, `a` to remember the
approval for every later Rebis run in the current sigil (releasing all waiting
parallel requests), or `n`/`Esc` to deny it. The expanded run panel contains the
authority request, choices, and retained decision. A permission-waiting run
remains visible and can be removed with `u` or `Delete`. Approved agents execute
in Kaos's current directory—the same root used by relative source paths,
`/output write`, file edits, and commands.

Kaos defaults to 256 macro expansions, 64 distinct module loads, 1,024 model
calls per run, and four parallel square branches. Override them with
`KAOS_REBIS_MAX_EXPANSIONS`, `KAOS_REBIS_MAX_MODULES`, `KAOS_REBIS_MAX_CALLS`,
and `KAOS_REBIS_MAX_CONCURRENCY`. Zero disables macro expansion, imports, or
model calls; zero concurrency means sequential evaluation. Each tool-using
agent model turn has a 600-second wall-clock limit; set
`KAOS_REBIS_TIMEOUT_S` to accommodate a slower local model.

Model-only `[]` children can use that concurrency directly. Live children with
file and command tools remain sequential unless
`KAOS_REBIS_GIT_WORKTREES=1` is enabled. In that mode Kaos snapshots the current
Git working tree, gives each child a detached worktree, and reconciles the
resulting edits in source order immediately before the mediator. The user's
branch and index are untouched and the combined edits remain unstaged. Git is
optional: a missing executable, old worktree implementation, or non-repository
directory produces guidance and transparently falls back to normal sequential
execution.

`KAOS_REBIS_SHARED_PARALLEL=1` runs those live children concurrently in the
same working tree instead, without snapshot or reconciliation. Use it for a
program that coordinates its own writes: every branch writes into its own
directory, and shared files are append-only under a lock. A program declares
this — with its concurrency bound — in its `config.rebis`.

### Running a program with its own configuration

A `config.rebis` beside a program states how every run of it is started, from
any host: run options (`(allow-tools)`, `(auto)`, `(think max)`,
`(checkpoint "path")`, …, the `kaos rebis run` flags by name) and variables
(any UPPERCASE name, such as `(KAOS_REBIS_MAX_CONCURRENCY 64)` or
`(KAOS_MODEL "…")`). It outranks `kaos/config`, the inherited environment and
`settings.env`; only a flag typed on the command line outranks it. The nearest
file in the program's directory or above is used; `--config=PATH`,
`--no-config` and `KAOS_PROGRAM_CONFIG=PATH|off` choose explicitly. A run that
uses one prints `config PATH`; `kaos rebis check` validates it; a malformed one
stops the run with its line. See
[CONFIGURATION](CONFIGURATION.md#program-run-configuration-configrebis) for the
full reference, and `kaos rebis run --help` for the short one.

Use `/output` to show only the final value. `/output copy` places it in the
embedded Vim yank register for `p`, and `/output write FILE` writes the exact
value relative to Kaos's current directory:

```text
/run
/output
/output write docs/design/ad-hoc-span-wrappers.md
```

Save the Rebis source itself with either command style:

```text
:w
:w program.rebis
/save
/save program.rebis
```


### Watching a run

A parallel run's own stream cannot show what its concurrent branches are doing:
under `orchestrate_parallel` each branch's events are buffered until its square
joins, and a square of lanes that loop until stopped never joins. So every
`kaos rebis run` also writes a **run graph** as it goes: one tab-separated line
per fact (`run`, `square`, `join`, `call`, `step`, `done`, `diag`, `end`), each
model call with its branch scope (`root`, `s3:b0/s7:b2`), its tool steps, its
answer or error, and its timing. The file is `$KAOS_RUN_GRAPH` when set,
otherwise `~/.kaos/runs/graphs/<pid>.graph`, and the run announces it early on
its stream as a `graph PATH` line. The format and model are in
`kaos-core/src/run_graph.rs`. The terminal and the visual desk read the same
file into the same model, so they always agree.

```text
kaos rebis watch              # the newest graph on this machine
kaos rebis watch 2184436      # by the run's pid
kaos rebis watch path/to.graph
kaos rebis watch --once       # plain-text snapshot: tree, firing calls, last errors, totals
kaos rebis watch --call s0:b1:0   # one call in full: prompt, everything it printed, answer
kaos rebis watch --follow s0:b1:2 # the same, live (tail -f) until the call finishes
```

The view has four parts. The header shows the program, pid, config, parallel
limit, model, run state (RUNNING, PAUSED, ENDED or DEAD), elapsed time and
totals. The **branch tree** shows each branch with its state: a turning star
when firing, `●` active, `○` waiting, `✓` joined, and `✗N` for failed calls.
Joined squares fold to one row each, and older ones fold into a single
`⋯ N earlier squares` row, so a run of six looping lanes stays readable after
hours. The **timeline** has one row per tree row, a time axis and a `now`
cursor. Its bars are coloured by status: firing bars grow live, failures are
red and empty answers amber. The **detail** pane shows a call in full: its prompt
(folded to six lines; Enter expands it), then everything the node printed during
the call, then its answer or error. That output covers model turns and text,
every tool command with its full output and exit code, diffs and failures. Each
line has its time offset, and narration lines (`▸`) are styled apart from output.
The graph records this as `out` events. Focusing a branch shows its firing call,
or its latest one, so you can move through the tree and watch any node live. The
pane follows new lines like `tail -f`. Scrolling up pauses that, and `End` or `f`
resumes it. `,`/`.` step through the node's older and newer calls, and `o` shows
the call's output full-screen, still live. A folded square lists its calls
instead. A diagnostics strip appears when the run reports any.

| Key | Action |
|---|---|
| `↑`/`↓`, `j`/`k` | Move focus. In the detail pane, select a call or scroll. |
| `←`/`→`, `h`/`l` | Fold or unfold a row, go to its parent, or step into the detail pane. In the timeline, pan. |
| `Tab` / `Shift-Tab` | Cycle panes: branches, timeline, detail. |
| `Enter` | Go to the call, open a listed call, or expand its prompt. |
| `,` / `.` | The focused node's older or newer call. |
| `o` | Full-screen output of the call, live (`o`/`Esc` returns). |
| `f`, `End` | Resume the live tail of a call that was scrolled up. Otherwise `f` toggles the timeline's follow. |
| `/` | Filter labels, prompts and output. `Esc` clears it. |
| `n` / `N` | Next or previous match of the filter in the call, highlighted. |
| `e` / `r` | Jump to the next failed or firing call, unfolding whatever hides it. |
| `+` `-` `0` | Zoom the timeline in or out, or fit the whole run. |
| `[` `]` | Pan the timeline. Panning past now resumes following. |
| `p` | Pause or resume the run process (`run_graph::control`, shared with the desk). |
| `s` | Stop the run, after a `y` confirmation. |
| `g` / `G`, `?`, `q`/`Esc` | Top or bottom, help, close. `Esc` first leaves an open call, then clears a filter. |

In the TUI, `G` in the run browser opens the selected run's graph over the
app. `/watch [latest|PID|PATH]` opens any graph, and `q` returns.

#### In the visual app

The visual app reads the same file into the same model and shows it in a tab of
its own:

- **From a run.** A run whose stream carries the `graph PATH` line gets a
  **Graph** button. On the run's focus page the button sits in the control bar
  beside a live "N firing · M branches" note, and the note opens the graph
  too. On the Runs list the button sits beside the run's source. The button
  opens the graph tab for that run, or switches to the tab if it is already
  open.
- **From anywhere else.** **Watch run…** in the Runs page header and the
  Processes header lists every `~/.kaos/runs/graphs/*.graph` file, with newest
  first. Each entry shows its pid, program, age and whether it is running,
  ended or dead. **Open graph file…** picks a file kept somewhere else, such as
  a `$KAOS_RUN_GRAPH` path. Use this to watch a long `kaos rebis run` started
  from a terminal.

The tab has four parts:

- **Toolbar.** Shows the program, a RUNNING / PAUSED / ENDED / DEAD chip, the
  pid, the elapsed time, config, model, parallel limit and totals. It also has
  **Pause**/**Resume** and **Stop** (Stop asks first); these use
  `run_graph::control`, the same as the terminal. Below them are a filter box,
  the **firing only** and **errors only** filters, and **follow**.
- **Graph.** Every branch is a card. A firing card pulses in the accent colour
  and shows its current call, that call's latest printed line and its live
  clock. Each card also shows
  its call and error counts. A branch's squares sit to its right, each in a box
  of its own. Nine leaf branches make a 3×3 grid, so six lanes of nine-branch
  squares stay compact. A joined square folds into a chip, and a branch's
  earlier joined squares fold into one "N earlier squares" chip. Click a chip
  to open it, and click a joined square's caption to fold it again.
  Double-click a card to fold or unfold everything it opened. Drag to pan.
  Scroll or pinch to zoom; `−`/`+` also zoom, and **fit** shows the whole tree.
- **Timeline.** Each row of the graph, in the same order, gets a row here, with
  a time axis since the run started and a `now` line. Firing calls are open
  bars that grow to now, errors are red, empty answers amber and replayed calls
  dim. The filter box also matches calls' output, so typing an error text finds
  the branches that printed it. Scroll to move through rows. Ctrl-scroll or pinch zooms time, and a drag
  or a sideways scroll pans it (panning stops following). Hover a bar for its
  label, status and duration, and click it to inspect the call.
- **Inspector.** Click any card and the inspector shows that branch's live
  call (the one it is firing, or else its latest). A picker switches to any
  of the branch's earlier calls. A clicked timeline bar shows that call. The
  inspector shows the call's label, status, duration, scope and index, then the
  folded prompt. Below the prompt is the call's whole **log**: every line its
  agent printed (model turns, tool commands with their full output and exit
  codes, diffs, failures). Each line carries its offset from the call's start,
  and narration is set apart in blue. The log streams while the call runs and
  stays at the newest line. Scrolling up stops that, and **↓ live** returns to
  it. The filter text highlights matches in the log; `‹`/`›`, or Enter in the
  filter box, step through them. **copy all** copies the whole log. The answer
  or error is shown under the log. Lines are selectable and every block has a
  copy button.
- **Pop out.** **pop out** opens the log in a movable, resizable window over
  the graph. Popped-out windows sit side by side, so several nodes can be
  watched at once. A window opened from a branch follows that branch's live
  call.
- **Previews.** Each card shows the latest line its call printed, and each
  wide enough timeline bar shows its call's latest line too. Hover over a card
  or a bar to see the last eight lines.
- With nothing focused, the inspector lists the calls firing now. Diagnostics
  and the run's end are at the bottom.

Keys, when no text field has focus: arrows move focus (`↑`/`↓` through the rows,
`←` to the parent, `→` into a branch or to open a chip). `Enter` folds or opens
the focused item, `F` toggles follow, `/` focuses the filter, `Space` pauses or
resumes the run, and `Esc` clears the focus.

## Interpreter ownership and live images

The interpreter's live image, shared macro tables, REPL, text equality, tests
and benchmark are maintained in the [Rebis repository](https://github.com/fmzbl/rebis).
`vendor/rebis-lang` carries that implementation unchanged. Ritual planning uses
`rebis_lang::Image` through `kaos_universe::ritual::image_for`, keyed by universe
and project root; Rebis handles compilation, check reuse and module invalidation.
Kaos owns the framework, host effects and the choice of image lifetime.

To refresh either Kaos checkout from a sibling Rebis checkout, run
`python3 ../rebis/contrib/vendor_rebis.py .`, then verify with
`python3 ../rebis/contrib/vendor_rebis.py . --check`.
Validate the host with `cargo test -p kaos-universe --no-fail-fast`.
See the [live-image host contract](../vendor/rebis-lang/docs/HOSTS.md#live-images)
for fingerprints, late binding, record differences and import budgets.
