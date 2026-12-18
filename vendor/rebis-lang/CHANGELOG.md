# Changelog

All notable changes to Rebis are documented here. The project follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Model graph: think and imagine

- `ModelNode::Think` — `(<-> B)` is no longer transparent in a model graph: it is a `think` node
  whose body (path id `id.0`) a learner deliberates, running B's model repeatedly on its own state.
- `ModelNode::Imagine` — `{A B …}` is an `imagine` node: parts that model what the block is not
  given, trained by a learner to predict. Both serialise as `(:think :id … :body NODE)` and
  `(:imagine :id … :parts (…))` (JSON `"think"` / `"imagine"`).

### Learned functions: `(' block)`

- `rebis run FILE` executes local forms. Model prompts report a diagnostic.
  The standalone CLI no longer sends requests to a training server.

- Add `(' E …)` — the quote then whitespace — making the block `E` a learned
  function: the host is asked to recall its answer for the routed input
  (`Oracle::try_recall`), and when it declines the block runs as its own teacher
  and the host observes the input and answer (`Oracle::observe`). Both methods
  are defaulted, so hosts and programs that learn nothing are unchanged and the
  wrapper is the identity. `('x y)`, quote attached, keeps its meaning.
- Functions are named by their canonical source: `learned_function_id` gives
  `lf-` + the FNV-1a 64-bit hash, stable across programs, runs and releases.
- `LearnCall`, `ExecutionEvent::LearnRecalled` and `LearnObserved` are public;
  `Checkpointed` forwards recall and observation without journaling them.
- `ModelGraph` / `ModelNode`: a learned block compiled to its architecture —
  modules, chains, gates, parallel parts, numeric and data nodes, with stable
  path ids — passed to hosts as `LearnCall::graph` (s-expressions; JSON via
  `to_json`). `Oracle::observe_trace` delivers the teacher's trace, each
  module's answer (`NodeAnswer`), defaulting to `observe`.
- `Training` (`ModelGraph::training`): how the block asks to be trained, for any
  trainer — the outermost route is the student with `key_value` settings
  (`(/ lora:qwen4:4b:epochs_3 …)`), the outermost effort rung the capacity, a
  leading stage of `?<…>` / `|…|` the inputs. Emitted as `:training` / `"training"`
  only when the block says something.
- Parser, formatter, syntax inversion, macro expansion, hygiene, borrow, guard,
  category and tree tooling all understand the form; `tests/learned.rs` covers
  syntax, identity, teach/recall, routing, failures and checkpoint forwarding.

### Memdex: indexed memory and memory-first observation

- Add `memdex`, the indexed, content-addressed memory hosts share across
  conversations, runs and agents: a store is two append-only files (`blob`,
  `table`); a prompt shows one `m:` key and a gist per memory and `resolve`
  fetches a memory whole by key; `Store::sync` indexes only what a source
  gained since its cursor. Moved from Kaos, where chats, Abraxas, chronicles
  and agents already used it; Kaos now re-exports it from here. It is the one
  host-support module that touches the filesystem; the evaluator never calls it.
- Add `memdex::observe`, memory first for agents: `seal` proves a shell
  command or file read is a pure observation (a conservative allowlist; any
  redirect, substitution, expansion, background job or unknown program is not
  sealed) and fingerprints everything it reads — named files and trees, the
  programs it runs, the repository state behind a read-only `git` query.
  `Observations::recall` answers an identical action whose seal still holds
  with its key and the earlier output; `remember` indexes a fresh run. A
  command ending in `# fresh` always runs.
- `rust-version` is 1.89 (`File::lock` keeps cross-process appends ordered).

### Live images and the REPL

- Add `Image`, a long-lived Rebis that keeps compiled modules (by resolver
  fingerprint), checked programs (by entry text, module versions and image
  definitions) and global definitions across runs, and accepts changes while
  programs run. `Image::define` installs `~` definitions that every run sees
  at its next call of the name, including runs in progress (late binding);
  `undefine`, `definitions`, `source_of`, `forget_module`, `generation`,
  `stats` and `record` complete the surface. A program's own definitions and
  imports still shadow the image. No new forms or glyphs.
- `Image::run_with_inlet` answers and fires exactly what a plain run does. On
  a host benchmark (`examples/image_bench.rs`, release build), one measured
  Kaos one-rite workload took about 66-90 us warm against about 25 ms plain.
  The example defaults to Rebis's standard library and also accepts a directory
  of host modules; it reports cold and warm image costs separately. In an image a module's source is archived only by the run that
  compiles it (`Image::record` returns them all), and the expanded program is
  not archived a second time.
- Macro tables are shared and copy-on-write: entering a scope no longer
  deep-copies every definition in scope.
- Inside the numeric plane, `[same]` compares two texts exactly when either is
  not a quantity, answering 0 or 1 with no call (`'|([same] ,a ,b)|`).
  Quantities compare as before. First half of the Lisp plan's phase 4.
- Add `rebis repl`: a live image at the terminal. `~` forms define or
  redefine; other forms run with the person answering each prompt (or
  `:echo` for dry runs); `:defs`, `:show`, `:undef`, `:load`, `:stats`.
  Collection modules are fingerprinted by modification time, so an edited
  module is recompiled on its next reference.

### Close, rescue, items and quasiquote

- Add `(</> A …)`, the closing tag of `<>`: answer `A` and end the innermost
  enclosing `{ }` space, or the run. Nothing after it inside that boundary runs;
  it fires nothing, a close inside a macro closes the caller's boundary, and the
  first close in source order wins a square. The cost floor stops at any form
  that may close. Emits `ExecutionEvent::Closed`.
- Add `(%? A B)`, rescue: when `A` answers nothing, run `B` with `A`'s
  diagnostics as its `INPUT:`. Caught diagnostics are handled — they move from
  the run's diagnostics to `ExecutionEvent::Rescued`. Typed as a coproduct and
  priced at the attempt.
- Add `(?# A …)`, items: read an answer's numbered or bulleted lines (or every
  line) as a list of held text, firing nothing. Spreads, frames and counts like
  any list; interpolates renumbered.
- Add `` `A ``, quasiquote: a quote whose `,name` holes fill where it runs —
  syntax splices, text arrives held. Written, visible lexical capture for
  anonymous `~`. A macro parameter fills it at expansion; `'` still fills
  nothing.
- `'"…"` is held text: it answers and interpolates its characters and never
  fires, and is traced so a mediator reads held items as `RESULT` blocks.
