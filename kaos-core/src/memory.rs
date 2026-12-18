//! Long-conversation memory (Multiverse plan §10).
//!
//! §10 asks for "a retrieval order (most-recent-first within the active
//! window, then pinned/summary, then older folded summaries, then cold
//! archive)", for "a folding/summary step that compacts old turns", and for
//! the whole thing to be checked at 512, 10,000 and 100,000 tokens.
//!
//! This module is that policy. It is std-only and depends on nothing but
//! `crate::run_log`, and — importantly — it keeps **no parallel store**: a
//! [`MemoryEntry`] is a *view* over one run-log line, carrying that line's
//! `operation_id` and `seq`, and [`Memory::from_run_log`] builds the whole
//! thing by reading the log. Nothing here can hold a memory the log does not
//! also hold.
//!
//! ## The order
//!
//! [`Tier`] is an ordered enum and [`Memory::retrieve`] walks it in that
//! order, so the retrieval order is the enum's `Ord`, not a convention
//! restated in three places:
//!
//! 1. [`Tier::Active`] — the live window, most recent first.
//! 2. [`Tier::Pinned`] — summaries and entries a caller has pinned.
//! 3. [`Tier::Folded`] — older turns already compacted into summaries.
//! 4. [`Tier::Archive`] — cold storage, reachable but last.
//!
//! ## The invariant that keeps folding honest
//!
//! Folding *replaces* entries, so it is the one operation that could lose
//! something quietly. Every entry therefore carries [`Provenance`]: the
//! `(operation_id, sequence)` pairs of every run-log line it stands for. A
//! summary's provenance names every line it compacted, and
//! [`Memory::unaccounted`] is the set of pushed sequences that no entry
//! accounts for. In a healthy store that set is empty, at every size — which
//! is what the token matrix asserts.

use crate::run_log::{Entry, Kind};

/// Where an entry sits in the retrieval order.
///
/// The `Ord` derive *is* the retrieval order; `Active` is most recent and
/// `Archive` is coldest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    /// The live window: the most recent turns, most-recent-first.
    Active,
    /// Pinned entries and summaries that must not be folded away.
    Pinned,
    /// Older turns compacted into summaries.
    Folded,
    /// Cold archive: reachable, but after everything else.
    Archive,
}

impl Tier {
    /// The four tiers, in retrieval order.
    pub const ALL: [Tier; 4] = [Tier::Active, Tier::Pinned, Tier::Folded, Tier::Archive];

    /// Whether this tier is bounded by the active-window budget.
    pub const fn is_active_window(self) -> bool {
        matches!(self, Tier::Active)
    }
}

/// One `(operation_id, sequence)` pair in the run log.
///
/// This is the unit of accounting: an entry stands for one or more of these,
/// and a folded summary names all of the ones it replaced.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Provenance {
    /// The operation the line belongs to.
    pub operation_id: String,
    /// The per-run sequence of the line.
    pub sequence: u64,
}

impl Provenance {
    /// A provenance pair.
    pub fn new(operation_id: impl Into<String>, sequence: u64) -> Self {
        Self {
            operation_id: operation_id.into(),
            sequence,
        }
    }
}

/// A memory as the retrieval order sees it: a view over run-log lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryEntry {
    /// Which tier it sits in.
    pub tier: Tier,
    /// The run-log lines it stands for. For an unfolded entry this is exactly
    /// one pair; for a folded summary it is every pair it compacted.
    pub provenance: Vec<Provenance>,
    /// The text a reader gets back.
    pub text: String,
    /// The estimated token cost of `text`.
    pub tokens: u64,
    /// The newest run-log sequence this entry stands for — the key the
    /// retrieval order sorts within a tier by.
    pub sequence: u64,
    /// The operation this entry is filed under, taken from its newest
    /// provenance pair.
    pub operation_id: String,
    /// The turn that produced it, when the line named one.
    pub turn_id: Option<String>,
}

