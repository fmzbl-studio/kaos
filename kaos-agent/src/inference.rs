//! One model call at a time per inference server, when asked — switched live.
//!
//! A Multiverse runs many minds at once: every Archon, every Power and Angel
//! on its ladder, Abraxas, the background hosts. Against a hosted provider
//! that is what concurrency is for. Against ONE local Ollama server it is a
//! queue the server keeps badly — calls interleave, each evicts the last
//! one's cache, a model is loaded and unloaded under them, and the calls that
//! wait longest time out without an answer.
//!
//! Sequential mode turns that into an honest queue. It can be switched for
//! every Kaos process at once, or for one multiverse; effective mode is the
//! global switch OR that multiverse's switch:
//!
//! - **The switch** is a one-byte file beside the locks, written by
//!   [`set_sequential`] (the Multiverse's tickbox, Settings) and read by every
//!   call as it asks for its turn. No process keeps a copy of the mode, so
//!   none is left running the old one. With no switch written yet, the mode
//!   is `KAOS_SEQUENTIAL` from the environment or the config file.
//! - **A multiverse switch** lives in that registry and is selected in child
//!   processes by [`SCOPE_ENV`] (or by [`in_scope`] for an in-process call).
//!   It is also read on every beat. The global switch always wins when on.
//! - **Every call** to an Ollama server holds that server's lock file for as
//!   long as its own request runs: SHARED in parallel mode, where it blocks
//!   no one and only says "I am in flight", EXCLUSIVE in sequential mode. So
//!   the instant sequential mode comes on, the next call waits for whatever
//!   is already running to finish, then the calls go one by one.
//! - **Waiting** is a poll, not a block, and it looks at the switch every
//!   beat. The instant sequential mode goes off, every call in line leaves
//!   the line and runs.
//!
//! The lock is the operating system's (`flock`), so it holds across every
//! process — the visual window, each worker subprocess, every background host
//! — and a process that dies lets go of it with its last breath; there is no
//! stale lock to clear. Servers are keyed by address, so two machines serving
//! two models still run side by side. Waiting for the turn is not spent from
//! a call's own timeout: callers take the turn before they start their clock.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A child process's multiverse inference scope. The value is that
/// multiverse's registry directory; its local switch is read for every call,
/// so changing the checkbox reaches already-running hosts and agents.
pub const SCOPE_ENV: &str = "KAOS_INFERENCE_SCOPE";

thread_local! {
    /// In-process calls can belong to different multiverses concurrently, so
    /// their scope is thread-local rather than a process environment change.
    static ACTIVE_SCOPE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
    /// Priority of model calls made on this thread for the sequential queue.
    static ACTIVE_PRIORITY: std::cell::Cell<Priority> = const { std::cell::Cell::new(Priority::Normal) };
}

/// Ordering of model calls waiting for a sequential inference server.
/// Lower values go first; ties keep their arrival order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    /// The person is talking to an agent right now (Abraxas, chat, TUI).
    Interactive = 0,
    /// A direct charge from Abraxas or a high-priority instruction.
    High = 1,
    /// Ordinary Multiverse worker turns.
    Normal = 2,
    /// Background upkeep, sweeps, watches and reports.
    Background = 3,
}

/// Run `work` with model calls on this thread carrying `priority` in the
/// sequential inference queue. Nested scopes restore the previous priority.
pub fn with_priority<T>(priority: Priority, work: impl FnOnce() -> T) -> T {
    struct Restore(Priority);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE_PRIORITY.with(|cell| cell.set(self.0));
        }
    }
    let previous = ACTIVE_PRIORITY.with(|cell| cell.replace(priority));
    let _restore = Restore(previous);
    work()
}

/// RAII priority guard for functions whose body is too large to wrap in a
/// closure; dropping restores the previous priority.
pub struct PriorityGuard(Priority);

