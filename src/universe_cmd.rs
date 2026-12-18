//! `kaos pleroma` and `kaos abraxas` — the Universe from a shell.
//!
//! Both are thin: the work is [`kaos_universe::command`] and
//! [`kaos_universe::abraxas`], which the terminal app's `/pleroma` and
//! `/abraxas` call with the same words. This module chooses terminal colour
//! and selects the model Abraxas speaks with.

use std::io::IsTerminal;

use kaos_agent::provider::Spec;
use kaos_universe::abraxas;
use kaos_universe::command::{self, Ink};
use kaos_universe::cosmos::Cosmos;
use kaos_universe::delivery;

fn ink() -> Ink {
    Ink {
        colour: std::io::stdout().is_terminal(),
    }
}

/// The shared CLI/TUI entry point for `kaos pleroma …` and `/pleroma …`.
pub(crate) fn run_text(args: &[String], ink: Ink) -> Result<String, String> {
    command::run(&args, ink)
}

/// Run `kaos pleroma …`.
pub fn run(args: &[String]) {
    let answer = run_text(args, ink());
    // Unmaking a God moves its workspace aside and erases the tree behind the
    // caller, which is what keeps a window painting through a bulk delete. A
    // shell has no next frame: it exits the moment it has printed, so it waits
    // here instead of leaving the trees on disk for whatever unmakes next.
    kaos_universe::finish_unmaking();
    match answer {
        Ok(text) => println!("{}", text.trim_end()),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

/// Run Abraxas as a full agent, or explicitly preview a ritual with `--plan`.
pub fn abraxas(args: &[String]) {
    if args.first().is_some_and(|arg| arg == "--scheduler") {
        let result = args
            .get(1)
            .ok_or_else(|| "missing scheduler session directory".to_string())
            .and_then(|dir| abraxas::schedule::host(std::path::Path::new(dir)));
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if args.first().is_some_and(|arg| {
        matches!(
            arg.as_str(),
            "schedule"
                | "schedules"
                | "cancel-schedule"
                | "pause-schedules"
                | "resume-schedules"
                | "sovereign"
        )
    }) {
        let result = std::env::current_exe()
            .map_err(|e| e.to_string())
            .and_then(|executable| {
                let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
                abraxas::schedule::command(args, &executable, &cwd)
            });
        match result {
            Ok(text) => println!("{text}"),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
        return;
    }
    // Stop is never a message: sent as one, it queued behind the very turn it
    // was meant to end and then ran as a turn of its own.
    if args.len() == 1 && matches!(args[0].as_str(), "stop" | "--stop" | "kill") {
        let sessions = kaos_universe::root::Root::active().sessions();
        match abraxas::worker::stop_now(&sessions) {
            Ok(stopped) if stopped.is_empty() => {
                println!("Abraxas was not working. Automatic follow-ups are paused until your next message.")
            }
            Ok(stopped) => println!(
                "Stopped Abraxas (process {}). Automatic follow-ups are paused until your next message; completed actions remain in effect.",
                stopped.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")
            ),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
        return;
    }
    // A side question: answered now, beside any running turn, and never
    // part of the conversation.
    if args.first().is_some_and(|arg| arg == "btw") {
        let question = args[1..].join(" ");
        let catalogue = kaos_universe::universe_dir();
        // What the running turn last said it was doing, if one is running.
        let live = std::fs::read_dir(&catalogue)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .path()
                    .extension()
                    .is_some_and(|ext| ext == "progress")
            })
            .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
            .max()
            .and_then(|(_, path)| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|value| value["step"].as_str().map(str::to_string))
            .unwrap_or_default();
        let registry = kaos_universe::Catalog::open()
            .and_then(|catalog| catalog.open_one().registry())
            .map(|registry| registry.root)
            .unwrap_or_else(|_| catalogue.clone());
        let sessions = kaos_universe::root::Root::active().sessions();
        let context = abraxas::btw::Context {
            session_dir: &sessions,
            registry: &registry,
            live: &live,
            model: "",
            thread: &[],
        };
        match abraxas::btw::ask(&context, &question) {
            Ok(answer) => println!("btw · {answer}"),
            Err(error) => {
                eprintln!("btw: {error}");
                std::process::exit(1);
            }
        }
        return;
    }
    if args.first().is_some_and(|arg| arg == "--worker") {
        abraxas::prefer_fast_routes();
        if let Err(error) =
            abraxas::worker::serve(std::io::stdin().lock(), std::io::stdout().lock())
        {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    let mut apply = false;
    let mut preview = false;
    let mut fresh = false;
    let mut selector: Option<String> = None;
    let mut words: Vec<String> = Vec::new();
    let mut rest = args.iter();
    while let Some(word) = rest.next() {
        match word.as_str() {
            "--yes" | "-y" | "--cast" => apply = true,
            "--plan" => preview = true,
            "--new" | "--forget" => fresh = true,
            "--in" | "--universe" => selector = rest.next().cloned(),
            other => words.push(other.to_string()),
        }
    }
    let request = words.join(" ");
    let ink = ink();
    if fresh {
        let mut chat = abraxas::Chat::open();
        if let Err(error) = chat.forget() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        if request.trim().is_empty() {
            println!(
                "Abraxas starts a new conversation; the old one is kept in the session store."
            );
            return;
        }
    }
    // Asking for help is never a message: sent as one it was a turn, and it
    // resumed the follow-ups a Stop had paused.
    if request.trim().is_empty() || matches!(request.trim(), "--help" | "-h" | "help") {
        println!(
            "kaos abraxas \"what you need\" [--plan] [--yes] [--in UNIVERSE] [--new]\n\n\
             Abraxas is a full Kaos agent with file, shell, web and memory tools.\n\
             It inspects live work across the multiverse, carries out requested\n\
             work and proposes rites for acceptance. Tools remain available during the turn.\n\
             Add --yes to accept proposed rites. --plan uses the tool-free planner.\n\n\
             It is one long conversation: every surface continues it, older turns\n\
             are recalled when needed instead of re-sent, and --new starts over.\n\
             `kaos abraxas stop` ends whatever turn is running, from any surface.\n\n\
             \x20 kaos abraxas \"a permanent watcher on the build, and a law that nothing ships untested\"\n\
             \x20 kaos abraxas \"fork this universe into a sandbox and put the docs God in it\" --yes"
        );
        return;
    }
    if let Err(error) = consult(&request, selector.as_deref(), apply, preview, ink) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn consult(
    request: &str,
    selector: Option<&str>,
    apply: bool,
    preview: bool,
    ink: Ink,
) -> Result<(), String> {
    let mut registry = kaos_universe::multiverse::Catalog::open()?
        .open_one()
        .registry()?;
    let universe = match selector {
        Some(selector) => registry.resolve(selector)?,
        None => registry.active(),
    };
    let cosmos = Cosmos::read(&registry);
    let god = cosmos
        .in_universe(&universe)
        .first()
        .map(|god| god.id.clone())
        .unwrap_or_default();
    // Resolved: `KAOS_MODEL = chaos:expert` asks the multiverse the mind that
    // role names, not the role word itself.
    let model = Spec::parse(&kaos_agent::provider::global_model());
    let began = std::time::Instant::now();
    let tokens_before = kaos_core::tokens::snapshot();
    let vision = if !preview {
        abraxas::prefer_fast_routes();
        let _turn = abraxas::schedule::turn_lock(&kaos_universe::root::Root::active().sessions())?;
        abraxas::pause_followups(&kaos_universe::root::Root::active().sessions(), false)?;
        let mut chat = abraxas::Chat::open();
        let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        let schedule_context = abraxas::schedule::Context {
            registry: registry.root.clone(),
            universe: universe.id.clone(),
            model: model.canonical(),
            cwd: cwd.clone(),
            executable: executable.clone(),
        };
        std::env::set_var("KAOS_ABRAXAS_CONTEXT", schedule_context.saved().to_string());
        let vision = abraxas::converse_agent_observed(
            &mut chat,
            request,
            &registry,
            &universe,
            &cwd,
            &executable,
            &model,
            None,
            None,
            |_| {},
            // The same lines a chat shows, on stderr so stdout stays the answer.
            |line| {
                if let Some(said) = kaos_agent::progress::narration(line) {
                    eprintln!("  {said}");
                }
            },
        )?;
        abraxas::schedule::ensure_host(
            &kaos_universe::root::Root::active().sessions(),
            &executable,
        )?;
        vision
    } else {
        // Writing a ritual is the longest single call in Kaos, and a timeout
        // loses the whole answer, so it is budgeted as itself, not as a chat turn.
        let timeout = abraxas::timeout();
        let ask = |system: &str, prompt: &kaos_core::tiers::Tiered| {
            model.complete_tiered(system, prompt, timeout)
        };
        let mut chat = abraxas::Chat::open();

        abraxas::converse_with_budget(
            &mut chat,
            request,
            &registry,
            &cosmos,
            &universe,
            &god,
            model.conversation_budget(request.len()),
            &ask,
        )?
    };

    let spent = kaos_core::tokens::snapshot().since(tokens_before);
    eprintln!(
        "  Done in {} \u{00b7} {} tokens over {} call(s).",
        kaos_core::run_model::took(began.elapsed()),
        kaos_core::tokens::thousands(spent.total()),
        spent.calls
    );
    println!("\n  ABRAXAS · {} \n", universe.name);
    if !vision.speech.is_empty() {
        println!("{}\n", vision.speech);
    }
    for (attempt, (_, error)) in vision.retries.iter().enumerate() {
        println!(
            "  (attempt {} was refused: {})",
            attempt + 1,
            error.lines().next().unwrap_or("")
        );
    }
    let Some(casting) = vision.casting else {
        return Ok(());
    };
    println!("{}\n", casting.source);
    println!("{}\n", casting.describe());
    // Imaginary planes are the sandbox: a plan that only touches them changes
    // nothing real, so it goes through without asking.
    if !apply && !casting.imaginary() {
        println!("  rites have not been applied. Repeat with --yes to accept the proposed rites.");
        return Ok(());
    }
    let mut host = delivery::Queue {
        cosmos: &cosmos,
        universe: universe.clone(),
    };
    let outcome = delivery::apply(&mut registry, &casting, &mut host);
    println!("  {}", outcome.summary());
    for (rite, answer) in outcome.applied.iter().chain(&outcome.queued) {
        println!("    {rite} — {answer}");
    }
    for (rite, error) in &outcome.failed {
        println!("    {rite} — FAILED: {error}");
    }
    let _ = ink;
    Ok(())
}
