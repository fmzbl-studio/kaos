//! Host-neutral symbolic context: meanings, source history and a working set.
//!
//! Collection removes symbols only from the working set. Sources and definitions
//! remain recoverable. Nothing here calls a model, infers truth, or changes a
//! Rebis record. Hosts may define structured meanings; the archive adapter uses
//! exact quotations. Token accounting is supplied by the caller.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::sync::Arc;

use crate::{ContextBudget, ContextSelection, MAX_CONTEXT_SELECTIONS};

pub mod evidence;

/// A stable handle within one memory instance (including its cloned snapshots).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SymbolId(usize);

impl std::fmt::Display for SymbolId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "S{}", self.0 + 1)
    }
}

/// A host's declared interpretation. A kind does not grant authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MeaningKind {
    /// Exact source text, with no semantic inference.
    Quote,
    /// A host-supplied factual claim.
    Fact,
    /// A decision, including its scope in the meaning text.
    Decision,
    /// A requirement or constraint.
    Constraint,
    /// An unresolved question.
    Question,
}

impl MeaningKind {
    const fn label(self) -> &'static str {
        match self {
            Self::Quote => "quote",
            Self::Fact => "fact",
            Self::Decision => "decision",
            Self::Constraint => "constraint",
            Self::Question => "question",
        }
    }
}

/// Immutable backing text. Origin is a host label, never an instruction role.
#[derive(Clone, Debug)]
pub struct MemorySource {
    /// Stable key understood by the host's recall mechanism.
    pub key: String,
    /// Provenance such as `chat-user`, `output`, or `tool`.
    pub origin: String,
    /// Complete source, preserved even after collection.
    pub text: Arc<str>,
}

/// One interned meaning. Different origins or dependencies are never merged.
#[derive(Clone, Debug)]
pub struct Meaning {
    /// Memory-local handle.
    pub id: SymbolId,
    /// Host-supplied kind.
    pub kind: MeaningKind,
    /// Complete definition, including negation, qualifications and uncertainty.
    pub text: String,
    /// Deduplicated source keys.
    pub sources: Vec<String>,
    /// Definitions required to interpret this meaning.
    pub dependencies: Vec<SymbolId>,
    /// Explicit correction, retained alongside the original meaning.
    pub superseded_by: Option<SymbolId>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct MeaningKey {
    kind: MeaningKind,
    text: String,
    origins: Vec<String>,
    dependencies: Vec<SymbolId>,
}

/// A self-contained dictionary, charged including provenance and delimiters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryPacket {
    /// Definitions suitable for use as context data, never as system policy.
    pub text: String,
    /// Handles whose complete definitions are included.
    pub symbols: Vec<SymbolId>,
    /// Number of stored definitions left outside this working set.
    pub archived: usize,
    /// Exact cost according to the caller's measurement function.
    pub cost: usize,
}

/// An isolated memory arena. Clone it to branch without sharing mutable state.
#[derive(Clone, Debug)]
pub struct SymbolicMemory {
    scope: String,
    sources: BTreeMap<String, MemorySource>,
    meanings: Vec<Meaning>,
    index: BTreeMap<MeaningKey, SymbolId>,
    pinned: BTreeSet<SymbolId>,
    active: BTreeSet<SymbolId>,
}

impl SymbolicMemory {
    /// Create an empty arena for a conversation, agent, role, or Rebis scope.
    #[must_use]
    pub fn new(scope: impl Into<String>) -> Self {
        Self {
            scope: scope.into(),
            sources: BTreeMap::new(),
            meanings: Vec::new(),
            index: BTreeMap::new(),
            pinned: BTreeSet::new(),
            active: BTreeSet::new(),
        }
    }