impl PriorityGuard {
    /// Enter `priority` for the current thread.
    #[must_use]
    pub fn enter(priority: Priority) -> Self {
        Self(ACTIVE_PRIORITY.with(|cell| cell.replace(priority)))
    }
}

impl Drop for PriorityGuard {
    fn drop(&mut self) {
        ACTIVE_PRIORITY.with(|cell| cell.set(self.0));
    }
}

/// Capture the caller's priority before handing a turn to another thread.
#[must_use]
pub fn priority_now() -> Priority {
    ACTIVE_PRIORITY.with(std::cell::Cell::get)
}

/// How often a call in line looks again, at the lock and at the switch.
const BEAT: Duration = Duration::from_millis(25);

fn dir() -> PathBuf {
    kaos_core::processes::root().join("inference")
}

/// The live switch every process reads.
fn switch_path() -> PathBuf {
    dir().join("sequential")
}

/// The live elevation choice for Abraxas and work inside a multiverse.
///
/// This is separate from the per-run `KAOS_ALLOW_SUDO` environment value:
/// ordinary Runs make their own explicit elevation choice, while an open
/// Abraxas/God turn must see a change made in the Multiverse UI immediately.
fn sudo_switch_path() -> PathBuf {
    dir().join("multiverse-sudo")
}

/// The machine-wide authority switch for every Kaos agent surface.
///
/// Unlike the sudo guard, this also releases workspace path confinement and
/// provider sandboxes. It is deliberately its own setting: a person may let a
/// run invoke passwordless sudo inside its workspace without granting every
/// agent access to every path on the machine.
fn full_machine_access_switch_path() -> PathBuf {
    dir().join("full-machine-access")
}

fn sudo_allowed_at(switch: &Path, fallback: bool) -> bool {
    std::fs::read_to_string(switch)
        .map(|written| written.trim() == "1")
        .unwrap_or(fallback)
}

/// Whether the shared Abraxas/multiverse command/elevation switch is on right
/// now. Every read goes to the live switch, so persistent hosts and agent
/// launchers do not retain the state they inherited when they started.
#[must_use]
pub fn multiverse_sudo_allowed() -> bool {
    sudo_allowed_at(
        &sudo_switch_path(),
        kaos_core::config::enabled("KAOS_ALLOW_SUDO"),
    )
}

/// The live elevation decision only when the caller belongs to a multiverse.
/// Unscoped chats and Runs retain their own explicit `KAOS_ALLOW_SUDO` value.
#[must_use]
pub fn scoped_sudo_allowed() -> Option<bool> {
    active_scope().map(|_| multiverse_sudo_allowed())
}

/// Switch command/elevation authority for Abraxas and every multiverse
/// immediately and retain the choice for the next Kaos start.
pub fn set_multiverse_sudo_allowed(on: bool) -> Result<(), String> {
    let before = multiverse_sudo_allowed();
    let value = if on { "1" } else { "0" };
    kaos_core::config::set_value("KAOS_ALLOW_SUDO", value)?;
    if let Err(error) = write_switch(&sudo_switch_path(), value) {
        let previous = if before { "1" } else { "0" };
        let _ = kaos_core::config::set_value("KAOS_ALLOW_SUDO", previous);
        return Err(error);
    }
    Ok(())
}

/// Whether the global "Full machine access" switch is on right now.
///
/// This is intentionally not scoped to a multiverse. Abraxas, open Gods,
/// background Gods and ordinary agent runs all read the same live marker, so
/// a checkbox change reaches future tool calls without restarting their host.
#[must_use]
pub fn full_machine_access() -> bool {
    sudo_allowed_at(
        &full_machine_access_switch_path(),
        kaos_core::config::enabled("KAOS_FULL_MACHINE_ACCESS"),
    )
}