- New `TokenKind`s `Close`, `Rescue`, `Items`, `Quasi`; `</>`, `%?` and `?#`
  are operator values and `operate` names. The `><` authoring contexts teach
  the four forms.

### Symbolic context memory

- Add the host-neutral `memory::SymbolicMemory` API: immutable sources, exact
  interning, typed meanings, dependency closures, pins, explicit corrections,
  recoverable collection and caller-supplied context cost measurement.
- Keep symbolic compaction in the backend, with ASCII symbol handles and
  self-contained definitions. Add no language keywords or operators; existing
  `?`, `?~` and context selections retain their semantics.
- Share the engine with Kaos conversation excerpts and both agent protocols.
  Preserve provenance and complete native call/result pairs; measure escaped
  native receipts before sending them. Symbols include definitions rather than
  relying on a model to know arbitrary aliases.
- Add the backwards-compatible `Oracle::try_fire_call(OracleCall)` boundary,
  identifying runtime-delivered input by byte span. Hosts can project data
  without parsing prompt markers or changing authored instructions. Forward
  metadata through `Checkpointed` and retain full original replay keys.
- Document the complete backend API, cost semantics and host responsibilities
  in [Symbolic memory](docs/SYMBOLIC_MEMORY.md), with executable Rust examples.

### Symbolic categorical types and offline validation

- Replace word type operators with `(? A)` and `(.. (* Tag A) ...)`; use
  `0`/`1` for empty/unit types and `*` for unlimited declared budgets.
- Check closed `__` products, sums, functions, normalization and equality
  certificates with bounded work. Keep pure equations separate from effectful
  model contracts and predicate gates.
- Solve recursive inference groups; validate aliases and distinct sum tags;
  preserve macro binding hygiene and closed core scopes; charge expanded aliases
  and labels against resource limits. Compare cost components independently.
- Add `resolve_modules_checked` and strict import-aware `kaos rebis check`.
  Loki validates host compatibility, all entry points and modules through
  `loki check`, shared with repair adoption and diagnostics.
- Refresh the type reference, papers, authoring guidance and compiled model
  knowledge. Runtime cost limits and semantic assumptions remain explicit.

### Standard-library context applications and audit

- Expand std to 44 embedded modules and 376 exports. Add `std/archive`,
  `std/retrieve`, `std/provenance` and `std/investigate`, plus context APIs in
  all 40 existing modules. Retrieval preserves complete tree values and does
  not implicitly accept archive text as evidence.
- Validate standard-library scopes with `(within tree)`; missing or non-tree
  bindings are diagnostics rather than accidental text queries. Failed structural
  operations stop dependent binding bodies; absent evidence still supports caches.
- Add exact, bounded numeric context count/token/charge observations and
  charge/span vectors, with measurement, linear and sample wrappers.
- Fix `std-spent` to count oracle starts; free trace steps no longer inflate it.
- Fix `std-restart` to return the attempt it judged without drawing it again.
  Make context-orbit evaluate and bind intermediate transformations; preserve
  existing syntax-orbit behavior.
- Add a canonical context-answer prompt and teach grimoire drafting the new
  modules. Clarify inert selectors and persistent archives in phrasal guidance.
- Publish complete callback/cost contracts and a tested incident example in
  STD_CONTEXT/STD_API; compile the guide into host references and systems paper.

### Structural context selection

- Add `?< selector <refinement> ... >` with charged Fibonacci subtree values,
  entry-scoped navigation, charge/span/origin filtering, ordered sibling unions,
  bound-value intersections and explicit result limits. Bindings and arrows
  preserve immutable tree values; provider rendering is bounded separately.
- Add indexed lexical matching, deterministic ordering, shared nested work
  limits, malformed-selector diagnostics, and typed `Orchestration::value`.
- Integrate full retained Kaos run/chat archives through validated byte framing,
  independently of provider history windows; support editor/source round trips.
- Extend canonical, malformed-input, limit, composition and host transport tests.
- Document selectors, typed composition, charge/provenance, host transport and
  limits across the guides, reference, standard-library guidance and four papers.
  Add an executable incident investigation and regenerate the published artifacts.
- Match context delimiters in the shared TUI/Visual editor using lexical tokens,
  so quoted punctuation cannot change a block selection. Update Vim syntax
  highlighting for nested selectors, strings and comments.
- Teach the operator in default source generation and grimoire drafting; recover
  a leading context expression from generated prose without dropping its root.
- Export `NoModules` for bounded hosts and expose the shared traversal limit in
  Kaos configuration as `KAOS_REBIS_MAX_CONTEXT_VISITS` (zero disables selection).
- Make paper listing validation resolve the Cargo workspace target directory so
  the same build scripts work in Kaos's bundled language package.

### Charged archive and excerpt search

- Add `(?~ query)`, a local, zero-model-call search over source, input, run
  output, and host-supplied chat history. Context is stored as lossless charged
  lexical tokens in a persistent Fibonacci tree, with subtree pruning,
  deterministic ranking, provenance, and bounded UTF-8 excerpts.
- Preserve branch snapshots and imaginary/evidence boundaries. Add parser,
  formatter, tree, higher-order operator, cost, and dry-run coverage.

### type system

- **Declarations fail closed.** Every syntactically present `_` now leaves
  either a signature or a diagnostic. `(_ f)`, a target that is not a bare
  name, a domain or codomain that is not a type, a ceiling that is not a
  number, and a ceiling too large for its counter were all discarded in
  silence, and the program then ran with no ceiling at all — an author sees
  an accepted program and believes a budget is enforced. Declining to
  *infer* an unknown shape is conservative; declining to read a ceiling the
  author wrote is not.

- **A declared universal is rigid inside its own definition.**
  `Object::Var` meant both "a hole the solver may fill" and "a variable the
  author quantified". Conflating them let `(_ ident (? A) (? A))` be
  implemented by calling a `Number → Number` helper — and the
  generalization step then read the solved substitution back over the
  declaration, so `rebis typecheck` printed `ident : Number → Number`. It
  accepted a lie and then told one. `Object::Rigid` is the distinction, and
  a declared scheme is now restored exactly as written.

- **A call is priced by expanding it.** An argument has no cost of its own:
  Rebis substitutes rather than evaluates, so where a parameter sits
  decides the price. Unmentioned, the argument never runs; inside a `$` it
  becomes text and still does not fire; only a position that runs it costs
  anything. Summing arguments made the floor exceed what a program can
  spend — and a declared budget is refused against that floor, so a false
  alarm was reachable, which is the one thing the enrichment promises
  cannot happen. Recursion stops on a **cycle** rather than a depth limit,
  so the floor stays a property of the program.

