//! The record: what every Rebis expression is evaluated against.
//!
//! In abraxas this is the life record; at a kaos gate it is the candidates'
//! own text; on the CLI it is whatever the caller pipes in. The calculus is
//! the same everywhere: lines of evidence plus their co-occurrence graph.

use std::collections::{BTreeMap, BTreeSet};

/// Words carrying no intent: dropped so connective tissue neither helps nor
/// hurts resolution.
///
/// English, and therefore a default rather than a law. A record kept in another
/// language filters nothing under this list, so its connective tissue becomes
/// content and pollutes the co-occurrence graph — build the record with
/// [`Record::with_stopwords`] to supply the right list for the text at hand.
///
/// The one-character entries are the tails an apostrophe leaves behind (`t` of
/// `can't`, `m` of `I'm`). They live here, and not under a length floor,
/// because a length floor cannot tell them from an element symbol.
pub const DEFAULT_STOPWORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "can", "could", "d", "did", "do",
    "does", "for", "from", "had", "has", "have", "how", "i", "if", "in", "into", "is", "it", "its",
    "ll", "m", "me", "my", "no", "not", "of", "on", "or", "our", "please", "re", "s", "should",
    "so", "t", "than", "that", "the", "their", "them", "then", "there", "these", "they", "this",
    "to", "ve", "was", "we", "were", "what", "when", "where", "which", "who", "why", "will",
    "with", "would", "you", "your",
];

/// The shortest token kept.
///
/// One, deliberately. A single character is a content word in most of what this
/// language is pointed at — an element symbol (`C`, `N`, `O`, `S`, `P`), a math
/// variable (`n`, `k`, `x`), a step number. A two-character floor silently
/// deleted exactly those, so a chemistry run could not recall on the elements it
/// was about. What that floor was really catching was English contraction
/// tails, and those are named in [`DEFAULT_STOPWORDS`] now, where a host that
/// wants them back can say so.
pub const MIN_TOKEN_CHARS: usize = 1;

/// Split a text into lowercase alphanumeric runs, dropping what `is_stopword`
/// rejects and anything shorter than [`MIN_TOKEN_CHARS`].
fn tokenize<F: Fn(&str) -> bool>(text: &str, is_stopword: F) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut word = String::new();
    for c in text.chars().chain(std::iter::once(' ')) {
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
        } else if !word.is_empty() {
            let w = std::mem::take(&mut word);
            if w.chars().count() >= MIN_TOKEN_CHARS && !is_stopword(&w) {
                out.insert(w);
            }
        }
    }
    out
}

/// The content tokens of a text under [`DEFAULT_STOPWORDS`].
///
/// A record with its own stopwords must tokenize a topic the same way it
/// tokenized its evidence, or the two will not meet — use [`Record::tokens`]
/// rather than this whenever a record is in hand.
#[must_use]
pub fn content_tokens(text: &str) -> BTreeSet<String> {
    tokenize(text, |w| DEFAULT_STOPWORDS.contains(&w))
}

/// The content tokens of a text under a caller's stopword list.
#[must_use]
pub fn content_tokens_with(text: &str, stopwords: &BTreeSet<String>) -> BTreeSet<String> {
    tokenize(text, |w| stopwords.contains(w))
}

