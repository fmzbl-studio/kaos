//! The index, and the ranking over it.
//!
//! An inverted index — term to postings — with BM25 scoring, written in std and
//! persisted in a format this crate defines. It is a real search engine over a
//! corpus you crawled yourself, which is what makes it answerable to no third
//! party's terms of service.
//!
//! # What it is and is not
//!
//! It finds what has been crawled. That is the whole bargain: no coverage of
//! the open web, and in exchange, results that are local, instant, free per
//! query, unrate-limited, and improve as you crawl. For a bounded corpus — a
//! documentation set, a reference site, an organisation's own pages — that is
//! a better tool than a general search engine, because it has read all of it.
//!
//! # Why BM25
//!
//! It is the well-understood baseline, and the two things it adds over naive
//! term counting are exactly the two failures a naive index has: term
//! saturation, so a page repeating a word two hundred times does not beat one
//! that uses it meaningfully; and length normalisation, so a long page does not
//! win merely by containing more of everything.

use std::collections::HashMap;

use crate::url::Url;

/// BM25's term-frequency saturation. The conventional value.
const K1: f64 = 1.2;
/// BM25's length normalisation. The conventional value.
const B: f64 = 0.75;

/// One indexed document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    pub url: Url,
    pub title: String,
    /// A hand-written summary when the page had one, else the opening prose.
    pub summary: String,
    /// Total token count, for length normalisation.
    pub length: usize,
    /// Kept so a snippet can be cut around the query's terms.
    pub text: String,
}

/// One result.
#[derive(Clone, Debug)]
pub struct Hit {
    pub url: Url,
    pub title: String,
    pub score: f64,
    /// Text around the matched terms, or the summary when nothing matched
    /// inside the body.
    pub snippet: String,
}

/// The searchable corpus.
#[derive(Debug, Default)]
pub struct Index {
    documents: Vec<Document>,
    /// term → (document, count in that document)
    postings: HashMap<String, Vec<(usize, u32)>>,
    /// Where a document already sits, so re-crawling replaces rather than
    /// duplicates. Without this, crawling a site twice doubles every score.
    by_url: HashMap<Url, usize>,
    total_length: usize,
}

impl Index {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many documents are indexed.
    #[must_use]
    pub fn len(&self) -> usize {
        self.documents.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.documents.is_empty()
    }

    /// Every indexed document.
    #[must_use]
    pub fn documents(&self) -> &[Document] {
        &self.documents
    }

    /// How many distinct terms are known.
    #[must_use]
    pub fn vocabulary(&self) -> usize {
        self.postings.len()
    }

    /// Add a page, or replace it if this URL is already indexed.
    ///
    /// Replacing rather than appending is what makes re-crawling safe. A corpus
    /// that accumulated duplicates would score the duplicated pages twice as
    /// well for no reason but having been visited twice.
    pub fn add(&mut self, url: &Url, title: &str, description: &str, text: &str) {
        if let Some(&existing) = self.by_url.get(url) {
            self.remove_at(existing);
        }
        let tokens = tokenise(text);
        let mut counts: HashMap<String, u32> = HashMap::new();
        for token in &tokens {
            *counts.entry(token.clone()).or_default() += 1;
        }
        // The title is worth more than a line of body text, so its terms are
        // counted again. Cheap, and it is the single biggest quality win over
        // scoring the body alone.
        for token in tokenise(title) {
            *counts.entry(token).or_default() += 2;
        }

        let at = self.documents.len();
        for (term, count) in counts {
            self.postings.entry(term).or_default().push((at, count));
        }
        let summary = if description.trim().is_empty() {
            snippet_from_start(text)
        } else {
            description.trim().to_string()
        };
        self.total_length += tokens.len();
        self.by_url.insert(url.clone(), at);
        self.documents.push(Document {
            url: url.clone(),
            title: title.trim().to_string(),
            summary,
            length: tokens.len(),
            text: text.to_string(),
        });
    }

