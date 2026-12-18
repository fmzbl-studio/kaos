//! The live shape of a Rebis run: which branches exist, which calls are firing
//! in each, what they said, and when — written by the run, read by any viewer.
//!
//! The language's own event stream cannot draw a parallel run. Under
//! `orchestrate_parallel` a branch's events are buffered and replayed only at
//! its square's join, so a square that never joins — a set of lanes looping
//! until a person stops them — says nothing at all while it runs. The host's
//! oracle, though, is handed every model call live, with the branch's
//! structural scope and a stable call index, and is told when a square opens
//! its branches and when they join. So the run itself writes those facts here,
//! one line per fact, and the terminal and the visual desk read the SAME file
//! into the SAME [`RunGraph`], so the two views cannot disagree about what the
//! run is doing.
//!
//! # Format
//!
//! A UTF-8 text file, one event per line, fields separated by tabs. The first
//! line is the header [`HEADER`]. Every event line starts with the time in
//! milliseconds since the Unix epoch and the event kind; text fields escape
//! `\\`, tab and newline as `\\\\`, `\\t` and `\\n`, so a line is always one
//! event and a partial last line is simply not read yet.
//!
//! ```text
//! T  run     PID  PROGRAM  CONFIG  PARALLEL(0|1)  LIMIT  MODEL
//! T  square  PARENT  CHILD,CHILD,...
//! T  join    PARENT  CHILD,CHILD,...
//! T  call    SCOPE  CALL  SEQ  REPLAY(0|1)  PROMPT
//! T  step    SCOPE  CALL  TEXT
//! T  out     SCOPE  CALL  TEXT
//! T  done    SCOPE  CALL  STATUS(ok|empty|error)  MS  TEXT
//! T  diag    TEXT
//! T  end     STATUS  TEXT
//! ```
//!
//! A scope is Rebis's own spelling of a branch's path: `root`, or
//! `s3:b0/s7:b2` — branch 2 of square 7 inside branch 0 of square 3.
//!
//! Where: `$KAOS_RUN_GRAPH` when set, otherwise [`graphs_dir`]`/<pid>.graph`.
//! The run announces the path as an early `graph PATH` line on its stream.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// The first line of every graph file.
pub const HEADER: &str = "kaos-run-graph 1";

/// Names the file a run writes its graph to.
pub const PATH_ENV: &str = "KAOS_RUN_GRAPH";

/// Set by a run to its own pid; a process that finds its own pid here is the
/// same run restarted in place (`exec` keeps the pid) and appends to its graph
/// instead of starting a new one. A child run has another pid and never does.
pub const CONTINUE_ENV: &str = "KAOS_RUN_GRAPH_CONTINUE";

/// The prefix of the stream line that announces the file.
pub const ANNOUNCE: &str = "graph ";

/// Prompt and answer text is capped in the file. Prompts in long-running
/// programs repeat a large shared preamble on every call; the cap keeps a
/// day-long run's graph in the megabytes, not the gigabytes, while keeping far
/// more than any view shows at once.
pub const TEXT_CAP: usize = 64 * 1024;

/// Where graphs live when nothing names a path: `~/.kaos/runs/graphs`.
pub fn graphs_dir() -> PathBuf {
    crate::run_model::store::dir().join("graphs")
}

/// The default graph path for a run process.
pub fn default_path(pid: u32) -> PathBuf {
    graphs_dir().join(format!("{pid}.graph"))
}

/// Resolve what a person typed to watch a run: a path, a pid, or `latest`.
pub fn locate(spec: &str) -> Option<PathBuf> {
    let spec = spec.trim();
    if spec.is_empty() || spec == "latest" {
        let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
        for entry in std::fs::read_dir(graphs_dir()).ok()?.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("graph") {
                continue;
            }
            let modified = entry.metadata().and_then(|m| m.modified()).ok()?;
            if newest.as_ref().is_none_or(|(at, _)| modified > *at) {
                newest = Some((modified, path));
            }
        }
        return newest.map(|(_, path)| path);
    }
    let path = Path::new(spec);
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    spec.parse::<u32>()
        .ok()
        .map(default_path)
        .filter(|p| p.is_file())
}

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn escape(text: &str) -> String {
    let text = if text.len() > TEXT_CAP {
        let mut end = TEXT_CAP;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        &text[..end]
    } else {
        text
    };
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// How a call ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallStatus {
    /// Answered.
    Ok,
    /// Declined: the call answered nothing.
    Empty,
    /// Failed with an error.
    Error,
}

