<p align="center"><img src="kaos-visual/assets/brand/kaos-readme.svg" alt="Kaos" width="128" height="128"></p>

<h1 align="center">Kaos</h1>

<p align="center"><strong>Run coding agents, inspect their work and turn repeatable tasks into programs.</strong></p>

<p align="center">Kaos is a Rust workspace with a terminal app, a native desktop app and a command line. They share settings, conversations, Rebis workspaces and process records.

Kaos uses a few names in its interface: **Abraxas** is the conversational agent on Home, **Multiverse** is the view that coordinates workers and projects, and **Rebis** is the workflow language bundled in this repository.</p>

<p align="center"><a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--only-blue.svg" alt="License: AGPL-3.0-only"></a> <img src="https://img.shields.io/badge/rust-stable-orange.svg" alt="Rust"></p>

[Install](#install) · [First task](#first-task-investigate-and-fix-a-bug) · [Architecture](#architecture) · [Documentation](docs/README.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

## Install

Install Git and stable Rust, then clone Kaos and install the desktop app:

```sh
git clone https://github.com/fmzbl-studio/kaos.git
cd kaos
cargo install --path . --locked --features visual
kaos visual
```

The desktop app opens the workspace: conversation with Abraxas, the Rebis source editor, recorded runs and the Multiverse in one window. On Ubuntu/Debian, native builds need `libgtk-3-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libssl-dev libgl1-mesa-dri` and `pkg-config`; see the [CI workflow](.github/workflows/ci.yml) for the current list.

For the terminal interface without the desktop app, install without the visual feature:

```sh
cargo install --path . --locked
kaos --help
```

Rebis is [bundled](vendor/README.md) in `vendor/rebis-lang`; no separate checkout is needed. Choose a local model through Ollama (installed and running) or configure a hosted provider in the app; see [First task](#first-task-investigate-and-fix-a-bug) below.

| Feature | What it adds |
|---|---|
| `tui`, `api` (default) | Terminal interface and HTTP provider support |
| `visual` | Native desktop app and Multiverse |
| `browser` | Optional browser tools |
| `telegram` | Telegram control |
| `--no-default-features` | Plain line REPL with no terminal UI or HTTP providers |

The site also offers a one-command installer for Linux, macOS and Windows: `curl -fsSL https://fmzbl.com/install/kaos.sh | sh` (PowerShell script for Windows on the site).

### Inspect a workflow without credentials

From the Kaos checkout, using the installed `kaos` command:

```sh
kaos rebis check vendor/rebis-lang/examples/incident.rebis
kaos rebis tree vendor/rebis-lang/examples/incident.rebis
```

```text
Rebis
□ mediator square
├─ ○ "Combine the investigations into one verified incident report"
├─ ○ "Inspect the release history"
├─ ○ "Trace the tokenizer regression"
└─ ○ "Determine which customers are affected"
```

The bracketed prompt is the mediator; it runs after the three branches and receives their answers. Both commands work offline and make no model calls. To generate a report, configure a model and supply project evidence before using `kaos rebis run`; see [running Rebis](docs/REBIS.md) for input and tool options.

## What you can do

- **Automate without a model.** Open [Plugins](docs/PLUGINS.md) to build local workflows, schedule reports, extend Abraxas and review proposed app operations. [Build a Git title checker](docs/PLUGIN_WORKSHOP.md).
- **Investigate a bug with an agent.** Ask it to trace a failure, inspect the files it reads and review its proposed changes against a test.
- **Repeat a workflow across projects.** Save the questions, branches and decision rules in a [Rebis](https://github.com/fmzbl-studio/rebis) program. Preview execution order before spending model calls.
- **Understand how an answer was produced.** Follow tool activity as it happens. Open a recorded run, select a step and replay the trace without calling the model again.
- **Keep long sessions manageable.** Kaos shortens repeated logs and older observations locally. Evidence keys let the agent retrieve omitted details.
- **Coordinate several agents.** Use Multiverse to inspect workers, queues and model usage together, or ask Abraxas which agents are waiting and why.

## First task: investigate and fix a bug

1. Create a small project with one failing test:

```sh
mkdir kaos-first-task && cd kaos-first-task
cat > calculator.py <<'EOF'
def average(values):
    return sum(values) / (len(values) - 1)
EOF
cat > test_calculator.py <<'EOF'
from calculator import average
assert average([2, 4, 6]) == 4, average([2, 4, 6])
EOF
python3 test_calculator.py
```

2. From `kaos-first-task`, run `kaos visual` (or `kaos` for the terminal). Choose a model in Settings or with `/model`. For a hosted provider, store a key with `kaos auth anthropic <KEY>`, `kaos auth openai <KEY>` or `kaos auth openrouter <KEY>` (inside the app: `/auth <provider> <key>`). Ollama must be installed and running.
3. Open the project and use `/chat`:

   > Why does test_calculator.py fail? Read the files and explain the cause before changing anything.

   Review the files the agent reads and its explanation. Every tool step is recorded.
4. Ask for the change (terminal form: `/code . Fix calculator.py so average works for non-empty lists. Run python3 test_calculator.py and show me the output.`; in the desktop app use the Code surface with the same request). Approve shell access when prompted if you want the test run, then inspect the diff and passing output. Open the recorded run in Runs (or `/runs`) and replay its steps without calling the model again.

The CLI run is stricter: `kaos rebis run` gets no project tools unless `--allow-tools` is passed.

## Architecture

[Rebis](docs/REBIS.md) describes how work flows between prompts and local operations. Kaos supplies models, workspace access, tools, storage and interfaces. A Rebis stage can ask an agent to work on a task, and an agent can [evaluate Rebis during a turn](docs/AGENT_REBIS.md).

```text
     Terminal (TUI)                 Desktop (kaos-visual)
           │                                  │
           └───────────────┬──────────────────┘
                     kaos CLI (src/)
                           │
        ┌──────────────────┼──────────────────┐
     kaos-core         kaos-agent        kaos-universe
   config, history,   Pneuma agent loop,  workers, queues,
   context budget     tools, compaction   scheduling
        └──────────────────┼──────────────────┘
                  Rebis runtime (vendor/rebis-lang)
                           │
            local model (Ollama) · hosted provider
```

The interfaces, the agent loop and the coordinator all sit on the same configuration, journal and workspace records, so a session started in one can be inspected in another.

| Component | Responsibility |
|---|---|
| [Pneuma](docs/AGENT.md) · [kaos-agent](kaos-agent) | Shared agent loop for chat, Abraxas and Multiverse workers. Handles tool calls, working history and turn limits. |
| [kaos-core](kaos-core) | Configuration, conversation history, context allocation and usage accounting |
| [kaos-universe](kaos-universe) | Worker state, scheduling and coordination across workspaces |
| [Terminal](src/tui.rs) · [Visual](kaos-visual) | Render activity, edit programs and inspect run history |
| [Rebis runtime](vendor/rebis-lang) | Parse and evaluate programs, route results and record execution |


## Documentation

| Guide | What it covers |
|---|---|
| [Documentation index](docs/README.md) | Entry point for every guide |
| [Capabilities](docs/CAPABILITIES.md) · [Configuration](docs/CONFIGURATION.md) | Features, providers, credentials, environment variables |
| [Rebis in Kaos](docs/REBIS.md) | Editors, rendering, run behavior and host integration |
| [Multiverse and Abraxas](docs/UNIVERSE.md) | Workers, projects, queues and the visualization |
| [Processes](docs/PROCESSES.md) · [Plugins](docs/PLUGINS.md) | Detached runs and extension hooks |
| [Browser](docs/BROWSER.md) · [Telegram](docs/TELEGRAM.md) | Optional integrations |
| [Sigils](docs/SIGILS.md) | Saved and staged Rebis programs |

## Development

For a focused change to the agent runtime, start with the library tests. The Python wrapper gives tests temporary homes and state directories.

```sh
python3 tests/ui_test_env.py cargo test --locked -p kaos-agent --features api --lib
```

[Contributing](CONTRIBUTING.md) covers workspace checks, UI testing and changes to vendored code. Bug reports are most useful with the revision, platform, interface, minimal reproduction and expected result.

## Security

Kaos agents can run commands, edit files and send context to a selected provider. Review program source and tool permissions before granting access. Kaos is under active development; security fixes target `main`.

## License

Kaos is available under [AGPL-3.0-only](LICENSE). Commercial use is permitted
under the AGPL. Earlier grants, including AGPL-3.0-or-later, remain in effect
for the versions and material they cover.

A separate proprietary commercial license is available upon request. For
proprietary integrations or deployments that would otherwise trigger AGPLv3
copyleft obligations, you may negotiate alternative terms directly with
BUSYCAPY SAS, incorporated in Uruguay and trading as FMZBL Studio.
[Contact the maintainer](mailto:facu@fmzbl.com) to request terms.

Only a separate written agreement grants proprietary rights. This repository
grants none and adds no conditions to the AGPL. Third-party components retain
their [own licenses](docs/LICENSING.md).
