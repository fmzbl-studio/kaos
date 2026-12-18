//! Link analysis over the crawled subgraph.
//!
//! The crawler already produced a link graph as a side effect of extracting
//! links, so ranking on it is nearly free. What it adds over text scoring alone
//! is a different kind of evidence: BM25 says "this page is about your words",
//! PageRank says "the rest of the site treats this page as important". A
//! documentation index wants both — the tutorial everything links to should
//! beat the changelog entry that mentions the same term once.
//!
//! # Only over what was crawled
//!
//! The scores are relative to the subgraph, not the web. That is a real
//! limitation and it is the honest one: a page's authority here means "within
//! this corpus", which is exactly the claim a corpus-scoped search should make.
//!
//! # Off-corpus links are dropped
//!
//! A link to a page that was never crawled would otherwise leak rank out of the
//! graph and into a node nothing can ever return. Dropping those edges keeps
//! the mass among pages a search can actually surface.

use std::collections::HashMap;

use crate::url::Url;

/// The conventional damping factor: the chance a walker follows a link rather
/// than jumping somewhere at random.
pub const DAMPING: f64 = 0.85;

/// How many rounds to run. PageRank converges quickly, and a corpus this size
/// is well settled by twenty.
pub const ITERATIONS: usize = 20;

/// Score every page in a crawled link graph.
///
/// `pages` is every URL that was actually read; `edges` is every link between
/// them. Edges pointing outside `pages` are ignored — see the module note.
///
/// Scores sum to roughly one across the corpus, so they are comparable within
/// it and meaningless outside it.
#[must_use]
pub fn pagerank(pages: &[Url], edges: &[(Url, Url)]) -> HashMap<Url, f64> {
    if pages.is_empty() {
        return HashMap::new();
    }
    let count = pages.len();
    let index: HashMap<&Url, usize> = pages
        .iter()
        .enumerate()
        .map(|(at, url)| (url, at))
        .collect();

    // Adjacency, deduplicated: a page linking to another five times is one
    // endorsement, not five. Otherwise a repeated sidebar link would dominate.
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (from, to) in edges {
        let (Some(&from), Some(&to)) = (index.get(from), index.get(to)) else {
            continue;
        };
        if from != to && !out[from].contains(&to) {
            out[from].push(to);
        }
    }

    let base = 1.0 / count as f64;
    let mut score = vec![base; count];
    for _ in 0..ITERATIONS {
        let mut next = vec![(1.0 - DAMPING) / count as f64; count];
        // A page with no outgoing links would otherwise destroy rank rather
        // than pass it on. Its mass is spread over everything, which is what
        // the random-jump term means for a dead end.
        let mut dangling = 0.0;
        for (at, links) in out.iter().enumerate() {
            if links.is_empty() {
                dangling += score[at];
                continue;
            }
            let share = score[at] / links.len() as f64;
            for &to in links {
                next[to] += DAMPING * share;
            }
        }
        let spread = DAMPING * dangling / count as f64;
        for value in &mut next {
            *value += spread;
        }
        score = next;
    }

    pages.iter().cloned().zip(score).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(raw: &str) -> Url {
        Url::parse(raw).expect("parses")
    }

    #[test]
    fn an_empty_graph_scores_nothing() {
        assert!(pagerank(&[], &[]).is_empty());
    }

    /// With no links at all, nothing is more important than anything else.
    #[test]
    fn pages_with_no_links_share_rank_equally() {
        let pages = vec![url("https://x/a"), url("https://x/b"), url("https://x/c")];
        let scores = pagerank(&pages, &[]);
        let first = scores[&pages[0]];
        for page in &pages {
            assert!((scores[page] - first).abs() < 1e-9, "{scores:#?}");
        }
    }

    /// The page everything points at wins. This is the whole purpose.
    #[test]
    fn the_page_everything_links_to_ranks_highest() {
        let hub = url("https://x/hub");
        let pages = vec![
            hub.clone(),
            url("https://x/a"),
            url("https://x/b"),
            url("https://x/c"),
        ];
        let edges = vec![
            (pages[1].clone(), hub.clone()),
            (pages[2].clone(), hub.clone()),
            (pages[3].clone(), hub.clone()),
        ];
        let scores = pagerank(&pages, &edges);
        for other in &pages[1..] {
            assert!(scores[&hub] > scores[other], "{scores:#?}");
        }
    }

    /// A sidebar linking the same page on every page is one endorsement per
    /// page, not one per occurrence.
    #[test]
    fn repeated_links_between_two_pages_count_once() {
        let pages = vec![url("https://x/a"), url("https://x/b")];
        let once = pagerank(&pages, &[(pages[0].clone(), pages[1].clone())]);
        let many = pagerank(&pages, &vec![(pages[0].clone(), pages[1].clone()); 20]);
        assert!((once[&pages[1]] - many[&pages[1]]).abs() < 1e-9);
    }

    /// A link to something never crawled must not carry rank out of the graph.
    #[test]
    fn links_outside_the_corpus_are_ignored() {
        let pages = vec![url("https://x/a"), url("https://x/b")];
        let leaking = pagerank(
            &pages,
            &[
                (pages[0].clone(), url("https://elsewhere.com/gone")),
                (pages[0].clone(), pages[1].clone()),
            ],
        );
        let clean = pagerank(&pages, &[(pages[0].clone(), pages[1].clone())]);
        assert!((leaking[&pages[1]] - clean[&pages[1]]).abs() < 1e-9);
    }

    /// Rank is conserved: it is redistributed, never created or destroyed.
    #[test]
    fn the_scores_sum_to_one() {
        let pages: Vec<Url> = (0..12).map(|n| url(&format!("https://x/{n}"))).collect();
        let edges: Vec<(Url, Url)> = (0..11)
            .map(|n| (pages[n].clone(), pages[n + 1].clone()))
            .collect();
        let total: f64 = pagerank(&pages, &edges).values().sum();
        assert!((total - 1.0).abs() < 1e-6, "{total}");
    }

    /// A dead end must not destroy the rank that flows into it.
    #[test]
    fn a_page_with_no_outgoing_links_does_not_swallow_rank() {
        let pages = vec![url("https://x/a"), url("https://x/dead")];
        let scores = pagerank(&pages, &[(pages[0].clone(), pages[1].clone())]);
        let total: f64 = scores.values().sum();
        assert!((total - 1.0).abs() < 1e-6, "{total}");
    }

    /// A page linking to itself gains nothing from it.
    #[test]
    fn a_self_link_is_not_an_endorsement() {
        let pages = vec![url("https://x/a"), url("https://x/b")];
        let plain = pagerank(&pages, &[]);
        let selfish = pagerank(&pages, &[(pages[0].clone(), pages[0].clone())]);
        assert!((plain[&pages[0]] - selfish[&pages[0]]).abs() < 1e-9);
    }
}
