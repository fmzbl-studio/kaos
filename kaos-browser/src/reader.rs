//! Reading one page, properly.
//!
//! This is where the pieces meet: the gate decides, `curl` fetches, the parser
//! extracts, and — only when the parser found a shell instead of a document —
//! the browser renders and the parser runs again.
//!
//! # Why the browser is the second tier and not the first
//!
//! A rendered fetch costs a process launch, hundreds of megabytes, and a
//! multi-second wait. An HTTP fetch costs a socket. Most of what an agent
//! actually reads — documentation, reference material, articles, source
//! forges — is served as real HTML and needs no browser at all. Putting
//! Chromium on the hot path would make every fetch pay for the minority of
//! pages that need it.
//!
//! So: fetch, extract, and look at what came out. A document with prose in it
//! is finished. A near-empty page with a pile of script tags is the shape of an
//! unrendered application, and only that gets the browser. See
//! [`crate::html::Page::looks_unrendered`], which is deliberately conservative:
//! being wrong toward "don't render" costs a thin result, being wrong the other
//! way costs seconds on every page.

use crate::fetch::{FetchError, Request};
use crate::html::{self, Page};
use crate::politeness::{Decision, Politeness};
use crate::url::Url;
use crate::visibility::Visibility;

/// How a page was obtained.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Route {
    /// Plain HTTP was enough.
    Http,
    /// The page needed a browser to become a document.
    Rendered,
}

impl Route {
    /// One word, for a record.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Rendered => "rendered",
        }
    }
}

/// One page, read.
#[derive(Clone, Debug)]
pub struct Reading {
    /// The URL that answered, after redirects.
    pub url: Url,
    pub status: u16,
    pub page: Page,
    pub route: Route,
}

impl Reading {
    /// The page as an agent should see it: what it is, then what it says.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        if !self.page.title.is_empty() {
            out.push_str(&self.page.title);
            out.push('\n');
        }
        out.push_str(&self.url.to_string());
        out.push('\n');
        if !self.page.description.is_empty() {
            out.push('\n');
            out.push_str(&self.page.description);
            out.push('\n');
        }
        out.push('\n');
        out.push_str(&self.page.text);
        out
    }
}

/// Why a page could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// The gate said no. Carries the reason, which is meant to be shown.
    Refused(String),
    /// The transport failed.
    Fetch(String),
    /// The server answered, but not with a page.
    Status(u16, String),
    /// The response was not something text can be read out of.
    NotText(String),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(why) | Self::Fetch(why) | Self::NotText(why) => f.write_str(why),
            Self::Status(code, url) => write!(f, "{url}: the server answered {code}"),
        }
    }
}

impl std::error::Error for ReadError {}

/// Reads pages, holding the politeness state between them.
///
/// One reader per crawl or per agent session — the rate limiting and the robots
/// cache live in it, so two readers against the same host would each think they
/// were the only one and together ask twice as fast.
#[derive(Debug)]
pub struct Reader {
    gate: Politeness,
    /// Whether a window opens when a page has to be rendered.
    visibility: Visibility,
    /// Whether rendering is permitted at all.
    rendering: bool,
}

impl Default for Reader {
    fn default() -> Self {
        Self::new()
    }
}

impl Reader {
    /// A reader that will render when a page needs it, headlessly.
    #[must_use]
    pub fn new() -> Self {
        Self {
            gate: Politeness::new(),
            visibility: Visibility::configured(),
            rendering: true,
        }
    }

    /// A reader that never launches a browser.
    ///
    /// What a machine with no provisioned Chromium gets, and what a caller who
    /// wants only cheap fetches asks for.
    #[must_use]
    pub fn without_rendering() -> Self {
        Self {
            rendering: false,
            ..Self::new()
        }
    }

    /// Watch the browser work, when one is needed.
    #[must_use]
    pub fn watching(mut self, visibility: Visibility) -> Self {
        self.visibility = visibility;
        self
    }

    /// The politeness state, for a crawler that needs to consult it directly.
    #[must_use]
    pub const fn gate(&self) -> &Politeness {
        &self.gate
    }

