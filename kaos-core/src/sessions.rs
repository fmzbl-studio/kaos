//! Durable chat sessions: the transcript you can leave and come back to.
//!
//! A session is the *conversation* — an ordered list of turns — not the
//! rendered screen. Folds, colours and spinners are presentation and are
//! deliberately not persisted; replaying a session restores what was said.
//!
//! The on-disk format is a small text record, so this module stays std-only
//! and works in the dependency-free core:
//!
//! ```text
//! id: 20260720-183045-0
//! model: claude:sonnet
//! cwd: /home/me/project
//! created: 1784570000
//! updated: 1784570450
//!
//! user\tInspect the parser
//! model\tThe parser has three stages…
//! ```
//!
//! Header lines are `key: value`; a blank line ends them. Each turn is one
//! line: a role, a tab, then the text with `\`, tab and newline escaped, so a
//! turn containing blank lines or its own `key: value` text can never be
//! mistaken for structure.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Who produced a turn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    User,
    Model,
}

impl Role {
    fn tag(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Model => "model",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "user" => Some(Role::User),
            "model" => Some(Role::Model),
            _ => None,
        }
    }
}

/// One thing said.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Turn {
    pub role: Role,
    pub text: String,
    /// Foldable model/tool work captured while producing this answer. It is
    /// kept beside the answer so a completed message can still reveal the
    /// reasoning and tool trace after the live child process is gone.
    pub trace: String,
    /// Unix seconds when this turn was recorded — the wall-clock stamp beside
    /// it. `0` for turns written before stamps existed, which is why the
    /// renderer treats zero as "no stamp" rather than as midnight in 1970.
    pub at: u64,
    /// How long this turn took to produce, in seconds. Meaningful on model
    /// turns; `0` on a user turn, which takes no time to say.
    pub took: u64,
}

/// A conversation, with enough context to resume it where it happened.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Session {
    pub id: String,
    pub model: String,
    pub cwd: String,
    pub created: u64,
    pub updated: u64,
    pub turns: Vec<Turn>,
    /// Whether this conversation's turns should carry the full Rebis
    /// reference (`ChatContext::augment_system_with_library`). Per session,
    /// the same way `model` is: a person choosing to reason about Rebis
    /// source in one conversation is not choosing it for every other one
    /// open at the same time. Defaults to `false` on a session created
    /// before this field existed — see `decode`.
    pub knowledge: bool,
    /// Whether the provider-side conversation this session is pinned to has
    /// already been created.
    ///
    /// The `claude` CLI distinguishes creating a session (`--session-id`) from
    /// continuing one (`--resume`) and refuses the first on an id it already
    /// has. Which one a turn wants was inferred from the transcript — "no model
    /// turn yet, so it has not been created" — and that inference is right
    /// until the two records disagree. They disagree in an ordinary way: a
    /// window closed while the first turn was in flight. The CLI created the
    /// session, Kaos never recorded the answer, and every turn afterwards
    /// re-made the same wrong inference from the same transcript, so the
    /// conversation could not be talked to at all: `Error: Session ID … is
    /// already in use.`, every time.
    ///
    /// Written down here instead, at the moment the turn goes out, so it
    /// survives the window that made it. Defaults to `false` on a session saved
    /// before this field existed, where the transcript is the only evidence
    /// there is — see `decode`, which falls back to it.
    pub external: bool,
    /// The registry record of a turn running in the BACKGROUND for this
    /// conversation, if one is.
    ///
    /// A chat turn is normally a child of the window, streaming down a pipe:
    /// closing the window kills it and its stream, so reopening showed the
    /// question with nothing under it and no way to find out what had happened.
    /// A background turn is detached instead — its own session, its output in
    /// the registry log — and this is the handle that survives to say so. A
    /// window opening on this session re-attaches to that record and reads the
    /// log from the start, which is what makes the turn resumable rather than
    /// merely surviving.
    ///
    /// Cleared when the turn is delivered. A record named here that the
    /// operating system no longer has is not an error: its log is still the
    /// transcript of what happened, which is the thing worth reading.
    pub background: Option<String>,
    /// For a btw — a side chat running in parallel with another
    /// conversation — the id of that main conversation. Each btw turn reads
    /// it as context and never writes to it. `None` for an ordinary chat.
    pub side_of: Option<String>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The stamp a session id is named for: this instant in milliseconds, and
/// never one this process has already handed out.
///
/// Separate from [`now`] because the two answer different questions. `created`
/// and `updated` are wall-clock facts a person reads, and repeating one is
/// harmless. An id is a NAME, and repeating one is two conversations sharing a
/// file and a provider session — so when the clock has not moved since the last
/// id, the stamp is advanced by a millisecond instead of repeated. That keeps
/// ids unique without changing their shape, and keeps them ordered, since the
/// borrowed millisecond is always one the clock has not reached yet.
fn now_millis() -> u128 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0) as u64;
    let mut previous = LAST.load(Ordering::Relaxed);
    loop {
        let stamp = now.max(previous.saturating_add(1));
        match LAST.compare_exchange_weak(previous, stamp, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return u128::from(stamp),
            Err(seen) => previous = seen,
        }
    }
}