- **A `[]` mediator written as a bare name is charged.** Everywhere else a
  bare name is a reference and nothing runs; in mediator position it is the
  macro that converges the branches. Every square in the library was
  missing it.

- **A square's branches must agree on what they consume**, since a product
  hands every branch the same input — and the square now answers that
  common input, not the mediator's product domain, which is what it hands
  the mediator rather than what it asks a caller for.

- **`=` binds a type**, and the top-level walk enters its scope instead of
  descending past it into two unrelated siblings. This exposed that a
  **read** (`&: source`) was typed as a pass-through wrapper, answering its
  own path rather than the source's contents.

- **Argument counts are checked**, mirroring `apply`'s rule: equality, or a
  floor for a gathering macro. A **spread** (`,name` on a non-parameter) is
  checked neither positionally nor for count, because one written argument
  may become five.

- **Unification is transactional.** A structural unify that failed halfway
  left its earlier bindings behind, so later checks read a substitution
  shaped by a failure.

### standard library

- **`std-keep` and `std-considered` were each defined twice**, in modules
  that both load, so the later one silently won and one of each pair was
  unreachable through `(# std)`. The loader's definition count had
  disagreed with the source all along — 307 against 309 — and nothing read
  it. Renamed to `std-keep-spell` (`std/grimoire`) and
  `std-considered-privately` (`std/imaginary`); `std/memory` and
  `std/thought` keep the plain names they already effectively owned.

- **Four declarations promised more than their bodies could keep**, found
  by rigidity: `std-commutator` declared its stages over a variable
  unrelated to the work they are handed, `std-solve` declared an answer
  unrelated to the chain producing it, and `std-descend` promised its outer
  stage could answer anything while requiring a `Topic`.

### language

- **`[cons]` — the one constructor, and `map`/`filter` with it.** Phase 6 of
  `docs/PLAN_LISP.md` was parked on "a decision about `$`'s evaluation
  strategy". It did not need that decision, and the recorded obstacle was not
  the real one. Building a list of unknown length needs a cons, and every way
  of writing one in source goes through a quote — `'(,head ,tail)` — where the
  quote makes everything inside it data, so neither end substitutes. Measured:
  `(= xs '(2 3) |'(1 ,xs)|)` answers `(1 '(2 3))`.

  A mediation RUNS its operands, which is exactly what `$` declines to do. So
  the constructor is a name rather than a glyph, it adds no token, and the
  decision to leave `$` alone stands untouched. Exactly two operands and the
  second must be a list: an append that lifted a lone scalar is the reading
  tried and reverted for `$`.

  `std/list` gains `std-map`, `std-filter` and `std-fold` on the back of it,
  all free, all over a gathered parameter. Two of the plan's claims were stale
  and are corrected there: `[empty]` over a gathered parameter **does** gate,
  and `fold` already worked before any of this.

- **A parameter named after a mediation no longer becomes one.** `((~ c (sum)
  '|([sum] ,sum 2)|) (c 5))` reported "`5` is not a numeric mediation" — the
  parameter was substituted into mediator position, turning `([sum] ,sum 2)`
  into `([5] 5 2)`, and the diagnostic named the argument rather than the
  collision. Mediator position holds a NAME, by the language's own rule that a
  parameter reaches a body through `,` and a written name does not. `[,judge]`
  still substitutes, which is how every judge in std is passed.

### std

- **`std/grimoire` replaces `std/genesis` — a wish becomes a spell you keep.**
  Genesis drafted a program that answered one wish, showed it to the person,
  ran it, and remembered a SENTENCE about it. The next wish was drafted from
  that sentence, so every wish paid full price for its own program forever. A
  generator that never keeps what it makes is one you pay for twice.

  Three changes. A spell is a **macro with parameters**, not a closed program,
  so the next caller writes the call and skips the drafting. A draft carries
  **its own price** — a `; Cost:` comment, the rule every macro in this library
  is already held to by test — so the person approves a number rather than a
  shape. And the book holds **source**, not a description of source: `!` inside
  `{ }` still reaches every later draft, but what crosses is the spell whole,
  which a later draft can adapt.

  The drafting instruction also drops the rule that made its predecessor
  expensive. Mandating "at least two independent branches" for anything
  quantitative turns every one-call question into four; a shape that spends
  four calls answering one question is a worse program, not a safer one.

  Eleven macros: `std-wish` `std-lore` `std-keep` `std-draft` `std-revise`
  `std-approve` `std-settle` `std-cast` `std-scribe` `std-spell`
  `std-session`.

  The loop is `std-session` and is deliberately not inside `std-spell`. Genesis
  looped forever inside its own entry point, so every host that wanted one
  answer had to write its own way out. One wish per call; the session is a
  macro a host opts into. Each turn is drafted knowing the ones before it with
  nothing added — a cast's answer is made outside the space `std-scribe` works
  in and so enters the record, and `std-lore` reads it. The conversation is the
  record.

- **The inventory counts definitions.** `matches("(~ ")` counted the language's
  own grammar wherever a module quoted it — `std/grimoire` shows a generator
  the macro form, and the count grew by three without a macro being written.
  Counted at the head of a line now: **38 modules, 294 macros**.

- **`docs/STD.md`'s inventory had drifted.** Five modules were missing from the
  table — `std/assurance`, `std/group`, `std/harness` and `std/thought` long
  before today, plus the new one. All five are in it now, and the phrasal count
  in design rule 1 says three rather than two, which is what the test enforces.

- **`std/parallel` — independence, and what a host may do with it.** Five
  macros, and no scheduler. The square was already the whole parallel
  mechanism: it states that its branches are mutually isolated, and
  `orchestrate_parallel` spends that on threads while merging answers in source
  order, so a program reads the same at any concurrency. What was missing was
  vocabulary for the claim, and the shapes the existing figures leave out.

  `std-paired` fills the missing corner of `std/map`'s table — two workers over
  two inputs, where `std-map-two` is one worker over two and `std-zip` is two
  workers over one. `std-in-stages` names the barrier: two phases under an
  arrow, where phase two reads only phase one's merged value and at most one
  phase is ever live, so a program caps its own width instead of inheriting the
  host's. `std-reconvened` and `std-reconvened-three` are all-reduce — apart,
  together, apart again knowing what the whole found, together — which is what
  a panel usually wants and what a plain square cannot do. `std-reduced` ends a
  map in work rather than in a judgement, the stage `std/map` has no room for.

  Deliberately absent, and documented as absent: race, first-past-the-post and
  timeout, because completion order is discarded on purpose and there is no
  clock; locks and critical sections, because branches share no mutable state;
  deadlock, because no primitive waits. A speculation macro was drafted and
  dropped — it expands to exactly `std-fan`, and a synonym is not vocabulary.

  A sixth macro was written, tested, and removed: a tree fan-in over four
  workings, justified by the belief that nesting squares narrows what the outer
  mediator reads. It does not. A mediator reads every answer produced anywhere
  inside its square, nested mediations included, so the tree handed the outer
  judge six answers instead of two. Only the arrow narrows, which is now stated
  in the module and in `docs/STD.md`.

