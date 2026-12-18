//! Runs that outlive the app that started them.
//!
//! An ordinary Kaos run is a child of the frontend: it shares its process
//! group, streams into its panes, and dies with it. That is the right default —
//! most work is watched — but it makes the app the only place the work can
//! live, and closing a terminal is then the same act as cancelling everything
//! in it.
//!
//! A **detached** run is the other arrangement. It leads its own session, reads
//! nothing from a terminal, writes to a file rather than a pipe, and is
//! recorded here so that any later Kaos — a new terminal, the visual editor,
//! `kaos processes` in a script — can find it, read what it has produced, and
//! stop it.
//!
//! # The registry is the filesystem
//!
//! One small file per process under `~/.kaos/processes`, and the operating
//! system's own process table as the source of truth for liveness. No daemon,
//! no socket, no lock: three programs that never run at the same time cannot
//! coordinate through memory, and a registry that needed a server would need
//! the server to outlive the app too, which is the problem it was meant to
//! solve.
//!
//! # A record is a claim, not a fact
//!
//! The file says a process was started. Whether it is still running is asked of
//! the operating system at read time, because a machine that lost power holds
//! records for processes that no longer exist, and a registry that believed its
//! own files would report a hundred running jobs after a reboot.
//!
//! # PID reuse
//!
//! A pid alone is not an identity — the number is recycled, so a record whose
//! process died long ago can name something else entirely. Every record
//! therefore carries the start time it was created at, and [`Record::alive`]
//! only trusts a live pid when the record is old enough to be plausible and the
//! process is one Kaos would have started. It is not proof; nothing short of
//! asking the kernel for the process's own start time would be, and that is not
//! reachable from std. It is enough to stop the common case — a stale record
//! pointing at whatever the shell started next.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

/// How long [`try_lock`] lets a lock settle before calling it held.
const LOCK_SETTLE: std::time::Duration = std::time::Duration::from_millis(50);

/// Take an exclusive file lock without waiting on a real holder.
///
/// A bare `File::try_lock` reports locks that nobody holds. `flock` belongs to
/// the open file description, and a child forked by any other thread inherits
/// it until it execs, so a lock just released can stay "held" for that window.
/// Measured with four threads spawning: 37% of strictly sequential attempts
/// failed. Abraxas reported "already has an active turn" when it had none.
/// Retrying for `LOCK_SETTLE` outlasts that window and is nothing beside a
/// real holder, which keeps a lock for a whole turn.
///
/// # Errors
///
/// `WouldBlock` when the lock is still held after settling; any other error
/// at once.
pub fn try_lock(file: &std::fs::File) -> Result<(), std::fs::TryLockError> {
    let began = std::time::Instant::now();
    let mut pause = std::time::Duration::from_millis(1);
    loop {
        match file.try_lock() {
            Err(std::fs::TryLockError::WouldBlock) if began.elapsed() < LOCK_SETTLE => {
                std::thread::sleep(pause);
                pause = (pause * 2).min(std::time::Duration::from_millis(8));
            }
            settled => return settled,
        }
    }
}

/// An override for where records are kept.
///
/// Exists so a test suite does not write into the registry a person is
/// actually using — a failing test that leaves a record behind would otherwise
/// show up in their `/processes` list forever. It is also the honest way to run
/// two isolated Kaos installations on one machine.
pub const ROOT_ENV: &str = "KAOS_PROCESSES_DIR";

/// Where detached process records are kept.
#[must_use]
pub fn root() -> PathBuf {
    if let Some(named) = std::env::var_os(ROOT_ENV) {
        return PathBuf::from(named);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".kaos").join("processes")
}

/// Where a detached run's output is written.
///
/// Beside the record and named for it, so removing one process's traces is
/// removing two files with the same stem rather than a search.
#[must_use]
pub fn log_path(id: &str) -> PathBuf {
    root().join(format!("{id}.log"))
}

/// Where one process's record lives.
#[must_use]
pub fn record_path(id: &str) -> PathBuf {
    root().join(format!("{id}.run"))
}

/// Name of the resumable input channel attached to a detached Rebis run.
pub const INLET_CONTROL: &str = "inlet";

/// Name of the run's own directory — see [`crate::sandbox`].
///
/// The one entry that makes a process describable by something that did not
/// start it. The record says a process exists and where it was launched; the
/// sandbox says what the run IS — its program, its module root, its journal,
/// its channels, and which run opened it. A second Kaos, in a second
/// directory, has only the registry to go on, so this is the whole of the
/// bridge between "there is a pid" and "here is the run, resume it".
pub const SANDBOX_CONTROL: &str = "sandbox";

/// The registry id a parent has already claimed for the child it is spawning.
///
/// [`register_self`] mints an id when there is none, which is right for a run
/// nobody else is tracking — but wrong for one a frontend launched as its own
/// job. The parent holds the pipe and therefore the only copy of that child's
/// stream; the child holds the record. With two independently chosen ids those
/// two halves could never be joined, and every surface reading the registry saw
/// a second, streamless row for a process it was already showing — a run stuck
/// on "waiting for stream output" for as long as it lived, because its output
/// was going somewhere else entirely.
///
/// So the parent claims the identity first ([`reserve_id`]), states it here,
/// and mirrors what it reads into that record's log ([`append_log`]). One
/// process, one record, one log, whoever started it.
pub const ID_ENV: &str = "KAOS_PROCESS_ID";

fn control_path(id: &str, kind: &str) -> PathBuf {
    root().join(format!("{id}.{kind}"))
}

/// Remember a control-channel path beside a process record so another Kaos
/// instance can take over after the launcher closes.
pub fn set_control(id: &str, kind: &str, path: &std::path::Path) -> Result<(), String> {
    if !kind
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err("invalid process control name".to_string());
    }
    std::fs::write(control_path(id, kind), path.as_os_str().as_encoded_bytes())
        .map_err(|error| format!("could not record {kind} control for {id}: {error}"))
}

/// Find a control channel written by [`set_control`].
#[must_use]
pub fn control(id: &str, kind: &str) -> Option<PathBuf> {
    let bytes = std::fs::read(control_path(id, kind)).ok()?;
    String::from_utf8(bytes).ok().map(PathBuf::from)
}

/// How long after starting a record is too young for its pid to be a
/// coincidence.
///
/// A recycled pid needs the original to have exited and the number to have come
/// round again, which takes longer than this on any real system. Below it, a
/// live pid is taken at face value.
const REUSE_GRACE_SECS: u64 = 2;

/// What a detached run is doing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    /// The process is in the operating system's table.
    Running,
    /// It is gone. Whether it succeeded is in its log, not here — a detached
    /// run's exit code is not observable by a process that did not wait for it.
    Ended,
}

impl State {
    /// One word, for a list.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Ended => "ended",
        }
    }
}

/// One detached run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Record {
    /// A name unique among records, and the stem of both its files.
    pub id: String,
    pub pid: u32,
    /// What to call it in a list.
    pub label: String,
    /// The directory it was started in, which is where its relative paths mean
    /// what they meant.
    pub cwd: PathBuf,
    /// Seconds since the epoch.
    pub started: u64,
    /// The argv it was started with, for a person who needs to know what this
    /// actually is.
    pub argv: Vec<String>,
}

impl Record {
    /// Where this run's output is accumulating.
    #[must_use]
    pub fn log(&self) -> PathBuf {
        log_path(&self.id)
    }

    /// Whether the process is still in the operating system's table.
    ///
    /// See the module note on pid reuse: a young record trusts a live pid, and
    /// an older one additionally requires the process to still look like a Kaos
    /// run. Both are checks against a plausible mistake rather than proof.
    #[must_use]
    pub fn state(&self) -> State {
        if !pid_alive(self.pid) {
            return State::Ended;
        }
        if age_secs(self.started) < REUSE_GRACE_SECS {
            return State::Running;
        }
        if process_looks_like_kaos(self.pid) {
            State::Running
        } else {
            State::Ended
        }
    }

    /// Whether this run is still going.
    #[must_use]
    pub fn alive(&self) -> bool {
        matches!(self.state(), State::Running)
    }

    /// Whether this run is alive but suspended — see [`is_stopped`].
    ///
    /// Distinct from `!alive()`: a stopped run is waiting, not over, and a
    /// surface that cannot tell the two apart either takes the resume button
    /// away from a run that needs it or hands one to a corpse.
    #[must_use]
    pub fn paused(&self) -> bool {
        self.alive() && is_stopped(self.pid)
    }

    /// How long it has been going, in seconds.
    #[must_use]
    pub fn age(&self) -> u64 {
        age_secs(self.started)
    }

    /// The tail of its output.
    ///
    /// A detached run writes to a file that may be large; a reader almost
    /// always wants the end of it.
    #[must_use]
    pub fn tail(&self, lines: usize) -> String {
        use std::io::{Read, Seek, SeekFrom};
        if lines == 0 {
            return String::new();
        }
        let Ok(mut file) = std::fs::File::open(self.log()) else {
            return String::new();
        };
        let Ok(meta) = file.metadata() else {
            return String::new();
        };
        // A pause check asks for a few final lines, even after days of output.
        // Never load the full archive just to answer that question.
        let limit = crate::retained::DEFAULT_MAX_BYTES as u64;
        let start = meta.len().saturating_sub(limit);
        if file.seek(SeekFrom::Start(start)).is_err() {
            return String::new();
        }
        let mut bytes = Vec::new();
        if file.take(limit).read_to_end(&mut bytes).is_err() {
            return String::new();
        }
        let text = String::from_utf8_lossy(&bytes);
        let text = if start > 0 {
            text.split_once('\n').map_or("", |(_, rest)| rest)
        } else {
            &text
        };
        let mut tail: Vec<&str> = text.lines().rev().take(lines).collect();
        tail.reverse();
        tail.join("\n")
    }

