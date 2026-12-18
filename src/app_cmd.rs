//! `kaos app …`: drive the open Kaos window from a shell.
//!
//! The shell face of [`kaos_universe::app`]. Abraxas uses it to control the
//! window it lives in; a person can use it from any terminal. Every verb is
//! something the window's own controls could do — nothing here changes the
//! Multiverse (that is rites, through the acceptance tray) and `run` opens the
//! run dialog rather than starting anything.

use kaos_universe::app::{json, parse, Value};
use std::time::Duration;

const HELP: &str = "\
kaos app — drive the open Kaos window

  kaos app state                    what the window shows and is set to (JSON)
  kaos app api [index|TOPIC]        discover controls or look up a group or operation
  kaos app send '<JSON>'            send a raw app command (forward-compatible)
  kaos app call '<JSON>'            run any structured app operation
                                    (agents, UI, files, runs, multiverse, media, web)
  kaos app command <name>           run a command-palette action
  kaos app open <place>             home chat multiverse runs actions processes
                                    settings mandala source sigils drawn generation
                                    sound web god fork
  kaos app new <chat|mandala|source|sigils|drawn|generation|sound>
  kaos app tab <next|previous|close|TITLE>
  kaos app file <path>              open a file in a Source tab
  kaos app run <path.rebis>         open a program and its run dialog
  kaos app ask <message…>           say it to Abraxas (queued if it is busy)
  kaos app chat <message…>          start a chat tab and send it the message
  kaos app multiverse [MV[/AEON[/ARCHON[/ANGEL]]]]
                                    open the Multiverse at that body
  kaos app model <selector>         model for new work (e.g. ollama:qwen3:4b)
  kaos app cwd <dir>                working directory
  kaos app theme <light|dark|toggle>
  kaos app layout <together|columns|rows|spiral|reset>
  kaos app sequential <on|off>      one Ollama call at a time, machine-wide
  kaos app set <KEY> <VALUE>        a setting, saved and applied
  kaos app notify <text…>           a line in the window's status notice
  kaos app queue <list|start|remove|clear> [INDEX]
  kaos app mute <on|off>            mute voice and the Hey Abraxas listener
  kaos app stop-all                 cancel every active run in the window

`kaos app api` is the authoritative machine-readable operation catalogue.
Destructive calls open the same visible confirmation as the UI; they cannot
approve their own confirmation or apply a proposed rite.

The window must be open. KAOS_APP_WINDOW=<pid> picks one when several are.";

pub fn run(args: &[String]) {
    match build(args) {
        Ok(None) => println!("{HELP}"),
        Ok(Some(Command::State)) => match kaos_universe::app::state() {
            Ok(state) => println!("{state:#}"),
            Err(error) => fail(&error),
        },
        Ok(Some(Command::Send(command))) => {
            match kaos_universe::app::send(command, Duration::from_secs(10)) {
                Ok(said) => println!("{said}"),
                Err(error) => fail(&error),
            }
        }
        Err(error) => fail(&format!("{error}\n\n{HELP}")),
    }
}

fn fail(error: &str) {
    eprintln!("kaos app: {error}");
    std::process::exit(1);
}

#[derive(Debug, PartialEq)]
enum Command {
    State,
    Send(Value),
}