### paper

- **A 52-page examples paper, *Rebis by Example*.** The monograph explains the
  language and the specification defines it. Neither shows it used, and a
  language whose whole claim is that structure should be visible is best argued
  for by showing structure.

  Twelve complete systems, each larger than the last: one call, a pipeline, a
  fan-out with a mediator, a gate, a vocabulary of macros, a measurement that
  never passes through a model, a system with a memory boundary, one with an
  invariant, a service that repairs itself in a hundred and fourteen lines, a
  research system that measures before it believes, that same system given the
  ability to rewrite itself, and a federation coordinator at two hundred and
  sixty-two. Every form in the language appears where a system could not be
  built without it, and is explained there.

  All twelve listings parse as part of the build, and their costs are counted
  rather than estimated — exactly while control flow is static, as a range once
  a gate chooses, and as a rate per round once a loop turns.

  Twenty full-page figures, fourteen of them new: the escalation map, the first
  three systems drawn, the gate and what depends on it, what crosses out of an
  imaginary space, where a number that decides comes from, the invariant
  checking a stage nobody remembered to check, the protected set, why three
  readings must not see each other, five faults with five different right
  answers, the split that is spent when it is selected on, the three bounds that
  end one program, six moves that recur, the cost ladder, and the whole
  production responder on one page.

  The last system is 1,017 lines and is a real one: an on-call responder that
  watches a service, triages, forms a hypothesis in a square and tests its own
  prediction before acting, mitigates within three independent limits it cannot
  change, suspends at a port for anything irreversible, verifies, communicates,
  writes a postmortem, and afterwards may rewrite its own playbooks — graded on
  a rehearsal of past incidents rather than on the next outage. It also ships in
  `examples/`, where `tests/examples.rs` caught a real arity bug in it: a
  stopping macro written with no parameter, which parses and expands and fails
  only at run time.

  The fourteenth is 2,471 lines and is the paper's closing argument: a lineage
  that trains and compresses a model continuously, in which the two objectives
  are each other's instrument. The model reads its own failures and names what
  compression must not remove — a preservation set no profiler can produce,
  because ranking parameters by magnitude does not know what a capability is.
  The compression removes everything else, and what breaks first is the sharpest
  available map of where the model was thin, so those failures become the next
  curriculum. Smaller comes from one side and better from the other, and a
  capability that vanishes at eight bits and returns at sixteen was
  memorization.

  Three loops at three rates, a Pareto gate with five guards against candidates
  that look better and are worse, a ratchet that makes the sequence monotone, a
  weekly re-measurement of an archived generation to catch the evaluation
  harness drifting under the lineage, and a section that measures the system's
  own premise and reports whether its ledger supports it. What it may not edit —
  the suite, the holdout, the measurement code, the contamination check, the
  floors, the ledger — is the whole safety argument, and the program says so.

  The fifteenth is 3,778 lines and designs hardware: an architecture search for
  AI inference accelerators, working from first principles. Physics first — the
  femtojoules per MAC and per byte moved, the reticle limit, the sustainable
  watts per mm², the defect density — then the workload measured in its two
  halves, then the bound those two imply, and only then an architecture. The
  order is the argument: a design at sixty percent of the physical bound and one
  at ninety are not two points to compare, and a search that only knows which of
  its own attempts was best cannot tell them apart.

  Fourteen gates in ascending order of cost, so that a design which will fail
  the last one fails the first. Seven physical clauses that cost nothing, then
  numerics, simulation, the compiler that must actually schedule it, scale-out,
  the kernels it ships with, the competitor it will meet at its own ship date —
  then RTL, verification with the distinction between tested and verified
  intact, floorplan, physical closure, thermal at the hot spot rather than the
  average, test, reliability at a duty cycle near one, the system it sits in,
  and cost with yield. Then a person, because a mask set is the one decision
  here that cannot be undone.

  Three figures: the roofline with its three ceilings, the gate stack, and the
  whole programme on one page.

  This replaces the 25-page *Rebis in Brief*, which explained the language a
  second time.

- **Section 8, architectures that outgrow one program.** Every architecture the
  systems paper described was one program — one source, one record, one trace,
  one checkpoint, one authority policy. The new section covers the scale past
  that: what bounds a single program in the first place, what a system becomes
  when it exceeds those bounds, and which guarantees survive the boundary.

  The bounds are not syntactic and are usually mistaken for one another. A
  record bounds subject coherence, because topical retrieval over one store
  degrades as the store holds several subjects. A checkpoint bounds the failure
  domain, because recovery replays completed answers and retries one unfinished
  unit. And self-reference bounds the source: `<>` and `><` make a program's own
  text a value it pays to carry, so a program can grow past the size at which it
  can still rewrite itself — which is ordinarily the capability the growth was
  for.

  Past those bounds a system is several programs, and `&` already carries the
  property a federation needs: a port carries a value, not authority. A value
  from a peer is data on arrival exactly as a value from a person is. Records do
  not federate — sharing a store merges retrieval spaces and reproduces the
  first bound across a wider surface — so evidence crosses as an explicit value,
  which is the rule sibling square branches already follow, one level up.

  Also covered: the kernel replicated at several versions, and the rule that a
  candidate is validated by the kernel that will run it rather than the one that
  produced it; systems whose models retire before their source does, where the
  language makes a dependency locatable rather than stable and supplies no
  expiry at all; cost as a quantity a system governs with `(: ,level …)` and a
  meter that must sit outside the set it may rewrite; observability where the
  trace is an archive rather than a document, and sampling must be structural;
  and the seed that is no longer the system, where what stays authoritative is
  the adoption gate rather than the original source.

  Section 8.8 states what the core deliberately lacks — discovery, consensus,
  distributed transactions, capability tokens, schemas — and why adding them
  would cost the layer separation the whole paper rests on. One new
  parser-checked listing and one new figure. The paper is 81 pages.

