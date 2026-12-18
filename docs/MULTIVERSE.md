# Multiverse

Kaos organizes long-running agents and shared rules as a hierarchy: a
**Multiverse** (also called a **Pleroma**) contains **Aeons** (universes); an
Aeon contains **Archons** (Gods); an Archon contains **Angels** (beings,
agents). **Abraxas** (the Regulator) coordinates work across that hierarchy.

## Vocabulary

The user-facing names are Multiverse, Pleroma, Aeon, God and Archon, Being and
Angel, Abraxas and Demiurge.

| Name | Meaning |
| --- | --- |
| Multiverse / Pleroma | One independent registry of Aeons and Archons. |
| Aeon / Universe | A place with its own Fate, memory, and Archons. |
| God / Archon | A workspace and its Angels. |
| Being / Angel | A worker that carries out assigned work. |
| Power | A manager Angel in an Archon: it coordinates other Angels in its Archon. |
| Abraxas | The Kaos agent that inspects the hierarchy, works on requests, and proposes changes. |
| Fate | Standing guidance that applies to work in an Aeon. |
| Law | A specific constraint or instruction. |
| Gnosis | Recorded facts and summaries associated with an Aeon. |
| Emanation | The rules by which an Aeon brings forth Archons. |
| Sophia | Hints made available to Angels when they need help. |
| Syzygy | A connection between Aeons that shares selected information. |
| Kenoma | An isolated Aeon for work that should not affect the original. |
| Mystery / Ritual | A saved Rebis program that plans changes to the Multiverse. |
| Rite / Seal | One typed change planned by a Mystery. |
| Demiurge | The background host that processes queued work and schedules. |

The hierarchy describes ownership and scope. Abraxas coordinates across
Multiverses; it is not an Angel inside an Archon. A Power is a manager Angel in
an Archon, not another hierarchy level.

## Commands

The current shell entry points are `kaos pleroma`, `kaos multiverse`, and
`kaos universe` for the Pleroma CLI, and `kaos abraxas` for Abraxas. In the
terminal app, the corresponding commands are `/pleroma` and `/abraxas`.

Use `help` for the current command list and `guide` for the Rebis framework:

```sh
kaos pleroma help
kaos pleroma guide
kaos abraxas --help
```

## Start with a project

From a project directory, initialize its Pleroma, then check and run its
declared Mysteries:

```sh
kaos pleroma init
kaos pleroma check
kaos pleroma test
kaos pleroma up
```

`init` creates `.pleroma/`. It contains the manifest, Rebis modules, saved
Mysteries, tests, and ignored runtime state:

```text
.pleroma/
  manifest.rebis
  modules/
  rituals/
  tests/
  state/       # local runtime state; ignored by git
```

`check` validates modules, Mysteries, and tests. `test` runs the planner tests.
`up` plans the declared world and applies it. Use `plan` to preview a saved
Mystery and `cast` to apply it:

```sh
kaos pleroma mystery new release-check
kaos pleroma plan release-check
kaos pleroma cast release-check --yes
```

The manifest is Rebis too. It can declare project metadata, dependencies, and
a default model:

```rebis
((# pleroma/manifest)
 (project "bookshop" "Run the bookshop services.")
 (depends "platform" "../platform")
 (default-model "ollama:qwen3"))
```

Modules in a dependency's `modules/` directory are importable by module path.
`kaos pleroma deps` fetches pinned Git dependencies; a Git dependency must
include a revision.

For an existing Multiverse, inspect the map, list its Archons, and check
background work:

```sh
kaos pleroma status
kaos pleroma archons
kaos pleroma health
kaos pleroma demiurge raise
```

`raise` starts or wakes the Demiurge host. Once awake, `revive --all` resumes
paused, held, or failed Angels and `rest` pauses the host. `kaos abraxas` can
also inspect and control work across the Pleroma.

The project selected for a command is resolved in this order: `--root DIR`,
`KAOS_PLEROMA`, the nearest parent directory containing `.pleroma/`, then the
machine's own Pleroma. `--root home` selects the machine-wide registry. The
older flags `--mv`, `--in`, and `--god` remain in use for selecting a Pleroma,
Aeon, and Archon.

## Abraxas

Abraxas shares one conversation across the CLI and the app. It can inspect
current work, use Kaos tools, and propose Mysteries. Preview a tool-free plan
with `--plan`; `--yes` accepts proposed Mystery changes:

```sh
kaos abraxas --plan "Review the open Pleroma and report blocked work."
kaos abraxas "Inspect the open Pleroma and summarize its active work."
kaos abraxas --yes "Add a Power to monitor the release checks."
kaos abraxas stop
```

`kaos regulator` is an accepted alias and routes to the same handler.

`--new` starts a fresh conversation. Proposed changes that are not accepted
remain unapplied. Without `--yes`, review the proposed changes in the app or
the command output before accepting them.

## Rebis programs and compatibility

Mysteries are Rebis programs. Existing programs continue to import the
`pleroma/...` modules and use forms such as `enthrone`, `emanate`, `decree`,
`grant-sophia`, and `syzygy`. Do not rename those paths or forms when updating
the terminology in prose:

```rebis
((# pleroma/core)
 (enthrone "Ledger" "Maintain the accounting service.")
 (decree "verified" "Changes require a passing test."))
```

A repository Pleroma still uses `.pleroma/manifest.rebis` and
`KAOS_PLEROMA`; catalogue data and saved runtime state also retain their
existing paths and names. No path conversion is needed to use the shell
entry points. The older commands, flags, Rebis modules, forms, and saved
projects remain supported.

For scheduling and Registry details, see [Detached runs](PROCESSES.md),
[Configuration](CONFIGURATION.md), and [Abraxas on Telegram](TELEGRAM.md).

---

Reconciled 2026-12-16 07:13Z by Plan Lead: the canonical-first text and the
alias table above are confirmed against the surface the tree prints
(`src/universe_cmd.rs:43`, `kaos-universe/src/command.rs:607`).

Corrected 2026-12-16 07:19Z by Plan Lead: the two citations above were first written
at 07:13Z as `command.rs:608`; the arm `"agent" | "being" | "angel" if word(1) == "rm"
|| word(1) == "delete"` sits at `kaos-universe/src/command.rs:607` (working tree and
HEAD), so `:608` was off by one. The `src/universe_cmd.rs:43` alias arm is unchanged
and re-verified.
