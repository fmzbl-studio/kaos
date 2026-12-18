//! Versioned, host-owned evidence. No model calls and no language syntax.
//!
//! Symbols name immutable observations, not assertions about the current world.
//! A host supplies generations and dependencies; collection only projects text.
//! The archive always retains originals for exact, paginated recovery.

use std::collections::{BTreeMap, BTreeSet};

/// How the host obtained an observation. These labels confer no authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvidenceKind {
    /// Requested arguments; success is established only by the result.
    Action,
    /// Source text read by the host.
    Source,
    /// Result of an attempted mutation, including possible refusal.
    Change,
    /// Output containing diagnostics; not an inferred pass/fail verdict.
    Diagnostic,
    /// Other observed data.
    Output,
}

impl EvidenceKind {
    fn label(self) -> &'static str {
        match self {
            Self::Action => "requested-action",
            Self::Source => "source",
            Self::Change => "change",
            Self::Diagnostic => "diagnostic",
            Self::Output => "output",
        }
    }
}

/// An immutable observation. A generation is a host-defined mutation boundary.
#[derive(Clone, Debug)]
pub struct Evidence {
    /// Stable ASCII handle within this archive.
    pub symbol: String,
    /// Host-supplied path, command or other provenance.
    pub subject: String,
    /// How the host obtained the text.
    pub kind: EvidenceKind,
    /// Mutation boundary at which this observation was obtained.
    pub generation: usize,
    /// Complete immutable original.
    pub text: String,
    /// Other observations needed to interpret this one.
    pub dependencies: Vec<String>,
}

/// Run-local archive usable by chats, agents and Rebis hosts.
#[derive(Clone, Debug, Default)]
pub struct EvidenceStore {
    records: BTreeMap<String, Evidence>,
}

impl EvidenceStore {
    /// Reusing a handle for different evidence is an error, never an overwrite.
    ///
    /// # Errors
    /// Returns an error for invalid handles or conflicting immutable records.
    pub fn retain(&mut self, record: Evidence) -> Result<(), String> {
        if record.symbol.is_empty() || !record.symbol.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err("evidence handles must be nonempty ASCII alphanumerics".into());
        }
        if let Some(old) = self.records.get(&record.symbol) {
            if old.subject != record.subject
                || old.kind != record.kind
                || old.generation != record.generation
                || old.text != record.text
                || old.dependencies != record.dependencies
            {
                return Err("evidence handles are immutable".into());
            }
        } else {
            self.records.insert(record.symbol.clone(), record);
        }
        Ok(())
    }

    #[must_use]
    /// Look up an immutable original by its handle.
    pub fn get(&self, symbol: &str) -> Option<&Evidence> {
        self.records.get(symbol)
    }

    /// Follow declared dependencies. Missing handles are not silently invented.
    ///
    /// # Errors
    /// Returns an error if a root or dependency is absent from the archive.
    pub fn reachable(&self, roots: &[String]) -> Result<BTreeSet<String>, String> {
        let mut seen = BTreeSet::new();
        let mut pending = roots.to_vec();
        while let Some(key) = pending.pop() {
            if !seen.insert(key.clone()) {
                continue;
            }
            let record = self
                .get(&key)
                .ok_or_else(|| format!("unknown evidence {key}"))?;
            pending.extend(record.dependencies.iter().cloned());
        }
        Ok(seen)
    }

    /// Exact original bytes, paginated at UTF-8 boundaries. The framing states
    /// the returned range and next offset; it never calls an excerpt complete.
    #[must_use]
    pub fn recall(&self, symbol: &str, offset: usize, maximum: usize) -> String {
        let Some(record) = self.get(symbol) else {
            return format!("Unknown evidence handle {symbol} in this run.");
        };
        let mut start = offset.min(record.text.len());
        while !record.text.is_char_boundary(start) {
            start -= 1;
        }
        let mut end = start
            .saturating_add(maximum.clamp(4, 16384))
            .min(record.text.len());
        while !record.text.is_char_boundary(end) {
            end -= 1;
        }
        let next = if end < record.text.len() {
            format!("recall query=evidence:{symbol}:{end}")
        } else {
            "end".into()
        };
        format!(
            "{} bytes={start}..{end}/{} next={next}\n{}",
            record.header(),
            record.text.len(),
            &record.text[start..end]
        )
    }
}

