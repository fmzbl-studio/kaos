# Detached runs

Detached Rebis runs continue after the Kaos frontend closes. Kaos writes their
output to a log and records them in the process registry. The registry is
shared by the terminal app, Visual, and the `kaos processes` command.

## Start a detached run

In the terminal app, enable background mode for runs you start afterward:

```text
/background on
/background off
```

Without `on` or `off`, `/background` toggles the setting. In Visual, select
**background** beside the run button on the Runs tab. From a shell, start a
program directly:

```sh
kaos processes run '(? "the long task")'
```

The shell command prints the run ID. A run started from `/background` or
Visual also appears in the Runs view. Kaos adopts live detached runs from the
registry when reopened, so they can be followed there and from the Processes
tab.

`config.rebis` settings beside the program apply to detached runs, including
resume. See [Program run configuration](CONFIGURATION.md#program-run-configuration-configrebis).

## List and control runs

| Action | Terminal app | Visual | Shell |
| --- | --- | --- | --- |
| List | `/processes` | Processes tab | `kaos processes` |
| Read output | `/processes log ID` | Select a process row | `kaos processes log ID [LINES]` |
| Pause or continue | `/processes pause ID` / `/processes resume ID` | Runs view | `kaos processes pause ID` / `resume ID` |
| Answer a waiting input | `/processes input ID PORT VALUE` | Runs view | `kaos processes input ID PORT VALUE` |
| Stop | `/processes stop ID` | Runs view or Processes tab | `kaos processes stop ID` |
| Remove an ended record | `/processes forget ID` | Forget button | `kaos processes forget ID` |
| Remove all ended records | `/processes reap` | Reap control | `kaos processes reap` |

`pause`, `resume`, and `stop` accept `all` in the shell and terminal app.
`kaos processes` also has the aliases `kaos ps` and `kaos jobs`.

## Registry and logs

By default, Kaos stores one record and one log per run under
`~/.kaos/processes/`. `KAOS_PROCESSES_DIR` changes that directory, which is
useful for isolated installations or test environments. Records are plain
text; the process table is checked to determine whether a recorded process is
still alive. Old records can remain after a reboot or crash; remove ended
records with `forget ID` or `reap`.

Stopping a run sends a termination signal to its process group so its active
model and command subprocesses also stop. If graceful termination does not
finish, Kaos escalates to a kill signal.

Detached process management is supported on Linux and macOS. Windows is not
supported.