/// Change global machine access immediately and persist it for the next start.
pub fn set_full_machine_access(on: bool) -> Result<(), String> {
    let before = full_machine_access();
    let value = if on { "1" } else { "0" };
    kaos_core::config::set_value("KAOS_FULL_MACHINE_ACCESS", value)?;
    if let Err(error) = write_switch(&full_machine_access_switch_path(), value) {
        let previous = if before { "1" } else { "0" };
        let _ = kaos_core::config::set_value("KAOS_FULL_MACHINE_ACCESS", previous);
        return Err(error);
    }
    Ok(())
}

/// The local switch belonging to one multiverse registry.
#[must_use]
pub fn scope_path(registry: &Path) -> PathBuf {
    registry.join("inference-sequential")
}

/// Whether this multiverse asks its own calls to run sequentially.
#[must_use]
pub fn scope_sequential(registry: &Path) -> bool {
    std::fs::read_to_string(scope_path(registry)).is_ok_and(|written| written.trim() == "1")
}

/// Set one multiverse's local sequencing preference. The machine-wide switch
/// remains separate and wins through the OR in `requested_at`.
pub fn set_scope_sequential(registry: &Path, on: bool) -> Result<(), String> {
    let path = scope_path(registry);
    if on {
        write_switch(&path, "1")
    } else {
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("could not remove {}: {error}", path.display())),
        }
    }
}

/// Run in the inference scope of `registry`. Nested scopes restore the outer
/// value, including during unwinding.
pub fn in_scope<T>(registry: &Path, run: impl FnOnce() -> T) -> T {
    struct Restore(Option<PathBuf>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE_SCOPE.with(|active| *active.borrow_mut() = self.0.take());
        }
    }
    let previous = ACTIVE_SCOPE.with(|active| active.borrow_mut().replace(registry.to_path_buf()));
    let _restore = Restore(previous);
    run()
}

fn active_scope() -> Option<PathBuf> {
    ACTIVE_SCOPE
        .with(|active| active.borrow().clone())
        .or_else(|| std::env::var_os(SCOPE_ENV).map(PathBuf::from))
}

fn requested_at(global: &Path, scope: Option<&Path>) -> bool {
    sequential_at(global) || scope.is_some_and(scope_sequential)
}

/// Whether the machine runs its model calls one at a time, right now.
#[must_use]
pub fn sequential() -> bool {
    sequential_at(&switch_path())
}

fn sequential_at(switch: &Path) -> bool {
    match std::fs::read_to_string(switch) {
        Ok(written) => written.trim() == "1",
        Err(_) => kaos_core::config::enabled("KAOS_SEQUENTIAL"),
    }
}

/// Switch sequential mode on or off for every Kaos process on the machine,
/// effective for the very next call anywhere, and for every call already
/// waiting in line. It is also saved as `KAOS_SEQUENTIAL`, so the next start
/// opens in the same mode.
///
/// # Errors
///
/// When the live switch cannot be written; the saved setting is best effort
/// after that, and its failure is reported too.
pub fn set_sequential(on: bool) -> Result<(), String> {
    let value = if on { "1" } else { "0" };
    write_switch(&switch_path(), value)?;
    std::env::set_var("KAOS_SEQUENTIAL", value);
    kaos_core::config::set_value("KAOS_SEQUENTIAL", value).map(|_| ())
}

fn write_switch(switch: &Path, value: &str) -> Result<(), String> {
    if let Some(dir) = switch.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|error| format!("could not create {}: {error}", dir.display()))?;
    }
    // Written aside and renamed in, so a reader never sees half a switch.
    let aside = switch.with_extension("new");
    std::fs::write(&aside, value)
        .and_then(|()| std::fs::rename(&aside, switch))
        .map_err(|error| format!("could not write {}: {error}", switch.display()))
}

/// One waiter's place in a server's priority queue. The file name sorts by
/// priority first, then arrival time, so the queue is fair within a priority
/// and preemptive between priorities across processes.
struct Claim {
    path: PathBuf,
}