    /// Read one page, obeying everything.
    ///
    /// # Errors
    ///
    /// When the gate refuses, the transport fails, the server answers with
    /// something other than a page, or the body is not text.
    pub fn read(&mut self, url: &Url) -> Result<Reading, ReadError> {
        self.ensure_robots(url);
        match self.gate.wait_and_recheck(url) {
            Decision::Go => {}
            Decision::Wait(gap) => {
                // Recheck already slept once; a second wait means a backoff
                // longer than a caller should silently block on.
                return Err(ReadError::Refused(format!(
                    "{url}: the host asked us to wait {}s before asking again",
                    gap.as_secs().max(1)
                )));
            }
            Decision::Refused(why) => return Err(ReadError::Refused(why)),
        }

        self.gate.record(url);
        let response = Request::get(url.clone())
            .send()
            .map_err(|FetchError(why)| ReadError::Fetch(why))?;

        if let Some(after) = response.retry_after() {
            self.gate.back_off(url, Some(after));
            return Err(ReadError::Refused(format!(
                "{url}: the host asked us to wait {}s",
                after.as_secs()
            )));
        }
        if matches!(response.status, 429 | 503) {
            self.gate.back_off(url, None);
        }
        if !(200..300).contains(&response.status) {
            return Err(ReadError::Status(response.status, url.to_string()));
        }
        if !response.is_text() {
            return Err(ReadError::NotText(format!(
                "{url}: {} is not text this can read",
                response.content_type()
            )));
        }

        // The header form of noindex applies to responses the HTML parser
        // never sees, so it is honoured before parsing.
        let header_noindex = response.noindex();

        let mut page = if response.is_html() {
            html::parse(&response.body, &response.url)
        } else {
            // Plain text is already the document.
            Page {
                text: response.body.clone(),
                ..Page::default()
            }
        };
        page.noindex |= header_noindex;
        let mut route = Route::Http;

        if self.rendering
            && response.is_html()
            && page.looks_unrendered(html::script_count(&response.body))
        {
            if let Some(rendered) = self.render(&response.url) {
                let mut better = html::parse(&rendered, &response.url);
                // Only take the rendered version if it is actually better. A
                // browser that failed to run the page's scripts returns the
                // same shell, and swapping one for the other would spend the
                // seconds for nothing and hide that it happened.
                if better.word_count() > page.word_count() {
                    better.noindex |= header_noindex;
                    page = better;
                    route = Route::Rendered;
                }
            }
        }

        Ok(Reading {
            url: response.url,
            status: response.status,
            page,
            route,
        })
    }

    /// Read this origin's `robots.txt` if it has not been read already.
    ///
    /// The robots fetch is itself exempt from the gate — it has to be, or
    /// nothing could ever be read — but it is still rate limited, because it is
    /// still a request to somebody's server.
    fn ensure_robots(&mut self, url: &Url) {
        if self.gate.knows(url) {
            return;
        }
        let robots = url.robots();
        // Not `check`: the gate would refuse, having no rules yet.
        if let Decision::Wait(gap) = self.gate.check(&robots) {
            std::thread::sleep(gap);
        }
        self.gate.record(&robots);
        match Request::get(robots.clone()).send() {
            Ok(response) => self.gate.learn(url, response.status, &response.body),
            // A robots.txt we could not reach is not a robots.txt that does not
            // exist. See `Politeness::learn_unreachable`.
            Err(_) => self.gate.learn_unreachable(url),
        }
    }

    /// Render one page through Kaos's own browser, if there is one.
    fn render(&self, url: &Url) -> Option<String> {
        let mut browser = crate::browser::Browser::open(self.visibility).ok()?;
        browser.go(&url.to_string()).ok()?;
        browser.read().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(raw: &str) -> Url {
        Url::parse(raw).expect("parses")
    }

    /// A reader that cannot render must still read, or a machine with no
    /// browser would have no web tools at all.
    #[test]
    fn a_reader_without_a_browser_is_still_a_reader() {
        let reader = Reader::without_rendering();
        assert!(!reader.rendering);
        assert!(Reader::new().rendering);
    }

    #[test]
    fn the_watch_toggle_reaches_the_reader() {
        let reader = Reader::new().watching(Visibility::Visible);
        assert_eq!(reader.visibility, Visibility::Visible);
        assert!(reader.visibility.visible());
    }

    /// The gate is consulted, and its refusal is passed through with the
    /// reason intact — an agent reads "disallowed by robots.txt" and can
    /// reason about it.
    #[test]
    fn a_refusal_carries_the_reason_to_the_caller() {
        let error = ReadError::Refused("https://x/y: disallowed by robots.txt".into());
        assert!(error.to_string().contains("robots.txt"));
    }

    #[test]
    fn a_reading_renders_as_what_it_is_then_what_it_says() {
        let reading = Reading {
            url: url("https://example.com/a"),
            status: 200,
            page: Page {
                title: "The Title".into(),
                text: "The body.".into(),
                description: "A summary.".into(),
                ..Page::default()
            },
            route: Route::Http,
        };
        let text = reading.to_text();
        assert!(text.starts_with("The Title\nhttps://example.com/a"));
        assert!(text.contains("A summary."));
        assert!(text.trim_end().ends_with("The body."));
    }

    #[test]
    fn the_route_is_recorded_so_a_reader_knows_what_it_cost() {
        assert_eq!(Route::Http.label(), "http");
        assert_eq!(Route::Rendered.label(), "rendered");
    }

    /// Every error kind says something a model can act on rather than a code.
    #[test]
    fn every_failure_explains_itself_in_words() {
        assert_eq!(
            ReadError::Status(404, "https://x/y".into()).to_string(),
            "https://x/y: the server answered 404"
        );
        assert!(
            ReadError::NotText("https://x: image/png is not text this can read".into())
                .to_string()
                .contains("not text")
        );
        assert!(!ReadError::Fetch("could not resolve host".into())
            .to_string()
            .is_empty());
    }
}
