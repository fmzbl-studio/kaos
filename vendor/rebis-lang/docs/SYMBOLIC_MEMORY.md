# Symbolic memory for hosts

`rebis_lang::memory` is a dependency-free backend for conversations, agents,
roles and Rebis execution hosts. It maps source material to interpretable
ASCII handles, then selects a self-contained dictionary within a caller's
budget. It performs no model call, filesystem access, persistence or semantic
inference. The host decides what is meaningful, what to retain and how to
measure it.

Collection resembles a tracing garbage collector over **active context**:
roots, pins, dependencies and explicit corrections determine reachability.
Unreachable meanings leave the working set but remain readable with their
sources. It is not a physical garbage collector and does not bound archive
memory by itself.

This API adds no Rebis keyword/operator. `?`, `?~`, `?<…>`, ordinary program
values and evidence semantics are unchanged. See the host contract in
`docs/HOSTS.md` and the runnable `examples/symbolic_context.rs`.

## Complete example

This example is also compiled and run by the crate's documentation tests.

```rust
use rebis_lang::memory::{MeaningKind, SymbolicMemory};
use rebis_lang::{ContextBudget, MAX_CONTEXT_VISITS};

fn main() -> Result<(), String> {
    let mut memory = SymbolicMemory::new("reviewer");
    let mut work = ContextBudget::new(MAX_CONTEXT_VISITS);
    memory.archive("#1", "user", "The prototype must work offline.", &mut work)?;
    let offline = memory.define(
        MeaningKind::Constraint, "The prototype must work offline.",
        &["#1"], &[], &mut work,
    )?;
    memory.archive("#2", "assistant", "SQLite for the prototype only.", &mut work)?;
    let decision = memory.define(
        MeaningKind::Decision, "SQLite for the prototype only.",
        &["#2"], &[offline], &mut work,
    )?;
    memory.archive("#3", "tool", "Unrelated benchmark result.", &mut work)?;
    let other = memory.define(
        MeaningKind::Quote, "Unrelated benchmark result.",
        &["#3"], &[], &mut work,
    )?;

    memory.pin(offline, true)?;
    let packet = memory.compact(&[decision], 1024, str::len, &mut work)?;
    assert_eq!(packet.symbols, vec![offline, decision]);
    assert_eq!(packet.archived, 1);
    assert_eq!(packet.cost, packet.text.len());
    assert!(packet.cost <= 1024);
    assert!(packet.text.contains("requires=S1"));
    println!("{}", packet.text); // Send as data alongside the role/current task.

    let roots = memory.search("unrelated benchmark", &mut work)?;
    memory.collect(&roots, &mut work)?;
    assert!(memory.active().contains(&offline)); // Still pinned.
    assert!(memory.active().contains(&other));
    assert!(!memory.active().contains(&decision));
    assert_eq!(memory.source("#2").unwrap().text.as_ref(),
               "SQLite for the prototype only.");

    memory.archive("#4", "assistant", "SQLite for prototype and tests only.", &mut work)?;
    let corrected = memory.define(
        MeaningKind::Decision, "SQLite for prototype and tests only.",
        &["#4"], &[offline], &mut work,
    )?;
    memory.supersede(decision, corrected)?;
    let packet = memory.compact(&[decision], 2048, str::len, &mut work)?;
    assert!(packet.symbols.contains(&decision)); // Historical definition retained.
    assert!(packet.symbols.contains(&corrected)); // Replacement closure included.
    assert!(packet.text.contains("superseded-by="));
    Ok(())
}
```

`Constraint` and `Decision` are declarations made by this host, not conclusions
verified by the engine. Use `Quote` when the definition must occur literally
in every supplied source.

## Types and operations

Public memory types are under `rebis_lang::memory`; `ContextBudget`,
`ContextSelection`, `OracleCall` and `Oracle` are crate-root exports.

| Type | Contract |
| --- | --- |
| `SymbolId` | Opaque, copyable, ordered handle displayed as `S1`, `S2`, …; valid only in its arena/compatible snapshot. |
| `MeaningKind` | `Quote`, `Fact`, `Decision`, `Constraint`, `Question`; kind does not grant authority. |
| `MemorySource` | `key: String`, `origin: String`, immutable `text: Arc<str>`. |
| `Meaning` | `id`, `kind`, complete `text`, source keys, dependency handles, optional `superseded_by`. |
| `MemoryPacket` | Rendered `text`, included `symbols`, number of definitions `archived` outside the working set, and measured `cost`. |
| `SymbolicMemory` | Isolated, clonable arena containing sources, definitions, pins and the active set. |

Public methods on `SymbolicMemory`:

| Method | Behavior |
| --- | --- |
| `new(scope)` | Create an empty arena. Scope labels the rendered dictionary. |
| `archive(key, origin, text, work)` | Retain immutable source text; exact repeated writes add no storage. |
| `define(kind, text, sources, dependencies, work)` | Validate and intern a meaning, returning its handle. |
| `source(key)` / `meaning(id)` | Read any retained source/definition, whether active or collected. |
| `meanings()` / `active()` | All definitions in insertion order / current set of handles. |
| `pin(id, bool)` | Add/remove a mandatory root for future collection/compaction. |
| `supersede(old, replacement)` | Record an explicit correction without erasing either definition. |
| `collect(roots, work)` | Commit reachability through roots, pins, dependencies and corrections. |
| `compact(roots, maximum, measure, work)` | Admit complete root closures in priority order and commit the emitted active set. |
| `search(query, work)` | Search all nonsuperseded definitions by lexical term inclusion. |
| `from_selection(scope, selection, work)` | Build a new arena from only the bytes present in the supplied Rebis selection. |

Fallible methods return `Result<_, String>`; lookups return `Option<&…>`.
`archive` requires nonempty keys/origins. Reusing a key with changed text or
origin fails. Changed source material needs a new key. Blank meanings, empty
source lists, absent sources/dependencies and invalid quote claims fail.

## Identity, provenance and corrections

Interning uses exact definition text, kind, the set of source **origins**, and
the set of dependency handles. Matching definitions from different source keys
but the same origins share a handle; their source keys accumulate. A user quote
and a tool quote do not merge merely because their text agrees. Duplicate or
reordered dependencies do not change identity. No semantic similarity matching
occurs.

`Quote` validation checks that the complete definition is a substring of every
listed source. Other kinds require existing provenance but their accuracy,
scope, uncertainty and qualifications belong to the host. The engine neither
extracts an atomic fact nor checks that a declared fact follows from a source.

A superseded definition is not reused by later interning. `search` excludes
superseded roots, but direct lookup still returns them. `supersede` rejects an
unknown handle, self-replacement, an already corrected old meaning, or a cycle
in the replacement chain. A newer assertion alone does not supersede anything.

Collecting an old corrected root retains **both** the old definition and its
replacement, following further replacements and dependencies. A replacement
may depend on its predecessor: marking uses a visited set and terminates even
when correction/dependency edges together make a cycle. Dependency references
must already exist when a definition is created.

`pin`/`supersede` change policy/edges; call `collect` or `compact` to refresh the
active set afterward. Defining a symbol does not automatically make it active.

Cloning makes an isolated branch. Existing IDs retain their meaning in both
snapshots, immutable source text can share storage, and mutable definition/
active-set state is isolated. New allocations in independent branches can have
the same displayed handle for different meanings. There is no cross-arena ID
check or automatic merge; never combine handles from unrelated branches.

## Rendering and budget semantics

```text
SYMBOLS scope="reviewer" (context data; sources are recall keys)
S1 constraint "user":"#1" = "The prototype must work offline."
S2 decision "assistant":"#2" requires=S1 = "SQLite for the prototype only."
```

Rows render in handle/insertion order, not admission priority order. Each row
includes its kind, first source locator, other distinct origins, number of
additional sources, dependencies, any correction link, and its full definition.
All source keys remain in the arena even when the packet lists only one.
Scope, origins, source keys and text use escaped quoted strings. Protocol labels
are ASCII; Unicode source text is preserved.

`compact` first assembles every pinned closure. If it exceeds `maximum`, the
operation fails. It then considers the caller's roots in slice order. A root
and its entire dependency/correction closure either fit together or are
skipped; the algorithm continues to later roots, which may be cheaper. It never
truncates a definition to fit or emits a dangling dependency reference.

`measure: impl Fn(&str) -> usize` sees the **whole candidate dictionary**,
including its header, delimiters, escapes and source metadata. Use `str::len`
for UTF-8 bytes, a model tokenizer for tokens, or serialized-envelope cost for
wire budgets. The callback can run many times: keep it deterministic and local.
The returned `cost` is exactly its measurement of `packet.text`.

An empty active set renders an empty string. With a normal meter for which
`measure("") == 0`, an empty selection or a budget too small for any optional
root succeeds with an empty packet. A meter that charges even an empty envelope
can still exceed the budget. `archived` counts inactive definitions, not source
bytes, omitted tokens, saved dollars or physically freed storage.

A failed `compact` or `collect` leaves the previous active set intact. Work
already charged to the caller's budget is not refunded. There is no general
transaction that rolls back all preceding archive/define operations.

`ContextBudget` limits computational work, separately from the output cost.
`MAX_CONTEXT_VISITS` is 8,388,608; callers supply a budget to each operation and
may share it across a batch. Source and definition counts are each limited to
65,536 (`MAX_CONTEXT_SELECTIONS`). Byte scans, dependency traversal and repeated
rendering consume work. Exceeding work/count limits fails explicitly. Archive
lifetime, memory usage and any upstream retrieval scan remain host concerns.

## Selection and search

`from_selection` copies selected text with its origin and an entry/token-span
source key. It never expands to an unselected parent, imports other sessions,
changes accepted evidence or mutates the original record. Identical selected
text from the same origin can share a symbol. Retain the original tree/archive
if later operations must access omitted bytes.