fn build(args: &[String]) -> Result<Option<Command>, String> {
    let Some(verb) = args.first().map(String::as_str) else {
        return Ok(None);
    };
    let rest = args[1..].join(" ");
    let one = |what: &str| -> Result<String, String> {
        let arg = rest.trim();
        if arg.is_empty() {
            Err(format!("`kaos app {verb}` needs {what}"))
        } else {
            Ok(arg.to_string())
        }
    };
    let send = |value: Value| Ok(Some(Command::Send(value)));
    match verb {
        "-h" | "--help" | "help" => Ok(None),
        "state" => Ok(Some(Command::State)),
        "api" if rest.trim().is_empty() => send(json!({"do": "api"})),
        "api" => send(json!({"do":"api","topic":rest.trim()})),
        "send" => {
            let value: Value = parse(&one("a JSON command object")?)
                .map_err(|error| format!("invalid JSON command: {error}"))?;
            if !value.is_object() {
                return Err("`kaos app send` needs a JSON object".into());
            }
            send(value)
        }
        "call" => {
            let operation: Value = parse(&one("a JSON operation object")?)
                .map_err(|error| format!("invalid JSON operation: {error}"))?;
            if !operation.is_object() || operation["op"].as_str().is_none() {
                return Err("`kaos app call` needs a JSON object with an `op`".into());
            }
            send(json!({"do": "call", "operation": operation}))
        }
        "command" => send(json!({"do": "command", "name": one("a command name")?})),
        "open" | "go" => send(json!({"do": "open", "place": one("a place")?})),
        "new" => send(json!({"do": "new", "kind": one("a creatable place")?})),
        "tab" => send(json!({"do": "tab", "which": one("next, previous, close or a title")?})),
        "file" => send(json!({"do": "file", "path": absolute(&one("a path")?)})),
        "run" => send(json!({"do": "run", "path": absolute(&one("a program path")?)})),
        "ask" => send(json!({"do": "ask", "message": one("a message")?})),
        "chat" => send(json!({"do": "chat", "message": one("a message")?})),
        "multiverse" | "pleroma" => {
            send(json!({"do": "multiverse", "spot": rest.trim()}))
        }
        "model" => send(json!({"do": "model", "selector": one("a model selector")?})),
        "cwd" => send(json!({"do": "cwd", "path": absolute(&one("a directory")?)})),
        "theme" => send(json!({"do": "theme", "mode": one("light, dark or toggle")?})),
        "layout" => send(json!({"do": "layout", "arrangement": one("an arrangement")?})),
        "sequential" => {
            let on = match one("on or off")?.as_str() {
                "on" | "1" | "true" => true,
                "off" | "0" | "false" => false,
                other => return Err(format!("sequential takes on or off, not {other:?}")),
            };
            send(json!({"do": "sequential", "on": on}))
        }
        "set" => {
            let key = args
                .get(1)
                .ok_or("`kaos app set` needs a KEY and a VALUE")?;
            let value = args[2..].join(" ");
            send(json!({"do": "set", "key": key, "value": value}))
        }
        "notify" => send(json!({"do": "notify", "text": one("some text")?})),
        "queue" => {
            let action = args.get(1).map(String::as_str).unwrap_or("list");
            if !matches!(action, "list" | "start" | "remove" | "clear") {
                return Err("queue action must be list, start, remove or clear".into());
            }
            let index = args
                .get(2)
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "queue index must be a number")
                })
                .transpose()?
                .unwrap_or(0);
            send(json!({"do": "queue", "action": action, "index": index}))
        }
        "mute" => {
            let on = match one("on or off")?.as_str() {
                "on" | "1" | "true" => true,
                "off" | "0" | "false" => false,
                other => return Err(format!("mute takes on or off, not {other:?}")),
            };
            send(json!({"do": "mute", "on": on}))
        }
        "stop-all" => send(json!({"do": "stop-all"})),
        other => Err(format!("no verb {other:?}")),
    }
}

/// Paths are the caller's, not the window's: the window may be elsewhere.
fn absolute(path: &str) -> String {
    let path = std::path::Path::new(path);
    if path.is_absolute() {
        path.display().to_string()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path).display().to_string())
            .unwrap_or_else(|_| path.display().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn verbs_become_the_window_commands_they_name() {
        assert_eq!(build(&[]).unwrap(), None);
        assert_eq!(build(&args("state")).unwrap(), Some(Command::State));
        assert_eq!(
            build(&args("api tab.open")).unwrap(),
            Some(Command::Send(json!({"do":"api","topic":"tab.open"})))
        );
        assert_eq!(
            build(&["call".into(), r#"{"op":"tab.open","kind":"chat"}"#.into()]).unwrap(),
            Some(Command::Send(
                json!({"do":"call","operation":{"op":"tab.open","kind":"chat"}})
            ))
        );
        assert_eq!(
            build(&args("open runs")).unwrap(),
            Some(Command::Send(json!({"do": "open", "place": "runs"})))
        );
        assert_eq!(
            build(&args("set KAOS_THINK on")).unwrap(),
            Some(Command::Send(
                json!({"do": "set", "key": "KAOS_THINK", "value": "on"})
            ))
        );
        assert_eq!(
            build(&args("chat hello there")).unwrap(),
            Some(Command::Send(
                json!({"do": "chat", "message": "hello there"})
            ))
        );
        assert!(build(&args("open")).is_err(), "a place is needed");
        assert!(build(&args("sequential maybe")).is_err());
        assert!(build(&args("fly")).is_err());
        assert_eq!(
            build(&args("queue clear")).unwrap(),
            Some(Command::Send(
                json!({"do": "queue", "action": "clear", "index": 0})
            ))
        );
        assert!(
            build(&args("queue purge")).is_err(),
            "an unknown queue action is refused, not passed through"
        );
        let Some(Command::Send(file)) = build(&args("file notes.rebis")).unwrap() else {
            panic!()
        };
        assert!(std::path::Path::new(file["path"].as_str().unwrap()).is_absolute());
    }
}
