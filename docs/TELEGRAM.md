# Telegram bot

The optional `telegram` feature adds a Telegram adapter for Abraxas. The bot
shares its conversation and controls with the Kaos app.

## Build and configure

From the Kaos checkout, install Kaos with Telegram support:

```sh
cargo install --path . --locked --features telegram
```

Create a bot with [@BotFather](https://t.me/BotFather) using `/newbot`, then
open the terminal setup screen or native window:

```sh
kaos telegram
kaos telegram visual
```

Enter the bot token and save. If no user IDs are approved, the bot starts ID
discovery. Send `/start` or `/id` to the bot, add the returned numeric ID to
**Approved user IDs**, save, then restart the bot. The **Test / find IDs**
control checks the token and can show pending private-chat IDs.

Only approved users in private chats can use the bot. With no approved IDs,
private users can request their own ID during setup. Group messages are ignored.
Choose a workspace and, if needed, a model, job limit, and timeout in either
configuration screen.

The token and settings are stored in
`$XDG_CONFIG_HOME/kaos/telegram/config.json` or
`~/.config/kaos/telegram/config.json`. Unix permissions are owner-only. The
environment variables `KAOS_TELEGRAM_BOT_TOKEN` and
`KAOS_TELEGRAM_ALLOWED_USERS` override the saved token and comma-separated user
IDs. Do not put the bot token in `kaos/config`.

## Run and manage the bot

```sh
kaos telegram start       # run in the background
kaos telegram status
kaos telegram restart     # apply saved settings
kaos telegram stop
kaos telegram autostart on
kaos telegram autostart off
kaos telegram run         # run in the foreground
```

The setup screens can also start, stop, and restart the background service.
The terminal screen uses F5 to start/restart, F6 to stop, F7 to test, and F4
to toggle start at login. The visual window has matching controls. On login,
autostart uses the desktop's XDG autostart entry on Linux or a LaunchAgent on
macOS.

The bot polls Telegram over HTTPS; no inbound port is required. If the bot is
configured with a webhook, run `kaos telegram reset-webhook` before starting it
to switch to polling. Pending updates are retained. `KAOS_TELEGRAM_API_URL`
can point to a local Bot API server at `https://`, `http://127.0.0.1`, or
`http://localhost`.

## Commands

`kaos telegram help` lists the shell commands. Common examples:

```sh
kaos telegram check
kaos telegram path
kaos telegram send "Deployment finished"
kaos telegram send --chart "title: Sales, Mon: 3, Tue: 5" "Weekly sales"
kaos telegram send --viz week.json "Weekly report"
kaos telegram viz week.json -o week.png
```

`send` addresses approved users by default. Use `--to USER_ID` to send to one
approved user. `--photo FILE` and `--file FILE` attach files; transfers are
limited to 20 MiB. `--viz` accepts a JSON file, inline JSON, or `-` for stdin.
`kaos telegram viz` without an argument prints the figure format.

In Telegram, `/help` lists bot commands. Plain messages start an Abraxas turn;
`/stop` stops it, `/new` starts a fresh conversation, and `/plan TASK` asks for
a plan without applying proposed rites. Rites wait for `/apply`, `/discard`,
or `/mystery` unless Auto-accept or sovereignty is enabled. `/auto on|off`
changes the shared Auto-accept setting. `/run` starts a detached Rebis run;
use `/processes` to inspect and control those runs.

The bot has one active Abraxas turn at a time. It keeps the most recent 100 jobs
and up to 2 MiB of log output per job. A restart retains the update offset, job
records, waiting plans, and conversation state. A crash after Telegram has
acknowledged an update but before the bot executes it can lose that command;
check job history before resending.
