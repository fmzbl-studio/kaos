//! A run must start when nobody is going to write to its stdin.
//!
//! The record can be seeded by piping text in, and reading that seed means
//! reading to EOF. Under a supervisor — a CI runner, an agent harness, anything
//! that spawns a child with an inherited pipe — stdin is open, silent, and never
//! closed for the life of the parent, so the read never returns and the program
//! never reaches its first line. What the caller sees is no output at all until
//! something kills the process, which looks like a program that hangs rather
//! than one still waiting to be handed a record nobody is sending.
//!
//! `kaos rebis run --allow-tools main.rebis` did exactly that: killed at 120
//! seconds, having printed nothing.

use std::io::Read;
use std::process::{Command, Stdio};

/// Long enough that a slow machine is not the reason this fails, and short
/// enough to notice. The bug it guards against does not take longer, it takes
/// forever.
const DEADLINE: std::time::Duration = std::time::Duration::from_secs(20);

#[test]
fn a_silent_inherited_stdin_does_not_stall_the_run() {
    let workspace = std::env::temp_dir().join(format!("kaos-silent-stdin-{}", std::process::id()));
    std::fs::create_dir_all(&workspace).expect("a scratch directory to run in");

    let mut child = Command::new(env!("CARGO_BIN_EXE_kaos"))
        .args(["rebis", "run", "--dry", "(-> \"a\" \"b\")"])
        .current_dir(&workspace)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("kaos should start");

    // Held deliberately. Dropping this closes the pipe and hands the child the
    // EOF that this test exists to withhold — which is the whole scenario.
    let _writer = child.stdin.take().expect("stdin was piped");

    let give_up_at = std::time::Instant::now() + DEADLINE;
    loop {
        match child.try_wait().expect("the child should be waitable") {
            Some(_) => break,
            None if std::time::Instant::now() >= give_up_at => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_dir_all(&workspace);
                panic!(
                    "the run never finished: it is blocked reading a stdin that \
                     nobody is writing to"
                );
            }
            None => std::thread::sleep(std::time::Duration::from_millis(50)),
        }
    }

    // Exiting is not enough — it has to have RUN. A process that starts and
    // stops without evaluating anything would pass a liveness check and still
    // be the failure this is about.
    let mut printed = String::new();
    child
        .stdout
        .take()
        .expect("stdout was piped")
        .read_to_string(&mut printed)
        .expect("the run's output should be readable");
    let _ = std::fs::remove_dir_all(&workspace);
    assert!(
        printed.contains(rebis_lang::REBIS_SIGIL),
        "the run produced no result: {printed}"
    );
}