- **Both papers cover the extent.** The systems paper gains section 2.2,
  *Quantity, and quantity that is many*, stating the three consequences that
  bear on system design rather than on notation: results are exact, so a system
  gates on decidable conditions and the unstated tolerance does not exist; the
  cost is zero, so the class of decision a program can make without a call is
  larger than arithmetic; and the limits are stated rather than hidden, from
  elimination overflow to the refusal of an irrational size. Section 8.5 says
  what a multi-column ledger is, now that there is a word for it.

  The examples paper extends chapter 6, *Measurement that never passes through
  a model*, with the case that motivates the whole thing: one reading rarely
  decides anything, and the usual way to settle three of them is to ask a model,
  which is to let the thing being judged supply the judgement about itself. One
  new parser-checked listing, whose weighting is exact, whose readings arrive one
  per port because text may never become structure, and whose policy is a line of
  source a reader can disagree with.

### language

- **A quantity may be many — linear algebra in the numeric plane.** A quoted
  list there is an **extent**: `'(1 2 3)` is a vector, `'('(1 2) '(3 4))` is a
  matrix, and the quote is what tells either from `(1 2 3)`, which is a group
  answering its last — the distinction the syntax plane already drew between a
  list and a call. No glyph was added, and no value kind either: an extent
  crosses out as the list it is, and a list has been a value since `'` earned
  one.

  Every operator means over many what its abstract sense already meant over one.
  `$` adds side by side, `^` negates entrywise and is still an involution, `/`
  and `[round]` and the parts of the turn reach the leaves, and a fold given one
  extent converges what that extent holds — so `([sum] '(2 4 9))` is still
  fifteen while `([sum] u v)` is a vector. `[product]` is the product of which
  the plane previously knew only the one-by-one case: a lone quantity scales,
  two vectors contract to their inner product, a matrix and a vector give an
  image, two matrices compose. `[reciprocal]` remains the inverse under that
  multiplication and is therefore the matrix inverse.

  Two asymmetries are the subject's own rather than this language's. Scaling
  belongs to a vector space and shifting does not, so `[product]` broadcasts a
  lone quantity and `$` refuses one — a uniform shift is `+`, which already
  reaches every quantity written in its scope, and `(+ 10 '(1 2))` is `(11 12)`.
  And what needs one quantity says so: a gate, a regime, a framing's shift and
  an order all refuse many rather than reading the first entry, which would be a
  wrong answer in the shape of a right one.

  Five mediations name what arrangement has and arithmetic does not —
  `[transpose]`, `[determinant]`, `[rank]`, `[solve]`, `[identity]` — plus
  `[root]`, the exact square root where the plane has one, including a negative
  quantity's, which is turned.

  All of it is exact, and that is the point rather than a detail. A determinant
  is exactly zero or exactly not, a rank is a fact rather than a threshold on a
  singular value, and a solved system is the answer rather than a residual — so
  a program that gates on a numeric condition gates on a decidable one, and the
  tolerance a floating-point implementation would have needed, chosen by nobody
  and written down nowhere, does not exist. What has no exact answer refuses and
  names what does: an irrational size points at `[norm]`, and eigenvalues are
  absent because the roots of a characteristic polynomial are irrational in
  general. Whether a *given* quantity is an eigenvalue is a determinant, so the
  half of that question with an exact answer is available.

  It is also free, like everything else inside the boundary. An inverse, a
  determinant, a least-squares fit and the gate that reads them cost zero model
  calls between them, which moves a whole class of decision out of the prompts:
  weighting a set of readings, fitting a trend, asking whether a system of
  constraints has any solution at all.

  Two latent bugs surfaced with it and are fixed, both in the macro layer rather
  than in the plane. Spreading happened **twice** for a gathering parameter — a
  written `,` and then the gathering itself — which nothing noticed until a
  matrix arrived as a run of loose numbers with its rows gone; it now happens
  once per operand. And hygiene skipped a `,` at depth zero on the grounds that
  it must be a parameter hole, so a macro that bound a list and then spread it
  pointed at a name nobody had bound, silently spreading nothing; a comma over a
  name the body itself bound now follows the rename.

- **`:` — how hard to think.** `(: level A)` sets a deliberation effort over a
  subtree: `low`, `medium`, `high`, `max`, and only those. The two thought
  wrappers were the ends of a ladder with no steps — `>-<` closes deliberation,
  `<->` asks for the model's own default — and the rungs between them were
  reachable only from outside the program, as a launch flag that applied to
  every call in a run equally. A program could say *where* its thinking went but
  not *how much* of it to buy, and so could not spend differently on the one
  node that decides something than on the twenty that do not.

  Shaped like `(/ selector body)` and scoped like it: an inner effort overrides
  the enclosing one, closing the body restores what held before it, and several
  body forms are one body, as under `/`, `=` and `+`. It is a form rather than a
  postfix so a drawing can show which part of a program thinks hardest — the
  same reason routing stopped binding after an expression.

  Effort and thought placement are different questions and compose in either
  order: `(: max (<-> A))` asks for a lot of reasoning AND for it to be kept
  apart, and neither wrapper discards the other. Where they conflict the
  narrower wins — `>-<` asked for no deliberation, and no effort overrides that.

  `(: ,name A)` takes the rung from a value a run decided, exactly as `(/ ,m A)`
  takes a model, with the same layering: at expansion `,name` is a macro
  parameter, and whatever survives expansion is a name the run looks up. One
  deliberate difference from a route: a rung that names nothing is declined with
  a diagnostic and **the body still runs** at whatever effort was already in
  scope. A refused route skips its body because guessing a backend spends money
  nobody agreed to; a rung has a safe fallback, because the ambient effort is
  exactly what the subtree would have had had the form not been written.

  This is the only wrapper in the language that changes how much work is done —
  that is its purpose. What it does not change is what is computed: the same
  calls, in the same order, on byte-identical prompts.

  The colon heads a form only where a form can start, immediately after `(`,
  which is the rule `/` already uses and what keeps `claude:opus5` one word. The
  host learns of the effort through `Oracle::try_fire_effort`, the last rung of
  the same defaulted ladder, which receives the thought modality beside it and
  defaults to `try_fire_thinking` — so a host that has never heard of the form
  runs the program unchanged.

