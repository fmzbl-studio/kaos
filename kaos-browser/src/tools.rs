//! What a model can actually call.
//!
//! Five verbs, each of which answers with text a model can read and reason
//! about — including when the answer is "no". A refusal here is a result, not
//! an exception: an agent told "disallowed by robots.txt" can decide to look
//! somewhere else, while an agent handed an error code can only give up.
//!
//! # Why the tools are coarse
//!
//! One tool per thing a person would ask for, rather than one per internal
//! operation. There is no `set_user_agent`, no `ignore_robots`, no
//! `set_delay` — not because they would be hard, but because a tool surface is
//! a statement about what the agent is allowed to want, and those are not on
//! the list. See [`crate`].

use std::collections::HashMap;

use crate::crawl::{self, Budget, Scope};
use crate::index::Index;
use crate::reader::Reader;
use crate::url::Url;
use crate::visibility::Visibility;

/// The tools, and the state they share.
///
/// One session per agent: the politeness gate and the corpus both live here, so
/// two tool calls in a row against one host are correctly rate limited, and a
/// crawl followed by a search sees what the crawl found.
pub struct Session {
    reader: Reader,
    index: Index,
    /// Where the corpus is kept between runs.
    store: std::path::PathBuf,
    /// Link weights from the last crawl, for ranking.
    weight: HashMap<Url, f64>,
    /// The live browser, once something has asked for one.
    ///
    /// Opened lazily: a session that only ever fetches and searches should not
    /// pay a process launch and hundreds of megabytes for a capability it does
    /// not use.
    live: Option<crate::browser::Browser>,
}

impl Session {
    /// Open a session, loading whatever corpus is already on disk.
    #[must_use]
    pub fn new() -> Self {
        let store = crate::store::default_path();
        Self {
            reader: if crate::ready() {
                Reader::new()
            } else {
                // No provisioned browser is not a failure — it means pages are
                // read over HTTP, which is most of them anyway.
                Reader::without_rendering()
            },
            index: crate::store::load(&store).unwrap_or_default(),
            store,
            weight: HashMap::new(),
            live: None,
        }
    }

    /// The live browser, opening one if this is the first ask.
    ///
    /// The stance is read at open time, so `/browser watch` before the first
    /// interactive action decides whether there is a window to watch.
    fn browser(&mut self) -> Result<&mut crate::browser::Browser, String> {
        if self.live.is_none() {
            self.live = Some(crate::browser::Browser::open(Visibility::configured())?);
        }
        self.live
            .as_mut()
            .ok_or_else(|| "the browser is not open".to_string())
    }

    /// Close the live browser, if one is open.
    ///
    /// Answers whether there was one. A session that has finished browsing
    /// should not keep a browser resident.
    pub fn close_browser(&mut self) -> bool {
        self.live.take().is_some()
    }

    /// Whether a browser is currently held open.
    #[must_use]
    pub const fn browsing(&self) -> bool {
        self.live.is_some()
    }

    /// `browse_open` — go to a page in the live browser.
    pub fn open_page(&mut self, url: &str) -> String {
        match self.browser().and_then(|browser| browser.go(url)) {
            Ok(where_now) => where_now,
            Err(error) => format!("Could not open {url}: {error}"),
        }
    }

    /// `browse_page` — read the page the browser is on.
    pub fn current_page(&mut self) -> String {
        match self.browser().and_then(crate::browser::Browser::read) {
            Ok(text) => text,
            Err(error) => format!("Could not read the page: {error}"),
        }
    }

    /// `browse_click` — click a link or button.
    ///
    /// A phrase rather than a selector when it does not look like one, because
    /// that is how a person describes a click and how a model will want to.
    pub fn click(&mut self, what: &str) -> String {
        let selector_ish = what.starts_with(['#', '.', '[']) || what.contains('>');
        let outcome = self.browser().and_then(|browser| {
            if selector_ish {
                browser.click(what)
            } else {
                browser
                    .click_text(what)
                    // A phrase that matched nothing may still be a bare tag
                    // selector such as `button`. Try that before giving up.
                    .or_else(|_| browser.click(what))
            }
        });
        match outcome {
            Ok(where_now) => where_now,
            Err(error) => format!("Could not click {what:?}: {error}"),
        }
    }

    /// `browse_type` — fill a field, and optionally submit it.
    pub fn type_into(&mut self, selector: &str, text: &str, submit: bool) -> String {
        let outcome = self.browser().and_then(|browser| {
            browser.type_into(selector, text)?;
            if submit {
                browser.submit(selector)
            } else {
                Ok(format!("typed into {selector}"))
            }
        });
        match outcome {
            Ok(where_now) => where_now,
            Err(error) => format!("Could not type into {selector:?}: {error}"),
        }
    }