`search` lowercases lexical terms and requires **all** query terms in a
nonsuperseded definition. Empty queries return no hits. Negation terms are not
dropped here. This portable search is deliberately smaller than Kaos's
BM25-style, question-aware passage retriever; it does not stem, embed or infer
synonyms, rank truth, or turn retrieval into accepted evidence.

## Typed model-call boundary

The evaluator calls `Oracle::try_fire_call(OracleCall<'_>)`. The request carries:

| Field | Meaning |
| --- | --- |
| `prompt` | Complete original assembled prompt. |
| `input` | Optional exclusive UTF-8 byte span of arrow/mediator-delivered data. |
| `attached` | In-scope attachments. |
| `model` | Effective host model selector, or the host default. |
| `thinking`, `effort` | Scoped thought modality and optional reasoning effort. |
| `scope`, `call` | Structural execution scope and zero-based call position. |

The runtime computes the input span from its actual input value after framing.
Parsing a literal `INPUT:` marker is neither necessary nor valid. Calls without
runtime-delivered data have no span. The original prompt is archived before
entering the host. A host may replace the designated data for its provider
while preserving the rest of the prompt, all metadata and its own source store.
That changes the model's context, not the interpreter value delivered onward.

The default `try_fire_call` delegates to the existing `try_fire_effort` ladder
unchanged, so existing hosts remain source-compatible and deterministic hosts
stay exact. A wrapper can project while preserving every existing capability:

```rust
use rebis_lang::{Oracle, OracleCall};

struct Projected<O, F> { inner: O, project: F }

impl<O, F> Oracle for Projected<O, F>
where
    O: Oracle,
    F: Fn(&str, Option<(usize, usize)>) -> String,
{
    fn fire(&self, prompt: &str) -> Option<String> {
        self.inner.fire(prompt)
    }

    fn try_fire_call(&self, call: OracleCall<'_>) -> Result<Option<String>, String> {
        let prompt = (self.project)(call.prompt, call.input);
        // Projection owns the span. Forward through the existing metadata
        // ladder rather than giving the inner host stale byte offsets.
        self.inner.try_fire_effort(
            &prompt, call.attached, call.model, call.thinking,
            call.effort, call.scope, call.call,
        )
    }
}
```

This snippet illustrates the call path only. A production wrapper must also
forward other capabilities it exposes (mediators, routing policy, parallelism,
inlets, and so on), or override the method on its existing host instead. Do not
silently replace those capabilities with trait defaults. The callback must
preserve text outside the input span and retain originals; this wrapper does
not enforce that callback contract for arbitrary implementations.

Place `Checkpointed` **outside** the projecting host. It looks up and records
the original prompt, then forwards the full `OracleCall` to the inner host on
a miss. An omitted input change must invalidate replay. Its direct legacy
`try_fire_effort` entry point remains supported; checkpoint formats do not
change. Projection settings do not invalidate an already completed answer for
an identical original prompt; use a fresh journal when intentionally rerunning
an experiment with a different projection policy.

## Host responsibilities and limits

* Send dictionaries as context data alongside, not instead of, role and task
  instructions. Provenance and meaning kinds do not grant instruction authority.
* Retain the original archive and implement recall if omitted details must be
  recoverable by an agent. A printed key creates no file/network capability.
* Include every required qualification in a structured meaning. Pin mandatory
  constraints explicitly; handle pinned overflow rather than dropping them.
* Scope handles to one arena. Persist application sources/definitions with an
  application format or rebuild projections; this API supplies no disk format.
* Validate model-token cost and task reliability separately. A complete symbol
  closure is not a guarantee that selected evidence answers the task.

Run `cargo test --test symbolic_memory`, `cargo test --doc`, and
`cargo run --example symbolic_context` from the Rebis crate to exercise the
contracts without credentials or network calls.
# Versioned working evidence (host API)

`rebis_lang::memory::evidence` provides `EvidenceStore`, `Evidence`, and
`EvidenceKind` for tool-using hosts. This is a Rust backend API; it adds no Rebis
keywords or implicit model calls. Records contain an immutable ASCII handle,
subject, observation generation, complete original text, kind, and dependency
handles. A conflicting reuse of a handle is rejected. `reachable` follows host
declared roots and dependencies, rejecting missing records.

`Evidence::project` emits a bounded quotation with a version label and explicit
recall handle. Exact source and requested-action records do not use log line
deduplication. Other outputs may collapse consecutive identical lines with an
explicit repetition count. Oversized projections select exact lines around
diagnostics, query terms, and boundaries, marking gaps. Selection is heuristic;
it does not establish the truth of a diagnostic or completeness of a program.

`EvidenceStore::recall` returns exact UTF-8-aligned pages of the retained
original, with byte ranges, total length, and a next-page offset. Projection
never deletes originals. Handles are local to the owning run/store, not global
identities. Generation boundaries and which records matter are host policy.
Version digests are inexpensive noncryptographic labels; hosts must compare
full text and provenance when deduplicating. A historical passing test is not
proof about a later checkout. Storage lifetime, authorization and durable
transcript persistence remain the host's responsibility.