impl MemoryEntry {
    /// Build an entry from a run-log line.
    ///
    /// A `Note` carries free text; a `Transition` carries a state change and
    /// is summarised by its reason, so both become memory without inventing a
    /// second record of either.
    pub fn from_run_entry(entry: &Entry) -> Self {
        let text = match &entry.kind {
            Kind::Note { text } => text.clone(),
            Kind::Transition { from, to, reason } => {
                format!("{from:?} -> {to:?}: {reason}")
            }
        };
        let operation_id = field_of(&text, "operation")
            .unwrap_or_else(|| entry.run_id.clone());
        let turn_id = field_of(&text, "turn");
        Self {
            tier: Tier::Active,
            provenance: vec![Provenance::new(operation_id.clone(), entry.seq)],
            tokens: estimate_tokens(&text),
            text,
            sequence: entry.seq,
            operation_id,
            turn_id,
        }
    }

    /// Whether this entry stands for `sequence`.
    pub fn accounts_for(&self, sequence: u64) -> bool {
        self.provenance.iter().any(|p| p.sequence == sequence)
    }

    /// The oldest run-log sequence this entry stands for.
    pub fn first_sequence(&self) -> u64 {
        self.provenance
            .iter()
            .map(|p| p.sequence)
            .min()
            .unwrap_or(self.sequence)
    }
}

/// A compaction of older turns.
///
/// §10's folding step. The summary is itself a [`MemoryEntry`] in the
/// [`Tier::Folded`] tier — there is no second store — and it is built so that
/// the provenance of what it replaced survives inside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldedSummary {
    /// The entry standing in for the folded turns.
    pub entry: MemoryEntry,
    /// How many turns it compacted.
    pub turn_count: usize,
    /// The run-log sequences it compacted, oldest first.
    pub covered: Vec<Provenance>,
}

impl FoldedSummary {
    /// A one-line rendering of the summary, for a caller that wants the text
    /// alone.
    pub fn text(&self) -> &str {
        &self.entry.text
    }
}

/// The bounds the active window and folding obey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryWindow {
    /// The most tokens the [`Tier::Active`] tier may hold.
    pub active_token_budget: u64,
    /// How many of the newest turns folding always leaves active, so the
    /// window keeps a live tail even when it is over budget.
    pub keep_recent_turns: usize,
    /// The most tokens the [`Tier::Pinned`] tier may hold.
    pub pinned_token_budget: u64,
    /// How many folded summaries stay out of the cold archive.
    pub keep_folded_summaries: usize,
    /// The share of a folded turn's tokens the summary is allowed to keep,
    /// as a divisor: 10 means the summary is about a tenth the size.
    pub summary_ratio: u64,
}

impl Default for MemoryWindow {
    fn default() -> Self {
        Self {
            active_token_budget: 4_096,
            keep_recent_turns: 4,
            pinned_token_budget: 1_024,
            keep_folded_summaries: 2,
            summary_ratio: 10,
        }
    }
}

impl MemoryWindow {
    /// A window with an explicit active budget and the other defaults.
    pub fn new(active_token_budget: u64) -> Self {
        Self {
            active_token_budget,
            ..Self::default()
        }
    }

    /// Set how many of the newest turns stay active.
    pub fn with_keep_recent_turns(mut self, keep: usize) -> Self {
        self.keep_recent_turns = keep;
        self
    }

    /// Set the pinned budget.
    pub fn with_pinned_token_budget(mut self, budget: u64) -> Self {
        self.pinned_token_budget = budget;
        self
    }

    /// Set how many folded summaries stay out of the archive.
    pub fn with_keep_folded_summaries(mut self, keep: usize) -> Self {
        self.keep_folded_summaries = keep;
        self
    }
}

/// Long-conversation memory: one ordered list of entries plus its window.
///
/// Deliberately not a map keyed by anything: retrieval is a walk of an order,
/// and an order over a `Vec` is easier to state and to check than an order
/// over an index.
#[derive(Debug, Clone)]
pub struct Memory {
    entries: Vec<MemoryEntry>,
    window: MemoryWindow,
    /// Every sequence ever pushed, so nothing can go missing unnoticed.
    pushed: Vec<Provenance>,
}

