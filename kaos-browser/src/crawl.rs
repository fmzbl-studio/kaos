//! Walking a site, within budgets it cannot exceed.
//!
//! Breadth-first from a set of seeds. Breadth-first rather than depth-first
//! because a site's useful pages are near its front door: a depth-first crawl
//! with a page budget spends it all in one corner and never sees the index.
//!
//! # Budgets are the design, not a safeguard
//!
//! Every one of these is a hard stop, checked before a fetch rather than after:
//!
//! - **pages** — the total. What stops a crawl of the open web.
//! - **depth** — links from a seed. What stops a calendar or a paginated
//!   archive from being infinite.
//! - **per host** — what stops one large site consuming a whole multi-site
//!   crawl's budget.
//!
//! A crawl that ends because it ran out of budget says so. Silently stopping
//! and reporting what it found would read as "that is all there is", which is a
//! different and much worse claim.
//!
//! # What is not followed
//!
//! Anything the gate refuses, anything a page marks `nofollow`, anything off
//! the allowed scope, and anything already seen. The seen-set holds normalised
//! URLs — see [`crate::url`] — which is what makes `a`, `a/`, and `a#top`
//! one page rather than three.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::reader::{ReadError, Reader, Reading};
use crate::url::Url;

/// How far a crawl may wander from its seeds.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Scope {
    /// Only the exact origin each seed is on.
    #[default]
    Origin,
    /// The seed's host and its subdomains.
    Site,
    /// Anywhere. Only ever sensible with a small page budget.
    Anywhere,
}

impl Scope {
    /// Whether a link may be followed from a page.
    #[must_use]
    pub fn admits(self, from: &Url, to: &Url) -> bool {
        match self {
            Self::Origin => from.same_origin(to),
            Self::Site => from.same_site(to),
            Self::Anywhere => true,
        }
    }

    /// One word, for a record.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Origin => "origin",
            Self::Site => "site",
            Self::Anywhere => "anywhere",
        }
    }
}

/// What a crawl is allowed to spend.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    pub pages: usize,
    pub depth: usize,
    pub per_host: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            pages: 50,
            depth: 3,
            per_host: 50,
        }
    }
}

/// Why a crawl stopped.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ending {
    /// Nothing left to visit within the scope.
    Exhausted,
    /// The page budget ran out. There was more.
    PageBudget,
}

impl Ending {
    /// Whether the crawl saw everything it could have.
    #[must_use]
    pub const fn complete(self) -> bool {
        matches!(self, Self::Exhausted)
    }

    /// A sentence for a report. A truncated crawl must never read as a
    /// complete one.
    #[must_use]
    pub const fn note(self) -> &'static str {
        match self {
            Self::Exhausted => "crawl complete — nothing left in scope",
            Self::PageBudget => "stopped at the page budget — there was more to crawl",
        }
    }
}

/// One page a crawl kept.
#[derive(Clone, Debug)]
pub struct Visited {
    pub reading: Reading,
    /// How many links from a seed this was.
    pub depth: usize,
}

/// What a crawl produced.
#[derive(Debug)]
pub struct Crawl {
    pub pages: Vec<Visited>,
    /// URL and reason, for everything that was not read.
    pub skipped: Vec<(String, String)>,
    pub ending: Ending,
}

impl Crawl {
    /// A one-line summary, honest about truncation.
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "{} page(s) read, {} skipped · {}",
            self.pages.len(),
            self.skipped.len(),
            self.ending.note()
        )
    }

    /// Every link seen across the crawl, as a graph edge list.
    ///
    /// Kept because ranking uses it: see [`crate::rank`]. Building it here
    /// costs nothing, since the links were already parsed.
    #[must_use]
    pub fn edges(&self) -> Vec<(Url, Url)> {
        let mut edges = Vec::new();
        for visited in &self.pages {
            for link in &visited.reading.page.links {
                edges.push((visited.reading.url.clone(), link.clone()));
            }
        }
        edges
    }
}