/// The most of one turn's trace a session keeps.
///
/// A trace is the work behind an answer, kept to be searched with `recall`,
/// never re-sent whole. Unbounded, one turn stopped in the middle of a long
/// run of tool output was kept as 120 MB, and the whole transcript was read
/// and rewritten at that size on every later turn: Abraxas slowed to a crawl
/// and took the window's memory with it. The head says what the work set out
/// to do and the tail how it ended; the middle is said to be cut.
pub const MAX_TRACE_BYTES: usize = 256 * 1024;

/// The most trace bytes a whole session keeps across its turns.
///
/// Each turn is bounded by [`MAX_TRACE_BYTES`], but a long-lived conversation
/// carries hundreds of turns, so the sum grew to megabytes and every save
/// rewrote the whole file. Newest traces keep full bounded detail; once this
/// budget is spent, older traces fold to their omission marker.
pub const MAX_SESSION_TRACE_BYTES: usize = 2 * 1024 * 1024;

/// `trace` within `limit`: its head and tail, with how much of the middle was
/// left out. A tiny limit keeps only the omission marker.
#[must_use]
fn trace_within(trace: &str, limit: usize) -> String {
    if trace.len() <= limit {
        return trace.to_string();
    }
    if limit < 128 {
        return format!(
            "[\u{2026} {} bytes of this trace were not kept \u{2026}]",
            trace.len()
        );
    }
    let keep = limit / 2;
    let mut head = keep.min(trace.len());
    while head > 0 && !trace.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = trace.len() - keep;
    while tail < trace.len() && !trace.is_char_boundary(tail) {
        tail += 1;
    }
    format!(
        "{}\n\n[\u{2026} {} bytes of this trace were not kept \u{2026}]\n\n{}",
        &trace[..head],
        tail - head,
        &trace[tail..]
    )
}

/// `trace` within [`MAX_TRACE_BYTES`]: its head and tail, with how much of the
/// middle was left out.
#[must_use]
pub fn bounded_trace(trace: &str) -> String {
    trace_within(trace, MAX_TRACE_BYTES)
}

impl Session {
    /// Start a session. The id is time-ordered so listing newest-first is a
    /// reverse sort on the name alone, with no need to open every file.
    ///
    /// Stamped in MILLISECONDS, which is what every reader of this id already
    /// documented it to be. In seconds it was not unique: two chats opened in
    /// the same second in the same window got the same id, and an id is not
    /// merely a name here — it is the transcript's filename and the seed for
    /// the `claude` conversation UUID. Two chats then shared one file, each
    /// save overwriting the other's, and one provider conversation, so opening
    /// a second chat while a first was running was enough to lose one of them.
    ///
    /// Ordering survives the change: a millisecond stamp is thirteen digits
    /// where a second stamp is ten, and every second-stamped id was written
    /// before every millisecond-stamped one, so the byte order that lists them
    /// newest-last still matches the order they happened in.
    pub fn new(model: impl Into<String>, cwd: impl Into<String>) -> Self {
        let t = now();
        Self {
            id: format!("{}-{}", now_millis(), std::process::id()),
            model: model.into(),
            cwd: cwd.into(),
            created: t,
            updated: t,
            turns: Vec::new(),
            knowledge: false,
            external: false,
            background: None,
            side_of: None,
        }
    }

    pub fn push(&mut self, role: Role, text: impl Into<String>) {
        self.push_with_trace(role, text, "");
    }