impl Claim {
    fn create(lock: &Path, priority: Priority) -> Option<Self> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let dir = lock.with_extension("wait");
        std::fs::create_dir_all(&dir).ok()?;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos();
        let seq = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!(
            "{:02}-{:020}-{:010}-{:06}",
            priority as u8,
            nanos,
            std::process::id(),
            seq
        );
        let path = dir.join(name);
        std::fs::write(&path, std::process::id().to_string()).ok()?;
        Some(Self { path })
    }

    fn is_first(&self) -> bool {
        let Some(dir) = self.path.parent() else {
            return true;
        };
        let Ok(entries) = std::fs::read_dir(dir) else {
            return true;
        };
        let Some(mine) = self.path.file_name() else {
            return true;
        };
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name();
            if name.as_os_str() >= mine {
                continue;
            }
            let Some(text) = name.to_str() else { continue };
            let mut fields = text.split('-');
            let Some(pid) = fields.nth(2).and_then(|pid| pid.parse::<u32>().ok()) else {
                continue;
            };
            if fields.next().is_none() || fields.next().is_some() {
                continue;
            }
            if pid == std::process::id() || kaos_core::processes::pid_alive(pid) {
                return false;
            }
            let _ = std::fs::remove_file(entry.path());
        }
        true
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// A held turn on one inference server. Dropping it lets the next call go.
#[must_use = "the turn is held only while this value lives"]
pub struct Turn {
    #[allow(dead_code)]
    file: Option<File>,
    alone: bool,
}

impl Turn {
    /// Whether this call runs alone on its server (sequential mode).
    #[must_use]
    pub fn alone(&self) -> bool {
        self.alone
    }
}

/// Where a server's turn is kept.
fn lock_path(server: &str) -> PathBuf {
    let slug: String = server
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    dir().join(format!("{}.lock", slug.trim_matches('-')))
}

/// Take `server`'s turn: at once in parallel mode, in line in sequential
/// mode, leaving the line the moment the mode changes. A lock that cannot be
/// made (an unwritable registry) never blocks a call: it runs, as it always
/// did.
pub fn wait(server: &str) -> Turn {
    take(&lock_path(server), &switch_path())
}

