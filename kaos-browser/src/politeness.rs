//! The gate every fetch passes through.
//!
//! Three questions, asked in this order, before anything is requested:
//!
//! 1. does this host's `robots.txt` permit the path?
//! 2. have we asked this host too recently?
//! 3. did this host recently tell us to back off?
//!
//! There is no path around it. The reader and the crawler both call
//! [`Politeness::check`] and neither has a variant that skips it, which is the
//! only way politeness stays a property of the program rather than a habit of
//! whoever wrote the last call site.
//!
//! # Per host, not per origin
//!
//! Rate limiting is keyed on the **host**, while robots rules are keyed on the
//! **origin** — because `http://x` and `https://x` are two rule sets published
//! separately but one machine at the other end. Limiting per origin would let a
//! crawler double its request rate against one server by alternating schemes.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::robots::Policy;
use crate::url::Url;

/// The gap left between requests to one host when it asks for nothing else.
///
/// One request per second is the convention a polite crawler follows, and it is
/// slow enough that no ordinary site notices a crawl at all.
pub const DEFAULT_DELAY: Duration = Duration::from_secs(1);

/// The longest `Crawl-delay` that will be honoured before it is treated as a
/// refusal instead.
///
/// A site asking for thirty seconds is asking to be crawled slowly; a site
/// asking for an hour is asking not to be crawled, and pretending we will wait
/// is worse than saying we will not.
pub const MAX_HONOURED_DELAY: Duration = Duration::from_secs(30);

/// How long to wait after a `429`/`503` that carried no `Retry-After`.
pub const DEFAULT_BACKOFF: Duration = Duration::from_secs(60);

/// What the gate says about one URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Fetch it now.
    Go,
    /// Not yet — this host was asked too recently.
    Wait(Duration),
    /// Never, for the stated reason.
    Refused(String),
}

impl Decision {
    /// Whether this permits a fetch right now.
    #[must_use]
    pub const fn is_go(&self) -> bool {
        matches!(self, Self::Go)
    }

    /// The reason, when it is a refusal.
    #[must_use]
    pub fn refusal(&self) -> Option<&str> {
        match self {
            Self::Refused(why) => Some(why),
            _ => None,
        }
    }
}

/// What one host has told us, and when we last spoke to it.
#[derive(Clone, Debug, Default)]
struct HostState {
    last_request: Option<Instant>,
    /// Set by a `429`/`503`. Nothing is sent to this host until it passes.
    blocked_until: Option<Instant>,
}

/// The shared gate.
#[derive(Debug, Default)]
pub struct Politeness {
    /// Rules per origin, because that is how they are published.
    policies: HashMap<String, Policy>,
    /// Timing per host, because that is where the server is.
    hosts: HashMap<String, HostState>,
    /// The floor, whatever a site asks for.
    default_delay: Duration,
}

impl Politeness {
    /// A gate with the conventional one-second floor.
    #[must_use]
    pub fn new() -> Self {
        Self {
            default_delay: DEFAULT_DELAY,
            ..Self::default()
        }
    }

    /// A gate with a different floor, for a host that has told you it is fine.
    ///
    /// Only ever raises politeness in practice: a `Crawl-delay` longer than
    /// this still wins, because [`Self::delay_for`] takes the maximum.
    #[must_use]
    pub fn with_delay(delay: Duration) -> Self {
        Self {
            default_delay: delay,
            ..Self::default()
        }
    }

    /// Whether this origin's rules have been read yet.
    #[must_use]
    pub fn knows(&self, url: &Url) -> bool {
        self.policies.contains_key(&url.origin())
    }

    /// Record what an origin's `robots.txt` said.
    ///
    /// `status` is the HTTP status the robots fetch produced, and it decides
    /// the reading:
    ///
    /// - `2xx` — parse it;
    /// - `404`/`410` — no rules exist, so everything is allowed;
    /// - `401`/`403` — the rules are deliberately not ours to see, which is a
    ///   refusal rather than an absence;
    /// - anything else, or no reply — unknown, and unknown forbids.
    pub fn learn(&mut self, url: &Url, status: u16, body: &str) {
        let policy = match status {
            200..=299 => Policy::parse(body),
            404 | 410 => Policy::permissive(),
            _ => Policy::unknown(),
        };
        self.policies.insert(url.origin(), policy);
    }

    /// Record that an origin's `robots.txt` could not be reached at all.
    pub fn learn_unreachable(&mut self, url: &Url) {
        self.policies.insert(url.origin(), Policy::unknown());
    }

    /// The rules for a URL's origin, if known.
    #[must_use]
    pub fn policy(&self, url: &Url) -> Option<&Policy> {
        self.policies.get(&url.origin())
    }

