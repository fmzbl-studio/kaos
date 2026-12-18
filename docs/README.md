# Kaos documentation

Start here when you want to use Kaos or understand a subsystem. The root
[README](../README.md) covers the desktop build and terminal launch.

## Use Kaos

- [Capabilities](CAPABILITIES.md) — frontends, providers, agents, and optional features.
- [Configuration](CONFIGURATION.md) — settings, environment variables, providers, and run options.
- [Rebis in Kaos](REBIS.md) — editors, rendering, run behavior, and host integration.
- [Multiverse controls and agent status](UNIVERSE.md#inspecting-agents)
- [Run Rebis inside an agent turn](AGENT_REBIS.md)
- [Plugin workshop](PLUGIN_WORKSHOP.md) — build a personalized Git title checker and explore three programming tools.
- [Plugins](PLUGINS.md) — write Scheme hooks, build forms, schedule jobs, configure Abraxas tools and review actions.
- [Abraxas on Telegram](TELEGRAM.md) — setup, access control, commands, and service management.
- [Detached processes](PROCESSES.md) — start, inspect, stop, and clean up long-running work.
- [Open web and browser](BROWSER.md) — fetch/search behavior and the optional isolated browser.

## Architecture and reference

- [Pneuma agent runtime](AGENT.md)
- [Universe and Abraxas](UNIVERSE.md), [God hierarchy](GOD_HIERARCHY.md), and [Pleroma](PLEROMA.md)
- [Genesis](GENESIS.md) and [window management](WINDOW_MANAGEMENT.md)
- [Memdex](MEMDEX.md)
- [Binary runs](BINARY.md), [sigils](SIGILS.md), and [tensor integration](TENSOR.md)
- [Rebis authoring guide for agents](REBIS_AGENT_GUIDE.md)

The Rebis language and standard-library reference is bundled with the vendored
runtime in [`vendor/rebis-lang`](../vendor/rebis-lang/README.md), including its
source code, build-time reference snapshot and PDF specification.

