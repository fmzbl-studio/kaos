//! Portable prompt checkpoints: replay a completed run without repeating its
//! model calls, and package one run into a single file a host can move.
//!
//! The addressing this needs already exists: [`ExecutionScope`] is the
//! stable structural position of every prompt an orchestration fires, and
//! [`Oracle::try_fire_call`] is the one seam every fired prompt passes
//! through, `(scope, call)` in hand. A host that remembers the answer at
//! each `(scope, call)` can re-enter the same program from its own source and
//! skip straight past every prompt that already has one — that is the whole
//! of checkpointing, and none of it needs a model, a file format opinion
//! from the host, or anything outside what this crate already computes.
//!
//! What was missing was doing it *here*, once, instead of inside every host
//! that wants it. `Cargo.toml` says hosts are plural ("kaos, abraxas"), and
//! before this module each one that wanted to survive a restart had to
//! reimplement replay-then-record from nothing. [`Journal`] and
//! [`Checkpointed`] are that implementation, done once. [`Bundle`] goes one
//! step further: a checkpoint that lives only at a path a host chose is not
//! something you can hand to another machine. A bundle is the program's
//! source and its journal — everything needed to re-enter the same run from
//! the same cut — in one file, plus a slot for whatever else the host wants
//! to carry along without this module needing an opinion about what that is.
//!
//! Zero dependencies, matching the rest of this crate: hand-rolled hex and
//! length-prefixed framing rather than a serialization crate, so the format
//! is exactly as auditable as everything else here — read the bytes, read
//! this file, and there is nothing else to trust.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use crate::eval::{Attachment, ExecutionScope, Oracle, Thinking};
use crate::syntax::Effort;

const JOURNAL_HEADER: &str = "KAOS_REBIS_PROMPTS_V2";
const BUNDLE_HEADER: &str = "KAOS_REBIS_BUNDLE_V1";
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// One completed (or attempted) prompt boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Entry {
    /// [`ExecutionScope::to_string`]'s output — "root", or "s0:b1/s2:b0" for
    /// a nested branch. Stored as text rather than reconstructed back into
    /// an `ExecutionScope`, because a journal never needs to walk a scope's
    /// structure, only to compare two of them for equality — and the
    /// `Display` form already does that injectively (two scopes are the same
    /// position iff their strings match), so parsing one back apart would be
    /// machinery this module has no use for.
    scope: String,
    call: usize,
    prompt: String,
    answer: Option<String>,
}

/// Result of looking for one already-completed prompt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Replay {
    /// This position has no recorded answer; fire it normally.
    Miss,
    /// Return this answer without calling the model again.
    Hit(Option<String>),
}

/// A prompt journal: every completed boundary of one run, keyed by exactly
/// where in the program it happened.
///
/// One file, always — including every nested branch. A square's branches
/// each get their own [`ExecutionScope`], and a program that routes through
/// `(/ model (: low (...)))` at all touches almost none of its prompts at
/// the root scope, so "checkpoint the root and shrug at everything nested"
/// checkpoints almost nothing. Keying every entry by `(scope, call)` in the
/// same map, instead of routing non-root scopes to a sidecar file per
/// branch, is what makes a journal something you can hand someone as one
/// file instead of a file plus a directory that has to travel with it in
/// lock-step.
pub struct Journal {
    path: Option<PathBuf>,
    entries: Mutex<Vec<Entry>>,
}

impl Journal {
    /// An empty, unpersisted journal — every position is a [`Replay::Miss`]
    /// and [`Journal::record`] keeps entries in memory only. For tests, and
    /// for a host that wants replay semantics without a file behind them.
    #[must_use]
    pub fn new() -> Self {
        Self {
            path: None,
            entries: Mutex::new(Vec::new()),
        }
    }

    /// Open the journal at `path`, loading what is already there.
    ///
    /// A missing file is not an error — it is a run that has not checkpointed
    /// yet — so this always succeeds with whatever could be read, empty if
    /// nothing could. Every [`Journal::record`] after this persists back to
    /// the same path, atomically, so a killed process leaves either the
    /// previous complete state or the new one and never a partial entry.
    #[must_use]
    pub fn open(path: PathBuf) -> Self {
        let entries = load(&path).unwrap_or_default();
        Self {
            path: Some(path),
            entries: Mutex::new(entries),
        }
    }