impl CallStatus {
    fn word(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Empty => "empty",
            Self::Error => "error",
        }
    }
    fn parse(word: &str) -> Self {
        match word {
            "ok" => Self::Ok,
            "empty" => Self::Empty,
            _ => Self::Error,
        }
    }
}

/// One fact a run reports about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Run {
        pid: u32,
        program: String,
        config: String,
        parallel: bool,
        limit: usize,
        model: String,
    },
    Square {
        parent: String,
        children: Vec<String>,
    },
    Join {
        parent: String,
        children: Vec<String>,
    },
    Call {
        scope: String,
        call: usize,
        seq: usize,
        replay: bool,
        prompt: String,
    },
    Step {
        scope: String,
        call: usize,
        text: String,
    },
    /// One line of a call's live output: model text, tool commands and their
    /// output, diffs, failures — everything the node agent prints.
    Out {
        scope: String,
        call: usize,
        text: String,
    },
    Done {
        scope: String,
        call: usize,
        status: CallStatus,
        ms: u64,
        text: String,
    },
    Diag {
        text: String,
    },
    End {
        status: String,
        text: String,
    },
}

impl Event {
    /// One file line, without the trailing newline.
    pub fn encode(&self, at: u64) -> String {
        let fields: Vec<String> = match self {
            Self::Run {
                pid,
                program,
                config,
                parallel,
                limit,
                model,
            } => vec![
                "run".into(),
                pid.to_string(),
                escape(program),
                escape(config),
                u8::from(*parallel).to_string(),
                limit.to_string(),
                escape(model),
            ],
            Self::Square { parent, children } => {
                vec!["square".into(), escape(parent), escape(&children.join(","))]
            }
            Self::Join { parent, children } => {
                vec!["join".into(), escape(parent), escape(&children.join(","))]
            }
            Self::Call {
                scope,
                call,
                seq,
                replay,
                prompt,
            } => vec![
                "call".into(),
                escape(scope),
                call.to_string(),
                seq.to_string(),
                u8::from(*replay).to_string(),
                escape(prompt),
            ],
            Self::Step { scope, call, text } => {
                vec!["step".into(), escape(scope), call.to_string(), escape(text)]
            }
            Self::Out { scope, call, text } => {
                vec!["out".into(), escape(scope), call.to_string(), escape(text)]
            }
            Self::Done {
                scope,
                call,
                status,
                ms,
                text,
            } => vec![
                "done".into(),
                escape(scope),
                call.to_string(),
                status.word().into(),
                ms.to_string(),
                escape(text),
            ],
            Self::Diag { text } => vec!["diag".into(), escape(text)],
            Self::End { status, text } => vec!["end".into(), escape(status), escape(text)],
        };
        format!("{at}\t{}", fields.join("\t"))
    }

    /// Parse one file line. `None` for the header, a blank line, or a line
    /// this version does not understand — a newer writer must not break an
    /// older viewer.
    pub fn decode(line: &str) -> Option<(u64, Self)> {
        let fields: Vec<&str> = line.split('\t').collect();
        let at = fields.first()?.parse::<u64>().ok()?;
        let text = |i: usize| fields.get(i).map(|f| unescape(f)).unwrap_or_default();
        let number = |i: usize| fields.get(i).and_then(|f| f.parse::<usize>().ok());
        let list = |i: usize| -> Vec<String> {
            text(i)
                .split(',')
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        };
        let event = match *fields.get(1)? {
            "run" => Self::Run {
                pid: number(2)? as u32,
                program: text(3),
                config: text(4),
                parallel: text(5) == "1",
                limit: number(6).unwrap_or(1),
                model: text(7),
            },
            "square" => Self::Square {
                parent: text(2),
                children: list(3),
            },
            "join" => Self::Join {
                parent: text(2),
                children: list(3),
            },
            "call" => Self::Call {
                scope: text(2),
                call: number(3)?,
                seq: number(4).unwrap_or(0),
                replay: text(5) == "1",
                prompt: text(6),
            },
            "step" => Self::Step {
                scope: text(2),
                call: number(3)?,
                text: text(4),
            },
            "out" => Self::Out {
                scope: text(2),
                call: number(3)?,
                text: text(4),
            },
            "done" => Self::Done {
                scope: text(2),
                call: number(3)?,
                status: CallStatus::parse(&text(4)),
                ms: number(5).unwrap_or(0) as u64,
                text: text(6),
            },
            "diag" => Self::Diag { text: text(2) },
            "end" => Self::End {
                status: text(2),
                text: text(3),
            },
            _ => return None,
        };
        Some((at, event))
    }
}