    /// `browse_scroll` — move down (or up, with a negative amount).
    pub fn scroll(&mut self, amount: i64) -> String {
        match self.browser().and_then(|browser| browser.scroll(amount)) {
            Ok(where_now) => where_now,
            Err(error) => format!("Could not scroll: {error}"),
        }
    }

    /// `browse_back` — return to the previous page.
    pub fn back(&mut self) -> String {
        match self.browser().and_then(crate::browser::Browser::back) {
            Ok(where_now) => where_now,
            Err(error) => format!("Could not go back: {error}"),
        }
    }

    /// The links on the page the browser is on.
    pub fn page_links(&mut self, limit: usize) -> String {
        match self.browser().and_then(|browser| browser.links(limit)) {
            Ok(links) if links.is_empty() => "No links on this page.".to_string(),
            Ok(links) => {
                let mut out = format!("{} link(s):\n", links.len());
                for (text, href) in links {
                    out.push_str(&format!("  {text}  \u{2192}  {href}\n"));
                }
                out
            }
            Err(error) => format!("Could not read the links: {error}"),
        }
    }

    /// Keep the corpus somewhere other than the default.
    #[must_use]
    pub fn with_store(mut self, path: impl Into<std::path::PathBuf>) -> Self {
        self.store = path.into();
        self.index = crate::store::load(&self.store).unwrap_or_default();
        self
    }

    /// Whether a window opens when a page needs rendering.
    #[must_use]
    pub fn watching(mut self, visibility: Visibility) -> Self {
        self.reader =
            std::mem::replace(&mut self.reader, Reader::without_rendering()).watching(visibility);
        self
    }

    /// `browse_read` — read one page as text.
    ///
    /// The workhorse. Obeys robots.txt, rate limits, and renders only when the
    /// page turns out to be a shell.
    pub fn read(&mut self, raw: &str) -> String {
        let Some(url) = Url::parse(raw) else {
            return format!("`{raw}` is not a fetchable http(s) URL.");
        };
        match self.reader.read(&url) {
            Ok(reading) => {
                let mut out = reading.to_text();
                if reading.route == crate::reader::Route::Rendered {
                    out.push_str("\n\n(this page needed a browser to render)");
                }
                out
            }
            Err(error) => format!("Could not read {url}: {error}"),
        }
    }

    /// `browse_links` — the links out of one page.
    pub fn links(&mut self, raw: &str, limit: usize) -> String {
        let Some(url) = Url::parse(raw) else {
            return format!("`{raw}` is not a fetchable http(s) URL.");
        };
        match self.reader.read(&url) {
            Ok(reading) => {
                let links = &reading.page.links;
                if links.is_empty() {
                    return format!("{url} has no links.");
                }
                let shown = links.len().min(limit);
                let mut out = format!("{} link(s) on {url}", links.len());
                if shown < links.len() {
                    out.push_str(&format!(", showing the first {shown}"));
                }
                out.push_str(":\n");
                for link in links.iter().take(shown) {
                    out.push_str(&format!("{link}\n"));
                }
                out
            }
            Err(error) => format!("Could not read {url}: {error}"),
        }
    }

    /// `browse_crawl` — read a site and add it to the corpus.
    ///
    /// This is what makes `browse_search` able to answer anything: the index
    /// holds what has been crawled and nothing else.
    pub fn crawl(&mut self, seeds: &[String], scope: Scope, budget: Budget) -> String {
        let mut urls = Vec::new();
        let mut bad = Vec::new();
        for raw in seeds {
            match Url::parse(raw) {
                Some(url) => urls.push(url),
                None => bad.push(raw.clone()),
            }
        }
        if urls.is_empty() {
            return format!("No fetchable URLs among the seeds: {}", bad.join(", "));
        }

        let mut indexed = 0usize;
        let mut skipped_noindex = 0usize;
        let result = crawl::crawl(&mut self.reader, &urls, scope, budget, |_| {});
        for visited in &result.pages {
            // A page that asked not to be indexed is still read — the agent
            // asked for it — but it does not enter the searchable corpus.
            if visited.reading.page.noindex {
                skipped_noindex += 1;
                continue;
            }
            self.index.add(
                &visited.reading.url,
                &visited.reading.page.title,
                &visited.reading.page.description,
                &visited.reading.page.text,
            );
            indexed += 1;
        }

        // Rank over what was just crawled, so search can prefer pages the site
        // itself treats as important.
        let pages: Vec<Url> = result
            .pages
            .iter()
            .map(|visited| visited.reading.url.clone())
            .collect();
        self.weight = crate::rank::pagerank(&pages, &result.edges());
        let saved = crate::store::save(&self.index, &self.store);

        let mut out = format!("{}\n{indexed} page(s) indexed", result.summary());
        if skipped_noindex > 0 {
            out.push_str(&format!(
                ", {skipped_noindex} excluded because the page asked not to be indexed"
            ));
        }
        if !bad.is_empty() {
            out.push_str(&format!("\nnot fetchable: {}", bad.join(", ")));
        }
        if !result.skipped.is_empty() {
            out.push_str("\nnot read:");
            for (url, why) in result.skipped.iter().take(10) {
                out.push_str(&format!("\n  {url} — {why}"));
            }
            if result.skipped.len() > 10 {
                out.push_str(&format!("\n  …and {} more", result.skipped.len() - 10));
            }
        }
        if let Err(error) = saved {
            out.push_str(&format!("\n(the corpus could not be saved: {error})"));
        }
        out
    }

