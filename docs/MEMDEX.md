# The memdex: memory as an index

Kaos gives the model a compact index of earlier turns and chronicle
facts. Each key points to the full entry in the local store. The model
can request a key through `recall` or search by words.

```text
EARLIER_TURNS=212 (before #240, not included above) — MEMORY INDEX: `recall` with a key (m:…) or a #number fetches that turn in full; with words it searches them all
… 150 older, not listed — `recall` with words finds them
m:3f9a1c2b #88 user 09-23 "the staging deploy must never touch prod…"
m:c01d7e55 #89 assistant 09-23 "Agreed — deploys go through the staging gate first…"

MEMORY INDEX (18 earlier distinct facts; ×n = seen n times; `recall` a key for the whole fact):
m:b71e04d9 ×40 09-24 "Warden found regression — in the payment tests"
m:e88aef14 09-25 "Security founded origin — Review every change to the…"
```

An index line contains a key, a reference, a date and up to 56 characters
of text. The byte budget covers the entries and any omission notice.
Chronicle entries already shown in the digest are excluded.

## Following a conversation range

Once 64 messages fall outside the recent window, Kaos can group them into
a tree with up to eight children per node. A range preserves the original
message numbers. Use `recall(query="span:0-63")` to expand that range,
then `recall(turns=[3])` to read a source message. Explicit ranges have
priority over keyword matches in the same retrieval budget.

The tree is computed locally without model calls. Its excerpts are
selective, so check the source message before relying on a decision.
The complete conversation stays in the session archive.

## Where it is used

| Surface | What is indexed | Where the index appears |
|---|---|---|
| Every chat (terminal, window, CLI backends, God agents) | the conversation's turns | `EARLIER_TURNS` in the context tiers (`kaos_core::tiers`) and in the history window (`kaos_core::recall::remembered`) |
| Abraxas | its conversation's turns, plus the universe chronicle | its `EARLIER_TURNS`, and the `MEMORY INDEX` under the universe memory in its state |
| The multiverse (every God, Abraxas, `kaos pleroma memory`) | the universe's chronicle facts, deduplicated | `MEMORY INDEX` after `Latest:` in the universe memory digest (`kaos_universe::chronicle::digest`) |

`recall` resolves a key wherever it was written. It can appear in the conductor's `query` or `turns` argument, in Abraxas's `recall` block, or in `kaos pleroma recall m:KEY`. Resolution searches these stores, in order:

1. the conversation's own store;
2. any store the host named;
3. every store the process has opened.

A God agent runs as its own process, so the window passes it the universe's store in `KAOS_MEMDEX_STORES`, a path list set by the host.

## Memory first

The memdex lives in Rebis (`rebis_lang::memdex`); `kaos_core::memdex`
re-exports it and adds only `KAOS_MEMDEX_STORES`. Rebis also provides
`memdex::observe`, which puts the same store in front of what agents do to
look at the world.

Every agent turn runs through the conductor, so this applies to every surface
that uses it: chats on the API wires, Abraxas, the Gods and Angels of the
multiverse, deliveries, and the agent nodes of Rebis runs. Before a `bash`
command or `read_file` runs, the conductor seals it:

- **Pure only.** A command is sealed only when it is provably read-only. It
  must be built from an allowlist (`cat`, `grep`, `rg`, `sed -n`, `find`
  without `-exec`/`-delete`, `ls`, `wc`, read-only `git` subcommands,
  `anything --help`, …) joined by pipes, `&&`, `||` or `;`, optionally inside
  `bash -lc '…'` or after `cd DIR &&`. Redirects into anything but
  `/dev/null`, substitutions, `$VAR`, subshells, background jobs and
  environment prefixes are not sealed.
- **Fingerprinted.** The seal hashes the size and nanosecond mtime of
  everything the action can read: named files, whole trees for recursive
  commands (up to 40,000 entries, skipping `.git`, `target` and
  `node_modules`), the program binaries, and `.git` state for `git`. A path
  that does not exist is sealed as absent, so creating it breaks the seal.
- **Answered by key.** If an identical action ran under the same seal — in
  this turn, an earlier turn, another chat, Abraxas or an agent working in
  the same directory — the observation is served from memory as
  `(from memory m:…)` followed by the original output. Nothing runs, and
  Abraxas's command allowance is not spent. Otherwise the action runs and its
  output is remembered, when it completed (`exit 0` or `exit 1`) and fits in
  64 KiB.
- **Escape hatch.** A command ending in `# fresh` always runs, and its output
  refreshes the memory.

The system prompt's `MEMORY FIRST` rule tells every model the same thing: use
the memory index, kept notes and evidence handles before running a command.

Observations live at `<sessions>/memdex/observations/<root-hash>/`. They are
a cache over the filesystem, not a record, so a store past 128 MiB starts
over. `KAOS_MEMORY_FIRST=0` turns the gate off.

## Only the changes

Nothing re-reads a memory in order to index it:

- **The source cursor.** Each source keeps a cursor recording how far it has been indexed. For a conversation that is its turn count; for the chronicle it is the latest moment indexed. `Store::sync` gives the source only its cursor, so the source hashes only what arrived after it. A caught-up source writes nothing.
- **The table.** Each store's table is held in process between calls. When the file grows, only the appended bytes are read. A second window, the background host and a God agent writing the same store each pay for their own appends and read the tails the others wrote.
- **Rendering.** A line is a pure function of its entry, and dates are absolute (`09-23`, never `2d ago`). An index over a store that only grows is therefore itself append-only, which is the shape a provider's prompt cache rewards.

## Content addressed

A key is a 64-bit hash of a memory's kind and text. The hash is FNV-1a followed by MurmurHash3's finalizer, so neighbouring texts get unrelated keys. A key is shown at 8 hex digits and grows only where two keys share their first digits. The same text arriving twice is one entry seen twice, not two entries. That is compression in its own right: a fact the chronicle records forty times becomes one `×40` line, and its text is stored once.

## On disk

A store is a directory:

| File | What it holds |
|---|---|
| `blob` | Every distinct memory's full text, appended. Each text is capped at 64 KiB, which keeps its head. |
| `table` | Append-only lines. `E` lines are entries: key, blob offset, length, time, kind, reference, gist. `S` lines are later sightings of an entry. `C` lines are source cursors. |

Stores live beside the memory they index:

- a conversation's store is at `<sessions>/memdex/<id>/`;
- a universe's store is at `<universe>/memdex/`.

Writers lock `table` while they append, and write the blob before the table. An entry therefore never points past the blob's end. A reader consumes only whole lines, so it ignores a half-written line from another process.

## Forgetting

Deleting a conversation deletes its store (`sessions::Store::delete`, which Abraxas's *forget* and the studio use). Forgetting a chronicle deletes the universe's store (`Chronicle::forget`). A process that already holds a forgotten store's table drops it the next time it reads. A forgotten memory therefore cannot stay one key away.

## Limits

- The chronicle is indexed from the digest's window (`DIGEST_WINDOW` facts). A universe with a longer past than that indexes it as it arrives, not retroactively.
- The key is a hash, not a secret. It names a memory, and it grants nothing that `recall` did not already grant.
- An index shows the newest entries that fit its budget and counts the rest in one line. The rest can still be found with `recall` by words.