/// Appends events to a run's graph file. Cheap to share across branch threads.
pub struct Writer {
    path: PathBuf,
    file: std::sync::Mutex<std::fs::File>,
}

impl Writer {
    /// Create (truncating) the file at `path` and write the header.
    pub fn create(path: &Path) -> std::io::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::File::create(path)?;
        writeln!(file, "{HEADER}")?;
        file.flush()?;
        Ok(Self {
            path: path.to_path_buf(),
            file: std::sync::Mutex::new(file),
        })
    }

    /// Continue an existing graph (appending), or create it when absent.
    /// Used by a run that restarts itself in place: the same run, the same
    /// graph, its history kept.
    pub fn append(path: &Path) -> std::io::Result<Self> {
        if !path.is_file() {
            return Self::create(path);
        }
        let file = std::fs::OpenOptions::new().append(true).open(path)?;
        Ok(Self {
            path: path.to_path_buf(),
            file: std::sync::Mutex::new(file),
        })
    }

    /// Where this writer writes.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Append one event now. One write per line, flushed, so a reader never
    /// sees half an event; errors are swallowed because a viewer's file must
    /// never be the reason a run fails.
    pub fn emit(&self, event: &Event) {
        let line = format!("{}\n", event.encode(now_ms()));
        let mut file = self
            .file
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = file.write_all(line.as_bytes());
        let _ = file.flush();
    }
}

// ── the process's own graph ────────────────────────────────────────────────
//
// One run per `kaos rebis run` process, so one writer per process. Installed
// once by the run; every emission point — the oracle, the fold narration — asks
// for it rather than having it threaded through, because the narration is
// written from deep inside agent code that has never heard of a run graph.

static PROCESS_WRITER: std::sync::OnceLock<Writer> = std::sync::OnceLock::new();

thread_local! {
    /// The call this thread is firing, so narration can be attributed to it.
    /// A square branch runs on its own thread, so this is per branch.
    static CURRENT: std::cell::RefCell<Option<(String, usize)>> =
        const { std::cell::RefCell::new(None) };
}

/// Install this process's graph writer. Later installs are ignored.
pub fn install(writer: Writer) -> &'static Writer {
    let _ = PROCESS_WRITER.set(writer);
    PROCESS_WRITER.get().expect("just set")
}

/// This process's graph writer, if the run installed one.
pub fn writer() -> Option<&'static Writer> {
    PROCESS_WRITER.get()
}

/// Emit an event to this process's graph, if there is one.
pub fn emit(event: &Event) {
    if let Some(writer) = PROCESS_WRITER.get() {
        writer.emit(event);
    }
}

/// Mark this thread as firing `(scope, call)` until the guard drops.
pub fn enter_call(scope: &str, call: usize) -> CallGuard {
    let previous = CURRENT.with(|c| c.replace(Some((scope.to_string(), call))));
    CallGuard { previous }
}

/// Restores the previous current call on drop, so nested firings unwind.
pub struct CallGuard {
    previous: Option<(String, usize)>,
}

impl Drop for CallGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        CURRENT.with(|c| *c.borrow_mut() = previous);
    }
}

