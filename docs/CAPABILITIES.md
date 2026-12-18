# Kaos interfaces and features

Kaos has a terminal app, a standalone native Visual app, and a command-line
interface. The terminal and Visual apps share saved settings, conversations,
Rebis workspaces, and process records.

## Binaries

- `kaos` starts the terminal app. `kaos <command>` runs a command without
  opening the app. Use `kaos --help` for the command list.
- `kaos-visual` starts the native Visual app. It can open a saved Rebis file:
  `kaos-visual program.rebis`.
- `kaos visual` starts Visual from the `kaos` binary when built with the
  `visual` feature.

Install the terminal app with its default terminal and HTTP provider features:

```sh
cargo install --path . --locked
```

The following optional `kaos` features are defined in `Cargo.toml`:

| Feature | Adds |
| --- | --- |
| `visual` | `kaos visual`, the native Rebis editor. |
| `browser` | Agent web tools, Chromium management, and the Visual web tab when Visual is also enabled. |
| `telegram` | Telegram configuration and bot commands. |

Enable selected features when installing, for example:

```sh
cargo install --path . --locked --features visual,browser,telegram
```

The `kaos-visual` package can also be installed as a separate binary:

```sh
cargo install --path kaos-visual --locked
```

## Documentation

- [Configuration](CONFIGURATION.md) — settings, credentials, and per-program
  `config.rebis` options.
- [Detached runs](PROCESSES.md) — start and manage runs that continue after the
  frontend closes.
- [Browser tools](BROWSER.md) — enable browser support, provision Chromium, and
  use agent web tools.
- [Telegram bot](TELEGRAM.md) — configure approved users and operate the bot.
- [Window management](WINDOW_MANAGEMENT.md) — dock, split, float, and tear off
  Visual tabs.
- [Rebis in Kaos](REBIS.md) — edit, check, and run Rebis programs.
- [Security](../SECURITY.md) — tool access and local execution boundaries.

The feature flags and binary targets are listed in the workspace
[Cargo.toml](../Cargo.toml).
