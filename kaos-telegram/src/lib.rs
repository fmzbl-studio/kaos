// SPDX-License-Identifier: AGPL-3.0-only
//! Optional Telegram adapter. The host executable supplies the full Kaos CLI;
//! both configuration screens use the same settings and runtime supervisor.
mod abraxas;
mod api;
mod bot;
mod command;
pub mod config;
pub mod draw;
mod markup;
mod runtime;
mod service;
mod ui;
pub mod viz;
mod window;

pub const HELP: &str =
    "kaos telegram                 open the terminal screen (attaches to a running bot)
kaos telegram visual          open the native window (attaches to a running bot)
kaos telegram start           run the saved bot in the background; it keeps
                              running after the terminal or window closes, and
                              moves to a rebuilt binary on its own when idle
kaos telegram stop            stop the background bot (its turn and jobs end)
kaos telegram restart         stop and start it again, to apply saved settings
kaos telegram autostart on|off
                              start the bot in the background at login
kaos telegram run             run the saved bot in this terminal until Ctrl-C
kaos telegram check           check the bot token and discover pending user IDs
kaos telegram path            print the private configuration path
kaos telegram status          whether it runs, and saved settings (token masked)
kaos telegram reset-webhook   switch this bot from webhooks to polling
kaos telegram send [OPTIONS] TEXT
                              message the approved users now, as Abraxas: TEXT is
                              Markdown (fenced ```chart/progress/tree/flow/viz
                              blocks are drawn); --photo FILE, --file FILE,
                              --viz FILE|JSON for a figure, or a picture inline
                              with --chart|--line|--pie|--progress|--flow
                              \"title: T, a: 1, b: 2\"; --to USER_ID for one person.
                              TEXT `-` reads stdin.
kaos telegram viz             print the ```viz figure grammar
kaos telegram viz FILE|- [-o OUT.png]
                              draw a figure locally (default OUT: FILE.png)

The bot is Abraxas: plain messages are Abraxas turns in the same conversation
as Home and `kaos abraxas`, its pictures arrive as images, its rites wait behind
Apply, and the inbox alerts you. /help in Telegram lists every command.

Create a bot with @BotFather /newbot. Enter its token in either screen and save.
With no approved users, saving starts ID discovery: send /start or /id to the
bot and it replies with your numeric Telegram user ID. Add that ID to Approved
user IDs, save, then stop and start the bot. Only approved users in private chats
can execute commands. Start from either screen runs the bot in the background:
close the screen and it keeps answering; open it again and it shows the running
bot. /run starts detached Kaos runs that remain available through /processes.

Optional environment overrides: KAOS_TELEGRAM_BOT_TOKEN and
KAOS_TELEGRAM_ALLOWED_USERS (comma-separated user IDs).";

pub fn run(args: &[String]) -> Result<(), String> {
    if args.first().is_some_and(|a| a == "send") {
        return send(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "viz") {
        return viz(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "autostart") && args.len() == 2 {
        let on = match args[1].as_str() {
            "on" => true,
            "off" => false,
            _ => return Err("Usage: kaos telegram autostart on|off".into()),
        };
        println!("{}", service::set_autostart(on)?);
        return Ok(());
    }
    if args.len() > 1 {
        return Err(HELP.into());
    }
    match args.first().map(String::as_str) {
        None | Some("config" | "setup" | "tui") => ui::terminal(),
        Some("visual") => window::visual(),
        Some("help" | "-h" | "--help") => {
            println!("{HELP}");
            Ok(())
        }
        Some("path") => {
            println!("{}", config::path()?.display());
            Ok(())
        }
        Some("start") => {
            let c = config::Config::load()?;
            c.effective()?;
            let state = service::start(&c.workspace)?;
            println!("Abraxas on Telegram runs in the background (process {}). `kaos telegram` shows it; `kaos telegram stop` stops it.", state.pid);
            Ok(())
        }
        Some("stop") => {
            if !service::stop()? {
                println!("The bot is not running in the background.");
                return Ok(());
            }
            if service::wait_stopped(std::time::Duration::from_secs(30)) {
                println!("Stopped.");
                Ok(())
            } else {
                Err("Asked the bot to stop; it is still finishing its turn or jobs. `kaos processes` can stop it outright.".into())
            }
        }
        Some("restart") => {
            let c = config::Config::load()?;
            c.effective()?;
            let Some(name) = service::restart()? else {
                let state = service::start(&c.workspace)?;
                println!("Started in the background (process {}).", state.pid);
                return Ok(());
            };
            // The bot restarts itself; this only waits to say so. Stopped by
            // the turn it ends (asked from Abraxas's shell), it still happens.
            if service::wait_restarted(&name, std::time::Duration::from_secs(60)) {
                println!(
                    "Restarted in the background (process {}).",
                    service::read().map_or(0, |s| s.pid)
                );
                Ok(())
            } else {
                Err("Asked the bot to restart; it has not come back within 60s. `kaos telegram status` shows it.".into())
            }
        }
        Some("autostart") => Err("Usage: kaos telegram autostart on|off".into()),
        Some("status") => {
            match service::running() {
                Some(state) => println!(
                    "Running in the background · process {} · {}",
                    state.pid, state.status
                ),
                None => println!(
                    "Not running{}",
                    match service::read() {
                        Some(state) if !state.status.is_empty() =>
                            format!(" · last: {}", state.status),
                        _ => String::new(),
                    }
                ),
            }
            println!(
                "Start at login: {}",
                if service::autostart() { "on" } else { "off" }
            );
            let c = config::Config::load()?;
            println!("Config: {}\nToken: {}\nApproved users: {:?}\nWorkspace: {}\nModel: {}\nConcurrent jobs: {}\nTimeout: {}s",
                config::path()?.display(), if c.token.is_empty() { "not saved (may be set in environment)" } else { "saved (masked)" },
                c.allowed_users, c.workspace.display(), if c.model.is_empty() { "Kaos default" } else { &c.model }, c.max_jobs, c.timeout_secs);
            Ok(())
        }
        Some("check") => {
            println!("{}", inspect(&config::Config::load()?)?);
            Ok(())
        }
        Some("reset-webhook") => {
            let c = config::Config::load()?;
            let token = token(&c);
            api::Api::new(&token)
                .call(
                    "deleteWebhook",
                    serde_json::json!({"drop_pending_updates":false}),
                )
                .map_err(|e| e.to_string())?;
            println!("Webhook removed; pending updates retained. Start with kaos telegram run.");
            Ok(())
        }
        Some("run") => {
            if let Some(other) = service::running().filter(|s| s.pid != std::process::id()) {
                return Err(format!("The bot already runs in the background (process {}). `kaos telegram stop` first.", other.pid));
            }
            let mut controller = runtime::Controller::default();
            let interrupt =
                signal_hook::flag::register(signal_hook::consts::SIGINT, controller.stop.clone())
                    .map_err(|e| e.to_string())?;
            let terminate =
                signal_hook::flag::register(signal_hook::consts::SIGTERM, controller.stop.clone())
                    .map_err(|e| e.to_string())?;
            // Probe the poller lock before publishing anything: a second
            // copy must not overwrite the running service's state file.
            drop(runtime::poller_lock()?);
            controller.start(&config::Config::load()?)?;
            let mut publisher = service::Publisher::new();
            if std::env::var_os(service::RESTARTED_ENV).is_some() {
                std::env::remove_var(service::RESTARTED_ENV);
                runtime::event(&controller.snapshot, "Restarted".into());
            }
            if std::env::var_os("KAOS_TELEGRAM_UPGRADED").is_some() {
                std::env::remove_var("KAOS_TELEGRAM_UPGRADED");
                runtime::event(&controller.snapshot, "Now running the new build".into());
            }
            // A rebuild of the binary is taken on the fly, when the bot is idle.
            let mut upgrade = service::Upgrade::new().ok();
            let mut waiting_since: Option<std::time::Instant> = None;
            let mut status = String::new();
            while controller.busy() {
                let snapshot = controller.snapshot();
                if let Some(watch) = upgrade
                    .as_mut()
                    .filter(|_| !controller.stop.load(std::sync::atomic::Ordering::Relaxed))
                {
                    if waiting_since.is_some() || watch.ready() {
                        let since = *waiting_since.get_or_insert_with(std::time::Instant::now);
                        // Give an active turn or job a short moment to finish,
                        // then switch anyway: a rebuilt bot must remain able to
                        // answer. A stuck turn used to block this for twenty
                        // minutes and made Telegram look dead until a manual
                        // restart.
                        if !snapshot.working
                            || since.elapsed() >= std::time::Duration::from_secs(15)
                        {
                            waiting_since = None;
                            match watch.check() {
                                Ok(()) => {
                                    runtime::event(
                                        &controller.snapshot,
                                        "New build found; switching to it".into(),
                                    );
                                    controller.snapshot.lock().unwrap().status =
                                        "Updating to the new build…".into();
                                    publisher.publish(&controller.snapshot(), true);
                                    controller.stop();
                                    while controller.busy() {
                                        std::thread::sleep(std::time::Duration::from_millis(50));
                                    }
                                    publisher.publish(&controller.snapshot(), true);
                                    let error = watch.become_new(("KAOS_TELEGRAM_UPGRADED", "1"));
                                    // Still here: carry on with this build.
                                    eprintln!("{error}");
                                    runtime::event(&controller.snapshot, error);
                                    watch.skip();
                                    controller.start(&config::Config::load()?)?;
                                }
                                Err(error) => {
                                    runtime::event(
                                        &controller.snapshot,
                                        format!("Ignoring the new build: {error}"),
                                    );
                                    watch.skip();
                                }
                            }
                        }
                    }
                }
                if snapshot.status != status {
                    eprintln!("{}", snapshot.status);
                    status = snapshot.status.clone();
                }
                publisher.publish(&snapshot, true);
                let requests = publisher.requests();
                if requests.stop {
                    controller.stop();
                } else if let Some(name) = requests.restart {
                    // Done here, by the service, so it happens even when the
                    // one who asked was a tool of the turn it stops.
                    runtime::event(&controller.snapshot, "Restarting…".into());
                    controller.snapshot.lock().unwrap().status = "Restarting…".into();
                    publisher.publish(&controller.snapshot(), true);
                    controller.stop();
                    while controller.busy() {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    publisher.publish(&controller.snapshot(), true);
                    // The binary on disk, when it can run the bot: a rebuild
                    // is taken too. Otherwise this image starts again.
                    if let Ok(build) = service::Upgrade::new() {
                        match build.check() {
                            Ok(()) => {
                                let error = build.become_new((service::RESTARTED_ENV, &name));
                                eprintln!("{error}");
                                runtime::event(&controller.snapshot, error);
                            }
                            Err(error) => runtime::event(
                                &controller.snapshot,
                                format!("Restarting this build: {error}"),
                            ),
                        }
                    }
                    publisher.restarted = name;
                    controller.start(&config::Config::load()?)?;
                    if let Some(watch) = upgrade.as_mut() {
                        watch.skip();
                    }
                }
                for id in requests.cancel {
                    controller.cancel(&id);
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            signal_hook::low_level::unregister(interrupt);
            signal_hook::low_level::unregister(terminate);
            publisher.publish(&controller.snapshot(), false);
            let status = controller.snapshot().status;
            if status.starts_with("Stopped:") {
                Err(status)
            } else {
                Ok(())
            }
        }
        _ => Err(HELP.into()),
    }
}

/// `kaos telegram send`: reach the approved users without the poller, so it
/// works while the bot runs and from Abraxas's own shell.
pub(crate) fn send(args: &[String]) -> Result<(), String> {
    let usage = "kaos telegram send [--to USER_ID] [--photo FILE | --file FILE | --viz FILE|JSON | --chart|--line|--pie|--progress|--flow SPEC] [TEXT|-]";
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{usage}");
        return Ok(());
    }
    let config = config::Config::load()?.effective()?;
    let api = api::Api::new(&config.token);
    let mut to: Vec<i64> = Vec::new();
    let mut files: Vec<(bool, std::path::PathBuf)> = Vec::new();
    let mut pictures: Vec<draw::Visual> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--to" => to.push(
                rest.next()
                    .and_then(|id| id.parse::<i64>().ok())
                    .filter(|id| config.allowed_users.contains(id))
                    .ok_or("--to takes an approved Telegram user ID")?,
            ),
            "--photo" | "--file" => files.push((
                arg == "--photo",
                rest.next().map(std::path::PathBuf::from).ok_or(usage)?,
            )),
            "--chart" | "--bar" | "--line" | "--pie" | "--progress" | "--flow" | "--tree" => {
                let spec = rest.next().ok_or(usage)?;
                let lines = draw::spec_lines(spec);
                let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
                pictures.push(
                    draw::fenced(arg.trim_start_matches("--"), &refs).ok_or(
                        "nothing to draw: give `label: value` pairs, or `A -> B` for --flow",
                    )?,
                );
            }
            "--viz" => {
                let spec = figure_source(rest.next().ok_or(usage)?)?;
                pictures.push(draw::Visual::Figure(Box::new(viz::parse(&spec)?)));
            }
            "-" => {
                let mut text = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
                    .map_err(|e| e.to_string())?;
                words.push(text);
            }
            _ => words.push(arg.clone()),
        }
    }
    let text = words.join(" ");
    if text.trim().is_empty() && files.is_empty() && pictures.is_empty() {
        return Err(usage.into());
    }
    if to.is_empty() {
        to = config.allowed_users.clone();
    }
    if to.is_empty() {
        return Err("No approved Telegram users yet; add one in `kaos telegram`.".into());
    }
    let parts = markup::render(&config.redact(&text));
    let mut sent = 0;
    for chat in &to {
        for part in &parts {
            match part {
                markup::Part::Text(html) => {
                    if let Err(error) = api.message(*chat, html, true, None) {
                        if !error.markup() {
                            return Err(error.to_string());
                        }
                        api.message(*chat, &markup::plain(html), false, None)
                            .map_err(|e| e.to_string())?;
                    }
                }
                markup::Part::Picture(visual) => {
                    api.photo(
                        *chat,
                        &draw::png(visual)?,
                        &markup::escape(&visual.caption()),
                        None,
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
        }
        for visual in &pictures {
            api.photo(
                *chat,
                &draw::png(visual)?,
                &markup::escape(&visual.caption()),
                None,
            )
            .map_err(|e| e.to_string())?;
        }
        for (photo, path) in &files {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            if bytes.len() as u64 > api::FILE_LIMIT {
                return Err(format!("{} exceeds 20 MiB", path.display()));
            }
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
            if *photo {
                api.photo(*chat, &bytes, &markup::escape(name), None)
            } else {
                api.document(*chat, name, &bytes)
            }
            .map_err(|e| e.to_string())?;
        }
        sent += 1;
    }
    println!("Sent to {sent} Telegram user(s).");
    Ok(())
}

/// A figure given as JSON itself, `-` for stdin, or a file holding it.
fn figure_source(arg: &str) -> Result<String, String> {
    if arg == "-" {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
            .map_err(|e| e.to_string())?;
        return Ok(text);
    }
    let trimmed = arg.trim_start();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        return Ok(arg.to_string());
    }
    std::fs::read_to_string(arg).map_err(|e| format!("{arg}: {e}"))
}

/// `kaos telegram viz`: the grammar, or one figure drawn to a PNG so a figure
/// can be checked before anyone is sent it.
fn viz(args: &[String]) -> Result<(), String> {
    let usage = "kaos telegram viz [FILE|JSON|- [-o OUT.png]]";
    let mut source = None;
    let mut out = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{usage}\n\n{}", viz::GUIDE);
                return Ok(());
            }
            "-o" | "--out" => out = Some(rest.next().ok_or(usage)?.clone()),
            _ if source.is_none() => source = Some(arg.clone()),
            _ => return Err(usage.into()),
        }
    }
    let Some(source) = source else {
        println!("{}", viz::GUIDE);
        return Ok(());
    };
    let figure = viz::parse(&figure_source(&source)?)?;
    let out = out.unwrap_or_else(|| {
        if source == "-" || source.trim_start().starts_with(['{', '[']) {
            "figure.png".into()
        } else {
            format!("{}.png", source.strip_suffix(".json").unwrap_or(&source))
        }
    });
    let png = draw::rasterise(&viz::svg(&figure))?;
    std::fs::write(&out, png).map_err(|e| format!("{out}: {e}"))?;
    println!(
        "Drew {} ({} panel{}) to {out}",
        figure.caption(),
        figure.panels.len(),
        if figure.panels.len() == 1 { "" } else { "s" }
    );
    Ok(())
}

fn token(config: &config::Config) -> String {
    std::env::var("KAOS_TELEGRAM_BOT_TOKEN").unwrap_or_else(|_| config.token.clone())
}

fn inspect(config: &config::Config) -> Result<String, String> {
    let api = api::Api::new(&token(config));
    let username = api.identity().map_err(|e| e.to_string())?;
    // Reading pending updates is optional: another running poller must never
    // be interrupted just to verify a token from the setup screen.
    let _lock = match runtime::poller_lock() {
        Ok(lock) => lock,
        Err(_) => {
            return Ok(format!(
                "Connected as @{username}. Bot is running; send /start or /id to receive your user ID in Telegram."
            ))
        }
    };
    let updates = api.updates(0, 0).map_err(|e| e.to_string())?;
    let mut ids = std::collections::BTreeSet::new();
    for update in updates {
        let message = &update["message"];
        if message["chat"]["type"] == "private" && message["from"]["is_bot"] == false {
            if let Some(id) = message["from"]["id"].as_i64() {
                ids.insert(id);
            }
        }
    }
    let ids = ids
        .into_iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    Ok(format!(
        "Connected as @{username}. {}",
        if ids.is_empty() {
            "Save the token to start ID discovery, then send /start to receive your user ID in Telegram."
                .into()
        } else {
            format!("Pending private user IDs: {ids}. Add your ID to Approved users.")
        }
    ))
}
