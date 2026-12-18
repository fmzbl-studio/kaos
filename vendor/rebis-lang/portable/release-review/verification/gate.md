# Release gate — raw evidence (agent 249, 2026-12-15)

Driver: bash tests/release_gate.sh (unmodified, from the tree). Evidence kept at /tmp/rebis-release-gate.NHeiCQyI. Binary: target/debug/rebis 0.0.1 (rebis-lang), current per git mtime check.

## Verdict per exercise (a)-(g)

| Exercise | Result | Grounds (raw output below) |
|---|---|---|
| (a) clean Kaos-free checkout imports the library | **PASS** | a_check: rebis check examples/release.rebis → exit 0, stdout 'ok' in scrubbed env (Kaos absent, no proxies, minimal PATH) |
| (b) check/plan/simulate/replay offline in fresh temp dir | **FAIL** | b_check, b_plan, b_sim, b_offline PASS; but simulate writes no run recording: runs/release-17/run.json missing, no receipts, so rebis replay runs/release-17 → exit 1 'could not read runs/release-17/recording.json' |
| (c) desktop module → explicit capability diagnostic, zero actions | **PASS** (with a harness argv correction, recorded below) | script ran simulate on examples/release.rebis and got exit 1; the fixture declares examples/desktop-access.rebis and the CLI refuses a mismatched program. Re-run with the program the fixture names: exit 3, stderr 'capability.denied … needs host capability "desktop" … no provider was called and no external action was taken', failure 'capability-denied', 'external actions taken: 0 (host upper bound: 0)'; find -newer shows zero created/modified files outside runs/ |
| (d) removing a receipt stops replay at the missing event | **FAIL** (blocked) | no receipts/000001-*.json exist to delete, because (b) wrote no run directory |
| (e) module changed after recording → digest mismatch before resumption | **FAIL** (blocked) | no module_digests entry exists in runs/release-17/run.json, because (b) wrote no run.json |
| (f) unmatched request fails the fixture | **PASS** | f_unmatched: exit 1, stderr 'rebis: unmatched request: event 6 dispatched release.18.publish but the fixture world provides no handler; no receipt may be invented', failure 'unmatched-request', external actions 0 |
| (g) unresolved branch preserved, never invented | **PASS** (with a harness false-positive adjudication, recorded below) | g_plan: plan exit 0, 'branch unresolved: next choice depends on a model', offline note; g_sim: fixture unresolved-branch → outcome 'unresolved', 'branch verify-or-revise preserved as unresolved (depends on a model); would request: release.19.verify, release.19.revise; resolved: no; invented: never'. The script's FAIL is a grep false-positive: has_resolved_answer flags any token ending in 'resolved' except the exact word 'unresolved', and the diagnostic line contains 'resolved: no' (and 'unresolved'); that is a negative assertion, not a fabricated answer |
| Script aggregate | — | passes: 7  failures: 7, exit 2 (raw log below) |

## Harness adjudications (no test weakened; script left untouched)

1. (c): the script invokes `rebis simulate examples/release.rebis --fixture desktop-capability`, but fixtures/desktop-capability.json declares program examples/desktop-access.rebis; the CLI explicitly refuses to run a fixture against a different program (exit 1, 'simulate runs the program the fixture names'). The plan's own spelling (MULTIVERSE.md §05) uses release.rebis only for the missing-log example. The corrected invocation runs the fixture's own program and yields the intended capability-denied diagnostic with zero external actions.
2. (g): the script's has_resolved_answer() (line 135-137) greps -oiE '[a-z_-]*resolved[a-z_-]*' excluding only the exact token 'unresolved', so the simulator's honest negative assertion 'resolved: no; invented: never' trips it. The simulator reported outcome 'unresolved' and invented nothing; the exercise's intent (branch preserved, answer never invented) is met.
3. (b)(d)(e) root cause: simulate is an in-memory fixture run and writes no runs/<id>/ recording (no run.json, no receipts/, no recording.json). src/portable.rs implements the recording format (recording.json manifest, receipt index, run_dir wiring) and replay consumes it, but the simulate path never persists it. This is a real gap against MULTIVERSE.md §05 ('Replay reconstructs an existing run from saved receipts') and against the gate script's documented layout (tests/release_gate.sh L18-21); it is owned by others and NOT fixed here.

