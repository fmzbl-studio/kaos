//! Deliberate removal from an agent's host-owned working memory.
//!
//! Removed entries have no summary, symbol or recall payload in this store.
//! Tombstones prevent accidental reloading under the same ID. This does not
//! erase external archives, provider sessions, model weights or other copies.

use std::collections::BTreeSet;

/// One atomic context unit. Hosts should put related tool calls and results in
/// the same entry so forgetting cannot separate them. IDs must be stable and
/// opaque; generation is a host-supplied logical step, not wall-clock time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Memory {
    pub id: String,
    pub content: String,
    pub tags: Vec<String>,
    pub generation: u64,
    /// Pinned instructions, current tasks or constraints survive every policy.
    pub pinned: bool,
}

/// Policies select complete entries, never partial text. Tags match exactly.
#[derive(Clone, Copy, Debug)]
pub enum Forget<'a> {
    Ids(&'a [&'a str]),
    Tagged(&'a str),
    /// Strictly older than this generation.
    Before(u64),
    /// Keep the newest N unpinned entries by insertion order, plus all pins.
    KeepNewest(usize),
    AllUnpinned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RememberError {
    EmptyId,
    DuplicateId,
    ForgottenId,
}

/// Host audit metadata only; never contains removed text or retrieval handles.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub removed_ids: Vec<String>,
    pub protected_ids: Vec<String>,
    /// UTF-8 content bytes, not tokens, allocator bytes or billed savings.
    pub removed_bytes: usize,
}

/// An isolated memory store. Creating it does not alter any chat or runtime.
/// Hosts render `visible()` into a fresh request and must also filter other
/// retrieval sources if they want forgetting to persist outside this store.
#[derive(Default)]
pub struct Amnesia {
    entries: Vec<Memory>,
    forgotten: BTreeSet<String>,
}

impl Amnesia {
    /// No silent overwrite or automatic resurrection. An error leaves the
    /// store unchanged. The rejected entry is dropped, not retained internally.
    pub fn remember(&mut self, memory: Memory) -> Result<(), RememberError> {
        if memory.id.is_empty() {
            return Err(RememberError::EmptyId);
        }
        if self.forgotten.contains(&memory.id) {
            return Err(RememberError::ForgottenId);
        }
        if self.entries.iter().any(|entry| entry.id == memory.id) {
            return Err(RememberError::DuplicateId);
        }
        self.entries.push(memory);
        Ok(())
    }

    /// Only surviving context, in insertion order. No forgotten text is emitted.
    #[must_use]
    pub fn visible(&self) -> &[Memory] {
        &self.entries
    }

    /// Hosts can use this tombstone check to reject archive retrieval by ID.
    #[must_use]
    pub fn is_forgotten(&self, id: &str) -> bool {
        self.forgotten.contains(id)
    }

    /// Drop selected unpinned entries and retain ID-only tombstones. Repeating a
    /// forget operation is harmless. Dropping a Rust String is not secure memory
    /// wiping; caller-held clones and previous model requests are unaffected.
    pub fn forget(&mut self, policy: Forget<'_>) -> Report {
        let mut report = Report::default();
        let mut oldest_to_remove = match policy {
            Forget::KeepNewest(count) => self
                .entries
                .iter()
                .filter(|entry| !entry.pinned)
                .count()
                .saturating_sub(count),
            _ => 0,
        };
        self.entries.retain(|entry| {
            let selected = match policy {
                Forget::Ids(ids) => ids.contains(&entry.id.as_str()),
                Forget::Tagged(tag) => entry.tags.iter().any(|value| value == tag),
                Forget::Before(generation) => entry.generation < generation,
                Forget::AllUnpinned => true,
                Forget::KeepNewest(_) => {
                    if entry.pinned || oldest_to_remove == 0 {
                        false
                    } else {
                        oldest_to_remove -= 1;
                        true
                    }
                }
            };
            if !selected {
                return true;
            }
            if entry.pinned {
                report.protected_ids.push(entry.id.clone());
                return true;
            }
            report.removed_bytes += entry.content.len();
            report.removed_ids.push(entry.id.clone());
            self.forgotten.insert(entry.id.clone());
            false
        });
        report
    }
}
