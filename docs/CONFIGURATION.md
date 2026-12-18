# Kaos configuration

Kaos has one persistent, non-secret configuration file and a small set of
environment-only values used for launch overrides and child-run transport.
API keys have their own private credential store. The persistent file is created on first run at:

```text
$XDG_CONFIG_HOME/kaos/config   # when XDG_CONFIG_HOME is set
~/.config/kaos/config           # otherwise
```

The generated file is intentionally self-documenting. Kaos does not rewrite
an existing file when new settings are added. `/config restore` (or **restore
defaults** in the visual Settings tab) replaces the persistent file with the
current documented defaults.

## Precedence and storage

For uppercase settings, the effective order is:

1. An explicit environment variable already present when Kaos starts.
2. The matching value in `kaos/config`.
3. The documented default.

A Rebis **run** adds two program-local layers on top. For one `kaos rebis run`
— whichever host starts it — the full order, highest first, is:

1. flags typed on that command line;
2. the program's [`config.rebis`](#program-run-configuration-configrebis);
3. the process environment (what the shell or the launching host exported);
4. `settings.env` beside the program;
5. `kaos/config`;
6. the documented default.

When the process starts, values read from the file seed missing uppercase
environment variables. This lets the terminal, visual editor, child runs, and
library crates share one behavior without each parsing the file. `theme` and
`vim_mode` are lowercase editor preferences and remain file-backed; they are
not exported as environment variables.

Provider credentials are never written to this file. Open **Settings → API keys**
in the visual app to add, replace, or remove OpenRouter, OpenAI, Anthropic,
Serper, and Tavily keys. Search for a provider or its variable name (for example,
`OPENROUTER_API_KEY`) to go directly to its editable field. Paste the key and
choose **Save key**, or use **Save changes** to save it with other edits.
Keys are masked, cleared from the form after saving, and stored separately in
`kaos/credentials` with owner-only permissions on Unix. Saved keys apply to new
requests immediately and load when the standalone visual app starts.
`kaos auth` and explicit shell exports use the same credentials. Claude and
Codex subscription accounts continue to use their own CLI logins.

The optional Telegram controller has a separate private configuration at
`$XDG_CONFIG_HOME/kaos/telegram/config.json` (otherwise
`~/.config/kaos/telegram/config.json`). Open `kaos telegram` for its terminal screen
or `kaos telegram visual` for its native window. These configure the bot token,
approved numeric user IDs, workspace, model override, concurrent jobs (default
4), and job timeout (default 3600 seconds). The file is owner-only on Unix.
`KAOS_TELEGRAM_BOT_TOKEN` and comma-separated `KAOS_TELEGRAM_ALLOWED_USERS`
override saved values. Keep the token out of the ordinary Kaos config.
An empty approved-user list starts in setup mode: `/start` and `/id` reply
with the sender's own numeric ID, while KAOS controls remain unavailable.
Saving a token with no approved users starts this listener in either screen.
After adding your ID, save and restart the bot to apply the approval.
Existing Telegram chats retain their own `/cd`, `/model`, `/use`, `/notify` and
`/follow` choices; `/model default` follows the main Kaos configuration for both
Abraxas's turns and the workspace agents. `/auto` sets the same
`abraxas.auto-accept` flag every window reads. Waiting plans, chats and what the
bot has already announced are kept in `state-BOTID.json` beside the
configuration. See [Abraxas on Telegram](TELEGRAM.md) for
setup and every command.

The terminal `/config` editor preserves comments and ordering when changing one
key. `:w` saves and `:q` returns. The visual **Settings** tab shows every key
below, its type, default, behavior, example, dirty state, and the actual file
path. Search opens matching groups directly, including API keys. Settings are
grouped into appearance, providers, context and memory, agent behavior, web
search, conclave, voice, runtime, and diagnostics. **Reset** returns one field
to its documented default; **Save changes** keeps the edit. Theme changes save
and apply immediately. **Restore defaults** resets non-secret preferences and
live runtime switches while preserving stored credentials.

Saving settings updates values supplied by the config file in the running app
and newly launched children, including optional fields that were previously
empty. Already-running children retain their inherited environment, except for
the shared live concurrency and machine-access switches. Existing source panes
keep their editor mode until reopened. Explicit launch environment overrides
are identified beside the affected setting; remove the override and relaunch
to use the saved preference. API-key saves explicitly replace the key in the
current window as well as its store. Removing an exported key clears it from
this window, but that shell can supply it again on the next launch.

The session working directory is editable under **Session only**. Per-run
mode, authority, lane, and input remain in **Runs**. The advanced environment
reference documents launch roots, optional integrations, test hooks, and
private process transport; these are not global preferences.

## Program run configuration: `config.rebis`

A program can carry **how it is run** in a file named `config.rebis` next to it.
Every Kaos run of that program reads it — `kaos rebis run` in a terminal, the
visual desk's source tab, the TUI buffer, a detached run, the `--auto` restart
supervisor and `kaos rebis resume` — so a program that needs tools, a model,
wide concurrency or its own variables runs correctly from wherever it is
started, without a wrapper script or a remembered flag.

```text
; config.rebis — read by Kaos, never executed. One setting per form.

; run options: the `kaos rebis run` flags, by name
(allow-tools)                       ; bare = on
(auto)                              ; (auto false) = off
(think max)                         ; --think=max; (think) = --think
(checkpoint "log/run.checkpoint")   ; relative paths resolve against this file

; any UPPERCASE name: a Kaos config key or any environment variable
(KAOS_REBIS_MAX_CONCURRENCY 64)
(KAOS_REBIS_SHARED_PARALLEL 1)
(KAOS_MODEL "openrouter:z-ai/glm-5.3-flash")
(MY_PROGRAM_SETTING on)             ; programs may define their own
(KAOS_REBIS_MAX_CALLS "")           ; empty = unset: back to the built-in default
```

**Run options** are lower-kebab-case and are exactly the flags of
`kaos rebis run`:

| Option | Form | Same as |
| --- | --- | --- |
| `allow-tools` | switch | `--allow-tools` — agents get file and command tools |
| `auto` | switch | `--auto` — restart supervisor and auto stance |
| `chaos` | switch | `--chaos` |
| `chat` | switch | `--chat` |
| `sudo` | switch | `--sudo` |
| `dry` | switch | `--dry` |
| `no-think` | switch | `--no-think` |
| `think` | optional value | `--think` or `--think=LEVEL` (`off`, `on`, `low`, `medium`, `high`, `max`) |
| `attempts` | value | `--attempts=N` |
| `depth` | value | `--depth=MODE` |
| `checkpoint` | path | `--checkpoint=PATH` |
| `program-root` | path | `--program-root=DIR` |

A switch is on when written bare or with `true`/`on`/`yes`/`1`, and off with
`false`/`off`/`no`/`0`. Path values are resolved against the directory that
holds `config.rebis`, so the file means the same thing from any working
directory.

**Variables** are any UPPER_SNAKE_CASE name: every key in this document, any
variable a provider or tool reads, or one the program defines for itself. A
value may be a bare word or a `"string"`. An empty string unsets the variable,
which returns a Kaos key to its built-in default even when `kaos/config` sets
it.

