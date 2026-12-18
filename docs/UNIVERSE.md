# The Universe

A **Universe** is a sandbox that holds Gods. A **God** is a workspace of beings
— itself, its managers, its workers — and every one of them is a Rebis program
you can read. A **ritual** is a Rebis program that changes any of it. A **law**
is a standing instruction every being in the universe reads. A **vigil** makes a
being permanent. The **chronicle** remembers what happened, and folding it is
how the shape of the system becomes visible. **Abraxas** is the lord of the
multiverse: you say what should be true and it writes the ritual.

Three front ends share one model (`kaos-universe`): the Universe section of the
visual God workspace, `kaos pleroma …` in a shell, and `/pleroma …` in the
terminal app. A ritual planned in a shell is byte-for-byte the ritual a window
would plan.

## The layers

| layer | what it is | where |
| --- | --- | --- |
| registry | universes, which is active, and the bonds between them | `kaos-universe/src/universes.rs` |
| cosmos | every God and being, read from the store; never locks | `cosmos.rs` |
| rite | the typed effects a ritual can have | `rite.rs` |
| ritual | Rebis → a plan of rites; fires no model | `ritual.rs` |
| library | the framework itself, bundled `.rebis` | `library/` |
| law | standing instructions, in force until repealed | `law.rs` |
| vigil | interval + charge; what makes a being permanent | `vigil.rs` |
| incarnation | any being, printed back as castable Rebis | `incarnation.rs` |
| chronicle | the text database, and the structure folded from it | `chronicle.rs` |
| delivery | applying a plan; queueing what needs a runtime | `delivery.rs` |
| host | the Universe running with no window open | `host.rs` |
| abraxas | full tool agent across the Pleroma; optional ritual preview | `abraxas.rs`, `abraxas/agent.rs` |

