//! URLs, parsed and normalised without a crate.
//!
//! Only what a reader of the public web needs: the two schemes that serve
//! documents, the host, the port, the path, the query. No userinfo — a URL that
//! carries credentials is one this crate refuses, because a fetch with a
//! password in it is not a fetch of the public web.
//!
//! # Why normalisation matters here
//!
//! A crawler that cannot tell `example.com/a` from `example.com/a/` visits both,
//! counts them as two pages, and indexes the same document twice. Worse, a
//! frontier that treats them as different never terminates on a site that links
//! both spellings. Normalisation is what makes "have I seen this?" answerable,
//! so it is done once, here, and every other module compares normalised forms.

use std::fmt;

/// The schemes this crate will fetch.
///
/// Two, and deliberately no more. `file:` would let a page's link reach the
/// disk; `ftp:`, `data:` and `javascript:` are either not documents or not
/// fetches. A link in any other scheme is dropped rather than refused loudly —
/// pages are full of `mailto:` and that is not an error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scheme {
    Http,
    Https,
}

impl Scheme {
    /// The scheme's name, without the separator.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
        }
    }

    /// The port used when a URL names none.
    #[must_use]
    pub const fn default_port(self) -> u16 {
        match self {
            Self::Http => 80,
            Self::Https => 443,
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "http" => Some(Self::Http),
            "https" => Some(Self::Https),
            _ => None,
        }
    }
}

/// One absolute URL, normalised.
#[derive(Clone, Debug, Eq, PartialEq, Hash, PartialOrd, Ord)]
pub struct Url {
    scheme: &'static str,
    host: String,
    port: u16,
    /// Always begins with `/`.
    path: String,
    /// Without the `?`. Empty when there is none.
    query: String,
}

impl Url {
    /// Parse an absolute URL, normalising as we go.
    ///
    /// Returns `None` for anything that is not an absolute `http`/`https` URL
    /// this crate is willing to fetch — including one carrying credentials.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        if raw.is_empty() {
            return None;
        }
        let (scheme, rest) = raw.split_once("://")?;
        let scheme = Scheme::parse(scheme)?;

        // The fragment never reaches the server, so it is dropped before
        // anything else looks at the URL. Two links differing only by `#` are
        // one page, and a frontier that kept both would fetch it twice.
        let rest = rest.split_once('#').map_or(rest, |(before, _)| before);
        let (authority, path_and_query) = match rest.find('/') {
            Some(at) => (&rest[..at], &rest[at..]),
            None => (rest, "/"),
        };

        // `user:password@host` is refused rather than stripped. Stripping would
        // silently turn a request the caller meant to authenticate into an
        // anonymous one, and this crate only ever makes anonymous ones — so the
        // honest answer is that it will not fetch this at all.
        if authority.contains('@') {
            return None;
        }

        let (host, port) = split_port(authority)?;
        if host.is_empty() || host.contains(char::is_whitespace) {
            return None;
        }
        let host = host.to_ascii_lowercase();
        let port = port.unwrap_or_else(|| scheme.default_port());

        let (path, query) = match path_and_query.split_once('?') {
            Some((path, query)) => (path, query),
            None => (path_and_query, ""),
        };
        let path = normalise_path(path);

        Some(Self {
            scheme: scheme.as_str(),
            host,
            port,
            path,
            query: query.to_string(),
        })
    }

    /// Resolve a link found on a page against the page it was found on.
    ///
    /// Handles the four spellings that actually appear in HTML: absolute,
    /// protocol-relative (`//host/path`), root-relative (`/path`), and
    /// document-relative (`path`, `../path`).
    #[must_use]
    pub fn join(&self, link: &str) -> Option<Self> {
        let link = link.trim();
        if link.is_empty() || link.starts_with('#') {
            return None;
        }
        // Absolute.
        if link.contains("://") {
            return Self::parse(link);
        }
        // Any other scheme — `mailto:`, `tel:`, `javascript:` — is not a
        // document and is dropped quietly.
        if let Some((prefix, _)) = link.split_once(':') {
            if !prefix.contains('/') && !prefix.is_empty() {
                return None;
            }
        }
        // Protocol-relative.
        if let Some(rest) = link.strip_prefix("//") {
            return Self::parse(&format!("{}://{rest}", self.scheme));
        }
        // Root-relative.
        if link.starts_with('/') {
            return Self::parse(&format!("{}{link}", self.origin()));
        }
        // Document-relative: resolved against the current directory.
        let directory = match self.path.rfind('/') {
            Some(at) => &self.path[..=at],
            None => "/",
        };
        Self::parse(&format!("{}{directory}{link}", self.origin()))
    }

    /// `scheme://host[:port]`, with the default port left off.
    #[must_use]
    pub fn origin(&self) -> String {
        if self.port == self.default_port() {
            format!("{}://{}", self.scheme, self.host)
        } else {
            format!("{}://{}:{}", self.scheme, self.host, self.port)
        }
    }

    /// The host, lowercased, without the port.
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The path, always starting with `/`.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The query, without the `?`.
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// The path and query together, which is what robots.txt matches against.
    #[must_use]
    pub fn path_and_query(&self) -> String {
        if self.query.is_empty() {
            self.path.clone()
        } else {
            format!("{}?{}", self.path, self.query)
        }
    }

    /// Where this host's robots.txt lives.
    #[must_use]
    pub fn robots(&self) -> Self {
        Self {
            scheme: self.scheme,
            host: self.host.clone(),
            port: self.port,
            path: "/robots.txt".to_string(),
            query: String::new(),
        }
    }

    /// Whether two URLs are served by the same origin.
    ///
    /// Used to keep a crawl inside the site it was pointed at. Scheme included:
    /// `http` and `https` on one host are one site to a person and two origins
    /// to everything else, and treating them as one is how a crawl doubles.
    #[must_use]
    pub fn same_origin(&self, other: &Self) -> bool {
        self.scheme == other.scheme && self.host == other.host && self.port == other.port
    }

    /// Whether this host is the same as another's, or a subdomain of it.
    #[must_use]
    pub fn same_site(&self, other: &Self) -> bool {
        self.host == other.host
            || self.host.ends_with(&format!(".{}", other.host))
            || other.host.ends_with(&format!(".{}", self.host))
    }

    const fn default_port(&self) -> u16 {
        if matches!(self.scheme.as_bytes(), b"https") {
            443
        } else {
            80
        }
    }
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.origin(), self.path)?;
        if !self.query.is_empty() {
            write!(f, "?{}", self.query)?;
        }
        Ok(())
    }
}