    /// Add a turn and retain the optional streamed work that produced it.
    ///
    /// The trace is kept within [`MAX_TRACE_BYTES`] (see [`bounded_trace`]).
    /// User turns intentionally ignore `trace`; only model turns have a work
    /// stream to reveal.
    pub fn push_with_trace(
        &mut self,
        role: Role,
        text: impl Into<String>,
        trace: impl Into<String>,
    ) {
        let text = text.into();
        if text.trim().is_empty() {
            return;
        }
        self.turns.push(Turn {
            role,
            text,
            trace: if role == Role::Model {
                bounded_trace(&trace.into())
            } else {
                String::new()
            },
            // Stamped when the turn is recorded, which is when it happened.
            at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
            took: 0,
        });
        self.updated = now();
    }

    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }

    /// Whether this is a conversation worth keeping.
    ///
    /// A session with only model output — a command's stream flushed with
    /// nothing actually asked — is not a conversation, and saving it litters
    /// the resume list with untitled entries.
    pub fn is_conversation(&self) -> bool {
        self.turns.iter().any(|t| t.role == Role::User)
    }

    /// A one-line name, taken from the opening message.
    pub fn title(&self) -> String {
        let first = self
            .turns
            .iter()
            .find(|t| t.role == Role::User)
            .map(|t| t.text.as_str())
            .unwrap_or("(empty)");
        title_from_first_user(first)
    }

    pub fn encode(&self) -> String {
        let mut trace_limits = vec![0usize; self.turns.len()];
        let mut remaining_trace_bytes = MAX_SESSION_TRACE_BYTES;
        for (index, turn) in self.turns.iter().enumerate().rev() {
            if turn.role == Role::Model && !turn.trace.is_empty() {
                let keep = turn.trace.len().min(remaining_trace_bytes);
                trace_limits[index] = keep;
                remaining_trace_bytes -= keep;
            }
        }
        let mut s = String::new();
        s.push_str(&format!("id: {}\n", self.id));
        s.push_str(&format!("model: {}\n", self.model));
        s.push_str(&format!("cwd: {}\n", self.cwd));
        s.push_str(&format!("created: {}\n", self.created));
        s.push_str(&format!("updated: {}\n", self.updated));
        // The session browser only needs these two values plus the headers
        // above. Keeping them in the header lets it stop reading before the
        // transcript and retained traces, which can be many megabytes long.
        // Older records without the summary fields still use the complete
        // decoder in `Store::summary`, so this remains backwards compatible.
        s.push_str(&format!("title: {}\n", escape(&self.title())));
        s.push_str(&format!("turns: {}\n", self.turns.len()));
        // Only when true, so a session with the toggle off — every session
        // saved before this field existed, and the ordinary case afterward —
        // round-trips byte-for-byte through a load and a save, the same
        // reason a turn's `time`/`trace` lines are conditional below.
        if self.knowledge {
            s.push_str("knowledge: 1\n");
        }
        // Written whenever the transcript alone would give a different answer
        // than the field does.
        //
        // `decode` falls back to the transcript when this line is absent, so a
        // session saved before the field existed still reads correctly — but
        // that fallback is also what would make a round trip lossy: a session
        // holding a model turn and `external = false` would come back `true`.
        // Stating it in exactly that case keeps both properties, and keeps the
        // ordinary session (no answer yet, or an answer and a real provider
        // session) writing nothing at all.
        let implied = self.turns.iter().any(|turn| turn.role == Role::Model);
        if self.external {
            s.push_str("external: 1\n");
        } else if implied {
            s.push_str("external: 0\n");
        }
        // Conditional like the two above, and cleared when the turn lands, so a
        // conversation with nothing running in the background carries no line
        // about one.
        if let Some(process) = self.background.as_deref().filter(|id| !id.is_empty()) {
            s.push_str(&format!("background: {process}\n"));
        }
        // Only on a btw, so every other session round-trips unchanged.
        if let Some(main) = self.side_of.as_deref().filter(|id| !id.is_empty()) {
            s.push_str(&format!("side_of: {main}\n"));
        }
        s.push('\n');
        for (index, t) in self.turns.iter().enumerate() {
            s.push_str(t.role.tag());
            s.push('\t');
            s.push_str(&escape(&t.text));
            s.push('\n');
            // Emitted only when known, so a session written before stamps
            // existed round-trips byte-for-byte through a load and a save.
            if t.at != 0 || t.took != 0 {
                s.push_str(&format!("time\t{} {}\n", t.at, t.took));
            }
            if t.role == Role::Model && !t.trace.is_empty() {
                s.push_str("trace\t");
                let limit = trace_limits.get(index).copied().unwrap_or(MAX_TRACE_BYTES);
                if limit < t.trace.len() {
                    s.push_str(&escape(&trace_within(&t.trace, limit)));
                } else {
                    s.push_str(&escape(&t.trace));
                }
                s.push('\n');
            }
        }
        s
    }

    pub fn decode(text: &str) -> Result<Self, String> {
        let mut head: BTreeMap<&str, &str> = BTreeMap::new();
        let mut lines = text.lines();
        for line in lines.by_ref() {
            if line.is_empty() {
                break;
            }
            let (k, v) = line
                .split_once(HEADER_SEP)
                .ok_or_else(|| format!("bad header line: {line}"))?;
            head.insert(k.trim(), v.trim());
        }
        let mut turns: Vec<Turn> = Vec::new();
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let (role, body) = line
                .split_once('\t')
                .ok_or_else(|| format!("bad turn line: {line}"))?;
            if role == "time" {
                // Belongs to the turn above it, like a trace line does. An
                // unparseable stamp is dropped rather than failing the load: a
                // session is worth more than one timestamp.
                if let Some(turn) = turns.last_mut() {
                    let mut parts = body.split_whitespace();
                    turn.at = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                    turn.took = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                }
                continue;
            }
            if role == "trace" {
                if let Some(turn) = turns.last_mut().filter(|turn| turn.role == Role::Model) {
                    // Bounded on the way in too, so a transcript saved
                    // before the bound existed heals on its next save.
                    turn.trace = bounded_trace(&unescape(body));
                }
                continue;
            }
            let role = Role::parse(role).ok_or_else(|| format!("unknown role: {role}"))?;
            turns.push(Turn {
                role,
                text: unescape(body),
                trace: String::new(),
                at: 0,
                took: 0,
            });
        }
        Ok(Session {
            id: head.get("id").unwrap_or(&"").to_string(),
            model: head.get("model").unwrap_or(&"").to_string(),
            cwd: head.get("cwd").unwrap_or(&"").to_string(),
            created: head
                .get("created")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0),
            updated: head
                .get("updated")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0),
            // Absent (every session saved before this field existed) reads
            // as `false`, not as a parse error to paper over.
            knowledge: head.get("knowledge").is_some_and(|value| *value == "1"),
            // Absent means the session was saved before this was written down,
            // so fall back to the evidence that WAS being used: a conversation
            // with an answer in it has certainly created its provider session.
            // That is the same inference as before for old sessions and an
            // exact answer for new ones.
            background: head
                .get("background")
                .map(|value| (*value).to_string())
                .filter(|value| !value.is_empty()),
            side_of: head
                .get("side_of")
                .map(|value| (*value).to_string())
                .filter(|value| !value.is_empty()),
            external: head.get("external").map_or_else(
                || turns.iter().any(|turn| turn.role == Role::Model),
                |value| *value == "1",
            ),
            turns,
        })
    }
}