impl Memory {
    /// An empty memory obeying `window`.
    pub fn new(window: MemoryWindow) -> Self {
        Self {
            entries: Vec::new(),
            window,
            pushed: Vec::new(),
        }
    }

    /// Build memory from a run log's entries for one run.
    ///
    /// §10 keeps memory "inside the run-log/dispatch machinery": this is the
    /// only constructor that takes real content, and it takes it from the log.
    pub fn from_run_log(entries: &[Entry], window: MemoryWindow) -> Self {
        let mut memory = Self::new(window);
        for entry in entries {
            memory.push(MemoryEntry::from_run_entry(entry));
        }
        memory
    }

    /// The window in force.
    pub fn window(&self) -> MemoryWindow {
        self.window
    }

    /// Append an entry to the active window and re-apply the window's bounds.
    pub fn push(&mut self, entry: MemoryEntry) {
        for pair in &entry.provenance {
            self.pushed.push(pair.clone());
        }
        self.entries.push(entry);
        self.enforce_window();
    }

    /// Append a run-log line directly.
    pub fn push_run_entry(&mut self, entry: &Entry) {
        self.push(MemoryEntry::from_run_entry(entry));
    }

    /// Every entry, in storage order (oldest first).
    pub fn entries(&self) -> &[MemoryEntry] {
        &self.entries
    }

    /// Entries in a tier, newest first.
    pub fn tier(&self, tier: Tier) -> Vec<&MemoryEntry> {
        let mut out: Vec<&MemoryEntry> = self
            .entries
            .iter()
            .filter(|e| e.tier == tier)
            .collect();
        out.sort_by(|a, b| b.sequence.cmp(&a.sequence));
        out
    }

    /// The retrieval order of §10, truncated to `token_budget`.
    ///
    /// Active (most recent first) → pinned → folded summaries → archive. The
    /// budget is spent in that order, and an entry that would not fit is left
    /// out rather than truncated mid-entry — a half entry is worse than a
    /// missing one, because it reads as though it were whole.
    pub fn retrieve(&self, token_budget: u64) -> Vec<&MemoryEntry> {
        let mut out = Vec::new();
        let mut spent = 0u64;
        for tier in Tier::ALL {
            for entry in self.tier(tier) {
                if spent + entry.tokens > token_budget {
                    continue;
                }
                spent += entry.tokens;
                out.push(entry);
            }
        }
        out
    }

    /// Everything, in the retrieval order, with no budget applied.
    pub fn retrieve_all(&self) -> Vec<&MemoryEntry> {
        self.retrieve(u64::MAX)
    }

    /// Tokens currently in the active window.
    pub fn active_tokens(&self) -> u64 {
        self.tier(Tier::Active).iter().map(|e| e.tokens).sum()
    }

    /// Tokens in every tier together.
    pub fn total_tokens(&self) -> u64 {
        self.entries.iter().map(|e| e.tokens).sum()
    }

    /// Whether the active window is within its budget.
    ///
    /// The window may exceed the budget only by the newest turn alone: a
    /// single entry larger than the whole budget must still be retrievable,
    /// and dropping it would lose the most recent thing said.
    pub fn active_window_bounded(&self) -> bool {
        let active = self.tier(Tier::Active);
        let total: u64 = active.iter().map(|e| e.tokens).sum();
        if total <= self.window.active_token_budget {
            return true;
        }
        let newest = active.iter().map(|e| e.tokens).max().unwrap_or(0);
        active.len() == 1 && newest > self.window.active_token_budget
    }

    /// Move the oldest active turns into a folded summary.
    ///
    /// Keeps the newest [`MemoryWindow::keep_recent_turns`] active, folds the
    /// rest, and files the summary in [`Tier::Folded`]. Returns the summary,
    /// or `None` when there was nothing old enough to fold.
    pub fn fold_oldest(&mut self) -> Option<FoldedSummary> {
        let keep = self.window.keep_recent_turns;
        let active = self.tier(Tier::Active);
        if active.len() <= keep {
            return None;
        }
        // `active` is newest first, so the turns to fold are its tail: the
        // newest `keep` are what the window must hold on to, and folding is
        // for the older turns behind them.
        let foldable: Vec<MemoryEntry> = active[keep..]
            .iter()
            .map(|e| (*e).clone())
            .collect();
        self.fold_entries(foldable)
    }