/// Attribute one line of live output to the call this thread is firing.
/// Terminal colour escapes and fold markers are stripped; blank lines are kept
/// (they are part of the output's shape) but a lone fold marker is not.
pub fn out(text: &str) {
    if PROCESS_WRITER.get().is_none() {
        return;
    }
    if text.starts_with('\u{1e}') {
        return;
    }
    let clean = crate::chat::strip_terminal_escapes(text);
    CURRENT.with(|c| {
        if let Some((scope, call)) = &*c.borrow() {
            emit(&Event::Out {
                scope: scope.clone(),
                call: *call,
                text: clean.trim_end().to_string(),
            });
        }
    });
}

/// Attribute one narration line to the call this thread is firing.
pub fn step(text: &str) {
    if PROCESS_WRITER.get().is_none() {
        return;
    }
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    CURRENT.with(|c| {
        if let Some((scope, call)) = &*c.borrow() {
            emit(&Event::Step {
                scope: scope.clone(),
                call: *call,
                text: text.to_string(),
            });
        }
    });
}

/// A control a viewer can apply to the run it is watching.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Pause,
    Resume,
    Stop,
}

/// Apply a control to the run process `pid`: through its registry record when
/// one names this pid (so the registry's state stays true), by signal
/// otherwise. Both views use this, so a run paused in one is paused in the
/// other.
pub fn control(pid: u32, action: Control) -> Result<(), String> {
    use crate::processes;
    let record = processes::list()
        .into_iter()
        .find(|record| record.pid == pid);
    match (action, record) {
        (Control::Pause, Some(record)) => processes::pause(&record.id),
        (Control::Resume, Some(record)) => processes::resume(&record.id),
        (Control::Stop, Some(record)) => processes::stop(&record.id),
        (Control::Pause, None) => processes::pause_pid(pid),
        (Control::Resume, None) => processes::resume_pid(pid),
        (Control::Stop, None) => processes::stop_pid(pid),
    }
}

/// Whether the run process is paused (SIGSTOPped).
pub fn paused(pid: u32) -> bool {
    crate::processes::is_stopped(pid)
}

/// What a branch is doing, derived from its calls and joins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchState {
    /// Opened by a square, no call yet.
    Waiting,
    /// A call in this branch (not a descendant) is firing.
    Firing,
    /// Has done work and nothing of its own is firing now.
    Active,
    /// Its square joined.
    Joined,
}

/// One model call.
#[derive(Clone, Debug)]
pub struct Call {
    pub scope: String,
    pub call: usize,
    pub seq: usize,
    pub replay: bool,
    pub prompt: String,
    pub steps: Vec<(u64, String)>,
    /// Everything the call printed, in order: narration steps (`true`) and
    /// output lines (`false`). This is the call's full live output.
    pub transcript: Vec<(u64, bool, String)>,
    pub started: u64,
    pub finished: Option<u64>,
    pub status: Option<CallStatus>,
    pub output: String,
    /// A short name for this call, derived from its prompt; see [`RunGraph::label`].
    pub label: String,
}

impl Call {
    /// Still firing.
    pub fn running(&self) -> bool {
        self.finished.is_none()
    }
    /// Duration so far (or in total) in milliseconds.
    pub fn millis(&self, now: u64) -> u64 {
        self.finished.unwrap_or(now).saturating_sub(self.started)
    }
}

/// One branch of the run: `root` or a square's child.
#[derive(Clone, Debug)]
pub struct Branch {
    pub scope: String,
    pub parent: Option<String>,
    pub children: Vec<String>,
    /// Indices into [`RunGraph::calls`], in firing order.
    pub calls: Vec<usize>,
    pub opened: u64,
    pub joined: Option<u64>,
}

/// The run as reconstructed from its graph file.
#[derive(Clone, Debug, Default)]
pub struct RunGraph {
    pub pid: Option<u32>,
    pub program: String,
    pub config: String,
    pub parallel: bool,
    pub limit: usize,
    pub model: String,
    pub started: Option<u64>,
    pub ended: Option<(u64, String, String)>,
    /// Keyed by scope; `root` always exists once anything was read.
    pub branches: BTreeMap<String, Branch>,
    pub calls: Vec<Call>,
    pub diagnostics: Vec<(u64, String)>,
    /// The last event's time: "now" for a run that has finished or stalled.
    pub last: u64,
    index: BTreeMap<(String, usize), usize>,
    /// Label already given to each distinct prompt (by hash).
    labels: std::collections::HashMap<u64, String>,
}

