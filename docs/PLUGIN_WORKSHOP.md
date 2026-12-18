# Build a plugin you can use on your next commit

A practical guide to Kaos Scheme, from the first line of code to a team rollout.
The [API reference](PLUGINS.md) lists every declaration, host procedure and
management operation. This workshop uses plugin API 1.

## What you will build

Imagine a project where the first line of every Git commit starts with a ticket
identifier. One team uses APP-, another uses OPS-, and you prefer no prefix on
your own projects. Some review screens cut off long titles. A person should be
able to change those rules without learning Scheme or editing the source.

You will build **Commit Check**, a single file with three ways in.

- Paste a proposed title in a form in Kaos.
- Pass a title or a whole history through the command line.
- Ask Abraxas to check a draft before committing.

The same function handles all three. It returns `OK` or a specific correction.
An optional Git hook can use that answer to stop a commit. The plugin itself
does not change files, read Git history or call a model. Every example runs
locally. You need Kaos and a text editor. The shell examples use a POSIX shell.
Git is needed only for the history and integration exercises.

[Find your plugins](#find-your-plugins) · [Build the checker](#build-the-checker) ·
[Set your rules](#set-your-rules) · [Connect Git](#connect-git) ·
[Programming tools](#programming-tools) · [Troubleshooting](#troubleshooting)

## Find your plugins

Open **Activity → Plugins** or search for **Plugins** in the command palette.
Read the path printed below the heading. It identifies the registry you are
editing. Keep that path in mind if a second window shows different settings.

Select **number-lines**. Choose `run`, enable **Run once per line and skip #f
results**, and paste two lines. The output starts at 1. Run the same experiment
in a terminal.

```sh
kaos plugin list
printf 'build\ntest\n' | kaos plugin pipe number-lines run
```

```text
1 build
2 test
```

The first command lists installation names, status and hooks. The next command
loads one plugin instance, calls one hook for each input line and prints each
result. Start a new pipe and the numbering starts over. Later you will see how
settings and durable data can survive a new process.

### Source, package and installation

| Place | What you will find |
| --- | --- |
| [Kaos source tree](https://github.com/fmzbl-studio/kaos/tree/main/examples/plugins) | Standalone .scm files that ship with Kaos |
| **Explore examples** | Optional examples embedded for offline review. Select a title to inspect its source and requested capabilities. |
| [Public catalog](https://github.com/fmzbl-studio/kaos-plugins) | One folder per plugin with manifest.scm, usage notes, sample input and expected output |
| Your working directory | The editable .scm file you create with `kaos plugin new` |
| The Plugins heading path | Local installations, disabled markers, settings, schedule cursors and action history |

A fresh universe includes **log-alerts**, **task-list** and **number-lines**.
Their source is embedded, so they can appear before there is a plugins directory.
Choosing a gallery item previews it. Clicking **Install** makes it available in
the current registry. If you want to write the example below by hand, leave
Commit Check uninstalled until the installation step.

### Which project receives the installation?

For the plugin CLI, `KAOS_PLEROMA` can name the project directory or its
`.pleroma` directory. The special value `home` selects the machine registry.
With no override, Kaos looks for a `.pleroma/manifest.rebis` in the current
directory and its ancestors, then falls back to the home registry.

```text
<project>/.pleroma/state/god/.universe/plugins/
  commit-check/
    manifest.rebis
    state.json
```

The default home location is `~/.kaos/sessions/god/.universe/plugins/`.
If `KAOS_SESSION_DIR` overrides the session directory, replace
`~/.kaos/sessions` with that directory. In a window, always check the path
shown for the active workspace.

The file named `manifest.rebis` inside an installation contains the Scheme source.
The filename is retained for compatibility. The state file is created when
needed. Install copies source. Saving the original file does not update a
running project. Keep the original in version control. Treat installation
state as private runtime data.

### An isolated workbench

For a disposable lab, open a fresh shell and run the following. Keep this
shell open through the tutorial. If you prefer to use your actual project,
skip this block and check the active path first.

```sh
lab=$(mktemp -d)
cd "$lab"
export KAOS_PLEROMA="$lab"
printf '%s\n' "$lab"
kaos plugin list
```

A window opened earlier keeps its existing environment. Launch `kaos visual`
from the same shell to inspect this lab. Exit the shell when finished. The
temporary folder remains on disk for inspection.

## Build the checker

### 1. Scaffold one file

```sh
kaos plugin new commit-check
```

The command writes `commit-check.scm` and refuses to replace an existing file.
The generated hook simply returns its input. Try it before editing.

```sh
kaos plugin try commit-check.scm run 'Fix login'
```

You should see `Fix login`. The file is already a valid package. No compilation
toolchain or dependency manifest is required from the author.

### 2. Make the first decision

Replace the file contents with the following and save it.

```scheme
(plugin "commit-check"
  (hook check (title)
    (if (> (string-length title) 72)
        "Shorten the title"
        "OK")))
```

Read the innermost expression first. `string-length` counts the characters.
The comparison asks whether that count exceeds 72. The `if` expression
evaluates one of its two branches. Its result becomes the result of the hook.
The symbol `check` is the new entry point. The old `run` hook has gone.

```sh
kaos plugin check commit-check.scm
kaos plugin try commit-check.scm check 'Fix login'
```

Here the first `check` is a CLI command that validates the package. In the
second command, `check` is the hook name you chose. A successful validation
does not prove the rules are right. For example, try an empty title. This first
version accepts it.

### 3. Give the user control

Replace the **entire file** with the version below. It adds a form, a tool
description, two editable settings and useful feedback.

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

### 4. Read the finished program

| Expression | Why it is there |
| --- | --- |
| `(plugin "commit-check" ...)` | Identifies this installation. Renaming the file alone leaves the ID unchanged. |
| `(setting prefix "")` | An empty prefix makes the checker usable on personal projects. |
| `(setting limit "72")` | Settings are text. Convert to a number before comparing. |
| `(page "Check a commit title" check)` | Gives the hook a human-readable form. The parameter name labels the input. |
| `(tool check "...")` | Gives an authorized Abraxas session a description and argument list. |
| `(define (contains? ch i) ...)` | A local recursive function looks for a character and stops at the end of the title. |
| `(let (...) ...)` | Names values used by several rules. Bindings are local to this call. |
| `(cond ...)` | Tests rules in order and returns the first correction. |
| `(else "OK")` | Provides a stable success value that another program can compare. |

Scheme procedure calls put the operation first. `(+ i 1)` advances one
character. `substring` includes its starting position and stops before its
ending position. The length check before the prefix comparison prevents a
short title from requesting an invalid slice. The `or` expression stops when
one condition is true. The same short-circuit behavior keeps a nonnumeric
limit out of numeric comparisons.

The example checks a **literal, case-sensitive prefix**. A prefix of `APP-`
does not enforce a numeric issue ID. Define a separate rule if you require
one. Length includes the prefix. The edge checks reject ASCII spaces, tabs
and line breaks. A character count can differ from the width on screen.

### 5. Check and install

```sh
kaos plugin check commit-check.scm
kaos plugin try commit-check.scm check ''
kaos plugin try commit-check.scm check 'Fix login'
kaos plugin install commit-check.scm
kaos plugin run commit-check check 'Fix login'
```

Expected output, excluding any shell prompt, is `commit-check ok`,
`Write a title`, `OK` and `OK`. Installation is silent on success.
`try` creates a fresh instance from the file. `run` loads the installation
and its saved settings. An existing ID requires an intentional update.

In the app, the equivalent path is **Choose file…**, select the .scm file,
inspect the source and declarations, then **Install**. Use **Refresh** if
you installed from a terminal while the page was open.

## Set your rules

In **Configuration**, enter `APP-` for prefix and `20` for limit. Save the
settings. Choose **Check a commit title**, paste `APP-42 Fix login` and run
it. The result should be `OK`. Here is the same experiment in a terminal.

```sh
kaos plugin set commit-check prefix APP-
kaos plugin set commit-check limit 20
kaos plugin settings commit-check
kaos plugin run commit-check check 'APP-42 Fix login'
kaos plugin run commit-check check 'Fix login'
kaos plugin run commit-check check 'APP-12345678901234567'
```

| Input | Expected result |
| --- | --- |
| `APP-42 Fix login` | OK |
| `Fix login` | Start with APP- |
| `APP-1234567890123456` | OK, exactly 20 characters |
| `APP-12345678901234567` | Over limit by 1 |
| `APP-` | Add a summary after the prefix |
| A title with a trailing space | Remove spaces at the edges |
| A limit of zero or text | Set a positive integer limit |

Try a personal prefix like `docs/` or leave it empty. For an open-source
project you might want just a length rule. Settings belong to this installation.
These commands leave the source untouched.

```sh
kaos plugin set commit-check prefix ''
kaos plugin set commit-check limit 60
kaos plugin reset commit-check
```

Reset restores defaults. To distribute different defaults to a team, change
the two setting declarations in the source file and use `kaos plugin update
commit-check.scm`. Existing overrides survive updates. Reset them deliberately
if you want the new defaults to take effect.

## Connect Git

### Check recent history without changing it

From a Git repository that uses this installation, send the last ten titles
through the checker.

```sh
git log -10 --format=%s | kaos plugin pipe commit-check check
```

Each result corresponds to one title in input order. A rejected title is a
normal hook result. A broken installation or a runtime exception is a command
error. A CI job must check both cases.

### Make the decision enforceable

The optional [commit-msg adapter](https://github.com/fmzbl-studio/kaos-plugins/blob/main/commit-check/commit-msg)
reads the first line of the file Git supplies and exits unsuccessfully if the
plugin reports a correction. It never edits a message.

```sh
#!/bin/sh
set -eu
title=$(sed -n '1p' "$1")
answer=$("${KAOS:-kaos}" plugin run commit-check check "$title")
if [ "$answer" != OK ]; then
    printf '%s\n' "$answer" >&2
    exit 1
fi
```

Try the adapter with a sample message before connecting it to Git. Run from
the catalog checkout with the same registry selected.

```sh
printf 'APP-42 Fix login\n\nDetails here.\n' > sample-message.txt
sh commit-check/commit-msg sample-message.txt
```

To use it on actual commits, find your active hooks directory. Check
`git config --get core.hooksPath` first. With no override in a normal checkout,
use `git rev-parse --git-path hooks/commit-msg`. Review any existing hook and
integrate the check with it. For an unused path, save the script there and
make it executable. Keep Kaos on the Git client's PATH. The adapter refuses a
commit when Kaos is missing or the plugin is disabled. Remove the integration
before disabling or removing the plugin. Decide how your team handles merge,
revert and fixup titles before enforcing a prefix.

### Use Abraxas as a reviewer

In a local tools-enabled session, try this request.

> Use the commit-check tool to check “APP-42 Fix login”. If it fails, suggest
> a shorter title that passes. Leave the repository and settings unchanged.

The plugin sees a string. Abraxas supplies the judgment to rewrite the title.
After an update ask it to refresh its plugin catalog so it sees the new
source. Expose only hooks you want the agent to discover. Describe any
persistent changes or proposed actions in the tool description.

## Programming tools

Three catalog examples extend the same model. Install each from **Explore
examples** or run the commands below from the catalog checkout. A working
installation of Kaos is enough for the Scheme examples. The optional helper
scripts use Python 3.9 or later.

### Trace a change through packages

```sh
kaos plugin install change-impact/manifest.scm
kaos plugin run change-impact trace core "$(cat change-impact/input.txt)"
```

Each line means that the first package depends on the second. The output
starts at core, reaches api and cli, then reaches web through api. A breadth-first
search visits each package once and keeps a shortest explanation. A cycle
does not cause an infinite walk. An absent name produces just the root.
This finds possible dependents based on the supplied graph. It cannot see
undeclared runtime relationships.

For a Rust workspace, run `python3 /path/to/kaos-plugins/change-impact/cargo-impact.py PACKAGE`
from that workspace. The helper reads offline Cargo metadata and supplies local
edges to a trial hook. It includes development, target-specific and optional
dependencies conservatively. It does not run tests.

### Spread a test suite across CI workers

```sh
kaos plugin install test-shards/manifest.scm
kaos plugin run test-shards plan 2 "$(cat test-shards/input.txt)"
```

Supply one positive integer duration in milliseconds, a space and a test
name per line. Jobs are placed longest first on the least loaded worker.
For 500, 300, 200 and 100 milliseconds the two workers get 600 and 500.
Use a recent representative timing sample. Setup costs, shared resources
and parallel interference can change actual wall time. The output is a plan.
The runner still chooses how to execute each test.

### Reduce a failing input

```sh
kaos plugin install case-reducer/manifest.scm
kaos plugin run case-reducer start "$(cat case-reducer/input.txt)"
kaos plugin run case-reducer status
kaos plugin run case-reducer candidate
```

Start with a fixture you know fails. The first candidate is empty on purpose.
If the empty input passes, record `kaos plugin run case-reducer verdict 1 pass`
using the actual step number returned by start. Get the next candidate and
repeat. Use `fail` only for the same failure. Other outcomes count as `pass`.
When the status is `done`, read `kaos plugin run case-reducer best`.

The algorithm removes blocks of lines, reducing the block width down to one.
With a repeatable failure it finds a case where no single remaining line
can be deleted while preserving that failure. A different deletion order
might find a smaller case. Only one reduction is active per installation.
Starting over replaces it. Fixtures persist as plaintext. Shell command
substitution strips trailing newlines. Use the catalog's byte-preserving
adapter for newline-sensitive fixtures.

## Troubleshooting

| Symptom | Check |
| --- | --- |
| The CLI and window disagree | Compare registry paths, project roots and the environment of the running window. Refresh the page. |
| A file edit changes try but not run | Update the installed copy using the same plugin ID. |
| The example already exists | Inspect the installed source before updating. Use a new ID for a personal fork. |
| A setting appears unchanged | Save the form, check the exact key and inspect effective settings. Reset only if you want to discard every override. |
| The hook name is unknown | Read the entry points printed by `kaos plugin list`. The page title and hook symbol can differ. |
| The agent cannot find the plugin | Check enablement, the tool declaration, project scope and tool permissions. Refresh the catalog. |
| Large inputs hit a timeout | Split work into bounded batches. The runtime requests interruption after two seconds. State values are limited to 64 KiB. |
| A connector stays pending | A person must inspect the payload and approve it. Delivery is a separate action. |

## Share a plugin

Ship the editable source, a short README, realistic inputs, expected answers
and a test command. Keep runtime state and client data out of the package.
Run `./test.sh` in the [catalog](https://github.com/fmzbl-studio/kaos-plugins)
to exercise the examples in a disposable registry. For the next step, read
the [API reference](PLUGINS.md) on schedules, persistent state, request
approval, Rebis evaluation and application operations.