/// Walk from `seeds`, within `budget` and `scope`.
///
/// `on_page` is called for each page as it is read, so a caller can stream
/// progress rather than waiting for the whole crawl.
pub fn crawl(
    reader: &mut Reader,
    seeds: &[Url],
    scope: Scope,
    budget: Budget,
    mut on_page: impl FnMut(&Visited),
) -> Crawl {
    let mut frontier: VecDeque<(Url, Url, usize)> = VecDeque::new();
    let mut seen: HashSet<Url> = HashSet::new();
    let mut per_host: HashMap<String, usize> = HashMap::new();
    let mut pages = Vec::new();
    let mut skipped = Vec::new();

    for seed in seeds {
        if seen.insert(seed.clone()) {
            frontier.push_back((seed.clone(), seed.clone(), 0));
        }
    }

    let mut ending = Ending::Exhausted;
    while let Some((url, origin, depth)) = frontier.pop_front() {
        if pages.len() >= budget.pages {
            // There was more. Say so rather than reporting a tidy result.
            ending = Ending::PageBudget;
            break;
        }
        let host_count = per_host.entry(url.host().to_string()).or_default();
        if *host_count >= budget.per_host {
            skipped.push((url.to_string(), "per-host budget reached".to_string()));
            continue;
        }

        match reader.read(&url) {
            Ok(reading) => {
                *host_count += 1;
                let visited = Visited { reading, depth };
                on_page(&visited);

                // A page that says not to follow it is not followed, even
                // though it was perfectly readable.
                if depth < budget.depth && !visited.reading.page.nofollow {
                    for link in &visited.reading.page.links {
                        if !scope.admits(&origin, link) || !seen.insert(link.clone()) {
                            continue;
                        }
                        frontier.push_back((link.clone(), origin.clone(), depth + 1));
                    }
                }
                pages.push(visited);
            }
            Err(error) => {
                // A refusal is information, not a failure: a crawl that hides
                // what it was not allowed to read cannot be audited.
                let reason = match &error {
                    ReadError::Refused(why) => why.clone(),
                    other => other.to_string(),
                };
                skipped.push((url.to_string(), reason));
            }
        }
    }

    Crawl {
        pages,
        skipped,
        ending,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(raw: &str) -> Url {
        Url::parse(raw).expect("parses")
    }

    #[test]
    fn origin_scope_stays_on_one_origin() {
        let from = url("https://example.com/a");
        assert!(Scope::Origin.admits(&from, &url("https://example.com/b")));
        assert!(!Scope::Origin.admits(&from, &url("https://docs.example.com/b")));
        assert!(!Scope::Origin.admits(&from, &url("http://example.com/b")));
        assert!(!Scope::Origin.admits(&from, &url("https://other.com/b")));
    }

    #[test]
    fn site_scope_admits_subdomains_but_not_strangers() {
        let from = url("https://example.com/a");
        assert!(Scope::Site.admits(&from, &url("https://docs.example.com/b")));
        assert!(!Scope::Site.admits(&from, &url("https://notexample.com/b")));
        assert!(Scope::Anywhere.admits(&from, &url("https://anything.at.all/b")));
    }

    /// The distinction that keeps a crawl honest. "50 pages, complete" and
    /// "50 pages, and there was more" are different claims and a caller acts
    /// differently on each.
    #[test]
    fn a_truncated_crawl_never_reads_as_a_complete_one() {
        assert!(Ending::Exhausted.complete());
        assert!(!Ending::PageBudget.complete());
        assert!(Ending::PageBudget.note().contains("there was more"));

        let truncated = Crawl {
            pages: Vec::new(),
            skipped: Vec::new(),
            ending: Ending::PageBudget,
        };
        assert!(truncated.summary().contains("there was more"));
    }

    /// Budgets have to be finite by default, or a crawl of the open web is one
    /// mistyped scope away.
    #[test]
    fn the_default_budget_is_bounded_in_all_three_directions() {
        let budget = Budget::default();
        assert!(budget.pages > 0 && budget.pages <= 1000);
        assert!(budget.depth > 0 && budget.depth <= 10);
        assert!(budget.per_host > 0);
    }

    /// A crawl that could not read something must say what and why. Hiding
    /// refusals would make a robots-blocked site look like an empty one.
    #[test]
    fn skipped_pages_are_reported_with_their_reason() {
        let crawl = Crawl {
            pages: Vec::new(),
            skipped: vec![(
                "https://example.com/private".into(),
                "disallowed by robots.txt".into(),
            )],
            ending: Ending::Exhausted,
        };
        assert!(crawl.summary().contains("1 skipped"));
        assert!(crawl.skipped[0].1.contains("robots.txt"));
    }

    #[test]
    fn scope_has_a_word_for_a_record() {
        assert_eq!(Scope::Origin.label(), "origin");
        assert_eq!(Scope::Site.label(), "site");
        assert_eq!(Scope::Anywhere.label(), "anywhere");
        assert_eq!(Scope::default(), Scope::Origin);
    }
}