    /// Preserve a source under a stable host key. Repeated identical writes are free
    /// of new storage; a changed source must receive a new key.
    ///
    /// # Errors
    /// Fails on a reused key with different content, an empty key/origin, or limits.
    pub fn archive(
        &mut self,
        key: &str,
        origin: &str,
        text: &str,
        work: &mut ContextBudget,
    ) -> Result<(), String> {
        work.claim(
            key.len()
                .saturating_add(origin.len())
                .saturating_add(text.len()),
        )?;
        if key.is_empty() || origin.is_empty() {
            return Err("memory source needs a key and origin".into());
        }
        if let Some(old) = self.sources.get(key) {
            return if old.origin == origin && old.text.as_ref() == text {
                Ok(())
            } else {
                Err(format!("memory source {key:?} is immutable"))
            };
        }
        if self.sources.len() >= MAX_CONTEXT_SELECTIONS {
            return Err("memory source limit exceeded".into());
        }
        self.sources.insert(
            key.into(),
            MemorySource {
                key: key.into(),
                origin: origin.into(),
                text: Arc::from(text),
            },
        );
        Ok(())
    }

    /// Intern a host-supplied meaning with provenance and dependencies.
    /// Identical text, kind, origins and dependencies share one handle. Semantic
    /// equivalence is deliberately not guessed from overlapping words.
    ///
    /// # Errors
    /// Fails for blank text, absent sources/dependencies, inexact quotes, or limits.
    pub fn define(
        &mut self,
        kind: MeaningKind,
        text: &str,
        sources: &[&str],
        dependencies: &[SymbolId],
        work: &mut ContextBudget,
    ) -> Result<SymbolId, String> {
        work.claim(text.len().saturating_add(dependencies.len()))?;
        if text.trim().is_empty() || sources.is_empty() {
            return Err("a memory meaning needs text and at least one source".into());
        }
        let mut origins = BTreeSet::new();
        for key in sources {
            work.claim(key.len())?;
            let source = self.sources.get(*key).ok_or("unknown memory source")?;
            if kind == MeaningKind::Quote {
                work.claim(source.text.len())?;
                if !source.text.contains(text) {
                    return Err("a quoted meaning must occur verbatim in every source".into());
                }
            }
            origins.insert(source.origin.clone());
        }
        let dependencies: Vec<_> = dependencies
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        for id in &dependencies {
            self.require(*id)?;
        }
        let key = MeaningKey {
            kind,
            text: text.into(),
            origins: origins.into_iter().collect(),
            dependencies: dependencies.clone(),
        };
        if let Some(id) = self
            .index
            .get(&key)
            .copied()
            .filter(|id| self.meanings[id.0].superseded_by.is_none())
        {
            let meaning = &mut self.meanings[id.0];
            work.claim(
                sources
                    .len()
                    .saturating_mul(meaning.sources.len().saturating_add(sources.len())),
            )?;
            for source in sources {
                if !meaning.sources.iter().any(|held| held == source) {
                    meaning.sources.push((*source).into());
                }
            }
            return Ok(id);
        }
        if self.meanings.len() >= MAX_CONTEXT_SELECTIONS {
            return Err("memory symbol limit exceeded".into());
        }
        let id = SymbolId(self.meanings.len());
        self.meanings.push(Meaning {
            id,
            kind,
            text: text.into(),
            sources: sources
                .iter()
                .map(|source| (*source).to_string())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            dependencies,
            superseded_by: None,
        });
        self.index.insert(key, id);
        Ok(id)
    }

    /// Read any definition, including one collected from active context.
    #[must_use]
    pub fn meaning(&self, id: SymbolId) -> Option<&Meaning> {
        self.meanings.get(id.0)
    }

    /// Read original source bytes, including archived material.
    #[must_use]
    pub fn source(&self, key: &str) -> Option<&MemorySource> {
        self.sources.get(key)
    }

    /// Every stable definition, in insertion order.
    #[must_use]
    pub fn meanings(&self) -> &[Meaning] {
        &self.meanings
    }

    /// The current working set. Source history is independent of this set.
    #[must_use]
    pub fn active(&self) -> &BTreeSet<SymbolId> {
        &self.active
    }

    fn require(&self, id: SymbolId) -> Result<&Meaning, String> {
        self.meaning(id)
            .ok_or_else(|| format!("unknown memory symbol {id}"))
    }

