//! Lossless charged context, stored in a persistent Fibonacci token tree.
//!
//! These are lexical tokens, not a provider's BPE vocabulary. Whitespace and
//! punctuation survive reconstruction. Search is local and never calls an oracle.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Where a piece of searchable context came from. This is provenance, not authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextOrigin {
    /// Canonical program or imported module source.
    Source,
    /// Initial record or an obtained input.
    Input,
    /// The actual prompt sent by the evaluator.
    Prompt,
    /// An accepted model answer.
    Output,
    /// An answer produced inside an imaginary space, retained only as history.
    ImaginedOutput,
    /// A model's explicit refusal text.
    Refusal,
    /// A runtime diagnostic, retained as history rather than evidence.
    Diagnostic,
    /// Retained host/tool output associated with a chat turn.
    Trace,
    /// A user turn from the host's complete conversation.
    ChatUser,
    /// An assistant turn from the host's complete conversation.
    ChatAssistant,
}

impl ContextOrigin {
    /// Default retrieval weight of each non-whitespace token.
    #[must_use]
    pub const fn charge(self) -> u32 {
        match self {
            Self::Source
            | Self::Prompt
            | Self::ImaginedOutput
            | Self::Refusal
            | Self::Diagnostic
            | Self::Trace => 1,
            Self::Input | Self::ChatUser => 2,
            Self::Output | Self::ChatAssistant => 3,
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Input => "input",
            Self::Prompt => "prompt",
            Self::Output => "output",
            Self::ImaginedOutput => "imagined-output",
            Self::Refusal => "refusal",
            Self::Diagnostic => "diagnostic",
            Self::Trace => "trace",
            Self::ChatUser => "chat-user",
            Self::ChatAssistant => "chat-assistant",
        }
    }
}

/// One lossless lexical token with a nonnegative retrieval weight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChargedToken {
    /// Exact text, including whitespace tokens.
    pub text: String,
    /// UTF-8 byte offset within its context entry.
    pub start: usize,
    /// Exclusive UTF-8 byte offset within its context entry.
    pub end: usize,
    /// Retrieval weight; whitespace always has zero charge.
    pub charge: u32,
}

/// One immutable input, source, output, or chat turn.
#[derive(Clone, Debug)]
pub struct ContextEntry {
    charge_prefix: Vec<u64>,
    positions: BTreeMap<String, Vec<usize>>,
    /// Provenance of this entry.
    pub origin: ContextOrigin,
    /// Exact text represented as tokens, with no parallel string copy.
    pub tokens: Vec<ChargedToken>,
}

impl ContextEntry {
    pub(crate) fn positions(&self, term: &str) -> &[usize] {
        self.positions.get(term).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn charge(&self, start: usize, end: usize) -> u64 {
        self.charge_prefix[end] - self.charge_prefix[start]
    }

    /// Reconstruct the original text exactly.
    #[must_use]
    pub fn text(&self) -> String {
        self.tokens
            .iter()
            .map(|token| token.text.as_str())
            .collect()
    }
}

/// A Fibonacci-capacity subtree. Only the last occupied path may be partial.
#[derive(Clone, Debug)]
pub struct ContextNode {
    /// Fibonacci capacity: 1, 2, 3, 5, 8, ... tokens.
    pub capacity: usize,
    /// Number of occupied token leaves.
    pub len: usize,
    /// Sum of token charges below this node.
    pub charge: u64,
    /// Earlier tokens; capacity is the preceding Fibonacci number.
    pub left: Option<Arc<Self>>,
    /// Later tokens; capacity is the second preceding Fibonacci number.
    pub right: Option<Arc<Self>>,
    previous: usize,
    bloom: u64,
    leaf: Option<(usize, usize)>,
}

impl ContextNode {
    fn empty(capacity: usize, previous: usize) -> Self {
        Self {
            capacity,
            previous,
            len: 0,
            charge: 0,
            bloom: 0,
            left: None,
            right: None,
            leaf: None,
        }
    }

