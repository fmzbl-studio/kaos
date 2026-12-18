//! Query-aware, extractive projection. No generated facts or model calls.

use super::{compact, Excerpt};
use std::collections::{BTreeMap, BTreeSet};

// Split on Unicode word boundaries; light inflection matching keeps identifiers
// intact. These are retrieval stop words, not Rebis language keywords.
fn words(text: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "a",
        "an",
        "the",
        "and",
        "or",
        "for",
        "to",
        "of",
        "in",
        "on",
        "at",
        "by",
        "is",
        "it",
        "be",
        "as",
        "am",
        "are",
        "was",
        "were",
        "been",
        "being",
        "with",
        "i",
        "me",
        "my",
        "we",
        "us",
        "our",
        "you",
        "your",
        "he",
        "she",
        "they",
        "their",
        "this",
        "that",
        "these",
        "those",
        "what",
        "which",
        "who",
        "whom",
        "how",
        "why",
        "when",
        "where",
        "do",
        "did",
        "does",
        "have",
        "has",
        "had",
        "can",
        "could",
        "would",
        "should",
        "will",
        "shall",
        "not",
        "no",
        "yes",
        "if",
        "then",
        "than",
        "from",
        "about",
        "into",
        "out",
        "up",
        "some",
        "any",
        "all",
        "also",
        "just",
        "only",
        "please",
        "return",
        "answer",
        "exact",
        "current",
        "date",
        "json",
        "give",
        "gave",
        "tell",
        "said",
        "say",
        "remember",
        "remind",
        "question",
        "ve",
        "ll",
        "think",
        "thought",
        "good",
        "idea",
        "lately",
        "really",
        "much",
        "many",
        "more",
        "some",
        "need",
        "want",
        "wanted",
        "trying",
        "help",
        "recommend",
        "previous",
        "conversation",
        "chat",
        "tonight",
        "back",
        "going",
        "feeling",
    ];
    text.split(|c: char| !c.is_alphanumeric())
        .filter_map(|word| {
            let word = word.to_lowercase();
            if word.len() < 2 || STOP.contains(&word.as_str()) {
                return None;
            }
            let stem = if word.len() > 5 && word.ends_with("ies") {
                format!("{}y", &word[..word.len() - 3])
            } else if word.len() > 5 && word.ends_with("ing") {
                word[..word.len() - 3].to_string()
            } else if word.len() > 4 && word.ends_with('s') && !word.ends_with("ss") {
                word[..word.len() - 1].to_string()
            } else {
                word
            };
            Some(stem)
        })
        .collect()
}

/// The weight at which a document is admitted without a lexical match.
pub const ADMIT_WEIGHT: f64 = 1.5;

struct Chunk {
    document: usize,
    start: usize,
    end: usize,
    terms: BTreeMap<String, usize>,
    length: usize,
}

/// Retrieve exact passages from an archive, then intern them as ASCII symbols.
/// The host supplies stable source keys, origins (including dates when useful)
/// and an optional priority, e.g. a small preference for first-person evidence.
///
/// Whole definitions, escaped text, and provenance all count against `maximum`
/// in the caller's cost unit. Selection is lossy; originals remain in the host
/// archive for explicit recall. An empty dictionary is valid for no matches.
pub fn retrieve(
    scope: &str,
    documents: &[Excerpt],
    query: &str,
    maximum: usize,
    measure: impl Fn(&str) -> usize,
) -> Result<String, String> {
    retrieve_weighted(scope, documents, &[], query, maximum, measure)
}

