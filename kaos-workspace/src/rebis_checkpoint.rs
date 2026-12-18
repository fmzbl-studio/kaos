//! Kaos's naming for `rebis_lang::checkpoint`, kept as its own module because
//! `PATH_ENV` — the environment variable a hosted child reads its checkpoint
//! path from — is a Kaos convention, not a language one, and the callers in
//! `src/main.rs` and `kaos-visual/src/runs.rs` already spell this path.
//!
//! The journal itself, the replay/record semantics, the single-file format
//! (root and every nested branch scope together — no `.branches/` sidecar
//! directory to keep in sync with the file beside it) all now live in
//! `rebis_lang::checkpoint`, because every host that wants to survive a
//! restart needs the same thing and `ExecutionScope`/`Oracle` — the
//! addressing this is keyed on — already live there too. This module is what
//! is left once that move happened: an env var name and a thin veneer so the
//! existing call sites did not have to change shape.

use std::path::PathBuf;

/// Passed by the TUI/visual desk to every hosted Rebis child.
pub const PATH_ENV: &str = "KAOS_REBIS_CHECKPOINT";

pub use rebis_lang::Replay;

/// A prompt journal shared by all calls in one child, or held by a host that
/// wants to inspect/trim one it did not spawn.
pub struct PromptJournal(rebis_lang::Journal);

impl PromptJournal {
    /// Open the journal selected by [`PATH_ENV`]. Without that environment
    /// variable the journal is inert (in memory only), which preserves
    /// ordinary CLI behavior for a `rebis` invocation kaos did not wire up.
    #[must_use]
    pub fn from_env() -> Self {
        match std::env::var_os(PATH_ENV).map(PathBuf::from) {
            Some(path) => Self(rebis_lang::Journal::open(path)),
            None => Self(rebis_lang::Journal::new()),
        }
    }

    /// Open the journal at an explicit path, for a host that knows where it
    /// put one. [`Self::from_env`] is the child's view; this is the
    /// parent's.
    #[must_use]
    pub fn at(path: PathBuf) -> Self {
        Self(rebis_lang::Journal::open(path))
    }

    /// Replay a prompt at a deterministic structural position, or say there
    /// is nothing recorded there yet.
    #[must_use]
    pub fn replay_scoped(
        &self,
        scope: &rebis_lang::ExecutionScope,
        call: usize,
        prompt: &str,
    ) -> Replay {
        self.0.replay(scope, call, prompt)
    }

    /// Commit one completed prompt boundary.
    ///
    /// # Errors
    ///
    /// Returns a message when the sequence at this scope is discontinuous or
    /// the underlying write fails.
    pub fn record_scoped(
        &self,
        scope: &rebis_lang::ExecutionScope,
        call: usize,
        prompt: &str,
        answer: Option<&str>,
    ) -> Result<(), String> {
        self.0.record(scope, call, prompt, answer)
    }

    /// Drop trailing boundaries that recorded no answer, so a resumed run
    /// asks them again instead of replaying the nothing.
    ///
    /// See `rebis_lang::checkpoint::Journal::discard_unanswered_tail` for why
    /// this exists: pressing Resume on a run paused at a failure is a request
    /// to retry that step, not to replay its empty answer forever.
    pub fn discard_unanswered_tail(&self) -> usize {
        self.0.discard_unanswered_tail()
    }
}
