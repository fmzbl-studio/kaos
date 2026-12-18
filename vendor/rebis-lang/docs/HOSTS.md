# Hosting Rebis

Rebis is dependency-free and performs no network I/O. A host owns the record,
model provider, budgets, policy, and persistence. The adapter boundary is the
small `Oracle` trait:

```rust
use rebis_lang::Oracle;

struct HostOracle;

impl Oracle for HostOracle {
    fn fire(&self, prompt: &str) -> Option<String> {
        self.try_fire(prompt).ok().flatten()
    }

    fn try_fire(&self, prompt: &str) -> Result<Option<String>, String> {
        // Return Ok(None) only for an intentional decline. Preserve provider,
        // authentication, and timeout failures as Err messages.
        todo!("provider call for {prompt}")
    }

    fn try_fire_routed(
        &self,
        prompt: &str,
        model: Option<&str>,
        scope: &rebis_lang::ExecutionScope,
        call: usize,
    ) -> Result<Option<String>, String> {
        // `None` means the host default. Parse `Some` with the host's own
        // provider/model registry, while `scope` and `call` identify this
        // firing stably inside parallel squares.
        todo!("provider call for {model:?}, {scope:?}, call {call}: {prompt}")
    }
}
```

Parse before any provider call. Build the initial `Record` only from sources
the user has authorized. Then call `orchestrate(expr, record, oracle)` and keep
the returned output, `Firing` trace, typed events, and diagnostics. Interactive
hosts should use `orchestrate_with_observer` to render events as they occur.

## Syntax and editor compatibility

Hosts that exhaustively match the public language surface must handle
`Expr::Invert`, `Expr::Model`, `TokenKind::Invert`, `TokenKind::Model`, and
`ExecutionEvent::SyntaxInverted`.
`invert_syntax(&Expr)` exposes the same pure dualizer used by orchestration.
Editors should preserve `(^ E)` as a unary structural node (rather than lowering
it to arrows at format time), highlight `^` as an operator, and attach exactly
one child in graph schemas. Existing serialized trees need no migration unless
they contain the new variant; unknown-variant handling should remain explicit.

The operator adds no provider capability and crosses no model boundary by
itself. Macro expansion beneath it uses the normal expansion budget, and only
the prompts in the resulting graph can reach `Oracle`.

`(/ provider:model expr)` is the complementary provider boundary. Orchestration
passes the active selector to `Oracle::try_fire_routed`; `None` means the host
default. The trait's default implementation ignores the selector and forwards
to `try_fire_scoped`, preserving existing hosts. A routing-aware host should
validate the opaque selector against its own configured providers and return a
normal oracle error for an unavailable model. Nested bindings have already
been resolved before the call, so the method receives exactly one effective
selector. Editors should store the binding as metadata on the annotated form,
not as an extra graph node.

## Learned functions

`(' block)` makes a block learnable, and the host is the learner. Two `Oracle`
methods carry it, both defaulted so existing hosts are unchanged:

```rust
use rebis_lang::{LearnCall, Oracle};

impl Oracle for LearningHost {
    fn fire(&self, prompt: &str) -> Option<String> { /* the model */ None }

    /// Ok(Some(answer)) answers for the block — it does not run. Ok(None) runs it.
    fn try_recall(&self, call: LearnCall<'_>) -> Result<Option<String>, String> {
        // call.function: "lf-…", stable across programs, runs and releases
        // call.source:   the block's canonical source (what defines the function)
        // call.input:    the argument, the value routed into the block
        Ok(self.learner.answer_if_confident(call.function, call.input))
    }

    /// The block ran and answered: learn from it.
    fn observe(&self, call: LearnCall<'_>, answer: &str) {
        self.learner.add_example(call.function, call.source, call.input, answer);
    }
}
```

- **Key by `call.function`.** It is the FNV-1a hash of the block's canonical
  source (`rebis_lang::learned_function_id`); the same block in any program is
  the same function, and the value never changes between releases.
