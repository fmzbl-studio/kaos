# portable/release-review — the frozen dispatch contract

This file is the contract freeze for the shared dispatch protocol. The Kaos
host serializes exactly the field names written here; this library emits
exactly these names. Where a code comment elsewhere in this directory phrases
a rule more loosely, THIS file is normative.

Frozen by the portable library author (agent 138), single writer of
`vendor/rebis-lang/portable/release-review`. Wire format version:
`rr-fixture/1` (the value the offline fixture validator reports).

## 1. Canonicalization rules (what "digest" covers)

Every digest named in this contract is SHA-256 over UTF-8 bytes, written as
64 lowercase hex characters, with NO prefix in the header's digest fields.

  - program_digest   the raw bytes of the entry program file, unmodified.
  - module_digests   one digest per imported module, over that module's raw
                     source bytes, keyed by module id in the ORDER THE IMPORTS
                     APPEAR in the entry program. Not one library-wide digest:
                     the release gate names the module that changed.
  - input_digest     SHA-256 over the canonicalized input object.

Canonicalization of any JSON object before digesting: keys sorted
lexicographically (byte-wise); compact separators (`,` and `:`, no spaces);
no insignificant whitespace; UTF-8 without BOM; no trailing newline. Records
declared in records.rebis are held syntax in Rebis; their wire form is a JSON
object whose FIRST key is the record wrapper named below, and the same
canonicalization applies when a record is digested.

## 2. Run header — exact field names (snake_case on the wire)

Wrapper key: `rr-header`.

| wire field        | Rebis argument   | content                                    |
|-------------------|------------------|--------------------------------------------|
| `schema_version`  | `schema-version` | the string `rr-fixture/1`                  |
| `run_id`          | `run`            | host-chosen run identity                   |
| `program_digest`  | `program`        | digest of `<>` (entry program bytes)       |
| `module_digests`  | `modules`        | array of `{name, digest}` pairs, import order |
| `input_digest`    | `input`          | digest of the canonicalized input          |
| `runtime_version` | `runtime-version`| host runtime version, opaque text          |
| `budget_profile`  | `budget`         | an `rr-budget-profile` record (see §7)     |
| `parent_run`      | `parent-run`     | parent run_id, or OMITTED for a root run   |

`parent_run` is omitted entirely on a root run — never null, never an empty
string. A field this library cannot supply is `nothing` in Rebis (absence)
and is omitted, not emptied, in the serialized header.

Module ids in `module_digests` are the import ids exactly as written in the
entry program (e.g. `release-review/records`). A host's Rust turn import
alias may map them internally but must not rename them in the header.

`budget_profile` inner shape (wrapper `rr-budget-profile`, frozen as written
in budget.rebis): `cells`, `firings`, `bytes`, `wall-seconds`, `retries`;
time accounting inside a trace uses `queued-seconds`, `working-seconds`,
`held-seconds`. The three time keys are hyphenated BY FREEZE (matches the
recorded fixture set; stability over uniformity).

Host upper bounds: the host may LOWER any budget dimension to its own bound
before dispatch; the library never raises one. A program asking for more than
the host allows is clamped by the host, and the header records the profile AS
GIVEN (post-clamp). Enforcement is a host duty; the portable library only
carries the profile.

Model identifiers (e.g. `codex:luna`) are opaque text passed through task and
budget fields. This contract never rewrites them; cells are bounded Lunas
under the host's configuration.

## 3. Request record

Wrapper key: `rr-request`. Fields, exact spellings:

  - `header`           an `rr-header` record (§2)
  - `pathway`          the edge symbol as declared in pathways.rebis
  - `from`, `to`       the role symbols at the two ends of that edge
  - `task`             the work, as text
  - `evidence`         what the cell is handed to work from, or omitted
  - `attempt`          integer `1` or `2` — there is no third
  - `idempotency_key`  see §6

## 4. Receipt record

Wrapper key: `rr-receipt`. Fields, exact spellings:

  - `header`        an `rr-header` record (§2)
  - `request-key`   the `idempotency_key` of the request this answers
  - `cell`          the role symbol of the producing cell
  - `account`       the cell's account of what it did, in its own words
  - `defect`        the defect claimed, or omitted when none is claimed
  - `evidence`      the log lines / test output / diff hunk, or omitted
  - `complete`      integer `1` or `0` — a `0` asks for the missing log; it is
                    not an error

FREEZE NOTE on `request-key`: this field is hyphenated BY FREEZE, while the
request's own key field is `idempotency_key`. The asymmetry is deliberate:
the recorded fixture set under `rebis.fixture/1` and every trace already
serialized against it pin this spelling; renaming it would invalidate every
recorded receipt and replay. The contract's job is stability, not uniformity.
The same freeze covers `attempt-1` / `attempt-2` in `rr-attempts`.