- **`<->` and `>-<` — where a run's thinking goes.** Two wrappers over the same
  glyphs the arrows and `<>` / `><` are already built from, so the language
  gained a feature and no token. `(<-> A)` opens: deliberate, and keep the
  deliberation in its own context rather than in the record. `(>-< A)` closes:
  answer without deliberating at all.

  A model's reasoning is not its answer. It is usually longer, it is about how
  the answer was reached rather than about the subject, and a record that
  swallows it answers every later flashback with deliberation instead of
  findings — while discarding it is how a system becomes unable to explain
  itself. `<->` keeps both and separates them. `>-<` is the other half: a
  reasoning model shares one budget between thinking and answering, so a gate
  that needs one token back should not spend three hundred deciding to say it.

  Modalities over a subtree, exactly as `/` is for routing: the wrapper says
  how, the body says what, and closing the body restores whatever held before
  it. Both cost exactly what their body costs, like a dream and an imaginary
  space and for the same reason — they change where thinking is kept, never how
  much work is done, and the prompts a model receives are untouched.

  The host learns of it through `Oracle::try_fire_thinking`, which defaults to
  ignoring the modality. An adapter that has never heard of reasoning runs the
  program unchanged and it means the same thing, which is what makes this a
  wrapper and not a store.

### std

- **`std/linear` — sixty-four macros of linear algebra, and not one primitive.**
  The vocabulary on top of the extent: the words a person doing linear algebra
  already has, spelled the way the rest of the library spells things, and every
  one of them written in Rebis out of operators that were already there.

  Shape (`std-entries`, `std-rows`, `std-columns`, `std-square`), taking one
  apart (`std-entry`, `std-row-of`, `std-column-of`, `std-as-row`,
  `std-as-column`), arithmetic (`std-minus`, `std-negated`, `std-scaled-by`,
  `std-dot`, `std-image`, `std-composed`, `std-product-of`, `std-outer`,
  `std-power-of`, `std-zeroed`), structure (`std-transposed`, `std-adjoint`,
  `std-identity`, `std-determinant`, `std-trace`, `std-rank`, `std-inverse`),
  systems (`std-solved`, `std-augmented`, `std-consistent`,
  `std-least-squares`), size and geometry (`std-norm`, `std-magnitude`,
  `std-distance`, `std-unit-vector`, `std-projection`, `std-rejection`,
  `std-cosine-squared`, `std-cross`, `std-triple`), exact transforms
  (`std-quarter-turn`, `std-reflection`, `std-scaling`, `std-shear`,
  `std-rotation`), the turn entrywise, and the predicates a gate reads —
  `std-singular`, `std-invertible`, `std-independent`, `std-symmetric`,
  `std-hermitian`, `std-orthonormal`, `std-perpendicular`, `std-parallel`,
  `std-coplanar`, `std-eigen-test`.

  `std-entry` is the one worth pointing at: indexing by recursion through the
  gate, which is the same argument `car` and `cdr` lost in `std/list`. There is
  no indexing operator and there did not need to be. `std-trace` is the same
  move one level up — take the first entry of the first row, drop that row and
  that column, do it again — and dropping a column is dropping a row with a
  reflection either side of it.

  `std-rotation` states a limit rather than working around one. Rotation by a
  named angle is not available and should not be: the cosine of a rational angle
  is almost never rational, and a matrix of approximations would be a lie about
  a plane that refuses floats. A rotation given by a rational point on the
  circle is exact, and there is one for every Pythagorean triple.

  Everything in the module is free, which `tests/linear.rs` proves by running
  every macro of it under an oracle with no answers at all.

- **`std/genesis` — a fixed seed that evolves while it runs.** A program that
  writes a program, with a person in the loop. The seed is compiled into the
  crate and is the same bytes on every run; what changes is the generator it
  becomes mid-session, and it changes without a byte being written anywhere.

  `{ }` forgets a round — the asking, the drafting, the corrections — so an
  afternoon of work does not make every later prompt read an afternoon of
  transcript. That looks like it should make evolution impossible, and the way
  through is that a DREAM INSIDE A SPACE joins the imaginary plane, which every
  later space reads. `!` is the channel: a round keeps one sentence, drops the
  rest, and the next draft is written knowing it.

  A draft is TEXT, not `><`. `(>< …)` fires and runs what comes back, and there
  is deliberately no way to obtain generated source without running it — which
  is the right operator for a program that should simply happen and the wrong
  one for a draft nobody has read. So `std-drafted` answers with source, the
  person reads and corrects it through `&`, and only `std-executed` hands the
  approved text to `><`. That gap is the module.

  `std-drafted-only` stops before running, for a host that wants to offer
  `execute` as a choice rather than a consequence.

- **`std/thought` — deliberation, and where it is kept.** The vocabulary for the
  two operators, so a program says what it means rather than which glyph it
  wants: `std-terse` and `std-decided` close deliberation at a gate,
  `std-reasoned` and `std-accountable` keep it where someone will later ask why,
  and `std-considered` is the composition the pair exists for — think on the
  work, not on the protocol that reads its answer.

- **`std/canon`'s gates close their own deliberation.** `std-binary` and
  `std-agreed` wrap their protocol prompt in `>-<`. Both ask for exactly one
  token, and a reasoning model shares one budget between deliberating and
  replying, so a page of thought before a digit is a page the reply did not get.
  Every gate in the library routes through those two, so every gate inherits it.

- **A `%` gate now reads its verdict out of the answer.** The rule was that a
  condition's answer had to be exactly `0` or `1` ignoring whitespace. It is now
  that the answer must *contain exactly one* `0`-or-`1` token. `The correct
  result is 0.` decides; so do `0.`, `**1**`, and `` `0` ``. A local model told
  to return one character returns the right verdict wearing a sentence about as
  often as it returns the token, and the old rule spent two calls to decide
  nothing.

  **Uniqueness is the whole safety property**, and it is why this is not "find
  the first digit". `I found 0 issues, so the answer is 1` carries two verdicts
  and its leading digit is the wrong one; it decides nothing and reports the new
  `AmbiguousCondition` diagnostic. A token is a whitespace-separated word with
  non-alphanumerics trimmed from its ends and matched exactly, so `10`, `1.000`
  and `0/1` are not verdicts — a scan for the characters would have swallowed
  every one of them.

  Two things it deliberately does not do. It does not read words, so `Yes` is
  still `InvalidCondition`: matching English would be endless and untrue of the
  next language. And no reading detects negation — `The answer is not 1.` holds
  one token and decides `1`. A gate is the cheapest call in a program and so the
  right place to spend a compliant model or a constrained sampler.

  `InvalidCondition` now means specifically *no verdict token*, and the new
  `AmbiguousCondition` means *several*. They are different authoring problems:
  the first prompt got no answer, the second invited prose. The same reading
  governs an invariant's verdict, which is a binary gate under another name, and
  both sites now go through one function (`gate_answer`) rather than each
  matching on trimmed text.

  Every answer the old rule accepted is still accepted, so no working program
  changes meaning.