    /// Replay an exact prompt at a completed `(scope, call)`.
    ///
    /// A structural divergence — the prompt text at this position no longer
    /// matches what was recorded — invalidates this entry and everything
    /// after it *at this scope*: earlier completed calls, and every other
    /// scope's entries, remain safe to replay untouched.
    #[must_use]
    pub fn replay(&self, scope: &ExecutionScope, call: usize, prompt: &str) -> Replay {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let scope = scope.to_string();
        let Some(position) = entries
            .iter()
            .position(|entry| entry.scope == scope && entry.call == call)
        else {
            return Replay::Miss;
        };
        if entries[position].prompt == prompt {
            return Replay::Hit(entries[position].answer.clone());
        }
        // Diverged: drop this entry and every later entry recorded at the
        // same scope (position within the scope's own sequence, not within
        // the file), then persist the trim before asking again.
        let cut = entries
            .iter()
            .position(|entry| entry.scope == scope && entry.call >= call)
            .unwrap_or(entries.len());
        entries.truncate(cut);
        let _ = self.persist(&entries);
        Replay::Miss
    }

    /// Commit a completed prompt boundary before its answer returns to the
    /// caller. The write is an atomic replacement, so a disappearing process
    /// leaves either the previous complete boundary or the new one.
    ///
    /// # Errors
    ///
    /// Returns a message when the sequence at this scope is discontinuous
    /// (recording call 2 before call 0 or 1 exists for the same scope) or
    /// when the underlying write fails. A discontinuous sequence is a caller
    /// bug — [`Checkpointed`] never produces one — surfaced rather than
    /// silently accepted, because a gap would make a later [`Journal::replay`]
    /// answer a call from the wrong position.
    pub fn record(
        &self,
        scope: &ExecutionScope,
        call: usize,
        prompt: &str,
        answer: Option<&str>,
    ) -> Result<(), String> {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let scope_text = scope.to_string();
        let existing = entries
            .iter()
            .filter(|entry| entry.scope == scope_text)
            .count();
        if existing != call {
            return Err(format!(
                "prompt checkpoint sequence is discontinuous at scope {scope_text}, step {}",
                call + 1
            ));
        }
        entries.push(Entry {
            scope: scope_text,
            call,
            prompt: prompt.to_string(),
            answer: answer.map(str::to_string),
        });
        self.persist(&entries)
    }

    /// Drop each scope's trailing unanswered entries, so a resumed run
    /// retries them instead of replaying the nothing they recorded.
    ///
    /// Ordinary [`Journal::replay`] deliberately treats an unanswered
    /// boundary as done — `None` is a real outcome here, it cost a call to
    /// establish, and re-firing could answer differently, which would make a
    /// resumed run diverge from the one it is continuing. That is right for
    /// a resume after a pause, a kill, or a spent budget.
    ///
    /// It is wrong for the one case this exists for: a run paused AT A
    /// FAILURE, resumed by a person who is not asking to re-enact it. This
    /// applies to every scope independently — including nested branches,
    /// which the sidecar-file design this replaces never revisited on resume
    /// at all, so a failed branch call stayed failed forever even after the
    /// scope that spawned it retried everything else.
    ///
    /// Returns how many entries were dropped.
    pub fn discard_unanswered_tail(&self) -> usize {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = entries.len();
        // Per scope, keep only up to and including the last ANSWERED entry;
        // drop every entry after it at that same scope. Order across scopes
        // does not matter — only each scope's own trailing run does.
        let mut last_answered: BTreeMap<String, usize> = BTreeMap::new();
        for (index, entry) in entries.iter().enumerate() {
            if entry.answer.is_some() {
                last_answered.insert(entry.scope.clone(), index);
            }
        }
        let mut kept = Vec::with_capacity(entries.len());
        for (index, entry) in entries.iter().enumerate() {
            let keep = match last_answered.get(&entry.scope) {
                Some(&last) => index <= last,
                None => false,
            };
            if keep {
                kept.push(entry.clone());
            }
        }
        let dropped = before - kept.len();
        if dropped > 0 {
            *entries = kept;
            let _ = self.persist(&entries);
        }
        dropped
    }

