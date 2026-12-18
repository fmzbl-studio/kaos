# Kaos plugins

Start with the [hands-on workshop](PLUGIN_WORKSHOP.md) to build a configurable Git title checker.
Browse the [plugin catalog](https://github.com/fmzbl-studio/kaos-plugins) for source files and test fixtures.

Open **Activity → Plugins** or search for **Plugins** in the command palette.
Choose a plugin, select a hook, enter arguments and run it. For a single
argument you can paste several lines and run the hook once per line.
The same page reviews a local file before installation, shows source and
capabilities, and lets you disable, remove or restore plugins.

## Try the included plugins

Open **Explore examples** to preview any of eleven optional plugins offline.
Try Route Lab with depot A1 and stops J1A9J9, or Cell Studio with rule 90
and 8 generations. Select **Install** to add the example to this project.

These commands run locally without a model or account.

```sh
kaos plugin list
printf 'ready\nERROR disk full\n' | kaos plugin pipe log-alerts run
printf '%s\n' '- [ ] Review logs' '- [x] Done' | kaos plugin pipe task-list run
printf 'alpha\nbeta\n' | kaos plugin pipe number-lines run
kaos plugin emit on-build kaos passed
```

The first filter prints `Investigate: disk full`. The second extracts
`Review logs`. The third numbers the lines starting at 1. The last command
sends a custom event to every enabled subscriber in installation-name order.
The log plugin prints `kaos build passed`. Your build script supplies the event.

## One expression is a plugin

```scheme
(plugin "shout" (hook run (text) (-> text string-upcase)))
```

The source is the execution plan. A hook takes values and returns a value.
The host chooses when to run it and where its result goes. Only declare
capabilities for host operations the program actually uses.

As in Rebis, `->` passes each result forward. In a Scheme hook each
stage is a unary procedure. For example, the number-lines plugin routes
one line through the record, converts its zero-based ID to a line number
and renders it. The append happens once.

```scheme
(plugin "number-lines"
  (capability record-write)
  (hook run (line)
    (define (one-based n) (+ n 1))
    (string-append (-> line kaos/append one-based number->string) " " line)))
```

## Write a plugin

Run `kaos plugin new commit-check` in a working directory. Replace the contents
of `commit-check.scm` with this form. The [workshop](PLUGIN_WORKSHOP.md)
explains the Scheme, the form, settings, tests and optional Git integration.

```scheme
(plugin "commit-check"
  (setting prefix "")
  (setting limit "72")
  (page "Check a commit title" check)
  (tool check "Check one Git title against the project rules. Returns OK or a reason.")
  (hook check (title)
    (define (contains? ch i)
      (and (< i (string-length title))
           (or (string=? (substring title i (+ i 1)) ch)
               (contains? ch (+ i 1)))))
    (let ((prefix (kaos/setting "prefix"))
          (limit (string->number (kaos/setting "limit")))
          (size (string-length title)))
      (cond
        ((not (and (integer? limit) (> limit 0))) "Set a positive integer limit")
        ((>= (string-length prefix) limit) "Shorten the prefix or raise the limit")
        ((= size 0) "Write a title")
        ((or (contains? "\n" 0) (contains? "\r" 0) (contains? "\t" 0))
         "Use one line without tabs")
        ((or (string=? (substring title 0 1) " ")
             (string=? (substring title (- size 1) size) " "))
         "Remove spaces at the edges")
        ((> size limit)
         (string-append "Over limit by " (number->string (- size limit))))
        ((or (< size (string-length prefix))
             (not (string=? (substring title 0 (string-length prefix)) prefix)))
         (string-append "Start with " prefix))
        ((string=? title prefix) "Add a summary after the prefix")
        (else "OK")))))
```

```sh
kaos plugin check commit-check.scm
kaos plugin try commit-check.scm check 'Fix login'
kaos plugin install commit-check.scm
kaos plugin set commit-check prefix APP-
kaos plugin run commit-check check 'Fix login'
kaos plugin run commit-check check 'APP-42 Fix login'
```

The trial accepts the first title. The installed copy asks for the configured
prefix and accepts the revised title. To return to the defaults, run
`kaos plugin reset commit-check`.

The source file is the package. Check and install compile the hooks.
Use try for behavioral checks. Install refuses to overwrite an existing
name. Use `kaos plugin update FILE` with the same name to retain data.
Installation uses the active Pleroma, including
the project chosen by `KAOS_PLEROMA`. A local installation lives at
`<universe>/plugins/<name>/manifest.rebis`, retaining the legacy filename.
Bundled sources are embedded in Kaos. A local copy takes precedence.
Disable and removal persist per Pleroma. `kaos plugin restore-defaults`
restores removed bundled plugins and enables disabled bundled plugins.

## API 1

Use ASCII letters, digits, underscores and hyphens for names. Begin with
a letter or digit. Each manifest declares at least one unique hook with
distinct parameters and one or more body expressions. Version 1 is the default.
Use `(api 1)` to declare it explicitly. Each hook returns its final value.

Kaos targets a portable subset of [R7RS-small](https://standards.scheme.org/official/r7rs.pdf).
Use integers, strings, booleans, symbols, lists and immutable vectors at
the boundary. Use `if`, `cond`, `begin`, `and`, `or`, `let`, `lambda`,
local definitions and quotation. See [procedures.txt](../kaos-scheme/src/procedures.txt) for the primitive
list. The base library also provides unary `map`, `filter` and `vector->list`.
Avoid implementation-specific modules. The host passes text as data,
including text that resembles source code. Strings print literally and
other values print as Scheme data. Pipe mode drops #f, reuses the same
instance until EOF and stops on the first error.

| Declaration | Operations |
| --- | --- |
| None | Pure computation and `(kaos/say value)` for written Scheme text |
| `(capability record-read)` | `(kaos/lines)`, `(kaos/line id)`, `(kaos/recall topic limit budget)` |
| `(capability record-write)` | `(kaos/append text)` returns the first added zero-based line ID |

Each instance has a private record. CLI invocations start empty. The Rust
host can supply a record and inspect append and denial audit entries.
Review plugins as trusted local code before checking or installing them.
Hooks share the host process. The runtime requests interruption after two
seconds of execution. This is cooperative and provides no hard memory or
CPU isolation. Keep slow work out of dispatch hooks.

## Dispatch policy

`gate-dispatch (charge)` runs before claiming queued work, even with no
balance. `gate-charge (charge remaining)` additionally needs a known balance
in cents from `KAOS_CREDIT_REMAINING_CENTS` or the universe's
`credits.json` field `remaining_cents`. A missing balance skips that hook.
The CLI and UI convert its second argument to nonnegative integer cents.

Return a string or symbol. The strictest decision wins across enabled
policies. `allow` permits normal work, `plan` limits work to high priority,
direct or Abraxas requests, and `deny` leaves it queued. Invalid policies,
unrecognized decisions and malformed configured balances block the claim.
Disable a broken plugin to isolate it. The optional credit-budget example
keeps limits in a Scheme let expression. Test the boundaries before installing.
No default plugin changes dispatch or spends money.

## Build a client workflow

Start with a piece of work someone does repeatedly. This example collects
finished jobs from an existing script, shows a form for manual entry and
lets Abraxas read the count. A scheduled hook drafts a report for review.

```scheme
(plugin "handoff"
  (api 1)
  (setting team "Support")
  (capability state)
  (capability propose)
  (page "Record job" on-complete)
  (tool count "Read the number of completed jobs awaiting a report")
  (every 86400 report)
  (hook on-complete (job)
    (kaos/put "last" job)
    (kaos/put "count"
      (number->string (+ 1 (string->number (kaos/get "count" "0"))))))
  (hook count () (kaos/get "count" "0"))
  (hook report ()
    (let ((n (kaos/get "count" "0")))
      (if (string=? n "0") #f
          (begin
            (kaos/put "count" "0")
            (kaos/propose "reports"
              (string-append (kaos/setting "team") " finished " n
                             " jobs. Last job was " (kaos/get "last" ""))))))))
```

Save as `handoff.scm`. Use a disposable project for this exercise.

```sh
export KAOS_PLEROMA="$(mktemp -d)"
kaos plugin check handoff.scm
kaos plugin try handoff.scm on-complete A
kaos plugin install handoff.scm
kaos plugin set handoff team Dispatch
kaos plugin settings handoff
kaos plugin emit on-complete B
kaos plugin run handoff count
kaos plugin tick
kaos plugin actions handoff
```

The count is one. The trial used fresh in-memory data. Only B appears in
the pending report. The count resets when the report is queued, even if
the reviewer later rejects it. Use a unique job ID and store a receipt if
your event producer can send duplicates. Keep the project path so you can
inspect the results. Unset KAOS_PLEROMA to return to your usual project.

### Declaration reference

Declarations can appear in any order inside one plugin form. Hook references
must resolve in that form. Duplicate declarations fail validation.

| Form | Meaning |
| --- | --- |
| `(hook name (arg ...) expr ...)` | A fixed-arity entry point. All normal arguments arrive as strings. |
| `(setting key "default")` | Editable text up to 4096 bytes. Use a symbol or string for the key. |
| `(page "Title" hook)` | A named form in Plugins. Parameter names label the fields. |
| `(tool hook "Description")` | Publish this hook in the Abraxas tool catalog. Describe side effects. |
| `(every seconds hook)` | Schedule a zero-argument hook at a positive integer interval. |
| `(capability name)` | Request one host capability. Declare each separately. |

The host checks schedules during its passes. The first check is due
immediately. A successful call stores its timestamp. Missed intervals
coalesce into one call. Failures remain due. With the host stopped, use
the Plugins page or `kaos plugin tick`. An event name such as on-complete
only fires when a producer emits it. Use run to target a single subscriber.

### Scheme programming model

The language supports general recursion, closures and higher-order functions.
This gives plugins a Turing-complete programming model. Each real invocation
has finite resources. For a large queue, store a cursor and process a bounded
batch on each tick. Keep helper definitions local to the hook.

```scheme
(plugin "repeat"
  (hook run (n)
    (define (repeat f count x)
      (if (= count 0) x (repeat f (- count 1) (f x))))
    (let ((count (string->number n)))
      (if (and (integer? count) (>= count 0))
          (repeat (lambda (x) (+ x 2)) count 1)
          "Expected a nonnegative integer"))))
```

With input 3 the result is 7. The final recursive call is in tail position.
Only #f is false. Use `'()` for an empty list, `'allow` for a symbol and
`"allow"` for text. A local binding made by let is visible in its body.
Use nested lets when one binding depends on another. For example,
`(map string-upcase (filter string? '("a" 2 "b")))` returns `("A" "B")`.
Use the [base library](../kaos-scheme/src/base.scm) and primitive list above
as the portability contract. Full R7RS libraries and VM extensions are
outside API 1. Return data that the host can represent, never a procedure.

### Host procedures

| Capability | Call and result |
| --- | --- |
| None | `(kaos/setting "team")` reads the effective declared value. |
| None | `(kaos/json text)` encodes text as a JSON string, including the quotes. |
| state | `(kaos/get key fallback)` reads text or returns the fallback. |
| state | `(kaos/put key text)` stages a write and returns the text. |
| rebis | `(kaos/rebis "(= x (&) \|(+ x 2)\|)" "40")` returns the text 42. |
| propose | `(kaos/propose "reports" text)` queues an external request and returns its ID. |
| app | `(kaos/app json-text)` queues an application operation and returns its ID. |

Rebis gets a fresh record and the input through `(&)`. No models, imports
or external resources are available there. Source, input and output are
each limited to 64 KiB. Keep source constant when accepting client data.

Each installation keeps settings, key/value data, schedules and actions in
state.json. Writes are serialized per plugin and committed together after a
successful hook. A failing hook rolls back its staged data. Earlier successful
pipe lines remain committed. Keys take 1–256 bytes, values and action bodies
up to 64 KiB. Keep the serialized file under 16 MiB. Removal archives state
under a hidden timestamped JSON filename in the plugins directory. Back up
the project before migrating data. Use versioned keys when changing formats.
Treat these local files and action history as plaintext. Keep secrets out of
settings and payloads. Disable pauses execution. Reset restores setting defaults.

### Review and delivery

Open Plugins to inspect the exact request, then approve or reject it.
Approval alone sends nothing. For HTTPS delivery, a trusted operator sets
the destination in the environment of the app or an API-enabled CLI.
Select **Send via HTTPS** on the approved request or use deliver. Replace the
example endpoint and ID with your own after checking the destination.

```sh
export KAOS_CONNECTOR_REPORTS=https://example.invalid/reports
kaos plugin actions handoff
kaos plugin approve handoff ID
kaos plugin deliver handoff ID reports
```

Use `kaos plugin reject handoff ID` to decline a pending request. Connector
names become uppercase with hyphens mapped to underscores after the
KAOS_CONNECTOR_ prefix. Delivery sends a UTF-8 text POST with the action
ID as Idempotency-Key, a 15-second timeout and no redirects. Deduplicate
IDs at the receiver. A request moves from approved through sending to
delivered or uncertain. If delivery is uncertain or a crash leaves sending
behind, reconcile with the destination before any manual retry.

For app control, declare app and supply an operation from the app's operation
catalog. The work-requests example uses this expression inside a hook.

```scheme
(kaos/app
  (string-append "{\"op\":\"run.start\",\"source\":"
                 (kaos/json (kaos/say prompt)) "}"))
```

The inner conversion quotes the prompt for Rebis. The outer one quotes the
result for JSON. Review the operation and select **Run reviewed operation**
in Plugins. Normal app confirmations still apply. The kaos-app connector
is reserved. Plugin management operations cannot be proposed recursively.
An operation can start work that uses a model or incurs cost. Available
operations depend on the app build. New native widgets, internal events
and operations outside the catalog require a host change.

### Abraxas and app automation

In a local tools-enabled session, ask Abraxas to write a manifest, test
sample inputs and install it in the chosen project. It can refresh exports
with `plugin_catalog()` and invoke a published hook with
`plugin(plugin, hook, args)`. Changing source requires refreshing the
catalog. A tool export controls discovery. A trusted operator with management
access can still invoke hooks directly. Review the full source and requested
capabilities before authorizing changes.

The attached app accepts JSON operations. For example, after installing
handoff, send one object at a time.

```json
{"op":"plugin.configure","name":"handoff","values":{"team":"Support"}}
```

```json
{"op":"plugin.run","name":"handoff","hook":"count","args":[]}
```

| Operations | Fields besides op |
| --- | --- |
| plugin.list | None |
| plugin.source, plugin.settings, plugin.enable, plugin.disable | name |
| plugin.check, plugin.install, plugin.update | source containing the complete manifest |
| plugin.try | source, hook, args as an array of strings |
| plugin.run | name, hook, args as an array of strings |
| plugin.configure | name, values as a map of declared keys to strings. Omitted keys revert to defaults. |

The management API omits approval, rejection, delivery and removal.
Keep review with a person. Access to a general shell carries the authority
of its operating-system account.

### Shipping a plugin

Keep one folder per plugin with manifest.scm, a README, representative
inputs and expected outputs. Test invalid values, repeat events, an empty
queue and a disabled installation. Check and try the file, then install in
a fresh project to exercise persistence. Inspect pending actions before
connecting a live service. Use update for same-name revisions and retain
the previous source for rollback. See the catalog's test.sh for a runnable
example. Ship only the source file to install. No separate SDK is needed.