    /// Fold an explicit set of entries into one summary.
    ///
    /// The summary keeps a bounded share of the folded text, and — the point
    /// of the exercise — the full provenance of what it replaced.
    pub fn fold_entries(&mut self, foldable: Vec<MemoryEntry>) -> Option<FoldedSummary> {
        if foldable.is_empty() {
            return None;
        }
        let mut covered: Vec<Provenance> = Vec::new();
        let mut operations: Vec<String> = Vec::new();
        let mut folded_tokens = 0u64;
        for entry in &foldable {
            covered.extend(entry.provenance.iter().cloned());
            folded_tokens += entry.tokens;
            if !operations.contains(&entry.operation_id) {
                operations.push(entry.operation_id.clone());
            }
        }
        covered.sort();
        covered.dedup();

        let text = summarize(&foldable, &covered);
        let ratio = self.window.summary_ratio.max(1);
        let tokens = estimate_tokens(&text).min(folded_tokens / ratio + 1);

        let newest = covered.iter().map(|p| p.sequence).max().unwrap_or(0);
        let summary_entry = MemoryEntry {
            tier: Tier::Folded,
            provenance: covered.clone(),
            text,
            tokens,
            sequence: newest,
            operation_id: operations
                .last()
                .cloned()
                .unwrap_or_else(|| "folded".to_string()),
            turn_id: None,
        };

        // Remove exactly the entries that were folded: those whose provenance
        // is covered and that are not already a summary of it.
        let folded_ids: std::collections::BTreeSet<u64> =
            foldable.iter().map(|e| e.sequence).collect();
        self.entries
            .retain(|e| !folded_ids.contains(&e.sequence) || e.tier != Tier::Active);
        let summary = FoldedSummary {
            entry: summary_entry,
            turn_count: foldable.len(),
            covered,
        };
        self.entries.push(summary.entry.clone());
        self.enforce_window();
        Some(summary)
    }

    /// Pin an entry, so folding leaves it alone.
    ///
    /// Pinning a summary is how §10's "pinned/summary" tier is used: a
    /// summary that is still being consulted stays out of the archive.
    pub fn pin(&mut self, sequence: u64) -> bool {
        let budget = self.window.pinned_token_budget;
        // An exact entry wins: pinning a line pins that line. Only when no
        // entry carries the sequence itself — because folding already
        // replaced it with a summary — does pinning reach the summary that
        // accounts for it. That is what keeps a folded turn pinnable.
        let exact = self
            .entries
            .iter()
            .any(|e| e.sequence == sequence && e.tier != Tier::Pinned);
        let mut found = false;
        for entry in &mut self.entries {
            let matches = if exact {
                entry.sequence == sequence
            } else {
                entry.accounts_for(sequence)
            };
            if matches && entry.tier != Tier::Pinned {
                entry.tier = Tier::Pinned;
                found = true;
            }
        }
        if found {
            self.enforce_pinned_budget(budget);
        }
        found
    }

    /// Move all but the newest folded summaries into the cold archive.
    pub fn archive_older_summaries(&mut self) {
        let keep = self.window.keep_folded_summaries;
        let folded: Vec<u64> = self
            .tier(Tier::Folded)
            .iter()
            .map(|e| e.sequence)
            .collect();
        let to_archive: std::collections::BTreeSet<u64> =
            folded.into_iter().skip(keep).collect();
        for entry in &mut self.entries {
            if entry.tier == Tier::Folded && to_archive.contains(&entry.sequence) {
                entry.tier = Tier::Archive;
            }
        }
    }

    /// The sequences that were pushed but that no entry accounts for.
    ///
    /// Empty means nothing was silently dropped.
    pub fn unaccounted(&self) -> Vec<Provenance> {
        let mut accounted: std::collections::BTreeSet<(String, u64)> = Default::default();
        for entry in &self.entries {
            for pair in &entry.provenance {
                accounted.insert((pair.operation_id.clone(), pair.sequence));
            }
        }
        self.pushed
            .iter()
            .filter(|p| !accounted.contains(&(p.operation_id.clone(), p.sequence)))
            .cloned()
            .collect()
    }