## 5. Decision record

Wrapper key: `rr-decision`. Fields, exact spellings:

  - `header`     an `rr-header` record (§2)
  - `pathway`    the edge symbol
  - `kind`       symbol, exactly `agreed` or `disagreed`
  - `verdict`    the 0/1 token the agreement gate produced, kept beside `kind`
                 so the word can be checked against the token
  - `basis`      what the decision rests on, quoted from the two accounts
  - `attached`   either omitted, or an `rr-attempts` wrapper with exactly the
                 keys `attempt-1` and `attempt-2`, in order — both attempts
                 ride into the final review when the bounded retry also failed

## 6. Event record and idempotency-key derivation

Wrapper key: `rr-event`. Fields: `header`, `seq` (the cell's own ordinal, so
a gap is visible as a gap), `kind`, `cell`, `detail`.

Event `kind` values, exact spellings: `dispatched`, `received`, `asked`,
`held`, `retried`, `refused`, `closed`.

Idempotency key derivation, FROZEN:

    idempotency_key = "sha256:" + operation_id + ":" + attempt + ":" + input_digest

A literal colon-joined concatenation with NO second hash. `operation_id` is
the host's stable operation identifier for the request; `attempt` is `1` or
`2`; `input_digest` is the lowercase-hex input digest from the header. A retry
that carries the SAME key is the same request being repeated; a new key is a
new request and spends new budget. Rationale: the joined form is recomputable
from fields already present in the trace, so any reader can verify it without
re-hashing; the canonical-JSON hashing this key alludes to is already inside
`input_digest` itself. This rule supersedes the looser phrasing in the
records.rebis comment.

## 7. State machine — exact spellings

Nine states, lowercase, the only spellings used here and in the release
program:

    ready -> requested -> held -> authorized -> running
         -> succeeded | failed | cancelled | uncertain

  - `ready`       admitted; nothing asked yet; costs nothing
  - `requested`   a request has left a cell; its receipt has not arrived
  - `held`        the one missing-log question has been asked; waiting on the
                  host; spends nothing and is not counted as working time
  - `authorized`  the host accepted the request and its budget
  - `running`     a model or tool call is outstanding; the only spending state
  - `succeeded`   the pathway reached its end with a decision
  - `failed`      explicit failure, named by `failure_kind`
  - `cancelled`   the host or the person stopped the run before its end
  - `uncertain`   ended without a determinate outcome; nothing is claimed

Terminal outcome spellings the fixtures pin: `failed` (with
`failure_kind: unmatched-request` — hyphenated BY FREEZE, as emitted by
`rr-failure`), `unresolved` (as emitted by `rr-unresolved`, with the branch
preserved as written), `held` (as emitted by `rr-held`, with `asked-once: 1`).

`failure_kind` is a symbol; the value frozen at freeze time is
`unmatched-request`. Additional kinds require a freeze amendment, not an ad
hoc extension.

## 8. Lease and capacity_reservation — DECISION: host-side, out of scope

A lease record (`lease_id`, `holder`, `capacity_reservation`, `acquired_at`,
`expires_at`, `state`) and a `capacity_reservation` token are HOST-SIDE and
OUT OF SCOPE of this portable library. Rationale:

  1. This library is stateless, clock-free and credential-free by design
     (records.rebis: "Nothing in this directory reads a path, a network, a
     clock or a credential"). A lease needs wall-clock expiry and mutual
     exclusion across processes — neither exists as a Rebis coordination
     construct, and both must keep working when the library runs with Kaos
     absent. Putting a lease here would either fake it or import a host.
  2. Capacity accounting is host budget enforcement: the host enforces upper
     bounds even when a program asks for more (§2), and `budget_profile` is
     already the only capacity surface the portable library carries. A
     reservation token is the host's implementation of that enforcement, not
     a protocol record.
  3. Freezing lease serialization inside the portable library would couple the
     shared dispatch protocol to host concurrency internals that may evolve
     independently of this contract.

The names `lease_id`, `holder`, `capacity_reservation`, `acquired_at`,
`expires_at`, `state` are declared HOST vocabulary: this library never emits
them, and a lease's `state` shares no vocabulary with the nine states in §7.
If a future portable need arises, the freeze is reopened here, not extended
ad hoc.

## 9. Compatibility

Existing typed record shapes this freeze stays compatible with: `rr-header`,
`rr-request`, `rr-receipt`, `rr-decision`, `rr-event`, `rr-attempts`,
`rr-capability`, `rr-held`, `rr-failure`, `rr-unresolved` — all declared in
records.rebis with the language's `(_ Name DOMAIN CODOMAIN)` form, all
emitted by the constructor spellings above, all already validated offline by
`fixtures/check_fixtures.py` against `rebis.fixture/1`.