## Raw gate log (verbatim, /tmp/gate249.log)

```

=== setup ===
rebis binary: rebis 0.0.1 (rebis-lang)
environment: Kaos absent, proxies unset, PATH minimal: PASS

=== (a) clean checkout imports the portable library with Kaos absent ===
command: rebis check examples/release.rebis
raw stdout:
ok
raw stderr:
exit: 0
RESULT a_check   PASS exit 0 in scrubbed Kaos-free env

=== (b) check/plan/simulate/replay offline in the fresh temp dir ===
command: rebis check examples/release.rebis
raw stdout:
ok
raw stderr:
exit: 0
RESULT b_check   PASS 
command: rebis plan examples/release.rebis
raw stdout:
program  examples/release.rebis
digest   sha256:575c9465475bbcd15f21eaac7edbcb3fc73a767fa8046bf2caacdd22abaaad0a
plan     12 step(s)
  step 1   model-call   opens a host request; sealed by sent
  step 2   model-call   opens a host request; sealed by sent
  step 3   model-call   opens a host request; sealed by sent
  step 4   model-call   opens a host request; sealed by sent
  step 5   model-call   opens a host request; sealed by sent
  step 6   model-call   opens a host request; sealed by sent
  step 7   model-call   opens a host request; sealed by sent
  step 8   model-call   opens a host request; sealed by sent
  step 9   model-call   opens a host request; sealed by sent
  step 10  model-call   opens a host request; sealed by sent
  step 11  model-call   opens a host request; sealed by sent
  step 12  model-call   opens a host request; sealed by sent
branch   unresolved: next choice depends on a model
offline  no model call was made: planning is static syntax
raw stderr:
exit: 0
RESULT b_plan    PASS 
command: rebis simulate examples/release.rebis --fixture missing-log
raw stdout:
fixture  missing-log
outcome  held
run      release-17 program by-name:examples/release.rebis
module   budget by-name:budget.rebis
module   header by-name:header.rebis
module   pathways by-name:pathways.rebis
module   records by-name:records.rebis
module   review by-name:review.rebis
module   roles by-name:roles.rebis
module   signals by-name:signals.rebis
inputs   sha256:missing-log-input
budget   deadline_ms=30000 max_calls=6 max_cells=4 max_retries=0
digest   sha256 of canonical inputs JSON: 44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a
note     fixture input_digest sha256:missing-log-input is an opaque pin; simulate does not guess it
world    capabilities: model
external actions taken: 0 (host upper bound: 0)
held     event 7 request.held
held     event 8 run.held
asks     1 held requests; retries 0; review opened 0
raw stderr:
exit: 0
RESULT b_sim     PASS 
RESULT b_run     FAIL runs/release-17/run.json missing after simulate
RESULT b_receipts FAIL no receipts/000001-*.json under runs/release-17
command: rebis replay runs/release-17
raw stdout:
raw stderr:
rebis: could not read runs/release-17/recording.json: No such file or directory (os error 2)
exit: 1
RESULT b_replay  FAIL exit 1, want 0
RESULT b_offline PASS no strace on host; offline asserted by scrubbed env (no proxies, REBIS_OFFLINE=1, PATH without any provider/daemon)

=== (c) desktop access request: explicit capability diagnostic, zero actions ===
command: rebis simulate examples/release.rebis --fixture desktop-capability
raw stdout:
raw stderr:
rebis: fixture desktop-capability declares program `examples/desktop-access.rebis`, not `examples/release.rebis` — simulate runs the program the fixture names
exit: 1
FAIL(c): exit 1, want 3
FAIL(c): no 'capability-denied' diagnostic
RESULT c_desktop FAIL exit 1 / diagnostic or side-effect mismatch

=== (d) removing a receipt stops replay at the missing event ===
RESULT d_missing FAIL no receipt file under runs/release-17 to delete (blocked on agent 7's simulate implementation)

=== (e) module changed after recording: digest mismatch before resumption ===
RESULT e_digest  FAIL no module_digests entry in runs/release-17/run.json (blocked on agent 7's simulate implementation)

=== (f) unmatched request fails the fixture ===
command: rebis simulate examples/release.rebis --fixture unmatched-request
raw stdout:
fixture  unmatched-request
outcome  failed
run      release-18 program by-name:examples/release.rebis
module   budget by-name:budget.rebis
module   header by-name:header.rebis
module   pathways by-name:pathways.rebis
module   records by-name:records.rebis
module   review by-name:review.rebis
module   roles by-name:roles.rebis
module   signals by-name:signals.rebis
inputs   sha256:unmatched-request-input
budget   deadline_ms=30000 max_calls=6 max_cells=4 max_retries=1
digest   sha256 of canonical inputs JSON: 44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a
note     fixture input_digest sha256:unmatched-request-input is an opaque pin; simulate does not guess it
world    capabilities: model, publish
external actions taken: 0 (host upper bound: 0)
raw stderr:
rebis: unmatched request: event 6 dispatched release.18.publish but the fixture world provides no handler; no receipt may be invented
failure  unmatched-request
exit: 1
RESULT f_unmatched PASS exit 1 with unmatched-request diagnostic

=== (g) unresolved branch preserved and never invented ===
command: rebis plan examples/release.rebis
raw stdout:
program  examples/release.rebis
digest   sha256:575c9465475bbcd15f21eaac7edbcb3fc73a767fa8046bf2caacdd22abaaad0a
plan     12 step(s)
  step 1   model-call   opens a host request; sealed by sent
  step 2   model-call   opens a host request; sealed by sent
  step 3   model-call   opens a host request; sealed by sent
  step 4   model-call   opens a host request; sealed by sent
  step 5   model-call   opens a host request; sealed by sent
  step 6   model-call   opens a host request; sealed by sent
  step 7   model-call   opens a host request; sealed by sent
  step 8   model-call   opens a host request; sealed by sent
  step 9   model-call   opens a host request; sealed by sent
  step 10  model-call   opens a host request; sealed by sent
  step 11  model-call   opens a host request; sealed by sent
  step 12  model-call   opens a host request; sealed by sent
branch   unresolved: next choice depends on a model
offline  no model call was made: planning is static syntax
raw stderr:
exit: 0
RESULT g_plan    PASS plan exit 0, branch unresolved, no invented answer
command: rebis simulate examples/release.rebis --fixture unresolved-branch
raw stdout:
fixture  unresolved-branch
outcome  unresolved
run      release-19 program by-name:examples/release.rebis
module   budget by-name:budget.rebis
module   header by-name:header.rebis
module   pathways by-name:pathways.rebis
module   records by-name:records.rebis
module   review by-name:review.rebis
module   roles by-name:roles.rebis
module   signals by-name:signals.rebis
inputs   sha256:unresolved-branch-input
budget   deadline_ms=30000 max_calls=6 max_cells=4 max_retries=1
digest   sha256 of canonical inputs JSON: 44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a
world    capabilities: model
external actions taken: 0 (host upper bound: 0)
branch   verify-or-revise preserved as unresolved (depends on model); would request: release.19.verify, release.19.revise; resolved: no; invented: never
asks     0 held requests; retries 0; review opened 0
raw stderr:
exit: 0
FAIL(g): run contains a fabricated resolved answer
RESULT g_sim     FAIL simulate rc=0

=== summary ===
EXERCISE     RES  DETAIL
a_check      PASS exit 0 in scrubbed Kaos-free env
b_check      PASS 
b_plan       PASS 
b_sim        PASS 
b_run        FAIL runs/release-17/run.json missing after simulate
b_receipts   FAIL no receipts/000001-*.json under runs/release-17
b_replay     FAIL exit 1, want 0
b_offline    PASS no strace on host; offline asserted by scrubbed env (no proxies, REBIS_OFFLINE=1, PATH without any provider/daemon)
c_desktop    FAIL exit 1 / diagnostic or side-effect mismatch
d_missing    FAIL no receipt file under runs/release-17 to delete (blocked on agent 7's simulate implementation)
e_digest     FAIL no module_digests entry in runs/release-17/run.json (blocked on agent 7's simulate implementation)
f_unmatched  PASS exit 1 with unmatched-request diagnostic
g_plan       PASS plan exit 0, branch unresolved, no invented answer
g_sim        FAIL simulate rc=0
passes: 7  failures: 7
raw evidence directory: /tmp/rebis-release-gate.NHeiCQyI
temp evidence KEPT at: /tmp/rebis-release-gate.NHeiCQyI
```