impl Evidence {
    /// The digest is an inexpensive version label, not a security identity.
    /// Deduplication must compare the actual text, subject and generation.
    #[must_use]
    pub fn header(&self) -> String {
        let hash = self.text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        let subject: String = self
            .subject
            .chars()
            .take(180)
            .flat_map(char::escape_default)
            .collect();
        format!(
            "{} {} {:?} observed-generation={} version={hash:016x}",
            self.symbol,
            self.kind.label(),
            subject,
            self.generation
        )
    }

    /// A self-contained projection with explicit recovery. Source and change
    /// text never undergo line deduplication (repeated code can be meaningful).
    #[must_use]
    pub fn project(&self, budget: usize, query: &str) -> String {
        let header = format!(
            "[{}; recall query=evidence:{}]\n",
            self.header(),
            self.symbol
        );
        if header.len() >= budget {
            return String::new();
        }
        let text = match self.kind {
            EvidenceKind::Action | EvidenceKind::Source | EvidenceKind::Change => self.text.clone(),
            EvidenceKind::Diagnostic | EvidenceKind::Output => deduplicate_lines(&self.text),
        };
        format!("{header}{}", excerpt(&text, budget - header.len(), query))
    }
}

/// Collapse only consecutive, byte-identical log lines. Every run is marked.
#[must_use]
pub fn deduplicate_lines(text: &str) -> String {
    let mut out = String::new();
    let mut lines = text.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        let mut count = 1;
        while lines.peek() == Some(&line) {
            lines.next();
            count += 1;
        }
        let marker = format!("[previous line repeated {} more times]\n", count - 1);
        if count >= 3 && line.len() + marker.len() < line.len() * count {
            out.push_str(line);
            out.push_str(&marker);
        } else {
            for _ in 0..count {
                out.push_str(line);
            }
        }
    }
    out
}

/// Bounded exact lines selected around failures, query terms and both ends.
/// Gaps are explicit; parsing code or inferring a test verdict is not attempted.
#[must_use]
pub fn excerpt(text: &str, budget: usize, query: &str) -> String {
    const GAP: &str = "[... omitted; recall original ...]\n";
    if text.len() <= budget {
        return text.into();
    }
    if budget < GAP.len() {
        return String::new();
    }
    let lines: Vec<_> = text.split_inclusive('\n').collect();
    let terms: Vec<_> = query
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|s| s.len() >= 4)
        .take(32)
        .collect();
    let mut order = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if [
            "FAILED",
            "AssertionError",
            "Traceback",
            "Error:",
            "error:",
            "panic",
            "exit=",
            "test result:",
        ]
        .iter()
        .any(|s| line.contains(s))
        {
            order.extend(i.saturating_sub(2)..(i + 3).min(lines.len()));
        }
    }
    for (i, line) in lines.iter().enumerate() {
        if terms.iter().any(|term| line.contains(term)) {
            order.extend(i.saturating_sub(1)..(i + 2).min(lines.len()));
        }
    }
    order.extend(0..lines.len().min(3));
    order.extend(lines.len().saturating_sub(5)..lines.len());
    order.extend(0..lines.len());
    let mut selected = BTreeSet::new();
    // Reserve a gap for every selected line: conservative and bounded even
    // when all selected lines are disjoint.
    let mut used = GAP.len();
    for i in order {
        if selected.contains(&i) {
            continue;
        }
        let cost = lines[i].len().saturating_add(GAP.len());
        if used.saturating_add(cost) <= budget {
            selected.insert(i);
            used += cost;
        }
    }
    let mut out = String::new();
    let mut previous = 0;
    for i in selected {
        if i > previous {
            out.push_str(GAP);
        }
        out.push_str(lines[i]);
        previous = i + 1;
    }
    if previous < lines.len() {
        out.push_str(GAP);
    }
    out
}