**Precedence.** `config.rebis` outranks the environment, `settings.env` and
`kaos/config`, and is outranked only by flags typed on the command line (see
[Precedence and storage](#precedence-and-storage)). That is deliberate: hosts
pass their whole environment to the runs they start, and the terminal copies
`kaos/config` into the environment before the program is read, so a file that
merely filled gaps — as `settings.env` does — would lose to values nobody chose
for this program. Type a flag to override the file for one run, for example
`kaos rebis run --think=low main.rebis`.

**Discovery.** Kaos uses the nearest `config.rebis` in the program's directory
— the file's directory, or the `--program-root` a host passes for a buffer or a
snapshot — or in any directory above it. To choose explicitly:

```bash
kaos rebis run --config=ops/fast.rebis main.rebis   # this file instead
kaos rebis run --no-config main.rebis               # ignore config.rebis
KAOS_PROGRAM_CONFIG=ops/fast.rebis kaos rebis run main.rebis
KAOS_PROGRAM_CONFIG=off kaos rebis run main.rebis
```

**Visibility and errors.** A run that uses one prints `config PATH` as its first
line. `kaos rebis check main.rebis` reports the file it found and how many
options and variables it sets. A malformed file — an unknown option, a
mixed-case name, a missing value, an unclosed form — stops the run with the
file and line rather than running some other way than written. `kaos rebis run
--help` prints this reference in short.

**Trust.** `(allow-tools)` in a `config.rebis` grants file and command tools to
every run of every program beneath that directory. Treat the file like a
script: review one you did not write before running programs next to it.

**`config.rebis` and `settings.env`.** Both live beside a program. `settings.env`
(`KEY = value` lines) supplies variables only, and yields to anything already
in the environment — use it for defaults a person may override by exporting.
`config.rebis` sets run options as well as variables, and wins — use it for how
the program must run.

## Persistent settings

The defaults below are the values written by a new installation. An empty
default means that the optional override is disabled.

### Appearance and editor

| Key | Default | Type | Meaning |
| --- | --- | --- | --- |
| `theme` | `dark` | choice | Shared terminal and visual palette; accepts `dark` or `light`. Text and structure are achromatic in both; only the danger and success states carry a hue — see [semantic colour](KAOS_VISUAL_IDENTITY.md#semantic-colour). |
| `vim_mode` | `false` | boolean | Default Vim-style bindings for newly opened Rebis editors. |

### Executable and module paths

| Key | Default | Type | Meaning |
| --- | --- | --- | --- |
| `REBIS_COLLECTION_PATH` | *(automatic)* | path | Optional Rebis collection root or modules directory for source-only imports. Applies to newly launched programs. |
| `KAOS_BIN` | *(automatic)* | path | Optional Kaos executable used by the visual app to launch child runs. |

### Stance

| Key | Default | Type | Meaning |
| --- | --- | --- | --- |
| `KAOS_CHAOS` | `true` | boolean | Compose the work as a Rebis program before running it. Applies to Rebis runs and sigil stacks; chat turns are composed regardless of this setting. |
| `KAOS_COLLECTION_FETCH` | `true` | boolean | Fetch the Rebis module collection (`fmzbl/rebis-collection`) into `~/.kaos/rebis-collection` at startup when nothing else provides it. `REBIS_COLLECTION_PATH`, a project's own `modules/`, and a sibling checkout all take precedence — each is somebody being specific, and the fetch is the general answer. Shallow, since this is a library to read rather than a repository to work in. Turn it off on a machine with no route to GitHub, or for a build that must be reproducible from what it already has; a failure is never fatal. |
| `KAOS_AUTO` | `false` | boolean | Full auto: grant authority up front and retry a failed step from its checkpoint instead of pausing for a person. Never answers an `&` port and never retries a refused gate. Offered before the work starts on the Runs tab, in the run modal, beside the chat input, as `/auto` in the terminal app, and as `--auto` on `kaos rebis run`. |
| `KAOS_AUTO_ATTEMPTS` | `6` | integer | How many times full auto may heal one piece of work, backing off 1s, 2s, 3s, 5s, 8s, 13s. `0` disables healing without changing the stance. |
| `KAOS_CHAOS_DEPTH` | `escalate` | choice | How much of chaos mode's own machinery a turn runs. `escalate` (the default): one attempt, a triage of it, and a panel ONLY on a turn the triage doubts — `(-> solo (% triage (.) panel))`. Every other depth is a product and pays for all of its branches on every turn; this one is the coproduct and pays for the second look only where it is wanted, which is why it is the default. `panel` (attempts plus a fixed judge, on every turn), `full` (brief, panel, verify, gate), `adaptive` (one firing writes a two-stage work-then-check program and that is the whole turn — `KAOS_CHAOS_ATTEMPTS` does not apply here), or `generative` (the same attempts `panel` runs, but converged by a mediator that itself writes the convergence — scoped to just an arrow, a backflow, and a definition — instead of a fixed judge). Chat uses one agent run by default. Setting depth, attempts, or a Chaos budget enables the configured harness. Outside chat, depth applies with `KAOS_CHAOS` on. Set with `/depth` in chat, `kaos config set KAOS_CHAOS_DEPTH …`, the Settings tab, or `--depth=…` on `kaos rebis run`. |
| `KAOS_CHAOS_ATTEMPTS` | `2` | integer | How many independent attempts `panel`/`full` depth runs before a judge picks one. `1` skips the judge entirely. Ignored at `adaptive` depth. Set with `/attempts` in chat, `kaos config set KAOS_CHAOS_ATTEMPTS …`, the Settings tab, or `--attempts=N` on `kaos rebis run`. |

When off, Rebis runs and sigil stacks use direct agent work. When on, they run a
composed Rebis program. Chat turns are composed in either mode.

A chat turn is composed into a program instead of answered, **always** — that
one is no longer a setting. `KAOS_CHAOS` governs the surfaces where direct is
still a real choice: a Rebis run gives each model node the whole Kaos pipeline
instead of one node-scoped agent, and a sigil stack's generated program runs
the same way. `/chaos [on|off]` toggles those in the terminal app, the visual
editor has a `chaos` checkbox for them, `kaos rebis run --chaos` turns it on
for one run, and every child process inherits it.

A composed program is queued as a run; its execution is a separate step and may
require approval, depending on the run's authority settings.

### Concurrency on a single-GPU server

`KAOS_REBIS_MAX_CONCURRENCY` defaults to 4. Set it to `1` to serialize Rebis
parallel branches, for example when calls share a local inference server:

```text
KAOS_REBIS_MAX_CONCURRENCY = 1
```

### Search results

What a `search` hands an agent. The right shape depends on the model: a small
one does better with three good results than with ten it has to weigh, while a
large one can use the whole list.

| Key | Default | Type | Meaning |
| --- | --- | --- | --- |
| `KAOS_SEARCH_RESULTS` | `8` | integer | How many results to show. `0` means whatever the provider returned. |
| `KAOS_SEARCH_SNIPPETS` | `true` | boolean | Include each result's summary line, not only its title and link. |
| `KAOS_SEARCH_SNIPPET_CHARS` | `200` | integer | How much of a summary to keep. `0` keeps it whole. |

Turning snippets off makes a results list several times smaller in the prompt,
at the cost of an agent that has to fetch a page to learn what it is about —
usually a bad trade, and occasionally the right one when the list is long and
the titles are descriptive.

### The game

### Reading the open web

Present when built with `--features browser`. See
[`BROWSER.md`](BROWSER.md).

| Key | Default | Type | Meaning |
| --- | --- | --- | --- |
| `KAOS_BROWSER_VISIBLE` | `false` | boolean | Open a window when a page has to be rendered, so the browsing can be watched. |
| `KAOS_BROWSER_BINARY` | unset | path | An already-provisioned automation browser to use instead of the one Kaos fetches. |

Headless is the default because it is what works everywhere: a window steals
focus, cannot run over ssh or in CI, and on a fan-out opens one per branch.
Visible is what you turn on deliberately, to look. `/browser watch` sets it,
the visual editor's **web** tab has the same toggle, and Kaos asks once a
session before the first live run when a browser is provisioned.

`KAOS_BROWSER_BINARY` is for a host that has placed a Chrome-for-Testing build
somewhere itself. It is **not** a way to point Kaos at your everyday Chrome:
that profile holds your logged-in sessions, and an agent driving it would be an
agent authenticated as you everywhere — which also breaks the promise that the
crawler reads only what is public.

The browser Kaos provisions lives under `~/.kaos/browser`, is pinned by version,
and runs on a profile that starts empty every time. Nothing is downloaded except
by an explicit `/browser install`.

### Detached runs

See [`PROCESSES.md`](PROCESSES.md).

| Key | Default | Type | Meaning |
| --- | --- | --- | --- |
| `KAOS_PROCESSES_DIR` | `~/.kaos/processes` | path | Where the records of detached runs are kept. |

One `key value` file per process, beside a log with the same stem, and the
operating system's process table as the source of truth for what is still
running. Override it to keep two Kaos installations apart on one machine, or to
keep a test suite out of the registry you are actually using.

### Mind and providers

| Key | Default | Type | Meaning |
| --- | --- | --- | --- |
| `KAOS_MODEL` | `sim` | text | Provider/model binding shared by chat, agents, conclaves, and Rebis prompts. May name a chaos role — see [Naming a mind by role](#naming-a-mind-by-role). |
| `KAOS_CHAOS_EXPERT` | *(empty → `KAOS_MODEL`)* | text | The mind `chaos:expert` names — the hard one, for the stages that do the work. |
| `KAOS_CHAOS_FAST` | *(empty → `KAOS_MODEL`)* | text | The mind `chaos:fast` names — the quick one, for restating, formatting, and one-token gates. |
| `KAOS_CHAOS_CHEAP` | *(empty → `KAOS_MODEL`)* | text | The mind `chaos:cheap` (or `chaos:thinking`) names — the cheap one that still deliberates, for judging, checking and verifying. |
| `KAOS_THINK` | `off` | choice | How hard reasoning-capable models think before answering: `off`, `on`, `low`, `medium`, `high`, `max`. `true`/`false` still read as `on`/`off`. Reasoning and the answer share **one** token budget, so a lower level is what leaves more room for the reply. |
| `KAOS_AGENT_THINK` | (inherits `KAOS_THINK`) | choice | Reasoning level for the multi-call tool-agent loop only. A tool-agent turn makes many model calls, so this is the strongest cost lever; it is also a correctness lever, since deeper thinking solves more hard tasks. The ladder runs `off`, `on`, `low`, `medium`, `high`, `max`, as `KAOS_THINK` does. Set `off`/`low` for faster turns, or `high`/`max` for harder work. Chat, Rebis nodes and other calls keep `KAOS_THINK`. |
| `KAOS_TIMEOUT_S` | `120` | seconds | Wall timeout for one-shot completions such as `/cast`. |
| `KAOS_CHAT_TIMEOUT_S` | `600` | seconds | Wall timeout for one model turn in a tool-using chat or coding agent. |
| `KAOS_ABRAXAS_STEPS` | `` | integer | Starting step budget for a turn Abraxas works itself (default 200; grows while work advances). Abraxas works by default, delegates when asked, when the request is about the Pleroma's beings, or when a being is more accurate, and never delegates when told to do it itself. See [UNIVERSE](UNIVERSE.md). |
| `KAOS_ABRAXAS_WORK_TIMEOUT_S` | `` | seconds | Whole-turn time allowance when Abraxas works itself (default 7200); `KAOS_ABRAXAS_TIMEOUT_S` still bounds each model call. |
| `KAOS_MODEL_CONTEXT_TOKENS` | *(auto)* | integer | Actual window for the selected model when its host does not advertise one. Cached provider metadata is refreshed off the response path; unknown models use a conservative 16384-token allocation. Reserves instructions, tool schemas, the current request and reply before sizing history. |
| `KAOS_CHAT_WINDOW_BYTES` | `16384` | integer | Ceiling for conversation on providers without prefix caching. Model-aware allocation can lower it. Saved sessions supply question-relevant symbolic excerpts as well as recent exchanges; the full conversation remains searchable with `recall`. |
| `KAOS_CHAT_ANCHOR_BYTES` | `32768` | integer | Ceiling for conversation context on cache-capable providers, further bounded by the selected model. Half is reserved for question-relevant quotations outside the cached prefix. Compression releases recent-history space in batches. No extra summarization model call. |
| `KAOS_AGENT_CONTEXT_BYTES` | *(fitted, at most 65536)* | integer | Working tool-history ceiling. Shared model-aware allocation reserves room for the request and response. Completed call/result groups compact together with short evidence receipts; current instructions remain intact. Full traces stay in the archive and `recall` searches them. External CLI agents also manage their own internal histories. |
| `KAOS_AGENT_NO_FOLD` | `0` | boolean | Set to 1 to keep older reads expanded until regular window eviction. By default Rebis folds batches of older tool results locally. Originals remain available via recall. |
| `KAOS_VISUAL_MEMORY` | `auto` | choice | Retain original images and send pixels on first encounter without an extraction call. On reuse, create one bounded vision/OCR observation and use its ASCII dictionary immediately. Internal recall restores originals. Extraction and recall use billed model calls. `off` or `original` sends original attachments directly. |
| `KAOS_VISUAL_MEMORY_BYTES` | `8192` | integer | Total escaped visual-dictionary ceiling, further bounded by the model allocation. A definition that cannot fit leaves its image attached. This is a byte budget, not an image-token guarantee. |
| `KAOS_VISUAL_MEMORY_DIR` | *(session store)/visual-memory* | text | Private local originals and observations, keyed by content and observer. No automatic eviction; clearing this directory removes visual memory. |
| `KAOS_AGENT_TURN_TOKENS` | empty (1000000 initial allowance) | integer | Agent work allowance measured as uncached input plus output; `0` removes the bound. This is not a dollar limit: cache reads still cost money, writes can carry a premium, and input/output prices differ. Displayed input always includes cached tokens. Applies to metered providers. At the allowance the agent is asked to finish; twice the ceiling ends the turn. |
| `KAOS_AGENT_TURN_BUDGET_S` | derived | integer | Seconds one agent turn may run before it is asked to finish. `0` or unset derives the clock from the turn's own step allowance times its per-step estimate, capped at four hours; a pinned value wins outright and uncapped, because a number written by hand is a decision. The second of the three stops on a turn — `KAOS_MAX_STEPS` counts actions, this counts seconds, `KAOS_AGENT_TURN_TOKENS` counts the bill — and it exists because neither of the others can see a wedge: one turn was found 7h02m in on 3s of CPU, still inside its ninth step, with every individual deadline honoured. Checked between steps, never inside an action, so nothing is cut half-done. Reaching it does not end the turn: the mind is told this is its last turn and asked to answer now, and what it writes is the result. It buys one model call and never another step, so a spent clock still cannot pay for more work. Only a mind that reaches for tools after being asked to finish ends the turn outright, and even then whatever it wrote is handed back. |
| `KAOS_HOST_CEILING_WATCHER_S`, `KAOS_HOST_CEILING_ROUTINE_S`, `KAOS_HOST_CEILING_REVIEW_S`, `KAOS_HOST_CEILING_BUILD_S` | `300`, `600`, `1800`, `2700` | seconds | The turn timeout ladder: the hard wall one dispatched turn gets by kind — a watcher or warden, a manager's hand-out or a turn of letters and reports, a reviewer, everything else. Unpinned, a ceiling is never below the soft clock (`KAOS_AGENT_TURN_BUDGET_S` or the host's) plus two minutes. A turn still running at its ceiling is evicted: told to stop, its charge put back at the head of its queue with what already ran, its being idle, and `timeout GOD/BEING` written to the dispatch log; `kaos pleroma health` counts them. `"turn_ceiling_s": N` in an Archon's `workspace.json` pins every kind for that Archon. |
| `KAOS_HOST_WEDGE_S` | `600` | seconds | Demiurge self-heal: a dispatch round that moves nothing (no dispatch-log line, no step in a turn it runs) for this long while work waits is restarted in place. Its turns are told to stop, their claims are released, and the fresh round's sweep re-queues each charge with what already ran. |
| `KAOS_HOST_MAX_TURNS` | `12` | integer | Most dispatched turns in flight at once across every Archon of a round; each Archon is further bounded by its lanes. An urgent turn is never queued behind it. |
| `KAOS_HOST_SLOW_TURN_S` | `120` | seconds | A dispatched turn running this long stops holding its round back: once only slow turns are in flight, a spent round rolls over in place, so one slow Archon never holds the others' next turns. |
| `KAOS_HOST_CHEAP_MODEL` | empty, else `KAOS_CHAOS_CHEAP` when bound | text | The cheap tier: watcher and routine turns of beings not attuned to a mind of their own run on it. |
| `KAOS_PROGRESS_MODEL` | `0` | boolean | Generate separate progress summaries with extra model calls. The default reuses existing narration without additional calls. |
| `KAOS_PROGRESS_EVERY_S` | `25` | seconds | Interval between visible progress messages in visual chats and Abraxas. An opening update appears immediately; subsequent updates report new recorded activity and elapsed time. Quiet waits do not repeat the same message. Abraxas exposes model calls, tool starts and completed actions. Updates stay outside tool folds and are saved with the work trace. They do not become final answers or new requests. `0` disables periodic updates. The terminal retains its model-written progress paragraphs. |
| `KAOS_THEURGY_MODEL` | empty | text | The model a Pleroma mystery that thinks — `(ask …)`, `(judge …)`, `(consensus …)`, `(writ …)`, `(staffed …)` — asks while it is enacted (`kaos pleroma enact`, or Abraxas). A `/` in the mystery routes a call elsewhere. Empty uses `KAOS_MODEL`. Such a mystery is enacted, not planned, then cast like any other plan. |
| `KAOS_GENESIS_THINK_EVERY_S` | `3600` | seconds | How often a universe's genesis that thinks — `(judge …)` whether it needs another God, `(writ …)` what that God should do — is enacted on its own. A genesis that only reads the Pleroma runs every two minutes for free; a thinking one spends a model call each time, so it runs at most once per this interval, shared by every window and host holding the universe. `0` never runs it. |
| `KAOS_EVOLVE_EVERY_S` | `21600` | seconds | How often a program Angel's program may evolve: the mind rewrites it from its recent performances, and the rewrite is adopted only if it passes a free rehearsal (parses, type-checks, performs the last charge, destroys nothing). Only an Angel that has performed since it last evolved is asked, one model call each. `0` never evolves. |
| `KAOS_MIC_ALLOWED` | empty | boolean | Whether Kaos may use the microphone. Asked in a window the first time the top bar's microphone is pressed; empty = not asked yet, `0` = no (pressing asks again). The microphone is the app's own: ALSA on Linux, Audio Queue on macOS, opened at run time, 16 kHz mono. |
| `KAOS_WAKE` | `0` | boolean | The "Hey Abraxas" voice command. Listens all the time; the phrase is recognised on this machine against three takes recorded when it is turned on (`wake.json` beside the config file), and idle audio is not transcribed until it is heard. While a response is active, speech also goes to the configured transcriber to recognize the standalone “stop” command. On waking, Abraxas plays a short chime and says “Hey, what's up?” before listening for the command. The conversation then stays open — no wake phrase needed while Abraxas answers and for 30 s after — until "that's all", "goodbye" or "stop listening". Mute stops the listener until it is unchecked. |
| `KAOS_STT_MODEL` | `auto` | choice | Who transcribes the microphone. `free`: CMU PocketSphinx on this machine (no key, no cost; English, less accurate). `openrouter:<model>`: an audio-capable OpenRouter model. `openai:<model>`: `whisper-1` or `gpt-4o-mini-transcribe`. `auto`: OpenRouter's Gemini Flash with that key, else `whisper-1`, else `free`. |
| `KAOS_TTS_MODEL` | `free` | choice | The voice spoken answers use. `free`: espeak-ng on this machine. `openai:tts-1` / `openai:gpt-4o-mini-tts`: OpenAI's voices. `off`: never spoken. Only answers to something said to the microphone are read, with pictures, tables and code mentioned rather than spelled out. |
| `KAOS_VOICE_MUTE` | `0` | boolean | The mute tickbox beside the microphone: answers are shown rather than spoken, and the “Hey Abraxas” listener is stopped until Mute is unchecked. |
| `KAOS_PRETTY` | `1` | boolean | Pretty mode. Every visual-app chat (Abraxas on Home, the Chat tab, God and Multiverse conversations) sets answers as a page: headings, nested and task lists, tables, note/warning callouts, code, and pictures drawn from fenced ```chart, ```progress, ```tree and ```flow blocks. Off uses the plain renderer. The *Pretty mode* tickbox beside each chat's message box writes it for all of them. |
| `KAOS_SEQUENTIAL` | `0` | boolean | Runs model calls to each Ollama server one at a time, for a machine with a single local inference server. Every call takes that server's turn — an OS lock file under the process registry, held only for the one request — so calls queue across every Kaos process and a dying process releases its turn. Servers are keyed by address; hosted providers are never queued. Waiting in line does not count against a call's timeout. The Multiverse's global *All multiverses: one model call at a time* check (or Settings) switches this live everywhere. Each multiverse row also has its own persistent check. Effective sequencing is global OR local: global on always wins even when a multiverse's own check is off; with global off, only checked multiverses queue. Both switches are re-read for every call and while a call waits. |
| `KAOS_MAX_RETRIES` | `4` | integer | Retries transient provider failures, with Fibonacci backoff (1, 1, 2, 3, 5, 8, ... seconds) and a per-attempt timeout that grows 1x, 2x, 3x, 5x and then holds. Set a number to raise or lower the cap. The default is finite on purpose: an unbounded stream let a run whose owner had gone re-send a full turn at a shared model indefinitely, so four abandoned runs kept a 27B busy for 25 hours and every new run queued behind them. Invalid requests, refusals, authentication failures, and user cancellation are not retried. |
| `KAOS_MAX_TOKENS` | `32768` | integer | `max_tokens` sent to OpenAI-compatible providers. A guard against a runaway generation, not a budget: set it lower only to bound cost. |
| `KAOS_NUM_PREDICT` | *(empty)* | integer | Optional Ollama `num_predict` generation cap. Empty means **no cap** — Ollama imposes none of its own, and a long reply runs out of window, not of permission. Set it only to stop a looping model burning the timeout. |
| `KAOS_OLLAMA_KEEP_ALIVE` | *(empty)* | text | How long Ollama holds the model loaded after a call (e.g. `30m`, `-1` for forever). Empty leaves Ollama's own five-minute default. Worth setting for agent runs: Ollama reuses the prompt-processing state of a call that shares a prefix with the last one, and a tool loop is nothing but prefixes — unloading between steps throws that away, so a run with gaps longer than the default re-processes its whole history from scratch every step, on top of paying the model reload. |
| `KAOS_NUM_CTX` | *(empty)* | integer | Optional Ollama `num_ctx`. Empty fits the window to each prompt, reserving 8192 tokens for the reply — Ollama's own 4096 default silently drops the front of a longer prompt and leaves no room to answer in. Kaos fits up to 65536 on its own; set this to pin a window your hardware can hold. |
| `KAOS_FABLE_FALLBACK_MODEL` | *(empty)* | text | Claude model used as an optional fallback after a Fable refusal. |
| `KAOS_PROVIDER_SORT` | *(empty)* | text | OpenRouter routing preference: commonly `throughput`, `latency`, or `price`. |
| `KAOS_PROVIDER_ONLY` | *(empty)* | text | Comma-separated OpenRouter provider slugs; disables provider fallbacks. |
| `KAOS_ROUTE_ALLOW` | *(empty)* | text | Comma-separated model prefixes a RUN may route itself to with `(/ ,name …)`. Empty means unrestricted. Selectors written in the source are never checked — only ones a program chose. |
| `OPENAI_BASE_URL` | `https://api.openai.com` | URL | OpenAI-compatible API host root. |
| `OPENROUTER_BASE_URL` | `https://openrouter.ai/api` | URL | OpenRouter API host root. |
| `OLLAMA_HOST` | `http://127.0.0.1:11434` | URL | Ollama server; bare `host:port` values also work. |

Examples:

```ini
KAOS_MODEL = ollama:qwen3:4b
KAOS_THINK = low
KAOS_TIMEOUT_S = 300
KAOS_NUM_CTX = 32768
OPENAI_BASE_URL = https://my-openai-compatible-host.example
```

`KAOS_MODEL` accepts the same provider forms exposed by `/model`, including
`sim`, `ollama:model`, `openai:model`, `openrouter:vendor/model`, and
`anthropic:model` (or the shorthand `claude:sonnet`, `claude:opus`, `claude:fable`
and friends, which name a model on the Anthropic API). `KAOS_MAX_TOKENS` is for hosted
chat-completions. Local Ollama generation is bounded by the context window,
not by a token cap: Kaos sizes `num_ctx` per prompt and reserves 8192 tokens
for the reply, so `KAOS_NUM_PREDICT` should normally stay empty and
`KAOS_NUM_CTX` is the knob worth touching.

### Voice interruption

While the microphone is listening, say **“stop”** to interrupt the current
response and stop spoken playback after recognition. Cancellation needs no
confirmation or new agent turn. Recognition uses `KAOS_STT_MODEL`, including its
remote service when configured. During playback, the wake listener accepts
only this command; click-to-talk recordings also recognize it while a response
is active. In an open conversation, “stop listening” ends listening and longer
phrases such as “stop the server” remain ordinary requests.

### Naming a mind by role

A chaos program can ask for a *kind* of mind rather than a specific one:

```
(/ chaos:expert "implement the change and run the tests")
(/ chaos:cheap  "did that verification find an error? answer 1 or 0")
(/ chaos:fast   "reply with that result only")
```

The three settings above say what those roles mean on this machine, which is
what lets the same program run on a Claude subscription here and on a local
Ollama there without being edited. A role that is not bound resolves to
`KAOS_MODEL` — whatever mind everything else already runs on; a role bound to
another role is refused rather than followed, so the three cannot form a cycle,
and a `chaos:` name that is not a role resolves to `sim` rather than quietly
spending the expensive one.

The roles are **model variables**, not chaos-only spellings. `KAOS_MODEL =
chaos:expert` is a complete binding: chats, runs, games, conclaves, the
multiverse and every new session resolve it to the mind `expert` names on this
machine, exactly as a program asking for the role does. Bind the roles and
point `KAOS_MODEL` at one of them and the whole of Kaos runs on the minds you
chose, with nothing else edited:

```ini
KAOS_CHAOS_EXPERT = openrouter:vendor/frontier-model
KAOS_CHAOS_CHEAP  = ollama:qwen3:14b
KAOS_MODEL        = chaos:expert
```

`/model chaos:expert`, a run queued with that selector, and a program's
`(/ chaos:expert …)` all land on the same mind. One indirection is followed:
a `KAOS_MODEL` naming a role whose own setting is empty resolves to `sim`
rather than to itself, and an unbound role's fallback does the same — a role
is never what a role resolves to.

The visual Runs tab offers the three under **minds…**, beside the chaos mode
radio. The Settings tab lists them with the same filtered dropdown
`KAOS_MODEL` gets, and `chaos:expert`/`chaos:fast`/`chaos:cheap` are themselves
offered everywhere a model selector is — including as a value for `KAOS_MODEL`.

The visual Settings editor provides a filtered model dropdown for `KAOS_MODEL`,
including the currently installed Ollama names. The terminal `/model` palette
and Rebis `model` command autocomplete the same names as `ollama:model`. Kaos
gets the live list by running `ollama ls` against `OLLAMA_HOST`; use the visual
editor's **refresh Ollama** button, or `/models` in the terminal, after pulling
a model. Custom provider/model values can still be typed directly.

Thinking is off by default, and when it is on it has a **level**: `low`,
`medium`, `high`, or `max`, plus `on` for whatever effort the model itself
defaults to.

The level exists because reasoning and the answer share one token budget. Ollama
reports a single `eval_count` for the pair and `num_predict` caps them together,
so there is no percentage to divide between them — the only way to leave more
room for the answer is to ask for less deliberation. A model that fills its
window with a monologue and never answers is thinking too hard for the space it
has, not short of permission to keep going. When that happens Kaos retries down
the ladder (`low`, then `off`) before reporting a failure, and the level also
scales the turn's own timeout, because a monologue is generated at the same rate
as an answer.

A level is only sent when one is named, so `on` puts exactly the value it always
put on the wire and a server too old to know the level vocabulary is unaffected.
On OpenRouter the level currently reads only as on/off — its reasoning parameter
is set from whether any thinking was asked for.

The terminal `/think [off|on|low|medium|high|max]` persists the setting, and a
bare `/think` still toggles. The visual Settings tab offers the same values as a
picker, the chat pane has a per-session level, and the visual run modal has a
per-run one. Terminal Rebis runs accept `/run --think`, `/run --think=low`, or
`/run --no-think`; the non-interactive command accepts
`kaos rebis run --think[=level] FILE` and `kaos rebis run --no-think FILE`. An
omitted run flag uses `KAOS_THINK`.

### Agent working

| Key | Default | Type | Meaning |
| --- | --- | --- | --- |
| `KAOS_MAX_STEPS` | Fibonacci-sized | integer | Starting action allowance. Reaching it automatically grants the next Fibonacci rung without pausing. |
| `KAOS_MAX_AGENT_STEPS` | empty (uncapped) | integer | Optional hard ceiling for agent steps. Empty lets Fibonacci step budgets continue growing. |
| `KAOS_ALLOW_SUDO` | `0` | boolean | Let an agent's shell actions ask for elevation. A guardrail against accident, not a sandbox. |
| `KAOS_FULL_MACHINE_ACCESS` | `0` | boolean | Global live trust switch: every provider, Abraxas, God and worker may access absolute paths anywhere, run without provider sandboxes, and use passwordless elevation. |
| `KAOS_LOAD_ROOTS` | *(empty)* | text | Extra `:`-separated directories a Rebis `(&: path)` may read, beyond the run's own. |
| `KAOS_LOAD_ANYWHERE` | `0` | boolean | Remove the path limit on `(&: …)` entirely. Prefer `KAOS_LOAD_ROOTS`. |
| `KAOS_HAND` | *(empty)* | tri-state | Native tool calling for OpenRouter, OpenAI and Ollama. Empty, `auto` or `1` uses it; `0` forces Kaos's parsed action protocol. |
| `KAOS_PROTECT` | *(empty)* | text | Comma-separated path fragments whose file-tool writes and edits are refused. |
| `KAOS_NO_FORGE` | `0` | boolean | Skip automatic `kaos_repro.py` reproduction-script forging when no gate exists. |
| `KAOS_NO_DREAM` | `0` | boolean | Skip the short hypothesis call between failed coding attempts. |
| `KAOS_NO_PARADIGM` | `0` | boolean | Skip rotating debugging hypotheses on retries. |
| `KAOS_ALLOW_TOOLS` | `0` | boolean | `1` lets a launched agent edit files and run commands without asking; this is the `--allow-tools` flag. |

`KAOS_PROTECT` is a mutation guard, not a complete sandbox: reads remain
available and a shell command can bypass it. The fine-grained level is
`KAOS_AUTHORITY` (answer, edits, commands); `KAOS_ALLOW_TOOLS` is the older
boolean kept for scripts.

### Conclave and myth

| Key | Default | Type | Meaning |
| --- | --- | --- | --- |
| `KAOS_MYTH` | `(gather vote (spread ${KAOS_K} fire))` | Rebis expression | Orchestration expression used by `/conclave`. `${KAOS_K}` is expanded while loading. |
| `KAOS_K` | `5` | integer | Default width of the myth's `(spread k fire)`; values below one become one. |
| `KAOS_AGENTIC` | `0` | boolean | Turn myth leaves into isolated read/edit/bash agent sessions instead of completions. |
| `KAOS_ARENA` | `.` | text | Working-tree root copied for each agentic leaf. |
| `KAOS_MAX_CONCURRENCY` | `3` | integer | Maximum concurrent agentic conclave leaves; values below one become one. |
| `KAOS_BASH_TIMEOUT_S` | `600` | seconds | Default per-shell-action timeout. The agent overrides it per command with `timeout_s`. |
| `KAOS_MAX_BASH_TIMEOUT_S` | empty (uncapped) | seconds | Optional ceiling on a model-named `timeout_s`; empty imposes no built-in ceiling. |
| `KAOS_GATE_TIMEOUT_S` | `300` | seconds | Wall timeout for one validation gate or test command. |
| `KAOS_QUIET` | `0` | boolean | Suppress live agentic progress while retaining the verdict and diagnostics. |

The myth is its own small S-expression language — kaos's composition layer,
documented in `kaos-agent/src/myth.rs` — not Rebis and not a hard-coded
workflow. Its forms are `fire`, `(ask "role")`, `(spread N X)`, `(gather G X)`,
and `(pipe A B …)`, where a gate `G` is `vote`, `first`, `(check "shell-cmd")`,
or `(mirror P)`. The default is a conclave: fan out five ways, then vote.

```lisp
(gather vote (spread 5 fire))
```

With `KAOS_AGENTIC=1`, each `fire` leaf works in an isolated copy of
`KAOS_ARENA`; the selected result is then checked and returned. Without it,
the leaves are ordinary model answers. `KAOS_MAX_CONCURRENCY` controls these
agentic sessions and is independent of the Rebis branch setting described
below.

### Abraxas scheduling

Ask Abraxas to check something later or repeat a task. Its `timer` tool saves a
one-time background run with the same model, universe, workspace and conversation.
For example: “Check the build every 10 minutes for the next two hours, with a
three-minute limit per check.” It can configure those limits through its existing
shell tool; no extra model runs happen while waiting.

The same controls are available directly:

```sh
kaos abraxas schedule --after 5m "Check whether the build finished"
kaos abraxas schedule --every 10m --for 2h --timeout 3m "Inspect the build and report changes"
kaos abraxas schedules
kaos abraxas cancel-schedule ID
kaos abraxas pause-schedules
kaos abraxas resume-schedules
```

`--runs N` limits the number of occurrences. Repetitions are at least ten seconds
apart, never overlap, and coalesce missed occurrences after sleep. `--timeout`
limits the entire run, including model calls and tools, only when explicitly
provided. By default there is no scheduled-run deadline. Abraxas grows its
time, step and token allowances in the same live turn without replaying completed
actions or making model calls just to renew an allowance. Explicit
`KAOS_AGENT_TURN_BUDGET_S`, `KAOS_MAX_AGENT_STEPS` and
`KAOS_AGENT_TURN_TOKENS` limits still apply, as do individual model/tool timeouts
and Stop. Existing schedules with a saved numeric timeout retain that limit;
the schedules list shows it. A failed run stops that schedule instead of retrying
uncertain actions automatically.

The scheduler continues with the window closed while the computer is awake.
After a reboot, opening Abraxas or resuming schedules restarts it. Scheduled
answers appear in chat; proposed rites retain their acceptance step and pause
that schedule until reviewed. Chat's **Schedules** fold provides pause, resume,
cancel and review controls. **Stop** interrupts active work and pauses automatic
runs. Sending another message or pressing Resume enables automation again.

Jobs and results live under the session store's `abraxas-schedules` directory.
Completed jobs are archived separately so a permanent conversation does not
re-read its entire scheduling history on each poll.

### Twin-ladder transcript compaction

| Key | Default | Type | Meaning |
| --- | --- | --- | --- |
| `KAOS_UNIT` | `700` | integer | Character charge granted by one Fibonacci transcript rung. |
| `KAOS_BASE` | `500` | integer | Character floor retained by the middle of a compacted transcript. |
| `KAOS_RUNGS` | `5` | integer | Number of meaningful charge rungs around the first intent and newest observation. |

These settings apply to callers of the legacy charge library. Familiar and
Conductor now share `KAOS_AGENT_CONTEXT_BYTES`: they preserve recent exchanges until
the window fills, then compacts older exchanges in batches. Both ends of large
observations survive, including command headers and final results. Native tool
calls and their observations always compact together. User corrections remain
whole, and omitted source details can be read again.

The [symbolic context guide](MEMDEX.md) documents the shared allocation,
query retrieval, ASCII dictionaries and archive recovery across chats, Abraxas,
agent deliveries and Rebis programs. Large runtime-delivered Rebis input uses
the selected model's chat history ceiling; authored instructions, interpreter
values and checkpoint keys retain their original bytes. The history limits
are UTF-8 byte ceilings, not exact model-token or total-request limits.

### Rebis runtime

| Key | Default | Type | Meaning |
| --- | --- | --- | --- |
| `KAOS_REBIS_MAX_EXPANSIONS` | `256` | integer | Structural macro-expansion budget, including recursive calls. `0` disables expansion. |
| `KAOS_REBIS_MAX_MODULES` | `64` | integer | Distinct uncached module-load budget for `(# name)`. `0` disables imports. |
| `KAOS_REBIS_MAX_CONTEXT_VISITS` | `8388608` | integer | Shared query-byte/match/node work budget per outer `?< ... >` operation, or per numeric context observation including its operand. Applies to runs and chat; `0` disables these operations. |
| `KAOS_REBIS_MAX_CALLS` | `1024` | integer | Model-backed prompt budget. [Chat programs](AGENT_REBIS.md) share at most three calls per turn. `0` disables model calls inside those programs. |
| `KAOS_REBIS_MAX_CONCURRENCY` | `4` | integer | Parallel branch bound for Rebis square evaluation. `1` or `0` means sequential. |
| `KAOS_REBIS_GIT_WORKTREES` | `0` | boolean | Opt into detached Git worktrees for parallel, live tool-using `[]` children. |
| `KAOS_REBIS_SHARED_PARALLEL` | `0` | boolean | Run live tool-using `[]` children concurrently in one shared working tree, for a program that coordinates its own writes. Usually set in the program's `config.rebis`. |
| `KAOS_REBIS_TIMEOUT_S` | `600` | seconds | Timeout for one model-backed Rebis turn, not the whole recursive process. |
| `KAOS_REBIS_MAX_RECOVERIES` | `12` | integer | How many times in a row `KAOS_REBIS_RESTART` may relaunch a run that ended having done no work, before the supervisor stops and leaves the last failure on screen. Twelve rungs of its Fibonacci wait is roughly one and three quarter hours — long enough for a server reboot, short of a program that cannot succeed. The supervisor described this bound from the beginning and did not enforce it: a run reached recovery attempt 47 over twelve hours, re-sending a full turn at a shared model on every rung while every newly started run queued behind it. |
| `KAOS_REBIS_KNOWLEDGE` | `0` | boolean | Attach the full Rebis reference — README, `docs/*.md`, and the systems paper — to a chat's system prompt, so a chat asked to write Rebis reasons from the reference instead of going looking for the source. The text comes from the `rebis-lang` crate this build links, which compiles it in, so there is nothing to point at and no way for the reference to describe a different version of the language than the parser actually running. Roughly 80K tokens on **every** turn, which is why it is off by default. The visual chat pane has a per-conversation `rebis knowledge` tick that overrides this default for that conversation either way; a Rebis node agent's tool-calling run never carries it, so a hosted program firing thirty node agents a round does not each pay for it. |

These limits are applied by the host when it constructs Rebis's
`RuntimeLimits`. They are independent counters: a program can exhaust its
macro, module, or model-call budget while the other counters remain available.
The structural budgets are shared across nested calls and parallel branches.

Hosted TUI runs treat `KAOS_REBIS_MAX_CALLS` as a renewable slice: reaching the
slice pauses the live child at a continuation-safe boundary and the user can
grant another slice. A direct terminal run reports the model-call diagnostic
when its allowance is exhausted. Unlike the three zero-disable budgets,
`KAOS_REBIS_MAX_CONCURRENCY=0` is normalized to sequential execution and
`KAOS_REBIS_TIMEOUT_S=0` falls back to its safe default.

`KAOS_REBIS_GIT_WORKTREES=1` makes filesystem-writing square children eligible
for parallel execution. Kaos snapshots the parent working tree without
changing its branch or index, creates one detached worktree per child, and
reconciles edits in source order before the mediator. The later child wins an
overlapping hunk; the combined changes are left unstaged. Git and a repository
are optional capabilities: if `git` is missing, too old for `git worktree`, or
the current directory is not in a repository, Kaos reports the reason (and
advises installing/upgrading Git when applicable) and runs the square
sequentially.

`KAOS_REBIS_SHARED_PARALLEL=1` is the other way to run tool-using children
concurrently: in the SAME working tree, with no copy and no merge. It is for
programs that coordinate their own writes — each branch writes only into its
own directory (for example one made with `mktemp -d`), and files the branches
share are append-only and written under a lock (for example `flock`). Worktree
isolation would be wrong for such a program: it copies the whole tree for every
branch, and its merge rule (the later child wins an overlapping hunk) drops
rows two branches appended to one ledger. Without either setting a run with
`--allow-tools` evaluates every square sequentially, whatever
`KAOS_REBIS_MAX_CONCURRENCY` says. When both are on, worktrees win. The bound
is still `KAOS_REBIS_MAX_CONCURRENCY`, and a program whose squares nest — lanes
that each fan out — needs it at least as large as the widest moment of the
graph, or inner squares queue behind outer ones.

### Diagnostics

| Key | Default | Type | Meaning |
| --- | --- | --- | --- |
| `KAOS_DEBUG` | `0` | boolean | Adds diagnostics in selected provider, conductor, and shared-library paths. |

## Environment-only values

| Variable | Use |
| --- | --- |
| `KAOS_STREAM` | Set to `0` to read hosted replies whole instead of streaming them, for servers with incompatible streaming support. |
| `KAOS_STREAM_IDLE_S` | Seconds of silence allowed on a hosted reply stream before retrying; defaults to 180. |
| `KAOS_STARTUP_TRACE` | Print native-window startup phase timings to standard error for local performance diagnosis. |


`KAOS_AUDIT_MODEL` chooses the model for the explicitly enabled live agent
audit test (default `llama3.2:3b`).

These values are intentionally not persistent Settings entries. The visual
Settings tab displays them in **Environment Only & Secrets** as a read-only
boundary reference.

### Credentials

| Variable | Use |
| --- | --- |
| `OPENAI_API_KEY` | OpenAI or OpenAI-compatible provider credential. |
| `ANTHROPIC_API_KEY` | Anthropic API credential. |
| `OPENROUTER_API_KEY` | OpenRouter provider credential. |
| `SERPER_API_KEY` | Serper web-search credential. |
| `TAVILY_API_KEY` | Tavily web-search credential. |
| `KAOS_CONFORMANCE_MODEL` | Overrides the model the conformance suite runs against; a test-harness setting rather than a preference. |

Use visual **Settings → API keys** or `kaos auth`, which store credentials
separately with owner-only file permissions, or export a key in the shell that
launches Kaos.

### Discovery and frontend overrides

| Variable | Use |
| --- | --- |
| `KAOS_RUN_GRAPH` | Where a `kaos rebis run` writes its live run graph — every branch, model call, tool step, line of output and join as it happens — read by `kaos rebis watch`, the TUI and the visual desk. Unset, `~/.kaos/runs/graphs/<pid>.graph`. The run announces the path as a `graph PATH` line. Format: `kaos-core/src/run_graph.rs`. |
| `KAOS_RUN_GRAPH_FIXTURE` | Test-only: a run graph file the kaos-visual run-graph render test draws instead of its fixture. |
| `KAOS_RUN_GRAPH_NEEDLE` | Test-only: search text that render test highlights in a call's log (default `exit`). |
| `KAOS_SELF_BIND_ROLE` | Test-only: set to `run` by the processes self-registration test so a child copy of the test binary plays a shell-launched run — registers itself and binds its redirected output to the registry. |
| `KAOS_RUN_GRAPH_CONTINUE` | Run transport, never set by hand: a run's own pid, so an `--auto` restart in place (same pid) appends to its graph rather than starting a new one. |
| `KAOS_PROGRAM_CONFIG` | Which [`config.rebis`](#program-run-configuration-configrebis) a `kaos rebis run` uses: a path names one, `off` ignores it. Unset, the nearest one in the program's directory or above applies. `--config=PATH` and `--no-config` do the same for one run. |
| `KAOS_VISUAL_BACKEND` | Linux native-window backend: `auto` (default), `x11`, or `wayland`. Auto prefers X11/XWayland when both transports are advertised. Wayland-only desktops retain normal backend selection. Set before launching `kaos visual`. |
| `KAOS_DIAGNOSTICS_DIR` | Directory for `crash.log` and `performance.jsonl`; defaults to `~/.kaos`. Slow editor frames of at least 50 ms record stage timings through a bounded background writer. The performance log rotates at about 2 MB and contains no conversation text. Native presentation waits remain covered by the watchdog. |
| `KAOS_HANDBOOK_ISOLATED` | Test-only confirmation that handbook fixtures use isolated state before creating demonstration content. |
| `KAOS_HANDBOOK_SHOTS` | Test-only output directory for the opt-in visual handbook screenshot fixture. |
| `KAOS_TEST_ABRAXAS_MODE` | Test-only mode for the private detached Abraxas supervisor/worker fixture. |
| `KAOS_TEST_PINNED_WINDOW` | Test-only guard: set by the kaos-agent context-window test when it re-runs itself with `KAOS_NUM_CTX` pinned, so the re-run asserts the pinned value instead of re-spawning. Never set by hand. |
| `KAOS_LAYOUT_SHOTS` | Test-only. A directory where the kaos-visual multiverse layout tests (`cargo test -p kaos-visual --lib`) write PNG renders of the views they resize — the chain rungs, the map inspector and its card, the patch dock — one per width, both themes where they draw them. Unset, those tests do nothing. |
| `KAOS_FEED_SHOTS` | Test-only. A directory where the kaos-visual composer layout test (`incoming_messages_sit_beside_or_above_chat_with_one_composer`) writes PNG renders of the feed at each width it sweeps, one per theme. Unset, the test does nothing. |
| `KAOS_LOOM_SHOT` | Test-only. A comma-separated list of case names the kaos-visual loom screenshot tests render alone instead of the whole suite; one bare name has the same effect. Unset, every case renders. |
| `KAOS_TIMESTAMP_AT` | Test-only. Set by the timestamp tests on the test binary they re-execute: a Unix time in seconds the child reports as if it were now, so date rendering is checked across time zones and DST. Never set by hand. |
| `KAOS_SESSION_DIR` | Redirects the saved-conversation store away from `~/.kaos/sessions`. Keeps a test suite, or a throwaway experiment, out of a real chat history. |
| `KAOS_HISTORY_DIR` | Redirects visual chat input-history files away from the user's home directory; tests use a scratch directory so prompts cannot alter a real history. |
| `KAOS_BENCH_TRACE` | Test-only. How many trace lines each model turn carries in the kaos-visual long-chat frame-cost benchmark (`cargo test -p kaos-visual --release frame_cost_of_a_long_chat -- --ignored`); unset, 40. |
| `KAOS_MIC_OUT` | Test-only. Where the kaos-visual microphone test (`record_to_a_file`, ignored by default) writes what it recorded, as 16 kHz mono WAV. |
| `KAOS_MIC_SECONDS` | Test-only. How long that microphone test records; unset, 5 seconds. |
| `KAOS_STT_SAMPLE` | Test-only. A 16 kHz mono WAV the transcription tests (`a_recording_becomes_words`, `a_recording_becomes_words_for_free`, ignored by default) turn into words. |
| `KAOS_APP_WINDOW` | The pid of the Kaos window `kaos app …` drives. Set by the window for the Abraxas turns it starts, so they control that window; unset, `kaos app` picks the most recently active live window. Commands go through the window's inbox under the process registry (`app/<pid>/`). |
| `KAOS_SKY_SHOTS` | Test-only. A directory where the kaos-visual shot tests (`cargo test -p kaos-visual --lib shots`) write headless PNG renders of the Pleroma map, the Home page and the header, in both themes. Unset, those tests do nothing. |
| `KAOS_LIVE_MODEL` | Test-only. The model the live end-to-end Abraxas test asks (`cargo test -p kaos-visual --lib live_abraxas -- --ignored`), e.g. an `ollama:` selector; unset, that test does nothing. Everything it touches is in scratch stores. |
| `KAOS_LIVE_AUTO` | Test-only. `1` runs the live Abraxas test with Auto-accept ticked (it waits until the Pleroma holds what was asked for); otherwise unticked (it checks the plan waits in the tray). |
| `KAOS_MEMDEX_STORES` | Set by a host for an agent it spawns, not by hand. A path list (like `PATH`) of memdex stores via which the agent's `recall` also resolves keys (`m:3f9a1c2b`), so a God agent can fetch the universe memory its prompt indexes. See [MEMDEX.md](MEMDEX.md). |
| `KAOS_MEMORY_FIRST` | Memory first for agent observations (default on): a read-only command or file read whose inputs are unchanged since an identical run is answered from the workspace's memdex instead of running again. `0` runs everything. See [MEMDEX.md](MEMDEX.md). |
| `KAOS_ABRAXAS_BACKGROUND` | Set by the window for an Abraxas worker, not by hand. `1` when "Keep working when closed" is ticked at launch (or the turn is scheduled). For visual turns, the persistent checkbox flag is checked live: the worker may outlive its window when enabled, including when enabled after launch. |
| `KAOS_ABRAXAS_AUTO_ACCEPT` | Set by the window for an Abraxas worker, not by hand. `1` when Auto-accept is ticked: Abraxas is told its rites apply as soon as they plan, so it does not ask for an approval nobody gives. |
| `KAOS_DOMINION` | Environment-only. `0`, `off`, `false` or `no` stops beings on this machine casting mysteries: a Pleroma is only changed by the person, who asks Abraxas directly. |
| `KAOS_HOST_TURN_BUDGET_S` | Environment-only. Host-wide wall-clock ceiling, in seconds, for any dispatched turn: the god pin wins, then KAOS_AGENT_TURN_BUDGET_S, then this, then 240. |
| `KAOS_PLANE_IDLE_S` | Environment-only. Idle seconds after which a host may dissolve an imaginary plane; defaults to six hours. Raise it to keep a long-running plane alive between looks. |
| `KAOS_TELEGRAM_API_URL` | Environment-only. Points the Telegram bot at a local Bot API server or test stub (https://, http://127.0.0.1 or http://localhost only); unset, api.telegram.org is used. |
| `KAOS_TELEGRAM_E2E_BIN` | Test-only. Path of the `kaos` binary the ignored Telegram end-to-end tests run (required by them); unset, those tests do nothing. |
| `KAOS_TELEGRAM_E2E_MODEL` | Test-only. Model the ignored Telegram end-to-end tests answer with; unset they use a cheap simulator, so no model is spent by default. |
| `KAOS_TELEGRAM_E2E_REQUEST` | Test-only. First message the ignored Telegram end-to-end tests send; defaults to "Hello from Telegram. What is in this multiverse?". |
| `KAOS_TELEGRAM_SHOTS` | Test-only. Directory where the Telegram window tests write their headless PNG screenshots; unset, those tests do nothing. |
| `KAOS_TELEGRAM_UPGRADED` | Set by the Telegram service during a self-upgrade, not by hand: the fresh binary reads and removes it, then publishes "Now running the new build" in the chat. |
| `KAOS_BRIDGE_SCREENS` | Pins the bridge's monitors for a test or screenshot: overrides real display discovery with a monitor list, `WxH+X+Y` per monitor, comma-separated, in points, first listed primary. Unset, monitors are discovered from X11. |
| `KAOS_HOME` | Where Kaos keeps what it keeps — saved systems, published components and studio sessions. Defaults to `~/.kaos`. Environment-only rather than a persistent setting, because a setting that lives inside the directory it relocates cannot be read before the directory is found. |
| `XDG_CONFIG_HOME` | Standard config-root override; determines the persistent config and credentials paths. |
| `HOME` | Standard home directory fallback used when `XDG_CONFIG_HOME` is absent. |

### Private child-run transport

These are set by Kaos itself when the terminal or visual frontend launches a
child. They are not user configuration knobs:

| Variable | Use |
| --- | --- |
| `KAOS_FOLD` | Requests foldable child progress rendering. |
| `KAOS_SESSION` | Carries the durable conversation identifier. |
| `KAOS_ABRAXAS_SCHEDULE_ID` | Current scheduled-child identifier; cancelling its future repetitions does not interrupt this occurrence. |
| `KAOS_ABRAXAS_CONTEXT` | Private JSON registry/universe/model/workspace/executable metadata; nested Abraxas schedules inherit this context. |
| `KAOS_RESUME` | Selects resume versus create for that conversation. |
| `KAOS_RAW_CHAT_TASK_STDIN` | Marks a raw task supplied through standard input. |
| `KAOS_CHAT_OUTPUT` | Requests an assistant-only child response. |
| `KAOS_CHAT_TRACE` | Requests visible model/tool work alongside the assistant response; terminal and visual front ends render it as collapsible sections. |
| `KAOS_PAUSE_ON_TRANSIENT` | Enables continuation-safe pauses after retryable model failures. |
| `KAOS_RUN_PROCESS_GROUP` | Extends hosted pause/cancel signals to command descendants. |
| `KAOS_REBIS_CHECKPOINT` | Selects the prompt journal used to resume a hosted Rebis run. |
| `KAOS_REBIS_DIRECTIVE` | Selects the supervisor directive file for a live Rebis child. |
| `KAOS_REBIS_INLET` | Selects the input file for user messages delivered to a live Rebis child. |
| `KAOS_REBIS_NEST` | Selects the file by which a live Rebis child asks for runs to be opened beneath its own. |
| `KAOS_RUN_SANDBOX` | Selects the directory holding one run — its program, its manifest, its journal and its channels. The child files this against its own registry record, which is what lets a Kaos opened later, in another directory, pick the run up as work rather than as a pid. |
| `KAOS_AGENT_INBOX` | Selects the file by which a message typed while a turn is already running reaches that turn. The agent takes it at its next tool boundary — after an action completes, before it chooses the next one — so a correction arrives in time to change what happens next without interrupting the turn or losing its context. |
| `KAOS_INFERENCE_SCOPE` | Selects the multiverse registry whose local one-model-call-at-a-time check applies to this child. Kaos sets it; the local value is ORed with the global `KAOS_SEQUENTIAL` switch for every Ollama call. |
| `KAOS_GOD_AGENT` | Marks a run as one turn of a being inside a God workspace. The terminal answers through the God agent loop rather than the ordinary chat path. |
| `KAOS_GOD_REQUEST_DIR` | Selects the directory a God's manager writes its requests into. Its presence is also what separates a manager from a worker: a manager answers and asks for commands to be run on its behalf, and is given answering authority rather than command authority. |
| `KAOS_GOD_TRACE_PATH` | Selects the file the complete trace of one God turn is written to — every model and tool line — so the workspace can show the turn's work after the turn ends. |
| `KAOS_HINTS` | Carries the hint shots a God's worker was granted by its universe, as `<shots>/<every>`: the run starts with that many, spends one per `hint` call, and gets one back every `<every>` steps. Set by the workspace from `kaos pleroma hints` or a `(grant-sophia ...)` ritual; empty means none. |
| `KAOS_HINT_MODEL` | Selects the model that answers a God worker's hint shots. Empty means the worker's own model. |
| `KAOS_LOCAL_API_KEY` | Optional environment-only bearer key for the local OpenAI-compatible endpoint configured by `KAOS_LOCAL_MODEL` + `KAOS_LOCAL_URL`; never written to the config file. |
| `KAOS_CONFIG_DOC` | Test-only override path for the `kaos-visual` documentation-enumeration guard. |

Do not add these transport variables to the persistent config: they describe
one child process and become stale when copied into later runs.

## Rebis examples

The configuration reference is especially useful when testing a program with
the same limits that the terminal and visual hosts use:

```bash
# Parse and expand without model calls.
KAOS_REBIS_MAX_CALLS=0 kaos rebis run --dry path/to/program.rebis

# Permit imports while keeping the run deterministic.
KAOS_REBIS_MAX_MODULES=64 KAOS_REBIS_MAX_EXPANSIONS=512 \
  kaos rebis run --dry path/to/program.rebis

# Point a source-only collection module at another checkout.
REBIS_COLLECTION_PATH=../rebis-collection/modules \
  kaos rebis run --dry path/to/importing-program.rebis
```

Use `rebis tree` or Kaos `/tree` to inspect the expanded structure. A dry run
can validate imports, macro expansion, arrows, ordinary prompts, and limits;
`%` gates still need a scripted `0` or `1` oracle to exercise the selected
branch.

Abraxas’s **Keep working when closed** checkbox is live during an active turn.
When enabled, the worker uses a detached process and persistent input/output files,
so closing the window leaves it running. Reopening the app restores its activity
and result, including a result completed while the window was closed. Stop still
interrupts the worker. Proposed rites are handled by the visual approval controls
when the result is collected; closing the window does not grant new approval.