/// Split `host` or `host:port`, refusing a port that is not a number.
fn split_port(authority: &str) -> Option<(&str, Option<u16>)> {
    // An IPv6 literal is bracketed and full of colons, so the port is only the
    // part after the closing bracket.
    if let Some(end) = authority.rfind(']') {
        let (host, rest) = authority.split_at(end + 1);
        return match rest.strip_prefix(':') {
            Some(port) => Some((host, Some(port.parse().ok()?))),
            None if rest.is_empty() => Some((host, None)),
            None => None,
        };
    }
    match authority.rsplit_once(':') {
        Some((host, port)) => Some((host, Some(port.parse().ok()?))),
        None => Some((authority, None)),
    }
}

/// Resolve `.` and `..`, collapse repeated slashes, and guarantee a leading `/`.
///
/// `..` past the root is dropped rather than escaping — a path is not allowed
/// to climb above the origin it belongs to, and a server would not honour it
/// anyway.
fn normalise_path(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    let trailing = path.ends_with('/') || path.ends_with("/.") || path.ends_with("/..");
    let mut out = String::with_capacity(path.len().max(1));
    for part in &parts {
        out.push('/');
        out.push_str(part);
    }
    // A path that normalised away to nothing is the root, and a path that
    // arrived with a trailing slash keeps one. Two different reasons for the
    // same character, which is why this is one condition and not two blocks.
    if out.is_empty() || trailing {
        out.push('/');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(raw: &str) -> Url {
        Url::parse(raw).unwrap_or_else(|| panic!("{raw} should parse"))
    }

    /// The fragment is not sent to a server, so two links differing only by it
    /// are one page. A frontier that disagreed would fetch it twice.
    #[test]
    fn a_fragment_is_not_part_of_the_page() {
        assert_eq!(
            url("https://example.com/a#top"),
            url("https://example.com/a")
        );
        assert_eq!(
            url("https://example.com/a#top").to_string(),
            "https://example.com/a"
        );
    }

    /// The default port is not part of the identity, or every site would have
    /// two spellings.
    #[test]
    fn a_default_port_is_the_same_url_without_it() {
        assert_eq!(
            url("https://example.com:443/a"),
            url("https://example.com/a")
        );
        assert_eq!(url("http://example.com:80/a"), url("http://example.com/a"));
        assert_ne!(
            url("https://example.com:8443/a"),
            url("https://example.com/a")
        );
        assert_eq!(
            url("https://example.com:8443/a").to_string(),
            "https://example.com:8443/a"
        );
    }

    /// Hosts are case-insensitive; paths are not.
    #[test]
    fn the_host_folds_case_and_the_path_does_not() {
        assert_eq!(url("https://EXAMPLE.com/A"), url("https://example.com/A"));
        assert_ne!(url("https://example.com/A"), url("https://example.com/a"));
    }

    /// Dot segments are resolved so a link cannot describe the same page two
    /// ways, and `..` cannot climb above the origin.
    #[test]
    fn dot_segments_resolve_and_cannot_escape_the_origin() {
        assert_eq!(url("https://example.com/a/./b").path(), "/a/b");
        assert_eq!(url("https://example.com/a/../b").path(), "/b");
        assert_eq!(
            url("https://example.com/../../etc/passwd").path(),
            "/etc/passwd"
        );
        assert_eq!(url("https://example.com//a///b").path(), "/a/b");
    }

    /// A trailing slash is a different resource to a server, so it is kept.
    #[test]
    fn a_trailing_slash_is_preserved_because_servers_distinguish_it() {
        assert_eq!(url("https://example.com/a/").path(), "/a/");
        assert_eq!(url("https://example.com/a").path(), "/a");
        assert_ne!(url("https://example.com/a/"), url("https://example.com/a"));
        assert_eq!(url("https://example.com").path(), "/");
    }

    /// Credentials are refused outright. Stripping them would turn a request
    /// the caller meant to authenticate into a silent anonymous one.
    #[test]
    fn a_url_carrying_credentials_is_refused() {
        assert!(Url::parse("https://user:pass@example.com/a").is_none());
        assert!(Url::parse("https://user@example.com/a").is_none());
    }

    /// Only document schemes. `file:` especially — a page's link must never
    /// reach the local disk.
    #[test]
    fn only_http_and_https_are_fetchable() {
        assert!(Url::parse("https://example.com").is_some());
        assert!(Url::parse("http://example.com").is_some());
        for refused in [
            "file:///etc/passwd",
            "ftp://example.com",
            "javascript:alert(1)",
            "data:text/html,<h1>x",
        ] {
            assert!(Url::parse(refused).is_none(), "{refused} was accepted");
        }
    }

    /// The four link spellings that actually appear in HTML.
    #[test]
    fn links_resolve_the_way_a_browser_resolves_them() {
        let page = url("https://example.com/docs/guide/intro.html");
        assert_eq!(
            page.join("https://other.org/x").unwrap().to_string(),
            "https://other.org/x"
        );
        assert_eq!(
            page.join("//cdn.example.com/x").unwrap().to_string(),
            "https://cdn.example.com/x"
        );
        assert_eq!(
            page.join("/top").unwrap().to_string(),
            "https://example.com/top"
        );
        assert_eq!(
            page.join("next.html").unwrap().to_string(),
            "https://example.com/docs/guide/next.html"
        );
        assert_eq!(
            page.join("../api/index.html").unwrap().to_string(),
            "https://example.com/docs/api/index.html"
        );
    }

    /// Non-document links are dropped quietly — pages are full of them and
    /// they are not errors.
    #[test]
    fn non_document_links_are_dropped_rather_than_refused_loudly() {
        let page = url("https://example.com/a");
        for link in [
            "mailto:x@y.z",
            "tel:+1234",
            "javascript:void(0)",
            "#section",
        ] {
            assert!(page.join(link).is_none(), "{link} was followed");
        }
    }

    /// robots.txt is always at the origin root, whatever page we came from.
    #[test]
    fn robots_is_looked_for_at_the_origin_root() {
        assert_eq!(
            url("https://example.com/deep/page?x=1")
                .robots()
                .to_string(),
            "https://example.com/robots.txt"
        );
        assert_eq!(
            url("https://example.com:8443/a").robots().to_string(),
            "https://example.com:8443/robots.txt"
        );
    }

    /// Scheme is part of the origin: one host on http and https is two origins,
    /// and merging them is how a crawl doubles its work.
    #[test]
    fn origin_includes_the_scheme() {
        assert!(url("https://example.com/a").same_origin(&url("https://example.com/b")));
        assert!(!url("https://example.com/a").same_origin(&url("http://example.com/b")));
        assert!(!url("https://example.com/a").same_origin(&url("https://other.com/b")));
    }

    #[test]
    fn a_subdomain_is_the_same_site_but_not_the_same_origin() {
        let root = url("https://example.com/");
        let sub = url("https://docs.example.com/");
        assert!(root.same_site(&sub));
        assert!(!root.same_origin(&sub));
        assert!(!root.same_site(&url("https://notexample.com/")));
    }

    /// robots.txt matches against path AND query, so the two travel together.
    #[test]
    fn the_query_is_kept_for_matching_and_display() {
        let with = url("https://example.com/search?q=rust&p=2");
        assert_eq!(with.query(), "q=rust&p=2");
        assert_eq!(with.path_and_query(), "/search?q=rust&p=2");
        assert_eq!(with.to_string(), "https://example.com/search?q=rust&p=2");
        assert_eq!(url("https://example.com/a").path_and_query(), "/a");
    }

    #[test]
    fn rubbish_is_not_a_url() {
        for bad in ["", "   ", "example.com", "https://", "http://a b/c", "://x"] {
            assert!(Url::parse(bad).is_none(), "{bad:?} was accepted");
        }
    }
}