- **`i` — the quarter turn in the numeric plane.** `^` negates and negating
  twice is the original, so `^` is a *half* turn; the plane had nothing whose
  square was it. Now it does, and a quantity is a flat part plus a turned one.
  There is no new operator: `i` is a numeral like `42`, and `($ 2 ([product] 3
  i))` is `2+3i` out of glyphs that were already there. Four readings a fold
  cannot give are new mediations — `[flat]`, `[turned]`, `[conjugate]` and
  `[norm]` — and each answers a flat quantity, so everything downstream of one
  keeps working.

  Nothing that did not have a turn behaves differently. A flat quantity prints,
  compares, rounds and reduces exactly as before; a turned part that cancels
  prints as a plain number rather than one with `+0i` after it. A *bound* `i` is
  still looked up before the numeral is read, so a loop counter or macro
  parameter called `i` is unaffected, and a word that merely ends in the unit
  (`pi`, `std-i`) is still a word — the coefficient is parsed, not assumed.

  Exactness is kept the way the plane keeps it everywhere else. Multiplication
  crosses the parts over, and division goes through the conjugate so the
  denominator becomes flat and nothing is approximated. A magnitude is the
  square root of the norm and is usually irrational: `[abs]` answers when it is
  exact (`3+4i` is `5`) and otherwise refuses and names `[norm]`, which always
  is — the same rule as `[round]`, where the grid is asked for and never
  assumed.

  What a turn has no answer for is a diagnostic rather than an invented value.
  There is no arrangement of the turned quantities that multiplication respects,
  so `[less]`, `[more]`, `[max]`, `[min]` and `/` refuse one; answering `0`
  would be a wrong answer in the shape of a right one, and `%` reads `0`, so a
  branch would then be taken on it. `Number` accordingly has no `Ord` at all —
  order is `Number::compare`, which returns a `Result`, because a `PartialOrd`
  yielding `None` would make `<` silently false. `[same]` is structural and
  reads a turn as readily as a number.

  A turned quantity crosses into text as `2+3i` and reads back in, which is the
  existing rule about the planes composing holding for the two-part form — and
  it has to, because a binding stores what a quantity printed as. `+` is an
  operator in source, so a literal in a program is written with `$`; the joined
  form is a crossing, not a source form. Pinned by `tests/quarter_turn.rs`,
  whose every case runs with no model available at all: the turn lives inside
  `| |`, so it costs nothing.

  This is unrelated to the imaginary *space* `{ }`, which is a modality of
  memory and shares nothing with it but a word mathematics chose badly.

### std

- **`std/context` — the record as a budget.** Three modules already owned the
  operators (`std/memory` the flashback and the dream, `std/imaginary` the space,
  `std/amend` the supersede); none owned the accounting. Every accepted answer
  becomes evidence, a recall reads the record and a `+` framing puts it in scope,
  so every line is paid for again by every later prompt — and the lines
  responsible are usually not findings but RECEIPTS: an exit status, a diff, a
  line of JSON, the word DONE.

  `std-performed` is the shape that fixes it, and the idea the module is built
  from: run the work inside a space and let the space answer a free `|1|`, so the
  step is visibly done without its transcript becoming evidence. `std-obtained`
  extends it to the measurement seam — press a button, then read the exact value
  it wrote with `(&: …)`, because a firing that reports `the Sharpe was 1.78` has
  put a figure through a paraphrase and the paraphrase is what gets compared.
  `std-forgotten` keeps nothing at all, not even plane memory.

  `std-once` is the only one that saves calls rather than lines: one firing asks
  whether a finding is already known, and the work runs only if it is not.
  `std-briefed` frames a multi-stage working with a recalled subject instead of
  restating it per stage. `std-compacted` is the operation the module exists for —
  recall a subject, reduce it, supersede what it held, and dream the replacement,
  which needs all three memory operators at once and is easy to get wrong at a
  call site. `std-compacted-by` is the same with a caller's own reduction, for a
  subject whose value is in what the default wording would discard.
  `std-narrowed` reduces what reaches one working without touching memory.

  Two wordings were added to `std/canon`, which is where phrasings live:
  `std-established` (conclusions and their falsifiers, explicitly discarding the
  reasoning — a summary that keeps the steps has compacted nothing) and
  `std-bearing-on` (the part of a memory that touches one question, quoted rather
  than paraphrased).

  Inventory: 31 modules / 175 macros → **32 modules / 185 macros**; the pinned
  counts in `tests/std_library.rs` move with it. Eight new tests assert what
  became EVIDENCE rather than what ran — `std-narrowed` shipped broken in a first
  draft because it threaded the extract through an arrow's `it`, which a working
  whose body begins with an arrow consumes as its own input, so the extract
  arrived empty. It binds the extract and passes it as an argument now.

- **`std/geometry` — figures: vertices, edges, and closure.** A mediator square
  is already a star whose points cannot see each other, and an arrow chain is
  already a path that never converges; this module names the figures that need
  both. `std-circuit` closes a path back onto its origin so the origin is read a
  second time by its own round trip, and `std-holonomy` converges the two
  readings — with a symbol judge that is a promptless test of whether transport
  around the loop preserved the claim. `std-triangle` reads one ring from each of
  its three vertices, which asks what the figure says independently of where
  reading began. `std-radial` is the hub-and-spoke wheel a bare square cannot
  draw, since square branches are isolated and a shared brief has to travel down
  each spoke by arrow.
- **`std/divine-geometry` — proportion, and figures that generate themselves.**
  Where `std/geometry` lays out a fixed number of vertices, these are rules about
  ratio applied to their own output. `std-vesica` is the seed — two workings,
  each read through the other, converged together with both wholes, so a claim
  true only inside the overlap is visible as such rather than credited to both;
  `std-triquetra` is the flower's generating cell, every pair overlapped before
  any of them are allowed to agree. `std-inscribe` pins a construction between an
  outer frame and an inner seed, written with backflow so the deliverable is the
  frame. `std-section` is one proportional cut and `std-golden` is that cut
  applied to its own remainder — finishing the greater part each round and
  carrying only the lesser forward, which is linear in rounds where `std-dnc` is
  exponential and `std-anneal` re-fires the whole structure.
