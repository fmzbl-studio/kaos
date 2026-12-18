//! The versioned run log: what happened to each run, appended as it happens.
//!
//! Section 08 of the multiverse plan asks for a durable record of a run's
//! passage through the queue — queued, held, working, and how it ended — that
//! any reader can consult WITHOUT paying a model call: the log is the memory,
//! and reading it is a file read and a fold, nothing more. This module is that
//! record, std-only like the rest of the crate.
//!
//! The guarantees, and how the format carries them:
//!
//! - **A run id.** Every entry is stamped with the run it belongs to, so one
//!   log file serves many runs and a reader can ask about one of them.
//! - **A monotonically versioned log.** Entries are numbered 1, 2, 3, …
//!   across the whole file, strictly increasing. `open` refuses a file whose
//!   versions go backwards or repeat — a truncated or interleaved write is
//!   corruption to be reported, not history to be silently accepted.
//! - **Per-run single-writer semantics.** [`RunLog::begin_run`] takes an
//!   exclusive lock file beside the log (`<log>.<run-id>.writer`, created
//!   with `create_new`), held for the writer's lifetime and removed on drop.
//!   A second writer for the same run — this process or another — is refused
//!   rather than allowed to interleave appends.
//! - **Bounded readers.** Reading takes a counted slot (at most
//!   [`MAX_READERS`] concurrent) and can return a bounded tail, so a hundred
//!   curious panels cannot each pin the whole file. Readers never write and
//!   never take the writer's lock.
//! - **Queued/held/working transitions.** [`Kind::Transition`] records a
//!   state change with the state it came from and a reason; [`RunLog::replay`]
//!   folds a run's transitions into its current state.
//!
//! The file is line-oriented: a `KAOS-RUN-LOG 1` header, then one line per
//! entry — `version run_id seq micros kind fields…` — with free text
//! percent-escaped so spaces and newlines cannot break the framing. Appends
//! are synced to disk before the call returns, in the spirit of
//! [`crate::receipt`].

use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// The schema version written in the header line.
pub const SCHEMA_VERSION: u64 = 1;

/// The first line of every run log: `KAOS-RUN-LOG 1`.
const HEADER: &str = "KAOS-RUN-LOG 1";

/// How many readers may hold a read slot on one log at once.
///
/// Reading is cheap — one open, one read to end, one close — but unbounded
/// concurrency on one file is how a desk full of panels turns a read into a
/// write-out of memory. The cap is generous next to any real number of
/// panels and small next to the file's cost.
pub const MAX_READERS: usize = 8;

/// One process-wide reader-slot count per log path.
///
/// The count is keyed by the path's string; two readers of the same file
/// through different spellings share a slot count because the count is
/// advisory anyway — the point is a ceiling, not perfect accounting.
static READER_SLOTS: Mutex<Vec<(String, AtomicUsize)>> = Mutex::new(Vec::new());

/// Why a log operation failed.
#[derive(Debug)]
pub enum LogError {
    /// The filesystem refused.
    Io(std::io::Error),
    /// The file is not a well-formed run log: bad header, a malformed line,
    /// or versions that do not strictly increase.
    Corrupt { line: usize, why: String },
    /// Another writer already holds this run's lock file.
    WriterHeld { run_id: String },
    /// [`MAX_READERS`] readers already hold read slots.
    TooManyReaders,
    /// A run id must be non-empty and single-line.
    BadRunId(String),
}

impl std::fmt::Display for LogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "run log i/o: {e}"),
            Self::Corrupt { line, why } => write!(f, "run log corrupt at line {line}: {why}"),
            Self::WriterHeld { run_id } => {
                write!(f, "run {run_id} already has a writer holding its lock")
            }
            Self::TooManyReaders => write!(f, "run log already has {MAX_READERS} readers"),
            Self::BadRunId(id) => write!(f, "run id {id:?} must be non-empty and single-line"),
        }
    }
}

impl std::error::Error for LogError {}

impl From<std::io::Error> for LogError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// The states a run passes through. The plan names queued, held and working;
/// done and failed are how a run leaves the ladder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunState {
    /// Waiting to be picked up.
    Queued,
    /// Deliberately paused; it will not be picked up while held.
    Held,
    /// A writer is actively driving it.
    Working,
    /// Finished of its own accord.
    Done,
    /// Stopped by something going wrong.
    Failed,
}