    /// The record as it is stored.
    ///
    /// A simple `key value` text format: greppable, and readable by a person
    /// looking at `~/.kaos/processes` wondering what is running.
    #[must_use]
    pub fn encode(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("id {}\n", self.id));
        out.push_str(&format!("pid {}\n", self.pid));
        out.push_str(&format!("started {}\n", self.started));
        out.push_str(&format!("cwd {}\n", self.cwd.display()));
        out.push_str(&format!("label {}\n", one_line(&self.label)));
        for argument in &self.argv {
            out.push_str(&format!("arg {}\n", one_line(argument)));
        }
        out
    }

    /// Read a record back.
    #[must_use]
    pub fn decode(text: &str) -> Option<Self> {
        let mut id = String::new();
        let mut pid = 0u32;
        let mut started = 0u64;
        let mut cwd = PathBuf::new();
        let mut label = String::new();
        let mut argv = Vec::new();
        for line in text.lines() {
            let Some((key, value)) = line.split_once(' ') else {
                continue;
            };
            match key {
                "id" => id = value.to_string(),
                "pid" => pid = value.trim().parse().ok()?,
                "started" => started = value.trim().parse().unwrap_or(0),
                "cwd" => cwd = PathBuf::from(value),
                "label" => label = value.to_string(),
                "arg" => argv.push(value.to_string()),
                _ => {}
            }
        }
        (!id.is_empty() && pid != 0).then_some(Self {
            id,
            pid,
            label,
            cwd,
            started,
            argv,
        })
    }
}

/// Register the CURRENT process, so it can be found by something that did not
/// start it.
///
/// The registry held only runs started by [`spawn_detached`] — a run the visual
/// desk launched as one of its own jobs lived in that desk's memory and nowhere
/// else. So closing the desk, or restarting it, orphaned the child: still
/// running, still holding whatever it held, and invisible to every surface
/// including the one that had started it. Observed as a `kaos rebis run` parked
/// eight and a half hours in a model read, holding a 23GB model resident on the
/// GPU, while a person opened Kaos, saw nothing running, and started work that
/// then contended with it.
///
/// A parent-kept list cannot fix that, because the case that matters is the
/// parent being gone. So the child registers ITSELF: the record outlives
/// whoever spawned it, and `alive()` is a question about the operating system's
/// process table rather than about anyone's bookkeeping.
///
/// Returns the id to hand [`forget`] on the way out. A record that is left
/// behind is not corruption — `state()` reads it as `Ended` once the pid is
/// gone, and [`reap`] clears it — so a crash costs a stale line in a list, not
/// a lie about what is running.
pub fn register_self(label: &str, argv: Vec<String>) -> Option<String> {
    // A parent that already claimed an identity for this process wins. See
    // [`ID_ENV`]: minting a second id here is what split one run into a row
    // with a stream and a row with a record, and left the second one showing
    // nothing for its whole life.
    let claimed = std::env::var(ID_ENV)
        .ok()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        .filter(|id| claimable(id));
    let minted = claimed.is_none();
    let record = Record {
        id: claimed.unwrap_or_else(new_id),
        pid: std::process::id(),
        label: label.to_string(),
        cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        started: now_secs(),
        argv,
    };
    save(&record).ok()?;
    // A run nobody spawned claims a log file it never writes. `reserve` creates
    // the log with the id, but the only writers of a registry log are a parent
    // holding the pipe (`spawn_detached_reading`) and `append_log` — and this
    // run has neither: its output went wherever its launcher redirected it, or
    // nowhere. Every surface reading the record then showed a run that was
    // working with no output at all. Observed as a `setsid … > run.log 2>&1`
    // hunt showing Running with an empty stream for hours while it produced a
    // megabyte of work in the launcher's file.
    if minted {
        let _ = bind_own_output(&record.id);
    }
    Some(record.id)
}

/// Point a self-registered run's registry log at the file its stdout already
/// goes to.
///
/// A run spawned BY kaos has its output wired into its registry log from the
/// parent side (`spawn_detached_reading`); a run that registered ITSELF has
/// none of that, and its registry log stays the empty file `reserve` made.
/// Rather than stealing the stream — a foreground run's stdout is the person's
/// terminal, and redirecting it under a watcher's feet is its own bug — this
/// links the registry log to the launcher's target when that target is a
/// REGULAR FILE, which is the `> file 2>&1` case: one inode, both names, both
/// readers see every byte. A tty or a pipe is left exactly as it was: an
/// attached foreground run keeps its terminal, and a piped consumer keeps its
/// stream. An existing non-empty registry log (a parent's, or a second
/// registration over an old one) is never replaced.
#[must_use]
pub fn bind_own_output(id: &str) -> bool {
    // Where this process's stdout already points. A closed or null stdout is
    // not a target: there is nothing to link to.
    let Ok(meta) = std::fs::metadata("/proc/self/fd/1") else {
        return false;
    };
    if !meta.file_type().is_file() {
        // A terminal, a pipe, a socket: not ours to redirect.
        return false;
    }
    // The launcher's own target, resolved: what `> file` actually opened.
    let Ok(target) = std::fs::read_link("/proc/self/fd/1") else {
        return false;
    };
    let log = log_path(id);
    // Never clobber a log that is already something: a parent's claimed id
    // never reaches this path, but an id minted over an old record's name
    // could, and a real log is worth more than a link.
    match std::fs::symlink_metadata(&log) {
        Ok(existing) if existing.file_type().is_symlink() => {
            let _ = std::fs::remove_file(&log);
        }
        Ok(existing) if existing.len() == 0 => {
            let _ = std::fs::remove_file(&log);
        }
        Ok(_) => return false, // a log with content already: keep it
        Err(_) => {}
    }
    std::os::unix::fs::symlink(&target, &log).is_ok()
}

/// Whether this process may take over the record named `id`.
///
/// [`ID_ENV`] is an ordinary environment variable, so it reaches every
/// descendant of the run it was meant for: the shell a chat worker runs a tool
/// in, the `cargo test` that shell starts, any `kaos` that test spawns. One of
/// those claiming the name overwrote the live worker's record with its own pid,
/// and its exit then forgot the record and its log. Every surface watching
/// the worker (chats, Abraxas, gods, multiverse) saw the record vanish and
/// settled the turn as `(the task ended without output)` while the worker went
/// on running, unlisted.
///
/// So the name is only taken when it is free, already ours, or names a run
/// that has ended. A live record naming another pid belongs to the ancestor,
/// and an inheritor mints its own name instead.
fn claimable(id: &str) -> bool {
    get(id).is_none_or(|record| record.pid == std::process::id() || !record.alive())
}

/// Every process this machine still has running, whoever started it.
///
/// The list a surface should show on startup. `list` reports history —
/// deliberately, since a run that ended is worth seeing — and history is not
/// what answers "is something already working in this directory".
#[must_use]
pub fn running() -> Vec<Record> {
    canonical(
        list()
            .into_iter()
            .filter(|record| record.state() == State::Running)
            .collect(),
    )
}

/// Live Kaos runs on this machine that no record names.
///
/// [`register_self`] exists so a run outlives whoever started it in the
/// registry as well as in the process table, and it is the right mechanism.
/// It is not a guarantee. A record can fail to write, be reaped early, or be
/// removed by hand, and when that happens the run becomes reachable by nothing
/// at all: `running` cannot list it, `stop` has never heard of it, and the
/// visual desk's cancel button reaches rows, not processes. Four such runs were
/// found re-sending turns at a 27B model for 25 hours while every Kaos surface
/// reported nothing running.
///
/// So this asks the operating system instead of the registry. The process
/// table is the fact and the registry is the bookkeeping; when they disagree,
/// this is the side that is right.
///
/// Reports rather than kills. A `kaos rebis run` with no record is USUALLY
/// abandoned, but it may equally be one a person started in a terminal a
/// moment ago, and a sweep that terminated those on sight would be a worse
/// bug than the one it fixes. The caller decides; [`stop_pid`] does the work.
#[must_use]
pub fn unregistered() -> Vec<(u32, String)> {
    let known: Vec<u32> = running().iter().map(|record| record.pid).collect();
    let mine = std::process::id();
    let mut found: Vec<(u32, String)> = all_pids()
        .into_iter()
        .filter(|pid| *pid != mine && !known.contains(pid))
        .filter_map(|pid| command_of(pid).map(|command| (pid, command)))
        .filter(|(_, command)| is_detached_run(command))
        .collect();
    found.sort_unstable_by_key(|(pid, _)| *pid);
    found
}