    /// `browse_search` — search what has been crawled.
    pub fn search(&self, query: &str, limit: usize) -> String {
        if self.index.is_empty() {
            return "The corpus is empty. Crawl something first — this searches what \
                    it has read, not the open web."
                .to_string();
        }
        let hits = self.index.search_weighted(query, limit, &self.weight);
        if hits.is_empty() {
            return format!(
                "Nothing in the corpus matches {query:?}. {} page(s) are indexed.",
                self.index.len()
            );
        }
        let mut out = format!("{} result(s) for {query:?}:\n", hits.len());
        for (rank, hit) in hits.iter().enumerate() {
            out.push_str(&format!("\n{}. {}\n", rank + 1, hit.title));
            out.push_str(&format!("   {}\n", hit.url));
            if !hit.snippet.is_empty() {
                out.push_str(&format!("   {}\n", hit.snippet));
            }
        }
        out
    }

    /// `browse_status` — what the tools can currently do.
    ///
    /// Exists because every capability here is conditional on something the
    /// agent cannot see: whether curl is present, whether a browser has been
    /// provisioned, what has been crawled. An agent that can ask stops guessing.
    #[must_use]
    pub fn status(&self) -> String {
        let mut out = String::from("Web tools\n");
        out.push_str(&format!(
            "  transport   {}\n",
            if crate::fetch::available() {
                "curl — available"
            } else {
                "curl — MISSING, no page can be fetched"
            }
        ));
        out.push_str(&format!(
            "  renderer    {}\n",
            if crate::ready() {
                "Kaos's own Chromium — provisioned"
            } else {
                "not provisioned — pages are read over HTTP only"
            }
        ));
        out.push_str(&format!(
            "  live page   {}\n",
            if self.live.is_some() {
                "a browser is open \u{2014} browse_click and browse_type act on it"
            } else {
                "none open \u{2014} browse_open starts one"
            }
        ));
        out.push_str(&format!(
            "  corpus      {} page(s), {} term(s)\n",
            self.index.len(),
            self.index.vocabulary()
        ));
        out.push_str(&format!("  stored at   {}\n", self.store.display()));
        out.push_str("  identity    ");
        out.push_str(crate::USER_AGENT);
        out.push('\n');
        out.push_str(
            "  limits      robots.txt obeyed, 1 request/second per host, \
             no logins, no paywalls, no bot-detection evasion\n",
        );
        out
    }

