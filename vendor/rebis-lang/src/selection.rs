//! Immutable Fibonacci subtree views over charged context entries.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::{ChargedToken, ContextEntry, ContextOrigin, ContextTree};

/// Default maximum query-byte, match and node visits in one structural context operation.
pub const MAX_CONTEXT_VISITS: usize = 8_388_608;
/// Maximum retained nodes in one context value; exceeding it is an error.
pub const MAX_CONTEXT_SELECTIONS: usize = 65_536;

/// Work accounting shared by every nested selector in an operation.
#[derive(Debug)]
pub struct ContextBudget {
    remaining: usize,
    maximum: usize,
}

impl ContextBudget {
    /// Create a budget. A zero budget disables context traversal.
    #[must_use]
    pub const fn new(visits: usize) -> Self {
        Self {
            remaining: visits,
            maximum: visits,
        }
    }

    /// Claim traversal work before performing it.
    ///
    /// # Errors
    /// Returns an explicit diagnostic when the operation would exceed its limit.
    pub fn claim(&mut self, visits: usize) -> Result<(), String> {
        self.remaining = self.remaining.checked_sub(visits).ok_or_else(|| {
            format!(
                "context traversal limit of {} visits exceeded",
                self.maximum
            )
        })?;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Position {
    start: usize,
    capacity: usize,
    previous: usize,
}

/// A subtree of one immutable context entry. Its path describes an exact
/// Fibonacci partition without allocating another copy of the token tree.
#[derive(Clone, Debug)]
pub struct ContextSlice {
    entry: Arc<ContextEntry>,
    id: usize,
    path: Vec<Position>,
    rank: u64,
    focus: Option<usize>,
}

impl PartialEq for ContextSlice {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.entry, &other.entry) && self.path == other.path
    }
}
impl Eq for ContextSlice {}

impl ContextSlice {
    fn key(&self) -> (usize, usize, usize) {
        (
            Arc::as_ptr(&self.entry) as usize,
            self.start_token(),
            self.capacity(),
        )
    }
    fn root(id: usize, entry: Arc<ContextEntry>) -> Self {
        let (mut previous, mut capacity) = (0_usize, 1_usize);
        while capacity < entry.tokens.len() {
            (previous, capacity) = (capacity, capacity.saturating_add(previous.max(1)));
        }
        Self {
            entry,
            id,
            path: vec![Position {
                start: 0,
                capacity,
                previous,
            }],
            rank: 0,
            focus: None,
        }
    }

    fn position(&self) -> &Position {
        self.path.last().expect("a context path has a root")
    }

    /// Stable entry index within the archive snapshot which produced this value.
    #[must_use]
    pub const fn entry_id(&self) -> usize {
        self.id
    }

    /// Immutable source entry, retained even if the runtime advances or is dropped.
    #[must_use]
    pub fn entry(&self) -> &ContextEntry {
        &self.entry
    }

    /// The exact occupied tokens of this subtree.
    #[must_use]
    pub fn tokens(&self) -> &[ChargedToken] {
        let position = self.position();
        &self.entry.tokens[position.start
            ..position
                .start
                .saturating_add(position.capacity)
                .min(self.entry.tokens.len())]
    }

    /// First token offset within the entry.
    #[must_use]
    pub fn start_token(&self) -> usize {
        self.position().start
    }