    fn insert(&mut self, entry: usize, index: usize, token: &ChargedToken) {
        self.len += 1;
        self.charge += u64::from(token.charge);
        self.bloom |= token_mask(&token.text);
        if self.capacity == 1 {
            self.leaf = Some((entry, index));
            return;
        }
        let left_capacity = self.previous;
        let right_capacity = self.capacity - left_capacity;
        let (child, capacity, previous) =
            if self.left.as_ref().map_or(0, |node| node.len) < left_capacity {
                (&mut self.left, left_capacity, right_capacity)
            } else {
                (
                    &mut self.right,
                    right_capacity,
                    left_capacity - right_capacity,
                )
            };
        let child = child.get_or_insert_with(|| Arc::new(Self::empty(capacity, previous)));
        Arc::make_mut(child).insert(entry, index, token);
    }
}

/// Full context archive. Clones share immutable entries and tree paths;
/// appending detaches only the rightmost path, preserving branch snapshots.
#[derive(Clone, Debug, Default)]
pub struct ContextTree {
    entries: Vec<Arc<ContextEntry>>,
    root: Option<Arc<ContextNode>>,
}

/// One ranked excerpt, with token and byte provenance in its original entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextHit {
    /// Index into `ContextTree::entries`.
    pub entry: usize,
    /// Entry provenance.
    pub origin: ContextOrigin,
    /// First included token.
    pub start_token: usize,
    /// Exclusive last included token.
    pub end_token: usize,
    /// First included byte in the original entry.
    pub start: usize,
    /// Exclusive last included byte in the original entry.
    pub end: usize,
    /// Sum of matching token charges.
    pub charge: u64,
    /// Exact excerpt, without generated explanations.
    pub text: String,
}

pub(crate) fn lexical_tokens(text: &str, charge: u32) -> Vec<ChargedToken> {
    fn class(c: char) -> u8 {
        if c.is_whitespace() {
            0
        } else if c.is_alphanumeric() || c == '_' {
            1
        } else {
            2
        }
    }
    let mut tokens = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let kind = class(c);
        let mut end = start + c.len_utf8();
        while kind != 2 && chars.peek().is_some_and(|(_, next)| class(*next) == kind) {
            let (at, next) = chars.next().expect("peeked");
            end = at + next.len_utf8();
        }
        tokens.push(ChargedToken {
            text: text[start..end].to_string(),
            start,
            end,
            charge: if kind == 0 { 0 } else { charge },
        });
    }
    tokens
}

fn token_mask(text: &str) -> u64 {
    if text.trim().is_empty() {
        return 0;
    }
    let hash = text
        .to_lowercase()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
        });
    (1 << (hash % 64)) | (1 << ((hash >> 32) % 64))
}

impl ContextTree {
    /// Immutable entries, in insertion order.
    #[must_use]
    pub fn entries(&self) -> &[Arc<ContextEntry>] {
        &self.entries
    }

    /// The root of the entire context, including every entry.
    #[must_use]
    pub fn root(&self) -> Option<&ContextNode> {
        self.root.as_deref()
    }

    /// Append losslessly using the origin's default token charge.
    pub fn append(&mut self, origin: ContextOrigin, text: &str) {
        self.append_charged(origin, text, origin.charge());
    }

    /// Append with an explicit nonnegative charge. Charge measures retrieval
    /// priority, not truth; even zero-charge non-whitespace tokens can match.
    pub fn append_charged(&mut self, origin: ContextOrigin, text: &str, charge: u32) {
        let tokens = lexical_tokens(text, charge);
        let mut charge_prefix = Vec::with_capacity(tokens.len() + 1);
        charge_prefix.push(0_u64);
        let mut positions: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (index, token) in tokens.iter().enumerate() {
            if !token.text.trim().is_empty() {
                positions
                    .entry(token.text.to_lowercase())
                    .or_default()
                    .push(index);
            }
            charge_prefix
                .push(charge_prefix.last().copied().unwrap_or(0) + u64::from(token.charge));
        }
        self.append_entry(Arc::new(ContextEntry {
            charge_prefix,
            positions,
            origin,
            tokens,
        }));
    }

    pub(crate) fn append_source(&mut self, text: &str) {
        // A host may already have supplied this exact source. Preserve distinct
        // versions, but do not spend two result slots on the same program.
        if !self
            .entries
            .iter()
            .any(|entry| entry.origin == ContextOrigin::Source && entry.text() == text)
        {
            self.append(ContextOrigin::Source, text);
        }
    }

    /// Append another archive in entry order, sharing its immutable token
    /// entries. New entries receive indices in this archive; existing views
    /// keep their original snapshot indices and remain valid.
    pub fn extend(&mut self, other: &Self) {
        for entry in &other.entries {
            self.append_entry(Arc::clone(entry));
        }
    }