    /// Write every entry to `path`, atomically, regardless of the path this
    /// journal opened with.
    ///
    /// # Errors
    ///
    /// Returns a message when the write or the commit rename fails.
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        persist_path(path, &entries)
    }

    fn persist(&self, entries: &[Entry]) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        persist_path(path, entries)
    }

    /// Encode every entry as the journal section of a [`Bundle`], without
    /// touching disk.
    fn encode(&self) -> Vec<u8> {
        let entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        encode_entries(&entries).into_bytes()
    }
}

impl Default for Journal {
    fn default() -> Self {
        Self::new()
    }
}

fn encode_entries(entries: &[Entry]) -> String {
    let mut encoded = String::from(JOURNAL_HEADER);
    encoded.push('\n');
    for entry in entries {
        encoded.push_str(&entry.scope);
        encoded.push('\t');
        let _ = write!(encoded, "{}", entry.call);
        encoded.push('\t');
        encoded.push_str(&hex_encode(entry.prompt.as_bytes()));
        encoded.push('\t');
        match &entry.answer {
            Some(answer) => {
                encoded.push('S');
                encoded.push_str(&hex_encode(answer.as_bytes()));
            }
            None => encoded.push('N'),
        }
        encoded.push('\n');
    }
    encoded
}

fn decode_entries(encoded: &str) -> Result<Vec<Entry>, String> {
    let mut lines = encoded.lines();
    if lines.next() != Some(JOURNAL_HEADER) {
        return Err("unrecognized prompt checkpoint format".to_string());
    }
    lines
        .enumerate()
        .map(|(index, line)| {
            let mut fields = line.splitn(4, '\t');
            let scope = fields
                .next()
                .ok_or_else(|| format!("invalid prompt checkpoint entry {}", index + 1))?
                .to_string();
            let call: usize = fields
                .next()
                .ok_or_else(|| format!("invalid prompt checkpoint entry {}", index + 1))?
                .parse()
                .map_err(|_| format!("invalid prompt checkpoint step {}", index + 1))?;
            let prompt = fields
                .next()
                .ok_or_else(|| format!("invalid prompt checkpoint entry {}", index + 1))?;
            let prompt = String::from_utf8(hex_decode(prompt)?)
                .map_err(|_| format!("prompt checkpoint entry {} is not UTF-8", index + 1))?;
            let answer = fields
                .next()
                .ok_or_else(|| format!("invalid prompt checkpoint entry {}", index + 1))?;
            let answer = match answer.as_bytes().first() {
                Some(b'N') if answer.len() == 1 => None,
                Some(b'S') => {
                    Some(String::from_utf8(hex_decode(&answer[1..])?).map_err(|_| {
                        format!("prompt checkpoint answer {} is not UTF-8", index + 1)
                    })?)
                }
                _ => return Err(format!("invalid prompt checkpoint answer {}", index + 1)),
            };
            Ok(Entry {
                scope,
                call,
                prompt,
                answer,
            })
        })
        .collect()
}

fn load(path: &Path) -> Result<Vec<Entry>, String> {
    let encoded = match std::fs::read_to_string(path) {
        Ok(encoded) => encoded,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("could not read prompt checkpoint: {error}")),
    };
    decode_entries(&encoded)
}

fn persist_path(path: &Path, entries: &[Entry]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("could not create prompt checkpoint directory: {error}"))?;
    }
    let encoded = encode_entries(entries);
    let temporary = PathBuf::from(format!(
        "{}.tmp.{}.{}",
        path.display(),
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&temporary, encoded)
        .map_err(|error| format!("could not write prompt checkpoint: {error}"))?;
    std::fs::rename(&temporary, path)
        .map_err(|error| format!("could not commit prompt checkpoint: {error}"))
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(encoded, "{byte:02x}");
    }
    encoded
}

fn hex_decode(encoded: &str) -> Result<Vec<u8>, String> {
    if !encoded.len().is_multiple_of(2) {
        return Err("odd-length data in prompt checkpoint".to_string());
    }
    encoded
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let digits = std::str::from_utf8(pair).expect("hex digits are ASCII");
            u8::from_str_radix(digits, 16)
                .map_err(|_| "non-hex data in prompt checkpoint".to_string())
        })
        .collect()
}