    /// Fibonacci capacity of the selected subtree.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.position().capacity
    }

    /// Occupied token count, including whitespace.
    #[must_use]
    pub fn len(&self) -> usize {
        self.tokens().len()
    }

    /// Whether this view contains no tokens.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tokens().is_empty()
    }

    /// Exact sum of the subtree's token charges, independent of query ranking.
    #[must_use]
    pub fn charge(&self) -> u64 {
        self.entry
            .charge(self.start_token(), self.start_token() + self.len())
    }

    /// Charge of matching tokens from the last text selector.
    #[must_use]
    pub const fn rank(&self) -> u64 {
        self.rank
    }

    /// Exact source bytes represented by this view, without provenance headers.
    #[must_use]
    pub fn text(&self) -> String {
        self.tokens()
            .iter()
            .map(|token| token.text.as_str())
            .collect()
    }

    fn children(&self) -> Vec<Self> {
        let position = self.position();
        if position.capacity == 1 {
            return Vec::new();
        }
        let left = position.previous;
        let right = position.capacity - left;
        [
            (position.start, left, right),
            (position.start + left, right, left - right),
        ]
        .into_iter()
        .filter(|(start, _, _)| *start < self.entry.tokens.len())
        .map(|(start, capacity, previous)| {
            let mut child = self.clone();
            child.path.push(Position {
                start,
                capacity,
                previous,
            });
            child.rank = 0;
            child.focus = self
                .focus
                .filter(|focus| *focus >= start && *focus < start.saturating_add(capacity));
            child
        })
        .collect()
    }

    fn parent(&self) -> Self {
        let mut parent = self.clone();
        if parent.path.len() > 1 {
            parent.path.pop();
        }
        parent.rank = 0;
        parent
    }
}

/// First-class context value. Nodes share immutable token entries, so selection,
/// binding, navigation and flow never flatten or copy the underlying text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContextSelection {
    nodes: Vec<ContextSlice>,
}

impl ContextSelection {
    /// Select complete entry roots from a snapshot of the archive.
    ///
    /// # Errors
    /// Fails explicitly on a work or result-size limit; never silently truncates.
    pub fn all(tree: &ContextTree, budget: &mut ContextBudget) -> Result<Self, String> {
        budget.claim(tree.entries().len())?;
        if tree.entries().len() > MAX_CONTEXT_SELECTIONS {
            return Err(format!(
                "context selection limit of {MAX_CONTEXT_SELECTIONS} nodes exceeded"
            ));
        }
        let nodes = tree
            .entries()
            .iter()
            .enumerate()
            .map(|(id, entry)| ContextSlice::root(id, Arc::clone(entry)))
            .collect();
        Self::checked(nodes)
    }

    fn checked(nodes: Vec<ContextSlice>) -> Result<Self, String> {
        if nodes.len() > MAX_CONTEXT_SELECTIONS {
            return Err(format!(
                "context selection limit of {MAX_CONTEXT_SELECTIONS} nodes exceeded"
            ));
        }
        Ok(Self { nodes })
    }

    /// Selected nodes, in deterministic rank and source order.
    #[must_use]
    pub fn nodes(&self) -> &[ContextSlice] {
        &self.nodes
    }

    /// Select one node by its position, retaining its exact subtree identity.
    /// Hosts use this to navigate individual children in a context browser.
    ///
    /// # Errors
    /// Reports an absent child or exhausted traversal budget.
    pub fn at(&self, index: usize, budget: &mut ContextBudget) -> Result<Self, String> {
        budget.claim(1)?;
        let node = self
            .nodes
            .get(index)
            .ok_or("context child does not exist")?;
        Self::checked(vec![node.clone()])
    }

    /// Whether the selection has no matches. This is a valid typed value.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Refine inside the currently selected subtrees. Every distinct lexical
    /// query token must match within one node. The entire node is retained.
    ///
    /// # Errors
    /// Reports exhausted traversal work rather than partial results.
    pub fn matching(&self, query: &str, budget: &mut ContextBudget) -> Result<Self, String> {
        budget.claim(query.len())?;
        let terms: BTreeSet<_> = crate::context::lexical_tokens(query, 1)
            .into_iter()
            .filter(|token| !token.text.trim().is_empty())
            .map(|token| token.text.to_lowercase())
            .collect();
        if terms.is_empty() {
            return Ok(Self::default());
        }
        let mut nodes = Vec::new();
        for node in &self.nodes {
            budget.claim(1)?;
            let mut found = 0;
            let mut rank = 0;
            let mut focus = None;
            for term in &terms {
                budget.claim(1)?;
                let positions = node.entry.positions(term);
                let start = positions.partition_point(|position| *position < node.start_token());
                let end = positions
                    .partition_point(|position| *position < node.start_token() + node.len());
                if start == end {
                    break;
                }
                budget.claim(end - start)?;
                found += 1;
                for &position in &positions[start..end] {
                    focus = Some(focus.map_or(position, |prior: usize| prior.min(position)));
                    rank += u64::from(node.entry.tokens[position].charge);
                }
            }
            if found == terms.len() {
                let mut selected = node.clone();
                selected.rank = rank;
                selected.focus = focus;
                nodes.push(selected);
            }
        }
        nodes.sort_by(|a, b| {
            b.rank
                .cmp(&a.rank)
                .then_with(|| b.id.cmp(&a.id))
                .then_with(|| a.start_token().cmp(&b.start_token()))
        });
        Self::checked(nodes)
    }