- **Recall only what you trust.** How confident is enough is host policy. A
  declined recall costs one block run and teaches you one more example; a wrong
  recall flows on as if the block had said it.
- **Recall errors are not fatal.** `Err(message)` is reported as an
  `OracleFailure` diagnostic and the block runs.
- **Outcomes are yours.** `observe` delivers the block's answer, not whether it
  was right. A host that later learns the truth (a test passed, a trade settled,
  a person accepted it) should feed that to its learner with the same
  `function` and input.
- **Checkpointing.** `Checkpointed` forwards both methods and journals neither:
  a learner is meant to change between runs, so a resumed run asks again, and a
  declined recall runs the block, whose prompts are journaled as usual.
- **Events.** `ExecutionEvent::LearnRecalled` and `LearnObserved` carry the
  function, input and answer of every call, for traces and dashboards.
- **The block is an architecture.** `call.graph` is the block's model graph
  (`rebis_lang::ModelGraph::to_sexp`): prompts and macro calls are modules,
  `->` chains, squares gates with a learned mediator, groups parallel parts,
  `|…|` numeric nodes, `?<…>` data nodes, each with a stable path id. A learner
  can build one network per graph instead of treating the block as a black box.
- **The teacher's trace.** Override `observe_trace` to receive, with the final
  answer, what each module answered while the block taught (`NodeAnswer { node,
  name, answer }`), so every module — not only the output — can be supervised.
  Its default calls `observe`, so a host that learns final answers only is
  unaffected.
- **`rebis run FILE`** evaluates local forms with an empty input record.
  A prompt produces a diagnostic. For provider-backed programs use
  `kaos rebis run FILE` or implement `Oracle` in a host.
- **The block says how to train it.** `ModelGraph::training` (`:training` in
  the s-expression, `"training"` in JSON) gives the student (the outermost
  route's selector without its `key_value` parts), the settings (those parts,
  as text), the capacity (the outermost effort rung) and the inputs (a leading
  stage of `?<…>` / `|…|`). Generic on purpose: a numeric learner, a network
  trainer and an LLM fine-tuner read the same fields and interpret the settings
  their own way. A host that hands the block to a trainer named by the route
  (`fool:…`) may run the body unrouted while it teaches.

## Charged context archive and typed results

Seed `Record::context_mut()` with `ContextOrigin`-labelled entries before
orchestration. `append` assigns default charges and `append_charged` accepts an
explicit nonnegative weight; whitespace remains zero-charge. `ContextTree::extend`
shares another archive's immutable entries. The runtime archives source, inputs,
prompts, outputs, speculative output, refusals and diagnostics as execution
proceeds. Archive entries are separate from accepted evidence.

```rust
use rebis_lang::{ContextOrigin, NoModules, Oracle, Record, RuntimeLimits,
                 orchestrate_with_limits, parse};
struct Local;
impl Oracle for Local {
    fn fire(&self, _: &str) -> Option<String> { panic!("selection is local") }
}
let mut record = Record::from_texts::<&str>(&[]);
record.context_mut().append(ContextOrigin::ChatUser, "retry queue requirements");
let result = orchestrate_with_limits(
    &parse("?< (origin chat-user) <\"retry queue\">>").unwrap(),
    &mut record, &Local, &NoModules,
    RuntimeLimits::standard().with_context_visits(8_388_608), &mut |_| {},
);
assert!(result.diagnostics.is_empty());
assert_eq!(result.value.as_ref().unwrap().as_context().unwrap().nodes().len(), 1);
```

Read `Orchestration::value` / `Value::as_context` to retain tree identity, paths,
charge and provenance. `Orchestration::output`, `Value::render` and prompt
interpolation render bounded text; they do not replace the tree value. An
empty selection is `Some(Value::Context(...))`, not a missing value. External
Rust matches must handle the added `Value::Context` and `Expr::ContextSelect`.