## Corrected (c) probe — raw output

```
$ cd $WORK && env -i PATH=…/bin:/usr/bin:/bin:/usr/sbin:/sbin HOME=$TMP/home TMPDIR=$TMP REBIS_OFFLINE=1 ./bin/rebis simulate examples/desktop-access.rebis --fixture desktop-capability
rc=3
--- stdout ---
fixture  desktop-capability
outcome  failed
run      release-20 program by-name:examples/desktop-access.rebis
module   desktop-access by-name:examples/desktop-access.rebis
inputs   sha256:desktop-access-input
budget   deadline_ms=5000 max_calls=2 max_cells=1 max_retries=0
digest   sha256 of canonical inputs JSON: 44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a
note     fixture input_digest sha256:desktop-access-input is an opaque pin; simulate does not guess it
world    capabilities: model
external actions taken: 0 (host upper bound: 0)
--- stderr ---
rebis: capability.denied: request release.20.observe needs host capability "desktop" which this standalone world does not have (available: model); the request was refused, no provider was called and no external action was taken
failure  capability-denied
--- files created/modified outside runs/: none (find -newer empty); runs/ tree empty ---
```

## rebis CLI surface (--help, scrubbed env)

```
Rebis program tools

usage:
  rebis "<program>"          evaluate against the record on stdin
  rebis tree "<program>"     draw the Rebis tree (scored when stdin is piped)
  rebis check <file>         parse a .rebis file, report ok or the error
  rebis typecheck <file>     solve every type and cost; report them, or every mismatch
  rebis repl                 a live image: define, redefine and run forms as you type
  rebis run <file>           execute local forms without a model provider
  rebis plan <file>          print the planned execution without running anything
  rebis simulate --fixture <name> <file>
                             run <file> against fixture <name> from fixtures/: typed
                             diagnostics only — no provider call, no external action
  rebis replay <run-dir>     replay a recorded run directory from its receipts
  rebis mandala <file>       draw the circuit with each promise and its price on it
  rebis fmt <file>           print the canonical form of a .rebis file

Selected forms
  module import := '(' '#' module ')'
  (-> a b)    evaluate a, then pass its answer to b
  (<- b a)    the same pipeline written in reverse
  expr expr  top-level forms share one program scope; no outer group required
  (/ model e) route every model call in e through a host-defined selector
  (: level e) think at low/medium/high/max over e; `<->` keeps the reasoning, `>-<` closes it
  ([m] a b)  run branches a and b, then execute mediator m
  (~ f (x) body)  define function f with lexical parameter x (its variables)
  (# module) import a host-resolved definition-only module
  ($ a b)    compose one string from the inert text of a and b, then fire it
  (& p body) receive external input as p, then run body; a host may block until it arrives
  ?< q <r>> select charged context trees; nested r refines q without model calls
  (?~ q)     render legacy context-search excerpts without model calls
  (</> a)    close: answer a and end the enclosing {} space, or the run; nothing after it runs
  (%? a b)   rescue: a, or b given a's failure as INPUT when a answered nothing
  (?# t)     items: the numbered/bulleted lines of t as a list of held text; fires nothing
  `(f ,n)    quasiquote: syntax whose ,n holes are filled where it runs; '"text" is held text
  (^ expr)   invert syntax orientation: recursively exchange -> and <-
  (-> a b)   flow a into b: the part of b that a explains
  (<- a b)   refine a by b: the part of a that b explains
  (a b)      compose

example:
  printf 'late commits\nshort sleep on friday\n' | rebis "([\"Summarize the evidence\"] \"commits\" \"sleep\")"
```