/// An [`Oracle`] that checkpoints every call through `journal` around
/// whatever `inner` actually does.
///
/// Orchestration enters through [`Oracle::try_fire_call`]. Replay and recording
/// use the original prompt; the inner host receives the typed input span and
/// may project that data only for its provider. The legacy effort entry point
/// remains checkpointed for callers using it directly. A host adopts this
/// behavior by wrapping its oracle and retaining the journal.
///
/// Every other method — the shallower `try_fire_*` rungs, `permits_model`,
/// `mediate`, `begin_parallel`, `finish_parallel` — forwards to `inner`
/// unchanged rather than falling through to `Oracle`'s own defaults. Without
/// that, wrapping a host that answers `[check]` or metes out its own model
/// permissions would silently discard that behaviour: `Oracle`'s trait
/// defaults (`Mediation::Declined`, `permits_model` always `true`, ...) would
/// win instead of what `inner` actually implements, for every method this
/// struct did not bother to repeat.
pub struct Checkpointed<'a, O: Oracle> {
    inner: &'a O,
    journal: &'a Journal,
}

impl<'a, O: Oracle> Checkpointed<'a, O> {
    /// Wrap `inner` so every call it would otherwise make is checkpointed
    /// through `journal` first.
    #[must_use]
    pub fn new(inner: &'a O, journal: &'a Journal) -> Self {
        Self { inner, journal }
    }
}

impl<O: Oracle> Oracle for Checkpointed<'_, O> {
    fn try_fire_call(&self, request: crate::OracleCall<'_>) -> Result<Option<String>, String> {
        if let Replay::Hit(answer) =
            self.journal
                .replay(request.scope, request.call, request.prompt)
        {
            return Ok(answer);
        }
        let answer = self.inner.try_fire_call(request)?;
        self.journal.record(
            request.scope,
            request.call,
            request.prompt,
            answer.as_deref(),
        )?;
        Ok(answer)
    }

    fn fire(&self, prompt: &str) -> Option<String> {
        self.inner.fire(prompt)
    }

    /// Learned functions are forwarded, not journaled: a learner is meant to
    /// change between runs, so a resumed run asks it again (and a recall it
    /// declines falls back to the block, whose prompts ARE journaled).
    fn try_recall(&self, call: crate::LearnCall<'_>) -> Result<Option<String>, String> {
        self.inner.try_recall(call)
    }

    fn observe(&self, call: crate::LearnCall<'_>, answer: &str) {
        self.inner.observe(call, answer);
    }

    fn observe_trace(&self, call: crate::LearnCall<'_>, answer: &str, nodes: &[crate::NodeAnswer]) {
        self.inner.observe_trace(call, answer, nodes);
    }

    fn try_fire(&self, prompt: &str) -> Result<Option<String>, String> {
        self.inner.try_fire(prompt)
    }

    fn try_fire_scoped(
        &self,
        prompt: &str,
        scope: &ExecutionScope,
        call: usize,
    ) -> Result<Option<String>, String> {
        self.inner.try_fire_scoped(prompt, scope, call)
    }

    fn try_fire_routed(
        &self,
        prompt: &str,
        model: Option<&str>,
        scope: &ExecutionScope,
        call: usize,
    ) -> Result<Option<String>, String> {
        self.inner.try_fire_routed(prompt, model, scope, call)
    }

    fn try_fire_attached(
        &self,
        prompt: &str,
        attached: &[Attachment],
        model: Option<&str>,
        scope: &ExecutionScope,
        call: usize,
    ) -> Result<Option<String>, String> {
        self.inner
            .try_fire_attached(prompt, attached, model, scope, call)
    }

    fn try_fire_thinking(
        &self,
        prompt: &str,
        attached: &[Attachment],
        model: Option<&str>,
        thinking: Thinking,
        scope: &ExecutionScope,
        call: usize,
    ) -> Result<Option<String>, String> {
        self.inner
            .try_fire_thinking(prompt, attached, model, thinking, scope, call)
    }

    #[allow(clippy::too_many_arguments)]
    fn try_fire_effort(
        &self,
        prompt: &str,
        attached: &[Attachment],
        model: Option<&str>,
        thinking: Thinking,
        effort: Option<Effort>,
        scope: &ExecutionScope,
        call: usize,
    ) -> Result<Option<String>, String> {
        if let Replay::Hit(answer) = self.journal.replay(scope, call, prompt) {
            return Ok(answer);
        }
        let answer = self
            .inner
            .try_fire_effort(prompt, attached, model, thinking, effort, scope, call)?;
        self.journal
            .record(scope, call, prompt, answer.as_deref())?;
        Ok(answer)
    }

    fn permits_model(&self, model: &str) -> bool {
        self.inner.permits_model(model)
    }

    fn mediate(&self, mediator: &str, branches: &[String]) -> crate::eval::Mediation {
        self.inner.mediate(mediator, branches)
    }

    fn begin_parallel(
        &self,
        parent: &ExecutionScope,
        children: &[ExecutionScope],
    ) -> Result<bool, String> {
        self.inner.begin_parallel(parent, children)
    }

    fn finish_parallel(
        &self,
        parent: &ExecutionScope,
        children: &[ExecutionScope],
    ) -> Result<(), String> {
        self.inner.finish_parallel(parent, children)
    }
}