fn prompt_key(prompt: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    prompt.hash(&mut hasher);
    hasher.finish()
}

/// The parent scope of a scope: `s1:b0/s4:b2` → `s1:b0`, `s1:b0` → `root`.
pub fn parent_scope(scope: &str) -> Option<String> {
    if scope == "root" {
        return None;
    }
    Some(
        scope
            .rsplit_once('/')
            .map_or_else(|| "root".to_string(), |(p, _)| p.to_string()),
    )
}

impl RunGraph {
    /// Apply one event.
    pub fn apply(&mut self, at: u64, event: Event) {
        self.last = self.last.max(at);
        self.ensure("root", at);
        match event {
            Event::Run {
                pid,
                program,
                config,
                parallel,
                limit,
                model,
            } => {
                self.pid = Some(pid);
                self.program = program;
                self.config = config;
                self.parallel = parallel;
                self.limit = limit;
                self.model = model;
                self.started = Some(at);
            }
            Event::Square { parent, children } => {
                self.ensure(&parent, at);
                for child in children {
                    self.ensure(&child, at);
                }
            }
            Event::Join { children, .. } => {
                for child in children {
                    self.ensure(&child, at);
                    if let Some(branch) = self.branches.get_mut(&child) {
                        branch.joined = Some(at);
                    }
                }
            }
            Event::Call {
                scope,
                call,
                seq,
                replay,
                prompt,
            } => {
                self.ensure(&scope, at);
                let label = self.label(&prompt);
                self.labels
                    .entry(prompt_key(&prompt))
                    .or_insert_with(|| label.clone());
                let index = self.calls.len();
                self.calls.push(Call {
                    scope: scope.clone(),
                    call,
                    seq,
                    replay,
                    prompt,
                    steps: Vec::new(),
                    transcript: Vec::new(),
                    started: at,
                    finished: None,
                    status: None,
                    output: String::new(),
                    label,
                });
                self.index.insert((scope.clone(), call), index);
                if let Some(branch) = self.branches.get_mut(&scope) {
                    branch.calls.push(index);
                }
            }
            Event::Step { scope, call, text } => {
                if let Some(&i) = self.index.get(&(scope, call)) {
                    self.calls[i].transcript.push((at, true, text.clone()));
                    self.calls[i].steps.push((at, text));
                }
            }
            Event::Out { scope, call, text } => {
                if let Some(&i) = self.index.get(&(scope, call)) {
                    self.calls[i].transcript.push((at, false, text));
                }
            }
            Event::Done {
                scope,
                call,
                status,
                text,
                ..
            } => {
                if let Some(&i) = self.index.get(&(scope, call)) {
                    let c = &mut self.calls[i];
                    c.finished = Some(at);
                    c.status = Some(status);
                    c.output = text;
                }
            }
            Event::Diag { text } => self.diagnostics.push((at, text)),
            Event::End { status, text } => self.ended = Some((at, status, text)),
        }
    }

    fn ensure(&mut self, scope: &str, at: u64) {
        if self.branches.contains_key(scope) {
            return;
        }
        let parent = parent_scope(scope);
        if let Some(parent) = &parent {
            self.ensure(parent, at);
            if let Some(p) = self.branches.get_mut(parent) {
                p.children.push(scope.to_string());
            }
        }
        self.branches.insert(
            scope.to_string(),
            Branch {
                scope: scope.to_string(),
                parent,
                children: Vec::new(),
                calls: Vec::new(),
                opened: at,
                joined: None,
            },
        );
    }