Files live beside the Gods: `<state>/god/.universe/<id>/` holds (`<state>` is
the session store at home, or a project's `.pleroma/state/`)
`fates.rebis` (its laws, as Rebis; a `laws.json` from before is read until
the next decree), `rituals/`, `chronicle/`, `genesis.rebis` and `inbox/`. The
registry is one small JSON file; beside it, `time.rebis` keeps the clocks. `origin` always exists and cannot be deleted.

## The Multiverse

Open **Multiverse** on the navigation rail in `kaos visual`. To direct a
team, give Abraxas the goal, parallel assignments, limits and expected result.

```text
Direct the Multiverse to check whether this project is ready for release.
Reuse available agents. Assign three reviews in parallel.
One agent runs the tests, one checks the installation guide,
and one reviews the changes for regressions.
Keep the project files unchanged. Do not publish anything.
Bring me one report with evidence, blockers and a release recommendation.
```

If Kaos asks for approval, review the proposed roles and permissions before choosing Apply. Follow the work on the map or ask Abraxas which checks are still open.
For a reusable team definition, see [Rituals](#rituals).

Ask Abraxas
“Which agents failed? Open the first failure.” In **Waiting for you**,
select a failed or held agent to inspect its output. Opening the output
leaves the agent's queue and execution state unchanged.

```text
┌──────────────────────────────────────────────────────────────────────┐
│ Multiverse   ✦ Multiverses › ◍ Primordial › ○ Aeon › ☀ Ledger        │
│ Panels  [map] [detail] [laws] [memory] [rituals] [genesis]           │
├───────────────┬──────────────┬───────────────────┬───────────────────┤
│ ABRAXAS       │ CHAIN        │ MAP               │ DETAIL            │
│ you: a sand…  │ ☀ Ledger  4  │    ✦   ○          │ Ledger  a1b2      │
│ abraxas: …    │ ☀ Warden  2  │       ·   ✦       │ 4 agents · 2 work │
│ [rites ✓ ✗]   │              │                   │ [open] [summon]   │
│ ask…          │              │                   │ As Rebis ▸        │
└───────────────┴──────────────┴───────────────────┴───────────────────┘
```

- **Abraxas** is the main interface of the whole system and is always there. It
  has a **Conversation** panel for your chat and a separate **Universe messages**
  panel for incoming reports, execution receipts and scheduled results. Wide
  views show them side by side; narrow views put Universe messages above
  Conversation, with the shared input below both, or use tabs when short.
  Each transcript scrolls independently and both share the one message box
  below. In **God reports**, choose **Reply in main input** to direct your next
  message to a report; **Cancel reply** returns to ordinary chat without losing
  your draft. The split is saved with the messages and also appears on Home.
  Use **⇱** on **Conversation** (or right-click its header and choose
  **Give it a window of its own**) to move the conversation and its message
  input together. This works on Home, in Multiverse, and in God chat; closing
  that window returns the whole conversation, with its draft and caret intact.
  The transcript/input divider remains resizable. Universe messages can also
  move independently. Background updates and notification layout changes preserve the draft's keyboard focus,
  caret and selection; selecting another field still transfers focus normally.
  Ask it to investigate or carry out work; it uses
  tools across multiverses and proposes rites for acceptance with Apply.
  Auto-accept rites applies eligible non-destructive plans automatically,
  including a proposal already waiting when the setting is on. Stopped work,
  destructive plans and revisions explicitly requested for review remain held.
  Resuming a multiverse waits for earlier accepted rites to dispatch and keeps
  their results visible. The model is the one Kaos is configured with, changeable in the
  panel's header, and the conversation is kept in `abraxas.jsonl`.
  Background answers and proposed rites remain on disk until a window collects
  them. Collection is exclusive across windows and the worker supervisor, so
  reopening cannot submit the same proposal twice or mistake a collected answer
  for a crashed worker. Turns and accepted casts keep the selected catalogue
  even when their working directory contains another project's Pleroma.
  An open God's workspace lock does not block a proposal: accepted rites go to
  that workspace's inbox for its owner to apply. Closed workspaces accept the
  supported rites through the background host. Execution receipts distinguish
  queued work from applied work.
- **Chain** is always there too: what is under the rung you are on —
  multiverses, then universes, then Gods, then agents, then that agent's turns.
  One row shape everywhere: an icon for the kind of thing, its name, what it
  holds, and chips for *open*, *active*, *working*, *permanent*. Names, details
  and status badges wrap on separate lines in narrow panels. Click the row to
  navigate; right-click gives the other actions (open a God's workspace,
  make a universe active, dissolve one).
- **Map** opens as a hierarchy: multiverses contain universes, universes
  contain Gods, and Gods contain their managers and worker agents. Parent
  cards connect to their own children; sibling branches occupy separate bands.
  Laws appear under the universe they govern. **Expand Map** fills the
  multiverse area; **Return to panels** restores the surrounding workspace.

  Teams start collapsed so the overview stays readable. Cards show how many
  universes, Gods or agents they contain. Use **+ / −** to expand or collapse
  a branch. Select a card for its actions; double-click to open its isolated
  output. Breadcrumbs above the diagram let you return to any ancestor.
  Opening Map from a selected item reveals that item and its ancestry.
  **Inside** scopes the diagram to a branch, **Up** goes to its parent, and
  **Overview** returns to the whole hierarchy with teams collapsed. Search
  finds hidden descendants too. A status filter opens the paths to matching
  agents, without changing the folds saved for the unfiltered view.

  Wide panels show a branching diagram. Narrow panels automatically use an
  indented outline with the same parent-child connections and readable names.
  Drag the diagram to pan and scroll to zoom; in the outline, scroll moves
  through the hierarchy. **Fit** shows the current branch. **Configure**
  controls summaries, the grid, the navigator and an optional outline at any
  size. Up to eight named views save folds, scope and navigation settings.
  Old flat rack layouts migrate to the hierarchy. Large graphs only paint
  visible cards, and running agents do not reorder sibling branches.

  **Output** and **Controls** open inside the Map. The inspector also exposes
  activity, laws, memory, rituals, genesis and the Rebis matrix. It docks
  beside a wide diagram and below a narrow one. Close stays above scrolling
  content, and Escape closes it. **Add child** stages a universe, God, worker,
  manager or law beneath the selected parent. Actions use the existing rites
  and Apply/approval controls.

  **Wiring** reveals additional connections and patch jacks. Right-hand jacks
  send; left-hand jacks receive. Universe cables carry selected laws, memory
  and proclamations; agent cables connect peers within one God. God → universe
  moves the God there. These additional cables stay hidden while navigating
  the hierarchy. **Rooms** retains the nested spatial overview. Chain searches
  reset when entering a different list, and God rows keep a stable alphabetical
  order as work progresses.
- **Detail** appears once you have opened a universe, a God or an agent: what
  it is, its actions as a row of labelled icons, and its Rebis.
- **Output** opens when you select a God or agent in the Workspace. Each being
  has **Conversation**, **Activity**, and **Queued** views with one message box.
  Conversation opens on saved assignments and replies, with expandable work
  traces. Live output and pending messages have independent scrolling views,
  so a large queue cannot bury the God's answers. A God's view shows that God (agent 0);
  workers, managers and program agents each show only their own work. Drafts
  and scroll positions stay separate when switching between them. The view
  refreshes every half second and shows elapsed turn time, the time of the last
  output, and whether its host is responding. Conversations load off the window
  thread, so selecting a large or slow transcript keeps navigation responsive.
  A paused or held ancestor is named with a link to its controls. A stale saved “running” status
  is labelled as historical. **Raw output** exposes the current stream, and
  sending while busy queues a message for that being's next turn.

Chat messages, God and agent replies, Abraxas reports, Inbox threads and activity
records display dates and times in the local machine's timezone. Saved instants
remain unchanged; timezone and daylight-saving rules apply when displaying them.
Older messages without a recorded timestamp say **Time not recorded**.
- **Laws**, **Memory**, **Rituals** and **Genesis** are a universe's own
  instruments. They are off until you ask for them, and their switches explain
  why they are unavailable ("Laws belong to a universe — open one") rather than
  doing nothing.

The header states the chain in words — `Multiverses › Primordial › Aeon ›
Ledger` — and each step is a button back to that rung. Under it, the panel
switches: the two permanent panels are not among them, because they are the
place. Each rung remembers its own arrangement, so going down and coming back
returns you to the shape you left.

### Total control

Everything in the chain can be changed and everything can be removed — from the
Multiverse's panels, from a ritual, or from a shell — and every removal asks
first.

| what | window | ritual | shell |
| --- | --- | --- | --- |
| a multiverse | right-click it → Dissolve | — | `kaos pleroma multiverse rm NAME --force` |
| a multiverse *and* its Gods | the same, ticking *and unmake its Gods* | — | `… --force --gods` |
| a universe | its Detail → Dissolve, or right-click | `(dissolve where)` | `kaos pleroma rm NAME --force` |
| a universe *and* its Gods | the same, ticking *and unmake its Gods* | `(raze where)` | `kaos pleroma rm NAME --force --gods` |
| a universe's memory | its Detail → Forget | `(forget where)` | `kaos pleroma forget --force` |
| a law | Laws → Repeal | `(repeal name)` | `kaos pleroma repeal NAME` |
| a ritual | Rituals → Delete | — | `kaos pleroma ritual rm NAME` |
| a God | its Detail → Unmake, or right-click | `(unmake god)` | `kaos pleroma god rm GOD --force` |
| an agent | its Detail → Erase, or right-click | `(erase being)` | `kaos pleroma agent rm GOD BEING --force` |

The primordial multiverse can be dissolved too. Its directory is the
catalogue's own, so it is emptied rather than removed: every universe in it
goes and a bare `origin` is left, because something must be open.

Dissolving a universe or a multiverse **keeps its Gods by default**: their
workspaces and their work stay, returned to `origin` in the first case and
belonging to nothing in the second. Say `--gods` — or tick *and unmake its Gods
with their workspaces* in the window's dialog, or write `(raze where)` in a
ritual — and every God in it is deleted too, agents, programs, conversation and
history with it. That is the one removal here that cannot be undone by placing
something back, so it is never the default and the names of the Gods it took are
printed either way. A God a window is holding open is refused **before**
anything is removed, so a dissolve never leaves a world half-gone: either the
whole of it goes, or none of it does. Banishing an agent stops it and can be
resumed; erasing it cannot.

### Generated names

New names describe the work: **API Testing**, **Release Coordinator**, or
**Deployment Monitor**. Abraxas and managers are instructed to name creations
by purpose. If a ritual omits a name, Kaos derives a short name from the task
or objective and adds a small identifier, without another model call. When no
purpose is available it uses a plain role, such as **Work area** or **Task worker**.
Explicit names and saved names remain intact; generated names can be used by
later rites in the same plan.

### Choosing models

Any God and any agent can think with any model, from its next turn:

- **In the Multiverse:** the Detail of a God or an agent has a Model field with
  the same completions as everywhere else in Kaos, and **Apply**.
- **By Abraxas, or any ritual:** `(attune being model)`, with `"."` for the
  officiating God itself and `"god/being"` for another God's agent.
- **By a God, for its own agents:** the control request
  `{"op":"agent.model","agent":1,"model":"…"}`. Agent 0 may set any model in its
  workspace; a subordinate manager only those of its own descendants.
- **From a shell:** `kaos pleroma model GOD MODEL` for the God,
  `kaos pleroma model GOD BEING MODEL` for one of its agents.

Each change is a rite, so it lands in that God's Activity and in the chronicle
even when the God is closed.

### More than one multiverse

A multiverse holds universes the way a universe holds Gods. Two multiverses
share **nothing** — separate registries, universes, laws, memory and rituals —
and only Abraxas speaks to both. The first one is `primordial`: it is the root
directory itself, so a Kaos that predates multiverses has exactly one and
nothing to migrate. Each later one gets its own directory and its own `origin`.

A God belongs to exactly one universe, in exactly one multiverse, and reads that
multiverse's laws and memory. Placing it somewhere removes it from everywhere
else. Dissolving a multiverse deletes its universes but keeps its Gods: their
workspaces and work remain, belonging to nothing until something places them —
`kaos pleroma god rm GOD --force` takes a God's workspace itself, and refuses
while a window holds it open. `--gods` on the dissolve takes every one of them
with it, refusing the whole dissolve if any single God is open.

Because the primordial multiverse *is* the catalogue's directory, a universe's
folder and another multiverse's folder are siblings. Neither is allowed to take
the other's name: a universe named after a multiverse is given a suffixed id,
and a multiverse named after a universe likewise.

```console
$ kaos pleroma multiverses              every multiverse; the open one acts by default
$ kaos pleroma multiverse new "Far Shore"
$ kaos pleroma multiverse primordial    open another one
$ kaos pleroma --mv far-shore laws      act inside one without opening it
```

### The canvas

| on the canvas | it is |
| --- | --- |
| a galaxy, in its universe's colour | a universe |
| a star orbiting it; it pulses while its beings work | a God |
| a planet; it glows while busy and rings while a turn runs | a being |
| a moon and a turning halo | a permanent being |
| a sigil turning around the galaxy | a law |
| a filament between galaxies, with motes | a bond; one mote per flow |
| a comet | a recent fact, from its subject to its object |

Positions are four-dimensional (`kaos_universe::simulation`): activity lifts a
being out of its God's plane through `w`, and bonded universes pull together in
`w` as well as in space. Drag to rotate; Alt-drag, Q/E or the `xw`/`yw` dials
turn through the fourth dimension; Shift- or right-drag pans; scroll zooms;
double-click flies to a body. Space pauses time, 0.5×–10× sets its speed, Fit
(F) resets the camera, Names (L) toggles labels. Colours follow the Kaos theme —
a night sky on a dark theme, a pale chart on a light one — and only the
universes' hues are its own. The art is SVG under `kaos-visual/assets/cosmos/`;
the camera lives in `cosmos.json` beside the catalogue.

The tools (keys 1–7) act on what you click, and each becomes a rite:

| tool | click | rite |
| --- | --- | --- |
| Select | anything | walk the ladder to it |
| Found God | a galaxy | a God in that universe, created and opened |
| Summon | a star or planet | a being under it |
| Bond | a galaxy, then another | the first receives law, memory and proclamations |
| Decree | a galaxy | a law for every being in it |
| Consecrate | a planet | it becomes permanent |
| Banish | a planet | it stops with its branch, after confirmation |

### How a rite reaches an agent

The Multiverse never edits a God's workspace behind its back. A rite for a God
open in this window runs in that God's workspace immediately; a rite for a
closed God is left in its `universe/inbox/` and that God is opened in the
background so it runs; founding a God creates it, gives it its objective and
opens it. Universe and multiverse rites — laws, bonds, memory, dissolution —
are files, and apply at once. Everything appears in the God's Activity and in
the chronicle.

## Rituals

```rebis ritual
(
  (constitution)
  (in-archon (pantheon "Ledger" "Make the billing tests trustworthy.")
    (guardian "Warden" "900" "tested"
      "Every change to billing ships with a test that failed before it.")))
```

For a [plugin](PLUGINS.md) rollout, give one reviewer responsibility for
the input and output fixtures in the catalog.

```rebis ritual
((aeon "Automation")
 (enthrone-in "Automation" "Fixture Review"
   "Compare the plugin output with the supplied fixtures and report differences."))
```

Keep connector review separate. This example assigns a reviewer to check
the proposed payload against the client contract. A person still approves
and sends the request in Plugins.

```rebis ritual
((aeon "Operations")
 (enthrone-in "Operations" "Connector Review"
   "Check the proposed payload against the client contract and report missing fields."))
```

The framework is the Pleroma — Aeons, Archons and their Angels, Fate, gnosis
and Sophia — typed and always in scope; [PLEROMA.md](PLEROMA.md) is its reference
and covers keeping a Pleroma in a repository.

- **A ritual fires no model.** Every prompt in it must be a rite; anything else
  is refused. Planning is free, total and deterministic.
- **Planning is transactional.** A ritual that fails anywhere applies nothing.
- **Rites converge on names.** Summoning a name that exists with the same task,
  or decreeing a law with the same text, changes nothing; a different task or
  text is the change. Cast a ritual
  twice and you still have one Universe — a ritual is a declaration, not a
  script. This is what makes an incarnation castable and a genesis safe to run
  on a timer.
- **Rites are typed, checked and shown before they happen.** The whole ritual is
  type-checked first — a Law where a Being belongs is refused — and
  `kaos pleroma plan` and the consent panel in the window show the same list.

The framework, in `(# pleroma/…)` (see [PLEROMA.md](PLEROMA.md) for the whole cosmology):

| module | for |
| --- | --- |
| `core` | the primitive rites: enthrone, emanate, invest, command, yoke, set-watch, cast-down, raise, in-archon, decree, ordain, grant-sophia, reveal, inscribe |
| `fate` | Fate in a voice that binds: `forbid`, `require`, `prefer`, `verify`, `budget`, `speak`, `constitution` |
| `gnosis` | `remember`, `note` — writing what an Aeon knows |
| `aeons` | Aeons and their syzygies: `aeon`, `syzygy`, `entwine`, `place`, `dissolve`, `raze`, `kenoma` |
| `hierarchies` | whole courts: `crew`, `pantheon`, `council`, `descent`, `choir`, `watcher`, `guardian`, `covenant`, `age` |
| `providence` | choosing between courses and fencing one: `choose-fewest`, `first-that-plans`, `bounded`, `reversibly` |
| `emanation` | the rules by which an Aeon brings forth its own Archons |
| `software` | a software organisation: `software-org`, `product-team`, `ci-watch`, `incident-response`, … |
| `test` | trials, run by `kaos pleroma test` |

## Emergence: a universe that grows its own Gods

A universe may hold a `genesis` — a ritual whose gates are counts over its own
state, evaluated on a slow tick by every host that has it open:

```rebis
((# pleroma/emanation)
 (when-archonless "Steward" "Take stock of this universe and report what it is for.")
 (when-crowded "12" "Coordinator" "Find the duplicated work and collapse it.")
 (when-recurs "failed" "build" "3" "Build Warden" "The build keeps failing. Fix it."))
```

Senses: `godless`, `crowded`, `lawless`, `quiet`, `recurs:<verb>:<object>`. They
fire no model and read only what is really there. `kaos pleroma genesis seed`
installs the recommended rules; `kaos pleroma tick` runs them once, now; and
`kaos pleroma run` keeps evaluating them with no window open.

Two bounds keep a tick from becoming a flood. `(found ...)` converges on a name
like every other rite, so a gate that is still open when its own answer is busy
founds nothing a second time; and a host founds at most one God per tick, and
none at all while the universe's inbox still holds work. A rule whose gate
stays satisfied costs nothing per tick, which is what `(# pleroma/emanation)`
promises in its own header.

## Abraxas

```console
$ kaos abraxas "a permanent watcher on the build, and a law that nothing ships untested"
```

Abraxas runs the full Kaos Conductor with file, shell, web and memory tools.
Its compact index names multiverse discovery paths and the process-record
directory. Workspace state and ritual documentation are read on demand, so
ordinary chat does not scan all agents or send the full framework. Substantive
answers receive one bounded review before delivery, using the request and actual
tool evidence to reconsider assumptions and correct unsupported conclusions.
Abraxas can gather missing evidence, then finish without another review cycle.
This normally adds one model call; simple greetings and acknowledgements skip it,
and a spent budget takes precedence. This is the same model reconsidering its
answer, not independent verification. Only the final answer is saved to the
conversation. It can inspect current logs, turns, process liveness and receipts
instead of guessing from the chronicle. Management changes return as validated rites for review and Apply.
The Auto-accept rites checkbox can apply non-destructive plans automatically;
destructive plans still wait for acceptance. A queued request is not evidence
that an agent resumed. A charge receipt identifies a paused or held branch;
resume its blocking manager before expecting queued work to dispatch. A Resume
rite uses instructions already queued, replaying the previous prompt only when
there is no queued work. An idle manager with no prior task can also be resumed:
this releases its hold without inventing a task, so its children can dispatch.
For an explicit resume request, Abraxas checks that its proposed rites include
raises for the blocked beings and their managers, in manager-first order;
charge-only plans return for correction before acceptance. The planning context
includes current pauses, holds, queues and workspace dispatch state. Unrelated
pauses and holds remain in force until resumed.
Held automatic approvals are checked off the window thread.

The visual chat shows tool progress. Stop prevents subsequent actions after
the current model call or command completes. All surfaces share the durable
conversation, including recall and kept notes. Follow-up messages can steer an
active turn. Timers are saved as follow-up jobs rather than discarded when the
answer finishes; the editor polls them even on other tabs, and overdue jobs run
when it reopens. Accepted agent work starts a universe host if needed. Closed
Gods process accepted resume rites and run charged work with Conductor tools,
under the workspace writer lock, saving status, conversation and tool traces.

With **Keep working when closed** enabled, closing the main window hides the
windows and leaves their existing runtime alive. Agents, control-request
handlers, queues, workspace locks and Abraxas continue; reopening `kaos visual`
returns to that same runtime. Closing a detached Conversation returns it to its
owner without ending a turn. Without this setting, closing the main window
still stops attached work. A visual request racing another active Abraxas turn
waits for its lock instead of failing or interrupting the current worker.

### Inspecting agents

In a visual chat, Abraxas controls the window where the turn started.
Navigation takes effect immediately. If a dialog opens, review it in the
window. Abraxas can inspect the window while it waits for your decision.

Use `kaos app api index` to discover controls and `kaos app api multiverse.agents`
to inspect the arguments. With several windows open, set `KAOS_APP_WINDOW`
to the target process ID.

```sh
kaos app call '{"op":"multiverse.state"}'
kaos app call '{"op":"multiverse.agents","status":"failed","limit":8}'
kaos app multiverse primordial/origin/a1b2/1
```

Use the returned `spot` in the last command. Filter by `god` or by status
(`all`, `working`, `failed`, `held`, `queued`, `waiting`). Pages default to
12 agents and accept up to 32. Pass `next_offset` as `offset` until it is
null. If `ready` is false, retry after the window refreshes.

Home and `multiverse.state` use the open map's membership. An unassigned
God appears under the open multiverse's origin. The summary counts queued
messages, while the `queued` filter returns agents with pending messages.

Hover over the chat token count for a breakdown. The map summary and each
agent row expose the same `usage` fields. `input` includes `fresh` and
`cached` tokens. Add `output` to `input` for `total`. The `cache_hit_rate`
is cached input divided by input, or null without input. `cache_written`
tracks writes separately. `calls` counts reported calls. Provider prices
and cache tariffs determine the charge.

On Home, select a row under **Waiting for you** to open the first held or failed agent.
An open conversation follows complete records as they arrive. If the
session file shrinks or is replaced, the tab reloads its history.

For backups and interrupted saves, see
[Workspace history and recovery](GOD_HIERARCHY.md#workspace-history-and-recovery).

### Operating the window

`kaos app` addresses a running window. Use `kaos pleroma --help` for
registry, scheduling and host commands.

```sh
kaos app state
kaos app ask "Inspect the queued work"
kaos app queue list
kaos app call '{"op":"multiverse.control","action":"keep_working","on":true}'
kaos app call '{"op":"multiverse.control","action":"auto_accept","on":true}'
kaos app call '{"op":"window.hide"}'
kaos app call '{"op":"window.show"}'
kaos pleroma plan ./change.rebis --mv NAME --in AEON --god ARCHON
kaos pleroma cast ./change.rebis --mv NAME --in AEON --god ARCHON --yes
```

The last command explicitly accepts that file's rites from the shell. Live
window controls that request a visual confirmation retain that confirmation;
the CLI's `--yes` and `--force` forms cover intentional acceptance and removal.
`KAOS_APP_WINDOW=PID` selects a particular runtime when several are open.

For the tool-free ritual preview workflow, use `kaos abraxas "..." --plan`.
Proposed rites in either CLI mode are applied only with `--yes`.

In preview mode, if the planner refuses what it wrote, it is shown **every attempt so far** —
each ritual beside the exact refusal it earned — and asked again, six times by
default (`KAOS_ABRAXAS_ATTEMPTS`, capped at twelve). Showing only the newest
refusal is how six attempts become one attempt made six times: from inside the
fourth, the three identical failures before it never happened. A refused ritual
changes nothing at all, so the ceiling protects the bill and nothing else.

One model call gets its own time budget, `KAOS_ABRAXAS_TIMEOUT_S`, defaulting to 900
seconds and falling back to `KAOS_CHAT_TIMEOUT_S` when unset.

**Abraxas works, and delegates when that is better.** Every request is read
in one of three ways:

- **Work** (the default): Abraxas does it itself, as a full agent — reads and
  edits files, runs commands and tests, searches the web, operates the app —
  with an agent's budget: `KAOS_ABRAXAS_STEPS` steps to start (200; the budget
  grows while the work advances), no per-turn command ration, and
  `KAOS_ABRAXAS_WORK_TIMEOUT_S` for the whole turn (7200 seconds). It may still
  hand the work to a being when it judges a being clearly more accurate — long,
  parallel, or another Archon's domain — and says why in one line.
- **Self only**: told to do it itself ("do it yourself", "don't delegate",
  "hacelo vos mismo"), Abraxas carries it out personally and never delegates.
- **Delegate**: asked to delegate ("delegate…", "have the steward…"), or the
  request is about the Pleroma's beings (Archons, Angels, stewards, rites,
  Pleromas), or a being's report arrives — Abraxas decides and charges beings,
  with its small fixed orchestrating budget, as before. The agent uses
the standard Conductor context and token budgets and provider tool dialect.

A worker that exits before saving a result reports the executable, exit code and
its diagnostic output. Exit 97 with “blocked in offline audit” identifies an
audit stub: check `KAOS_BIN` and `PATH` in the launching environment. Such a
failure is not evidence that a model ran or that the requested work completed.

## What only a running God can do

Universe state is files, so a shell changes it directly. Agents are processes:
inviting, charging, binding, consecrating and resuming need a host runtime,
which can be the editor or the headless universe host. A terminal **queues** those rites in that God's `universe/inbox/` — or
in the universe's, for a God that does not exist yet — and says so. The next
host applies them on its next poll. Nothing is lost and nothing is reported as
done that has not happened: `kaos pleroma cast` prints `✔` for applied and `⋯`
for queued.

## Running in the background

A universe used to live only while somebody was looking at it: close every
window and castings sit undelivered, a genesis grows nothing, and the work
resumes whenever a person next opens the window that was implicitly hosting it.

```console
$ kaos pleroma run
$ kaos pleroma run --in sandbox --every 30
$ kaos pleroma run --once            # one pass, here, printed
```

A **background host** is a process whose whole job is to be that host. It draws
nothing. Every pass it walks every universe of every multiverse — or the one
`--in`/`--mv` names — drains each inbox, applies every rite that is the
Universe's own, and lets each genesis think on the same slow tick a window uses.
It registers itself like any other detached run, so it outlives the shell that
started it:

```text
kaos pleroma run [--in U] [--mv M] [--every S]   start one
kaos pleroma run --once                          do a single pass here instead
kaos pleroma hosts                               what is hosting
kaos pleroma stop                                end it
kaos processes log <id>                           every rite it has applied
```

In the window it is a tickbox. **Multiverse → Detail → Host → "Runs in the
background"**, on a universe or on the whole multiverse: ticking it starts the
same detached process, which then appears in the **Actions** tab as a job whose
log is every rite it has applied. A universe already covered by a broader host
shows the box ticked and disabled, naming the host that is keeping it running,
because the row that started a host is the only one that offers to end it.

One host per scope, held by an advisory lock and a check against the running
processes: two hosts over the same universe are refused by name rather than
doubling every genesis, and two over different universes are none of each
other's business.

**Founding works with nothing open.** A God is a workspace on disk before it is
a process, so a background host writes the same workspace a window writes and
leaves the God's first objective in its own inbox. The God exists, belongs to
its universe, and is listed by `kaos pleroma gods` — closed, with its objective
waiting.

**Charged work runs too.** For a closed God, the host applies invitations,
charges, bindings, consecrations and accepted resumes under the workspace lock.
It then runs queued turns with the full Conductor tool loop, writing completion
status, session history and tool traces. A workspace held by an editor remains
that editor's to drive; its rites are queued for the owning runtime. Periodic
vigil scheduling still belongs to the runtime holding the being.

God workspaces keep messages, control receipts and orchestration history in
append-only `history/*.jsonl` files. The version 2 `workspace.json` commits the
exact byte lengths and record counts alongside current agent state, so a small
command does not rewrite the entire archive or stall the Multiverse window.
Existing version 1 workspaces migrate on opening; interrupted appends are
ignored beyond the committed lengths. Keep the history directory with the
workspace when copying or backing it up. Older visual builds cannot open
version 2 workspaces; both Kaos worktrees support the new format.

## Commands

```text
kaos pleroma                      the map: universes, Gods, laws, memory
kaos pleroma ls | gods | laws | memory | rituals | guide
kaos pleroma new NAME [--use] | use NAME | fork FROM NAME | rm NAME --force
kaos pleroma bond A B [FLOWS] | unbond A B | place GOD UNIVERSE
kaos pleroma show TARGET          the Rebis of a being, a God, or a universe
kaos pleroma decree NAME TEXT | repeal NAME
kaos pleroma ritual new|show|rm NAME
kaos pleroma plan RITUAL | cast RITUAL [--yes]
kaos pleroma genesis [seed|set FILE|clear] | tick
kaos pleroma run [--once] [--every S] | hosts | stop
kaos pleroma lineage              who brought forth which Archon, Aeon and Pleroma
kaos pleroma remember S V O TEXT | recall QUERY
kaos abraxas "what you need" [--plan] [--yes]
```

`--in UNIVERSE` and `--god GOD` override where a command acts. RITUAL is a saved
ritual's name, a path, or `-` for stdin. The terminal app has the same set under
`/pleroma`, and `/abraxas` runs as a job.

## A multiverse as a project

A multiverse is migrable and storable in git, in the shape any Rebis project
has on disk (`~/code/loki`):

```text
kaos pleroma export ~/code/loki      write the project; --mv names another
kaos pleroma import ~/code/loki      cast a project into a world here
```

`export` writes two things into the directory:

- **`multiverse.rebis` — the program, the source.** Every universe of the
  multiverse as the Rebis that would rebuild it: the universes, their laws,
  their bonds, their Gods, each God's household — beings, vigils, links —
  and each universe's genesis as a comment. Readable, diffable, castable
  anywhere.
- **`universes/` — the memory.** One folder per universe carrying its
  chronicle, rituals, casts, laws and genesis: the files a casting cannot
  speak.

Both are plain files a repository versions; nothing needs Kaos to read them.
`import` casts the program into the catalogue of this store — universes are
created, laws decreed, Gods founded with their households — and lays the
carried memory back over what the casting built. Founding is files, so a God
arrives whole; only its *turns* are left for the first window that opens it,
and its first objective waits in its own inbox.

Every rite converges on ids and names, so importing the same project twice
builds one world, not two. That convergence is what makes the project a
declaration rather than a backup: cast it after a clone, cast it after a
change, cast it on a machine that has never seen the world — each pass
brings the local store to the shape the program declares.

## From inside a God

Agent 0's control channel carries `universe.state`, `universe.plan`,
`universe.cast`, `universe.decree`, `universe.remember` and `universe.recall`.
With Auto off a cast becomes a proposal the user consents to in the Universe
section; with Auto on God may act. Subordinate managers cannot legislate: a law
is an instruction to every being in the universe, including their own parent.