/// Lines of evidence plus their co-occurrence graph. Raw line text is kept
/// alongside the token sets so agent prompts can quote actual evidence.
/// `Clone` supports snapshot isolation: concurrent square branches each
/// evaluate against a copy and merge accepted answers back in source order.
#[derive(Clone)]
pub struct Record {
    context: crate::ContextTree,
    lines: Vec<BTreeSet<String>>,
    raw: Vec<String>,
    /// Which lines have been superseded, parallel to `lines`.
    ///
    /// A tombstone rather than a removal, and that is not squeamishness: a
    /// line's id IS its index, and both `Flashback` and `Concept` carry ids.
    /// Deleting from the middle would renumber everything after it and quietly
    /// invalidate every id already handed out. Tombstoning keeps ids stable and
    /// append order intact, so a recall that has already resolved cannot change
    /// its mind — and the superseded text stays readable in the trace, which is
    /// the same split an imaginary space draws between evidence and account.
    buried: Vec<bool>,
    stopwords: BTreeSet<String>,
    /// Every token's line ids — an ordinary inverted index, kept in step
    /// with `lines`/`raw`/`buried` by `append_text` alone (the only place
    /// any of the four ever grows).
    ///
    /// What this exists to avoid: `related`, `recall`, and `evidence` each
    /// used to scan every line in the record to find the ones mentioning a
    /// term — correct, and O(record size) per call regardless of how few
    /// lines actually matched. A run with many recalls threaded through a
    /// large record paid that scan on every single one. The index turns
    /// "which lines mention this term" into a direct lookup, so each of the
    /// three now costs time proportional to how many lines actually
    /// qualify, not how many the record holds. Burial is deliberately NOT
    /// reflected here — a buried line still co-occurs with everything it
    /// always did, and each caller that needs to exclude buried lines
    /// already does so itself, exactly as before this index existed.
    index: BTreeMap<String, BTreeSet<usize>>,
}

impl Record {
    /// Build a record from texts; every non-empty line becomes evidence.
    #[must_use]
    pub fn from_texts<S: AsRef<str>>(texts: &[S]) -> Record {
        Record::with_stopwords(texts, DEFAULT_STOPWORDS.iter().map(|w| (*w).to_string()))
    }

    /// Build a record that filters its own stopwords.
    ///
    /// The list is kept on the record because a topic must be tokenized exactly
    /// as the evidence was: filter one and not the other and a recall searches
    /// under terms its own lines never carried.
    #[must_use]
    pub fn with_stopwords<S: AsRef<str>, I: IntoIterator<Item = String>>(
        texts: &[S],
        stopwords: I,
    ) -> Record {
        let mut record = Record {
            context: crate::ContextTree::default(),
            lines: Vec::new(),
            raw: Vec::new(),
            buried: Vec::new(),
            stopwords: stopwords.into_iter().collect(),
            index: BTreeMap::new(),
        };
        for text in texts {
            record.append_text(text.as_ref());
        }
        record
    }

    /// Tokenize a text the way this record tokenized its evidence.
    #[must_use]
    pub fn tokens(&self, text: &str) -> BTreeSet<String> {
        content_tokens_with(text, &self.stopwords)
    }

    /// Whether the record holds no evidence at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Number of evidence lines.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Append text as new evidence lines. Generation grows the record;
    /// nothing is ever silently replaced.
    pub fn append_text(&mut self, text: &str) {
        self.context.append(crate::ContextOrigin::Input, text);
        self.append_evidence(text);
    }

    /// The complete token context, separate from accepted evidence.
    #[must_use]
    pub fn context(&self) -> &crate::ContextTree {
        &self.context
    }

    /// Let a host append source, retained output, or complete chat turns.
    pub fn context_mut(&mut self) -> &mut crate::ContextTree {
        &mut self.context
    }

    pub(crate) fn append_evidence(&mut self, text: &str) {
        for line in text.lines() {
            let toks = content_tokens_with(line, &self.stopwords);
            if !toks.is_empty() {
                let id = self.lines.len();
                for token in &toks {
                    self.index.entry(token.clone()).or_default().insert(id);
                }
                self.lines.push(toks);
                self.raw.push(line.trim().to_string());
                self.buried.push(false);
            }
        }
    }

    /// Line ids mentioning at least one of `terms`, from the inverted index.
    ///
    /// Buried lines are included — burial is a fact each caller applies for
    /// itself (`related` never has, `recall` and `evidence` always have),
    /// not a fact this lookup knows.
    fn candidates(&self, terms: &BTreeSet<String>) -> BTreeSet<usize> {
        let mut out = BTreeSet::new();
        for term in terms {
            if let Some(ids) = self.index.get(term) {
                out.extend(ids.iter().copied());
            }
        }
        out
    }

    /// Whether this text is already evidence, line for line.
    ///
    /// An exact comparison against the stored raw lines, not a recall: the
    /// question is whether appending would duplicate, and two lines that merely
    /// resolve to each other are still two lines.
    #[must_use]
    pub fn holds(&self, text: &str) -> bool {
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .all(|line| self.raw.iter().any(|held| held == line))
    }