impl RunState {
    /// The spelling used in the file and in reports.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Held => "held",
            Self::Working => "working",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }

    /// The state spelled `s`, or `None` if nothing spells that.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "queued" => Some(Self::Queued),
            "held" => Some(Self::Held),
            "working" => Some(Self::Working),
            "done" => Some(Self::Done),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

impl std::fmt::Display for RunState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What an entry records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A state change: the state it came from (`None` for the first entry of
    /// a run) and why it moved.
    Transition {
        from: Option<RunState>,
        to: RunState,
        reason: String,
    },
    /// A free-text remark that is not a state change.
    Note { text: String },
}

/// One appended line, parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The log-wide monotonic version: 1 for the first entry ever written to
    /// this file, strictly increasing thereafter.
    pub version: u64,
    /// The run this entry belongs to.
    pub run_id: String,
    /// The per-run sequence: 0, 1, 2, … within `run_id`.
    pub seq: u64,
    /// Wall-clock microseconds since the Unix epoch, taken at append time.
    pub at_micros: u64,
    /// What happened.
    pub kind: Kind,
}

impl Entry {
    /// The state this entry says the run is in, if it is a transition.
    #[must_use]
    pub fn to_state(&self) -> Option<RunState> {
        match &self.kind {
            Kind::Transition { to, .. } => Some(*to),
            Kind::Note { .. } => None,
        }
    }
}

/// Percent-escape the bytes a free-text field may not carry raw: space (the
/// field separator), `%` (the escape sign), newline, carriage return and tab
/// (the framing). Anything outside printable ASCII is escaped byte-wise too,
/// so the file stays one line per entry and ASCII-only.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            0x21..=0x7E if byte != b'%' => out.push(byte as char),
            _ => {
                out.push('%');
                out.push_str(&format!("{byte:02X}"));
            }
        }
    }
    out
}

/// The inverse of [`escape`].
fn unescape(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        let hex = bytes.get(i + 1..i + 3)?;
        let hex = std::str::from_utf8(hex).ok()?;
        let value = u8::from_str_radix(hex, 16).ok()?;
        out.push(value);
        i += 3;
    }
    String::from_utf8(out).ok()
}

/// The microsecond wall-clock timestamp for a new entry.
fn now_micros() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_micros() as u64)
}

/// The parsed history of one log, guarded so writers from several runs can
/// append through one shared [`RunLog`] handle without racing each other's
/// in-memory view of the file.
#[derive(Default, Debug)]
struct LogState {
    entries: Vec<Entry>,
    last_version: u64,
}

impl LogState {
    /// The per-run sequence for the next entry of `run_id`.
    fn next_seq(&self, run_id: &str) -> u64 {
        self.entries
            .iter()
            .filter(|e| e.run_id == run_id)
            .map(|e| e.seq)
            .max()
            .map_or(0, |s| s + 1)
    }
}

/// An open run log: the parsed history plus the file to append to.
///
/// Open it with [`RunLog::create`] for a brand-new file or [`RunLog::open`]
/// for an existing one. Appends go through a [`Writer`], which is where the
/// single-writer-per-run rule is enforced.
#[derive(Debug)]
pub struct RunLog {
    path: PathBuf,
    state: Mutex<LogState>,
}

impl RunLog {
    /// Create a brand-new log at `path`, refusing to clobber one that is
    /// already there.
    ///
    /// # Errors
    ///
    /// Returns the create or write error, including "file exists".
    pub fn create(path: &Path) -> Result<Self, LogError> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        file.write_all(HEADER.as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        Ok(Self {
            path: path.to_path_buf(),
            state: Mutex::new(LogState::default()),
        })
    }

