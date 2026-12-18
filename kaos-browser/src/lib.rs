// SPDX-License-Identifier: AGPL-3.0-only
//! `kaos-browser` — reading the open web, with nothing borrowed.
//!
//! Three rules, and the rest of the crate is their consequences.
//!
//! # No dependencies
//!
//! Not a boast — a constraint that shaped the design. `std` has no TLS, and
//! hand-writing TLS 1.3 is security-critical cryptography where a subtle error
//! means silent interception, so it is not written here and will not be. The
//! transport is the system `curl`, exactly as the rest of Kaos reaches `claude`
//! and `ollama`, and exactly what the no-default-features build already calls
//! itself: shell-out backends only. Everything above the socket — URLs,
//! robots.txt, rate limiting, HTML, extraction, ranking — is std.
//!
//! # Its own browser
//!
//! Kaos never launches the browser you use. See [`chromium`] for why: your
//! profile is your logged-in sessions, and an agent driving it is an agent
//! authenticated as you, everywhere. The browser here is provisioned by Kaos,
//! runs on a profile that starts empty, and can therefore only see what an
//! anonymous visitor sees — which is precisely the thing it is allowed to read.
//!
//! # Politeness is control flow, not documentation
//!
//! `robots.txt`, per-host rate limits, byte and depth caps, honest
//! identification, `Retry-After`, `noindex` — these are the crawler's actual
//! branches, not a paragraph in a README that the code is trusted to honour.
//!
//! And the line that is not crossed: this crate renders JavaScript, because
//! plenty of the public web needs it and a renderer is what a search engine
//! has always used. It does not defeat bot detection, spoof fingerprints,
//! rotate identities, solve challenges, or reach anything behind a login or a
//! paywall. When a site declines to serve an honest client, the answer is to
//! stop and say so. A tool that disguises itself has stopped being a reader of
//! the public web and become something else, and no configuration flag will be
//! added to make that easy.
//!
//! # What is here so far
//!
//! [`visibility`] — the headless/watched toggle, and the record of who chose.
//! [`ask`] — the question both frontends put before a run that will browse.
//! [`chromium`] — provisioning Kaos's own browser.
//! [`launch`] — starting it, and the deadline that stops it.
//! [`config`] — the two settings, read the way Kaos reads settings.
//!
//! Still to come: the HTTP tier, robots and rate limiting, extraction, the
//! crawler, and the index.

pub mod ask;
pub mod browser;
pub mod cdp;
pub mod chromium;
pub mod config;
pub mod crawl;
pub mod fetch;
pub mod html;
pub mod index;
pub mod json;
pub mod launch;
pub mod politeness;
pub mod provision;
pub mod rank;
pub mod reader;
pub mod robots;
pub mod store;
pub mod tools;
pub mod url;
pub mod visibility;
pub mod ws;

pub use ask::Question;
pub use crawl::{Budget, Crawl, Scope};
pub use fetch::{Request, Response};
pub use html::Page;
pub use index::{Hit, Index};
pub use launch::Launch;
pub use politeness::{Decision, Politeness};
pub use reader::{Reader, Reading};
pub use tools::{Session, Tool, TOOLS};
pub use url::Url;
pub use visibility::{Choice, Visibility};

/// The pinned official Chromium snapshot family this build provisions.
///
/// Pinned rather than "latest" so a Kaos that worked yesterday works today. A
/// browser that silently upgraded underneath a crawler would change how pages
/// render, and the first sign of it would be extraction quietly getting worse.
pub const CHROMIUM_VERSION: &str = "chromium-2026-08-16";

/// The identity every request presents, whether rendered or fetched.
///
/// Honest, versioned, and it says what it is. Some sites refuse an unnamed
/// client outright and that is their right; borrowing a real browser's
/// User-Agent to get around it is the disguise this crate does not do.
pub const USER_AGENT: &str = concat!(
    "kaos-browser/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/fmzbl/kaos; respects robots.txt)"
);

/// Seconds since the epoch, for naming a session's scratch directory.
///
/// Here rather than pulled from `kaos-core`, which this crate deliberately does
/// not depend on.
#[must_use]
pub fn processes_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Whether Kaos's full Chromium is provisioned.
#[must_use]
pub fn ready() -> bool {
    chromium::found(chromium::Build::Full, CHROMIUM_VERSION).is_some()
}

/// Whether a watched run could open a window without downloading anything.
#[must_use]
pub fn can_watch() -> bool {
    ready()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The identity has to name the tool and admit what it honours. A crawler
    /// that will not say who it is has no business asking a server to trust it.
    #[test]
    fn the_user_agent_is_honest_about_what_it_is() {
        assert!(USER_AGENT.starts_with("kaos-browser/"));
        assert!(USER_AGENT.contains("robots.txt"));
        // Not pretending to be a person's browser.
        for disguise in ["Mozilla/5.0", "AppleWebKit", "Safari", "Chrome/"] {
            assert!(!USER_AGENT.contains(disguise), "borrowed {disguise}");
        }
    }

    /// Pinned, not floating. A version that drifts changes rendering under a
    /// crawler that has no way to notice.
    #[test]
    fn the_browser_version_is_pinned() {
        assert!(CHROMIUM_VERSION.starts_with("chromium-"));
        assert!(!CHROMIUM_VERSION.contains("latest"));
    }
}