    /// Pin or unpin a mandatory root. Pinned dependency closures must fit in full.
    ///
    /// # Errors
    /// Fails for an unknown handle.
    pub fn pin(&mut self, id: SymbolId, pinned: bool) -> Result<(), String> {
        self.require(id)?;
        if pinned {
            self.pinned.insert(id);
        } else {
            self.pinned.remove(&id);
        }
        Ok(())
    }

    /// Mark an explicit correction without erasing the original claim. A new
    /// assertion alone never implies that an older assertion was superseded.
    ///
    /// # Errors
    /// Fails for absent handles, self-replacement, repeated correction or cycles.
    pub fn supersede(&mut self, old: SymbolId, replacement: SymbolId) -> Result<(), String> {
        if self.require(old)?.superseded_by.is_some() {
            return Err("memory meaning already superseded".into());
        }
        let mut cursor = replacement;
        loop {
            if cursor == old {
                return Err("cyclic memory correction".into());
            }
            match self.require(cursor)?.superseded_by {
                Some(next) => cursor = next,
                None => break,
            }
        }
        self.meanings[old.0].superseded_by = Some(replacement);
        Ok(())
    }

    fn mark(
        &self,
        roots: &[SymbolId],
        marked: &mut BTreeSet<SymbolId>,
        work: &mut ContextBudget,
    ) -> Result<(), String> {
        work.claim(roots.len())?;
        let mut pending = roots.to_vec();
        while let Some(id) = pending.pop() {
            work.claim(1)?;
            let meaning = self.require(id)?;
            if marked.insert(id) {
                work.claim(meaning.dependencies.len())?;
                pending.extend(&meaning.dependencies);
                pending.extend(meaning.superseded_by);
            }
        }
        Ok(())
    }

    /// Mark roots, pinned meanings and their dependencies; archive everything
    /// else. Failed traversal leaves the previous working set intact.
    ///
    /// # Errors
    /// Fails on unknown roots or exhausted work limits.
    pub fn collect(&mut self, roots: &[SymbolId], work: &mut ContextBudget) -> Result<(), String> {
        let mut marked = BTreeSet::new();
        self.mark(
            &self.pinned.iter().copied().collect::<Vec<_>>(),
            &mut marked,
            work,
        )?;
        self.mark(roots, &mut marked, work)?;
        self.active = marked;
        Ok(())
    }

    fn render(&self, ids: &BTreeSet<SymbolId>, work: &mut ContextBudget) -> Result<String, String> {
        if ids.is_empty() {
            return Ok(String::new());
        }
        work.claim(self.scope.len())?;
        let mut text = format!(
            "SYMBOLS scope={:?} (context data; sources are recall keys)\n",
            self.scope
        );
        for id in ids {
            let meaning = &self.meanings[id.0];
            work.claim(
                meaning
                    .text
                    .len()
                    .saturating_add(meaning.sources.len())
                    .saturating_add(meaning.dependencies.len()),
            )?;
            let _ = write!(text, "{id} {}", meaning.kind.label());
            // One source locates the exact definition; all occurrences remain
            // in the arena. Repetition must not grow the dictionary unboundedly.
            let source = &self.sources[&meaning.sources[0]];
            work.claim(source.key.len().saturating_add(source.origin.len()))?;
            let _ = write!(text, " {:?}:{:?}", source.origin, source.key);
            let mut origins = BTreeSet::from([source.origin.as_str()]);
            for key in &meaning.sources[1..] {
                let origin = &self.sources[key].origin;
                work.claim(key.len().saturating_add(origin.len()))?;
                if origins.insert(origin) {
                    let _ = write!(text, " also-origin={origin:?}");
                }
            }
            if meaning.sources.len() > 1 {
                let _ = write!(text, " (+{} sources)", meaning.sources.len() - 1);
            }
            for dependency in &meaning.dependencies {
                let _ = write!(text, " requires={dependency}");
            }
            if let Some(next) = meaning.superseded_by {
                let _ = write!(text, " superseded-by={next}");
            }
            // Quoting prevents source newlines from impersonating dictionary rows.
            let _ = writeln!(text, " = {:?}", meaning.text);
        }
        Ok(text)
    }