fn title_from_first_user(first: &str) -> String {
    let line = first.lines().next().unwrap_or("").trim();
    let mut out: String = line.chars().take(60).collect();
    if line.chars().count() > 60 {
        out.push('…');
    }
    if out.is_empty() {
        out.push_str("(empty)");
    }
    out
}

const HEADER_SEP: &str = ": ";

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// A session on disk, without reading its turns.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Summary {
    pub id: String,
    pub title: String,
    pub updated: u64,
    pub turns: usize,
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}  {} turns  {}", self.id, self.turns, self.title)
    }
}

/// Where sessions live.
#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// `~/.kaos/sessions`, alongside the sigil library; falls back to the
    /// working directory when there is no home.
    ///
    /// `KAOS_SESSION_DIR` redirects it. That override is not a preference — it
    /// is what keeps a test suite out of somebody's real conversations. Any
    /// code path that saves a chat reaches this store, so a test exercising one
    /// wrote a fixture into `~/.kaos/sessions` on every run; a few hundred
    /// runs later the history a person actually wanted was buried under
    /// identical copies of "and the dead letters?". A store that can be
    /// pointed elsewhere makes that structurally impossible rather than a rule
    /// each test has to remember.
    pub fn default_store() -> Self {
        if let Some(dir) = std::env::var_os("KAOS_SESSION_DIR")
            .map(PathBuf::from)
            .filter(|dir| !dir.as_os_str().is_empty())
        {
            return Self::new(dir);
        }
        let base = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        Self::new(base.join(".kaos").join("sessions"))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn save(&self, session: &Session) -> Result<(), String> {
        if !session.is_conversation() {
            return Ok(()); // nothing was actually said; leave no file behind
        }
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let path = self.path(&session.id);
        // Write then rename, so an interrupted save cannot truncate the
        // previous session.
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, session.encode()).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &path).map_err(|e| e.to_string())
    }

    pub fn load(&self, id: &str) -> Result<Session, String> {
        let text = fs::read_to_string(self.path(id)).map_err(|e| e.to_string())?;
        Session::decode(&text)
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        fs::remove_file(self.path(id)).map_err(|e| e.to_string())?;
        // Its memory index goes with it: a deleted turn must not stay a key
        // away.
        let index = crate::recall::memdex_dir(&self.dir, id);
        if index.exists() {
            fs::remove_dir_all(&index).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Every background turn any stored conversation is still owed.
    ///
    /// The registry reaper's answer to "is this dead record garbage?". A
    /// background chat turn writes its stream to the registry log and ENDS —
    /// that is the successful case — so by the time a window opens to read it,
    /// the record is dead and looks exactly like the two hundred corpses the
    /// reaper exists to clear. Reaping it deletes the log, which is the whole
    /// transcript of the turn, moments before the thing that was going to read
    /// it gets a chance.
    ///
    /// So the reaper asks. A record named here is not garbage; it is a turn
    /// somebody has not been shown yet. See
    /// [`Session::background`], which is cleared the moment it is delivered —
    /// so this list shrinks by itself and nothing accumulates.
    ///
    /// A directory of small files, read once per sweep, which is the same cost
    /// the reaper already pays per record.
    #[must_use]
    pub fn owed_background(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .path()
                    .extension()
                    .is_some_and(|extension| extension == "session")
            })
            .filter_map(|entry| fs::read_to_string(entry.path()).ok())
            .filter_map(|text| {
                // Only the header is needed, and a session file can be long.
                text.lines()
                    .take_while(|line| !line.is_empty())
                    .find_map(|line| line.strip_prefix("background: "))
                    .map(|value| value.trim().to_string())
            })
            .filter(|process| !process.is_empty())
            .collect()
    }

    /// Every stored session, newest first.
    pub fn list(&self) -> Vec<Summary> {
        let mut out = Vec::new();
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return out;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("session") {
                continue;
            }
            if let Ok(summary) = Self::summary(&path) {
                out.push(summary);
            }
        }
        out.sort_by(|a, b| b.updated.cmp(&a.updated).then(b.id.cmp(&a.id)));
        out
    }

    /// The most recently updated session, if any.
    pub fn latest(&self) -> Option<Summary> {
        self.list().into_iter().next()
    }

    /// Resolve what a user typed after `/chat resume`: nothing means the latest,
    /// a number means that position in the list, otherwise an id prefix.
    pub fn resolve(&self, what: &str) -> Option<Summary> {
        let what = what.trim();
        let list = self.list();
        if what.is_empty() {
            return list.into_iter().next();
        }
        if let Ok(n) = what.parse::<usize>() {
            if n >= 1 {
                return list.into_iter().nth(n - 1);
            }
        }
        list.into_iter().find(|s| s.id.starts_with(what))
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.session"))
    }

    /// Read the compact header used by session browsers. Sessions written
    /// before `title` and `turns` existed fall back to the complete decoder;
    /// every newly saved session stops at the first blank line.
    fn summary(path: &Path) -> Result<Summary, String> {
        let file = fs::File::open(path).map_err(|error| error.to_string())?;
        let mut reader = BufReader::new(file);
        let mut line = String::new();
        let mut id = None;
        let mut title = None;
        let mut updated = None;
        let mut turns = None;

        loop {
            line.clear();
            if reader
                .read_line(&mut line)
                .map_err(|error| error.to_string())?
                == 0
            {
                break;
            }
            let line = line.trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                break;
            }
            let Some((key, value)) = line.split_once(HEADER_SEP) else {
                return Err(format!("bad header line: {line}"));
            };
            match key.trim() {
                "id" => id = Some(value.trim().to_string()),
                "updated" => updated = value.trim().parse().ok(),
                "title" => title = Some(unescape(value.trim())),
                "turns" => turns = value.trim().parse().ok(),
                _ => {}
            }
        }

        if let (Some(id), Some(title), Some(updated), Some(turns)) =
            (id.as_ref(), title, updated, turns)
        {
            if !id.is_empty() {
                return Ok(Summary {
                    id: id.clone(),
                    title,
                    updated,
                    turns,
                });
            }
        }

        // Compatibility path for records written before summary headers. Scan
        // the body once with a reused buffer, retaining only its first user
        // line and the number of turns. This avoids materialising every turn
        // and unescaping large model traces merely to draw the browser.
        let mut body = Vec::new();
        let mut legacy_title = None;
        let mut legacy_turns = 0;
        loop {
            body.clear();
            if reader
                .read_until(b'\n', &mut body)
                .map_err(|error| error.to_string())?
                == 0
            {
                break;
            }
            while body
                .last()
                .is_some_and(|byte| matches!(byte, b'\r' | b'\n'))
            {
                body.pop();
            }
            if body.is_empty() {
                continue;
            }
            let Some(tab) = body.iter().position(|byte| *byte == b'\t') else {
                return Err("bad turn line in session".to_string());
            };
            match &body[..tab] {
                b"user" => {
                    legacy_turns += 1;
                    if legacy_title.is_none() {
                        let text = std::str::from_utf8(&body[tab + 1..])
                            .map_err(|error| error.to_string())?;
                        legacy_title = Some(title_from_first_user(&unescape(text)));
                    }
                }
                b"model" => legacy_turns += 1,
                b"time" | b"trace" => {}
                _ => return Err("unknown role in session".to_string()),
            }
        }
        let id = id.filter(|id| !id.is_empty()).ok_or("session has no id")?;
        Ok(Summary {
            id,
            title: legacy_title.unwrap_or_else(|| "(empty)".to_string()),
            updated: updated.unwrap_or(0),
            turns: legacy_turns,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(name: &str) -> Store {
        let dir =
            std::env::temp_dir().join(format!("kaos-sessions-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Store::new(dir)
    }

    fn sample() -> Session {
        let mut s = Session::new("claude:sonnet", "/tmp/project");
        s.push(Role::User, "Inspect the parser");
        s.push(Role::Model, "It has three stages.");
        s
    }

    /// A turn's stamp and its cost survive a save and a load, and a session
    /// written before either existed still loads.
    #[test]
    fn a_turns_time_round_trips_and_older_sessions_still_load() {
        let mut session = Session::new("m", "/tmp");
        session.push(Role::User, "ask");
        session.push_with_trace(Role::Model, "answer", "trace");
        session.turns[1].took = 137;
        let at = session.turns[1].at;
        let back = Session::decode(&session.encode()).expect("decodes");
        assert_eq!(back.turns[1].took, 137);
        assert_eq!(back.turns[1].at, at);
        assert_eq!(back.turns[1].trace, "trace");

        // The format before stamps: no `time` line at all.
        let old = "id: x\nmodel: m\ncwd: /tmp\ncreated: 1\nupdated: 1\n\nuser\task\n";
        let loaded = Session::decode(old).expect("an older session still loads");
        assert_eq!(loaded.turns.len(), 1);
        assert_eq!(loaded.turns[0].at, 0, "unstamped, not 1970");
        assert!(
            crate::run_model::stamp(0).is_none(),
            "an unstamped turn shows no clock rather than midnight"
        );
    }

    #[test]
    fn knowledge_round_trips_and_a_session_saved_before_it_existed_still_loads() {
        let mut on = sample();
        on.knowledge = true;
        let back = Session::decode(&on.encode()).expect("decodes");
        assert!(back.knowledge);

        let off = sample();
        assert!(!off.knowledge, "the field's own default");
        let back = Session::decode(&off.encode()).expect("decodes");
        assert!(
            !back.knowledge,
            "off round-trips too, not just the absence case below"
        );

        // The format before this field existed: no `knowledge` line at all.
        let old = "id: x\nmodel: m\ncwd: /tmp\ncreated: 1\nupdated: 1\n\nuser\task\n";
        let loaded = Session::decode(old).expect("an older session still loads");
        assert!(!loaded.knowledge, "absent reads as off, not as an error");
    }

    /// The two fields a conversation needs in order to be picked up again.
    ///
    /// `external` is why a reopened chat could not be talked to at all: the
    /// provider session had been created, nothing here recorded it, and every
    /// later turn asked to create it again and was refused. `background` is the
    /// handle on a turn that is still working after the window closed.
    #[test]
    fn a_reopened_conversation_remembers_its_provider_session_and_its_background_turn() {
        let mut session = Session::new("claude:opus5", "/tmp/project");
        session.external = true;
        session.background = Some("18f3c2a1".to_string());
        session.push(Role::User, "keep going");
        let back = Session::decode(&session.encode()).expect("decode");
        assert!(back.external, "the provider session exists; resume it");
        assert_eq!(back.background.as_deref(), Some("18f3c2a1"));

        // Delivered: nothing is running in the background any more, and the
        // line goes away rather than naming a record that has been reaped.
        session.background = None;
        let encoded = session.encode();
        assert!(!encoded.contains("background:"), "{encoded}");
        assert_eq!(Session::decode(&encoded).expect("decode").background, None);

        // Saved before either field existed. `external` falls back to the
        // evidence that was being used before it was written down — an answer
        // in the transcript — and `background` to nothing at all.
        let old =
            "id: 1\nmodel: m\ncwd: /\ncreated: 1\nupdated: 1\n\nuser\tasked\nmodel\tanswered\n";
        let loaded = Session::decode(old).expect("decode");
        assert!(
            loaded.external,
            "an answered conversation had certainly created its session"
        );
        assert_eq!(loaded.background, None);
        let fresh =
            Session::decode("id: 1\nmodel: m\ncwd: /\ncreated: 1\nupdated: 1\n\nuser\tasked\n")
                .expect("decode");
        assert!(!fresh.external, "asked, never answered, nothing to resume");
    }

    /// The reaper must not delete the transcript of a turn nobody has read.
    ///
    /// A background chat turn writes its stream to the registry log and exits —
    /// that is what SUCCESS looks like — so its record is dead and looks exactly
    /// like the corpses the reaper exists to clear. This is the list that tells
    /// the two apart.
    #[test]
    fn the_store_can_say_which_background_turns_are_still_owed() {
        let dir = std::env::temp_dir().join(format!(
            "kaos-owed-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::new(&dir);

        let mut owed = Session::new("m", "/tmp");
        owed.push(Role::User, "keep going");
        owed.background = Some("18f3c2a1".to_string());
        store.save(&owed).expect("save");

        let mut delivered = Session::new("m", "/tmp");
        delivered.id = format!("{}-other", delivered.id);
        delivered.push(Role::User, "and this one landed");
        delivered.push(Role::Model, "here you go");
        store.save(&delivered).expect("save");

        assert_eq!(
            store.owed_background(),
            vec!["18f3c2a1".to_string()],
            "only the turn nobody has been shown yet"
        );

        // Delivered: the handle is cleared, so the list empties itself rather
        // than pinning records in the registry forever.
        owed.background = None;
        store.save(&owed).expect("save");
        assert!(store.owed_background().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two chats opened at once are two conversations.
    ///
    /// The id is the transcript's filename and the seed for the provider
    /// conversation's UUID, so a repeat is not a cosmetic collision: the two
    /// chats shared one file, each save erasing the other's turns, and one
    /// `claude` session, so whichever created it second was refused. Opening a
    /// second chat while a first was running was enough to do it.
    #[test]
    fn sessions_made_back_to_back_get_different_ids() {
        let ids: Vec<String> = (0..64).map(|_| Session::new("m", "/c").id).collect();
        let unique: std::collections::BTreeSet<&String> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len(), "ids repeated: {ids:?}");
        // And still time-ordered, which is what listing newest-first rests on.
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(sorted, ids, "ids must be ascending in creation order");
    }

    #[test]
    fn encode_decode_round_trips() {
        let s = sample();
        let back = Session::decode(&s.encode()).unwrap();
        assert_eq!(s, back);
    }

    #[test]
    fn a_btw_remembers_the_conversation_it_runs_beside() {
        let mut s = sample();
        assert!(
            !s.encode().contains("side_of"),
            "an ordinary chat writes no line for it"
        );
        s.side_of = Some("1791676247654-973753".into());
        let back = Session::decode(&s.encode()).unwrap();
        assert_eq!(back.side_of.as_deref(), Some("1791676247654-973753"));
        assert_eq!(s, back);
    }

    #[test]
    fn completed_model_work_round_trips_beside_its_answer() {
        let mut s = Session::new("ollama:qwen3.6:35b", "/tmp/project");
        s.push(Role::User, "write the program");
        s.push_with_trace(
            Role::Model,
            "Here is the summary.",
            "\u{1e}FOLD_OPEN\u{1f}model turn 1\nmodel    generated code\n\u{1e}FOLD_CLOSE",
        );
        let back = Session::decode(&s.encode()).unwrap();
        assert_eq!(back.turns[1].text, "Here is the summary.");
        assert_eq!(back.turns[1].trace, s.turns[1].trace);
    }

    #[test]
    fn text_with_structure_characters_survives() {
        // Newlines, tabs, backslashes, and text that looks like a header or a
        // turn line must all come back byte-identical.
        let mut s = Session::new("m", "/c");
        s.push(Role::User, "line one\nline two\n\nid: not-a-header");
        s.push(Role::Model, "col\tcol\\end\r\nuser\tnot-a-turn");
        let back = Session::decode(&s.encode()).unwrap();
        assert_eq!(s.turns, back.turns);
    }

    #[test]
    fn blank_turns_are_not_recorded() {
        let mut s = Session::new("m", "/c");
        s.push(Role::User, "   \n  ");
        assert!(s.is_empty());
    }

    #[test]
    fn title_comes_from_the_first_user_line() {
        let mut s = Session::new("m", "/c");
        s.push(Role::Model, "a greeting nobody asked for");
        s.push(Role::User, "fix the cancellation bug\nmore detail");
        assert_eq!(s.title(), "fix the cancellation bug");
    }

    #[test]
    fn long_titles_are_clipped() {
        let mut s = Session::new("m", "/c");
        s.push(Role::User, "x".repeat(200));
        let t = s.title();
        assert_eq!(t.chars().count(), 61); // 60 + ellipsis
        assert!(t.ends_with('…'));
    }

    #[test]
    fn empty_session_has_a_title() {
        assert_eq!(Session::new("m", "/c").title(), "(empty)");
    }

    /// A runaway trace is kept as its head and tail, on the way in and when
    /// an old transcript holding one is read back.
    #[test]
    fn a_whole_session_keeps_only_a_bounded_total_of_old_traces() {
        let mut s = Session::new("m", "/tmp");
        for n in 0..20 {
            let trace = format!("turn {n} {}", "x".repeat(200 * 1024));
            s.push_with_trace(Role::Model, format!("answer {n}"), trace);
        }
        let encoded = s.encode();
        assert!(
            encoded.len() < MAX_SESSION_TRACE_BYTES + 400 * 1024,
            "session encoding stays bounded, got {} bytes",
            encoded.len()
        );
        let back = Session::decode(&encoded).unwrap();
        assert_eq!(back.turns.len(), 20);
        assert!(back.turns.last().unwrap().trace.starts_with("turn 19 "));
        let old = &back.turns[0].trace;
        assert!(old.contains("bytes of this trace were not kept"), "{old}");
        assert!(old.len() < 1024);
    }

    #[test]
    fn a_trace_is_kept_within_its_bound() {
        let huge = format!("began here {}ended here", "x".repeat(MAX_TRACE_BYTES * 3));
        let mut s = Session::new("m", ".");
        s.push(Role::User, "go");
        s.push_with_trace(Role::Model, "stopped", huge.clone());
        let kept = &s.turns[1].trace;
        assert!(kept.len() < MAX_TRACE_BYTES + 200, "{}", kept.len());
        assert!(kept.starts_with("began here") && kept.ends_with("ended here"));
        assert!(kept.contains("bytes of this trace were not kept"));

        // A transcript written before the bound, read back, is bounded.
        s.turns[1].trace = huge;
        let back = Session::decode(&s.encode()).unwrap();
        assert!(back.turns[1].trace.len() < MAX_TRACE_BYTES + 200);
        assert_eq!(bounded_trace("short"), "short");
    }

    #[test]
    fn save_load_delete() {
        let store = temp_store("crud");
        let s = sample();
        store.save(&s).unwrap();
        assert_eq!(store.load(&s.id).unwrap(), s);
        store.delete(&s.id).unwrap();
        assert!(store.load(&s.id).is_err());
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn a_session_with_only_model_output_is_not_saved() {
        // A command's stream flushed with nothing asked is not a conversation.
        let store = temp_store("modelonly");
        let mut s = Session::new("m", "/c");
        s.push(Role::Model, "some streamed output");
        assert!(!s.is_conversation());
        store.save(&s).unwrap();
        assert!(store.list().is_empty());
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn an_empty_session_leaves_no_file() {
        let store = temp_store("empty");
        let s = Session::new("m", "/c");
        store.save(&s).unwrap();
        assert!(store.list().is_empty());
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn list_is_newest_first() {
        let store = temp_store("order");
        for (i, text) in ["oldest", "middle", "newest"].iter().enumerate() {
            let mut s = Session::new("m", "/c");
            s.id = format!("id-{i}");
            s.push(Role::User, *text);
            s.updated = 1000 + i as u64;
            store.save(&s).unwrap();
        }
        let titles: Vec<String> = store.list().into_iter().map(|s| s.title).collect();
        assert_eq!(titles, vec!["newest", "middle", "oldest"]);
        assert_eq!(store.latest().unwrap().title, "newest");
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn current_session_summaries_do_not_decode_the_transcript() {
        let store = temp_store("summary-header");
        fs::create_dir_all(store.dir()).unwrap();
        fs::write(
            store.dir().join("fast.session"),
            "id: fast\nmodel: m\ncwd: /\ncreated: 1\nupdated: 42\ntitle: Large\\tchat\nturns: 9000\n\nthis body is intentionally not a valid turn\n",
        )
        .unwrap();

        let list = store.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "fast");
        assert_eq!(list[0].title, "Large\tchat");
        assert_eq!(list[0].turns, 9000);
        assert_eq!(list[0].updated, 42);
        assert!(
            store.load("fast").is_err(),
            "the malformed body proves listing used only the compact header"
        );
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn resolve_accepts_nothing_a_number_or_an_id_prefix() {
        let store = temp_store("resolve");
        for (i, text) in ["a", "b"].iter().enumerate() {
            let mut s = Session::new("m", "/c");
            s.id = format!("session-{i}");
            s.push(Role::User, *text);
            s.updated = 100 + i as u64;
            store.save(&s).unwrap();
        }
        assert_eq!(store.resolve("").unwrap().title, "b"); // latest
        assert_eq!(store.resolve("1").unwrap().title, "b"); // first listed
        assert_eq!(store.resolve("2").unwrap().title, "a");
        assert_eq!(store.resolve("session-0").unwrap().title, "a");
        assert!(store.resolve("nope").is_none());
        assert!(store.resolve("99").is_none());
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn listing_a_missing_directory_is_empty_not_an_error() {
        assert!(Store::new("/nonexistent/kaos/sessions").list().is_empty());
    }

    #[test]
    fn unreadable_entries_are_skipped_rather_than_failing_the_list() {
        let store = temp_store("junk");
        fs::create_dir_all(store.dir()).unwrap();
        fs::write(store.dir().join("broken.session"), "not a session\x00").unwrap();
        fs::write(store.dir().join("ignored.txt"), "irrelevant").unwrap();
        let good = sample();
        store.save(&good).unwrap();
        let list = store.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, good.id);
        let _ = fs::remove_dir_all(store.dir());
    }
}