/// A run packaged into one file: the program source, its prompt journal, and
/// a slot for whatever else the host wants to carry.
///
/// The `trailer` is deliberately opaque. This crate does not do I/O, does not
/// run tools, and does not know what a host calls a "transcript" or a "run
/// row" — but a host that wants ONE file for a whole run, not a file plus
/// whatever else its own state lives in, needs somewhere to put that. The
/// trailer is that somewhere: bytes in, the same bytes out, uninterpreted.
pub struct Bundle {
    /// The exact program text the journal's `(scope, call)` positions were
    /// recorded against. Replaying a journal against different source is a
    /// structural divergence like any other — [`Journal::replay`] handles it
    /// the same way — but carrying the source alongside the journal is what
    /// makes a bundle self-sufficient instead of a journal that only means
    /// something next to a file the host has to also remember to bring.
    pub source: String,
    /// The completed prompt boundaries.
    pub journal: Journal,
    /// Host-defined, uninterpreted.
    pub trailer: Vec<u8>,
}

impl Bundle {
    /// Write `source`, the journal's current entries, and `trailer` to one
    /// file at `path`, atomically.
    ///
    /// # Errors
    ///
    /// Returns a message when the write or the commit rename fails.
    pub fn write_to(&self, path: &Path) -> Result<(), String> {
        let journal_bytes = self.journal.encode();
        let source_bytes = self.source.as_bytes();
        let mut out = String::new();
        out.push_str(BUNDLE_HEADER);
        out.push('\n');
        let _ = writeln!(out, "source_bytes: {}", source_bytes.len());
        let _ = writeln!(out, "journal_bytes: {}", journal_bytes.len());
        let _ = writeln!(out, "trailer_bytes: {}", self.trailer.len());
        out.push('\n');
        let mut encoded = out.into_bytes();
        encoded.extend_from_slice(source_bytes);
        encoded.extend_from_slice(&journal_bytes);
        encoded.extend_from_slice(&self.trailer);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("could not create bundle directory: {error}"))?;
        }
        let temporary = PathBuf::from(format!(
            "{}.tmp.{}.{}",
            path.display(),
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&temporary, &encoded)
            .map_err(|error| format!("could not write bundle: {error}"))?;
        std::fs::rename(&temporary, path)
            .map_err(|error| format!("could not commit bundle: {error}"))
    }

    /// Read a bundle back from `path`.
    ///
    /// # Errors
    ///
    /// Returns a message when the file cannot be read, is not a recognized
    /// bundle, or the declared section lengths do not match its length.
    pub fn read_from(path: &Path) -> Result<Self, String> {
        let bytes =
            std::fs::read(path).map_err(|error| format!("could not read bundle: {error}"))?;
        Self::decode(&bytes)
    }

    fn decode(bytes: &[u8]) -> Result<Self, String> {
        let split = bytes
            .windows(2)
            .position(|window| window == b"\n\n")
            .ok_or_else(|| "bundle has no header".to_string())?;
        let header = std::str::from_utf8(&bytes[..split])
            .map_err(|_| "bundle header is not UTF-8".to_string())?;
        let mut lines = header.lines();
        if lines.next() != Some(BUNDLE_HEADER) {
            return Err("unrecognized bundle format".to_string());
        }
        let mut source_len = None;
        let mut journal_len = None;
        let mut trailer_len = None;
        for line in lines {
            let (key, value) = line
                .split_once(": ")
                .ok_or_else(|| format!("invalid bundle header line: {line}"))?;
            let value: usize = value
                .parse()
                .map_err(|_| format!("invalid bundle header value: {line}"))?;
            match key {
                "source_bytes" => source_len = Some(value),
                "journal_bytes" => journal_len = Some(value),
                "trailer_bytes" => trailer_len = Some(value),
                _ => {}
            }
        }
        let source_len = source_len.ok_or("bundle header is missing source_bytes")?;
        let journal_len = journal_len.ok_or("bundle header is missing journal_bytes")?;
        let trailer_len = trailer_len.ok_or("bundle header is missing trailer_bytes")?;
        let body = &bytes[split + 2..];
        let expected = source_len + journal_len + trailer_len;
        if body.len() != expected {
            return Err(format!(
                "bundle body is {} byte(s), header declares {expected}",
                body.len()
            ));
        }
        let (source, rest) = body.split_at(source_len);
        let (journal_bytes, trailer) = rest.split_at(journal_len);
        let source = String::from_utf8(source.to_vec())
            .map_err(|_| "bundle source is not UTF-8".to_string())?;
        let journal_text = std::str::from_utf8(journal_bytes)
            .map_err(|_| "bundle journal is not UTF-8".to_string())?;
        let entries = decode_entries(journal_text)?;
        Ok(Self {
            source,
            journal: Journal {
                path: None,
                entries: Mutex::new(entries),
            },
            trailer: trailer.to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_path(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "rebis-checkpoint-{label}-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("thread")
        ))
    }

    #[test]
    fn completed_prompts_survive_a_restarted_journal() {
        let path = test_path("restart");
        let journal = Journal::open(path.clone());
        let root = ExecutionScope::root();
        journal
            .record(&root, 0, "first\nprompt", Some("first\nanswer"))
            .unwrap();
        journal.record(&root, 1, "second", None).unwrap();

        let reopened = Journal::open(path.clone());
        assert_eq!(
            reopened.replay(&root, 0, "first\nprompt"),
            Replay::Hit(Some("first\nanswer".to_string()))
        );
        assert_eq!(reopened.replay(&root, 1, "second"), Replay::Hit(None));
        assert_eq!(reopened.replay(&root, 2, "failed prompt"), Replay::Miss);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_branch_scope_checkpoints_in_the_same_file_as_root() {
        let path = test_path("branch");
        let journal = Journal::open(path.clone());
        let root = ExecutionScope::root();
        let branch = root.branch(0, 1);
        journal.record(&root, 0, "root prompt", Some("ok")).unwrap();
        journal
            .record(&branch, 0, "branch prompt", Some("also ok"))
            .unwrap();

        // One file. No sidecar directory anywhere near it.
        assert!(path.exists());
        assert!(!Path::new(&format!("{}.branches", path.display())).exists());

        let reopened = Journal::open(path.clone());
        assert_eq!(
            reopened.replay(&root, 0, "root prompt"),
            Replay::Hit(Some("ok".to_string()))
        );
        assert_eq!(
            reopened.replay(&branch, 0, "branch prompt"),
            Replay::Hit(Some("also ok".to_string()))
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn changed_execution_truncates_only_the_divergent_scope() {
        let journal = Journal::new();
        let root = ExecutionScope::root();
        let branch = root.branch(0, 0);
        journal.record(&root, 0, "stable", Some("kept")).unwrap();
        journal
            .record(&branch, 0, "unrelated", Some("untouched"))
            .unwrap();
        journal
            .record(&root, 1, "old path", Some("discarded"))
            .unwrap();

        assert_eq!(
            journal.replay(&root, 0, "stable"),
            Replay::Hit(Some("kept".into()))
        );
        assert_eq!(journal.replay(&root, 1, "new path"), Replay::Miss);
        // The branch's own entry never touched the root's sequence.
        assert_eq!(
            journal.replay(&branch, 0, "unrelated"),
            Replay::Hit(Some("untouched".into()))
        );
        journal
            .record(&root, 1, "new path", Some("kept now"))
            .unwrap();
        assert_eq!(
            journal.replay(&root, 1, "new path"),
            Replay::Hit(Some("kept now".into()))
        );
    }

    #[test]
    fn discontinuous_recording_is_refused() {
        let journal = Journal::new();
        let root = ExecutionScope::root();
        journal.record(&root, 0, "first", Some("ok")).unwrap();
        assert!(journal.record(&root, 2, "third", Some("ok")).is_err());
    }

    #[test]
    fn discard_unanswered_tail_drops_the_failed_step_per_scope() {
        let journal = Journal::new();
        let root = ExecutionScope::root();
        let branch = root.branch(0, 0);
        journal
            .record(&root, 0, "answered", Some("an answer"))
            .unwrap();
        journal.record(&root, 1, "failed", None).unwrap();
        journal.record(&branch, 0, "also failed", None).unwrap();

        assert_eq!(journal.discard_unanswered_tail(), 2);
        assert_eq!(
            journal.replay(&root, 0, "answered"),
            Replay::Hit(Some("an answer".to_string()))
        );
        assert_eq!(journal.replay(&root, 1, "failed"), Replay::Miss);
        assert_eq!(journal.replay(&branch, 0, "also failed"), Replay::Miss);
    }

    #[test]
    fn a_bundle_round_trips_source_journal_and_trailer() {
        let journal = Journal::new();
        let root = ExecutionScope::root();
        let branch = root.branch(1, 2);
        journal
            .record(&root, 0, "root prompt", Some("root answer"))
            .unwrap();
        journal
            .record(&branch, 0, "branch prompt", Some("branch answer"))
            .unwrap();
        let bundle = Bundle {
            source: "(\"do the thing\")".to_string(),
            journal,
            trailer: b"host-defined-state\x00\x01\x02".to_vec(),
        };
        let path = test_path("bundle");
        bundle.write_to(&path).unwrap();

        let reloaded = Bundle::read_from(&path).unwrap();
        assert_eq!(reloaded.source, "(\"do the thing\")");
        assert_eq!(reloaded.trailer, b"host-defined-state\x00\x01\x02");
        assert_eq!(
            reloaded.journal.replay(&root, 0, "root prompt"),
            Replay::Hit(Some("root answer".to_string()))
        );
        assert_eq!(
            reloaded.journal.replay(&branch, 0, "branch prompt"),
            Replay::Hit(Some("branch answer".to_string()))
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_bundle_with_a_tampered_length_header_is_refused() {
        let journal = Journal::new();
        let bundle = Bundle {
            source: "short".to_string(),
            journal,
            trailer: Vec::new(),
        };
        let path = test_path("tampered");
        bundle.write_to(&path).unwrap();
        let mut bytes = std::fs::read(&path).unwrap();
        bytes.push(b'!');
        std::fs::write(&path, &bytes).unwrap();

        assert!(Bundle::read_from(&path).is_err());
        let _ = std::fs::remove_file(path);
    }

    struct StubOracle;
    impl Oracle for StubOracle {
        fn fire(&self, prompt: &str) -> Option<String> {
            Some(format!("answered: {prompt}"))
        }
    }

    struct DifferentOracle;
    impl Oracle for DifferentOracle {
        fn fire(&self, _prompt: &str) -> Option<String> {
            Some("a different answer entirely".to_string())
        }
    }

    #[test]
    fn checkpointed_replays_instead_of_refiring() {
        let journal = Journal::new();
        let inner = StubOracle;
        let wrapped = Checkpointed::new(&inner, &journal);
        let root = ExecutionScope::root();
        let first = wrapped
            .try_fire_effort("hello", &[], None, Thinking::Unsaid, None, &root, 0)
            .unwrap();
        assert_eq!(first.as_deref(), Some("answered: hello"));

        // Same position, same prompt: replayed, not refired — a different
        // stub oracle answering differently is what would prove that.
        let different = DifferentOracle;
        let wrapped_again = Checkpointed::new(&different, &journal);
        let second = wrapped_again
            .try_fire_effort("hello", &[], None, Thinking::Unsaid, None, &root, 0)
            .unwrap();
        assert_eq!(second.as_deref(), Some("answered: hello"));
    }
}
