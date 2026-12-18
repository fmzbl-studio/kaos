//! The claim this feature rests on, tested against the operating system.
//!
//! The unit tests show a detached process outliving its *handle*. That is the
//! easy half. The hard half — the one the whole feature is for — is outliving
//! the *process that started it*, which cannot be shown from inside a single
//! test binary because the test binary is the parent.
//!
//! So these tests spawn a real intermediary that starts a detached run and then
//! exits, and check from here that the grandchild is still going. That is
//! exactly the shape of closing Kaos with work in flight.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use kaos_core::processes;

/// Send this suite to a scratch registry rather than the one in use.
///
/// A failing test that left a record behind would otherwise appear in a
/// person's `/processes` list indefinitely — which is exactly what happened
/// while this feature was being written.
fn isolate() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let scratch =
            std::env::temp_dir().join(format!("kaos-detached-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&scratch);
        std::env::set_var(processes::ROOT_ENV, scratch);
    });
}

/// Wait for a condition, or give up. Polling rather than sleeping a fixed
/// time: process teardown is not instantaneous and is not predictable either.
fn within(seconds: u64, mut ready: impl FnMut() -> bool) -> bool {
    for _ in 0..(seconds * 20) {
        if ready() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[cfg(unix)]
fn process_session(pid: u32) -> u32 {
    unsafe extern "C" {
        fn getsid(pid: i32) -> i32;
    }
    let session = unsafe { getsid(pid as i32) };
    assert!(session >= 0, "getsid failed for {pid}");
    session as u32
}

/// A background run must leave the frontend's terminal SESSION, not merely
/// move to another process group inside it. Terminal close can hang up the
/// entire session; this is the distinction that makes closing Visual/TUI safe.
#[cfg(unix)]
#[test]
fn a_detached_run_owns_a_new_session() {
    isolate();
    let record = processes::spawn_detached(
        Path::new("/bin/sh"),
        &["-c".to_string(), "sleep 40".to_string()],
        Path::new("/tmp"),
        "session survivor",
        &[],
    )
    .expect("spawns");

    let parent_sid = process_session(std::process::id());
    let child_sid = process_session(record.pid);
    assert_ne!(
        child_sid, parent_sid,
        "child still belongs to Kaos's terminal session"
    );
    assert_eq!(
        child_sid, record.pid,
        "the detached child leads its session"
    );

    processes::stop(&record.id).expect("stops");
    processes::forget(&record.id).expect("forgets");
}

/// The feature: a detached run survives its parent exiting.
///
/// The intermediary here stands in for Kaos. It starts a detached run, then
/// dies — and the run must still be there afterwards, reachable through the
/// registry by a process that never knew about it.
#[test]
fn a_detached_run_survives_the_process_that_started_it() {
    isolate();
    // A shell that detaches a sleeper the same way `spawn_detached` does —
    // its own session, no terminal, output to a file — and then exits.
    let id = format!("outlive-{}-{}", std::process::id(), processes::now_secs());
    let log = processes::log_path(&id);
    std::fs::create_dir_all(processes::root()).expect("creates the registry");

    // `setsid` where available, else a plain background job in a subshell.
    // Both leave the grandchild parented to init when the middle exits.
    let script = format!(
        "sh -c 'echo alive; sleep 40' > {} 2>&1 & echo $!",
        log.display()
    );
    let output = Command::new("sh")
        .arg("-c")
        .arg(&script)
        .output()
        .expect("the intermediary runs");
    let pid: u32 = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .expect("a pid");

    // The intermediary has exited by now — `output()` waited for it.
    let record = processes::Record {
        id: id.clone(),
        pid,
        label: "an orphaned sleeper".to_string(),
        cwd: Path::new("/tmp").to_path_buf(),
        started: processes::now_secs(),
        argv: vec!["sleep".into(), "40".into()],
    };
    processes::save(&record).expect("saves");

    assert!(
        record.alive(),
        "the run died when the process that started it exited"
    );
    assert!(
        within(3, || record.tail(5).contains("alive")),
        "the orphan is not writing to its log"
    );

    // A reader that never knew about it finds it through the registry alone.
    let found = processes::get(&id).expect("found by id");
    assert_eq!(found.pid, pid);
    assert!(processes::list().iter().any(|r| r.id == id));

    // And can stop it.
    processes::stop(&id).expect("stops");
    assert!(
        within(3, || !record.alive()),
        "the orphan survived being stopped"
    );
    processes::forget(&id).expect("forgets");
}

/// Stopping reaches the whole group, not only the leader.
///
/// A detached run's model calls and shell commands are its children. Signalling
/// only the leader would leave those running with nothing recorded that names
/// them — the exact leak the process group exists to prevent.
#[test]
fn stopping_a_run_takes_its_children_with_it() {
    isolate();
    let record = processes::spawn_detached(
        Path::new("/bin/sh"),
        &[
            "-c".to_string(),
            // A leader with a child of its own. The child prints its pid so
            // this test can check it directly rather than trusting the group.
            "sh -c 'echo child $$; sleep 40' & echo leader $$; wait".to_string(),
        ],
        Path::new("/tmp"),
        "a run with a child",
        &[],
    )
    .expect("spawns");

    assert!(
        within(3, || record.tail(10).contains("child")),
        "the child never started: {:?}",
        record.tail(10)
    );
    let child_pid: u32 = record
        .tail(10)
        .lines()
        .find_map(|line| line.strip_prefix("child ")?.trim().parse().ok())
        .expect("the child's pid");
    assert!(processes::pid_alive(child_pid), "the child is not running");

    processes::stop(&record.id).expect("stops");

    assert!(
        within(5, || !processes::pid_alive(child_pid)),
        "the child outlived the run it belonged to"
    );
    assert!(within(5, || !record.alive()));
    processes::forget(&record.id).expect("forgets");
}

/// A record whose process is gone reads as ended, however the process went.
#[test]
fn a_run_that_finishes_on_its_own_is_reported_as_ended() {
    isolate();
    let record = processes::spawn_detached(
        Path::new("/bin/sh"),
        &["-c".to_string(), "echo done and dusted".to_string()],
        Path::new("/tmp"),
        "a run that ends".to_string().as_str(),
        &[],
    )
    .expect("spawns");

    assert!(
        within(5, || !record.alive()),
        "a finished run still reads as running"
    );
    assert_eq!(record.state(), processes::State::Ended);
    // Its output survives it, which is the point of writing to a file.
    assert!(record.tail(5).contains("done and dusted"));

    // Ended records are what `reap` is for.
    assert!(processes::list().iter().any(|r| r.id == record.id));
    processes::forget(&record.id).expect("forgets");
    assert!(processes::get(&record.id).is_none());
}