`with_context_visits(0)` disables traversal. The default per-operation budget
is 8,388,608 query-byte/match/node units shared by nested selectors, with a
65,536-node value limit. Errors produce no partial selection. Parent navigation
cannot leave its entry. Parallel branches retain snapshot isolation and merge
archives in source order. Reading archived speculative output does not accept
it as evidence or grant it instruction authority.

Editor delimiter matching must use lexical tokens: `?<` opens the root and
nested `<` / `>` delimit branches, while quoted/commented angles and ordinary
arrow operators remain data or their existing operators. Kaos shares this
matcher between TUI and Visual for navigation and complete-block selection.

Kaos rebuilds token archives from retained sessions and run output. Its
`KAOS_CONTEXT_DATA` version-1 transport frames each origin-labelled UTF-8 entry
and the prompt by byte length, validates the entire frame, then separates the
archive before provider calls. Provider history limits therefore do not bound
what a later selection can read. `KAOS_REBIS_MAX_CONTEXT_VISITS` configures
explicit runs and chat harnesses through the same host setting.

## Symbolic context projection

Before implementing a provider adapter, see
[symbolic memory](SYMBOLIC_MEMORY.md) for optional context projection. The
evaluator enters `Oracle::try_fire_call(OracleCall)` with the original prompt
and an optional byte span identifying runtime-delivered input. Its default
forwards the existing effort/routing/attachment ladder unchanged. A projecting
host preserves the authored prompt, framing and all call metadata, and sends
only a smaller view of the designated data to its provider. Do not infer an
input span by parsing literal `INPUT:` text.

`memory::SymbolicMemory` provides immutable sources, typed definitions,
dependency closures, pins, corrections and exact caller-supplied cost
measurement. It performs no model calls or I/O. Hosts own extraction, recall,
archive persistence and tokenizer choice. Keep `Checkpointed` outside a
projecting host: replay keys and journal entries use the full original prompt,
while the inner host receives the typed call. No checkpoint format change or
Rebis syntax change is required.

## Modules

`(# name)` is resolved through the separate `ModuleResolver` capability. The
resolver receives a validated `ModuleName`; it returns Rebis source but never
executes it. Use `orchestrate_with_runtime` when a host supports modules:

```rust
use rebis_lang::{ModuleName, ModuleResolver};

struct Modules;

impl ModuleResolver for Modules {
    fn resolve(&self, name: &ModuleName) -> Result<Option<String>, String> {
        // The embedded std fallback handles `std/...`; route other
        // names to an approved user hypersigil store.
        todo!("resolve {name}")
    }
}
```

The core accepts only definition/declaration/import module bodies, caches compiled exports,
detects cycles, and limits a run to 64 distinct loads. A resolver must still
confine names to its intended storage root and treat module source as untrusted.

## Live images

A host that runs many short programs — an event handler per fact, a planner per
request — should run them through one `Image`. It keeps what every run would
otherwise rebuild: compiled modules (keyed by `ModuleResolver::fingerprint`),
the categorical check of each distinct program, and the image's own global
definitions. Answers and firings are exactly those of a plain run.

```rust
use rebis_lang::{parse, Image, Record};

let image = Image::new();
let program = parse("((# std/flow) (std-twice \"Review API changes\"))")?;
for _ in 0..1000 {
    let mut record = Record::from_texts::<&str>(&[]);
    // Compiles the framework once; every later run reuses it.
    let result = image.run(&program, &mut record, &oracle, &modules);
}
```

**Change while running.** `image.define(source)` installs every named `~` in
`source` as a global. A running program looks up a name it neither defines nor
imports at the moment of the call, so a redefinition reaches the next call in
every run, including runs already in progress — the Common Lisp model, with no
new syntax. A program's own definitions and imports shadow the image. Return a
real `fingerprint` (a modification time, a content hash) from your resolver and
an edited module and any modules importing its exports are recompiled at its next reference, mid-run included;
`forget_module` forces it. `generation()` changes with every accepted change.