    /// A short, distinguishing name for a prompt.
    ///
    /// Long-running programs open most prompts with the same preamble ("You
    /// are working in the repository …"), so the first words name nothing. The
    /// label skips the longest prefix this prompt shares with any earlier
    /// call's prompt, back to a word boundary, and takes the first words after
    /// it.
    pub fn label(&self, prompt: &str) -> String {
        // A loop re-firing the same prompt is the same call again: same name.
        // Without this the shared prefix is the whole prompt and the label fell
        // back to the preamble every repeat shares.
        if let Some(same) = self.labels.get(&prompt_key(prompt)) {
            return same.clone();
        }
        // The preamble a program repeats is near the front; comparing past a
        // few KB against the last few dozen calls finds it without making a
        // long run's graph quadratic to open.
        const WINDOW: usize = 32;
        const SPAN: usize = 4096;
        let mut shared = 0;
        for call in self.calls.iter().rev().take(WINDOW) {
            let common = prompt
                .bytes()
                .zip(call.prompt.bytes())
                .take(SPAN)
                .take_while(|(a, b)| a == b)
                .count();
            shared = shared.max(common);
        }
        if shared >= prompt.len() {
            shared = 0;
        }
        while shared > 0 && !prompt.is_char_boundary(shared) {
            shared -= 1;
        }
        // Back up to the start of the word the shared prefix ends inside, so
        // "Choose …" and "Close …" keep their whole first word.
        // Back up to the start of the clause the shared prefix ends inside —
        // after the last sentence end, line break or colon — so the label
        // keeps its context ("lens 2: propose …", not "2: propose …"); a
        // prefix with no clause boundary backs up to its word start.
        let head = &prompt[..shared];
        let clause = head
            .char_indices()
            .filter(|&(i, c)| {
                c == '\n'
                    || (matches!(c, '.' | ':' | ';' | '!' | '?')
                        && head[i + c.len_utf8()..].starts_with(char::is_whitespace))
            })
            .map(|(i, c)| i + c.len_utf8())
            .next_back();
        let shared =
            clause.unwrap_or_else(|| head.rfind(char::is_whitespace).map_or(0, |space| space + 1));
        let rest = &prompt[shared..];
        let words: Vec<&str> = rest.split_whitespace().take(12).collect();
        let mut label = words.join(" ");
        if label.chars().count() > 72 {
            label = label.chars().take(71).collect::<String>() + "…";
        }
        if label.is_empty() {
            label = prompt
                .split_whitespace()
                .take(8)
                .collect::<Vec<_>>()
                .join(" ");
        }
        label
    }

    /// Whether any call in exactly this branch is firing.
    pub fn firing(&self, scope: &str) -> bool {
        self.branches
            .get(scope)
            .is_some_and(|b| b.calls.iter().any(|&i| self.calls[i].running()))
    }

    /// Whether anything at or below this branch is firing.
    pub fn busy(&self, scope: &str) -> bool {
        self.firing(scope)
            || self
                .branches
                .get(scope)
                .is_some_and(|b| b.children.iter().any(|c| self.busy(c)))
    }

    /// What one branch is doing.
    pub fn state(&self, scope: &str) -> BranchState {
        let Some(branch) = self.branches.get(scope) else {
            return BranchState::Waiting;
        };
        if branch.joined.is_some() {
            BranchState::Joined
        } else if self.firing(scope) {
            BranchState::Firing
        } else if branch.calls.is_empty() && !self.busy(scope) {
            BranchState::Waiting
        } else {
            BranchState::Active
        }
    }

    /// A branch's display name: its scope plus the label of its latest call.
    pub fn branch_label(&self, scope: &str) -> String {
        let latest = self
            .branches
            .get(scope)
            .and_then(|b| b.calls.last())
            .map(|&i| self.calls[i].label.as_str())
            .unwrap_or("");
        if latest.is_empty() {
            scope.to_string()
        } else {
            format!("{scope} · {latest}")
        }
    }

    /// Calls firing now.
    pub fn running(&self) -> impl Iterator<Item = &Call> {
        self.calls.iter().filter(|c| c.running())
    }

    /// Branches in depth-first order with their depth: the tree a view draws.
    pub fn tree(&self) -> Vec<(usize, &Branch)> {
        let mut out = Vec::new();
        fn walk<'a>(
            g: &'a RunGraph,
            scope: &str,
            depth: usize,
            out: &mut Vec<(usize, &'a Branch)>,
        ) {
            if let Some(b) = g.branches.get(scope) {
                out.push((depth, b));
                for child in &b.children {
                    walk(g, child, depth + 1, out);
                }
            }
        }
        walk(self, "root", 0, &mut out);
        out
    }

