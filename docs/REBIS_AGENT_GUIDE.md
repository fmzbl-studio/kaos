# Rebis for Kaos agents

The complete practical guide ships with the bundled Rebis dependency at
[`docs/AGENT_GUIDE.md`](../vendor/rebis-lang/docs/AGENT_GUIDE.md). This Kaos companion explains what an agent can rely on
from the host.

Rebis authoring doctrine is not injected into ordinary Kaos agent calls.
`REBIS_AGENT_SEED` in `kaos-core/src/chat.rs` is now an empty compatibility
constant kept for callers that still reference it; the `rebis-lang` runtime
supplies current-language doctrine — model-route form, every major
control/memory/meta family and the `(: level E)`/`(<-> E)`/`(>-< E)` effort
forms, call-cost rules, and how to choose arrows, mediators, gates, numeric
work, and bounded expansion — exclusively to `><`, the one form that is
generating and running Rebis rather than merely authoring it. An ordinary,
native-tool, or Rebis-node agent works from its own node prompt and the host
context envelope, not from an appended language primer, and that guidance
never overrides a node's instruction or turns a node into another
orchestrator.

Kaos adds the execution layer:

- direct mode gives each quoted prompt one scoped tool agent;
- chaos mode generates a fresh Rebis orchestration for each chat/run prompt;
- browser-enabled agents can search, fetch, crawl, and drive Kaos's isolated
  JavaScript-capable browser;
- runs retain output, checkpoints, directives, input ports, elapsed time, and
  active model/tool step clocks;
- foreground, parallel, and detached background runs share durable identities;
- canceled, paused, completed, and orphaned runs remain resumable until deleted;
- transient provider failures retry on Fibonacci backoff without a default cap;
- Bash, terminal TUI, and Visual expose the same run/process/browser operations.
- a program's `config.rebis` (run options such as `(allow-tools)`, `(auto)`,
  `(think max)` and any UPPERCASE config/env variable) is applied to every run
  of it from every host, outranking the global config and inherited
  environment — see [CONFIGURATION](CONFIGURATION.md#program-run-configuration-configrebis);
- `KAOS_REBIS_SHARED_PARALLEL=1` lets tool-using `[]` branches run concurrently
  in one working tree for programs that give each branch its own output
  directory and lock what branches share; otherwise tool-using squares run
  sequentially unless `KAOS_REBIS_GIT_WORKTREES=1`.

When a program needs particular run settings — tools, a model, concurrency,
its own variables — write them in a `config.rebis` beside it rather than in a
README or a wrapper script, so every host runs it the same way.

Authoring rules remain simple: visible prompts define cost, graph shape must
match data dependency, generated code is executable authority, and verification
must be a stage or invariant rather than a promise in prose. Use
[`REBIS.md`](REBIS.md) for commands and host behavior and
[`REBIS_CHAT_CONTEXT.md`](REBIS_CHAT_CONTEXT.md) for the exhaustive form notes.

## Retained context

`?< ... >` selects charged Fibonacci subtrees from the host-supplied archive.
Use `(origin output)` for observations and `(origin chat-user)` for prior user
requirements; archive source and speculative output are separate from evidence.
Nested selectors refine scope, siblings union nodes, and `(children)` / `(parent)`
navigate within entry boundaries. Bindings and arrows carry tree values; `$`
passes bounded excerpts to a model. Matching is lexical and retrieval costs no
model calls. The ordinary host envelope is unchanged: this capability supplies
neither extra instructions nor authority to archived text.

Run and chat harnesses share `KAOS_REBIS_MAX_CONTEXT_VISITS`. Empty selection is
a valid value; an exhausted traversal budget is a diagnostic. For a complete
pattern, use [context-investigation.rebis](../vendor/rebis-lang/examples/context-investigation.rebis).

External hosts may pipe `KAOS_CONTEXT_DATA` into `kaos rebis run`, preserving
entry roles separately from the short prompt. The parser checks UTF-8 byte
lengths and the final prompt boundary; malformed framing stops the run.
`<>` still names program source and can re-enter the program when executed.
Use `?< (origin source) >` for local structural inspection instead.

## Type-checking generated source

Use `kaos rebis check FILE` for offline type and import validation before
adopting source. It rejects unresolved modules, malformed contracts and invalid
pure terms; undeclared macros are inferred. Standalone `rebis check` only parses.

Type operators are ASCII: `_` for declarations, `(? A)` for variables,
`(.. (* Tag A) ...)` for tagged sums, and `0`/`1` for empty/unit types.
`=` binds values and their inferred types; `!` retains a result. Neither is a
type-variable keyword. Budget slots accept unsigned integers or `*`.

Closed `__` terms and equality certificates use the pure bicartesian closed
kernel. Its equations do not cover effectful model calls or predicate `%`
gates. Named model-output contracts assume meaning; runtime budgets still
limit actual work. See [CATEGORY](../vendor/rebis-lang/docs/CATEGORY.md).

The optional Rebis knowledge attachment is compiled from the bundled Markdown
sources. Sync those documents and rebuild the host to update the model-visible
reference; the knowledge setting need not be changed.