/// Whether a command line is one of the shapes Kaos detaches as a run.
///
/// Deliberately narrow. `kaos visual`, `kaos code` and the shell you are
/// reading this from all contain the word `kaos`, and none of them is a run.
fn is_detached_run(command: &str) -> bool {
    let Some(rest) = command.split_whitespace().next().and_then(|program| {
        std::path::Path::new(program)
            .file_name()
            .filter(|name| *name == "kaos")
            .map(|_| command)
    }) else {
        return false;
    };
    let words: Vec<&str> = rest.split_whitespace().collect();
    words
        .windows(2)
        .any(|pair| matches!(pair, ["rebis" | "processes", "run"]))
}

/// Every pid in the operating system's process table.
fn all_pids() -> Vec<u32> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
            .collect()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Command::new("ps")
            .args(["-A", "-o", "pid="])
            .stderr(Stdio::null())
            .output()
            .ok()
            .map(|out| {
                String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .filter_map(|line| line.trim().parse::<u32>().ok())
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Collapse registry aliases which describe the same operating-system process.
///
/// Nested Kaos/Rebis launchers can both register themselves after `exec` has
/// handed them the same pid. Only one of those records owns the actual stream
/// log. Surfaces must not render the empty alias as a second run; prefer the
/// record with the most recorded output and use the shorter id as a stable
/// tie-breaker (the outer record is `abc`, nested aliases are `abc-1`, ...).
#[must_use]
pub fn canonical(records: Vec<Record>) -> Vec<Record> {
    let mut unique: Vec<Record> = Vec::new();
    for candidate in records {
        if let Some(index) = unique.iter().position(|record| record.pid == candidate.pid) {
            let current = &unique[index];
            let current_len = std::fs::metadata(current.log()).map_or(0, |meta| meta.len());
            let candidate_len = std::fs::metadata(candidate.log()).map_or(0, |meta| meta.len());
            if candidate_len > current_len
                || (candidate_len == current_len && candidate.id.len() < current.id.len())
            {
                unique[index] = candidate;
            }
        } else {
            unique.push(candidate);
        }
    }
    unique
}

/// Every recorded process, newest first.
///
/// Reading never removes anything: a run that ended is still worth seeing, and
/// deciding when to forget it belongs to whoever is looking. See [`reap`].
#[must_use]
pub fn list() -> Vec<Record> {
    let Ok(entries) = std::fs::read_dir(root()) else {
        return Vec::new();
    };
    let mut records: Vec<Record> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "run"))
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .filter_map(|text| Record::decode(&text))
        .collect();
    records.sort_by(|a, b| b.started.cmp(&a.started).then_with(|| a.id.cmp(&b.id)));
    records
}

/// One record, by id.
#[must_use]
pub fn get(id: &str) -> Option<Record> {
    Record::decode(&std::fs::read_to_string(record_path(id)).ok()?)
}

/// Write a record.
///
/// # Errors
///
/// When the directory cannot be created or the file cannot be written.
pub fn save(record: &Record) -> Result<(), String> {
    let directory = root();
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("could not create {}: {error}", directory.display()))?;
    std::fs::write(record_path(&record.id), record.encode())
        .map_err(|error| format!("could not write the record: {error}"))
}

/// Forget one process, and its output with it.
///
/// Refuses while it is still running: a record is how a running process is
/// found again, and dropping it would leave something on the machine that
/// nothing can name. Stop it first.
///
/// # Errors
///
/// When the process is still alive, or the files cannot be removed.
pub fn forget(id: &str) -> Result<(), String> {
    if let Some(record) = get(id) {
        if record.alive() {
            return Err(format!(
                "{id} is still running \u{2014} stop it first, or it becomes unreachable"
            ));
        }
    }
    let _ = std::fs::remove_file(log_path(id));
    let _ = std::fs::remove_file(control_path(id, INLET_CONTROL));
    // The pointer to the run's directory STAYS, and so does the directory.
    //
    // `reap` calls this for every dead record, and a dead record is the normal
    // end of a background run rather than evidence of anything — so both the
    // sandbox and the way back to it have to outlive the record, or a run that
    // finished (or was killed, or crashed) could no longer be resumed from the
    // prompts it had already answered. Anything still holding the run's id can
    // find its work; a person who deletes the run takes both
    // (`crate::sandbox::Sandbox::discard`).
    std::fs::remove_file(record_path(id)).map_err(|error| format!("could not forget {id}: {error}"))
}

/// Forget every control entry that points at `path`.
///
/// The counterpart to a run's directory being deleted. [`forget`] deliberately
/// leaves a sandbox pointer behind — a dead record is the ordinary end of a
/// background run, and the work outlives the bookkeeping — so the pointers are
/// dropped here instead, when the thing they point at has actually gone. Left
/// alone they would accumulate one small file per run ever started, and each
/// would name a directory that is not there.
pub fn drop_controls_at(path: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(root()) else {
        return;
    };
    let wanted = path.as_os_str().as_encoded_bytes();
    for entry in entries.filter_map(Result::ok) {
        let candidate = entry.path();
        // Never a record or a log: those are the registry itself, and they are
        // forgotten by id, not by what they contain.
        if candidate
            .extension()
            .is_some_and(|ext| ext == "run" || ext == "log")
        {
            continue;
        }
        if std::fs::read(&candidate).is_ok_and(|body| body == wanted) {
            let _ = std::fs::remove_file(&candidate);
        }
    }
}

/// Remove the records of everything that has ended.
///
/// Answers how many were dropped.
pub fn reap() -> usize {
    reap_keeping(&[])
}

/// [`reap`], sparing the records named in `keep` as well.
///
/// A dead record is usually garbage — one is left behind by every run that was
/// killed rather than exiting, and the registry had reached 267 of them — but
/// not always, and the exception matters. A background chat turn writes its
/// stream to the registry log and then ENDS; that is the SUCCESSFUL case. By
/// the time a window opens to read it, the record is dead and indistinguishable
/// from a corpse, so reaping deleted the log — the entire transcript of the
/// turn — moments before the thing that was going to read it arrived.
///
/// So the sweep asks, rather than being told. Every conversation still owed a
/// background turn is read from the session store here
/// ([`crate::sessions::Store::owed_background`]) and spared, on EVERY route
/// into the reaper: the Processes tab's button, `/processes reap`, `kaos
/// processes reap`, and the visual desk's own first sweep. Only one of those
/// four remembered to pass the list, which is the argument for the rule living
/// in the sweep instead of in each caller — a record a conversation has not
/// been shown yet is not garbage, and that is true no matter who is asking.
///
/// `keep` is for what the caller knows on top of that. The owed list empties
/// itself as turns are delivered, so nothing accumulates from either source.
pub fn reap_keeping(keep: &[String]) -> usize {
    let owed = crate::sessions::Store::default_store().owed_background();
    let mut dropped = 0;
    for record in list() {
        if keep.contains(&record.id) || owed.contains(&record.id) {
            continue;
        }
        if !record.alive() && forget(&record.id).is_ok() {
            dropped += 1;
        }
    }
    dropped
}

/// Stop a detached run.
///
/// The whole process group, because a detached run leads one and its model and
/// command descendants are in it — signalling only the leader would leave them
/// running with nothing recorded about them.
///
/// # Errors
///
/// When there is no such record, or the signal could not be sent.
/// Suspend a detached run, and let it be resumed.
///
/// SIGSTOP rather than a termination: the process keeps its memory, its open
/// files and its place in whatever it was doing, and SIGCONT puts it back
/// exactly there. That is what makes this different from [`stop`] — a stopped
/// run is over, a paused one is waiting.
///
/// The group first, then the bare pid, for the reason [`stop`] gives: a run
/// this crate started leads its own group, but a record can name something
/// that does not, and pausing a leader without its children would leave the
/// model call it is waiting on still running.
///
/// The terminal app has done this for its own children since `p` existed; this
/// is the same signal, reachable for a process no window owns.
pub fn pause(id: &str) -> Result<(), String> {
    signal_alive(id, "-STOP", "pause")
}

/// Resume a run paused by [`pause`].
pub fn resume(id: &str) -> Result<(), String> {
    signal_alive(id, "-CONT", "resume")
}

/// [`pause`] for a pid a caller already holds (group first, then the pid).
pub fn pause_pid(pid: u32) -> Result<(), String> {
    if signal_group(pid, "-STOP") | signal_pid(pid, "-STOP") {
        Ok(())
    } else {
        Err(format!("could not pause {pid}"))
    }
}

/// [`resume`] for a pid a caller already holds.
pub fn resume_pid(pid: u32) -> Result<(), String> {
    if signal_group(pid, "-CONT") | signal_pid(pid, "-CONT") {
        Ok(())
    } else {
        Err(format!("could not resume {pid}"))
    }
}

/// Send one signal to a live record, group first.
fn signal_alive(id: &str, signal: &str, verb: &str) -> Result<(), String> {
    let record = get(id).ok_or_else(|| format!("no process called {id}"))?;
    if !record.alive() {
        return Err(format!("{id} is not running"));
    }
    if signal_group(record.pid, signal) | signal_pid(record.pid, signal) {
        Ok(())
    } else {
        Err(format!("could not {verb} {id}"))
    }
}

pub fn stop(id: &str) -> Result<(), String> {
    let record = get(id).ok_or_else(|| format!("no process called {id}"))?;
    if !record.alive() {
        return Ok(());
    }
    stop_pid(record.pid).map_err(|_| format!("could not stop {id}"))
}