    /// Totals for a status line: (calls, firing, failed, branches).
    pub fn totals(&self) -> (usize, usize, usize, usize) {
        let firing = self.calls.iter().filter(|c| c.running()).count();
        let failed = self
            .calls
            .iter()
            .filter(|c| c.status == Some(CallStatus::Error))
            .count();
        (self.calls.len(), firing, failed, self.branches.len())
    }

    /// Whether the writing process is still alive (Unix: signal 0).
    pub fn alive(&self) -> bool {
        if self.ended.is_some() {
            return false;
        }
        self.pid
            .is_some_and(|pid| Path::new(&format!("/proc/{pid}")).exists())
    }
}

/// Follows a graph file as it grows and applies new events to a [`RunGraph`].
pub struct Tail {
    path: PathBuf,
    offset: u64,
    partial: String,
}

impl Tail {
    /// Start reading `path` from the beginning.
    pub fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            offset: 0,
            partial: String::new(),
        }
    }

    /// The file being followed.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Read whatever was appended since the last poll; returns how many events
    /// were applied. A truncated file (a new run reusing the path) restarts the
    /// graph from scratch.
    pub fn poll(&mut self, graph: &mut RunGraph) -> std::io::Result<usize> {
        let mut file = std::fs::File::open(&self.path)?;
        let len = file.metadata()?.len();
        if len < self.offset {
            *graph = RunGraph::default();
            self.offset = 0;
            self.partial.clear();
        }
        if len == self.offset {
            return Ok(0);
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let mut bytes = Vec::new();
        file.take(len - self.offset).read_to_end(&mut bytes)?;
        self.offset = len;
        self.partial.push_str(&String::from_utf8_lossy(&bytes));
        // Walk the buffer once and keep only the unfinished tail: draining each
        // line off the front of one String shifted the rest every time, which
        // made opening a long run's graph quadratic.
        let mut applied = 0;
        let complete = self.partial.rfind('\n').map_or(0, |end| end + 1);
        for line in self.partial[..complete].lines() {
            if let Some((at, event)) = Event::decode(line) {
                graph.apply(at, event);
                applied += 1;
            }
        }
        self.partial.drain(..complete);
        Ok(applied)
    }
}

