// SPDX-License-Identifier: AGPL-3.0-only
//! kaos — the terminal app for the Pact.
//!
//! A cool REPL where green marks success, blue marks flow, and red marks failure.
//! Commands are `/slash`-prefixed;
//! type a bare intent to
//! set the adept to work; use `/cast` for a one-shot rite; use `/help` for the
//! grimoire. One-shot mode mirrors every command (`kaos bench 300 2026`,
//! `kaos cast "fix the deadlock"`, `kaos roster`, …).

use std::io::{self, Write};

/// Every line this binary prints is also a line of the run graph — when, and
/// only when, the printing thread is firing a Rebis model call.
///
/// A node agent's live output (the model's text, each tool command and its full
/// output, diffs, failures) is printed from dozens of places on the call's own
/// thread. Attributing it to the node by editing each one would miss the next
/// one written; shadowing `println!` here — before the modules below, so they
/// see it too — makes "printed during a call" and "visible in that call's live
/// output in the graph" the same thing. Off a call's thread it is exactly
/// `std::println!`. See `kaos_core::run_graph::out`.
macro_rules! println {
    () => {{
        ::std::println!();
    }};
    ($($arg:tt)*) => {{
        let line = ::std::format!($($arg)*);
        ::std::println!("{line}");
        for part in line.split('\n') {
            ::kaos_core::run_graph::out(part);
        }
    }};
}

/// `kaos genesis` — local DAW control, without agent initialization.
mod app_cmd;
mod chat_program;
mod genesis_cmd;
/// `kaos processes` — the detached runs, from a shell.
mod processes_cmd;
/// `kaos rebuild` — Kaos building and installing itself.
mod rebuild_cmd;
mod plugin_cmd;
use kaos::universe_cmd;

use kaos::agent::{self, AdeptAgent, ModelAgent, ModelBackend, ScriptedAgent};
use kaos::backend::adept_system_prompt;
use kaos::conductor::{Chat, Conductor, ProviderChat, Step, Tool};
use kaos::gnosis::{assemble, Current};
use kaos::order::Pact;
use kaos::provider::{global_model, Kind, Spec};
use kaos::ray::Ray;
use kaos::rebis_workspace::SigilModules;
use kaos::rite::{perform, Levers, Rite};
use kaos::rng::{hash_str, Rng};
use kaos::sigil::{statement_of_intent, Sigil};
use kaos::theme::*;
use kaos_core::outcome::Outcome;

/// Session state carried across turns: the Pact (whose grades and egregore evolve),
/// the summoned mind, and the running seed.
struct Session {
    pact: Pact,
    /// The mind the live rites (`cast`, `code`) summon.
    model: Spec,
    rng: Rng,
    /// Files attached to the conversation (path, contents) — prepended, verbatim
    /// (never compressed), to what the mind sees on `cast`/`conclave`/`myth`.
    attachments: Vec<(String, String)>,
}

impl Session {
    fn new() -> Session {
        // The TUI (and any caller) pins the mind via KAOS_MODEL so one-shot
        // subprocesses inherit the same summoning. The roles are model
        // variables too, so `KAOS_MODEL = chaos:expert` is a complete binding
        // here — resolved to the mind it names, the same one a program asking
        // for that role gets.
        let model = Some(global_model())
            .map(|s| Spec::parse(&s))
            .unwrap_or_else(Spec::simulated);
        Session {
            pact: Pact::convene(),
            model,
            rng: Rng::new(seed_from_clock()),
            attachments: Vec::new(),
        }
    }
}

/// The attached files as a verbatim context block (empty if none). Prepended to
/// the mind's input so reference material rides along uncompressed.
fn attachment_block(session: &Session) -> String {
    if session.attachments.is_empty() {
        return String::new();
    }
    let mut s = String::from("Attached files for context:\n");
    for (path, content) in &session.attachments {
        s.push_str(&format!("\n===== {path} =====\n{content}\n"));
    }
    s.push_str("\n===== end of attachments =====\n\n");
    s
}

/// /attach <path> — read a file into the conversation. `/attach` lists them;
/// `/attach clear` drops them.
fn attach_cmd(session: &mut Session, arg: &str) {
    let arg = arg.trim();
    if arg.is_empty() || arg == "list" {
        if session.attachments.is_empty() {
            println!("  {}", ash("no files attached. /attach <path> to add one."));
        } else {
            println!("  {}", bold(GREEN(), "ATTACHED"));
            for (p, c) in &session.attachments {
                println!(
                    "    {} {}",
                    fg(PURPLE(), p),
                    dim(ASH(), &format!("({} bytes)", c.len()))
                );
            }
        }
        return;
    }
    if arg == "clear" {
        let n = session.attachments.len();
        session.attachments.clear();
        println!("  {}", ash(&format!("detached {n} file(s).")));
        return;
    }
    match std::fs::read_to_string(arg) {
        Ok(c) => {
            session.attachments.retain(|(p, _)| p != arg);
            println!(
                "  {} {} {}",
                fg(CALM(), "\u{25cf} attached"),
                bone(arg),
                dim(ASH(), &format!("({} bytes)", c.len()))
            );
            session.attachments.push((arg.to_string(), c));
        }
        Err(e) => println!(
            "  {} {}",
            fg(RED(), &format!("could not read {arg}:")),
            ash(&e.to_string())
        ),
    }
}

/// Drag-and-drop: terminals paste a dropped file as its path — often quoted, or
/// with backslash-escaped spaces, or as a `file://` URI. If a whole line is
/// nothing but existing file path(s), return them (unescaped) so they can be
/// attached; empty otherwise, so a normal intent is never mistaken for a drop.
fn dropped_paths(line: &str) -> Vec<String> {
    let toks = split_drop(line);
    if toks.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for t in &toks {
        let p = unwrap_path(t);
        if std::path::Path::new(&p).is_file() {
            out.push(p);
        } else {
            return Vec::new(); // any non-file token → this is an intent, not a drop
        }
    }
    out
}

fn unwrap_path(t: &str) -> String {
    let t = t.strip_prefix("file://").unwrap_or(t);
    let t = t.trim_matches(|c| c == '\'' || c == '"');
    t.replace("\\ ", " ").replace("\\\\", "\\")
}

/// Split a line into tokens on unquoted whitespace, honouring quotes and
/// backslash-escapes (how terminals emit dropped paths).
fn split_drop(line: &str) -> Vec<String> {
    let (mut toks, mut cur) = (Vec::new(), String::new());
    let mut chars = line.chars().peekable();
    let mut quote: Option<char> = None;
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                cur.push('\\');
                if let Some(&n) = chars.peek() {
                    cur.push(n);
                    chars.next();
                }
            }
            '\'' | '"' => {
                if quote == Some(c) {
                    quote = None;
                } else if quote.is_none() {
                    quote = Some(c);
                }
                cur.push(c);
            }
            c if c.is_whitespace() && quote.is_none() => {
                if !cur.is_empty() {
                    toks.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        toks.push(cur);
    }
    toks
}

/// How deep a hosted Rebis run may nest.
///
/// Two orders of magnitude above the language's default, which is sized for the
/// smallest stack a caller might have. Kaos knows its own stack because it makes
/// it — see [`main`].
const REBIS_NESTING: usize = 32_768;

/// How many macro expansions a hosted Rebis run may spend.
///
/// The same argument as [`REBIS_NESTING`], which was made for the stack and not
/// for this, and the omission had a cost. The language's default is 256 —
/// correct for a library embedded in something that must not be surprised, and
/// roughly one round of a program whose loop is written never to end. So every
/// long-running program had to know to raise it, in its own settings file,
/// having first understood why it stopped early "for a reason that looks
/// nothing like ran out of budget". That is a host default doing the wrong
/// thing and asking each caller to correct it.
///
/// What the budget is FOR is stopping a runaway — a macro that expands itself
/// forever, which no finite number lets through. What it is not for is ending
/// a legitimate loop, and at 256 that is mostly what it did.
///
/// A hosted run can afford to be generous where a library cannot, because the
/// host owns the recovery: `KAOS_REBIS_RESTART` starts the next process when
/// this one's budget is spent, and the prompt journal replays every completed
/// call, so reaching the end of this number costs a restart rather than the
/// work. Sized so an ordinary long run does not reach it in a session, and
/// finite so a runaway still ends.
const REBIS_EXPANSIONS: usize = 200_000;

/// How much stack the interpreter gets.
///
/// Rebis trampolines tail positions, so a terminating loop of any length costs
/// constant stack. An OPERAND position is genuine recursion and costs a frame —
/// which is true of every Lisp, and the reason every Lisp implementation runs on
/// a stack far larger than a thread's default.
///
/// This is virtual address space, not memory: pages are committed as they are
/// touched, so a run that never recurses deeply never pays for it.
const REBIS_STACK: usize = 256 * 1024 * 1024;

fn main() {
    if std::env::args().nth(1).as_deref() == Some("bot") {
        eprintln!("unknown command: bot. Use `kaos telegram`.");
        std::process::exit(2);
    }
    // Inside an imaginary plane nothing leaves it: no messages to people, no
    // rebuilt binary, no window driven, no bot started.
    let first = std::env::args().nth(1).unwrap_or_default();
    if matches!(first.as_str(), "plugin" | "plugins") {
        if let Err(error) = plugin_cmd::run(&std::env::args().skip(2).collect::<Vec<_>>()) {
            eprintln!("plugin: {error}");
            std::process::exit(1);
        }
        return;
    }
    if matches!(
        first.as_str(),
        "telegram" | "rebuild" | "app" | "visual"
    ) {
        let telegram_viz = first == "telegram" && std::env::args().nth(2).as_deref() == Some("viz");
        if !telegram_viz {
            if let Err(why) = kaos_universe::plane::refuse(&format!("`kaos {first}`")) {
                eprintln!("{why}");
                std::process::exit(1);
            }
        }
    }
    // An imaginary plane: a forked Pleroma where anything can run and nothing
    // stays. `run` hands this terminal to a kaos command sealed inside it.
    if first == "plane" {
        let args: Vec<String> = std::env::args().skip(2).collect();
        let executable = std::env::current_exe().unwrap_or_else(|_| "kaos".into());
        if args.first().is_some_and(|a| a == "run") {
            let plane = kaos_universe::plane::Plane::find(
                args.get(1).map(String::as_str).unwrap_or_default(),
            )
            .unwrap_or_else(|error| {
                eprintln!("plane: {error}");
                std::process::exit(1);
            });
            let rest: Vec<String> = args
                .iter()
                .skip(2)
                .skip_while(|a| *a == "--")
                .cloned()
                .collect();
            if rest.is_empty() {
                eprintln!("usage: kaos plane run ID -- KAOS-ARGS…");
                std::process::exit(2);
            }
            plane.touch();
            let status = std::process::Command::new(&executable)
                .args(&rest)
                .envs(plane.env())
                .current_dir(&plane.dir)
                .status();
            std::process::exit(status.ok().and_then(|s| s.code()).unwrap_or(1));
        }
        match kaos_universe::plane::cli(&args, &executable) {
            Ok(text) => println!("{text}"),
            Err(error) => {
                eprintln!("plane: {error}");
                std::process::exit(1);
            }
        }
        return;
    }
    // Both Telegram screens own their event loop. In particular, winit must
    // stay on the main OS thread, before the interpreter worker is spawned.
    if std::env::args().nth(1).as_deref() == Some("telegram") {
        #[cfg(feature = "telegram")]
        {
            if let Err(error) = kaos_telegram::run(&std::env::args().skip(2).collect::<Vec<_>>()) {
                eprintln!("telegram: {error}");
                std::process::exit(1);
            }
            return;
        }
        #[cfg(not(feature = "telegram"))]
        {
            eprintln!(
                "Telegram is not enabled. Rebuild with: cargo install --path . --features telegram"
            );
            std::process::exit(2);
        }
    }
    // Structured DAW control must not initialize agents, credentials, collection
    // downloads or any stdout banners before forwarding JSON-RPC.
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("genesis")) {
        genesis_cmd::run(std::env::args_os().skip(2));
        return;
    }

    // winit requires its event loop to be created on the process's main thread.
    // Most Kaos commands run on a deliberately oversized worker stack because
    // Rebis can recurse deeply, but the native visual editor is an exception:
    // keep its event loop on the thread that entered main.
    if std::env::args().nth(1).as_deref() == Some("visual") {
        run();
        return;
    }

    // Everything runs on a stack sized for an interpreter rather than for a
    // thread. Without this the language's own default nesting limit is the
    // ceiling, and a recursive program stops far short of the expansion budget
    // it was promised.
    let worker = std::thread::Builder::new()
        .name("kaos".to_string())
        .stack_size(REBIS_STACK)
        .spawn(run)
        .expect("spawn the main worker");
    match worker.join() {
        Ok(()) => {}
        // A panic has already printed its message; propagate the failure
        // without wrapping it in a second one.
        Err(_) => std::process::exit(101),
    }
}

/// Where the collection is, and how to bring it up to date.
///
/// `refresh` is deliberately a command rather than something startup does. The
/// collection is a library somebody reads: quietly changing what a program's
/// imports resolve to between two runs is not an improvement, it is a program
/// that stopped being reproducible. So the fetch happens once and the update is
/// asked for.
fn collection_cmd(args: &[String]) {
    use kaos_core::collection;
    match args.first().map(String::as_str) {
        Some("update" | "refresh" | "pull") => match collection::refresh() {
            Ok(modules) => println!("collection updated \u{2192} {}", modules.display()),
            Err(error) => {
                eprintln!("collection: {error}");
                std::process::exit(1);
            }
        },
        Some("path") => match kaos::sigils::collection_path() {
            Some(path) => println!("{}", path.display()),
            None => {
                eprintln!("collection: none resolved");
                std::process::exit(1);
            }
        },
        None | Some("status") => {
            println!("collection {}", collection::URL);
            match kaos::sigils::collection_path() {
                // Which one answered matters more than that one did: a person
                // wondering why an edit to their checkout changed nothing is
                // usually looking at the fetched copy.
                Some(path) => {
                    let cached = collection::cached().is_some_and(|cache| cache == path);
                    println!(
                        "resolved   {} \u{00b7} {}",
                        path.display(),
                        if cached { "fetched copy" } else { "local" }
                    );
                    println!("modules    {}", kaos::sigils::collection_entries().len());
                }
                None => println!("resolved   nothing \u{00b7} `kaos collection update` fetches it"),
            }
        }
        Some(other) => {
            eprintln!("usage: kaos collection [status|update|path]\nunknown: {other}");
            std::process::exit(2);
        }
    }
}

/// Make the Rebis module collection available, fetching it once if it is not.
///
/// Here, in the binary, rather than in the resolver that wants it. A module
/// resolution that reached the network would turn one missing file into an
/// outbound request at a moment nobody chose, and every test of module
/// resolution into a test that clones a repository. So the application fetches
/// and the library reads what it finds — see [`kaos_core::collection`].
///
/// Cheap on every run after the first: it asks whether a directory exists and
/// stops. It runs before the command is dispatched because there is no single
/// later point that covers every way a collection module gets imported — a
/// REPL turn, a `rebis run`, a chat that composed a program that imports one —
/// and each of those spawning its own fetch is worse than one up front.
///
/// Never fatal. A machine with no route to GitHub should still run a program
/// that imports nothing, so a failure is one line on stderr and the run
/// continues: an unresolvable import is a diagnostic the language already
/// reports properly.
fn ensure_collection() {
    // A whole collection is already on disk — a path somebody set, a checkout
    // beside this one. A project's own `modules/` is not one: the fetched cache
    // resolves after it, so fetching cannot shadow it, and skipping the fetch
    // left such a project with no collection at all on a fresh machine.
    if kaos::sigils::collection_checkout_available() {
        return;
    }
    if kaos_core::collection::cached().is_some() {
        return;
    }
    match kaos_core::collection::ensure() {
        Ok(modules) => eprintln!(
            "collection fetched {} \u{2192} {}",
            kaos_core::collection::URL,
            modules.display()
        ),
        // Silent when it was switched off: that is a decision, not a problem,
        // and reporting it on every invocation would be noise.
        Err(error) if error.contains(kaos_core::collection::FETCH_ENV) => {}
        Err(error) => eprintln!("collection: {error}"),
    }
}

fn run() {
    if let Err(error) = kaos::config::load() {
        eprintln!("config: {error}");
    }
    kaos::auth::load(); // seed the env from ~/.config/kaos/credentials (never over an export)
    ensure_collection();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        // Interactive with no args → the fullscreen ratatui app (when built with the
        // default `tui` feature and attached to a real terminal). Otherwise the plain
        // line REPL, which also serves pipes/CI.
        #[cfg(feature = "tui")]
        {
            use std::io::IsTerminal;
            if std::io::stdout().is_terminal() && std::io::stdin().is_terminal() {
                if let Err(e) = kaos::tui::run() {
                    eprintln!("tui error: {e}");
                    std::process::exit(1);
                }
                return;
            }
        }
        repl();
        return;
    }
    // One-shot mode.
    let mut session = Session::new();
    let cmd = args[0].as_str();
    let rest = if cmd == "code" && kaos::config::enabled("KAOS_RAW_CHAT_TASK_STDIN") {
        let mut task = String::new();
        if let Err(error) = std::io::Read::read_to_string(&mut std::io::stdin(), &mut task) {
            eprintln!("could not read chat task from stdin: {error}");
            return;
        }
        task
    } else {
        args[1..].join(" ")
    };
    match cmd {
        "repl" => repl(),
        "chat" => {
            if rest.trim().is_empty() {
                repl();
            } else {
                code_task(&session, &rest, true);
            }
        }
        "request" => request_cmd(&session, &rest),
        "cast" | "summon" => cast(&mut session, &rest),
        "attach" | "file" => attach_cmd(&mut session, &rest),
        "auth" | "login" => auth_cmd(&rest),
        "scry" => scry(&rest),
        "roster" => print_roster(&session.pact),
        "conclave" => {
            if let Some(outcome) = conclave(&session, &rest) {
                exit_for_outcome(&outcome);
            }
        }
        "rebis" => rebis_cmd(&session, &rest),
        // Detached runs: the ones that outlive this process. See
        // `kaos_core::processes`.
        "processes" | "ps" | "jobs" => processes_cmd::run(&args[1..]),
        // The Universe: every God, the laws they are under, the rituals that
        // change any of it, and the memory it all leaves behind. See
        // `kaos_universe`, which the terminal app's `/pleroma` shares.
        // Keep `universe` as the stable spelling for existing scripts.
        "universe" | "multiverse" | "pleroma" => {
            universe_cmd::run(&args[1..])
        }
        // The lord of the multiverse: plain words in, a planned ritual out.
        "abraxas" => universe_cmd::abraxas(&args[1..]),
        // The open window, from a shell: what Abraxas controls the app with.
        "app" => app_cmd::run(&args[1..]),
        // Kaos compiling its own source and moving everything onto the result.
        "rebuild" => rebuild_cmd::run(&args[1..]),
        // One performance of a program Angel, its charge on stdin: how the
        // window runs such a being's turn. See `kaos_universe::theurgy`.
        "perform" => match kaos_universe::theurgy::perform_command(&args[1..]) {
            Ok(answer) => println!("{answer}"),
            Err(error) => {
                eprintln!("kaos perform: {error}");
                std::process::exit(1);
            }
        },
        // The framework from a terminal: build, check, price, run and reuse
        "visual" => visual_cmd(&rest),
        "edit" => rebis_screen(&rest),
        // Kept as an undocumented compatibility command for existing workflows.
        "myth" => myth_screen(&session),
        "mirror" => rebis_cmd(&session, &rest),
        "egregore" => print_egregore(&session.pact),
        "forge" | "solve" => forge_cmd(&rest),
        "code" | "conduct" => code_cmd(&session, &rest),
        "models" | "minds" => models_cmd(&session, &rest),
        "model" | "bind" => model_cmd(&mut session, &rest),
        "think" => think_cmd(&rest),
        "chaos" => persistent_bool_cmd("KAOS_CHAOS", "chaos", &rest),
        "theme" => theme_cmd(&rest),
        "config" => config_cmd(&args[1..]),
        "sessions" => sessions_cmd(&args[1..]),
        "sigils" => sigils_cmd(&args[1..]),
        "collection" => collection_cmd(&args[1..]),
        "browser" => match browser_cmd(&rest) {
            Ok(message) => println!("{message}"),
            Err(error) => {
                eprintln!("browser: {error}");
                std::process::exit(1);
            }
        },
        "web" => web_cmd(&args[1..]),
        "help" | "-h" | "--help" => print_help(),
        "--version" | "-V" => print_version(),
        // A leading FLAG is a mistake, not a spell.
        //
        // Every bare word here is a task, deliberately — `kaos fix the parser`
        // should work without a subcommand. But that rule swallowed `--version`
        // too, which opened a rite and put an unrecognised flag in front of a
        // model as though it were an intent: a typo that costs a model call,
        // and on a local 27B one that is minutes of a person watching a header
        // and wondering what it is doing.
        //
        // Nothing that begins with `-` is prose. Refused with the two ways out,
        // because a flag Kaos does not know might still be one the person meant
        // to say out loud.
        flag if flag.starts_with('-') => {
            eprintln!(
                "kaos: unknown flag `{flag}`\n\
                 try `kaos help` for the commands, or `kaos cast {flag}` to say \
                 it to a model on purpose."
            );
            std::process::exit(2);
        }
        other => {
            // Treat any other leading word as the start of a task to cast.
            let task = std::iter::once(other.to_string())
                .chain(args[1..].iter().cloned())
                .collect::<Vec<_>>()
                .join(" ");
            cast(&mut session, &task);
        }
    }
}

fn fail_cli(message: impl std::fmt::Display) -> ! {
    eprintln!("{message}");
    std::process::exit(1)
}

/// Read and change the same persistent settings edited by both frontends.
fn config_cmd(args: &[String]) {
    match args.first().map(String::as_str).unwrap_or("list") {
        "list" => {
            for key in kaos::config::CONFIG_KEYS {
                println!("{key}={}", kaos::config::value(key).unwrap_or_default());
            }
        }
        "path" => println!("{}", kaos::config::path().display()),
        "get" => {
            let Some(key) = args.get(1) else {
                fail_cli("usage: kaos config get KEY");
            };
            if !kaos::config::CONFIG_KEYS.contains(&key.as_str()) {
                fail_cli(format!("unknown Kaos setting: {key}"));
            }
            println!("{}", kaos::config::value(key).unwrap_or_default());
        }
        "set" => {
            let (Some(key), Some(value)) = (args.get(1), args.get(2)) else {
                fail_cli("usage: kaos config set KEY VALUE");
            };
            if args.len() != 3 || !kaos::config::CONFIG_KEYS.contains(&key.as_str()) {
                fail_cli(format!("unknown Kaos setting or invalid value: {key}"));
            }
            let path = kaos::config::set_value(key, value).unwrap_or_else(|e| fail_cli(e));
            sync_live_config_switch(key).unwrap_or_else(|e| fail_cli(e));
            println!("{key}={value}\n{}", path.display());
        }
        "restore" | "defaults" => {
            let path = kaos::config::restore_defaults().unwrap_or_else(|e| fail_cli(e));
            for key in [
                "KAOS_ALLOW_SUDO",
                "KAOS_FULL_MACHINE_ACCESS",
                "KAOS_SEQUENTIAL",
            ] {
                sync_live_config_switch(key).unwrap_or_else(|e| fail_cli(e));
            }
            println!("restored {}", path.display());
        }
        _ => fail_cli("usage: kaos config [list|path|get KEY|set KEY VALUE|restore]"),
    }
}

/// Keep settings that are also live process controls in step with their
/// marker files. A generic config write alone is not enough: an already-open
/// app or background host must observe these choices on its next operation.
fn sync_live_config_switch(key: &str) -> Result<(), String> {
    let on = kaos::config::enabled(key);
    match key {
        "KAOS_ALLOW_SUDO" => kaos_agent::inference::set_multiverse_sudo_allowed(on),
        "KAOS_FULL_MACHINE_ACCESS" => kaos_agent::inference::set_full_machine_access(on),
        "KAOS_SEQUENTIAL" => kaos_agent::inference::set_sequential(on),
        _ => Ok(()),
    }
}

fn theme_cmd(arg: &str) {
    let arg = arg.trim();
    if arg.is_empty() || arg == "status" {
        println!("{}", kaos::theme::mode().name());
        return;
    }
    let Some(mode) = kaos::theme::Mode::parse(arg) else {
        fail_cli("usage: kaos theme [dark|light|status]");
    };
    kaos::theme::set_mode(mode).unwrap_or_else(|e| fail_cli(e));
    println!("theme {}", mode.name());
}

fn persistent_bool_cmd(key: &str, label: &str, arg: &str) {
    let current = kaos::config::enabled(key);
    let enabled = match arg.trim().to_ascii_lowercase().as_str() {
        "" | "status" => {
            println!("{label} {}", if current { "on" } else { "off" });
            return;
        }
        "on" | "yes" | "1" => true,
        "off" | "no" | "0" => false,
        _ => fail_cli(format!("usage: kaos {label} [on|off|status]")),
    };
    kaos::config::set_value(key, if enabled { "1" } else { "0" }).unwrap_or_else(|e| fail_cli(e));
    println!("{label} {}", if enabled { "on" } else { "off" });
}

/// Saved conversation history, without requiring the fullscreen chat browser.
fn sessions_cmd(args: &[String]) {
    let store = kaos::sessions::Store::default_store();
    match args.first().map(String::as_str).unwrap_or("list") {
        "list" => {
            for (index, session) in store.list().iter().enumerate() {
                println!(
                    "{}\t{}\t{}\t{}",
                    index + 1,
                    session.id,
                    session.turns,
                    session.title
                );
            }
        }
        "show" | "export" => {
            let what = args.get(1).map(String::as_str).unwrap_or("");
            let found = store
                .resolve(what)
                .unwrap_or_else(|| fail_cli("no matching session"));
            let session = store.load(&found.id).unwrap_or_else(|e| fail_cli(e));
            for turn in session.turns {
                println!(
                    "{}\t{}",
                    match turn.role {
                        kaos::sessions::Role::User => "user",
                        kaos::sessions::Role::Model => "model",
                    },
                    turn.text
                );
            }
        }
        "delete" | "forget" => {
            let Some(what) = args.get(1) else {
                fail_cli("usage: kaos sessions delete ID");
            };
            let found = store
                .resolve(what)
                .unwrap_or_else(|| fail_cli("no matching session"));
            store.delete(&found.id).unwrap_or_else(|e| fail_cli(e));
            println!("deleted {}", found.id);
        }
        _ => fail_cli("usage: kaos sessions [list|show [N|ID]|delete N|ID]"),
    }
}

/// The Rebis sigil library used by the Visual and terminal explorers.
fn sigils_cmd(args: &[String]) {
    use std::io::IsTerminal;
    let library = kaos::sigils::Library::default_library();
    match args.first().map(String::as_str).unwrap_or("list") {
        "list" | "search" => {
            let query = if args.first().is_some_and(|arg| arg == "search") {
                args.get(1..).unwrap_or_default().join(" ")
            } else {
                String::new()
            };
            for entry in library.search_catalog(&query) {
                println!(
                    "{}\t{}\t{}",
                    entry.name,
                    entry.bytes,
                    if entry.read_only {
                        "read-only"
                    } else {
                        "writable"
                    }
                );
            }
        }
        "show" | "open" => {
            let Some(name) = args.get(1) else {
                fail_cli("usage: kaos sigils show NAME");
            };
            print!(
                "{}",
                library.load_catalog(name).unwrap_or_else(|e| fail_cli(e))
            );
        }
        "save" => {
            let Some(name) = args.get(1) else {
                fail_cli("usage: kaos sigils save NAME [FILE] (or pipe source)");
            };
            let source = if let Some(path) = args.get(2) {
                std::fs::read_to_string(path).unwrap_or_else(|e| fail_cli(e))
            } else if !std::io::stdin().is_terminal() {
                let mut source = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut source)
                    .unwrap_or_else(|e| fail_cli(e));
                source
            } else {
                fail_cli("usage: kaos sigils save NAME FILE (or pipe source)")
            };
            let path = library.save(name, &source).unwrap_or_else(|e| fail_cli(e));
            println!("{}", path.display());
        }
        "delete" | "remove" => {
            let Some(name) = args.get(1) else {
                fail_cli("usage: kaos sigils delete NAME");
            };
            library.delete(name).unwrap_or_else(|e| fail_cli(e));
            println!("deleted {name}");
        }
        _ => fail_cli(
            "usage: kaos sigils [list|search QUERY|show NAME|save NAME [FILE]|delete NAME]",
        ),
    }
}

// ───────────────────────────── the REPL ─────────────────────────────

fn repl() {
    let mut session = Session::new();
    banner(&session);
    // Plain line input (std-only). The fullscreen TUI is the interactive front door;
    // this REPL serves pipes, CI, and --no-default-features builds.
    let mut input = kaos::input::Prompt::new();
    loop {
        match input.read(&prompt()) {
            kaos::input::Line::Eof => {
                println!("\n{}", ash("the temple closes. \u{25cf}"));
                break;
            }
            kaos::input::Line::Text(line) => {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                if !dispatch(&mut session, line) {
                    break;
                }
            }
        }
    }
}

/// Run one REPL line. Returns false to quit.
fn dispatch(session: &mut Session, line: &str) -> bool {
    if let Some(rest) = line.strip_prefix('/') {
        let mut it = rest.splitn(2, char::is_whitespace);
        let cmd = it.next().unwrap_or("");
        let arg = it.next().unwrap_or("").trim();
        match cmd {
            "help" | "?" => print_help(),
            "cast" | "summon" => cast(session, arg),
            "attach" | "file" => attach_cmd(session, arg),
            "auth" | "login" => auth_cmd(arg),
            "scry" => scry(arg),
            "roster" | "pact" => print_roster(&session.pact),
            "conclave" => {
                let _ = conclave(session, arg);
            }
            "rebis" => rebis_screen(arg),
            // Legacy evaluator compatibility; Rebis is the user-facing language.
            "myth" => myth_screen(session),
            "egregore" | "mind" => print_egregore(&session.pact),
            "forge" | "solve" => forge_cmd(arg),
            "code" | "conduct" => code_cmd(session, arg),
            "models" | "minds" => models_cmd(session, arg),
            "browser" => match browser_cmd(arg) {
                Ok(message) => println!("{message}"),
                Err(error) => eprintln!("browser: {error}"),
            },
            "model" | "backend" | "bind" => model_cmd(session, arg),
            "think" => think_cmd(arg),
            "banish" => banish_session(session),
            "rays" | "magics" => print_rays(),
            "quit" | "exit" | "q" => return false,
            "" => println!(
                "{}",
                ash("speak a command after the slash; /help lists them.")
            ),
            other => println!(
                "{}",
                ash(&format!(
                    "no rite named /{other}. /help lists the grimoire."
                ))
            ),
        }
    } else {
        // Drag-and-drop: a line that is only file path(s) attaches them.
        let dropped = dropped_paths(line);
        if !dropped.is_empty() {
            for p in dropped {
                attach_cmd(session, &p);
            }
        } else {
            // A bare line is an INTENT for the agent — it works the current
            // directory with real tools, and is literal chat text, never
            // `/code` grammar. `/cast` remains for the one-shot.
            code_task(session, line, true);
        }
    }
    true
}

/// Manage the Chromium installation from scripts and the plain terminal REPL.
///
/// The fullscreen TUI has the same verbs in its slash-command dispatcher. This
/// path deliberately returns errors so one-shot shell use receives a non-zero
/// exit status instead of printing a failure that automation cannot detect.
#[cfg(feature = "browser")]
fn browser_cmd(arg: &str) -> Result<String, String> {
    let words = arg.split_whitespace().collect::<Vec<_>>();
    let verb = words.first().copied().unwrap_or("status");
    if words.len() > 1 {
        return Err("usage: kaos browser [install|uninstall|status|watch|headless]".to_string());
    }
    match verb {
        "install" | "download" => {
            let path = kaos_browser::provision::ensure(
                kaos_browser::chromium::Build::Full,
                kaos_browser::CHROMIUM_VERSION,
                |step| eprintln!("{step}"),
            )
            .map_err(|error| error.to_string())?;
            Ok(format!("Chromium ready at {}", path.display()))
        }
        "uninstall" | "remove" => {
            kaos_browser::provision::remove(kaos_browser::CHROMIUM_VERSION)
                .map_err(|error| error.to_string())?;
            Ok("Kaos Chromium uninstalled; browser tools will use HTTP until it is installed again"
                .to_string())
        }
        "status" => Ok(kaos_agent::browsing::status()),
        "watch" | "visible" => set_browser_visibility(true),
        "headless" | "hidden" => set_browser_visibility(false),
        other => Err(format!(
            "unknown command {other:?}; use install, uninstall, status, watch, or headless"
        )),
    }
}

#[cfg(feature = "browser")]
fn set_browser_visibility(visible: bool) -> Result<String, String> {
    let value = kaos_browser::config::export(visible);
    kaos_core::config::set_value(kaos_browser::visibility::VISIBLE_ENV, value)
        .map_err(|error| error.to_string())?;
    std::env::set_var(kaos_browser::visibility::VISIBLE_ENV, value);
    Ok(if visible {
        "browser visibility: watched".to_string()
    } else {
        "browser visibility: headless".to_string()
    })
}

#[cfg(not(feature = "browser"))]
fn browser_cmd(_arg: &str) -> Result<String, String> {
    Err("this Kaos binary was built without the `browser` feature".to_string())
}

#[cfg(feature = "browser")]
fn web_cmd(args: &[String]) {
    let verb = args.first().map(String::as_str).unwrap_or("status");
    let input = args.get(1..).unwrap_or_default().join(" ");
    let answer = match verb {
        "status" if input.is_empty() => kaos_agent::browsing::status(),
        "read" if !input.is_empty() => kaos_agent::browsing::read(&input),
        "search" if !input.is_empty() => kaos_agent::browsing::search(&input, 8),
        "crawl" if !input.is_empty() => kaos_agent::browsing::crawl(&[input], "origin", 25, 2),
        _ => fail_cli("usage: kaos web [status|read URL|search QUERY|crawl URL]"),
    };
    println!("{answer}");
}

#[cfg(not(feature = "browser"))]
fn web_cmd(_args: &[String]) {
    fail_cli("this Kaos binary was built without the `browser` feature")
}

// ──────────────────────────── commands ─────────────────────────────

/// /cast — perform the Great Work on a task. Simulated by default; with the claude
/// backend, fires the charged sigil at a real adept.
fn cast(session: &mut Session, task: &str) {
    if task.is_empty() {
        println!(
            "{}",
            ash("name the intent. \u{25cf} /cast fix the deadlock in the worker pool")
        );
        return;
    }
    if session.model.kind == Kind::Simulated {
        let rite = perform(&mut session.pact, task, Levers::full(), &mut session.rng);
        render_rite(&rite);
    } else {
        cast_live(session, task);
    }
}

/// The live rite: sigilize, route to an adept, and fire the charged intent at the
/// summoned mind. The verbose statement of intent is *banished* — only the
/// compressed charge is sent.
fn cast_live(session: &mut Session, task: &str) {
    let ray = Ray::classify(task);
    let sigil = Sigil::construct(&statement_of_intent(task));
    let idx = session.pact.route(ray);
    let adept = &session.pact.members[idx];

    println!();
    println!("{}", rule(60));
    println!(
        "  {} {}  {}",
        bold(GREEN(), "RITE"),
        bone(task),
        dim(ASH(), &format!("[{}]", session.model.label())),
    );
    render_sigil_block(&sigil, ray);
    println!(
        "  {} {} {} {}",
        ash("bound to"),
        bold(ray.rgb(), &adept.name),
        dim(ASH(), adept.grade.degree()),
        dim(ASH(), &format!("({} ray)", ray.name())),
    );
    println!(
        "  {} {}",
        ash("charge \u{2192}"),
        bone(&sigil.charged_intent)
    );
    println!("{}", rule(60));

    let system = adept_system_prompt(&adept.name, ray.name(), ray.sphere());
    let user = format!("{}{}", attachment_block(session), sigil.charged_intent);
    match session.model.complete(
        &system,
        &user,
        std::time::Duration::from_secs(call_timeout_s()),
    ) {
        Ok(reply) => {
            println!("{reply}");
            // No gate, no Weighing, no elevation: a reply that merely *arrived* was
            // not weighed true — there is no verifier here to judge the work. Grades
            // and the egregore move only where a verdict exists (the simulated rite,
            // whose equation decides, or a gated conclave). Anything else would let
            // transport success masquerade as competence.
        }
        Err(e) => {
            println!(
                "{}",
                fg(
                    GREEN(),
                    &format!("\u{25cf} the charge fizzles \u{2014} {e}")
                )
            );
        }
    }
}

/// /scry — dry-run a task: classify the ray, construct the sigil, and show the
/// equation that *would* be assembled — without charging. Pure inspection.
fn scry(task: &str) {
    if task.is_empty() {
        println!("{}", ash("scry what? /scry optimize the query planner"));
        return;
    }
    let ray = Ray::classify(task);
    let sigil = Sigil::construct(&statement_of_intent(task));

    // Assemble the equation against the fittest adept, with no egregore, fresh R.
    let pact = Pact::convene();
    let idx = pact.route(ray);
    let mut rng = Rng::new(sigil.signature);
    let (eq, current) = assemble(
        &pact.members[idx],
        sigil.awareness(),
        ray,
        0.0,
        0.10,
        &mut rng,
    );

    println!();
    println!("{}", rule(60));
    println!("  {} {}", bold(GREEN(), "SCRY"), bone(task));
    render_sigil_block(&sigil, ray);
    println!(
        "  {} {} {}",
        ash("fittest adept"),
        bold(ray.rgb(), &pact.members[idx].name),
        dim(
            ASH(),
            &format!(
                "{} {}",
                pact.members[idx].grade.degree(),
                pact.members[idx].grade.title()
            )
        ),
    );
    render_equation(&eq, current);
    let m = eq.magic_factor();
    println!(
        "  {} {}",
        ash("forecast M (cold, no shared mind):"),
        bold(GREEN(), &format!("{:.1}%", m * 100.0)),
    );

    // The divination proper: the SECOND equation, Pm = P + (1−P)·M^(1/P), read as
    // a spending guide. P is the chance the work lands by one ungated charge; the
    // mid-band law says where a conclave pays and where it is waste. A scry cannot
    // know P — it names the band, honestly, and leaves the estimate to the operator.
    println!();
    println!(
        "  {}",
        ash("the second equation \u{2014} what this M buys at each base chance P:")
    );
    for p in [0.1_f64, 0.3, 0.5, 0.7, 0.9] {
        let pm = kaos::equation::probability_shift(p, m);
        let gain = kaos::equation::lift(p, m);
        let bar = "\u{2588}".repeat((gain * 40.0).round() as usize);
        println!(
            "    {}  {} {}  {}",
            dim(ASH(), &format!("P={p:.1}")),
            ash(&format!("\u{2192} Pm={pm:.2}")),
            fg(GREEN(), &bar),
            dim(ASH(), &format!("(+{gain:.2})")),
        );
    }
    println!(
        "  {}",
        dim(
            ASH(),
            "the lift peaks mid-band. reading: if one shot usually lands, cast alone;"
        )
    );
    println!("  {}", dim(ASH(), "if it sometimes lands, convene a gated conclave (/code xK \u{2026} -- <tests>) \u{2014}"));
    println!(
        "  {}",
        dim(
            ASH(),
            "the quorum adjourns when settled; if it never lands, no k rescues it: reframe."
        )
    );
    println!(
        "{}",
        dim(
            ASH(),
            "  (no charge fired — scrying only. /cast to perform the work.)"
        )
    );
    println!("{}", rule(60));
}

/// `/auth` — provider credentials, stored 0600 in ~/.config/kaos/credentials and
/// loaded at startup. No args: status. `<provider> <key>`: store. `forget <p>`:
/// clear. `claude`: the subscription CLI needs a login, not a key.
fn auth_cmd(arg: &str) {
    let arg = arg.trim();
    let mut it = arg.splitn(2, char::is_whitespace);
    let first = it.next().unwrap_or("").trim();
    let second = it.next().unwrap_or("").trim();

    // There is no login path any more: every hosted mind is reached with a key
    // stored here. A person who types the old names gets told where the key
    // goes rather than being sent to a `login` command Kaos no longer uses.
    let retired = match first.to_lowercase().as_str() {
        "claude" | "claude-cli" | "cli" | "codex" | "codex-cli" => Some((
            "plan logins are gone",
            "Kaos reaches Claude and OpenAI with API keys now, not a CLI login.",
            "/auth anthropic <ANTHROPIC_API_KEY>",
            "or /auth openai <OPENAI_API_KEY>; an OpenRouter key reaches both hosted by many vendors.",
        )),
        _ => None,
    };
    if let Some((title, what, login, strips)) = retired {
        println!();
        println!("  {}", bold(GREEN(), &format!("auth \u{2014} {title}")));
        println!("  {}", ash(what));
        println!("  {} {}", dim(ASH(), "log in:"), bone(login));
        println!("  {}", ash(strips));
        return;
    }

    if first.eq_ignore_ascii_case("forget") || first.eq_ignore_ascii_case("logout") {
        match kaos::auth::forget(second) {
            Ok(var) => println!(
                "  {} {}",
                fg(CALM(), "\u{25cf} forgot"),
                ash(&format!("{var} cleared from store and env"))
            ),
            Err(e) => println!("  {} {}", fg(GREEN(), "\u{25cf}"), ash(&e.to_string())),
        }
        return;
    }

    // `<provider> <key>` → store it (persisted + live this session).
    if !first.is_empty() && !second.is_empty() {
        match kaos::auth::store(first, second) {
            Ok((var, path)) => {
                println!(
                    "  {} {}",
                    bold(CALM(), "\u{25c9} stored"),
                    ash(&format!("{var} saved to {}", path.display()))
                );
                println!(
                    "  {}",
                    dim(
                        ASH(),
                        "it is live now and loads automatically next session."
                    )
                );
            }
            Err(e) => println!("  {} {}", fg(GREEN(), "\u{25cf}"), ash(&e.to_string())),
        }
        return;
    }

    // `<provider>` alone → show how to set it.
    if !first.is_empty() {
        match kaos::auth::var_for(first) {
            Some(var) => println!(
                "  {} {}",
                ash(&format!("give {first} a key:")),
                bone(&format!("/auth {first} <{var}>"))
            ),
            None => println!(
                "  {} {}",
                fg(GREEN(), "\u{25cf}"),
                ash(&format!(
                    "unknown provider '{first}' \u{2014} openrouter | openai | anthropic"
                ))
            ),
        }
        return;
    }

    // No args → the status board.
    println!();
    println!("  {}", bold(GREEN(), "AUTH \u{2014} provider credentials"));
    println!("{}", rule(64));
    for (name, var, live, saved) in kaos::auth::status() {
        let mark = if live {
            fg(CALM(), "\u{25cf} set  ")
        } else {
            dim(ASH(), "\u{25cb} unset")
        };
        let src = if saved {
            "(stored)"
        } else if live {
            "(env)"
        } else {
            ""
        };
        println!(
            "    {name:<11} {}  {}  {}",
            mark,
            dim(ASH(), var),
            dim(ASH(), src)
        );
    }
    println!("{}", rule(64));
    println!(
        "  {} {}",
        dim(ASH(), "set:   "),
        bone("/auth openrouter sk-or-...")
    );
    println!(
        "  {} {}",
        dim(ASH(), "clear: "),
        bone("/auth forget openrouter")
    );
}

/// /conclave <task> — run the default myth (a voted best-of-k) on the bound
/// mind. Override the myth with `KAOS_MYTH="(gather vote (spread 8 fire))"`.
fn conclave(session: &Session, task: &str) -> Option<Outcome> {
    if task.is_empty() {
        println!(
            "{}",
            ash("conclave for what? /conclave what is 12! mod 1000")
        );
        return None;
    }
    let ray = Ray::classify(task);
    println!();
    println!(
        "  {} {} {}",
        bold(GREEN(), "CONCLAVE"),
        ash("for the"),
        bold(ray.rgb(), &format!("{} ray", ray.name())),
    );
    if session.model.kind == Kind::Simulated {
        println!("  {}", ash("bind a live mind with /model to run."));
        return None;
    }
    let k = kaos::config::setting("KAOS_K")
        .map(Some)
        .unwrap_or_default()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5usize)
        .max(1);
    // With nothing configured, compose the default at `KAOS_K`'s width. Written
    // out rather than spelled `(spread k …)`, because the price of a Rebis
    // program is meant to be countable by reading it.
    let sexpr = setting("KAOS_MYTH").unwrap_or_else(|| {
        let branches = vec!["($ task)"; k].join(" ");
        format!("(= task (&) ([vote] {branches}))")
    });
    run_myth(session, &sexpr, task)
}

/// Run a composition on the bound mind, printing it and the collapsed verdict.
/// Shared by `/conclave` and `/myth`.
///
/// `sexpr` is a **Rebis program**. The older myth syntax is still accepted for
/// one release: it is recognised by its own grammar — five closed forms, none of
/// which is a Rebis operator — translated on read, and the replacement is
/// printed so the value in a user's config can be updated once and forgotten.
fn run_myth(session: &Session, sexpr: &str, task: &str) -> Option<Outcome> {
    // Myth first, because its grammar is the closed one: `fire`, `ask`,
    // `spread`, `gather`, `pipe` and nothing else. Anything it refuses is
    // Rebis's, which is the right way round — Rebis would happily PARSE
    // `(gather vote …)` as a call to an undefined macro and only fail at
    // runtime, so it cannot be the discriminator.
    if let Ok(node) = kaos::myth::parse(sexpr) {
        match kaos::myth::to_rebis(&node) {
            Ok((replacement, losses)) => {
                println!(
                    "  {} {}",
                    fg(
                        GREEN(),
                        "\u{25cf} myth syntax is going away \u{2014} write:"
                    ),
                    bone(&replacement)
                );
                for loss in &losses.0 {
                    println!("  {}", ash(&format!("\u{00b7} {loss}")));
                }
                return run_rebis_composition(session, &replacement, task);
            }
            Err(why) => {
                println!("  {} {}", fg(GREEN(), "\u{25cf} myth:"), ash(&why));
                return None;
            }
        }
    }
    run_rebis_composition(session, sexpr, task)
}

/// Run a Rebis composition as a conclave: `(&)` obtains the task, the leaves
/// fire it, and the mediators Kaos claims decide.
fn run_rebis_composition(session: &Session, source: &str, task: &str) -> Option<Outcome> {
    let expr = match rebis_lang::parse(source) {
        Ok(expr) => expr,
        Err(error) => {
            println!(
                "  {} {}",
                fg(GREEN(), "\u{25cf} rebis:"),
                ash(&error.to_string())
            );
            return None;
        }
    };
    if let Err(error) = session.model.readiness() {
        println!(
            "  {} {}",
            fg(RED(), "\u{25cf} the mind is unreachable \u{2014}"),
            ash(&error)
        );
        return None;
    }
    println!("{}", rule(64));
    println!("  {}  {}", bold(GREEN(), "conclave"), dim(ASH(), source));
    let task = format!("{}{}", attachment_block(session), task);

    let allow_tools = kaos::config::enabled("KAOS_ALLOW_TOOLS");
    let gate = setting("KAOS_GATE").unwrap_or_default();
    let gate_timeout = std::time::Duration::from_secs(
        setting("KAOS_GATE_TIMEOUT_S")
            .and_then(|value| value.parse().ok())
            .unwrap_or(120),
    );

    // `KAOS_AGENTIC` decides what a leaf IS. Answering and acting are the same
    // program with a different seam under it — which is the point of the graph
    // being a language and the leaf being a trait, and the reason this dispatch
    // is four lines rather than a second evaluator.
    if kaos::config::enabled("KAOS_AGENTIC") {
        let root = kaos::config::setting("KAOS_ARENA").unwrap_or_else(|| ".".to_string());
        let cast = kaos::solve::AgentCast {
            spec: &session.model,
            timeout: std::time::Duration::from_secs(call_timeout_s()),
            root: root.clone().into(),
            max_steps: max_steps(),
            bash_timeout_s: setting("KAOS_BASH_TIMEOUT_S")
                .and_then(|value| value.parse().ok())
                .unwrap_or(600),
            gate_timeout_s: gate_timeout.as_secs(),
        };
        println!(
            "  {}  {}",
            dim(ASH(), "agentic"),
            dim(ASH(), &format!("leaves act in copies of {root}"))
        );
        // Cost exposure up front — an agentic leaf is a whole session, not one
        // call, and the branch count is the one number a reader can get off the
        // page. Multiplying it by the step budget is the honest upper bound.
        let leaves = kaos::cost::firings(&expr);
        let steps = max_steps();
        println!(
            "  {}  {}",
            fg(RED(), "\u{26a0} cost"),
            ash(&format!(
                "up to {leaves} sessions \u{00d7} {steps} steps = ~{} model calls on {}. ^C to abort.",
                leaves * steps,
                session.model.label(),
            )),
        );
        // An agentic branch returns the patchset it produced, not text, so the
        // gate has to re-apply it rather than grep it.
        let mut mediators =
            kaos_agent::gate::Mediators::standard(gate.clone(), gate_timeout, allow_tools);
        mediators.claim(Box::new(kaos::solve::CastCheck {
            cast: &cast,
            command: gate,
            authorised: allow_tools,
        }));
        let conclave = kaos::solve::RebisConclave::new(&cast, mediators);
        return Some(finish_conclave(&expr, &conclave, task));
    }

    let cast = kaos::solve::ChatCast {
        spec: &session.model,
        timeout: std::time::Duration::from_secs(call_timeout_s()),
    };
    let conclave = kaos::solve::RebisConclave::new(
        &cast,
        kaos_agent::gate::Mediators::standard(gate, gate_timeout, allow_tools),
    );
    Some(finish_conclave(&expr, &conclave, task))
}

/// Run a prepared conclave and report its one outcome of three.
fn finish_conclave<C: kaos::myth::Cast>(
    expr: &rebis_lang::Expr,
    conclave: &kaos::solve::RebisConclave<'_, C>,
    task: String,
) -> Outcome {
    let mut record = rebis_lang::Record::from_texts::<&str>(&[]);
    let result = rebis_lang::orchestrate_with_inlet(
        expr,
        &mut record,
        conclave,
        &SigilModules::user(
            std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")),
        ),
        &kaos::solve::TaskInlet(task),
        // The standard budgets: a conclave is a written program and its price is
        // on the page, so nothing here needs the hosted run's renewable slice.
        rebis_lang::RuntimeLimits::standard()
            .with_context_visits(kaos_core::chat::context_visit_limit()),
        &mut |_| {},
    );
    for diagnostic in &result.diagnostics {
        println!(
            "  {} {}",
            fg(RED(), "\u{25cf}"),
            ash(&diagnostic.to_string())
        );
    }
    // Three outcomes, not two. A gate that refused is not the same event as a
    // model that never answered, and reporting them alike is exactly what this
    // exists to stop — see `kaos_core::outcome` and `docs/EDGE.md`.
    let gate = setting("KAOS_GATE").unwrap_or_default();
    let outcome = kaos_core::outcome::of_run(&result, &gate);
    match &outcome {
        Outcome::Shipped { answer, gate } => {
            println!(
                "  {} {}",
                bold(CALM(), "\u{25c9} verdict"),
                bone(&kaos::solve::render_verdict(answer))
            );
            println!("  {}", ash(&gate.summary()));
        }
        // The work is shown, because a person deciding what to do next needs to
        // see it. It is shown UNDER the abstention rather than as the answer,
        // which is the difference between reporting an attempt and shipping one.
        Outcome::Abstained { work, why } => {
            println!(
                "  {}  {}",
                fg(RED(), "\u{25cf} abstained"),
                ash(&format!("{why} \u{00b7} {} firings", conclave.firings()))
            );
            if !work.trim().is_empty() {
                println!("  {}", dim(ASH(), "what it produced, unverified:"));
                for line in kaos::solve::render_verdict(work).lines() {
                    println!("  {}", dim(ASH(), line));
                }
            }
        }
        Outcome::Failed { error } => println!(
            "  {}  {}",
            fg(RED(), "\u{25cf} no verdict"),
            ash(&format!("{error} \u{00b7} {} firings", conclave.firings()))
        ),
    }
    println!("{}", rule(64));
    outcome
}

/// Apply a one-shot conclave outcome without terminating the interactive REPL,
/// whose caller deliberately ignores this return value.
fn exit_for_outcome(outcome: &Outcome) {
    let code = outcome.exit_code();
    if code != 0 {
        std::process::exit(code);
    }
}

/// Open KAOS's Rebis model-interface workspace. In a terminal this is the native
/// Vim-like editor and live graph view; through a pipe it emits the compiled graph
/// as Graphviz so scripts can consume the same lowering.
fn rebis_screen(arg: &str) {
    #[cfg(feature = "tui")]
    {
        use std::io::IsTerminal;
        if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
            let path = (!arg.trim().is_empty()).then_some(arg.trim());
            if let Err(error) = kaos::tui::run_rebis(path) {
                eprintln!("rebis workspace: {error}");
            }
            return;
        }

        if arg.trim().is_empty() {
            println!("Kaos");
            return;
        }
        let source = if std::path::Path::new(arg.trim()).is_file() {
            match std::fs::read_to_string(arg.trim()) {
                Ok(source) => source,
                Err(error) => {
                    eprintln!("rebis: could not read {}: {error}", arg.trim());
                    return;
                }
            }
        } else {
            arg.trim().to_string()
        };
        match rebis_lang::parse(&source) {
            Ok(expr) => print!("{}", rebis_lang::tree(&expr)),
            Err(error) => eprintln!("rebis: {error}"),
        }
    }
    #[cfg(not(feature = "tui"))]
    {
        let _ = arg;
        eprintln!("rebis workspace requires the default `tui` feature");
    }
}

/// `/myth` — legacy compatibility for the original composition evaluator.
/// Rebis is the user-facing model-interface language and workspace.
fn myth_screen(session: &Session) {
    print!("\x1b[2J\x1b[H"); // clear + home
    let _ = io::stdout().flush();
    println!();
    println!("  {}", bold(GREEN(), "THE MYTH \u{2014} weave a myth"));
    println!("{}", rule(64));
    println!(
        "  {}",
        dim(
            ASH(),
            "a myth is an S-expression graph — a layer over kaos:"
        )
    );
    println!(
        "    {}  {}",
        bold(PURPLE(), "fire         "),
        ash("one model call")
    );
    println!(
        "    {}  {}",
        bold(PURPLE(), "(ask \"role\")  "),
        ash("a call with an instruction   (a stage's job)")
    );
    println!(
        "    {}  {}",
        bold(PURPLE(), "(spread N X) "),
        ash("run X, N ways   (diverge)")
    );
    println!(
        "    {}  {}",
        bold(PURPLE(), "(gather G X) "),
        ash("collapse X via gate G   (converge)")
    );
    println!(
        "    {}  {}",
        bold(PURPLE(), "(pipe A B …) "),
        ash("each stage's answer feeds the next   (sequence)")
    );
    println!(
        "    {}  {}",
        dim(ASH(), "G ="),
        dim(ASH(), "vote  |  first  |  (check \"shell-cmd\")")
    );
    println!("  {}", dim(ASH(), "e.g.  (gather vote (spread 5 fire))"));
    println!(
        "  {}",
        dim(
            ASH(),
            "      (pipe (ask \"Propose a fix\") (ask \"Critique it\") (ask \"Write final code\"))"
        )
    );
    println!("{}", rule(64));
    if session.model.kind == Kind::Simulated {
        println!("  {}", ash("bind a live mind with /model to run a myth."));
        return;
    }
    let mut input = kaos::input::Prompt::new();
    let sexpr = loop {
        match input.read(&format!("  {} ", fg(GREEN(), "myth \u{25b8}"))) {
            kaos::input::Line::Eof => return,
            kaos::input::Line::Text(t) if t.trim().is_empty() => return,
            kaos::input::Line::Text(t) => match kaos::myth::parse(t.trim()) {
                Ok(_) => break t.trim().to_string(),
                Err(e) => println!("  {} {}", fg(GREEN(), "\u{25cf}"), ash(&e)),
            },
        }
    };
    match input.read(&format!("  {} ", fg(GREEN(), "task \u{25b8}"))) {
        kaos::input::Line::Text(t) if !t.trim().is_empty() => {
            let _ = run_myth(session, &sexpr, t.trim());
        }
        _ => {}
    }
}

/// /roster — the full Pact, by grade.
fn print_roster(pact: &Pact) {
    println!();
    println!("  {}", bold(GREEN(), "THE PACT"));
    println!("{}", rule(60));
    for (n, line) in pact.roster().iter().enumerate() {
        let colour = if n == 0 { GREEN() } else { ASH() };
        println!("  {}", fg(colour, line));
    }
    println!("{}", rule(60));
    println!(
        "  {}",
        dim(
            ASH(),
            &format!(
                "egregore awakeness: {:.0}%",
                pact.egregore.awakeness() * 100.0
            )
        ),
    );
}

/// /egregore — the shared mind: its awakeness and its recent distilled lessons.
fn print_egregore(pact: &Pact) {
    println!();
    println!(
        "  {}",
        bold(GREEN(), "THE EGREGORE \u{2014} the Pact's shared mind")
    );
    println!(
        "  {} {}",
        ash("awakeness"),
        bold(
            GREEN(),
            &format!("{:.0}%", pact.egregore.awakeness() * 100.0)
        ),
    );
    if pact.egregore.ledger.is_empty() {
        println!(
            "  {}",
            dim(
                ASH(),
                "(no lessons yet — cast some rites to feed the mind.)"
            )
        );
    } else {
        for line in pact.egregore.ledger.iter().rev().take(12) {
            println!("    {}", ash(line));
        }
    }
}

/// /code — a REAL tool-using agentic loop. The adept reads, edits, and runs commands
/// in a target directory until the task is done.
///
/// Usage: `code [dir] [xK] <task…> [-- <verify cmd> | -- none]`
///   - `dir` defaults to the current directory.
///   - With no `xK`, the app sizes the working ITSELF: the project's own test
///     command is divined (tests.py, pytest, cargo, npm, make — override with
///     `-- <cmd>`, opt out with `-- none`) and the ADAPTIVE quorum runs — one
///     attempt first, growing (max 4) only while the Weighing keeps failing,
///     each retry carrying the gate's verdict. No gate → a single adept.
///   - `xK` (e.g. `x5`) overrides: a fixed conclave of K adepts in isolated
///     copies, verified best-of-k, consensus diff ships.
///
/// Per-call HTTP timeout for API minds (`KAOS_TIMEOUT_S`, default 180 — three
/// minutes). Two minutes was set when a completion meant a paragraph; a
/// repo-scale write, a reasoning model thinking before it answers, or a slow
/// remote server all pass it, and a timeout with `stream: false` loses the
/// whole generation rather than truncating it.
fn call_timeout_s() -> u64 {
    kaos::config::setting("KAOS_TIMEOUT_S")
        .map(Some)
        .unwrap_or_default()
        .and_then(|v| v.parse().ok())
        .unwrap_or(180)
}

/// A bare chat message starts a complete tool-using coding session. Keep its
/// model turns independently configurable from short, one-shot completions;
/// older configs without the dedicated key retain their former 180s floor.
fn chat_timeout_s() -> u64 {
    // One helper for the front end and every server-side site alike; see
    // kaos-core::config::chat_timeout_s for the ladder and its history.
    kaos_core::config::chat_timeout_s()
}

/// Rebis model calls have their own timeout. Normal mode makes one direct call
/// per prompt; chaos mode may use the whole allowance for a multi-step agent.
/// How long to allow one Rebis turn, given the prompt it carries.
///
/// A fixed number cannot be right for both ends of this surface. A one-line
/// node answers in seconds; a self-improving program hands the model a
/// repository, a backtest and its own source, and legitimately spends half an
/// hour on one turn. Ten minutes killed the second while being far more than
/// the first ever needs — and with `stream: false` a timeout loses the whole
/// generation, so the cost of being wrong is every token already paid for.
///
/// So it scales with the prompt. The arithmetic is deliberately coarse:
///
///   - ~4 characters per token, the usual rough conversion.
///   - Prompt evaluation is fast — thousands of tokens per second — but not
///     free, so it contributes a small term.
///   - Generation is the slow part. Measured on this setup: **22 tokens per
///     second** on a remote 35B model. The answer is allowed to be as long as
///     the prompt, which is generous for a summary and about right for a
///     rewrite.
///
/// An explicit `KAOS_REBIS_TIMEOUT_S` still wins outright: a number someone
/// chose is a decision, not a default to be second-guessed.
fn rebis_timeout_for(prompt_chars: usize, think: kaos::think::Think, tools: bool) -> u64 {
    turn_timeout_for("KAOS_REBIS_TIMEOUT_S", prompt_chars, think, tools)
}

/// The same budget for a chat turn.
///
/// A chat that fetches a page and reasons over it with tools is the same shape
/// of work as a Rebis node doing so, and a flat number served it just as badly
/// — "hello" and a research turn were given identical time. Its own key still
/// pins it.
fn chat_timeout_for(prompt_chars: usize, think: kaos::think::Think, tools: bool) -> u64 {
    turn_timeout_for("KAOS_CHAT_TIMEOUT_S", prompt_chars, think, tools)
}

/// How long to allow one model turn, given the work it carries.
fn turn_timeout_for(key: &str, prompt_chars: usize, think: kaos::think::Think, tools: bool) -> u64 {
    if let Some(explicit) = kaos_core::config::positive_number(key) {
        return explicit;
    }
    const CHARS_PER_TOKEN: usize = 4;
    const GENERATED_PER_SECOND: usize = 22;
    const PROMPT_PER_SECOND: usize = 400;
    // Floor: below this the model's own latency dominates and the estimate is
    // noise. There is no default ceiling; transient retries climb again.
    const FLOOR_S: u64 = 180;

    let tokens = prompt_chars / CHARS_PER_TOKEN;
    let reading = tokens / PROMPT_PER_SECOND;
    let writing = tokens / GENERATED_PER_SECOND;
    // Doubled: the estimate is a rate on one machine, and being early is the
    // expensive direction.
    let mut estimate = ((reading + writing) * 2) as u64;
    // The floor rides the same Fibonacci ladder the context window does.
    //
    // What this estimate never counted is the LOAD. A turn's wall clock is not
    // only reading and writing: if the requested window differs from the one
    // ollama has resident, the model is read from disk and its KV cache
    // allocated before a single token is generated — and that cache is sized by
    // the window. So the two quantities are one quantity, and giving a 500K-rung
    // turn the same 600 seconds as an 8K one is asking it to fail at one end.
    //
    // Measured on this hardware, that failure is not hypothetical: a reload of a
    // model too large for the card took past ten minutes, the turn timed out,
    // and a timed-out turn returns NOTHING — which `m-do` in rebis-money
    // documents as contagious and uncatchable. The run died some distance from
    // the reload that killed it.
    //
    // Proportional to the rung rather than a second curve of its own, so the
    // window and the time allowed to fill it cannot drift apart: at the 8192
    // floor this is exactly the old 600s, and each rung above it is φ more.
    //
    // The CEILING rides it too, and that half matters more than the floor. A
    // flat hour was written when a prompt was a question; it is the wrong wall
    // for a turn holding a quarter-million tokens on a local card, where an
    // hour is a plausible honest duration rather than evidence of a wedge. With
    // only the floor scaling, a large-context turn was handed a bigger minimum
    // and the same maximum — the two would have met, and every turn past the
    // middle rungs would have run to exactly one hour and been killed.
    //
    // Capped all the same. "Wedged, not slow" is still a real distinction and
    // something has to make it: past this a turn has stopped being slow in any
    // way waiting longer would resolve, and the restart-in-place path recovers
    // the run more cheaply than another three hours of silence would.
    let rung_scale = (kaos::backend::context_rung(prompt_chars)
        / kaos::backend::CONTEXT_FLOOR.max(1))
    .max(1) as u64;
    let mut floor = FLOOR_S.saturating_mul(rung_scale);
    // The floor moves with the stance too, on top of the rung above.
    // Multiplying only the estimate was wrong: a short prompt estimates near
    // zero, so `0 * 3 * 2` is still zero and the floor decided every agentic
    // turn. But the work in such a turn is not in its prompt — it is in the
    // loop the stance implies, and a turn with tools and thinking is long
    // precisely when it starts from little.

    // The stance changes the work, not just the prompt. These are the same
    // measurement in each case: how many more tokens pass before the turn is
    // done. They multiply because they compound — a thinking model inside the
    // chaos pipeline reasoning between tool calls does all three.
    // A reasoning model spends its budget deliberating before it writes, and
    // that monologue is generated at the same rate as the answer. The factor
    // scales with the level asked for, because `max` on a slow local model is
    // not `low` — and it is never smaller than the two a plain `think: true`
    // always got, since tightening a budget times out turns that currently
    // finish.
    if think.enabled() {
        let effort = think.work_multiplier();
        estimate = estimate.saturating_mul(effort);
        floor = floor.saturating_mul(effort);
    }
    if tools {
        // Each tool call is another round trip whose output folds back into
        // the next prompt, so an authorised turn is several turns wearing one
        // timeout.
        estimate = estimate.saturating_mul(2);
        floor = floor.saturating_mul(2);
    }
    if kaos_core::chaos::enabled() {
        // Chaos composes a program first, then runs it — every node inside
        // getting the full pipeline. The composition alone is a model call
        // this budget must also cover.
        estimate = estimate.saturating_mul(2);
        floor = floor.saturating_mul(2);
    }
    estimate.max(floor)
}

#[cfg(test)]
mod timeout_ladder_tests {
    use super::*;

    /// A turn carrying more context is allowed longer, in the steps the window
    /// grows by.
    ///
    /// The two are one quantity: the window decides how large a KV cache must
    /// be allocated if the model has to load, and how many tokens are read
    /// before the first is written. Sizing them on separate curves is how a
    /// turn ends up with room it cannot use in time it does not have.
    #[test]
    fn the_allowance_climbs_with_the_context_rung() {
        let small = turn_timeout_for("KAOS_UNSET_TIMEOUT", 2_000, kaos::think::Think::Off, false);
        let large = turn_timeout_for(
            "KAOS_UNSET_TIMEOUT",
            200_000,
            kaos::think::Think::Off,
            false,
        );
        assert!(
            large > small,
            "a turn holding 200k chars got no more time than one holding 2k: {large} vs {small}"
        );
    }

    /// A conversation has one mode, and this is the test that says so.
    ///
    /// It replaces two that encoded the opposite: one checked that unticking
    /// chaos made the next message direct, the other that a bare task took
    /// the stance from `KAOS_CHAOS`. Both described a dial that no longer
    /// exists on this surface. Deleting them without leaving something behind
    /// would lose the only statement in the suite about which mode a chat
    /// turn gets.
    ///
    /// The dial was removed because it was measured, not because it was
    /// untidy: composing a program for the turn resolved 4 of 6 SWE-bench
    /// instances where answering directly resolved 1, and took an arithmetic
    /// suite from 11/20 to 19/20. It also could not be meant properly --
    /// `KAOS_CHAOS` is process-global, and a conversation is not a process.
    #[test]
    fn a_conversation_has_one_mode() {
        for on in ["1", "0"] {
            std::env::set_var(kaos_core::chaos::ENABLE_ENV, on);
            let turn = kaos_core::chat::DEFAULT_CONTEXT.render_conversation("", "hello");
            assert!(
                turn.contains("MODE=chaos"),
                "a chat turn is composed whatever the variable says: {turn}"
            );
        }
        std::env::remove_var(kaos_core::chaos::ENABLE_ENV);
    }

    /// `--checkpoint=path` names the journal outright, whatever `--auto` says.
    #[test]
    fn an_explicit_checkpoint_always_wins() {
        assert_eq!(
            resolve_checkpoint_path(Some("/tmp/named.checkpoint"), false, "migration.rebis"),
            Some(std::path::PathBuf::from("/tmp/named.checkpoint"))
        );
        assert_eq!(
            resolve_checkpoint_path(Some("/tmp/named.checkpoint"), true, "migration.rebis"),
            Some(std::path::PathBuf::from("/tmp/named.checkpoint")),
            "auto must not override a path that was named outright"
        );
    }

    /// `--auto` alone derives a path — this is the fix: the restart supervisor
    /// already replays a journal on crash recovery, and had no file to replay
    /// from because nothing here ever named one.
    #[test]
    fn auto_alone_derives_a_path_from_a_real_file() {
        let dir = std::env::temp_dir().join(format!(
            "kaos-resolve-checkpoint-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        let source = dir.join("migration.rebis");
        std::fs::write(&source, "()").expect("scratch file");

        let derived = resolve_checkpoint_path(None, true, source.to_str().expect("utf8 path"));
        assert!(derived.is_some(), "auto derived nothing for a real file");
        assert!(
            resolve_checkpoint_path(None, false, source.to_str().expect("utf8 path")).is_none(),
            "without --auto and without --checkpoint, nothing changed from before this flag"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A prompt that keeps failing transiently is eventually given up on.
    ///
    /// This is the outermost of the three loops wrapping a model call and it was
    /// the only one with no bound. Measured against a server that accepts a
    /// connection and never answers: the provider gave up correctly after its
    /// own bounded budget and this loop asked again, eleven times in nine
    /// minutes, and would not have stopped. Every deadline underneath it was
    /// working; nothing counted how often they were spent.
    #[test]
    fn a_prompt_that_never_stops_failing_is_eventually_given_up_on() {
        let transient = "ollama http: Network Error: timed out reading response";
        let mut pauses = 0usize;

        // Exactly MAX_PROMPT_PAUSES retries, then no.
        for attempt in 0..MAX_PROMPT_PAUSES {
            assert!(
                may_retry_prompt(transient, &mut pauses),
                "retry {attempt} was refused too early"
            );
        }
        assert!(
            !may_retry_prompt(transient, &mut pauses),
            "a transient error that never clears must not be retried forever"
        );
        assert_eq!(pauses, MAX_PROMPT_PAUSES, "the counter must stop climbing");

        // Still no, however many times it is asked again — the whole defect was
        // a loop, so the refusal has to be stable rather than one-shot.
        for _ in 0..100 {
            assert!(!may_retry_prompt(transient, &mut pauses));
        }

        // A deterministic failure is still refused on sight, never retried.
        let mut fresh = 0usize;
        assert!(
            !may_retry_prompt("openai: HTTP 400: invalid model", &mut fresh),
            "an invalid request must not be retried at all"
        );
        assert_eq!(fresh, 0, "a refusal must not spend a pause");
    }

    /// Inline source — `kaos rebis run '(...)'` rather than a file — has no
    /// identity that survives to a second invocation, so `--auto` alone must
    /// not invent a path for it.
    ///
    /// Correct, and the case a run has to be TOLD about: a supervised run was
    /// killed seven hours into cycle 2 having written no journal at all, its
    /// program having arrived on the command line. The ledger recorded a
    /// checkpoint path that had never been created and every answered prompt of
    /// that cycle was re-paid. The resolution was right; the SILENCE was the
    /// defect, and `rebis_run_cmd` now says so. Naming a path outright remains
    /// the way to make an inline run resumable.
    #[test]
    fn auto_derives_nothing_for_inline_source() {
        assert_eq!(
            resolve_checkpoint_path(None, true, "(\"just answer\")"),
            None
        );
        assert_eq!(
            resolve_checkpoint_path(Some("/tmp/named.checkpoint"), true, "(\"just answer\")"),
            Some(std::path::PathBuf::from("/tmp/named.checkpoint")),
            "an explicit journal is how an inline run is made resumable"
        );
    }

    /// There is no built-in top rung: an explicit setting is the only cap.
    #[test]
    fn the_allowance_keeps_climbing() {
        let big = turn_timeout_for(
            "KAOS_UNSET_TIMEOUT",
            1_000_000,
            kaos::think::Think::Off,
            false,
        );
        let absurd = turn_timeout_for(
            "KAOS_UNSET_TIMEOUT",
            100_000_000,
            kaos::think::Think::Off,
            false,
        );
        assert!(absurd > big, "the default timeout flattened at {big}s");
    }

    /// A pin still wins, and still applies to every turn equally — which is the
    /// reason rebis-money stopped setting one.
    #[test]
    fn an_explicit_pin_short_circuits_the_ladder() {
        std::env::set_var("KAOS_TEST_PINNED_TIMEOUT", "1800");
        assert_eq!(
            turn_timeout_for(
                "KAOS_TEST_PINNED_TIMEOUT",
                2_000,
                kaos::think::Think::Off,
                false
            ),
            1_800
        );
        assert_eq!(
            turn_timeout_for(
                "KAOS_TEST_PINNED_TIMEOUT",
                2_000_000,
                kaos::think::Think::Off,
                false
            ),
            1_800,
            "a pin is a flat number, which is exactly its problem"
        );
        std::env::remove_var("KAOS_TEST_PINNED_TIMEOUT");
    }
}

/// Paradigm-switching restarts (belief-as-tool, from PsyberMagick): the spiral's
/// banished retries adopt DIFFERENT solving approaches instead of re-sampling the
/// same one. The measured failure of a weak model is fixating on a single wrong
/// hypothesis across restarts; rotating the paradigm breaks that. `""` = the plain
/// first attempt. Disabled with `KAOS_NO_PARADIGM=1`.
fn paradigm(i: usize) -> &'static str {
    if kaos::config::enabled("KAOS_NO_PARADIGM") {
        return "";
    }
    match i {
        0 => "",
        1 => {
            "Reproduce the failure with a minimal check first, then fix the root cause it \
              depends on — not the first thing that merely looks wrong."
        }
        2 => {
            "Assume your previous approach was mistaken. Re-read the relevant code from \
              scratch and consider a DIFFERENT cause for the failure."
        }
        _ => {
            "Question every assumption. Trace the data end to end; the defect likely sits \
              where you have not yet looked. State each fix as a concrete change you verify."
        }
    }
}

/// The Dream (G12, `src/dream.rs`): a toolless, lunar-temperature divination
/// over a banished working, returning a seed hypothesis for the next self —
/// or "" when dreaming is off (`KAOS_NO_DREAM=1`), unavailable, or empty.
/// The dream touches nothing; only the gate ever ships work.
fn dream_between(spec: &Spec, task: &str, gnosis: &str) -> String {
    if kaos::config::enabled("KAOS_NO_DREAM") {
        return String::new();
    }
    if gnosis.trim().is_empty() {
        return String::new();
    }
    let (system, user) = kaos::dream::dream_prompt(task, gnosis);
    let mut sampling = kaos::backend::Sampling::seeded(hash_str(&format!("dream|{task}")));
    sampling.temperature = kaos::spiral::Polarity::Lunar.temperature(); // the divinatory pole
    let reply = spec.complete_sampled(
        &system,
        &user,
        std::time::Duration::from_secs(call_timeout_s().min(90)),
        Some(sampling),
    );
    match reply.ok().and_then(|r| kaos::dream::distill(&r)) {
        Some(h) => kaos::dream::seed(&h),
        None => String::new(),
    }
}

/// Say one line of a turn to the person: a step or a decision.
///
/// A frontend reads it by its tag and draws it itself. In a plain terminal the
/// tag is noise, so the line stands alone.
fn narrate(line: &str) {
    if kaos::fold::enabled() {
        kaos::fold::say(&format!("say      {line}"));
    } else {
        println!("  \u{00b7} {line}");
    }
    let _ = io::stdout().flush();
}

/// Run one bounded session, using the native dialect when that feature is available.
/// the given sampling. The seam every spiral/forge/audit path dispatches through.
struct SessionObservers<'a> {
    on_model_call: &'a mut dyn FnMut(usize),
    on_model_reply: &'a mut dyn FnMut(usize, &str),
    on_tool_start: &'a mut dyn FnMut(&Tool),
    on_step: &'a mut dyn FnMut(&Step),
}

fn run_session(
    root: &std::path::Path,
    intent: &str,
    spec: &Spec,
    sampling: kaos::backend::Sampling,
    max_steps_n: usize,
    on_step: &mut dyn FnMut(&Step),
) -> kaos::conductor::Session {
    let mut on_model_call = |_: usize| {};
    let mut on_model_reply = |_: usize, _: &str| {};
    let mut on_tool_start = |_: &Tool| {};
    run_session_with_timeout(
        root,
        intent,
        spec,
        sampling,
        max_steps_n,
        chat_timeout_s(),
        None,
        None,
        &[],
        false,
        SessionObservers {
            on_model_call: &mut on_model_call,
            on_model_reply: &mut on_model_reply,
            on_tool_start: &mut on_tool_start,
            on_step,
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn run_session_with_timeout(
    root: &std::path::Path,
    intent: &str,
    spec: &Spec,
    sampling: kaos::backend::Sampling,
    max_steps_n: usize,
    timeout_s: u64,
    system_appendix: Option<String>,
    cached_prompt: Option<kaos_core::tiers::Tiered>,
    attachments: &[rebis_lang::Attachment],
    persist: bool,
    observers: SessionObservers<'_>,
) -> kaos::conductor::Session {
    let programs = chat_program::Budget::new();
    run_session_with_program(
        root,
        intent,
        spec,
        sampling,
        max_steps_n,
        timeout_s,
        system_appendix,
        cached_prompt,
        attachments,
        persist,
        observers,
        Some(programs.tool(spec, timeout_s)),
    )
}

/// [`run_session_with_timeout`], with the Rebis host the turn may call on.
///
/// The program host is a parameter rather than read from the environment
/// because it is not a setting: it is the RUN this turn belongs to, and a
/// nested run reads its parent's oracle, workspace and graph — none of which a
/// variable could describe. Chat supplies its own text-only host. Judges
/// and nested program agents receive no evaluator.
#[allow(clippy::too_many_arguments)]
fn run_session_with_program(
    root: &std::path::Path,
    intent: &str,
    spec: &Spec,
    sampling: kaos::backend::Sampling,
    max_steps_n: usize,
    timeout_s: u64,
    system_appendix: Option<String>,
    cached_prompt: Option<kaos_core::tiers::Tiered>,
    attachments: &[rebis_lang::Attachment],
    persist: bool,
    observers: SessionObservers<'_>,
    rebis_eval: Option<kaos::conductor::RebisEval>,
) -> kaos::conductor::Session {
    let mut conductor = Conductor::for_mind(root, spec);
    if rebis_eval.is_some() && kaos::config::enabled("KAOS_ALLOW_TOOLS") {
        if let Err(error) = conductor.enable_plugins(kaos_universe::universe_dir().join("plugins")) {
            eprintln!("plugin tools unavailable: {error}");
        }
    }
    conductor.rebis_eval = rebis_eval;
    let mut sampling = sampling;
    if !sampling.think_pinned {
        // An agent turn makes many model calls, so its deliberation level is
        // the strongest cost lever there is — but it is also a correctness
        // lever: measured on the set2 tasks, capping a global `max` to `low`
        // made turns ~9x faster and turned most of them wrong. The level that
        // solves is the level the operator chose; `KAOS_AGENT_THINK` is the
        // explicit, opt-in knob for trading quality for speed on a machine
        // that would rather be fast. Absent that knob, follow the operator.
        sampling.think = kaos::config::agent_think();
    }
    conductor.attachments = attachments.to_vec();
    // The person asked for the work carried to the end: hand-backs are
    // refused, and the default allowances grow rather than winding the turn
    // up at a rung. Operator-pinned limits and the no-progress stops remain.
    conductor.persist = persist;
    conductor.grow_default_budgets = persist;
    // A coding turn that changed a file must run something before it signs
    // off (Abraxas's proof rule). A plain Q&A turn edits nothing, so the rule
    // is inert there; it only has teeth when the turn actually wrote code.
    conductor.verify_before_finish = true;
    // A coding turn in a project with its own test command must pass it before
    // it signs off (see the gate rule in the finish path). Detected once here.
    conductor.gate_command = kaos::conductor::detect_gate(root);
    conductor.max_steps = max_steps_n;
    conductor.system_appendix = system_appendix;
    conductor.cached_prompt = cached_prompt;
    // The one place that holds both the step count and the per-step allowance,
    // so it is the one place that can bound the turn as a whole. Without this
    // the two ceilings multiply and nothing reads the product.
    //
    // `node_budget` is that product, and each factor already has its own
    // ceiling — but a ceiling on each factor is not a ceiling on the product
    // (the same lesson `retry_transient` learned from a run that sat 7h02m
    // retrying a 27B with every individual deadline honoured). ABSOLUTE_TURN_CEILING_S
    // bounds the derived product itself, so raising either factor for one
    // honest large task can never again multiply into a turn nobody would
    // wait out. An operator who pinned `KAOS_AGENT_TURN_BUDGET_S` chose that
    // number outright, so it still wins uncapped, exactly as it does today.
    const ABSOLUTE_TURN_CEILING_S: u64 = 4 * 60 * 60;
    let mut budget = kaos::conductor::node_budget(timeout_s, max_steps_n);
    if kaos_core::config::positive_number("KAOS_AGENT_TURN_BUDGET_S").is_none() {
        budget = budget.min(std::time::Duration::from_secs(ABSOLUTE_TURN_CEILING_S));
    }
    conductor.turn_budget = Some(budget);
    let SessionObservers {
        on_model_call,
        on_model_reply,
        on_tool_start,
        on_step,
    } = observers;
    conductor.turn(
        intent,
        spec,
        Some(sampling),
        timeout_s,
        |event| match event {
            kaos::pneuma::Event::Thinking(call) => on_model_call(call),
            kaos::pneuma::Event::Replied(call, reply) => on_model_reply(call, reply),
            kaos::pneuma::Event::Acting(tool) => {
                if kaos::fold::enabled() {
                    if let Some(line) = kaos_agent::progress::rebis_source_line(tool) {
                        println!("{line}");
                        let _ = io::stdout().flush();
                    }
                }
                on_tool_start(tool);
            }
            kaos::pneuma::Event::Acted(step) => on_step(step),
            kaos::pneuma::Event::Said(say) => {
                narrate(&say.activity_line());
            }
        },
    )
}

/// Step budget for the <act> loop (`KAOS_MAX_STEPS`, default 14). 14 suits the
/// small devbench arenas; a large repo needs room to explore before editing.
/// One setting, environment first and the config file behind it.
///
/// `config::load` seeds the environment from the file WITH `${…}` expanded, so
/// the environment is the resolved value and the file is the raw one. Reading
/// the file directly would hand a caller `(spread ${KAOS_K} fire)` and a parse
/// error — which is exactly how this was found.
fn setting(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| kaos::config::value(key))
        .filter(|value| !value.trim().is_empty())
}

/// How many tool calls one agent may make, given the work it was handed.
///
/// A flat number cannot serve both ends. "Rename this variable" is two steps;
/// "check every file in this repository parses and repair what does not" is a
/// dozen reads before it has changed anything — and the old limit of 14
/// stopped that mid-survey with "step limit reached without a failure", which
/// is a stop, not a result.
///
/// So it scales with the prompt, on the same reasoning as the turn timeout:
/// a longer instruction describes more work, and work is what a step spends.
/// Roughly a step per 400 characters of instruction, held between a floor that
/// covers any ordinary edit and a ceiling that still stops a loop.
///
/// An explicit `KAOS_MAX_STEPS` wins outright. A number someone chose is a
/// decision, not a default to be second-guessed.
fn max_steps_for(prompt_chars: usize) -> usize {
    if let Some(explicit) = kaos::config::setting("KAOS_MAX_STEPS")
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|steps| *steps > 0)
    {
        return explicit;
    }
    // A step is one tool call. A repair pass reads every file before it
    // changes anything, and the ladder below splits whatever this returns
    // across attempts — so the floor has to cover a whole survey, not a
    // single edit.
    //
    // On the Fibonacci ladder, not a division. This was `prompt_chars / 200`
    // clamped to 60..400, which is a third curve for a third limit: the context
    // window climbed by phi, the turn timeout climbed with the window, and the
    // step budget climbed linearly with the character count. Three sizings of
    // one turn, disagreeing about how big it is.
    //
    // The ladder is coarse on purpose, and that matters more here than
    // anywhere: a budget derived from a character count changes with every
    // extra word of prompt, so two runs of the same task get different budgets
    // and the one that got fewer looks like a flakier agent. A rung is stable
    // across everything that rounds to it.
    //
    // The old clamp's upper half (400) did not survive the move to the ladder:
    // `steps_for` is capped only by `KAOS_MAX_AGENT_STEPS`, which is unset by
    // default, so a large enough prompt rides the ladder with no ceiling at
    // all. And because the turn's wall clock is `step_timeout * steps`, a
    // missing ceiling here does not just mean more steps — it means a chat
    // that can run for however long that product comes out to, which is what
    // "stuck in a loop" looks like from outside. CEILING restores a real stop,
    // sized well past a repository-scale instruction so it is never what an
    // honest task hits, but never absent either.
    // 30 and 150, not 60 and 600. The old pair was sized against "a survey of
    // a large repository" and nothing was sized against the bill. Measured
    // across the local OpenRouter runs: capping a turn at 30 steps would have
    // cost 2,768,504 prompt tokens where 600 cost 13,049,210 — 21% — because
    // every step re-sends the transcript and the cost is quadratic in the step
    // count, not linear. The worst single turn spent 6% of its bill in its
    // first twenty steps and the other 94% in the seventy-eight after them,
    // and answered nothing.
    //
    // A survey still fits: 30 steps is the floor, the ladder still climbs from
    // it, and `budget` lets a mind that can SEE the job is bigger ask for more
    // — which is an argument from the work rather than from a character count.
    // What no longer fits is seventy steps of `grep` nobody asked for.
    const FLOOR: usize = 30;
    const CEILING: usize = 150;
    kaos_agent::conductor::steps_for(FLOOR, prompt_chars).min(CEILING)
}

/// The limit with no prompt to size it by — the floor, or the configured value.
fn max_steps() -> usize {
    kaos::config::setting("KAOS_MAX_STEPS")
        .map(Some)
        .unwrap_or_default()
        .and_then(|v| v.parse().ok())
        // 60, not 14. A step is one tool call, and a task that inspects a
        // repository spends a dozen before it has changed anything: ten
        // `.rebis` files and five `.py` files is fifteen reads, so the old
        // limit stopped the repair agent mid-survey — "step limit reached
        // without a failure", which is a stop, not a result.
        //
        // What actually bounds a runaway is the turn timeout, which now scales
        // with the work; the step limit is a guard against a loop, and 60 is
        // still well inside what half an hour of calls can reach.
        .unwrap_or(60)
}

/// `kaos mirror "<expr>"` — evaluate a mirror-language expression. The record
/// is read from stdin when piped (`cat notes.md | kaos mirror '(-> "a" "b")'`); with
/// no stdin the record is empty and scores use the term-coverage fallback.
/// The language is atoms, grouping, `->` (collide) and `<-` (backflow); see
/// docs/REBIS.md.
struct RebisOracle<'a> {
    model: &'a Spec,
    root: &'a std::path::Path,
    /// Immutable run context shared with every node agent. Dynamic Rebis
    /// values still arrive through the language's `INPUT`/`RESULT` transport;
    /// this snapshot covers facts outside one node's prompt value.
    program_source: &'a str,
    initial_record: &'a str,
    allow_tools: bool,
    chaos: bool,
    /// In a hosted run this is a renewable slice: reaching it pauses before
    /// the next model call, and SIGCONT grants another slice.
    model_call_slice: usize,
    /// Human-facing agent number. Checkpoint identity comes from Rebis's
    /// structural scope, so scheduling cannot change it.
    display_sequence: std::sync::atomic::AtomicUsize,
    /// New model calls made by this child. Replayed calls do not consume a
    /// renewed model-call slice or trigger its pause boundary again.
    live_sequence: std::sync::atomic::AtomicUsize,
    journal: kaos::rebis_checkpoint::PromptJournal,
    /// Read before each unfinished prompt. The TUI may update this file while
    /// the interpreter is alive; checkpoint replays intentionally bypass it.
    directive_path: Option<std::path::PathBuf>,
    /// Present only for opted-in, tool-using parallel runs.
    worktrees: Option<kaos::rebis_worktree::GitWorktrees>,
    /// The mediator names this host claims — `[vote]`, `[first]`, `[check]`.
    ///
    /// Built once per run because `[check]`'s authority is the run's, not the
    /// square's: a program cannot acquire a verifier partway through by writing
    /// one, and it cannot say what the verifier is at all.
    mediators: kaos_agent::gate::Mediators<'a>,
    /// Models a node agent's program may fire on the agent's behalf.
    ///
    /// `None` leaves the full `model_call_slice`, which is right for the run
    /// the person launched: its price is on the page and it may spend it. An
    /// agent inside this run that calls `rebis_eval` is a different bill — a
    /// tool call it chose — so it is held to a slice small enough to be one
    /// judgement and large enough to be worth making. This is not a safety
    /// boundary (the language's own limits are); it is what stops an agent
    /// from turning one step into a fan-out nobody priced.
    agent_call_ceiling: Option<usize>,
    /// Set on the oracle an agent's program is run with.
    ///
    /// The one thing that is asserted rather than configured, because it is a
    /// property of WHERE this oracle lives: one running inside a program's
    /// agent must never offer that agent the tool that would run another
    /// program. `Head::begin` asserts it, so the child is checked as set.
    nested_program: bool,
}

/// What one `rebis_eval` from an agent inside a run may spend.
///
/// Twenty model calls: one question fanned to a handful of models, a draft and
/// a critic, a short loop — the shapes the tool exists for — with headroom to
/// be wrong once. A program that wants more than this is describing the run's
/// own work, which is what `rebis` (the queued form) and the run itself are
/// for. Pinned by `[limits]` like every other Rebis budget, so a host that
/// wants a different number can state it.
const REBIS_EVAL_MODEL_CALLS: usize = 20;

/// The wall clock a `rebis_eval` program may take, in seconds.
///
/// Twelve minutes: a handful of real model calls with a slow local model still
/// lands, and a wandering program fails inside a step it could plausibly wait
/// for. Clamped by [`REBIS_EVAL_TIMEOUT_CEILING_S`] when a caller sends more —
/// the timer thread is the only party that kills it, so the number must be one
/// this host is willing to hold a worker thread for.
const REBIS_EVAL_TIMEOUT_S: u64 = 12 * 60;

/// The most a caller can extend that clock to. Past this, a tool step is
/// holding a turn rather than doing work a turn asked for.
const REBIS_EVAL_TIMEOUT_CEILING_S: u64 = 45 * 60;

impl RebisOracle<'_> {
    /// The same hosting path a `kaos rebis run` takes, for ONE program an agent
    /// wrote, with the agents it starts unable to run programs of their own.
    ///
    /// Deliberately laid out like `rebis_run_cmd`'s body rather than calling
    /// into it: that function is a command — it parses flags, sets process-wide
    /// stance, registers a run graph and prints a transcript — and none of that
    /// is what a tool call should do to the turn it is inside. What IS shared
    /// is what makes a run a run: `RebisOracle` for the model calls, the same
    /// workspace, the same modules, the same `RuntimeLimits`, and the
    /// recursion guard this function's child oracle carries.
    ///
    /// A nested program's agents get no worktrees and no parallel squares: a
    /// tool call that fans branches out into isolated copies of the tree would
    /// leave edits wherever the merge put them, and the mind that asked for a
    /// value has no way to reason about that.
    fn eval_for_agent(&self, source: &str) -> Result<String, String> {
        let spec = self.model;
        if spec.kind == Kind::Simulated {
            return Err(
                "no live model is bound, so a Rebis program cannot run here; \
                 use the file tools and bash for this step"
                    .to_string(),
            );
        }
        if let Err(error) = spec.readiness() {
            return Err(format!("model {} unavailable: {error}", spec.canonical()));
        }
        let program = rebis_lang::parse(source)
            .map_err(|error| format!("the program does not parse: {error}"))?;
        let calls = self
            .agent_call_ceiling
            .unwrap_or(self.model_call_slice)
            // Zero is the run's own "no model calls" setting; an agent's
            // program is not the run and is held to this ceiling instead.
            .max(1)
            .min(REBIS_EVAL_MODEL_CALLS);
        let limits = rebis_lang::RuntimeLimits::standard()
            .with_context_visits(kaos_core::chat::context_visit_limit())
            .with_model_calls(calls)
            .with_nesting(REBIS_NESTING)
            .with_max_concurrency(1);
        let oracle = RebisOracle {
            model: self.model,
            root: self.root,
            program_source: source,
            initial_record: self.initial_record,
            allow_tools: self.allow_tools,
            chaos: false,
            model_call_slice: 0,
            display_sequence: std::sync::atomic::AtomicUsize::new(0),
            live_sequence: std::sync::atomic::AtomicUsize::new(0),
            // The journal this run already keeps, so a program an agent runs is
            // answered from it too rather than re-paid for prompts the run
            // has already fired.
            journal: kaos::rebis_checkpoint::PromptJournal::from_env(),
            directive_path: self.directive_path.clone(),
            worktrees: None,
            mediators: self.mediators_in_force(),
            agent_call_ceiling: None,
            // The recursion guard, asserted, not restated: the child observes
            // `rebis_eval` as unavailable, so its agents see a tool list that
            // matches what they are allowed to do.
            nested_program: true,
        };
        let modules = SigilModules::user(self.root.to_path_buf());
        let record_text = self.initial_record;
        let mut record = rebis_lang::Record::from_texts(std::slice::from_ref(&record_text));
        let mut observer = |_: &rebis_lang::ExecutionEvent| {};
        let started = std::time::Instant::now();
        // The host already provided the interpreter stack and recursion guard.
        let result = rebis_lang::orchestrate_with_limits(
            &program,
            &mut record,
            &oracle,
            &modules,
            limits,
            &mut observer,
        );
        let took = started.elapsed();
        let cost = format!(
            "{} model call(s) \u{00b7} {}",
            result.firings.len(),
            kaos_core::run_model::took(took)
        );
        if !result.diagnostics.is_empty() {
            let mut said = result
                .diagnostics
                .iter()
                .map(|diagnostic| format!("diagnostic: {diagnostic}"))
                .collect::<Vec<_>>()
                .join("\n");
            // A program whose only failure was the model-call ceiling gets the
            // sentence its author needs: the ceiling is this host's, and the
            // number is not something the program can prove for itself.
            if result.output.is_none() {
                said.push_str(&format!(
                    "\nthe program hit this host's ceiling of {calls} model call(s); \
                     write a smaller program or do the rest with the tools"
                ));
            }
            return Ok(format!("{said}\n{cost}"));
        }
        match result.output {
            Some(value) if !value.trim().is_empty() => Ok(format!("{value}\n{cost}")),
            _ => Ok(format!("(the program ran and produced no value) {cost}")),
        }
    }
}

/// How many times ONE prompt may be re-asked at the pause protocol before the
/// run stops asking.
///
/// This loop had no bound at all, and it is the outermost of the three that
/// wrap a model call. Measured against a server that accepts a connection and
/// never answers: the provider layer gave up correctly after its own bounded
/// budget, returned a transient error, and this loop asked again — eleven times
/// in nine minutes, and it would not have stopped. Every deadline underneath it
/// was doing its job; nothing counted the times they were spent.
///
/// Three, because of what is already underneath. `Spec::retry_transient` spends
/// a bounded five times the per-call allowance across its own attempts before it
/// returns, so four passes of this loop is twenty times that allowance — and a
/// provider that has failed for twenty times as long as one call may take is not
/// having a transient moment. What this loop is FOR is the pause a `SIGCONT` can
/// heal, and a cooperative parent gets four chances to do it.
const MAX_PROMPT_PAUSES: usize = 3;

/// Whether this prompt may be asked again, counting the times it has been.
///
/// A free function rather than a method because it reads nothing from the
/// oracle, and because the property worth testing — that it eventually says no —
/// should not need a live interpreter, a journal and a provider to check.
fn may_retry_prompt(error: &str, pauses: &mut usize) -> bool {
    // Infrastructure failures heal inside the live interpreter. They are not a
    // frontend pause and need no human/SIGCONT round trip.
    if !kaos::pause::retryable_model_error(error) {
        return false;
    }
    if *pauses >= MAX_PROMPT_PAUSES {
        eprintln!(
            "note     this prompt has been re-asked {MAX_PROMPT_PAUSES} times and still \
             fails transiently; giving up on it so the run can fail honestly \
             rather than ask forever"
        );
        return false;
    }
    *pauses += 1;
    true
}

impl RebisOracle<'_> {
    /// Whether this prompt may be asked again, counting the times it has been.
    ///
    /// The counter is the whole point and is why this takes one: classifying an
    /// error as transient says nothing about how often it has already been
    /// classified that way, and the four call sites each looped on the verdict
    /// alone.
    fn pause_failed_prompt(&self, error: &str, pauses: &mut usize) -> bool {
        may_retry_prompt(error, pauses)
    }

    /// The mediators a program this oracle runs may claim, rebuilt owned.
    ///
    /// The three Kaos supplies are all this host ever claims — `standard` is
    /// the only constructor `rebis_run_cmd` uses — so a program an agent runs
    /// gets the same authority as the run it was called from, and no more. The
    /// gate is read back from `KAOS_GATE` because a mediator list is opaque by
    /// design: a program cannot name its own verifier, and neither can a child
    /// inherit one the parent did not state.
    fn mediators_in_force(&self) -> kaos_agent::gate::Mediators<'static> {
        kaos_agent::gate::Mediators::standard(
            setting("KAOS_GATE").unwrap_or_default(),
            std::time::Duration::from_secs(
                setting("KAOS_GATE_TIMEOUT_S")
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(120),
            ),
            self.allow_tools,
        )
    }

    /// How long an agent's program may run, from `KAOS_REBIS_EVAL_TIMEOUT_S`.
    ///
    /// A number a caller sends is clamped, not trusted, for the reason the bash
    /// tool's per-command timeout is. Late results are rejected after join.
    fn agent_eval_timeout_s() -> u64 {
        setting("KAOS_REBIS_EVAL_TIMEOUT_S")
            .and_then(|value| value.trim().parse::<u64>().ok())
            .filter(|seconds| *seconds > 0)
            .unwrap_or(REBIS_EVAL_TIMEOUT_S)
            .min(REBIS_EVAL_TIMEOUT_CEILING_S)
    }

    /// One scoped worker owns the interpreter stack. A scoped thread must
    /// join before its borrowed host can return, so the elapsed-time limit
    /// rejects late results but cannot interrupt an in-flight provider call.
    fn eval_for_agent_bounded(&self, source: &str) -> Result<String, String> {
        let _guard = kaos_agent::conductor::RebisEvalGuard::enter()?;
        let timeout = std::time::Duration::from_secs(Self::agent_eval_timeout_s());
        let started = std::time::Instant::now();
        let result = std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name("kaos-rebis-eval".to_string())
                .stack_size(REBIS_STACK)
                .spawn_scoped(scope, || {
                    let _worker_guard = kaos_agent::conductor::RebisEvalGuard::enter()?;
                    self.eval_for_agent(source)
                })
                .map_err(|error| format!("could not start the program's thread: {error}"))?
                .join()
                .map_err(|_| "the program's interpreter panicked".to_string())?
        });
        if started.elapsed() > timeout {
            return Err(format!(
                "the program exceeded {}s (KAOS_REBIS_EVAL_TIMEOUT_S). Try a smaller program.",
                timeout.as_secs()
            ));
        }
        result
    }

    fn finish_prompt(
        &self,
        scope: &rebis_lang::ExecutionScope,
        call: usize,
        prompt: &str,
        answer: Option<String>,
    ) -> Result<Option<String>, String> {
        let mut pauses = 0usize;
        loop {
            match self
                .journal
                .record_scoped(scope, call, prompt, answer.as_deref())
            {
                Ok(()) => return Ok(answer),
                Err(error) if self.pause_failed_prompt(&error, &mut pauses) => {}
                Err(error) => return Err(error),
            }
        }
    }
}

/// The input seam for `(& port body)` in a hosted run.
///
/// When the program reaches a port with no value yet, the child parks itself
/// through the same cooperative pause protocol used for transient model errors,
/// but with an `awaiting input` reason so the TUI knows to wait for the user
/// rather than auto-resume. On `SIGCONT` it reads the value the TUI delivered
/// and continues. Outside a cooperative TUI (no delivery file) the port simply
/// has no value.
struct RebisInlet {
    path: Option<std::path::PathBuf>,
}

impl RebisInlet {
    /// Stop until the host delivers a value on `port`, and answer with it.
    ///
    /// The one blocking path, shared by both forms of obtain. `(&)` names its
    /// port after the binding it feeds; a fork names its port with the whole
    /// `door:…` source, so the captions ride the pause reason to the frontend
    /// and the delivery routes back to exactly the fork that is waiting. Two
    /// forks with identical captions are still two separate waits, because each
    /// blocks in turn and one delivery is consumed per pause.
    fn obtain(&self, port: &str) -> Option<rebis_lang::Received> {
        let Some(path) = self.path.as_deref() else {
            // Not hosted: no inlet file, no window to deliver through. In a
            // terminal the person IS the host, so ask them directly rather
            // than declining — which is what happened before, and it turned a
            // program that stops for a decision into one that carried on
            // without it. rebis-money's mandate is exactly that shape.
            return ask_at_the_terminal(port);
        };
        // A value delivered before we blocked (or pre-seeded) is taken directly.
        if let Some(value) = kaos::rebis_inlet::take_input(path, port) {
            return Some(text(value));
        }
        // Otherwise stop until the host delivers a value and resumes us. A
        // resume with nothing delivered (a spurious SIGCONT) parks again.
        loop {
            if !kaos::pause::current_run(&kaos::rebis_inlet::await_reason(port)) {
                // Pause is not enabled: we cannot block, so nothing is obtained.
                return None;
            }
            if let Some(value) = kaos::rebis_inlet::take_input(path, port) {
                return Some(text(value));
            }
        }
    }
}

/// The record seed a caller piped in, or nothing when none is coming.
///
/// `cat notes.md | kaos rebis run prog.rebis` seeds the record with the text on
/// stdin, and reading that means reading to EOF. Which is right for a pipe with
/// a writer at the other end, and ruinous for one without: a supervisor, a CI
/// runner or an agent harness hands its child an INHERITED stdin that stays open
/// and silent for the life of the parent, and `read_to_string` on that never
/// returns. The program did not start slowly, it did not start at all — the
/// caller saw no output whatsoever until something killed it, which reads like a
/// program that hangs rather than one that is still waiting to be handed a
/// record it was never going to be given.
///
/// [`ask_at_the_terminal`] below already states the rule this broke: a piped or
/// detached run has no one to ask, and blocking there hangs a process nobody is
/// watching. Seeding the record was the same situation without a person in it.
///
/// So the wait is bounded by whether anything is COMING rather than by how long
/// it takes to arrive. A real seed puts bytes on the pipe immediately — `cat`
/// writes before the shell has finished starting this process — so the first
/// byte is the evidence, and once it lands the rest is read to EOF however large
/// it is and however slowly it is written. Silence through the grace period is
/// the inherited-pipe case, and the run starts with an empty record, which is
/// what it already does when there is no stdin at all.
///
/// The reader is left parked on the pipe in that case rather than cancelled,
/// which is safe because it cannot be in anything's way: a terminal stdin never
/// reaches here, so [`ask_at_the_terminal`] can still take the lock, and every
/// model backend hands its child `Stdio::null()` or a pipe of its own.
fn piped_record_seed() -> String {
    use std::io::{IsTerminal, Read};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::RecvTimeoutError;

    // Long enough that a writer which has already started is never missed, short
    // enough to be invisible. Only a silent pipe ever waits the whole of it.
    const GRACE: std::time::Duration = std::time::Duration::from_millis(500);

    if std::io::stdin().is_terminal() {
        return String::new();
    }
    let (sender, seed) = std::sync::mpsc::channel();
    let arriving = std::sync::Arc::new(AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&arriving);
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut text: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            match stdin.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    // Marked before the bytes are kept, because what the waiting
                    // side is deciding is whether a seed exists at all, and the
                    // answer to that is yes from the first byte of it.
                    flag.store(true, Ordering::SeqCst);
                    text.extend_from_slice(&chunk[..read]);
                }
            }
        }
        // Converted once, at the end. Per chunk it would mangle any multi-byte
        // character that happened to straddle a read boundary.
        let _ = sender.send(String::from_utf8_lossy(&text).into_owned());
    });
    match seed.recv_timeout(GRACE) {
        // The whole seed, or an immediate EOF, inside the grace period.
        Ok(text) => text,
        Err(RecvTimeoutError::Disconnected) => String::new(),
        Err(RecvTimeoutError::Timeout) if arriving.load(Ordering::SeqCst) => {
            // Bytes are flowing and only the end has not arrived. Waiting for
            // that is what the caller asked for by piping in the first place.
            seed.recv().unwrap_or_default()
        }
        Err(RecvTimeoutError::Timeout) => {
            // Said out loud, because the alternative is a run whose record is
            // silently emptier than the caller believes.
            eprintln!("note     stdin is open and silent — starting with an empty record");
            String::new()
        }
    }
}

/// Ask the person at the terminal for a value the program stopped for.
///
/// Answers `None` when nothing is attached — a piped or detached run has no
/// one to ask, and blocking there would hang a process nobody is watching.
///
/// The model's own words are already on the screen above this prompt; what is
/// added is the fact that the run has STOPPED and is waiting, which is the
/// part that was invisible.
fn ask_at_the_terminal(port: &str) -> Option<rebis_lang::Received> {
    use std::io::{BufRead, IsTerminal, Write};
    if !std::io::stdin().is_terminal() {
        return None;
    }
    let named = if port.trim().is_empty() {
        String::new()
    } else {
        format!(" \u{00b7} port {port}")
    };
    println!();
    println!("\u{23f8} the run has stopped and is asking for a value{named}");
    print!("  > ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line).ok()? == 0 {
        // End of input: the person closed the stream rather than answering.
        println!("  (nothing given \u{2014} the program continues without it)");
        return None;
    }
    let value = line.trim_end_matches(['\r', '\n']).to_string();
    println!();
    Some(text(value))
}

/// Whether a resolved path may be read by `(&: …)`.
///
/// The default is the run's own directory and nothing else, and the reason is
/// in `load`'s own doc comment: a Rebis program is a thing people share, so one
/// that could name `../../.ssh/id_rsa` would make running someone else's
/// program an act of trust it does not look like.
///
/// That default is right and it is not always right. A program that reads a
/// dataset kept beside the repository, or a checkout it is measuring, is asking
/// for something ordinary — and the answer was to move the files or give up.
/// So the limit is configuration rather than a constant:
///
/// * `KAOS_LOAD_ROOTS` — additional directories, `:`-separated. Each is
///   resolved and a path under any of them is permitted. This is the one to
///   reach for: it says which trust is being extended and to what.
/// * `KAOS_LOAD_ANYWHERE` — remove the limit entirely. Whatever the person
///   running it can read, the program can read. Honest about what it is, and
///   named so nobody sets it without meaning to.
///
/// Neither is read from the program: a Rebis program cannot widen its own
/// access, only the person running it can.
fn load_permitted(resolved: &std::path::Path, root: &std::path::Path) -> bool {
    if kaos_core::config::enabled("KAOS_LOAD_ANYWHERE") {
        return true;
    }
    if let Ok(root) = root.canonicalize() {
        if resolved.starts_with(&root) {
            return true;
        }
    }
    kaos_core::config::setting("KAOS_LOAD_ROOTS")
        .into_iter()
        .flat_map(|roots| {
            roots
                .split(':')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(std::path::PathBuf::from)
                .collect::<Vec<_>>()
        })
        .filter_map(|extra| extra.canonicalize().ok())
        .any(|extra| resolved.starts_with(&extra))
}

impl rebis_lang::Inlet for RebisInlet {
    /// `(&)` — stop until the host hands over a value.
    ///
    /// `label` is what the value is about to be named by an enclosing `=`, so
    /// the pause can say what it is waiting for rather than the bare word
    /// "input". It is a courtesy: nothing routes on it, and two obtains with
    /// the same label are still two separate waits.
    fn ask(&self, label: Option<&str>) -> Option<rebis_lang::Received> {
        self.obtain(label.unwrap_or("input"))
    }

    /// `(&: source)` — a fork the person answers, or a file the program named.
    ///
    /// The fork scheme is tested first and decides everything: a source that
    /// names one reads no file at all, so a program cannot reach the disk
    /// through a door and a path cannot be mistaken for one. See
    /// [`kaos_core::binary`] for why the doors travel here rather than through
    /// `(&)`.
    ///
    /// A file is read relative to the run's own
    /// directory.
    ///
    /// The path is resolved under the working directory and refused if it
    /// climbs out of it. A Rebis program is a thing people share — the std
    /// library, the collection, a sigil someone sent you — so a program that
    /// could name `../../.ssh/id_rsa` and have a host open it would make
    /// running someone else's program an act of trust it does not look like.
    /// Inside the project, a program may read what the person running it can
    /// already read.
    fn load(&self, source: &str) -> Option<rebis_lang::Received> {
        // A door is not a path. Checked before any resolution so the two can
        // never be confused in either direction.
        if kaos_core::binary::is_fork(source) {
            return self.obtain(source);
        }
        // A question is not a path either. The port carries the question text,
        // so every surface that already shows "awaiting input on port X" shows
        // the question without knowing anything new.
        if let Some(question) = kaos_core::binary::asked(source) {
            // The port must survive the pause protocol unchanged. A pause
            // reason is sanitised — newlines and tabs become spaces, so the
            // marker stays one line — and the host parses the port back out of
            // that sanitised text to deliver under. A question containing
            // newlines therefore arrived under a DIFFERENT port than the one
            // the child was waiting on, `take_input` compared them, found no
            // match, and parked again: a delivered answer and an endless wait.
            //
            // So the question is flattened here, once, before it is ever a
            // port. Both sides then agree by construction rather than by both
            // happening to sanitise the same way.
            let flattened = question.split_whitespace().collect::<Vec<_>>().join(" ");
            return self.obtain(&flattened);
        }
        let cwd = std::env::current_dir().ok()?;
        let root =
            kaos_core::sigils::execution_root(&cwd, kaos_core::sigils::program_root().as_deref());
        let path = root.join(source);
        let resolved = path.canonicalize().ok()?;
        if !load_permitted(&resolved, &root) {
            eprintln!(
                "load     refused {source}: outside the run's directory ·                  KAOS_LOAD_ROOTS adds directories, KAOS_LOAD_ANYWHERE removes the limit"
            );
            return None;
        }
        let name = resolved
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| source.to_string());
        match media_type(&resolved) {
            // Text is text: the program can interpolate it, recall on it, route
            // it — everything a value does.
            None => std::fs::read_to_string(&resolved).ok().map(text),
            // A picture has no useful text, so the value is its NAME. That way
            // a prompt written around it still reads as a sentence, and the
            // bytes travel beside the prompt rather than described into it.
            Some(media_type) => {
                let bytes = std::fs::read(&resolved).ok()?;
                Some(rebis_lang::Received {
                    text: name.clone(),
                    attachments: vec![rebis_lang::Attachment {
                        media_type,
                        name,
                        bytes,
                    }],
                })
            }
        }
    }
}

/// A received value with nothing attached.
fn text(value: String) -> rebis_lang::Received {
    rebis_lang::Received {
        text: value,
        attachments: Vec::new(),
    }
}

/// The media type a file is handed to a model as, or `None` to read it as text.
///
/// By extension, because that is what a host can know without opening the file
/// and guessing. Anything unrecognised is read as text: a source file, a log,
/// a CSV are all things a model reads perfectly well, and a binary that is not
/// a picture will simply fail to decode and be skipped by `read_to_string` —
/// which is a better outcome than attaching bytes no provider will accept.
fn media_type(path: &std::path::Path) -> Option<String> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let media = match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        _ => return None,
    };
    Some(media.to_string())
}

thread_local! {
    static REBIS_INPUT_SPAN: std::cell::Cell<Option<(usize, usize)>> = const { std::cell::Cell::new(None) };
    /// The thought modality the enclosing `<->` / `>-<` asked for.
    ///
    /// Threaded through a thread-local rather than a parameter because the draw
    /// is built several frames below the oracle method that learns of it, and
    /// every frame between would carry a field it never reads.
    static THOUGHT: std::cell::Cell<rebis_lang::Thinking> =
        const { std::cell::Cell::new(rebis_lang::Thinking::Unsaid) };

    /// The effort the enclosing `(: level …)` asked for, threaded the same way
    /// and for the same reason.
    static EFFORT: std::cell::Cell<Option<rebis_lang::Effort>> =
        const { std::cell::Cell::new(None) };

    /// Whether this thread is already executing a generated chaos program.
    ///
    /// Without it, chaos in a run is a bomb: the harness fires four prompts,
    /// each of those prompts arrives back at `fire`, each expands into its own
    /// harness, and the run costs 4^depth calls before anything answers. The
    /// guard makes the harness apply to the NODE the program wrote, and to
    /// nothing the harness itself asks.
    ///
    /// Thread-local rather than a field: the oracle must stay `Sync` because
    /// runs can orchestrate in parallel, and one shared flag would let one
    /// node's harness silently suppress another node's — a race that shows up
    /// as some nodes getting the stance and some not, depending on timing.
    static INSIDE_HARNESS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl rebis_lang::Oracle for RebisOracle<'_> {
    fn try_fire_call(&self, request: rebis_lang::OracleCall<'_>) -> Result<Option<String>, String> {
        struct Restore(Option<(usize, usize)>);
        impl Drop for Restore {
            fn drop(&mut self) {
                REBIS_INPUT_SPAN.set(self.0);
            }
        }
        let _restore = Restore(REBIS_INPUT_SPAN.replace(request.input));
        self.try_fire_effort(
            request.prompt,
            request.attached,
            request.model,
            request.thinking,
            request.effort,
            request.scope,
            request.call,
        )
    }

    fn fire(&self, prompt: &str) -> Option<String> {
        self.try_fire(prompt).ok().flatten()
    }

    /// Which models a RUN may route itself to.
    ///
    /// Only ever asked about `(/ ,name …)` — a selector the program chose.
    /// A written one is a person's decision and is never put to us.
    ///
    /// `KAOS_ROUTE_ALLOW` is a comma-separated list of prefixes; unset means
    /// unrestricted, so nothing changes for anyone who has not asked for this.
    /// Prefixes rather than exact names because a provider is the unit that
    /// costs money — `ollama:` is the local machine and free, `openrouter:` is
    /// billed — and pinning exact model names would need editing every time a
    /// version moved.
    fn permits_model(&self, model: &str) -> bool {
        // Environment first, then the config file — the same precedence every
        // other Kaos setting follows. Reading only the file meant `KAOS_ROUTE_ALLOW=…`
        // on the command line silently did nothing, and a policy that silently
        // does not apply is worse than no policy at all.
        let Some(allowed) = std::env::var("KAOS_ROUTE_ALLOW")
            .ok()
            .or_else(|| kaos::config::value("KAOS_ROUTE_ALLOW"))
        else {
            return true;
        };
        let allowed = allowed.trim();
        if allowed.is_empty() {
            return true;
        }
        allowed
            .split(',')
            .map(str::trim)
            .filter(|prefix| !prefix.is_empty())
            .any(|prefix| model.starts_with(prefix))
    }

    /// The three judgements Kaos supplies that the calculus cannot make.
    ///
    /// `[vote]` counts ballots, `[first]` is positional, `[check]` runs the
    /// configured verifier — see [`kaos_agent::gate`] for why each exists and
    /// what `tests/myth_equivalence.rs` found. Every other mediator name is
    /// declined and keeps the meaning it has in every other host.
    ///
    /// The gate's authority is this run's: without `--allow-tools` a program
    /// naming `[check]` is refused at resolution rather than silently answering
    /// as though it had been verified.
    fn mediate(&self, mediator: &str, branches: &[String]) -> rebis_lang::Mediation {
        self.mediators.judge(mediator, branches)
    }

    fn try_fire(&self, prompt: &str) -> Result<Option<String>, String> {
        self.try_fire_scoped(prompt, &rebis_lang::ExecutionScope::root(), 0)
    }

    fn try_fire_scoped(
        &self,
        prompt: &str,
        scope: &rebis_lang::ExecutionScope,
        call: usize,
    ) -> Result<Option<String>, String> {
        self.try_fire_routed(prompt, None, scope, call)
    }

    fn try_fire_routed(
        &self,
        prompt: &str,
        model_selector: Option<&str>,
        scope: &rebis_lang::ExecutionScope,
        call: usize,
    ) -> Result<Option<String>, String> {
        self.try_fire_attached(prompt, &[], model_selector, scope, call)
    }

    /// The bottom of the oracle ladder: both deliberation modalities arrive
    /// here, and this is where they are put somewhere the draw can read them.
    ///
    /// Kaos overrides the OUTERMOST method the evaluator calls, and the
    /// evaluator now calls this one. It used not to override anything below
    /// `try_fire_attached`, so `<->` and `>-<` reached the default
    /// implementations, were discarded there, and the `THOUGHT` cell below was
    /// read on every call and written by nothing — the two thought wrappers
    /// parsed, drew, round-tripped and changed not one byte on the wire.
    ///
    /// Restored rather than merely set: a branch runs several nodes on one
    /// thread, and a modality that outlived its subtree would leak onto the
    /// call after it.
    #[allow(clippy::too_many_arguments)]
    fn try_fire_effort(
        &self,
        prompt: &str,
        attached: &[rebis_lang::Attachment],
        model_selector: Option<&str>,
        thinking: rebis_lang::Thinking,
        effort: Option<rebis_lang::Effort>,
        scope: &rebis_lang::ExecutionScope,
        call: usize,
    ) -> Result<Option<String>, String> {
        let held = (THOUGHT.replace(thinking), EFFORT.replace(effort));
        let answer = self.try_fire_attached(prompt, attached, model_selector, scope, call);
        THOUGHT.set(held.0);
        EFFORT.set(held.1);
        answer
    }

    /// A prompt fired with files in scope — see `crate::attach` for how each
    /// provider carries them, and `docs/SPEC.md`'s framing section for how they
    /// got into scope.
    fn try_fire_attached(
        &self,
        prompt: &str,
        attached: &[rebis_lang::Attachment],
        model_selector: Option<&str>,
        scope: &rebis_lang::ExecutionScope,
        call: usize,
    ) -> Result<Option<String>, String> {
        // Chaos means one thing on every surface: each prompt generates the
        // Rebis program that does its work. There is deliberately no fixed
        // panel/harness here; prompt, record-fed INPUT, and prior run context
        // make each generated orchestration specific to this moment.
        //
        // Hooked HERE and not on `fire` because the evaluator calls the
        // outermost method of the oracle chain (attached → routed → scoped →
        // try_fire → fire) and Kaos overrides the outermost. A wrapper on
        // `fire` compiles, tests clean, and never runs.
        if self.chaos && !INSIDE_HARNESS.with(std::cell::Cell::get) {
            let selected_model = model_selector.map(Spec::parse);
            let composer_model = selected_model.as_ref().unwrap_or(self.model);
            let projected_prompt =
                composer_model.project_rebis_input(prompt, REBIS_INPUT_SPAN.get());
            let evolving_prompt = format!(
                "{}CURRENT_PROMPT\n{}",
                kaos_core::chaos::evolution_context(self.root),
                projected_prompt
            );
            let composer_source = kaos_core::chaos::composition_source(&evolving_prompt);
            let timeout = std::time::Duration::from_secs(rebis_timeout_for(
                composer_source.len(),
                kaos::config::think(),
                false,
            ));
            let sampling = kaos::backend::Sampling::seeded(hash_str(&format!(
                "rebis-chaos-compose|{}|{scope}|{call}|{prompt}",
                composer_model.canonical()
            )));
            let generated = kaos::composer::compose_program(
                composer_model,
                &evolving_prompt,
                timeout,
                sampling,
            );
            if let Ok(source) = generated {
                let expression = match rebis_lang::parse(&source) {
                    Ok(expression) => expression,
                    Err(_) => {
                        return self.try_fire_attached_direct(
                            prompt,
                            attached,
                            model_selector,
                            scope,
                            call,
                        )
                    }
                };
                // State the price and any hazard on the page the operator sees,
                // not only after the program has run. The notes come from the
                // same reads `rebis check` makes: a provable call floor and any
                // unguarded generation.
                let notes = kaos_core::chaos::program_notes(&expression);
                let suffix = if notes.is_empty() {
                    String::new()
                } else {
                    format!(" \u{00b7} {}", notes.join(" \u{00b7} "))
                };
                show_generated_program(
                    &format!(
                        "chaos composed this for scope {scope} \u{00b7} call {} \u{00b7} {} bytes{suffix}",
                        call + 1,
                        source.len()
                    ),
                    &source,
                );
                INSIDE_HARNESS.with(|inside| inside.set(true));
                let mut record = rebis_lang::Record::from_texts::<&str>(&[]);
                let result = rebis_lang::orchestrate_with_limits(
                    &expression,
                    &mut record,
                    self,
                    &rebis_lang::NoModules,
                    rebis_lang::RuntimeLimits::standard()
                        .with_context_visits(kaos_core::chat::context_visit_limit()),
                    &mut |_| {},
                );
                INSIDE_HARNESS.with(|inside| inside.set(false));
                let diagnostic = result
                    .diagnostics
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ");
                let answer = result
                    .output
                    .or_else(|| result.firings.into_iter().rev().find_map(|f| f.answer))
                    .filter(|text| !text.trim().is_empty());
                let observed = if diagnostic.is_empty() {
                    answer
                        .clone()
                        .unwrap_or_else(|| "(generated program produced no answer)".to_string())
                } else {
                    diagnostic
                };
                let _ = kaos_core::chaos::remember_evolution(self.root, prompt, &source, &observed);
                // A generated program that produced nothing falls through to
                // the plain node rather than losing the prompt.
                if answer.is_some() {
                    return Ok(answer);
                }
            }
        }
        self.try_fire_attached_direct(prompt, attached, model_selector, scope, call)
    }

    fn begin_parallel(
        &self,
        parent: &rebis_lang::ExecutionScope,
        children: &[rebis_lang::ExecutionScope],
    ) -> Result<bool, String> {
        kaos_core::run_graph::emit(&kaos_core::run_graph::Event::Square {
            parent: parent.to_string(),
            children: children.iter().map(ToString::to_string).collect(),
        });
        if let Some(worktrees) = &self.worktrees {
            if let Err(error) = worktrees.begin(parent, children) {
                eprintln!(
                    "rebis: Git isolation unavailable for square {parent}: {error}; \
                     continuing that square sequentially"
                );
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn finish_parallel(
        &self,
        parent: &rebis_lang::ExecutionScope,
        children: &[rebis_lang::ExecutionScope],
    ) -> Result<(), String> {
        kaos_core::run_graph::emit(&kaos_core::run_graph::Event::Join {
            parent: parent.to_string(),
            children: children.iter().map(ToString::to_string).collect(),
        });
        if let Some(worktrees) = &self.worktrees {
            worktrees.finish(parent, children)?;
        }
        Ok(())
    }
}

/// A Rebis rung as the Kaos effort it names.
///
/// The two ladders were made to line up: Rebis writes the four levels an ollama
/// `think` option accepts, and `kaos::think::Think` carries exactly those plus
/// the boolean pair the wrappers already cover. So this is a rename rather than
/// a policy, which is the point — a host that had to invent a mapping would be
/// deciding something the program already said.
const fn rebis_effort(effort: rebis_lang::Effort) -> kaos::think::Think {
    match effort {
        rebis_lang::Effort::Low => kaos::think::Think::Low,
        rebis_lang::Effort::Medium => kaos::think::Think::Medium,
        rebis_lang::Effort::High => kaos::think::Think::High,
        rebis_lang::Effort::Max => kaos::think::Think::Max,
    }
}

/// What one call is allowed to spend on deliberation, from the two things the
/// program said about it and the one thing the session did.
///
/// `None` pins nothing: the host spends what it would have spent, which is what
/// every call did before either wrapper existed.
///
/// The order is what matters, and it is the narrower-wins rule the language
/// states:
///
/// - `>-<` asked for NO deliberation, and nothing overrides that. A gate that
///   needs one token back must not spend three hundred deciding to say it,
///   whatever effort an enclosing form asked for — it is written on the gate
///   precisely to stop that.
/// - `(: level …)` is the only thing that names a rung, so it outranks the
///   session's `--think`, which is a default for calls that said nothing.
/// - `<->` asks for deliberation without naming an amount, so it takes the
///   session's level when there is one and the model's own otherwise. The
///   program asked to think, not how hard.
const fn deliberation(
    thinking: rebis_lang::Thinking,
    effort: Option<rebis_lang::Effort>,
    session: kaos::think::Think,
) -> Option<kaos::think::Think> {
    match (thinking, effort) {
        (rebis_lang::Thinking::Closed, _) => Some(kaos::think::Think::Off),
        (_, Some(level)) => Some(rebis_effort(level)),
        (rebis_lang::Thinking::Kept, None) => Some(if session.enabled() {
            session
        } else {
            kaos::think::Think::On
        }),
        (rebis_lang::Thinking::Unsaid, None) => None,
    }
}

impl RebisOracle<'_> {
    /// Every model call, as the run graph sees it: a `call` line when it
    /// starts, narration attributed to it while it runs, a `done` line when it
    /// ends — live, from inside parallel branches whose language events stay
    /// buffered until their square joins. See `kaos_core::run_graph`.
    fn try_fire_attached_direct(
        &self,
        prompt: &str,
        attached: &[rebis_lang::Attachment],
        model_selector: Option<&str>,
        scope: &rebis_lang::ExecutionScope,
        call: usize,
    ) -> Result<Option<String>, String> {
        use kaos_core::run_graph::{emit, enter_call, CallStatus, Event};
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let scope_key = scope.to_string();
        emit(&Event::Call {
            scope: scope_key.clone(),
            call,
            seq: SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1,
            replay: false,
            prompt: prompt.to_string(),
        });
        let started = std::time::Instant::now();
        let result = {
            let _current = enter_call(&scope_key, call);
            self.try_fire_attached_untraced(prompt, attached, model_selector, scope, call)
        };
        let (status, text) = match &result {
            Ok(Some(answer)) => (CallStatus::Ok, answer.clone()),
            Ok(None) => (CallStatus::Empty, String::new()),
            Err(error) => (CallStatus::Error, error.clone()),
        };
        emit(&Event::Done {
            scope: scope_key,
            call,
            status,
            ms: started.elapsed().as_millis() as u64,
            text,
        });
        result
    }

    /// The underlying node agent, separated so generation/execution can fall
    /// back without recursively entering Chaos Mode again.
    fn try_fire_attached_untraced(
        &self,
        prompt: &str,
        attached: &[rebis_lang::Attachment],
        model_selector: Option<&str>,
        scope: &rebis_lang::ExecutionScope,
        call: usize,
    ) -> Result<Option<String>, String> {
        // The node's identity in the run graph, for output printed from
        // callbacks that may run on another thread than this call's.
        let graph_scope = scope.to_string();
        let selected_model = model_selector.map(Spec::parse);
        let model = selected_model.as_ref().unwrap_or(self.model);
        let model_key = model.canonical();
        let branch_seed = if scope.is_root() {
            String::new()
        } else {
            format!("|{scope}|{call}")
        };
        let mut sampling = kaos::backend::Sampling::seeded(hash_str(&format!(
            "rebis-agent|{}{branch_seed}|{model_key}|{prompt}",
            if self.chaos { "chaos" } else { "normal" },
        )));
        sampling.temperature = kaos::spiral::Polarity::Solar.temperature();
        if let Some(level) = deliberation(
            THOUGHT.with(std::cell::Cell::get),
            EFFORT.with(std::cell::Cell::get),
            kaos_core::config::think(),
        ) {
            sampling = sampling.pin_think(level);
        }
        let agent = self
            .display_sequence
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        // Rebis assembled `prompt` is kept intact. This data envelope gives
        // every provider-backed node the same immutable source/record/scope
        // facts, while dynamic values still arrive through `INPUT`/`RESULT`.
        // The supervisor directive is intentionally excluded from the
        // checkpoint key so replayed prompts remain immutable.
        let workspace = match &self.worktrees {
            Some(worktrees) => worktrees.workspace(scope)?,
            None => std::fs::canonicalize(self.root).unwrap_or_else(|_| self.root.to_path_buf()),
        };
        let attachment_context: Vec<(&str, &str)> = attached
            .iter()
            .map(|file| (file.name.as_str(), file.media_type.as_str()))
            .collect();
        let scope_label = scope.to_string();
        let workspace_label = workspace.display().to_string();
        let checkpoint_agent_prompt =
            kaos_core::chat::render_rebis_agent_context(kaos_core::chat::RebisAgentContext {
                source: self.program_source,
                record: self.initial_record,
                scope: &scope_label,
                model: &model_key,
                workspace: &workspace_label,
                directive: None,
                attachments: &attachment_context,
                node_prompt: prompt,
            });
        let checkpoint_prompt = format!("MODEL {model_key}\n{checkpoint_agent_prompt}");
        if let kaos::rebis_checkpoint::Replay::Hit(answer) =
            self.journal.replay_scoped(scope, call, &checkpoint_prompt)
        {
            println!("checkpoint replayed · Rebis prompt {agent} already complete");
            kaos_core::run_graph::step("checkpoint replayed · answered from the prompt journal");
            let _ = std::io::stdout().flush();
            return Ok(answer);
        }
        if model.kind == Kind::Simulated {
            return Err(
                "simulated provider has no live model — bind this block or the session to a live model"
                    .to_string(),
            );
        }
        if let Err(error) = model.readiness() {
            return Err(format!("model {} unavailable: {error}", model.canonical()));
        }
        let directive = self
            .directive_path
            .as_deref()
            .and_then(kaos::rebis_supervisor::read_directive);
        // Checkpoints above identify the original input. Only the provider
        // projection changes; the runtime archive and all execution values
        // continue to contain the full producer result.
        let projected_prompt = model.project_rebis_input(prompt, REBIS_INPUT_SPAN.get());
        let agent_prompt =
            kaos_core::chat::render_rebis_agent_context(kaos_core::chat::RebisAgentContext {
                source: self.program_source,
                record: self.initial_record,
                scope: &scope_label,
                model: &model_key,
                workspace: &workspace_label,
                directive: directive.as_deref(),
                attachments: &attachment_context,
                node_prompt: &projected_prompt,
            });
        if directive.is_some() {
            println!("supervisor directive active · Rebis run guidance attached");
            let _ = std::io::stdout().flush();
        }
        let mut step = 0usize;
        let live_agent = self
            .live_sequence
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        // `model_call_slice` remains useful telemetry, but crossing it is not
        // a reason to suspend a healthy run. Internal sizing boundaries grow;
        // only input, permission, manual pause, or cancellation may park it.
        let _crossed_call_rung = self.model_call_slice > 0
            && live_agent > 1
            && (live_agent - 1).checked_rem(self.model_call_slice) == Some(0);
        kaos::fold::open(&format!(
            "Rebis agent {agent} · {}",
            prompt.lines().next().unwrap_or("working")
        ));
        // What this whole node spends, however many calls the tool loop makes
        // inside it. The per-step lines below price each step; this prices the
        // node, which is the figure a run desk adds up.
        let node_tokens_before = kaos_core::tokens::snapshot();
        let timeout_s = rebis_timeout_for(prompt.len(), sampling.think, self.allow_tools);
        let model_label = model.label();
        if !self.allow_tools {
            println!(
                "model    generating turn 1 · {model_label} · NORMAL · limit {} · at most {}",
                kaos_core::run_model::clock_secs(timeout_s),
                kaos_core::run_model::clock_secs(
                    kaos_agent::provider::step_budget(std::time::Duration::from_secs(timeout_s))
                        .as_secs()
                ),
            );
            let _ = std::io::stdout().flush();
            let started = std::time::Instant::now();
            let tokens_before = kaos_core::tokens::snapshot();
            // A direct Rebis node is already a complete prompt value. Do not
            // prepend a hidden natural-language contract; the only host
            // addition is the explicit length-delimited data context above.
            let system = "";
            // Counts both ways out of this loop that are not an answer: a
            // transient failure and an empty reply. An always-empty model span
            // this loop forever too, and for the same reason — nothing counted.
            let mut pauses = 0usize;
            let response = loop {
                // Files in scope go on the wire; whatever this provider
                // cannot carry is reported rather than dropped, so an answer
                // about a picture the model never saw is never mistaken for
                // one about a picture it did.
                let (answer, refused) = model.complete_attached(
                    system,
                    &agent_prompt,
                    attached,
                    std::time::Duration::from_secs(timeout_s),
                    Some(sampling),
                );
                for refusal in &refused {
                    println!("attach   not sent · {refusal}");
                }
                match answer {
                    Ok(response) if response.trim().is_empty() && pauses < MAX_PROMPT_PAUSES => {
                        pauses += 1;
                        continue;
                    }
                    Ok(response) => break response,
                    Err(error) if self.pause_failed_prompt(&error, &mut pauses) => continue,
                    Err(error) => {
                        println!("model    failed · {error}");
                        kaos::fold::say(&kaos_core::tokens::checkpoint_line());
                        kaos::fold::close();
                        return Err(error);
                    }
                }
            };
            kaos::fold::open(&format!(
                "model turn 1 · complete response · {}",
                kaos_core::run_model::took(started.elapsed())
            ));
            if response.is_empty() {
                println!("model    (empty response)");
            } else {
                for line in response.lines() {
                    println!("model    {line}");
                }
            }
            kaos::fold::close();
            let spent = kaos_core::tokens::snapshot().since(tokens_before);
            if !spent.is_empty() {
                kaos::fold::say(&kaos_core::tokens::checkpoint_line());
            }
            let _ = std::io::stdout().flush();
            let answer = response.trim().to_string();
            kaos::fold::close();
            return self.finish_prompt(
                scope,
                call,
                &checkpoint_prompt,
                (!answer.is_empty()).then_some(answer),
            );
        }

        let root = workspace;
        let worktree_contract = (!scope.is_root() && self.worktrees.is_some()).then(|| {
            format!(
                "\n\nThis is isolated Rebis branch {scope}. Do not create Git commits, \
                 branches, or worktrees; Kaos reconciles working-tree edits at the square join."
            )
        });

        println!(
            "model    {} · {model_label} · tools enabled · limit {}",
            if self.chaos {
                "Kaos chaos pipeline"
            } else {
                "direct node tool agent"
            },
            kaos_core::run_model::clock_secs(timeout_s)
        );
        let task = format!(
            "You are a Rebis agent operating in this workspace:\n{}\n\n\
             Use the provided tools to inspect the workspace and to perform every file edit or \
             command requested by the instruction. Do not merely describe changes that the \
             instruction asks you to make. Complete the work in this launch directory, verify it \
             when appropriate, and finish with the value that should flow to the next Rebis \
             node:{}\n\n{agent_prompt}",
            root.display(),
            worktree_contract.as_deref().unwrap_or_default(),
        );
        // Shared between the two callbacks: the call marks when it began and
        // the reply reads it, so the label is the model's real wait rather than
        // the loop's bookkeeping around it.
        let turn_started = std::cell::Cell::new(std::time::Instant::now());
        let tool_started = std::cell::Cell::new(std::time::Instant::now());
        let mut on_model_call = |turn: usize| {
            let _node = kaos_core::run_graph::enter_call(&graph_scope, call);
            println!(
                "model    generating turn {turn} · {model_label} · limit {} · at most {}",
                kaos_core::run_model::clock_secs(timeout_s),
                kaos_core::run_model::clock_secs(
                    kaos_agent::provider::step_budget(std::time::Duration::from_secs(timeout_s))
                        .as_secs()
                ),
            );
            let _ = std::io::stdout().flush();
            turn_started.set(std::time::Instant::now());
        };
        let mut on_model_reply = |turn: usize, response: &str| {
            let _node = kaos_core::run_graph::enter_call(&graph_scope, call);
            kaos::fold::open(&format!(
                "model turn {turn} · complete response · {}",
                kaos_core::run_model::took(turn_started.get().elapsed())
            ));
            if response.is_empty() {
                println!("model    (empty response)");
            } else {
                for line in response.lines() {
                    println!("model    {line}");
                }
            }
            kaos::fold::close();
            let _ = std::io::stdout().flush();
        };
        let mut on_tool_start = |tool: &Tool| {
            let _node = kaos_core::run_graph::enter_call(&graph_scope, call);
            tool_started.set(std::time::Instant::now());

            println!("step     working · {}", tool.describe());
            let _ = std::io::stdout().flush();
        };
        // Solve times are heavy-tailed, so restart theory applies here exactly
        // as it does on the `/code` path: a node that fizzles is banished whole
        // and retried on a fresh context, under the opposite polarity, with a
        // Fibonacci-longer budget.
        //
        // **The total does not grow.** `spiral::budgets` splits the step
        // allowance this node already had into rungs, so a node that wanders
        // spends its budget on two or three shorter attempts instead of one long
        // one — which is the whole content of restart theory, and would be an
        // ordinary budget increase if the schedule were additive.
        //
        // A node that CHANGED something is not fizzled and ends the spiral on
        // the first attempt, so the common case pays nothing for this.
        let rungs = kaos::spiral::budgets(max_steps());
        let attempts = rungs.len();
        let mut node_task = task.clone();
        let mut spiralled: Option<kaos::conductor::Session> = None;

        // One bounded Conductor run per node is the only tool mechanism an
        // HTTP backend offers; the appended contract scopes it to one direct
        // node agent, while --chaos keeps the unscoped Kaos pipeline.
        // Bounds the spiral's own re-entry on a transient failure. The spiral
        // bounds its RUNGS; nothing bounded how many times a failed spiral was
        // started over.
        let mut pauses = 0usize;
        let session = 'spiral: loop {
            for (attempt, &steps_budget) in rungs.iter().enumerate() {
                let polarity = kaos::spiral::Polarity::of_attempt(attempt);
                let mut attempt_sampling = sampling;
                if attempt > 0 {
                    attempt_sampling.temperature = polarity.temperature();
                    println!(
                        "model    the node fizzled \u{2014} banished; the spiral turns \
                         ({} stars, {steps_budget} steps, attempt {}/{attempts})",
                        polarity.name(),
                        attempt + 1
                    );
                    let _ = std::io::stdout().flush();
                }
                let session = run_session_with_program(
                    &root,
                    &node_task,
                    model,
                    attempt_sampling,
                    steps_budget,
                    timeout_s,
                    (!self.chaos).then(kaos::conductor::rebis_node_tool_contract),
                    None,
                    attached,
                    false,
                    SessionObservers {
                        on_model_call: &mut on_model_call,
                        on_model_reply: &mut on_model_reply,
                        on_tool_start: &mut on_tool_start,
                        on_step: &mut |event| {
                            let _node = kaos_core::run_graph::enter_call(&graph_scope, call);
                            step += 1;
                            render_step(step, event);
                            println!(
                                "step     complete · {} · detail",
                                kaos_core::run_model::took(tool_started.get().elapsed())
                            );
                            kaos::fold::say(&kaos_core::tokens::checkpoint_line());
                        },
                    },
                    // A node agent inside a program may run programs of its
                    // own — a synchronous value, on its own bounded thread,
                    // under the engine's ceiling — unless this oracle is
                    // itself an agent's program, in which case the tool is not
                    // offered at all.
                    (!self.nested_program).then(|| {
                        let host = self;
                        let graph_scope = graph_scope.clone();
                        let eval: kaos::conductor::RebisEval =
                            std::sync::Arc::new(move |source: &str| {
                                let _node =
                                    kaos_core::run_graph::enter_call(&graph_scope, call);
                                host.eval_for_agent_bounded(source)
                            });
                        eval
                    }),
                );
                // A provider failure is not a fizzle: nothing was learned, and
                // the existing pause protocol already owns that case.
                if session.error.is_some() {
                    spiralled = Some(session);
                    break;
                }
                let last = attempt + 1 == attempts;
                if !kaos::spiral::fizzled(&session) || last {
                    spiralled = Some(session);
                    break;
                }
                // The Gnosis Crossing: the banished self's map survives, so the
                // next attempt does not pay the re-exploration tax that made
                // blind restarts measurably slower.
                let gnosis = kaos::spiral::gnosis(&session);
                node_task = format!(
                    "{task}\n\nYou have attempted this before; that working was banished, \
                     but its gnosis crosses:\n{gnosis}\n\
                     Use the map \u{2014} go straight to what matters, make the change, \
                     verify it, then finish."
                );
            }
            let session = spiralled.take().expect("the spiral ran at least one rung");
            let Some(error) = session.error.as_deref() else {
                if session.final_message.trim().is_empty()
                    && self.pause_failed_prompt("model returned no answer", &mut pauses)
                {
                    continue 'spiral;
                }
                break session;
            };
            let error = if error.to_ascii_lowercase().contains("timed out") {
                format!(
                    "{error}; this Rebis model turn is limited by \
                     KAOS_REBIS_TIMEOUT_S={timeout_s} (raise it for slower models)"
                )
            } else {
                error.to_string()
            };
            println!("model    failed · {error}");
            kaos::fold::say(&kaos_core::tokens::checkpoint_line());
            if !self.pause_failed_prompt(&error, &mut pauses) {
                kaos::fold::close();
                return Err(error);
            }
        };
        // The monologue, in its own fold, before the answer it produced.
        //
        // A reasoning model's thinking was captured and then dropped on the
        // floor: `take_last_reasoning` existed, `<->` turned thinking on to
        // fill it, and nothing ever called it. So a program could ask to think
        // and no reader could ever see what it thought — which makes `<->` a
        // switch with no dial attached.
        //
        // It goes in a fold rather than inline because that is what folds are
        // for and because both front ends already render them: the terminal
        // collapses it, the visual desk shows it as an expandable section, and
        // a pipe gets plain indented text. One protocol, three surfaces, no new
        // wire format to keep in sync.
        //
        // Emitted for every call that produced one rather than only for `<->`.
        // A model reasons whenever the session's effort says it may, and
        // discarding that everywhere except the operator that names it would
        // hide exactly the turns a person is trying to understand — the long
        // ones nobody asked to be long.
        if let Some(thought) = kaos::backend::take_last_reasoning() {
            let lines = thought.lines().count();
            kaos::fold::open(&format!(
                "thinking · {lines} line{}",
                if lines == 1 { "" } else { "s" }
            ));
            for line in thought.lines() {
                println!("thought  {line}");
            }
            kaos::fold::close();
        }
        let answer = session.final_message.trim().to_string();
        if answer.is_empty() {
            println!("model    nothing");
        } else {
            for line in answer.lines() {
                println!("model    {line}");
            }
        }
        // The node's own account, after the tool loop has stopped spending.
        // Said rather than printed, so it leaves the agent's fold and reaches
        // the host reading this stream.
        let spent = kaos_core::tokens::snapshot().since(node_tokens_before);
        if !spent.is_empty() {
            kaos::fold::say(&kaos_core::tokens::checkpoint_line());
        }
        kaos::fold::close();
        self.finish_prompt(
            scope,
            call,
            &checkpoint_prompt,
            (!answer.is_empty()).then_some(answer),
        )
    }
}

struct DryOracle;

impl rebis_lang::Oracle for DryOracle {
    fn fire(&self, _prompt: &str) -> Option<String> {
        None
    }
}

/// `kaos visual [program-or-file]` — the mandala editor. Draw `Rebis`, get
/// Rebis source; or load an existing program onto the canvas.
fn visual_cmd(arg: &str) {
    #[cfg(feature = "visual")]
    {
        // A second front door onto the standalone editor — `kaos-visual` runs
        // the identical code without this app installed at all. A program that
        // does not parse opens as source rather than being refused.
        if let Err(e) = kaos::visual_ui::run(kaos::visual_ui::open(arg)) {
            eprintln!("visual: {e}");
            std::process::exit(1);
        }
    }
    #[cfg(not(feature = "visual"))]
    {
        // Without the window, still report whether the program is drawable.
        // Undrawable is NOT a dead end — the editor opens such a program as
        // source to be repaired — so say so and go on to how to get the editor,
        // rather than exiting on the reader here.
        let arg = arg.trim();
        if !arg.is_empty() {
            let source = std::fs::read_to_string(arg).unwrap_or_else(|_| arg.to_string());
            match kaos::visual::Mandala::from_rebis(&source) {
                Ok(m) => println!("visual: drawable — {} shapes", m.nodes().len()),
                Err(e) => {
                    println!("visual: not drawable yet — {e} · the editor opens it as source")
                }
            }
        }
        eprintln!(
            "kaos visual needs the `visual` feature:\n  \
             cargo install --path . --features visual\n\
             Or run the editor on its own:\n  \
             cargo install --path kaos-visual && kaos-visual"
        );
        std::process::exit(2);
    }
}


/// Every run this machine could pick up again, wherever it was started.
///
/// The registry cannot answer this and was never meant to: `processes::forget`
/// reaps a record the instant its process dies, which is exactly the moment
/// somebody wants the run back. What survives is the sandbox — program, module
/// root, journal, working directory — so that is what this lists.
///
/// It reads only Kaos's own state directory, so it answers the same in every
/// terminal and from every project. That is the point: a run is a thing this
/// machine is doing, not a thing this folder is doing.
fn rebis_runs_cmd() {
    let runs = kaos_core::sandbox::all();
    if runs.is_empty() {
        println!("no runs yet — `kaos rebis run <program>` starts one");
        return;
    }
    println!("{:<12} {:<7} {:<28} PROGRAM", "ID", "STATE", "WHERE");
    for sandbox in runs {
        let Some(manifest) = sandbox.manifest() else {
            continue;
        };
        let id = sandbox
            .dir()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("?")
            .to_string();
        // Liveness comes from the process table, never from bookkeeping: a
        // record can be stale, a pid cannot.
        let state = match kaos_core::processes::get(&id) {
            Some(record) if record.alive() => "running",
            _ => "stopped",
        };
        let answered = manifest
            .checkpoint
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            // Records are tab-separated (`scope<TAB>index<TAB>payload`); the
            // first line is the format banner and is not an answered prompt.
            // Counting every non-empty line reported one too many, which is a
            // small lie in exactly the place someone is deciding whether a
            // resume is worth it.
            .map_or(0, |body| body.lines().filter(|l| l.contains('\t')).count());
        let where_ = manifest.cwd.display().to_string();
        let program = manifest
            .source_path
            .as_ref()
            .map_or_else(|| manifest.label.clone(), |p| p.display().to_string());
        println!(
            "{id:<12} {state:<7} {:<28} {program}",
            short_tail(&where_, 28)
        );
        if answered > 0 {
            println!(
                "{:<12} {:<7} {answered} answered prompts on the journal",
                "", ""
            );
        }
    }
}

/// Keep the end of a path when it will not fit — the tail is what identifies it.
fn short_tail(text: &str, width: usize) -> String {
    let count = text.chars().count();
    if count <= width {
        return text.to_string();
    }
    let kept: String = text.chars().skip(count - (width - 1)).collect();
    format!("…{kept}")
}

/// Start a recorded run again, from wherever the person happens to be standing.
///
/// Everything this needs was already being written and nothing was reading it.
/// The manifest holds the working directory, the module root and the journal;
/// the sandbox holds the program itself. So a resume is not a reconstruction —
/// it is the same program, in the same place, against the same journal, and the
/// prompts already answered are replayed from the journal rather than paid for
/// again.
///
/// `Manifest::working_dir` decides where it lands, and deliberately falls back
/// to the sandbox when the original directory has gone: a moved checkout must
/// not send a run loose in whatever folder the reader is standing in.
fn rebis_resume_cmd(id: &str) {
    if id.is_empty() {
        eprintln!("usage: kaos rebis resume <id>   (`kaos rebis runs` lists them)");
        std::process::exit(2);
    }
    let Some(sandbox) = kaos_core::sandbox::Sandbox::of_process(id).or_else(|| {
        let dir = kaos_core::sandbox::root().join(id);
        dir.is_dir().then(|| kaos_core::sandbox::Sandbox::at(dir))
    }) else {
        eprintln!("no run named {id} — `kaos rebis runs` lists them");
        std::process::exit(2);
    };
    if let Some(record) = kaos_core::processes::get(id) {
        if record.alive() {
            eprintln!(
                "{id} is still running (pid {}) — `kaos processes log {id}` to watch it",
                record.pid
            );
            std::process::exit(2);
        }
    }
    let Some(manifest) = sandbox.manifest() else {
        eprintln!("{id} has no manifest — nothing records where it belongs");
        std::process::exit(2);
    };
    let program = sandbox.program();
    if !program.is_file() {
        eprintln!("{id} has no program to run");
        std::process::exit(2);
    }
    let cwd = manifest.working_dir(&sandbox);
    let mut command =
        std::process::Command::new(std::env::current_exe().unwrap_or_else(|_| "kaos".into()));
    command.arg("rebis").arg("run");
    for flag in &manifest.flags {
        // `--checkpoint` and `--program-root` are re-derived from the manifest
        // below, which is the authority on both; carrying the recorded copies
        // too would put the same flag on twice.
        if flag.starts_with("--checkpoint=") || flag.starts_with("--program-root=") {
            continue;
        }
        command.arg(flag);
    }
    if let Some(root) = manifest.resolved_program_root() {
        command.arg(format!("--program-root={}", root.display()));
    }
    if let Some(checkpoint) = &manifest.checkpoint {
        command.arg(format!("--checkpoint={}", checkpoint.display()));
    }
    command.arg(&program);
    command.current_dir(&cwd);
    // The child is handed its OWN directory back, so it files itself against
    // the same run rather than opening a second one beside it.
    command.env(kaos_core::sandbox::PATH_ENV, sandbox.dir());
    // The model is part of the run's identity, not of the terminal's. Without
    // this a resume from a fresh shell falls back to whatever the config names,
    // and the journal — which keys its entries by the model — matches nothing,
    // so every already-answered prompt is paid for a second time. Measured
    // before this line existed: four replays with the model set, zero without.
    if let Some(model) = &manifest.model {
        command.env("KAOS_MODEL", model);
    }
    println!("resuming {id} in {}", cwd.display());
    if let Some(checkpoint) = &manifest.checkpoint {
        println!("journal  {}", checkpoint.display());
    }
    match command.status() {
        Ok(status) => std::process::exit(status.code().unwrap_or(0)),
        Err(error) => {
            eprintln!("could not resume {id}: {error}");
            std::process::exit(1);
        }
    }
}

fn rebis_cmd(session: &Session, arg: &str) {
    let mut parts = arg.trim().splitn(2, char::is_whitespace);
    let first = parts.next().unwrap_or_default();
    let (visualization, expr_src) = if first == "edit" {
        rebis_screen(parts.next().unwrap_or_default().trim());
        return;
    } else if first == "check"
        && matches!(
            parts.clone().next().unwrap_or_default().trim(),
            "--help" | "-h" | "help"
        )
    {
        rebis_check_help();
        return;
    } else if first == "tree" || first == "mandala" || first == "format" || first == "check" {
        (Some(first), parts.next().unwrap_or_default().trim())
    } else if first == "run"
        && matches!(
            parts.clone().next().unwrap_or_default().trim(),
            "--help" | "-h" | "help"
        )
    {
        rebis_run_help();
        return;
    } else if first == "run" {
        let run_arg = parts.next().unwrap_or_default().trim();
        rebis_run_cmd(session, run_arg);
        return;
    } else if first == "runs" || first == "ls" {
        rebis_runs_cmd();
        return;
    } else if first == "resume" {
        rebis_resume_cmd(parts.next().unwrap_or_default().trim());
        return;
    } else if first == "watch" {
        rebis_watch_cmd(parts.next().unwrap_or_default().trim());
        return;
    } else {
        (None, arg.trim())
    };
    if expr_src.is_empty() {
        eprintln!(
            "usage: kaos rebis edit [file] | tree|mandala|format|check|run <program-or-file>\n\
             \x20      kaos rebis runs | resume <id> | watch [--once] [latest|PID|PATH]"
        );
        std::process::exit(2);
    }
    let mut texts: Vec<String> = Vec::new();
    {
        let piped = piped_record_seed();
        if !piped.trim().is_empty() {
            texts.push(piped);
        }
    }
    let record = rebis_lang::Record::from_texts(&texts);
    if let Some(visualization) = visualization {
        let source = std::fs::read_to_string(expr_src).unwrap_or_else(|_| expr_src.to_string());
        match rebis_lang::parse(&source) {
            Ok(expr) => {
                if visualization == "format" {
                    println!("{}", rebis_lang::pretty_format(&expr));
                } else if visualization == "mandala" {
                    print!("{}", rebis_lang::mandala(&expr));
                } else if visualization == "check" {
                    if std::path::Path::new(expr_src).is_file() {
                        kaos_core::sigils::set_program_root(std::path::Path::new(expr_src));
                        // The run configuration this program will be started
                        // with is part of whether it is ready to run: a typo in
                        // config.rebis stops `kaos rebis run`, so report it here.
                        if let Some(path) = kaos_core::config::locate_program_config(
                            None,
                            Some(std::path::Path::new(expr_src)),
                        ) {
                            match kaos_core::config::ProgramConfig::read(&path) {
                                Ok(config) => println!(
                                    "config    {} · {} run option(s), {} variable(s)",
                                    path.display(),
                                    config.flags.len(),
                                    config.env.len()
                                ),
                                Err(error) => {
                                    eprintln!("rebis: config.rebis: {error}");
                                    std::process::exit(2);
                                }
                            }
                        }
                    }
                    let cwd = std::env::current_dir().unwrap_or_else(|_| ".".into());
                    let root = kaos_core::sigils::execution_root(
                        &cwd,
                        kaos_core::sigils::program_root().as_deref(),
                    );
                    let modules = SigilModules::user(root);
                    match rebis_lang::resolve_modules_checked(&expr, &modules) {
                        Ok(merged) => rebis_check_cmd(&expr, &merged),
                        Err(errors) => {
                            for error in errors {
                                eprintln!("rebis: {error}");
                            }
                            std::process::exit(1);
                        }
                    }
                } else {
                    println!("{}", rebis_lang::REBIS_SIGIL);
                    if record.is_empty() {
                        print!("{}", rebis_lang::tree(&expr));
                    } else {
                        print!("{}", rebis_lang::tree_scored(&expr, &record));
                    }
                }
            }
            Err(error) => {
                eprintln!("rebis: {error}");
                std::process::exit(2);
            }
        }
        return;
    }
    match rebis_lang::run(expr_src, &record) {
        Ok(concept) => {
            println!("score    {:.3}", concept.score);
            println!(
                "terms    {}",
                concept.terms.iter().cloned().collect::<Vec<_>>().join(" ")
            );
            println!("evidence {} line(s)", concept.evidence.len());
            if record.is_empty() {
                println!("note     empty record: scores use the term-coverage fallback");
            }
        }
        Err(e) => {
            eprintln!("rebis: {e}");
            std::process::exit(2);
        }
    }
}

/// `kaos rebis watch [--once] [latest|PID|PATH]`: the live run graph of a run,
/// full-screen, or (`--once`) as a plain-text snapshot. See `src/run_graph_view.rs`.
fn rebis_watch_cmd(arg: &str) {
    let mut once = false;
    let mut spec = String::new();
    // `--call SCOPE:CALL` prints one call's transcript; `--follow` tails it.
    let mut call: Option<(String, bool)> = None;
    let mut words = arg.split_whitespace();
    while let Some(word) = words.next() {
        let mut take = |flag: &str, follow: bool| match word.strip_prefix(flag) {
            Some("") => words.next().map(|value| (value.to_string(), follow)),
            Some(value) => value
                .strip_prefix('=')
                .map(|value| (value.to_string(), follow)),
            None => None,
        };
        if let Some(found) = take("--call", false).or_else(|| take("--follow", true)) {
            call = Some(found);
            continue;
        }
        if word == "--call" || word == "--follow" {
            eprintln!("rebis watch: {word} needs SCOPE:CALL, e.g. {word} s0:b1:0");
            std::process::exit(2);
        }
        match word {
            "--help" | "-h" | "help" => {
                rebis_watch_help();
                return;
            }
            "--once" | "--snapshot" => once = true,
            other if other.starts_with('-') => {
                eprintln!("rebis watch: unknown flag {other} (see kaos rebis watch --help)");
                std::process::exit(2);
            }
            other => spec = other.to_string(),
        }
    }
    #[cfg(feature = "tui")]
    {
        use std::io::IsTerminal;
        if let Some((call, follow)) = call {
            let stdout = std::io::stdout();
            if let Err(error) =
                kaos::run_graph_view::print_call(&spec, &call, follow, &mut stdout.lock())
            {
                eprintln!("rebis watch: {error}");
                std::process::exit(2);
            }
        } else if once || !std::io::stdout().is_terminal() {
            match kaos::run_graph_view::snapshot(&spec) {
                Ok(text) => print!("{text}"),
                Err(error) => {
                    eprintln!("rebis watch: {error}");
                    std::process::exit(2);
                }
            }
        } else if let Err(error) = kaos::run_graph_view::watch(&spec) {
            eprintln!("rebis watch: {error}");
            std::process::exit(2);
        }
    }
    #[cfg(not(feature = "tui"))]
    {
        let _ = (once, spec, call);
        eprintln!("rebis watch: this kaos was built without the `tui` feature");
        std::process::exit(2);
    }
}

fn rebis_watch_help() {
    println!(
        "usage: kaos rebis watch [--once] [latest|PID|PATH]

Watch a Rebis run live: its branch tree, a timeline of every model call and
the focused call in full (prompt, tool steps, answer or error). Parallel runs
included — the run graph is written as calls happen, not when squares join.

  latest   the most recently written graph (default)
  PID      the run process's pid: ~/.kaos/runs/graphs/PID.graph
  PATH     a graph file (a run announces it as `graph PATH` on its stream;
           KAOS_RUN_GRAPH names it when set)
  --once   print a plain-text snapshot (tree, firing calls, recent errors,
           totals) and exit; also what a non-terminal stdout gets
  --call SCOPE:CALL    print one call in full: prompt, everything it printed
                       (narration ▸ and output, with offsets), answer/error.
                       SCOPE:CALL is e.g. root:0 or s0:b1:2 (the tree shows
                       scopes, the detail pane shows #CALL)
  --follow SCOPE:CALL  the same, live: waits for the call, prints its lines
                       as they come (tail -f) and exits when it finishes

Keys: ↑↓ j k move · ←→ h l fold/unfold or switch pane · Tab cycle panes ·
Enter open a call / expand its prompt · , . older/newer call of the node ·
o full-screen output · f follow (or resume live scroll) · / filter and
search (Esc clears) · n N next/prev match · e next error · r next firing ·
+ - 0 zoom · [ ] pan · p pause/resume · s stop (asks) · g G top/bottom ·
? help · q Esc close. A focused branch shows its firing (or latest) call's
output live; scrolling up pauses it, End or f resumes.

In the TUI: G in the run browser, or /watch [latest|PID|PATH]."
    );
}

/// `kaos rebis check --help` / `-h` / `help`.
/// `kaos rebis run --help` / `-h` / `help`.
fn rebis_run_help() {
    println!(
        "usage: kaos rebis run [flags] <program-or-file>

Runs a Rebis program. Flags go BEFORE the program: the first word that is not
a flag starts the program.

  --allow-tools       give agents file and command tools (never implied)
  --auto              keep going and heal: restart supervisor, auto stance
  --chaos             generate a fresh orchestration per prompt (needs tools)
  --think[=level]     reasoning: off, on, low, medium, high, max
  --no-think          no reasoning
  --checkpoint=path   resume from, and keep writing, this prompt journal
  --program-root=dir  where the program's own modules resolve from
  --config=path       use this config.rebis instead of discovering one
  --no-config         ignore config.rebis for this run
  --chat              hold a conversation with the run's `&` inputs
  --sudo              allow shell actions that name sudo
  --attempts=N        chaos attempts
  --depth=mode        chaos depth: panel, full, adaptive, generative
  --dry               structure only, no model calls

config.rebis — how to run a program, kept with the program

  Kaos reads the nearest config.rebis in the program's directory (or the
  --program-root) or any directory above it, whichever host starts the run:
  this terminal, the visual desk's source tab, the TUI, a restart or a resume.
  Each top-level form is one setting; the file is data and is never executed.

    ; run options: the flags above, by name
    (allow-tools)                  ; bare = on, (auto false) = off
    (auto)
    (think max)                    ; --think=max
    (checkpoint \"log/run.checkpoint\")  ; paths are relative to this file

    ; any UPPERCASE name: a Kaos config key or any environment variable
    (KAOS_REBIS_MAX_CONCURRENCY 64)
    (KAOS_MODEL \"openrouter:z-ai/glm-5.3-flash\")
    (MY_PROGRAM_SETTING on)
    (KAOS_REBIS_MAX_CALLS \"\")      ; empty = unset, back to the default

  Precedence, highest first: flags typed on this command line, config.rebis,
  the environment, settings.env beside the program, ~/.config/kaos/config, the
  built-in default. config.rebis therefore beats the global config and
  whatever a host passed down; type a flag to override it once.

  KAOS_PROGRAM_CONFIG=path names a file, KAOS_PROGRAM_CONFIG=off disables it.
  A config.rebis that names (allow-tools) grants tools to every run of the
  programs beneath it: treat it like any file that can run commands.
  `kaos rebis check` validates it. Full reference: docs/CONFIGURATION.md."
    );
}

fn rebis_check_help() {
    println!(
        "usage: kaos rebis check <program-or-file>

Three offline static checks, without executing the program:

  category  resolve imports, infer macro types and check declarations
            `(_ f DOMAIN CODOMAIN)` and pure `(__ TYPE TERM)` forms.
            Missing, malformed or cyclic imports fail the check.
            `kaos rebis run` also enforces type checking before execution.

            A fourth operand, `(_ f DOMAIN CODOMAIN MAX)`, declares a
            character ceiling on f's own answer. Unlike DOMAIN/CODOMAIN
            this can't be known before f actually answers, so it is
            enforced at RUN time (not by `check`, which only reads the
            program): over budget, f's answer becomes nothing rather
            than a silent truncation, and the violation is reported.

  budget    a context-size checker. Set KAOS_REBIS_CHECK_MAX_WORDS and/or
            KAOS_REBIS_CHECK_MAX_BRANCHES to flag a prompt or a []
            mediator whose static shape would exceed them. Unset by
            default. Budget and guard checks inspect the submitted source;
            imported templates are not checked outside their call context.

  config    the program's run configuration: the nearest config.rebis in
            its directory or above (see `kaos rebis run --help` and
            docs/CONFIGURATION.md). Reported when found; a malformed one
            fails the check, as it would stop the run.

  guards    every `><` (generate-and-run) not protected by `%`, `{{}}`,
            or `@`. Generated source is executable authority the moment
            it parses; docs/AGENT_GUIDE.md says to bound it with a lazy
            gate, an imaginary space, or an invariant - this flags the
            `><` calls that have none of the three. Purely advisory,
            like budget: never enforced at run time, only reported here.

Objects are Rebis expressions, not a separate type language:

  (? A)          a parametric type variable
  (.. A B)       a sum of tagged alternatives
  0 / 1          empty / unit type
  A              a user-defined object name
  (-> A B)       the type of a MORPHISM from A to B (a macro passed as a
                 value, not called) - real notation: A -> B
  ([Tag] A B)    a tagged product, []'s own shape reused as a type -
                 real notation: Tag<A, B>
  (* Tag A)      A marked by Tag, *'s own reading reused - real
                 notation: Tag A

These nest freely, e.g. a mediator that takes two tagged workers:
  (_ arbitrate ([Panel] (-> Evidence (* Reviewed Finding))
                        (-> Evidence (* Reviewed Finding)))
               (* Notarized Verdict))

Full account, worked examples, and the notation table: rebis-lang's
docs/CATEGORY.md and its new paper, paper/category-paper.md."
    );
}

/// `kaos rebis check <program-or-file>` — the category-theoretic type
/// checker on the resolved module graph, plus source-local budget and guard
/// checks. Imported templates may rely on their caller's guard and budget
/// context, so those advisory checks retain the submitted source as input.
///
/// Read from `KAOS_REBIS_CHECK_MAX_WORDS`/`KAOS_REBIS_CHECK_MAX_BRANCHES`
/// when set, so a caller who wants the budget check to actually flag
/// something does not need a code change to try one.
fn rebis_check_cmd(expr: &rebis_lang::Expr, resolved: &rebis_lang::Expr) {
    let category_diagnostics = rebis_lang::typecheck(resolved);
    if category_diagnostics.is_empty() {
        println!("category  no mismatches (declare a signature with `(_ f A B)` to check one)");
    } else {
        for diagnostic in &category_diagnostics {
            println!("category  {}", diagnostic.message);
        }
    }

    let env_usize = |name: &str| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
    };
    let budget = rebis_lang::Budget {
        max_words_per_prompt: env_usize("KAOS_REBIS_CHECK_MAX_WORDS").unwrap_or(usize::MAX),
        max_branch_fanin: env_usize("KAOS_REBIS_CHECK_MAX_BRANCHES").unwrap_or(usize::MAX),
    };
    let (_, budget_diagnostics) = rebis_lang::check_budget(expr, &budget);
    if budget.max_words_per_prompt == usize::MAX && budget.max_branch_fanin == usize::MAX {
        println!(
            "budget    no limit set (KAOS_REBIS_CHECK_MAX_WORDS / KAOS_REBIS_CHECK_MAX_BRANCHES)"
        );
    } else if budget_diagnostics.is_empty() {
        println!("budget    within limits");
    } else {
        for diagnostic in &budget_diagnostics {
            println!("budget    {}", diagnostic.message);
        }
    }

    let guard_diagnostics = rebis_lang::check_generation_guards(expr);
    if guard_diagnostics.is_empty() {
        println!("guards    every `><` is guarded (or there is none)");
    } else {
        for diagnostic in &guard_diagnostics {
            println!("guards    {}", diagnostic.message);
        }
    }

    if !category_diagnostics.is_empty()
        || !budget_diagnostics.is_empty()
        || !guard_diagnostics.is_empty()
    {
        std::process::exit(1);
    }
}

/// How long a run must last to count as having done work.
const RESTART_MIN_S: u64 = 30;
/// Carried across the re-exec, because the new process is the only place the
/// count can live — there is no supervisor holding it.
const RESTART_COUNT_ENV: &str = "KAOS_REBIS_RESTART_COUNT";

/// How many consecutive no-work restarts the supervisor allows before it stops.
///
/// [`restart_in_place`] has always DOCUMENTED this guard - "enough of those in
/// a row and the loop stops" - and never had it. `crashes` was compared against
/// nothing, so the ladder simply climbed, clamped at a fifteen-minute wait, and
/// re-exec'd forever. A run was found at recovery attempt 47 after twelve hours,
/// having done no work in any of them, re-sending a full turn at a shared model
/// on every rung; every new run then queued behind it.
///
/// Twelve rungs is roughly one and three quarter hours of trying, which covers
/// a server reboot or a network outage and does not cover a program that cannot
/// succeed. Raise it with `KAOS_REBIS_MAX_RECOVERIES` for a longer outage.
const RESTART_MAX_CRASHES: u64 = 12;

/// Operator override for [`RESTART_MAX_CRASHES`].
const RESTART_MAX_ENV: &str = "KAOS_REBIS_MAX_RECOVERIES";

/// How long to wait before recovery attempt `crashes`, in seconds.
///
/// Fibonacci rungs of ten seconds, clamped so a long outage polls every two minutes.
/// Pulled out of [`restart_in_place`] so the ladder and its cap can be tested
/// without execing anything.
fn recovery_delay(crashes: u64) -> u64 {
    let (mut a, mut b) = (1u64, 1u64);
    for _ in 1..crashes {
        (a, b) = (b, a.saturating_add(b).min(12));
    }
    10 * a.min(12)
}

/// Whether the supervisor should stop rather than start another process.
fn recovery_exhausted(crashes: u64) -> bool {
    let limit = kaos::config::positive_number(RESTART_MAX_ENV).unwrap_or(RESTART_MAX_CRASHES);
    crashes > limit
}

/// Start the next process, in place, when a program asks to run forever.
///
/// A Rebis program has no I/O, so it cannot relaunch itself, and it should not
/// be able to: that is the property that makes the language safe to hand a
/// model. But the expansion budget is finite by design, so a loop written never
/// to end still ends, and something has to start the next one.
///
/// That something used to be a shell script the person had to install, plus a
/// LaunchAgent to survive a reboot — which meant "run this program" was three
/// steps, two of them documented somewhere other than the program. A run that
/// only works when the operator remembers the other two does not work.
///
/// So the host does it. `exec` rather than spawn-and-exit: one process, replaced
/// in place, so there is no parent left holding a pipe and no pid churn for
/// anything watching. The prompt journal makes it cheap — the next process
/// replays every completed call and continues from the cut.
///
/// The guard is the whole difference between a supervisor and a hot loop. A run
/// that ends in under two minutes did no work — a refused precondition, a
/// missing binary, a program that cannot parse — and restarting it immediately
/// just burns the machine reporting the same thing. Enough of those in a row and
/// the loop stops, leaving the last failure on screen where a person will read
/// it.
#[cfg(unix)]
fn restart_in_place(started: std::time::Instant, exit_code: i32, registration: Option<&str>) {
    use std::os::unix::process::CommandExt as _;

    if !kaos::config::enabled("KAOS_REBIS_RESTART") {
        return;
    }
    let ran = started.elapsed().as_secs();
    let worked = exit_code == 0 || ran >= RESTART_MIN_S;
    let crashes = if worked {
        0
    } else {
        std::env::var(RESTART_COUNT_ENV)
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0)
            .saturating_add(1)
    };
    if crashes > 0 {
        // Heal before retrying, or this is not recovery but repetition.
        //
        // The journal records a prompt that answered NOTHING as well as one
        // that answered, and replay is faithful: the next process reaches the
        // same prompt, replays the same nothing, and fails in the same place.
        // A supervisor that re-execs without dropping that tail re-enacts the
        // failure on every rung of the ladder, forever, which looks exactly
        // like a supervisor working hard.
        //
        // Only on a run that did no work. A successful or long run's journal is
        // its record of what is already paid for and is never touched.
        // `from_env` answers an in-memory journal when no path is set, whose
        // discard is a no-op — so a run with no checkpoint file needs no guard
        // here.
        let dropped = kaos::rebis_checkpoint::PromptJournal::from_env().discard_unanswered_tail();
        if dropped > 0 {
            eprintln!(
                "rebis: dropped {dropped} journaled step(s) that answered nothing,                  so the retry continues instead of repeating"
            );
        }
        // Never turn infrastructure trouble into a terminal program. The wait
        // climbs on Fibonacci rungs while polling at least every two
        // minutes, so recovery remains responsive even after a long outage.
        // The guard this function has always described. Checked BEFORE the
        // wait, so a run that is out of rungs stops now rather than sleeping
        // two minutes first in order to stop then.
        if recovery_exhausted(crashes) {
            eprintln!(
                "rebis: stopping after {crashes} consecutive recoveries that did no work · \
                 the failure above is the one to read · \
                 raise {RESTART_MAX_ENV} to keep trying through a longer outage"
            );
            return;
        }
        let delay = recovery_delay(crashes);
        eprintln!(
            "rebis: run ended after {ran}s having done no work · \
             recovery attempt {crashes} · waiting {delay}s"
        );
        std::thread::sleep(std::time::Duration::from_secs(delay));
    } else if ran < RESTART_MIN_S {
        // A SUCCESSFUL short run, which the crash guard above deliberately does
        // not count — and which, left alone, is a hot loop. `|1|` answers in a
        // millisecond and would relaunch a thousand times a second, pinning a
        // core to no purpose; the shell supervisor this replaces has the same
        // hole and only escapes it because a real round takes minutes.
        //
        // So the floor is on the RESTART, not on the failure: whatever happened,
        // the next process starts no sooner than `RESTART_MIN_S` after this one
        // did. A program that genuinely wants to spin faster than that wants a
        // loop inside it, not a new process each time.
        let delay = RESTART_MIN_S - ran;
        println!("restart  run finished in {ran}s · next process in {delay}s");
        let _ = std::io::stdout().flush();
        std::thread::sleep(std::time::Duration::from_secs(delay));
    }
    let mut argv = std::env::args_os();
    let Some(program) = argv.next() else {
        return;
    };
    println!("restart  ▶ starting the next process · completed calls replay");
    let _ = std::io::stdout().flush();
    // Dropped HERE rather than before the wait: the record has to outlive the
    // backoff so a waiting run stays visible, and has to be gone before the
    // next process registers itself so a restarting run is one line in a list
    // rather than a growing pile.
    if let Some(id) = registration {
        let _ = kaos_core::processes::forget(id);
    }
    // Only returns on failure to exec, in which case the caller exits normally
    // and the run is simply over.
    let error = std::process::Command::new(program)
        .args(argv)
        .env(RESTART_COUNT_ENV, crashes.to_string())
        .exec();
    eprintln!("rebis: could not restart: {error}");
}

#[cfg(not(unix))]
fn restart_in_place(_started: std::time::Instant, _exit_code: i32, _registration: Option<&str>) {}

/// Where this run's prompt journal lives, or that it has none.
///
/// An explicit `--checkpoint=path` always wins. Without one, `--auto` derives
/// a path from the source FILE — never from inline source, which has no
/// stable identity across invocations to key a file on — because auto's whole
/// promise is surviving a crash via `restart_in_place`, and that promise was
/// hollow without a journal: the supervisor already calls
/// `discard_unanswered_tail` on restart, against a journal that was always
/// empty because nothing here had ever given it a file to persist to. A plain
/// run without `--auto` gets no journal unless one is named, which is
/// unchanged from before this flag existed — checkpointing is opt-in.
///
/// This is the whole DECISION, kept separate from spending it (creating the
/// directory, exporting the variable) so the decision is testable without a
/// filesystem or an environment in the way.
fn resolve_checkpoint_path(
    explicit: Option<&str>,
    auto: bool,
    source_arg: &str,
) -> Option<std::path::PathBuf> {
    explicit.map(std::path::PathBuf::from).or_else(|| {
        (auto && std::path::Path::new(source_arg).is_file()).then(|| {
            kaos_core::run_model::store::checkpoint_path_for_source(std::path::Path::new(
                source_arg,
            ))
        })
    })
}

/// Fold a program's `config.rebis` into this invocation.
///
/// Returns the argument string to parse: the file's run options first, then
/// the typed arguments, so a flag typed on this command line wins over the
/// file (the flag loop lets a later `--think=` replace an earlier one). The
/// file's variables are applied here, before anything reads the environment —
/// `chaos` and `auto` are resolved from it on the very next lines — and they
/// OVERRIDE what is already there. See `kaos_core::config::PROGRAM_CONFIG` for
/// the precedence and why.
///
/// Every host reaches this: the terminal names the file, the visual desk's
/// source tab and the TUI buffer pass `--program-root=`, and restart and resume
/// re-run this same command. So one reader here serves them all.
fn with_program_config(arg: &str) -> String {
    let mut explicit: Option<std::path::PathBuf> = None;
    let mut disabled = false;
    let mut root: Option<std::path::PathBuf> = None;
    let mut rest = arg.trim();
    loop {
        let mut parts = rest.splitn(2, char::is_whitespace);
        let flag = parts.next().unwrap_or_default();
        if !flag.starts_with("--") {
            break;
        }
        if flag == "--no-config" {
            disabled = true;
        } else if let Some(path) = flag.strip_prefix("--config=") {
            explicit = Some(std::path::PathBuf::from(path));
        } else if let Some(path) = flag.strip_prefix("--program-root=") {
            root = Some(std::path::PathBuf::from(path));
        }
        rest = parts.next().unwrap_or_default().trim();
    }
    if disabled {
        return arg.to_string();
    }
    let program = std::path::Path::new(rest);
    let start = root.or_else(|| program.is_file().then(|| program.to_path_buf()));
    let Some(path) =
        kaos_core::config::locate_program_config(explicit.as_deref(), start.as_deref())
    else {
        return arg.to_string();
    };
    let config = match kaos_core::config::ProgramConfig::read(&path) {
        Ok(config) => config,
        // Fatal, unlike a malformed settings.env: this file says HOW to run —
        // with tools or without, which model, how wide — and running anyway
        // would run some other way than the person wrote down.
        Err(error) => {
            eprintln!("rebis: config.rebis: {error}");
            std::process::exit(2);
        }
    };
    config.apply_env();
    println!("config {}", config.path.display());
    let _ = PROGRAM_CONFIG_USED.set(config.path.display().to_string());
    if config.flags.is_empty() {
        arg.to_string()
    } else {
        format!("{} {}", config.flags.join(" "), arg.trim())
    }
}

/// The config.rebis this run applied, for the run graph's header.
static PROGRAM_CONFIG_USED: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Opt-in: tool-using `[]` branches run concurrently in ONE working tree.
/// See the decision in `rebis_run_cmd` and docs/CONFIGURATION.md.
const SHARED_PARALLEL_KEY: &str = "KAOS_REBIS_SHARED_PARALLEL";

fn rebis_run_cmd(session: &Session, arg: &str) {
    let started = std::time::Instant::now();
    let configured = with_program_config(arg);
    let arg = configured.as_str();
    let mut dry = false;
    let mut allow_tools = false;
    let mut think = None;
    // `--chaos` is now one spelling of a stance that also has an environment
    // variable and a config key, so a run launched from a chaos-mode host is in
    // chaos mode without the host restating the flag. The flag can still turn it
    // on for one invocation; it is a set, never a clear, so `--chaos` and
    // `KAOS_CHAOS=1` cannot disagree.
    let mut chaos = kaos_core::chaos::enabled();
    // Same shape as the chaos stance, for the same reason: a run launched from
    // an auto host is in auto without the host restating the flag, and the flag
    // can still adopt it for one invocation. A set, never a clear.
    let mut auto = kaos_core::auto::enabled();
    // An explicit journal path, or none — see the resolution below, past the
    // flag loop, where `--auto` without one gets a derived path rather than
    // silence. `None` here means "not named on the command line", not "off";
    // whether checkpointing happens at all is decided after the loop, once
    // `auto` and `source_arg` are both settled.
    let mut checkpoint: Option<String> = None;
    // The directory this program's imports resolve against, STATED rather than
    // inferred. See the flag arm below for why a host ever has to say.
    let mut program_root: Option<String> = None;
    // `None` means "not named on this invocation" — the env/config-resolved
    // default (`kaos_core::chaos::attempts`/`depth`) applies, exactly like
    // `think` above.
    let mut attempts: Option<usize> = None;
    let mut depth: Option<String> = None;
    let mut source_arg = arg.trim();
    loop {
        let mut parts = source_arg.splitn(2, char::is_whitespace);
        let flag = parts.next().unwrap_or_default();
        let rest = parts.next().unwrap_or_default().trim();
        match flag {
            "--dry" => dry = true,
            // Consumed by `with_program_config` before this loop runs; kept
            // as arms so they are not refused as unknown flags here.
            "--no-config" => {}
            path if path.starts_with("--config=") => {}
            "--allow-tools" => allow_tools = true,
            "--chaos" => chaos = true,
            // Full auto: keep going and heal what can be healed, rather than
            // ending and waiting for a person. It turns on the restart
            // supervisor below, and the stance is exported so every run this
            // one opens beneath itself inherits it.
            //
            // It does NOT widen authority. `--allow-tools` stays a separate,
            // explicit flag, because authority on this path never STOPS a run —
            // it only bounds what the run may do — so there is nothing here for
            // auto to unblock, and granting the shell silently would be a
            // safety change wearing a convenience flag's clothes.
            "--auto" => auto = true,
            // Resume from, and keep writing to, a durable prompt journal —
            // the same mechanism a hosted run already gets from the visual
            // desk (`KAOS_REBIS_CHECKPOINT`), now reachable from a bare
            // `kaos rebis run` too. Every prompt this run fires is checked
            // against it before firing and committed to it after, so a
            // second invocation naming the same path answers already-fired
            // prompts from the file instead of paying for them again — the
            // rest of the program runs exactly as it would have, having
            // simply arrived at each answer for free.
            //
            // This was always live in the Oracle — `try_fire_attached_direct`
            // already calls `replay_scoped`/`commit` unconditionally — and
            // always inert on this path, because nothing here ever set the
            // variable it reads. The mechanism was finished; only the door to
            // it from the command line was missing.
            path if path.starts_with("--checkpoint=") => {
                checkpoint = Some(path.trim_start_matches("--checkpoint=").to_string());
            }
            // Where the program LIVES, when that is not where its source is.
            //
            // A program's own directory is how `(# loki/tools)` resolves, and
            // `kaos rebis run rebis/main.rebis` infers it from the file. Two
            // hosts cannot: the TUI runs the editor BUFFER, so the argument is
            // Rebis text with no directory at all, and the visual desk runs a
            // snapshot it wrote to the temp dir, so the directory it infers
            // holds nothing. Either way the fetched `std/` modules still
            // resolve from the cache while the program's own modules stop
            // resolving at all - a failure that reads as a dozen undefined
            // macros rather than as a missing directory. The surface that
            // spawned this child is the one that knows where the file came
            // from, so it says.
            path if path.starts_with("--program-root=") => {
                program_root = Some(path.trim_start_matches("--program-root=").to_string());
            }
            // Be in a conversation with the run rather than reading it after.
            //
            // Every `&` is a question for a person, and a headless run can only
            // block in its input seam waiting for one. That is right for a
            // supervised job and wrong for anything where answering IS the work.
            // The flag is carried in the environment because the surface that
            // opens the chat is the one that spawned this process — the visual
            // desk and the terminal both launch `kaos rebis run`, and both read
            // it back rather than each inventing a channel.
            "--chat" => std::env::set_var("KAOS_RUN_AS_CHAT", "1"),
            // Elevation, asked for explicitly and per invocation. Without it a
            // shell action naming sudo is refused with a reason rather than
            // run — a guardrail against accident, not a sandbox.
            "--sudo" => std::env::set_var("KAOS_ALLOW_SUDO", "1"),
            "--think" => think = Some(kaos::think::Think::On),
            "--no-think" => think = Some(kaos::think::Think::Off),
            // `--think=low` names an effort. Reasoning and the answer share one
            // token budget, so the level is how a caller leaves room for the
            // reply — see `kaos_core::think`. Bare `--think` stays exactly what
            // it was, so nothing that already worked has to change.
            level if level.starts_with("--think=") => {
                let named = level.trim_start_matches("--think=");
                match kaos::think::Think::from_command(named, kaos::think::Think::Off) {
                    Some(level) => think = Some(level),
                    None => {
                        eprintln!(
                            "rebis: `{named}` is not a thinking level \
                             (off, on, low, medium, high, max)"
                        );
                        std::process::exit(2);
                    }
                }
            }
            // `--attempts=N` and `--depth=escalate|panel|full|adaptive|generative` — the same
            // per-invocation override shape `--think=level` uses, for the
            // two other chaos-mode settings otherwise reachable only
            // through the environment or `kaos config`.
            level if level.starts_with("--attempts=") => {
                let named = level.trim_start_matches("--attempts=");
                match named.parse::<usize>() {
                    Ok(n) if n > 0 => attempts = Some(n),
                    _ => {
                        eprintln!("rebis: `{named}` is not a positive integer");
                        std::process::exit(2);
                    }
                }
            }
            level if level.starts_with("--depth=") => {
                let named = level.trim_start_matches("--depth=");
                if !["escalate", "panel", "full", "adaptive", "generative"].contains(&named) {
                    eprintln!(
                        "rebis: `{named}` is not a depth (panel, full, adaptive, generative)"
                    );
                    std::process::exit(2);
                }
                depth = Some(named.to_string());
            }
            // An unknown flag is a mistake, not a program. Falling through
            // silently made `--model x prog.rebis` parse as Rebis SOURCE and
            // report success having run nothing — the failure looked exactly
            // like a program that legitimately produced no output.
            unknown if unknown.starts_with("--") => {
                eprintln!(
                    "rebis: unknown flag `{unknown}`\n\
                     usage: kaos rebis run [--dry] [--allow-tools] [--chaos] [--auto] [--checkpoint=path] [--program-root=dir] [--config=path|--no-config] [--chat] [--sudo] [--think[=level]|--no-think] [--attempts=N] [--depth=panel|full|adaptive|generative] <program-or-file>\n\
                     the model is chosen with KAOS_MODEL, e.g. KAOS_MODEL=claude:opus5"
                );
                std::process::exit(2);
            }
            _ => break,
        }
        source_arg = rest;
    }
    if source_arg.is_empty() {
        eprintln!("usage: kaos rebis run [--dry] [--allow-tools] [--chaos] [--auto] [--checkpoint=path] [--program-root=dir] [--config=path|--no-config] [--chat] [--sudo] [--think[=level]|--no-think] [--attempts=N] [--depth=panel|full|adaptive|generative] <program-or-file>");
        std::process::exit(2);
    }
    if !dry && chaos && !allow_tools {
        eprintln!(
            "rebis: chaos mode can edit files and run commands; approve with `--allow-tools`"
        );
        std::process::exit(4);
    }
    if !dry {
        // This child owns one Rebis run, so its explicit authority applies to
        // every direct or chaos agent beneath it without duplicate prompts.
        std::env::set_var("KAOS_ALLOW_TOOLS", if allow_tools { "1" } else { "0" });
    }
    // The resolved stance, not the flag: a run that reached chaos through the
    // config still passes it down, and a run that did not is not put into chaos
    // by a variable the launcher forgot to clear.
    std::env::set_var(
        kaos_core::chaos::ENABLE_ENV,
        kaos_core::chaos::export(chaos),
    );
    // The resolved stance, exported unconditionally so a child cannot inherit
    // auto from a parent that had it while this run does not.
    std::env::set_var(kaos_core::auto::ENABLE_ENV, kaos_core::auto::export(auto));
    if auto {
        // Auto IS the restart supervisor, on this path. `restart_in_place`
        // already knew how to continue a program past the end of its expansion
        // budget and past a crash, on a Fibonacci ladder that never gives up —
        // it just had to be asked for by name, in a variable most people
        // running one program would never find.
        std::env::set_var("KAOS_REBIS_RESTART", "1");
    }
    if let Some(think) = think {
        // The label, which is what `config::think` reads back — and for `on`/`off`
        // that is a value the old boolean reader also understood, so a child of
        // an older build is not confused by a newer parent.
        std::env::set_var("KAOS_THINK", think.label());
    }
    // Same shape as `--think`: unset means "let the environment/config answer
    // stand", not "clear it" — a run launched from a host that already set
    // `KAOS_CHAOS_ATTEMPTS`/`KAOS_CHAOS_DEPTH` keeps that setting unless this
    // one invocation names its own.
    if let Some(attempts) = attempts {
        std::env::set_var(kaos_core::chaos::ATTEMPTS_ENV, attempts.to_string());
    }
    if let Some(depth) = depth {
        std::env::set_var(kaos_core::chaos::DEPTH_ENV, depth);
    }
    // A stated root wins over the file's own directory: a host that handed
    // over a snapshot knows where the program really lives, and the snapshot's
    // directory does not.
    let stated_root = program_root
        .as_deref()
        .map(str::trim)
        .filter(|root| !root.is_empty())
        .map(std::path::PathBuf::from);
    if let Some(root) = &stated_root {
        if root.is_dir() {
            kaos_core::sigils::set_program_root(root);
        } else {
            eprintln!(
                "rebis: --program-root={} is not a directory",
                root.display()
            );
            std::process::exit(2);
        }
    }
    let source = if std::path::Path::new(source_arg).is_file() {
        // A program carries its own MODULES, for the same reason it carries its
        // own settings: `rebis/main.rebis` importing `(# loki/grow)` means
        // `rebis/loki/grow.rebis`, and the directory the importing file sits in
        // is the most specific answer there is. Recorded before anything
        // resolves, so the first import already sees it.
        if stated_root.is_none() {
            kaos_core::sigils::set_program_root(std::path::Path::new(source_arg));
        }
        // A program carries its own settings. Loaded before the limits below
        // are read, because the budget is one of them — and loaded only for a
        // FILE, since a program given as source on the command line has no
        // directory to carry anything in.
        //
        // This is what makes `kaos rebis run prog.rebis` sufficient on its own.
        // Before it, a program whose loop is written never to end still stopped
        // after about one round unless the person launching it knew to export
        // an expansion budget first, and the only place that was written down
        // was the program's README.
        match kaos::config::load_beside(std::path::Path::new(source_arg)) {
            Ok(Some(path)) => println!("settings {}", path.display()),
            Ok(None) => {}
            // Not fatal: the program is readable and its defaults are usable.
            // Refusing to run something because a settings file it may not need
            // is malformed would trade a working run for a strict one.
            Err(error) => eprintln!("rebis: could not read program settings: {error}"),
        }
        match std::fs::read_to_string(source_arg) {
            Ok(source) => source,
            Err(error) => {
                eprintln!("rebis: could not read {source_arg}: {error}");
                std::process::exit(2);
            }
        }
    } else {
        source_arg.to_string()
    };
    // Resolve the checkpoint journal, if this run gets one. See
    // `resolve_checkpoint_path` for the decision; this just spends it.
    let checkpoint_path = resolve_checkpoint_path(checkpoint.as_deref(), auto, source_arg);
    if let Some(path) = &checkpoint_path {
        if let Some(parent) = path.parent() {
            if let Err(error) = std::fs::create_dir_all(parent) {
                eprintln!(
                    "rebis: could not create {}: {error} — continuing without a checkpoint",
                    parent.display()
                );
            } else {
                std::env::set_var(kaos::rebis_checkpoint::PATH_ENV, path.display().to_string());
                println!("checkpoint {}", path.display());
            }
        }
    } else if auto {
        // `--auto` promises a run survives a crash, and `resolve_checkpoint_path`
        // can only keep that promise for a program passed as a FILE — inline
        // source has no stable identity to key a journal on. That is the right
        // decision and it was being taken in SILENCE, which is the defect: a run
        // launched with `--auto` and an inline program looks protected, is not,
        // and finds out by losing a cycle.
        //
        // Measured: a supervised run was killed seven hours into cycle 2. The
        // ledger recorded `state/checkpoints/cycle-000002.journal` as its
        // checkpoint; no such file had ever been written, because the program
        // came in on the command line. Every answered prompt of that cycle was
        // re-paid on the next start.
        eprintln!(
            "note     --auto has no journal for an inline program, so a crash \
             re-pays this run from the top; pass the program as a file, or name \
             one with --checkpoint=<path>, to make restarts resumable"
        );
    }
    // Register this run where any later Kaos can find it — a different terminal,
    // a restarted desk, a `kaos processes` in a script.
    //
    // The registry held only DETACHED runs, so a run the visual desk started as
    // one of its own jobs lived in that desk's memory and nowhere else. Close
    // the desk and the child kept going: still running, still holding its model,
    // and invisible to every surface including the one that started it. Observed
    // as a `kaos rebis run` parked eight and a half hours inside a model read,
    // holding a 23GB model resident on a 16GB card, while a person opened Kaos,
    // saw nothing running, and began work that then contended with it.
    //
    // Registering from the CHILD rather than the parent is the whole point: the
    // case that matters is the parent being gone, and a list kept by the parent
    // cannot survive it. The record outlives whoever spawned it and liveness is
    // read from the process table, so no bookkeeping has to be trusted.
    let registration = kaos_core::processes::register_self(
        &format!(
            "rebis {}",
            if std::path::Path::new(source_arg).is_file() {
                source_arg.to_string()
            } else {
                source
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(60)
                    .collect()
            }
        ),
        std::env::args().collect(),
    );
    // A run the desk spawned had its stream written into its registry log from
    // the parent side; a run that registered ITSELF — one launched from a
    // shell, the kind nobody is watching in a terminal when it matters — had a
    // log file nobody would ever write. The registry now links that empty log
    // to wherever the launcher's redirect points, so an adopted row shows the
    // work instead of a blank stream (see `bind_own_output`).
    if let Some(id) = &registration {
        let _ = kaos_core::processes::bind_own_output(id);
    }
    // And file this run's own directory against that registration, so the id
    // above is a way back to the WORK and not merely to a pid.
    //
    // Written here, by the child, for the same reason the registration is: the
    // link needs both halves, and only this process holds both. A launcher
    // that claimed the identity itself can file the link before the spawn (and
    // does) — but an attached run's identity is minted right here, inside
    // `register_self`, and its parent never learns it. Without this, the
    // ordinary kind of run — the one nobody backgrounded — was the one a later
    // Kaos could not pick up: it had a record, and nothing the record pointed
    // at. See `kaos_core::sandbox::PATH_ENV`.
    // A run launched from a shell has no sandbox handed to it, and until now
    // that meant it had no way back: the desk's runs were resumable and the
    // ones started by a supervisor or by hand were not. Which is backwards —
    // the unattended run is the one most likely to be picked up somewhere else.
    //
    // So a run without a directory opens its own. Same shape as the desk's, in
    // the same place, filed the same way; the only difference is who asked.
    let sandbox = kaos_core::sandbox::from_env().or_else(|| {
        let sandbox = kaos_core::sandbox::Sandbox::create().ok()?;
        let _ = sandbox.write_program(&source);
        let _ = sandbox.write_manifest(&kaos_core::sandbox::Manifest {
            cwd: std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")),
            program_root: stated_root.clone(),
            source_path: std::path::Path::new(source_arg)
                .is_file()
                .then(|| std::fs::canonicalize(source_arg).unwrap_or_else(|_| source_arg.into())),
            checkpoint: checkpoint_path.clone(),
            parent: None,
            label: source.lines().next().unwrap_or("rebis").trim().to_string(),
            // Filled in immediately below, by the same code that fills it in
            // for a desk-launched run — there is only one place that knows.
            flags: Vec::new(),
            // Resolved: the manifest is what a resume replays the run against,
            // and a raw role word in it would name no mind at all.
            model: Some(global_model())
                .filter(|value| value != "sim" || kaos::config::setting("KAOS_MODEL").is_some()),
        });
        std::env::set_var(kaos_core::sandbox::PATH_ENV, sandbox.dir());
        Some(sandbox)
    });
    if let (Some(id), Some(sandbox)) = (&registration, sandbox) {
        if let Err(error) = sandbox.attach(id) {
            eprintln!("kaos: could not file the run directory: {error}");
        }
        // And the flags, for the same reason and in the same breath: only this
        // process knows how it was actually invoked, and the manifest is the
        // one place that outlives it. Read off the real argv rather than the
        // parsed values so a flag this build does not recognise is still
        // carried forward — resuming is not the moment to normalise anything.
        //
        // Anything not beginning with `-` is the program itself, which the
        // sandbox already holds a copy of, so it is deliberately dropped.
        if let Some(mut manifest) = sandbox.manifest() {
            let flags: Vec<String> = std::env::args()
                .skip(1)
                .filter(|arg| arg.starts_with('-'))
                .collect();
            // The configured model, for the same reason and from the same
            // authority: `config::setting` reads the environment first, so this
            // captures what THIS run was actually pointed at rather than what
            // the config file happens to say later. Resolved, so a role word
            // names the mind it stands for rather than nothing.
            let model = Some(global_model())
                .filter(|value| value != "sim" || kaos::config::setting("KAOS_MODEL").is_some());
            if manifest.flags != flags || manifest.model != model {
                manifest.flags = flags;
                manifest.model = model;
                let _ = sandbox.write_manifest(&manifest);
            }
        }
    }

    let expr = match rebis_lang::parse(&source) {
        Ok(expr) => expr,
        Err(error) => {
            eprintln!("rebis: {error}");
            std::process::exit(2);
        }
    };
    let piped = piped_record_seed();
    // A host can supply retained context separately from the short input the
    // model sees. Ordinary stdin keeps its existing behavior; framed archives
    // preserve roles and are searched locally by ?< ... >.
    let (supplied_context, input) = match kaos_core::chat::read_context_transport(&piped) {
        Ok(decoded) => decoded,
        Err(error) => {
            eprintln!("rebis: invalid input context: {error}");
            std::process::exit(2);
        }
    };
    // The run starts knowing what earlier runs decided to keep. Every accepted
    // answer enters the record as it is produced and is thrown away at the end;
    // a `(! A)` dream is the mark that one of them should still be here, and
    // this is where "still here" is cashed in. Piped input seeds the same
    // record, so a flashback cannot tell where a memory came from — which is
    // right: it is all just evidence.
    let dream = kaos_core::dream::Dream::here();
    let mut seed = dream.texts();
    seed.push(input.to_string());
    let initial_record = seed.join("\n");
    let mut record = rebis_lang::Record::from_texts(&seed);
    if let Ok(id) = std::env::var("KAOS_SESSION") {
        if let Ok(session) = kaos_core::sessions::Store::default_store().load(id.trim()) {
            let mut context = kaos_core::chat::session_context(&session);
            for text in &seed {
                context.append(rebis_lang::ContextOrigin::Input, text);
            }
            *record.context_mut() = context;
        }
    }
    record.context_mut().extend(&supplied_context);
    record
        .context_mut()
        .append(rebis_lang::ContextOrigin::Source, &source);
    let mut stream = |event: &rebis_lang::ExecutionEvent| {
        use rebis_lang::{ExecutionEvent, FlowDirection};
        match event {
            ExecutionEvent::PromptStarted {
                prompt,
                abstraction,
            } => {
                let head = prompt.lines().next().unwrap_or_default();
                println!("event    prompt started · abstraction {abstraction} · {head}");
                // Keep the complete routed prompt in the stream. The first
                // line remains the compact event heading used by the terminal;
                // continuation lines let visual mode recover the exact bytes
                // (including input/context) instead of hashing only a preview.
                for line in prompt.lines().skip(1) {
                    println!("prompt   {line}");
                }
            }
            ExecutionEvent::PromptFinished(firing) => {
                for line in firing.answer.as_deref().unwrap_or("nothing").lines() {
                    println!("answer   {line}");
                }
            }
            // The one operation that makes evidence unreachable says what it
            // took, and how much: a count alone would not let a reader tell a
            // correction from an eviction.
            ExecutionEvent::Superseded { topic, buried } => {
                println!("event    superseded {topic} · {} line(s)", buried.len());
                for line in buried {
                    println!("buried   {line}");
                }
            }
            ExecutionEvent::InvariantBroken { before, after } => println!(
                "event    invariant refused an arrow\nbefore   {}\nafter    {}",
                before.replace('\n', " "),
                after.replace('\n', " ")
            ),
            ExecutionEvent::FlowRouted { direction, .. } => println!(
                "event    {} value routed",
                match direction {
                    FlowDirection::Forward => "forward",
                    FlowDirection::Backflow => "backflow",
                }
            ),
            ExecutionEvent::MediatorStarted { branches } => {
                println!("event    mediator started · {branches} branch(es)");
            }
            ExecutionEvent::BranchSelected { decision } => println!(
                "event    binary gate selected {} branch",
                if *decision { "1" } else { "0" }
            ),
            ExecutionEvent::MediatorResolved { result, holonomy } => println!(
                "event    mediator resolved deterministically · result {result} · holonomy {holonomy}%"
            ),
            // A gate that refused is the outcome most worth reading, so it says
            // WHY on the same line: "nothing passed" and "there was no gate" are
            // different facts and a trace that blurred them would be useless
            // exactly when it mattered.
            ExecutionEvent::MediatorHosted { name, result, why } => match result {
                Some(result) => {
                    println!("event    mediator {name} chose result {result} · host judgement");
                }
                None => println!("event    mediator {name} refused every branch · {why}"),
            },
            ExecutionEvent::MacroExpanded { name, remaining } => {
                println!("event    macro {name} expanded · {remaining} remaining");
            }
            // The source no longer says which model ran this subtree — that is
            // what a computed selector costs — so the trace is where the answer
            // now lives.
            ExecutionEvent::ModelRouted { name, selector } => {
                println!("event    routed `{name}` → {selector}");
            }
            ExecutionEvent::SyntaxInverted => println!("event    syntax orientation inverted"),
            // A learned function: answered by the host's learner, or taught by the
            // block running as written. Either way the trace says which.
            ExecutionEvent::LearnRecalled { function, .. } => {
                println!("event    learned {function} recalled · the block did not run");
            }
            ExecutionEvent::LearnObserved { function, .. } => {
                println!("event    learned {function} observed · the block taught it");
            }
            ExecutionEvent::InputReceived {
                port,
                value,
                attachments,
            } => {
                let head = value.lines().next().unwrap_or_default();
                // Files are counted rather than shown: their bytes are not a
                // thing to print, and how many are in scope is what a reader of
                // the stream needs to know — every prompt inside this port's
                // body carries them.
                let files = match attachments {
                    0 => String::new(),
                    1 => " · 1 file attached".to_string(),
                    many => format!(" · {many} files attached"),
                };
                println!("event    input received on {port} · {head}{files}");
            }
            // A binding fires nothing of its own; what it reports is that a
            // name now stands for an answer, so every later mention of it is
            // free. The value's own firing is already in the stream above.
            ExecutionEvent::ValueBound { name, value } => {
                let head = value.lines().next().unwrap_or_default();
                println!("event    {name} bound · {head}");
            }
            ExecutionEvent::ModuleLoaded {
                module,
                definitions,
            } => println!("event    module {module} loaded · {definitions} definition(s)"),
            ExecutionEvent::Diagnostic(diagnostic) => println!("diagnostic {diagnostic}"),
            ExecutionEvent::Closed { answer } => match answer {
                Some(answer) => {
                    let head = answer.lines().next().unwrap_or_default();
                    println!("event    </> closed · {head}");
                }
                None => println!("event    </> closed with nothing"),
            },
            // The brackets around an attempt carry nothing a person reads; the
            // rescue itself is reported below.
            ExecutionEvent::AttemptStarted | ExecutionEvent::AttemptKept => {}
            ExecutionEvent::Rescued { diagnostics } => {
                println!("event    %? rescued {} failure(s)", diagnostics.len());
                for diagnostic in diagnostics {
                    println!("         handled {diagnostic}");
                }
            }
        }
        let _ = std::io::Write::flush(&mut std::io::stdout());
    };
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let root =
        kaos_core::sigils::execution_root(&cwd, kaos_core::sigils::program_root().as_deref());
    let modules = SigilModules::user(root.clone());
    let limit = |name: &str, default| {
        std::env::var(name)
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    };
    // In auto the ceiling climbs. The supervisor carries the restart count
    // between processes and the journal replays every answered call, so a first
    // attempt that is too tight costs a restart rather than the work — which is
    // what makes a low first rung affordable, and a low first rung is what
    // catches a non-terminating program in seconds instead of minutes. An
    // explicit `KAOS_REBIS_MAX_EXPANSIONS` still pins it flat, and outside auto
    // nothing changes at all.
    let restart_attempt: usize = std::env::var(RESTART_COUNT_ENV)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let expansion_base = if kaos_core::auto::enabled() {
        kaos_core::auto::expansions(REBIS_EXPANSIONS, restart_attempt)
    } else {
        REBIS_EXPANSIONS
    };
    let model_call_slice = limit("KAOS_REBIS_MAX_CALLS", rebis_lang::MAX_MODEL_CALLS);
    let max_concurrency = limit("KAOS_REBIS_MAX_CONCURRENCY", rebis_lang::MAX_CONCURRENCY);
    let limits = rebis_lang::RuntimeLimits::standard()
        .with_context_visits(kaos_core::chat::context_visit_limit())
        .with_macro_expansions(limit("KAOS_REBIS_MAX_EXPANSIONS", expansion_base))
        .with_module_imports(limit(
            "KAOS_REBIS_MAX_MODULES",
            rebis_lang::MAX_MODULE_IMPORTS,
        ))
        // Hosted runs renew this allowance cooperatively inside RebisOracle, so
        // the language engine must not turn the boundary into a diagnostic.
        .with_model_calls(if kaos::pause::enabled() {
            usize::MAX
        } else {
            model_call_slice
        })
        // Kaos runs the interpreter on a large stack (see `on_a_real_stack`),
        // so it can afford far more nesting than the language's default, which
        // is sized for the smallest stack a caller might have. Raising this
        // WITHOUT the stack would trade a diagnostic for a crash.
        .with_nesting(limit("KAOS_REBIS_MAX_NESTING", REBIS_NESTING))
        .with_max_concurrency(max_concurrency);
    let worktrees = if !dry
        && allow_tools
        && max_concurrency > 1
        && kaos::config::enabled(kaos::rebis_worktree::CONFIG_KEY)
    {
        match kaos::rebis_worktree::GitWorktrees::new(&root) {
            Ok(worktrees) => {
                println!(
                    "rebis: live [] branches use isolated Git worktrees (limit {max_concurrency})"
                );
                Some(worktrees)
            }
            Err(guidance) => {
                eprintln!("rebis: {guidance}; continuing with normal sequential [] execution");
                None
            }
        }
    } else {
        None
    };
    // Model-only calls do not mutate the workspace and are safe to fan out.
    // Tool agents require the explicit Git-worktree capability above — or the
    // program's own declaration that it coordinates its writes.
    //
    // Worktrees isolate by COPYING the working tree and merging back with
    // "the later child wins an overlapping hunk". That is right for branches
    // editing the same source and wrong for a program whose branches append
    // to shared ledgers (a merge drops rows) or read large untracked data (a
    // copy per branch). `KAOS_REBIS_SHARED_PARALLEL=1` is that program saying:
    // my branches may share one tree, I give each its own output directory and
    // lock what they share. Without either opt-in, a tool-using run stays
    // sequential, as it always was.
    let shared_parallel =
        allow_tools && worktrees.is_none() && kaos::config::enabled(SHARED_PARALLEL_KEY);
    if !dry && shared_parallel && max_concurrency > 1 {
        println!(
            "rebis: live [] branches share this working tree (limit {max_concurrency}); \
             the program coordinates its own writes"
        );
    }
    let live_parallel =
        !dry && max_concurrency > 1 && (!allow_tools || worktrees.is_some() || shared_parallel);
    if live_parallel {
        // Nested fold markers are stack-shaped and cannot represent interleaved
        // branch streams. Plain headings keep concurrent output truthful.
        std::env::set_var("KAOS_FOLD", "0");
    }
    // The run's live graph: every branch, call and step as it happens, for
    // the TUI and the visual desk to draw (and `kaos rebis watch`). A dry run
    // fires nothing, so it has nothing to draw.
    if !dry {
        let pid = std::process::id().to_string();
        // Whose graph is named in the environment? A run exports both the path
        // and its own pid, so the same run restarted in place (`exec` keeps the
        // pid) continues it. A CHILD run inherits both with a different pid: the
        // path is its parent's, and taking it would truncate the parent's graph
        // and interleave two runs in one file. So an inherited path is honoured
        // only when no run exported it (a person or host chose it) or when it
        // is our own.
        let owner = std::env::var(kaos_core::run_graph::CONTINUE_ENV).ok();
        let restarted = owner.as_deref() == Some(pid.as_str());
        let named = std::env::var_os(kaos_core::run_graph::PATH_ENV)
            .map(std::path::PathBuf::from)
            .filter(|path| !path.as_os_str().is_empty())
            .filter(|_| owner.is_none() || restarted);
        let path = named.unwrap_or_else(|| kaos_core::run_graph::default_path(std::process::id()));
        let opened = if restarted {
            kaos_core::run_graph::Writer::append(&path)
        } else {
            kaos_core::run_graph::Writer::create(&path)
        };
        match opened {
            Ok(writer) => {
                std::env::set_var(kaos_core::run_graph::PATH_ENV, &path);
                std::env::set_var(kaos_core::run_graph::CONTINUE_ENV, &pid);
                let writer = kaos_core::run_graph::install(writer);
                if restarted {
                    writer.emit(&kaos_core::run_graph::Event::Diag {
                        text: "run restarted in place; graph continues".into(),
                    });
                }
                println!(
                    "{}{}",
                    kaos_core::run_graph::ANNOUNCE,
                    writer.path().display()
                );
                writer.emit(&kaos_core::run_graph::Event::Run {
                    pid: std::process::id(),
                    program: if std::path::Path::new(source_arg).is_file() {
                        source_arg.to_string()
                    } else {
                        kaos_core::sigils::program_root().map_or_else(
                            || "inline program".to_string(),
                            |root| format!("{} (inline)", root.display()),
                        )
                    },
                    config: PROGRAM_CONFIG_USED.get().cloned().unwrap_or_default(),
                    parallel: live_parallel,
                    limit: max_concurrency,
                    model: std::env::var("KAOS_MODEL").unwrap_or_default(),
                });
            }
            Err(error) => eprintln!("rebis: run graph unavailable ({}): {error}", path.display()),
        }
    }
    let result = if dry {
        rebis_lang::orchestrate_parallel(
            &expr,
            &mut record,
            &DryOracle,
            &modules,
            limits,
            &mut stream,
        )
    } else {
        let oracle = RebisOracle {
            model: &session.model,
            root: &root,
            program_source: &source,
            initial_record: &initial_record,
            allow_tools,
            chaos,
            model_call_slice,
            display_sequence: std::sync::atomic::AtomicUsize::new(0),
            live_sequence: std::sync::atomic::AtomicUsize::new(0),
            journal: kaos::rebis_checkpoint::PromptJournal::from_env(),
            directive_path: kaos::rebis_supervisor::path_from_env(),
            worktrees,
            // `[check]`'s authority is the run's. A program cannot name the
            // verifier and cannot acquire one partway through by writing it.
            mediators: kaos_agent::gate::Mediators::standard(
                setting("KAOS_GATE").unwrap_or_default(),
                std::time::Duration::from_secs(
                    setting("KAOS_GATE_TIMEOUT_S")
                        .and_then(|value| value.parse().ok())
                        .unwrap_or(120),
                ),
                allow_tools,
            ),
            agent_call_ceiling: None,
            // The run the person launched may not host another program on an
            // agent's behalf from inside itself: its agents' programs are the
            // ones with the ceiling, and they may not have agents' programs.
            nested_program: false,
        };
        let inlet = RebisInlet {
            path: kaos::rebis_inlet::path_from_env(),
        };
        if live_parallel {
            rebis_lang::orchestrate_parallel_with_inlet(
                &expr,
                &mut record,
                &oracle,
                &modules,
                &inlet,
                limits,
                &mut stream,
            )
        } else {
            rebis_lang::orchestrate_with_inlet(
                &expr,
                &mut record,
                &oracle,
                &modules,
                &inlet,
                limits,
                &mut stream,
            )
        }
    };
    for diagnostic in &result.diagnostics {
        kaos_core::run_graph::emit(&kaos_core::run_graph::Event::Diag {
            text: diagnostic.to_string(),
        });
    }
    kaos_core::run_graph::emit(&kaos_core::run_graph::Event::End {
        status: if result.output.is_some() {
            "answered"
        } else {
            "no answer"
        }
        .to_string(),
        text: result.output.clone().unwrap_or_default(),
    });
    // What the run's dreams marked outlives it here, and nowhere else. The
    // language reports; the host decides what keeping means.
    if !result.kept.is_empty() {
        match dream.keep(&result.kept) {
            Ok(0) => {}
            Ok(added) => println!(
                "dream    kept {added} answer{} · {} remembered",
                if added == 1 { "" } else { "s" },
                dream.len()
            ),
            Err(error) => eprintln!("dream    {error}"),
        }
    }
    println!("{}", rebis_lang::REBIS_SIGIL);
    println!("RESULT");
    if let Some(output) = &result.output {
        for line in output.lines() {
            println!("result   {line}");
        }
    } else {
        println!("result   nothing");
    }
    println!("TRACE");
    for (index, firing) in result.firings.iter().enumerate() {
        println!("firing   {} · {}", index + 1, firing.agent);
        println!("answer   {}", firing.answer.as_deref().unwrap_or("nothing"));
    }
    println!("score    {:.3}", result.concept.score);
    println!(
        "terms    {}",
        result
            .concept
            .terms
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join(" ")
    );
    println!("evidence {} line(s)", result.concept.evidence.len());

    // The outcome, named. A gate that refused is not the same event as a model
    // that never answered, and a script has the same right to tell them apart
    // that a person does — see `kaos_core::outcome` and `docs/EDGE.md`.
    let outcome = kaos_core::outcome::of_run(&result, &setting("KAOS_GATE").unwrap_or_default());
    println!("OUTCOME");
    println!("outcome  {} · {}", outcome.label(), outcome.summary());
    if outcome.is_abstention() {
        // The work is reported, and it is reported as work rather than as the
        // result — `RESULT` above says `nothing`, which is the point.
        if let Some(work) = outcome.work().filter(|work| !work.trim().is_empty()) {
            for line in work.lines() {
                println!("unverified {line}");
            }
        }
    }
    if !result.diagnostics.is_empty() {
        println!("DIAGNOSTICS");
        for diagnostic in &result.diagnostics {
            println!("diagnostic {diagnostic}");
        }
    }
    let _ = std::io::stdout().flush();
    let exit_code = if !result.diagnostics.is_empty() {
        // Unchanged: a run that reported diagnostics has always exited 3, and a
        // caller depending on that keeps working.
        3
    } else {
        outcome.exit_code()
    };
    // After the outcome is printed and flushed, so the trace of the run that
    // just ended is complete before the next one starts writing over it.
    // Out of the registry before the next process registers itself, so a
    // restarting run is one line in a list rather than a growing pile of them.
    // Left behind on a crash it reads as `Ended` (the pid is gone) and `reap`
    // clears it, so the cost of not reaching here is a stale line, never a lie
    // about what is running.
    // `--dry` is a finite validator: its oracle deliberately returns no model
    // answers, so feeding that expected diagnostic into the immortal live-run
    // supervisor creates an endless restart loop by construction.
    //
    // BEFORE the record is dropped, and the record is handed over so it can be
    // dropped at the exec instead. Forgetting here used to come first, and the
    // supervisor then slept for up to fifteen minutes before exec'ing - so for
    // the whole of every backoff the run was alive with no record naming it:
    // invisible to `running`, unreachable by `stop`, and holding a model. That
    // is the state four abandoned runs were found in, and why their logs read
    // as `(deleted)` while the process still held the descriptor. A run waiting
    // to retry is still a run, and has to be listed and stoppable as one.
    if !dry {
        restart_in_place(started, exit_code, registration.as_deref());
    }
    if let Some(id) = &registration {
        let _ = kaos_core::processes::forget(id);
    }
    if exit_code != 0 {
        std::process::exit(exit_code);
    }
}

fn code_cmd(session: &Session, arg: &str) {
    code_task(
        session,
        arg,
        kaos::config::enabled("KAOS_RAW_CHAT_TASK_STDIN"),
    )
}

/// `kaos request chat <task>` is the explicit shell spelling for one streamed
/// conversation turn. `kaos chat <task>` is the shorter alias; bare `kaos chat`
/// remains the interactive REPL for backwards compatibility. Rebis requests
/// are accepted here as an alias too, so shell scripts can use one request
/// namespace for both surfaces.
fn request_cmd(session: &Session, arg: &str) {
    let mut parts = arg.trim().splitn(2, char::is_whitespace);
    let kind = parts.next().unwrap_or_default();
    let rest = parts.next().unwrap_or_default().trim();
    match kind {
        "chat" if !rest.is_empty() => code_task(session, rest, true),
        "chat" => {
            use std::io::IsTerminal;
            if std::io::stdin().is_terminal() {
                eprintln!("usage: kaos request chat <task>");
                return;
            }
            let mut task = String::new();
            if let Err(error) = std::io::Read::read_to_string(&mut std::io::stdin(), &mut task) {
                eprintln!("could not read chat request from stdin: {error}");
                return;
            }
            if task.trim().is_empty() {
                eprintln!("usage: kaos request chat <task> (or pipe the task on stdin)");
            } else {
                code_task(session, &task, true);
            }
        }
        "rebis" if !rest.is_empty() => rebis_cmd(session, rest),
        "rebis" => eprintln!(
            "usage: kaos request rebis run [--dry] [--allow-tools] [--chaos] [--think[=level]|--no-think] [--attempts=N] [--depth=panel|full|adaptive|generative] <program-or-file>"
        ),
        _ => eprintln!(
            "usage: kaos request chat <task> | rebis run [--dry] [--allow-tools] [--chaos] [--think[=level]|--no-think] [--attempts=N] [--depth=panel|full|adaptive|generative] <program-or-file>"
        ),
    }
}

/// The oracle used by the Rebis harness behind a chat turn.
/// Keeping provider transport here means chat, a Rebis prompt,
/// and a generated chaos program all cross the same language boundary; the
/// model never receives a hidden authoring contract.
struct DirectChatOracle<'a> {
    root: &'a std::path::Path,
    spec: &'a Spec,
    trace: bool,
    /// The actual `Prompt` expression and its seed record. Keeping these in
    /// the oracle lets a chat-backed tool agent see the same Rebis context as
    /// a node fired from an explicit run.
    program_source: &'a str,
    initial_record: &'a str,
    /// The durable conversation laid out as an append-only cache prefix. Only
    /// cache-capable HTTP providers receive it this way; every other provider
    /// continues to receive the compact recall window unchanged.
    cached_prompt: Option<kaos_core::tiers::Tiered>,
    /// The exact V2 chat envelope the harness embedded in each node prompt.
    /// A cache tier may move only this data boundary; the surrounding Rebis
    /// stage remains the active task for that firing.
    chat_data: &'a str,
    /// The person's message asks for the work to be finished completely; see
    /// [`kaos_agent::conductor::asks_to_persist`].
    persist: bool,
    /// Actions the turn's work ran so far. See [`DirectChatOracle::judgment`].
    actions: std::sync::atomic::AtomicUsize,
    programs: chat_program::Budget,
}

impl DirectChatOracle<'_> {
    /// Say, at the top level, which stage of the turn is starting.
    ///
    /// **The progress problem this solves.** A chat turn is a Rebis program of
    /// several stages, and everything either front end saw of one was a
    /// collapsed fold per model call — titled "model turn 3", which says that
    /// something is happening and nothing about what. The per-step narration
    /// under it is finer-grained than that, but it is the *conductor's*, so it
    /// exists only for the providers that drive a tool loop here: a native
    /// agent subprocess, or an HTTP provider that streams. Neither covers the
    /// gap BETWEEN stages, and on a backend that reports nothing at all the gap
    /// was the whole turn.
    ///
    /// This is emitted from the oracle, which is above the provider split, so
    /// it is the one progress signal that reads the same on every backend —
    /// ollama, an OpenAI-compatible host, the Claude API — and it cannot fail, because the stage is read off a prompt this
    /// process wrote rather than off an event somebody else's did.
    ///
    /// Through `fold::say`: a stage line written inside the trace sections is a
    /// stage line nobody sees, which is the same reasoning `render_step` gives
    /// for the narration it lifts.
    fn stage_started(&self, stage: &str) {
        if !self.trace {
            let mut stage = stage.chars();
            let first = stage
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_default();
            narrate(&format!("{first}{}.", stage.as_str()));
            return;
        }
        kaos::fold::say(&format!(
            "  {} {}",
            ash(kaos_agent::conductor::Narration::TAG),
            green(&format!("\u{25c7} {stage}"))
        ));
    }

    /// Say what that stage cost, once it has settled.
    ///
    /// The pair is the point: the opening line is what is happening NOW, and
    /// this one is what it took, which is the question a person asks after
    /// watching a still screen. A failure says so here rather than surfacing
    /// only as a turn that ends without an answer.
    ///
    /// The token delta is read from the process-wide counter, so a stage
    /// running inside a concurrent `[]` branch can be credited with a sibling's
    /// spending. That is the same approximation `chat_task` makes for the turn
    /// as a whole; it is a progress line, and nothing is billed from it.
    fn stage_settled(
        &self,
        stage: &str,
        took: std::time::Duration,
        spent: &kaos_core::tokens::Usage,
        outcome: &Result<Option<String>, String>,
    ) {
        if !self.trace {
            return;
        }
        let cost = if spent.is_empty() {
            String::new()
        } else {
            format!(
                " \u{00b7} {} tokens",
                kaos_core::tokens::thousands(spent.total())
            )
        };
        let line = match outcome {
            Err(error) => format!(
                "\u{25c7} {stage} \u{00b7} failed \u{00b7} {}",
                one_line(&kaos_core::chat::clean_chat_reply(error), 80)
            ),
            Ok(_) => format!(
                "\u{25c7} {stage} \u{00b7} done in {}{cost}",
                kaos_core::run_model::clock(took)
            ),
        };
        kaos::fold::say(&format!(
            "  {} {}",
            ash(kaos_agent::conductor::Narration::TAG),
            if outcome.is_err() {
                fg(RED(), &line)
            } else {
                dim(ASH(), &line)
            }
        ));
    }

    /// Answer one of the harness's own judgments, or `None` to fire it as work.
    ///
    /// A judgment reads text and answers about it, so it is one small call with
    /// no agent around it: no tool schemas, no coding doctrine. On a real turn
    /// that was 3,000 prompt tokens to reply with a single character.
    ///
    /// A triage of work that already ran is not asked at all ([`Oracle::try_fire`]
    /// answers it before this is reached). Measured on the
    /// live store: it escalated 52 of 113 chat turns and second looks took 48%
    /// of all chat time, 49 of those 52 re-running a turn that had done its work
    /// with tools. Its verdict can only reach the words of the answer, while the
    /// evidence for that work is what the tools returned. The second look is
    /// kept where it was measured to help: an answer with no evidence behind it.
    fn judgment(
        &self,
        agent_prompt: &str,
        timeout_s: u64,
    ) -> Option<Result<Option<String>, String>> {
        if !kaos_core::chaos::is_judgment(agent_prompt) {
            return None;
        }
        let reply = self.spec.complete_sampled(
            kaos_core::chaos::JUDGMENT_CONTRACT,
            agent_prompt,
            std::time::Duration::from_secs(timeout_s),
            Some(kaos::backend::Sampling::default()),
        );
        Some(reply.map(|answer| Some(kaos_core::chat::clean_chat_reply(&answer))))
    }

    fn fire_stage(&self, prompt: &str) -> Result<Option<String>, String> {
        let model_key = self.spec.canonical();
        let workspace = std::fs::canonicalize(self.root)
            .unwrap_or_else(|_| self.root.to_path_buf())
            .display()
            .to_string();
        let context = kaos_core::chat::RebisAgentContext {
            source: self.program_source,
            record: self.initial_record,
            scope: "root",
            model: &model_key,
            workspace: &workspace,
            directive: None,
            attachments: &[],
            node_prompt: prompt,
        };
        let agent_prompt = kaos_core::chat::render_rebis_agent_context(context);
        let cached_agent_prompt = self.cached_prompt.as_ref().and_then(|tiers| {
            kaos_core::chat::tier_rebis_agent_context_with_data(context, tiers, self.chat_data)
        });
        let agent_prompt = cached_agent_prompt
            .as_ref()
            .map_or(agent_prompt, kaos_core::tiers::Tiered::joined);
        if self.trace {
            // The other half of the harness: what the NODE is handed once the
            // program fires — the program itself, the record, the scope, the
            // workspace, and the prompt in its final rendered form. Between
            // this and the program above, nothing about the turn is hidden.
            kaos::fold::open(&format!(
                "chat node prompt \u{00b7} exactly what the model receives \u{00b7} {} bytes",
                agent_prompt.len()
            ));
            for line in agent_prompt.lines() {
                println!("chat      {line}");
            }
            kaos::fold::close();
            let _ = io::stdout().flush();
        }
        let judged_timeout = chat_timeout_for(agent_prompt.len(), kaos::config::think(), false);
        if let Some(verdict) = self.judgment(&agent_prompt, judged_timeout) {
            return verdict;
        }
        let model_label = self.spec.label();
        // Sized to this turn, not to a fixed number: a chat that fetched a
        // page and reasons over it with tools is the same work as a Rebis node
        // doing so.
        // The configured level, not `false`. Every completion path applies
        // `KAOS_THINK` through `configured_sampling`, so a turn budgeted as if
        // nothing would deliberate is budgeted wrong the moment anything does —
        // and the turn then times out for a reason nothing on screen explains.
        let timeout_s = chat_timeout_for(
            self.program_source.len() + self.initial_record.len(),
            kaos::config::think(),
            true,
        );
        let model_fold_open = std::cell::Cell::new(false);
        let chat_turn_started = std::cell::Cell::new(std::time::Instant::now());
        let chat_tool_started = std::cell::Cell::new(std::time::Instant::now());
        let mut on_model_call = |turn: usize| {
            // Marked whether or not the trace is on: a turn that is not being
            // narrated is still a turn somebody may ask the duration of.
            chat_turn_started.set(std::time::Instant::now());
            if !self.trace {
                return;
            }
            let title = format!(
                "chat model turn {turn} · working · {model_label} · limit {}",
                kaos_core::run_model::clock_secs(timeout_s)
            );
            if kaos::fold::enabled() {
                kaos::fold::open(&title);
                model_fold_open.set(true);
            } else {
                println!("chat    {title}");
            }
            let _ = io::stdout().flush();
        };
        let mut on_model_reply = |turn: usize, response: &str| {
            if !self.trace {
                return;
            }
            if model_fold_open.replace(false) && kaos::fold::enabled() {
                kaos::fold::close();
            }
            let title = format!(
                "chat model turn {turn} · complete response · {}",
                kaos_core::run_model::took(chat_turn_started.get().elapsed())
            );
            if kaos::fold::enabled() {
                kaos::fold::open(&title);
            } else {
                println!("chat    {title}");
            }
            for line in response.lines() {
                println!("chat      {line}");
            }
            if response.is_empty() {
                println!("chat      (empty response)");
            }
            if kaos::fold::enabled() {
                kaos::fold::close();
            }
            let _ = io::stdout().flush();
        };
        let mut step = 0usize;
        let mut on_step = |event: &kaos::conductor::Step| {
            if self.trace {
                step += 1;
                render_step(step, event);
                println!(
                    "step     complete · {} · detail",
                    kaos_core::run_model::took(chat_tool_started.get().elapsed())
                );
                kaos::fold::say(&kaos_core::tokens::checkpoint_line());
                let _ = io::stdout().flush();
            }
        };
        let mut on_tool_start = |tool: &Tool| {
            chat_tool_started.set(std::time::Instant::now());

            if self.trace {
                println!("step     working · {}", tool.describe());
                let _ = io::stdout().flush();
            }
        };
        // A JUDGMENT is not work. A triage, a gate, a mediator between
        // attempts — each reads what is already in front of it and answers
        // about it, and none of them needs a shell, a file, or a search.
        //
        // Handing them one is not merely wasteful, it changes what they do.
        // Measured: a triage given tools ran `python3` to compute the answer
        // it had been asked to JUDGE, replied with that value, and `%` read
        // the value as its verdict — so the turn returned the answer the
        // triage had just proved wrong. A prompt can ask a model not to do
        // that; not having the tools means it cannot.
        //
        // One step, because a judgment that has not answered by its first
        // reply is not going to be improved by another pass over the same
        // text.
        let judging = kaos_core::chaos::is_judgment(&agent_prompt);
        let steps = if judging {
            1
        } else {
            // Sized to the instruction: a repair pass over a repository needs
            // more calls than a rename, and the two arrive through here alike.
            max_steps_for(agent_prompt.len())
        };
        let session = run_session_with_program(
            self.root,
            &agent_prompt,
            self.spec,
            kaos::backend::Sampling::default(),
            steps,
            timeout_s,
            judging.then(|| kaos_core::chaos::JUDGMENT_CONTRACT.to_string()),
            cached_agent_prompt,
            &[],
            self.persist && !judging,
            SessionObservers {
                on_model_call: &mut on_model_call,
                on_model_reply: &mut on_model_reply,
                on_tool_start: &mut on_tool_start,
                on_step: &mut on_step,
            },
            (!judging).then(|| self.programs.tool(self.spec, timeout_s)),
        );
        if model_fold_open.replace(false) && kaos::fold::enabled() {
            kaos::fold::close();
        }
        let ran = session
            .steps
            .iter()
            .filter(|step| !matches!(step.tool, Tool::Finish { .. }))
            .count();
        self.actions
            .fetch_add(ran, std::sync::atomic::Ordering::Relaxed);
        match (session.error, session.final_message) {
            (Some(error), _) => Err(error),
            (None, answer) if !answer.trim().is_empty() => {
                // Every firing's answer is an operand in the harness's next
                // stage (the judge's `RESULT N:`, a `->` stage's input) as
                // much as it is the thing shown to a person. A backend that
                // renders progress can leave cursor-control bytes in what it
                // hands back; left in, they do not just look wrong — a
                // live multi-turn test caught the judge reading a `RESULT`
                // with an escape sequence spliced into its middle and
                // returning a truncated fragment of it as the whole turn's
                // answer. The top-level `chat_task` cleaning happens once, on
                // the orchestration's final output; it never sees what an
                // intermediate stage handed to another.
                Ok(Some(kaos_core::chat::clean_chat_reply(&answer)))
            }
            (None, _) => Err("the chat mind returned no answer".to_string()),
        }
    }
}

impl rebis_lang::Oracle for DirectChatOracle<'_> {
    fn try_fire_call(&self, request: rebis_lang::OracleCall<'_>) -> Result<Option<String>, String> {
        let projected = self.spec.project_rebis_input(request.prompt, request.input);
        self.try_fire_effort(
            &projected,
            request.attached,
            request.model,
            request.thinking,
            request.effort,
            request.scope,
            request.call,
        )
    }

    fn fire(&self, prompt: &str) -> Option<String> {
        self.try_fire(prompt).ok().flatten()
    }

    /// One stage of the turn, announced before it runs and accounted for after.
    ///
    /// The firing itself is [`DirectChatOracle::fire_stage`]; this wrapper is
    /// only the account of it. Keeping them apart means every `return` inside
    /// that function — and the native-agent path returns early — is narrated
    /// without each one having to remember to.
    fn try_fire(&self, prompt: &str) -> Result<Option<String>, String> {
        let stage = kaos_core::chaos::stage_label(prompt);
        let started = std::time::Instant::now();
        let before = kaos_core::tokens::snapshot();
        // Work with receipts is not asked about: see `judgment`. Said as what
        // it is, a decision, rather than as a check that never ran.
        let ran = self.actions.load(std::sync::atomic::Ordering::Relaxed);
        if kaos_core::chaos::is_triage(prompt) && ran > 0 {
            narrate(&format!(
                "Decision: delivering this answer without a second attempt, because it rests on {ran} action(s) that ran."
            ));
            return Ok(Some("1".to_string()));
        }
        self.stage_started(stage);
        let outcome = self.fire_stage(prompt);
        let spent = kaos_core::tokens::snapshot().since(before);
        self.stage_settled(stage, started.elapsed(), &spent, &outcome);
        if !spent.is_empty() && (self.trace || kaos::fold::enabled()) {
            kaos::fold::say(&kaos_core::tokens::checkpoint_line());
        }
        outcome
    }
}

// `compose_chat_program` lived here. Chaos no longer asks a model to write the
// program: it runs a fixed harness with the intent placed into it as data, so
// there is nothing to compose, validate, or fall back from on this path. The
// composer itself remains in `kaos-agent` and is still used by the surfaces
// that generate a program on purpose — the sigil stack and the visual editor.

/// Whether the caller handed over a chat envelope or a bare task.
fn speaks_the_chat_envelope(task: &str) -> bool {
    task.starts_with("KAOS_CHAT_DATA\n") || task.starts_with("KAOS_RUN_CHAT_DATA\n")
}

/// Read the mode and latest message from Kaos's length-delimited chat envelope.
///
/// This is deliberately structural instead of searching for `INTENT_BYTES=`:
/// those characters may occur in a pasted file or in an earlier model reply,
/// where treating them as a header would silently cache a different request.
fn chat_envelope_message(data: &str) -> Option<(&str, &str)> {
    let data = kaos_core::chat::ConversationData::read(data)?;
    data.snapshot
        .is_none()
        .then_some((data.mode, data.question))
}

/// The cache-shaped view of one durable chat turn, when its provider can use
/// it. The session has already recorded the pending user message in visual and
/// terminal frontends, so remove that one tail turn: `tiers` receives prior
/// conversation plus the current message exactly once.
fn cached_chat_prompt(
    spec: &Spec,
    data: &str,
    session_id: &str,
    session: Option<&kaos_core::sessions::Session>,
) -> Option<kaos_core::tiers::Tiered> {
    if session_id.trim().is_empty() {
        return None;
    }
    let (mode, question) = chat_envelope_message(data)?;
    let session = session?;
    let mut turns = session.turns.as_slice();
    if matches!(
        turns.last(),
        Some(kaos_core::sessions::Turn {
            role: kaos_core::sessions::Role::User,
            text,
            ..
        }) if text == question
    ) {
        turns = &turns[..turns.len() - 1];
    }
    let budget = spec.conversation_budget(question.len()).history_bytes;
    Some(kaos_core::tiers::tiered_within_store(
        kaos_core::sessions::Store::default_store().dir(),
        session_id,
        turns,
        question,
        mode,
        budget,
    ))
}

fn run_direct_rebis_chat(
    root: &std::path::Path,
    task: &str,
    spec: &Spec,
    trace: bool,
) -> Result<String, String> {
    let (run_context, task) = kaos_core::chat::read_context_transport(task)?;
    let spoken_by_a_surface = speaks_the_chat_envelope(task);
    // A bare task arriving from the shell has no transcript attached, and for
    // a long time that meant it had no conversation either: every `kaos chat`
    // invocation rendered its envelope with an empty history and answered as
    // a first turn. The TUI and the GUI hold the transcript themselves and
    // pass it in, so only the CLI was affected — and the CLI is what a script,
    // a pipe, or a benchmark reaches for.
    //
    // `KAOS_SESSION` names a durable session in the store `kaos-core::sessions`
    // already provides; when one is named, the turns are loaded, rendered into
    // the envelope the same way a frontend renders its own, and the exchange is
    // appended when it completes. Without the variable nothing is stored and
    // the old stateless behaviour is exactly what happens.
    let conversation = std::env::var("KAOS_SESSION").unwrap_or_default();
    let store = kaos_core::sessions::Store::default_store();
    let mut remembered = (!conversation.trim().is_empty())
        .then(|| store.load(conversation.trim()).ok())
        .flatten();
    let data = if spoken_by_a_surface {
        task.to_string()
    } else {
        // cached_chat_prompt projects the saved transcript below. Rendering
        // it here too would sync and fold the same history twice per turn.
        kaos_core::chat::DEFAULT_CONTEXT.render_conversation("", task)
    };
    let data = kaos_core::chat::ConversationData::read(&data)
        .map(|envelope| {
            // Snapshot and history share the projected-data allocation. Counting
            // the unprojected snapshot as instructions could leave a small model
            // with zero room for either, even though useful excerpts would fit.
            let budget = spec.conversation_budget(envelope.question.len());
            envelope.within(budget.history_bytes)
        })
        .unwrap_or(data);
    // Read off the person's own words, not the history: an earlier "don't
    // stop" belonged to that earlier request.
    let persist = kaos_core::chat::ConversationData::read(&data)
        .is_some_and(|envelope| kaos_agent::conductor::asks_to_persist(envelope.question));
    let cached_prompt = cached_chat_prompt(spec, &data, &conversation, remembered.as_ref());
    let data = cached_prompt
        .as_ref()
        .map_or(data, kaos_core::tiers::Tiered::joined);
    // A fixed harness, not a freshly composed program.
    //
    // This used to generate a fresh Rebis orchestration every turn — one full
    // model call to WRITE the program, before any of the actual work started,
    // retried whole on top of that if the composer's answer didn't parse or
    // didn't fit the request. Measured on a local 27B model: a single
    // arithmetic question cost 7 model calls end to end, one of which
    // produced nothing but the source of the other six. `chaos::harness_source`
    // already existed for exactly this — `kaos rebis run --chaos` and a sigil
    // stack were already using it — and chat was the one surface still
    // composing, despite this file's own prior comment claiming otherwise.
    // No branch: a chat turn is always the harness. See
    // `ChatContext::render_conversation` for why the stance stopped being a
    // choice, and `chaos::ENABLE_ENV` for the surfaces where it still is.
    let source = {
        let program = kaos_core::chaos::chat_harness_source(&data);
        // Not gated on `trace`. The harness is what this stance produces — the
        // thing to read, price, correct and keep — and a surface that collects
        // only the final answer was collecting the answer to a question it
        // never showed. The listing goes out as a named section, so a
        // frontend that wants only the reply still drops it cleanly.
        if trace || kaos::fold::enabled() {
            show_generated_program(
                &format!(
                    "chaos · the fixed harness for your message \u{00b7} {} bytes",
                    program.len()
                ),
                &program,
            );
        }
        program
    };
    let expression = rebis_lang::parse(&source)
        .map_err(|error| format!("direct chat Rebis prompt did not parse: {error}"))?;
    if trace {
        // A chat turn is not a hidden call to a model — it is a real Rebis
        // program, and this is that program. Showing only its byte count was
        // asking the reader to take the harness on faith: what context was
        // attached, how their words were quoted, what the node will actually
        // receive. It goes in a fold, so the trace stays a trace and the whole
        // thing is one keypress away.
        // Named for what it actually is. In direct mode this is the data
        // envelope — your words, length-delimited so nothing in them can be
        // read as an instruction — and calling that "the Rebis program" sent
        // people looking for generated code that this stance never writes.
        // The composed program has its own section, and only chaos mode has
        // one.
        kaos::fold::open(&format!(
            "chat prompt envelope \u{00b7} exactly what is sent, with your words quoted \u{00b7} {} bytes",
            source.len()
        ));
        for line in source.lines() {
            println!("chat      {line}");
        }
        kaos::fold::close();
        let _ = io::stdout().flush();
    }
    let oracle = DirectChatOracle {
        root,
        spec,
        trace,
        program_source: &source,
        initial_record: "",
        cached_prompt,
        chat_data: &data,
        persist,
        actions: std::sync::atomic::AtomicUsize::new(0),
        programs: chat_program::Budget::new(),
    };
    let mut record = rebis_lang::Record::from_texts::<&str>(&[]);
    if let Some(session) = &remembered {
        *record.context_mut() = kaos_core::chat::session_context(session);
    }
    record.context_mut().extend(&run_context);
    record
        .context_mut()
        .append(rebis_lang::ContextOrigin::ChatUser, &data);
    struct NoChatModules;
    impl rebis_lang::ModuleResolver for NoChatModules {
        fn resolve(&self, _: &rebis_lang::ModuleName) -> Result<Option<String>, String> {
            Ok(None)
        }
    }
    let result = rebis_lang::orchestrate_with_limits(
        &expression,
        &mut record,
        &oracle,
        &NoChatModules,
        rebis_lang::RuntimeLimits::standard()
            .with_context_visits(kaos_core::chat::context_visit_limit()),
        &mut |_| {},
    );
    if !result.diagnostics.is_empty() {
        let error = result
            .diagnostics
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ");
        // A diagnostic means the SHAPE did not complete, which is not the
        // same as having nothing to say. `Depth::Escalate` is the case that
        // made this matter: its triage is a `%` gate, and a gate whose answer
        // holds no readable verdict — "yes" rather than "1" — stops the
        // conditional and takes the turn down with it, discarding a solo
        // attempt that had already answered perfectly well.
        //
        // A person asking a question is owed the answer the machine already
        // has. So a failed second look degrades to the first look rather than
        // to silence; the diagnostic is still journalled, so the failure is
        // visible where failures are read rather than only in a lost turn.
        let salvaged = result
            .firings
            .iter()
            .rev()
            .find_map(|firing| firing.answer.clone())
            .filter(|answer| !answer.trim().is_empty());
        let Some(answer) = salvaged else {
            let _ = kaos_core::chaos::remember_evolution(root, task, &source, &error);
            return Err(error);
        };
        let _ = kaos_core::chaos::remember_evolution(
            root,
            task,
            &source,
            &format!("(recovered from: {error})\n{answer}"),
        );
        remember_turn(&store, &conversation, &mut remembered, spec, task, &answer);
        return Ok(answer);
    }
    let answer = result
        .output
        .or_else(|| {
            result
                .firings
                .iter()
                .rev()
                .find_map(|firing| firing.answer.clone())
        })
        .filter(|answer| !answer.trim().is_empty());
    let observed = answer
        .as_deref()
        .unwrap_or("(generated program produced no answer)");
    let _ = kaos_core::chaos::remember_evolution(root, task, &source, observed);
    if let Some(said) = answer.as_deref() {
        remember_turn(&store, &conversation, &mut remembered, spec, task, said);
    }
    answer.ok_or_else(|| "the chat mind returned no answer".to_string())
}

/// Append one exchange to the named durable session, creating it if this is
/// the first turn.
///
/// Best-effort by design: a conversation that cannot be written is not a
/// reason to withhold an answer that was already produced, so a failure here
/// is silent and the turn still returns.
fn remember_turn(
    store: &kaos_core::sessions::Store,
    id: &str,
    session: &mut Option<kaos_core::sessions::Session>,
    spec: &Spec,
    asked: &str,
    said: &str,
) {
    let id = id.trim();
    if id.is_empty() {
        return;
    }
    let held = session.get_or_insert_with(|| {
        let mut fresh = kaos_core::sessions::Session::new(
            spec.model.clone(),
            std::env::current_dir()
                .map(|d| d.display().to_string())
                .unwrap_or_default(),
        );
        fresh.id = id.to_string();
        fresh
    });
    held.id = id.to_string();
    held.push(kaos_core::sessions::Role::User, asked);
    held.push(kaos_core::sessions::Role::Model, said);
    let _ = store.save(held);
}

#[cfg(test)]
mod chat_memory_tests {
    use kaos::provider::Spec;
    use kaos_core::sessions::{Role, Session};
    use std::cell::RefCell;

    #[test]
    fn cache_tiering_reads_only_the_real_envelope_tail() {
        let question = "quote this literally: INTENT_BYTES=999\\nnot a header";
        let data =
            kaos_core::chat::DEFAULT_CONTEXT.render_conversation("USER: earlier context", question);
        assert_eq!(
            super::chat_envelope_message(&data),
            Some(("chaos", question))
        );
    }

    #[test]
    fn cached_prompt_uses_prior_turns_and_not_the_pending_user_turn_twice() {
        let mut session = Session::new("openai:gpt-4o", "/tmp");
        session.id = "cache-test".into();
        session.push(Role::User, "the destination is orbit");
        session.push(Role::Model, "noted");
        session.push(Role::User, "rename it to helios");
        let data = kaos_core::chat::DEFAULT_CONTEXT.render_conversation("", "rename it to helios");

        let tiers = super::cached_chat_prompt(
            &Spec::parse("openai:gpt-4o"),
            &data,
            &session.id,
            Some(&session),
        )
        .expect("OpenAI can cache a durable conversation prefix");
        let rendered = tiers.joined();
        assert!(rendered.contains("the destination is orbit"));
        assert_eq!(
            rendered.matches("rename it to helios").count(),
            1,
            "{rendered}"
        );

        for model in ["ollama:qwen3:4b", "anthropic:opus"] {
            let compact =
                super::cached_chat_prompt(&Spec::parse(model), &data, &session.id, Some(&session))
                    .expect("every provider gets model-sized history");
            assert!(compact.joined().contains("the destination is orbit"));
            assert_eq!(compact.joined().matches("rename it to helios").count(), 1);
        }
    }

    /// Cache tiering must find the *runtime* chat payload, not merely a prompt
    /// shaped like one in a unit fixture. Every firing of the escalate harness
    /// carries the data once: its own stage text changes, while the chat
    /// boundary is the common piece a prefix cache may reuse.
    #[test]
    fn cache_tiering_preserves_every_real_harness_stage() {
        #[derive(Default)]
        struct Capture(RefCell<Vec<String>>);
        impl rebis_lang::Oracle for Capture {
            fn fire(&self, prompt: &str) -> Option<String> {
                self.0.borrow_mut().push(prompt.to_string());
                // The solo answer and its triage both accept, so this exercises
                // the cheapest normal chat path without invoking a provider.
                Some("1".into())
            }
        }

        let data = kaos_core::chat::DEFAULT_CONTEXT.render_conversation(
            "USER: the project is orbit\nASSISTANT: noted",
            "rename orbit to helios",
        );
        let source =
            kaos_core::chaos::harness_source_at(kaos_core::chaos::Depth::Escalate, 2, &data);
        let expression = rebis_lang::parse(&source).expect("the fixed harness parses");
        let oracle = Capture::default();
        let mut record = rebis_lang::Record::from_texts::<&str>(&[]);
        let result = rebis_lang::orchestrate(&expression, &mut record, &oracle);
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);

        let tiers =
            kaos_core::tiers::tiered_within("", &[], "rename orbit to helios", "chaos", 64 * 1024);
        let fired = oracle.0.into_inner();
        assert_eq!(fired.len(), 2, "solo and triage each fire once");
        for node_prompt in fired {
            assert_eq!(node_prompt.matches(&data).count(), 1, "{node_prompt}");
            let context = kaos_core::chat::RebisAgentContext {
                source: "",
                record: "",
                scope: "root",
                model: "openai:gpt-4o",
                workspace: "/workspace",
                directive: None,
                attachments: &[],
                node_prompt: &node_prompt,
            };
            let cached =
                kaos_core::chat::tier_rebis_agent_context_with_data(context, &tiers, &data)
                    .expect("the exact runtime data can be tiered");
            assert!(cached.anchored.contains("NODE_CHAT_CONTEXT_ANCHORED\n"));
            assert!(cached.live.contains("NODE_PROMPT_SUFFIX_BYTES="));
        }
    }

    /// The bug this path was written to fix: every `kaos chat` from a shell
    /// rendered its envelope with an empty history and answered as a first
    /// turn, so a conversation could not be held from the CLI at all. The
    /// TUI and GUI hold their own transcript and were unaffected, which is
    /// why it survived — the CLI is the surface a script or a benchmark uses.
    #[test]
    fn a_stored_conversation_renders_as_history() {
        let mut session = Session::new("m", "/tmp");
        session.push(Role::User, "Warehouse A holds 340 units.");
        session.push(Role::Model, "Noted.");
        session.push(Role::User, "Warehouse B holds 215 units.");
        session.push(Role::Model, "Noted.");

        let history = kaos_core::recall::history_text(&session.id, &session.turns);
        assert!(
            history.contains("USER: Warehouse A holds 340 units."),
            "{history}"
        );
        assert!(history.contains("ASSISTANT: Noted."), "{history}");
        // Oldest first, so the model reads the conversation forwards.
        let a = history.find("340").expect("first fact present");
        let b = history.find("215").expect("second fact present");
        assert!(a < b, "history must read oldest-first: {history}");

        let envelope = kaos_core::chat::DEFAULT_CONTEXT.render_chat(&history, "How many in total?");
        assert!(!envelope.contains("HISTORY_BYTES=0"), "{envelope}");
        assert!(
            envelope.contains("340"),
            "the facts reach the model: {envelope}"
        );
    }

    /// An empty session is not a conversation, and must not turn into one —
    /// the stateless reading is still what a caller who named no session gets.
    #[test]
    fn no_turns_is_no_history() {
        let session = Session::new("m", "/tmp");
        assert!(kaos_core::recall::history_text(&session.id, &session.turns).is_empty());
    }
}

#[cfg(test)]
mod deliberation_tests {
    use super::deliberation;
    use kaos::think::Think;
    use rebis_lang::{Effort, Thinking};

    /// The bug this whole path was written to fix: Kaos overrode
    /// `try_fire_attached` and the evaluator called something below it, so both
    /// wrappers were discarded before they got here. Nothing set the modality
    /// and everything read it. These assertions are about the RULE; that the
    /// rule is reached at all is what `try_fire_effort` now guarantees.
    #[test]
    fn a_closed_gate_stays_closed_whatever_encloses_it() {
        // `>-<` is written on a gate precisely to stop an enclosing form from
        // spending its reply budget on deliberation.
        for effort in [None, Some(Effort::Low), Some(Effort::Max)] {
            assert_eq!(
                deliberation(Thinking::Closed, effort, Think::Max),
                Some(Think::Off),
                "an enclosing {effort:?} reopened a closed gate"
            );
        }
    }

    #[test]
    fn a_written_rung_outranks_the_session_flag() {
        // `--think` is a default for calls that said nothing. A program that
        // named a rung said something.
        assert_eq!(
            deliberation(Thinking::Unsaid, Some(Effort::Low), Think::Max),
            Some(Think::Low)
        );
        assert_eq!(
            deliberation(Thinking::Unsaid, Some(Effort::Max), Think::Off),
            Some(Think::Max)
        );
    }

    #[test]
    fn the_two_axes_compose_rather_than_replace_each_other() {
        // `(: max (<-> A))`: the wrapper places the reasoning, the rung buys it.
        // Reading only the wrapper would spend the session's level instead.
        assert_eq!(
            deliberation(Thinking::Kept, Some(Effort::Max), Think::Low),
            Some(Think::Max)
        );
    }

    #[test]
    fn asking_to_think_without_saying_how_hard_takes_the_session_level() {
        // `<->` asked to think, not how hard — so a `--think=max` run keeps its
        // effort, and a run that named none gets the model's own default.
        assert_eq!(
            deliberation(Thinking::Kept, None, Think::Max),
            Some(Think::Max)
        );
        assert_eq!(
            deliberation(Thinking::Kept, None, Think::Off),
            Some(Think::On),
            "`true`, not a named level: the wire byte a bare KAOS_THINK sends"
        );
    }

    #[test]
    fn a_program_that_says_nothing_pins_nothing() {
        assert_eq!(deliberation(Thinking::Unsaid, None, Think::Max), None);
        assert_eq!(deliberation(Thinking::Unsaid, None, Think::Off), None);
    }
}

/// Render one literal chat task. Shell callers receive a flushed live trace and
/// then the cleaned assistant answer; interactive front ends additionally set
/// `KAOS_CHAT_TRACE` so they can render the same visible work while still
/// receiving a final-answer-only durable conversation turn.
fn chat_task(root: &std::path::Path, task: &str, spec: &Spec) {
    // The TUI and visual editor set this private flag because they collect the
    // child output into a durable assistant turn. A direct shell request leaves
    // it unset and receives the live trace below.
    let stream = !matches!(
        std::env::var("KAOS_CHAT_OUTPUT").as_deref(),
        Ok("1") | Ok("true") | Ok("yes")
    );
    // A person at a shell reads the narration; raw prompts and model JSON are
    // there for whoever asks for them with KAOS_CHAT_TRACE=1.
    let trace = matches!(
        std::env::var("KAOS_CHAT_TRACE").as_deref(),
        Ok("1") | Ok("true") | Ok("yes")
    );

    // `run_direct_rebis_chat` owns the whole Chaos lifecycle: generate fresh
    // Rebis, validate it, execute it, observe it, and return its answer. Keeping
    // those phases in one call prevents a frontend from stopping after source
    // generation and showing code where the answer should be.
    let answering = std::time::Instant::now();
    let tokens_before = kaos_core::tokens::snapshot();
    let result = if std::env::var("KAOS_GOD_AGENT").as_deref() == Ok("1") {
        kaos::fold::open("God workspace · agent activity");
        let result = kaos_agent::god::turn(root, task, spec, |line| {
            for line in line.lines() {
                if kaos_agent::conductor::Narration::is_one(line) {
                    kaos::fold::say(line);
                } else {
                    println!("chat    {line}");
                }
            }
            let _ = io::stdout().flush();
        });
        kaos::fold::close();
        result
    } else {
        run_direct_rebis_chat(root, task, spec, trace)
    };
    let answered_in = answering.elapsed();
    // Every chat turn accounts for itself, whatever the trace setting. The host
    // reading this stream is a chat pane, a run desk or a God workspace holding
    // a being's turn, and none of them can price a child process that only
    // reports its spending when asked to narrate. Emitted before the answer so
    // an interrupted read still carries the accounting.
    let turn_spent = kaos_core::tokens::snapshot().since(tokens_before);
    if !turn_spent.is_empty() && (trace || kaos::fold::enabled()) {
        kaos::fold::say(&kaos_core::tokens::checkpoint_line());
    }
    if stream && !trace {
        narrate(&format!(
            "Done in {} \u{00b7} {} tokens over {} call(s).",
            kaos_core::run_model::took(answered_in),
            kaos_core::tokens::thousands(turn_spent.total()),
            turn_spent.calls
        ));
    }
    match result {
        Ok(answer) => {
            let answer = kaos_core::chat::clean_chat_reply(&answer);
            if !answer.is_empty() {
                if trace {
                    let spent = kaos_core::tokens::snapshot().since(tokens_before);
                    println!(
                        "chat    final answer \u{00b7} {}{}",
                        kaos_core::run_model::clock(answered_in),
                        if spent.is_empty() {
                            String::new()
                        } else {
                            format!(
                                " \u{00b7} {} \u{00b7} {} tokens over {} call(s)",
                                spent.summary(),
                                kaos_core::tokens::thousands(spent.total()),
                                spent.calls
                            )
                        }
                    );
                }
                println!("{answer}");
            } else {
                // A turn that succeeded and said nothing is a FAILURE, and the
                // same one `backend::answered` names on the wire — this is that
                // hole one layer up, where the whole harness rather than a
                // single call came back empty. Printing nothing and exiting 0
                // made the run COMPLETE with no reply, so the surface had
                // nothing to show but `(the task ended without output)`: no
                // error, no answer, and nothing for the reader to act on. Seen
                // with the Claude CLI agent, which can end a turn on its own
                // tool call and leave no final text behind.
                //
                // Said in the `chat error:` vocabulary deliberately. That is
                // what `chat::turn_failed` reads to offer the turn again, and
                // what `pause::retryable_model_error` reads to decide the same
                // question lower down — so an empty turn becomes one the host
                // can re-ask instead of one it has to accept.
                println!(
                    "chat error: {}",
                    kaos_core::chat::clean_chat_reply(
                        "the turn answered nothing; it finished without producing a reply"
                    )
                );
            }
            let _ = io::stdout().flush();
        }
        Err(error) => {
            println!("chat error: {}", kaos_core::chat::clean_chat_reply(&error));
            let _ = io::stdout().flush();
        }
    }
}

/// `raw_task` marks `arg` as one literal chat intent for the current directory,
/// bypassing the `/code` grammar (`[dir] [xK] task -- gate`) so text containing
/// ` -- `, an `x3` token, or a directory-looking word is never rewritten or
/// truncated on its way to the agent.
fn code_task(session: &Session, arg: &str, raw_chat_task: bool) {
    if arg.trim().is_empty() {
        println!(
            "{}",
            ash("code what? e.g. /code . add a --version flag to the CLI")
        );
        println!(
            "{}",
            dim(
                ASH(),
                "  conclave: /code x5 fix the parser -- python3 check.py"
            )
        );
        return;
    }

    // A literal task arriving from the chat composer is not `/code` syntax.
    // In particular, pasted source may legitimately contain ` -- `, start with
    // `x3`, or name a directory; none of those may rewrite or truncate it.
    let (head, verify_cmd) = if raw_chat_task {
        (arg, None)
    } else {
        // Split off an optional `-- <verify cmd>` gate before tokenising the rest.
        match arg.split_once(" -- ") {
            Some((h, v)) if !v.trim().is_empty() => (h.trim(), Some(v.trim().to_string())),
            _ => (arg.trim(), None),
        }
    };

    // Peel leading [dir] and [xK] tokens off the head; the remainder is the task.
    let mut root = ".".to_string();
    let mut k: Option<usize> = None;
    let mut rest = head;
    if !raw_chat_task {
        loop {
            let mut it = rest.splitn(2, char::is_whitespace);
            let first = it.next().unwrap_or("");
            let after = it.next().unwrap_or("").trim();
            if let Some(n) = first
                .strip_prefix('x')
                .and_then(|d| d.parse::<usize>().ok())
            {
                k = Some(n.max(1));
                rest = after;
            } else if std::path::Path::new(first).is_dir() && !after.is_empty() {
                root = first.to_string();
                rest = after;
            } else {
                break;
            }
        }
    }
    let task = rest.trim().to_string();
    if task.is_empty() {
        println!("{}", ash("give the adept a task: /code <dir> <what to do>"));
        return;
    }

    // Gate divination: when the user gives none, the project is read for its own
    // Weighing (tests.py, pytest, cargo, npm, make) — `-- none` opts out. The app
    // sizes the working itself; no one has to know what a conclave is.
    let root_probe = std::path::PathBuf::from(&root);
    let (verify_cmd, divined) = match verify_cmd.as_deref() {
        Some("none") | Some("nogate") => (None, false),
        Some(g) => (Some(g.to_string()), false),
        None => match kaos::conductor::detect_gate(&root_probe) {
            Some(g) => (Some(g), true),
            None => (None, false),
        },
    };

    // Sizing: an explicit xK is honoured exactly (K>1 = the isolated-copy
    // conclave). Otherwise the ADAPTIVE quorum decides for itself: one attempt
    // first, growing only while the gate keeps failing (max 4). No gate → a
    // single adept; sampling more without a Weighing is spend without a selector.
    let adaptive = k.is_none() && verify_cmd.is_some();
    let k = k.unwrap_or(1);

    if raw_chat_task
        && std::env::var("KAOS_GOD_AGENT").as_deref() == Ok("1")
        && session.model.kind == Kind::Simulated
    {
        println!("chat error: select a live model for the God workspace");
        return;
    }
    // The agent needs a live mind. A simulated session has none — default to the
    // configured global model so `/code` works out of the box.
    let spec = if session.model.kind == Kind::Simulated {
        Spec::parse(&kaos_agent::provider::global_model())
    } else {
        session.model.clone()
    };
    if let Err(e) = spec.readiness() {
        if raw_chat_task && std::env::var("KAOS_GOD_AGENT").as_deref() == Ok("1") {
            println!("chat error: {e}");
            return;
        }
        println!(
            "  {} {}",
            fg(RED(), "\u{25cf} the mind is unreachable \u{2014}"),
            ash(&e)
        );
        return;
    }

    let root_path = std::path::PathBuf::from(&root);
    if raw_chat_task {
        chat_task(&root_path, &task, &spec);
        return;
    }
    // In Chaos Mode an explicit `/code` task takes the same generate → validate
    // → execute path as chat. The generated Rebis nodes are still full Kaos
    // tool agents, so this does not turn coding into text-only completion; it
    // makes the orchestration itself live and prompt-specific.
    if kaos_core::chaos::enabled() {
        chat_task(&root_path, &task, &spec);
        return;
    }

    println!();
    println!("  {}  {}", bold(GREEN(), "CONDUCT"), bone(&task));
    println!(
        "  {} {}   {} {}",
        ash("ground"),
        dim(
            ASH(),
            &std::fs::canonicalize(&root)
                .map(|p| p.display().to_string())
                .unwrap_or(root.clone())
        ),
        ash("mind"),
        dim(ASH(), &spec.label()),
    );
    if k > 1 {
        let gate = verify_cmd.as_deref().unwrap_or("(none — consensus only)");
        println!(
            "  {} {}   {} {}",
            ash("conclave"),
            bold(GREEN(), &format!("k={k} adepts, verified best-of-k")),
            ash("gate"),
            dim(ASH(), gate),
        );
    } else if adaptive {
        println!(
            "  {} {}   {} {}",
            ash("quorum"),
            bold(GREEN(), "adaptive — grows only if the Weighing fails"),
            ash(if divined { "gate (divined)" } else { "gate" }),
            dim(ASH(), verify_cmd.as_deref().unwrap_or("")),
        );
    }
    println!(
        "  {}",
        dim(
            ASH(),
            "the adept reads, edits, runs \u{2014} until the Work is done"
        )
    );

    // The inner working, foldable: exactly what is being summoned, with nothing
    // hidden — the mind, the protocol, the budgets, the seeds, the gate. In the
    // TUI this is a collapsed group; the plain CLI skips it (compactness rules).
    if kaos::fold::enabled() {
        kaos::fold::open(&dim(
            ASH(),
            "  \u{2699} the inner working \u{2014} what is really happening",
        ));
        println!("  {}", ash(&format!("mind: {}", spec.label())));
        {
            println!("  {}", dim(ASH(), "protocol: kaos's own <act> loop \u{2014} each turn the model must answer with ONE"));
            println!("  {}", dim(ASH(), "          tool call (read_file/write_file/edit_file/bash/finish); kaos executes"));
            println!("  {}", dim(ASH(), "          it and appends the observation to the transcript; repeat until finish"));
            println!(
                "  {}",
                dim(ASH(), "budgets: 14 steps max \u{b7} 120s per bash command")
            );
        }
        if k > 1 {
            println!("  {}", dim(ASH(), &format!("conclave: {k} adepts, each in an ISOLATED COPY of the target (their messes never mix)")));
            println!(
                "  {}",
                dim(
                    ASH(),
                    &format!(
                        "weighing: {}",
                        verify_cmd
                            .as_deref()
                            .map(|g| format!(
                                "`{g}` runs in each copy; only gate-passing diffs may ship"
                            ))
                            .unwrap_or_else(|| {
                                "NO GATE \u{2014} consensus-only, an honestly weaker signal".into()
                            })
                    )
                )
            );
            println!(
                "  {}",
                dim(
                    ASH(),
                    "vote: the modal verified change-set ships; the quorum ADJOURNS early once the"
                )
            );
            println!(
                "  {}",
                dim(
                    ASH(),
                    "      leader cannot be overtaken \u{2014} remaining adepts are never summoned"
                )
            );
            println!("  {}", dim(ASH(), &format!("sampling: each adept gets a distinct seed derived from hash(task|i) at temp 0.7{}", if spec.kind == Kind::Ollama { "" } else { " (honoured on ollama minds)" })));
        } else if adaptive {
            println!("  {}", dim(ASH(), "quorum: ADAPTIVE \u{2014} attempt 1 runs alone; only a failed Weighing summons another"));
            println!("  {}", dim(ASH(), "        adept (max 4), each with a fresh context carrying the gate's verdict as a"));
            println!("  {}", dim(ASH(), "        distilled memory (retroactive enchantment) and a distinct sampling seed"));
            println!(
                "  {}",
                dim(
                    ASH(),
                    &format!(
                        "weighing: `{}`{}",
                        verify_cmd.as_deref().unwrap_or(""),
                        if divined {
                            " \u{2014} DIVINED from the project's own files (override: -- <cmd>, or -- none)"
                        } else {
                            ""
                        }
                    )
                )
            );
            println!("  {}", dim(ASH(), "in place: edits land in the real tree (review with git diff), like a single adept"));
        }
        let yolo = std::env::var("KAOS_ALLOW_TOOLS")
            .ok()
            .map(|v| v == "1")
            .unwrap_or(false);
        println!(
            "  {}",
            dim(
                ASH(),
                &format!(
                    "authority: {}",
                    if yolo {
                        "unbound \u{2014} the adept may run shell"
                    } else {
                        "edits only (native agent path) \u{2014} note: the <act> loop's bash tool is not gated by this"
                    }
                )
            )
        );
        kaos::fold::close();
    }
    println!("{}", rule(64));

    if k > 1 {
        code_conclave(&root_path, &task, k, verify_cmd.as_deref(), &spec);
        return;
    }

    // ── the adaptive quorum (the default with a gate, on conducted minds) ──
    // A subscription CLI is its own agent with its own retry judgment;
    // adaptation is for the raw-completion minds kaos conducts itself.
    if adaptive {
        let gate = verify_cmd.as_deref().unwrap_or("");
        let spec_for = spec.clone();
        let task_for = task.clone();
        // Shared fold state between the two closures (steps stream INTO a fold per
        // attempt; verdict lines print at top level) — Cells, since both borrow it.
        let fold_open = std::cell::Cell::new(false);
        let step_n = std::cell::Cell::new(0usize);
        let cur_attempt = std::cell::Cell::new(usize::MAX);
        let root_for = root_path.clone();
        let outcome = kaos::conductor::run_adaptive_with(
            &root_path,
            &task,
            gate,
            move |i, intent, steps_budget, on| {
                // Each turn of the spiral samples from the other universe:
                // solar (cold) first, its lunar twin (hot) on the banished retry.
                let mut sampling =
                    kaos::backend::Sampling::seeded(hash_str(&format!("adaptive|{task_for}|{i}")));
                sampling.temperature = kaos::spiral::Polarity::of_attempt(i).temperature();
                // Paradigm-switching restart (belief-as-tool): the banished retry
                // adopts a DIFFERENT approach, not just a reseed — a weak model's
                // measured failure is fixating on one wrong hypothesis across turns.
                let framed = match paradigm(i) {
                    "" => intent.to_string(),
                    p => format!("{intent}\n\nApproach for this attempt: {p}"),
                };
                run_session(&root_for, &framed, &spec_for, sampling, steps_budget, on)
            },
            {
                let spec_d = spec.clone();
                let task_d = task.clone();
                move |gnosis: &str| dream_between(&spec_d, &task_d, gnosis)
            },
            &kaos::spiral::budgets(max_steps().max(16) * 3),
            120,
            |attempt, step| {
                // Each attempt's steps live in their own fold, opened lazily.
                if attempt != cur_attempt.get() {
                    if fold_open.get() {
                        kaos::fold::close();
                    }
                    kaos::fold::open(&format!(
                        "\u{25c9} attempt {}  \u{2014} the adept works\u{2026}",
                        attempt + 1
                    ));
                    fold_open.set(true);
                    cur_attempt.set(attempt);
                    step_n.set(0);
                }
                step_n.set(step_n.get() + 1);
                render_step(step_n.get(), step);
            },
            |line| {
                if fold_open.get() {
                    kaos::fold::close();
                    fold_open.set(false);
                }
                println!("  {}", ash(line));
            },
        );
        println!("{}", rule(64));
        if outcome.verified {
            println!(
                "  {}  {}",
                bold(CALM(), "\u{25cf} the Work is done \u{2014} weighed true"),
                dim(
                    ASH(),
                    &format!("({} attempt(s); review with git diff)", outcome.attempts)
                ),
            );
        } else {
            println!(
                "  {}  {}",
                fg(RED(), "\u{25cf} the Weighing never passed"),
                ash(&format!(
                    "after {} attempt(s) \u{2014} the edits stand for your review; the gate says what remains",
                    outcome.attempts
                )),
            );
        }
        return;
    }

    // ── single adept (k=1) ──
    // Every mind is a raw completion endpoint, so it is driven through Kaos's
    // own <act> loop below.

    // ── the Forge ──
    // No gate was given or divined — but the Weighing is the whole edge, so
    // FORGE one: a fib-budgeted phase-zero session writes kaos_repro.py, a
    // standalone script distilled from the issue that exits non-zero while
    // the bug lives and 0 once it is fixed. If the forged sigil verifiably
    // FAILS right now, it becomes the gate and the full machinery engages —
    // spiral, gnosis crossing, lunar audit. If the forge fizzles, fall
    // through to the gateless spiral unchanged.
    let forge_enabled = !kaos::config::enabled("KAOS_NO_FORGE");
    if forge_enabled {
        let forge_gate = "python3 kaos_repro.py";
        println!("  {}", ash("\u{2692} the Forge \u{2014} no gate exists, so one is being forged from the issue\u{2026}"));
        let mut sampling = kaos::backend::Sampling::seeded(hash_str(&format!("forge|{task}")));
        sampling.temperature = kaos::spiral::Polarity::Solar.temperature();
        let forge_task = format!(
            "{task}\n\nDo NOT fix anything yet. Your ONLY job: write kaos_repro.py in the \
             project root — a standalone script that REPRODUCES the reported bug: it must \
             exit non-zero (assert or sys.exit(1)) while the bug exists and exit 0 once the \
             bug is fixed. Locate the relevant code fast (grep, narrow the candidates each \
             round), write the script, run `{forge_gate}` to CONFIRM it currently fails, \
             then finish."
        );
        let mut n_forge = 0;
        let forge_session = run_session(&root_path, &forge_task, &spec, sampling, 8, &mut |step| {
            n_forge += 1;
            render_step(n_forge, step);
        });
        // The forged sigil must exist and must FAIL now — a repro that already
        // passes proves nothing and would gate the quorum on a lie.
        let forged = root_path.join("kaos_repro.py").exists() && {
            let out = kaos::conductor::run_shell(&root_path, forge_gate, 120);
            !out.starts_with("exit 0")
        };
        if forged {
            println!("  {}", bold(GREEN(), "\u{2692} the gate is forged \u{2014} kaos_repro.py fails as the issue describes"));
            let gnosis = kaos::spiral::gnosis(&forge_session);
            // The Lost Sigil (G14): the metric is banished from the context.
            // The self is told a hidden Weighing judges it — never which file,
            // never its contents; the gate runs automatically after each
            // attempt and the executor seals the verifier against mutation.
            let intent = format!(
                "{task}\n\nA hidden Weighing, forged from this issue, judges every attempt \
                 automatically — you cannot see or alter it. Reproduce the reported behaviour \
                 yourself, fix the SOURCE code only (never anything under a tests/ directory), \
                 verify by exercising the behaviour, then finish. What the forging \
                 established:\n{gnosis}"
            );
            let spec_for = spec.clone();
            let task_for = task.clone();
            let root_for = root_path.clone();
            let outcome = kaos::conductor::run_adaptive_with(
                &root_path,
                &intent,
                forge_gate,
                move |i, attempt_intent, steps_budget, on| {
                    let mut s = kaos::backend::Sampling::seeded(hash_str(&format!(
                        "forged|{task_for}|{i}"
                    )));
                    s.temperature = kaos::spiral::Polarity::of_attempt(i).temperature();
                    run_session(&root_for, attempt_intent, &spec_for, s, steps_budget, on)
                },
                {
                    let spec_d = spec.clone();
                    let task_d = task.clone();
                    move |gnosis: &str| dream_between(&spec_d, &task_d, gnosis)
                },
                &kaos::spiral::budgets(max_steps().max(16) * 3),
                120,
                |_, step| {
                    n_forge += 1;
                    render_step(n_forge, step);
                },
                |line| println!("  {}", ash(line)),
            );
            let _ = std::fs::remove_file(root_path.join("kaos_repro.py"));
            println!("{}", rule(64));
            if outcome.verified {
                println!(
                    "  {}  {}",
                    bold(
                        GREEN(),
                        "\u{25cf} the Work is done \u{2014} weighed true by the forged gate"
                    ),
                    dim(ASH(), &format!("({} attempt(s))", outcome.attempts)),
                );
            } else {
                println!(
                    "  {}  {}",
                    fg(RED(), "\u{25cf} the forged Weighing never passed"),
                    ash(&format!(
                        "after {} attempt(s) \u{2014} the edits stand for review",
                        outcome.attempts
                    )),
                );
            }
            return;
        }
        println!("  {}", ash("\u{2692} the forge fizzled \u{2014} no verifiable repro; the gateless spiral proceeds"));
        let _ = std::fs::remove_file(root_path.join("kaos_repro.py"));
    }

    // ── the gateless spiral ──
    // No gate to weigh by, but a FIZZLE is observable without one: a session
    // that errors, exhausts its steps, or "finishes" having changed nothing.
    // Solve times are heavy-tailed, so restart theory applies: banish the
    // fizzled context whole and try again under the other stars, with a
    // Fibonacci-longer budget. A session that edited files ends the spiral —
    // judgement then belongs to the user (or the gate, when there is one).
    let budgets = kaos::spiral::budgets(max_steps().max(14) + 7);
    let total_attempts = budgets.len();
    let mut n = 0;
    let mut intent = task.clone();
    let mut session_out: Option<kaos::conductor::Session> = None;
    for (attempt, &steps_budget) in budgets.iter().enumerate() {
        let polarity = kaos::spiral::Polarity::of_attempt(attempt);
        if attempt > 0 {
            println!(
                "  {}",
                ash(&format!(
                    "\u{25cf} the working fizzled \u{2014} banished; the spiral turns ({} stars, {} steps)",
                    polarity.name(),
                    steps_budget
                )),
            );
        }
        let mut sampling =
            kaos::backend::Sampling::seeded(hash_str(&format!("spiral|{task}|{attempt}")));
        sampling.temperature = polarity.temperature();
        let session = run_session(
            &root_path,
            &intent,
            &spec,
            sampling,
            steps_budget,
            &mut |step| {
                n += 1;
                render_step(n, step);
            },
        );
        let fizzle = kaos::spiral::fizzled(&session);
        session_out = Some(session);
        if !fizzle || attempt + 1 == total_attempts {
            break;
        }
        // The Gnosis Crossing: both polarities of what the banished self
        // learned — the map it drew (positive) and the verdict (negative).
        let gnosis = session_out
            .as_ref()
            .map(kaos::spiral::gnosis)
            .unwrap_or_default();
        // The Dream (G12): a toolless, lunar divination over the banished
        // working seeds the next self with one hypothesis to test first.
        let dream = dream_between(&spec, &task, &gnosis);
        intent = format!(
            "{task}\n\nYou have attempted this before; that working was banished, but its gnosis crosses:\n{gnosis}{dream}\
             Use the map — go straight to what matters, make the change, verify it, then finish."
        );
    }
    let Some(session_out) = session_out else {
        eprintln!("kaos: the execution plan contained no attempts");
        return;
    };

    println!("{}", rule(64));
    if let Some(err) = &session_out.error {
        println!(
            "  {} {}",
            fg(RED(), "\u{25cf} the Work falters \u{2014}"),
            ash(err)
        );
    } else if session_out.finished {
        println!(
            "  {}  {}",
            bold(CALM(), "\u{25cf} the Work is done"),
            ash(&session_out.final_message),
        );
    } else {
        println!(
            "  {}  {}",
            fg(RED(), "\u{25cf} budget spent"),
            ash("the Work stands unfinished")
        );
    }
}

/// The verified best-of-k coding conclave: k adepts each work an isolated copy of the
/// target, a gate weighs each, and the consensus verified diff ships. Each adept's
/// full trace is emitted inside a **fold** so the reader sees a one-line verdict and
/// can expand the steps.
fn code_conclave(
    root: &std::path::Path,
    task: &str,
    k: usize,
    verify_cmd: Option<&str>,
    spec: &Spec,
) {
    use kaos::conductor::{run_conclave, ConclaveEvent};

    // k adepts, each a fresh conductor over the same mind. Diversity is *controlled*:
    // each adept samples with a distinct seed derived from the task and its index
    // (honoured on ollama minds, where the seed can actually be pinned), so the k
    // attempts genuinely differ yet the whole conclave reproduces from its task.
    // Every adept works a private copy, so their attempts never collide.
    let names = [
        "Frater Stokastikos",
        "Soror Bellona",
        "Frater Hermeticus",
        "Soror Genetrix",
        "Frater Tenebrae",
        "Soror Nox",
        "Frater Ludens",
    ];
    let adepts: Vec<(String, Box<dyn Chat>)> = (0..k)
        .map(|i| {
            let sampling = kaos::backend::Sampling::seeded(hash_str(&format!("{task}|{i}")));
            let chat: Box<dyn Chat> = Box::new(ProviderChat {
                spec: spec.clone(),
                timeout_s: 120,
                sampling: Some(sampling),
            });
            (names[i % names.len()].to_string(), chat)
        })
        .collect();

    let mut step_n = 0usize;
    let mut open_fold = false;
    let res = run_conclave(
        root,
        task,
        verify_cmd,
        adepts,
        max_steps(),
        120,
        |ev| match ev {
            ConclaveEvent::AdeptStart { i, k, name } => {
                step_n = 0;
                kaos::fold::open(&format!(
                    "\u{25c9} adept {}/{}  {}  \u{2014} working an isolated copy\u{2026}",
                    i + 1,
                    k,
                    name,
                ));
                open_fold = true;
            }
            ConclaveEvent::Step { i: _, step } => {
                step_n += 1;
                render_step(step_n, &step);
            }
            ConclaveEvent::AdeptEnd {
                i,
                verified,
                changed,
                diff_lines,
                note,
            } => {
                // Close the fold FIRST so the verdict prints at top level — the reader sees
                // each adept's outcome even with the step-detail fold collapsed.
                if open_fold {
                    kaos::fold::close();
                    open_fold = false;
                }
                let mark = if verified {
                    bold(CALM(), "\u{2713} adept weighed true")
                } else {
                    fg(RED(), "\u{2717} adept false")
                };
                println!(
                    "  {} {}  {}",
                    mark,
                    dim(
                        ASH(),
                        &format!("[{}] {changed} file(s), +/- {diff_lines} lines", i + 1)
                    ),
                    dim(ASH(), &note),
                );
            }
            ConclaveEvent::Adjourned { convened, k } => {
                println!(
                "  {}  {}",
                bold(CALM(), "\u{25cf} the quorum adjourns"),
                dim(ASH(), &format!(
                    "the vote is beyond overturning after {convened}/{k} adepts \u{2014} the rest are never summoned"
                )),
            );
            }
            ConclaveEvent::Shipped {
                winner,
                votes,
                gated,
                files,
            } => {
                println!("{}", rule(64));
                let how = if gated {
                    "verified"
                } else {
                    "consensus-only (no gate)"
                };
                println!(
                    "  {}  {}",
                    bold(CALM(), "\u{25cf} SHIPPED"),
                    ash(&format!(
                    "adept {}'s {how} diff \u{2014} {votes}/{k} agreed, {files} file(s) written",
                    winner + 1,
                )),
                );
                if !gated {
                    println!("  {}", dim(ASH(), "no gate given: this is consensus, not verification. add `-- <test cmd>` to weigh it."));
                }
            }
            ConclaveEvent::NothingShipped { gated } => {
                println!("{}", rule(64));
                if gated {
                    println!(
                        "  {}  {}",
                        fg(RED(), "\u{25cf} nothing ships"),
                        ash("no adept's diff passed the gate \u{2014} the project is untouched")
                    );
                } else {
                    println!(
                        "  {}  {}",
                        fg(RED(), "\u{25cf} nothing ships"),
                        ash("no adept finished with a diff")
                    );
                }
            }
        },
    );

    if let Err(e) = res {
        if open_fold {
            kaos::fold::close();
        }
        println!(
            "  {} {}",
            fg(RED(), "\u{25cf} the conclave falters \u{2014}"),
            ash(&e.to_string())
        );
    }
}

/// Render one agent step live and *compressed*: file edits become a two-line
/// `-/+` diff, writes a `+A -B` summary, and command runs show the command and a
/// condensed result. Everything is one-lined and truncated so it streams tightly.
/// How much of a generated program stands in the visible listing before the
/// rest is left to the fold beside it.
///
/// Forty lines is a generous orchestration. The cap exists for the pathological
/// case — a composer that emits four hundred lines — where an uncapped listing
/// would push the conversation off the screen and bury the very thing it was
/// trying to show.
const GENERATED_VISIBLE_LINES: usize = 40;

/// Show a generated Rebis program where a person will actually see it.
///
/// It used to go only in a fold, and a fold in every frontend means collapsed:
/// the one artifact chaos mode exists to produce — the program that is about to
/// run, and the only account of what a person's words became — was a keypress
/// away and therefore, in practice, unread. In the Rebis-run path it was worse:
/// the listing was gated on `fold::enabled()`, so a plain terminal printed
/// nothing at all and the program that ran was never shown anywhere.
///
/// Emitted through `fold::say`, so it stands at the top level of whatever
/// section it is written from. The complete source still follows in a fold, so
/// nothing is lost to the cap and a long generation can be read in full.
fn show_generated_program(title: &str, source: &str) {
    let lines: Vec<&str> = source.lines().collect();
    kaos::fold::say(&format!(
        "  {} {}",
        fg(GREEN(), "\u{25c8} rebis"),
        bone(title)
    ));
    for line in lines.iter().take(GENERATED_VISIBLE_LINES) {
        kaos::fold::say(&format!("  {}", dim(ASH(), line)));
    }
    if lines.len() > GENERATED_VISIBLE_LINES {
        kaos::fold::say(&format!(
            "  {}",
            ash(&format!(
                "\u{2026} {} more line(s) \u{00b7} the complete source is in the section below",
                lines.len() - GENERATED_VISIBLE_LINES
            ))
        ));
    }
    // The complete source, always, in a section named the same way on every
    // surface. It used to appear only when the preview above was cut, which
    // made the artifact a property of its own length: a nine-line program was
    // narration, a fifty-line one was a document. The visual editor paints this
    // section as Rebis and opens it; the TUI folds it; a pipe prints it flat.
    kaos::fold::open(&kaos_core::chaos::composed_summary(source.len()));
    for line in &lines {
        println!("{}", kaos_core::chaos::composed_line(line));
    }
    kaos::fold::close();
    let _ = io::stdout().flush();
}

fn render_step(n: usize, step: &Step) {
    let idx = dim(ASH(), &format!("{n:>2}"));
    match &step.tool {
        Tool::Budget { steps, why } => {
            println!("  {} +{steps} steps · {why}", ash("budget"));
        }
        Tool::ReadFile { path } => {
            println!(
                "  {} {} {}",
                idx,
                fg(GREEN(), "\u{25cb} read"),
                dim(ASH(), path)
            );
            explain(step);
        }
        Tool::EditFile {
            path,
            find,
            replace,
        } => {
            // The change, as a REAL diff streamed inline (bounded; full in the fold).
            println!(
                "  {} {} {}",
                idx,
                bold(PURPLE(), "\u{00b1} edit"),
                bone(path)
            );
            explain(step);
            // A refused or unmatched edit changed nothing; drawing its diff
            // made a failure read as the fix.
            if step.observation.starts_with("edited ") {
                inline_diff(find, '-', ASH());
                inline_diff(replace, '+', GREEN());
            } else {
                println!(
                    "     {}",
                    dim(PURPLE(), &one_line(step.observation.trim(), 120))
                );
            }
        }
        Tool::WriteFile { path, contents } => {
            // The conductor's observation already carries "+A -B" / "N lines".
            println!(
                "  {} {} {}  {}",
                idx,
                bold(PURPLE(), "\u{271a} write"),
                bone(path),
                dim(GREEN(), &one_line(step.observation.trim(), 60)),
            );
            explain(step);
            // A created/rewritten file shows its head inline, like a diff.
            if step.observation.starts_with("wrote ") || step.observation.starts_with("created ") {
                inline_diff(contents, '+', GREEN());
            }
        }
        Tool::Bash { cmd, .. } => {
            // Code execution: the command, then a condensed result.
            println!(
                "  {} {} {}",
                idx,
                bold(GREEN(), "$"),
                bone(&one_line(cmd, 84))
            );
            explain(step);
            let (exit, tail) = bash_result(&step.observation);
            let colour = if exit == "exit 0" { CALM() } else { RED() };
            let line = if tail.is_empty() {
                exit.clone()
            } else {
                format!("{exit} \u{00b7} {tail}")
            };
            println!(
                "     {} {}",
                fg(colour, "\u{2192}"),
                dim(ASH(), &one_line(&line, 88))
            );
        }
        Tool::Crawl {
            seeds,
            scope,
            pages,
            ..
        } => {
            println!(
                "  {} {} {}",
                idx,
                fg(GREEN(), "\u{25cb} crawl"),
                dim(
                    ASH(),
                    &format!("{} seed(s), {scope}, max {pages}", seeds.len())
                )
            );
            explain(step);
        }
        Tool::SiteSearch { query, .. } => {
            println!(
                "  {} {} {}",
                idx,
                fg(GREEN(), "\u{25cb} site search"),
                dim(ASH(), query)
            );
            explain(step);
        }
        Tool::Browse { action, target, .. } => {
            println!(
                "  {} {} {}",
                idx,
                fg(GREEN(), &format!("\u{25cb} browse {action}")),
                dim(ASH(), target)
            );
            explain(step);
        }
        Tool::Hint { ask } => {
            // The question, then the nudge itself: a hint is short, and it is
            // the one observation a reader most wants to see the words of.
            println!(
                "  {} {} {}",
                idx,
                fg(PURPLE(), "\u{2727} hint"),
                bone(&one_line(ask, 72))
            );
            explain(step);
            for line in step.observation.lines().filter(|line| *line != "HINT") {
                println!("     {} {}", dim(ASH(), "\u{2192}"), dim(ASH(), line));
            }
        }
        Tool::Search { query } => {
            // What was asked, then how many places it found — the URLs
            // themselves are in the fold, since one line of them is unreadable.
            println!(
                "  {} {} {}",
                idx,
                fg(PURPLE(), "\u{2315} search"),
                bone(&one_line(query, 72))
            );
            explain(step);
            let found = step
                .observation
                .lines()
                .filter(|line| line.contains("http"))
                .count();
            println!(
                "     {} {}",
                dim(ASH(), "\u{2192}"),
                dim(ASH(), &format!("{found} result(s)"))
            );
        }
        Tool::Recall { query, turns, .. } => {
            // What it went looking for in its own past, then how much of that
            // past came back — the turns themselves are in the fold.
            let asked = if turns.is_empty() {
                one_line(query, 72)
            } else {
                turns
                    .iter()
                    .map(|n| format!("#{n}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            println!(
                "  {} {} {}",
                idx,
                fg(PURPLE(), "\u{21ba} recall"),
                bone(&asked)
            );
            explain(step);
            println!(
                "     {} {}",
                dim(ASH(), "\u{2192}"),
                dim(
                    ASH(),
                    &format!(
                        "{} line(s) of earlier conversation",
                        step.observation.lines().count()
                    )
                )
            );
        }
        Tool::Keep { text, instead_of } => {
            // A keep is the cheapest thing an agent does and the longest-lived:
            // one line now, carried into every turn afterwards. Show what was
            // written, in full, because it is short and because the person is
            // the one who lives with it.
            println!(
                "  {} {} {}",
                idx,
                fg(PURPLE(), "\u{2691} keep"),
                bone(&one_line(text, 72))
            );
            if let Some(older) = instead_of {
                println!(
                    "     {} {}",
                    dim(ASH(), "\u{2192}"),
                    dim(ASH(), &format!("replaces !{older}"))
                );
            }
            explain(step);
        }
        Tool::Fetch { url } => {
            println!(
                "  {} {} {}",
                idx,
                fg(PURPLE(), "\u{2913} fetch"),
                dim(ASH(), &one_line(url, 84))
            );
            explain(step);
            println!(
                "     {} {}",
                dim(ASH(), "\u{2192}"),
                dim(
                    ASH(),
                    &format!("{} characters read", step.observation.chars().count())
                )
            );
        }
        Tool::Rebis { note, source } => {
            // A run about to appear beneath this one. Naming it here is what
            // makes the child, when it shows up, obviously this run's doing.
            println!(
                "  {} {} {}",
                idx,
                fg(GREEN(), "\u{2325} rebis run"),
                bone(&one_line(note, 70))
            );
            explain(step);
            println!(
                "     {} {}",
                dim(ASH(), "\u{2192}"),
                dim(ASH(), &format!("{} bytes of program", source.len()))
            );
        }
        Tool::PluginCatalog => println!("  {} plugins {}", idx, one_line(&step.observation, 110)),
        Tool::Plugin { plugin, hook, .. } => {
            println!("  {} {plugin}/{hook} {}", idx, one_line(&step.observation, 110))
        }
        Tool::App { .. } => println!("  {} app {}", idx, one_line(&step.observation, 110)),
        Tool::RebisEval { source } => {
            // Synchronous, so the value is already in hand and belongs on the
            // line: the reader waits for this call exactly as the mind does, and
            // the answer — or the reason there is none — is what they waited for.
            println!(
                "  {} {} {}",
                idx,
                fg(GREEN(), "\u{2325} rebis_eval"),
                dim(ASH(), &format!("{} bytes", source.len()))
            );
            explain(step);
            let verdict = if step.observation.starts_with("error:")
                || step.observation.starts_with("REFUSED")
            {
                fg(RED(), &one_line(&step.observation, 110))
            } else {
                dim(ASH(), &one_line(&step.observation, 110))
            };
            println!("     {} {}", dim(ASH(), "\u{2192}"), verdict);
        }
        Tool::RebisModules { query, .. } => {
            // What it went looking for in the library, then how much of it
            // came back — the catalogue itself is in the fold.
            println!(
                "  {} {} {}",
                idx,
                fg(GREEN(), "\u{25a4} rebis modules"),
                dim(ASH(), &one_line(query, 64))
            );
            explain(step);
            println!(
                "     {} {}",
                dim(ASH(), "\u{2192}"),
                dim(
                    ASH(),
                    &format!("{} line(s) listed", step.observation.lines().count())
                )
            );
        }
        Tool::Timer { after, note } => {
            // The run is about to go quiet, so the reason is the whole line:
            // otherwise the silence that follows looks like a stall.
            println!(
                "  {} {} {}",
                idx,
                fg(PURPLE(), "\u{23f0} timer"),
                bone(&one_line(after, 12))
            );
            explain(step);
            println!(
                "     {} {}",
                dim(ASH(), "\u{2192}"),
                dim(ASH(), &one_line(note, 88))
            );
        }
        Tool::Finish { message } => {
            // The final message is the deliverable — as long as it needs to be.
            println!("  {} {}", idx, bold(GREEN(), "\u{2691} finish"));
            explain(step);
            for line in message.lines().filter(|l| !l.trim().is_empty()) {
                println!("     {}", bone(line));
            }
        }
    }
    // Progress is delivered separately before the action starts.
    render_step_detail(n, step);
}

/// The narration printed under the LAST step, so a chain of gestures cast in one
/// breath does not repeat the single sentence the mind said about all of them.
static LAST_NARRATION: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Print the line that explains the step above it.
///
/// Every step gets one — that is the point of it. The mind's own narration is
/// the best explanation there is, so it goes first when there is one; but a
/// model that narrates nothing, or narrates once for a chain of five gestures,
/// must not leave the reader guessing what the line above them means. So the
/// fallback says what the gesture IS, from the gesture itself. Nothing here is
/// invented: it is either what the mind said or what the tool does.
fn explain(step: &Step) {
    let spoken = step
        .thought
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_string();
    let mut last = LAST_NARRATION.lock().unwrap_or_else(|e| e.into_inner());
    let line = if spoken.is_empty() || *last == spoken {
        // Said nothing, or said it already one gesture ago.
        gesture_of(step)
    } else {
        last.clone_from(&spoken);
        spoken
    };
    drop(last);
    println!(
        "     {}",
        dim(GREEN(), &format!("\u{263d} {}", trunc_line(&line, 92)))
    );
}

/// What this kind of step is, in one plain sentence — the explanation of last
/// resort, true of the gesture whether or not the mind described it.
fn gesture_of(step: &Step) -> String {
    match &step.tool {
        Tool::Budget { steps, why } => {
            format!("asks for {steps} more steps — {why}")
        }
        Tool::ReadFile { path } => format!("reads {path} into what it knows"),
        Tool::EditFile { path, .. } => {
            format!("changes one exact passage of {path} — the diff below is it")
        }
        Tool::WriteFile { path, contents } => format!(
            "writes {} lines to {path}",
            contents
                .lines()
                .count()
                .max(usize::from(!contents.is_empty()))
        ),
        Tool::Bash { .. } => {
            "runs that command in the project and reads what it prints".to_string()
        }
        Tool::Search { .. } => {
            "searches the open web — this returns a ranked list of pages, not an answer".to_string()
        }
        Tool::Hint { .. } => {
            "spends a scarce hint shot — an oracle's nudge, never the answer".to_string()
        }
        Tool::Crawl {
            seeds,
            scope,
            pages,
            ..
        } => format!(
            "reads up to {pages} page(s) from {} seed(s), staying within the {scope}, and \
             adds them to the searchable corpus",
            seeds.len()
        ),
        Tool::SiteSearch { .. } => {
            "searches only the pages already crawled, not the open web".to_string()
        }
        Tool::Browse { action, target, .. } => match action.as_str() {
            "open" => format!("opens {target} in a live browser it can then act on"),
            "page" => "reads the page the browser is on right now".to_string(),
            "click" => format!("clicks {target:?} on the page and reports where that led"),
            "type" => format!("types into {target} on the page"),
            "scroll" => "scrolls the page, which on some sites loads more".to_string(),
            _ => "goes back to the previous page".to_string(),
        },
        Tool::Fetch { url } => format!(
            "reads that page as text{}",
            url.split('/')
                .nth(2)
                .map(|host| format!(" from {host}"))
                .unwrap_or_default()
        ),
        Tool::Recall { query, turns, .. } => {
            if turns.is_empty() {
                format!("looks back through this conversation for {query:?}")
            } else {
                format!(
                    "reads {} earlier turn(s) of this conversation in full",
                    turns.len()
                )
            }
        }
        Tool::Keep { text, instead_of } => match instead_of {
            Some(older) => format!("replaces kept note !{older} with {}", one_line(text, 48)),
            None => format!("keeps {} in front of every later turn", one_line(text, 48)),
        },
        Tool::Rebis { .. } => "opens a Rebis program as a run nested under this one".to_string(),
        Tool::PluginCatalog => "refreshes plugin tools".into(),
        Tool::Plugin { plugin, hook, .. } => format!("calls {plugin}/{hook}"),
        Tool::App { .. } => "operates the current Kaos window".into(),
        Tool::RebisEval { .. } => {
            "runs a Rebis program here and now, and reads its value back before going on"
                .to_string()
        }
        Tool::RebisModules { query, .. } => {
            if query.trim().is_empty() {
                "reads the Rebis module library \u{2014} what standard modules exist to import"
                    .to_string()
            } else {
                format!(
                    "looks through the Rebis module library for {}",
                    one_line(query, 48)
                )
            }
        }
        Tool::Timer { after, .. } => {
            format!("sets the work aside for {after} and is handed the note back when it comes due")
        }
        Tool::Finish { .. } => {
            "the work is done and verified; this is what the run returns".to_string()
        }
    }
}

/// Stream up to 6 lines of a change block inline, opencode-style, with a count
/// of what remains (the complete text lives in the step's fold).
fn inline_diff(text: &str, sign: char, colour: (u8, u8, u8)) {
    const SHOWN: usize = 6;
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() && !text.is_empty() {
        println!(
            "     {}",
            fg(colour, &format!("{sign} {}", trunc_line(text, 88)))
        );
        return;
    }
    for l in lines.iter().take(SHOWN) {
        println!(
            "     {}",
            fg(colour, &format!("{sign} {}", trunc_line(l, 88)))
        );
    }
    if lines.len() > SHOWN {
        println!(
            "     {}",
            dim(
                ASH(),
                &format!(
                    "{sign} \u{2026} {} more lines (in the fold)",
                    lines.len() - SHOWN
                )
            )
        );
    }
}

/// The expandable truth of a step — what *really* happened, foldable in the TUI:
/// the model's complete visible text, the full diff, and the whole command output.
/// Emitted only under the fold protocol (the TUI); the plain CLI keeps its compact
/// trace above. No limits belong here: the run browser owns scrolling and wrapping.
fn render_step_detail(n: usize, step: &Step) {
    if !kaos::fold::enabled() {
        return;
    }
    let title = match &step.tool {
        Tool::Budget { steps, .. } => format!("budget +{steps}"),
        Tool::ReadFile { path } => format!("read {path}"),
        Tool::EditFile { path, .. } => format!("edit {path}"),
        Tool::WriteFile { path, .. } => format!("write {path}"),
        Tool::Bash { cmd, .. } => format!("$ {}", one_line(cmd, 48)),
        Tool::Search { query } => format!("search {}", one_line(query, 44)),
        Tool::Hint { ask } => format!("hint {}", one_line(ask, 44)),
        Tool::Crawl { seeds, scope, .. } => {
            format!("crawl {} seed(s) within {scope}", seeds.len())
        }
        Tool::SiteSearch { query, .. } => format!("site search {}", one_line(query, 40)),
        Tool::Browse { action, target, .. } => {
            format!("browse {action} {}", one_line(target, 40))
        }
        Tool::Fetch { url } => format!("fetch {}", one_line(url, 48)),
        Tool::Recall { query, turns, .. } => {
            if turns.is_empty() {
                format!("recall {}", one_line(query, 44))
            } else {
                format!("recall {} turn(s)", turns.len())
            }
        }
        Tool::Keep { text, .. } => format!("keep {}", one_line(text, 44)),
        Tool::Rebis { note, .. } => format!("rebis run {}", one_line(note, 40)),
        Tool::PluginCatalog => "plugin catalog".into(),
        Tool::Plugin { plugin, hook, .. } => format!("{plugin}/{hook}"),
        Tool::App { .. } => "app".into(),
        Tool::RebisEval { source } => format!("rebis_eval ({} bytes)", source.len()),
        Tool::RebisModules { query, .. } => format!("rebis modules {}", one_line(query, 40)),
        Tool::Timer { after, .. } => format!("timer {after}"),
        Tool::Finish { .. } => "finish".to_string(),
    };
    kaos::fold::open(&dim(
        ASH(),
        &format!(
            "    \u{22ef} step {n} in full \u{2014} {title} \u{00b7} {}{}",
            kaos_core::run_model::clock(step.took),
            if step.tokens.is_empty() {
                String::new()
            } else {
                format!(" \u{00b7} {}", step.tokens.summary())
            }
        ),
    ));
    if !step.thought.is_empty() {
        println!("  {}", fg(GREEN(), "\u{263d} complete model text:"));
        for l in step.thought.lines() {
            println!("    {}", dim(ASH(), l));
        }
    }
    match &step.tool {
        Tool::Budget { .. } | Tool::Hint { .. } => {}
        Tool::EditFile { find, replace, .. } => {
            println!("  {}", ash("the exact change:"));
            for l in find.lines() {
                println!("    {}", fg(RED(), &format!("- {l}")));
            }
            for l in replace.lines() {
                println!("    {}", fg(GREEN(), &format!("+ {l}")));
            }
        }
        Tool::WriteFile { contents, .. } => {
            println!(
                "  {}",
                ash(&format!(
                    "the new contents ({} lines):",
                    contents.lines().count()
                ))
            );
            for l in contents.lines() {
                println!("    {}", fg(GREEN(), &format!("+ {l}")));
            }
        }
        Tool::Bash { .. } => {
            println!("  {}", ash("the full output:"));
            for l in step.observation.lines() {
                println!("    {}", dim(ASH(), l));
            }
        }
        Tool::ReadFile { .. } => {
            println!("  {}", ash("what it saw:"));
            for l in step.observation.lines() {
                println!("    {}", dim(ASH(), l));
            }
        }
        Tool::Crawl { .. } | Tool::SiteSearch { .. } | Tool::Browse { .. } => {
            // The whole report: which pages were read, which were skipped and
            // why, and whether the crawl stopped early. A truncated crawl that
            // looked complete would be the worst thing this could hide.
            println!("  {}", ash("what it found:"));
            for l in step.observation.lines() {
                println!("    {}", dim(ASH(), l));
            }
        }
        Tool::Search { .. } => {
            // Every result in full, so the reader can see which page an
            // assertion later in the run actually came from.
            println!("  {}", ash("what it found:"));
            for l in step.observation.lines() {
                println!("    {}", dim(ASH(), l));
            }
        }
        Tool::Fetch { url } => {
            println!("  {}", ash(&format!("the page, as read \u{2014} {url}:")));
            for l in step.observation.lines() {
                println!("    {}", dim(ASH(), l));
            }
        }
        Tool::Recall { .. } => {
            // Every recalled turn in full. This is the reader's only chance to
            // see WHICH part of the past an answer was built on — the prompt
            // itself no longer carries it.
            println!("  {}", ash("what it remembered:"));
            for l in step.observation.lines() {
                println!("    {}", dim(ASH(), l));
            }
        }
        Tool::Keep { .. } => {
            println!("  {}", ash("what it kept, and what the memory now holds:"));
            for l in step.observation.lines() {
                println!("    {}", dim(ASH(), l));
            }
        }
        Tool::Rebis { source, .. } => {
            // The program in full: it is about to run, and this is the only
            // place it is shown before it does.
            println!("  {}", ash("the program it asked to run:"));
            for l in source.lines() {
                println!("    {}", dim(ASH(), l));
            }
        }
        Tool::PluginCatalog | Tool::Plugin { .. } | Tool::App { .. } => {
            println!("  {}", one_line(&step.observation, 240))
        }
        Tool::RebisEval { source } => {
            // Both halves in full: the program it ran and the value that came
            // back. The value is the point of the tool, and a reader who can see
            // only one of the two cannot tell a wise program from a lucky one.
            println!("  {}", ash("the program it ran:"));
            for l in source.lines() {
                println!("    {}", dim(ASH(), l));
            }
            println!("  {}", ash("what it returned:"));
            for l in step.observation.lines() {
                println!("    {}", dim(ASH(), l));
            }
        }
        Tool::RebisModules { .. } => {
            // The catalogue in full: it is what the mind will import FROM, so
            // the reader should be able to see the names it was offered.
            println!("  {}", ash("the modules it was offered:"));
            for l in step.observation.lines() {
                println!("    {}", dim(ASH(), l));
            }
        }
        Tool::Timer { note, .. } => {
            println!("  {}", ash(&format!("waiting for: {note}")));
            println!("    {}", dim(ASH(), step.observation.trim()));
        }
        Tool::Finish { message } => {
            println!("  {}", ash(&format!("declared done: {message}")));
        }
    }
    kaos::fold::close();
}

/// Collapse a (possibly multi-line) string to a single truncated line, marking line
/// breaks with ⏎ so a compressed diff still reads.
fn one_line(s: &str, n: usize) -> String {
    let marked = s.replace('\n', " \u{21b5} ");
    let collapsed = marked.split_whitespace().collect::<Vec<_>>().join(" ");
    trunc_line(&collapsed, n)
}

/// Split a bash observation ("exit N\n<output>") into (exit line, last output line).
fn bash_result(obs: &str) -> (String, String) {
    let lines: Vec<&str> = obs.lines().collect();
    let exit = lines.first().copied().unwrap_or("").to_string();
    let tail = lines
        .iter()
        .skip(1)
        .rev()
        .find(|l| !l.trim().is_empty())
        .copied()
        .unwrap_or("")
        .to_string();
    (exit, tail)
}

fn trunc_line(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n).collect::<String>() + "…"
    }
}

/// /forge — the Conclave doing REAL agentic work, gated by REAL tests.
/// Creates a broken demo project, convenes k adepts (each edits an isolated copy),
/// runs the project's tests as the Ma'at gate, and ships the consensus VERIFIED fix.
/// Usage: forge [offline|ollama[:model]|claude] [k]
fn forge_cmd(arg: &str) {
    let mut parts = arg.split_whitespace();
    let backend = parts.next().unwrap_or("offline");
    let k: usize = parts.next().and_then(|s| s.parse().ok()).unwrap_or(3);

    // Build the arena in a temp dir.
    let dir = std::env::temp_dir().join(format!("kaos-forge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (foi, verify) = match agent::write_demo_arena(&dir) {
        Ok(x) => x,
        Err(e) => {
            println!("{}", fg(RED(), &format!("could not raise the arena: {e}")));
            return;
        }
    };
    let foi_refs: Vec<&str> = foi.iter().map(|s| s.as_str()).collect();
    let before = std::fs::read_to_string(dir.join("sol.py")).unwrap_or_default();

    println!();
    println!(
        "  {}  {}",
        bold(GREEN(), "FORGE"),
        dim(
            ASH(),
            "the Conclave mends real files; the tests weigh the heart"
        )
    );
    println!(
        "  {} {}",
        ash("arena"),
        dim(ASH(), &dir.display().to_string())
    );
    println!("  {} {}", ash("wound"), bone("add(a,b) is broken"));
    println!(
        "  {} {}",
        ash("feather"),
        dim(
            ASH(),
            "the tests must pass \u{2014} nothing unweighed ships"
        )
    );
    println!("  {} {}", ash("before"), fg(GREEN(), before.trim()));
    println!("{}", rule(64));

    // Convene the adepts.
    let names = [
        "Frater Stokastikos",
        "Soror Bellona",
        "Frater Hermeticus",
        "Soror Genetrix",
        "Frater Tenebrae",
    ];
    let agents: Vec<Box<dyn AdeptAgent>> = match backend {
        "offline" | "sim" => {
            // Deterministic, no model: every adept proposes the known fix.
            (0..k)
                .map(|i| {
                    Box::new(ScriptedAgent {
                        name: names[i % names.len()].to_string(),
                        patch: agent::demo_fix_patch(),
                    }) as Box<dyn AdeptAgent>
                })
                .collect()
        }
        b => {
            let mb = if let Some(model) = b.strip_prefix("ollama:") {
                ModelBackend::Ollama {
                    model: model.to_string(),
                    timeout_s: 60,
                }
            } else if b == "ollama" {
                ModelBackend::Ollama {
                    model: "qwen2.5:3b".to_string(),
                    timeout_s: 60,
                }
            } else if b == "claude" || b.starts_with("claude:") {
                ModelBackend::Claude {
                    model: b.strip_prefix("claude:").map(str::to_string),
                }
            } else {
                println!(
                    "{}",
                    ash("backend: offline | ollama[:model] | claude[:model]")
                );
                return;
            };
            println!(
                "  {}",
                dim(ASH(), &format!("summoning {k} adepts through {b}\u{2026}"))
            );
            (0..k)
                .map(|i| {
                    Box::new(ModelAgent {
                        name: names[i % names.len()].to_string(),
                        backend: mb.clone(),
                        edit_path: "sol.py".to_string(),
                    }) as Box<dyn AdeptAgent>
                })
                .collect()
        }
    };

    let mut rng = Rng::new(seed_from_clock());
    let verdict = match agent::solve(&dir, "fix add(a,b)", &foi_refs, &verify, &agents, &mut rng) {
        Ok(v) => v,
        Err(e) => {
            println!("{}", fg(RED(), &format!("the Work falters \u{2014} {e}")));
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
    };

    // Each adept's verdict at the scales.
    for a in &verdict.attempts {
        let mark = if a.passed {
            bold(GREEN(), "weighed true \u{2713}")
        } else {
            fg(RED(), "false \u{2717}")
        };
        println!(
            "  {:<20} {}  {}",
            bold(GREEN(), &a.adept),
            mark,
            dim(ASH(), &a.note)
        );
    }
    println!("{}", rule(64));

    if verdict.shipped {
        let after = std::fs::read_to_string(dir.join("sol.py")).unwrap_or_default();
        println!(
            "  {}  {} {}",
            bold(CALM(), "\u{25cf} SHIPPED"),
            dim(
                ASH(),
                &format!("{}/{} weighed true", verdict.passed, verdict.k)
            ),
            ash("\u{2014} the consensus fix"),
        );
        println!("  {} {}", ash("after"), bone(after.trim()));
        // The scales, once more, on what shipped.
        let final_ok = std::process::Command::new("sh")
            .arg("-c")
            .arg(&verify)
            .current_dir(&dir)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        println!(
            "  {} {}",
            ash("feather:"),
            if final_ok {
                bold(GREEN(), "true")
            } else {
                fg(RED(), "false")
            }
        );
    } else {
        println!(
            "  {}  {}",
            fg(RED(), "\u{25cf} nothing ships"),
            ash(&format!(
                "0/{} weighed true \u{2014} the gate holds",
                verdict.k
            )),
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// /models — every mind Kaos can summon, grouped by where it was found, with
/// the exact `/model` token for each and the current binding marked.
///
/// The list is the shared model catalogue (`kaos_agent::catalogue`), fetched
/// live from each provider and cached on disk, so this shows exactly what the
/// windows' pickers offer: reachable providers first, prices and windows beside
/// the hosted models, and an honest note where a provider has no key or did not
/// answer. `/models openrouter` keeps the full router listing.
fn models_cmd(session: &Session, arg: &str) {
    use kaos_agent::catalogue::Source;

    let bound = session.model.canonical();
    let mark = |c: &str| {
        if c == bound {
            bold(GREEN(), "\u{25cf} ")
        } else {
            "  ".to_string()
        }
    };
    if matches!(arg.trim().to_lowercase().as_str(), "openrouter" | "router") {
        return openrouter_catalog(&mark);
    }

    // The catalogue refreshes itself in the background; here the person is
    // waiting, so ask it what it knows now and, if that is stale, fetch once.
    let mut catalogue = kaos_agent::catalogue::snapshot();
    if catalogue.error.is_some() || catalogue.fetched_at.is_none() {
        catalogue = kaos_agent::catalogue::refresh();
        kaos_agent::catalogue::install(catalogue.clone());
    }

    println!();
    println!(
        "  {}",
        bold(
            GREEN(),
            "THE MINDS \u{2014} every model the Pact can summon"
        )
    );
    let when = match catalogue.fetched_at {
        Some(_) => match catalogue.age() {
            Some(age) if age.as_secs() >= 3600 => {
                format!("catalogue read {}h ago", age.as_secs() / 3600)
            }
            _ => "catalogue read just now".to_string(),
        },
        None => "built-in catalogue (no provider answered)".to_string(),
    };
    println!(
        "  {}",
        dim(
            ASH(),
            &format!(
                "bound now: {}   \u{b7}   {when}   \u{b7}   bind any line with /model <token>",
                session.model.label()
            )
        )
    );
    println!("{}", rule(64));

    // Group in the catalogue's own order. Roles and `sim` need no provider; the
    // rest are shown under their source with the price and window each reports.
    let mut current: Option<Source> = None;
    for selector in &catalogue.selectors {
        if current != Some(selector.source) {
            if current.is_some() {
                println!();
            }
            current = Some(selector.source);
            let heading = match selector.source {
                Source::Role => "roles \u{2014} name a kind of mind, not a model".to_string(),
                Source::Simulated => "offline \u{2014} the equation decides, no model".to_string(),
                other => other.label().to_string(),
            };
            println!("  {}", ash(&heading));
        }
        let mut detail = Vec::new();
        if !selector.context_label().is_empty() {
            detail.push(selector.context_label());
        }
        if !selector.price_label().is_empty() {
            detail.push(selector.price_label());
        }
        if matches!(selector.source, Source::Role | Source::Simulated) {
            detail.push(match selector.selector.split(':').nth(1) {
                Some(role) => format!("resolves through KAOS_CHAOS_{}", role.to_uppercase()),
                None => "the default offline mind".to_string(),
            });
        }
        if !selector.available {
            detail.push("needs a key".to_string());
        }
        println!(
            "  {}{}  {}",
            mark(&selector.selector),
            bold(GREEN(), &format!("{:<52}", selector.selector)),
            dim(ASH(), &detail.join(" \u{b7} "))
        );
    }

    println!();
    println!("{}", rule(64));
    // What was NOT found, and why, so a missing family has a reason rather
    // than looking like the selector forgot it.
    for status in &catalogue.sources {
        let Some(note) = &status.note else {
            continue;
        };
        println!(
            "  {} {}",
            dim(ASH(), &format!("{:<16}", status.source.label())),
            dim(ASH(), note)
        );
    }
    if let Some(error) = &catalogue.error {
        println!("  {}", fg(GREEN(), &format!("\u{25cf} {error}")));
    }
    println!(
        "  {}",
        dim(
            ASH(),
            "  the catalogue refreshes every window; /model <prefix> completes it"
        )
    );
}

/// /models openrouter — the full live catalog from openrouter.ai, with context
/// window and prompt price, each line a bindable /model token.
#[cfg(feature = "api")]
fn openrouter_catalog(mark: &dyn Fn(&str) -> String) {
    println!();
    println!(
        "  {}",
        bold(
            GREEN(),
            "THE ROUTER \u{2014} every mind behind openrouter.ai"
        )
    );
    print!("  {}", dim(ASH(), "consulting the catalog\u{2026}"));
    io::stdout().flush().ok();
    let models = match kaos::provider::openrouter_models(std::time::Duration::from_secs(15)) {
        Ok(m) => m,
        Err(e) => {
            println!(
                "\r  {}",
                fg(
                    GREEN(),
                    &format!("\u{25cf} the catalog would not open: {e}")
                )
            );
            return;
        }
    };
    println!(
        "\r  {}",
        dim(
            ASH(),
            &format!(
                "{} models \u{2014} bind any with /model openrouter:<id>          ",
                models.len()
            )
        ),
    );
    println!("{}", rule(64));
    for m in &models {
        let ctx = if m.context > 0 {
            format!("{}k", m.context / 1000)
        } else {
            "?".to_string()
        };
        let price = match m.prompt_per_m {
            Some(0.0) => "free".to_string(),
            Some(p) => format!("${p:.2}/M"),
            None => "\u{2014}".to_string(),
        };
        let tok = format!("openrouter:{}", m.id);
        println!(
            "  {}{}  {}",
            mark(&tok),
            dim(ASH(), &format!("{:<52}", m.id)),
            dim(ASH(), &format!("{ctx:>6}  {price:>9}"))
        );
    }
    println!("{}", rule(64));
}

#[cfg(not(feature = "api"))]
fn openrouter_catalog(_mark: &dyn Fn(&str) -> String) {
    println!(
        "  {}",
        ash("built without the `api` feature \u{2014} the router is out of reach.")
    );
}

/// /model — bind the mind the rites summon. `/model` alone reveals the current
/// binding, the reachable providers, and local ollama models. Set with a provider
/// name (with optional model) or a bare model tag:
///   sim · claude[:sonnet|opus|haiku|fable] · openai[:model] · anthropic[:model] · ollama[:model] · gpt-4o …
///
/// The names on the right of a prompt count against `kaos models`, which reads
/// the live catalogue; `/model <prefix>` completes from it.
fn model_cmd(session: &mut Session, arg: &str) {
    let arg = arg.trim();
    if arg.is_empty() {
        println!(
            "  {} {}",
            ash("bound"),
            bold(GREEN(), &session.model.label())
        );
        // Which HTTP providers hold a key.
        let mut ready = Vec::new();
        if std::env::var("ANTHROPIC_API_KEY").is_ok() {
            ready.push("anthropic");
        }
        if std::env::var("OPENAI_API_KEY").is_ok() {
            ready.push("openai");
        }
        if std::env::var("OPENROUTER_API_KEY").is_ok() {
            ready.push("openrouter");
        }
        println!("  {} {}", ash("keyed"), dim(ASH(), &ready.join("  ")));
        if let Ok(models) = kaos::provider::refresh_ollama_models() {
            if !models.is_empty() {
                println!("  {} {}", ash("local"), dim(ASH(), &models.join("  ")));
            }
        }
        println!(
            "  {}",
            dim(
                ASH(),
                "bind: /model claude[:sonnet|opus|haiku|fable] | openai[:model] | anthropic[:model] | openrouter[:vendor/model] | ollama:model | sim \u{2014} /models lists the live catalogue"
            )
        );
        return;
    }
    // A provider + optional model given as two words ("openai gpt-4o") folds into
    // the colon form parse understands.
    let spec = Spec::parse(&arg.replacen(' ', ":", 1));
    let warn = spec.readiness().err();
    let canonical = spec.canonical();
    session.model = spec;
    println!(
        "  {} {}",
        ash("bound"),
        bold(GREEN(), &session.model.label())
    );
    // The fullscreen app handles `/model` locally; this path covers the classic
    // prompt and `kaos model …`. Tests must never rewrite the developer's config.
    if cfg!(not(test)) {
        match kaos::config::set_value("KAOS_MODEL", &canonical) {
            Ok(path) => println!(
                "  {} {}",
                ash("remembered"),
                dim(ASH(), &path.display().to_string())
            ),
            Err(error) => println!("  {} {}", fg(RED(), "✴ could not remember"), ash(&error)),
        }
    }
    if let Some(w) = warn {
        println!(
            "  {} {}",
            fg(GREEN(), "\u{25cf} but"),
            ash(&format!(
                "{w} \u{2014} the mind will not answer until it is set"
            ))
        );
    }
}

/// `/think` toggles the persistent reasoning default in the line REPL. The
/// fullscreen terminal and visual editor use the same setting, so a change
/// made here is visible to their child processes too.
fn think_cmd(arg: &str) {
    let current = kaos::config::think();
    let Some(level) = kaos::think::Think::from_command(arg, current) else {
        println!("  {}", ash(kaos::think::Think::USAGE));
        return;
    };
    std::env::set_var("KAOS_THINK", level.label());
    let persistence = if cfg!(not(test)) {
        kaos::config::set_value("KAOS_THINK", level.label()).map(|_| ())
    } else {
        Ok(())
    };
    match persistence {
        Ok(()) => println!("  {}", ash(&level.notice())),
        Err(error) => println!(
            "  {}",
            ash(&format!(
                "thinking set to {} for this session, but could not save it: {error}",
                level.label()
            ))
        ),
    }
}

/// /banish — laughter scatters the work. The Pact reconvenes from nothing.
fn banish_session(session: &mut Session) {
    session.pact = Pact::convene();
    println!("  {}", bold(GREEN(), "HA HA HA \u{2014} banished."));
    println!(
        "  {}",
        dim(
            ASH(),
            "grades, egregore, context \u{2014} scattered to the floor."
        )
    );
}

// ──────────────────────────── rendering ────────────────────────────

fn render_rite(rite: &Rite) {
    println!();
    println!("{}", rule(62));
    println!("  {} {}", bold(GREEN(), "RITE"), bone(&rite.task));
    render_sigil_block(&rite.sigil, rite.ray);
    println!(
        "  {}",
        dim(ASH(), &format!("statement of intent: {}", rite.statement))
    );
    println!("{}", dim(OXBLOOD(), &"\u{2508}".repeat(62)));

    for (n, att) in rite.attempts.iter().enumerate() {
        let verb = if att.charge.fired {
            bold(GREEN(), "CHARGED TRUE")
        } else {
            fg(GREEN(), "fizzled")
        };
        println!(
            "  {} {} {} {}",
            dim(ASH(), &format!("life {}", n + 1)),
            bold(rite.ray.rgb(), &format!("{:<18}", att.adept_name)),
            dim(ASH(), &format!("[{}]", att.charge.current.name())),
            verb,
        );
        render_equation(&att.charge.eq, att.charge.current);
        println!(
            "      {} {}",
            ash("M ="),
            bold(GREEN(), &format!("{:.1}%", att.charge.magic_factor * 100.0)),
        );
        if !att.charge.fired && n + 1 < rite.attempts.len() {
            println!(
                "      {}",
                dim(
                    ASH(),
                    "banish \u{2192} laughter \u{2192} R reset, paradigm shift to the next adept"
                ),
            );
        }
    }

    println!("{}", dim(OXBLOOD(), &"\u{2508}".repeat(62)));
    if let (true, Some(last)) = (rite.succeeded, rite.final_attempt()) {
        println!(
            "  {}  {} {} {}",
            bold(GREEN(), "\u{25cf} WEIGHED TRUE \u{2014} shipped"),
            ash("by"),
            bold(rite.ray.rgb(), &last.adept_name),
            dim(ASH(), &format!("on life {}", rite.attempts.len())),
        );
    } else {
        println!(
            "  {}  {}",
            fg(GREEN(), "\u{25cf} the heart was not weighed true"),
            ash("\u{2014} the work was not shipped (no false positives pass the gate)"),
        );
    }
    println!("{}", rule(62));
}

/// The sigil block: glyph, residue, compression, and the awareness it buys.
fn render_sigil_block(sigil: &Sigil, ray: Ray) {
    println!(
        "  {} {}   {} {}",
        ash("ray"),
        bold(
            ray.rgb(),
            &format!("{} \u{2014} {}", ray.name(), ray.sphere())
        ),
        ash("sigil"),
        bold(GREEN(), &sigil.glyph()),
    );
    println!(
        "  {} {}   {} {}   {} {}",
        ash("residue"),
        bone(&sigil.residue.iter().collect::<String>()),
        ash("compressed"),
        bone(&format!("{:.0}%", sigil.compression() * 100.0)),
        ash("\u{2192} A ="),
        bold(GREEN(), &format!("{:.2}", sigil.awareness())),
    );
}

/// The four factors of Carroll's equation, in one restrained structural line.
fn render_equation(eq: &kaos::equation::Equation, current: Current) {
    let cur = match current {
        Current::Inhibitory => "still",
        Current::Excitatory => "ecstatic",
    };
    println!(
        "      {} {}={} {}={} {}={} {}={}  {}",
        dim(ASH(), "M = G\u{b7}L\u{b7}(1-A)\u{b7}(1-R)"),
        ash("G"),
        bone(&format!("{:.2}", eq.gnosis)),
        ash("L"),
        bone(&format!("{:.2}", eq.link)),
        ash("A"),
        bone(&format!("{:.2}", eq.awareness)),
        ash("R"),
        bone(&format!("{:.2}", eq.resistance)),
        dim(ASH(), &format!("({cur})")),
    );
}

// ──────────────────────────── chrome ───────────────────────────────

fn banner(session: &Session) {
    println!();
    println!(
        "  {}  {}",
        bold(GREEN(), "\u{25cf} kaos"),
        dim(ASH(), "\u{2014} the Pact convenes."),
    );
    println!(
        "  {}",
        ash("sigil lowers A \u{b7} routing raises G \u{b7} banishing lowers R \u{b7} egregore raises L"),
    );
    println!(
        "  {}  {}",
        dim(ASH(), &format!("mind: {}", session.model.label())),
        dim(
            ASH(),
            "speak an intent \u{2014} the adept works these files \u{b7} /help"
        ),
    );
    println!();
}

/// `kaos --version`: the version, and what this particular binary can do.
///
/// The feature list is not decoration. Half the surfaces in this program sit
/// behind one — `kaos web` needs `browser`, `kaos visual` needs `visual` — and
/// a binary built without one says so only at the moment somebody reaches for
/// the thing it gates. Two installs of the same version can therefore disagree
/// about what Kaos even is, and this is the one place that difference is
/// legible BEFORE you walk into it.
///
/// Plain text, no palette: this is the line that gets piped into something
/// else, and a version wearing escape codes is a version nothing can read.
fn print_version() {
    let built = rebuild_cmd::features();
    println!("kaos {}", env!("CARGO_PKG_VERSION"));
    println!(
        "features: {}",
        if built.is_empty() {
            "none".to_string()
        } else {
            built.join(" ")
        }
    );
}

fn print_help() {
    println!();
    println!("  {}", bold(GREEN(), "GRIMOIRE \u{2014} commands"));
    let cmds: &[(&str, &str)] = &[
        ("kaos telegram", "configure and run the Telegram bot in its terminal UI (feature telegram)"),
        ("kaos telegram visual", "open the Telegram configuration window (feature telegram)"),
        ("kaos telegram run", "run the configured Telegram bot (Abraxas) without a UI"),
        ("kaos telegram send TEXT", "message the approved Telegram users now; --chart/--photo/--file/--viz"),
        ("kaos plane [open|run ID -- …|dissolve ID]", "imaginary planes: fork the Pleroma, work in it for real, keep nothing"),
        ("kaos rebuild", "build Kaos from its source and install it; hosts, bot and Abraxas move to it"),
        ("/cast <intent>", "cast the Work (or just speak it)"),
        (
            "/scry <intent>",
            "read the ray, sigil, and equation — no charge",
        ),
        (
            "/conclave <intent>",
            "run the default myth — a voted best-of-k — on the bound mind",
        ),
        (
            "/rebis [file]",
            "open the Rebis model-interface editor and live graph",
        ),
        (
            "/visual",
            "draw the Rebis mandala on a canvas; it writes the Rebis",
        ),
        (
            "/attach <file>",
            "add a file's contents as context (or drag-and-drop paths)",
        ),
        ("/roster", "the Pact, by grade"),
        ("/egregore", "the shared mind — its potency and lessons"),
        ("/rays", "the eight magics and their spheres"),
        (
            "/code [dir] <intent>",
            "the adept works; the gate is DIVINED and the quorum sizes itself",
        ),
        (
            "/code [dir] xK <intent> -- <test>",
            "manual override: fixed conclave of K, only the gated fix ships",
        ),
        (
            "/forge [sim|ollama|claude] [k]",
            "the Conclave mends code, weighed by the tests",
        ),
        (
            "/auth [provider [key]]",
            "store a provider API key (0600); no args shows status",
        ),
        (
            "/model [provider[:model]]",
            "bind the mind — the live catalogue: anthropic[:sonnet|opus|haiku|fable] · openai · openrouter · ollama · sim",
        ),
        (
            "/think [on|off]",
            "toggle reasoning for compatible models; omit the argument to toggle",
        ),
        (
            "/models",
            "every mind the Pact can summon, and how to bind each",
        ),
        (
            "/config [list|path|get|set|restore]",
            "inspect or change every persistent Visual/TUI setting from Bash",
        ),
        ("/theme [dark|light]", "set the shared Visual/TUI theme"),
        (
            "/sessions [list|show|delete]",
            "inspect and manage saved chat history",
        ),
        (
            "/sigils [list|search|show|save|delete]",
            "manage the shared Rebis sigil library",
        ),
        (
            "/collection [status|update|path]",
            "the fetched Rebis module collection, and which copy is in force",
        ),
        ("/chaos [on|off|status]", "set the shared chaos stance"),
        (
            "/processes [list|log|pause|resume|stop|run]",
            "manage background runs; pause/resume/stop accept `all`",
        ),
        (
            "kaos plugin [--global] [list|new|check|install|run|pipe|emit]",
            "manage Scheme plugins and run local automations from the shell",
        ),
        #[cfg(feature = "browser")]
        (
            "/browser [install|uninstall|status|watch|headless]",
            "manage Kaos's own Chromium (shell: kaos browser ...)",
        ),
        ("/banish", "laughter — scatter grades, egregore, context"),
        ("/help", "this grimoire"),
        ("/quit", "close the temple"),
    ];
    for (c, d) in cmds {
        println!("    {}  {}", bold(GREEN(), &format!("{c:<32}")), ash(d));
    }
    println!();
    println!(
        "  {}",
        dim(
            ASH(),
            "M = G\u{b7}L\u{b7}(1-A)\u{b7}(1-R) \u{2014} Carroll, Liber Kaos"
        ),
    );
}

fn print_rays() {
    println!();
    println!(
        "  {}",
        bold(GREEN(), "THE EIGHT MAGICS \u{2014} Liber Kaos")
    );
    for ray in Ray::all() {
        println!(
            "    {} {}",
            bold(ray.rgb(), &format!("{:<9}", ray.name())),
            ash(ray.sphere()),
        );
    }
}

// ──────────────────────────── helpers ──────────────────────────────

fn seed_from_clock() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(2026)
}

#[cfg(test)]
mod timeout_tests {
    use super::{chat_timeout_for, max_steps_for, rebis_timeout_for};

    /// The turn budget follows the prompt, and an explicit setting still wins.
    ///
    /// A fixed ten minutes killed rebis-money — a program that hands the model
    /// a repository, a backtest and its own source — while being far more than
    /// a one-line node ever needs. With `stream: false` a timeout loses the
    /// whole generation, so being early costs every token already spent.
    #[test]
    fn a_rebis_turn_is_given_time_in_proportion_to_its_prompt() {
        use kaos::think::Think::{Off as OFF, On as ON};
        std::env::remove_var("KAOS_REBIS_TIMEOUT_S");
        // The scaling only shows when nothing is pinned. A developer with the
        // key set in their own config would otherwise fail this test for
        // exercising the feature it guards.
        if kaos_core::config::value("KAOS_REBIS_TIMEOUT_S").is_none() {
            let floor = rebis_timeout_for(0, OFF, false);
            assert_eq!(floor, 180, "a tiny prompt still gets the floor");

            let big = rebis_timeout_for(400_000, OFF, false);
            assert!(big > floor, "a large prompt buys more time: {big}");
            assert!(
                rebis_timeout_for(800_000, OFF, false) > big,
                "larger work continues up the allowance ladder"
            );

            // Monotonic — more context never means less time.
            assert!(
                rebis_timeout_for(200_000, OFF, false) >= rebis_timeout_for(50_000, OFF, false)
            );

            // The stance changes the work, so it changes the budget. Each of
            // these is more tokens before the turn ends, not merely a longer
            // prompt — which is why prompt size alone was not enough.
            let plain = rebis_timeout_for(60_000, OFF, false);
            assert!(
                rebis_timeout_for(60_000, ON, false) > plain,
                "a thinking model deliberates before it writes"
            );
            assert!(
                rebis_timeout_for(60_000, OFF, true) > plain,
                "an authorised turn is several turns wearing one timeout"
            );
            assert!(
                rebis_timeout_for(60_000, ON, true) >= rebis_timeout_for(60_000, ON, false),
                "and they compound rather than replacing each other"
            );

            // The LEVEL scales the budget, which is what a boolean could not
            // say. `max` on a slow local model is not `low`, and the whole
            // point of naming a level is that the two cost different amounts of
            // wall clock.
            use kaos::think::Think;
            assert!(
                rebis_timeout_for(60_000, Think::Max, false)
                    > rebis_timeout_for(60_000, Think::Low, false),
                "asking for maximum deliberation buys more time than low"
            );
            // And no enabled level is ever budgeted more tightly than the plain
            // `think: true` it replaced: a change that TIGHTENED a budget would
            // time out turns that currently finish.
            for level in Think::ALL.iter().filter(|level| level.enabled()) {
                assert!(
                    rebis_timeout_for(60_000, *level, false)
                        >= rebis_timeout_for(60_000, ON, false),
                    "{level:?} was budgeted tighter than plain thinking"
                );
            }

            // The stance has to reach a SHORT prompt too. An agentic turn's
            // work is in its loop, not its opening question — multiplying only
            // the estimate left `0 * 3 * 2` at zero, so the floor decided
            // every one of them and a tools+thinking turn got the same ten
            // minutes as a bare lookup.
            let bare = rebis_timeout_for(200, OFF, false);
            assert_eq!(bare, 180, "a small plain turn sits on the floor");
            assert!(
                rebis_timeout_for(200, ON, true) > bare,
                "a small turn with tools and thinking must not: {}",
                rebis_timeout_for(200, ON, true)
            );
        }

        // The fixed setting remains available and authoritative: a number
        // someone chose is a decision, not a default to be second-guessed.
        std::env::set_var("KAOS_REBIS_TIMEOUT_S", "120");
        assert_eq!(
            rebis_timeout_for(400_000, ON, true),
            120,
            "explicit wins outright"
        );
        std::env::remove_var("KAOS_REBIS_TIMEOUT_S");

        // Chat is the same work by another name and gets the same treatment,
        // under its own key: a flat number gave "hello" and a research turn
        // identical time.
        std::env::remove_var("KAOS_CHAT_TIMEOUT_S");
        if kaos_core::config::value("KAOS_CHAT_TIMEOUT_S").is_none() {
            assert!(
                chat_timeout_for(400_000, OFF, true) > chat_timeout_for(0, OFF, false),
                "a chat turn carrying a fetched page earns more time"
            );
        }
        std::env::set_var("KAOS_CHAT_TIMEOUT_S", "90");
        assert_eq!(
            chat_timeout_for(400_000, ON, true),
            90,
            "its own key pins it"
        );
        std::env::remove_var("KAOS_CHAT_TIMEOUT_S");
    }

    /// A step budget follows the instruction, and an explicit one still wins.
    ///
    /// 14 was set when a step meant one edit in a file you were already
    /// looking at. A repair pass over a repository spends a dozen reads before
    /// it changes anything, and stopped mid-survey reporting "step limit
    /// reached without a failure" — a stop, not a result.
    #[test]
    fn an_agent_gets_steps_in_proportion_to_its_instruction() {
        std::env::remove_var("KAOS_MAX_STEPS");
        if kaos_core::config::value("KAOS_MAX_STEPS").is_none() {
            let floor = max_steps_for(0);
            assert_eq!(floor, 30, "a short instruction keeps the survey floor");
            let survey = max_steps_for(24_000);
            assert!(
                survey > floor,
                "a repository-scale instruction earns more: {survey}"
            );
            assert!(max_steps_for(400_000) > survey, "larger work keeps scaling");
            assert!(max_steps_for(40_000) >= max_steps_for(8_000), "monotonic");
            assert_eq!(
                max_steps_for(400_000),
                max_steps_for(4_000_000),
                "the ladder stops climbing: a ceiling, not just a floor"
            );
        }
        std::env::set_var("KAOS_MAX_STEPS", "3");
        assert_eq!(max_steps_for(40_000), 3, "explicit wins outright");
        std::env::remove_var("KAOS_MAX_STEPS");
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::{recovery_delay, recovery_exhausted, RESTART_MAX_CRASHES};

    /// The extracted ladder must be the one the supervisor always walked.
    ///
    /// Fibonacci rungs of ten seconds, clamped at two minutes so a long outage
    /// still polls.
    #[test]
    fn the_recovery_ladder_is_unchanged() {
        let seconds: Vec<u64> = (1..=8).map(recovery_delay).collect();
        assert_eq!(seconds, vec![10, 10, 20, 30, 50, 80, 120, 120]);
        assert_eq!(recovery_delay(47), 120);
        assert_eq!(recovery_delay(10_000), 120, "the clamp never lifts");
    }

    /// The supervisor must stop, which is what its own doc has always claimed
    /// and what the code never did. An unbounded ladder is how an abandoned run
    /// re-sent a turn at a shared model every fifteen minutes for twelve hours.
    #[test]
    fn recovery_gives_up_after_enough_fruitless_attempts() {
        assert!(
            !recovery_exhausted(1),
            "a first failure is ordinary and must be retried"
        );
        assert!(
            !recovery_exhausted(RESTART_MAX_CRASHES),
            "the last allowed rung still runs"
        );
        assert!(
            recovery_exhausted(RESTART_MAX_CRASHES + 1),
            "one past the limit stops"
        );
        assert!(
            recovery_exhausted(47),
            "the observed run would have stopped"
        );
    }
}
