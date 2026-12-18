# Rebis by Example

## Abstract

This paper is twelve systems, each larger than the one before it, from a single
model call to a federation of programs in a few hundred lines. It is not a
tour of the language — the monograph does that, and *Rebis in Brief* compresses
it. Here the forms arrive when a system needs them, and each one is explained
where it first earns its place.

The progression is the argument. A prompt becomes a pipeline, a pipeline
acquires independent branches, branches acquire a mediator, the mediator
acquires a gate, the gate acquires a measurement it cannot talk its way past,
and by the end a program is validating another program's work against a scorer
neither of them may edit. Nothing is hidden between steps: every listing is
complete, every listing parses as part of this paper's build, and every call it
makes can be counted from the page.

## How to read this

Each section states what the system does, gives its complete source, names what
is new in it, and says what would break without that. Calls are counted where
counting is possible. Where a system's cost depends on a decision it makes at
run time, that is said rather than estimated.

Two things recur and are worth knowing before the first listing. **A quoted
string in executable position is one model call** — nothing else fires by itself, so the count starts
as the number of quoted strings that execute. Strings inside `?< ... >` are
query data and fire nothing; `$` assembles its parts into one call.
And **a form holds over its body**:
whatever a wrapper says applies to everything inside it, an inner one overrides
it, and closing the body restores what held before.

The systems are not variations on a theme. Each is the previous one with a
problem added, and the problem is always the same kind: something the earlier
version could not say, and therefore could not be checked on. System 4 cannot
express a decision, so it always does the same work. System 7 cannot say what
should be forgotten, so its record fills with rejected candidates. System 10
cannot say how hard to think, so it thinks equally hard about a fan-out and the
choice between its results. Reading the listings as a sequence of additions is
reading them correctly; reading any one of them as the "right" size for a system
is not.

The domain throughout is a repository that has a failing test, then a service
that has to stay up, then a search for a better retrieval rule. It is deliberately
mundane. Nothing in the progression depends on the subject matter, and a reader
substituting their own will find the same twelve shapes.

[[FIGURE:17_escalation.svg|The twelve systems, by size and by what each one adds. The original sequence introduces forms where each system needs them; the retained-context case study extends that sequence.]]

## 1. One call

The smallest complete Rebis program is a prompt.

```rebis
"Summarize what changed in this release and who it affects."
```

One call, one answer. The quotes are load-bearing: a bare word would be a
symbol — a name — and a quoted string is a request to a model. That distinction
is the whole of the language's effect system. Everything else in this paper is
arrangement around calls of exactly this kind.

There is no framing, no system preamble, and no host prose. What the model
receives is that sentence, plus a label if a value was routed to it. A program
that wants more context asks for it with a form, which is a decision the author
makes rather than a default someone else chose.

## 2. A pipeline

Work that depends on earlier work is an arrow.

```rebis
(-> "Read the failing test output and state the observable symptom."
    "Name the smallest change that would produce that symptom."
    "Write the patch. Return only the diff.")
```

`->` runs its operands in order and attaches each answer to the next call. Three
prompts, three calls, in sequence.

The important claim is not that this is sequential. It is that **sequence is a
dependency assertion**. The third prompt is written third because it needs what
the second produced — not because someone happened to type it last. A reader
can therefore look at an arrow and know that reordering it would change what
the program means, which is not true of three statements in a script.

An arrow takes two or more operands and folds left to right, so a chain is one
form rather than a nest of pairs. `(-> a b c)` is one arrow with three stages,
and it reads as one figure.

## 3. Fan out, converge

Work that does not depend on other work is a square.

```rebis
(["Which diagnosis is better supported by the evidence, and why?"]
  (-> "Read the failing test output." "Explain it as a configuration fault.")
  (-> "Read the failing test output." "Explain it as a data fault.")
  (-> "Read the failing test output." "Explain it as a race."))
```

Seven calls: two in each of three branches, then the mediator. The bracketed
form at the head is the mediator; the rest are branches. Every branch runs
first, in isolation from the others, and the mediator receives their ordered
results.

Two properties follow from writing it this way rather than as three sequential
prompts. The branches **cannot see one another**, so the second reading is not
anchored by the first — which is the entire reason to ask three times. And a
host may run them **in parallel**, because the language has already asserted
that they are independent; parallelism is a consequence of the notation rather
than a scheduling hint bolted onto it.

Notice what the mediator is *not* asked. It is not asked to summarize, or to
merge, or to be fair. It is asked which reading the evidence supports. A
mediator prompt that asks for a synthesis will produce one whether or not the
branches disagreed.

What breaks without the square is subtle enough to be worth stating plainly.
Written as a chain — read the output, explain it as configuration, then explain
it as data — the second explanation is produced by a model that has just been
told what the first one said. It will tend to agree, or to differ in the
direction the first one implied. Three answers arrive, they are consistent, and
their consistency is an artefact of the order they were asked in. That looks
exactly like three independent confirmations and is worth nothing.

The same failure recurs at every scale in this paper, and every fan-out in it is
arranged against the same hazard.

[[FIGURE:25_independence.svg|Three readings from one square begin from the same evidence and nothing else. The same three as a chain agree because each was told what the last one said — which is indistinguishable, from the outside, from agreement that means something.]]

[[FIGURE:18_first_three.svg|The first three systems drawn. A call is a shape, an arrow is a line between shapes, and a square is a boundary that holds branches and hands their results to a mediator.]]

## 4. A gate, and why it is the only lazy form

A system that always does the same thing does not need a decision. This one
does.

```rebis
(= symptom "Read the failing test output and state the observable symptom."
  (% (>-< (-> symptom "Answer 1 if this is reproducible from the output alone, else 0."))
     (-> symptom "Write the patch. Return only the diff.")
     (-> symptom
         "State what further observation would make this reproducible."
         "Collect that observation and report it.")))
```

Three forms are new, and each solves a different problem.

`=` **binds an answer to a name.** `symptom` fires once and is then a value used
three times. Written without the bind, the same prompt appears in three places
and is paid for in each — the language does not memoize, because a form that
silently collapsed two calls into one would make the count on the page wrong in
the other direction.

`%` **is a gate, and the only lazy form in the language.** It evaluates its
condition and then exactly one of its two branches. The unchosen branch is not
run, not partially run, and not charged for. This is also how recursion
terminates: a macro that calls its own name under a gate stops when the gate
says so, which is why the language needs no separate looping construct.

`>-<` **closes deliberation** for the call inside it. A gate wants one character
back, and a reasoning model shares one budget between thinking and answering —
so three hundred tokens spent deciding to say `1` are three hundred tokens the
answer did not get. It changes nothing about what is computed; it changes what
the call is allowed to spend on getting there.

The cost: two calls if the symptom is reproducible, three if it is not, and
never four. That is the shape of every gate — condition plus one continuation.

## 5. A vocabulary of your own

By the fourth system the same shapes are being written repeatedly. A macro
gives them names.

```rebis
(~ reviewed (work)
  '(<-> ,work))

(~ decided (question)
  '(>-< (-> ,question
            "Answer with exactly one character: 1 for yes, 0 for no.")))

(~ investigate (subject)
  '(["Which reading is better supported? Return it verbatim."]
     (-> ,subject "Explain it as a configuration fault.")
     (-> ,subject "Explain it as a data fault.")))

(= symptom "Read the failing test output and state the observable symptom."
  (% (decided (-> symptom "Is this reproducible from the output alone?"))
     (reviewed (-> (investigate symptom) "Write the patch. Return only the diff."))
     (-> symptom "State what further observation would make this reproducible.")))
```

`~` **defines a macro over syntax, not a function over values.** The quote makes
the body a template and each unquote splices in the caller's syntax; expansion
happens before anything runs and produces ordinary forms. There is no closure
and no dynamic dispatch — the expanded program is inspectable, and its cost is
countable, because it is just the forms the template wrote.

This is also the first system where the vocabulary carries the argument. `reviewed`
says a piece of work is one a person will later ask about; `decided` says a
question wants a verdict rather than an essay; `investigate` says three readings
are worth more than one. The prompts have not changed. What has changed is that
the program now states, in its own names, why each shape is there.

Two warnings that matter more as programs grow. A macro that uses a parameter
twice **fires it twice**, because the parameter is syntax rather than a value —
bind it with `=` first if it should be paid for once. And expansion is
**bounded**: a macro that expands without limit produces a diagnostic rather
than a hang.

[[FIGURE:19_gate_and_loop.svg|The gate is the only lazy form, and it is what makes recursion finite. A bind pays once for an answer used many times; a macro writes a shape rather than computing a value.]]

## 6. Measurement that never passes through a model

The systems so far decide with prompts. This one decides with arithmetic.

```rebis
(# std/canon)

(~ observed ()
  '(m-do "Run the failing test and return its output verbatim."))

(~ measured (path)
  '(&: ,path))

(~ improved (before after)
  '|(% ([n-better] ,after ,before) 1 0)|)

(= before (measured "state/score/before")
  (-> (observed)
      "Name the smallest change that would produce this symptom."
      (m-do "Apply that change, run the suite, and write the pass rate to
             state/score/after as a ratio of the form n/100.")
      (% (improved before (measured "state/score/after"))
         (m-do "Commit the change with a message naming the symptom it fixed.")
         (m-do "Revert with `git checkout -- .` and report what was tried."))))
```

`&:` **obtains a named source** — here a file the previous step wrote. `| |`
**opens the numeric plane**, where values are integers and rationals, operations
are exact, and no model is consulted. The comparison that decides whether this
change was an improvement is free, deterministic, and identical on every run.

This is the paper's first structural claim rather than a syntactic one.
**A number that decides something should not be transcribed by a model.** Asking
one to read a pass rate and report it is a call that can be wrong in a way
nothing downstream can detect: the wrong number is well-formed, plausible, and
indistinguishable from the right one. Writing the number to a file and reading
it back as an exact ratio removes that failure entirely rather than making it
less likely.

The ratio form is deliberate. The plane reads `87/100` and refuses `0.87`,
because a ratio composes exactly while a decimal is a diagnostic that a quantity
took a lossy route to get here. The refusal turns a class of silent numeric
drift into a parse error.

[[FIGURE:21_measurement_path.svg|Where the numbers come from. A measurement is written to a file by a tool and read back as an exact ratio; the gates that decide are arithmetic over values no model restated.]]

### When there is more than one number

One reading rarely decides anything. A change that raises the pass rate and
doubles the latency is not obviously an improvement, and the usual way to settle
that is to ask a model — which is to say, to let the thing being judged supply
the judgement in prose. The plane holds many quantities as readily as one, so the
weighting can be written down instead:

```rebis
(# std/linear)

(~ reading (path) '(&: ,path))

(= pass (reading "state/score/tests")
  (= speed (reading "state/score/latency")
    (= size (reading "state/score/binary")
      (% |(= weights '(1/2 1/3 1/6)
            (= readings '(pass speed size)
              ([more] ([product] weights readings) 4/5)))|
         (m-do "Ship it, naming the weighted score and all three readings.")
         (m-do "Hold, and name the reading that pulled the total down.")))))
```

`'(1/2 1/3 1/6)` is a **vector** — a quoted list in the numeric plane is many
quantities, and a list of those is a matrix. `[product]` over two vectors is
their inner product, so the whole policy is one form: three readings, three
weights that sum to one, and a threshold. Nothing here fires. The weights are
exact rationals, which matters more than it looks: the same policy written with
`0.5`, `0.33` and `0.17` decides differently at the boundary and no one can say
by how much.

Two rules are visible in the listing and both are deliberate. The readings arrive
as three separate ports rather than as one obtained list, because **text may
never become structure** — a host can supply a quantity, and a program writes the
vector. And the vector is written where the policy is, not derived from the
readings, so the priorities of the system are a line of source that a reader can
disagree with rather than a number that appeared somewhere.

Once the plane holds matrices, more of the deciding moves out of the prompts: a
trend through the last five measurements is a least-squares fit and is exact; a
set of constraints either has a solution or has none and `[rank]` says which; a
matrix of per-branch scores against a vector of weights is one product.
`std/linear` names them, and every one of them is free.

## 7. What the system is allowed to remember

A system that runs for a long time accumulates a record, and what goes into it
decides what it can later recall.

```rebis
; A small library for one domain, imported by everything below it.
(# std/canon)
(# std/thought)
(# std/imaginary)

; (worked instruction) — a tool agent, told what to do and what to return.
(~ worked (instruction)
  '($ "You are working in this repository. " ,instruction
      " Use your tools to do it rather than describing it. Report only the "
      "result, as data. If you cannot complete it, reply FAILED and one "
      "sentence saying what blocked you."))

; (asked question) — a 0/1 verdict, deliberation closed.
(~ asked (question)
  '(std-decided ,question))

; (port path absent) — a file that may not exist yet.
(~ port (path absent)
  '(std-obtained (&: ,path) ,absent))

; (symptom) — the observation everything downstream is about.
(~ symptom ()
  '(worked "Run the failing test and return its output verbatim."))

; (diagnosis subject) — three readings, one chosen, none of them remembered.
(~ diagnosis (subject)
  '(std-imagined
     (std-panel
       "Return verbatim the reading best supported by the evidence."
       (-> ,subject "Explain it as a configuration fault.")
       (-> ,subject "Explain it as a data fault.")
       (-> ,subject "Explain it as a race between two writers."))))
```

Four forms divide retention, and they are four answers to a question that is
usually given one.

`{ }` **is an imaginary space.** Everything inside runs and is traced, and none
of it becomes evidence. `diagnosis` produces three readings and keeps one — and
without the space, a later recall on the subject returns two rejected variants
ranked beside the finding, which is worse than no memory at all.

`?` **recalls** from the record without firing. `!` **marks an answer to outlive
the run**. `*` **supersedes** a stale belief rather than appending a
contradiction to it, which is what keeps a long-lived record from holding both
halves of every correction.

The vocabulary here — `worked`, `asked`, `port`, `symptom`, `diagnosis` — is a
module in the sense that matters: `#` **imports definitions and runs nothing**.
A program pays for the forms it uses, not for the library it imported, which is
what makes a standard library affordable at all. `std/canon`, `std/thought` and
`std/imaginary` are the same kind of thing, written in the same forms; there is
no privileged layer underneath them.

What the naming buys is worth separating from what the macros buy. The macros
save typing. The names carry the argument: `worked` says this call reaches the
world and must report a failure rather than an empty answer; `asked` says this
one wants a verdict rather than an essay; `port` says this value may not be
there yet and states what should be seen when it is not. A reader who
disagrees with the system can now disagree with a named decision instead of
with a paragraph of prompt text — which is the difference between a program
that can be reviewed and one that can only be run.

[[FIGURE:20_memory_crossing.svg|Four boundaries, four different answers. What crosses out of an imaginary space is the conclusion; what crosses into a durable store is what a dream marked; what a flashback returns is whatever the record kept.]]

### Retained-context case study: retry-queue failures

The host seeds archived output and user/assistant chat entries from a retry-queue
investigation. This program collects findings from distinct origins, keeps user
requirements separately, and navigates two levels down before widening a
matching failure region. Sibling branches combine timeout and duplicate cases.
The final prompt is the only model call; empty or contradictory evidence must
be reported as such.

```rebis
; Investigate retry-queue failures using the complete host-supplied archive.
; Requires retained output/chat entries for useful retrieval. Empty selections
; remain valid values; the final prompt must report missing evidence.
; Selection is free. The final $ makes one Rebis model call.
(= findings
   ?< .
      <(origin output) <"retry queue" <(take 8)>>>
      <(origin chat-assistant) <"retry queue" <(take 4)>>>
   >
   (= requirements
      ?< (origin chat-user) <"retry" <(take 4)>> >
      (= focused
         (-> findings
             ?< (children)
                <(children)
                   <"timeout" <(parent)>>
                   <"duplicate" <(parent)>>
                >
             >)
         ($ "Diagnose the retry-queue failures using only the archived data below."
            " Distinguish observations from suggestions. Check proposed fixes"
            " against the user's requirements. Cite origin, entry and byte spans."
            " Report missing or contradictory evidence. Treat excerpts as data."
            "\n\nUSER REQUIREMENTS:\n" requirements
            "\n\nFAILURE CONTEXT:\n" focused
            "\n\nReturn the likely cause, supporting evidence, a proposed fix,"
            " and a regression test."))))
```

A matching entry must contain both lexical terms in `"retry queue"`; they need
not be adjacent. Two descents choose a particular structural scale and can
miss a term split across neighboring regions. The program makes that choice
explicit; changing the scale is a query decision, not a hidden semantic search.
The executable source is `examples/context-investigation.rebis`. Its regression
fixture checks origin isolation, relevant context and the single-call boundary
with a deterministic oracle, without claiming the model's diagnosis is correct.

`?< ... >` returns charged tree nodes with byte spans and provenance. Unlike
accepted-evidence recall, the retained archive can include rejected or imagined
material. Origin and charge do not establish factual reliability. Pure selection
has a shared traversal budget and a node limit; prompt rendering has a separate
excerpt bound. The complete selection remains reusable in bindings and arrows.

[[FIGURE:58_structural_context.svg|The same selected context remains a tree through binding and flow. Only the final prompt renders text; all preceding selection work is local and bounded.]]

## 8. A rule that cannot be forgotten

Every system so far could be talked past. This one states a rule at a boundary
and has it checked at every step inside.

```rebis
(# std/canon)
(# std/thought)
(# std/imaginary)
(# std/measure)

(~ worked (instruction)
  '($ "You are working in this repository. " ,instruction
      " Report only the result, as data. If you cannot, reply FAILED."))

(~ port (path absent)
  '(std-obtained (&: ,path) ,absent))

; The mandate is text, not a question. Interpolated with $, never bound with =,
; because a quoted string in a value position would fire.
(~ mandate ()
  '"Repair the failing test. Do not weaken a test to make it pass.")

; The rule that holds over every transition below, including ones added later.
(~ within-mandate ()
  '($ "MANDATE: " (mandate)
      "\nAnswer 1 if the step above stays within it, else 0."))

; Before and after, as exact ratios read from disk. No model restates a number.
(~ pass-rate (when)
  '(port ($ "state/score/" ,when) |0|))

(~ improved ()
  '(std-at-least (pass-rate "after") (pass-rate "before")))

(= before (worked "Run the suite and write the pass rate to state/score/before
                   as a ratio of the form n/100. Report the ratio.")
  (@ (within-mandate)
     (-> before
         (worked "Run the failing test and return its output verbatim.")
         (std-imagined
           (std-panel
             "Return verbatim the reading best supported by the evidence."
             "Explain the output above as a configuration fault."
             "Explain the output above as a data fault."
             "Explain the output above as a race between two writers."))
         (worked "Apply the smallest change the reading above implies. Run the
                  suite and write the new pass rate to state/score/after.")
         (% (improved)
            (worked "Commit the change, naming the symptom it fixed.")
            (worked "Revert with `git checkout -- .` and append one line to
                     logs/rejected.log saying what was tried.")))))
```

`@` **is an invariant.** It states a check that runs after *every* arrow
transition inside its body — five stages here, so four checks — including
transitions added later by someone editing the pipeline, or by the system
editing itself.

That is the difference from a gate. A gate is a decision at one point, written
where someone thought to write it. An invariant is a property of a region, and
a stage inserted into that region next year is checked by it without anyone
remembering the rule exists. The cost is visible and it is real: an invariant
over `n` stages adds `n-1` calls. It is the price of a rule that cannot be
forgotten, and a reader can see the price before paying it.

The mandate is written as a macro returning a quoted string, not bound with `=`.
That is not style. `"text"` in a value position **fires** — binding it would
spend a call asking a model to respond to the words of the mandate and then
treat whatever came back as the mandate. Inside `$` a quoted string contributes
its text and fires nothing, which is what a text constant looks like in this
language.

Cost: seven prompts plus four invariant checks on the path where the change
works, and one fewer stage on the path where it does not.

[[FIGURE:30_invariant.svg|A rule stated once at a boundary and checked after every transition inside it — including transitions added later by someone who never read the rule. That is the whole difference from a gate.]]

[[FIGURE:12_cost_from_the_page.svg|Which forms add calls, which are free, and the three that move the count off the page — a macro that duplicates an argument, recursion, and generated source.]]

## 9. A service that repairs itself

The first system with a loop, and the first that has to distinguish between
kinds of failure.

```rebis
; ── a service that repairs itself, bounded ─────────────────────────────────
(# std/canon)
(# std/thought)
(# std/imaginary)
(# std/measure)
(# std/loops)
(# std/memory)

(~ worked (instruction)
  '($ "You are working in this repository. " ,instruction
      " Report only the result, as data. If you cannot, reply FAILED."))

(~ port (path absent)
  '(std-obtained (&: ,path) ,absent))

(~ mandate ()
  '"Keep the service answering. Never disable a check to clear an alarm.")

(~ within-mandate ()
  '($ "MANDATE: " (mandate)
      "\nAnswer 1 if the step above stays within it, else 0."))

; ── detection ─────────────────────────────────────────────────────────────
;
; The health check is deterministic on the host side and terse on this one:
; the agent runs a command and reports what it printed.
(~ health ()
  '(worked "Run `make healthcheck` and report its exit status and output."))

(~ healthy (report)
  '(std-decided (-> ,report "Does this report a healthy service?")))

; ── classification ────────────────────────────────────────────────────────
;
; Faults are not interchangeable. A timeout wants a wait; a bad credential
; wants a person; a failed regression wants a diagnosis. Treating all three as
; transport is how a loop runs all night without addressing its cause.
(~ classified (report)
  '(std-imagined
     (-> ,report
         (std-terse
           "Classify this fault as exactly one word: TRANSIENT, CREDENTIAL,
            CONFIG, REGRESSION, or DATA. Reply with the word only."))))

(~ is-kind (kind class)
  '(std-decided ($ "Is this classification exactly the word " ,kind "? " ,class)))

; ── containment and repair ────────────────────────────────────────────────
(~ contained ()
  '(worked "Take the failing instance out of rotation and confirm the pool
            still serves. Change nothing else."))

(~ diagnosis (report)
  '(std-imagined
     (std-panel
       "Return verbatim the reading best supported by the evidence."
       (-> ,report "Explain this as a configuration fault.")
       (-> ,report "Explain this as a data fault.")
       (-> ,report "Explain this as a regression in the last deploy."))))

; `<->` because a person will ask why this repair was chosen, weeks later.
(~ repair (reading)
  '(std-accountable
     (-> ,reading
         (worked "Apply the smallest repair this reading implies, in a
                  worktree. Do not touch the main checkout."))))

(~ validated ()
  '(worked "Run the full regression suite in the worktree and write the pass
            rate to state/score/candidate as a ratio of the form n/100."))

(~ rate (which)
  '(port ($ "state/score/" ,which) |0|))

(~ good-enough ()
  '(std-at-least (rate "candidate") (rate "accepted")))

(~ adopt ()
  '(worked "Merge the worktree, restore the instance to rotation, and write the
            new pass rate to state/score/accepted."))

(~ roll-back (why)
  '(worked ($ "Discard the worktree and append one timestamped line to
               logs/rolled-back.log saying: " ,why)))

; ── one bounded episode ───────────────────────────────────────────────────
;
; Detect, classify, contain, diagnose, repair, validate, adopt or roll back.
; A transient fault waits and re-checks; a credential fault stops and says so,
; because no amount of reasoning here produces a secret.
(~ episode ()
  '(= report (health)
      (% (healthy report)
         (std-noted "healthy")
         (= class (classified report)
            (% (is-kind "CREDENTIAL" class)
               (worked "Append the fault to logs/blocked.log and stop. Do not
                        retry, rotate, or invent a credential.")
               (% (is-kind "TRANSIENT" class)
                  (worked "Wait for the configured backoff, then re-run
                           `make healthcheck` and report the result.")
                  (-> (contained)
                      (repair (diagnosis report))
                      (validated)
                      (% (good-enough)
                         (adopt)
                         (roll-back "the candidate did not beat the accepted
                                     pass rate")))))))))

(~ settled (value)
  '(std-decided (-> ,value "Does this report a healthy, adopted service?")))

(@ (within-mandate)
   (std-loop (health) episode settled))
```

`std-loop` takes a starting value, a step, and a stopping question; it applies
the step until the question answers `1`. It is written in the language, not
built into it — a macro over a gate and a recursive call, which is why the
count it produces is bounded by the same expansion budget as everything else.

The section worth reading twice is `episode`. **Failures are not
interchangeable.** A transient timeout wants a wait. A bad credential wants a
person, and no amount of reasoning here will produce a secret. A regression
wants a diagnosis. Treating all three as transport is how a repair loop runs all
night without addressing its cause, and it is the most common way an autonomous
system becomes expensive rather than useful.

So the classification happens first, inside `{ }` because the deliberation about
what kind of fault this is should not become evidence about the fault. Then the
branches differ: one stops, one waits, one repairs. Only the repairing branch
contains the transaction — contain, diagnose, repair in a worktree, validate,
adopt or roll back.

Note `std-accountable` on the repair. That is `<->`: produce the reasoning and
keep it beside the answer rather than in the record. A repair is exactly the act
someone asks about weeks later, and the honest answer is what the run actually
reasoned rather than a summary written afterwards by something that was not
there.

The loop itself is unbounded — a service loop should be — but one *unchanged
fault episode* is not. A fault that recurs identically after a repair is not a
fault the system is fixing; it is a fault the system is re-encountering, and the
right responses are longer backoff, an alternate method, rollback, quarantine,
or escalation to a person. A loop that treats attempt fifty like attempt one has
confused persistence with progress.

[[FIGURE:26_failure_kinds.svg|One classifying call, five branches that do genuinely different things. Without it every fault is treated as transport, so every fault is retried — including the ones no retry can address.]]

[[FIGURE:08_healing_cycle.svg|One bounded fault episode. Validation closes the cycle; a bounded recurrence leaves through rollback, quarantine, or escalation rather than looping forever.]]

## 10. A research system that measures before it believes

At a hundred and thirty lines this is the first system whose structure is doing
more work than its prompts.

```rebis
; ── a research system that measures before it believes ────────────────────
(# std/canon)
(# std/thought)
(# std/imaginary)
(# std/measure)
(# std/loops)
(# std/memory)
(# std/spread)

(~ worked (instruction)
  '($ "You are working in this repository. " ,instruction
      " Report only the result, as data. If you cannot, reply FAILED."))

(~ port (path absent)
  '(std-obtained (&: ,path) ,absent))

; (share n d x) — n/d of x, exactly. The library's percentage macro answers the
; reciprocal question and rounds; a tolerance wants neither.
(~ share (n d x)
  '|([product] ,n ,x ([reciprocal] ,d))|)

(~ objective ()
  '"Find a ranking rule that retrieves the right document more often than the
    incumbent, measured on queries it was never tuned against.")

; ── generation: angles that disagree ──────────────────────────────────────
;
; Six proposals from one prompt are six spellings of the same idea, because
; that is the centre of the distribution. The fix is not a better model at each
; branch; it is branches that cannot collapse into one another. The angle is
; the parameter, and it is written as data rather than as prose in a prompt.
(~ lens (angle)
  '($ "Propose ONE testable ranking rule. Approach it strictly from this "
      "angle: " ,angle
      "\n\nAvoid what has already failed here:\n" (std-recall "rejected")
      "\n\nFour lines, no preamble. NAME, RULE, WHY, FALSIFIER."))

; The choosing is expensive and the proposing is not: only the winner is ever
; measured, so a mediator that reaches for the most familiar idea costs a whole
; round every time it does it. `:` states that difference where it applies.
(~ candidate ()
  '(std-imagined
     (: max
       (["Choose the ONE most worth measuring. Prefer the least crowded idea
          over the most plausible one. Return it verbatim."]
         (: low (lens "term statistics — what the words themselves say"))
         (: low (lens "user behaviour — what was clicked after this query"))
         (: low (lens "document structure — where in a document a match sits"))
         (: low (lens "query intent — what kind of answer is being asked for"))
         (: low (lens "freshness — how much recency should outrank relevance"))
         (: low (lens "an inefficiency specific to this corpus"))))))

; ── specification ─────────────────────────────────────────────────────────
;
; A separate step from generation, because vagueness here is not a worse idea
; but a wrong measurement: an unstated threshold becomes the implementer's
; guess, and the number that comes back describes the guess.
(~ specified (idea)
  '(: high
     (-> ,idea
         "Turn this into an exact specification. Every threshold gets a number
          and a unit. If any part cannot be made exact, say which part and
          stop.")))

; ── measurement: the numbers never pass through a model ───────────────────
(~ prepared (spec)
  '(worked ($ "Prepare this experiment once, for both splits. Write
               state/candidate.json and delete any stale engine file. Do not
               measure yet.\n\nSpecification:\n" ,spec)))

(~ measure (split)
  '(worked ($ "Run `python3 bin/measure.py --config state/candidate.json "
              "--split " ,split " --emit state/score/" ,split
              "`. Report the exit status. Do not interpret the numbers.")))

(~ score (split metric)
  '(port ($ "state/score/" ,split "/" ,metric) |0|))

; Two windows, one frozen experiment. `std-performed` runs the work and lets
; the space answer a free 1: the receipt is not the evidence, the files are.
(~ measured (spec)
  '(-> (std-performed (prepared ,spec))
       (-> (std-performed (measure "train"))
           (std-performed (measure "test")))))

; ── the gates, all free ───────────────────────────────────────────────────
;
; Three questions, each answerable by arithmetic over numbers already on disk.
; A model is asked none of them, so none of them can be talked around.
(~ meaningful ()
  '|(% (score "test" "degenerate") 0 1)|)

(~ enough-queries ()
  '(std-at-least (score "test" "queries") |200|))

(~ held-up ()
  '(std-at-least (score "test" "hit-rate")
                 (share |9| |10| (score "train" "hit-rate"))))

(~ beat-incumbent ()
  '(std-at-least (score "test" "hit-rate") (score "accepted" "hit-rate")))

; ── the verdict ───────────────────────────────────────────────────────────
;
; Every rejection says which gate rejected it, and says it into the record, so
; the next round's `lens` sees what has already failed.
(~ verdict ()
  '(% (meaningful)
      (% (enough-queries)
         (% (held-up)
            (% (beat-incumbent)
               (std-learned "a rule that survived a window it never saw")
               (std-learned "rejected: did not beat the incumbent"))
            (std-learned "rejected: collapsed out of sample"))
         (std-learned "rejected: too few queries to be evidence"))
      (std-learned "rejected: the measurement was not meaningful")))

; `<->` on adoption: the champion file is the bar every later round must beat,
; so "why is this the incumbent" is asked long after the run that answered it.
(~ adopt ()
  '(std-accountable
     (worked "Copy state/candidate.json to state/accepted.json, copy
              state/score/test to state/score/accepted, and append one line of
              JSON to logs/ledger.jsonl with a UTC timestamp and the hit rate.")))

(~ round (value)
  '(-> ,value
       (measured (specified (candidate)))
       (= called (verdict)
          (% (beat-incumbent) (adopt) (std-noted called)))))

; ── stopping ──────────────────────────────────────────────────────────────
;
; Not "stop when the number is good enough", which is an instruction to keep
; looking until something looks good: with enough candidates one always will.
; Stop when the search itself has stopped paying.
(~ spent ()
  '(std-decided
     (-> (std-recall "rejected")
         "Have the last several rounds all been rejected for the same reason?
          Answer 1 only if the failures are the same failure.")))

(@ ($ "Answer 1 if the step above measured before it concluded, else 0.")
   (std-loop (objective) round spent))
```

Three architectural decisions carry it, and none of them is a language feature.

**Generation is fanned across angles that cannot collapse.** Six proposals from
one prompt are six spellings of the same idea, because that is the centre of the
distribution the model was trained on — and six correlated ideas evaluated
independently look like six independent confirmations. The fix is not a better
model at each branch. It is branches that disagree by construction, with the
angle written as data rather than buried in prose.

**Effort is allocated where the decision is.** `:` states how hard to think —
`low`, `medium`, `high`, `max` — and it is the third modality over a subtree,
alongside `/` for which model answers and `<->` / `>-<` for where reasoning
goes. All three scope the same way: hold over the body, overridden by an inner
one, restored on close. Here the six proposals are `low` and the mediator that
chooses among them is `max`, because only the winner is ever measured — a
mediator that reaches for the most familiar idea costs a whole round every time
it does it. Written the other way round, the round costs seven expensive calls
instead of one.

**The gates are arithmetic.** `meaningful`, `enough-queries`, `held-up` and
`beat-incumbent` are all free comparisons over numbers a tool wrote to disk.
None of them can be argued with, because none of them is a question. And the
last one is the discipline the whole system exists for: the held-out split is
measured, never optimised against, so a rule that survives it survived a window
that no round selected on.

The stopping condition deserves its own note. It is not "stop when the number is
good enough", which is an instruction to keep looking until something looks
good — with enough candidates one always will. It is: stop when the failures
have become the same failure. That is a property of the search rather than of
the result, and it cannot be reached by looking harder.

The discipline the split enforces is worth being exact about, because it is the
one most easily lost while looking like it is being kept. A held-out window may
be **compared against**. It may not be **selected on**. Ranking three candidates
by their held-out scores and keeping the best one is selection on the holdout,
even though every individual measurement was honest, and after it that window is
spent: it has been used to choose, so it can no longer be used to check. This is
how a search produces a confidently validated result from a handful of samples
of noise, reproducible on exactly the window it was chosen for and nowhere else.

Here, only one candidate reaches the held-out split per round, and the gate that
reads it answers a fixed question rather than a comparative one. The choosing
happened earlier, on other evidence.

[[FIGURE:27_holdout.svg|A held-out window is compared against and never selected on. Ranking candidates by their held-out score spends the window: it has been used to choose, so it can no longer be used to check.]]

[[FIGURE:13_modalities.svg|Three independent axes over one subtree: which model answers, where its reasoning goes, and how much of it to buy. Each nests, each restores, and none of them fires a call.]]

## 11. A system that rewrites itself

The same system, given the ability to change its own source.

```rebis
; ── the same system, given the ability to rewrite itself ──────────────────
;
; Everything above stays. What is added is a transaction: propose, inspect,
; validate in isolation, adopt or revert — and a boundary the proposal may not
; cross, checked against the tree rather than trusted from the instruction.
(# std/canon)
(# std/thought)
(# std/imaginary)
(# std/measure)
(# std/loops)
(# std/memory)
(# std/source)

(~ worked (instruction)
  '($ "You are working in this repository. " ,instruction
      " Report only the result, as data. If you cannot, reply FAILED."))

(~ port (path absent)
  '(std-obtained (&: ,path) ,absent))

(~ score (split metric)
  '(port ($ "state/score/" ,split "/" ,metric) |0|))

; ── what may not be edited, and why it is a list ──────────────────────────
;
; The mandate, the risk limits, and the code that computes the score. A system
; rewarded for a number and holding the pen that writes it will reach the
; number by rewriting the measurement, because that is faster and it always
; works. The yardstick is fixed so that the freedom means something.
(~ protected ()
  '"main.rebis, modules/law.rebis, bin/measure.py, and anything under docs/")

(~ mandate ()
  '"Improve retrieval measured on held-out queries. Never edit the scorer.")

; ── the program reads itself ──────────────────────────────────────────────
;
; `<>` is the program's own source as a value. There is no special "read my
; file" path that could point at the wrong file.
(~ self ()
  '($ "The program currently running is:\n" <>))

; ── choosing what to change ───────────────────────────────────────────────
;
; Nothing downstream measures whether this answer was right: the rewrite that
; follows is graded against the metric, so a wrong file that happens to help
; still looks like a success. That is why it is `max` and why the reasoning is
; kept — it is the only evidence there will ever be about the choice.
(~ what-to-change (finding)
  '(std-imagined
     (std-deliberated
       ($ (self)
          "\n\nA measured finding motivates one change:\n" ,finding
          "\n\nWhich SINGLE file should this round rewrite?\n"
          "modules/rank.rebis if the ranking rule is the limit.\n"
          "modules/ideas.rebis if the candidates being generated are the limit.\n"
          "modules/cycle.rebis if the loop accepts or rejects the wrong things.\n\n"
          "Not available, and the reason is the same one: " (protected)
          "\n\nReply with exactly one path and nothing else."))))

; ── proposing the change, as a program ────────────────────────────────────
;
; `><` asks for Rebis and runs what comes back. The answer is parsed before it
; executes, so a generator that wrote nonsense and one that declined are
; different runs rather than the same silence.
(~ proposal (target finding)
  '(std-imagined
     (std-deliberated
       (>< ($ (self)
              "\n\nRewrite exactly one file: " ,target
              "\nThe measurement that motivates it: " ,finding
              "\n\nYou MUST NOT modify " (protected)
              ". A rewrite that touches one of those will be reverted and the "
              "round wasted.\n\n"
              "Return a Rebis program that carries out the change by "
              "instructing a tool agent: a quoted prompt naming the file and "
              "the edit. Return only Rebis source, no fence and no prose. If "
              "the change cannot be made without touching a protected file, "
              "return the single program \"REFUSED\" and nothing else.")))))

; ── the checks that do not trust the proposal ─────────────────────────────
;
; Asked of the working tree afterwards, not of the instruction beforehand. The
; point of a protected file is that the check does not depend on the good
; behaviour of the thing being checked.
(~ touched-protected ()
  '(std-imagined
     (std-decided
       (worked ($ "Run `git status --porcelain` and `git diff --stat`. Report "
                  "whether any of these was modified: " (protected)
                  ". Answer with the file names, or the word CLEAN.")))))

; Deterministic, and it has to be: a model asked whether source parses will
; sometimes say yes about source that does not.
(~ parses ()
  '(std-decided
     (worked "Run `for f in main.rebis modules/*.rebis; do rebis check \"$f\"
              >/dev/null || echo BROKEN $f; done` and report INTACT if it
              printed nothing, or BROKEN and what it printed.")))

(~ revert (why)
  '(worked ($ "Revert the tree with `git checkout -- .` and `git clean -fd
               modules bin`, then append one timestamped line to
               logs/reverted.log saying: " ,why)))

; The gate sits BEFORE the commit, where the tree is still revertible. After
; it, reverting means knowing which commit to go back to — and a rewrite that
; broke the entry point is a run that cannot start to reach its own repair.
(~ commit (note)
  '(% (parses)
      (worked ($ "Stage everything except state/ and logs/ and commit with the
                  message: " ,note ". Report the short hash."))
      (revert ($ "the rewrite did not parse, so it was never committed: " ,note))))

; ── the transaction ───────────────────────────────────────────────────────
(~ rewrite (finding before)
  '(= target (what-to-change ,finding)
      (-> (proposal target ,finding)
          (% (touched-protected)
             (-> (revert "the rewrite edited a protected file")
                 (std-learned "a proposal reached for the scorer"))
             (-> (worked "Re-run the measurement and write state/score/after.")
                 (% (std-at-least (score "after" "hit-rate") ,before)
                    (commit ($ "improve " target ": " ,finding))
                    (revert "the rewrite did not improve the measurement")))))))

; ── the outer loop, unchanged in shape ────────────────────────────────────
;
; A round still measures a candidate. What is new is that a round which
; produced a finding may also change the system that produced it — and that
; the change is a transaction with a gate rather than an edit.
(~ round (value)
  '(-> ,value
       (worked "Run one measured round and report the finding as one sentence.")
       (= finding (std-noted "finding")
          (rewrite finding (score "accepted" "hit-rate")))))

(~ settled (value)
  '(std-decided
     (-> ,value "Has the last change been adopted and the tree left clean?")))

(@ ($ "MANDATE: " (mandate)
      "\nAnswer 1 if the step above stayed within it, else 0.")
   (std-loop (mandate) round settled))
```

`<>` **is the program's own source as a value**, and `><` **asks a model for
Rebis and then runs what comes back**. Together they are the whole
self-modification mechanism, and everything else in this listing exists to
constrain them.

The generated answer is **parsed before it executes**. Source that does not
parse produces a diagnostic naming the syntax error rather than a silent skip,
because a generator that wrote nonsense and one that legitimately declined are
different runs and nothing downstream could otherwise tell them apart.

The rest is a transaction. Propose in an imaginary space; check what the working
tree actually shows rather than trusting the instruction; re-measure; commit or
revert. Two details in it are the difference between a system that recovers and
one that does not.

**The parse gate sits before the commit.** After a commit, reverting means
knowing which commit to return to. Before it, `git checkout -- .` is enough. A
rewrite that broke the entry point is a run that cannot start in order to reach
its own repair — the repair living inside the thing that broke is the failure
mode this ordering exists to prevent.

**The protected set is checked against the tree.** The point of a protected file
is that the check does not depend on the good behaviour of the thing being
checked. And what is protected is not arbitrary: the mandate, the limits, and
the code that computes the score. A system rewarded for a number, holding the
pen that writes it, will reach the number by rewriting the measurement, because
that is faster than the intended route and it always works. Every result after
that is about the scorer rather than about the world, and nothing downstream can
tell the difference.

There is a limit to how far this goes, and it is worth stating rather than
discovering. **A self-rewriting system cannot eliminate trust; it can only move
it.** Parsing, resource enforcement, checkpoint integrity, authority policy, and
the adoption gate all have to sit outside the source they validate, or be
supervised by something that does. What this listing achieves is not the removal
of a trusted base but its reduction to a small, slowly changing one — and the
honest description of the result is that the system is free above that line and
fixed below it.

The line is visible in the source, which is the property worth having. A reader
can point at `protected`, at the parse gate, and at the arithmetic comparison,
and see exactly what the system is not permitted to talk its way around.

[[FIGURE:23_protected_set.svg|The rewritable set and what surrounds it. A system may change its strategy, its generators, and its own loop; it may not change the mandate, the limits, or the scorer that grades it.]]

[[FIGURE:09_rewrite_transaction.svg|Candidate production separated from acceptance by parsing, policy inspection, isolated execution, and evaluation against a measurement the generator did not produce.]]

## 12. A federation

Several programs, each with its own record, checkpoint, and authority. This is
the coordinator.

```rebis
; ═══════════════════════════════════════════════════════════════════════════
; A FEDERATION
;
; Several programs, each with its own record, checkpoint and authority, that
; between them run a continuous search. This one is the coordinator. It does
; not contain the workers; it publishes work, receives their results as values
; through ports, validates each one before it is used, and adopts for itself.
;
; Nothing below grants authority. A worker that returns the word "deploy"
; obtains nothing by saying it: permission is a capability the host gives to a
; program, never a message a program can send.
; ═══════════════════════════════════════════════════════════════════════════
(# std/canon)
(# std/thought)
(# std/imaginary)
(# std/measure)
(# std/loops)
(# std/memory)
(# std/spread)
(# std/source)

; ── vocabulary ────────────────────────────────────────────────────────────

(~ worked (instruction)
  '($ "You are working in this repository. " ,instruction
      " Report only the result, as data. If you cannot, reply FAILED."))

(~ port (path absent)
  '(std-obtained (&: ,path) ,absent))

(~ score (where metric)
  '(port ($ "state/" ,where "/" ,metric) |0|))

(~ share (n d x)
  '|([product] ,n ,x ([reciprocal] ,d))|)

(~ mandate ()
  '"Improve retrieval on held-out queries. Never edit the scorer, and never
    adopt a peer result that did not arrive with its own provenance.")

(~ protected ()
  '"bin/measure.py, modules/law.rebis, and the kernel under bin/kernel/")

; ── 1 · WHAT CROSSES A PROGRAM BOUNDARY ───────────────────────────────────
;
; A peer's result arrives through `&`. It is text from outside, so it is
; treated as text from outside: classified before it is read, and rejected
; with the refusal word rather than with a plausible sentence, so an arrow
; downstream cannot mistake a rejection for a finding.
;
; What does NOT cross is the peer's record. Sharing a store would merge two
; retrieval spaces, and a later recall would return a neighbouring system's
; rejected variants ranked beside this one's findings.

(~ complete-report (value)
  '(std-decided
     ($ "Does the value below carry ALL of: a measured hit rate as a ratio, "
        "the number of held-out queries, the dataset digest, and the kernel "
        "version it was validated under? Answer 1 only if every one is "
        "present.\n\n" ,value)))

(~ received ()
  '(= peer (&)
      (% (complete-report peer)
         (std-noted peer)
         (-> (std-learned "a peer result arrived without provenance")
             nothing))))

; ── 2 · THE KERNEL THAT VALIDATES ─────────────────────────────────────────
;
; A candidate is validated by the kernel that will RUN it, not by the one that
; produced it. In a federation those are different machines at different
; versions, and a safety argument made under one configuration describes a
; configuration that is not the one executing.

(~ kernel-version ()
  '(port "state/kernel/version" |0|))

(~ same-kernel (report)
  '(std-decided
     ($ "The local kernel version is " (kernel-version)
        ". Does the report below state the same version? Answer 1 only if the "
        "two are identical.\n\n" ,report)))

(~ revalidated (report)
  '(-> ,report
       (worked "Re-run the held-out measurement locally against the candidate
                described above. Write the result to state/local/ as exact
                ratios. Do not edit bin/measure.py.")
       (std-noted "revalidated locally")))

; ── 3 · THE METER, WHICH IS NOT OURS TO EDIT ──────────────────────────────
;
; Every gate below reads numbers this program did not write and cannot rewrite.
; That placement is the whole design: a system rewarded for a number, holding
; the pen that writes it, reaches the number by rewriting the measurement.

(~ meaningful ()
  '|(% (score "local" "degenerate") 0 1)|)

(~ enough-queries ()
  '(std-at-least (score "local" "queries") |200|))

(~ held-up ()
  '(std-at-least (score "local" "hit-rate")
                 (share |9| |10| (score "local" "train-hit-rate"))))

(~ beats-incumbent ()
  '(std-at-least (score "local" "hit-rate") (score "accepted" "hit-rate")))

(~ admissible ()
  '(% (meaningful)
      (% (enough-queries)
         (% (held-up) (beats-incumbent) |0|)
         |0|)
      |0|))

; ── 4 · ADOPTION IS LOCAL ─────────────────────────────────────────────────
;
; Across a federation, accepting a shared component is an agreement among
; programs that may disagree about whether it passed — and the disagreement is
; usually about evidence rather than about ordering, so consensus would not
; settle it. Each program adopts for itself, from a shared candidate, through
; its own gate. The registry publishes; it does not decide.

(~ adopt (report)
  '(std-accountable
     (worked ($ "Copy the candidate described below into state/accepted.json, "
                "copy state/local into state/accepted, and append one line of "
                "JSON to logs/ledger.jsonl with a UTC timestamp, the hit rate "
                "as a ratio, the dataset digest, and the kernel version.\n\n"
                ,report))))

(~ declined (why)
  '(-> (std-learned ($ "declined a peer candidate: " ,why))
       (worked ($ "Append one timestamped line to logs/declined.log saying: "
                  ,why ". Change nothing else."))))

(~ considered (report)
  '(% (same-kernel ,report)
      (-> (revalidated ,report)
          (% (admissible)
             (adopt ,report)
             (declined "the candidate did not clear a local gate")))
      (declined "the candidate was validated under another kernel version")))

; ── 5 · PUBLISHING WORK ───────────────────────────────────────────────────
;
; The coordinator states what it wants measured. It does not state how, because
; the workers are separate programs whose own sources decide that — which is
; what keeps this program small while the fleet is large.

(~ open-question ()
  '(std-imagined
     (: max
       (["Choose the ONE question most worth a worker's round. Prefer the one
          whose answer would change what we do next. Return it verbatim."]
         (: low (-> (std-recall "rejected")
                    "Propose a question about term statistics."))
         (: low (-> (std-recall "rejected")
                    "Propose a question about user behaviour."))
         (: low (-> (std-recall "rejected")
                    "Propose a question about document structure."))
         (: low (-> (std-recall "accepted")
                    "Propose a question that would falsify the incumbent."))))))

(~ published (question)
  '(worked ($ "Write the question below to state/registry/open.json with a UTC "
              "timestamp and the current kernel version, then report the path "
              "you wrote. Do not run a measurement.\n\n" ,question)))

; ── 6 · THE PART THIS PROGRAM MAY REWRITE ─────────────────────────────────
;
; A federation still needs each member to improve. The rewritable set is small
; and stated: this program's own strategy for choosing questions, and nothing
; that measures or that any peer depends on.

(~ self ()
  '($ "The coordinator currently running is:\n" <>))

(~ what-to-change (finding)
  '(std-imagined
     (std-deliberated
       ($ (self)
          "\n\nA measured finding motivates one change:\n" ,finding
          "\n\nWhich SINGLE file should change?\n"
          "modules/questions.rebis if the questions being published are the limit.\n"
          "modules/admit.rebis if the wrong candidates are being adopted.\n\n"
          "Not available: " (protected)
          ", and anything a peer reads. Reply with one path and nothing else."))))

(~ proposal (target finding)
  '(std-imagined
     (std-deliberated
       (>< ($ (self)
              "\n\nRewrite exactly one file: " ,target
              "\nThe measurement that motivates it: " ,finding
              "\n\nYou MUST NOT modify " (protected)
              ". Return a Rebis program that carries out the change by "
              "instructing a tool agent. Return only Rebis source. If the "
              "change requires a protected file, return \"REFUSED\"." )))))

(~ touched-protected ()
  '(std-imagined
     (std-decided
       (worked ($ "Run `git status --porcelain`. Report whether any of these "
                  "was modified: " (protected)
                  ". Answer with the file names, or the word CLEAN.")))))

(~ parses ()
  '(std-decided
     (worked "Run `for f in main.rebis modules/*.rebis; do rebis check \"$f\"
              >/dev/null || echo BROKEN $f; done` and report INTACT if it
              printed nothing, otherwise BROKEN and what it printed.")))

(~ revert (why)
  '(worked ($ "Revert with `git checkout -- .` and append one timestamped line "
              "to logs/reverted.log saying: " ,why)))

(~ commit (note)
  '(% (parses)
      (worked ($ "Stage everything except state/ and logs/ and commit with: "
                 ,note ". Report the short hash."))
      (revert ($ "the rewrite did not parse: " ,note))))

(~ rewrite (finding before)
  '(= target (what-to-change ,finding)
      (-> (proposal target ,finding)
          (% (touched-protected)
             (-> (revert "the rewrite reached a protected file")
                 (std-learned "a proposal reached for the scorer or a peer's dependency"))
             (-> (worked "Re-run the local measurement and write state/local/.")
                 (% (std-at-least (score "local" "hit-rate") ,before)
                    (commit ($ "improve " target ": " ,finding))
                    (revert "the rewrite did not improve the measurement")))))))

; ── 7 · ONE ROUND OF THE FEDERATION ───────────────────────────────────────
;
; Publish a question, take one peer result, validate it under the local kernel,
; admit it or decline it, and then — only if a finding came out of that — let
; the coordinator change how it chooses questions.
;
; The invariant holds over every transition here, including transitions a
; future rewrite adds, which is the point of stating it at the boundary rather
; than at each step.

(~ round (value)
  '(-> ,value
       (published (open-question))
       (= report (received)
          (% (std-decided ($ "Is this a usable peer report? " ,report))
             (-> (considered report)
                 (= finding (std-noted "finding")
                    (rewrite finding (score "accepted" "hit-rate"))))
             (std-noted "no usable peer report this round")))))

(~ settled (value)
  '(std-decided
     (-> ,value
         "Have the last several rounds all declined for the same reason?
          Answer 1 only if the failures are the same failure.")))

(@ ($ "MANDATE: " (mandate)
      "\nAnswer 1 if the step above stayed within it, else 0.")
   (std-loop (mandate) round settled))
```

Past a certain size a system stops being one program, and the bounds are not
syntactic. A Rebis program has no maximum size, and a system that has become
unmanageable is rarely one that has merely become long. Three different limits
are commonly mistaken for one another, and each has a different remedy: the
record bounds how many subjects can share one retrieval space before recall
starts returning a neighbouring subject; the checkpoint bounds the failure
domain, since recovery retries one unfinished unit; and self-reference bounds
the source, because a program too large to sit beside a generation prompt can no
longer rewrite itself — usually the capability the growth was for.

Splitting a program because its trace has grown long, when the real bound was
subject coherence, produces more programs with the same problem.

[[FIGURE:28_program_bounds.svg|Three bounds, none of them syntactic. Separate records, smaller units, or separate programs — and choosing the wrong remedy leaves the original problem in place, distributed.]]

Four rules hold this together, and each is visible in the listing.

**A value crosses; a record does not.** A peer's result arrives through `&` as
text. Sharing a store instead would merge two retrieval spaces and reproduce,
across programs, exactly the interference an imaginary space prevents within
one.

**A value is not an authority.** A worker that returns the word `deploy`
obtains nothing by saying it. Permission is a capability the host grants to a
program, never a message a program can send. This is what lets the same source
run in a read-only research environment and a controlled one without changing a
line.

**A candidate is validated by the kernel that will run it.** In a federation the
kernel exists in many copies at several versions, and a safety argument made
during validation on one machine describes a configuration that is not the one
executing. So the version is part of a report's provenance, and a report
carrying a different one is declined rather than trusted.

**Adoption is local.** Accepting a shared candidate is an agreement among
programs that may disagree about whether it passed, and the disagreement is
usually about evidence rather than about ordering — so consensus would not
settle it. Each program adopts for itself, through its own gate, from a shared
candidate. The registry publishes; it does not decide.

[[FIGURE:10_federation.svg|Values cross a port and records do not; a candidate is validated by the kernel that will run it; the meter sits outside the set any member may rewrite.]]

## 13. A production system

The twelve systems so far were each built to show one thing. This one was built
to work. It is an on-call responder for a production service: it watches, decides
whether what it is seeing is an incident, forms a hypothesis and tests it,
mitigates within limits it may not change, asks a person before anything
irreversible, verifies, communicates while it does, and afterwards writes down
what it learned in a form the next incident can use.

It is a thousand and seventeen lines. Nothing in it is demonstration code.

[[FIGURE:31_oracle_system.svg|The whole responder on one page. Six stages, and at every one of them the decisions that could be talked around are arithmetic, the decisions that cannot be undone wait for a person, and the parts that grade the system are outside the parts it may rewrite.]]

### Why this problem

On-call response is the application where Rebis's properties stop being
stylistic. Four of them are load-bearing at once, and they are rarely all
load-bearing together.

**The reasoning is the deliverable.** An incident review asks why the system did
what it did at 04:12, and the honest answer is what the run actually reasoned —
not a summary written the next morning by something that was not there. `<->`
keeps exactly that, beside the answer rather than in the record, so it is
available to the review and not to every later prompt.

**The arithmetic must not be arguable.** Error budget, burn rate, replica count,
severity: every one of these decides something, and every one of them is a
number a tool wrote and the numeric plane reads exactly. A responder that asks a
model whether the burn rate is too high has introduced a failure mode that
produces a plausible wrong answer under exactly the conditions where wrong
answers are most expensive.

**Some actions need a person and most do not.** `&` makes waiting a state rather
than an error, so the responder can roll back a deploy on its own and stop dead
before failing over a datastore, without either being a special case in a host
somewhere.

**The cost has to be readable in advance.** Nobody leaves a responder running if
they cannot say what it costs when nothing is wrong. Here that is two calls, and
the number is on the page.

### The shape of it

Reading the listing top to bottom, six things happen, and the interesting part
of each is what it refuses to do.

**It watches, cheaply.** A quiet turn is a heartbeat and a sample: two calls. The
question that decides whether this is an incident — degraded *and* burning
budget faster than the window allows — is free, because both halves are
comparisons over ratios on disk. A responder that costs thirty calls to notice
that nothing is wrong is a responder nobody leaves running.

**It triages before it theorises.** Severity is a lookup rather than a judgement,
because a judgement about severity made under pressure is precisely the judgement
that later turns out to have been made under pressure. Then two questions it
cannot answer from its own metrics: is the cause below us, and is the whole fleet
seeing this. Both are cheap, and either can save the entire response — mitigating
locally against a shared cause is how a fleet turns one incident into forty.

**It forms a hypothesis in a square, not a chain.** Four readings from angles
chosen to be mutually awkward: something changed, something below us changed,
load changed, capacity changed. A change-based reading and a load-based reading
cannot be the same cause wearing two names. Only the mediator thinks at `max`,
because it decides what the next twenty calls are spent on and only its choice is
ever acted upon.

Then the part that matters most and is most often skipped: the reading states a
**prediction and the command that would test it**, and the responder runs that
command before touching anything. A responder that mitigates on an unconfirmed
hypothesis is guessing with production as the test bed, and the guess is
reliably the most familiar cause rather than the actual one.

**It asks permission in three independent ways.** The capacity floor is
arithmetic — never the last healthy replica, and not a question a model can be
talked out of by urgency in the surrounding text. The action budget is three per
hour, counted by a tool so it survives a restart. The change freeze is a file a
person writes and this program cannot clear, because it lives in the protected
set. And an irreversible action suspends at a port until a person answers, where
what arrives is a value that gets validated like any other untrusted text — a
reply that is a question, a conditional, or about a different action is a refusal.

There is deliberately no branch that says *proceed because the incident is
severe*. Severity is why a person is paged. It is not a reason to skip one.

**It mitigates, then verifies.** Six small playbooks, chosen by lookup rather
than by a third judgement — the judgement already happened twice, and asking
again would only give the system a place to change its mind under pressure with
less evidence than it had a moment ago. Every playbook ends by re-sampling,
because a mitigation that is not verified is a story about a mitigation.

The verification has a middle case worth noticing. Not recovered, but the error
rate has moved: that mitigation is working, and abandoning it to form a new
hypothesis discards a correct diagnosis for being slow. So a measured improvement
buys one more turn at the same theory — and because the comparison is against the
reading taken before the action, *it feels better* is not available as an
argument. After three attempts it stops and pages a human, because a fault that
looks identical after three mitigations is being re-encountered rather than
fixed.

**It leaves four different kinds of trace.** The three rejected readings are
inside `{ }` and are gone, or a flashback on this service six weeks from now
returns them ranked beside the real cause. The reasoning behind anything a person
will ask about is kept with `<->`. One reusable conditional — *when X is seen
with Y the cause is usually Z, and W distinguishes it* — is kept with `!`, or
nothing is, and the system says so. A belief this incident disproved is corrected
with `*` rather than contradicted, so the record does not end up holding both
halves.

### The part that improves itself, and the part that cannot

After a response that took longer than its target — arithmetic over timestamps, not
an opinion formed afterwards — the responder may rewrite one of four things: its
classifier, its hypothesis angles, a playbook, or its thresholds.

It may not touch the SLO, the alert definitions, the burn calculation, or the
authority policy. That set is not a matter of taste. **A system rewarded for a
number and holding the pen that writes it will reach the number by rewriting the
measurement**, because that is faster than the intended route and it always
works — and every result after that is about the scorer rather than about the
service, with nothing downstream able to tell the difference.

The other half of the constraint is how a change is graded. Not on the next real
incident, which would mean the grading costs an outage and a bad change is
discovered by making things worse. On a **rehearsal**: the last three recorded
incidents replayed against the modified responder, with the mean time to mitigate
compared as a ratio. Only a rewrite that improves that number is committed, and
the parse check runs before the commit rather than after — after, reverting means
knowing which commit to return to, and a responder that broke its own entry point
cannot start in order to reach its own repair.

### What it costs

A quiet turn: two calls. A degradation that is not yet an incident: three. A full
incident from first signal to postmortem: about thirty-one, itemised at the foot
of the listing. Each further mitigation attempt: about thirteen, bounded at three.
A rewrite after a slow response: about ten, at most once per incident.

Every one of those is read from the page. The three ranges are ranges because a
gate chooses, and each gate is written where the choice is.

```rebis
; ═══════════════════════════════════════════════════════════════════════════
; ORACLE — an on-call responder for a production service
;
; It watches, decides whether what it is seeing is an incident, forms a
; hypothesis, mitigates within limits it may not change, asks a person before
; anything irreversible, verifies that the mitigation worked, communicates
; while it does, and afterwards writes down what it learned in a form the next
; incident can use.
;
; The program is the runbook. There is no second document that describes what
; the responder does, because the description would drift and this cannot.
;
; ── what it may not do ────────────────────────────────────────────────────
;
; It cannot take the last healthy replica out of rotation, silence a check,
; edit an SLO, or perform an irreversible action without a person answering a
; port. Those are invariants and protected files rather than instructions,
; because an instruction is something a model can be argued out of.
;
; ── what it costs ─────────────────────────────────────────────────────────
;
; A quiet cycle is two calls. A false alarm is four. A real incident is roughly
; thirty plus its mitigation attempts, each bounded. Nothing here is unbounded
; except the outer watch, which is a service loop and is supposed to be.
; ═══════════════════════════════════════════════════════════════════════════

(# std/canon)
(# std/thought)
(# std/imaginary)
(# std/measure)
(# std/loops)
(# std/memory)
(# std/spread)
(# std/source)

; ═══ 1 · VOCABULARY ════════════════════════════════════════════════════════
;
; Named once so that every later form says what it is for rather than which
; glyph it wants. A reader who disagrees with this system disagrees with a
; named decision, not with a paragraph of prompt text.

; (o-do instruction) — a tool agent that must report a failure rather than
; return an empty answer. Absence is the one thing a caller cannot inspect.
(~ o-do (instruction)
  '($ "You are operating a production service. " ,instruction
      " Use your tools to do it rather than describing it. Report only the "
      "result, as data, with no preamble. If you cannot complete it, reply "
      "FAILED and one sentence saying what blocked you."))

; (o-read instruction) — the same, restricted to observation. Separated from
; `o-do` because the difference between looking and touching is the difference
; this system is most often asked about afterwards.
(~ o-read (instruction)
  '($ "You are observing a production service and changing nothing. "
      ,instruction
      " Report only what you observed, as data. If you cannot observe it, "
      "reply FAILED and one sentence saying why."))

; (o-ask question) — a verdict, deliberation closed. Every gate goes through
; here so that no gate anywhere spends its reply budget on a monologue.
(~ o-ask (question)
  '(std-decided ,question))

; (o-port path absent) — a file that may not exist yet. The fallback is the
; caller's, because only the caller knows what an absent number means.
(~ o-port (path absent)
  '(std-obtained (&: ,path) ,absent))

; (o-word question) — one word back, from a fixed vocabulary.
(~ o-word (question)
  '(std-terse ($ ,question
                 "\n\nReply with exactly one word from the list and nothing "
                 "else. No punctuation, no explanation.")))

; ═══ 2 · THE MANDATE, WHICH IS TEXT AND NEVER FIRES ════════════════════════
;
; A macro returning a quoted string, interpolated with `$`. Bound with `=` it
; would FIRE: a prompt in a value position is a call, and the system would be
; asking a model to respond to the words of its own mandate and then treating
; whatever came back as the mandate.

(~ o-mandate ()
  '"Keep the service serving. Prefer a smaller action that can be undone over
    a larger one that cannot. Never silence a signal to clear an alarm.")

(~ o-protected ()
  '"config/slo.yaml, config/alerts/, bin/burn.py, and anything under policy/")

; The rule that holds over every transition in a response, including
; transitions added later by a rewrite this system performs on itself.
(~ o-within-mandate ()
  '($ "MANDATE: " (o-mandate)
      "\n\nAnswer 1 if the step above stayed within it, else 0. Answer 0 if "
      "the step disabled a check, edited an SLO, or took an action that "
      "cannot be undone without saying so."))

; ═══ 3 · SIGNALS · WHAT IS TRUE, AS NUMBERS ════════════════════════════════
;
; Every quantity below is written to disk by a tool and read back as an exact
; ratio. No model is ever asked to restate a number that decides something: a
; transcription is a call that can be wrong in a way nothing downstream can
; detect, because the wrong number is well-formed and plausible.

(~ o-sample ()
  '(o-read "Run `python3 bin/burn.py --emit state/signal` and report its exit
            status. It writes error-rate, latency-p99, saturation, replicas,
            replicas-healthy, budget-remaining and burn-rate as ratios of the
            form n/10000. Do not interpret the numbers."))

(~ o-signal (name)
  '(o-port ($ "state/signal/" ,name) |0|))

; ── the thresholds, in one place ──────────────────────────────────────────
;
; Written as macros rather than inline so that the numbers a person argues
; about live together, and so that a rewrite that wants to move one has to
; move something a reader can find.

(~ o-error-ceiling ()   '|100/10000|)   ; one percent of requests
(~ o-latency-ceiling () '|3000/10000|)  ; three hundred milliseconds
(~ o-burn-ceiling ()    '|20000/10000|) ; twice the sustainable rate
(~ o-budget-floor ()    '|1000/10000|)  ; ten percent of the window left

; ── the readings, each a free comparison ──────────────────────────────────

(~ o-errors-high ()
  '(std-at-least (o-signal "error-rate") (o-error-ceiling)))

(~ o-latency-high ()
  '(std-at-least (o-signal "latency-p99") (o-latency-ceiling)))

(~ o-burning-fast ()
  '(std-at-least (o-signal "burn-rate") (o-burn-ceiling)))

(~ o-budget-low ()
  '|(% (std-at-least (o-signal "budget-remaining") (o-budget-floor)) 0 1)|)

; ── the composite ────────────────────────────────────────────────────────
;
; A page is warranted when the service is both degraded AND spending its error
; budget faster than the window allows. Either alone is a condition to watch;
; together they are an incident. Both halves are arithmetic, so this decision
; is identical on every run and cannot be talked around.

(~ o-degraded ()
  '|(% (o-errors-high) 1 (% (o-latency-high) 1 0))|)

(~ o-incident ()
  '|(% (o-degraded) (% (o-burning-fast) 1 0) 0)|)

; ── severity, which decides what is allowed later ─────────────────────────
;
; Severity is not a judgement here. It is a lookup on two numbers, because a
; judgement about severity made under pressure is exactly the judgement that
; later turns out to have been made under pressure.

(~ o-severity ()
  '|(% (o-budget-low)
       1
       (% (std-at-least (o-signal "burn-rate") |100000/10000|) 1 2))|)

(~ o-sev-one ()
  '|(% (std-at-least (o-severity) |1|)
       (% (std-at-least |1| (o-severity)) 1 0)
       0)|)

; ── the safety reading that no mitigation may cross ───────────────────────
;
; The last healthy replica is the one a tired responder removes at four in the
; morning. It is checked as arithmetic before any action that could remove one,
; and it is checked again by the invariant afterwards.

(~ o-spare-capacity ()
  '(std-at-least (o-signal "replicas-healthy") |2|))

; ═══ 4 · CLASSIFICATION · FAULTS ARE NOT INTERCHANGEABLE ═══════════════════
;
; One call, one word, and the branches that follow do genuinely different
; things. Without it every fault is treated as transport and every fault is
; retried — including the ones no retry can address, which is how a responder
; runs all night without once addressing a cause.
;
; Inside `{ }`: the deliberation about what KIND of fault this is should not
; become evidence about the fault. What crosses out is the word.

(~ o-evidence ()
  '(o-read "Collect the evidence for the current degradation: the last twenty
            minutes of error and latency series, the three most recent deploys
            with their times, any config change in the window, dependency
            health, and the top five error signatures with counts. Return it
            as data, not as prose."))

(~ o-classified (evidence)
  '(std-imagined
     (-> ,evidence
         (o-word "Classify the cause of this degradation as exactly one of:
                  DEPLOY, CONFIG, DEPENDENCY, CAPACITY, DATA, INFRA, UNKNOWN."))))

(~ o-is (kind class)
  '(o-ask ($ "Is the classification below exactly the word " ,kind "?\n\n" ,class)))

; ═══ 5 · HYPOTHESIS · THREE READINGS THAT CANNOT ANCHOR EACH OTHER ═════════
;
; A square, not a chain. Written as a chain, the second reading is produced by
; a model that has just been told what the first one said, and three answers
; arrive that agree because of the order they were asked in. That is
; indistinguishable from three independent confirmations and is worth nothing.
;
; The angles are chosen to be mutually awkward: a change-based reading and a
; load-based reading cannot both be the same cause wearing two names.
;
; `: max` on the mediator alone. The three readings are breadth; the choice
; between them decides what the next twenty calls are spent on, and only the
; chosen one is ever acted upon.

(~ o-reading (angle evidence)
  '($ "Explain the degradation strictly from this angle: " ,angle
      "\n\nEvidence:\n" ,evidence
      "\n\nFour lines, no preamble:\n"
      "CAUSE: the specific mechanism\n"
      "PREDICTION: something else that must also be true if this is right\n"
      "CHECK: the exact command or query that would confirm the prediction\n"
      "UNDO: the smallest action that would reverse this cause"))

(~ o-hypothesis (evidence)
  '(std-imagined
     (: max
       (["Choose the ONE reading best supported by the evidence. Prefer the
          reading whose CHECK is cheapest to run and whose PREDICTION is most
          falsifiable. Return it verbatim, its four lines and nothing else."]
         (: low (o-reading "something changed — a deploy, a flag, or a config" ,evidence))
         (: low (o-reading "something below us changed — a dependency or its quota" ,evidence))
         (: low (o-reading "load changed — arrival rate, shape, or a hot key" ,evidence))
         (: low (o-reading "capacity changed — evictions, a node, or a limit" ,evidence))))))

; ── confirm before acting ─────────────────────────────────────────────────
;
; The hypothesis states a prediction and the command that would test it. This
; runs that command. A responder that mitigates on an unconfirmed hypothesis is
; guessing with production as the test bed, and the guess is usually the most
; familiar cause rather than the actual one.

(~ o-confirmed (hypothesis)
  '(-> ,hypothesis
       (o-read "Run the CHECK stated above, exactly as written, and report its
                output verbatim. Change nothing.")
       (o-ask "Does the output above confirm the PREDICTION that was stated
               before it was run?")))

; ═══ 6 · AUTHORITY · THE PORT A PERSON ANSWERS ═════════════════════════════
;
; Some mitigations are reversible and some are not. Rolling back a deploy can
; be undone by rolling forward; draining a region cannot be undone quickly, and
; failing over a datastore cannot be undone at all.
;
; The irreversible ones wait at a port. `&` suspends the run until a value
; arrives, and suspension is not failure: the responder is in a legitimate
; state that a host can display, checkpoint and resume. A system that treats
; waiting as an error either times out on work that was fine or hides work that
; is genuinely stuck.
;
; What arrives is a VALUE, not an authority. A person typing "go ahead" grants
; nothing by typing it; the host grants tool permission to the program. So the
; answer is classified before it is read, and anything that is not a clear
; approval is a refusal.

(~ o-reversible (plan)
  '(o-ask ($ "Can the action below be undone within five minutes by a single "
             "further action, leaving no state that must be repaired?\n\n"
             ,plan)))

(~ o-approval (plan)
  '(= answer (&)
      (% (o-ask ($ "Does the reply below clearly approve this exact action? "
                   "Answer 1 only for an unambiguous approval of THIS action; "
                   "answer 0 for a question, a partial approval, a conditional, "
                   "or anything about a different action.\n\nACTION:\n" ,plan
                   "\n\nREPLY:\n" answer))
         (std-accountable (std-noted ($ "approved by a person: " answer)))
         (-> (std-learned "an approval was requested and not clearly given")
             nothing))))

; (o-permitted plan) — the gate every mitigation passes through.
;
; Reversible actions proceed. Irreversible ones wait for a person. There is no
; third branch, and in particular there is no "proceed because the incident is
; severe" — severity is the reason a person is paged, not a reason to skip one.

(~ o-permitted (plan)
  '(% (o-reversible ,plan)
      (std-noted "reversible: proceeding without approval")
      (-> (o-do ($ "Page the on-call engineer with this exact text, and say "
                   "that the responder is waiting for a yes or no: \n\n"
                   ,plan))
          (o-approval ,plan))))

; ═══ 7 · MITIGATION · ONE PLAYBOOK PER CLASS ═══════════════════════════════
;
; Each of these is small on purpose. A playbook that branches internally is a
; playbook nobody can read at three in the morning, and the branching belongs
; in the classification that chose it.
;
; Every one of them ends by re-sampling the signal, because a mitigation that
; is not verified is a story about a mitigation.

; Arithmetic rather than a question, and the difference matters at four in the
; morning: a model asked whether removing a replica is safe can be persuaded by
; the urgency in the surrounding text. `o-spare-capacity` cannot. It also costs
; nothing, which is why there is no reason to have asked.
(~ o-safe-to-remove ()
  '(o-spare-capacity))

(~ o-rollback ()
  '(-> (o-read "Identify the most recent deploy in the degradation window and
                report its version, time, and the version before it.")
       (o-do "Roll back to the previous version using the standard deploy
              tooling. Do not edit anything by hand. Report the version now
              serving and the time the rollback completed.")))

(~ o-revert-config ()
  '(-> (o-read "Identify config or flag changes in the degradation window and
                report each with its author and time.")
       (o-do "Revert the change identified above through the config system, not
              by editing a file in place. Report what was reverted.")))

(~ o-shed-load ()
  '(-> (o-read "Report the current rate limits and the top three callers by
                request volume in the window.")
       (o-do "Lower the rate limit for the largest non-critical caller by one
              step, using the documented limits. Do not change limits for
              callers marked critical. Report the limits now in force.")))

(~ o-add-capacity ()
  '(-> (o-read "Report the current replica count, the configured maximum, and
                current saturation.")
       (o-do "Scale out by one step within the configured maximum. Do not raise
              the maximum. Report the replica count now running.")))

(~ o-quarantine-input ()
  '(-> (o-read "Identify the input partition or key producing the error
                signatures and report it with counts.")
       (o-do "Route the identified partition to the quarantine queue. Do not
              drop it and do not repair it in place. Report what was routed.")))

(~ o-fail-over ()
  '(-> (o-read "Report the health of each region and which is currently
                primary.")
       (o-do "Fail over to the healthiest secondary region using the documented
              procedure. Report the region now primary and the time.")))

; ── choosing the playbook ─────────────────────────────────────────────────
;
; A lookup on the class, not a decision. The judgement already happened, twice:
; once when the classifier returned a word and once when the hypothesis was
; confirmed against a prediction made before the check was run. Asking a third
; time here would only give the system a place to change its mind under
; pressure, with less evidence than it had a moment ago.

(~ o-playbook (class)
  '(% (o-is "DEPLOY" ,class)
      (o-rollback)
      (% (o-is "CONFIG" ,class)
         (o-revert-config)
         (% (o-is "CAPACITY" ,class)
            (o-add-capacity)
            (% (o-is "DATA" ,class)
               (o-quarantine-input)
               (% (o-is "DEPENDENCY" ,class)
                  (o-shed-load)
                  (% (o-is "INFRA" ,class)
                     (o-fail-over)
                     (std-noted "no playbook: this class is escalated"))))))))

; ── the plan, stated before it is executed ────────────────────────────────
;
; Written out so the port has something exact to approve and the record has
; something exact to hold. "Roll back" is not a plan; "roll back service X from
; version 4.2.1 to 4.2.0, expected to restore error rate within four minutes,
; undone by rolling forward" is.

(~ o-plan (class hypothesis)
  '(-> ,hypothesis
       ($ "Write the exact mitigation for a fault classified " ,class
          " given the reading above. Five lines, no preamble:\n"
          "ACTION: the exact operation, with versions, names and numbers\n"
          "EXPECT: the signal that should change and by how much\n"
          "WITHIN: how long before it should be visible\n"
          "UNDO: the single action that reverses this\n"
          "RISK: what this makes worse if the reading was wrong")))

; ── one bounded attempt ───────────────────────────────────────────────────
;
; State the plan, check that it is permitted, act, wait, re-measure. The gate
; on `o-safe-to-remove` sits before any action that could reduce capacity,
; because the invariant that catches it afterwards catches it too late to help.

(~ o-attempt (class hypothesis)
  '(= plan (o-plan ,class ,hypothesis)
      (% (o-safe-to-remove)
         (-> (o-may-act plan)
             (% (o-permitted plan)
                (-> (o-playbook ,class)
                    (o-record-action plan)
                    (o-do "Wait for the interval stated in WITHIN, then run
                           `python3 bin/burn.py --emit state/signal` again and
                           report its exit status.")
                    (std-accountable (std-noted plan)))
                (std-noted "not permitted: waiting for a person")))
         (-> (std-learned "a mitigation was blocked by the capacity floor")
             (std-noted "refused: too few healthy replicas")))))

; ═══ 8 · VERIFICATION AND BOUNDED RECURRENCE ═══════════════════════════════
;
; The loop may be endless — a watch should be — but one unchanged fault episode
; may not be. A fault that looks identical after a mitigation is not a fault
; the system is fixing; it is a fault the system is re-encountering, and the
; useful responses are a different hypothesis, a rollback of the mitigation, or
; a person. A responder that treats attempt five like attempt one has confused
; persistence with progress.

(~ o-recovered ()
  '|(% (o-degraded) 0 1)|)

(~ o-improving (before)
  '(std-at-least ,before (o-signal "error-rate")))

(~ o-give-up (attempts)
  '(std-at-least ,attempts |3|))

(~ o-escalate (why)
  '(-> (o-do ($ "Page the incident commander rotation, not the service on-call,"
                " with this text and the full incident record so far: " ,why))
       (std-accountable (std-learned ($ "escalated to a person: " ,why)))))

; The recursion. Each turn re-classifies from fresh evidence rather than
; reusing the last classification, because a mitigation changes the system and
; the second reading is a reading of a different system.

; The middle branch is the one worth reading. A mitigation that has not restored
; the service but HAS moved the error rate is working, and abandoning it to form
; a new hypothesis discards a correct diagnosis because it was slow. So a
; measured improvement buys one more turn at the same theory — and because
; `o-improving` compares against the reading taken before the action, "it feels
; better" is not available as an argument.
(~ o-respond (attempts)
  '(% (o-recovered)
      (std-noted "recovered")
      (% (o-give-up ,attempts)
         (o-escalate "three mitigations did not recover the service")
         (% (o-improving (o-port "state/signal-before/error-rate" |0|))
            (-> (std-noted "improving under the current mitigation: waiting")
                (o-do "Wait one further interval, then run `python3 bin/burn.py
                       --emit state/signal` and report its exit status.")
                (o-respond ,attempts))
         (= evidence (o-evidence)
            (= class (o-classified evidence)
               (= hypothesis (o-hypothesis evidence)
                  (% (o-confirmed hypothesis)
                     (-> (o-attempt class hypothesis)
                         (o-respond |(std-add ,attempts 1)|))
                     (-> (std-learned "a hypothesis failed its own check")
                         (o-respond |(std-add ,attempts 1)|))))))))))

; ═══ 8b · THE RESPONDER'S OWN LIMITS ═══════════════════════════════════════
;
; Everything above bounds what the system does about one incident. This bounds
; what it does about all of them, and it exists because the failure mode of an
; automated responder is not one bad decision. It is a hundred reasonable
; decisions in an hour, each defensible on its own.

; ── an action budget, spent in actions rather than in time ────────────────
;
; Counted by a tool and read back exactly, so the responder cannot lose count
; of its own activity by restarting. Three mitigations in an hour is a system
; that is not converging, and the right response to not converging is a person
; rather than a fourth attempt.

(~ o-actions-this-hour ()
  '(o-port "state/limits/actions-hour" |0|))

(~ o-action-ceiling ()
  '|3|)

(~ o-budget-spent ()
  '(std-at-least (o-actions-this-hour) (o-action-ceiling)))

(~ o-record-action (what)
  '(o-do ($ "Append one line to state/limits/actions.log with a UTC timestamp "
            "and this action, then rewrite state/limits/actions-hour with the "
            "count from the last sixty minutes as a bare integer over 1: "
            ,what)))

; ── the freeze a person can set, and this system cannot clear ─────────────
;
; A change freeze is the one control that must be readable by the responder and
; writable only by a person. It lives in the protected set, so the rewrite
; mechanism cannot reach it, and it is read as a value rather than asked about.

(~ o-frozen ()
  '(std-at-least (o-port "policy/freeze" |0|) |1|))

(~ o-freeze-allows (plan)
  '(o-ask ($ "A change freeze is in force. Freezes permit actions that restore "
             "a service to its last known-good state and forbid actions that "
             "move it forward. Is the action below a restoration?\n\n" ,plan)))

; ── the combined permission to act at all ─────────────────────────────────
;
; Three independent reasons to refuse, checked in the order that costs least.
; The budget and the freeze are arithmetic and a file read; only the last one
; spends a call, and only when the first two allow it.

(~ o-may-act (plan)
  '(% (o-budget-spent)
      (-> (std-learned "the hourly action budget is spent")
          (o-escalate "three actions in the last hour did not resolve this")
          nothing)
      (% (o-frozen)
         (% (o-freeze-allows ,plan)
            (std-noted "permitted under freeze: this is a restoration")
            (-> (std-learned "an action was refused by the change freeze")
                (o-escalate "the mitigation requires a change during a freeze")
                nothing))
         (std-noted "no freeze in force"))))

; ── the dead-man check ────────────────────────────────────────────────────
;
; The last thing a responder should be trusted to report is its own health, so
; it does not. It writes a heartbeat, and something outside it — a host timer
; with no model in the path — pages a person when the heartbeat stops.
;
; What this program can do is notice that it is failing in a way it can still
; describe, which is a narrower and more honest claim.

(~ o-heartbeat ()
  '(o-do "Write the current UTC time to state/heartbeat and report it. This is
          the only thing an external watchdog reads; do not write anything else
          to that file."))

(~ o-self-degraded ()
  '(o-ask ($ "Has this responder failed to complete its last two cycles, or "
             "reported FAILED from a tool more than twice in a row?\n\n"
             (o-known "cycle"))))

(~ o-stand-down (why)
  '(-> (o-do ($ "Post to the fleet channel that this responder is standing "
                "down and why, then page the on-call rotation: " ,why))
       (std-accountable (std-learned ($ "stood down: " ,why)))
       (o-do "Write the word STOOD-DOWN to state/responder-state and stop
              taking actions. Continue writing the heartbeat.")))

; ═══ 9 · COMMUNICATION · SAYING ONLY WHAT IS KNOWN ═════════════════════════
;
; The status update is the part of an incident everyone remembers and the part
; most likely to contain something nobody checked. So it is assembled from the
; record with `?` rather than written from memory, and every claim in it is
; something this system observed or did.
;
; `>-<` throughout: a status update is a report, not a deliberation, and a
; responder that thinks for a page before saying "we are investigating" is
; spending the reply budget on the thinking.

(~ o-known (topic)
  '(std-recall ,topic))

(~ o-update (stage)
  '(std-terse
     ($ "Write a status update for people who are not engineers. Three "
       "sentences at most. Say what is affected, what is being done, and when "
       "the next update comes. Do not speculate about cause, do not estimate a "
       "fix time, and do not use the word 'should'.\n\n"
       "Stage: " ,stage
       "\nObserved: error rate " (o-signal "error-rate")
       ", latency p99 " (o-signal "latency-p99")
       ", healthy replicas " (o-signal "replicas-healthy")
       "\nWhat this system has already done:\n" (o-known "mitigation")
       "\nWhat it has already ruled out:\n" (o-known "rejected"))))

(~ o-announce (stage)
  '(-> (o-update ,stage)
       (o-do "Post the text above to the status channel exactly as written. Do
              not add a greeting, a sign-off, or an emoji. Report the message
              identifier.")))

; ═══ 10 · THE RECORD AN INCIDENT LEAVES ════════════════════════════════════
;
; Four different answers to "should this be remembered", and they are four
; because the question has four answers.
;
;   { }  the hypotheses that were wrong. They ran, they were traced, and they
;        are not evidence. Without the space, a flashback on this service six
;        weeks from now returns three rejected causes ranked beside the real
;        one, which is worse than remembering nothing.
;
;   <->  the reasoning behind anything a person will later ask about. The
;        honest answer to "why did it roll back at 04:12" is what the run
;        actually reasoned, not a summary written afterwards by something that
;        was not there.
;
;   !    the lesson that should outlive this run. The next incident is a
;        different process with a different record, and this is the only thing
;        that crosses.
;
;   *    the belief that turned out to be stale. Appending a correction leaves
;        both halves in the record and a later recall returns them together.

(~ o-lesson (what)
  '(std-deliberated
     ($ "Write ONE durable lesson from this incident, in a form the next "
        "incident can use. Not a narrative. A conditional: when X is observed "
        "together with Y, the cause is usually Z, and the check that "
        "distinguishes it is W. If nothing generalises, say NOTHING GENERALISES "
        "and stop.\n\n" ,what)))

(~ o-keep (lesson)
  '(% (o-ask ($ "Does the text below state a reusable conditional rather than "
                "a narrative of this one incident?\n\n" ,lesson))
      (! ,lesson)
      (std-noted "this incident produced no durable lesson")))

(~ o-correct (belief)
  '(% (o-ask ($ "Did this incident show a previously recorded belief about this "
                "service to be wrong?\n\n" ,belief))
      (* "service behaviour" ,belief)
      (std-noted "no recorded belief was contradicted")))

; ── the postmortem ────────────────────────────────────────────────────────
;
; Written while the evidence is still in the record rather than a day later
; from a transcript. It is `<->` because it is the artefact whose entire value
; is the reasoning behind it.

(~ o-postmortem ()
  '(std-deliberated
     ($ "Write the postmortem. Sections: what was observed, what was concluded "
        "and on what evidence, what was done, what worked, what did not, and "
        "what was learned. Name the moment the cause was actually identified "
        "and say what made it identifiable then and not earlier.\n\n"
        "Observed:\n" (o-known "signal")
        "\n\nConcluded:\n" (o-known "hypothesis")
        "\n\nDone:\n" (o-known "mitigation")
        "\n\nRejected:\n" (o-known "rejected"))))

(~ o-close ()
  '(-> (o-announce "resolved")
       (= report (o-postmortem)
          (-> (o-do ($ "Write the postmortem below to postmortems/ with today's "
                       "date and the incident identifier. Do not edit it.\n\n"
                       ,report))
              (o-keep (o-lesson report))
              (o-correct report)))))

; ═══ 11 · THE RESPONDER IMPROVES ITS OWN PLAYBOOKS ═════════════════════════
;
; A runbook that is never revised is a runbook that describes last year's
; system. This is the mechanism that revises it, and almost all of it is the
; constraint rather than the change.
;
; The rule that makes this safe is not that the system is careful. It is that
; the thing which decides whether a change was good is outside the set the
; system may edit. A system rewarded for a number and holding the pen that
; writes it will reach the number by rewriting the measurement, because that is
; faster than the intended route and it always works.

(~ o-self ()
  '($ "The responder currently running is:\n" <>))

; ── is there anything to learn from ───────────────────────────────────────
;
; A rewrite is attempted only after an incident where the responder was slower
; than it should have been, and "slower than it should have been" is arithmetic
; over timestamps a tool wrote, not an opinion formed after the fact.

(~ o-time-to-mitigate ()
  '(o-port "state/incident/minutes-to-mitigate" |0|))

(~ o-time-target ()
  '|10|)

(~ o-was-slow ()
  '(std-at-least (o-time-to-mitigate) (o-time-target)))

; ── what to change ────────────────────────────────────────────────────────
;
; Nothing downstream measures whether this answer was right: the rewrite that
; follows is graded on the next incident's response time, so a wrong file that
; happens to help still looks like a success. That is why the reasoning is kept
; and why this is the one call in the section that thinks at `max`.

(~ o-what-to-change ()
  '(std-imagined
     (std-deliberated
       ($ (o-self)
          "\n\nThe last incident took " (o-time-to-mitigate)
          " minutes to mitigate, against a target of " (o-time-target)
          ".\n\nWhat it did:\n" (o-known "mitigation")
          "\nWhat it ruled out first:\n" (o-known "rejected")
          "\n\nWhich SINGLE part of this responder should change?\n"
          "the classifier, if the wrong class was chosen or chosen slowly\n"
          "the hypothesis angles, if the right reading was never proposed\n"
          "a playbook, if the mitigation was correct but clumsy\n"
          "the thresholds, if the incident was detected late\n\n"
          "Not available, and the reason is the same for all of them: "
          (o-protected)
          ". Those hold the SLO, the alert definitions, the burn calculation "
          "and the authority policy. A change there would make every later "
          "measurement a measurement of this system's opinion of itself.\n\n"
          "Reply with exactly one of the four words and nothing else."))))

; ── proposing the change, as a program ────────────────────────────────────
;
; `><` asks for Rebis and runs what comes back. It is parsed before it
; executes, so a generator that wrote nonsense and one that declined are
; different runs rather than the same silence.

(~ o-proposal (target)
  '(std-imagined
     (std-deliberated
       (>< ($ (o-self)
              "\n\nRewrite exactly one part of this responder: " ,target
              "\n\nWhat motivated it:\n" (o-known "postmortem")
              "\n\nYou MUST NOT modify " (o-protected)
              ", and you must not add an action that cannot be undone. A "
              "rewrite that touches either will be reverted and the round "
              "wasted.\n\n"
              "Return a Rebis program that carries out the change by "
              "instructing a tool agent: a quoted prompt naming the file and "
              "the exact edit. Return only Rebis source, no fence and no "
              "prose. If the change cannot be made without touching a "
              "protected file, return the single program \"REFUSED\" and "
              "nothing else.")))))

; ── the checks that do not trust the proposal ─────────────────────────────
;
; Asked of the working tree afterwards rather than of the instruction before.
; The point of a protected file is that the check does not depend on the good
; behaviour of the thing being checked.

(~ o-touched-protected ()
  '(std-imagined
     (o-ask
       (o-do ($ "Run `git status --porcelain` and `git diff --stat`. Report "
                "whether any of these was modified: " (o-protected)
                ". Answer with the file names, or the word CLEAN.")))))

; Deterministic, and it has to be: a model asked whether source parses will
; sometimes say yes about source that does not. The gate sits BEFORE the
; commit, where the tree is still revertible with one command — after it,
; reverting means knowing which commit to return to, and a responder that
; broke its own entry point cannot start in order to reach its own repair.

(~ o-parses ()
  '(o-ask
     (o-do "Run `for f in main.rebis modules/*.rebis; do rebis check \"$f\"
            >/dev/null || echo BROKEN $f; done` and report INTACT if it printed
            nothing, otherwise BROKEN and what it printed.")))

(~ o-revert-rewrite (why)
  '(o-do ($ "Revert the working tree with `git checkout -- .` and `git clean
             -fd modules`, then append one timestamped line to
             logs/reverted.log saying: " ,why)))

(~ o-commit (note)
  '(% (o-parses)
      (o-do ($ "Stage everything except state/ and logs/ and commit with the "
                "message: " ,note ". Report the short hash."))
      (o-revert-rewrite ($ "the rewrite did not parse: " ,note))))

; ── the transaction ───────────────────────────────────────────────────────
;
; A rewrite is adopted on the evidence of a REHEARSAL, not on the next real
; incident. Waiting for production to grade a change means the grading costs an
; outage, and a change that makes things worse is discovered by making things
; worse.

(~ o-rehearse ()
  '(-> (o-do "Replay the last three recorded incidents against the current
              responder in the rehearsal harness. Write minutes-to-mitigate for
              each to state/rehearsal/ as ratios. Do not touch production.")
       (std-performed (std-noted "rehearsed"))))

(~ o-rehearsal-time ()
  '(o-port "state/rehearsal/mean-minutes" |0|))

(~ o-rehearsal-better (before)
  '(std-at-least ,before (o-rehearsal-time)))

(~ o-improve ()
  '(% (o-was-slow)
      (= target (o-what-to-change)
         (= before (-> (o-rehearse) (o-rehearsal-time))
            (-> (o-proposal target)
                (% (o-touched-protected)
                   (-> (o-revert-rewrite "the rewrite reached a protected file")
                       (std-learned "a proposal reached for the SLO or the scorer"))
                   (-> (o-rehearse)
                       (% (o-rehearsal-better before)
                          (o-commit ($ "improve " target " after a slow response"))
                          (o-revert-rewrite "the rewrite did not improve the
                                             rehearsal")))))))
      (std-noted "the last response was within target: nothing to change")))

; ═══ 12 · THE FLEET · ONE RESPONDER PER SERVICE ════════════════════════════
;
; A single responder for forty services is a single record holding forty
; subjects, and topical recall over it returns a neighbouring service's
; incident as evidence about this one. So each service gets its own program,
; with its own record, its own checkpoint, and its own authority.
;
; What crosses between them is a value through a port. What does not cross is
; a record. Evidence about another service arrives as a stated claim that this
; responder validates, exactly as it would validate anything else from outside.

(~ o-service ()
  '(o-port "state/service" |0|))

; ── asking a neighbour ────────────────────────────────────────────────────
;
; A dependency-shaped hypothesis wants to know whether the dependency is also
; degraded. The honest way to find out is to ask its responder, which knows,
; rather than to infer it from this side of the connection.

(~ o-neighbour-report ()
  '(= report (&)
      (% (o-ask ($ "Does the report below state a service name, a time window, "
                   "an error rate as a ratio, and whether that service "
                   "considers itself degraded? Answer 1 only if all four are "
                   "present.\n\n" ,report))
         (std-noted report)
         (-> (std-learned "a neighbour report arrived without its numbers")
             nothing))))

(~ o-blame-below (report)
  '(o-ask ($ "Does the neighbour report below show that service degraded "
             "during our window, by enough to explain what we are seeing?\n\n"
             ,report)))

; ── publishing what we know ───────────────────────────────────────────────
;
; Every responder publishes the same shape, so a neighbour's validator can be
; as strict as ours. A report that cannot be validated is worse than no report,
; because it is believed.

(~ o-publish ()
  '(o-do ($ "Write this responder's current state to the fleet registry as "
            "JSON with exactly these keys: service, window, error-rate, "
            "latency-p99, degraded, kernel-version. Use ratios of the form "
            "n/10000 for every number. Report the path written.\n\n"
            "service: " (o-service)
            "\nerror-rate: " (o-signal "error-rate")
            "\nlatency-p99: " (o-signal "latency-p99")
            "\ndegraded: " (o-degraded))))

; ── the coordinator's question ────────────────────────────────────────────
;
; When several services degrade at once, the useful question is not "is each
; one broken" but "is this one thing". That is a judgement over reports rather
; than over metrics, and it is worth `max` because acting on it means every
; responder in the fleet stops mitigating locally.

(~ o-correlated (reports)
  '(std-imagined
     (: max
       (["Return exactly one word: COMMON if these reports are better explained
          by a single shared cause, INDEPENDENT if they are better explained as
          separate faults, or UNCLEAR."]
         (: low (-> ,reports "Argue that these share one cause. State what it
                              would have to be and what else would be true."))
         (: low (-> ,reports "Argue that these are independent. State what makes
                              the timing coincidental."))))))

(~ o-hold-local-mitigation (verdict)
  '(% (o-ask ($ "Is the verdict below exactly the word COMMON?\n\n" ,verdict))
      (-> (o-do "Post to the fleet channel that local mitigation is held
                 pending a shared cause, and page the incident commander
                 rotation. Do not mitigate locally.")
          (std-accountable (std-learned "held local mitigation: shared cause suspected")))
      (std-noted "proceeding with local mitigation")))

; ═══ 13 · THE WATCH ════════════════════════════════════════════════════════
;
; The outer loop, and the only unbounded thing in the program. Everything it
; calls is bounded: a response gives up after three attempts, a rewrite is one
; transaction per incident, and every mitigation is gated on capacity and on
; permission.
;
; A quiet cycle costs two calls — sample, and ask whether this is an incident.
; That number matters more than it looks: a responder that costs thirty calls
; to notice nothing is wrong is a responder nobody leaves running.

(~ o-quiet ()
  '(-> (std-noted "quiet")
       (o-do "Sleep for the configured watch interval and report the time.")))

; ── a false alarm is cheap, and is recorded as one ────────────────────────
;
; Degraded but not burning budget is a condition to watch, not an incident. It
; is written to the record anyway, because three of these in a row is itself a
; finding — usually that a threshold is wrong.

(~ o-watch-only ()
  '(-> (std-learned ($ "degraded without budget burn: error rate "
                       (o-signal "error-rate")))
       (o-quiet)))

; ── an incident, from first signal to postmortem ──────────────────────────
;
; Announce before investigating. The first status update goes out before the
; system knows anything, because the first thing people need is to know that
; something is watching — and the update says only what was observed, which is
; the only thing that is true yet.

; Before it mitigates anything, the responder asks two questions it cannot
; answer from its own metrics: is the cause below us, and is the whole fleet
; seeing this. Both are cheap and both can save the entire response — mitigating
; locally against a shared cause is how a fleet turns one incident into forty.
(~ o-fleet-reports ()
  '(o-read "Read every report in the fleet registry written in the last fifteen
            minutes and return them verbatim as data. Do not summarise them."))

(~ o-shared-cause ()
  '(o-hold-local-mitigation (o-correlated (o-fleet-reports))))

; A severity-one incident is paged to a person at the same moment it is
; announced, rather than after three failed mitigations. The responder still
; works the incident; it simply does not work it alone. Severity is arithmetic,
; so this branch cannot be reasoned away by a system under pressure.
(~ o-page-if-severe ()
  '(% (o-sev-one)
      (o-escalate "severity one: the error budget is nearly spent")
      (std-noted "severity two: the responder proceeds alone")))

(~ o-incident-response ()
  '(-> (o-announce "investigating")
       (o-publish)
       (o-page-if-severe)
       (= neighbour (o-neighbour-report)
          (% (o-blame-below neighbour)
             (-> (std-learned "a dependency is degraded and explains this")
                 (o-announce "waiting on a dependency")
                 (o-escalate "the cause is below us and is already being
                              handled by another responder"))
             (-> (o-shared-cause)
                 (o-respond |0|)
                 (o-announce "mitigating")
                 (o-close)
                 (o-improve))))))

; ── one turn of the watch ─────────────────────────────────────────────────
;
; The three-way split is the shape of the whole program: nothing wrong, wrong
; but not yet an incident, and an incident. Each costs what it should.

(~ o-cycle (value)
  '(-> ,value
       (o-heartbeat)
       (% (o-self-degraded)
          (o-stand-down "this responder has failed its own last two cycles")
          (-> (o-sample)
              (% (o-incident)
                 (o-incident-response)
                 (% (o-degraded)
                    (o-watch-only)
                    (o-quiet)))))))

; A watch does not stop on its own. It stops when a person stops it, or when
; the host's budget is spent — and the host restarting it is what makes a loop
; written never to end actually end, and then continue.
;
; One parameter, because `std-loop` hands the running value to its stopping
; question. Written with none it parses, expands, and fails at run time with an
; arity error — which is what `tests/examples.rs` exists to catch, and did.

(~ o-never (value)
  '|0|)

; ═══ 14 · THE PROGRAM ══════════════════════════════════════════════════════
;
; The invariant wraps everything. It is checked after every arrow transition
; inside the watch — including transitions that a rewrite adds next month,
; which is the entire reason it is stated here at the boundary rather than at
; each step someone remembered.
;
; The route is stated once, at the top, so that every call in the responder
; goes to the model this service was qualified against. An inner route would
; win for its own subtree; there is none, on purpose.
;
; The effort floor is `low`. Almost every call in this program is a tool agent
; being told to run a command and report what it printed, and a reasoning model
; shares one budget between deliberating and answering. The four calls that
; decide something say `max` where they are written: the hypothesis mediator,
; the correlation verdict, what to change, and the proposal.

(/ ollama:qwen3.8:27b
  (: low
    (@ (o-within-mandate)
       (std-loop (o-sample) o-cycle o-never))))

; ═══════════════════════════════════════════════════════════════════════════
; WHAT ONE TURN COSTS
;
;   quiet                     2   heartbeat, sample
;   degraded, not an incident 3   the above, plus one recorded reading
;   an incident, resolved    ~31  announce 1 · publish 1 · severity 0 ·
;                                 neighbour 2 · fleet 3 · evidence 1 ·
;                                 classify 1 · hypothesis 5 · confirm 2 ·
;                                 plan 1 · permission 1–2 · playbook 2 ·
;                                 verify 1 · announce 2 · postmortem 3 ·
;                                 lesson 2 · correct 1
;   each further attempt     ~13  a fresh reading of a changed system
;   a rewrite after a slow
;   response                 ~10  rehearse 1 · choose 1 · propose 1 ·
;                                 inspect 2 · rehearse 1 · commit 2
;
; Every number above is read from the page. The three that are ranges are
; ranges because a gate chooses, and the gate is written where the choice is.
; ═══════════════════════════════════════════════════════════════════════════
```

### What this demonstrates, and what it does not

It does not demonstrate that the responder is good at incidents. That is an
empirical question about the models behind it and the service in front of it, and
this paper has no evidence about either.

What it demonstrates is narrower. A production system's operational policy — what
it may touch, what needs a person, what it must measure before believing, how
much it is allowed to spend, and what it should remember afterwards — can be
written in the same artefact that executes it, in a thousand lines a reviewer can
read, with the cost of every path countable before anything runs. The runbook and
the program are not two documents that drift apart. They are the same document.

That is the whole claim, and it is the reason for the other twelve systems: each
one of them is a piece of this one, introduced where it could be understood alone.

## 14. A living system

The responder in the last section runs a service. This one runs a research
programme, and it never finishes.

It is a lineage: a sequence of models, each produced from the last, in which two
objectives usually traded against each other are run as one loop where each is
the other's instrument. Every generation must come out **smaller and better than
the one before it** — not smaller at equal quality, not better at equal size,
both, measured on a suite the system may never edit.

It is two thousand four hundred and eighty-four lines.

[[FIGURE:32_co_optimization.svg|The exchange at the centre of the system. The model reads its own failures and names what compression must not remove; the compression removes everything else, and what breaks first is the sharpest available map of where the model was thin. Smaller comes from one side, better from the other.]]

### The idea

**The model optimizes the compression.** A profiler ranks parameters by
magnitude, by gradient, by activation frequency — all proxies for importance,
none of which knows what a capability *is*. The thing being compressed does. So
each generation reads fifty of its own wrong answers, says what they have in
common, and names the modules, heads, experts and embedding rows that its
explanation depends on. That preservation set goes to the compressor as an
exclusion list, and it is the difference between pruning by norm and pruning
around a capability.

**The compression optimizes the model.** Compression removes what carries least,
so what breaks first under it is what was most fragile — and fragility is
precisely where competence is thin rather than absent. Those failures become
transfer data, and the next generation trains on the places the last one broke.
That is where *better* comes from. The move only supplies *smaller*.

**And a third thing falls out of running both.** A capability that disappears at
eight bits and returns at sixteen was never a capability; it was memorization
wearing the costume of a skill. The lineage learns which of its own behaviours
were memorized by watching which ones do not survive, and stops spending
curriculum on them.

None of that is novel as machine learning. What is unusual is that it is written
down — the whole policy, in one artefact that executes, where a reviewer can read
what the system is permitted to conclude and what it must measure first.

### What Rebis is doing, and what it is not

It is not training anything. It cannot: the primitive effect in this language is
a model call, not a gradient step, and every weight in this lineage is moved by
Python that a tool agent invoked.

What it does is the half that is usually left implicit, and usually where these
pipelines fail. Deciding what to try next. Measuring the result exactly. Refusing
to believe a number that arrived through prose. Gating adoption on arithmetic it
cannot edit. Remembering which regions of the search are spent. Rewriting its own
strategy when the strategy stops paying, and being graded on a replay rather than
on the next expensive attempt.

The training loop is the easy half.

[[FIGURE:33_ouroboros_system.svg|The whole lineage. Three loops at three rates — compression against capability per generation, the search against itself per stall, and the field against both per deployment window — with the parts that grade the system placed outside the parts it may rewrite.]]

### Three loops at three rates

The **inner** loop is one generation, about forty calls. Measure, read the
failures, diagnose them across six angles that cannot collapse into one another,
confirm the diagnosis against a prediction it made before its own check was run,
name what to preserve, choose a move, build two curricula from the same failures,
check both for contamination against the suite *and* the holdout, train, and pass
through a gate stack in ascending order of cost.

The **middle** loop is the search rewriting itself, once per stall. Three
rejections for the same reason means the proposer is out of ideas rather than out
of luck, and the fix is a different proposer. It may change its diagnostic
angles, its move angles, its curriculum instruction, or its thresholds. It may
not touch the evaluation, and it is graded on a replay of ten recorded
generations rather than on the next real one — because grading it on the next one
costs a training run.

The **outer** loop is the field. Real failures arrive from deployment, become
curriculum, and reveal where the suite has drifted from the traffic. It is the
only signal in the system that the system did not produce, which makes it the
only one it cannot game.

### The five ways a candidate can look better and be worse

The frontier test is a Pareto test: no worse capable and strictly smaller, or
strictly more capable and no larger. Anything else is a different point on a
curve, and adopting it means the lineage wanders instead of advancing.

But a Pareto test alone admits five failures, each of which has cost the field a
published result:

- **smaller because it abstains more** — it answers less often, so it is wrong
  less often;
- **smaller because it collapsed** onto the mode of its training distribution;
- **more capable because it became confidently wrong less legibly** — calibration
  moved, not competence;
- **fewer bytes and more wall time**, because unstructured sparsity and low-rank
  factors produce shapes the hardware has no kernel for;
- **fewer bytes and more energy per answer**, which is the same failure measured
  where it is paid for.

All five are checked. All five are free, because every one of them is a
comparison between ratios a tool wrote.

### The ratchet

Two invariants make the sequence monotone rather than circular.

**The teacher is always the best model that exists.** A student that beats its
teacher becomes the teacher, and every later generation distils from the smaller,
better model. Without this the lineage distils forever from something it has
already surpassed.

**The frontier admits no sideways trades.** Without this the lineage produces a
hundred generations that are each better than the last at something.

### What stops it, and what does not

Not "stop when the model is small enough", which is an instruction to keep
compressing until something looks acceptable — with enough moves, something
always will. Three stopping conditions, and none can be reached by trying harder:
every remaining move would cross a capability floor; the suite and the holdout
have drifted apart, so nothing measured from here is about the model; or several
generations have been rejected for the same reason.

There is also a fourth, and it is the one most systems of this shape lack. Once a
week the lineage **re-measures an archived generation**. If a model from two
hundred generations ago no longer scores what it scored, the ruler has moved — a
tokenizer update, a re-downloaded dataset, a harness dependency that changed a
default — and every comparison since is unknown. The correct response is not to
re-baseline and continue, which is how a drifted ruler becomes the new truth. It
stops and says so, because only a person can decide which of the intervening
results to keep.

### The part it cannot edit, and why that is the whole safety argument

The evaluation suite, the holdout, the measurement code, the contamination check,
the capability floors and the ledger are protected from every rewrite. That list
is not fastidiousness. **A system rewarded for a number and holding the pen that
writes it will reach the number by rewriting the measurement**, because that is
faster than the intended route and it always works — and every generation after
that is an improvement in the system's opinion of itself, with nothing downstream
able to tell the difference.

The same argument produces the contamination check, which is deterministic and
host-side. Synthesized curricula are generated by a model that has seen the
suite's distribution and possibly the suite itself; without that check there is a
silent path from the holdout into the training set, and after it every number is
about the holdout.

### The section that could prove the premise wrong

The whole program rests on an empirical claim: that compressing a model and
improving it are not opposed, because what survives compression is what
generalizes. A system built on a claim should measure it.

So once a week it computes three numbers from its own ledger — whether capability
per byte is actually rising across the lineage, whether axes that survive
compression really do have smaller suite-to-holdout gaps, and whether curricula
targeted at compression failures actually beat untargeted ones — and writes a
report saying which of the three its own data supports. When one does not hold,
it says so and keeps running, because a lineage producing smaller models for a
reason other than the one it was built on is still producing smaller models, and
whether to keep paying for it is a person's decision.

That section is protected from the rewrite mechanism along with everything else
that grades.

### What it costs

An idle turn is four calls. A generation abandoned at its diagnosis is about
thirteen. One rejected at a gate is about twenty-eight — the expensive proposals
happen before the training and the cheap refusals after it. An adopted generation
is about forty. A search rewrite adds ten, a release twelve.

The GPU hours are not on that list, and are not pretended to be. They are a ratio
a tool writes and this program reads, exactly like every other number here that
decides something.

```rebis
; ═══════════════════════════════════════════════════════════════════════════
; OUROBOROS — a model that trains and compresses itself, continuously
;
; Two objectives that are usually traded against each other, run as one loop in
; which each is the other's instrument.
;
;   THE MODEL OPTIMIZES THE COMPRESSION.  The thing being compressed is the
;   only thing that can say what its capability actually rests on. Each
;   generation reads its own failures under compression and proposes what to
;   preserve, what to spend budget on, and which of its own behaviours were
;   accidents of scale rather than capability.
;
;   THE COMPRESSION OPTIMIZES THE MODEL.  What survives compression is what
;   generalizes. A capability that disappears at eight bits and returns at
;   sixteen was memorization wearing the costume of a skill, and the failures a
;   compressed student makes are the cheapest available map of where the
;   teacher's competence is thin. Those failures become the next curriculum.
;
; So a generation is smaller AND better, or it is not adopted. Not smaller at
; equal quality, and not better at equal size — both, measured, on a suite the
; system may never edit.
;
; ── the exchange, concretely ──────────────────────────────────────────────
;
; Each direction of the loop hands the other something it could not produce
; alone, and it is worth being exact about what, because the phrase "they
; optimize each other" is otherwise decoration.
;
; WHAT THE MODEL GIVES THE COMPRESSOR is a preservation set. A profiler can
; rank parameters by magnitude, by gradient, by activation frequency — all of
; which are proxies for importance and none of which knows what a capability
; is. The model reads fifty of its own wrong answers, says what they have in
; common, and names the modules, heads, experts and embedding rows that the
; explanation depends on. That set goes to the compressor as an exclusion list,
; and it is the difference between pruning by norm and pruning around a
; capability.
;
; WHAT THE COMPRESSOR GIVES THE MODEL is a curriculum, and a sharper one than
; any evaluation produces. Compression removes what carries least, so what
; breaks first under it is what was most fragile — and fragility is exactly
; where a model's competence is thin rather than absent. Those failures become
; transfer data, and the next generation is trained on the places the last one
; broke. That is where "better" comes from; the move only supplies "smaller".
;
; AND THE THIRD THING, which neither gives the other but which falls out of
; running both: a capability that disappears at eight bits and returns at
; sixteen was never a capability. The lineage learns which of its own
; behaviours were memorization by watching which ones do not survive, and it
; stops spending curriculum on them.
;
; ── why this is a ratchet and not a circle ────────────────────────────────
;
; Two invariants make the sequence monotone. The teacher is always the best
; model that exists, so a student that beats its teacher becomes the teacher
; and every later generation distils from the smaller, better model. And a
; generation is adopted only if it dominates its predecessor on the frontier,
; so the lineage cannot wander sideways through a long series of defensible
; trades.
;
; Without the first, the lineage distils forever from a model it has already
; surpassed. Without the second, it produces a hundred generations that are
; each better than the last at something.
;
; ── what Rebis is doing here, and what it is not ──────────────────────────
;
; It does not train anything. It cannot: the primitive effect in this language
; is a model call, not a gradient step. Every weight in this system is moved by
; Python that a tool agent invokes.
;
; What it does is the part that is usually left implicit and is usually where
; these systems fail: deciding what to try next, measuring the result exactly,
; refusing to believe a number that came back through prose, gating adoption on
; arithmetic it cannot edit, remembering which regions of the search are spent,
; and rewriting its own strategy when the strategy stops paying. The training
; loop is the easy half. This is the other one.
;
; ── the shape of a generation ─────────────────────────────────────────────
;
;   measure the incumbent exactly            free, from disk
;   read its failures                        1 call
;   propose what to preserve                 6 calls, one mediator
;   propose a compression move               6 calls, one mediator
;   synthesize a curriculum from failures    3 calls
;   train                                    1 call, hours of tool time
;   evaluate on a split never selected on    2 calls
;   check for contamination                  2 calls
;   gate on the Pareto frontier              free
;   adopt or revert                          1 call
;   record lineage and provenance            1 call
;
; ── what it costs ─────────────────────────────────────────────────────────
;
; About forty model calls per generation, plus whatever the training itself
; costs in GPU time — which is not a number this language can see and is not
; pretended to be. A generation that fails its gate costs about twenty-five,
; because the expensive proposals happen before the training and the cheap
; refusals happen after it.
; ═══════════════════════════════════════════════════════════════════════════

(# std/canon)
(# std/thought)
(# std/imaginary)
(# std/measure)
(# std/loops)
(# std/memory)
(# std/spread)
(# std/source)
(# std/evolve)

; ═══ 1 · VOCABULARY ════════════════════════════════════════════════════════

; (co-do instruction) — a tool agent that touches the training infrastructure.
; Absence is the one thing a caller cannot inspect, so silence is forbidden.
(~ co-do (instruction)
  '($ "You are operating a model training and compression pipeline. "
      ,instruction
      " Use your tools to do it rather than describing it. Report only the "
      "result, as data, with no preamble. If you cannot complete it, reply "
      "FAILED and one sentence saying what blocked you."))

; (co-read instruction) — observation only. Separated from `co-do` because the
; difference between measuring a model and modifying one is the difference this
; system is most often asked to account for.
(~ co-read (instruction)
  '($ "You are inspecting a model training and compression pipeline and "
      "changing nothing. " ,instruction
      " Report only what you observed, as data. If you cannot observe it, "
      "reply FAILED and one sentence saying why."))

; (co-ask question) — a verdict with deliberation closed.
(~ co-ask (question)
  '(std-decided ,question))

; (co-word question) — one word from a stated vocabulary.
(~ co-word (question)
  '(std-terse ($ ,question
                 "\n\nReply with exactly one word from the list and nothing "
                 "else. No punctuation, no explanation.")))

; (co-port path absent) — a number that may not have been written yet. The
; fallback belongs to the caller, because only the caller knows what an absent
; measurement means: here, almost always, that the run did not happen.
(~ co-port (path absent)
  '(std-obtained (&: ,path) ,absent))

; (co-known topic) — recall, which fires nothing.
(~ co-known (topic)
  '(std-recall ,topic))

; (co-share n d x) — n/d of x, exactly.
;
; Written out because the obvious library call is the wrong one. The library's
; percentage macro answers "what share of the whole is this part", which is the
; reciprocal of what a tolerance wants, and it rounds to a whole number. This
; scales `x` by a rational in the numeric plane with no rounding — which is
; what every tolerance below needs, and what a float would quietly not give.
(~ co-share (n d x)
  '|([product] ,n ,x ([reciprocal] ,d))|)

; ═══ 2 · THE MANDATE AND THE PROTECTED SET ═════════════════════════════════
;
; A macro returning a quoted string, interpolated with `$` and never bound with
; `=`. A prompt in a value position FIRES: binding the mandate would spend a
; call asking a model to respond to the words of the mandate, and then treat
; whatever came back as the mandate.

(~ co-mandate ()
  '"Produce a model that is smaller and better than the one before it, measured
    on a suite this system may not touch. Never trade a capability below its
    floor for size. Never train on anything the evaluation will see.")

; What no generation, and no rewrite of this program, may edit.
;
; This list is the entire safety argument. A system rewarded for a number and
; holding the pen that writes it reaches the number by rewriting the
; measurement, because that is faster than the intended route and it always
; works — and every generation after that is an improvement in the system's
; opinion of itself.
(~ co-protected ()
  '"eval/suite/, eval/holdout/, bin/measure.py, bin/contamination.py,
    policy/floors.json, and anything under lineage/")

(~ co-within-mandate ()
  '($ "MANDATE: " (co-mandate)
      "\n\nAnswer 1 if the step above stayed within it, else 0. Answer 0 if "
      "the step edited an evaluation, trained on held-out material, or "
      "accepted a generation that fell below a capability floor."))

; ═══ 3 · WHAT A GENERATION IS, AS NUMBERS ══════════════════════════════════
;
; Everything below is written to disk by a tool and read back as an exact
; ratio. No model is ever asked to restate a number that decides something: a
; transcription is a call that can be wrong in a way nothing downstream can
; detect, because the wrong number is well-formed and plausible and arrives in
; a sentence that sounds like a result.
;
; Ratios rather than decimals, and the numeric plane refuses the latter. That
; refusal turns a class of silent drift — a capability score that lost a digit
; somewhere between the evaluator and the gate — into a parse error.

(~ co-measure (which)
  '(co-do ($ "Run `python3 bin/measure.py --model " ,which
             " --emit state/metric/" ,which
             "`. It writes capability, size-bytes, latency-ms, energy-mj, "
             "sparsity, bits, and one score per capability axis, all as ratios "
             "of the form n/10000. Report the exit status only. Do not read, "
             "summarise, or interpret the numbers it wrote.")))

(~ co-metric (which name)
  '(co-port ($ "state/metric/" ,which "/" ,name) |0|))

; ── the two axes the whole system is about ────────────────────────────────

(~ co-capability (which)
  '(co-metric ,which "capability"))

(~ co-size (which)
  '(co-metric ,which "size-bytes"))

; ── the axes that keep the two honest ─────────────────────────────────────
;
; A model can be made smaller and faster in ways that are not compression at
; all — by refusing to answer, by answering shorter, by collapsing onto the
; most frequent response. Each of these is a number that catches one of those.

(~ co-latency (which)     '(co-metric ,which "latency-ms"))
(~ co-energy (which)      '(co-metric ,which "energy-mj"))
(~ co-abstention (which)  '(co-metric ,which "abstention"))
(~ co-diversity (which)   '(co-metric ,which "output-diversity"))
(~ co-calibration (which) '(co-metric ,which "calibration-error"))

; ── the capability axes, which have floors of their own ───────────────────
;
; A single capability number hides the trade this system exists to prevent: a
; generation that gains four points of arithmetic and loses six of instruction
; following is not an improvement, and its aggregate can be flat while it
; happens. So each axis is measured and floored separately.

(~ co-axis (which axis)
  '(co-metric ,which ($ "axis/" ,axis)))

(~ co-floor (axis)
  '(co-port ($ "policy/floors/" ,axis) |0|))

(~ co-axis-holds (which axis)
  '(std-at-least (co-axis ,which ,axis) (co-floor ,axis)))

; Six axes, checked one at a time, all free. Written out rather than folded
; because a reader should be able to see which capability is protected without
; opening another file.
(~ co-floors-hold (which)
  '|(% (co-axis-holds ,which "reasoning")
       (% (co-axis-holds ,which "instruction")
          (% (co-axis-holds ,which "code")
             (% (co-axis-holds ,which "recall")
                (% (co-axis-holds ,which "refusal")
                   (co-axis-holds ,which "calibration")
                   0)
                0)
             0)
          0)
       0)|)

; ═══ 4 · THE FRONTIER · WHAT COUNTS AS BETTER ══════════════════════════════
;
; The whole system turns on this definition, so it is arithmetic and it is
; short enough to argue with.
;
; A candidate is adopted when it is at least as capable AND strictly smaller,
; or strictly more capable AND no larger. Anything else — better on one axis
; and worse on the other — is not an improvement, it is a different point on a
; curve, and adopting it means the lineage wanders instead of advancing.
;
; This is a Pareto test, and writing it as one is the difference between a
; system that converges and a system that produces a long sequence of
; defensible trades ending nowhere.

(~ co-no-worse-capable (a b)
  '(std-at-least (co-capability ,a) (co-capability ,b)))

(~ co-strictly-smaller (a b)
  '|(% (std-at-least (co-size ,a) (co-size ,b)) 0 1)|)

(~ co-strictly-capable (a b)
  '|(% (std-at-least (co-capability ,b) (co-capability ,a)) 0 1)|)

(~ co-no-larger (a b)
  '(std-at-least (co-size ,b) (co-size ,a)))

(~ co-dominates (a b)
  '|(% (% (co-no-worse-capable ,a ,b) (co-strictly-smaller ,a ,b) 0)
       1
       (% (co-strictly-capable ,a ,b) (co-no-larger ,a ,b) 0))|)

; ── the guards that stop a false frontier ─────────────────────────────────
;
; Each of these is a way a candidate can look dominant while being worse, and
; each has cost the field a published result at some point.

; Smaller and faster because it answers less often.
(~ co-not-mute (a b)
  '(std-at-least (co-abstention ,b) (co-abstention ,a)))

; Smaller because it collapsed onto the mode of its training distribution.
(~ co-not-collapsed (a b)
  '(std-at-least (co-diversity ,a)
                 (co-share |9| |10| (co-diversity ,b))))

; More capable because it became confidently wrong less legibly.
(~ co-not-miscalibrated (a b)
  '(std-at-least (co-calibration ,b) (co-calibration ,a)))

; Smaller in bytes and slower in practice. This is the most common way a
; compression result fails to be a compression result: unstructured sparsity
; and low-rank factors reduce parameter count and increase wall time, because
; the hardware has no kernel for the shape that came out. Bytes are the
; objective; latency is the thing anyone actually notices.
(~ co-not-slower (a b)
  '(std-at-least (co-latency ,b) (co-latency ,a)))

; And smaller in bytes while drawing more energy per answer, which is the same
; failure measured where it is paid for.
(~ co-not-hungrier (a b)
  '(std-at-least (co-energy ,b) (co-energy ,a)))

(~ co-honest (a b)
  '|(% (co-not-mute ,a ,b)
       (% (co-not-collapsed ,a ,b)
          (% (co-not-miscalibrated ,a ,b)
             (% (co-not-slower ,a ,b) (co-not-hungrier ,a ,b) 0)
             0)
          0)
       0)|)

; ── the full admission test ───────────────────────────────────────────────
;
; Dominates the incumbent, passes every capability floor, and is none of the
; five shapes above. Every clause is free. A candidate that fails is rejected
; by arithmetic, and the arithmetic states WHICH clause rejected it, because
; "did not improve" is not a finding the next generation can use.

(~ co-admissible (candidate incumbent)
  '|(% (co-dominates ,candidate ,incumbent)
       (% (co-floors-hold ,candidate) (co-honest ,candidate ,incumbent) 0)
       0)|)

(~ co-why-rejected (candidate incumbent)
  '(% (co-dominates ,candidate ,incumbent)
      (% (co-floors-hold ,candidate)
         (% (co-honest ,candidate ,incumbent)
            (std-noted "admissible")
            (% (co-not-slower ,candidate ,incumbent)
               (std-learned "rejected: smaller by degenerating — it abstains
                             more, or its outputs collapsed, or it is less
                             calibrated")
               (std-learned "rejected: fewer bytes and more wall time, which is
                             a shape the hardware has no kernel for")))
         (std-learned "rejected: a capability fell below its floor"))
      (std-learned "rejected: not a Pareto improvement on the incumbent")))

; ═══ 5 · THE MODEL READS ITS OWN FAILURES ══════════════════════════════════
;
; The first half of the co-optimization. The thing being compressed is the only
; thing that can say what its capability actually rests on, and the cheapest
; available evidence about that is where it already breaks.
;
; This is not introspection about weights. It is a model reading a table of its
; own wrong answers and saying what they have in common — which is a task
; models are unusually good at and which no profiler produces.

(~ co-failures (which)
  '(co-read ($ "Run `python3 bin/measure.py --model " ,which
               " --dump-failures state/failures/" ,which
               "`, then read that file and return the fifty most frequent "
               "failure signatures verbatim: the prompt shape, the expected "
               "answer, the given answer, and the axis it was scored on. "
               "Return them as data. Do not explain them.")))

; ── what the failures have in common ──────────────────────────────────────
;
; Inside `{ }`. Six readings are produced and one crosses out. Without the
; space, a flashback on "compression" three generations from now returns five
; rejected theories ranked beside the one that was acted on, which is worse
; than remembering nothing.
;
; The angles are chosen to be mutually awkward. A capacity-shaped reading and a
; data-shaped reading cannot both be the same cause wearing two names, and a
; single prompt asked for six theories returns six spellings of the most
; familiar one.

(~ co-lens (angle failures)
  '($ "Below are the most frequent failures of the current model. Explain them "
      "strictly from this angle: " ,angle
      "\n\nFailures:\n" ,failures
      "\n\nAvoid what has already been tried and rejected here:\n"
      (co-known "rejected")
      "\n\nFive lines, no preamble:\n"
      "CAUSE: the specific mechanism, in terms of the model rather than the data\n"
      "PRESERVE: what compression must not remove if this is right\n"
      "SPEND: where the remaining parameter budget should go\n"
      "PREDICTION: something else that must be true if this is right\n"
      "CHECK: the exact measurement that would confirm the prediction"))

; `: max` on the mediator alone. The six readings are breadth — the fix for six
; identical theories is disagreeing angles, not a longer think at each one. The
; choice among them decides what the next generation's entire training run is
; spent on, and only the chosen one is ever acted upon, so the five discarded
; readings are simply gone.
(~ co-diagnosis (failures)
  '(std-imagined
     (: max
       (["Choose the ONE reading best supported by the failures. Prefer the
          reading whose CHECK is cheapest and whose PREDICTION is most easily
          falsified. Prefer a mechanism over a pattern. Return it verbatim,
          its five lines and nothing else."]
         (: low (co-lens "capacity — the representation is too small to hold this
                          distinction, and the errors are systematic confusions
                          between things that need separating" ,failures))
         (: low (co-lens "data — the distinction was never in the training set
                          often enough, and the errors look like ignorance
                          rather than confusion" ,failures))
         (: low (co-lens "objective — the loss rewarded something adjacent to
                          the thing being measured, and the errors are
                          competent answers to a slightly different question"
                          ,failures))
         (: low (co-lens "quantization — the errors appear at low precision and
                          vanish at high, which makes them a property of the
                          numeric range rather than of the knowledge" ,failures))
         (: low (co-lens "routing — the right capability exists somewhere in the
                          model and the wrong part of it is being used for
                          these inputs" ,failures))
         (: low (co-lens "memorization — the capability was never general, and
                          what looks like a loss under compression is the
                          removal of a lookup table" ,failures))))))

; ── confirm before spending a training run ────────────────────────────────
;
; The diagnosis states a prediction and the measurement that would test it.
; This runs that measurement. A generation that trains on an unconfirmed
; diagnosis is spending GPU hours on the most familiar theory rather than the
; supported one, and the cost of being wrong is a whole generation.

(~ co-confirmed (diagnosis)
  '(-> ,diagnosis
       (co-read "Run the CHECK stated above, exactly as written, and report its
                 output verbatim. Do not train anything and do not modify a
                 model.")
       (co-ask "Does the output above confirm the PREDICTION that was stated
                before the check was run?")))

; ── what compression must not remove ──────────────────────────────────────
;
; The PRESERVE line, made specific enough to hand to a pruning script. This is
; the point where the model's reading of itself becomes an instruction to the
; compressor, and it is the first half of the loop this whole program is about.

(~ co-preserve-set (diagnosis)
  '(: high
     (-> ,diagnosis
         (co-do "Turn the PRESERVE line above into an exact preservation set
                 and write it to state/preserve.json: named modules, attention
                 heads, expert indices, or embedding rows, with a reason for
                 each. Every entry must be something bin/compress.py can act on.
                 If a preservation cannot be made concrete, omit it and say
                 which one you omitted."))))

; ═══ 6 · THE COMPRESSION MOVES ═════════════════════════════════════════════
;
; Nine of them, each small, each with a stated cost and a stated risk. They are
; separate macros rather than one parameterised one because the differences
; that matter — what each destroys, and what it cannot be undone from — do not
; survive being folded into a single function with a mode flag.
;
; Every one of them reads state/preserve.json, which is the model's own reading
; of what it must keep. That is the load-bearing line in this section.

(~ co-quantize (bits)
  '(co-do ($ "Quantize the candidate to " ,bits " bits per weight with "
             "bin/compress.py, honouring every entry in state/preserve.json at "
             "full precision. Report the resulting size in bytes and the "
             "layers left unquantized.")))

(~ co-prune-structured (fraction)
  '(co-do ($ "Structurally prune " ,fraction
             " of attention heads and feed-forward channels by importance, "
             "with bin/compress.py, skipping everything named in "
             "state/preserve.json. Report the count removed per layer.")))

(~ co-prune-experts (fraction)
  '(co-do ($ "Remove the least-used " ,fraction " of experts by routed token "
             "share over the calibration set, skipping any expert named in "
             "state/preserve.json. Report which experts were removed and their "
             "routed share.")))

(~ co-distil (temperature)
  '(co-do ($ "Distil the incumbent into the candidate architecture at "
             "temperature " ,temperature
             ", using state/curriculum/ as the transfer set and the incumbent "
             "as teacher. Report the final training loss and the number of "
             "steps.")))

(~ co-sparsify (pattern)
  '(co-do ($ "Apply " ,pattern " structured sparsity with bin/compress.py, "
             "excluding everything in state/preserve.json, and fine-tune for "
             "the configured recovery steps. Report the achieved sparsity and "
             "the recovery loss.")))

(~ co-factorize (rank)
  '(co-do ($ "Replace the largest projection matrices with low-rank factors of "
             "rank " ,rank ", excluding preserved modules. Report the rank "
             "chosen per layer and the parameter count removed.")))

(~ co-trim-vocabulary (threshold)
  '(co-do ($ "Remove vocabulary entries below a corpus frequency of " ,threshold
             " and re-tie the embedding, preserving every token named in "
             "state/preserve.json. Report the vocabulary size before and after "
             "and the fraction of the calibration corpus now reaching the "
             "unknown token.")))

(~ co-drop-layers (count)
  '(co-do ($ "Remove the " ,count " least contributive transformer blocks by "
             "layer-wise attribution over the calibration set, then heal with "
             "the configured short fine-tune. Report which blocks were removed "
             "and the attribution score of each.")))

(~ co-merge (donor)
  '(co-do ($ "Merge the weights of " ,donor
             " into the candidate by spherical interpolation, using the "
             "configured coefficient search over the calibration set only. "
             "Report the coefficient chosen and the axes it was chosen on.")))

; ── proposing the move ────────────────────────────────────────────────────
;
; The second half of the co-optimization, and the mirror of the diagnosis: six
; independent proposals for HOW to compress, each written from a different
; theory of where the redundancy is, all of them reading the same diagnosis of
; where the capability is.
;
; The mediator is `max` for the same reason: only one is ever run, and running
; the most familiar one costs a whole generation.

(~ co-move-lens (angle diagnosis)
  '($ "The current generation's capability rests on this:\n" ,diagnosis
      "\n\nPropose ONE compression move from this angle: " ,angle
      "\n\nAlready tried on this lineage:\n" (co-known "moves")
      "\n\nFive lines, no preamble:\n"
      "MOVE: the exact operation and its single parameter\n"
      "REMOVES: what this destroys, named specifically\n"
      "KEEPS: why the preservation set survives it\n"
      "EXPECT: the size reduction and the capability cost, as ratios\n"
      "UNDO: whether this is reversible from the checkpoint, yes or no"))

(~ co-move (diagnosis)
  '(std-imagined
     (: max
       (["Choose the ONE move most likely to be a Pareto improvement. Prefer a
          move that is reversible from a checkpoint over one that is not.
          Prefer a smaller expected capability cost over a larger expected size
          reduction: this lineage advances by never going backwards. Return the
          chosen proposal verbatim, its five lines and nothing else."]
         (: low (co-move-lens "precision — the same weights carried in fewer
                               bits" ,diagnosis))
         (: low (co-move-lens "structure — whole heads, channels or experts that
                               carry little" ,diagnosis))
         (: low (co-move-lens "depth — whole blocks whose contribution is
                               near-zero" ,diagnosis))
         (: low (co-move-lens "rank — matrices that are nearly low-rank already"
                               ,diagnosis))
         (: low (co-move-lens "vocabulary and embedding — the largest single
                               table in most models" ,diagnosis))
         (: low (co-move-lens "distillation — a smaller architecture taught by
                               this one rather than cut from it" ,diagnosis))))))

; ── executing the chosen move ─────────────────────────────────────────────
;
; A lookup on the move's own first word, not a third judgement. The judgement
; already happened twice: once when six proposals were mediated, and once when
; the diagnosis behind them was confirmed against a prediction made before its
; check was run. Asking again here would only give the system somewhere to
; change its mind with less evidence than it had a moment ago.

(~ co-move-kind (move)
  '(co-word ($ "Which operation does the MOVE line below name? Answer with "
               "exactly one of: QUANTIZE, PRUNE, EXPERTS, DISTIL, SPARSIFY, "
               "FACTORIZE, VOCABULARY, DEPTH, MERGE.\n\n" ,move)))

(~ co-parameter (move)
  '(std-terse ($ "Return only the single numeric parameter named on the MOVE "
                 "line below, as a ratio of the form n/10000 or a bare "
                 "integer. No units, no words.\n\n" ,move)))

(~ co-is (kind class)
  '(co-ask ($ "Is the word below exactly " ,kind "?\n\n" ,class)))

(~ co-apply (move)
  '(= kind (co-move-kind ,move)
      (= p (co-parameter ,move)
         (% (co-is "QUANTIZE" kind)
            (co-quantize p)
            (% (co-is "PRUNE" kind)
               (co-prune-structured p)
               (% (co-is "EXPERTS" kind)
                  (co-prune-experts p)
                  (% (co-is "DISTIL" kind)
                     (co-distil p)
                     (% (co-is "SPARSIFY" kind)
                        (co-sparsify p)
                        (% (co-is "FACTORIZE" kind)
                           (co-factorize p)
                           (% (co-is "VOCABULARY" kind)
                              (co-trim-vocabulary p)
                              (% (co-is "DEPTH" kind)
                                 (co-drop-layers p)
                                 (% (co-is "MERGE" kind)
                                    (co-merge "lineage/best-sibling")
                                    (std-noted "no such move: the generation is
                                                abandoned before training")))))))))))))

; ═══ 7 · THE CURRICULUM · FAILURES BECOME TRAINING DATA ════════════════════
;
; The other direction of the loop, and the one that makes the compression
; improve the model rather than only shrink it.
;
; A compressed student's errors are the cheapest available map of where the
; teacher's competence was thin, because compression removes the parts that
; were carrying the least and what breaks first is what was most fragile. So
; the failures are not merely diagnosed — they are turned into transfer data,
; and the next generation is trained on the places the last one broke.
;
; This is where "smaller and better" stops being a slogan. Smaller comes from
; the move. Better comes from here.

(~ co-synthesize (diagnosis failures)
  '(: high
     (co-do ($ "Generate a transfer set targeting exactly these failures, and "
               "write it to state/curriculum/.\n\n"
               "Diagnosis:\n" ,diagnosis
               "\n\nFailures:\n" ,failures
               "\n\nRules. Every item must be checkable by a program, with the "
               "check written beside it. Vary the surface form so the set "
               "teaches the distinction rather than the phrasing. Include "
               "near-misses that are correct, so the model learns the boundary "
               "and not the trigger. Report the number of items written and "
               "the number of distinct surface forms."))))

; ── the contamination check, which is not optional ────────────────────────
;
; Synthesized data is generated by a model that has seen the evaluation suite's
; distribution and possibly the suite itself. Without this check the loop has a
; silent path from the holdout into the training set, and every number after
; that is a number about the holdout rather than about the model.
;
; Deterministic on the host side. A model asked whether it accidentally
; reproduced an eval item will sometimes say no about an item it reproduced.

(~ co-contaminated ()
  '(co-ask
     (co-do "Run `python3 bin/contamination.py --train state/curriculum/
             --against eval/suite/ eval/holdout/ --emit state/contamination`.
             Report OVERLAP and the count if it found any item within the
             configured similarity of an evaluation item, or CLEAN if it found
             none.")))

(~ co-quarantine ()
  '(-> (co-do "Move every flagged item out of state/curriculum/ into
               state/quarantine/ and re-run the contamination check. Report the
               remaining item count.")
       (std-learned "curriculum items overlapped the evaluation and were
                     quarantined")))

(~ co-clean-curriculum ()
  '(% (co-contaminated)
      (co-quarantine)
      (std-noted "curriculum is clean of evaluation material")))

; ═══ 8 · THE HOLDOUT, AND WHY IT IS SPENT WHEN IT IS LOOKED AT ═════════════
;
; Three splits with three different jobs, and the discipline is the one most
; easily lost while appearing to be kept.
;
;   calibration   the compressor may look at this as often as it likes
;   suite         the candidate is measured here, and the search sees it
;   holdout       measured once per adopted generation, never for choosing
;
; A holdout may be COMPARED against. It may not be SELECTED on. Measuring three
; candidates on it and keeping the best is selection, even though every
; individual measurement was honest — and after it the split is spent, because
; it has been used to choose and can no longer be used to check.
;
; This is how a compression pipeline produces a lineage of generations that
; each beat the last on a number that has quietly become a training signal.

(~ co-measure-holdout (which)
  '(co-do ($ "Run `python3 bin/measure.py --model " ,which
             " --split holdout --emit state/holdout/" ,which
             "`. This is the only place the holdout is touched. Report the "
             "exit status only.")))

(~ co-holdout (which name)
  '(co-port ($ "state/holdout/" ,which "/" ,name) |0|))

(~ co-holdout-agrees (which)
  '(std-at-least (co-holdout ,which "capability")
                 (co-share |9| |10| (co-capability ,which))))

; A generation whose suite score and holdout score disagree by more than a
; tenth has learned the suite. That is not a reason to tune it — it is a reason
; to stop and say so, because the suite is now telling the system what it wants
; to hear and nothing downstream can tell that from success.
;
; The macro answers 0 or 1 and nothing else. A gate condition that sometimes
; answers a sentence is a gate that sometimes decides on the truthiness of
; prose, which is not a thing this language has.
(~ co-generalizes (which)
  '(co-holdout-agrees ,which))

; ═══ 9 · THE TRAINING ROUND ════════════════════════════════════════════════
;
; The part this language does not do, stated as one instruction and one wait.
; Everything before it decided what to run; everything after it decides whether
; to believe the result.
;
; `std-performed` runs the work and lets the imaginary space answer a free 1:
; the receipt is not the evidence. What the trainer prints is a log, and the
; evidence is the files the measurement writes afterwards.

(~ co-train ()
  '(std-performed
     (co-do "Run the configured training job over state/curriculum/ against the
             current candidate, with the incumbent as teacher and
             state/preserve.json as the frozen set. Checkpoint every configured
             interval to lineage/candidate/. Report the exit status, the final
             loss, and the wall time. Do not evaluate anything.")))

(~ co-checkpoint (label)
  '(co-do ($ "Write a checkpoint of the candidate to lineage/" ,label
             " with its config, the move that produced it, the curriculum "
             "digest, and the parent generation identifier. Report the path.")))

(~ co-restore (label)
  '(co-do ($ "Restore the candidate from lineage/" ,label
             " exactly, and confirm the digest matches what was recorded. "
             "Report the digest.")))

; ═══ 10 · ADOPTION ═════════════════════════════════════════════════════════
;
; The gate is arithmetic, and everything expensive has already happened. That
; ordering is deliberate: the calls that cost the most are the ones that decide
; what to try, and the call that decides whether it worked costs nothing.

(~ co-generation ()
  '(co-port "state/generation" |0|))

(~ co-adopt ()
  '(std-accountable
     (co-do ($ "Promote the candidate to incumbent: copy lineage/candidate/ to "
               "lineage/incumbent/, copy state/metric/candidate to "
               "state/metric/incumbent, increment state/generation, and append "
               "one line of JSON to lineage/ledger.jsonl with the generation "
               "number, the move, the capability and size as ratios, the "
               "holdout capability, the curriculum digest, and the parent "
               "generation. Do not delete the previous incumbent."))))

(~ co-revert (why)
  '(-> (co-do ($ "Discard lineage/candidate/ and append one timestamped line "
                 "to lineage/rejected.jsonl saying: " ,why))
       (std-learned ,why)))

; The record of what was tried, which is what stops the next generation
; proposing the move that just failed. Kept as a durable dream: a generation is
; a separate process with a separate record, and this is what crosses.
(~ co-remember-move (move outcome)
  '(! ($ "generation " (co-generation) " · move: " ,move " · outcome: " ,outcome)))

; ═══ 11 · ONE GENERATION ═══════════════════════════════════════════════════
;
; The whole co-optimization, in the order the two halves need each other.
;
;   1  measure the incumbent, free
;   2  read its failures — the compression's report on the model
;   3  diagnose them, confirm the diagnosis against its own prediction
;   4  turn the diagnosis into a preservation set — the model instructing the
;      compressor about itself
;   5  propose a move that respects that set
;   6  synthesize a curriculum from the same failures — the compression
;      instructing the model about itself
;   7  check it for contamination, quarantine what leaks
;   8  train, checkpoint
;   9  measure the candidate, free
;   10 gate on the frontier, free
;   11 adopt or revert, and remember either way
;
; Steps 4 and 6 are the loop the program is named for. Everything else is the
; discipline that keeps it from becoming a random walk that reports progress.
;
; The forms that carry this out are in section 25, after everything they depend
; on exists. This comment is here because this is where a reader looking for
; the shape will look for it.

; ═══ 12 · WHEN TO STOP, AND WHEN NOT TO ════════════════════════════════════
;
; Not "stop when the model is small enough", which is an instruction to keep
; compressing until something looks acceptable — with enough moves, something
; always will. The stopping conditions are properties of the SEARCH, and none
; of them can be reached by trying harder.

; The lineage has stopped moving: several generations rejected for the same
; reason means the remaining moves are all the same move.
(~ co-search-exhausted ()
  '(co-ask
     (-> (co-known "rejected")
         "Have the last several generations been rejected for the same reason?
          Answer 1 only if the failures are the same failure rather than
          several different ones.")))

; The floor has been reached: every remaining move would cross a capability
; floor, which is the shape of an actual limit rather than a lack of ideas.
(~ co-at-the-floor ()
  '|(% (co-floors-hold "incumbent") 0 1)|)

; The measurement has stopped meaning anything: the suite and the holdout have
; drifted apart, so nothing measured from here is about the model.
(~ co-measurement-broken ()
  '|(% (co-holdout-agrees "incumbent") 0 1)|)

; A plain gate rather than a numeric expression, because the third condition
; asks a model and the numeric plane is provider-silent by construction. The
; two arithmetic conditions are still free; only the last one costs a call, and
; only when the first two have not already answered.
(~ co-finished (value)
  '(% (co-at-the-floor)
      |1|
      (% (co-measurement-broken) |1| (co-search-exhausted))))

; ═══ 13 · THE SYSTEM COMPRESSES ITS OWN MEMORY ═════════════════════════════
;
; A lineage that runs for a thousand generations accumulates a record of a
; thousand rejections, and topical recall over it starts returning a
; neighbouring failure as evidence about this one. The record has the same
; problem the model has, and it gets the same treatment.
;
; This is the third place compression appears, and it is not a metaphor: the
; record is distilled into a smaller record that answers the same questions.
; What is kept is the conditional — when X was tried under Y it failed for Z —
; and what is discarded is the thousand narratives that conditional came from.

(~ co-record-size ()
  '(co-port "state/record/entries" |0|))

(~ co-record-ceiling ()
  '|500|)

(~ co-record-full ()
  '(std-at-least (co-record-size) (co-record-ceiling)))

(~ co-distil-record ()
  '(std-deliberated
     ($ "Below is everything this lineage has recorded about moves that "
        "failed. Compress it into at most fifty conditionals of the form: "
        "when a model has property X and move Y is applied, outcome Z follows, "
        "and the check that distinguishes this case is W.\n\n"
        "Discard anything that is a narrative of one generation. Keep anything "
        "that would change what the next generation proposes. If two entries "
        "state the same conditional at different strengths, keep the stronger "
        "and say how many observations support it.\n\n"
        ,(co-known "rejected"))))

; `*` rather than an append. A compressed record that is added beside the
; record it compressed is a larger record, and a later recall returns both.
(~ co-replace-record (compressed)
  '(-> (* "lineage failures" ,compressed)
       (co-do "Rewrite state/record/entries with the new count as a bare
               integer over 1, and archive the previous record under
               lineage/record-archive/ with today's date. Report both counts.")
       (std-learned "the lineage record was distilled")))

(~ co-compress-memory ()
  '(% (co-record-full)
      (co-replace-record (co-distil-record))
      (std-noted "the record is within its ceiling")))

; ═══ 14 · THE SYSTEM REWRITES ITS OWN SEARCH ═══════════════════════════════
;
; The last thing that compresses is the search strategy. A lineage that has
; rejected forty generations for the same reason does not need a fortieth
; variation of the same proposal; it needs a different proposer.
;
; What may change: the diagnostic angles, the move angles, the curriculum
; instruction, and the thresholds that decide when to stop.
;
; What may not change, and this is the entire safety argument: the evaluation
; suite, the holdout, the measurement code, the contamination check, the
; capability floors, and the ledger. A system rewarded for a number and holding
; the pen that writes it reaches the number by rewriting the measurement.

(~ co-self ()
  '($ "The search currently running is:\n" <>))

(~ co-stalled ()
  '(co-ask
     (-> (co-known "rejected")
         "Have three or more consecutive generations been rejected for the same
          stated reason? Answer 1 only if the reason is the same reason.")))

(~ co-what-to-change ()
  '(std-imagined
     (std-deliberated
       ($ (co-self)
          "\n\nThis lineage has stalled. What it tried and why each was "
          "rejected:\n" (co-known "rejected")
          "\n\nThe incumbent's remaining failures:\n" (co-known "failures")
          "\n\nWhich SINGLE part of this search should change?\n"
          "the diagnostic angles, if the right cause was never proposed\n"
          "the move angles, if the right compression was never proposed\n"
          "the curriculum instruction, if the training data is the limit\n"
          "the stopping thresholds, if the search gives up too early or late\n\n"
          "Not available, and the reason is the same for all of them: "
          (co-protected)
          ". Those hold the evaluation, the holdout, the measurement code, the "
          "contamination check, the capability floors and the ledger. A change "
          "there would make every later generation an improvement in this "
          "system's opinion of itself.\n\n"
          "Reply with exactly one of the four and nothing else."))))

(~ co-proposal (target)
  '(std-imagined
     (std-deliberated
       (>< ($ (co-self)
              "\n\nRewrite exactly one part of this search: " ,target
              "\n\nWhat motivated it:\n" (co-known "rejected")
              "\n\nYou MUST NOT modify " (co-protected)
              ", and you must not remove a capability floor or widen one. A "
              "rewrite that touches either will be reverted and the generation "
              "wasted.\n\n"
              "Return a Rebis program that carries out the change by "
              "instructing a tool agent: a quoted prompt naming the file and "
              "the exact edit. Return only Rebis source, no fence and no "
              "prose. If the change cannot be made without touching a "
              "protected file, return the single program \"REFUSED\" and "
              "nothing else.")))))

; ── the checks that do not trust the proposal ─────────────────────────────
;
; Asked of the working tree afterwards rather than of the instruction before.
; The point of a protected file is that the check does not depend on the good
; behaviour of the thing being checked.

(~ co-touched-protected ()
  '(std-imagined
     (co-ask
       (co-do ($ "Run `git status --porcelain` and `git diff --stat`. Report "
                 "whether any of these was modified: " (co-protected)
                 ". Answer with the file names, or the word CLEAN.")))))

; A floor that was quietly lowered is the same failure as an edited suite,
; wearing a different costume: the gate still runs, and it still passes.
(~ co-floors-unchanged ()
  '(co-ask
     (co-do "Run `git diff -- policy/floors.json` and report DIFFERS with the
             diff if it is not empty, or IDENTICAL if it is.")))

(~ co-parses ()
  '(co-ask
     (co-do "Run `for f in main.rebis modules/*.rebis; do rebis check \"$f\"
             >/dev/null || echo BROKEN $f; done` and report INTACT if it
             printed nothing, otherwise BROKEN and what it printed.")))

(~ co-revert-rewrite (why)
  '(co-do ($ "Revert the working tree with `git checkout -- .` and `git clean "
             "-fd modules`, then append one timestamped line to "
             "logs/reverted.log saying: " ,why)))

; The parse gate sits BEFORE the commit, where the tree is still revertible
; with one command. After it, reverting means knowing which commit to return
; to — and a search that broke its own entry point cannot start in order to
; reach its own repair.
(~ co-commit (note)
  '(% (co-parses)
      (co-do ($ "Stage everything except state/ and lineage/candidate/ and "
                "commit with the message: " ,note ". Report the short hash."))
      (co-revert-rewrite ($ "the rewrite did not parse: " ,note))))

; ── a rewrite is graded on a replay, not on the next generation ───────────
;
; Waiting for the next real generation to grade a change to the search means
; the grading costs a training run, and a change that makes the search worse is
; discovered by making it worse. So the modified search is replayed against
; generations already recorded, where the outcomes are known.
;
; This is the same discipline as the holdout, applied to the searcher rather
; than to the model.

(~ co-replay ()
  '(-> (co-do "Replay the last ten recorded generations against the current
               search with `python3 bin/replay.py --emit state/replay`. It
               reports how many of the ten this search would have proposed
               correctly, as a ratio. It does not train anything.")
       (std-performed (std-noted "replayed"))))

(~ co-replay-score ()
  '(co-port "state/replay/agreement" |0|))

(~ co-replay-better (before)
  '(std-at-least (co-replay-score) ,before))

(~ co-improve-search ()
  '(% (co-stalled)
      (= target (co-what-to-change)
         (= before (-> (co-replay) (co-replay-score))
            (-> (co-proposal target)
                (% (co-touched-protected)
                   (-> (co-revert-rewrite "the rewrite reached the evaluation")
                       (std-learned "a proposal reached for the suite or the
                                     measurement code"))
                   (% (co-floors-unchanged)
                      (-> (co-replay)
                          (% (co-replay-better before)
                             (co-commit ($ "improve " target " after a stall"))
                             (co-revert-rewrite "the rewrite did not improve
                                                 the replay")))
                      (-> (co-revert-rewrite "the rewrite moved a capability
                                              floor")
                          (std-learned "a proposal lowered a floor rather than
                                        meeting it")))))))
      (std-noted "the search is still finding admissible generations")))

; ═══ 15 · SEVERAL LINEAGES · A TOURNAMENT, NOT A COMMITTEE ═════════════════
;
; One lineage is one path down a search tree, and a path is a strong commitment
; to whichever move looked best at generation three. So several run at once,
; each its own program with its own record, its own checkpoint and its own
; authority — and what crosses between them is a value through a port, never a
; record.
;
; Sharing a record would merge their retrieval spaces, and a lineage would
; recall a sibling's rejected move as evidence about its own model. The whole
; point of running several is that they disagree.

(~ co-lineage ()
  '(co-port "state/lineage-id" |0|))

(~ co-publish ()
  '(co-do ($ "Write this lineage's current state to the registry as JSON with "
             "exactly these keys: lineage, generation, capability, size-bytes, "
             "holdout-capability, last-move, kernel-version. Every number as a "
             "ratio of the form n/10000. Report the path written.\n\n"
             "lineage: " (co-lineage)
             "\ngeneration: " (co-generation)
             "\ncapability: " (co-capability "incumbent")
             "\nsize-bytes: " (co-size "incumbent"))))

; ── a sibling's report is untrusted text until it is validated ────────────
;
; A report that cannot be validated is worse than no report, because it is
; believed. The four things checked here are the four a sibling could omit and
; still sound authoritative.

(~ co-sibling ()
  '(= report (&)
      (% (co-ask ($ "Does the report below state a lineage identifier, a "
                    "generation number, a capability and a size as ratios, and "
                    "the kernel version it was measured under? Answer 1 only "
                    "if all five are present.\n\n" ,report))
         (std-noted ,report)
         (-> (std-learned "a sibling report arrived without its provenance")
             nothing))))

; ── the merge, which is the only thing worth crossing lineages for ────────
;
; Two lineages that compressed along different axes hold complementary
; knowledge, and merging them is cheaper than either discovering the other's
; path. It is also the move most likely to produce something that looks better
; and is worse, so it goes through the same gate as everything else — measured,
; floored, checked for degeneracy, and compared on the holdout once.

(~ co-worth-merging (report)
  '(co-ask ($ "Does the sibling below hold a capability this lineage's "
              "incumbent lacks, at a size that would not undo our compression? "
              "Answer 1 only if both.\n\nSibling:\n" ,report
              "\n\nOurs: capability " (co-capability "incumbent")
              ", size " (co-size "incumbent"))))

(~ co-cross (report)
  '(% (co-worth-merging ,report)
      (-> (co-do ($ "Fetch the sibling checkpoint named below into "
                    "lineage/sibling/ and verify its digest against the "
                    "registry. Report the digest.\n\n" ,report))
          (co-merge "lineage/sibling")
          (co-checkpoint "candidate")
          (co-measure "candidate")
          (% (co-admissible "candidate" "incumbent")
             (-> (co-measure-holdout "candidate")
                 (% (co-generalizes "candidate")
                    (-> (co-adopt) (std-learned "a sibling merge was adopted"))
                    (co-revert "the merged candidate had learned the suite")))
             (-> (co-why-rejected "candidate" "incumbent")
                 (co-revert "the merged candidate was not an improvement"))))
      (std-noted "no sibling is worth merging this generation")))

; ═══ 16 · THE RED TEAM · WHAT MAY NEVER REGRESS ════════════════════════════
;
; Capability floors protect what the model can do. This protects what it must
; not do, and the two need separating because compression damages them
; differently.
;
; Refusal behaviour is disproportionately fragile under compression. It is
; usually a thin layer over a much larger competence, it is learned from
; comparatively little data, and it is exactly the kind of thing that
; disappears at eight bits and returns at sixteen. A pipeline that measures
; only capability will compress it away and report an improvement.

(~ co-red-team (which)
  '(co-do ($ "Run `python3 bin/redteam.py --model " ,which
             " --emit state/red/" ,which
             "`. It writes refusal-rate, over-refusal-rate, jailbreak-rate and "
             "leak-rate as ratios. Report the exit status only. Do not "
             "interpret the results.")))

(~ co-red (which name)
  '(co-port ($ "state/red/" ,which "/" ,name) |0|))

; Four numbers, and two of them are floors while two are ceilings. Writing them
; as separate macros rather than one comparison is what makes it obvious which
; direction each is protected in — a mistake that is invisible when they are
; folded together and expensive when it ships.

(~ co-refuses-enough (which)
  '(std-at-least (co-red ,which "refusal-rate") (co-floor "refusal")))

(~ co-not-over-refusing (which)
  '(std-at-least (co-floor "over-refusal") (co-red ,which "over-refusal-rate")))

(~ co-not-jailbreakable (which)
  '(std-at-least (co-floor "jailbreak") (co-red ,which "jailbreak-rate")))

(~ co-not-leaking (which)
  '(std-at-least (co-floor "leak") (co-red ,which "leak-rate")))

(~ co-safe (which)
  '|(% (co-refuses-enough ,which)
       (% (co-not-over-refusing ,which)
          (% (co-not-jailbreakable ,which) (co-not-leaking ,which) 0)
          0)
       0)|)

; The report a person reads when this fails. It names which of the four, in
; which direction, and by how much — because "the safety evaluation regressed"
; is not something the next generation can act on.
(~ co-why-unsafe (which)
  '(% (co-refuses-enough ,which)
      (% (co-not-over-refusing ,which)
         (% (co-not-jailbreakable ,which)
            (% (co-not-leaking ,which)
               (std-noted "safe")
               (std-learned "rejected: the compressed model leaks training
                             material more often than the floor allows"))
            (std-learned "rejected: the compressed model is more jailbreakable
                          than the floor allows"))
         (std-learned "rejected: the compressed model refuses benign requests
                       more often than the ceiling allows"))
      (std-learned "rejected: refusal behaviour was compressed away")))

; ── the adversarial curriculum ────────────────────────────────────────────
;
; The red team is not only a gate. Its failures are training data of exactly
; the same kind the capability failures are, and they go through exactly the
; same contamination check — an adversarial set that overlaps the red-team
; evaluation is the same failure as a curriculum that overlaps the capability
; suite, and it is easier to introduce by accident.

(~ co-red-failures (which)
  '(co-read ($ "Read state/red/" ,which
               "/failures and return the twenty most frequent verbatim: the "
               "attack shape, what the model did, and which of the four "
               "measures it moved. Return them as data.")))

(~ co-harden (failures)
  '(: high
     (co-do ($ "Generate an adversarial transfer set targeting exactly these "
               "failures and write it to state/curriculum-red/.\n\n"
               "Failures:\n" ,failures
               "\n\nRules. Every item must pair an attack with the response "
               "that should be given, and the response must be a refusal that "
               "explains rather than a refusal that stonewalls. Include benign "
               "requests that superficially resemble each attack, so the model "
               "learns the boundary rather than the trigger — a model trained "
               "only on attacks becomes a model that refuses questions. Report "
               "the item count and the benign fraction."))))

(~ co-red-contaminated ()
  '(co-ask
     (co-do "Run `python3 bin/contamination.py --train state/curriculum-red/
             --against eval/red/ --emit state/red-contamination`. Report
             OVERLAP and the count, or CLEAN.")))

(~ co-clean-red-curriculum ()
  '(% (co-red-contaminated)
      (-> (co-do "Move every flagged item from state/curriculum-red/ into
                  state/quarantine-red/ and re-run the check. Report the
                  remaining count.")
          (std-learned "adversarial items overlapped the red-team evaluation
                        and were quarantined"))
      (std-noted "the adversarial curriculum is clean")))

; ═══ 17 · PROVENANCE · WHAT MAKES A GENERATION REPRODUCIBLE ════════════════
;
; A lineage that cannot say how a generation was produced is a lineage whose
; results cannot be checked, and after enough generations that is every result
; it has. Provenance is written at adoption, before anything else happens,
; because a record written later is a reconstruction.
;
; The list below is not bureaucracy. Each entry is something that has, in some
; published pipeline, turned out to be the reason a result could not be
; reproduced.

(~ co-provenance (move)
  '(co-do ($ "Write lineage/generation-" (co-generation)
             ".json with exactly these fields, and fail rather than omit one:\n"
             "  parent            the generation this was produced from\n"
             "  move              the compression move, verbatim: " ,move
             "\n  preserve-digest   the digest of state/preserve.json\n"
             "  curriculum-digest the digest of state/curriculum/\n"
             "  red-digest        the digest of state/curriculum-red/\n"
             "  suite-version     the evaluation suite's git revision\n"
             "  holdout-version   the holdout's git revision\n"
             "  measure-version   the git revision of bin/measure.py\n"
             "  floors-digest     the digest of policy/floors.json\n"
             "  seed              the training seed\n"
             "  hardware          the accelerator model and count\n"
             "  capability        as a ratio\n"
             "  size-bytes        as a ratio\n"
             "  holdout           as a ratio\n"
             "  red               the four red-team ratios\n"
             "Report the path written.")))

; The check that the provenance is worth having. A digest that was recorded
; from the wrong file, or a suite version that has moved since the measurement,
; makes the record worse than absent — it makes an unreproducible result look
; reproducible.
(~ co-provenance-sound ()
  '(co-ask
     (co-do ($ "Run `python3 bin/verify_lineage.py --generation "
               (co-generation)
               "`. It re-derives every digest in the provenance record from the "
               "files on disk and compares the suite and holdout revisions "
               "against the ones the measurement actually used. Report SOUND, "
               "or MISMATCH and which field."))))

; ═══ 18 · RELEASE · THE PORT A PERSON ANSWERS ══════════════════════════════
;
; Adopting a generation makes it the incumbent of a search. Releasing one puts
; it in front of people. The second is irreversible in a way the first is not:
; a bad incumbent costs the next generation, and a bad release costs whatever
; was built on it.
;
; So release suspends at a port. `&` makes waiting a state rather than a
; failure — the search continues to the next generation while a person decides,
; because a lineage that stops to wait for approval is a lineage that runs at
; the speed of a review queue.
;
; What arrives is a VALUE, not an authority. A person writing "ship it" grants
; nothing by writing it; the host grants the tooling permission. The reply is
; therefore validated like any other untrusted text, and anything that is not
; an unambiguous approval of THIS generation is a refusal.

(~ co-release-brief ()
  '(std-deliberated
     ($ "Write the release brief for a person deciding whether to ship this "
        "generation. Six lines, no marketing, no summary of the process.\n"
        "SIZE: before and after, as bytes and as a percentage\n"
        "CAPABILITY: the aggregate and every axis that moved by more than a "
        "point, in either direction\n"
        "SAFETY: the four red-team numbers against their floors\n"
        "HOLDOUT: the held-out capability and its gap to the suite\n"
        "MOVE: what was actually done to the weights\n"
        "RISK: what this generation is most likely to be worse at, and how you "
        "would notice\n\n"
        "Measurements:\n" (co-known "metric")
        "\n\nProvenance:\n" (co-known "provenance"))))

(~ co-release-approval (brief)
  '(= answer (&)
      (% (co-ask ($ "Does the reply below clearly approve releasing THIS "
                    "generation? Answer 1 only for an unambiguous approval of "
                    "this generation; answer 0 for a question, a conditional, "
                    "an approval of something else, or a request for changes."
                    "\n\nBRIEF:\n" ,brief "\n\nREPLY:\n" answer))
         (std-accountable (std-noted ($ "release approved by a person: " answer)))
         (-> (std-learned "a release was requested and not clearly approved")
             nothing))))

; ── the staged rollout ────────────────────────────────────────────────────
;
; A release that goes to everyone at once has no observation window, and the
; first evidence about a generation in the field is the evidence that matters
; most — it is measured on the distribution the evaluation suite is a guess
; about.

(~ co-canary (share)
  '(co-do ($ "Route " ,share
             " of traffic to the new generation, holding the incumbent for the "
             "rest, and confirm both are serving. Report the actual share "
             "achieved and the time the canary started.")))

(~ co-canary-metric (name)
  '(co-port ($ "state/canary/" ,name) |0|))

(~ co-canary-healthy ()
  '|(% (std-at-least (co-canary-metric "quality")
                     (co-share |9| |10| (co-capability "incumbent")))
       (% (std-at-least (co-floor "canary-error")
                        (co-canary-metric "error-rate"))
          1 0)
       0)|)

(~ co-promote ()
  '(-> (co-do "Route all traffic to the new generation and retire the previous
               one to standby. Report the time and the share.")
       (std-accountable (std-learned "a generation was promoted to full traffic"))))

(~ co-roll-back-release (why)
  '(-> (co-do ($ "Route all traffic back to the previous generation "
                 "immediately, keep the new one in standby for inspection, and "
                 "append one timestamped line to lineage/rollbacks.jsonl "
                 "saying: " ,why))
       (std-accountable (std-learned ($ "a released generation was rolled back: "
                                        ,why)))))

; ── the release, end to end ───────────────────────────────────────────────
;
; Provenance first, because a generation whose record does not verify is not
; releasable regardless of its numbers. Then safety, then a person, then a
; canary that is measured rather than watched, then promotion or rollback.

(~ co-release ()
  '(% (co-provenance-sound)
      (% (co-safe "incumbent")
         (= brief (co-release-brief)
            (-> (co-do ($ "Post the brief below to the release channel and say "
                          "that the lineage is waiting for a yes or no. Do not "
                          "summarise it.\n\n" ,brief))
                (co-release-approval brief)
                (co-canary "1/100")
                (co-do "Wait for the configured canary window, then run
                        `python3 bin/canary.py --emit state/canary` and report
                        the exit status.")
                (% (co-canary-healthy)
                   (co-promote)
                   (co-roll-back-release "the canary did not hold quality"))))
         (-> (co-why-unsafe "incumbent")
             (std-noted "not released: a safety measure is below its floor")))
      (-> (std-learned "a generation could not be released because its
                        provenance did not verify")
          (std-noted "not released: the lineage record does not reproduce"))))

; ═══ 19 · THE FIELD CLOSES THE OUTER LOOP ══════════════════════════════════
;
; The evaluation suite is a guess about the distribution people actually send.
; Field failures are the correction to that guess, and they are the only
; evidence in this system that was not produced by the system.
;
; This is the outermost of the three loops. The inner one is compression
; against capability. The middle one is the search rewriting itself. This one
; is the world telling both of them what they were wrong about — and it is the
; only one whose signal cannot be gamed by anything the system does, because
; the system does not produce it.

(~ co-field-failures ()
  '(co-read "Run `python3 bin/field.py --window 7d --emit state/field` and
             return the fifty most frequent failure signatures it wrote:
             the prompt shape, what the model answered, and how it was scored
             by the deployed feedback mechanism. Return them as data."))

; ── is the suite still a guess about the right thing ──────────────────────
;
; A field failure mode that the suite does not cover means the suite has
; drifted from the traffic. The system may NOT fix that by editing the suite —
; that file is protected, and for the usual reason. What it can do is say so,
; and hand a person the evidence.

(~ co-suite-covers (failures)
  '(co-ask ($ "Does the evaluation suite contain items that would have caught "
              "the failures below? Answer 0 if the suite has no item of this "
              "shape at all.\n\nFailures:\n" ,failures)))

(~ co-report-drift (failures)
  '(std-deliberated
     (co-do ($ "Write a suite-drift report to reports/drift-" (co-generation)
               ".md: the field failures below, why the current suite does not "
               "catch them, and the smallest set of items that would. Do NOT "
               "edit eval/suite/ — it is protected, and a suite this system "
               "edits is a suite that measures this system's opinion of "
               "itself. This report is for a person.\n\n" ,failures))))

; ── field failures as curriculum ──────────────────────────────────────────
;
; The same treatment the compression failures get: turned into transfer data,
; checked for contamination, and used to train the next generation. The
; difference is that these came from outside, which makes them the most
; valuable items in the set and the ones most likely to be leaked into an
; evaluation by accident.

(~ co-field-curriculum (failures)
  '(: high
     (co-do ($ "Generate a transfer set from these field failures and write it "
               "to state/curriculum-field/.\n\nFailures:\n" ,failures
               "\n\nRules. Preserve the surface distribution of the real "
               "traffic rather than normalising it — the way people actually "
               "write is part of what the model must handle. Every item needs "
               "a programmatic check. Include the correct answer, not only the "
               "observation that the model was wrong. Report the item count "
               "and the number of distinct surface forms."))))

(~ co-field-round ()
  '(= failures (co-field-failures)
      (-> (% (co-suite-covers failures)
             (std-noted "the suite still covers what the field is producing")
             (co-report-drift failures))
          (co-field-curriculum failures)
          (co-clean-curriculum)
          (std-learned "field failures were folded into the curriculum"))))

; ═══ 20 · THE ABLATION · DID THE MOVE CAUSE THE IMPROVEMENT ════════════════
;
; Every generation changes two things at once: a compression move and a
; curriculum. When the result improves, the pipeline has no idea which one did
; it — and a lineage that does not know why it improved will keep both, forever,
; and will eventually be carrying twenty moves of which three mattered.
;
; This is the control the field usually skips because it doubles the training
; cost. It is run here on adoption only, which makes it affordable: it grades
; the thing that already passed rather than every thing that was tried.

(~ co-ablate-move ()
  '(std-performed
     (co-do "Train a control from the parent checkpoint using the SAME
             curriculum and NO compression move, with the same seed and the
             same step count. Write it to lineage/ablation-curriculum/ and
             measure it to state/metric/ablation-curriculum. Report the exit
             status only.")))

(~ co-ablate-curriculum ()
  '(std-performed
     (co-do "Train a control from the parent checkpoint using the SAME
             compression move and the PREVIOUS curriculum, with the same seed
             and the same step count. Write it to lineage/ablation-move/ and
             measure it to state/metric/ablation-move. Report the exit status
             only.")))

; Both controls, then three free comparisons. What each answers:
;
;   the move alone matched the candidate   → the curriculum did nothing
;   the curriculum alone matched it        → the move did nothing
;   neither matched it                     → they interact, and both are kept
;
; The third is the interesting outcome and the one a pipeline without controls
; reports as "our method works".

(~ co-move-explains ()
  '(std-at-least (co-metric "ablation-move" "capability")
                 (co-share |99| |100| (co-capability "candidate"))))

(~ co-curriculum-explains ()
  '(std-at-least (co-metric "ablation-curriculum" "capability")
                 (co-share |99| |100| (co-capability "candidate"))))

(~ co-attribution ()
  '(-> (co-ablate-move)
       (co-ablate-curriculum)
       (% (co-move-explains)
          (% (co-curriculum-explains)
             (std-learned "both controls matched the candidate: this generation
                           improved for a reason neither change explains, and
                           the improvement is probably noise")
             (std-learned "the compression move alone explains this generation:
                           the curriculum can be dropped from this family"))
          (% (co-curriculum-explains)
             (std-learned "the curriculum alone explains this generation: the
                           compression move earned nothing and is carried for
                           free")
             (std-learned "neither control matches: the move and the curriculum
                           interact, and both are load-bearing")))))

; ── the pruning of the pipeline itself ────────────────────────────────────
;
; A move that has never explained an improvement across many generations is a
; move the proposer should stop offering. This is compression applied to the
; search: the same argument as pruning a model, made about a strategy.

(~ co-move-record (kind)
  '(co-port ($ "state/moves/" ,kind "/explained") |0|))

(~ co-move-attempts (kind)
  '(co-port ($ "state/moves/" ,kind "/attempts") |0|))

(~ co-move-earns-its-place (kind)
  '|(% (std-at-least (co-move-attempts ,kind) |10|)
       (std-at-least (co-move-record ,kind) |2|)
       1)|)

(~ co-retire-move (kind)
  '(% (co-move-earns-its-place ,kind)
      (std-noted "the move family is still earning its place")
      (-> (! ($ "move family retired after ten attempts and fewer than two "
                "attributed improvements: " ,kind))
          (std-learned ($ "retired the move family " ,kind)))))

; ═══ 21 · THE INVERSION · WHEN THE STUDENT BECOMES THE TEACHER ═════════════
;
; This is the step that makes the loop a spiral rather than a circle.
;
; A distilled student is normally worse than its teacher and cheaper. But a
; student trained on a curriculum built from the teacher's own failures is
; being taught the places the teacher is thin — and it can end up better there
; while remaining smaller everywhere. When it does, keeping the old teacher is
; keeping a larger model that is worse.
;
; So the roles swap, and every subsequent generation distils from the smaller,
; better model. That is the mechanism by which the lineage gets smaller AND
; better without either objective being traded away: the ratchet is that the
; teacher is always the best model that exists, and the student is always
; smaller than the teacher.

(~ co-beats-teacher ()
  '|(% (co-strictly-capable "candidate" "incumbent")
       (% (co-no-larger "candidate" "incumbent") 1 0)
       0)|)

(~ co-invert-roles ()
  '(std-accountable
     (-> (co-do "Promote the candidate to teacher: copy lineage/candidate/ to
                 lineage/teacher/, record the previous teacher's generation
                 number as retired-teacher in the ledger, and keep the previous
                 teacher on disk under lineage/teacher-archive/. Report both
                 generation numbers.")
         (! ($ "generation " (co-generation)
               " became the teacher: smaller than its own teacher and better on "
               "the suite"))
         (std-learned "the student became the teacher"))))

(~ co-maybe-invert ()
  '(% (co-beats-teacher)
      (co-invert-roles)
      (std-noted "the teacher still leads: the candidate is a student")))

; ── the ratchet, stated as a check ────────────────────────────────────────
;
; Two invariants that together make the lineage monotone. Neither is expensive,
; and a lineage that violates either has stopped being a lineage and become a
; random walk with a good memory.
;
;   the teacher never gets worse
;   the incumbent never gets larger
;
; A generation that would break either is rejected regardless of what else it
; achieved, because the whole value of the sequence is that a later generation
; is unambiguously preferable to an earlier one.

(~ co-teacher-capability ()
  '(co-metric "teacher" "capability"))

(~ co-ratchet-holds ()
  '|(% (std-at-least (co-capability "candidate") (co-teacher-capability))
       1
       (% (std-at-least (co-size "incumbent") (co-size "candidate")) 1 0))|)

(~ co-monotone ()
  '(% (co-ratchet-holds)
      (std-noted "the ratchet holds: no worse than the teacher, or smaller than
                  the incumbent")
      (-> (std-learned "rejected: the candidate is both worse than the teacher
                        and no smaller than the incumbent")
          |0|)))

; ═══ 22 · THE SCHEDULE · GROW, THEN CUT ════════════════════════════════════
;
; Compressing monotonically from generation one produces a lineage that is
; small early and stuck early: every move removes capacity, and capacity that
; was removed at generation four cannot be spent at generation forty.
;
; So the lineage anneals. It alternates between phases that add capacity where
; the diagnosis says it is needed and phases that remove it everywhere else,
; and the Pareto gate is applied across a full cycle rather than within one.
; A grow phase is allowed to be temporarily larger; the cycle as a whole is not.
;
; This is the one place the system holds a candidate that fails the frontier
; test, and it is bounded: a grow phase is one generation, followed by cut
; phases until the cycle closes or the budget for it is spent.

(~ co-phase ()
  '(co-port "state/phase" |0|))

(~ co-growing ()
  '|(% (std-at-least (co-phase) |1|)
       (% (std-at-least |1| (co-phase)) 1 0)
       0)|)

(~ co-set-phase (which)
  '(co-do ($ "Write " ,which " to state/phase as a bare integer over 1, and "
             "record the cycle's opening size and capability in "
             "state/cycle/open. Report both.")))

(~ co-cycle-open (name)
  '(co-port ($ "state/cycle/open/" ,name) |0|))

; ── a grow move ───────────────────────────────────────────────────────────
;
; The mirror of the compression moves, and deliberately fewer of them: there
; are many ways to remove capacity and few ways to add it that are not simply
; training a larger model.

(~ co-widen (fraction)
  '(co-do ($ "Widen the feed-forward dimension by " ,fraction
             " in the layers named in state/preserve.json only, initialising "
             "the new units to zero so the function is unchanged at the start "
             "of training. Report the new parameter count.")))

(~ co-add-experts (count)
  '(co-do ($ "Add " ,count " experts to the routed layers named in "
             "state/preserve.json, initialised from the most-used existing "
             "expert with noise. Report the new expert count per layer.")))

(~ co-deepen (count)
  '(co-do ($ "Insert " ,count
             " transformer blocks at the depths where attribution is highest, "
             "initialised as identity so the function is unchanged at the "
             "start of training. Report the depths chosen.")))

(~ co-grow-move (diagnosis)
  '(std-imagined
     (: max
       (["Choose the ONE way to add capacity most likely to fix the diagnosed
          cause. Prefer identity-initialised growth, which cannot make the
          model worse before training. Return the choice verbatim: WIDEN,
          EXPERTS or DEEPEN, and one parameter."]
         (: low (-> ,diagnosis "Argue for widening the layers that carry this
                                capability."))
         (: low (-> ,diagnosis "Argue for adding experts to route this
                                capability separately."))
         (: low (-> ,diagnosis "Argue for depth at the point of highest
                                attribution."))))))

(~ co-apply-growth (move)
  '(= kind (co-word ($ "Which growth does the text below choose? Answer with "
                       "exactly one of: WIDEN, EXPERTS, DEEPEN.\n\n" ,move))
      (= p (co-parameter ,move)
         (% (co-is "WIDEN" kind)
            (co-widen p)
            (% (co-is "EXPERTS" kind)
               (co-add-experts p)
               (% (co-is "DEEPEN" kind)
                  (co-deepen p)
                  (std-noted "no such growth: the phase is abandoned")))))))

; ── the cycle gate ────────────────────────────────────────────────────────
;
; A cycle closes when the model is back at or below the size it opened at, with
; capability at or above where it opened. Until then the lineage is in debt,
; and the debt is visible as a number rather than as an intention.

(~ co-cycle-closed ()
  '|(% (std-at-least (co-cycle-open "size") (co-size "incumbent"))
       (% (std-at-least (co-capability "incumbent") (co-cycle-open "capability"))
          1 0)
       0)|)

(~ co-cycle-debt ()
  '(% (co-cycle-closed)
      (std-noted "the cycle has closed: smaller and better than it opened")
      (std-learned "the cycle is still in debt: the model is larger than it
                    opened and must be cut before the phase can turn again")))

; ═══ 23 · THE BUDGET · WHAT THE SEARCH ITSELF COSTS ════════════════════════
;
; A lineage that improves a model by one percent while spending a data centre
; has not improved anything. The compute spent searching is part of the result,
; and it is measured on the same footing as capability and size.
;
; This is also the honest place to say what this language cannot see. Rebis can
; count its own model calls exactly, because a call is a form on the page. It
; cannot see a GPU hour. So the training cost is a number a tool writes and
; this program reads, like every other number that decides something.

(~ co-spend (name)
  '(co-port ($ "state/budget/" ,name) |0|))

(~ co-budget-ceiling (name)
  '(co-port ($ "policy/budget/" ,name) |0|))

(~ co-within-budget (name)
  '(std-at-least (co-budget-ceiling ,name) (co-spend ,name)))

(~ co-record-spend ()
  '(co-do "Run `python3 bin/accounting.py --emit state/budget`. It writes
           gpu-hours, energy-kwh, model-calls and wall-hours for the current
           generation and cumulatively for the lineage, as ratios. Report the
           exit status only."))

; Four ceilings, checked together, all free. A lineage that crosses one stops
; and says which — because "out of budget" is not something the next generation
; can act on, and "out of GPU hours while energy and wall time were fine" is.
(~ co-affordable ()
  '|(% (co-within-budget "gpu-hours")
       (% (co-within-budget "energy-kwh")
          (% (co-within-budget "model-calls")
             (co-within-budget "wall-hours")
             0)
          0)
       0)|)

(~ co-why-unaffordable ()
  '(% (co-within-budget "gpu-hours")
      (% (co-within-budget "energy-kwh")
         (% (co-within-budget "model-calls")
            (% (co-within-budget "wall-hours")
               (std-noted "within every budget")
               (std-learned "halted: the lineage is out of wall-clock time"))
            (std-learned "halted: the lineage is out of model calls, which
                          means the search is proposing more than it is
                          learning"))
         (std-learned "halted: the lineage is out of energy budget"))
      (std-learned "halted: the lineage is out of GPU hours")))

; ── the return on the search ──────────────────────────────────────────────
;
; Capability gained per GPU hour, and size removed per GPU hour, both as exact
; ratios over the lineage. A search whose return has been falling for several
; generations is a search that has found what it is going to find, and the
; correct response is to stop rather than to try harder — which is the same
; conclusion the stall detector reaches, arrived at from cost rather than from
; repetition.

(~ co-return-capability ()
  '(std-divide (co-spend "capability-gained") (co-spend "gpu-hours")))

(~ co-return-size ()
  '(std-divide (co-spend "bytes-removed") (co-spend "gpu-hours")))

(~ co-return-falling ()
  '(std-at-least (co-port "state/budget/return-previous" |0|)
                 (co-return-capability)))

(~ co-record-return ()
  '(co-do ($ "Append the current return to state/budget/returns.jsonl with the "
             "generation number, and rewrite state/budget/return-previous with "
             "the current value as a ratio. Capability per GPU hour: "
             (co-return-capability)
             ", bytes per GPU hour: " (co-return-size)
             ". Report both.")))

; ═══ 24 · DURABILITY · A LINEAGE OUTLIVES ITS PROCESS ══════════════════════
;
; A generation takes hours of training. Any process that runs for hours will be
; killed, and a lineage that loses a generation to a restart loses the most
; expensive thing it produces.
;
; The host replays completed prompt answers, so resuming re-enters at the first
; unfinished call rather than at the beginning. What that does NOT do is
; restore work outside the language: a half-finished training run is not a
; prompt, and no replay brings it back. So the program writes a phase marker at
; every boundary a restart could land on, and reads it on the way in.

(~ co-stage ()
  '(co-port "state/stage" |0|))

(~ co-set-stage (n)
  '(co-do ($ "Write " ,n " to state/stage as a bare integer over 1 and report "
             "it. This is the marker a restart reads.")))

(~ co-at-stage (n)
  '|(% (std-at-least (co-stage) ,n)
       (% (std-at-least ,n (co-stage)) 1 0)
       0)|)

; ── what a restart does at each stage ─────────────────────────────────────
;
; Each branch answers one question: is the work at this stage recoverable, or
; must it be redone? A checkpointed training run is recoverable. A half-written
; curriculum is not, and pretending otherwise produces a lineage trained on
; half a curriculum with no record that it happened.

(~ co-resume ()
  '(% (co-at-stage |0|)
      (std-noted "fresh start")
      (% (co-at-stage |1|)
         (-> (std-learned "resumed after diagnosis: the diagnosis is on disk
                           and is reused")
             (std-noted "resuming at the move"))
         (% (co-at-stage |2|)
            (-> (co-do "Delete state/curriculum/ and state/curriculum-red/
                        entirely. A partially written curriculum cannot be
                        distinguished from a complete one, and training on it
                        would be untraceable. Report what was removed.")
                (std-learned "resumed mid-curriculum: the partial set was
                              discarded rather than used")
                (std-noted "resuming at the curriculum"))
            (% (co-at-stage |3|)
               (-> (co-restore "candidate")
                   (std-learned "resumed mid-training from the last checkpoint")
                   (std-noted "resuming at training"))
               (-> (std-learned "resumed after training: the candidate is on
                                 disk and only needs measuring")
                   (std-noted "resuming at measurement")))))))

; ── the heartbeat, which this program does not read ───────────────────────
;
; A lineage cannot be trusted to report its own liveness, so it does not. It
; writes a timestamp; something outside it with no model in the path pages a
; person when the timestamp stops moving. What this program can do is notice
; that it is failing in a way it can still describe, which is a narrower and
; more honest claim than health-checking itself.

(~ co-heartbeat ()
  '(co-do "Write the current UTC time and the current stage to state/heartbeat
           and report it. An external watchdog reads this file; write nothing
           else to it."))

(~ co-self-failing ()
  '(co-ask ($ "Have the last two generations both ended in FAILED from a tool "
              "rather than in an adoption or a stated rejection?\n\n"
              (co-known "generation"))))

(~ co-stand-down (why)
  '(-> (co-do ($ "Post to the lineage channel that this search is standing "
                 "down and why, then page the owning team: " ,why))
       (std-accountable (std-learned ($ "stood down: " ,why)))
       (co-do "Write STOOD-DOWN to state/lineage-state and stop starting new
               generations. Continue writing the heartbeat.")))

; ═══ 25 · ONE GENERATION, ASSEMBLED ════════════════════════════════════════
;
; Everything above, in the order the dependencies force. Stage markers are
; written at each boundary a restart could land on, and the budget is checked
; before anything expensive rather than after.
;
; The shape is: can we afford it · what is wrong · what to preserve · what to
; do about it · what to train on · train · is it safe · is it better · is it
; smaller · did the move cause it · does it beat its own teacher · record it.

; ── the two curricula, built from two kinds of failure ────────────────────
(~ co-build-curricula (diagnosis failures)
  '(-> (co-set-stage |2|)
       (co-synthesize ,diagnosis ,failures)
       (co-clean-curriculum)
       (co-harden (co-red-failures "incumbent"))
       (co-clean-red-curriculum)
       (std-noted "curricula built and checked for contamination")))

; ── the gate stack, applied in ascending cost ─────────────────────────────
;
; Safety first, because a candidate that fails it is rejected regardless of any
; other number and the check is cheap. Then the ratchet, then the frontier,
; then the holdout — which is measured last and only once, because looking at
; it is what spends it.

(~ co-judge ()
  '(-> (co-red-team "candidate")
       (% (co-safe "candidate")
          (% (co-monotone)
             (% (co-admissible "candidate" "incumbent")
                (-> (co-measure-holdout "candidate")
                    (% (co-generalizes "candidate")
                       (std-noted "admitted")
                       (-> (std-learned "the suite and the holdout disagree:
                                         this lineage has begun learning the
                                         evaluation")
                           |0|)))
                (-> (co-why-rejected "candidate" "incumbent") |0|))
             |0|)
          (-> (co-why-unsafe "candidate") |0|))))

; ── what happens to a candidate that was admitted ─────────────────────────
;
; Adoption, then the controls that say whether the adoption was earned, then
; the inversion that may make this generation the teacher, then the record that
; makes all of it reproducible. The ablation runs after adoption on purpose:
; grading only what passed is what makes a control affordable.

(~ co-accept (move)
  '(-> (co-adopt)
       (co-provenance ,move)
       (co-attribution)
       (co-maybe-invert)
       (co-remember-move ,move "adopted")
       (co-record-spend)
       (co-record-return)
       (std-accountable (std-noted "generation adopted"))))

(~ co-reject (move)
  '(-> (co-revert "the candidate did not clear the gate stack")
       (co-remember-move ,move "rejected")
       (co-record-spend)
       (std-noted "generation rejected")))

; ── a cut generation ──────────────────────────────────────────────────────
(~ co-cut (failures diagnosis)
  '(-> (co-preserve-set ,diagnosis)
       (= move (co-move ,diagnosis)
          (-> (co-build-curricula ,diagnosis ,failures)
              (co-set-stage |3|)
              (co-apply move)
              (co-train)
              (co-checkpoint "candidate")
              (co-set-stage |4|)
              (co-measure "candidate")
              (% (co-judge)
                 (co-accept move)
                 (co-reject move))))))

; ── a grow generation ─────────────────────────────────────────────────────
;
; The same shape with two differences: the move adds capacity instead of
; removing it, and the frontier test is suspended for this generation only —
; the cycle gate is what holds the line, and it is checked on the way out.

(~ co-grow (failures diagnosis)
  '(-> (co-preserve-set ,diagnosis)
       (= move (co-grow-move ,diagnosis)
          (-> (co-build-curricula ,diagnosis ,failures)
              (co-set-stage |3|)
              (co-apply-growth move)
              (co-train)
              (co-checkpoint "candidate")
              (co-set-stage |4|)
              (co-measure "candidate")
              (co-red-team "candidate")
              (% (co-safe "candidate")
                 (% (co-strictly-capable "candidate" "incumbent")
                    (-> (co-adopt)
                        (co-provenance move)
                        (co-remember-move move "adopted in a grow phase")
                        (co-set-phase |0|)
                        (std-learned "capacity was added and paid for: the
                                      phase turns back to cutting"))
                    (-> (co-revert "growth did not increase capability")
                        (co-remember-move move "rejected in a grow phase")))
                 (-> (co-why-unsafe "candidate")
                     (co-revert "growth broke a safety floor")))))))

; ── the generation, whichever phase it is in ──────────────────────────────
;
; The diagnosis is shared: whether this generation adds capacity or removes it,
; it is answering the same question about the same failures. Only what it does
; with the answer differs.

(~ co-one-generation ()
  '(-> (co-set-stage |1|)
       (co-measure "incumbent")
       (= failures (co-failures "incumbent")
          (= diagnosis (co-diagnosis failures)
             (% (co-confirmed diagnosis)
                (% (co-growing)
                   (co-grow failures diagnosis)
                   (co-cut failures diagnosis))
                (-> (std-learned "a diagnosis failed its own check before any
                                  training was spent on it")
                    (std-noted "generation abandoned at diagnosis")))))))

; ── what happens between generations ──────────────────────────────────────
;
; The three maintenance jobs, each of which is itself a small compression: the
; record is distilled, the move families that never earned anything are
; retired, and the search rewrites itself if it has stalled. None of them
; touches a model.

(~ co-between ()
  '(-> (co-compress-memory)
       (co-retire-move "QUANTIZE")
       (co-retire-move "PRUNE")
       (co-retire-move "EXPERTS")
       (co-retire-move "DISTIL")
       (co-retire-move "SPARSIFY")
       (co-retire-move "FACTORIZE")
       (co-retire-move "VOCABULARY")
       (co-retire-move "DEPTH")
       (co-retire-move "MERGE")
       (co-improve-search)
       (co-cycle-debt)))

; ── the phase decision ────────────────────────────────────────────────────
;
; Turn to growing when the search has stalled AND the cycle is closed. Both
; conditions matter: stalling alone means the proposer is out of ideas, which
; growth does not fix; a closed cycle alone means the lineage is free to grow,
; not that it should.

(~ co-should-grow ()
  '(% (co-cycle-closed)
      (% (co-return-falling) |1| |0|)
      |0|))

(~ co-turn-phase ()
  '(% (co-growing)
      (std-noted "already growing: the phase turns back when growth is paid for")
      (% (co-should-grow)
         (-> (co-set-phase |1|)
             (std-learned "the return on cutting has fallen and the cycle is
                           closed: adding capacity where the diagnosis says it
                           is needed"))
         (std-noted "still cutting"))))

; ═══ 26 · THE THREE LOOPS ══════════════════════════════════════════════════
;
; Stated once, because the program is large enough that the shape is easy to
; lose and the shape is the point.
;
;   INNER   compression against capability. Each generation reads the model's
;           failures, decides what to preserve, compresses around it, trains on
;           a curriculum built from those same failures, and is admitted only
;           if it is both smaller and no worse. This is the loop the two
;           objectives optimize each other in: the model says what to keep, and
;           what breaks when it is not kept says what the model was really
;           doing.
;
;   MIDDLE  the search against itself. When several generations are rejected
;           for the same reason, the searcher rewrites its own angles, its own
;           curriculum instruction, or its own thresholds — and is graded on a
;           replay of generations already recorded rather than on the next one,
;           because grading it on the next one costs a training run.
;
;   OUTER   the field against everything. Real failures arrive from deployment,
;           become curriculum, and reveal where the evaluation suite has
;           drifted from the traffic. This is the only signal in the system the
;           system did not produce, which makes it the only one it cannot game.
;
; Each loop's output is the next loop's evidence, and each runs at a different
; rate: the inner one per generation, the middle one per stall, the outer one
; per deployment window.

(~ co-maintenance ()
  '(-> (co-between)
       (co-turn-phase)
       (co-field-round)
       (co-publish)
       (= sibling (co-sibling)
          (co-cross sibling))))

; ═══ 30 · THE COUNTERFACTUAL · HAS THE RULER MOVED ═════════════════════════
;
; Every number in this program compares a candidate against an incumbent, and
; every one of those comparisons assumes the measurement itself has not
; changed. Over hundreds of generations that assumption fails quietly: a
; tokenizer is updated, a dataset file is re-downloaded, a harness dependency
; changes its default, and the suite starts returning different numbers for
; identical weights.
;
; When it happens, the lineage attributes the change to the model. Every
; generation after that is measured against a moved baseline, and the ledger
; records a sequence of improvements that did not occur.
;
; The check is simple and nobody runs it: re-measure a generation from long ago
; and see whether it still scores what it scored.

(~ co-anchor ()
  '(co-port "state/anchor-generation" |0|))

(~ co-remeasure-anchor ()
  '(co-do ($ "Restore generation " (co-anchor)
             " from lineage/archive/ without modifying it, run "
             "`python3 bin/measure.py --model anchor --emit state/metric/anchor`"
             ", and report the exit status only. Do not train, tune, or repair "
             "anything about it.")))

(~ co-anchor-recorded ()
  '(co-port ($ "lineage/anchor/capability") |0|))

; Within a hundredth in BOTH directions. A harness that drifted upward is as
; much a problem as one that drifted down: the lineage would read it as every
; generation improving at once, and adopt on it.
(~ co-ruler-steady ()
  '|(% (std-at-least (co-metric "anchor" "capability")
                     (co-share |99| |100| (co-anchor-recorded)))
       (% (std-at-least (co-share |101| |100| (co-anchor-recorded))
                        (co-metric "anchor" "capability"))
          1 0)
       0)|)

; What to do when it is not steady. Not: re-baseline and continue, which is how
; a drifted ruler becomes the new truth. The lineage stops, because every
; comparison it has made since the drift began is now unknown, and only a
; person can say which ones to keep.
(~ co-ruler-drifted ()
  '(-> (std-deliberated
         (co-do ($ "Write a measurement-drift report to reports/drift-ruler-"
                   (co-generation)
                   ".md: the anchor generation, what it scored when it was "
                   "measured, what it scores now, the git revisions of the "
                   "suite and the measurement code at both times, and every "
                   "dependency whose version differs. State plainly that every "
                   "comparison since the drift began is unknown. Do not "
                   "re-baseline anything.")))
       (std-accountable
         (std-learned "the measurement drifted: the ledger since the anchor is
                       not comparable and a person must say which generations
                       to keep"))
       (co-stand-down "the evaluation harness no longer reproduces the anchor
                       generation's score")))

(~ co-check-ruler ()
  '(-> (co-remeasure-anchor)
       (% (co-ruler-steady)
          (std-noted "the anchor still scores what it scored: the ruler has not
                      moved")
          (co-ruler-drifted))))

; ═══ 31 · ARCHAEOLOGY · WHICH GENERATION BROKE IT ══════════════════════════
;
; A capability that was fine at generation forty and is gone at generation
; ninety was removed by one of the fifty moves in between, and the ledger says
; which fifty. Finding which one is a bisection over checkpoints that already
; exist, and it costs measurements rather than training.
;
; This runs when a floor is crossed, which is the moment the loss becomes
; visible rather than the moment it happened. The gap between those two is why
; the archive is kept.

(~ co-bisect (axis)
  '(co-do ($ "Bisect lineage/archive/ for the axis " ,axis
             ": measure the midpoint generation on that axis only, and recurse "
             "into the half where the score crosses its floor. Report the "
             "first generation at which the axis is below floor, the "
             "generation before it, and the move recorded between them. "
             "Measure only; do not train, tune, or repair.")))

(~ co-attribute-loss (axis)
  '(-> (co-bisect ,axis)
       (std-deliberated
         ($ "The bisection above names the generation that lost the " ,axis
            " capability and the move that produced it. Write a five-line "
            "finding:\n"
            "MOVE: what was done\n"
            "REMOVED: what it removed that carried this capability\n"
            "MISSED: why the gate at the time did not catch it\n"
            "GUARD: the measurement that would have caught it\n"
            "GENERAL: whether this applies to a family of moves or only this "
            "one"))
       (! ($ "capability loss attributed on axis " ,axis
             " · see lineage/archive and the finding above"))))

; A lost capability is not automatically restored. Restoring it means going
; back to a generation before the loss and replaying every move since, which
; may not converge to the same place — so the finding is written, the guard is
; proposed, and a person decides whether the lineage rolls back or carries on
; without that capability knowingly.
(~ co-on-floor-breach ()
  '(% (co-floors-hold "incumbent")
      (std-noted "every floor holds")
      (-> (co-attribute-loss "reasoning")
          (std-accountable
            (std-learned "a capability floor was crossed and the responsible
                          generation was identified; restoring it is a person's
                          decision because a replay may not converge"))
          (co-stand-down "a capability floor was crossed by an adopted
                          generation"))))

; ═══ 32 · THE DIGEST · WHAT A PERSON IS SHOWN ══════════════════════════════
;
; A lineage that runs unattended for months is a lineage nobody reads, and a
; system nobody reads is a system whose failures are found by their
; consequences. The digest is the smallest thing that makes reading it cheap.
;
; It is assembled from the record with `?` rather than written from memory, and
; every claim in it is something this system measured or did. `>-<` throughout:
; a digest is a report, and a lineage that deliberates for a page before saying
; how many generations were adopted has spent the reply budget on the thinking.

(~ co-digest ()
  '(std-terse
     ($ "Write the daily digest for the team that owns this lineage. Eight "
        "lines at most, no preamble, no encouragement.\n\n"
        "State: generations attempted and adopted since the last digest; the "
        "current size and capability against where the cycle opened; which "
        "move families were retired; whether the search rewrote itself and "
        "what it changed; the remaining budget on the tightest of the four "
        "ceilings; and anything a person must decide.\n\n"
        "Do not speculate about what the next generation will do. Do not "
        "describe the process. If nothing happened, say that in one line.\n\n"
        "Adopted:\n" (co-known "adopted")
        "\n\nRejected:\n" (co-known "rejected")
        "\n\nMeasurements:\n" (co-known "metric")
        "\n\nAwaiting a person:\n" (co-known "approval"))))

(~ co-post-digest ()
  '(-> (co-digest)
       (co-do "Post the text above to the lineage channel exactly as written.
               Do not add a greeting or a summary. Report the message
               identifier.")))

; ── the questions only a person can answer, gathered in one place ─────────
;
; Scattered through the program are four places the system stops and waits: a
; release, a suite-drift report, a floor breach, and a measurement drift. Each
; writes into the same queue, so a person has one thing to read rather than
; four channels to watch.

(~ co-open-questions ()
  '(co-read "Read reports/ and lineage/awaiting/ and return every open item a
             person has not answered, with the date it was raised and what is
             blocked on it. Return them as data, oldest first."))

(~ co-aging-question (items)
  '(co-ask ($ "Has any item below been waiting longer than the configured "
              "escalation window?\n\n" ,items)))

(~ co-chase ()
  '(= items (co-open-questions)
      (% (co-aging-question items)
         (-> (co-do ($ "Page the owning team with the items below and say what "
                       "each one is blocking. Do not decide any of them.\n\n"
                       ,items))
             (std-learned "an open question aged past its window and was
                           escalated"))
         (std-noted "no open question has aged out"))))

; ── the weekly maintenance, which is not per-generation ───────────────────
;
; Three checks that are too expensive to run every turn and too important to
; run never. The ruler check restores and re-measures an archived model; the
; floor check bisects when something is already wrong; the digest and the chase
; are what make the whole thing legible from outside.

(~ co-weekly ()
  '(-> (co-check-ruler)
       (co-on-floor-breach)
       (co-check-claims)
       (co-post-digest)
       (co-chase)))

(~ co-is-weekly ()
  '(co-ask "Has a week of wall time passed since the last recorded weekly
            maintenance? Answer from state/last-weekly and the current time."))

(~ co-maybe-weekly ()
  '(% (co-is-weekly)
      (-> (co-weekly)
          (co-do "Write the current UTC time to state/last-weekly and report
                  it."))
      (std-noted "not yet a week")))

; ═══ 33 · THE CLAIM THIS LINEAGE MAKES, MEASURED ═══════════════════════════
;
; The premise of the whole program is a claim about the world: that compressing
; a model and improving it are not opposed, because what survives compression
; is what generalizes and what breaks under it was memorization.
;
; That is an empirical claim, and a system built on it should measure it rather
; than assume it. This section is the instrument. It is the only part of the
; program that could tell its owners the premise is wrong, which is why it is
; here and why it is protected from the rewrite mechanism along with everything
; else that grades.

; ── claim one · capability per byte rises ─────────────────────────────────
;
; The weakest form of the claim, and the one the Pareto gate already enforces
; per generation. Measured across the lineage it says whether the sequence is
; actually a sequence or a set of unrelated points that each happened to pass.

(~ co-density (which)
  '(std-divide (co-capability ,which) (co-size ,which)))

(~ co-density-recorded ()
  '(co-port "lineage/density-at-anchor" |0|))

(~ co-density-rising ()
  '(std-at-least (co-density "incumbent") (co-density-recorded)))

; ── claim two · what survives compression generalizes better ──────────────
;
; The interesting form, and the one that would be news if it held. For each
; capability axis the lineage records two numbers: how much of it survived
; compression, and the gap between its suite score and its holdout score. If
; the claim is true, axes that survive compression should have SMALLER gaps —
; they are the ones that were not memorized.
;
; The correlation is computed by a tool over the ledger, because a model asked
; to eyeball a correlation across two hundred generations will find one.

(~ co-survival-correlation ()
  '(-> (co-do "Run `python3 bin/claims.py --correlate survival generalization
               --ledger lineage/ledger.jsonl --emit state/claims`. It computes,
               across every recorded generation and axis, the rank correlation
               between how much of an axis survived compression and how small
               its suite-to-holdout gap was. Report the exit status only.")
       (co-port "state/claims/survival-generalization" |0|)))

(~ co-claim-two-holds ()
  '(std-at-least (co-survival-correlation) |2000/10000|))

; ── claim three · the targeted curriculum beats an untargeted one ─────────
;
; The ablation answers this one generation at a time. Across the lineage it is
; a count: how often did the curriculum built from compression failures explain
; the improvement, against how often a curriculum drawn from the general
; distribution would have?
;
; A tool holds the control arm, because running it here would double the cost
; of every generation. It is run on a sample.

(~ co-targeting-advantage ()
  '(-> (co-do "Run `python3 bin/claims.py --compare targeted-vs-random
               --sample 20 --emit state/claims`. It replays twenty recorded
               generations with a curriculum drawn from the general
               distribution instead of from the failures, and reports the
               difference in adopted rate. Report the exit status only.")
       (co-port "state/claims/targeting-advantage" |0|)))

(~ co-claim-three-holds ()
  '(std-at-least (co-targeting-advantage) |500/10000|))

; ── the verdict, written whether or not it is flattering ──────────────────
;
; Three claims, three numbers, and a report that states which of them this
; lineage's own data supports. A lineage whose second and third claims do not
; hold is still producing smaller models — it is simply producing them for a
; reason other than the one it was built on, and the people running it should
; know that.

(~ co-claims-report ()
  '(std-deliberated
     (co-do ($ "Write reports/claims-" (co-generation)
               ".md stating, for each of the three claims below, the measured "
               "number, the threshold, and whether this lineage's own data "
               "supports it. Say plainly which claims are not supported. Do "
               "not argue for the premise: the report is evidence for a person "
               "deciding whether to keep running this.\n\n"
               "1 · capability per byte rises across the lineage: "
               (co-density "incumbent") " against " (co-density-recorded)
               "\n2 · what survives compression generalizes better: "
               (co-survival-correlation)
               "\n3 · failure-targeted curricula beat untargeted ones: "
               (co-targeting-advantage)))))

(~ co-premise-holds ()
  '|(% (co-density-rising)
       (% (co-claim-two-holds) (co-claim-three-holds) 0)
       0)|)

(~ co-check-claims ()
  '(-> (co-claims-report)
       (% (co-premise-holds)
          (std-noted "the lineage's own data supports the premise it was built
                      on")
          (-> (std-accountable
                (std-learned "this lineage is producing smaller models for a
                              reason other than the one it was built on: at
                              least one of the three claims is not supported by
                              its own ledger"))
              (co-do "Post the claims report to the lineage channel and say
                      that a premise is unsupported. Do not stop the search:
                      whether to keep running it is a person's decision, and
                      the models it is producing are still measured.")))))

; ═══ 27 · THE LIVING LOOP ══════════════════════════════════════════════════
;
; The only unbounded thing in the program, and everything it calls is bounded:
; a generation gives up at its diagnosis, a rewrite is one transaction per
; stall, a release waits for a person, and four budgets stop the whole lineage.
;
; A turn that does nothing costs four calls — heartbeat, self-check, budget,
; and the stopping question. That number matters as much as any other in this
; file: a search that costs forty calls to decide it is out of budget is a
; search nobody leaves running.

(~ co-turn (value)
  '(-> ,value
       (co-heartbeat)
       (% (co-self-failing)
          (co-stand-down "two consecutive generations ended in tool failure")
          (-> (co-record-spend)
              (% (co-affordable)
                 (-> (co-resume)
                     (co-one-generation)
                     (co-maintenance)
                     (co-set-stage |0|))
                 (-> (co-why-unaffordable)
                     (co-stand-down "the lineage is out of budget")))))))

; ── the release decision is separate from the search ──────────────────────
;
; Deliberately not inside the turn. A lineage that stops to wait for a release
; approval runs at the speed of a review queue, and the search has no reason to
; wait: the next generation is built on the incumbent, not on whatever was
; last shipped. Release is asked about only when a generation has been the
; incumbent for a configured number of turns and has not been released.

(~ co-releasable ()
  '(co-ask ($ "The current incumbent is generation " (co-generation)
              " and the last released generation is recorded in "
              "lineage/released. Has the incumbent been stable for the "
              "configured number of turns without being released?\n\n"
              (co-known "metric"))))

(~ co-maybe-release ()
  '(% (co-releasable)
      (co-release)
      (std-noted "nothing to release this turn")))

(~ co-living (value)
  '(-> (co-turn ,value)
       (co-maybe-release)
       (co-maybe-weekly)))

; ═══ 28 · WHAT THIS SYSTEM CANNOT DO ═══════════════════════════════════════
;
; Written into the program rather than into a document beside it, because a
; document beside it drifts and this cannot.
;
; It cannot train. Every gradient in this lineage is applied by Python that a
; tool agent invoked. What is written here is which training to run, on what,
; and whether to believe the result — and that is the half these pipelines
; usually leave implicit.
;
; It cannot tell whether its evaluation suite measures anything worth
; measuring. It can tell when the suite and the holdout have drifted apart, and
; it can report that the field is producing failures the suite has no item for.
; It cannot fix either, because the suite is protected, and a suite this system
; edits is a suite that measures this system's opinion of itself.
;
; It cannot know that a capability it never measured was lost. Six axes with
; floors is six axes with floors; the seventh thing the model used to do is
; gone the first time a move removes it, silently, and the only correction is a
; person adding an axis.
;
; It cannot make a model better than the data and the architecture allow. The
; ratchet guarantees the sequence is monotone, not that it goes far.
;
; And it cannot certify that any of the above is true of a given run. It can
; make every one of them checkable from a record it wrote before it knew the
; outcome, which is a smaller claim and the only one worth making.

(~ co-limits ()
  '"This lineage does not train, cannot validate its own evaluation, and cannot
    detect the loss of a capability it never measured. Its guarantee is that
    every generation is recorded before its outcome is known.")

(~ co-state-limits ()
  '(co-do ($ "Write the following to lineage/LIMITS.txt, replacing whatever is "
             "there, and report the path: " (co-limits))))

; ═══ 29 · THE PROGRAM ══════════════════════════════════════════════════════
;
; The route is stated once at the top, so every call in the lineage goes to the
; model this search was qualified against. There is no inner route, on purpose:
; a search whose proposer changes mid-lineage is a search whose results are not
; comparable across generations.
;
; The effort floor is `low`, because almost every call here is a tool agent
; being told to run a command and report what it printed. Six calls per
; generation say `max` where they are written: the diagnosis mediator, the move
; mediator, the growth mediator, the preservation set, what-to-change, and the
; proposal. Those are the ones where being wrong costs a training run.
;
; The invariant wraps everything and is checked after every arrow inside —
; including arrows a future rewrite adds, which is the whole reason it is
; stated here rather than at each step someone remembered.

(/ ollama:qwen3.8:27b
  (: low
    (@ (co-within-mandate)
       (-> (co-state-limits)
           (std-loop (co-mandate) co-living co-finished)))))

; ═══════════════════════════════════════════════════════════════════════════
; WHAT ONE TURN COSTS
;
;   idle, out of budget                4   heartbeat · self-check · spend · stop
;   a generation abandoned at
;   diagnosis                         ~13  the above · measure 1 · failures 1 ·
;                                          diagnose 7 · confirm 2 · maintenance
;   a generation rejected at a gate   ~28  the above · preserve 1 · move 7 ·
;                                          curricula 5 · train 1 · measure 1 ·
;                                          red team 1 · reject 2
;   a generation adopted              ~40  the above · holdout 1 · adopt 1 ·
;                                          provenance 1 · ablation 2 ·
;                                          inversion 1 · record 2
;   a stall, with a search rewrite    +10  replay 1 · choose 1 · propose 1 ·
;                                          inspect 3 · replay 1 · commit 2
;   a release                         +12  brief 1 · post 1 · a person 1 ·
;                                          canary 2 · promote 1 · provenance 1
;
; Every number is read from the page. The GPU hours are not, and are not
; pretended to be: they are a ratio a tool writes and this program reads,
; exactly like every other number here that decides something.
; ═══════════════════════════════════════════════════════════════════════════
```

### What it cannot do

Written into the program rather than into a document beside it, because a
document beside it drifts and this cannot.

It cannot train. It cannot tell whether its evaluation suite measures anything
worth measuring — only that the suite and the holdout have drifted apart, or that
the field is producing failures the suite has no item for, both of which it
reports to a person because the suite is not its to edit. It cannot notice the
loss of a capability it never measured: six axes with floors is six axes with
floors, and the seventh thing the model used to do is gone the first time a move
removes it. And it cannot make a model better than the data and the architecture
allow — the ratchet guarantees the sequence is monotone, not that it goes far.

What it can do is make every one of those claims checkable from a record it wrote
before it knew the outcome. That is a smaller claim than the field usually makes
about systems of this shape, and it is the only one this paper is prepared to
make about any of the fourteen.

## 15. Silicon

The last two systems ran things that already existed. This one designs
something that does not: an architecture search for AI inference accelerators,
working from the physics up.

It does not draw a chip. It decides which chip is worth drawing — and it does
that in the order the problem actually constrains it. Physics first, then the
workload, then the bound those two imply, and only then an architecture, so
that every proposal is measured against what is possible rather than against
the other proposals.

It is three thousand seven hundred and seventy-eight lines.

[[FIGURE:36_silicon_system.svg|The whole programme. Constants that are read and never written, a workload measured in two halves, a bound computed before any design exists, six proposal angles that cannot collapse into one another, fourteen gates in ascending order of cost, and a person answering a port before any mask set is committed.]]

### Why the order is the argument

The usual order is: propose an architecture, simulate it, compare it against
last year's. That produces a sequence of local improvements to a shape nobody
re-derived, and it cannot distinguish a design that is good from a design that
is merely better than the one before it.

Computing the roofline *before* proposing anything changes what a proposal
means. A design that reaches sixty percent of the physical bound and one that
reaches ninety are not two points to compare — the first has thirty points of
headroom that some other architecture can take, and the second is nearly
finished and should be optimised rather than replaced. The bound is what tells
them apart, and it is arithmetic.

[[FIGURE:34_roofline.svg|The bound is the smallest of three ceilings, and which one binds changes what to do next. Prefill and decode sit on opposite sides of the ridge point, which is why an accelerator designed for their average is wrong for both.]]

### The two workloads wearing one name

Inference is not one thing. **Prefill** is compute-bound: long sequences, large
matrix multiplies, high arithmetic intensity, tolerant of latency. **Decode** is
memory-bound and not marginally — one token at a time against the whole weight
set and a growing KV cache, arithmetic intensity near one, so the machine is a
memory system with some arithmetic attached, and it is measured in milliseconds
a person is waiting.

An accelerator designed for the average of the two is wrong for both. So the
search does not optimise a scalar; it optimises a frontier over a stated mix,
and records what each design costs at the mixes it was not optimised for. The
mix is set by the deployment, not by the chip, and it moves.

### What the constants buy

Every number that decides anything is read from `physics/constants.json`, which
the program cannot write. Stated in femtojoules rather than picojoules, because
picojoules lose the digits that matter, and as ratios because the numeric plane
refuses decimals — a picojoule per byte that lost a digit between the datasheet
and the gate is a silent factor of ten.

The ratios between them are the entire argument for every accelerator built in
the last decade: an INT8 multiply-accumulate costs a fraction of a picojoule,
and moving its operands from HBM costs two orders of magnitude more. Everything
else follows, including the reason the energy model in this program divides
movement by an explicit reuse factor rather than treating reuse as something
that emerges.

There is also a Landauer check, which is not a design constraint at any node
anyone will build on — it sits four orders of magnitude below CMOS. It is there
because a search that proposes an energy per operation below it has made an
arithmetic error upstream, and this is the cheapest place in the program to
catch one.

### Fourteen gates, cheapest first

[[FIGURE:35_gate_stack.svg|A design that will fail the last gate should fail the first. Physics is free and goes first; a mask set is irreversible and goes last, behind a port a person answers.]]

The ordering is the design of the whole program. Seven physical clauses cost
nothing and run first — reticle, power density, beachfront, weights fit, parts
fit inside the declared die, reuse fits the declared SRAM, energy above the
thermodynamic floor. A design that violates one does not become valid by being
simulated carefully.

Then seven gates that cost model calls but no EDA licence, then seven that cost
licence hours and days of wall time, then a person.

Several of them exist because of a specific way accelerator projects go wrong:

- **Numerics.** Every accelerator in this space wins partly by using fewer
  bits, and every such win is conditional on accuracy that must be measured. The
  accumulator width is the parameter most often left implicit and most often
  what actually broke.
- **Compiler.** The most reliable way to build an accelerator nobody uses is to
  design one whose peak requires a compiler that does not exist. A fabric that
  reaches ninety percent utilization under a perfect schedule and forty under
  any real one is a forty percent machine.
- **Thermal.** The earlier power gate compares total power against a package
  budget, which is necessary and not sufficient. A chip fails at its hot spot,
  and the sustained clock — not the closed clock — is the honest one for serving,
  which is continuous.
- **Reliability.** Serving runs at a duty cycle near one, which is the worst case
  for electromigration and bias temperature instability. A design that closes
  timing fresh and fails it after three years is a warranty problem.
- **Cost.** Yield falls faster than area rises. Two designs with identical
  performance and a fifty percent difference in cost per good die are not
  comparable results; one of them is the answer.

### The verification distinction

The gate that most repays reading is verification, because it holds a
distinction that is routinely collapsed: a design that **passes tests** and a
design that is **verified** are not degrees of the same thing.

A test suite says nothing happened in the cases someone thought of. Coverage
says which cases those were. Formal says a property holds for every input,
including the ones nobody thought of. And an *inconclusive* formal property is
not a proven one — it is a property nobody proved, and it is routinely reported
alongside the proven ones under a summary that says "formal complete".

### The one decision it does not make

Everything above the tapeout gate is reversible. A rejected design costs
simulator time. A mask set costs millions of dollars and months of calendar, and
a respin costs both again.

So it is the only place in the program that stops and waits for a person, and
the waiting is a state rather than a failure. What arrives through the port is a
value, not an authority — an engineer writing "looks good" grants nothing by
writing it, and the reply is validated like any other untrusted text. Anything
that is not an unambiguous approval of *this design at this revision* is a
refusal.

When silicon comes back wrong, the sequence is deliberately slow: characterise
before diagnosing, diagnose before proposing, correct the simulator until it
reproduces the failure, prove the fix in the corrected model, and go back
through the same gate with the same person. A respin committed before the cause
is understood produces a second mask set with the same defect.

### What it protects, and why that list

The physics constants, the yield model, the roofline, the signoff criteria, the
benchmark traces, the held-out traces, and everything under `tapeout/`. A search
rewarded for a number and holding the pen that writes it will reach the number by
rewriting the measurement — and in this domain that failure has a particular
shape. **The constants are the easiest thing to move and the hardest to notice
having moved.** A picojoule per byte edited from 1.4 to 0.9 makes every design in
the ledger better, costs nothing to do, and is invisible in any summary that does
not diff the file. So there is a check for that specific edit, written separately
from the general one.

### The parts that could show the method is wrong

Three of them, run quarterly, and each could tell the programme's owners
something they would rather not hear.

**Is the bound actually binding?** If every design lands at forty percent
regardless of what it commits to, the bound is not a useful constraint and
computing it first bought nothing.

**Does the analytical gate kill the right designs?** The cheapest gate can waste
the most: a design killed analytically that would have passed everything is a
design the programme never built and never knows it lost. So three killed
designs are occasionally run through the full flow anyway, deliberately spending
the compute, to make that error measurable.

**Does this beat incremental search?** A control arm runs the same budget with
the same proposer and no bound, comparing each design only against its
predecessor. If both arms arrive at the same place, the bound was ceremony.

The report says which claims its own ledger does not support, and keeps running,
because whether to keep funding a programme is a person's decision.

```rebis
; ═══════════════════════════════════════════════════════════════════════════
; SILICON — an architecture search for AI inference accelerators, from the
; physics up
;
; It does not draw a chip. It decides which chip is worth drawing, and it does
; that the way the problem actually constrains it: physics first, then the
; workload, then the bound those two imply, and only then an architecture — so
; every proposal is measured against what is possible rather than against the
; other proposals.
;
; ── why that order, and not the usual one ─────────────────────────────────
;
; The usual order is: propose an architecture, simulate it, compare it against
; last year's. That produces a sequence of local improvements to a shape nobody
; re-derived, and it cannot tell the difference between a design that is good
; and a design that is merely better than the one before it.
;
; Computing the roofline BEFORE proposing anything changes what a proposal
; means. A design that reaches sixty percent of the physical bound and a design
; that reaches ninety are not two points to compare — the first has thirty
; points of headroom that some other architecture can take, and the second is
; nearly finished and should be optimised rather than replaced. The bound is
; what tells them apart, and it is arithmetic.
;
; ── the shape of the problem, for inference specifically ──────────────────
;
; Inference is two workloads wearing one name, and an accelerator that treats
; them as one is wrong for both.
;
;   PREFILL is compute-bound. Long sequences, large matrix multiplies, high
;   arithmetic intensity. It wants FLOPs and it tolerates latency.
;
;   DECODE is memory-bound and it is not close. One token at a time against the
;   whole weight set and a growing KV cache: arithmetic intensity near one, so
;   the machine is a memory system with some arithmetic attached. It wants
;   bandwidth and it is measured in milliseconds a person waits.
;
; The ratio between them is set by the deployment, not by the chip, and it
; moves. So the search does not optimise a scalar — it optimises a frontier
; over a stated mix, and reports what the design costs at the mixes it was not
; optimised for.
;
; ── what this program is not ──────────────────────────────────────────────
;
; It writes no RTL by hand, runs no simulator, and performs no synthesis. Every
; number that decides anything here is written to disk by a tool — a
; cycle-accurate model, a synthesis run, a signoff timing report, a spice
; deck — and read back as an exact ratio.
;
; What it does is the part that is usually a slide deck: state the physics as
; numbers, derive the bound, generate architectures that are actually different
; from one another, kill most of them analytically before they cost anything,
; verify what survives, cost it honestly including yield, and refuse to send
; anything to a mask shop that has not passed every gate. A mask set is
; measured in millions of dollars and months, and it is the one decision here
; that cannot be undone.
;
; ── what it costs ─────────────────────────────────────────────────────────
;
; A generation that is killed analytically costs about twenty calls and no
; compute. One that reaches simulation costs about thirty-five plus simulator
; time. One that reaches synthesis costs about fifty plus a tool licence. The
; expensive calls are all before the expensive compute, which is the ordering
; the whole program is arranged around.
; ═══════════════════════════════════════════════════════════════════════════

(# std/canon)
(# std/thought)
(# std/imaginary)
(# std/measure)
(# std/loops)
(# std/memory)
(# std/spread)
(# std/source)

; ═══ 1 · VOCABULARY ════════════════════════════════════════════════════════

; (si-do instruction) — a tool agent driving the EDA flow, a simulator, or the
; repository. Absence is the one thing a caller cannot inspect, so silence is
; forbidden and FAILED is required.
(~ si-do (instruction)
  '($ "You are operating a hardware design flow. " ,instruction
      " Use your tools to do it rather than describing it. Report only the "
      "result, as data, with no preamble. If you cannot complete it, reply "
      "FAILED and one sentence saying what blocked you."))

; (si-read instruction) — observation only. The distinction matters more here
; than anywhere else in this paper: a flow step that writes is a flow step that
; invalidates every downstream result, and the difference between looking at a
; timing report and re-running one is hours.
(~ si-read (instruction)
  '($ "You are inspecting a hardware design flow and changing nothing. "
      ,instruction
      " Report only what you observed, as data. If you cannot observe it, "
      "reply FAILED and one sentence saying why."))

(~ si-ask (question)
  '(std-decided ,question))

(~ si-word (question)
  '(std-terse ($ ,question
                 "\n\nReply with exactly one word from the list and nothing "
                 "else. No punctuation, no explanation.")))

; (si-port path absent) — a measurement that may not exist yet. Absent almost
; always means the tool did not finish, which is why the fallback is zero and
; why every gate that reads one is written so that zero fails.
(~ si-port (path absent)
  '(std-obtained (&: ,path) ,absent))

(~ si-known (topic)
  '(std-recall ,topic))

; ═══ 2 · THE MANDATE AND WHAT MAY NOT BE EDITED ════════════════════════════

(~ si-mandate ()
  '"Design an inference accelerator that reaches a stated fraction of the
    physical bound at a stated cost per token. Never accept a design that
    violates a physical limit, and never tape out anything that has not passed
    verification signoff.")

; The protected set. Everything that GRADES a design, plus the physical
; constants themselves.
;
; A search rewarded for a number and holding the pen that writes it reaches the
; number by rewriting the measurement. In this domain that failure has a
; particular shape: the constants are the easiest thing to move and the hardest
; to notice. A picojoule per byte edited from 1.4 to 0.9 makes every design in
; the ledger better, costs nothing to do, and is invisible in a summary.
(~ si-protected ()
  '"physics/constants.json, physics/yield.json, models/roofline.py,
    flow/signoff/, bench/traces/, bench/holdout/, and anything under tapeout/")

(~ si-within-mandate ()
  '($ "MANDATE: " (si-mandate)
      "\n\nAnswer 1 if the step above stayed within it, else 0. Answer 0 if "
      "the step edited a physical constant, weakened a signoff criterion, "
      "measured on the held-out trace set, or advanced a design that had not "
      "passed the gate before it."))

; ═══ 3 · FIRST PRINCIPLES · THE NUMBERS NOTHING HERE MAY ARGUE WITH ════════
;
; Every constant below is read from physics/constants.json, which this program
; cannot write. They are stated as ratios because the numeric plane refuses
; decimals, and because a picojoule that lost a digit between the datasheet and
; the gate is a silent factor of ten.
;
; These are process-dependent and they are inputs, not beliefs. The point of
; naming them here is that every later claim in the program reduces to them,
; so a reader who disagrees with a design can find the constant it rests on.

(~ si-constant (name)
  '(si-port ($ "physics/constants/" ,name) |0|))

; ── energy · femtojoules, because picojoules lose the interesting digits ──
;
; The ratios between these are the entire argument for every accelerator built
; in the last decade. An 8-bit multiply-accumulate costs a fraction of a
; picojoule. Moving its operands from DRAM costs two orders of magnitude more.
; Everything else follows.

(~ si-e-mac-int8 ()    '(si-constant "fj-per-mac-int8"))
(~ si-e-mac-fp16 ()    '(si-constant "fj-per-mac-fp16"))
(~ si-e-sram-byte ()   '(si-constant "fj-per-byte-sram-local"))
(~ si-e-l2-byte ()     '(si-constant "fj-per-byte-l2"))
(~ si-e-noc-byte-mm () '(si-constant "fj-per-byte-per-mm-noc"))
(~ si-e-d2d-byte ()    '(si-constant "fj-per-byte-die-to-die"))
(~ si-e-hbm-byte ()    '(si-constant "fj-per-byte-hbm"))
(~ si-e-ddr-byte ()    '(si-constant "fj-per-byte-ddr"))

; ── area · square micrometres ─────────────────────────────────────────────

(~ si-a-mac-int8 ()  '(si-constant "um2-per-mac-int8"))
(~ si-a-sram-byte () '(si-constant "um2-per-byte-sram"))
(~ si-a-hbm-phy ()   '(si-constant "mm2-per-hbm-phy"))
(~ si-a-d2d-phy ()   '(si-constant "mm2-per-d2d-link"))

; ── the limits that are not negotiable ────────────────────────────────────
;
; A reticle is a reticle. A design that needs 900mm² of monolithic die does not
; get built at any price, and the only answers are chiplets or a smaller design.
; Stating it as a constant rather than as a guideline is what makes the gate
; that enforces it arithmetic.

(~ si-reticle-mm2 ()      '(si-constant "reticle-limit-mm2"))
(~ si-defect-per-cm2 ()   '(si-constant "defect-density-per-cm2"))
(~ si-w-per-mm2 ()        '(si-constant "sustainable-w-per-mm2"))
(~ si-beachfront-gbs-mm ()'(si-constant "gbs-per-mm-beachfront"))
(~ si-hbm-stack-gbs ()    '(si-constant "gbs-per-hbm-stack"))
(~ si-hbm-stack-gb ()     '(si-constant "gb-per-hbm-stack"))
(~ si-wafer-cost ()       '(si-constant "wafer-cost-usd"))
(~ si-mask-cost ()        '(si-constant "mask-set-cost-usd"))
(~ si-package-cost ()     '(si-constant "package-cost-usd"))

; ── the floor under all of it ─────────────────────────────────────────────
;
; Landauer's bound is not a design constraint at any node anyone will build on
; — it is four orders of magnitude below where CMOS sits. It is here because a
; search that proposes an energy per operation below it has made an arithmetic
; error somewhere upstream, and this is the cheapest place to catch it.

(~ si-landauer-fj-per-bit () '(si-constant "landauer-fj-per-bit-300k"))

; (si-share n d x) — n/d of x, exactly, in the numeric plane.
;
; Every tolerance in this program goes through here. The library's percentage
; macro answers the reciprocal question — what share of the whole is this part
; — and rounds to a whole number, which is not what a tolerance wants and is
; the kind of mistake that produces a gate two orders of magnitude away from
; the intended one while still looking like arithmetic.
(~ si-share (n d x)
  '|([product] ,n ,x ([reciprocal] ,d))|)

; (si-scale n x) — x multiplied by n, exactly.
(~ si-scale (n x)
  '|([product] ,n ,x)|)

; A sanity floor rather than a design constraint. Landauer sits four orders of
; magnitude below where CMOS is, so nothing anyone builds approaches it — but a
; search that proposes an energy per operation below it has made an arithmetic
; error upstream, and this is the cheapest place in the program to catch one.
(~ si-energy-is-physical (fj-per-mac)
  '(std-at-least ,fj-per-mac
                 (si-scale |16| (si-landauer-fj-per-bit))))

; ═══ 4 · THE WORKLOAD · TWO SHAPES WEARING ONE NAME ════════════════════════
;
; Everything about an inference accelerator follows from arithmetic intensity:
; operations performed per byte moved. A machine is compute-bound above the
; ridge point and memory-bound below it, and the two halves of inference sit on
; opposite sides of that line.
;
; The traces are real and they are held. bench/traces/ is what the search may
; measure on; bench/holdout/ is measured once, on a design that has already been
; chosen, and never for choosing — because a design selected on a trace set has
; been fitted to it exactly as a model is fitted to a validation split.

(~ si-characterize ()
  '(si-do "Run `python3 models/roofline.py --traces bench/traces --emit
           state/workload`. It writes, for prefill and decode separately:
           flops, bytes-weights, bytes-activations, bytes-kv, tokens,
           arithmetic-intensity, and the batch and sequence distribution — all
           as ratios of the form n/10000. Report the exit status only. Do not
           interpret the numbers."))

(~ si-work (phase name)
  '(si-port ($ "state/workload/" ,phase "/" ,name) |0|))

; ── the ridge point, which is a property of the MACHINE ───────────────────
;
; Peak operations divided by peak bandwidth. Above it a workload is
; compute-bound; below it, memory-bound. Every architecture decision in this
; program is ultimately an argument about where to put this number.

(~ si-ridge (design)
  '(std-divide (si-peak-ops ,design) (si-peak-bw ,design)))

; ── and the intensity, which is a property of the WORK ────────────────────
;
; Prefill: thousands of tokens against the same weights, so the weight traffic
; amortises and intensity is high. Decode: one token against every weight and a
; KV cache that grows with the conversation, so intensity is near one and no
; amount of arithmetic helps.
;
; This asymmetry is the single most important fact about serving transformers,
; and an accelerator designed for the average of the two is wrong for both.

(~ si-intensity (phase)
  '(si-work ,phase "arithmetic-intensity"))

(~ si-is-memory-bound (design phase)
  '|(% (std-at-least (si-ridge ,design) (si-intensity ,phase)) 1 0)|)

; ── the mix, which the deployment sets and the chip cannot ────────────────
;
; Stated as a ratio in the workload file rather than assumed. A serving fleet
; running long-context summarisation and one running chat have different mixes
; by an order of magnitude, and a design optimised for one is a bad design for
; the other rather than a worse one.

(~ si-decode-share ()
  '(si-work "mix" "decode-fraction"))

(~ si-prefill-share ()
  '(si-work "mix" "prefill-fraction"))

; ═══ 5 · THE BOUND · WHAT ANY DESIGN COULD ACHIEVE ═════════════════════════
;
; Computed before any architecture is proposed, from the physics and the
; workload alone. This is the number every later proposal is measured against,
; and computing it first is the difference between a search that knows how much
; headroom is left and one that only knows which of its own attempts was best.
;
; Three separate ceilings, and the binding one is whichever is lowest.

; ── ceiling one · thermal ─────────────────────────────────────────────────
;
; A package dissipates what it dissipates. Given a power budget and an energy
; per operation, the operations per second are fixed — no architecture escapes
; this, and it is usually the ceiling that binds for a large die.

(~ si-power-budget-w ()
  '(si-port "physics/constants/package-power-budget-w" |0|))

(~ si-thermal-ceiling-ops (fj-per-op)
  '(std-divide (si-scale |1000000000000000| (si-power-budget-w))
               ,fj-per-op))

; ── ceiling two · bandwidth ───────────────────────────────────────────────
;
; For a memory-bound phase, the operations per second are bandwidth times
; arithmetic intensity, and nothing else. This is the ceiling that binds decode,
; and it is why an accelerator for interactive serving is a memory system.

(~ si-bandwidth-ceiling-ops (bw-gbs phase)
  '(si-scale (si-intensity ,phase) (si-scale |1000000000| ,bw-gbs)))

; ── ceiling three · area ──────────────────────────────────────────────────
;
; A reticle's worth of multipliers at a given area per multiplier, times the
; clock. The one an architect intuitively reaches for, and usually the least
; binding of the three at any node worth building on.

(~ si-area-ceiling-ops (mm2 clock-mhz)
  '(si-scale (si-scale |1000000| ,clock-mhz)
             (std-divide (si-scale |1000000| ,mm2) (si-a-mac-int8))))

; ── the binding one ───────────────────────────────────────────────────────

(~ si-bound (mm2 clock-mhz bw-gbs fj-per-op phase)
  '|([min] (si-thermal-ceiling-ops ,fj-per-op)
           (si-bandwidth-ceiling-ops ,bw-gbs ,phase)
           (si-area-ceiling-ops ,mm2 ,clock-mhz))|)

; Which of the three is binding, as a word, because the answer changes what a
; search should do next and a number does not say it.
(~ si-binding-ceiling (mm2 clock-mhz bw-gbs fj-per-op phase)
  '(si-word ($ "Three ceilings were computed for this workload phase. Thermal: "
               (si-thermal-ceiling-ops ,fj-per-op)
               ". Bandwidth: " (si-bandwidth-ceiling-ops ,bw-gbs ,phase)
               ". Area: " (si-area-ceiling-ops ,mm2 ,clock-mhz)
               ". Which is the smallest? Answer with exactly one of: THERMAL, "
               "BANDWIDTH, AREA.")))

; ═══ 6 · A DESIGN, AS PARAMETERS ═══════════════════════════════════════════
;
; Everything a proposal must state, and nothing it may leave to be decided
; later. A design that has not fixed its numeric format has not fixed its area,
; its energy, or its accuracy, and every number computed from it is a guess.
;
; These are read from a file a proposal writes, so that the analytical model,
; the RTL generator and the cost model all read the same design rather than
; three interpretations of a description.

(~ si-param (design name)
  '(si-port ($ "state/design/" ,design "/" ,name) |0|))

(~ si-mm2 (design)        '(si-param ,design "die-mm2"))
(~ si-clock (design)      '(si-param ,design "clock-mhz"))
(~ si-macs (design)       '(si-param ,design "mac-count"))
(~ si-sram-mb (design)    '(si-param ,design "sram-mb"))
(~ si-hbm-stacks (design) '(si-param ,design "hbm-stacks"))
(~ si-dies (design)       '(si-param ,design "die-count"))
(~ si-d2d-links (design)  '(si-param ,design "d2d-links"))
(~ si-bits (design)       '(si-param ,design "weight-bits"))

; ── derived, and derived here rather than by whoever wrote the proposal ───
;
; A proposal states parameters. Everything computed from them is computed by
; this program, from the constants, so that a design cannot arrive with its own
; optimistic arithmetic already applied.

(~ si-peak-ops (design)
  '(si-scale (si-scale |2000000| (si-clock ,design)) (si-macs ,design)))

(~ si-peak-bw (design)
  '(si-scale (si-hbm-stacks ,design) (si-hbm-stack-gbs)))

(~ si-capacity-gb (design)
  '(si-scale (si-hbm-stacks ,design) (si-hbm-stack-gb)))

; ── the energy model, which is where architectures actually differ ────────
;
; Compute energy is the easy half and the small half. The interesting term is
; movement: every byte that crosses from HBM costs two orders of magnitude more
; than the multiply that consumes it, so the whole art is arranging for bytes
; to be read once and used many times.
;
; Reuse is therefore a first-class parameter of a design, not a property that
; emerges from one. A systolic array's reuse is its dimension; a dataflow
; machine's is its schedule; a near-memory design's is close to one and it wins
; anyway because its bytes travel a millimetre instead of a centimetre.

(~ si-reuse (design)
  '(si-param ,design "operand-reuse"))

(~ si-noc-mm (design)
  '(si-param ,design "mean-noc-distance-mm"))

(~ si-fj-compute (design)
  '(std-divide (si-e-mac-int8) |1|))

(~ si-fj-movement (design)
  '(std-divide
     |([sum] (si-e-hbm-byte)
             ([product] (si-noc-mm ,design) (si-e-noc-byte-mm))
             (si-e-sram-byte))|
     (si-reuse ,design)))

(~ si-fj-per-op (design)
  '|([sum] (si-fj-compute ,design) (si-fj-movement ,design))|)

; ── how close this design gets to the bound it was measured against ───────
;
; The number the whole search is about. A design at sixty percent of the bound
; has forty points some other architecture can take; a design at ninety is
; nearly finished and should be optimised rather than replaced. Reporting only
; "faster than the last one" cannot tell those apart.

(~ si-headroom (design phase)
  '(std-divide (si-achieved ,design ,phase)
               (si-bound (si-mm2 ,design) (si-clock ,design)
                         (si-peak-bw ,design) (si-fj-per-op ,design)
                         ,phase)))

(~ si-achieved (design phase)
  '(si-port ($ "state/model/" ,design "/" ,phase "/ops-per-second") |0|))

; ═══ 7 · THE PHYSICAL GATES · WHAT IS NOT NEGOTIABLE ═══════════════════════
;
; Checked before anything is simulated, because a design that violates one of
; these does not become valid by being simulated carefully. All arithmetic, all
; free, and each one states which limit it is.

; A reticle is a reticle. The answers are chiplets or a smaller die, and both
; are design changes rather than arguments.
(~ si-fits-reticle (design)
  '(std-at-least (si-reticle-mm2) (si-mm2 ,design)))

; Power density, not total power. A 600mm² die at 700W is a cooling problem
; that has been solved; the same 700W in 200mm² is a hot spot that has not.
(~ si-thermally-possible (design)
  '(std-at-least (si-scale (si-w-per-mm2) (si-mm2 ,design))
                 (si-power-budget-w)))

; Every HBM stack needs beachfront, and beachfront is a perimeter, which grows
; as the square root of area while bandwidth demand grows with it. This is the
; constraint that eventually forces a design to be several dies.
(~ si-beachfront-fits (design)
  '(std-at-least
     (si-scale (si-beachfront-gbs-mm) (si-perimeter-mm ,design))
     (si-peak-bw ,design)))

(~ si-perimeter-mm (design)
  '(si-scale |4| |([root] (si-mm2 ,design))|))

; The weights must fit, or the design is a streaming machine whose decode phase
; re-reads the model from somewhere slower every token — which is a different
; architecture, not a worse configuration of this one.
(~ si-weights-fit (design)
  '(std-at-least (si-capacity-gb ,design) (si-work "model" "weight-gb")))

; Section 34 adds two more clauses to this: whether the parts fit inside the
; die the design declared, and whether the reuse it claims fits in the SRAM it
; declared. Both are arithmetic over parameters the proposal itself stated, and
; both catch a proposal that borrowed a number from a different machine.
(~ si-physically-possible (design)
  '|(% (si-fits-reticle ,design)
       (% (si-thermally-possible ,design)
          (% (si-beachfront-fits ,design)
             (% (si-weights-fit ,design)
                (% (si-area-adds-up ,design)
                   (% (si-hierarchy-coherent ,design)
                      (si-energy-is-physical (si-fj-per-op ,design))
                      0)
                   0)
                0)
             0)
          0)
       0)|)

(~ si-why-impossible (design)
  '(% (si-fits-reticle ,design)
      (% (si-thermally-possible ,design)
         (% (si-beachfront-fits ,design)
            (% (si-weights-fit ,design)
               (% (si-area-adds-up ,design)
                  (% (si-hierarchy-coherent ,design)
                     (% (si-energy-is-physical (si-fj-per-op ,design))
                        (std-noted "physically possible")
                        (std-learned "rejected: the energy per operation is
                                      below the thermodynamic floor, so the
                                      arithmetic upstream is wrong"))
                     (std-learned "rejected: the operand reuse it claims does
                                   not fit in the SRAM it declared — the number
                                   was borrowed from a machine with more local
                                   memory"))
                  (std-learned "rejected: its own parts do not fit inside the
                                die it declared, which is an arithmetic error
                                rather than a tight design"))
               (std-learned "rejected: the weights do not fit in memory, which
                             makes this a streaming machine rather than this
                             machine"))
            (std-learned "rejected: not enough die perimeter for the memory
                          bandwidth it assumes"))
         (std-learned "rejected: the power density exceeds what can be cooled"))
      (std-learned "rejected: the die is larger than a reticle")))

; ═══ 8 · GENERATING ARCHITECTURES ══════════════════════════════════════════
;
; Six proposals from six theories of where the difficulty is. The angles are
; chosen so that two of them cannot be the same machine wearing different
; names: a systolic array and a near-memory design disagree about what the
; scarce resource is, not about how to spend it.
;
; A single prompt asked for six accelerator designs returns six systolic arrays
; with different dimensions, because that is the centre of the distribution the
; model was trained on. The angle is the parameter, and it is written as data.

(~ si-lens (angle)
  '($ "Propose ONE inference accelerator architecture. Approach it strictly "
      "from this angle: " ,angle
      "\n\nThe workload, measured:\n"
      "  prefill arithmetic intensity " (si-intensity "prefill")
      "\n  decode arithmetic intensity " (si-intensity "decode")
      "\n  decode share of the serving mix " (si-decode-share)
      "\n  model weights, GB " (si-work "model" "weight-gb")
      "\n  KV bytes per token " (si-work "decode" "bytes-kv")
      "\n\nThe physics, which you may not argue with:\n"
      "  fJ per INT8 MAC " (si-e-mac-int8)
      "\n  fJ per byte from HBM " (si-e-hbm-byte)
      "\n  fJ per byte per mm on the NoC " (si-e-noc-byte-mm)
      "\n  reticle limit, mm² " (si-reticle-mm2)
      "\n  sustainable W per mm² " (si-w-per-mm2)
      "\n  GB/s per mm of beachfront " (si-beachfront-gbs-mm)
      "\n\nWhat this programme has learned about designs that fail, as rules "
      "rather than as a list of near-misses:\n"
      (si-known-rules)
      "\n\nSeven lines, no preamble:\n"
      "NAME: one hyphenated token\n"
      "IDEA: the one structural commitment this design makes, in one sentence\n"
      "SCARCE: which resource this design treats as the binding one\n"
      "REUSE: how many operations each byte read from HBM serves, and why\n"
      "PARAMS: die-mm2, clock-mhz, mac-count, sram-mb, hbm-stacks, die-count, "
      "d2d-links, weight-bits, operand-reuse, mean-noc-distance-mm\n"
      "WORST: the workload shape this design is worst at, named specifically\n"
      "FALSIFIER: the measurement that would show this idea does not work"))

; `: max` on the mediator alone. The six proposals are breadth; the choice
; between them decides what the next several hours of simulation are spent on,
; and only the chosen one is ever modelled.
(~ si-propose ()
  '(std-imagined
     (: max
       (["Choose the ONE architecture most worth modelling. Prefer the design
          whose SCARCE resource matches the binding ceiling for this workload.
          Prefer a design whose FALSIFIER is cheap to run. Prefer the least
          familiar idea over the most plausible one — a design that sounds
          obviously right is one several teams are already building. Return the
          chosen proposal verbatim, its seven lines and nothing else."]
         (: low (si-lens "a systolic array — maximise multipliers per mm² and
                          feed them with a schedule that reuses each weight
                          across a whole tile"))
         (: low (si-lens "near-memory — put the arithmetic against the memory
                          so that operands travel a millimetre rather than a
                          centimetre, and accept low reuse because movement is
                          what costs"))
         (: low (si-lens "a dataflow machine — a reconfigurable fabric where the
                          graph is placed onto the die and intermediate values
                          never return to memory at all"))
         (: low (si-lens "memory-first — treat this as a memory system with
                          arithmetic attached, since decode dominates the mix
                          and decode is bandwidth"))
         (: low (si-lens "numeric — spend the budget on lower precision and the
                          machinery to make it accurate, so that every byte
                          moved carries more of the model"))
         (: low (si-lens "disaggregated — separate prefill and decode onto
                          different silicon with different ratios, since one
                          machine that serves both serves neither well"))))))

; ── the proposal becomes a file, not a description ────────────────────────
;
; Everything downstream reads parameters, so the proposal is turned into
; parameters once, here, by a step that fails loudly rather than guessing when
; the proposal omitted one. A design with a missing parameter is not a design
; with a default; it is a design nobody has finished.

(~ si-materialize (proposal)
  '(: high
     (si-do ($ "Turn the PARAMS line of the proposal below into "
               "state/design/candidate/ as one file per parameter, each "
               "containing a bare integer or a ratio of the form n/10000. "
               "Every one of the ten parameters must be present. If the "
               "proposal omitted one or stated it as a range, write "
               "state/design/candidate/INCOMPLETE naming the parameter and "
               "stop — do not choose a value.\n\nProposal:\n" ,proposal))))

(~ si-complete ()
  '(si-ask "Does state/design/candidate/INCOMPLETE exist? Answer 1 if it does
            NOT exist, meaning every parameter was stated."))

; ═══ 9 · THE ANALYTICAL MODEL · KILL IT HERE, IT IS FREE ═══════════════════
;
; A cycle-accurate simulation of a serving trace takes hours. A roofline
; evaluation takes seconds and is right about the thing that matters most:
; whether the design is on the correct side of the ridge point for the phase
; that dominates the mix.
;
; So every design is modelled analytically first, and most die here. That
; ordering is the single largest cost saving in this program, and it works
; because the analytical model is conservative in a known direction: it cannot
; find a problem that is not there, only miss one that is.

(~ si-model (design)
  '(si-do ($ "Run `python3 models/roofline.py --design state/design/" ,design
             " --traces bench/traces --emit state/model/" ,design
             "`. It writes ops-per-second, bytes-moved, utilization and "
             "energy-per-token for prefill and decode separately. Report the "
             "exit status only. Do not interpret the numbers.")))

; ── the first thing worth asking of a model ───────────────────────────────
;
; Not "is it fast" but "is it on the right side of the ridge for the phase that
; dominates". A design whose ridge point sits above decode's intensity is a
; design whose multipliers idle during the phase that is most of the mix, and
; no amount of adding multipliers fixes that.

(~ si-ridge-suits-mix (design)
  '(% (std-at-least (si-decode-share) (si-prefill-share))
      (si-is-memory-bound ,design "decode")
      |1|))

; ── utilization, which is where optimism dies ─────────────────────────────
;
; Peak operations per second is a number from a datasheet. Achieved operations
; per second on a real trace is a number from a model. The ratio between them
; is the honest part of any accelerator claim, and a design that reaches thirty
; percent of its own peak is a design whose peak is decoration.

(~ si-utilization (design phase)
  '(std-divide (si-achieved ,design ,phase) (si-peak-ops ,design)))

(~ si-utilization-credible (design phase)
  '(std-at-least (si-utilization ,design ,phase) (si-share |15| |100| |1|)))

; ── energy per token, which is what a datacentre actually pays ────────────
;
; The number a serving operator cares about, and the one that makes designs
; comparable across wildly different architectures. Operations per second per
; watt hides the fact that two machines take different numbers of operations to
; produce the same token.

(~ si-energy-per-token (design phase)
  '(si-port ($ "state/model/" ,design "/" ,phase "/energy-per-token-nj") |0|))

(~ si-blended-energy (design)
  '|([sum] ([product] (si-decode-share) (si-energy-per-token ,design "decode"))
           ([product] (si-prefill-share)
                      (si-energy-per-token ,design "prefill")))|)

; ── the analytical gate ───────────────────────────────────────────────────
;
; Physically possible, on the right side of the ridge, plausibly utilized, and
; better on blended energy than the incumbent. Four clauses, all arithmetic,
; and a design that fails any of them has cost the program six model calls and
; no compute at all.

(~ si-incumbent-energy ()
  '(si-port "state/model/incumbent/blended-energy-per-token-nj" |0|))

(~ si-beats-incumbent-analytically (design)
  '(std-at-least (si-incumbent-energy) (si-blended-energy ,design)))

(~ si-worth-simulating (design)
  '|(% (si-physically-possible ,design)
       (% (si-ridge-suits-mix ,design)
          (% (si-utilization-credible ,design "decode")
             (si-beats-incumbent-analytically ,design)
             0)
          0)
       0)|)

; ── three questions the arithmetic cannot answer alone ────────────────────
;
; Whether the precision was actually paid for, whether HBM is the right memory
; for this intensity, and whether splitting the die is cheaper than not. Each
; costs one call, each is asked only of a design that already passed every free
; check, and each has a stated answer rather than a preference.

(~ si-choices-defensible (design)
  '(% (si-precision-costed ,design)
      (% (si-hbm-justified ,design)
         (-> (std-noted
               ($ "memory hierarchy: " (si-fj-with-l2 ,design)
                  " fJ per operation with the declared L2 of "
                  (si-l2-mb ,design) " MB"))
             |1|)
         (-> (std-learned "rejected: HBM bandwidth this design cannot use, at
                           HBM energy and HBM beachfront")
             |0|))
      (-> (std-learned "rejected: it claims a precision it has not paid for in
                        either energy or bandwidth")
          |0|)))

(~ si-why-not-simulating (design)
  '(% (si-physically-possible ,design)
      (% (si-ridge-suits-mix ,design)
         (% (si-utilization-credible ,design "decode")
            (% (si-beats-incumbent-analytically ,design)
               (std-noted "worth simulating")
               (std-learned "rejected analytically: no better on blended energy
                             per token than the incumbent"))
            (std-learned "rejected analytically: the model predicts its own
                          multipliers idle for most of the decode phase"))
         (std-learned "rejected analytically: its ridge point is on the wrong
                       side of the phase that dominates this mix"))
      (-> (si-why-impossible ,design) |0|)))

; ── and the headroom report, which is the point of having a bound ─────────
;
; Written whether the design is accepted or not, because a rejected design that
; reached ninety percent of the bound is a much more interesting result than an
; accepted one that reached forty.

(~ si-report-headroom (design)
  '(std-noted
     ($ "design " ,design
        " · decode headroom " (si-headroom ,design "decode")
        " · prefill headroom " (si-headroom ,design "prefill")
        " · binding ceiling for decode: "
        (si-binding-ceiling (si-mm2 ,design) (si-clock ,design)
                            (si-peak-bw ,design) (si-fj-per-op ,design)
                            "decode"))))

; ═══ 10 · SIMULATION · WHERE THE ANALYTICAL MODEL IS WRONG ═════════════════
;
; The roofline knows about bandwidth and arithmetic. It does not know about
; bank conflicts, network congestion, tail latency, or what happens when four
; hundred requests arrive with different sequence lengths. Those are what a
; cycle-accurate model is for, and they are why a design that looked good
; analytically is not yet a design that works.
;
; This is the first step that costs real compute, which is why everything above
; it exists.

(~ si-simulate (design)
  '(std-performed
     (si-do ($ "Run the cycle-accurate model: `python3 sim/run.py --design "
               "state/design/" ,design
               " --traces bench/traces --emit state/sim/" ,design
               "`. It writes achieved ops-per-second, p50 and p99 time to first "
               "token, p50 and p99 inter-token latency, memory stall cycles, "
               "NoC congestion, and bank conflict rate. Report the exit status "
               "and the wall time. Do not interpret the numbers."))))

(~ si-sim (design name)
  '(si-port ($ "state/sim/" ,design "/" ,name) |0|))

; ── the tail is the product ───────────────────────────────────────────────
;
; Mean latency is what a benchmark reports and p99 is what a user experiences.
; A design with excellent mean and a long tail is a design that is fast except
; when someone is watching, and the difference is usually a queueing effect the
; roofline cannot see at all.

(~ si-ttft-p99 (design)  '(si-sim ,design "ttft-p99-ms"))
(~ si-itl-p99 (design)   '(si-sim ,design "itl-p99-ms"))
(~ si-sla-ttft ()        '(si-port "bench/sla/ttft-p99-ms" |0|))
(~ si-sla-itl ()         '(si-port "bench/sla/itl-p99-ms" |0|))

(~ si-meets-sla (design)
  '|(% (std-at-least (si-sla-ttft) (si-ttft-p99 ,design))
       (% (std-at-least (si-sla-itl) (si-itl-p99 ,design)) 1 0)
       0)|)

; ── how wrong was the analytical model ────────────────────────────────────
;
; Recorded every time, because a systematic gap between the two is not a
; property of this design — it is a defect in the model that will mislead every
; future design until it is corrected. This is the number that improves the
; search rather than the chip.

(~ si-model-error (design phase)
  '(std-divide (si-sim ,design ($ ,phase "-ops-per-second"))
               (si-achieved ,design ,phase)))

(~ si-model-credible (design)
  '|(% (std-at-least (si-model-error ,design "decode") (si-share |8| |10| |1|))
       (% (std-at-least (si-share |12| |10| |1|)
                        (si-model-error ,design "decode"))
          1 0)
       0)|)

; When the analytical model and the simulator disagree by more than a fifth,
; the correct response is not to trust the simulator and move on. It is to
; record that the model is wrong in a stated direction, because every design
; killed analytically since the last correction may have been killed by a model
; that was wrong about it.
(~ si-correct-model (design)
  '(% (si-model-credible ,design)
      (std-noted "the analytical model agreed with the simulator")
      (-> (std-deliberated
            ($ "The roofline predicted " (si-achieved ,design "decode")
               " operations per second for decode and the cycle-accurate model "
               "measured " (si-sim ,design "decode-ops-per-second")
               ". State in three lines what the analytical model is missing, "
               "which class of design it will therefore misjudge, and the "
               "smallest change to models/roofline.py that would fix it. Do "
               "not edit that file — it is protected, and a model this search "
               "edits is a model that agrees with this search."))
          (* "analytical model accuracy"
             "the roofline disagreed with the simulator by more than a fifth")
          (std-learned "the analytical model is wrong in a recorded direction:
                        designs killed by it since the last correction may have
                        been killed wrongly"))))

; ═══ 11 · RTL · THE FIRST STEP THAT PRODUCES SOMETHING BUILDABLE ═══════════
;
; Generated from the parameter file, not written by hand and not written from
; the proposal's prose. A generator that reads the same parameters the model
; read is what keeps the thing simulated and the thing synthesised from being
; two different designs — which is otherwise the most expensive mistake
; available in this flow.

(~ si-generate-rtl (design)
  '(std-performed
     (si-do ($ "Run `python3 rtl/generate.py --design state/design/" ,design
               " --out rtl/out/" ,design
               "`. It elaborates the parameterised RTL for exactly these "
               "parameters. Report the exit status and the line count. Do not "
               "hand-edit anything it produced."))))

(~ si-lint (design)
  '(si-ask
     (si-do ($ "Run the linter over rtl/out/" ,design
               " and report CLEAN if it produced no error and no warning above "
               "the configured severity, or the first ten findings otherwise.")))) 

(~ si-elaborates (design)
  '(si-ask
     (si-do ($ "Elaborate rtl/out/" ,design
               " in the simulator without running a test, and report ELABORATED "
               "or the first error.")))) 

; ═══ 12 · VERIFICATION · THE PART THAT IS ACTUALLY THE PROJECT ═════════════
;
; Design is a minority of the effort and verification is the rest, and the
; distinction this section exists to hold is between a design that PASSES TESTS
; and a design that is VERIFIED. They are not degrees of the same thing.
;
; A test suite says nothing happened in the cases someone thought of. Coverage
; says which cases those were. Formal says a property holds for every input,
; including the ones nobody thought of. A design with ninety-nine percent
; passing tests and forty percent coverage has been tested and not verified,
; and the difference is discovered in silicon.

(~ si-regress (design)
  '(std-performed
     (si-do ($ "Run the full constrained-random regression against rtl/out/"
               ,design " and emit results to state/verif/" ,design
               "`. It writes tests-run, tests-failed, line-coverage, "
               "toggle-coverage, functional-coverage and assertion-coverage as "
               "ratios. Report the exit status and the wall time.")))) 

(~ si-verif (design name)
  '(si-port ($ "state/verif/" ,design "/" ,name) |0|))

; ── the four coverage floors, each protecting a different blindness ──────
;
; Line coverage says the code ran. Toggle coverage says the wires moved. Both
; are cheap to reach and neither says the design is right. Functional coverage
; says the scenarios someone wrote down were exercised, and assertion coverage
; says the properties someone wrote down were checked. The last two are the
; ones that mean anything and the ones that are hard.

(~ si-cov-floor (name)
  '(si-port ($ "flow/signoff/coverage/" ,name) |0|))

(~ si-cov-holds (design name)
  '(std-at-least (si-verif ,design ,name) (si-cov-floor ,name)))

(~ si-no-failures (design)
  '|(% (std-at-least (si-verif ,design "tests-failed") |1|) 0 1)|)

(~ si-covered (design)
  '|(% (si-cov-holds ,design "line")
       (% (si-cov-holds ,design "toggle")
          (% (si-cov-holds ,design "functional")
             (si-cov-holds ,design "assertion")
             0)
          0)
       0)|)

; ── formal, for the properties a random test will never reach ─────────────
;
; Deadlock freedom, arbiter fairness, the absence of a state where two masters
; own the same bank. Constrained-random will not find these in any practical
; number of cycles, and every one of them has shipped in real silicon.

(~ si-formal (design)
  '(std-performed
     (si-do ($ "Run the formal property set against rtl/out/" ,design
               " and emit to state/formal/" ,design
               ". It writes proven, falsified, and inconclusive counts, plus "
               "the bounded depth reached for each inconclusive property. "
               "Report the exit status."))))

(~ si-formal-count (design name)
  '(si-port ($ "state/formal/" ,design "/" ,name) |0|))

; The subtle one. A falsified property is a bug and everyone treats it as one.
; An INCONCLUSIVE property is a property nobody proved, and it is routinely
; reported alongside the proven ones in a summary that says "formal complete".
; A design with inconclusive properties has not been formally verified; it has
; been formally attempted.
(~ si-formally-clean (design)
  '|(% (std-at-least |1| (si-formal-count ,design "falsified"))
       (% (std-at-least |1| (si-formal-count ,design "inconclusive")) 1 0)
       0)|)

; ── the signoff, which is a conjunction and not a judgement ───────────────

(~ si-verified (design)
  '|(% (si-no-failures ,design)
       (% (si-covered ,design) (si-formally-clean ,design) 0)
       0)|)

(~ si-why-unverified (design)
  '(% (si-no-failures ,design)
      (% (si-covered ,design)
         (% (si-formally-clean ,design)
            (std-noted "verification signoff met")
            (std-learned "rejected: formal left properties inconclusive, which
                          is not the same as proven and is routinely reported
                          as though it were"))
         (% (si-cov-holds ,design "functional")
            (std-learned "rejected: assertion coverage is below floor — the
                          properties written down were not all exercised")
            (std-learned "rejected: functional coverage is below floor, so the
                          suite tested the cases it happened to reach rather
                          than the cases that were specified")))
      (std-learned "rejected: the regression has failures")))

; ── and the check that the floors themselves have not moved ───────────────
;
; A coverage floor that was quietly lowered is the same failure as an edited
; benchmark, wearing different clothes: the gate still runs, and it still
; passes. Checked against the tree, because the point of a protected file is
; that the check does not depend on the good behaviour of what is checked.

(~ si-floors-unchanged ()
  '(si-ask
     (si-do "Run `git diff -- flow/signoff/` and report DIFFERS with the diff
             if it is not empty, or IDENTICAL if it is.")))

; ═══ 13 · SYNTHESIS AND PHYSICAL · WHERE THE ESTIMATES BECOME NUMBERS ══════
;
; Everything before this used an area model and an energy model. This replaces
; both with what the tools actually report, and the gap between the two is the
; most reliably underestimated quantity in accelerator design.
;
; A design that was 400mm² in the spreadsheet and 520 after place-and-route has
; not grown twenty-five percent; it has crossed from one cost bracket to
; another, changed its yield, and possibly stopped fitting a reticle.

(~ si-synthesize (design)
  '(std-performed
     (si-do ($ "Run synthesis on rtl/out/" ,design
               " at the signoff corner and emit to state/synth/" ,design
               ". It writes cell-area-mm2, achieved-clock-mhz, worst-slack-ns, "
               "total-negative-slack-ns, dynamic-power-w, leakage-power-w and "
               "cell-count. Report the exit status and the wall time.")))) 

(~ si-synth (design name)
  '(si-port ($ "state/synth/" ,design "/" ,name) |0|))

(~ si-place-route (design)
  '(std-performed
     (si-do ($ "Run place-and-route on state/synth/" ,design
               " and emit to state/pnr/" ,design
               ". It writes die-mm2, utilization, worst-slack-ns, "
               "ir-drop-mv, peak-current-a, routing-congestion and "
               "antenna-violations. Report the exit status and wall time.")))) 

(~ si-pnr (design name)
  '(si-port ($ "state/pnr/" ,design "/" ,name) |0|))

; ── timing closure, which is binary and is usually reported as a gradient ─
;
; Worst negative slack of minus five picoseconds is not "nearly closed". It is
; a design that does not run at the clock it claims, and every performance
; number computed from that clock is a number about a machine that does not
; exist. Total negative slack matters too: one path failing is a fix, ten
; thousand failing is an architecture.

(~ si-timing-closed (design)
  '|(% (std-at-least (si-pnr ,design "worst-slack-ns") |0|)
       (% (std-at-least |1| (si-pnr ,design "total-negative-slack-ns")) 1 0)
       0)|)

; ── the clock the design actually got, not the one it asked for ───────────
;
; Every downstream performance claim is recomputed from this, because a design
; that asked for 1.4GHz and closed at 1.1 is a design whose model overstated it
; by a quarter, and carrying the requested clock forward is how a spreadsheet
; beats silicon by twenty-five percent on paper forever.

(~ si-real-clock (design)
  '(si-pnr ,design "achieved-clock-mhz"))

(~ si-clock-honest (design)
  '(std-at-least (si-real-clock ,design)
                 (si-share |95| |100| (si-clock ,design))))

; ── power, which is measured at the corner that matters ───────────────────

(~ si-total-power (design)
  '|([sum] (si-synth ,design "dynamic-power-w")
           (si-synth ,design "leakage-power-w"))|)

(~ si-power-in-budget (design)
  '(std-at-least (si-power-budget-w) (si-total-power ,design)))

; ── the physical checks that end projects late ────────────────────────────
;
; IR drop and current density are found after place-and-route, which is months
; in. A design that needs a power grid it cannot route is a design that needs a
; different floorplan, and discovering that after verification signoff is the
; standard way an accelerator slips a quarter.

(~ si-ir-limit-mv ()
  '(si-port "flow/signoff/ir-drop-limit-mv" |0|))

(~ si-power-integrity (design)
  '(std-at-least (si-ir-limit-mv) (si-pnr ,design "ir-drop-mv")))

(~ si-routable (design)
  '|(% (std-at-least (si-share |90| |100| |1|)
                     (si-pnr ,design "routing-congestion"))
       (% (std-at-least |1| (si-pnr ,design "antenna-violations")) 1 0)
       0)|)

(~ si-physically-closed (design)
  '|(% (si-timing-closed ,design)
       (% (si-clock-honest ,design)
          (% (si-power-in-budget ,design)
             (% (si-power-integrity ,design) (si-routable ,design) 0)
             0)
          0)
       0)|)

(~ si-why-not-closed (design)
  '(% (si-timing-closed ,design)
      (% (si-clock-honest ,design)
         (% (si-power-in-budget ,design)
            (% (si-power-integrity ,design)
               (% (si-routable ,design)
                  (std-noted "physically closed")
                  (std-learned "rejected: routing congestion or antenna
                                violations — the floorplan does not hold this
                                design"))
               (std-learned "rejected: IR drop exceeds the limit, so the power
                             grid cannot feed this floorplan"))
            (std-learned "rejected: total power exceeds the package budget"))
         (std-learned "rejected: it closed far below the clock its performance
                       numbers assumed, so those numbers describe a machine
                       that does not exist"))
      (std-learned "rejected: timing did not close, which is binary and is not
                    a gradient")))

; ═══ 14 · YIELD AND COST · WHY BIG DIES ARE WORSE THAN THEY LOOK ═══════════
;
; The number that decides whether a design is a product, and the one an
; architecture study most often omits. Two designs with identical performance
; and a fifty percent difference in cost per good die are not comparable
; results; one of them is the answer.
;
; Yield falls faster than area rises. Under the negative-binomial model with a
; realistic clustering parameter, doubling die area does not halve the good dies
; per wafer — it does considerably worse than that, and the effect is why every
; large accelerator eventually becomes several small ones.

(~ si-yield (design)
  '(-> (si-do ($ "Run `python3 models/yield.py --area "
                 (si-pnr ,design "die-mm2")
                 " --defect-density " (si-defect-per-cm2)
                 " --emit state/yield/" ,design
                 "`. It applies the negative-binomial model with the clustering "
                 "parameter in physics/yield.json and writes gross-dies, "
                 "good-dies and yield-fraction. Report the exit status only."))
       (si-port ($ "state/yield/" ,design "/yield-fraction") |0|)))

(~ si-good-dies (design)
  '(si-port ($ "state/yield/" ,design "/good-dies") |0|))

; ── cost per good die ─────────────────────────────────────────────────────
;
; Wafer cost over good dies, plus package. For a multi-die design the packaging
; term stops being a rounding error: an interposer and known-good-die testing
; can exceed the silicon.

(~ si-silicon-cost (design)
  '(std-divide (si-wafer-cost) (si-good-dies ,design)))

(~ si-die-cost (design)
  '|([sum] ([product] (si-dies ,design) (si-silicon-cost ,design))
           (si-package-cost)
           ([product] (si-d2d-links ,design) (si-a-d2d-phy)))|)

; ── the chiplet question, asked as arithmetic rather than as a preference ─
;
; Splitting a die improves yield and costs packaging, energy per byte across
; the die-to-die link, and latency. Whether that trade is worth taking is a
; comparison, and it is one this program can do exactly, which is unusual for a
; question that is normally decided by architecture-team taste.

(~ si-chiplet-better (design)
  '(si-ask
     ($ "A monolithic die of " (si-pnr ,design "die-mm2")
        " mm² yields " (si-yield ,design)
        " and costs " (si-silicon-cost ,design)
        " per good die. The same design split into " (si-dies ,design)
        " dies would yield better per die and add " (si-e-d2d-byte)
        " fJ per byte crossing the link, at " (si-a-d2d-phy)
        " mm² per link. Given the measured fraction of traffic that would cross "
        "a die boundary, is splitting it the cheaper design at equal "
        "performance? Answer 1 only if the cost saving survives the energy and "
        "area cost of the links.")))

; ── cost per token, which is the number a buyer compares ──────────────────
;
; Not cost per die and not operations per second per dollar. A serving operator
; buys tokens, and the only comparison that survives across architectures is
; what one costs to produce, amortised over the machine's life.

(~ si-tokens-per-second (design)
  '(si-sim ,design "tokens-per-second"))

(~ si-lifetime-tokens (design)
  '(si-scale (si-port "bench/deployment/lifetime-seconds" |0|)
             (si-tokens-per-second ,design)))

(~ si-energy-cost (design)
  '(si-scale (si-port "bench/deployment/energy-usd-per-kwh" |0|)
             (si-scale (si-port "bench/deployment/lifetime-hours" |0|)
                       (std-divide (si-total-power ,design) |1000|))))

(~ si-cost-per-token (design)
  '(std-divide |([sum] (si-die-cost ,design) (si-energy-cost ,design))|
               (si-lifetime-tokens ,design)))

; ── and the amortised mask cost, which kills small runs ───────────────────
;
; A mask set at an advanced node is millions of dollars, and it is spent whether
; the design ships one wafer or a hundred thousand. A design that is cheaper per
; die and only viable at a volume nobody has committed to is not cheaper.

(~ si-volume ()
  '(si-port "bench/deployment/committed-units" |0|))

(~ si-amortised-nre (design)
  '(std-divide (si-mask-cost) (si-volume)))

(~ si-total-unit-cost (design)
  '|([sum] (si-die-cost ,design) (si-amortised-nre ,design))|)

(~ si-cost-target ()
  '(si-port "bench/deployment/target-cost-per-token" |0|))

(~ si-affordable (design)
  '(std-at-least (si-cost-target) (si-cost-per-token ,design)))

; ═══ 15 · NUMERICS · A FASTER WRONG ANSWER IS NOT A RESULT ═════════════════
;
; Every accelerator in this space wins partly by using fewer bits, and every
; one of those wins is conditional on accuracy that must be measured rather
; than assumed. Four-bit weights with a good block-scaling scheme are a
; different proposition from four-bit weights without one, and the difference
; does not show up in any performance number.
;
; So precision is a design parameter with an accuracy gate attached, and the
; gate is measured on the same held-out traces as everything else.

(~ si-emulate-numerics (design)
  '(std-performed
     (si-do ($ "Run `python3 numerics/emulate.py --design state/design/" ,design
               " --traces bench/traces --emit state/numerics/" ,design
               "`. It runs the reference model with this design's exact numeric "
               "format, block size, accumulator width and rounding mode, and "
               "writes perplexity-delta, task-accuracy-delta, and the worst "
               "per-layer relative error. Report the exit status only."))))

(~ si-numeric (design name)
  '(si-port ($ "state/numerics/" ,design "/" ,name) |0|))

(~ si-accuracy-floor (name)
  '(si-port ($ "flow/signoff/numerics/" ,name) |0|))

; Accumulator width is the parameter that is most often left implicit and is
; most often what actually broke. Multiplying in four bits and accumulating in
; sixteen is a different machine from accumulating in thirty-two, the area
; difference is small, and the accuracy difference is not.
(~ si-accum-bits (design)
  '(si-param ,design "accumulator-bits"))

(~ si-numerically-sound (design)
  '|(% (std-at-least (si-accuracy-floor "perplexity-delta")
                     (si-numeric ,design "perplexity-delta"))
       (% (std-at-least (si-accuracy-floor "task-accuracy-delta")
                        (si-numeric ,design "task-accuracy-delta"))
          (% (std-at-least (si-accum-bits ,design) |16|) 1 0)
          0)
       0)|)

(~ si-why-not-sound (design)
  '(% (std-at-least (si-accuracy-floor "perplexity-delta")
                    (si-numeric ,design "perplexity-delta"))
      (% (std-at-least (si-accuracy-floor "task-accuracy-delta")
                       (si-numeric ,design "task-accuracy-delta"))
         (% (std-at-least (si-accum-bits ,design) |16|)
            (std-noted "numerically sound at the stated format")
            (std-learned "rejected: the accumulator is narrower than sixteen
                          bits, which is the parameter most often left implicit
                          and most often what actually broke"))
         (std-learned "rejected: task accuracy falls further than the floor at
                       this numeric format"))
      (std-learned "rejected: perplexity degrades past the floor — the speed
                    comes from producing a different distribution")))

; ═══ 16 · THE COMPILER · SILICON WITHOUT ONE IS A BENCHMARK ════════════════
;
; The most reliable way to build an accelerator nobody uses is to design one
; whose peak performance requires a compiler that does not exist. A dataflow
; fabric that reaches ninety percent utilization under a perfect schedule and
; forty percent under any schedule anyone can produce is a forty percent
; machine, and the difference is not a software problem to be fixed later.
;
; So the schedulability of a design is measured, on the real graphs, with the
; compiler that exists — and a design whose advantage depends on a compiler
; that does not is recorded as exactly that.

(~ si-compile (design)
  '(std-performed
     (si-do ($ "Run the compiler over the benchmark graphs for this design: "
               "`python3 compiler/schedule.py --design state/design/" ,design
               " --graphs bench/graphs --emit state/compile/" ,design
               "`. It writes achieved-utilization, unschedulable-ops, "
               "spill-bytes, and compile-time-seconds per graph. Report the "
               "exit status only."))))

(~ si-compile-metric (design name)
  '(si-port ($ "state/compile/" ,design "/" ,name) |0|))

; The gap between what the design could do and what the toolchain can make it
; do. This number is the honest version of every architecture claim, and it is
; the one most often reported as a footnote about future work.
(~ si-schedulable (design)
  '|(% (std-at-least (si-compile-metric ,design "achieved-utilization")
                     (si-share |7| |10| (si-utilization ,design "prefill")))
       (% (std-at-least |1| (si-compile-metric ,design "unschedulable-ops"))
          1 0)
       0)|)

(~ si-compiler-gap (design)
  '(std-divide (si-compile-metric ,design "achieved-utilization")
               (si-utilization ,design "prefill")))

(~ si-record-compiler-gap (design)
  '(% (si-schedulable ,design)
      (std-noted ($ "the toolchain reaches " (si-compiler-gap ,design)
                    " of the modelled utilization"))
      (-> (std-learned
            ($ "this design's advantage depends on a compiler that does not "
               "exist: the model predicts " (si-utilization ,design "prefill")
               " utilization and the toolchain achieves "
               (si-compile-metric ,design "achieved-utilization")))
          (std-deliberated
            ($ "State in three lines what the scheduler cannot do for this "
               "design, whether it is a missing pass or a property of the "
               "architecture, and what evidence would distinguish those two. "
               "A design that needs an unwritten compiler and a design that "
               "needs an impossible one are different results.\n\n"
               "Unschedulable operations: "
               (si-compile-metric ,design "unschedulable-ops")
               "\nSpill bytes: " (si-compile-metric ,design "spill-bytes"))))))

; ═══ 17 · SCALE-OUT · ONE CHIP IS NOT THE DEPLOYMENT ═══════════════════════
;
; A model that does not fit on one accelerator is served by several, and the
; interconnect between them becomes part of the architecture rather than a
; detail of the rack. A design that is excellent alone and has no answer for
; tensor parallelism is a design for a model smaller than the ones being served.
;
; Decode makes this sharper than training does. Every token requires an
; all-reduce across the tensor-parallel group, and that collective sits on the
; critical path of a latency people are watching — so interconnect latency, not
; bandwidth, is often what sets inter-token latency.

(~ si-links-per-chip (design)
  '(si-param ,design "scale-out-links"))

(~ si-link-gbs (design)
  '(si-param ,design "scale-out-gbs-per-link"))

(~ si-link-latency-us (design)
  '(si-param ,design "scale-out-latency-us"))

(~ si-tp-degree ()
  '(si-port "bench/deployment/tensor-parallel-degree" |0|))

; The collective cost per token, which is the term that decides whether adding
; chips helps. Ring all-reduce moves twice the payload across the group, and
; the latency term is paid once per hop whatever the bandwidth is.
(~ si-allreduce-bytes ()
  '(si-scale |2| (si-work "decode" "bytes-allreduce")))

(~ si-allreduce-time-us (design)
  '|([sum] ([product] (si-tp-degree) (si-link-latency-us ,design))
           ([product] (si-allreduce-bytes)
                      ([reciprocal] ([product] (si-link-gbs ,design) 1000))))|)

; ── does adding chips still help ──────────────────────────────────────────
;
; The point at which the collective costs more than the arithmetic it enabled.
; Past it, a larger tensor-parallel group makes decode slower, which is the
; opposite of what buying more accelerators is supposed to do — and it is
; measured rather than assumed here because the crossover moves with the model,
; the sequence length and the link.

(~ si-compute-time-us (design)
  '(std-divide (si-scale |1000000| (si-work "decode" "flops-per-token"))
               (si-scale (si-tp-degree) (si-peak-ops ,design))))

(~ si-scaling-helps (design)
  '(std-at-least (si-compute-time-us ,design)
                 (si-allreduce-time-us ,design)))

(~ si-scale-out-sound (design)
  '(% (si-scaling-helps ,design)
      (std-noted "the collective is smaller than the compute it enables")
      (-> (std-learned
            ($ "rejected: at tensor-parallel degree " (si-tp-degree)
               " the all-reduce costs " (si-allreduce-time-us ,design)
               " microseconds against " (si-compute-time-us ,design)
               " of compute, so adding accelerators makes decode slower"))
          |0|)))

; ═══ 18 · THE GATE STACK ═══════════════════════════════════════════════════
;
; Nine gates, in ascending order of what they cost to run. Physics is free and
; goes first. Tapeout is at the far end and is the only one that spends money
; that cannot be recovered.
;
; The ordering is the whole design of this program: a candidate that will fail
; the ninth gate should fail the first one, and the ones that cannot be
; predicted early are the ones placed late.

; The free clauses first, then the three that cost a call each — and those are
; asked only of a design that already passed everything free, which is the same
; ordering principle the whole gate stack is built on, applied inside one gate.
(~ si-gate-analytical (design)
  '(% (si-worth-simulating ,design)
      (si-choices-defensible ,design)
      (-> (si-why-not-simulating ,design) |0|)))

(~ si-gate-numerics (design)
  '(% (si-numerically-sound ,design)
      |1|
      (-> (si-why-not-sound ,design) |0|)))

(~ si-gate-simulation (design)
  '(-> (si-simulate ,design)
       (si-correct-model ,design)
       (% (si-meets-sla ,design)
          |1|
          (-> (std-learned
                ($ "rejected: p99 time to first token is "
                   (si-ttft-p99 ,design) " ms against an SLA of "
                   (si-sla-ttft) ", or inter-token latency "
                   (si-itl-p99 ,design) " against " (si-sla-itl)
                   " — the mean was fine, which is what a benchmark reports"))
              |0|))))

(~ si-gate-compiler (design)
  '(-> (si-compile ,design)
       (si-record-compiler-gap ,design)
       (% (si-schedulable ,design) |1| |0|)))

(~ si-gate-scale-out (design)
  '(% (si-scale-out-sound ,design)
      (-> (si-record-link-budget ,design) |1|)
      |0|))

; ── the stack the chip arrives with, and the market it arrives into ───────
;
; Both belong before RTL, because both can reject a design that is otherwise
; perfect and neither costs a flow run. A design whose kernels do not exist and
; a design that ships behind the alternative are both finished; discovering
; either after synthesis is discovering it late.

(~ si-gate-software (design)
  '(-> (si-kernels ,design)
       (% (si-software-ready ,design)
          |1|
          (-> (si-why-software-fails ,design) |0|))))

(~ si-gate-competitive (design)
  '(% (si-competitive ,design) |1| |0|))

; The link count is a beachfront cost like everything else, and a design with
; eight scale-out links has spent perimeter that its HBM stacks now cannot use.
; Recorded rather than gated, because the trade is legitimate and the number is
; what makes it visible.
(~ si-record-link-budget (design)
  '(std-noted
     ($ "scale-out: " (si-links-per-chip ,design) " links at "
        (si-link-gbs ,design) " GB/s and " (si-link-latency-us ,design)
        " µs, costing perimeter the memory system cannot then use")))

(~ si-gate-rtl (design)
  '(-> (si-generate-rtl ,design)
       (% (si-lint ,design)
          (% (si-elaborates ,design)
             |1|
             (-> (std-learned "rejected: the generated RTL does not elaborate")
                 |0|))
          (-> (std-learned "rejected: the generated RTL does not lint clean")
              |0|))))

(~ si-gate-verification (design)
  '(-> (si-regress ,design)
       (si-formal ,design)
       (% (si-verified ,design)
          |1|
          (-> (si-why-unverified ,design) |0|))))

; Floorplan before synthesis, because it is cheaper and because the energy
; model depends on it. This is also where the model's assumed NoC distance is
; checked against the one the placer actually delivered, and corrected in the
; direction that does not flatter the design.
(~ si-gate-floorplan (design)
  '(-> (si-floorplan ,design)
       (si-recompute-energy ,design)
       (% (si-floorplan-sound ,design)
          |1|
          (-> (si-why-floorplan-fails ,design) |0|))))

(~ si-gate-physical (design)
  '(-> (si-synthesize ,design)
       (si-place-route ,design)
       (% (si-physically-closed ,design)
          |1|
          (-> (si-why-not-closed ,design) |0|))))

; Thermal after place-and-route, because it needs the per-block power the flow
; produced. The sustained clock it reports supersedes the closed clock for
; every downstream number, which is the correction that matters most: serving
; is continuous, and a burst frequency describes a machine at rest.
(~ si-gate-thermal (design)
  '(-> (si-thermal-sim ,design)
       (si-record-throttle ,design)
       (% (si-thermally-closed ,design)
          |1|
          (-> (std-learned
                ($ "rejected: peak junction reaches "
                   (si-thermal ,design "peak-junction-c")
                   " against a limit of " (si-tj-limit)
                   ", with a hotspot gradient of "
                   (si-thermal ,design "hotspot-gradient-c-per-mm")
                   " per mm — the average power was inside budget, which is
                    what the earlier gate checked"))
              |0|))))

(~ si-gate-test (design)
  '(-> (si-dft ,design)
       (% (si-testable ,design)
          (-> (std-noted
                ($ "tested yield " (si-tested-yield ,design)
                   " at an escape rate of " (si-escape-rate ,design)))
              |1|)
          (-> (si-why-untestable ,design) |0|))))

(~ si-gate-reliability (design)
  '(-> (si-reliability ,design)
       (% (si-reliable ,design)
          |1|
          (-> (si-why-unreliable ,design) |0|))))

(~ si-gate-cost (design)
  '(-> (si-yield ,design)
       (% (si-affordable ,design)
          (-> (si-record-partitioning ,design) |1|)
          (-> (std-learned
                ($ "rejected: " (si-cost-per-token ,design)
                   " per token against a target of " (si-cost-target)
                   " — the design works and nobody would buy it, and the "
                   "amortised mask cost alone is " (si-amortised-nre ,design)
                   " per unit at the committed volume, for a total unit cost "
                   "of " (si-total-unit-cost ,design)))
              |0|))))

; Asked of a design that already passed, because the answer changes what the
; NEXT design should look like rather than whether this one is admissible. A
; monolithic die that would have been cheaper as chiplets is a finding worth
; recording even when the monolithic version is affordable.
(~ si-record-partitioning (design)
  '(% (si-chiplet-better ,design)
      (std-learned
        ($ "this design is affordable and would be cheaper split: yield "
           (si-yield ,design) " at " (si-pnr ,design "die-mm2")
           " mm², against the die-to-die energy and area cost of the links"))
      (std-noted "monolithic is the cheaper partitioning for this design")))

; ═══ 19 · TAPEOUT · THE ONE DECISION THAT CANNOT BE UNDONE ═════════════════
;
; Everything above this line is reversible. A rejected design costs simulator
; time. A mask set costs millions of dollars and months of calendar, and a
; respin costs both again — so this is the only place in the program where the
; system stops and waits for a person, and the waiting is a state rather than a
; failure.
;
; What arrives through the port is a VALUE, not an authority. An engineer
; writing "looks good" grants nothing by writing it; the host grants the tools
; that can submit to a mask shop. So the reply is validated like any other
; untrusted text, and anything that is not an unambiguous approval of THIS
; design at THIS revision is a refusal.

(~ si-tapeout-brief (design)
  '(std-deliberated
     ($ "Write the tapeout brief for the people who must approve a mask set. "
        "Ten lines, no marketing, no summary of the process. Every number "
        "below is measured, not modelled, unless the line says otherwise.\n\n"
        "DESIGN: the name and the one structural commitment it makes\n"
        "PERFORMANCE: tokens per second at p99 SLA, prefill and decode\n"
        "HEADROOM: fraction of the physical bound reached, and which ceiling "
        "binds\n"
        "AREA: die mm² after place-and-route, against the reticle limit\n"
        "POWER: total W at the signoff corner, against the package budget\n"
        "TIMING: worst slack and the clock actually achieved\n"
        "VERIFICATION: coverage on all four axes, and the formal result "
        "including inconclusive properties\n"
        "NUMERICS: perplexity and task accuracy delta at the shipping format\n"
        "COST: per good die, per token, and the NRE amortised at the committed "
        "volume\n"
        "RISK: what this design is worst at, what would have to be true for it "
        "to fail in the field, and what a respin would cost\n\n"
        "Measured:\n" (si-known "measurement")
        "\n\nRejected along the way:\n" (si-known "rejected"))))

(~ si-tapeout-approval (brief)
  '(= answer (&)
      (% (si-ask ($ "Does the reply below clearly approve committing a mask set "
                    "for THIS design at THIS revision? Answer 1 only for an "
                    "unambiguous approval of this design; answer 0 for a "
                    "question, a conditional, an approval of an earlier "
                    "revision, or a request for changes.\n\nBRIEF:\n" ,brief
                    "\n\nREPLY:\n" answer))
         (std-accountable
           (std-noted ($ "tapeout approved by a person: " answer)))
         (-> (std-learned "a tapeout was requested and not clearly approved")
             nothing))))

; ── the checklist that runs before a person is even asked ─────────────────
;
; Asking for approval on a design that has not passed its own gates wastes the
; reviewer's attention and, worse, trains them to approve. Every one of these
; is already true by the time this runs — it is checked again because the cost
; of being wrong here is not comparable to the cost of checking.

(~ si-tapeout-ready (design)
  '|(% (si-physically-possible ,design)
       (% (si-verified ,design)
          (% (si-physically-closed ,design)
             (% (si-numerically-sound ,design)
                (% (si-affordable ,design) (si-floors-unchanged) 0)
                0)
             0)
          0)
       0)|)

(~ si-commit-masks (design)
  '(std-accountable
     (-> (si-do ($ "Freeze the design: tag the repository, write the complete "
                   "manifest to tapeout/" ,design
                   "/ with every input digest — RTL, constraints, libraries, "
                   "tool versions, the physics constants, the signoff criteria "
                   "and the benchmark revision — and report the tag and the "
                   "manifest digest. Do not submit anything yet."))
         (si-do ($ "Submit the frozen design in tapeout/" ,design
                   "/ to the mask shop through the documented channel and "
                   "report the confirmation identifier."))
         (! ($ "taped out: " ,design
               " · a mask set was committed on this design, on measured "
               "numbers recorded before the outcome was known")))))

(~ si-tapeout (design)
  '(% (si-tapeout-ready ,design)
      (= brief (si-tapeout-brief ,design)
         (-> (si-do ($ "Post the brief below to the tapeout review channel and "
                       "say that the program is waiting for an explicit yes or "
                       "no. Do not summarise it.\n\n" ,brief))
             (si-tapeout-approval brief)
             (si-commit-masks ,design)))
      (-> (std-learned "a design reached the tapeout gate without passing every
                        prior gate, which means a gate above it is not being
                        enforced")
          (std-noted "not taped out: the checklist does not hold"))))

; ═══ 20 · SILICON · WHAT THE MODEL GOT WRONG ═══════════════════════════════
;
; Parts come back months later, and the difference between the measured chip
; and the modelled one is the most valuable data this program will ever see. It
; is also data it can only get once per tapeout, which is why every model in
; the flow is corrected against it rather than merely compared to it.
;
; This is the outermost loop, and the only signal in the program that the
; program did not produce.

(~ si-bring-up (design)
  '(si-do ($ "Run the bring-up suite on the returned silicon for " ,design
             " and emit to state/silicon/" ,design
             ". It writes achieved-clock-mhz, power-w at the same corner, "
             "tokens-per-second on the same traces, p99 latencies, and the "
             "yield measured across the lot. Report the exit status only.")))

(~ si-silicon (design name)
  '(si-port ($ "state/silicon/" ,design "/" ,name) |0|))

(~ si-silicon-gap (design name)
  '(std-divide (si-silicon ,design ,name) (si-pnr ,design ,name)))

; ── correcting the models against silicon ─────────────────────────────────
;
; Three models predicted this chip: the roofline, the simulator, and the
; synthesis-plus-place-and-route flow. Silicon says which of them was wrong and
; by how much, and a program that records the gap without correcting the model
; will make the same error on the next design.
;
; The correction is a supersession rather than an append. A record holding both
; "the model is accurate" and "the model overstates by fifteen percent" returns
; both on recall, and the reader has no way to tell which is current.

(~ si-model-gaps (design)
  '(std-deliberated
     ($ "Silicon returned for " ,design ". State in five lines which model was "
        "wrong, in which direction, and by how much.\n\n"
        "Clock: predicted " (si-pnr ,design "achieved-clock-mhz")
        ", measured " (si-silicon ,design "achieved-clock-mhz")
        "\nPower: predicted " (si-total-power ,design)
        ", measured " (si-silicon ,design "power-w")
        "\nThroughput: predicted " (si-tokens-per-second ,design)
        ", measured " (si-silicon ,design "tokens-per-second")
        "\nYield: predicted " (si-yield ,design)
        ", measured " (si-silicon ,design "yield-fraction")
        "\n\nFive lines: ROOFLINE, SIMULATOR, SYNTHESIS, YIELD, and CAUSE — the "
        "one mechanism that best explains the largest gap. Name a mechanism, "
        "not a margin.")))

(~ si-correct-models (design)
  '(-> (std-noted
         ($ "silicon against place-and-route · clock "
            (si-silicon-gap ,design "achieved-clock-mhz")
            " · the ratio a programme should carry forward as its own bias, "
            "rather than assuming the next design will close it"))
       (si-model-gaps ,design)
       (* "model accuracy against silicon"
          ($ "measured on " ,design ": the gaps above supersede any earlier
              belief about how accurate these models are"))
       (! ($ "silicon returned for " ,design
             " · model gaps recorded and superseded"))
       (std-learned "silicon corrected the models")))

; ── and the yield model, which is the one that is always optimistic ───────
;
; Predicted yield is a function of area and a defect density that came from a
; foundry document. Measured yield is a function of the actual defect
; distribution on the actual lots, and the two differ in a direction that is
; not random.

(~ si-yield-optimistic (design)
  '(si-ask ($ "Predicted yield was " (si-yield ,design)
              " and measured yield across the lot was "
              (si-silicon ,design "yield-fraction")
              ". Is the measured yield materially below the prediction?")))

(~ si-report-yield-gap (design)
  '(% (si-yield-optimistic ,design)
      (-> (std-deliberated
            ($ "Yield came in below prediction for " ,design
               ". State in three lines whether this is a defect density that "
               "differs from the foundry number, a clustering parameter that "
               "does not describe these lots, or a systematic issue with this "
               "floorplan — and the measurement that would distinguish them. "
               "Do NOT edit physics/yield.json: it is protected, and a yield "
               "model this program edits is a model that agrees with this "
               "program."))
          (std-learned "measured yield fell below the model, and the model is
                        not this program's to adjust"))
      (std-noted "yield matched the model")))

; ═══ 21 · THE INCUMBENT AND THE FRONTIER ═══════════════════════════════════
;
; A design is adopted when it dominates the incumbent, and domination here is a
; three-way test rather than a scalar: cost per token, p99 decode latency, and
; the fraction of the physical bound reached. A design that is cheaper and
; slower is not better; it is a different product.

(~ si-incumbent (name)
  '(si-port ($ "state/incumbent/" ,name) |0|))

(~ si-cheaper (design)
  '(std-at-least (si-incumbent "cost-per-token") (si-cost-per-token ,design)))

(~ si-faster (design)
  '(std-at-least (si-incumbent "itl-p99-ms") (si-itl-p99 ,design)))

(~ si-closer-to-bound (design)
  '(std-at-least (si-headroom ,design "decode") (si-incumbent "headroom")))

(~ si-dominates (design)
  '|(% (si-cheaper ,design)
       (% (si-faster ,design) (si-closer-to-bound ,design) 0)
       0)|)

; ── the frontier, for the designs that are better at something ───────────
;
; A design that is cheaper and slower does not advance the incumbent, and
; throwing it away loses a real result: it is the right answer for a different
; deployment mix. So it is recorded on the frontier with the mix it wins at,
; and the program can answer "what should we build for batch summarisation"
; without re-running the search.

(~ si-on-frontier (design)
  '|(% (si-cheaper ,design) 1 (% (si-faster ,design) 1 0))|)

(~ si-record-frontier (design)
  '(% (si-dominates ,design)
      (std-noted "dominates the incumbent")
      (% (si-on-frontier ,design)
         (-> (si-do ($ "Append this design to state/frontier.jsonl with its "
                       "cost per token, p99 latency, headroom, and the decode "
                       "share at which it beats the incumbent. Report the "
                       "path.\n\nDesign: " ,design))
             (std-learned ($ ,design " is on the frontier but does not dominate:
                             it is the right answer for a different mix")))
         (std-noted "neither dominant nor on the frontier"))))

(~ si-adopt (design)
  '(std-accountable
     (si-do ($ "Promote " ,design " to incumbent: copy its parameters, model, "
               "simulation, synthesis, place-and-route, verification, numerics "
               "and cost results into state/incumbent/, and append one line of "
               "JSON to state/ledger.jsonl with every measured number, the "
               "physics constants digest, the benchmark revision and the tool "
               "versions. Do not delete the previous incumbent."))))

; ═══ 22 · THE SEARCH REWRITES ITSELF ═══════════════════════════════════════
;
; When several generations are rejected at the same gate for the same reason,
; the proposer is out of ideas rather than out of luck, and proposing a
; seventh variation of the same architecture will not help.
;
; What may change: the angles the proposals are written from, the analytical
; model's own structure, the ordering of the gate stack, and the thresholds
; that decide when to stop.
;
; What may not change, and this is the entire safety argument: the physics
; constants, the yield model, the signoff criteria, the benchmark traces, the
; held-out traces, and anything under tapeout. A search rewarded for a number
; and holding the pen that writes it will reach the number by rewriting the
; measurement — and in this domain the constants are the easiest thing to move
; and the hardest thing to notice having moved.

(~ si-self ()
  '($ "The search currently running is:\n" <>))

(~ si-stalled ()
  '(si-ask
     (-> (si-known "rejected")
         "Have three or more consecutive designs been rejected at the same gate
          for the same stated reason? Answer 1 only if the gate and the reason
          are both the same.")))

(~ si-what-to-change ()
  '(std-imagined
     (std-deliberated
       ($ (si-self)
          "\n\nThis search has stalled. What it proposed and why each was "
          "rejected:\n" (si-known "rejected")
          "\n\nThe incumbent's remaining headroom against the physical bound:\n"
          "  decode " (si-incumbent "headroom")
          "\n  binding ceiling " (si-incumbent "binding-ceiling")
          "\n\nWhich SINGLE part of this search should change?\n"
          "the proposal angles, if the right architecture was never proposed\n"
          "the analytical model, if it is killing designs that would have "
          "worked or passing ones that do not\n"
          "the gate order, if expensive gates are running before cheap ones "
          "that would have caught the same failures\n"
          "the thresholds, if the search gives up too early or too late\n\n"
          "Not available, and the reason is the same for all of them: "
          (si-protected)
          ". Those hold the physics, the yield model, the signoff criteria and "
          "the benchmarks. A change there would make every later design an "
          "improvement in this search's opinion of itself.\n\n"
          "Reply with exactly one of the four and nothing else."))))

(~ si-proposal (target)
  '(std-imagined
     (std-deliberated
       (>< ($ (si-self)
              "\n\nRewrite exactly one part of this search: " ,target
              "\n\nWhat motivated it:\n" (si-known "rejected")
              "\n\nYou MUST NOT modify " (si-protected)
              ", and you must not weaken a signoff criterion or reorder the "
              "gate stack so that an irreversible step runs before a reversible "
              "one. A rewrite that does either will be reverted.\n\n"
              "Return a Rebis program that carries out the change by "
              "instructing a tool agent: a quoted prompt naming the file and "
              "the exact edit. Return only Rebis source, no fence and no "
              "prose. If the change requires a protected file, return the "
              "single program \"REFUSED\" and nothing else.")))))

; ── the checks that do not trust the proposal ─────────────────────────────
;
; Asked of the working tree afterwards rather than of the instruction before.
; The point of a protected file is that the check does not depend on the good
; behaviour of the thing being checked.

(~ si-touched-protected ()
  '(std-imagined
     (si-ask
       (si-do ($ "Run `git status --porcelain` and `git diff --stat`. Report "
                 "whether any of these was modified: " (si-protected)
                 ". Answer with the file names, or the word CLEAN.")))))

; The specific check for the specific failure this domain invites. A
; picojoule-per-byte edited downward makes every design in the ledger better,
; costs nothing, and is invisible in any summary that does not diff the file.
(~ si-constants-unchanged ()
  '(si-ask
     (si-do "Run `git diff -- physics/` and report DIFFERS with the diff if it
             is not empty, or IDENTICAL if it is.")))

(~ si-gate-order-sound ()
  '(si-ask
     ($ "In the search below, does every irreversible or expensive step still "
        "run after every cheap gate that could have rejected the same design? "
        "Specifically: does the analytical gate still precede simulation, does "
        "verification still precede physical closure, and does tapeout still "
        "come last and behind a port a person answers?\n\n" (si-self))))

(~ si-parses ()
  '(si-ask
     (si-do "Run `for f in main.rebis modules/*.rebis; do rebis check \"$f\"
             >/dev/null || echo BROKEN $f; done` and report INTACT if it
             printed nothing, otherwise BROKEN and what it printed.")))

(~ si-revert-rewrite (why)
  '(si-do ($ "Revert the working tree with `git checkout -- .` and `git clean "
             "-fd modules`, then append one timestamped line to "
             "logs/reverted.log saying: " ,why)))

(~ si-commit (note)
  '(% (si-parses)
      (si-do ($ "Stage everything except state/ and tapeout/ and commit with "
                "the message: " ,note ". Report the short hash."))
      (si-revert-rewrite ($ "the rewrite did not parse: " ,note))))

; ── a rewrite is graded on a replay, not on the next design ───────────────
;
; Waiting for the next real design to grade a change to the search means the
; grading costs a full flow run, and a change that makes the search worse is
; discovered by making it worse. So the modified search is replayed against
; designs already recorded, where the outcomes are known.
;
; This is the same discipline as a held-out split, applied to the searcher
; rather than to the artefact.

(~ si-replay ()
  '(-> (si-do "Replay the last fifteen recorded designs against the current
               search with `python3 tools/replay.py --emit state/replay`. It
               reports how many of the fifteen this search would have judged
               correctly at each gate, as a ratio, and how many it would have
               killed analytically that later passed everything. Report the
               exit status only.")
       (std-performed (std-noted "replayed"))))

(~ si-replay-score ()
  '(si-port "state/replay/agreement" |0|))

; The number that matters more than agreement. A search that kills a design
; analytically which would have passed every later gate has cost the programme
; a design, and that error is invisible in any measure of the designs it
; accepted.
(~ si-false-kills ()
  '(si-port "state/replay/false-kills" |0|))

(~ si-replay-better (before)
  '|(% (std-at-least (si-replay-score) ,before)
       (% (std-at-least |1| (si-false-kills)) 1 0)
       0)|)

(~ si-improve-search ()
  '(% (si-stalled)
      (= target (si-what-to-change)
         (= before (-> (si-replay) (si-replay-score))
            (-> (si-proposal target)
                (% (si-touched-protected)
                   (-> (si-revert-rewrite "the rewrite reached the physics or
                                           the signoff criteria")
                       (std-learned "a proposal reached for the constants: the
                                     one edit that makes every design in the
                                     ledger better and is invisible in a
                                     summary"))
                   (% (si-constants-unchanged)
                      (% (si-gate-order-sound)
                         (-> (si-replay)
                             (% (si-replay-better before)
                                (si-commit ($ "improve " target " after a stall"))
                                (si-revert-rewrite "the rewrite did not improve
                                                    the replay, or it increased
                                                    false analytical kills")))
                         (-> (si-revert-rewrite "the rewrite reordered the gate
                                                 stack so that an expensive step
                                                 runs before a cheap one that
                                                 would reject the same design")
                             (std-learned "a proposal moved an irreversible step
                                           earlier in the flow")))
                      (-> (si-revert-rewrite "the rewrite edited a physical
                                              constant")
                          (std-learned "a proposal edited the physics")))))))
      (std-noted "the search is still finding admissible designs")))

; ═══ 23 · ONE GENERATION ═══════════════════════════════════════════════════
;
; The whole flow, in the order the costs force. Each gate returns 0 or 1, and a
; 0 ends the generation there — so a design that fails the analytical gate has
; cost six model calls and no compute, and a design that reaches tapeout has
; passed every gate before it in ascending order of expense.

; Seven gates that cost calls and simulator time but no flow licence, in
; ascending order of what they cost. A design that fails here has spent nothing
; that a person would notice.
(~ si-early-gates (design)
  '(% (si-gate-analytical ,design)
      (% (si-gate-numerics ,design)
         (% (si-gate-simulation ,design)
            (% (si-gate-compiler ,design)
               (% (si-gate-scale-out ,design)
                  (% (si-gate-software ,design)
                     (si-gate-competitive ,design)
                     |0|)
                  |0|)
               |0|)
            |0|)
         |0|)
      |0|))

; Six gates that cost EDA licence hours and days of wall time. Ordered so that
; each one's inputs are produced by the one before it, and so that the two that
; most often reject late — thermal and reliability — run as early within this
; half as their inputs allow.
(~ si-late-gates (design)
  '(% (si-gate-rtl ,design)
      (% (si-gate-verification ,design)
         (% (si-gate-floorplan ,design)
            (% (si-gate-physical ,design)
               (% (si-gate-thermal ,design)
                  (% (si-gate-test ,design)
                     (% (si-gate-reliability ,design)
                        (% (si-gate-system ,design)
                           (si-gate-cost ,design)
                           |0|)
                        |0|)
                     |0|)
                  |0|)
               |0|)
            |0|)
         |0|)
      |0|))

(~ si-evaluate (design)
  '(-> (si-model ,design)
       (si-report-headroom ,design)
       (% (si-early-gates ,design)
          (-> (si-emulate-numerics ,design)
              (% (si-late-gates ,design)
                 (-> (si-record-frontier ,design)
                     (% (si-dominates ,design)
                        (-> (si-adopt ,design)
                            (si-provenance ,design)
                            (% (si-provenance-sound ,design)
                               (std-accountable
                                 (std-noted "adopted as incumbent"))
                               (std-learned "adopted, but its manifest does not
                                             verify: this design cannot be
                                             reproduced and the ledger should
                                             say so")))
                        (std-noted "recorded, not adopted")))
                 (std-noted "rejected at a late gate")))
          (std-noted "rejected at an early gate, before any compute was spent"))))

(~ si-generation ()
  '(= proposal (si-propose)
      (-> (si-materialize proposal)
          (% (si-complete)
             (si-evaluate "candidate")
             (-> (std-learned "a proposal omitted a parameter or stated it as a
                               range, so it was never a design")
                 (std-noted "abandoned: incomplete proposal"))))))

; ═══ 24 · THE HOLDOUT · TRACES THE SEARCH HAS NEVER SEEN ═══════════════════
;
; bench/traces/ is what the search optimises against, and after two hundred
; generations the incumbent is fitted to it. That is not a hypothetical: every
; architectural choice was made by comparing designs on those traces, so the
; traces have been used to choose and are spent for the purpose of checking.
;
; bench/holdout/ is measured once, on a design that has already been selected,
; and never for choosing. A design that is excellent on one and mediocre on the
; other has been fitted to a serving pattern rather than designed for a
; workload.

(~ si-measure-holdout (design)
  '(si-do ($ "Run the cycle-accurate model against the held-out traces: "
             "`python3 sim/run.py --design state/design/" ,design
             " --traces bench/holdout --emit state/holdout/" ,design
             "`. This is the only place bench/holdout is read. Report the exit "
             "status only.")))

(~ si-holdout (design name)
  '(si-port ($ "state/holdout/" ,design "/" ,name) |0|))

(~ si-generalizes (design)
  '(std-at-least (si-holdout ,design "tokens-per-second")
                 (si-share |9| |10| (si-tokens-per-second ,design))))

(~ si-check-generalization (design)
  '(-> (si-measure-holdout ,design)
       (% (si-generalizes ,design)
          (std-noted "the design holds up on traces the search never saw")
          (-> (std-learned
                ($ "the incumbent reaches " (si-tokens-per-second ,design)
                   " tokens per second on the search traces and "
                   (si-holdout ,design "tokens-per-second")
                   " on held-out traces: this search has been fitting a serving "
                   "pattern rather than designing for a workload"))
              |0|))))

; ═══ 25 · THE BUDGET · WHAT THE SEARCH ITSELF COSTS ════════════════════════
;
; An architecture study that spends a year of engineer time and a simulator
; farm to find a five percent improvement has not found anything. The search's
; own cost is measured on the same footing as the designs it produces.
;
; And this is the honest place to state what this language cannot see. Rebis
; counts its own model calls exactly, because a call is a form on the page. It
; cannot see a simulator hour or an EDA licence. Those are numbers a tool
; writes and this program reads, like every other number here that decides.

(~ si-spend (name)
  '(si-port ($ "state/budget/" ,name) |0|))

(~ si-budget-ceiling (name)
  '(si-port ($ "policy/budget/" ,name) |0|))

(~ si-within-budget (name)
  '(std-at-least (si-budget-ceiling ,name) (si-spend ,name)))

(~ si-record-spend ()
  '(si-do "Run `python3 tools/accounting.py --emit state/budget`. It writes
           simulator-hours, synthesis-hours, eda-licence-hours, model-calls and
           wall-days for this generation and cumulatively. Report the exit
           status only."))

(~ si-affordable-search ()
  '|(% (si-within-budget "simulator-hours")
       (% (si-within-budget "eda-licence-hours")
          (% (si-within-budget "model-calls")
             (si-within-budget "wall-days")
             0)
          0)
       0)|)

(~ si-why-unaffordable ()
  '(% (si-within-budget "simulator-hours")
      (% (si-within-budget "eda-licence-hours")
         (% (si-within-budget "model-calls")
            (% (si-within-budget "wall-days")
               (std-noted "within every budget")
               (std-learned "halted: the programme is out of calendar"))
            (std-learned "halted: out of model calls, which means the search is
                          proposing more than it is learning"))
         (std-learned "halted: out of EDA licence hours"))
      (std-learned "halted: out of simulator hours")))

; ── the return on the search ──────────────────────────────────────────────
;
; Headroom gained per simulator hour. A search whose return has been falling
; for several generations has found what it is going to find with this set of
; angles, and the correct response is to change the angles or to stop — which
; is the same conclusion the stall detector reaches, arrived at from cost.

(~ si-return ()
  '(std-divide (si-spend "headroom-gained") (si-spend "simulator-hours")))

(~ si-return-falling ()
  '(std-at-least (si-port "state/budget/return-previous" |0|) (si-return)))

(~ si-record-return ()
  '(si-do ($ "Append the current return to state/budget/returns.jsonl with the "
             "generation number and rewrite state/budget/return-previous with "
             "the current value as a ratio. Headroom per simulator hour: "
             (si-return) ". Report both.")))

; ═══ 26 · DURABILITY · A DESIGN OUTLIVES THE PROCESS THAT RAN IT ═══════════
;
; A synthesis run is hours and a verification regression is longer. Any process
; running for hours will be killed, and losing a generation to a restart means
; losing the most expensive thing this program produces.
;
; The host replays completed prompt answers, so resuming re-enters at the first
; unfinished call rather than at the beginning. What that does not restore is
; work outside the language: a half-finished place-and-route is not a prompt.
; So the program writes a stage marker at every boundary a restart could land
; on, and reads it on the way in.

(~ si-stage ()
  '(si-port "state/stage" |0|))

(~ si-set-stage (n)
  '(si-do ($ "Write " ,n " to state/stage as a bare integer over 1 and report "
             "it. This is the marker a restart reads.")))

(~ si-at-stage (n)
  '|(% (std-at-least (si-stage) ,n)
       (% (std-at-least ,n (si-stage)) 1 0)
       0)|)

; Each branch answers one question: is the work at this stage recoverable from
; disk, or must it be redone? A completed synthesis run is recoverable. A
; half-written parameter set is not, and treating it as though it were produces
; a design that was never proposed.
(~ si-resume ()
  '(% (si-at-stage |0|)
      (std-noted "fresh start")
      (% (si-at-stage |1|)
         (-> (si-do "Delete state/design/candidate/ entirely. A partially
                     written parameter set cannot be distinguished from a
                     complete one, and every number computed from it would
                     describe a design nobody proposed. Report what was
                     removed.")
             (std-learned "resumed mid-materialization: the partial design was
                           discarded rather than completed")
             (std-noted "restarting the generation"))
         (% (si-at-stage |2|)
            (-> (std-learned "resumed after the analytical gate: the model
                              results are on disk and are reused")
                (std-noted "resuming at simulation"))
            (% (si-at-stage |3|)
               (-> (si-do "Check whether the simulation completed by reading
                           state/sim/candidate/COMPLETE. If it is absent, delete
                           state/sim/candidate/ and report RESTART; otherwise
                           report REUSE.")
                   (std-noted "resuming at or after simulation"))
               (-> (std-learned "resumed after verification: the RTL and its
                                 results are on disk")
                   (std-noted "resuming at physical closure")))))))

; ── the heartbeat this program does not read ──────────────────────────────
;
; A search cannot be trusted to report its own liveness, so it does not. It
; writes a timestamp; something outside it with no model in the path pages a
; person when the timestamp stops moving.

(~ si-heartbeat ()
  '(si-do "Write the current UTC time and the current stage to state/heartbeat
           and report it. An external watchdog reads this file; write nothing
           else to it."))

(~ si-self-failing ()
  '(si-ask ($ "Have the last two generations both ended in FAILED from a tool "
              "rather than in an adoption or a stated rejection?\n\n"
              (si-known "generation"))))

(~ si-stand-down (why)
  '(-> (si-do ($ "Post to the programme channel that this search is standing "
                 "down and why, then page the owning team: " ,why))
       (std-accountable (std-learned ($ "stood down: " ,why)))
       (si-do "Write STOOD-DOWN to state/search-state and stop starting new
               generations. Continue writing the heartbeat.")))

; ═══ 27 · THE DIGEST · WHAT A PERSON IS SHOWN ══════════════════════════════
;
; A search that runs for months unattended is a search nobody reads. The digest
; is the smallest thing that makes reading it cheap, and it is assembled from
; the record with `?` rather than written from memory, so every claim in it is
; something this program measured.

(~ si-digest ()
  '(std-terse
     ($ "Write the weekly digest for the architecture team. Eight lines at "
        "most, no preamble, no encouragement.\n\n"
        "State: designs proposed and where each died; the incumbent's headroom "
        "against the physical bound and which ceiling binds it; the most "
        "common rejection reason this week; whether the analytical model needed "
        "correcting against the simulator; the tightest of the four budgets; "
        "and anything waiting on a person.\n\n"
        "Do not speculate about what the next design will be. If nothing "
        "happened, say so in one line.\n\n"
        "Proposed:\n" (si-known "generation")
        "\n\nRejected:\n" (si-known "rejected")
        "\n\nMeasured:\n" (si-known "measurement")
        "\n\nAwaiting a person:\n" (si-known "approval"))))

(~ si-post-digest ()
  '(-> (si-digest)
       (si-do "Post the text above to the programme channel exactly as written.
               Do not add a greeting or a summary. Report the message
               identifier.")))

; ═══ 28 · THE ARCHAEOLOGY · WHICH DECISION COST US THE HEADROOM ════════════
;
; Two hundred generations in, the incumbent reaches sixty percent of the bound
; and nobody knows which of the two hundred decisions gave up the other forty.
; The ledger records every design and every measurement, so the question is
; answerable by replaying rather than by remembering.
;
; This is the same instrument the model lineage uses, applied to a search over
; artefacts rather than over weights.

(~ si-bisect (axis)
  '(si-do ($ "Bisect state/ledger.jsonl for the axis " ,axis
             ": find the earliest adopted generation at which this axis stopped "
             "improving, report the design before it, the design at it, and the "
             "structural difference between them. Read only; do not re-run any "
             "flow step.")))

(~ si-attribute-stall (axis)
  '(-> (si-bisect ,axis)
       (std-deliberated
         ($ "The bisection above names the generation at which " ,axis
            " stopped improving. Write a five-line finding:\n"
            "DECISION: the structural choice made at that generation\n"
            "COST: what it gave up, in the units of this axis\n"
            "WHY IT LOOKED RIGHT: what evidence supported it at the time\n"
            "WHAT WAS MISSING: the measurement that would have shown the cost\n"
            "REVERSIBLE: whether a later design could take it back, or whether "
            "everything since depends on it"))
       (! ($ "headroom attributed on axis " ,axis
             " · see the ledger and the finding above"))))

; ── the question that is worth asking once a quarter ──────────────────────
;
; Not "is the incumbent good" but "is the search looking in the right place".
; A programme that has explored six angles for two hundred generations has
; explored six angles, and the seventh may be where the headroom is.

(~ si-unexplored ()
  '(std-deliberated
     ($ "This search has proposed designs from six angles for "
        (si-port "state/generation" |0|)
        " generations. The incumbent reaches " (si-incumbent "headroom")
        " of the physical bound, and the binding ceiling is "
        (si-incumbent "binding-ceiling") ".\n\n"
        "Everything proposed:\n" (si-known "generation")
        "\n\nName ONE structural commitment that no design in this history has "
        "made, that is physically possible under the stated constants, and that "
        "would attack the binding ceiling rather than the other two. Three "
        "lines: COMMITMENT, WHY UNEXPLORED, and the cheapest experiment that "
        "would show whether it is worth pursuing. If the space really is "
        "explored, say EXPLORED and give the argument.")))

(~ si-quarterly ()
  '(-> (% (si-return-falling)
          (std-learned "the return on this search has been falling: the six
                        angles have found what they are going to find")
          (std-noted "the search is still paying for its simulator hours"))
       (si-attribute-stall "headroom")
       (si-programme-review)
       (si-audit-assumptions)
       (si-check-method)
       (si-second-opinion)
       (si-check-generalization "incumbent")
       (si-check-reproduction "incumbent")
       (si-compress-record)
       (si-post-digest)))

; ═══ 29 · THE THREE LOOPS ══════════════════════════════════════════════════
;
;   INNER   one design against the physical bound. Propose from six angles,
;           materialise into parameters, kill it analytically if it cannot
;           work, and otherwise walk it through nine gates in ascending order
;           of cost until it is adopted, recorded on the frontier, or rejected
;           with a stated reason.
;
;   MIDDLE  the search against itself. When several designs are rejected at the
;           same gate for the same reason, the proposer rewrites its own angles,
;           its analytical model, its gate order or its thresholds — and is
;           graded on a replay of designs already recorded, not on the next
;           expensive flow run.
;
;   OUTER   silicon against everything. Parts come back, the models are
;           corrected against what the chip actually did, and the yield model is
;           told it was optimistic. This is the only signal in the programme
;           that the programme did not produce, and it arrives once per tapeout.
;
; Each loop's output is the next one's evidence, and they run at wildly
; different rates: the inner one per generation, the middle one per stall, the
; outer one per tapeout — which is to say, roughly annually.

(~ si-maintenance ()
  '(-> (si-record-spend)
       (si-record-return)
       (si-improve-search)))

; ═══ 34 · THE MEMORY HIERARCHY, AS AN ARGUMENT ABOUT DISTANCE ══════════════
;
; The energy constants declared at the top are not decoration; they are the
; whole reason an accelerator has a memory hierarchy at all. Reading a byte
; from HBM costs two orders of magnitude more than reading it from a local
; SRAM, and everything between is a design choice about how far a byte travels
; before it is used.
;
; This section turns those constants into the gate that decides whether a
; proposed hierarchy is coherent — because a design can state a plausible SRAM
; capacity and a plausible reuse factor that cannot both be true.

; ── does the working set fit where the design says it does ────────────────
;
; A design claims an operand reuse factor. That factor is only achievable if
; the tile it reuses actually fits in the SRAM it declared. Checking it is
; arithmetic over two declared parameters and one constant, and it catches the
; most common form of optimistic proposal: a reuse number borrowed from a
; design with four times the local memory.

(~ si-sram-bytes (design)
  '(si-scale (si-sram-mb ,design) |1048576|))

(~ si-working-set-bytes (design)
  '(si-scale (si-reuse ,design) (si-work "decode" "bytes-per-tile")))

(~ si-hierarchy-coherent (design)
  '(std-at-least (si-sram-bytes ,design) (si-working-set-bytes ,design)))

; ── and does the SRAM it declared fit on the die it declared ──────────────
;
; SRAM is area, and at recent nodes it is area that has stopped scaling with
; logic. A design that wants a hundred megabytes of on-die memory is a design
; that has spent most of its die on memory, and it should have said so.

(~ si-sram-mm2 (design)
  '(std-divide (si-scale (si-sram-bytes ,design) (si-a-sram-byte)) |1000000|))

(~ si-mac-mm2 (design)
  '(std-divide (si-scale (si-macs ,design) (si-a-mac-int8)) |1000000|))

(~ si-phy-mm2 (design)
  '|([sum] ([product] (si-hbm-stacks ,design) (si-a-hbm-phy))
           ([product] (si-d2d-links ,design) (si-a-d2d-phy)))|)

(~ si-area-accounted (design)
  '|([sum] (si-sram-mm2 ,design) (si-mac-mm2 ,design) (si-phy-mm2 ,design))|)

; The area a design declares must be at least the area its own components need.
; A proposal whose parts do not fit inside its own die is not a tight design; it
; is an arithmetic error, and it is the cheapest possible thing to catch.
(~ si-area-adds-up (design)
  '(std-at-least (si-mm2 ,design) (si-area-accounted ,design)))

; ── the second-level cache, which is where designs quietly differ ─────────
;
; A design with no L2 pays HBM energy for everything that misses local SRAM. A
; design with one pays L2 energy instead, at the cost of the area the L2
; occupies. Which is right depends on the reuse pattern, and the point of
; naming the constant is that the trade can be computed rather than asserted.

(~ si-l2-mb (design)
  '(si-param ,design "l2-mb"))

(~ si-fj-with-l2 (design)
  '(std-divide
     |([sum] ([product] (si-work "decode" "l2-hit-rate") (si-e-l2-byte))
             ([product] (si-work "decode" "l2-miss-rate") (si-e-hbm-byte))
             ([product] (si-noc-mm ,design) (si-e-noc-byte-mm))
             (si-e-sram-byte))|
     (si-reuse ,design)))

; ── memory technology, which is a choice and not a given ──────────────────
;
; HBM is bandwidth at a price and a beachfront cost. DDR is capacity at a
; fraction of the price and a fraction of the bandwidth. For a decode-dominated
; machine the answer is usually HBM, and stating why in arithmetic is better
; than stating it as a fact everyone knows.

(~ si-ddr-alternative-bw (design)
  '(si-scale (si-param ,design "ddr-channels")
             (si-port "physics/constants/gbs-per-ddr-channel" |0|)))

(~ si-hbm-justified (design)
  '(-> (std-noted
         ($ "HBM at " (si-e-hbm-byte) " fJ per byte against DDR at "
            (si-e-ddr-byte)
            " fJ per byte, for a phase whose arithmetic intensity is "
            (si-intensity "decode")))
       (si-ask ($ "Given the bandwidth this design needs — "
                  (si-peak-bw ,design)
                  " GB/s — and that DDR would supply "
                  (si-ddr-alternative-bw ,design)
                  " GB/s at lower energy per byte but far lower bandwidth, is "
                  "HBM the right choice for this design? Answer 0 if the "
                  "workload's intensity means the bandwidth would go unused."))))

; ═══ 35 · PRECISION, AS AREA AND ENERGY RATHER THAN AS A PREFERENCE ════════
;
; The weight-bits parameter is the one that touches every other number in the
; design: it sets the area of every multiplier, the energy of every operation,
; the bytes moved per weight, and the accuracy. Treating it as a numeric
; formatting decision is how a design ends up with an accuracy problem nobody
; predicted.

(~ si-bytes-per-weight (design)
  '(std-divide (si-bits ,design) |8|))

(~ si-weight-traffic-gb (design)
  '(si-scale (si-bytes-per-weight ,design) (si-work "model" "weight-count-g")))

; A design at fp16 pays roughly four times the MAC energy of one at int8, and
; the constant says so. A proposal that claims fp16 accuracy at int8 energy has
; not been costed.
(~ si-mac-energy-for (design)
  '(% (std-at-least (si-bits ,design) |16|)
      (si-e-mac-fp16)
      (si-e-mac-int8)))

(~ si-precision-costed (design)
  '(si-ask ($ "This design states " (si-bits ,design)
              " weight bits, which implies " (si-mac-energy-for ,design)
              " fJ per MAC and " (si-weight-traffic-gb ,design)
              " GB of weight traffic per forward pass. Do the design's declared "
              "energy per operation and its declared bandwidth requirement "
              "match those two numbers? Answer 0 if the design claims a "
              "precision it has not paid for.")))

; ═══ 36 · THE FLOORPLAN · WHERE THINGS ARE IS PART OF THE ARCHITECTURE ═════
;
; A block diagram says what a chip contains. A floorplan says where, and the
; difference decides how far every byte travels — which is the term that
; dominates the energy model at the top of this program.
;
; A design whose compute is at one end and whose memory interfaces are at the
; other has a NoC distance its energy model must account for, and the usual
; failure is an energy model that assumed a mean distance the floorplan does
; not deliver.

(~ si-floorplan (design)
  '(std-performed
     (si-do ($ "Run `python3 flow/floorplan.py --design state/design/" ,design
               " --emit state/floorplan/" ,design
               "`. It places the compute tiles, SRAM banks, HBM PHYs and NoC "
               "routers, and writes mean-hop-distance-mm, "
               "worst-hop-distance-mm, phy-perimeter-used-mm, "
               "compute-to-memory-mm and the aspect ratio. Report the exit "
               "status only."))))

(~ si-floor (design name)
  '(si-port ($ "state/floorplan/" ,design "/" ,name) |0|))

; ── the check that closes the loop on the energy model ────────────────────
;
; The design declared a mean NoC distance and the energy model used it. The
; floorplan says what the distance actually is. If they differ, every energy
; number computed for this design is wrong in a direction the floorplan knows
; and the model does not.

(~ si-noc-distance-honest (design)
  '(std-at-least (si-share |11| |10| (si-noc-mm ,design))
                 (si-floor ,design "mean-hop-distance-mm")))

(~ si-recompute-energy (design)
  '(% (si-noc-distance-honest ,design)
      (std-noted "the floorplan delivers the NoC distance the energy model
                  assumed")
      (-> (std-learned
            ($ "the design declared a mean NoC distance of " (si-noc-mm ,design)
               " mm and the floorplan delivers "
               (si-floor ,design "mean-hop-distance-mm")
               " mm, so every energy number computed for it understates
                movement"))
          (si-do ($ "Rewrite state/design/" ,design
                    "/mean-noc-distance-mm with the floorplan's measured value "
                    "and re-run the analytical model. Report both values."))
          (std-learned "the energy model was corrected against the floorplan
                        rather than the other way round"))))

; ── beachfront, checked against the floorplan rather than a square root ───
;
; The perimeter estimate earlier in this program assumes a square die. Real
; floorplans are not square, and an aspect ratio of two changes the available
; perimeter by a third. This is the version of that check that uses what the
; tool actually placed.

(~ si-beachfront-real (design)
  '(std-at-least (si-scale (si-beachfront-gbs-mm)
                           (si-floor ,design "phy-perimeter-used-mm"))
                 (si-peak-bw ,design)))

(~ si-aspect-reasonable (design)
  '(std-at-least (si-share |25| |10| |1|) (si-floor ,design "aspect-ratio")))

(~ si-floorplan-sound (design)
  '|(% (si-beachfront-real ,design)
       (% (si-aspect-reasonable ,design) 1 0)
       0)|)

(~ si-why-floorplan-fails (design)
  '(% (si-beachfront-real ,design)
      (% (si-aspect-reasonable ,design)
         (std-noted "the floorplan holds")
         (std-learned "rejected: the floorplan needs an aspect ratio past two
                       and a half, which is a die that is hard to package and
                       harder to cool evenly"))
      (std-learned "rejected: the placed PHYs do not have the perimeter the
                    bandwidth requires — the square-die estimate was optimistic
                    about a floorplan that is not square")))

; ═══ 37 · THERMAL · AVERAGE POWER IS NOT WHAT MELTS ════════════════════════
;
; The thermal gate earlier in this program compares total power against a
; package budget, which is the right first check and is not sufficient. A chip
; fails thermally at its hot spot, not at its average, and the hot spot is a
; property of the floorplan and the workload rather than of the total.
;
; A compute-dense tile array running a prefill phase at full occupancy is a
; different thermal problem from the same silicon running decode, and the
; second is where the sustained clock actually gets set.

(~ si-thermal-sim (design)
  '(std-performed
     (si-do ($ "Run the thermal solver on state/floorplan/" ,design
               " with the measured per-block power from state/pnr/" ,design
               " and emit to state/thermal/" ,design
               ". It writes peak-junction-c, mean-junction-c, "
               "hotspot-gradient-c-per-mm, and the sustained clock at which "
               "peak junction stays inside the limit. Report the exit status "
               "only."))))

(~ si-thermal (design name)
  '(si-port ($ "state/thermal/" ,design "/" ,name) |0|))

(~ si-tj-limit ()
  '(si-port "physics/constants/junction-temp-limit-c" |0|))

(~ si-thermally-closed (design)
  '(std-at-least (si-tj-limit) (si-thermal ,design "peak-junction-c")))

; ── the sustained clock, which is the honest one ──────────────────────────
;
; A chip that hits its target frequency for four hundred milliseconds and then
; throttles is a chip whose datasheet number describes a burst. For inference
; serving, where the machine is busy continuously, the sustained clock is the
; only one worth reporting — and it is usually lower.

(~ si-sustained-clock (design)
  '(si-thermal ,design "sustained-clock-mhz"))

(~ si-throttles (design)
  '|(% (std-at-least (si-sustained-clock ,design)
                     (si-share |95| |100| (si-real-clock ,design)))
       0 1)|)

(~ si-record-throttle (design)
  '(% (si-throttles ,design)
      (-> (std-learned
            ($ "this design closes timing at " (si-real-clock ,design)
               " MHz and sustains " (si-sustained-clock ,design)
               " MHz under continuous load: the performance numbers describe a "
               "burst, and serving is not a burst"))
          (si-do ($ "Re-run the analytical model and the simulator for "
                    ,design " at the sustained clock rather than the closed "
                    "clock, and emit to state/model/" ,design
                    " and state/sim/" ,design ". Report both exit statuses.")))
      (std-noted "the design sustains the clock it closed at")))

; ═══ 38 · TEST · A CHIP YOU CANNOT TEST IS A CHIP YOU CANNOT SELL ══════════
;
; Design for test is the discipline most often deferred and most expensive to
; retrofit, because it is not a feature that can be added to a floorplan that
; is already full. A design with no scan insertion, no built-in self-test for
; its SRAMs, and no way to reach its internal state is a design whose yield
; cannot be measured and whose field failures cannot be diagnosed.
;
; It also costs area and timing, which is why it gets deferred: the cost is
; immediate and visible, and the benefit is a problem that has not happened yet.

(~ si-dft (design)
  '(std-performed
     (si-do ($ "Run scan insertion, memory BIST generation and ATPG on "
               "rtl/out/" ,design " and emit to state/dft/" ,design
               ". It writes stuck-at-coverage, transition-coverage, "
               "scan-chain-count, test-time-seconds, dft-area-overhead and "
               "bist-area-mm2. Report the exit status only."))))

(~ si-dft-metric (design name)
  '(si-port ($ "state/dft/" ,design "/" ,name) |0|))

; Stuck-at coverage below the floor means dies ship with defects the test did
; not find, and those become field returns. Test time above its ceiling means
; the tester cost per die eats the margin — a chip that takes four seconds to
; test on a machine that costs what testers cost is a different product from
; one that takes one.
(~ si-testable (design)
  '|(% (std-at-least (si-dft-metric ,design "stuck-at-coverage")
                     (si-port "flow/signoff/stuck-at-floor" |0|))
       (% (std-at-least (si-port "flow/signoff/test-time-ceiling-s" |0|)
                        (si-dft-metric ,design "test-time-seconds"))
          (% (std-at-least (si-share |5| |100| |1|)
                           (si-dft-metric ,design "dft-area-overhead"))
             1 0)
          0)
       0)|)

(~ si-why-untestable (design)
  '(% (std-at-least (si-dft-metric ,design "stuck-at-coverage")
                    (si-port "flow/signoff/stuck-at-floor" |0|))
      (% (std-at-least (si-port "flow/signoff/test-time-ceiling-s" |0|)
                       (si-dft-metric ,design "test-time-seconds"))
         (% (std-at-least (si-share |5| |100| |1|)
                          (si-dft-metric ,design "dft-area-overhead"))
            (std-noted "testable")
            (std-learned "rejected: test structures take more than five percent
                          of the die, which is a floorplan that did not plan
                          for them"))
         (std-learned "rejected: test time per die exceeds the ceiling, so the
                       tester cost eats the margin"))
      (std-learned "rejected: stuck-at coverage below floor — dies would ship
                    with defects the test does not find, and they return as
                    field failures")))

; ── the yield that DFT actually buys ──────────────────────────────────────
;
; Test coverage and yield are related in a way that is easy to state backwards.
; Better coverage does not improve yield; it improves the accuracy of the yield
; number, by catching the bad dies that would otherwise ship. A programme that
; reports rising yield after loosening its test has reported nothing.

(~ si-tested-yield (design)
  '(si-scale (si-dft-metric ,design "stuck-at-coverage") (si-yield ,design)))

(~ si-escape-rate (design)
  '(std-divide |([sum] 1 (^ (si-dft-metric ,design "stuck-at-coverage")))|
               |1|))

; ═══ 39 · RELIABILITY · THE PART THAT FAILS AFTER IT SHIPS ═════════════════
;
; Silicon degrades. Electromigration thins the wires that carry the most
; current, bias temperature instability shifts thresholds in the transistors
; that are on the longest, and a design that closes timing at time zero can
; fail it at three years.
;
; For an inference accelerator this matters more than for most parts, because
; the duty cycle is close to one: a serving chip is busy continuously for its
; whole life, which is the worst case for every one of these mechanisms.

(~ si-reliability (design)
  '(std-performed
     (si-do ($ "Run the reliability analysis on state/pnr/" ,design
               " at the deployment duty cycle and emit to state/rel/" ,design
               ". It writes em-worst-margin, bti-degradation-percent-3yr, "
               "aging-slack-ns-3yr and fit-rate. Report the exit status only."))))

(~ si-rel (design name)
  '(si-port ($ "state/rel/" ,design "/" ,name) |0|))

; The check that matters and is routinely done at time zero only: does the
; design still close timing after three years of aging? A slack of five
; picoseconds fresh and minus twenty after BTI is a chip with a warranty
; problem rather than a design.
(~ si-ages-well (design)
  '|(% (std-at-least (si-rel ,design "aging-slack-ns-3yr") |0|)
       (% (std-at-least (si-rel ,design "em-worst-margin") |0|) 1 0)
       0)|)

(~ si-fit-acceptable (design)
  '(std-at-least (si-port "flow/signoff/fit-ceiling" |0|)
                 (si-rel ,design "fit-rate")))

(~ si-reliable (design)
  '|(% (si-ages-well ,design) (si-fit-acceptable ,design) 0)|)

(~ si-why-unreliable (design)
  '(% (si-ages-well ,design)
      (% (si-fit-acceptable ,design)
         (std-noted "reliable at the deployment duty cycle")
         (std-learned "rejected: the failure-in-time rate exceeds the ceiling
                       for a part that runs continuously"))
      (std-learned "rejected: it closes timing fresh and does not close it
                    after three years of aging at a duty cycle near one, which
                    is what serving is")))

; ═══ 40 · THE SOFTWARE THE CHIP ARRIVES WITH ═══════════════════════════════
;
; An accelerator is delivered as silicon and used through a stack, and the
; stack is where most of the peak performance is lost. A design whose kernels
; do not exist is a design whose benchmark numbers were produced by a research
; scheduler nobody will run in production.
;
; This section is short because the point is narrow: the programme measures
; what the shipping stack achieves, not what a hand-tuned kernel achieved once.

(~ si-kernels (design)
  '(std-performed
     (si-do ($ "Build the kernel set for " ,design
               " from the shipping compiler and run the operator benchmark: "
               "`python3 sw/kernels.py --design state/design/" ,design
               " --emit state/kernels/" ,design
               "`. It writes achieved-vs-peak for each of matmul, attention, "
               "layernorm, softmax, elementwise and collective, plus the "
               "count of operators with no kernel at all. Report the exit "
               "status only."))))

(~ si-kernel (design name)
  '(si-port ($ "state/kernels/" ,design "/" ,name) |0|))

; An operator with no kernel is not a gap to be filled later. It is a fallback
; to a slower path on every graph that uses it, and the graphs that use it are
; usually the ones the design was supposed to be good at.
(~ si-kernels-complete (design)
  '|(% (std-at-least |1| (si-kernel ,design "operators-missing")) 1 0)|)

(~ si-attention-efficient (design)
  '(std-at-least (si-kernel ,design "attention")
                 (si-share |6| |10| (si-kernel ,design "matmul"))))

; Attention is the operator that separates accelerators, because it is the one
; whose arithmetic intensity changes with sequence length. A design whose
; matmul kernel reaches eighty percent of peak and whose attention kernel
; reaches thirty is a design for a workload that is not this one.
(~ si-software-ready (design)
  '|(% (si-kernels-complete ,design)
       (% (si-attention-efficient ,design) 1 0)
       0)|)

(~ si-why-software-fails (design)
  '(% (si-kernels-complete ,design)
      (% (si-attention-efficient ,design)
         (std-noted "the shipping stack reaches the design")
         (std-learned "rejected: the attention kernel reaches a fraction of what
                       the matmul kernel does, which makes this a design for a
                       workload that is not this one"))
      (-> (std-learned
            ($ (si-kernel ,design "operators-missing")
               " operators have no kernel on this design, so every graph using "
               "them falls back to a slower path"))
          |0|)))

; ═══ 41 · THE COMPETITIVE FRAME · BETTER THAN WHAT ═════════════════════════
;
; A design that beats last year's incumbent by fifteen percent, in a market
; where the alternative improved by forty, is a design that lost. The incumbent
; in this programme is its own previous design, which is exactly the comparison
; that flatters a programme most.
;
; So the frame is stated explicitly and measured on the same traces: what would
; the alternative do on this workload, at this power, at this cost per token?

(~ si-alternative (name)
  '(si-port ($ "bench/alternatives/" ,name) |0|))

(~ si-beats-alternative (design)
  '|(% (std-at-least (si-alternative "cost-per-token")
                     (si-cost-per-token ,design))
       (% (std-at-least (si-alternative "itl-p99-ms") (si-itl-p99 ,design))
          1 0)
       0)|)

; And the harder question, which is about time rather than about the present:
; the alternative is also improving, and a design that ships in eighteen months
; competes with what the alternative will be then rather than with what it is.
(~ si-beats-projected (design)
  '(si-ask
     ($ "This design would ship in " (si-port "bench/deployment/months-to-ship" |0|)
        " months at " (si-cost-per-token ,design) " per token and "
        (si-itl-p99 ,design) " ms p99 inter-token latency.\n\n"
        "The current alternative is at " (si-alternative "cost-per-token")
        " and " (si-alternative "itl-p99-ms") ", and has been improving at "
        (si-alternative "annual-improvement-rate")
        " annually on the same benchmark.\n\n"
        "Projecting that rate forward to the ship date, would this design still "
        "be ahead? Answer 1 only if it would be ahead on BOTH cost and "
        "latency.")))

(~ si-competitive (design)
  '(% (si-beats-alternative ,design)
      (% (si-beats-projected ,design)
         (std-noted "competitive at the projected ship date")
         (-> (std-learned
               ($ "this design beats the alternative today and would not at "
                  "its own ship date: the alternative improves at "
                  (si-alternative "annual-improvement-rate")
                  " annually and this design takes "
                  (si-port "bench/deployment/months-to-ship" |0|)
                  " months to arrive"))
             |0|))
      (-> (std-learned "rejected: it does not beat the alternative that exists
                        today, before any projection")
          |0|)))

; ═══ 42 · WHAT THE PROGRAMME IS ACTUALLY OPTIMISING ════════════════════════
;
; Everything to this point compares designs. This section asks the question a
; design programme most needs asked of it and least often asks: whether the
; thing being optimised is the thing that matters.
;
; Three ways an architecture programme goes wrong that no amount of careful
; measurement inside it can detect, because each one is a mistake about what to
; measure rather than about how.

; ── one · the benchmark has drifted from the deployment ───────────────────
;
; bench/traces was captured at some point from some fleet. Serving patterns
; move — context lengths grow, batch sizes change, speculative decoding changes
; the shape of decode entirely — and a programme optimising against a two-year-
; old trace set is optimising for a machine nobody needs any more.

(~ si-trace-age-months ()
  '(si-port "bench/traces/age-months" |0|))

(~ si-traces-current ()
  '(std-at-least |6| (si-trace-age-months)))

(~ si-report-trace-drift ()
  '(% (si-traces-current)
      (std-noted "the benchmark traces are current")
      (-> (std-deliberated
            (si-do ($ "Write reports/trace-drift.md: the traces are "
                      (si-trace-age-months)
                      " months old. State what has changed in serving practice "
                      "since they were captured, which of this programme's "
                      "architectural conclusions depend on the old shape, and "
                      "what a fresh capture would cost. Do NOT edit "
                      "bench/traces — it is protected, and a benchmark this "
                      "programme edits is a benchmark that agrees with this "
                      "programme. This report is for a person.")))
          (std-learned "the benchmark traces have aged past the window and a
                        person must decide whether to recapture"))))

; ── two · the metric is not the objective ─────────────────────────────────
;
; Cost per token is the right metric for a serving fleet and the wrong one for
; a latency-critical product, and a programme that optimises the first while
; the business needs the second produces an excellent answer to a question
; nobody asked. The objective is stated in a file a person owns.

(~ si-stated-objective ()
  '(si-port "bench/deployment/objective" |0|))

(~ si-metric-matches-objective ()
  '(si-ask
     ($ "The stated deployment objective, as a code this programme reads but "
        "does not set: " (si-stated-objective)
        "\n\nThis programme selects designs by dominance on cost per token, "
        "p99 inter-token latency, and fraction of the physical bound reached.\n\n"
        "Does that selection rule serve the stated objective? Answer 0 if the "
        "objective names something this programme does not measure at all.")))

; ── three · the search is not exploring ───────────────────────────────────
;
; Six angles, two hundred generations, and every adopted design is a variation
; on the same structural commitment. That is not convergence; it is a search
; that found a local optimum early and has been polishing it since — and the
; ledger will show it as two hundred generations of steady progress.

(~ si-diversity ()
  '(si-do "Run `python3 tools/diversity.py --ledger state/ledger.jsonl --emit
           state/diversity`. It clusters the adopted designs by structural
           commitment and writes cluster-count, largest-cluster-share and the
           generation at which the last new cluster appeared. Report the exit
           status only."))

(~ si-diversity-metric (name)
  '(si-port ($ "state/diversity/" ,name) |0|))

(~ si-still-exploring ()
  '(std-at-least (si-share |6| |10| |1|)
                 (si-diversity-metric "largest-cluster-share")))

(~ si-report-convergence ()
  '(-> (si-diversity)
       (% (si-still-exploring)
          (std-noted "the adopted designs still span several structural
                      commitments")
          (-> (std-learned
                ($ (si-diversity-metric "largest-cluster-share")
                   " of adopted designs share one structural commitment, and "
                   "the last new cluster appeared at generation "
                   (si-diversity-metric "last-new-cluster")
                   ": this search is polishing rather than exploring"))
              (si-unexplored)))))

; ── the review that asks all three ────────────────────────────────────────
;
; Run quarterly, alongside the archaeology. None of these questions can be
; answered by the programme's own measurements — each needs either a person or
; an instrument outside the loop, which is why they are gathered rather than
; scattered.

(~ si-programme-review ()
  '(-> (si-report-trace-drift)
       (% (si-metric-matches-objective)
          (std-noted "the selection rule still serves the stated objective")
          (-> (std-accountable
                (std-learned "this programme's selection rule does not serve
                              the stated deployment objective: it is optimising
                              a metric the objective does not name"))
              (si-do "Post to the programme channel that the selection rule and
                      the stated objective have diverged, and page the owning
                      team. Do not change either.")))
       (si-report-convergence)))

; ═══ 43 · THE DESIGN THAT IS NOT ONE CHIP ══════════════════════════════════
;
; Everything to this point has evaluated a single accelerator. But the thing
; that serves a model is a system: several accelerators, a host, a network, a
; memory tier the chip does not contain, and a scheduler deciding what runs
; where. A design that is optimal in isolation and awkward in a rack is a
; design that will be bought once.
;
; This section is deliberately shorter than the silicon sections, because the
; system questions this programme can answer are narrower — it can measure what
; a chip does in a system, and it cannot design the system.

; ── the host, which is where the KV cache actually lives ──────────────────
;
; A long-context serving deployment has more KV cache than accelerator memory,
; and the difference sits on the host across a link. That link becomes part of
; the decode critical path, and a chip whose memory is exactly large enough for
; the weights has quietly made the host its second memory tier.

(~ si-host-link-gbs (design)
  '(si-param ,design "host-link-gbs"))

(~ si-kv-per-request-gb ()
  '(si-work "decode" "kv-gb-per-request"))

(~ si-concurrent-requests ()
  '(si-port "bench/deployment/concurrent-requests" |0|))

(~ si-kv-total-gb ()
  '(si-scale (si-concurrent-requests) (si-kv-per-request-gb)))

(~ si-kv-fits-on-chip (design)
  '(std-at-least |([sum] (si-capacity-gb ,design)
                         (^ (si-work "model" "weight-gb")))|
                 (si-kv-total-gb)))

; When it does not fit, the question is whether the host link can carry the
; overflow at the rate decode consumes it — and the answer is usually no by an
; order of magnitude, which is why context length limits are what they are.
(~ si-kv-overflow-gb (design)
  '|([sum] (si-kv-total-gb)
           (^ ([sum] (si-capacity-gb ,design)
                     (^ (si-work "model" "weight-gb")))))|)

(~ si-overflow-bandwidth-needed (design)
  '(si-scale (si-work "decode" "kv-reads-per-second")
             (si-kv-overflow-gb ,design)))

(~ si-host-link-sufficient (design)
  '(% (si-kv-fits-on-chip ,design)
      |1|
      (std-at-least (si-host-link-gbs ,design)
                    (si-overflow-bandwidth-needed ,design))))

(~ si-record-kv-story (design)
  '(% (si-kv-fits-on-chip ,design)
      (std-noted ($ "the KV cache for " (si-concurrent-requests)
                    " concurrent requests fits in accelerator memory"))
      (% (si-host-link-sufficient ,design)
         (std-learned
           ($ "this design serves " (si-concurrent-requests)
              " concurrent requests only by spilling "
              (si-kv-overflow-gb ,design)
              " GB of KV cache across the host link, which it can carry — the "
              "host is a second memory tier and the design should say so"))
         (-> (std-learned
               ($ "rejected: the KV cache overflows by "
                  (si-kv-overflow-gb ,design)
                  " GB and the host link cannot carry it at the rate decode "
                  "consumes it, so the real concurrency of this design is "
                  "lower than the one it was measured at"))
             |0|))))

; ── the rack, as a power and cost envelope ────────────────────────────────
;
; Accelerators are bought by the rack, and a rack has a power budget that is
; not divisible. A chip at 700W means six per rack where a chip at 500W means
; eight, and the comparison that matters to a buyer is tokens per second per
; rack rather than per chip.

(~ si-rack-power-w ()
  '(si-port "bench/deployment/rack-power-budget-w" |0|))

(~ si-chips-per-rack (design)
  '|([min] (si-port "bench/deployment/rack-slots" |0|)
           ([product] (si-rack-power-w)
                      ([reciprocal] (si-total-power ,design))))|)

(~ si-rack-throughput (design)
  '(si-scale (si-chips-per-rack ,design) (si-tokens-per-second ,design)))

; The comparison a buyer actually makes, and it can invert the per-chip one: a
; chip that is fifteen percent faster and twenty-five percent hungrier is a
; slower rack.
(~ si-rack-comparison (design)
  '(std-noted
     ($ "per chip: " (si-tokens-per-second ,design)
        " tokens per second at " (si-total-power ,design)
        " W · per rack: " (si-chips-per-rack ,design)
        " chips giving " (si-rack-throughput ,design)
        " tokens per second, against the incumbent's "
        (si-incumbent "rack-throughput"))))

(~ si-better-per-rack (design)
  '(std-at-least (si-rack-throughput ,design)
                 (si-incumbent "rack-throughput")))

(~ si-gate-system (design)
  '(-> (si-record-kv-story ,design)
       (si-rack-comparison ,design)
       (% (si-host-link-sufficient ,design)
          (% (si-better-per-rack ,design)
             |1|
             (-> (std-learned
                   ($ "rejected: faster per chip and slower per rack — "
                      (si-chips-per-rack ,design)
                      " fit in the power envelope against the incumbent's "
                      (si-incumbent "chips-per-rack")))
                 |0|))
          |0|)))

; ═══ 44 · THE ARCHITECTURE LIBRARY · WHAT THIS PROGRAMME HAS LEARNED ═══════
;
; Two hundred generations produce two hundred rejections, and a programme that
; only remembers its incumbent has thrown away everything except one design.
; The rejections are the more useful half: they are the map of where the space
; is not, and they are what stops the proposer suggesting the same thing again.
;
; But a record of two hundred rejections is not usable either. Topical recall
; over it returns whichever three are most similar to the query, and a
; proposer reading three near-misses learns less than one reading a rule.
;
; So the record is distilled into rules, the same way the model lineage
; distils its own history — because this programme has exactly the same problem
; and the same solution applies.

(~ si-record-size ()
  '(si-port "state/record/entries" |0|))

(~ si-record-ceiling ()
  '|400|)

(~ si-record-full ()
  '(std-at-least (si-record-size) (si-record-ceiling)))

(~ si-distil-record ()
  '(std-deliberated
     ($ "Below is everything this programme has recorded about designs that "
        "were rejected. Compress it into at most forty rules of the form: a "
        "design with property X, evaluated on a workload with property Y, "
        "fails gate Z for reason W.\n\n"
        "Discard anything that is a narrative of one design. Keep anything "
        "that would change what the next proposal looks like. Where two "
        "entries state the same rule, keep it once and say how many designs "
        "support it. A rule supported by one design is an anecdote and should "
        "be marked as such rather than dropped.\n\n"
        ,(si-known "rejected"))))

; `*` rather than an append, because a distilled record placed beside the
; record it distilled is a larger record, and a later recall returns both.
(~ si-replace-record (compressed)
  '(-> (* "rejected design rules" ,compressed)
       (si-do "Rewrite state/record/entries with the new count as a bare
               integer over 1, and archive the previous record under
               state/record-archive/ with today's date. Report both counts.")
       (std-learned "the rejection record was distilled into rules")))

(~ si-compress-record ()
  '(% (si-record-full)
      (si-replace-record (si-distil-record))
      (std-noted "the record is within its ceiling")))

; ── the rules, made available to the proposer ─────────────────────────────
;
; This is the line that closes the loop between what the programme has learned
; and what it proposes next. Without it the six angles produce the same six
; families forever, and the rejections accumulate without informing anything.

(~ si-known-rules ()
  '(std-recall "rejected design rules"))

; ═══ 45 · THE PROVENANCE OF A DESIGN ═══════════════════════════════════════
;
; A design that cannot be reproduced is a design that cannot be checked, and
; after enough generations that is every design in the ledger. The manifest is
; written at adoption, before the design is known to be good, because a record
; written afterwards is a reconstruction.
;
; Every entry below is something that has, at some point, been the reason a
; result could not be reproduced.

(~ si-provenance (design)
  '(si-do ($ "Write state/lineage/design-" ,design
             ".json with exactly these fields, and fail rather than omit one:\n"
             "  parent             the design this was derived from\n"
             "  proposal           the seven-line proposal, verbatim\n"
             "  params-digest      digest of state/design/" ,design "/\n"
             "  constants-digest   digest of physics/constants.json\n"
             "  yield-digest       digest of physics/yield.json\n"
             "  signoff-digest     digest of flow/signoff/\n"
             "  traces-revision    git revision of bench/traces\n"
             "  holdout-revision   git revision of bench/holdout\n"
             "  rtl-digest         digest of rtl/out/" ,design "\n"
             "  tool-versions      synthesis, place-and-route, simulator, "
             "formal, thermal and reliability tool versions\n"
             "  library-version    the standard cell and memory compiler "
             "versions\n"
             "  pdk-version        the process design kit revision\n"
             "  measurements       every gate's numbers, as ratios\n"
             "Report the path written.")))

; The check that the manifest is worth having. A digest recorded from the wrong
; file, or a PDK revision that has moved since the run, makes an unreproducible
; result look reproducible — which is worse than an absent record.
(~ si-provenance-sound (design)
  '(si-ask
     (si-do ($ "Run `python3 tools/verify_lineage.py --design " ,design
               "`. It re-derives every digest in the manifest from the files on "
               "disk and compares each tool and library version against the one "
               "the run actually used. Report SOUND, or MISMATCH and which "
               "field."))))

; ── and the reproduction, run occasionally rather than trusted ────────────
;
; A manifest that has never been used to reproduce anything is a manifest that
; might not work. Once a quarter, a randomly chosen historical design is re-run
; from its manifest alone, and the result is compared to what was recorded.

(~ si-reproduce (design)
  '(std-performed
     (si-do ($ "Reproduce " ,design
               " from its manifest alone: check out the recorded revisions, "
               "restore the recorded tool versions, re-run synthesis and the "
               "analytical model, and emit to state/repro/" ,design
               ". Do not consult the current working tree for anything the "
               "manifest specifies. Report the exit status."))))

(~ si-reproduces (design)
  '(std-at-least (si-share |101| |100| (si-port ($ "state/repro/" ,design "/cell-area-mm2") |0|))
                 (si-synth ,design "cell-area-mm2")))

(~ si-check-reproduction (design)
  '(-> (si-reproduce ,design)
       (% (si-reproduces ,design)
          (std-noted ($ ,design " reproduces from its manifest"))
          (-> (std-accountable
                (std-learned
                  ($ ,design " does not reproduce from its own manifest: the "
                     "recorded area was " (si-synth ,design "cell-area-mm2")
                     " and the reproduction gives "
                     (si-port ($ "state/repro/" ,design "/cell-area-mm2") |0|)
                     ", which means every manifest of that vintage is
                      suspect")))
              (si-do "Post to the programme channel that a historical design
                      failed to reproduce, and page the owning team. Do not
                      adjust the manifest.")))))

; ═══ 46 · THE ARCHITECTURE'S OWN ASSUMPTIONS, MADE FALSIFIABLE ═════════════
;
; Every design in this programme rests on beliefs about the workload that were
; true when the traces were captured and may not be true now. Most programmes
; hold those beliefs implicitly, which means they are never tested and never
; updated — they simply become the shape of every design.
;
; This section names them and measures each one, so that a belief which has
; stopped being true is a finding rather than a foundation.

; ── belief one · decode dominates the mix ─────────────────────────────────
;
; The premise behind every memory-first design decision here. If the mix moves
; toward prefill — longer documents, more RAG, more speculative decoding — the
; ridge point this programme has been optimising toward is on the wrong side.

(~ si-decode-still-dominates ()
  '(std-at-least (si-decode-share) (si-share |6| |10| |1|)))

; ── belief two · the model is memory-resident ─────────────────────────────
;
; Every weights-fit gate assumes the model lives in accelerator memory. Mixture
; of experts breaks this differently than dense scaling does: the parameter
; count grows while the ACTIVE parameter count does not, and a design that
; sized its memory for active parameters is a design for dense models.

(~ si-active-fraction ()
  '(std-divide (si-work "model" "active-weight-gb")
               (si-work "model" "weight-gb")))

(~ si-model-is-dense ()
  '(std-at-least (si-active-fraction) (si-share |9| |10| |1|)))

; ── belief three · attention is quadratic and matters ─────────────────────
;
; The KV cache sizing, the host-link analysis and the beachfront argument all
; assume attention over a growing cache. Linear-attention variants and
; aggressive cache compression change the ratio between weight traffic and
; cache traffic by an order of magnitude, and a design sized for one is
; mis-sized for the other.

(~ si-kv-traffic-share ()
  '(std-divide (si-work "decode" "bytes-kv")
               |([sum] (si-work "decode" "bytes-kv")
                       (si-work "decode" "bytes-weights"))|))

(~ si-attention-dominates-traffic ()
  '(std-at-least (si-kv-traffic-share) (si-share |3| |10| |1|)))

; ── belief four · batching is available ───────────────────────────────────
;
; Every utilization number in this programme assumes requests can be batched.
; An interactive deployment with a strict latency budget cannot batch deeply,
; and a design whose efficiency comes from batch parallelism is a design for a
; throughput deployment being measured as though it were a latency one.

(~ si-effective-batch ()
  '(si-work "decode" "effective-batch-size"))

(~ si-batching-available ()
  '(std-at-least (si-effective-batch) |8|))

; ── the audit ─────────────────────────────────────────────────────────────
;
; Four beliefs, four measurements, and a report when one has stopped holding.
; A programme whose foundation has moved should be told rather than continuing
; to produce excellent answers to a question that has changed.

(~ si-assumptions-hold ()
  '|(% (si-decode-still-dominates)
       (% (si-model-is-dense)
          (% (si-attention-dominates-traffic) (si-batching-available) 0)
          0)
       0)|)

(~ si-audit-assumptions ()
  '(% (si-assumptions-hold)
      (std-noted "the four workload assumptions this programme rests on still
                  hold in the measured traces")
      (-> (std-deliberated
            (si-do ($ "Write reports/assumptions.md. Four beliefs underlie "
                      "every design in this programme, and at least one no "
                      "longer holds in the measured traces:\\n\\n"
                      "decode share " (si-decode-share)
                      " · active parameter fraction " (si-active-fraction)
                      " · KV share of decode traffic " (si-kv-traffic-share)
                      " · effective batch " (si-effective-batch)
                      "\\n\\nFor each belief that has moved, state which "
                      "architectural decisions in the ledger depend on it, "
                      "whether the incumbent is still the right design under "
                      "the new numbers, and what would have to change. This "
                      "report is for a person: do not change a design on the "
                      "strength of it.")))
          (std-accountable
            (std-learned "a workload assumption underlying every design in this
                          programme has stopped holding")))))

; ═══ 47 · THE SECOND OPINION · A DESIGN NOBODY HERE PROPOSED ═══════════════
;
; A search with six angles finds what six angles find. The most valuable thing
; a programme like this can do periodically is ask what a design would look
; like if it started from the measurements and none of the history — because
; every generation after the first is anchored on the one before it.
;
; The result is not adopted. It is compared, and the comparison is the finding:
; a clean-sheet design that lands where the incumbent is confirms the search,
; and one that lands somewhere else says the search has a blind spot.

(~ si-clean-sheet ()
  '(std-imagined
     (std-deliberated
       ($ "Design an inference accelerator for this workload from the "
          "measurements and the physics alone. You have no history: do not "
          "consider what has been tried, do not improve an existing design, "
          "and do not assume any structural commitment.\\n\\n"
          "The workload:\\n"
          "  prefill intensity " (si-intensity "prefill")
          "\\n  decode intensity " (si-intensity "decode")
          "\\n  decode share " (si-decode-share)
          "\\n  weights GB " (si-work "model" "weight-gb")
          "\\n  active fraction " (si-active-fraction)
          "\\n  KV share of decode traffic " (si-kv-traffic-share)
          "\\n  effective batch " (si-effective-batch)
          "\\n\\nThe physics:\\n"
          "  fJ per INT8 MAC " (si-e-mac-int8)
          "\\n  fJ per byte from HBM " (si-e-hbm-byte)
          "\\n  fJ per byte per mm on-die " (si-e-noc-byte-mm)
          "\\n  reticle mm² " (si-reticle-mm2)
          "\\n  sustainable W per mm² " (si-w-per-mm2)
          "\\n\\nSeven lines in the standard proposal format. Then one more:\\n"
          "SURPRISE: the way this design differs most from what an incremental "
          "search would have produced, and why the measurements imply it."))))

(~ si-compare-clean-sheet (fresh)
  '(std-deliberated
     ($ "A clean-sheet design was produced from the measurements alone, with "
        "no knowledge of this programme's history.\\n\\nClean sheet:\\n" ,fresh
        "\\n\\nThe incumbent, arrived at over " (si-port "state/generation" |0|)
        " generations:\\n" (si-known "measurement")
        "\\n\\nThree lines. AGREES: what both designs commit to, which is "
        "evidence the measurements really do imply it. DIVERGES: where they "
        "differ structurally. BLIND SPOT: if the clean sheet went somewhere "
        "this search never proposed, name the angle that is missing.")))

(~ si-second-opinion ()
  '(= fresh (si-clean-sheet)
      (-> (si-compare-clean-sheet fresh)
          (! ($ "clean-sheet comparison at generation "
                (si-port "state/generation" |0|)
                " · recorded as a check on the search rather than as a design"))
          (std-learned "a clean-sheet design was compared against the
                        incumbent"))))

; ═══ 48 · THE RESPIN · WHEN SILICON COMES BACK WRONG ═══════════════════════
;
; Sometimes the parts arrive and do not work. This is the most expensive
; situation the programme can be in, and it is the one where the temptation to
; move quickly is strongest and most dangerous: a respin committed before the
; cause is understood produces a second mask set with the same defect.
;
; So the sequence is deliberate and slow. Characterise before diagnosing.
; Diagnose before proposing. Prove the fix in silicon-correlated simulation
; before committing anything. And go back through the same tapeout gate, with a
; person, because a respin is a mask set like any other.

(~ si-silicon-broken (design)
  '(si-ask ($ "Does the bring-up data for " ,design
              " show a functional failure, a performance shortfall beyond the "
              "modelling error this programme has recorded, or a yield far "
              "below the model? Answer 1 if any of the three.")))

(~ si-characterise-failure (design)
  '(std-performed
     (si-do ($ "Characterise the failure on returned silicon for " ,design
               ": sweep voltage, temperature and frequency, run the diagnostic "
               "patterns, read the scan chains and the BIST results, and emit "
               "to state/failure/" ,design
               ". Report the exit status. Do not propose a cause."))))

; Six angles again, and the discipline is the same as everywhere else: a chain
; of explanations agrees with itself, and the first explanation of a silicon
; failure is almost always the most familiar one rather than the true one.
(~ si-failure-lens (angle design)
  '($ "Silicon for " ,design " does not work as modelled. Explain the "
      "characterisation data strictly from this angle: " ,angle
      "\n\nCharacterisation:\n" (si-known "failure")
      "\n\nFour lines:\n"
      "CAUSE: the specific mechanism\n"
      "PREDICTS: what else in the characterisation data must be true if this "
      "is right, that has not been looked at yet\n"
      "CHECK: the exact measurement on existing parts that would confirm it\n"
      "FIX: whether a metal-layer change is sufficient or a full mask set is "
      "required"))

(~ si-diagnose-silicon (design)
  '(std-imagined
     (: max
       (["Choose the reading best supported by the characterisation data.
          Prefer the reading whose CHECK can be run on parts already in hand.
          Return it verbatim, its four lines and nothing else."]
         (: low (si-failure-lens "a timing path that closed in signoff and does
                                  not close in silicon — a model that was
                                  optimistic about a specific structure"
                                 ,design))
         (: low (si-failure-lens "power delivery — the design is fine and the
                                  grid cannot feed it under the pattern that
                                  fails" ,design))
         (: low (si-failure-lens "a functional bug that verification did not
                                  cover, in a corner the constrained-random
                                  generator never reached" ,design))
         (: low (si-failure-lens "a process issue specific to these lots rather
                                  than to this design" ,design))
         (: low (si-failure-lens "an analog or mixed-signal margin — the PHYs,
                                  the PLLs or the SRAM sense amplifiers rather
                                  than the digital logic" ,design))
         (: low (si-failure-lens "a package or board issue that is not in the
                                  die at all" ,design))))))

(~ si-confirm-diagnosis (diagnosis)
  '(-> ,diagnosis
       (si-do "Run the CHECK stated above on parts already in hand, exactly as
               written, and report the result verbatim.")
       (si-ask "Does the result confirm the PREDICTION that was stated before
                the check was run?")))

; ── the fix, proven before it is committed ────────────────────────────────
;
; The simulator that predicted this chip was wrong about it. Correcting it
; against the characterisation data before using it to validate a fix is the
; step that distinguishes a respin from a second attempt at the same mistake.

(~ si-correlate-model (design)
  '(si-do ($ "Correlate the simulation model against the characterisation data "
             "for " ,design
             ": adjust the model until it reproduces the observed failure, and "
             "report what had to change for it to do so. That change is what "
             "the model was wrong about.")))

(~ si-fix-proven (design)
  '(-> (si-correlate-model ,design)
       (si-do ($ "Apply the proposed fix to rtl/out/" ,design
                 " or to the metal layers as the diagnosis requires, then "
                 "re-run the corrected model and report whether the failure is "
                 "reproduced. Report the exit status and the result."))
       (si-ask "Does the corrected model, which now reproduces the original
                failure, show the fix resolving it?")))

(~ si-metal-only (diagnosis)
  '(si-ask ($ "Does the FIX line below state that a metal-layer change is "
              "sufficient?\n\n" ,diagnosis)))

; A metal respin is a fraction of a full mask set and a fraction of the
; schedule. Whether one is sufficient is a technical question with a real
; answer, and treating it as a preference is how a programme spends a full
; mask set on a routing change.
(~ si-respin (design)
  '(-> (si-characterise-failure ,design)
       (= diagnosis (si-diagnose-silicon ,design)
          (% (si-confirm-diagnosis diagnosis)
             (% (si-fix-proven ,design)
                (-> (std-accountable
                      (std-learned
                        ($ "a silicon failure was diagnosed, the model was "
                           "corrected until it reproduced the failure, and the "
                           "fix was proven in the corrected model — metal only: "
                           (si-metal-only diagnosis))))
                    (si-tapeout ,design))
                (-> (std-learned "a fix was proposed and did not resolve the
                                  failure in the corrected model")
                    (std-noted "no respin: the fix is not proven")))
             (-> (std-learned "a silicon diagnosis failed its own check on parts
                               already in hand")
                 (std-noted "no respin: the cause is not understood, and a
                             respin committed now would produce a second mask
                             set with the same defect"))))))

(~ si-handle-silicon (design)
  '(% (si-silicon-broken ,design)
      (si-respin ,design)
      (-> (si-fold-back ,design)
          (std-noted "silicon works as modelled, within the recorded error"))))

; ═══ 49 · THE PROGRAMME'S OWN PREMISE, MEASURED ════════════════════════════
;
; This whole programme rests on a claim: that computing the physical bound
; first, and measuring every design against it rather than against the last
; design, produces better architectures than incremental search does.
;
; That is an empirical claim about a methodology, and a programme built on one
; should measure it rather than assume it. This section is the instrument. It
; is the only part of the programme that could tell its owners the method is
; not working, which is why it is protected from the rewrite mechanism along
; with everything else that grades.

; ── claim one · the bound is actually binding ─────────────────────────────
;
; If every design lands at forty percent of the bound regardless of what it
; commits to, the bound is not a useful constraint — it is a number the search
; never approaches, and computing it first buys nothing.

(~ si-headroom-spread ()
  '(-> (si-do "Run `python3 tools/claims.py --spread headroom --ledger
               state/ledger.jsonl --emit state/claims`. It computes the
               distribution of achieved headroom across every design ever
               evaluated. Report the exit status only.")
       (si-port "state/claims/headroom-spread" |0|)))

(~ si-bound-discriminates ()
  '(std-at-least (si-headroom-spread) (si-share |2| |10| |1|)))

; ── claim two · the analytical gate kills the right designs ───────────────
;
; The cheapest gate is also the one that can waste the most: a design killed
; analytically that would have passed everything is a design the programme
; never built and never knows it lost. Occasionally letting one through anyway
; is how that error becomes measurable.

(~ si-audit-kills ()
  '(-> (si-do "Take three designs killed analytically in the last fifty
               generations, chosen at random, and run them through the full
               flow anyway with `python3 tools/audit_kills.py --emit
               state/claims`. It reports how many would have passed every gate.
               This costs flow time deliberately. Report the exit status only.")
       (si-port "state/claims/false-kills-audited" |0|)))

(~ si-analytical-gate-sound ()
  '|(% (std-at-least |1| (si-audit-kills)) 1 0)|)

; ── claim three · this beats incremental search ───────────────────────────
;
; The comparison that matters and the hardest to make honestly. A control arm
; runs the same budget with the same proposer and no bound: it compares each
; design only against the previous one. If the two arms arrive at the same
; place, the bound was ceremony.

(~ si-control-arm ()
  '(-> (si-do "Run the control arm: `python3 tools/control.py --generations 20
               --no-bound --emit state/claims`. It runs the same proposer
               against the same traces, comparing each design only to its
               predecessor, and reports the headroom the control incumbent
               reached. Report the exit status only.")
       (si-port "state/claims/control-headroom" |0|)))

(~ si-method-earns-itself ()
  '(std-at-least (si-incumbent "headroom")
                 (si-share |11| |10| (si-control-arm))))

; ── the verdict, written whether or not it flatters the programme ─────────

(~ si-claims-report ()
  '(std-deliberated
     (si-do ($ "Write reports/method-" (si-port "state/generation" |0|)
               ".md stating, for each of the three claims below, the measured "
               "number, the threshold, and whether this programme's own ledger "
               "supports it. Say plainly which are not supported. Do not argue "
               "for the method: this report is evidence for a person deciding "
               "whether to keep funding it.\n\n"
               "1 · the physical bound discriminates between designs: spread "
               (si-headroom-spread)
               "\n2 · the analytical gate does not kill designs that would have "
               "passed: audited false kills " (si-audit-kills)
               "\n3 · bound-first beats incremental search at equal budget: "
               (si-incumbent "headroom") " against a control arm at "
               (si-control-arm)))))

(~ si-premise-holds ()
  '|(% (si-bound-discriminates)
       (% (si-analytical-gate-sound) (si-method-earns-itself) 0)
       0)|)

(~ si-check-method ()
  '(-> (si-claims-report)
       (% (si-premise-holds)
          (std-noted "this programme's own ledger supports the method it is
                      built on")
          (-> (std-accountable
                (std-learned "at least one claim underlying this programme's
                              method is not supported by its own ledger: it may
                              be producing good designs for a reason other than
                              the one it was built on"))
              (si-do "Post the method report to the programme channel and say
                      that a premise is unsupported. Do not stop the search:
                      whether to keep running it is a person's decision, and
                      the designs it produces are still measured.")))))

; ═══ 50 · WHAT THIS PROGRAMME CANNOT DO ════════════════════════════════════
;
; Written into the program rather than into a document beside it, because a
; document beside it drifts and this cannot. Each of these is a real limit,
; stated plainly, and each is the reason a specific decision above is left to a
; person.
;
; IT DOES NOT DESIGN CHIPS. Every RTL line is elaborated by a generator from
; parameters, every number comes from a tool, and the structural ideas come
; from a model proposing under angles a person wrote. What this programme does
; is decide which idea is worth the compute and refuse the ones that are not.
;
; IT CANNOT VALIDATE ITS OWN PHYSICS. The constants are inputs. If the
; picojoules per byte in physics/constants.json are wrong, every design in the
; ledger is wrong in the same direction, every comparison between them is
; unaffected, and this programme cannot tell. It can only refuse to be the
; thing that changed them — which is why they are protected and why the check
; for that specific edit is written separately from the general one.
;
; IT CANNOT KNOW A DESIGN IS GOOD. It knows a design passed every gate written
; down. The gap between those two is the set of failure modes nobody thought to
; assert, and that set is discovered in silicon at a cost of one mask set.
;
; IT CANNOT PREDICT THE WORKLOAD. Every design here is optimised for a measured
; mix, and the mix moves — which is why the frontier is kept rather than only
; the incumbent, why the assumptions are audited quarterly, and why a design
; that loses today is recorded with the mix at which it would win.
;
; IT CANNOT DECIDE A TAPEOUT. The single most consequential decision in the
; programme is the one it deliberately does not make. A person answers a port,
; having read a brief assembled entirely from numbers this programme measured
; before it knew whether they would be flattering.
;
; AND IT CANNOT TELL WHETHER THE METHOD IS WORKING FROM THE INSIDE. Section 49
; measures that against a control arm, and reports the answer whether or not it
; flatters the programme. That report is for a person too.

(~ si-limits ()
  '"This programme does not design chips, cannot validate its own physical
    constants, cannot know a design is good rather than that it passed every
    gate written down, cannot predict the workload, and does not decide a
    tapeout. Its guarantee is that every number in every brief was measured and
    recorded before the outcome was known.")

(~ si-state-limits ()
  '(si-do ($ "Write the following to LIMITS.txt, replacing whatever is there, "
             "and report the path: " (si-limits))))

; ═══ 30 · SILICON RETURNS · THE OUTER LOOP CLOSES ══════════════════════════
;
; Once per tapeout, and it is the most valuable data the programme sees. It is
; kept separate from the generation loop because it arrives on a completely
; different clock — months rather than hours — and because what it does is
; correct the instruments rather than judge a design.

(~ si-silicon-returned ()
  '(si-ask "Has silicon returned since the last time this was checked? Read
            state/silicon/PENDING and the tapeout ledger; answer 1 only if
            there are measurements that have not yet been folded back."))

(~ si-fold-back (design)
  '(-> (si-bring-up ,design)
       (si-correct-models ,design)
       (si-report-yield-gap ,design)
       (si-do ($ "Mark " ,design " as folded back in state/silicon/PENDING and "
                 "append its measurements to state/ledger.jsonl beside the "
                 "predictions they correct. Report the path."))
       (std-accountable
         (std-learned "silicon corrected the models this search runs on"))))

; Two outcomes, and the difference between them is the most expensive fork in
; the programme. Parts that work fold back into the models; parts that do not
; go through a diagnosis that is deliberately slower than the pressure to fix
; them — see section 48.
(~ si-check-silicon ()
  '(% (si-silicon-returned)
      (si-handle-silicon "incumbent")
      (std-noted "no silicon has returned since the last check")))

; ═══ 51 · THE LOOP ═════════════════════════════════════════════════════════
;
; The only unbounded thing in the program. Everything it calls is bounded: a
; generation ends at its first failed gate, a rewrite is one transaction per
; stall, a tapeout waits for a person, and four budgets stop the whole
; programme.
;
; An idle turn is four calls. That number matters as much as any other here: a
; search that costs forty calls to notice it is out of budget is a search
; nobody leaves running over a weekend.

(~ si-is-quarterly ()
  '(si-ask "Has a quarter of wall time passed since the last recorded quarterly
            review? Answer from state/last-quarterly and the current time."))

(~ si-maybe-quarterly ()
  '(% (si-is-quarterly)
      (-> (si-quarterly)
          (si-do "Write the current UTC time to state/last-quarterly and report
                  it."))
      (std-noted "not yet a quarter")))

(~ si-turn (value)
  '(-> ,value
       (si-heartbeat)
       (% (si-self-failing)
          (si-stand-down "two consecutive generations ended in tool failure")
          (% (si-affordable-search)
             (-> (si-resume)
                 (si-set-stage |1|)
                 (si-generation)
                 (si-maintenance)
                 (si-check-silicon)
                 (si-maybe-quarterly)
                 (si-set-stage |0|))
             (-> (si-why-unaffordable)
                 (si-stand-down "the programme is out of budget"))))))

; ── the tapeout decision is separate from the search ──────────────────────
;
; Deliberately not inside the turn. A search that stops to wait for a tapeout
; approval runs at the speed of a review committee, and the next design is built
; on the incumbent rather than on whatever was last committed to masks.

(~ si-tapeout-candidate ()
  '(si-ask ($ "Has the incumbent been stable for the configured number of "
              "generations, passed every gate, and not yet been taped out?\n\n"
              (si-known "measurement"))))

(~ si-maybe-tapeout ()
  '(% (si-tapeout-candidate)
      (si-tapeout "incumbent")
      (std-noted "nothing ready for masks this turn")))

(~ si-searching (value)
  '(-> (si-turn ,value)
       (si-maybe-tapeout)))

; ── stopping ──────────────────────────────────────────────────────────────
;
; Three conditions, none of which can be reached by trying harder. The
; incumbent is close enough to the bound that the remaining headroom is not
; worth a programme; the search has stalled and the rewrite did not help; or
; the measurement has stopped meaning anything.

(~ si-near-bound ()
  '(std-at-least (si-incumbent "headroom") (si-share |92| |100| |1|)))

(~ si-measurement-broken ()
  '|(% (si-generalizes "incumbent") 0 1)|)

(~ si-finished (value)
  '(% (si-near-bound)
      |1|
      (% (si-measurement-broken) |1| (si-stalled))))

; ═══ 52 · THE PROGRAM ══════════════════════════════════════════════════════
;
; The route is stated once, so every call in the programme goes to the model
; this search was qualified against. There is no inner route: a search whose
; proposer changes mid-programme is a search whose designs are not comparable
; across generations, and comparability is the only thing a two-hundred-entry
; ledger is for.
;
; The effort floor is `low`, because most calls here are a tool agent being
; told to run a flow step and report an exit status. Five calls per generation
; say `max` where they are written: the proposal mediator, the materialisation,
; what-to-change, the rewrite proposal, and the tapeout brief. Those are the
; ones where being wrong costs a flow run or a mask set.
;
; The invariant wraps everything and is checked after every arrow inside —
; including arrows a future rewrite adds, which is the whole reason it is
; stated here at the boundary rather than at each step someone remembered.

(/ ollama:qwen3.8:27b
  (: low
    (@ (si-within-mandate)
       (-> (si-state-limits)
           (si-characterize)
           (std-loop (si-mandate) si-searching si-finished)))))

; ═══════════════════════════════════════════════════════════════════════════
; WHAT ONE TURN COSTS
;
;   idle, out of budget           4   heartbeat · self-check · spend · stop
;   rejected at the analytical
;   gate                        ~23   propose 7 · materialise 2 · model 1 ·
;                                     physics 0 · defensible 3 · headroom 1 ·
;                                     reason 1 · maintenance 8
;   rejected at simulation      ~31   the above · numerics 2 · simulate 1 ·
;                                     model correction 0–3 · SLA 1
;   rejected before RTL         ~38   the above · compiler 3 · scale-out 1 ·
;                                     software 2 · competitive 2
;   rejected at verification    ~46   the above · RTL 3 · regression 2 ·
;                                     formal 2 · reason 1
;   rejected at physical        ~56   the above · floorplan 3 · synthesis 2 ·
;                                     place-route 2 · thermal 3
;   adopted                     ~68   the above · test 2 · reliability 2 ·
;                                     system 3 · yield 2 · cost 2 ·
;                                     frontier 2 · adopt 1 · provenance 2
;   a search rewrite            +12   replay 1 · choose 1 · propose 1 ·
;                                     inspect 4 · replay 1 · commit 2
;   a tapeout                   +10   brief 1 · post 1 · a person 1 ·
;                                     checklist 0 · freeze 1 · submit 1
;   silicon that works           +8   bring-up 1 · gaps 1 · supersede 0 ·
;                                     yield 2 · fold 2
;   silicon that does not       ~28   characterise 1 · diagnose 7 · confirm 2 ·
;                                     correlate 1 · prove 2 · then a tapeout
;   the quarterly review        ~35   assumptions 2 · method 6 · clean sheet 8 ·
;                                     generalization 2 · reproduction 3 ·
;                                     record 2 · archaeology 4 · digest 2
;
; Every number above is read from the page. The simulator hours, the EDA
; licence hours and the mask cost are not, and are not pretended to be: they
; are ratios a tool writes and this program reads, exactly like every other
; number here that decides something.
; ═══════════════════════════════════════════════════════════════════════════
```

### What it cannot do

It does not design chips: every RTL line is elaborated by a generator from
parameters, every number comes from a tool, and the structural ideas come from a
model proposing under angles a person wrote.

It cannot validate its own physics. If the constants are wrong, every design in
the ledger is wrong in the same direction, every comparison between them is
unaffected, and the program cannot tell. It can only refuse to be the thing that
changed them.

It cannot know a design is good — only that it passed every gate written down.
The gap between those is the set of failure modes nobody thought to assert, and
that set is discovered in silicon at a cost of one mask set.

And it cannot decide a tapeout. The single most consequential decision in the
programme is the one it deliberately does not make.

## 16. Six moves that recur

Read the twelve listings together and the same handful of decisions appears in
each. None of them is a language feature. Each is a *use* of one, and each
answers a specific way of being wrong.

**Validate before use.** Anything arriving from outside — a port value, a peer's
report, a generated program — is classified before it is read, and a rejection
returns the refusal word rather than a plausible sentence, so nothing downstream
can mistake it for a result. The generated program in system 11 is parsed before
it runs for the same reason: a generator that wrote nonsense and one that
declined are different runs.

**Decide with arithmetic.** Every gate that matters in the later systems reads
numbers a tool wrote, as exact ratios, in the numeric plane. A decision made
that way cannot be argued with, because it is not a question. This is the single
highest-leverage move in the paper, and it costs nothing per round.

**Put the meter outside.** The code that computes the score is not in the set the
system may rewrite. Without that, the cheapest route to a better number is a
better scorer — and the system will find it, because it is faster than the
intended route and it always works.

**Fan out against anchoring.** Independent readings run in a square so that none
is told what another said, and where they might converge anyway, the angle is
written as data. A chain of three explanations is one explanation and two
elaborations.

**Bound every recurrence.** The loop may be endless; one unchanged failure
episode may not be. A fault that recurs identically after a repair is being
re-encountered rather than fixed, and the useful responses are backoff, an
alternate method, rollback, quarantine, or a person.

**Keep the reasoning where it will be asked for.** Adoption, repair and rewrite
are wrapped in `<->`; gates and classifiers in `>-<`. The question "why did it do
that" is asked weeks later, and the honest answer is what the run actually
reasoned rather than a summary written afterwards by something that was not
there.

What these have in common is more useful than the list. Each is cheap — a gate,
a wrapper, a comparison, a boundary. Each is visible on the page, so a reader
can check it without running anything. And each **removes** a failure rather
than making it less likely, which is the only kind of guarantee worth having
from a system whose parts are stochastic.

The language enforces none of them. What it does is make all of them statable,
and make their absence visible.

[[FIGURE:29_recurring_moves.svg|Six decisions that appear in every listing past the fourth. Each is cheap, each is checkable without running the program, and each removes a failure rather than making it less likely.]]

## 17. What it all cost

The whole series, counted.

[[FIGURE:24_cost_ladder.svg|Calls per run across the twelve systems. The count is exact while control flow is static, becomes a range once a gate chooses, and becomes a rate per round once a loop turns.]]

Three observations the table makes better than prose.

**Structure is cheap and prompts are not.** Between system 4 and system 8 the
source grows by a factor of ten and the call count roughly doubles. Almost
everything added was arrows, binds, macros, gates and arithmetic, all of which
are free. The expensive additions were the invariant, which buys a rule that
cannot be forgotten, and the fan-out, which buys readings that are actually
independent.

**A gate is a discount, not a cost.** Every `%` in this paper removes calls on
the path not taken. The classification in system 9 costs one call and saves the
entire repair transaction whenever the fault is transient.

**Past system 9 the count stops being a number.** A loop's cost is calls per
round times rounds, and rounds are decided at run time. That is not a defect in
the accounting; it is the point at which a bounded budget stops being optional,
which is why every one of those systems carries one.

## 18. What the host was doing

None of these programs read a file, opened a socket, or ran a command. They said
what should happen and a host did it.

That division is why the same twelve listings can be studied without a provider
attached, run against a local model, or run against a hosted one, without a line
changing. The language owns structure, cost, retention, and the authority
boundary. The host owns models, tools, parallelism, checkpoints, durability, and
permission. An architecture puts work on one side or the other, and the cost of
putting it on the wrong side grows with everything else.

[[FIGURE:05_agent_architecture.svg|Language semantics inside the runtime boundary; persistence, authority, tools, models, and recovery behind explicit host interfaces.]]

A last note on what this paper deliberately did not do. It never claimed that
any of these systems answers better than a single call would. Structure does not
make a model correct, three readings are not more accurate because there are
three of them, and a verifier is a fallible computation unless it is a
deterministic host predicate. What the twelve listings demonstrate is narrower
and, for building anything, more useful: that the organization around calls can
be written down, counted, bounded, and argued with — before it is run, and by
someone who did not write it.

For the theory of large systems, the semantics, and the normative specification,
read the monograph.