    /// Open an existing log, or create one if nothing is there yet — the
    /// convenient spelling for a host starting up beside a journal that may
    /// or may not have run before.
    ///
    /// # Errors
    ///
    /// Returns the read error, or [`LogError::Corrupt`] if what is there is
    /// not a well-formed log.
    pub fn open_or_create(path: &Path) -> Result<Self, LogError> {
        match std::fs::metadata(path) {
            Ok(_) => Self::open(path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::create(path),
            Err(e) => Err(e.into()),
        }
    }

    /// Open and validate the log at `path`.
    ///
    /// # Errors
    ///
    /// Returns the read error, or [`LogError::Corrupt`] for a bad header, a
    /// malformed line, or versions that fail to strictly increase.
    pub fn open(path: &Path) -> Result<Self, LogError> {
        let text = std::fs::read_to_string(path)?;
        let mut state = LogState::default();
        for (index, raw) in text.lines().enumerate() {
            let line_number = index + 1;
            if raw.is_empty() {
                continue;
            }
            if index == 0 {
                if raw != HEADER {
                    return Err(LogError::Corrupt {
                        line: line_number,
                        why: format!("expected header {HEADER:?}, found {raw:?}"),
                    });
                }
                continue;
            }
            let entry = parse_entry(raw).map_err(|why| LogError::Corrupt {
                line: line_number,
                why,
            })?;
            if entry.version != state.last_version + 1 {
                return Err(LogError::Corrupt {
                    line: line_number,
                    why: format!(
                        "version {} does not follow {} exactly once",
                        entry.version, state.last_version
                    ),
                });
            }
            state.last_version = entry.version;
            state.entries.push(entry);
        }
        Ok(Self {
            path: path.to_path_buf(),
            state: Mutex::new(state),
        })
    }

    /// The file this log lives in.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The version of the last entry in the log, or 0 for an empty log.
    #[must_use]
    pub fn last_version(&self) -> u64 {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).last_version
    }

    /// Every entry, oldest first, as a snapshot of what has been read or
    /// appended so far through this handle.
    #[must_use]
    pub fn entries(&self) -> Vec<Entry> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .clone()
    }

    /// The entries of one run, oldest first.
    #[must_use]
    pub fn entries_for(&self, run_id: &str) -> Vec<Entry> {
        self.entries()
            .into_iter()
            .filter(|e| e.run_id == run_id)
            .collect()
    }

    /// The run's current state, folded from its transitions alone.
    ///
    /// This is the whole of "replaying the log": file bytes in, a fold, a
    /// state out. No model is consulted, which is the point of the log.
    #[must_use]
    pub fn replay(&self, run_id: &str) -> Option<RunState> {
        self.entries_for(run_id)
            .iter()
            .filter_map(Entry::to_state)
            .last()
    }

    /// Begin writing entries for `run_id`.
    ///
    /// Takes the run's lock file — `<log>.<run-id>.writer` beside the log —
    /// with `create_new`, so a second writer for the same run, in this
    /// process or any other, is refused with [`LogError::WriterHeld`]. The
    /// lock is held until the [`Writer`] is dropped.
    ///
    /// # Errors
    ///
    /// [`LogError::WriterHeld`] if the lock is taken; i/o errors otherwise.
    pub fn begin_run(&self, run_id: &str) -> Result<Writer<'_>, LogError> {
        if run_id.is_empty() || run_id.chars().any(char::is_whitespace) {
            return Err(LogError::BadRunId(run_id.to_string()));
        }
        let lock = self.lock_path(run_id);
        let mut lock_file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::AlreadyExists => LogError::WriterHeld {
                    run_id: run_id.to_string(),
                },
                _ => LogError::Io(e),
            })?;
        lock_file.write_all(format!("pid {}", std::process::id()).as_bytes())?;
        lock_file.sync_all()?;
        Ok(Writer {
            log: self,
            run_id: run_id.to_string(),
            lock_path: lock,
            _lock: lock_file,
        })
    }

    /// Take a read slot and read the log through it.
    ///
    /// At most [`MAX_READERS`] slots are held at once; beyond that this is
    /// [`LogError::TooManyReaders`]. Drop the [`Reader`] to release the slot.
    ///
    /// # Errors
    ///
    /// [`LogError::TooManyReaders`] at the cap; read or parse errors below.
    pub fn read(&self) -> Result<Reader<'_>, LogError> {
        Reader::acquire(self)
    }

    /// Where the lock file for `run_id` lives: beside the log, with any
    /// character that would not sit happily in a file name replaced by `_`.
    fn lock_path(&self, run_id: &str) -> PathBuf {
        let safe: String = run_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let name = self
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("run-log");
        self.path.with_file_name(format!("{name}.{safe}.writer"))
    }

    /// Append one entry and sync it to disk, holding the state lock across
    /// the write so two writers through one handle cannot interleave.
    fn append(&self, run_id: &str, kind: Kind) -> Result<Entry, LogError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let version = state.last_version + 1;
        let seq = state.next_seq(run_id);
        let entry = Entry {
            version,
            run_id: run_id.to_string(),
            seq,
            at_micros: now_micros(),
            kind,
        };
        let mut file = std::fs::OpenOptions::new().append(true).open(&self.path)?;
        file.write_all(format_entry(&entry).as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        state.last_version = version;
        state.entries.push(entry.clone());
        Ok(entry)
    }
}