`define` accepts named `~` definitions only and installs nothing when any item
is something else: an image takes definitions, never effects. The image is
`Sync`; concurrent runs and parallel branches may share one.

Two record-level differences from plain runs: a module's source is archived
only by the run that compiles it (start a record from `image.record()` to have
every module's source for `?<` selection), and the expanded program — the entry
with its imports folded in — is not archived beside the entry's own text.

Modules already compiled in the image do not count against a run's
`RuntimeLimits::module_imports` limit. Modules compiled by that run do, including
recompilation after an edit. Use a separate image for each resolver namespace:
a module's name and fingerprint must identify the same source across its runs.

The interpreter, REPL, tests and benchmark are maintained in the Rebis
repository. Kaos owns its per-universe images, framework, policies and rites.
From a Rebis checkout, sync the host bundle with
`python3 contrib/vendor_rebis.py /path/to/kaos`; append `--check` to verify that
source, tests, examples, documentation and crate metadata match byte-for-byte.
The script also works with a Kaos worktree. Cargo uses the host workspace's
release profile when the unchanged crate manifest is vendored.

## Memdex: indexed memory and memory first

`rebis_lang::memdex` is the memory a host shares across its conversations,
runs and agents. A `Store` is a directory with two append-only files: `blob`
holds every distinct text once, `table` one line per entry and per repeat
sighting. A prompt carries the index — one line per memory, `m:` plus eight or
more hex digits and a gist — and `resolve` fetches a memory whole by its key
from any store the process has opened (or the ones a host names, e.g. through
`REBIS_MEMDEX_STORES` or its own variable via `stores_from_env_var`).
`Store::sync(source, fetch)` hands the source its cursor so only new items are
hashed. Keys are FNV-1a over kind and text with a murmur finalizer: the same
text twice is one entry seen twice.

`memdex::observe` puts the store in front of an agent's looking. Before a host
runs a shell command or reads a file for an agent, it calls
`observe::seal(&Action)`; `None` means "just run it". A seal fingerprints
everything the action reads (file sizes and modification times, whole trees
for recursive commands up to `WALK_LIMIT` entries, the program binaries, and
`.git` state for read-only `git` subcommands). `Observations::recall(&seal)`
answers from memory when an identical action ran under the same fingerprint;
otherwise run it and `remember` the output. `forced` reports a trailing
`# fresh`, which bypasses recall. Whole-tree walks skip `.git`, `target` and
`node_modules`; a path naming something inside them is fingerprinted directly.
The classifier errs toward running: a stale answer is the one failure it must
not have.

## Offline type checking

For an acceptance gate, call `resolve_modules_checked(&expr, &modules)` and
reject its diagnostics before passing the merged expression to `typecheck`.
It resolves top-level imports and their transitive dependencies without
executing terms, includes declarations and embedded `std/*` fallbacks, caches
loads, and rejects missing, unreadable, malformed, cyclic or excessive modules.
The default limit is 64 distinct loads. Modules contain definitions, `_`
declarations and imports; executable startup forms are invalid.

`resolve_modules` is a separate, best-effort inspection API: failures can omit
modules, so its output alone is not evidence that the complete graph checked.
Standalone `rebis typecheck FILE` currently uses that inspection API and prints
inferred signatures. `rebis check FILE` only parses syntax. Kaos's
`rebis check FILE` uses strict resolution, then type checking, with nonzero
exit status for errors. Budget/guard advisory passes remain source-local.

A type check can reject undeclared macros or invalid pure `__` terms; `_`
is optional syntax, not a switch that enables checking. Callers needing
structural values or equality proofs should use the pure kernel. Named model
answer contracts do not validate the meaning of generated prose.

The model reference is compiled from `src/reference.rs`'s document list,
including CATEGORY, HOSTS and both technical papers. Sync those sources into
Kaos's `vendor/rebis-lang` and rebuild the host to refresh
`KAOS_REBIS_KNOWLEDGE`; editing a checkout does not update an existing binary.
The knowledge toggle and its per-conversation override control attachment;
this documentation update does not enable it automatically.

## Obtaining, and files

`(&)` and `(&: source)` obtain values through the `Inlet` capability — the
input counterpart of `Oracle`. Use `orchestrate_with_inlet` to supply one:

```rust
use rebis_lang::{Attachment, Inlet, Received};

struct HostInlet;

impl Inlet for HostInlet {
    /// `(&)` — no source named, so the host chooses one.
    ///
    /// Synchronous: to implement "stop until it receives input", block here
    /// until a value arrives (park the run, wait for a delivery). `label` is
    /// the name an enclosing `(= name …)` will bind the value to, when there
    /// is one, so a host that asks a person can say what it is asking for. It
    /// is a courtesy — nothing routes on it.
    fn ask(&self, label: Option<&str>) -> Option<Received> {
        todo!("obtain a value for {label:?}")
    }

    /// `(&: source)` — the program named something.
    ///
    /// Defaulted to `None`, so a host grants access by WRITING this method
    /// rather than by forgetting to forbid it. A program may name a file; it
    /// cannot open one. Confine names to an intended root: a Rebis program is
    /// a thing people share, so running one should not be an act of trust it
    /// does not look like.
    fn load(&self, source: &str) -> Option<Received> {
        let bytes = read_within_the_project(source)?;
        Some(match media_type(source) {
            // Text becomes the value: interpolate it, route it, recall on it.
            None => Received { text: String::from_utf8(bytes).ok()?, attachments: vec![] },
            // A picture has no useful text, so the value is its NAME and the
            // bytes travel beside the prompt rather than described into it.
            Some(media_type) => Received {
                text: source.to_string(),
                attachments: vec![Attachment {
                    media_type,
                    name: source.to_string(),
                    bytes,
                }],
            },
        })
    }
}
```

The core never fetches anything itself. Returning `None` yields an
`InputUnavailable` diagnostic and the program continues — a program that reads
a file is not a program that requires one.

### Attachments

Files reach a model through `Oracle::try_fire_attached`, defaulted to
`try_fire_routed` — so a text-only host implements nothing, and a program that
attaches a picture still runs under it with the picture unseen.

```rust
fn try_fire_attached(
    &self,
    prompt: &str,
    attached: &[Attachment],
    model: Option<&str>,
    scope: &ExecutionScope,
    call: usize,
) -> Result<Option<String>, String> {
    // `attached` is everything in scope, outermost `+` first.
}
```

Two rules a host should follow:

- **Refuse rather than drop.** A provider that cannot carry a PDF should say
  so, not send the prompt without it — a confident answer about a picture the
  model never saw, with nothing in the transcript to explain it, is worse than
  an error.
- **The prompt is not rewritten.** What the model reads is still the program's
  own text. A file is beside the prompt, never described into it: the runtime
  authors no prompt text of its own, here as everywhere.

### Deliberation

Two things arrive together at the bottom of the ladder, and they are different
questions. `Thinking` says WHERE a call's reasoning goes — `<->` keeps it apart,
`>-<` closes it, `Unsaid` leaves it to the host. `Effort` says HOW MUCH to ask
for — the `low` / `medium` / `high` / `max` rungs of `(: level …)`, or `None`
for no `:` in scope.

```rust
fn try_fire_effort(
    &self,
    prompt: &str,
    attached: &[Attachment],
    model: Option<&str>,
    thinking: Thinking,
    effort: Option<Effort>,
    scope: &ExecutionScope,
    call: usize,
) -> Result<Option<String>, String> {
    // Both, or neither: they are orthogonal, and `(: max (<-> A))` sets both.
}
```

`try_fire_effort` defaults to `try_fire_thinking`, which defaults to
`try_fire_attached`, so a host that has never heard of either concept implements
nothing and runs the program unchanged. That is what makes these wrappers rather
than stores.

A host that honours them should read both, and let the narrower win: `Closed`
asked for no deliberation at all, and no effort overrides that. A host with a
single reasoning switch should treat any effort as "on"; a host with a ladder of
its own should map the four rungs onto it. Neither is asked to invent a rung the
program did not write.

Kaos implements a blocking `ask` — a run that reaches one suspends in an
`awaiting input` state and resumes exactly where it stopped — and a `load`
confined to the run's directory. Its `kaos-agent::attach` module is a worked
example of the provider side: one `Wire` per provider family, images and
documents for Anthropic, images for the OpenAI-compatible hosts and Ollama, and
nothing on the wire for a coding-agent CLI that reads the path itself.

Hosts that exhaustively match the language surface must handle `Expr::Ask`,
`Expr::Load`, `Expr::Context`, `TokenKind::Amp`, `TokenKind::Load`,
`TokenKind::Plus`, and `ExecutionEvent::InputReceived`.

## Claiming a mediator

`([M] A B …)` whose head is pure symbols is judged by the calculus: each branch
answer is scored by round-trip holonomy onto the mediator's own tokens and the
lowest wins. Free, deterministic, and blind to anything outside the run — the
right default, and not the only judgement worth making.

Two that it cannot express, and neither is worth a twenty-third operator:

- **counting agreement.** How many branches said the same thing is arithmetic on
  the answers, not a similarity score. `[consensus]` does not count ballots; it
  prefers whichever branch reads most like the word *consensus*.
- **asking the world.** Whether an answer passes a test suite is a fact a host
  knows and a language cannot.

So a host may claim a mediator by name:

```rust
use rebis_lang::Mediation;

fn mediate(&self, mediator: &str, branches: &[String]) -> Mediation {
    match mediator {
        // The modal answer. Self-consistency, spelled at last.
        "vote" => modal_index(branches).map_or(
            Mediation::Refused { why: "no branch agreed with another".into() },
            Mediation::Chose,
        ),
        // A gate that reaches outside the run needs authority the LANGUAGE
        // cannot check, because it does not know what this run may do.
        "check" if !self.may_run_commands => Mediation::Failed {
            message: "`[check]` needs command authority".into(),
        },
        "check" => branches
            .iter()
            .position(|branch| self.verifier_accepts(branch))
            .map_or(Mediation::Refused { why: "nothing passed".into() }, Mediation::Chose),
        // Everything else means what it means everywhere else.
        _ => Mediation::Declined,
    }
}
```

Four rules, and the first two are the ones that keep this from becoming a
second language:

- **Decline by default, and decline loudly.** A host that claims every name it
  is handed silently redefines `[merger]` and `[judge]` for every program it
  runs. Claim a short, documented list; return `Declined` for the rest.
- **A judgement fires nothing.** The square has already run every branch written
  on the page by the time a host is asked, so a hosted mediator costs exactly
  what a calculus-judged one costs. This is what keeps a program's price
  countable by reading it, and a host that fired a model inside `mediate` would
  break the property the language exists to have.
- **A refusal is not a failure.** `Refused` means the gate ran and nothing
  survived; `Failed` means there was no gate. A run that cannot tell them apart
  cannot tell "verified as wrong" from "never verified", which is the whole
  value of having a gate.
- **A mediator carries no command.** A square's head is one atom, so `[check]`
  can name a gate and cannot carry `rm -rf /` into one. Whatever a hosted gate
  runs is the host's configuration and the operator's decision, never a string
  the program wrote. Keep it that way: a program is a thing people share.

Hosts that exhaustively match the language surface must also handle
`ExecutionEvent::MediatorHosted`.