    /// The tokens of one evidence line, by id.
    #[must_use]
    pub fn line(&self, id: usize) -> Option<&BTreeSet<String>> {
        self.lines.get(id)
    }

    /// The raw text of one evidence line, by id.
    #[must_use]
    pub fn raw(&self, id: usize) -> Option<&str> {
        self.raw.get(id).map(String::as_str)
    }

    /// One-hop co-occurrence neighbors of `term`, strongest first, bounded —
    /// the collider's `related()` scoped to this record.
    fn related(&self, term: &str) -> Vec<(String, u32)> {
        let mut weights: BTreeMap<String, u32> = BTreeMap::new();
        let asked: BTreeSet<String> = std::iter::once(term.to_string()).collect();
        for id in self.candidates(&asked) {
            for other in &self.lines[id] {
                if other != term {
                    *weights.entry(other.clone()).or_insert(0) += 1;
                }
            }
        }
        let mut out: Vec<(String, u32)> = weights.into_iter().collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        out.truncate(4);
        out
    }

    /// Recall the evidence a topic reaches — the flashback calculus.
    ///
    /// The topic's content tokens are broadened one hop through the
    /// co-occurrence graph, so a flashback reaches what the record ASSOCIATES
    /// with the topic and not only lines that repeat its words. Lines are then
    /// ranked: a token asked for outweighs a token merely associated (2:1), and
    /// ties break toward the MOST RECENT line, because the newest evidence on a
    /// topic is the one that supersedes the rest.
    ///
    /// Reading the record never fires a model and never grows the record, so a
    /// flashback costs nothing and cannot feed on itself.
    ///
    /// Two bounds, and the second is the one that binds. `limit` caps how many
    /// lines come back; `budget` caps how many characters they may spend
    /// between them. Lines alone were never a bound on size: a line is whatever
    /// text a model happened to put a newline after, so the same finding is one
    /// line in prose and eight in bullets. Counting only lines let a verbose
    /// answer buy recall slots from a terse one, and let eight paragraphs pass
    /// for a quotation. The character budget is what actually holds.
    ///
    /// The strongest line always comes back, whatever it costs — a recall that
    /// returned nothing because its best evidence was long would read as a
    /// topic the record knows nothing about, which is a different claim.
    #[must_use]
    pub fn recall(&self, topic: &str, limit: usize, budget: usize) -> Flashback {
        let asked = self.tokens(topic);
        let terms = self.broaden(&asked);
        // Every line with nonzero weight mentions at least one term in
        // `terms` (`terms` ⊇ `asked`, and weight is built entirely from
        // matches against the two), so the index's candidates for `terms`
        // are exactly the lines worth scoring at all — nothing a full scan
        // would have found is missed.
        let mut ranked: Vec<(usize, usize)> = self
            .candidates(&terms)
            .into_iter()
            .filter_map(|id| {
                if self.buried[id] {
                    return None;
                }
                let line = &self.lines[id];
                let direct = asked.iter().filter(|t| line.contains(*t)).count();
                let associated = terms
                    .iter()
                    .filter(|t| !asked.contains(*t) && line.contains(*t))
                    .count();
                let weight = 2 * direct + associated;
                (weight > 0).then_some((weight, id))
            })
            .collect();
        // Strongest first; newest wins a tie.
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        ranked.truncate(limit);
        let mut lines = Vec::new();
        let mut spent = 0usize;
        for (_, id) in ranked {
            let cost = self.raw.get(id).map_or(0, |line| line.chars().count());
            if !lines.is_empty() && spent.saturating_add(cost) > budget {
                break;
            }
            spent = spent.saturating_add(cost);
            lines.push(id);
        }
        Flashback { terms, lines }
    }

    /// Broaden a term set one hop through the co-occurrence graph.
    pub(crate) fn broaden(&self, terms: &BTreeSet<String>) -> BTreeSet<String> {
        let mut out = terms.clone();
        for term in terms {
            for (rel, _w) in self.related(term) {
                out.insert(rel);
            }
        }
        out
    }

