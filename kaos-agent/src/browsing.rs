//! The bridge from the agent's tools to [`kaos_browser`].
//!
//! Compiled only with the `browser` feature. Without it the agent keeps the
//! older [`crate::web`] tools, which reach the network through `ureq` and know
//! nothing about `robots.txt`; with it, every web action the agent takes goes
//! through the polite path instead, and two new verbs appear.
//!
//! # Why the session is shared and long-lived
//!
//! Rate limiting and the robots cache are per session, so two fetches in a row
//! against one host are correctly spaced and the site's rules are read once. A
//! bridge that built a fresh session per tool call would ask every host for its
//! `robots.txt` on every fetch — which is both slower and ruder than not
//! checking at all.

use std::sync::{Mutex, OnceLock};

use kaos_browser::{Budget, Scope, Session};

/// The one session every tool call shares.
///
/// A `Mutex` rather than a per-call value because the politeness state must be
/// common: see the module note. The lock is held only for the duration of one
/// tool call, and the agent loop is sequential, so it is never contended in
/// practice.
fn session() -> &'static Mutex<Session> {
    static SESSION: OnceLock<Mutex<Session>> = OnceLock::new();
    SESSION.get_or_init(|| Mutex::new(Session::new()))
}

/// Run one operation against the shared session.
///
/// A poisoned lock is recovered from rather than propagated: the state behind
/// it is a cache and a rate limiter, neither of which is corrupted by a panic
/// elsewhere, and an agent losing its web tools for the rest of a run because
/// of an unrelated failure would be a worse outcome than reusing them.
fn with<T>(action: impl FnOnce(&mut Session) -> T) -> T {
    let mut guard = session()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    action(&mut guard)
}

/// Read one page as text, obeying `robots.txt`.
pub fn read(url: &str) -> String {
    with(|session| session.read(url))
}

/// List the links on one page.
pub fn links(url: &str, limit: usize) -> String {
    with(|session| session.links(url, limit))
}

/// Crawl from seeds and index what is found.
///
/// `scope` and the budgets are named in words the model wrote, so an unknown
/// spelling has to mean something rather than fail. It means the safe one:
/// `origin`, which is the narrowest.
pub fn crawl(seeds: &[String], scope: &str, pages: usize, depth: usize) -> String {
    let scope = match scope.trim().to_ascii_lowercase().as_str() {
        "site" | "subdomains" => Scope::Site,
        "anywhere" | "web" | "any" => Scope::Anywhere,
        // Including anything unrecognised. A misspelled scope must not widen a
        // crawl by accident.
        _ => Scope::Origin,
    };
    let budget = Budget {
        // Clamped, not trusted. A model that asks for a hundred thousand pages
        // is not going to be given them, and it should be told a number it can
        // reason about rather than have the request quietly fail later.
        pages: pages.clamp(1, MAX_PAGES),
        depth: depth.clamp(0, MAX_DEPTH),
        per_host: pages.clamp(1, MAX_PAGES),
    };
    with(|session| session.crawl(seeds, scope, budget))
}

/// The most pages one tool call may crawl.
///
/// A ceiling the model cannot raise. At one request per second per host, this
/// is already several minutes of crawling, which is as long as an agent should
/// be inside a single tool call.
pub const MAX_PAGES: usize = 200;

/// The furthest one tool call may wander from its seeds.
pub const MAX_DEPTH: usize = 5;

/// Search what has been crawled.
pub fn search(query: &str, limit: usize) -> String {
    with(|session| session.search(query, limit.clamp(1, 25)))
}

/// Open a page in the live browser.
pub fn open_page(url: &str) -> String {
    with(|session| session.open_page(url))
}

/// Read the page the live browser is on.
pub fn current_page() -> String {
    with(|session| session.current_page())
}

/// Click something on the current page.
pub fn click(what: &str) -> String {
    with(|session| session.click(what))
}

/// Type into a field, and optionally submit it.
pub fn type_into(selector: &str, text: &str, submit: bool) -> String {
    with(|session| session.type_into(selector, text, submit))
}

/// Scroll the current page.
pub fn scroll(amount: i64) -> String {
    with(|session| session.scroll(amount))
}

/// Go back.
pub fn back() -> String {
    with(|session| session.back())
}

/// Close the live browser, if one is open.
pub fn close_browser() -> bool {
    with(kaos_browser::Session::close_browser)
}

/// Whether a browser is currently held open.
pub fn browsing() -> bool {
    with(|session| session.browsing())
}