    /// Ask the gate about one URL.
    ///
    /// Answers [`Decision::Refused`] when the origin's rules are not yet known:
    /// the caller must read `robots.txt` first, which is the whole point of the
    /// ordering. See [`Self::knows`].
    #[must_use]
    pub fn check(&self, url: &Url) -> Decision {
        let Some(policy) = self.policies.get(&url.origin()) else {
            return Decision::Refused(format!(
                "{}: robots.txt has not been read yet",
                url.origin()
            ));
        };
        if !policy.is_known() {
            return Decision::Refused(format!(
                "{}: robots.txt could not be read, so nothing here may be fetched",
                url.origin()
            ));
        }
        if !policy.allows(&url.path_and_query()) {
            return Decision::Refused(format!("{url}: disallowed by robots.txt"));
        }
        if let Some(delay) = policy.crawl_delay() {
            if delay > MAX_HONOURED_DELAY {
                return Decision::Refused(format!(
                    "{}: asks for a {}s crawl-delay, which is a request not to be crawled",
                    url.origin(),
                    delay.as_secs()
                ));
            }
        }

        let state = self.hosts.get(url.host());
        let now = Instant::now();
        if let Some(until) = state.and_then(|state| state.blocked_until) {
            if until > now {
                return Decision::Wait(until - now);
            }
        }
        if let Some(last) = state.and_then(|state| state.last_request) {
            let wanted = self.delay_for(url);
            let since = now.saturating_duration_since(last);
            if since < wanted {
                return Decision::Wait(wanted - since);
            }
        }
        Decision::Go
    }

    /// How long to leave between requests to this URL's host.
    ///
    /// The larger of our floor and what the site asked for — a site may always
    /// ask us to slow down, never to speed up.
    #[must_use]
    pub fn delay_for(&self, url: &Url) -> Duration {
        let asked = self
            .policies
            .get(&url.origin())
            .and_then(Policy::crawl_delay)
            .unwrap_or(Duration::ZERO);
        self.default_delay.max(asked)
    }

    /// Note that a request was just made, so the next one waits.
    pub fn record(&mut self, url: &Url) {
        self.hosts
            .entry(url.host().to_string())
            .or_default()
            .last_request = Some(Instant::now());
    }

    /// Note that a host asked us to back off.
    ///
    /// Applies to the whole host rather than the path: a `429` is the server
    /// saying it has had enough of us, not that one page is busy.
    pub fn back_off(&mut self, url: &Url, after: Option<Duration>) {
        let wait = after.unwrap_or(DEFAULT_BACKOFF);
        let state = self.hosts.entry(url.host().to_string()).or_default();
        let until = Instant::now() + wait;
        // Never shorten an existing backoff: two 429s in a row must not let the
        // second one's smaller delay undo the first.
        state.blocked_until = Some(match state.blocked_until {
            Some(existing) if existing > until => existing,
            _ => until,
        });
    }