    /// The evidence of a term set: line ids mentioning any term.
    pub(crate) fn evidence(&self, terms: &BTreeSet<String>) -> BTreeSet<usize> {
        self.candidates(terms)
            .into_iter()
            .filter(|id| !self.buried[*id])
            .collect()
    }

    /// Bury every line older than `mark` that the topic reaches directly.
    ///
    /// Returns what it buried, so the run can report it: this is the one
    /// operation that makes evidence unreachable, and one that did it quietly
    /// would be worse than not having it.
    ///
    /// **Direct token matches only — deliberately not broadened.** Broadening
    /// exists so a recall can FIND related evidence; using it to destroy
    /// evidence would let a supersession about the parser evict lines about the
    /// tokenizer merely because the two co-occur. The cost of that choice is
    /// real: a lower-ranked near-miss can survive and resurface later. That is
    /// the safer failure.
    ///
    /// `mark` is where the record stood before the superseding work ran, so a
    /// correction never buries itself — its own answer was appended by the
    /// prompt that produced it and sits at or past the mark.
    pub fn supersede(&mut self, topic: &str, mark: usize) -> Vec<String> {
        let asked = self.tokens(topic);
        if asked.is_empty() {
            return Vec::new();
        }
        let mut buried = Vec::new();
        for id in 0..mark.min(self.lines.len()) {
            if self.buried[id] || !asked.iter().any(|term| self.lines[id].contains(term)) {
                continue;
            }
            self.buried[id] = true;
            if let Some(text) = self.raw.get(id) {
                buried.push(text.clone());
            }
        }
        buried
    }
}

/// What a flashback recalled: the terms it searched under, and the evidence
/// lines it reached, strongest first.
///
/// `terms` is the topic broadened one hop, so it names what the association
/// actually reached — not only what was asked for.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Flashback {
    /// The broadened topic: every term the recall searched under.
    pub terms: BTreeSet<String>,
    /// Ids of the recalled evidence lines, strongest first.
    pub lines: Vec<usize>,
}

impl Flashback {
    /// Whether the record held nothing on this topic.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The recalled evidence as text, one line each, in recall order.
    ///
    /// Empty when nothing was remembered — the caller decides what an
    /// unanswered flashback means in its position.
    ///
    /// Unbounded: [`Record::recall`] already held the selection to its budget,
    /// so the only text this can return in excess of one is a single line that
    /// was over budget by itself and came back anyway. Anything writing a recall
    /// into a prompt should use [`Flashback::text_within`].
    #[must_use]
    pub fn text(&self, record: &Record) -> String {
        let mut out = String::new();
        for id in &self.lines {
            if let Some(line) = record.raw(*id) {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(line);
            }
        }
        out
    }

    /// The recalled evidence as text, cut to `budget` characters.
    ///
    /// Closes the one gap [`Record::recall`]'s budget deliberately leaves: the
    /// strongest line comes back however long it is, and a model that answers
    /// in unbroken prose makes every answer exactly one line. Without this, a
    /// recall of a single 3,000-word paragraph splices all of it into the next
    /// prompt — the dump the line cap was written to prevent.
    ///
    /// A cut is marked with `…`, because evidence that was trimmed and evidence
    /// that ended are different things and a reader cannot otherwise tell.
    #[must_use]
    pub fn text_within(&self, record: &Record, budget: usize) -> String {
        let full = self.text(record);
        if full.chars().count() <= budget {
            return full;
        }
        let mut out: String = full.chars().take(budget).collect();
        out.push('…');
        out
    }
}

/// What an expression evaluates to: terms, the evidence they resolve to, and
/// the score of the operation that produced them.
#[derive(Clone, Debug, PartialEq)]
pub struct Concept {
    /// The surviving terms.
    pub terms: BTreeSet<String>,
    /// Ids of the record lines this concept rests on.
    pub evidence: BTreeSet<usize>,
    /// Score of the producing operation in `0..=1`: overlap for the square,
    /// surviving fraction for the arrows, 1.0 for resolution/composition.
    pub score: f32,
}