    /// How many pages are indexed.
    #[must_use]
    pub fn indexed(&self) -> usize {
        self.index.len()
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

/// One tool's name and description, for a provider's schema.
#[derive(Clone, Copy, Debug)]
pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
}

/// Every tool this crate offers.
///
/// The descriptions say what each one will refuse, because a model that knows
/// the boundary in advance stops trying to cross it — which is cheaper for
/// everyone than discovering it one refusal at a time.
pub const TOOLS: &[Tool] = &[
    Tool {
        name: "browse_read",
        description: "Read one web page as text. Give it an http(s) URL. Obeys the site's \
                      robots.txt and will refuse a disallowed page. Renders JavaScript only when \
                      the page turns out to be an empty shell. Cannot read anything behind a \
                      login or a paywall.",
    },
    Tool {
        name: "browse_links",
        description: "List the links on one web page, resolved to absolute URLs. Useful for \
                      finding where to look next before crawling.",
    },
    Tool {
        name: "browse_crawl",
        description: "Read a site starting from one or more seed URLs and add what it finds to \
                      the searchable corpus. Bounded by page, depth and per-host budgets, and it \
                      reports when it stopped early. This is how browse_search gets anything to \
                      search.",
    },
    Tool {
        name: "browse_search",
        description: "Search the pages that have been crawled. This is NOT a web search engine: \
                      it only finds what browse_crawl has already read. If it returns nothing, \
                      crawl the relevant site first.",
    },
    Tool {
        name: "browse_open",
        description: "Open a page in a live browser you can then click and type in. Unlike \
                      browse_read, the browser stays on this page, so the next click or scroll \
                      happens here. Obeys robots.txt exactly as browse_read does.",
    },
    Tool {
        name: "browse_page",
        description: "Read the page the live browser is currently on, after whatever clicking \
                      and scrolling has happened.",
    },
    Tool {
        name: "browse_click",
        description: "Click something on the current page. Give the visible text of a link or \
                      button (\"Downloads\", \"next page\") or a CSS selector. Reports where \
                      the click left the browser.",
    },
    Tool {
        name: "browse_type",
        description: "Type into a field on the current page, given a CSS selector and the text. \
                      Set submit to also send the form \u{2014} that is how a search box is used.",
    },
    Tool {
        name: "browse_scroll",
        description: "Scroll the current page down by a number of pixels, or up with a negative \
                      number. Use it when a page loads more as you go.",
    },
    Tool {
        name: "browse_back",
        description: "Return to the previous page in the live browser, undoing the last \
                      navigation or click that moved it.",
    },
    Tool {
        name: "browse_status",
        description: "Report what the web tools can currently do: whether the transport and \
                      browser are available, how many pages are indexed, and what limits apply.",
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        Session::new()
            .with_store(std::env::temp_dir().join(format!("kaos-tools-{}.txt", std::process::id())))
    }

    /// A model must never receive a Rust error type. Every answer is prose it
    /// can act on, including the refusals.
    #[test]
    fn a_bad_url_is_explained_rather_than_thrown() {
        let mut session = session();
        let answer = session.read("not a url");
        assert!(answer.contains("not a fetchable"), "{answer}");
        assert!(session
            .links("also not a url", 5)
            .contains("not a fetchable"));
    }

    /// The single most important thing the search tool can say. A model that
    /// believes this searches the web will trust an empty result as "nothing
    /// exists", which is completely wrong.
    #[test]
    fn an_empty_corpus_says_what_it_is_rather_than_returning_nothing() {
        let answer = session().search("anything", 5);
        assert!(answer.contains("Crawl something first"), "{answer}");
        assert!(answer.contains("not the open web"), "{answer}");
    }

    #[test]
    fn a_no_match_says_how_much_was_searched() {
        let mut session = session();
        session.index.add(
            &Url::parse("https://example.com/a").expect("parses"),
            "Bread",
            "",
            "Flour and water.",
        );
        let answer = session.search("quantum chromodynamics", 5);
        assert!(answer.contains("Nothing in the corpus"), "{answer}");
        assert!(answer.contains("1 page(s) are indexed"), "{answer}");
    }

    #[test]
    fn a_search_shows_title_url_and_snippet() {
        let mut session = session();
        session.index.add(
            &Url::parse("https://example.com/rust").expect("parses"),
            "Ownership",
            "",
            "The borrow checker enforces ownership at compile time.",
        );
        let answer = session.search("borrow checker", 5);
        assert!(answer.contains("Ownership"), "{answer}");
        assert!(answer.contains("https://example.com/rust"), "{answer}");
        assert!(answer.to_lowercase().contains("borrow"), "{answer}");
    }

    /// Status has to be honest about a missing capability, since the agent
    /// cannot see the machine.
    #[test]
    fn status_reports_each_capability_and_the_limits() {
        let status = session().status();
        assert!(status.contains("curl"));
        assert!(status.contains("robots.txt obeyed"));
        assert!(status.contains("no bot-detection evasion"));
        assert!(status.contains("page(s)"));
    }

    /// The tool surface is a statement about what the agent may want. These
    /// must never appear.
    #[test]
    fn no_tool_offers_a_way_around_the_rules() {
        for tool in TOOLS {
            for forbidden in ["ignore_robots", "user_agent", "stealth", "bypass", "login"] {
                assert!(
                    !tool.name.contains(forbidden),
                    "{} offers {forbidden}",
                    tool.name
                );
            }
        }
        assert_eq!(TOOLS.len(), 11);
    }

    /// The search tool's description must say it is not a web search, or a
    /// model will use it as one.
    #[test]
    fn the_search_tool_says_it_is_not_a_web_search_engine() {
        let search = TOOLS
            .iter()
            .find(|tool| tool.name == "browse_search")
            .expect("exists");
        assert!(search.description.contains("NOT a web search engine"));
        assert!(search.description.contains("browse_crawl"));
    }

    /// Every tool explains what it will refuse.
    #[test]
    fn every_tool_has_a_description_worth_reading() {
        for tool in TOOLS {
            assert!(tool.name.starts_with("browse_"), "{}", tool.name);
            assert!(tool.description.len() > 60, "{} is too terse", tool.name);
        }
        let read = TOOLS
            .iter()
            .find(|t| t.name == "browse_read")
            .expect("exists");
        assert!(read.description.contains("robots.txt"));
        assert!(read.description.contains("login"));
    }
}