    /// Descend one Fibonacci level. Leaves contribute no children.
    ///
    /// # Errors
    /// Reports exhausted traversal work or an oversized result.
    pub fn children(&self, budget: &mut ContextBudget) -> Result<Self, String> {
        budget.claim(self.nodes.len())?;
        let mut nodes = Vec::new();
        for node in &self.nodes {
            nodes.extend(node.children());
            if nodes.len() > MAX_CONTEXT_SELECTIONS {
                return Err(format!(
                    "context selection limit of {MAX_CONTEXT_SELECTIONS} nodes exceeded"
                ));
            }
        }
        Self::checked(nodes)
    }

    /// Ascend one level without crossing an entry boundary. Roots stay roots.
    ///
    /// # Errors
    /// Reports exhausted traversal work.
    pub fn parents(&self, budget: &mut ContextBudget) -> Result<Self, String> {
        budget.claim(self.nodes.len())?;
        let mut result = Self::default();
        let mut seen = BTreeSet::new();
        for node in &self.nodes {
            let parent = node.parent();
            if seen.insert(parent.key()) {
                result.nodes.push(parent);
            }
        }
        Ok(result)
    }

    /// Ordered union of sibling selections; the same subtree appears once.
    ///
    /// # Errors
    /// Reports exhausted work or too many selected nodes.
    pub fn union(&self, other: &Self, budget: &mut ContextBudget) -> Result<Self, String> {
        budget.claim(self.nodes.len().saturating_add(other.nodes.len()))?;
        let mut result = self.clone();
        let mut seen: BTreeSet<_> = self.nodes.iter().map(ContextSlice::key).collect();
        for node in &other.nodes {
            if seen.insert(node.key()) {
                result.nodes.push(node.clone());
            }
            if result.nodes.len() > MAX_CONTEXT_SELECTIONS {
                return Err(format!(
                    "context selection limit of {MAX_CONTEXT_SELECTIONS} nodes exceeded"
                ));
            }
        }
        Self::checked(result.nodes)
    }

    /// Intersect two selections, preserving only their common subtree ranges.
    ///
    /// # Errors
    /// Reports exhausted traversal work or too many selected nodes.
    pub fn intersection(&self, other: &Self, budget: &mut ContextBudget) -> Result<Self, String> {
        budget.claim(self.nodes.len().saturating_mul(other.nodes.len()))?;
        let mut nodes = Vec::new();
        let mut seen = BTreeSet::new();
        for left in &self.nodes {
            for right in &other.nodes {
                if !Arc::ptr_eq(&left.entry, &right.entry) {
                    continue;
                }
                let selected = if left.path.starts_with(&right.path) {
                    left
                } else if right.path.starts_with(&left.path) {
                    right
                } else {
                    continue;
                };
                if seen.insert(selected.key()) {
                    nodes.push(selected.clone());
                }
                if nodes.len() > MAX_CONTEXT_SELECTIONS {
                    return Err(format!(
                        "context selection limit of {MAX_CONTEXT_SELECTIONS} nodes exceeded"
                    ));
                }
            }
        }
        Self::checked(nodes)
    }

