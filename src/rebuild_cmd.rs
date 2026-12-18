//! `kaos rebuild` — build Kaos from its source tree and install it over the
//! running binary, so the hosts, the scheduler, the bot and Abraxas's next
//! turn run the change. See `kaos_universe::rebuild`.

use kaos_universe::rebuild::{self, Plan};

const USAGE: &str = r#"kaos rebuild [--wait] [--then TEXT] [--features LIST]

Build Kaos from the source tree this binary was built from (or $KAOS_SOURCE)
with the same Cargo features, check the new binary answers --version, and
install it over this one (the old one is kept as <path>.previous). The
universe host, Abraxas's scheduler and the Telegram bot move to it on their
own, and every Abraxas turn after it runs the new code.

By default the build runs in the background and its outcome reaches Abraxas's
inbox: a failure as a block, a success as an update.
  --then TEXT      work left for after the rebuild (repeatable): it becomes a
                   scheduled Abraxas run, started from the new binary even with
                   every window closed — Abraxas wakes itself and carries on. A
                   failed build wakes it too, to get the errors fixed first.
  --wait           build in this terminal and print the outcome instead
  --features LIST  build with these features instead of this binary's"#;

/// The Cargo features this binary was built with.
pub fn features() -> Vec<&'static str> {
    [
        ("tui", cfg!(feature = "tui")),
        ("api", cfg!(feature = "api")),
        ("visual", cfg!(feature = "visual")),
        ("browser", cfg!(feature = "browser")),
        ("telegram", cfg!(feature = "telegram")),
    ]
    .into_iter()
    .filter_map(|(name, on)| on.then_some(name))
    .collect()
}

pub fn run(args: &[String]) {
    let mut wait = false;
    let mut report = false;
    let mut then: Vec<String> = Vec::new();
    let mut cwd = std::env::current_dir().unwrap_or_else(|_| ".".into());
    let mut chosen: Option<String> = None;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--wait" => wait = true,
            // Internal: the background run tells Abraxas how it ended.
            "--report" => report = true,
            "--then" => then.extend(words.next().cloned()),
            // Internal: where the asking Abraxas worked, for its next run.
            "--cwd" => cwd = words.next().map_or(cwd, Into::into),
            "--features" => chosen = words.next().cloned(),
            "-h" | "--help" | "help" => {
                println!("{USAGE}");
                return;
            }
            other => fail(&format!("unknown argument {other:?}\n{USAGE}")),
        }
    }
    let features: Vec<String> = match &chosen {
        Some(list) => list
            .split([',', ' '])
            .filter(|feature| !feature.is_empty())
            .map(str::to_string)
            .collect(),
        None => features().into_iter().map(str::to_string).collect(),
    };
    let features: Vec<&str> = features.iter().map(String::as_str).collect();
    let plan = Plan::new(std::path::Path::new(env!("CARGO_MANIFEST_DIR")), &features)
        .unwrap_or_else(|error| fail(&error));
    if !wait {
        let mut argv: Vec<String> = vec![
            "rebuild".into(),
            "--wait".into(),
            "--report".into(),
            "--cwd".into(),
            cwd.to_string_lossy().into_owned(),
        ];
        for step in &then {
            argv.extend(["--then".into(), step.clone()]);
        }
        if let Some(list) = &chosen {
            argv.extend(["--features".into(), list.clone()]);
        }
        match kaos_core::processes::spawn_detached(
            &plan.install,
            &argv,
            &plan.source,
            "kaos rebuild",
            &[],
        ) {
            Ok(record) => println!(
                "rebuilding {} in the background as {} (pid {}); log: {}\n\
                 the outcome reaches Abraxas's inbox{}",
                plan.source.display(),
                record.id,
                record.pid,
                record.log().display(),
                if then.is_empty() {
                    ""
                } else {
                    ", and Abraxas carries on in a scheduled run on the new build"
                }
            ),
            Err(error) => fail(&format!("could not start the rebuild: {error}")),
        }
        return;
    }
    let outcome = rebuild::run(&plan, |stage| eprintln!("rebuild: {stage}"));
    if report {
        match rebuild::report(&outcome, &then, &plan.install, &cwd) {
            Ok(told) => eprintln!("rebuild: told Abraxas — {told}"),
            Err(error) => eprintln!("rebuild: could not tell Abraxas: {error}"),
        }
    }
    match outcome {
        Ok(done) => println!("{done}"),
        Err(error) => fail(&error),
    }
}

fn fail(message: &str) -> ! {
    eprintln!("kaos rebuild: {message}");
    std::process::exit(1)
}
