//! `kaos processes` — the detached runs, from a shell.
//!
//! The same registry the terminal's `/processes` and the visual editor's
//! Processes tab read, reached from a script or a second window. That is the
//! point of putting the registry on the filesystem: three programs that never
//! run at the same time still agree about what is running.

use std::path::PathBuf;

use kaos_core::processes::{self, Record};

/// What `kaos processes` prints with no arguments.
pub fn usage() -> String {
    "kaos processes                    list detached runs\n\
     kaos processes log <id>           show one run's output\n\
     kaos processes pause <id|all>     pause without losing the run's place\n\
     kaos processes resume <id|all>    continue a paused run\n\
     kaos processes input <id> <port> <value>  answer a waiting run and resume it\n\
     kaos processes stop <id|all>      stop a run\n\
     kaos processes forget <id>        drop the record of a run that ended\n\
     kaos processes reap               drop every ended record\n\
     kaos processes run <program>      start a Rebis program detached\n\
     \n\
     A detached run keeps going after Kaos closes. It writes to a file rather\n\
     than a terminal, and is found again by id."
        .to_string()
}

/// Run the subcommand.
pub fn run(args: &[String]) {
    match args.first().map(String::as_str) {
        None | Some("list" | "ls") => list(),
        Some("log" | "tail") => match args.get(1) {
            Some(id) => log(id, args.get(2).and_then(|n| n.parse().ok()).unwrap_or(200)),
            None => eprintln!("usage: kaos processes log <id> [lines]"),
        },
        Some("stop" | "kill") => match args.get(1) {
            Some(id) => signal(id, "stopped", processes::stop, Reach::Strays),
            None => fail("usage: kaos processes stop <id|all>"),
        },
        Some("pause") => match args.get(1) {
            Some(id) => signal(id, "paused", processes::pause, Reach::RecordsOnly),
            None => fail("usage: kaos processes pause <id|all>"),
        },
        Some("resume" | "continue") => match args.get(1) {
            Some(id) => signal(id, "resumed", processes::resume, Reach::RecordsOnly),
            None => fail("usage: kaos processes resume <id|all>"),
        },
        Some("input" | "answer") => {
            let (Some(id), Some(port)) = (args.get(1), args.get(2)) else {
                fail("usage: kaos processes input <id> <port> <value>");
            };
            let value = args.get(3..).unwrap_or_default().join(" ");
            if value.is_empty() {
                fail("usage: kaos processes input <id> <port> <value>");
            }
            let inlet = processes::control(id, processes::INLET_CONTROL)
                .unwrap_or_else(|| fail("that run has no recoverable input channel"));
            kaos::rebis_inlet::deliver(&inlet, port, &value).unwrap_or_else(|error| fail(&error));
            processes::resume(id).unwrap_or_else(|error| fail(&error));
            println!("delivered {port} to {id} and resumed it");
        }
        Some("forget" | "rm") => match args.get(1) {
            Some(id) => match processes::forget(id) {
                Ok(()) => println!("forgot {id}"),
                Err(error) => eprintln!("{error}"),
            },
            None => eprintln!("usage: kaos processes forget <id>"),
        },
        Some("reap") => {
            let dropped = processes::reap();
            println!("dropped {dropped} ended record(s)");
        }
        Some("run") => {
            let source = args[1..].join(" ");
            if source.trim().is_empty() {
                eprintln!("usage: kaos processes run <rebis program>");
                return;
            }
            start(&source);
        }
        Some("help" | "-h" | "--help") => println!("{}", usage()),
        Some(other) => {
            eprintln!("unknown: {other}\n\n{}", usage());
        }
    }
}

/// Every record, with what it is doing.
fn list() {
    let records = processes::canonical(processes::list());
    if records.is_empty() {
        println!("no detached runs.\n\n{}", usage());
        return;
    }
    println!(
        "{:<14} {:<9} {:>8} {:>10} {:>10}  WHAT",
        "ID", "STATE", "PID", "STARTED", "ALIVE"
    );
    for record in &records {
        println!(
            "{:<14} {:<9} {:>8} {:>10} {:>10}  {}",
            record.id,
            record.state().label(),
            record.pid,
            // When it began, and how long it has been going. One answers
            // "which of these did I start", the other "should this still be
            // running".
            kaos_core::run_model::stamp(record.started).unwrap_or_else(|| "--:--:--".to_string()),
            age(record.age()),
            summary(record)
        );
    }
    let running = records.iter().filter(|r| r.alive()).count();
    println!(
        "\n{running} running, {} ended \u{00b7} kaos processes log <id> to read one",
        records.len() - running
    );
    report_unregistered();
}

/// Name the live runs the registry does not cover.
///
/// Printed after the table rather than in it, because these are not records
/// and pretending otherwise would invite `log` and `forget` calls that cannot
/// work. What they have is a pid, so a pid is what is offered.
fn report_unregistered() {
    let strays = processes::unregistered();
    if strays.is_empty() {
        return;
    }
    println!(
        "\n{} live run(s) with no record \u{00b7} not started by this registry, or its record was lost:",
        strays.len()
    );
    for (pid, command) in &strays {
        let short: String = command.chars().take(76).collect();
        println!("{:>8}  {short}", pid);
    }
    println!("kaos processes stop all  also stops these");
}