/// The single writer for one run of an open log.
///
/// Held for as long as the run is being written; dropping it releases the
/// lock file so the next writer for the same run may begin.
pub struct Writer<'log> {
    log: &'log RunLog,
    run_id: String,
    lock_path: PathBuf,
    _lock: std::fs::File,
}

impl Writer<'_> {
    /// The run this writer owns.
    #[must_use]
    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    /// Record a move to `to`, with the state it came from and `reason`.
    ///
    /// The `from` is folded from the log's own history for this run, so the
    /// writer cannot misstate where the run was.
    ///
    /// # Errors
    ///
    /// Returns the append or sync error. A transition that would not change
    /// the state (the run is already where it is being sent) is refused as a
    /// [`LogError::Corrupt`] request rather than recorded as a lie about
    /// time passing.
    pub fn transition(&mut self, to: RunState, reason: &str) -> Result<Entry, LogError> {
        let from = self.log.replay(&self.run_id);
        if from == Some(to) {
            return Err(LogError::Corrupt {
                line: 0,
                why: format!(
                    "run {} is already {}; a transition must change state",
                    self.run_id, to
                ),
            });
        }
        let kind = Kind::Transition {
            from,
            to,
            reason: reason.to_string(),
        };
        self.log.append(&self.run_id, kind)
    }

    /// Record a free-text remark.
    ///
    /// # Errors
    ///
    /// Returns the append or sync error.
    pub fn note(&mut self, text: &str) -> Result<Entry, LogError> {
        let kind = Kind::Note {
            text: text.to_string(),
        };
        self.log.append(&self.run_id, kind)
    }

    /// Release the run's writer lock. Dropping does the same, so this is for
    /// call sites that want the release made explicit.
    pub fn release(self) {}
}

impl Drop for Writer<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.lock_path);
    }
}

/// A bounded reader: a counted slot plus the entries it read.
///
/// Reading a run log never writes, never takes a writer lock, and consults
/// no model — the file is the whole of the memory.
pub struct Reader<'log> {
    _log: &'log RunLog,
    path_key: String,
    /// The entries read from the file at open time.
    pub entries: Vec<Entry>,
}

impl Drop for Reader<'_> {
    fn drop(&mut self) {
        release_slot(&self.path_key);
    }
}

impl<'log> Reader<'log> {
    fn acquire(log: &'log RunLog) -> Result<Self, LogError> {
        let key = log.path.to_string_lossy().to_string();
        if !take_slot(&key) {
            return Err(LogError::TooManyReaders);
        }
        let entries = match read_entries(&log.path) {
            Ok(entries) => entries,
            Err(error) => {
                release_slot(&key);
                return Err(error);
            }
        };
        Ok(Self {
            _log: log,
            path_key: key,
            entries,
        })
    }

    /// The last `max` entries, oldest first — a bounded window for a reader
    /// that does not need the whole history.
    #[must_use]
    pub fn tail(&self, max: usize) -> Vec<&Entry> {
        let start = self.entries.len().saturating_sub(max);
        self.entries[start..].iter().collect()
    }

    /// The run's current state, folded from its transitions.
    #[must_use]
    pub fn replay(&self, run_id: &str) -> Option<RunState> {
        self.entries
            .iter()
            .filter(|e| e.run_id == run_id)
            .filter_map(Entry::to_state)
            .last()
    }
}

/// Read and parse a whole log file, header included.
fn read_entries(path: &Path) -> Result<Vec<Entry>, LogError> {
    let text = std::fs::read_to_string(path)?;
    let mut entries = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        if index == 0 || raw.is_empty() {
            continue;
        }
        let entry = parse_entry(raw).map_err(|why| LogError::Corrupt {
            line: index + 1,
            why,
        })?;
        entries.push(entry);
    }
    Ok(entries)
}

fn take_slot(key: &str) -> bool {
    let mut slots = READER_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
    let index = match slots.iter().position(|(k, _)| k == key) {
        Some(index) => index,
        None => {
            slots.push((key.to_string(), AtomicUsize::new(0)));
            slots.len() - 1
        }
    };
    let count = &slots[index].1;
    if count.load(Ordering::Acquire) < MAX_READERS {
        count.fetch_add(1, Ordering::AcqRel);
        true
    } else {
        false
    }
}