    pub(crate) fn append_entry(&mut self, entry: Arc<ContextEntry>) {
        if entry.tokens.is_empty() {
            return;
        }
        let id = self.entries.len();
        for (index, token) in entry.tokens.iter().enumerate() {
            if let Some(root) = &self.root {
                if root.len == root.capacity {
                    let mut parent = ContextNode::empty(
                        root.capacity
                            .checked_add(root.previous.max(1))
                            .expect("context capacity overflow"),
                        root.capacity,
                    );
                    parent.len = root.len;
                    parent.charge = root.charge;
                    parent.bloom = root.bloom;
                    parent.left = self.root.take();
                    self.root = Some(Arc::new(parent));
                }
            }
            let root = self
                .root
                .get_or_insert_with(|| Arc::new(ContextNode::empty(1, 0)));
            Arc::make_mut(root).insert(id, index, token);
        }
        self.entries.push(entry);
    }

    /// Search the whole tree, pruning subtrees whose Bloom summaries exclude
    /// every query token. Exact leaf comparisons eliminate false positives.
    /// All distinct query tokens must occur within the same entry. Rank by
    /// summed charge, then by newest entry; excerpts contain up to 55 tokens
    /// around the first match. No stemming, embeddings, or model calls occur.
    #[must_use]
    pub fn search(&self, query: &str, limit: usize) -> Vec<ContextHit> {
        let terms: BTreeSet<String> = lexical_tokens(query, 1)
            .into_iter()
            .filter(|token| !token.text.trim().is_empty())
            .map(|token| token.text.to_lowercase())
            .collect();
        if terms.is_empty() || limit == 0 {
            return Vec::new();
        }
        let masks: Vec<u64> = terms.iter().map(|term| token_mask(term)).collect();
        let mut stack: Vec<&ContextNode> = self.root().into_iter().collect();
        let mut matched: BTreeMap<usize, (BTreeSet<String>, u64, usize)> = BTreeMap::new();
        while let Some(node) = stack.pop() {
            if !masks.iter().any(|mask| node.bloom & mask == *mask) {
                continue;
            }
            if let Some((entry, index)) = node.leaf {
                let token = &self.entries[entry].tokens[index];
                let term = token.text.to_lowercase();
                if terms.contains(&term) {
                    let hit = matched
                        .entry(entry)
                        .or_insert_with(|| (BTreeSet::new(), 0, index));
                    hit.0.insert(term);
                    hit.1 += u64::from(token.charge);
                    hit.2 = hit.2.min(index);
                }
            } else {
                stack.extend(node.right.as_deref());
                stack.extend(node.left.as_deref());
            }
        }
        let mut ranked: Vec<_> = matched
            .into_iter()
            .filter(|(_, (found, _, _))| found.len() == terms.len())
            .collect();
        ranked.sort_by(|(a, (_, ac, _)), (b, (_, bc, _))| bc.cmp(ac).then_with(|| b.cmp(a)));
        ranked
            .into_iter()
            .take(limit)
            .map(|(id, (_, charge, first))| {
                let entry = &self.entries[id];
                let mut start = first.saturating_sub(8);
                // A huge whitespace or word token before the match must not
                // consume the whole wire budget before the match is reached.
                while entry.tokens[first].start - entry.tokens[start].start > 144 {
                    start += 1;
                }
                let end = (start + 55).min(entry.tokens.len());
                ContextHit {
                    entry: id,
                    origin: entry.origin,
                    start_token: start,
                    end_token: end,
                    start: entry.tokens[start].start,
                    end: entry.tokens[end - 1].end,
                    charge,
                    text: entry.tokens[start..end]
                        .iter()
                        .map(|token| token.text.as_str())
                        .collect(),
                }
            })
            .collect()
    }

    /// Render ranked excerpts within a strict UTF-8 byte budget, including
    /// provenance headers. An empty query or no matches returns empty text.
    #[must_use]
    pub fn search_text(&self, query: &str, limit: usize, budget: usize) -> String {
        let mut out = String::new();
        for hit in self.search(query, limit) {
            let header = format!(
                "[{} #{} bytes {}..{} charge={}]\n",
                hit.origin.label(),
                hit.entry,
                hit.start,
                hit.end,
                hit.charge
            );
            let separator = if out.is_empty() { "" } else { "\n\n" };
            let available = budget.saturating_sub(out.len() + separator.len() + header.len());
            if available == 0 {
                break;
            }
            let mut end = hit.text.len().min(available);
            while !hit.text.is_char_boundary(end) {
                end -= 1;
            }
            if end == 0 {
                break;
            }
            // Report the bytes actually returned, even when the last hit is clipped.
            let header = format!(
                "[{} #{} bytes {}..{} charge={}]\n",
                hit.origin.label(),
                hit.entry,
                hit.start,
                hit.start + end,
                hit.charge
            );
            out.push_str(separator);
            out.push_str(&header);
            out.push_str(&hit.text[..end]);
            if end < hit.text.len() {
                break;
            }
        }
        out
    }
}