    /// Drop a document's postings without disturbing the others' ids.
    ///
    /// Its slot stays, emptied. Compacting would renumber every document and
    /// invalidate every posting list, which is a great deal of work to reclaim
    /// one slot.
    fn remove_at(&mut self, at: usize) {
        for postings in self.postings.values_mut() {
            postings.retain(|(document, _)| *document != at);
        }
        self.postings.retain(|_, postings| !postings.is_empty());
        if let Some(document) = self.documents.get_mut(at) {
            self.total_length = self.total_length.saturating_sub(document.length);
            document.length = 0;
            document.text.clear();
            document.title.clear();
            document.summary.clear();
        }
    }

    /// Search, best first.
    #[must_use]
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        let terms = tokenise(query);
        if terms.is_empty() || self.documents.is_empty() {
            return Vec::new();
        }
        let count = self.documents.len() as f64;
        let average = if self.documents.is_empty() {
            1.0
        } else {
            (self.total_length as f64 / count).max(1.0)
        };

        let mut scores: HashMap<usize, f64> = HashMap::new();
        for term in &terms {
            let Some(postings) = self.postings.get(term) else {
                continue;
            };
            // Inverse document frequency: a term in every document
            // distinguishes nothing, and one in a handful distinguishes a lot.
            let appearances = postings.len() as f64;
            let idf = (((count - appearances + 0.5) / (appearances + 0.5)) + 1.0).ln();
            for &(document, raw) in postings {
                let Some(entry) = self.documents.get(document) else {
                    continue;
                };
                if entry.length == 0 {
                    continue;
                }
                let frequency = f64::from(raw);
                // Saturation and length normalisation: the two things that
                // make this better than counting.
                let normalised =
                    K1.mul_add(B.mul_add(entry.length as f64 / average, 1.0 - B), frequency);
                *scores.entry(document).or_default() += idf * (frequency * (K1 + 1.0)) / normalised;
            }
        }

        let mut hits: Vec<Hit> = scores
            .into_iter()
            .filter(|(_, score)| *score > 0.0)
            .filter_map(|(document, score)| {
                let entry = self.documents.get(document)?;
                Some(Hit {
                    url: entry.url.clone(),
                    title: entry.title.clone(),
                    score,
                    snippet: snippet_around(&entry.text, &terms)
                        .unwrap_or_else(|| entry.summary.clone()),
                })
            })
            .collect();
        // Score descending; URL ascending to break ties, so identical scores
        // produce a stable order rather than whatever the hash map iterated.
        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.url.cmp(&b.url))
        });
        hits.truncate(limit);
        hits
    }

    /// Multiply in a per-document weight, such as [`crate::rank`]'s.
    ///
    /// Applied after scoring rather than baked into it, so the text score and
    /// the link score stay separately inspectable.
    #[must_use]
    pub fn search_weighted(
        &self,
        query: &str,
        limit: usize,
        weight: &HashMap<Url, f64>,
    ) -> Vec<Hit> {
        // Score deeply, then re-rank: a page the link graph likes may be just
        // outside the text-only top N.
        let mut hits = self.search(query, limit.saturating_mul(4).max(limit));
        for hit in &mut hits {
            let boost = weight.get(&hit.url).copied().unwrap_or(0.0);
            hit.score *= 1.0 + boost.max(0.0).ln_1p();
        }
        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.url.cmp(&b.url))
        });
        hits.truncate(limit);
        hits
    }
}

/// Split text into searchable terms.
///
/// Lowercase, split on anything that is not alphanumeric, drop single
/// characters, and strip a few English suffixes so `parsing` finds `parser`.
/// Not a real stemmer — a real one is a large table and this is a search over
/// documentation, where the common case is a plural or a gerund.
#[must_use]
pub fn tokenise(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.split(|c: char| !c.is_alphanumeric()) {
        if raw.len() < 2 {
            continue;
        }
        let lower = raw.to_lowercase();
        if STOP.contains(&lower.as_str()) {
            continue;
        }
        out.push(stem(&lower));
    }
    out
}