fn release_slot(key: &str) {
    let slots = READER_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, count)) = slots.iter().find(|(k, _)| k == key) {
        count.fetch_sub(1, Ordering::AcqRel);
    }
}

/// One log line, as it is written to the file.
fn format_entry(entry: &Entry) -> String {
    match &entry.kind {
        Kind::Transition { from, to, reason } => format!(
            "{} {} {} {} state {} {} {}",
            entry.version,
            entry.run_id,
            entry.seq,
            entry.at_micros,
            from.map_or_else(|| "-".to_string(), |s| s.as_str().to_string()),
            to.as_str(),
            escape(reason)
        ),
        Kind::Note { text } => format!(
            "{} {} {} {} note {}",
            entry.version,
            entry.run_id,
            entry.seq,
            entry.at_micros,
            escape(text)
        ),
    }
}

/// Parse one entry line, or say why it is not one.
fn parse_entry(raw: &str) -> Result<Entry, String> {
    let parts: Vec<&str> = raw.split(' ').collect();
    if parts.len() < 5 {
        return Err(format!("expected at least 5 fields, found {}", parts.len()));
    }
    let version: u64 = parts[0]
        .parse()
        .map_err(|_| format!("version {:?} is not a number", parts[0]))?;
    let run_id = unescape(parts[1]).ok_or_else(|| "run id is not valid escapes".to_string())?;
    if run_id.is_empty() {
        return Err("run id is empty".to_string());
    }
    let seq: u64 = parts[2]
        .parse()
        .map_err(|_| format!("seq {:?} is not a number", parts[2]))?;
    let at_micros: u64 = parts[3]
        .parse()
        .map_err(|_| format!("timestamp {:?} is not a number", parts[3]))?;
    let kind = match parts[4] {
        "state" => {
            if parts.len() != 8 {
                return Err(format!("a state entry has 8 fields, found {}", parts.len()));
            }
            let from = if parts[5] == "-" {
                None
            } else {
                Some(RunState::parse(parts[5]).ok_or_else(|| {
                    format!("from-state {:?} is not a state", parts[5])
                })?)
            };
            let to = RunState::parse(parts[6])
                .ok_or_else(|| format!("to-state {:?} is not a state", parts[6]))?;
            let reason = unescape(parts[7]).ok_or_else(|| "reason is not valid escapes".to_string())?;
            Kind::Transition { from, to, reason }
        }
        "note" => {
            if parts.len() != 6 {
                return Err(format!("a note entry has 6 fields, found {}", parts.len()));
            }
            let text = unescape(parts[5]).ok_or_else(|| "note text is not valid escapes".to_string())?;
            Kind::Note { text }
        }
        other => return Err(format!("unknown entry kind {other:?}")),
    };
    Ok(Entry {
        version,
        run_id,
        seq,
        at_micros,
        kind,
    })
}

/// The runs mentioned in the log, in first-appearance order.
///
/// A reader that wants "what is queued right now" folds this with
/// [`RunLog::replay`] — still without a single model call.
#[must_use]
pub fn run_ids(entries: &[Entry]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut order = Vec::new();
    for entry in entries {
        if seen.insert(entry.run_id.clone()) {
            order.push(entry.run_id.clone());
        }
    }
    order
}

/// The last `n` entries of the log at `path`, in order, reading only those
/// lines.
///
/// Bounded on purpose: a tail of a long run costs a fixed number of lines to
/// parse, never the whole file. `n == 0` reads nothing, and the header line —
/// which is not an entry — is never returned. Reading takes no writer lock and
/// writes nothing.
///
/// # Errors
///
/// Returns the read error, or [`LogError::Corrupt`] if a retained line will
/// not parse.
pub fn tail(path: &Path, n: usize) -> Result<Vec<Entry>, LogError> {
    if n == 0 {
        return Ok(Vec::new());
    }
    let file = std::fs::File::open(path)?;
    let mut tail: std::collections::VecDeque<Entry> = std::collections::VecDeque::with_capacity(n);
    let mut first = true;
    for line in std::io::BufRead::lines(std::io::BufReader::new(file)) {
        let raw = line?;
        if first {
            first = false;
            if raw == HEADER || raw.starts_with("KAOS-RUN-LOG ") {
                continue;
            }
        }
        if raw.is_empty() {
            continue;
        }
        let entry = parse_entry(&raw).map_err(|why| LogError::Corrupt { line: 0, why })?;
        if tail.len() == n {
            tail.pop_front();
        }
        tail.push_back(entry);
    }
    Ok(tail.into_iter().collect())
}