    /// Retain nodes whose occupied token count is in an inclusive range.
    ///
    /// # Errors
    /// Reports an invalid range or exhausted traversal work.
    pub fn by_span(
        &self,
        minimum: usize,
        maximum: usize,
        budget: &mut ContextBudget,
    ) -> Result<Self, String> {
        if minimum > maximum {
            return Err("context span minimum exceeds maximum".into());
        }
        budget.claim(self.nodes.len())?;
        Self::checked(
            self.nodes
                .iter()
                .filter(|node| (minimum..=maximum).contains(&node.len()))
                .cloned()
                .collect(),
        )
    }

    /// Retain nodes whose total charge is in an inclusive range.
    ///
    /// # Errors
    /// Reports an invalid range or exhausted traversal work.
    pub fn by_charge(
        &self,
        minimum: u64,
        maximum: u64,
        budget: &mut ContextBudget,
    ) -> Result<Self, String> {
        if minimum > maximum {
            return Err("context charge minimum exceeds maximum".into());
        }
        let mut nodes = Vec::new();
        for node in &self.nodes {
            budget.claim(1)?;
            if (minimum..=maximum).contains(&node.charge()) {
                nodes.push(node.clone());
            }
        }
        Self::checked(nodes)
    }

    /// Filter by explicit provenance.
    ///
    /// # Errors
    /// Reports exhausted traversal work.
    pub fn by_origin(
        &self,
        origin: ContextOrigin,
        budget: &mut ContextBudget,
    ) -> Result<Self, String> {
        budget.claim(self.nodes.len())?;
        Self::checked(
            self.nodes
                .iter()
                .filter(|node| node.entry.origin == origin)
                .cloned()
                .collect(),
        )
    }

    /// Explicitly retain at most the first `count` ranked nodes.
    #[must_use]
    pub fn take(&self, count: usize) -> Self {
        Self {
            nodes: self.nodes.iter().take(count).cloned().collect(),
        }
    }

    /// Bounded rendering for provider/trace boundaries. The value itself is
    /// never clipped. Headers report original entry byte spans and charge.
    #[must_use]
    pub fn render(&self, budget: usize) -> String {
        let mut out = String::new();
        for node in &self.nodes {
            let all_tokens = node.tokens();
            let focus = node.focus.unwrap_or(node.start_token()) - node.start_token();
            let mut start = focus.saturating_sub(8);
            while all_tokens[focus].start - all_tokens[start].start > 144 {
                start += 1;
            }
            let tokens = &all_tokens[start..(start + 55).min(all_tokens.len())];
            let Some(first) = tokens.first() else {
                continue;
            };
            let separator = if out.is_empty() { "" } else { "\n\n" };
            // Reserve a header using the largest possible end offset. Build
            // only the bytes that fit, even when a source entry is enormous.
            let end = tokens.last().map_or(first.end, |token| token.end);
            let header = format!(
                "[{} #{} bytes {}..{} charge={} span={}/{}]\n",
                node.entry.origin.label(),
                node.id,
                first.start,
                end,
                node.charge(),
                node.len(),
                node.capacity()
            );
            let mut remaining = budget.saturating_sub(out.len() + separator.len() + header.len());
            if remaining == 0 {
                break;
            }
            let mut excerpt = String::new();
            for token in tokens {
                let mut count = token.text.len().min(remaining);
                while !token.text.is_char_boundary(count) {
                    count -= 1;
                }
                excerpt.push_str(&token.text[..count]);
                remaining -= count;
                if count < token.text.len() {
                    break;
                }
            }
            if excerpt.is_empty() {
                break;
            }
            let header = format!(
                "[{} #{} bytes {}..{} charge={} span={}/{}]\n",
                node.entry.origin.label(),
                node.id,
                first.start,
                first.start + excerpt.len(),
                node.charge(),
                node.len(),
                node.capacity()
            );
            out.push_str(separator);
            out.push_str(&header);
            out.push_str(&excerpt);
            if first.start + excerpt.len() < end {
                break;
            }
        }
        out
    }
}
