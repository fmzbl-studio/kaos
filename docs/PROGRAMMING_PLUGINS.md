# Programming tools in Kaos

A change to a shared package can break a distant consumer. Use **Change Impact**
to choose what to retest, **Test Shards** to distribute those tests and
**Case Reducer** to isolate a failure. When the fix is ready, **Commit Check**
verifies the title. Each plugin runs locally without a model or account.

| Question | Hook | Saved data |
| --- | --- | --- |
| [Which packages use this code?](#change-impact) | `change-impact trace changed edges` | None |
| [How can I divide the tests?](#test-shards) | `test-shards plan workers timings` | None |
| [Which lines trigger this failure?](#case-reducer) | `case-reducer start`, `candidate`, `verdict`, `status`, `best` | One reduction per installation |
| [Will this title pass review?](#commit-check) | `commit-check check title` | Prefix and length settings |

## Run the examples

In **Activity → Plugins → Explore examples**, preview the source and install the
tools you want. Choose **Project** for per-repository settings or test inputs.
A **Global** copy shares its data across projects. A same-name project copy
takes precedence even when disabled. See [installation scopes](PLUGINS.md#project-and-global-installations).

For the terminal exercises, start in a checkout of the
[plugin catalog](https://github.com/fmzbl-studio/kaos-plugins). Each directory
contains `manifest.scm`, `input.txt`, `expected.txt` and usage notes. In the Kaos
source tree the equivalent files are under `examples/plugins/NAME.scm`.
Use a fresh POSIX shell and run the following once to keep the examples separate
from your real installations. Keep that shell open through the exercises.

```sh
lab=$(mktemp -d)
export KAOS_PLEROMA="$lab/project"
export KAOS_SESSION_DIR="$lab/sessions"
mkdir -p "$KAOS_PLEROMA"
kaos plugin list
```

Use `kaos plugin try FILE HOOK ...` for a single call with fresh state.
Use `install` and `run` to retain progress across commands. In the app, paste
the same inputs into the hook fields. A graph or timing table goes into
**one** multiline field. Leave line-by-line processing off for these tables.

## Change Impact

An edge reads `consumer dependency`. For example, `api core` means that a change
in core may affect api. Enter `core` as the starting package. Supply the graph
as one argument with an ASCII space between the two names and LF between rows.

```sh
graph='api core
web api
core web
cli core
web cli
api core'
kaos plugin try change-impact/manifest.scm trace core "$graph"
```

```text
core
core -> api
core -> cli
core -> api -> web
```

Read each arrow from dependency to consumer. Both api and cli depend directly
on core. Web depends on both. The breadth-first search keeps the first shortest
path to web. It visits each package once, so the cycle back to core and the
duplicate edge add no work to the report. An unknown root appears alone.
An invalid pair produces `Expected one consumer dependency pair per line`.

For a Cargo workspace, save the catalog path before switching to the target
workspace. Replace the example path and package name with your own.

```sh
catalog=$PWD
cd /path/to/workspace
python3 "$catalog/change-impact/cargo-impact.py" kaos-plugin
cd "$catalog"
```

The Python 3.9+ helper uses `cargo metadata --offline --locked --no-deps`
and keeps dependencies whose paths resolve to workspace members. It includes
build, development, optional and platform-specific edges. Review the affected
packages before selecting tests. Runtime connections and generated code can
add relationships missing from the graph. No tests run during this step.

## Test Shards

Give `plan` a worker count from 1 to 32 and recent test timings. Each line
starts with positive integer milliseconds, a space and a test name. Names can
contain spaces. Repeated rows represent distinct jobs.

```sh
timings='300 parse file
200 auth
500 checkout
100 render'
kaos plugin try test-shards/manifest.scm plan 2 "$timings"
```

```text
Worker 1 | 600 ms
  checkout
  render
Worker 2 | 500 ms
  parse file
  auth
```

The planner assigns the 500 ms checkout test first, then puts the 300 ms and
200 ms tests on worker 2. Both now have 500 ms, so the lower worker number gets
render. The estimated time for the slower worker is 600 ms, compared with
1,100 ms of serial work. Equal durations keep input order. An idle worker has
zero load. Passing zero workers returns `Choose 1-32 workers`.

Hand the assignments to your CI runner using its normal test selectors.
Keep names as data. This is a scheduling estimate for comparable workers.
Account for shared fixtures, setup cost and contention when evaluating it.
For large suites, group related tests into jobs before submitting timings.

## Case Reducer

Suppose a parser reports a mismatch only when OPEN appears before CLOSE.
First verify the original failure. The sample below contains four unrelated
lines. Start one reduction, then inspect its step number and proposed input.

```sh
kaos plugin install case-reducer/manifest.scm
step=$(kaos plugin run case-reducer start "$(cat case-reducer/input.txt)")
kaos plugin run case-reducer status
kaos plugin run case-reducer candidate
```

The first candidate is empty. The empty text passes this reproducer, so record
`pass`. Each verdict returns the next step number or `done`. This loop completes
the exercise using a shell pattern for the specific failure.

```sh
step=$(kaos plugin run case-reducer verdict "$step" pass)
while [ "$step" != done ]; do
    case "$step" in
        ''|*[!0-9]*) printf '%s\n' "$step" >&2; break ;;
    esac
    candidate=$(kaos plugin run case-reducer candidate)
    case "$candidate" in
        *OPEN*CLOSE*) verdict=fail ;;
        *) verdict=pass ;;
    esac
    step=$(kaos plugin run case-reducer verdict "$step" "$verdict")
done
kaos plugin run case-reducer best
```

```text
OPEN
CLOSE
```

**Fail means the same failure recurred.** A different diagnostic counts as
pass. If a trial was interrupted, read `status` and `candidate` again before
submitting a verdict. A stale step is rejected. The reducer tries deleting
blocks of lines, down to one line at a time. A repeatable failure gives a result
where no single remaining line can be deleted while preserving the failure.
Another order of deletions could yield a smaller case.

Starting over replaces the current reduction. Use separate project installations
for concurrent cases. Fixture contents persist as plaintext. The Abraxas exports
are `status`, `candidate`, `verdict` and `best`. The person or a trusted script
chooses the reproducer.

### Automate a repeatable failure

Shell command substitution removes trailing newlines. For newline-sensitive
fixtures the catalog includes a Python 3.9+ driver. This example matches both
the exit code and the diagnostic. Use a trusted, deterministic command that reads
stdin and has no destructive side effects.

```sh
python3 case-reducer/reduce.py case-reducer/input.txt mismatch -- \
  python3 -c 'import sys; s=sys.stdin.read(); sys.exit("mismatch" if "OPEN" in s and "CLOSE" in s else 0)' \
  > "$lab/reduced.txt"
diff -u case-reducer/expected.txt "$lab/reduced.txt"
```

The driver uses temporary project and session directories. It checks the
original and final inputs and allows up to 1,000 trials with a 15-second
timeout per child. The input must be 1–65,536 bytes of UTF-8 without NUL.
Command-line size limits and the Scheme execution deadline also apply.
The child runs with your account's normal access in the current directory.

## Commit Check

The default checker accepts any prefix and up to 72 characters. Set a literal,
case-sensitive prefix and a 20-character limit for this project.

```sh
kaos plugin install commit-check/manifest.scm
kaos plugin set commit-check prefix APP-
kaos plugin set commit-check limit 20
kaos plugin run commit-check check 'APP-42 Fix login'
kaos plugin pipe commit-check check < commit-check/input.txt
```

The single check prints `OK`. The pipe returns one result per title.

| Title | Result |
| --- | --- |
| `APP-42 Fix login` | `OK` |
| `Fix login` | `Start with APP-` |
| `APP-12345678901234567` | `Over limit by 1` |
| `APP-` | `Add a summary after the prefix` |

The prefix checks the start of the title. It does not validate the ticket
number. A correction is an ordinary return value, so a successful process
exit alone cannot enforce this policy. The [Git adapter](PLUGIN_WORKSHOP.md#connect-git)
rejects a commit unless the checker returns exactly `OK`. Inspect existing Git
hooks before installing it. Restore the defaults with `kaos plugin reset commit-check`.

## Prepare a release

The optional **Release Desk** example gives the team a shared checklist within
one installation. Start a version, assign an owner and record evidence for
tests, code review, rollback and smoke checks. Add unresolved issues as blockers.
Use **Copy handoff** before starting another release. After installing it, read
the report or just the test evidence from the terminal.

```sh
kaos plugin run release-desk handoff
kaos plugin run release-desk evidence tests
```

A blocker produces **BLOCKED**. Missing evidence or an owner produces **HOLD**.
With all five fields filled and no blockers the status is **READY FOR REVIEW**.
A proposal still needs a person's review and separate delivery. The plugin never
deploys code. See [Building an interactive UI](UI.md) for the event and widget
protocol.

## Verify and adapt

Run `./test.sh` from the catalog root to compare the examples with their fixtures
in disposable registries. Set `KAOS` to the absolute path of a local build if
needed. Exit the lab shell to restore the original environment. The directory
printed by `printf '%s\n' "$lab"` remains available for inspection.

For a team-specific fork, change the manifest ID, write fixtures for valid and
invalid inputs and test both `try` and an installed copy. Keep the source under
version control. The [workshop](PLUGIN_WORKSHOP.md) builds a complete checker
from scratch. The [API reference](PLUGINS.md) covers persistence, events,
scheduling, permissions and action review.