/// Read a whole graph file at once.
pub fn read(path: &Path) -> std::io::Result<RunGraph> {
    let mut graph = RunGraph::default();
    Tail::new(path).poll(&mut graph)?;
    Ok(graph)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_event_round_trips_including_awkward_text() {
        let events = vec![
            Event::Run {
                pid: 42,
                program: "rebis/main.rebis".into(),
                config: "rebis/config.rebis".into(),
                parallel: true,
                limit: 64,
                model: "openrouter:x".into(),
            },
            Event::Square {
                parent: "root".into(),
                children: vec!["s1:b0".into(), "s1:b1".into()],
            },
            Event::Join {
                parent: "root".into(),
                children: vec!["s1:b0".into()],
            },
            Event::Call {
                scope: "s1:b0".into(),
                call: 3,
                seq: 9,
                replay: false,
                prompt: "line one\n\tindented \\ slash".into(),
            },
            Event::Step {
                scope: "s1:b0".into(),
                call: 3,
                text: "◇ read a\tfile".into(),
            },
            Event::Out {
                scope: "s1:b0".into(),
                call: 3,
                text: "model    hello\nworld".into(),
            },
            Event::Done {
                scope: "s1:b0".into(),
                call: 3,
                status: CallStatus::Error,
                ms: 1500,
                text: "boom\nline".into(),
            },
            Event::Diag {
                text: "a diagnostic".into(),
            },
            Event::End {
                status: "ok".into(),
                text: "done".into(),
            },
        ];
        for event in events {
            let line = event.encode(1234);
            assert!(!line.contains('\n'), "{line}");
            assert_eq!(Event::decode(&line), Some((1234, event)));
        }
        assert_eq!(Event::decode(HEADER), None);
        assert_eq!(Event::decode("99\tfuture-kind\tx"), None);
    }

    #[test]
    fn the_model_builds_the_branch_tree_and_call_states() {
        let mut g = RunGraph::default();
        g.apply(
            1,
            Event::Square {
                parent: "root".into(),
                children: vec!["s1:b0".into(), "s1:b1".into()],
            },
        );
        g.apply(
            2,
            Event::Call {
                scope: "s1:b0/s4:b2".into(),
                call: 0,
                seq: 1,
                replay: false,
                prompt: "You are here. Choose a market".into(),
            },
        );
        g.apply(
            3,
            Event::Call {
                scope: "s1:b1".into(),
                call: 0,
                seq: 2,
                replay: false,
                prompt: "You are here. Close the round".into(),
            },
        );
        g.apply(
            4,
            Event::Done {
                scope: "s1:b1".into(),
                call: 0,
                status: CallStatus::Ok,
                ms: 1,
                text: "closed".into(),
            },
        );
        assert_eq!(g.branches["root"].children, vec!["s1:b0", "s1:b1"]);
        assert_eq!(g.branches["s1:b0"].children, vec!["s1:b0/s4:b2"]);
        assert_eq!(g.state("s1:b0/s4:b2"), BranchState::Firing);
        assert!(g.busy("s1:b0"));
        assert_eq!(g.state("s1:b1"), BranchState::Active);
        assert_eq!(g.totals(), (2, 1, 0, 4));
        assert_eq!(g.calls[1].label, "Close the round");
        g.apply(
            6,
            Event::Call {
                scope: "s1:b1".into(),
                call: 1,
                seq: 3,
                replay: false,
                prompt: "You are here. Close the round".into(),
            },
        );
        assert_eq!(g.calls[2].label, "Close the round");
        let mut lenses = RunGraph::default();
        lenses.apply(
            1,
            Event::Call {
                scope: "root".into(),
                call: 0,
                seq: 1,
                replay: false,
                prompt: "Shared preamble here. lens 1: propose one".into(),
            },
        );
        lenses.apply(
            2,
            Event::Call {
                scope: "root".into(),
                call: 1,
                seq: 2,
                replay: false,
                prompt: "Shared preamble here. lens 2: propose one".into(),
            },
        );
        assert_eq!(lenses.calls[1].label, "lens 2: propose one");
        assert_eq!(g.calls[1].output, "closed");
        g.apply(
            5,
            Event::Join {
                parent: "root".into(),
                children: vec!["s1:b1".into()],
            },
        );
        assert_eq!(g.state("s1:b1"), BranchState::Joined);
        let order: Vec<&str> = g.tree().iter().map(|(_, b)| b.scope.as_str()).collect();
        assert_eq!(order, vec!["root", "s1:b0", "s1:b0/s4:b2", "s1:b1"]);
    }

    #[test]
    fn a_tail_reads_only_whole_lines_and_restarts_on_truncation() {
        let dir =
            std::env::temp_dir().join(format!("kaos-graph-{}-{}", std::process::id(), now_ms()));
        let path = dir.join("1.graph");
        let writer = Writer::create(&path).unwrap();
        writer.emit(&Event::Diag { text: "one".into() });
        let mut g = RunGraph::default();
        let mut tail = Tail::new(&path);
        assert_eq!(tail.poll(&mut g).unwrap(), 1);
        {
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap();
            write!(f, "5\tdiag\thalf").unwrap();
        }
        assert_eq!(tail.poll(&mut g).unwrap(), 0);
        {
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap();
            writeln!(f, " done").unwrap();
        }
        assert_eq!(tail.poll(&mut g).unwrap(), 1);
        assert_eq!(g.diagnostics.last().unwrap().1, "half done");
        drop(writer);
        let writer = Writer::create(&path).unwrap();
        writer.emit(&Event::Diag {
            text: "fresh".into(),
        });
        tail.poll(&mut g).unwrap();
        assert_eq!(g.diagnostics.len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn locate_accepts_a_path() {
        let dir = std::env::temp_dir().join(format!("kaos-graph-loc-{}", now_ms()));
        let path = dir.join("x.graph");
        Writer::create(&path).unwrap();
        assert_eq!(locate(path.to_str().unwrap()), Some(path.clone()));
        std::fs::remove_dir_all(&dir).ok();
    }
}