    /// Bring the active window back inside its budget.
    fn enforce_window(&mut self) {
        // Fold until the active tier fits, or until folding can no longer
        // help because only the keep-recent tail is left.
        while !self.active_window_bounded() {
            let before = self.tier(Tier::Active).len();
            if self.fold_oldest().is_none() {
                break;
            }
            let after = self.tier(Tier::Active).len();
            if after == before {
                break;
            }
        }
        self.archive_older_summaries();
    }

    /// Keep the pinned tier within its budget by demoting the oldest pins.
    fn enforce_pinned_budget(&mut self, budget: u64) {
        loop {
            let pinned = self.tier(Tier::Pinned);
            let total: u64 = pinned.iter().map(|e| e.tokens).sum();
            if total <= budget || pinned.len() <= 1 {
                break;
            }
            let oldest = pinned[pinned.len() - 1].sequence;
            for entry in &mut self.entries {
                if entry.sequence == oldest && entry.tier == Tier::Pinned {
                    entry.tier = Tier::Folded;
                }
            }
        }
    }
}

/// A short rendering of a set of folded entries.
///
/// Deliberately mechanical: this module does not call a model to summarise,
/// because a summary that cannot be reproduced cannot be tested. A model
/// belongs behind a caller that wants one.
fn summarize(foldable: &[MemoryEntry], covered: &[Provenance]) -> String {
    let mut operations: Vec<&str> = foldable
        .iter()
        .map(|e| e.operation_id.as_str())
        .collect();
    operations.dedup();
    let first = covered.iter().map(|p| p.sequence).min().unwrap_or(0);
    let last = covered.iter().map(|p| p.sequence).max().unwrap_or(0);
    format!(
        "folded {} turn(s) over sequences {first}..={last} across {} operation(s): {}",
        foldable.len(),
        operations.len(),
        operations.join(",")
    )
}

/// An estimate of a text's token cost: about four bytes per token.
///
/// §10's three sizes are stated in tokens, so this module needs a token
/// measure; it uses the crudest one that is stable, so the test matrix is a
/// statement about the policy rather than about a tokenizer.
pub fn estimate_tokens(text: &str) -> u64 {
    let bytes = text.len() as u64;
    (bytes / 4).max(1)
}