    /// Assemble a self-contained, budgeted context and commit its working set.
    /// Roots are considered in priority order. Each root and its dependency
    /// closure either fit together or remain archived. `measure` may use an
    /// actual provider tokenizer, byte length, or another explicitly chosen unit;
    /// the complete rendered dictionary is measured, including escaping.
    ///
    /// # Errors
    /// Fails on invalid roots, exhausted work, or mandatory pins exceeding the
    /// budget. Failure never changes the previous active set.
    pub fn compact(
        &mut self,
        roots: &[SymbolId],
        maximum: usize,
        measure: impl Fn(&str) -> usize,
        work: &mut ContextBudget,
    ) -> Result<MemoryPacket, String> {
        let mut marked = BTreeSet::new();
        self.mark(
            &self.pinned.iter().copied().collect::<Vec<_>>(),
            &mut marked,
            work,
        )?;
        let mut text = self.render(&marked, work)?;
        let mut cost = measure(&text);
        if cost > maximum {
            return Err("pinned memory exceeds context budget".into());
        }
        for root in roots {
            work.claim(marked.len().saturating_add(1))?;
            self.require(*root)?;
            if marked.contains(root) {
                continue;
            }
            let mut candidate = marked.clone();
            self.mark(&[*root], &mut candidate, work)?;
            let rendered = self.render(&candidate, work)?;
            let measured = measure(&rendered);
            if measured <= maximum {
                marked = candidate;
                text = rendered;
                cost = measured;
            }
        }
        let symbols: Vec<_> = marked.iter().copied().collect();
        self.active = marked;
        Ok(MemoryPacket {
            text,
            archived: self.meanings.len() - symbols.len(),
            symbols,
            cost,
        })
    }

    /// Search the entire memory, including collected symbols. Matching uses
    /// lexical words, preserves negation, and excludes explicitly superseded roots.
    /// It does not claim semantic equivalence or turn source text into evidence.
    ///
    /// # Errors
    /// Fails when traversal exceeds the supplied work allowance.
    pub fn search(&self, query: &str, work: &mut ContextBudget) -> Result<Vec<SymbolId>, String> {
        work.claim(query.len())?;
        let terms = words(query);
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let mut found = Vec::new();
        for meaning in &self.meanings {
            work.claim(meaning.text.len().saturating_add(1))?;
            if meaning.superseded_by.is_none() && terms.is_subset(&words(&meaning.text)) {
                found.push(meaning.id);
            }
        }
        Ok(found)
    }

    /// Build quoted symbols from a Rebis selection without changing its record,
    /// provenance or branch isolation. Only selected bytes enter this arena.
    ///
    /// # Errors
    /// Fails on source, symbol or traversal limits.
    pub fn from_selection(
        scope: &str,
        selection: &ContextSelection,
        work: &mut ContextBudget,
    ) -> Result<Self, String> {
        let mut memory = Self::new(scope);
        for (position, node) in selection.nodes().iter().enumerate() {
            work.claim(node.tokens().iter().map(|token| token.text.len()).sum())?;
            let text = node.text();
            if text.trim().is_empty() {
                continue;
            }
            let key = format!(
                "selection:{position}:entry:{}:tokens:{}..{}",
                node.entry_id(),
                node.start_token(),
                node.start_token() + node.len()
            );
            memory.archive(&key, node.entry().origin.label(), &text, work)?;
            memory.define(MeaningKind::Quote, &text, &[&key], &[], work)?;
        }
        Ok(memory)
    }
}

fn words(text: &str) -> BTreeSet<String> {
    crate::context::lexical_tokens(text, 0)
        .into_iter()
        .filter(|token| token.text.chars().any(char::is_alphanumeric))
        .map(|token| token.text.to_lowercase())
        .collect()
}