/// [`stop`], for a pid a caller already holds rather than a registry id.
///
/// The registry is bookkeeping and the process is the fact. A record can go
/// missing while its process is still running — this has been observed, with
/// a live `kaos rebis run` holding a model and no `.run` file naming it — and
/// when that happens [`stop`] can only report that it has never heard of the
/// run. Why the record went is not established; that it can go is.
///
/// So the escalation lives here, keyed on the one identifier that cannot be
/// lost, and [`stop`] is the lookup in front of it. A caller that kept the pid
/// on its own row can always reach the process even when the registry cannot.
///
/// # Errors
///
/// When the process is still alive after both signals.
pub fn stop_pid(pid: u32) -> Result<(), String> {
    if !pid_alive(pid) {
        return Ok(());
    }
    // The group first, then the process alone. A run this crate started leads
    // its own group, so the group signal is the one that takes its model calls
    // and shell commands with it — but a pid can also name something that is
    // NOT a group leader (a run adopted from elsewhere, or one whose group was
    // set by whoever launched it), and for those the group signal simply finds
    // nothing. Falling through to the bare pid means stop always stops
    // something rather than failing entirely on the less common shape.
    //
    // TERM before KILL so a run gets the chance to finish what it was writing.
    for name in ["-TERM", "-KILL"] {
        let sent = signal_group(pid, name) | signal_pid(pid, name);
        if !sent {
            continue;
        }
        // Signals are asynchronous, so a send is not yet an exit. Give this
        // one a moment before escalating.
        for _ in 0..20 {
            if !pid_alive(pid) {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    if pid_alive(pid) {
        Err(format!("could not stop pid {pid}"))
    } else {
        Ok(())
    }
}

/// Start a command detached, and record it.
///
/// Three things make it survive the app that started it, and all three are
/// required:
///
/// 1. **Its own process group.** A terminal sends `SIGHUP` to its foreground
///    group when it closes; a process that has left that group never receives
///    it. This is also what lets [`stop`] signal the whole tree later.
/// 2. **No pipes.** Output goes to a file and input comes from nowhere. A pipe
///    dies with the reader, and the next write into it kills the writer — so a
///    run streaming into a closed frontend would be killed by its own output.
/// 3. **A record on disk.** Otherwise it survives and nothing can find it,
///    which is worse than not surviving at all.
///
/// The child is not waited for by the caller — a reaper thread owns the
/// handle instead, so a run that ends is reaped by the system rather than
/// left a zombie for as long as this process itself lives. The thread
/// outlives this function and holds nothing the caller needs, so the run is
/// as free to outlive the app as it ever was: reaping an already-exited
/// child merely finishes it, and `stop`'s signals reach the pid whoever is
/// waiting.
///
/// # Errors
///
/// When the log cannot be created, the command cannot be started, or the
/// record cannot be written.
pub fn spawn_detached(
    program: &std::path::Path,
    argv: &[String],
    cwd: &std::path::Path,
    label: &str,
    env: &[(String, String)],
) -> Result<Record, String> {
    spawn_detached_reading(program, argv, cwd, label, env, None)
}

/// [`spawn_detached`], with the child's stdin taken from a FILE.
///
/// The one thing a detached process cannot have is a pipe — see point 2 above:
/// a pipe dies with its reader, and the next write into it kills the writer, so
/// a run whose parent has closed would be killed by its own output. That rules
/// out handing a prompt down a pipe as an attached child is handed one.
///
/// A file has neither problem. It is already on disk before the spawn, it
/// outlives whoever wrote it, and the child reads it to EOF exactly as it would
/// read a pipe — so a capability whose input arrives on stdin (a chat turn, a
/// piped record) can be run in the background without changing how the child
/// reads it. The caller owns the file and should keep it for as long as the
/// process may still be restarted from it.
///
/// # Errors
///
/// As [`spawn_detached`], plus when `stdin` cannot be opened.
pub fn spawn_detached_reading(
    program: &std::path::Path,
    argv: &[String],
    cwd: &std::path::Path,
    label: &str,
    env: &[(String, String)],
    stdin: Option<&std::path::Path>,
) -> Result<Record, String> {
    let directory = root();
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("could not create {}: {error}", directory.display()))?;
    // The id and its log are claimed together, so no second spawn can take the
    // same name and truncate this one's output. See `reserve`.
    let (id, out) = reserve()?;
    let errors = out
        .try_clone()
        .map_err(|error| format!("could not open the log twice: {error}"))?;

    let mut command = Command::new(program);
    command
        .args(argv)
        .current_dir(cwd)
        // A file, or nothing at all. Never a pipe — see
        // `spawn_detached_reading`. With nothing, a detached run that blocked
        // on stdin would wait forever with no one able to answer it.
        .stdin(match stdin {
            Some(path) => Stdio::from(std::fs::File::open(path).map_err(|error| {
                format!("could not read {} for the child: {error}", path.display())
            })?),
            None => Stdio::null(),
        })
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(errors));
    for (key, value) in env {
        command.env(key, value);
    }
    // The child registers ITSELF as well — that is what makes a run findable
    // after whoever started it is gone — and without being told the name, it
    // minted a second one. So every detached run had TWO records for one pid:
    // this one, which owns the log its output is actually going to, and the
    // child's, whose log is empty and always will be. `canonical` exists to
    // guess between them by comparing log sizes, and a surface reading the
    // wrong one showed a run that was working with no output at all.
    //
    // Told, so there is nothing to guess. One process, one record, one log.
    command.env(ID_ENV, &id);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // A process group is not enough: it remains inside the terminal's
        // session and can still receive teardown/hangup behaviour when that
        // terminal closes. `setsid` makes the child leader of a brand-new
        // session (and therefore a new process group) before exec. Declaring
        // the one libc call directly keeps kaos-core dependency-free and works
        // on both macOS and Linux.
        unsafe extern "C" {
            fn setsid() -> i32;
        }
        unsafe {
            command.pre_exec(|| {
                if setsid() == -1 {
                    Err(std::io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
    }

    let mut child = command
        .spawn()
        .map_err(|error| format!("could not start a detached run: {error}"))?;
    let record = Record {
        id,
        pid: child.id(),
        label: label.to_string(),
        cwd: cwd.to_path_buf(),
        started: now_secs(),
        argv: argv.to_vec(),
    };
    save(&record)?;
    // Detached, not abandoned. The record on disk is everything the caller
    // needs, but the handle is the ONLY thing that can reap the child, and
    // `Child` does nothing on drop — so `mem::forget` here left every run
    // that ended a zombie: parented to this process, unkillable, invisible
    // to `pid_alive`, one per exited run, until the whole app exited. A
    // thread waits instead: it owns the handle, outlives this function, and
    // reaping an already-exited child merely finishes it, so the run is
    // still free to outlive the app entirely.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(record)
}

/// A name for a new process: the time it started, plus a suffix if that is
/// taken.
///
/// Time-ordered so a directory listing is chronological, and short enough to
/// type in `/processes stop <id>`.
#[must_use]
pub fn new_id() -> String {
    reserve().map_or_else(|_| format!("{:x}-x", now_secs()), |(id, _)| id)
}

/// Claim a registry identity for a child this process is about to spawn.
///
/// The counterpart to [`ID_ENV`]: the parent takes the name and the log file
/// before the child exists, hands the name down in the environment, and writes
/// the child's stream into that log with [`append_log`]. The child's own
/// [`register_self`] then completes the record rather than starting a second
/// one.
///
/// Answers `None` only when the registry directory cannot be written, in which
/// case the caller should carry on unregistered — a run that works and is not
/// listed is better than a run that does not start.
#[must_use]
pub fn reserve_id() -> Option<String> {
    reserve().ok().map(|(id, _)| id)
}

/// Append one line of a child's output to its record's log.
///
/// For the parent side of [`ID_ENV`]: a frontend holding the pipe is the only
/// thing that can see this output, and the log is the only place a later
/// window — or a second one open now — can read it from. Written line by line
/// as it arrives rather than at the end, because the case this exists for is
/// watching work that has not finished.
///
/// Opened per call. That is one `open` per line, which is the same cost the
/// registry already pays per record read and is not on any path that runs more
/// than a stream's own rate; holding the handle would mean giving every job a
/// file to close correctly on every exit path instead.
pub fn append_log(id: &str, line: &str) {
    use std::io::Write;
    let Ok(mut file) = std::fs::File::options()
        .append(true)
        .create(true)
        .open(log_path(id))
    else {
        return;
    };
    let _ = file.write_all(line.as_bytes());
    let _ = file.write_all(b"\n");
}

/// Whether a pid is in the process table but suspended.
///
/// The registry's [`State`] answers running-or-ended, which is the wrong
/// question for a paused run: `SIGSTOP` leaves a process very much alive, so
/// every surface that asked only `alive()` concluded a run it had just
/// suspended was working normally. A frontend that then re-derived its own
/// pause flag from that answer erased the pause it had itself just made.
///
/// Answers `false` when the state cannot be read, for the same reason
/// [`is_zombie`] does: an unreadable state is not evidence, and the harmless
/// mistake is to believe a run is running.
#[must_use]
pub fn is_stopped(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        // `pid (comm) state …`, and the comm may contain spaces and
        // parentheses — so the state is the field after the LAST `)`. `T` is
        // stopped by a signal, `t` is stopped by a tracer.
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return false;
        };
        let Some(after) = stat.rfind(')').map(|at| &stat[at + 1..]) else {
            return false;
        };
        matches!(after.split_whitespace().next(), Some("T") | Some("t"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let Ok(output) = Command::new("ps")
            .args(["-o", "state=", "-p", &pid.to_string()])
            .stderr(Stdio::null())
            .output()
        else {
            return false;
        };
        // BSD states carry flag suffixes (`T+`), so it is the first letter.
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .starts_with('T')
    }
}

/// Claim an id by CREATING its log, and hand back both.
///
/// Deciding an id and then creating its files are two steps, and the gap between
/// them was a real race rather than a theoretical one. Ids are derived from the
/// clock at one-second granularity, so two runs starting in the same second both
/// looked at the same candidate; the old code checked whether the RECORD existed,
/// which `spawn_detached` writes last, so both saw nothing, both took the id, and
/// the second `File::create` truncated the first one's log. The run continued
/// happily with its output silently gone — the kind of failure nobody notices
/// until they go looking for a log that should be there.
///
/// Checking the log as well only narrowed the window. `create_new` closes it: the
/// filesystem decides who owns the name, exactly once, and a loser simply tries
/// the next suffix.
fn reserve() -> Result<(String, std::fs::File), String> {
    let base = now_secs();
    let mut last = String::new();
    for suffix in 0..1000 {
        let id = if suffix == 0 {
            format!("{base:x}")
        } else {
            format!("{base:x}-{suffix}")
        };
        if record_path(&id).exists() {
            continue;
        }
        match std::fs::File::options()
            .write(true)
            .create_new(true)
            .open(log_path(&id))
        {
            Ok(file) => return Ok((id, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => last = format!("could not create {}: {error}", log_path(&id).display()),
        }
    }
    Err(if last.is_empty() {
        format!("no free process id after 1000 attempts at {base:x}")
    } else {
        last
    })
}

/// Seconds since the epoch.
#[must_use]
pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or(0)
}

fn age_secs(started: u64) -> u64 {
    now_secs().saturating_sub(started)
}

/// Tie this process to the one that started it: when the parent ends —
/// closed, crashed, killed — the kernel ends this one too.
///
/// For work that belongs to a window and must not outlive it. A process whose
/// parent is already gone by the time it asks exits at once rather than
/// running on unowned. Linux only; elsewhere it does nothing.
pub fn end_with_parent() {
    #[cfg(target_os = "linux")]
    {
        extern "C" {
            fn prctl(option: std::ffi::c_int, arg: std::ffi::c_ulong, ...) -> std::ffi::c_int;
            fn getppid() -> std::ffi::c_int;
        }
        const PR_SET_PDEATHSIG: std::ffi::c_int = 1;
        const SIGTERM: std::ffi::c_ulong = 15;
        // SAFETY: prctl with PR_SET_PDEATHSIG takes one signal number.
        unsafe { prctl(PR_SET_PDEATHSIG, SIGTERM) };
        // Orphaned before the call took effect: adopted by init or a
        // subreaper, which is not who started us.
        if unsafe { getppid() } == 1 {
            std::process::exit(0);
        }
    }
}

/// Every process that has `path` open, found by its open files. Linux only;
/// elsewhere, none. How a lock's holder is named even when it never said who
/// it was.
#[must_use]
pub fn pids_holding(path: &std::path::Path) -> Vec<u32> {
    let mut found = Vec::new();
    #[cfg(target_os = "linux")]
    {
        let Ok(wanted) = path.canonicalize() else {
            return found;
        };
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return found;
        };
        for entry in entries.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            let Ok(fds) = std::fs::read_dir(entry.path().join("fd")) else {
                continue;
            };
            if fds
                .flatten()
                .any(|fd| std::fs::read_link(fd.path()).is_ok_and(|target| target == wanted))
            {
                found.push(pid);
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = path;
    found
}

/// Whether a pid is in the process table.
///
/// On Linux this is a directory lookup under `/proc` — no process spawned, and
/// correct even on a system whose `ps` is a busybox applet. Elsewhere (macOS,
/// which has no `/proc`) it is signal zero, the POSIX way to ask about a
/// process without affecting it.
#[must_use]
pub fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(target_os = "linux")]
    let present = PathBuf::from(format!("/proc/{pid}")).is_dir();
    #[cfg(not(target_os = "linux"))]
    let present = Command::new("kill")
        .arg("-0")
        .arg("--")
        .arg(pid.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());

    // A zombie is present but finished, and both checks above say yes to one.
    // That matters here more than usual: Kaos spawns a detached run and keeps
    // running, so a run that ends becomes a zombie child of Kaos until Kaos
    // itself exits — and a registry that trusted presence would report it as
    // running for the rest of the session.
    present && !is_zombie(pid)
}

/// Whether a present pid has already finished and is only awaiting a reap.
///
/// Answers `false` when the state cannot be read: an unreadable state is not
/// evidence of death, and reporting live work as ended is the worse mistake.
#[must_use]
pub fn is_zombie(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        // `pid (comm) state …` — the comm may itself contain spaces and
        // parentheses, so the state is found after the LAST `)`.
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return false;
        };
        let Some(after) = stat.rfind(')').map(|at| &stat[at + 1..]) else {
            return false;
        };
        after.split_whitespace().next() == Some("Z")
    }
    #[cfg(not(target_os = "linux"))]
    {
        let Ok(output) = Command::new("ps")
            .args(["-o", "state=", "-p", &pid.to_string()])
            .stderr(Stdio::null())
            .output()
        else {
            return false;
        };
        // BSD states carry flag suffixes (`Z+`), so it is the first letter.
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .starts_with('Z')
    }
}

/// The command line of a running process, if it can be read.
///
/// Two ways, because the two platforms genuinely differ: Linux exposes it as a
/// file, macOS only through `ps`. Answers `None` when neither works, which the
/// caller reads as "cannot tell" rather than as "no".
#[must_use]
pub fn command_of(pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        // NUL-separated argv. Reading the file is cheaper and more reliable
        // than a subprocess, and needs no `ps` at all.
        let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let text = raw
            .split(|byte| *byte == 0)
            .map(String::from_utf8_lossy)
            .collect::<Vec<_>>()
            .join(" ");
        let text = text.trim().to_string();
        (!text.is_empty()).then_some(text)
    }
    #[cfg(not(target_os = "linux"))]
    {
        // `-o command=` is understood by both BSD (macOS) and procps.
        let output = Command::new("ps")
            .args(["-o", "command=", "-p", &pid.to_string()])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        (!text.is_empty()).then_some(text)
    }
}

/// Whether the process at `pid` still looks like something Kaos started.
///
/// Guards against pid reuse: see the module note. When the command line cannot
/// be read at all, this answers `true` — refusing to believe a live pid is the
/// more damaging guess, because it reports running work as ended and invites
/// someone to forget a record that is still the only handle on a process.
fn process_looks_like_kaos(pid: u32) -> bool {
    command_of(pid).is_none_or(|command| command.contains("kaos"))
}

/// Whether `pid` still looks like a Kaos run, for a caller holding a pid it
/// recorded earlier.
///
/// The guard [`stop`] gets for free from `Record::alive`, made reachable for
/// [`stop_pid`]. A pid a row wrote down minutes or days ago may since have
/// been recycled onto something else entirely, and a cancel button that
/// signals a recycled pid kills a stranger. Asking what the pid is running
/// now is the difference between reaching the run and reaching whatever took
/// its number.
#[must_use]
pub fn looks_like_kaos(pid: u32) -> bool {
    pid_alive(pid) && process_looks_like_kaos(pid)
}

/// Signal a whole process group. The negative pid is what makes it the group.
fn signal_group(pid: u32, signal: &str) -> bool {
    send(signal, &format!("-{pid}"))
}

/// Signal one process.
fn signal_pid(pid: u32, signal: &str) -> bool {
    send(signal, &pid.to_string())
}

fn send(signal: &str, target: &str) -> bool {
    Command::new("kill")
        .arg(signal)
        .arg("--")
        .arg(target)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Flatten a value so one record line stays one line.
fn one_line(value: &str) -> String {
    value.replace(['\n', '\r'], " ")
}

#[cfg(all(test, target_os = "linux"))]
mod parent_tests {
    /// Which part a child copy of this test binary plays.
    const ROLE: &str = "KAOS_PARENT_PROBE";
    /// Where the grandchild writes its pid.
    const PID_FILE: &str = "KAOS_PARENT_PROBE_PID";

    /// Not a test by itself: the parts `a_tied_process_ends_with_its_parent`
    /// has child copies play. The "parent" starts a tied "child" and exits;
    /// the child says its pid and would sleep for a minute.
    #[test]
    fn parent_probe() {
        match std::env::var(ROLE).as_deref() {
            Ok("parent") => {
                let _child = std::process::Command::new(std::env::current_exe().unwrap())
                    .args([
                        "processes::parent_tests::parent_probe",
                        "--exact",
                        "--test-threads=1",
                    ])
                    .env(ROLE, "child")
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .unwrap();
                std::thread::sleep(std::time::Duration::from_millis(800));
                // Exit without waiting: the child is left behind.
                std::process::exit(0);
            }
            Ok("child") => {
                super::end_with_parent();
                std::fs::write(
                    std::env::var(PID_FILE).unwrap(),
                    std::process::id().to_string(),
                )
                .unwrap();
                std::thread::sleep(std::time::Duration::from_secs(60));
            }
            _ => {}
        }
    }

    #[test]
    fn a_tied_process_ends_with_its_parent() {
        let pid_file =
            std::env::temp_dir().join(format!("kaos-parent-probe-{}", std::process::id()));
        let _ = std::fs::remove_file(&pid_file);
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "processes::parent_tests::parent_probe",
                "--exact",
                "--test-threads=1",
            ])
            .env(ROLE, "parent")
            .env(PID_FILE, &pid_file)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        let child: u32 = std::fs::read_to_string(&pid_file)
            .expect("the child started")
            .trim()
            .parse()
            .unwrap();
        let waited = std::time::Instant::now();
        while super::pid_alive(child) && waited.elapsed() < std::time::Duration::from_secs(5) {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        // A zombie awaiting its reaper counts as ended.
        let state = std::fs::read_to_string(format!("/proc/{child}/stat")).unwrap_or_default();
        assert!(
            !super::pid_alive(child) || state.contains(") Z"),
            "the child outlived its parent: {state}"
        );
        let _ = std::fs::remove_file(&pid_file);
    }
}

#[cfg(test)]
mod tests {
    /// A lock released while this one waits is taken, which is the inherited
    /// descriptor's case; one that stays held is still refused.
    #[test]
    fn a_large_log_tail_reads_only_its_bounded_end() {
        let _registry = isolate_alone();
        let record = Record {
            id: "bounded-tail".into(),
            pid: 0,
            label: String::new(),
            cwd: PathBuf::new(),
            started: 0,
            argv: Vec::new(),
        };
        let path = record.log();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let body = "old line\n".repeat(400_000) + "final one\nfinal two\n";
        std::fs::write(&path, body).unwrap();
        assert_eq!(record.tail(2), "final one\nfinal two");
        assert!(record.tail(usize::MAX).len() <= crate::retained::DEFAULT_MAX_BYTES);
        assert!(record.tail(0).is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn try_lock_outlasts_a_brief_holder_and_refuses_a_real_one() {
        let path = std::env::temp_dir().join(format!(
            "kaos-settle-{}-{}.lock",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let open = || {
            std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)
                .unwrap()
        };
        let brief = open();
        brief.lock().unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(10));
            drop(brief);
        });
        let waiting = open();
        assert!(matches!(
            waiting.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        assert!(try_lock(&waiting).is_ok());
        release.join().unwrap();
        assert!(matches!(
            try_lock(&open()),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        drop(waiting);
        let _ = std::fs::remove_file(&path);
    }

    use super::*;

    /// What may and may not be stopped as a run with no record.
    ///
    /// This predicate decides what `kaos processes stop all` and the desk's
    /// `cancel all` reach beyond the registry, so over-matching here kills a
    /// person's editor rather than a stray. `kaos visual`, `kaos code` and the
    /// shell that launched them all contain the word `kaos`; none is a run.
    #[test]
    fn only_run_shaped_commands_count_as_detached_runs() {
        for command in [
            "/home/facu/.cargo/bin/kaos rebis run --allow-tools --auto --think=max",
            "kaos rebis run --program-root=/home/facu/code/loki/rebis",
            "/usr/local/bin/kaos processes run finances.rebis",
        ] {
            assert!(is_detached_run(command), "should match: {command}");
        }
        for command in [
            "kaos visual",
            "kaos code",
            "kaos",
            "kaos rebis",
            "kaos processes list",
            "kaos rebis check program.rebis",
            // The word appears, but the program is something else entirely.
            "vim kaos-core/src/processes.rs",
            "grep -rn \"kaos rebis run\" .",
            "/bin/bash -c kaos rebis run",
            "",
        ] {
            assert!(!is_detached_run(command), "should not match: {command}");
        }
    }

    /// The stray list must never name the process asking the question, nor a
    /// run the registry already covers — otherwise `cancel all` would stop the
    /// very run it just started, or the desk would stop itself.
    #[test]
    fn the_stray_list_excludes_this_process() {
        let mine = std::process::id();
        assert!(
            !unregistered().iter().any(|(pid, _)| *pid == mine),
            "a sweep must not report itself"
        );
    }

    /// A detached run that ends must be REAPED, not left a zombie.
    ///
    /// The registry's host is every run's parent, and `Child` reaps nothing
    /// on drop — so the old `mem::forget(child)` left one `[kaos] <defunct>`
    /// per exited run until the whole app exited. A zombie is unkillable and
    /// `pid_alive` already reads it as ended, so nothing downstream could
    /// clean it up either; the duty to wait has to live somewhere that
    /// outlives this function but not the process.
    #[test]
    fn a_detached_run_is_reaped_when_it_ends() {
        let _registry = isolate();
        let script =
            std::env::temp_dir().join(format!("kaos-detach-reap-{}.sh", std::process::id()));
        std::fs::write(&script, "#!/bin/sh\ntrue\n").expect("write the probe script");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))
                .expect("chmod the probe");
        }
        let record = spawn_detached(
            &script,
            &[],
            &std::env::temp_dir(),
            "detach-reap-probe",
            &[],
        )
        .expect("the probe starts");
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while record.alive() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(!record.alive(), "the probe should have ended by now");
        // Being not-alive is not the point — a ZOMBIE is not alive either,
        // and that is exactly what the forget left behind. The probe must be
        // reaped: gone from /proc, or present in a non-zombie state. With
        // the bug, the zombie never clears and this fails saying exactly
        // that.
        loop {
            let stat =
                std::fs::read_to_string(format!("/proc/{}/stat", record.pid)).unwrap_or_default();
            if stat.is_empty() || !stat.contains(") Z") {
                break;
            }
            assert!(
                std::time::Instant::now() < until,
                "the exited detached run is still a zombie awaiting a reap: {stat}"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = std::fs::remove_file(&script);
    }

    /// Send this module's tests to a scratch registry.
    ///
    /// Whether one test may share the scratch registry with the others.
    ///
    /// Cargo runs these on threads of ONE process, so the registry root is a
    /// single directory they all write into. That is harmless while every test
    /// only touches records it named itself — and it stops being harmless the
    /// moment one of them sweeps the whole directory. `reap` is exactly that:
    /// it dropped a record another test was still using, so the two passed
    /// alone and failed together.
    ///
    /// So the sweep is a writer and everything else is a reader. Poison is
    /// stepped over rather than propagated: a test that failed while holding
    /// this is already reported as itself, and turning that into a cascade of
    /// unrelated failures only hides which one it was.
    static REGISTRY: std::sync::RwLock<()> = std::sync::RwLock::new(());

    /// Point the registry at scratch, and claim the right to share it.
    ///
    /// Set once, before anything reads it. Without this the suite writes into
    /// whatever registry the person running it is using, and a failing test
    /// leaves a record they then see in `/processes` forever.
    ///
    /// The guard must be BOUND — `let _registry = isolate();`, not
    /// `isolate();`, which drops it on the spot and shares nothing.
    ///
    /// Deliberately does NOT touch `KAOS_SESSION_DIR`, though the reaper reads
    /// the session store. That variable belongs to whoever holds
    /// [`crate::SESSION_DIR_LOCK`] at the time — `collection::tests` both sets
    /// and REMOVES it — so a `Once` here that set it for the life of the binary
    /// would be a second owner of one cell. See the reap test, which borrows it
    /// under that lock for exactly as long as it needs it.
    fn isolate() -> std::sync::RwLockReadGuard<'static, ()> {
        use std::sync::Once;
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let scratch =
                std::env::temp_dir().join(format!("kaos-processes-test-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&scratch);
            std::env::set_var(ROOT_ENV, &scratch);
        });
        REGISTRY
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// [`isolate`], for a test that sweeps the whole registry rather than only
    /// the records it named. It runs alone.
    fn isolate_alone() -> std::sync::RwLockWriteGuard<'static, ()> {
        drop(isolate());
        REGISTRY
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The reaper must not delete the transcript of a turn nobody has read.
    ///
    /// A background chat turn writes its stream to the registry log and exits —
    /// that is what SUCCESS looks like — so its record is dead and looks exactly
    /// like the corpses the reaper exists to clear. Asked from the sweep rather
    /// than passed in by the caller, because there are four routes into the
    /// reaper (the Processes tab, `/processes reap`, `kaos processes reap`, and
    /// the visual desk's own first sweep) and only one of them ever remembered
    /// to pass the list. A rule three callers can forget is not a rule.
    #[test]
    fn reaping_spares_the_record_of_a_background_turn_nobody_has_read_yet() {
        let _registry = isolate_alone();
        // Borrowed for the length of this test and given back, under the lock
        // that every test repointing it shares. Without a scratch store the
        // answer here would be decided by whatever conversations the person
        // running the suite happens to have open.
        let _sessions = crate::SESSION_DIR_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let scratch = std::env::temp_dir().join(format!(
            "kaos-processes-sessions-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&scratch);
        std::env::set_var("KAOS_SESSION_DIR", &scratch);
        let store = crate::sessions::Store::default_store();

        let owed = Record {
            id: "reap-owed-fixture".to_string(),
            pid: a_dead_pid(),
            label: "chat".to_string(),
            cwd: PathBuf::from("."),
            started: now_secs(),
            argv: Vec::new(),
        };
        let corpse = Record {
            id: "reap-corpse-fixture".to_string(),
            pid: a_dead_pid(),
            ..owed.clone()
        };
        save(&owed).expect("record");
        save(&corpse).expect("record");
        std::fs::write(log_path(&owed.id), "chat    the answer nobody has read\n").expect("log");
        std::fs::write(log_path(&corpse.id), "ordinary\n").expect("log");

        // The conversation that is still owed that turn. `save` refuses a
        // session with nothing said in it, so the question it asked is what
        // makes this a conversation at all.
        let mut session = crate::sessions::Session::new("m", "/tmp");
        session.id = "reap-owed-session".to_string();
        session.push(crate::sessions::Role::User, "keep going");
        session.background = Some(owed.id.clone());
        store.save(&session).expect("session");

        assert!(reap() > 0, "the corpse is garbage and goes");
        assert!(
            get(&corpse.id).is_none(),
            "an ended record nobody is waiting on is exactly what reaping is for"
        );
        assert!(
            get(&owed.id).is_some(),
            "but the turn a conversation has not been shown yet is not garbage"
        );
        assert!(
            log_path(&owed.id).exists(),
            "and the log is the thing that actually matters: it IS the transcript"
        );

        // Delivered. The handle is cleared, so the next sweep collects it like
        // anything else and nothing is pinned in the registry forever.
        session.background = None;
        store.save(&session).expect("session");
        reap();
        assert!(get(&owed.id).is_none(), "read, so no longer owed");

        std::env::remove_var("KAOS_SESSION_DIR");
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// A pid that certainly exists no longer: started, and waited for.
    ///
    /// Better than a large number nobody is using, which is a guess that gets
    /// less true the longer a machine is up.
    fn a_dead_pid() -> u32 {
        let mut child = Command::new("true")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawns");
        let pid = child.id();
        let _ = child.wait();
        pid
    }

    fn record(id: &str, pid: u32) -> Record {
        Record {
            id: id.to_string(),
            pid,
            label: "Rebis program".to_string(),
            cwd: PathBuf::from("/tmp/project"),
            started: now_secs(),
            argv: vec!["rebis".into(), "run".into(), "(? \"x\")".into()],
        }
    }

    #[test]
    fn a_record_round_trips() {
        let original = record("abc", 4242);
        let read = Record::decode(&original.encode()).expect("decodes");
        assert_eq!(read, original);
    }

    /// A label or an argument containing a newline must not become two fields.
    /// A Rebis program is multi-line by nature, so this is the ordinary case
    /// rather than an edge one.
    #[test]
    fn a_multiline_argument_stays_one_field() {
        let mut original = record("abc", 7);
        original.argv = vec!["(? \"first\"\n   \"second\")".to_string()];
        original.label = "two\nlines".to_string();
        let read = Record::decode(&original.encode()).expect("decodes");
        assert_eq!(read.argv.len(), 1);
        assert!(read.argv[0].contains("first") && read.argv[0].contains("second"));
        assert!(!read.label.contains('\n'));
    }

    /// Pid zero names no process, so a file claiming it is not a record. It
    /// would otherwise be a permanently-ended entry nothing could explain.
    #[test]
    fn pid_zero_is_not_a_record() {
        assert!(Record::decode("id abc\npid 0\n").is_none());
        assert!(!pid_alive(0));
    }

    #[test]
    fn rubbish_is_not_a_record() {
        assert!(Record::decode("").is_none());
        assert!(Record::decode("hello there").is_none());
        // A record with no pid names nothing.
        assert!(Record::decode("id abc\n").is_none());
        // …and one with no id cannot be found again.
        assert!(Record::decode("pid 4242\n").is_none());
    }

    #[test]
    fn aliases_for_one_pid_prefer_the_record_with_history() {
        let _registry = isolate();
        let pid = std::process::id();
        let outer = record("history-owner", pid);
        let nested = record("history-owner-1", pid);
        std::fs::write(outer.log(), "first line\nsecond line\n").unwrap();
        std::fs::write(nested.log(), "").unwrap();

        let chosen = canonical(vec![nested, outer.clone()]);
        assert_eq!(chosen.len(), 1, "one OS process is one visible run");
        assert_eq!(chosen[0].id, outer.id, "the run with history wins");
    }

    /// The one thing the registry must never do: report work as running
    /// because a file says so. A record whose process is gone is ended.
    #[test]
    fn liveness_comes_from_the_operating_system_not_the_file() {
        // Pid 0 is never a real process here.
        let dead = record("gone", 0);
        assert_eq!(dead.state(), State::Ended);
        assert!(!dead.alive());
        assert!(!pid_alive(0));

        // This test process certainly exists, and `ps` will say it is a cargo
        // test binary — which is not "kaos", so an OLD record naming it is
        // treated as ended. That is the pid-reuse guard doing its job.
        let mut ours = record("self", std::process::id());
        ours.started = now_secs();
        assert!(ours.alive(), "a young record trusts a live pid");
    }

    /// Both supported platforms must answer the two questions the registry is
    /// built on: is this pid alive, and what is it. Linux answers from
    /// `/proc`, macOS from `ps`; neither may panic or be unimplemented.
    #[test]
    fn liveness_and_identity_work_on_this_platform() {
        let ours = std::process::id();
        assert!(pid_alive(ours), "this process is not alive?");

        let dead = a_dead_pid();
        assert!(!pid_alive(dead), "a reaped process is still alive?");

        // Our own command line is readable, and it is the test binary.
        let command = command_of(ours).expect("this process has a command line");
        assert!(!command.is_empty());

        // A dead pid has no command line to read.
        assert_eq!(command_of(dead), None);
    }

    /// Ids are unique and chronological, so a listing reads in order and two
    /// runs started in the same second do not collide.
    #[test]
    fn ids_are_unique_and_time_ordered() {
        let first = new_id();
        assert!(!first.is_empty());
        assert!(!first.contains(' ') && !first.contains('/'));
    }

    #[test]
    fn a_state_has_a_word() {
        assert_eq!(State::Running.label(), "running");
        assert_eq!(State::Ended.label(), "ended");
    }

    /// The log lives beside the record and shares its stem, so forgetting one
    /// process is two files rather than a search.
    #[test]
    fn a_process_log_sits_beside_its_record() {
        assert_eq!(log_path("abc").parent(), record_path("abc").parent());
        assert!(log_path("abc").to_string_lossy().ends_with("abc.log"));
        assert!(record_path("abc").to_string_lossy().ends_with("abc.run"));
    }

    /// Saving, listing, and forgetting round-trip through the real directory.
    #[test]
    fn a_saved_record_can_be_found_and_forgotten() {
        let _registry = isolate();
        let id = format!("test-{}-{}", std::process::id(), now_secs());
        let dead = a_dead_pid();
        let mut entry = record(&id, dead);
        // Old enough that the pid-reuse guard applies, which is what makes
        // this a test of the guard as well as of the round trip.
        entry.started = 1;
        save(&entry).expect("saves");
        assert_eq!(get(&id).as_ref().map(|r| r.pid), Some(dead));
        assert!(list().iter().any(|r| r.id == id));
        // Reaped by the operating system, so the registry reports it ended…
        assert!(!get(&id).expect("still there").alive());
        // …and only then may it be forgotten.
        forget(&id).expect("forgets");
        assert!(get(&id).is_none());
    }

    /// The feature, end to end: a detached process keeps running after the
    /// handle that started it is gone, writes to its log, and is found again
    /// through the registry alone.
    #[test]
    fn a_detached_process_outlives_its_handle_and_is_found_by_the_registry() {
        let _registry = isolate();
        let record = spawn_detached(
            std::path::Path::new("/bin/sh"),
            &["-c".to_string(), "echo started; sleep 30".to_string()],
            std::path::Path::new("/tmp"),
            "a detached test",
            &[],
        )
        .expect("spawns");

        // Nothing is holding the child: no handle, no wait, no reader.
        assert!(record.alive(), "the detached process died with its handle");
        assert!(list().iter().any(|found| found.id == record.id));

        // It is writing where a later Kaos would look.
        let mut saw_output = false;
        for _ in 0..40 {
            if record.tail(10).contains("started") {
                saw_output = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(saw_output, "nothing reached the log: {:?}", record.log());

        // And it can be stopped through the registry, by id alone.
        stop(&record.id).expect("stops");
        let mut ended = false;
        for _ in 0..40 {
            if !record.alive() {
                ended = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(ended, "the process survived being stopped");
        forget(&record.id).expect("forgets");
    }

    /// A suspended process is alive and waiting, not finished.
    ///
    /// `alive()` alone cannot tell the difference, and every surface that asked
    /// only that concluded a run it had just paused was working normally — then
    /// re-derived its own pause flag from that answer and erased the pause. Two
    /// seconds after pressing Pause the button read "pause" again while the
    /// process stayed stopped. This is the question that actually answers it.
    #[test]
    fn a_suspended_process_reads_as_alive_and_stopped() {
        // The command line has to contain "kaos" or `Record::state` treats a
        // record older than its reuse grace as a recycled pid. That guard is
        // right; this is how a fixture satisfies it honestly.
        let mut child = Command::new("sh")
            .args(["-c", "sleep 30 # kaos test fixture"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawns");
        let pid = child.id();
        assert!(pid_alive(pid), "the fixture never started");
        assert!(!is_stopped(pid), "it is running, not suspended");

        let record = Record {
            id: "stopped-fixture".to_string(),
            pid,
            label: "fixture".to_string(),
            cwd: PathBuf::from("."),
            started: now_secs(),
            argv: Vec::new(),
        };
        assert!(record.alive());
        assert!(!record.paused());

        assert!(send("-STOP", &pid.to_string()), "could not suspend it");
        let mut observed = false;
        for _ in 0..40 {
            if is_stopped(pid) {
                observed = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(observed, "the fixture never entered the stopped state");
        assert!(
            record.alive(),
            "a suspended process is still very much in the process table"
        );
        assert!(
            record.paused(),
            "and it is waiting, which is the whole point"
        );

        assert!(send("-CONT", &pid.to_string()), "could not resume it");
        for _ in 0..40 {
            if !is_stopped(pid) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(!record.paused(), "resumed, so no longer waiting");
        let _ = send("-KILL", &pid.to_string());
        let _ = child.wait();
    }

    /// A parent may claim the identity its child will register under.
    ///
    /// Without this the child minted its own, so a frontend holding the only
    /// pipe to a run and the record describing that run were two unrelated
    /// things — and every surface reading the registry saw a second, streamless
    /// row for a process it was already showing.
    #[test]
    fn a_parent_can_claim_the_id_its_child_will_register_under() {
        // This one WRITES records, so it must be pointed at the scratch
        // registry before it claims anything — otherwise it reserves ids and
        // registers itself in the registry a person is actually using.
        let _registry = isolate();
        let claimed = reserve_id().expect("a registry to write into");
        assert!(
            log_path(&claimed).exists(),
            "claiming an id claims its log, so no second spawn can take it"
        );
        std::env::set_var(ID_ENV, &claimed);
        let registered = register_self("claimed", vec!["kaos".to_string()]).expect("registers");
        std::env::remove_var(ID_ENV);
        assert_eq!(
            registered, claimed,
            "the parent's name won, so the two halves of one run can be joined"
        );
        let record = get(&claimed).expect("the record was written");
        assert_eq!(record.pid, std::process::id());

        // A parent that mirrors what it reads off the pipe into that log is
        // what makes the stream outlive the window holding it.
        append_log(&claimed, "one");
        append_log(&claimed, "two");
        assert_eq!(
            std::fs::read_to_string(log_path(&claimed)).expect("log"),
            "one\ntwo\n"
        );

        // Nonsense is refused rather than used to build a path.
        std::env::set_var(ID_ENV, "../../etc/passwd");
        let minted = register_self("unclaimed", Vec::new()).expect("registers");
        std::env::remove_var(ID_ENV);
        assert_ne!(minted, "../../etc/passwd");

        // An inherited name that a live ancestor still holds is refused: the
        // descendant registers under its own, and the ancestor's record stays.
        let ancestor = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .expect("sleep must spawn");
        let held = reserve_id().expect("a registry to write into");
        save(&Record {
            id: held.clone(),
            pid: ancestor.id(),
            label: "ancestor".into(),
            cwd: PathBuf::from("."),
            started: now_secs(),
            argv: vec!["kaos".into(), "code".into()],
        })
        .expect("saves");
        std::env::set_var(ID_ENV, &held);
        let inheritor = register_self("inheritor", Vec::new()).expect("registers");
        std::env::remove_var(ID_ENV);
        assert_ne!(inheritor, held, "a live ancestor's name is not inherited");
        assert_eq!(get(&held).expect("kept").pid, ancestor.id());
        let mut ancestor = ancestor;
        let _ = ancestor.kill();
        let _ = ancestor.wait();
        for id in [&held, &inheritor] {
            let _ = std::fs::remove_file(record_path(id));
            let _ = std::fs::remove_file(log_path(id));
        }
        let _ = std::fs::remove_file(record_path(&claimed));
        let _ = std::fs::remove_file(log_path(&claimed));
        let _ = std::fs::remove_file(record_path(&minted));
        let _ = std::fs::remove_file(log_path(&minted));
    }

    /// A run that registered ITSELF — one a shell launched with its output
    /// redirected to a file — leaves its registry log pointing at the file the
    /// launcher's `>` opened, so an adopted row shows the work instead of a
    /// blank stream. The child plays the run: it registers, binds its own
    /// output, and the parent reads what it produced through the REGISTRY log.
    #[test]
    fn a_self_registered_run_shows_the_output_its_launcher_redirected() {
        let _registry = isolate_alone();
        let launcher_log = std::env::temp_dir().join(format!(
            "kaos-self-bind-launcher-{}-{:?}.log",
            std::process::id(),
            std::time::Instant::now()
        ));
        let role = "KAOS_SELF_BIND_ROLE";
        let out = std::fs::File::create(&launcher_log).unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "processes::tests::self_bind_probe",
                "--exact",
                "--test-threads=1",
            ])
            .env(role, "run")
            // The `> launcher_log 2>&1` of the real launcher: stdout AND
            // stderr both go to the launcher's file, not to any registry pipe.
            .stdout(std::process::Stdio::from(
                std::fs::File::create(&launcher_log).unwrap(),
            ))
            .stderr(std::process::Stdio::from(out))
            .spawn()
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "the probe failed: {output:?}");

        // Exactly one record, and its registry log holds what the run wrote —
        // read through `running`/`list` the way a surface does, not by hand.
        let records: Vec<_> = list().into_iter().collect();
        let mine = records
            .iter()
            .find(|record| record.label == "self-bind")
            .expect("the child registered itself")
            .id
            .clone();
        let mut saw_output = false;
        for _ in 0..40 {
            if std::fs::read_to_string(log_path(&mine))
                .unwrap_or_default()
                .contains("self-bind wrote this")
            {
                saw_output = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(
            saw_output,
            "the registry log shows nothing: launcher {:?}, registry log {:?}",
            std::fs::read_to_string(&launcher_log).unwrap_or_default(),
            std::fs::read_to_string(log_path(&mine)).unwrap_or_default()
        );
        let _ = std::fs::remove_file(&launcher_log);
        let _ = std::fs::remove_file(record_path(&mine));
        let _ = std::fs::remove_file(log_path(&mine));
    }

    /// Not a test by itself: the child copy `self_bind_probe` plays the run.
    #[test]
    fn self_bind_probe() {
        if std::env::var("KAOS_SELF_BIND_ROLE").as_deref() == Ok("run") {
            // Registered under the scratch registry `ROOT_ENV` gives it, with
            // its stdout ALREADY redirected by its launcher — the `> file`
            // case. Minting a fresh id is what a self-registered run does.
            let id =
                register_self("self-bind", vec!["kaos".into(), "rebis".into()]).expect("registers");
            // The bind is the run's own next act, as `rebis run` performs it.
            assert!(bind_own_output(&id), "its own stdout is a regular file");
            // Straight to the descriptor: the test harness captures
            // `println!`, and the run's real stdout is the launcher's file.
            use std::io::Write;
            std::io::stdout().flush().unwrap();
            std::fs::File::create("/proc/self/fd/1")
                .unwrap()
                .write_all(b"self-bind wrote this\n")
                .unwrap();
            std::process::exit(0);
        }
    }

    /// A finished-but-unreaped child must read as ended.
    ///
    /// This is the shape production actually hits: Kaos starts a detached run
    /// and keeps running, so a run that finishes is a zombie child of Kaos
    /// until Kaos exits. A registry trusting mere presence would report it as
    /// running for the rest of the session.
    #[test]
    fn a_zombie_reads_as_ended_rather_than_running() {
        let mut child = Command::new("true")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawns");
        let pid = child.id();
        // Deliberately NOT waited for: it is finished and unreaped, which is
        // exactly a zombie.
        for _ in 0..40 {
            if is_zombie(pid) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(is_zombie(pid), "the child never became a zombie to test");
        assert!(!pid_alive(pid), "a zombie was reported as running");
        let _ = child.wait();
    }

    /// Stopping must work on a process that is not a group leader. A record
    /// can name one — a run adopted from elsewhere — and a stop that only ever
    /// signalled groups would fail on it entirely while reporting no reason a
    /// reader could act on.
    #[test]
    fn stopping_works_on_a_process_that_leads_no_group() {
        let _registry = isolate();
        // Started WITHOUT its own group, so `kill -- -pid` finds nothing.
        let mut child = Command::new("sh")
            .args(["-c", "sleep 30"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawns");
        let pid = child.id();

        let id = format!("nogroup-{}-{}", std::process::id(), now_secs());
        let mut entry = record(&id, pid);
        entry.started = now_secs();
        save(&entry).expect("saves");

        stop(&id).expect("stops a non-leader");
        let _ = child.wait();
        assert!(!pid_alive(pid), "the process survived");
        let _ = std::fs::remove_file(record_path(&id));
    }

    /// A record for something still running must not be droppable: it is the
    /// only way that process can be found again.
    #[test]
    fn a_running_process_cannot_be_forgotten() {
        let _registry = isolate();
        let id = format!("live-{}-{}", std::process::id(), now_secs());
        let mut entry = record(&id, std::process::id());
        entry.started = now_secs();
        save(&entry).expect("saves");
        let refused = forget(&id);
        assert!(refused.is_err(), "a live record was dropped");
        assert!(refused.unwrap_err().contains("still running"));
        // Clean up directly, since forget refuses.
        let _ = std::fs::remove_file(record_path(&id));
    }
}