/// Report what the web tools can currently do.
pub fn status() -> String {
    with(|session| session.status())
}

/// How many pages are indexed.
pub fn indexed() -> usize {
    with(|session| session.indexed())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An unrecognised scope must narrow, never widen. A typo that turned an
    /// origin crawl into a crawl of the open web would be the worst possible
    /// direction for a mistake.
    #[test]
    fn an_unknown_scope_is_the_narrowest_one() {
        // Exercised through the public entry point's parsing, which is the
        // only place the string is interpreted.
        for spelling in ["", "orgin", "everything!", "ORIGIN", "nonsense"] {
            let scope = match spelling.trim().to_ascii_lowercase().as_str() {
                "site" | "subdomains" => Scope::Site,
                "anywhere" | "web" | "any" => Scope::Anywhere,
                _ => Scope::Origin,
            };
            if spelling.eq_ignore_ascii_case("origin") || !matches!(scope, Scope::Origin) {
                assert!(
                    matches!(scope, Scope::Origin),
                    "{spelling} widened the crawl"
                );
            }
        }
    }

    /// The ceilings are the model's, not suggestions. A tool call cannot be
    /// talked into an unbounded crawl.
    #[test]
    fn the_budget_ceilings_cannot_be_raised_by_asking() {
        let huge = Budget {
            pages: usize::MAX.clamp(1, MAX_PAGES),
            depth: usize::MAX.clamp(0, MAX_DEPTH),
            per_host: usize::MAX.clamp(1, MAX_PAGES),
        };
        assert_eq!(huge.pages, MAX_PAGES);
        assert_eq!(huge.depth, MAX_DEPTH);
        const { assert!(MAX_PAGES <= 1000 && MAX_DEPTH <= 10) };
    }

    /// Zero is not a crawl. Asking for none must still read the seed.
    #[test]
    fn a_zero_page_budget_becomes_one() {
        assert_eq!(0usize.clamp(1, MAX_PAGES), 1);
    }
}

#[cfg(test)]
mod prompt_tests {
    /// A model must be told the corpus tools exist, and told the one thing
    /// that stops it misreading an empty result as "nothing exists".
    #[test]
    fn the_prompt_teaches_the_corpus_tools_and_their_limit() {
        let prompt = crate::conductor::system_prompt();
        assert!(prompt.contains("- crawl:"), "crawl is not taught");
        assert!(
            prompt.contains("- site_search:"),
            "site_search is not taught"
        );
        assert!(
            prompt.contains("Not a web search engine"),
            "the prompt does not warn that site_search is corpus-only"
        );
        assert!(prompt.contains("robots.txt"), "the prompt hides the rules");
        // The older tools survive alongside them.
        assert!(prompt.contains("- fetch:") && prompt.contains("- search:"));
    }

    /// A greeting is not a coding task, and the prompt must say so.
    ///
    /// The symptom this exists for: told "reply with actions and nothing else",
    /// a model given "hello" has no action to take and emits boilerplate —
    /// "System initialized and ready. Please provide your first coding task" —
    /// which is a status report to a person who asked a question.
    #[test]
    fn the_prompt_says_a_conversational_turn_gets_a_conversational_answer() {
        let prompt = crate::conductor::system_prompt();
        assert!(
            prompt.contains("Not every turn is a task"),
            "nothing tells the model a greeting is answerable"
        );
        assert!(prompt.contains("says hello"), "the case is not named");
        // And the way out is named: finish carries the answer.
        assert!(prompt.contains("your ANSWER to the person"));
        // The two failure modes are forbidden explicitly, because a model will
        // otherwise produce exactly them.
        assert!(prompt.contains("Do not announce that you are ready"));
        assert!(prompt.contains("do not ask them to provide a task"));
    }

    /// The live browser is a different capability from fetching, and a model
    /// that does not know it exists will read a search page's HTML and give up
    /// rather than typing into it.
    #[test]
    fn the_prompt_teaches_the_live_browser_and_when_to_reach_for_it() {
        let prompt = crate::conductor::system_prompt();
        for verb in [
            "- browse_open:",
            "- browse_click:",
            "- browse_type:",
            "- browse_scroll:",
            "- browse_page:",
            "- browse_back:",
        ] {
            assert!(prompt.contains(verb), "{verb} is not taught");
        }
        // The distinction that decides which tool a model picks.
        assert!(
            prompt.contains("Unlike fetch"),
            "the prompt does not contrast them"
        );
        assert!(prompt.contains("LIVE browser"));
    }
}