/// The value of `name=<word>` in a line, if present.
///
/// The turn events in [`crate::pneuma`] write `operation=` and `turn=`
/// fields, and this is how memory finds the run-log lines it belongs to.
fn field_of(text: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=");
    let start = text.find(&needle)? + needle.len();
    let rest = &text[start..];
    let end = rest
        .find(|c: char| c.is_whitespace())
        .unwrap_or(rest.len());
    let value = &rest[..end];
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_log::RunState;

    fn note(seq: u64, operation: &str, turn: &str, words: usize) -> Entry {
        Entry {
            version: seq + 1,
            run_id: "run-1".to_string(),
            seq,
            at_micros: 1_000 + seq,
            kind: Kind::Note {
                text: format!(
                    "attempt turn={turn} operation={operation} {}",
                    "word ".repeat(words)
                ),
            },
        }
    }

    /// A conversation of `turns` turns, each about `words` long.
    fn conversation(turns: u64, words: usize) -> Vec<Entry> {
        (0..turns)
            .map(|i| note(i, &format!("op-{i:03}"), &format!("t{i:03}"), words))
            .collect()
    }

    /// Tokens in a conversation of `turns` turns of `words` words.
    fn tokens_for(turns: u64, words: usize) -> u64 {
        conversation(turns, words)
            .iter()
            .map(|e| estimate_tokens(match &e.kind {
                Kind::Note { text } => text,
                Kind::Transition { reason, .. } => reason,
            }))
            .sum()
    }

    #[test]
    fn tier_order_is_the_retrieval_order() {
        let mut tiers = Tier::ALL;
        tiers.sort();
        assert_eq!(tiers, [Tier::Active, Tier::Pinned, Tier::Folded, Tier::Archive]);
        assert!(Tier::Active < Tier::Pinned);
        assert!(Tier::Pinned < Tier::Folded);
        assert!(Tier::Folded < Tier::Archive);
        assert!(Tier::Active.is_active_window());
        assert!(!Tier::Archive.is_active_window());
    }

    #[test]
    fn retrieval_is_most_recent_first_within_the_active_window() {
        let mut memory = Memory::new(MemoryWindow::new(100_000));
        for entry in conversation(5, 2) {
            memory.push_run_entry(&entry);
        }
        let got = memory.retrieve(u64::MAX);
        let seqs: Vec<u64> = got.iter().map(|e| e.sequence).collect();
        assert_eq!(seqs, vec![4, 3, 2, 1, 0], "active window must read newest first");
        assert_eq!(got[0].operation_id, "op-004");
        assert_eq!(got[0].turn_id.as_deref(), Some("t004"));
    }

    #[test]
    fn retrieval_order_is_active_then_pinned_then_folded_then_archive() {
        let mut memory = Memory::new(
            MemoryWindow::new(60)
                .with_keep_recent_turns(1)
                .with_keep_folded_summaries(1),
        );
        for entry in conversation(6, 4) {
            memory.push_run_entry(&entry);
        }
        assert!(
            memory.entries().iter().any(|e| e.tier == Tier::Folded),
            "a tight window must have folded something"
        );
        // Pin the newest active entry, forcing all four tiers to exist.
        let newest_active = memory.tier(Tier::Active)[0].sequence;
        assert!(memory.pin(newest_active));
        let archived_before = memory.tier(Tier::Archive).len();

        let order: Vec<Tier> = memory.retrieve_all().iter().map(|e| e.tier).collect();
        let mut sorted = order.clone();
        sorted.sort();
        assert_eq!(order, sorted, "retrieve must walk the tiers in order");
        assert_eq!(order.first(), Some(&Tier::Active));
        assert!(order.contains(&Tier::Pinned));
        assert!(order.contains(&Tier::Folded));
        // Archive is last when it exists.
        if archived_before > 0 || memory.tier(Tier::Archive).len() > 0 {
            assert_eq!(order.last(), Some(&Tier::Archive));
        }
        // Within a tier, newest first.
        for tier in Tier::ALL {
            let seqs: Vec<u64> = memory.tier(tier).iter().map(|e| e.sequence).collect();
            let mut desc = seqs.clone();
            desc.sort_by(|a, b| b.cmp(a));
            assert_eq!(seqs, desc, "tier {tier:?} must be newest first");
        }
    }

    #[test]
    fn retrieval_spends_its_budget_in_order_and_never_splits_an_entry() {
        let mut memory = Memory::new(MemoryWindow::new(100_000));
        for entry in conversation(4, 3) {
            memory.push_run_entry(&entry);
        }
        let full = memory.retrieve_all();
        let first_tokens = full[0].tokens;
        let partial = memory.retrieve(first_tokens);
        assert_eq!(partial.len(), 1);
        assert_eq!(partial[0].sequence, full[0].sequence);
        assert!(memory.retrieve(0).is_empty());
    }

    #[test]
    fn folding_preserves_a_retrievable_summary() {
        let mut memory = Memory::new(
            MemoryWindow::new(100_000).with_keep_recent_turns(2),
        );
        for entry in conversation(8, 3) {
            memory.push_run_entry(&entry);
        }
        let before_total = memory.total_tokens();
        let summary = memory.fold_oldest().expect("eight turns leave six to fold");
        assert_eq!(summary.turn_count, 6);
        assert_eq!(summary.covered.len(), 6);

        // The summary is retrievable, in the folded tier, and it names what it
        // replaced.
        let retrieved = memory.retrieve_all();
        let found = retrieved
            .iter()
            .find(|e| e.tier == Tier::Folded)
            .expect("the folded summary must be retrievable");
        assert_eq!(found.text, summary.text());
        assert!(found.text.contains("folded 6 turn(s)"));
        assert!(found.text.contains("sequences 0..=5"));
        for seq in 0..6u64 {
            assert!(
                found.accounts_for(seq),
                "the summary must account for sequence {seq}"
            );
        }
        // Folding compacts: it does not grow memory.
        assert!(memory.total_tokens() <= before_total);
        // And the folded text is a bounded share of what it replaced.
        assert!(found.tokens <= before_total / 10 + 1);
        // Folding again finds nothing older to fold.
        assert!(memory.fold_oldest().is_none());
    }

    #[test]
    fn folding_keeps_the_newest_turns_active() {
        let mut memory = Memory::new(MemoryWindow::new(100_000).with_keep_recent_turns(3));
        for entry in conversation(9, 2) {
            memory.push_run_entry(&entry);
        }
        memory.fold_oldest().unwrap();
        let active: Vec<u64> = memory.tier(Tier::Active).iter().map(|e| e.sequence).collect();
        assert_eq!(active, vec![8, 7, 6]);
    }

    #[test]
    fn the_active_window_is_bounded() {
        let window = MemoryWindow::new(200).with_keep_recent_turns(2);
        let mut memory = Memory::new(window);
        for entry in conversation(50, 6) {
            memory.push_run_entry(&entry);
        }
        assert!(
            memory.active_window_bounded(),
            "active window holds {} tokens against a budget of {}",
            memory.active_tokens(),
            window.active_token_budget
        );
        assert!(memory.active_tokens() <= window.active_token_budget);
        // Folding, not dropping, is what kept it bounded: every pushed
        // sequence is still accounted for somewhere.
        assert!(memory.unaccounted().is_empty());
        // The bound is the token budget, so the window holds only as many of
        // the 50 turns as fit — but it always holds the newest ones and never
        // the oldest, which are the ones folding took.
        let active: Vec<u64> = memory
            .tier(Tier::Active)
            .iter()
            .map(|e| e.sequence)
            .collect();
        assert_eq!(active[0], 49, "the newest turn is still active");
        assert!(!active.contains(&0), "the oldest turn was folded, not kept");
        assert!(
            active.len() >= window.keep_recent_turns,
            "the newest {} turns stay active",
            window.keep_recent_turns
        );
        assert!(active.len() < 50, "a bounded window cannot hold all 50 turns");
    }

    #[test]
    fn a_single_oversized_turn_is_still_retrievable() {
        let mut memory = Memory::new(MemoryWindow::new(8).with_keep_recent_turns(2));
        memory.push_run_entry(&note(0, "op-big", "t-big", 400));
        assert!(memory.active_tokens() > 8);
        assert!(
            memory.active_window_bounded(),
            "the newest turn alone may exceed the budget rather than vanish"
        );
        assert_eq!(memory.retrieve_all()[0].sequence, 0);
    }

    #[test]
    fn nothing_is_silently_dropped_when_pinning_and_archiving() {
        let mut memory = Memory::new(
            MemoryWindow::new(80)
                .with_keep_recent_turns(2)
                .with_keep_folded_summaries(1),
        );
        for entry in conversation(40, 4) {
            memory.push_run_entry(&entry);
        }
        // Pin an old sequence, which forces a demotion inside the pin budget.
        assert!(memory.pin(0));
        assert!(!memory.pin(9_999), "pinning an unknown sequence does nothing");
        assert_eq!(
            memory.unaccounted(),
            Vec::<Provenance>::new(),
            "every pushed sequence must still be accounted for"
        );
        let accounted: usize = memory
            .entries()
            .iter()
            .map(|e| e.provenance.len())
            .sum();
        assert_eq!(accounted, 40, "40 lines in, 40 accounted for");
        // Every tier is reachable in the retrieval order.
        assert!(!memory.retrieve_all().is_empty());
    }

    #[test]
    fn transitions_become_memory_too() {
        let entry = Entry {
            version: 1,
            run_id: "run-9".to_string(),
            seq: 7,
            at_micros: 5,
            kind: Kind::Transition {
                from: Some(RunState::Working),
                to: RunState::Done,
                reason: "operation=op-7 turn=t7 receipt committed".to_string(),
            },
        };
        let built = MemoryEntry::from_run_entry(&entry);
        assert_eq!(built.operation_id, "op-7");
        assert_eq!(built.turn_id.as_deref(), Some("t7"));
        assert!(built.text.contains("Done"));
        assert_eq!(built.provenance, vec![Provenance::new("op-7", 7)]);
    }

    /// §10's test matrix: the same policy at 512, 10,000 and 100,000 tokens.
    ///
    /// At each size: the retrieval order holds, the active window is bounded,
    /// folding preserves a retrievable summary, and nothing is dropped.
    #[test]
    fn token_matrix_512_10000_100000() {
        for budget in [512u64, 10_000, 100_000] {
            // Choose a conversation that reaches well past the budget, with
            // turns sized so folding must happen several times over.
            let words = 24usize;
            let turns = (budget * 3 / tokens_for(1, words)).clamp(24, 4_000);
            // The fixture's own size, before folding compacts it: memory
            // legitimately ends up smaller than the budget, so this is what
            // proves folding was actually required.
            let raw_tokens = tokens_for(turns, words);
            let log = conversation(turns, words);
            let window = MemoryWindow::new(budget).with_keep_recent_turns(4);
            let memory = Memory::from_run_log(&log, window);

            let label = format!("budget {budget}");
            assert_eq!(memory.entries().len() > 0, true, "{label}: built from the log");
            assert!(
                raw_tokens > budget,
                "{label}: the fixture must exceed the budget, got {raw_tokens}"
            );

            // 1. The retrieval order holds.
            let order: Vec<Tier> = memory.retrieve_all().iter().map(|e| e.tier).collect();
            let mut sorted = order.clone();
            sorted.sort();
            assert_eq!(order, sorted, "{label}: retrieval order");
            for tier in Tier::ALL {
                let seqs: Vec<u64> = memory.tier(tier).iter().map(|e| e.sequence).collect();
                let mut desc = seqs.clone();
                desc.sort_by(|a, b| b.cmp(a));
                assert_eq!(seqs, desc, "{label}: {tier:?} newest first");
            }

            // 2. The active window is bounded.
            assert!(
                memory.active_window_bounded(),
                "{label}: active window holds {} tokens",
                memory.active_tokens()
            );
            assert!(
                memory.active_tokens() <= budget,
                "{label}: active tokens {} over budget",
                memory.active_tokens()
            );

            // 3. Folding preserved a retrievable summary.
            let folded: Vec<&MemoryEntry> = memory.tier(Tier::Folded);
            assert!(
                !folded.is_empty(),
                "{label}: an overflowing conversation must have folded"
            );
            let summary = folded[0];
            assert!(
                summary.text.contains("folded"),
                "{label}: the summary must read as one"
            );
            assert!(
                summary.tokens <= memory.total_tokens(),
                "{label}: the summary must be part of memory, not larger than it"
            );
            assert!(
                summary.provenance.len() > 1,
                "{label}: a summary stands for more than one line"
            );
            assert!(
                memory
                    .retrieve_all()
                    .iter()
                    .any(|e| e.tier == Tier::Folded),
                "{label}: the summary must come back from retrieve"
            );

            // 4. Nothing was silently dropped.
            assert!(
                memory.unaccounted().is_empty(),
                "{label}: {} sequences are unaccounted for",
                memory.unaccounted().len()
            );
            let accounted: usize =
                memory.entries().iter().map(|e| e.provenance.len()).sum();
            assert_eq!(
                accounted, turns as usize,
                "{label}: every one of the {turns} lines must be accounted for"
            );

            // And the whole thing still answers a bounded retrieval.
            let bounded = memory.retrieve(budget);
            let spent: u64 = bounded.iter().map(|e| e.tokens).sum();
            assert!(spent <= budget, "{label}: retrieval must respect its budget");
            assert!(
                !bounded.is_empty(),
                "{label}: a bounded retrieval must return something"
            );
        }
    }
}