fn take(path: &Path, switch: &Path) -> Turn {
    let scope = active_scope();
    let loose = Turn {
        file: None,
        alone: false,
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
    else {
        return loose;
    };
    let mut claim: Option<Claim> = None;
    loop {
        if requested_at(switch, scope.as_deref()) {
            if claim.is_none() {
                claim = Claim::create(path, priority_now());
            }
            // A busy server needs only a lock probe per waiter. Scan the
            // priority queue only once the server is available. If a ticket
            // could not be written, fall back to the exclusive lock alone:
            // a broken wait directory must not strand a call forever.
            match file.try_lock() {
                Ok(()) if claim.as_ref().is_none_or(Claim::is_first) => {
                    return Turn {
                        file: Some(file),
                        alone: true,
                    };
                }
                Ok(()) => {
                    if file.unlock().is_err() {
                        return loose;
                    }
                }
                Err(TryLockError::WouldBlock) => {}
                Err(TryLockError::Error(_)) => return loose,
            }
            std::thread::sleep(BEAT);
        } else {
            // In flight, and saying so, so a switch to sequential waits for
            // this call. A call still running alone from before the switch
            // holds the lock whole; it is not waited for — the mode is
            // parallel now — and this call simply runs.
            return match file.try_lock_shared() {
                Ok(()) => Turn {
                    file: Some(file),
                    alone: false,
                },
                Err(_) => loose,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn scratch(name: &str) -> (PathBuf, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("kaos-inference-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        (dir.join("server.lock"), dir.join("sequential"))
    }

    /// Callers of one server never run at once in sequential mode: each waits
    /// for the last to let go, even from another thread (and so another
    /// process — the lock is the operating system's, per open file).
    #[test]
    fn one_server_runs_one_call_at_a_time() {
        let (path, switch) = scratch("one");
        write_switch(&switch, "1").unwrap();
        let running = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let (path, switch) = (path.clone(), switch.clone());
                let (running, most) = (running.clone(), most.clone());
                std::thread::spawn(move || {
                    let turn = take(&path, &switch);
                    assert!(turn.alone());
                    let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                    most.fetch_max(now, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(40));
                    running.fetch_sub(1, Ordering::SeqCst);
                    drop(turn);
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(most.load(Ordering::SeqCst), 1, "never two at once");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Switching sequential mode OFF releases every call already in line at
    /// once, without waiting for the call that holds the turn.
    #[test]
    fn switching_off_releases_the_line_at_once() {
        let (path, switch) = scratch("off");
        write_switch(&switch, "1").unwrap();
        let holder = take(&path, &switch);
        assert!(holder.alone());
        let (p, s) = (path.clone(), switch.clone());
        let waiter = std::thread::spawn(move || {
            let started = std::time::Instant::now();
            let turn = take(&p, &s);
            (turn.alone(), started.elapsed())
        });
        std::thread::sleep(Duration::from_millis(150));
        assert!(!waiter.is_finished(), "it waits while the mode is on");
        write_switch(&switch, "0").unwrap();
        let (alone, waited) = waiter.join().unwrap();
        assert!(!alone, "it runs in parallel now");
        assert!(
            waited < Duration::from_millis(600),
            "released at the switch: {waited:?}"
        );
        drop(holder);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Switching sequential mode ON makes the next call wait for the calls
    /// already in flight, which were running in parallel.
    #[test]
    fn switching_on_waits_for_what_is_in_flight() {
        let (path, switch) = scratch("on");
        write_switch(&switch, "0").unwrap();
        let first = take(&path, &switch);
        let second = take(&path, &switch);
        assert!(
            !first.alone() && !second.alone(),
            "parallel calls overlap freely"
        );
        write_switch(&switch, "1").unwrap();
        let (p, s) = (path.clone(), switch.clone());
        let next = std::thread::spawn(move || take(&p, &s).alone());
        std::thread::sleep(Duration::from_millis(150));
        assert!(!next.is_finished(), "waits for both in-flight calls");
        drop(first);
        std::thread::sleep(Duration::from_millis(100));
        assert!(!next.is_finished(), "still one in flight");
        drop(second);
        assert!(next.join().unwrap(), "then runs alone");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Linux reads are process-wide, so run this on its own:
    /// cargo test -p kaos-agent --lib blocked_waiter_reads -- --ignored --nocapture
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "offline queue I/O measurement"]
    fn blocked_waiter_reads() {
        fn reads() -> u64 {
            std::fs::read_to_string("/proc/self/io")
                .unwrap()
                .lines()
                .find_map(|line| line.strip_prefix("syscr: "))
                .unwrap()
                .parse()
                .unwrap()
        }

        let (path, switch) = scratch("blocked-reads");
        write_switch(&switch, "1").unwrap();
        let holder = take(&path, &switch);
        let waiters: Vec<_> = (0..16)
            .map(|_| {
                let (p, s) = (path.clone(), switch.clone());
                std::thread::spawn(move || take(&p, &s))
            })
            .collect();
        std::thread::sleep(Duration::from_millis(200));
        assert!(waiters.iter().all(|thread| !thread.is_finished()));
        let before = reads();
        std::thread::sleep(Duration::from_millis(500));
        eprintln!("16 held waiters, 500ms, process syscr: {}", reads() - before);
        write_switch(&switch, "0").unwrap();
        for thread in waiters {
            assert!(!thread.join().unwrap().alone());
        }
        drop(holder);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_broken_ticket_directory_keeps_exclusion_without_blocking_forever() {
        let (path, switch) = scratch("ticket");
        write_switch(&switch, "1").unwrap();
        std::fs::write(path.with_extension("wait"), "not a directory").unwrap();
        let (p, s) = (path.clone(), switch.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        let caller = std::thread::spawn(move || tx.send(take(&p, &s)).unwrap());
        let acquired = rx.recv_timeout(Duration::from_secs(2));
        write_switch(&switch, "0").unwrap();
        caller.join().unwrap();
        let turn = acquired.expect("a ticket failure must not block the server");
        assert!(turn.alone());
        assert!(matches!(
            File::open(&path).unwrap().try_lock(),
            Err(TryLockError::WouldBlock)
        ));
        drop(turn);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn stale_earlier_tickets_are_cleaned_and_running_calls_leave_the_queue() {
        let (path, switch) = scratch("stale");
        write_switch(&switch, "1").unwrap();
        let dir = path.with_extension("wait");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("00-00000000000000000000-0000000000-000001"), "0").unwrap();
        let turn = take(&path, &switch);
        assert!(turn.alone());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        drop(turn);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn higher_priority_callers_are_served_before_lower_priority_waiters() {
        let (path, switch) = scratch("priority");
        write_switch(&switch, "1").unwrap();
        let holder = take(&path, &switch);
        assert!(holder.alone());
        let order = Arc::new(std::sync::Mutex::new(Vec::<&'static str>::new()));
        let (p, s, o) = (path.clone(), switch.clone(), order.clone());
        let low = std::thread::spawn(move || {
            with_priority(Priority::Background, || {
                let turn = take(&p, &s);
                o.lock().unwrap().push("low");
                drop(turn);
            })
        });
        std::thread::sleep(Duration::from_millis(80));
        let (p, s, o) = (path.clone(), switch.clone(), order.clone());
        let high = std::thread::spawn(move || {
            with_priority(Priority::Interactive, || {
                let turn = take(&p, &s);
                o.lock().unwrap().push("high");
                drop(turn);
            })
        });
        std::thread::sleep(Duration::from_millis(80));
        drop(holder);
        low.join().unwrap();
        high.join().unwrap();
        assert_eq!(*order.lock().unwrap(), vec!["high", "low"]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn global_or_multiverse_scope_requests_sequential_calls() {
        let (path, switch) = scratch("scope");
        let registry = path.parent().unwrap().join("multiverse");
        std::fs::create_dir_all(&registry).unwrap();
        write_switch(&switch, "0").unwrap();
        set_scope_sequential(&registry, true).unwrap();
        assert!(requested_at(&switch, Some(&registry)), "local on wins");
        let local_turn = in_scope(&registry, || take(&path, &switch));
        assert!(local_turn.alone(), "the local scope reaches the lock");
        drop(local_turn);
        set_scope_sequential(&registry, false).unwrap();
        assert!(!requested_at(&switch, Some(&registry)), "both off");
        write_switch(&switch, "1").unwrap();
        assert!(
            requested_at(&switch, Some(&registry)),
            "global on wins even when the multiverse is off"
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn multiverse_sudo_switch_changes_without_a_restart_or_cached_state() {
        let root = std::env::temp_dir().join(format!(
            "kaos-live-sudo-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let switch = root.join("multiverse-sudo");
        write_switch(&switch, "0").unwrap();
        assert!(!sudo_allowed_at(&switch, true), "live off wins");
        write_switch(&switch, "1").unwrap();
        assert!(sudo_allowed_at(&switch, false), "live on wins immediately");
        write_switch(&switch, "0").unwrap();
        assert!(
            !sudo_allowed_at(&switch, true),
            "unticking is immediate too"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn servers_are_kept_apart_by_address() {
        let a = lock_path("http://127.0.0.1:11434");
        let b = lock_path("http://192.168.1.20:11434");
        assert_ne!(a, b);
        assert!(a.to_string_lossy().ends_with("http---127-0-0-1-11434.lock"));
    }
}