- **`std-next` moved from `std/spiral` to `std/divine-geometry`.** The
  Fibonacci recurrence now sits beside the proportion its ratios converge on:
  the growing ladder and `std-golden`'s shrinking cut are one construction read
  in two directions. `std/spiral` re-exports it by nested import — the same
  mechanism `std/tournament` uses for `std/spread` — so `(# std/spiral)` still
  brings `std-next` into scope and no caller changes. Pinned by test:
  `spiral_reexports_the_fibonacci_recurrence_from_divine_geometry`.
- **Every macro now documents every parameter, and both rules are enforced.**
  The library carried cost notes unevenly and, in `std/assurance`, a C-style
  signature convention that appeared nowhere else. Every macro in all
  twenty-two modules now states a contract for each parameter (what shape it
  must have, how often it fires), a `; Cost:` note in terms of those parameters,
  and an example. Two new build-gate tests keep it that way:
  `every_macro_documents_its_cost` and
  `every_macro_documents_each_of_its_parameters`.
- **`std-try-else`'s cost is corrected.** Its note implied it was cheaper than
  `std/gate`'s `std-or-else`. It is not: the primary is spliced into both the
  condition and the accepted branch, so acceptance fires it twice plus a judge
  call. What laziness buys is that the fallback never runs unless needed — worth
  having when the fallback is the expensive one, not a saving on the happy path.

- **`std/spiral` — Fibonacci restart scheduling.** Attempt budgets are lengths
  of text rather than numerals, so the recurrence is `($ a b)` and the whole
  ladder is assembled during expansion with no model call. `std-solar` and
  `std-lunar` are mutually recursive twins: the lunar draw wraps the working in
  `^`, making a retry a genuinely different reading rather than the same prompt
  fired again. Banishment is structural — only the distilled crossing reaches
  the next rung, and it travels by arrow because `$` carries text, not values.
  `std-restart` is the same ladder without polarity, for the ablation.
- **`std/sieve` — short-circuit gating over several judges.** The language
  cannot synthesize a bare 0 or 1, so these combinators compose control rather
  than conditions: nested `%` means a later judge expands only when an earlier
  one left the decision open, and a rejected sieve pays for one judge.
- **`std/mirror` — orientation duality as a combinator.** `^` was used inside
  `std/dialectic` but never offered as a strategy; `std-both-ways` runs a
  working in both orientations and converges them, promptless with a symbol
  judge.
- **`std/seam` — the `&` input port.** No std module used the input seam
  before, which left the library unable to express a gate that is not a
  judgement. `std-gated-by` runs a working and lets the host decide: a port
  symbol yields the host's value with no model call, so mechanical fitness
  reaches a program here or nowhere. Port names are not values — the evaluator
  never substitutes them — so the module fixes the canonical name `seam`.
- Inventory: 16 modules / 58 macros → **20 modules / 77 macros**; the pinned
  counts in `tests/std_library.rs` move with it.

- **Syntax inversion `(^ E)`.** A pure, involutive orientation dual that
  recursively exchanges `->` and `<-` while preserving operand order. Atoms,
  imports, macro definitions, and `$` are fixed; groups, squares, and quoted
  syntax are traversed. Macro calls expand before their result is inverted. The AST,
  parser/token API, formatters, deterministic calculus, orchestrator events,
  tree/mandala renderers, CLI help, Vim syntax, and Kaos host all expose it.
- **String composition `($ A B …)`.** The one operator over the language's
  fundamental value. It *interpolates* its operands into one string and yields
  that string — pure text construction, nothing inside `$` fires or runs. An
  operand contributes text: a prompt its characters, a symbol its bound value, a
  macro its expanded text (not fired), a nested `$` its assembled text; any other
  (a program) contributes nothing. The assembled string is a prompt in the
  position the `$` sits, so it fires there, once. It never peeks inside a quoted
  string: a `$` in a prompt (`"it cost $100"`) stays literal. Interpolation adds
  no model calls. **Variables are macro parameters** — no binding keyword — and a
  text constant is a macro whose body is a prompt, usable in `$` without quoting.
- **Mediator delimiters are `<` and `>`.** A mediator square is written
  `([M] A B …)` (was `([M] …)`); text renderers use the language name. The arrows
  `<-`/`->` are unchanged and coexist with the mediator delimiters.

## [0.0.1] - 2026-07-16

Initial open source release.

The language: quoted strings are the only model prompts; bare atoms are
symbols; `->` and `<-` route real answers; `([M] A B …)` runs branches and
mediates their results; `~` defines structural macros with quote/unquote and
higher-order calls; `(# module)` imports definition-only modules; `;` starts
a line comment.

What ships in this release:

- **Lisp-style source files.** Multiple top-level forms need no redundant outer
  group. Definitions share the implicit program scope, and canonical and pretty
  formatting preserve that program boundary.

- **A pure core.** The runtime writes no prompt text of its own. A model
  only ever receives quoted program prompts plus the documented `INPUT:` /
  `RESULT n:` labels that carry routed answers.
- **Deterministic mediation.** A square whose mediator is pure symbols
  (`([verified-root-cause] A B)`) judges its branches without any model
  call: each answer is reduced to its content tokens and scored by how well
  it round-trips onto the mediator's tokens. The best answer wins.
- **Concurrent squares.** Square branches are unordered and isolated, so
  `orchestrate_parallel` evaluates them in parallel, bounded by
  `RuntimeLimits::with_max_concurrency`. Results, events, and labels always
  merge in source order; a bound of 1 is byte-identical to sequential runs.
- **The embedded standard library.** Fourteen definition-only modules
  (51 macros) under the reserved `std/` namespace, compiled into the crate
  and documented inline: flow, spread, map, gate, loops, evolve, debate,
  dialectic, search, tournament, reflexion, committee, and the two phrasal
  modules canon and shape. Structural modules contain no prompt text
  (enforced by test). `(# std)` imports the whole folder, while an exact leaf
  import remains available. `std_modules()` lists the sources for host tooling.
- **A deterministic record calculus** (`eval`, `run`, `reflect`,
  `holonomy_reflected`) for scoring text against evidence without a model.
- **Typed diagnostics and live events** for every runtime problem and
  execution step, with hard budgets for expansions, module loads, model
  calls, and concurrency.
- **Zero dependencies.** The crate is std-only and builds offline; hosts
  supply the model behind the one-method `Oracle` trait.
# Working evidence backend

- Add immutable versioned evidence, dependency traversal, bounded projections,
  and exact paginated recovery as a host API. No language syntax changes and no
  inference calls; original sources remain available after projection.