fn log(id: &str, lines: usize) {
    let Some(record) = processes::get(id) else {
        eprintln!("no process called {id}");
        return;
    };
    println!(
        "{} \u{00b7} {} \u{00b7} {}",
        record.id,
        record.state().label(),
        record.log().display()
    );
    println!("{}", record.tail(lines));
}

/// Whether an `all` reaches past the registry to runs no record names.
///
/// Named by the caller rather than inferred from the verb it prints: tying
/// behaviour to a display string means renaming the word silently changes what
/// `all` reaches.
#[derive(PartialEq, Eq)]
enum Reach {
    /// Stop: a run with no record is exactly what needs clearing.
    Strays,
    /// Pause and resume: suspending a run nothing can name afterwards would
    /// strand it with no way to be continued.
    RecordsOnly,
}

fn signal(id: &str, done: &str, operation: fn(&str) -> Result<(), String>, reach: Reach) {
    if id == "all" {
        let records = processes::running();
        let mut failures = Vec::new();
        for record in &records {
            if let Err(error) = operation(&record.id) {
                failures.push(format!("{}: {error}", record.id));
            }
        }
        // "all" is a promise about this machine, not about this registry. A
        // run whose record was lost is exactly the one a person is trying to
        // clear when they reach for `all`, and leaving it behind is how four
        // of them came to hold a GPU for 25 hours.
        let mut strays = 0;
        if reach == Reach::Strays {
            for (pid, _) in processes::unregistered() {
                match processes::stop_pid(pid) {
                    Ok(()) => strays += 1,
                    Err(error) => failures.push(error),
                }
            }
        }
        if !failures.is_empty() {
            fail(failures.join("\n"));
        }
        println!("{done} {} run(s)", records.len() + strays);
        return;
    }
    match operation(id) {
        Ok(()) => println!("{done} {id}"),
        Err(error) => fail(&error),
    }
}

fn fail(message: impl std::fmt::Display) -> ! {
    eprintln!("{message}");
    std::process::exit(1)
}

/// Start a Rebis program as a detached run.
///
/// The same `kaos rebis run` a foreground run uses, so a detached run is the
/// same work with a different lifetime rather than a second implementation of
/// running a program.
fn start(source: &str) {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("kaos"));
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let argv = vec![
        "rebis".to_string(),
        "run".to_string(),
        "--allow-tools".to_string(),
        source.to_string(),
    ];
    // The stance the parent is in travels with it: a detached run started from
    // a chaos session is still a chaos run when nobody is watching.
    let env = vec![(
        kaos_core::chaos::ENABLE_ENV.to_string(),
        kaos_core::chaos::export(kaos_core::chaos::enabled()).to_string(),
    )];
    match processes::spawn_detached(&exe, &argv, &cwd, &label_for(source), &env) {
        Ok(record) => {
            println!("started {} (pid {})", record.id, record.pid);
            println!("it keeps running after this shell and after Kaos close.");
            println!("kaos processes log {}", record.id);
        }
        Err(error) => eprintln!("{error}"),
    }
}

/// A short name for a run, from its program.
pub fn label_for(source: &str) -> String {
    let line = source
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with(';'))
        .unwrap_or("(empty)");
    line.chars().take(60).collect()
}

/// What to show in the WHAT column.
fn summary(record: &Record) -> String {
    if !record.label.is_empty() {
        return record.label.clone();
    }
    record.argv.join(" ").chars().take(60).collect()
}

/// A duration a person reads at a glance.
///
/// One unit, largest that still reads as a number rather than a count: a run
/// started three days ago reads `72:00:00`. Hours are not wrapped, so a
/// long-lived process cannot be mistaken for one started this morning.
fn age(seconds: u64) -> String {
    kaos_core::run_model::clock_secs(seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each unit, and each boundary between them. The boundaries are where an
    /// off-by-one hides: a run two days old reading as `48h` is not wrong so
    /// much as useless.
    #[test]
    fn an_age_reads_as_a_clock() {
        // One shape for every duration in Kaos, so two of them can be compared
        // on sight. Hours are not wrapped: a ten-day process reads 240:00:00,
        // because a counter that silently restarted every day would be worse
        // than a wide one.
        assert_eq!(age(0), "00:00:00");
        assert_eq!(age(59), "00:00:59");
        assert_eq!(age(60), "00:01:00");
        assert_eq!(age(3_600), "01:00:00");
        assert_eq!(age(86_400), "24:00:00");
        assert_eq!(age(864_000), "240:00:00");
    }

    /// The label is what a person scans the list by, so it must be the
    /// program's first real line rather than a comment or a blank.
    #[test]
    fn a_label_is_the_programs_first_real_line() {
        assert_eq!(label_for("(? \"do the thing\")"), "(? \"do the thing\")");
        assert_eq!(
            label_for("; a comment\n\n(? \"the actual program\")"),
            "(? \"the actual program\")"
        );
        assert_eq!(label_for(""), "(empty)");
        assert_eq!(label_for("   \n  \n"), "(empty)");
        // Long programs are cut rather than wrapping the list.
        assert!(label_for(&"x".repeat(500)).chars().count() <= 60);
    }

    /// The usage text has to say the one thing that is not obvious: that these
    /// outlive the app.
    #[test]
    fn the_usage_says_what_detached_means() {
        let text = usage();
        assert!(text.contains("after Kaos closes"));
        assert!(text.contains("stop"));
        assert!(text.contains("log"));
    }
}