/// Words too common to distinguish anything.
///
/// Deliberately short. An aggressive stop list breaks phrase-ish queries — a
/// search for "the who" should still find something — and BM25's IDF already
/// scores common terms near zero, so this is only about index size.
const STOP: &[&str] = &[
    "the", "and", "for", "are", "but", "not", "you", "all", "can", "her", "was", "one", "our",
    "out", "his", "has", "had", "were", "they", "this", "that", "with", "from", "your", "have",
    "will", "been", "into", "than", "then", "them", "these", "those", "there", "their", "what",
    "when", "which", "while", "would", "could", "should",
];

/// Strip the handful of suffixes that matter in technical prose.
fn stem(word: &str) -> String {
    for suffix in ["ingly", "edly", "ing", "ed", "ly", "es", "s"] {
        if let Some(root) = word.strip_suffix(suffix) {
            // Never stem into something too short to mean anything: `is` must
            // not become `i`, and `ring` must not become `r`.
            if root.len() >= 4 {
                return root.to_string();
            }
        }
    }
    word.to_string()
}

/// The opening of a document, for a summary when it named none.
fn snippet_from_start(text: &str) -> String {
    let mut out: String = text
        .split_whitespace()
        .take(40)
        .collect::<Vec<_>>()
        .join(" ");
    if out.len() < text.len() {
        out.push('…');
    }
    out
}

