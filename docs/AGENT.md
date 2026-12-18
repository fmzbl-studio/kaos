# Pneuma

Pneuma is the shared agent runtime for Kaos chat, Abraxas and Multiverse
workers. Each host supplies its tools, instructions and limits. Claude and
Codex CLI sessions delegate execution to their respective command-line agents.

## Running a turn

Use `kaos_agent::pneuma::Event` for progress callbacks. The `kaos_agent::turn`
path remains available to existing Rust callers.

```rust
let mut conductor = Conductor::for_mind(root, &spec);
conductor.system_appendix = Some(instructions);
let session = conductor.turn(task, &spec, sampling, timeout_s, |event| {
    handle_event(event);
});
let answer = session.answer();
```

`Conductor::bind` sets working memory and token limits. `Conductor::turn`
selects the provider protocol and applies attachments and prompt caching.
`Event::line` formats progress. Each host defines its own review policy.

With the API feature, working history is sized from the selected model's
context window; `KAOS_AGENT_CONTEXT_BYTES` overrides the derived byte limit.
Metered providers get a default per-turn ceiling of 1,000,000 billed tokens
(`KAOS_AGENT_TURN_TOKENS`; `0` disables it). Billed usage is fresh input plus
output: cached input is included in displayed input totals, but discounted for
this guard. A reported ceiling asks the agent to finish, then stops it at twice
the limit if it continues. Local providers do not get a token ceiling. Token
counts depend on provider usage reports, so a provider that reports none cannot
trip the guard.

The conductor accepts host cancellation and interruption messages. It checks
them between actions and after model replies; an in-flight command is allowed
to finish under its own timeout. Hosts decide whether an interruption means
stop, pause, guidance or a queued follow-up, and own any permissions or review
steps around it.

Conversation memory and workspace observations are separate. `recall` reads
the saved conversation; by default, the memdex observation cache can reuse the
result of an unchanged read-only command or file read across turns
(`KAOS_MEMORY_FIRST=0` disables it). A host may also provide kept notes and
evidence handles. See [MEMDEX.md](MEMDEX.md).

| Surface | Doctrine | Steps | Host policy |
|---|---|---|---|
| Chat | none | sized to the prompt | second look on unevidenced answers |
| Abraxas | role, routing ladder | 8 delegating / 200 working | review, refusal to edit when delegating |
| Being | assignment, Fate | 60 + prompt | host clock, hints, eviction |
| God worker | workspace rules | default | hints |

## Narration

Every action and every harness decision is one line, on every surface. A line is
a `say` line in the stream grammar `progress::narration` reads, so a surface
needs no code of its own. In order of preference an action is said as:

1. a new paragraph the mind wrote, in its own words;
2. the action and the reason on the call: ``Reading `m.py` — t.py imports it.``;
3. the action alone, in the host's words.

Commands are described, never shown. Every native tool schema carries a `why`
argument, because most models write no prose around a tool call. Decisions
(`Narration::decision`) used to go to stderr, which no surface shows.

| Surface | Reads it from |
|---|---|
| `kaos chat` | stdout; `KAOS_CHAT_TRACE=1` adds raw prompts and replies |
| `kaos abraxas` | stderr, so stdout stays the answer |
| Window, TUI | the same lines via the fold protocol / `act.say` |
| Telegram | `progress::Status`, one status line |
| Being | `headless/<id>.narration`, kept with the turn in its session |

`headless/<id>.trace` stays the record of actions run, which decides whether a
turn may be replayed. Narration is kept apart so a line said with nothing run
cannot read as work done.

## How Abraxas routes a request

`WORKING` in `kaos-universe/src/abraxas/agent.rs`. First match wins:

1. The person said how: do exactly that. `choice::direct_instruction` selects the
   rites and lets the request past the growth guards.
2. It already knows: answer, no tools.
3. A few steps: do it.
4. Bigger, or several parts, and nothing says the real files must change: one
   `(dream ...)` per part, answered at once; reports return on their own.
5. Bigger and it must change the real files: a fitting being, else do it.
6. The words say it should last: the Multiverse.

Unsure: take the reading easiest to undo and say so. `choice` is kept for a wrong
guess that would destroy something or spend real money. After 8 steps a working
turn is asked once whether the person should still be waiting
(`Conductor::checkpoint`).

The framework guide (40 KB) rides only on a delegating or repairing turn. A
working turn reads it on demand, and a mystery the planner refuses comes back
with all of it.

## Speed

| Change | Why |
|---|---|
| A triage does not fire on work that ran actions | second looks were 48% of all chat time; 49 of 52 re-ran tool work |
| A judgment is one small call with no agent around it | 3,000 prompt tokens to reply with one character |
| Review only with evidence, a proposal unproved, or a claim of work | a full call on every plain question |
| A review has 3 steps | an open allowance became a second investigation |
| System prompt no longer spends the working budget | Abraxas's 62 KB prompt left 2 KB of 64 KB |
| Streaming with a shared connection (`stream.rs`) | see below |

Streaming separates "slow" from "dead". A healthy reply may take its whole budget
while something keeps arriving; silence for `KAOS_STREAM_IDLE_S` (180) fails the
attempt. A cut stream is a transient error, so half a tool call never runs.
`KAOS_STREAM=0` restores whole replies. OpenRouter and OpenAI-compatible only.

## Failures

| Failure | Behaviour |
|---|---|
| HTTP 401/402/403 | parked at once as "needs you", not retried three times |
| 402 naming an affordable ceiling | retried once at that ceiling |
| Review verdict misspelled (`DRAFT STAND`) | read as the verdict, never delivered |
| Bound reached with a report in hand | delivered as the answer |

## Acceptance

Run through a clean environment (`env -i`, scratch `KAOS_SESSION_DIR`,
`KAOS_PROCESSES_DIR`, `KAOS_PLEROMA`) on a real provider:

- [ ] a plain question takes one model call and delivers the answer, never a verdict;
- [ ] "create a multiverse called X" and "create a god named X" propose exactly that;
- [ ] "make me a scraper" starts a dream and answers without asking;
- [ ] two independent research parts start two dreams in one reply;
- [ ] a message during running dreams is answered in seconds;
- [ ] each dream's report reaches the conversation;
- [ ] a multi-file repair passes its tests through chat and through Abraxas;
- [ ] every action shows one line on each surface;
- [ ] `cargo test -p kaos-agent -p kaos-universe --features api --lib` is green.

## Known limits

- Abraxas still has more doctrine than chat, so the same long repair costs more.
- Claude and Codex CLI turns on chat and God workers run those CLIs' own agents,
  while Abraxas and beings on those minds run the conducted loop. Changing this
  would lose session resumption on subscriptions.
- Only OpenRouter and OpenAI-compatible hosts stream. Ollama sends nothing during
  prompt evaluation, so a silence limit would kill healthy local calls.
- Routing rests on doctrine and is not enforced by the host, except for the growth
  guards. A model can still choose badly; the checkpoint bounds the cost.
- The second look is off for evidenced turns by reasoning from the logs, not by a
  controlled comparison of answer quality.

## Risks

| Risk | Mitigation |
|---|---|
| `why` inflates tokens on every call | under 20 tools at about 25 tokens each, cached |
| A provider streams malformed chunks | unparsable chunks are skipped; `KAOS_STREAM=0` |
| `direct_instruction` misfires and makes a being | a verb must act on the part itself; casts still go through acceptance |
| Dreams multiply | one per independent part in doctrine; planes dissolve on report |