/// [`retrieve`] with a host weight per document (missing entries are 1.0).
///
/// A weight gently scales a passage's lexical score (by `1 + (w - 1) / 2`, so
/// a strong lexical match elsewhere still wins). A weight of at least
/// `ADMIT_WEIGHT` also admits the document's opening passage when it shares
/// no query word, scored at a fraction of the best lexical match: the host
/// knows it is relevant for another reason (for example, it was written on the
/// date the request refers to) and that evidence may be worded differently.
pub fn retrieve_weighted(
    scope: &str,
    documents: &[Excerpt],
    weights: &[f64],
    query: &str,
    maximum: usize,
    measure: impl Fn(&str) -> usize,
) -> Result<String, String> {
    let weight = |document: usize| weights.get(document).copied().unwrap_or(1.0);
    let admits = weights.iter().any(|w| *w >= ADMIT_WEIGHT);
    let query: BTreeSet<_> = words(query).into_iter().collect();
    if (query.is_empty() && !admits) || maximum == 0 {
        return Ok(String::new());
    }
    let mut chunks = Vec::new();
    let mut frequency: BTreeMap<String, usize> = BTreeMap::new();
    // Leave room for source keys, quote escaping and the dictionary header.
    // Fixed 1100-byte candidates could not fit a small recall allocation at
    // all, making a known matching fact look absent from the archive.
    let chunk_bytes = (maximum / 4).clamp(64, 1100);
    for (document, source) in documents.iter().enumerate() {
        let text = &source.text;
        let mut start = 0;
        while start < text.len() {
            let mut end = (start + chunk_bytes).min(text.len());
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            if end < text.len() {
                if let Some(boundary) = text[start..end].rfind(['\n', '.', '!', '?']) {
                    if boundary > chunk_bytes / 2 {
                        end = start + boundary + 1;
                    }
                }
            }
            let mut terms = BTreeMap::new();
            let tokens = words(&text[start..end]);
            let length = tokens.len();
            for term in tokens {
                if query.contains(&term) {
                    *terms.entry(term).or_default() += 1;
                }
            }
            for term in terms.keys() {
                *frequency.entry(term.clone()).or_default() += 1;
            }
            chunks.push(Chunk {
                document,
                start,
                end,
                terms,
                length,
            });
            if end == text.len() {
                break;
            }
            // Overlap protects facts split across a window boundary.
            start = end
                .saturating_sub((chunk_bytes / 4).min(160))
                .max(start + 1);
            while !text.is_char_boundary(start) {
                start += 1;
            }
        }
    }
    if chunks.is_empty() {
        return Ok(String::new());
    }
    let n = chunks.len() as f64;
    let average = chunks.iter().map(|c| c.length).sum::<usize>() as f64 / n;
    let idf = |term: &str| {
        let count = *frequency.get(term).unwrap_or(&0) as f64;
        (1.0 + (n - count + 0.5) / (count + 0.5)).ln()
    };
    let mut ranked: Vec<_> = chunks
        .iter()
        .enumerate()
        .filter_map(|(index, chunk)| {
            let mut matched = 0;
            let score: f64 = query
                .iter()
                .map(|term| {
                    let count = *chunk.terms.get(term).unwrap_or(&0) as f64;
                    if count > 0.0 {
                        matched += 1;
                    }
                    idf(term) * count * 2.2
                        / (count + 1.2 * (0.25 + 0.75 * chunk.length as f64 / average.max(1.0)))
                })
                .sum();
            let priority = 1.0 + 0.15 * documents[chunk.document].priority.min(2) as f64;
            (score > 0.0).then_some((
                index,
                score
                    * priority
                    * (1.0 + 0.1 * matched as f64)
                    * (1.0 + (weight(chunk.document) - 1.0) / 2.0),
            ))
        })
        .collect();
    if admits {
        let best = ranked.iter().map(|r| r.1).fold(0.0, f64::max);
        let base = if best > 0.0 { best * 0.35 } else { 1.0 };
        let scored: BTreeSet<usize> = ranked.iter().map(|r| r.0).collect();
        for (index, chunk) in chunks.iter().enumerate() {
            let w = weight(chunk.document);
            if w >= ADMIT_WEIGHT && chunk.start == 0 && !scored.contains(&index) {
                ranked.push((index, base * (w / ADMIT_WEIGHT).powi(2)));
            }
        }
    }
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.0.cmp(&a.0)));

    // A matching reply often refers to the preceding question or a nearby
    // correction. Include nearby passages with the same host origin (e.g. the
    // same speaker and session timestamp), at a lower score than their seed.
    // This supplies contextual evidence without inventing semantic synonyms.
    let mut scores: BTreeMap<usize, f64> = ranked.iter().copied().collect();
    for (seed, score) in ranked.iter().take(12) {
        let doc = chunks[*seed].document;
        for (index, chunk) in chunks.iter().enumerate() {
            if chunk.document.abs_diff(doc) <= 4
                && chunk.document != doc
                && chunk.start == 0
                && documents[chunk.document].origin == documents[doc].origin
            {
                let score = score * 0.8;
                scores
                    .entry(index)
                    .and_modify(|old| *old = old.max(score))
                    .or_insert(score);
            }
        }
    }
    ranked = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.0.cmp(&a.0)));

    // Bound arena work independently of archive size. Do not let repeated
    // windows of one long message consume every candidate slot.
    let mut ranges: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    let mut selected = Vec::new();
    for (index, _) in ranked.into_iter().take(256) {
        let chunk = &chunks[index];
        let occupied = ranges.entry(chunk.document).or_default();
        if occupied.len() >= 3
            || occupied
                .iter()
                .any(|(s, e)| *s < chunk.end && chunk.start < *e)
        {
            continue;
        }
        occupied.push((chunk.start, chunk.end));
        let doc = &documents[chunk.document];
        selected.push((
            chunk.document,
            chunk.start,
            Excerpt {
                source: format!("{}:bytes:{}..{}", doc.source, chunk.start, chunk.end),
                origin: doc.origin.clone(),
                text: doc.text[chunk.start..chunk.end].to_string(),
                priority: 256 - selected.len(),
            },
        ));
        if selected.len() == 64 {
            break;
        }
    }
    // The dictionary labels preserve source order, even though budget admission
    // prefers relevant passages. Corrections can therefore be interpreted by age.
    selected.sort_by_key(|(document, start, _)| (*document, *start));
    let selected: Vec<_> = selected
        .into_iter()
        .map(|(_, _, excerpt)| excerpt)
        .collect();
    compact(scope, &selected, maximum, measure).map(|packet| packet.text)
}