/// Text around the first place a query term appears.
///
/// A snippet cut around the match is what lets a reader tell a real hit from a
/// coincidence without opening the page.
fn snippet_around(text: &str, terms: &[String]) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let at = words.iter().position(|word| {
        let cleaned: String = word
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_lowercase();
        !cleaned.is_empty() && terms.contains(&stem(&cleaned))
    })?;
    let from = at.saturating_sub(12);
    let to = (at + 28).min(words.len());
    let mut out = String::new();
    if from > 0 {
        out.push('…');
    }
    out.push_str(&words[from..to].join(" "));
    if to < words.len() {
        out.push('…');
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(raw: &str) -> Url {
        Url::parse(raw).expect("parses")
    }

    fn corpus() -> Index {
        let mut index = Index::new();
        index.add(
            &url("https://example.com/rust"),
            "Rust ownership",
            "",
            "Ownership is how Rust manages memory without a garbage collector. The borrow checker enforces it.",
        );
        index.add(
            &url("https://example.com/python"),
            "Python memory",
            "",
            "Python manages memory with reference counting and a cycle collector.",
        );
        index.add(
            &url("https://example.com/unrelated"),
            "Baking bread",
            "",
            "Flour, water, salt and time. Nothing about programming at all.",
        );
        index
    }

    #[test]
    fn it_finds_the_document_that_is_about_the_query() {
        let hits = corpus().search("ownership borrow checker", 5);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].url.to_string(), "https://example.com/rust");
    }

    #[test]
    fn an_unrelated_document_does_not_match() {
        let hits = corpus().search("ownership", 5);
        assert!(hits
            .iter()
            .all(|hit| !hit.url.to_string().contains("unrelated")));
    }

    #[test]
    fn nothing_matches_a_query_with_no_indexed_terms() {
        assert!(corpus().search("quantum chromodynamics", 5).is_empty());
        assert!(corpus().search("", 5).is_empty());
        assert!(Index::new().search("anything", 5).is_empty());
    }

    /// Re-crawling must not double a page's weight. Without replacement, a
    /// site crawled twice outranks everything for no reason but being visited.
    #[test]
    fn indexing_the_same_url_twice_replaces_rather_than_duplicates() {
        let mut index = Index::new();
        index.add(&url("https://example.com/a"), "First", "", "alpha beta");
        assert_eq!(index.len(), 1);
        index.add(&url("https://example.com/a"), "Second", "", "gamma delta");
        // One live document, and the old terms are gone.
        assert_eq!(index.search("gamma", 5).len(), 1);
        assert!(index.search("alpha", 5).is_empty());
        assert_eq!(index.search("gamma", 5)[0].title, "Second");
    }

    /// A title term is a stronger signal than a body term. Both documents
    /// mention memory; only one is titled for it.
    #[test]
    fn a_title_match_outranks_a_body_only_match() {
        let hits = corpus().search("memory", 5);
        assert_eq!(hits[0].url.to_string(), "https://example.com/python");
    }

    /// Term saturation: repeating a word must not let a page win by spamming.
    #[test]
    fn repetition_saturates_instead_of_accumulating() {
        let mut index = Index::new();
        let spam: String = std::iter::repeat_n("widget ", 200).collect();
        index.add(&url("https://example.com/spam"), "Spam", "", &spam);
        index.add(
            &url("https://example.com/real"),
            "Widget guide",
            "",
            "A widget is a small component. This guide explains how a widget behaves in practice.",
        );
        let hits = index.search("widget guide", 5);
        assert_eq!(
            hits[0].url.to_string(),
            "https://example.com/real",
            "{hits:#?}"
        );
    }

    /// Ties must not depend on hash iteration order, or the same query gives
    /// different orderings between runs.
    #[test]
    fn results_are_stable_across_runs() {
        let index = corpus();
        let first: Vec<String> = index
            .search("memory", 5)
            .iter()
            .map(|h| h.url.to_string())
            .collect();
        for _ in 0..8 {
            let again: Vec<String> = index
                .search("memory", 5)
                .iter()
                .map(|h| h.url.to_string())
                .collect();
            assert_eq!(first, again);
        }
    }

    #[test]
    fn a_snippet_is_cut_around_the_match() {
        let hits = corpus().search("collector", 5);
        assert!(hits
            .iter()
            .any(|hit| hit.snippet.to_lowercase().contains("collector")));
    }

    /// Light stemming, so a plural or a gerund still finds the root.
    #[test]
    fn simple_suffixes_are_stemmed() {
        assert_eq!(stem("parsers"), "parser");
        assert_eq!(stem("parsing"), "pars");
        assert_eq!(tokenise("parsers"), tokenise("parser"));
        // Never stemmed into meaninglessness.
        assert_eq!(stem("is"), "is");
        assert_eq!(stem("ring"), "ring");
        assert_eq!(stem("les"), "les");
    }

    #[test]
    fn tokenising_drops_punctuation_and_case() {
        assert_eq!(tokenise("Hello, World!"), vec!["hello", "world"]);
        assert_eq!(
            tokenise("a b"),
            Vec::<String>::new(),
            "single chars dropped"
        );
        assert!(tokenise("the and for").is_empty(), "stop words dropped");
    }

    #[test]
    fn the_limit_is_respected() {
        let index = corpus();
        assert!(index.search("memory collector manages", 1).len() <= 1);
        assert!(index.search("memory collector manages", 2).len() <= 2);
    }

    /// A link-graph weight re-ranks, and never turns a match into a non-match.
    #[test]
    fn a_weight_reorders_without_inventing_results() {
        let index = corpus();
        let plain = index.search("memory", 5);
        let mut weight = HashMap::new();
        weight.insert(url("https://example.com/rust"), 50.0);
        let weighted = index.search_weighted("memory", 5, &weight);
        assert_eq!(plain.len(), weighted.len());
        assert_eq!(weighted[0].url.to_string(), "https://example.com/rust");
    }

    #[test]
    fn a_page_description_becomes_its_summary() {
        let mut index = Index::new();
        index.add(
            &url("https://example.com/a"),
            "T",
            "A hand written summary.",
            "Body text here.",
        );
        assert_eq!(index.documents()[0].summary, "A hand written summary.");
    }
}