    /// Wait out a [`Decision::Wait`], then answer again.
    ///
    /// Sleeping is the caller's alternative to busy-looping; it is here so that
    /// every caller sleeps the same way.
    #[must_use]
    pub fn wait_and_recheck(&self, url: &Url) -> Decision {
        match self.check(url) {
            Decision::Wait(gap) => {
                std::thread::sleep(gap);
                self.check(url)
            }
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(raw: &str) -> Url {
        Url::parse(raw).expect("parses")
    }

    /// Nothing may be fetched from an origin whose rules have not been read.
    /// This is what forces robots.txt to come first rather than being something
    /// a caller remembers to do.
    #[test]
    fn nothing_is_allowed_before_robots_has_been_read() {
        let gate = Politeness::new();
        let decision = gate.check(&url("https://example.com/a"));
        assert!(decision
            .refusal()
            .is_some_and(|why| why.contains("not been read")));
        assert!(!gate.knows(&url("https://example.com/a")));
    }

    #[test]
    fn a_missing_robots_allows_everything() {
        let mut gate = Politeness::new();
        gate.learn(&url("https://example.com/robots.txt"), 404, "");
        assert!(gate.check(&url("https://example.com/anything")).is_go());
    }

    /// A 403 on robots.txt is a site deliberately withholding its rules. That
    /// is not the same as having none, and guessing "allowed" would be reading
    /// a closed door as an invitation.
    #[test]
    fn rules_we_are_forbidden_to_read_forbid_everything() {
        for status in [401, 403, 500, 0] {
            let mut gate = Politeness::new();
            gate.learn(&url("https://example.com/robots.txt"), status, "");
            let decision = gate.check(&url("https://example.com/a"));
            assert!(
                decision.refusal().is_some(),
                "status {status} should refuse, got {decision:?}"
            );
        }
    }

    #[test]
    fn a_disallowed_path_is_refused_and_a_permitted_one_is_not() {
        let mut gate = Politeness::new();
        gate.learn(
            &url("https://example.com/robots.txt"),
            200,
            "User-agent: *\nDisallow: /private\n",
        );
        assert!(gate
            .check(&url("https://example.com/private/x"))
            .refusal()
            .is_some_and(|why| why.contains("robots.txt")));
        assert!(gate.check(&url("https://example.com/public")).is_go());
    }

    /// The first request to a host goes immediately; the second waits.
    #[test]
    fn a_host_is_not_asked_twice_in_a_row_without_a_gap() {
        let mut gate = Politeness::new();
        gate.learn(&url("https://example.com/robots.txt"), 404, "");
        assert!(gate.check(&url("https://example.com/a")).is_go());
        gate.record(&url("https://example.com/a"));
        match gate.check(&url("https://example.com/b")) {
            Decision::Wait(gap) => assert!(gap <= DEFAULT_DELAY && gap > Duration::ZERO),
            other => panic!("expected a wait, got {other:?}"),
        }
    }

    /// Two schemes are two rule sets but one machine. Limiting per origin
    /// would let a crawler double its rate by alternating them.
    #[test]
    fn rate_limiting_follows_the_host_across_schemes() {
        let mut gate = Politeness::new();
        gate.learn(&url("https://example.com/robots.txt"), 404, "");
        gate.learn(&url("http://example.com/robots.txt"), 404, "");
        gate.record(&url("https://example.com/a"));
        assert!(
            matches!(gate.check(&url("http://example.com/b")), Decision::Wait(_)),
            "the other scheme reached the same server without waiting"
        );
    }

    /// A site may always ask us to slow down…
    #[test]
    fn a_site_can_ask_for_a_longer_gap() {
        let mut gate = Politeness::new();
        gate.learn(
            &url("https://example.com/robots.txt"),
            200,
            "User-agent: *\nCrawl-delay: 5\n",
        );
        assert_eq!(
            gate.delay_for(&url("https://example.com/a")),
            Duration::from_secs(5)
        );
    }

    /// …and never to speed up.
    #[test]
    fn a_site_cannot_ask_for_a_shorter_gap_than_our_floor() {
        let mut gate = Politeness::new();
        gate.learn(
            &url("https://example.com/robots.txt"),
            200,
            "User-agent: *\nCrawl-delay: 0\n",
        );
        assert_eq!(gate.delay_for(&url("https://example.com/a")), DEFAULT_DELAY);
    }

    /// An absurd delay is a refusal wearing a number. Pretending we will wait
    /// an hour is worse than admitting we will not.
    #[test]
    fn an_absurd_crawl_delay_is_read_as_a_refusal() {
        let mut gate = Politeness::new();
        gate.learn(
            &url("https://example.com/robots.txt"),
            200,
            "User-agent: *\nCrawl-delay: 3600\n",
        );
        assert!(gate
            .check(&url("https://example.com/a"))
            .refusal()
            .is_some_and(|why| why.contains("not to be crawled")));
    }

    #[test]
    fn a_back_off_holds_the_whole_host() {
        let mut gate = Politeness::new();
        gate.learn(&url("https://example.com/robots.txt"), 404, "");
        gate.back_off(&url("https://example.com/a"), Some(Duration::from_secs(5)));
        match gate.check(&url("https://example.com/completely/other")) {
            Decision::Wait(gap) => assert!(gap > Duration::from_secs(3)),
            other => panic!("expected a wait, got {other:?}"),
        }
    }

    /// Two refusals in a row must not let the shorter one undo the longer.
    #[test]
    fn a_second_back_off_never_shortens_the_first() {
        let mut gate = Politeness::new();
        gate.learn(&url("https://example.com/robots.txt"), 404, "");
        gate.back_off(&url("https://example.com/a"), Some(Duration::from_secs(30)));
        gate.back_off(&url("https://example.com/a"), Some(Duration::from_secs(1)));
        match gate.check(&url("https://example.com/a")) {
            Decision::Wait(gap) => assert!(gap > Duration::from_secs(20), "{gap:?}"),
            other => panic!("expected a long wait, got {other:?}"),
        }
    }

    /// Rules are per origin, so one host's block does not silence another.
    #[test]
    fn one_hosts_rules_do_not_bind_another() {
        let mut gate = Politeness::new();
        gate.learn(
            &url("https://a.com/robots.txt"),
            200,
            "User-agent: *\nDisallow: /\n",
        );
        gate.learn(&url("https://b.com/robots.txt"), 404, "");
        assert!(gate.check(&url("https://a.com/x")).refusal().is_some());
        assert!(gate.check(&url("https://b.com/x")).is_go());
    }
}