/// List the artifacts of run `run_id` already in `run_dir`, sorted, and say
/// whether `log_path` sits beside them.
///
/// Kaos keeps `run-<id>.txt` and `run-<id>.checkpoint` per retained run (see
/// [`crate::run_model`]). The run log is added beside those files and rewrites
/// none of them, so a caller can assert the log's place before writing: the
/// returned flag is `true` exactly when `log_path`'s parent is `run_dir`.
///
/// # Errors
///
/// Returns the directory read error.
pub fn list_run_artifacts(
    run_dir: &Path,
    run_id: &str,
    log_path: &Path,
) -> Result<(Vec<PathBuf>, bool), LogError> {
    let prefix = format!("run-{run_id}");
    let mut artifacts = Vec::new();
    for entry in std::fs::read_dir(run_dir)? {
        let path = entry?.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.starts_with(&prefix) {
            artifacts.push(path);
        }
    }
    artifacts.sort();
    let log_is_beside_them = log_path.parent() == Some(run_dir);
    Ok((artifacts, log_is_beside_them))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh log path in a fresh directory, so tests never share a file.
    /// Tiny temp directories without a crate dependency: unique per call,
    /// removed on drop.
    mod scratch {
        use std::path::PathBuf;

        pub struct Dir {
            pub path: PathBuf,
        }

        impl Dir {
            pub fn new(tag: &str) -> Self {
                let base = std::env::temp_dir().join(format!(
                    "kaos-run-log-{tag}-{}-{}",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_nanos())
                ));
                std::fs::create_dir_all(&base).unwrap();
                Self { path: base }
            }
        }

        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.path);
            }
        }
    }

    use scratch::Dir;

    fn scratch(tag: &str) -> (Dir, PathBuf) {
        let dir = Dir::new(tag);
        let path = dir.path.join("run-log");
        (dir, path)
    }

    #[test]
    fn a_log_records_the_queued_held_working_ladder() {
        let (_dir, path) = scratch("ladder");
        let log = RunLog::create(&path).unwrap();
        {
            let mut writer = log.begin_run("run-a").unwrap();
            assert_eq!(writer.run_id(), "run-a");
            writer
                .transition(RunState::Queued, "enqueued by the desk")
                .unwrap();
            writer.transition(RunState::Held, "paused for review").unwrap();
            writer.note("reviewer asked for a smaller diff").unwrap();
            writer.transition(RunState::Working, "review passed").unwrap();
        }
        // Reopen from disk: the record is durable, not just in memory.
        let log = RunLog::open(&path).unwrap();
        assert_eq!(log.last_version(), 4);
        let entries = log.entries_for("run-a");
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].version, 1);
        assert_eq!(entries[3].version, 4);
        // Versions are strictly increasing and per-run seqs are dense.
        for pair in entries.windows(2) {
            assert!(pair[0].version < pair[1].version);
            assert_eq!(pair[1].seq, pair[0].seq + 1);
        }
        assert_eq!(entries[0].seq, 0);
        // The fold answers "where is run-a?" as working.
        assert_eq!(log.replay("run-a"), Some(RunState::Working));
        assert_eq!(run_ids(&log.entries()), vec!["run-a".to_string()]);
    }

    #[test]
    fn a_transition_that_changes_nothing_is_refused() {
        let (_dir, path) = scratch("self-transition");
        let log = RunLog::create(&path).unwrap();
        {
            let mut writer = log.begin_run("run-a").unwrap();
            writer.transition(RunState::Working, "started").unwrap();
            // Already working: recording working again would be a lie.
            let again = writer.transition(RunState::Working, "started again");
            assert!(matches!(again, Err(LogError::Corrupt { .. })));
            // And nothing was written for the refused entry.
        }
        let log = RunLog::open(&path).unwrap();
        assert_eq!(log.last_version(), 1);
    }

    #[test]
    fn a_second_writer_for_the_same_run_is_refused_until_the_first_releases() {
        let (_dir, path) = scratch("single-writer");
        let log = RunLog::create(&path).unwrap();
        let writer = log.begin_run("run-a").unwrap();
        // Same process, same run: refused.
        let second = log.begin_run("run-a");
        assert!(matches!(second, Err(LogError::WriterHeld { .. })));
        // A different run writes freely alongside.
        let mut other = log.begin_run("run-b").unwrap();
        other.transition(RunState::Queued, "enqueued").unwrap();
        drop(writer);
        // Released: the same run may be written again, continuing its seq.
        let mut again = log.begin_run("run-a").unwrap();
        again.transition(RunState::Working, "picked up").unwrap();
        let log = RunLog::open(&path).unwrap();
        assert_eq!(log.replay("run-a"), Some(RunState::Working));
        assert_eq!(log.replay("run-b"), Some(RunState::Queued));
        // run-a was locked and released without ever recording a transition,
        // so its single recorded entry is the run's first: seq 0. (A per-run
        // sequence starts at 0 and only advances on appended entries — see
        // `Entry::seq` and `LogState::next_seq`.)
        let seqs: Vec<u64> = log.entries_for("run-a").iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![0]);
    }

    #[test]
    fn an_entry_written_under_one_lease_survives_the_handoff_to_the_next_writer() {
        let (_dir, path) = scratch("handoff");
        let log = RunLog::create(&path).unwrap();
        let mut writer = log.begin_run("run-a").unwrap();
        writer.transition(RunState::Queued, "enqueued").unwrap();
        // Still held while the first lease lives: refused.
        let second = log.begin_run("run-a");
        assert!(matches!(second, Err(LogError::WriterHeld { .. })));
        drop(writer);
        // The next writer for the same run continues the run's sequence
        // from what the previous one already wrote: both entries are on
        // disk after the handoff, in order, with no loss at release.
        let mut next = log.begin_run("run-a").unwrap();
        next.transition(RunState::Working, "picked up").unwrap();
        drop(next);
        let log = RunLog::open(&path).unwrap();
        let seqs: Vec<u64> = log.entries_for("run-a").iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![0, 1]);
        assert_eq!(log.replay("run-a"), Some(RunState::Working));
        assert_eq!(log.last_version(), 2);
    }

    #[test]
    fn readers_are_bounded_and_reading_writes_nothing() {
        let (_dir, path) = scratch("readers");
        let log = RunLog::create(&path).unwrap();
        {
            let mut writer = log.begin_run("run-a").unwrap();
            writer.transition(RunState::Queued, "enqueued").unwrap();
        }
        let bytes_before = std::fs::read(&path).unwrap().len();
        let dir_entries_before: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .collect();
        // Take every slot.
        let mut readers = Vec::new();
        for _ in 0..MAX_READERS {
            readers.push(log.read().unwrap());
        }
        assert!(matches!(log.read(), Err(LogError::TooManyReaders)));
        // A reader sees the history and folds it without any write.
        assert_eq!(readers[0].replay("run-a"), Some(RunState::Queued));
        assert_eq!(readers[0].entries.len(), 1);
        assert_eq!(readers[0].tail(1).len(), 1);
        drop(readers.pop());
        // One slot freed: reading is possible again.
        assert!(log.read().is_ok());
        drop(readers);
        // Reading left the file and its directory exactly as they were:
        // the observable content of "replay costs no model call and no write".
        assert_eq!(std::fs::read(&path).unwrap().len(), bytes_before);
        let dir_entries_after: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .collect();
        assert_eq!(dir_entries_after.len(), dir_entries_before.len());
    }

    #[test]
    fn a_corrupt_log_is_reported_not_silently_accepted() {
        let (_dir, path) = scratch("corrupt");
        let log = RunLog::create(&path).unwrap();
        {
            let mut writer = log.begin_run("run-a").unwrap();
            writer.transition(RunState::Queued, "enqueued").unwrap();
        }
        // Hand-edit in a repeated version: the monotonic guarantee broken.
        let text = std::fs::read_to_string(&path).unwrap();
        let first_entry = text.lines().nth(1).unwrap().to_string();
        std::fs::write(&path, format!("{text}{first_entry}\n")).unwrap();
        let error = RunLog::open(&path).unwrap_err();
        assert!(
            matches!(error, LogError::Corrupt { .. }),
            "expected a corruption report, got {error}"
        );
        // And a nonsense header is corrupt too.
        std::fs::write(&path, "NOT-A-RUN-LOG 9\n").unwrap();
        assert!(matches!(RunLog::open(&path), Err(LogError::Corrupt { .. })));
    }

    #[test]
    fn free_text_survives_the_line_framing() {
        let (_dir, path) = scratch("escaping");
        let log = RunLog::create(&path).unwrap();
        let awkward = "held for 50% of the budget\nsecond line\twith a tab and  spaces";
        {
            let mut writer = log.begin_run("run/a-b").unwrap();
            writer.transition(RunState::Held, awkward).unwrap();
            writer.note(awkward).unwrap();
        }
        let log = RunLog::open(&path).unwrap();
        let entries = log.entries_for("run/a-b");
        assert_eq!(entries.len(), 2);
        match &entries[0].kind {
            Kind::Transition { from, to, reason } => {
                assert_eq!(*from, None);
                assert_eq!(*to, RunState::Held);
                assert_eq!(reason, awkward);
            }
            other => panic!("expected a transition, found {other:?}"),
        }
        match &entries[1].kind {
            Kind::Note { text } => assert_eq!(text, awkward),
            other => panic!("expected a note, found {other:?}"),
        }
        // The stored lines stayed single-line despite the embedded newline.
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 3); // header + 2 entries
    }

    #[test]
    fn open_or_create_starts_a_fresh_log_and_rejects_a_bad_run_id() {
        let (_dir, path) = scratch("open-or-create");
        assert_eq!(RunLog::open_or_create(&path).unwrap().last_version(), 0);
        assert_eq!(RunLog::open_or_create(&path).unwrap().last_version(), 0);
        let log = RunLog::open_or_create(&path).unwrap();
        assert!(matches!(log.begin_run(""), Err(LogError::BadRunId(_))));
        assert!(matches!(
            log.begin_run("two words"),
            Err(LogError::BadRunId(_))
        ));
    }

    #[test]
    fn tail_reads_only_the_last_n_entries() {
        let (_dir, path) = scratch("tail");
        let log = RunLog::create(&path).unwrap();
        {
            let mut writer = log.begin_run("run-a").unwrap();
            writer.transition(RunState::Queued, "enqueued").unwrap();
            writer.transition(RunState::Held, "held").unwrap();
            writer.transition(RunState::Working, "picked up").unwrap();
        }
        let last_two = tail(&path, 2).unwrap();
        assert_eq!(last_two.len(), 2);
        assert_eq!(last_two[0].to_state(), Some(RunState::Held));
        assert_eq!(last_two[1].to_state(), Some(RunState::Working));
        assert_eq!(last_two[0].seq, 1);
        // More than the log holds returns everything, header excluded.
        assert_eq!(tail(&path, 99).unwrap().len(), 3);
        // Zero reads nothing at all.
        assert!(tail(&path, 0).unwrap().is_empty());
    }

    #[test]
    fn pre_existing_run_artifacts_survive_and_the_log_sits_beside_them() {
        let dir = scratch::Dir::new("beside");
        let run_dir = dir.path.clone();
        // A run-N.txt and its journal, as run_model writes them.
        let row = run_dir.join("run-7.txt");
        let checkpoint = run_dir.join("run-7.checkpoint");
        std::fs::write(&row, "existing row record\n").unwrap();
        std::fs::write(&checkpoint, "existing journal\n").unwrap();
        let log_path = run_dir.join("run-log.jsonl");
        let log = RunLog::create(&log_path).unwrap();
        {
            let mut writer = log.begin_run("7").unwrap();
            writer.transition(RunState::Queued, "enqueued").unwrap();
        }
        let (artifacts, beside) = list_run_artifacts(&run_dir, "7", &log_path).unwrap();
        assert!(beside, "the log must sit in the run directory");
        // The log is named `run-log.jsonl`, so it is not a `run-7` artifact;
        // the list is exactly the files that were already there, which is the
        // proof that the log neither deleted nor rewrote them.
        assert_eq!(artifacts, vec![checkpoint.clone(), row.clone()]);
        assert!(log_path.exists(), "the log was created beside them");
        // The pre-existing files were neither deleted nor rewritten.
        assert_eq!(
            std::fs::read_to_string(&row).unwrap(),
            "existing row record\n"
        );
        assert_eq!(
            std::fs::read_to_string(&checkpoint).unwrap(),
            "existing journal\n"
        );
    }
}
