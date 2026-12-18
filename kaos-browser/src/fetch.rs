//! The HTTP tier: one request, through the system `curl`.
//!
//! `std` has no TLS and this crate has no dependencies, so the socket belongs
//! to `curl` — the same shell-out the rest of Kaos uses to reach `claude` and
//! `ollama`. Everything above it is here.
//!
//! # What is passed, and what is refused
//!
//! Every flag below is a policy decision rather than a tuning knob:
//!
//! - `--max-filesize` and a byte cap on the read, because a fetch is a reading
//!   tool and a page that does not fit in a prompt does not fit in this;
//! - `--max-time`, because a hung request blocks the agent loop and a stalled
//!   run looks identical to a working one;
//! - `--location` with `--max-redirs`, because redirect chains are ordinary and
//!   redirect LOOPS are ordinary too;
//! - `--proto =http,https`, so a redirect cannot walk the fetch onto `file:`
//!   and read the disk. `Url` refuses those schemes going in; this refuses them
//!   coming back, because the redirect target is chosen by the server;
//! - `--no-netrc` and no cookie jar, because this crate is always an anonymous
//!   visitor and a machine that happens to have credentials lying about must
//!   not have them attached;
//! - `--compressed`, which is politeness toward the server's bandwidth.
//!
//! What is NOT passed: any header that would make this look like somebody's
//! browser. See [`crate::USER_AGENT`].

use std::process::{Command, Stdio};
use std::time::Duration;

use crate::url::Url;

/// How long a single request may take.
pub const TIMEOUT: Duration = Duration::from_secs(20);

/// How long to wait for the connection itself.
///
/// Separate from the whole-request budget: a host that is not answering at all
/// should fail fast, while a slow page that is genuinely streaming deserves the
/// longer allowance.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

/// The largest body that will be read into memory.
pub const MAX_BYTES: usize = 2 * 1024 * 1024;

/// How many redirects to follow before calling it a loop.
pub const MAX_REDIRECTS: u32 = 5;

/// One response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    /// The URL that actually answered, after redirects.
    pub url: Url,
    pub status: u16,
    /// Lowercased header names, values as sent.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Response {
    /// One header, by lowercase name.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The media type, without parameters.
    #[must_use]
    pub fn content_type(&self) -> &str {
        self.header("content-type")
            .map_or("", |value| value.split(';').next().unwrap_or("").trim())
    }

    /// Whether the body is markup this crate can extract text from.
    #[must_use]
    pub fn is_html(&self) -> bool {
        matches!(
            self.content_type(),
            "text/html" | "application/xhtml+xml" | ""
        )
    }

    /// Whether the body is plain text of some kind worth keeping.
    #[must_use]
    pub fn is_text(&self) -> bool {
        let kind = self.content_type();
        kind.is_empty() || kind.starts_with("text/") || kind.ends_with("+xml") || {
            matches!(
                kind,
                "application/json" | "application/xml" | "application/javascript"
            )
        }
    }

    /// Whether the server asked us to come back later, and after how long.
    ///
    /// `429` and `503` are the two that mean "you are asking too fast" or "not
    /// now". Honouring `Retry-After` is the difference between a polite client
    /// and one that hammers a struggling server.
    #[must_use]
    pub fn retry_after(&self) -> Option<Duration> {
        if !matches!(self.status, 429 | 503) {
            return None;
        }
        let raw = self.header("retry-after")?.trim();
        // Only the delta-seconds form. The HTTP-date form exists but needs a
        // date parser, and a server that sends it gets the default backoff —
        // which is the conservative direction to be wrong in.
        raw.parse::<u64>().ok().map(Duration::from_secs)
    }

    /// Whether this response says the document may not be indexed.
    ///
    /// The header form of `<meta name="robots">`. Checked here rather than in
    /// the extractor because a `204` or a PDF can carry it too, and those never
    /// reach the HTML parser.
    #[must_use]
    pub fn noindex(&self) -> bool {
        self.header("x-robots-tag").is_some_and(|value| {
            value
                .to_ascii_lowercase()
                .split(',')
                .any(|directive| directive.trim() == "noindex" || directive.trim() == "none")
        })
    }
}

/// Why a request could not be answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchError(pub String);

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FetchError {}

/// How one request should be made.
#[derive(Clone, Debug)]
pub struct Request {
    pub url: Url,
    pub timeout: Duration,
    pub max_bytes: usize,
    /// Ask only for the headers. Used to check type and size before spending
    /// the bandwidth on a body.
    pub head_only: bool,
}

impl Request {
    /// A plain GET with the standard limits.
    #[must_use]
    pub fn get(url: Url) -> Self {
        Self {
            url,
            timeout: TIMEOUT,
            max_bytes: MAX_BYTES,
            head_only: false,
        }
    }

    /// Headers only.
    #[must_use]
    pub fn head(url: Url) -> Self {
        Self {
            head_only: true,
            ..Self::get(url)
        }
    }

    /// The exact `curl` invocation. Separated from running it so the policy is
    /// testable without a network.
    #[must_use]
    pub fn args(&self) -> Vec<String> {
        let mut args: Vec<String> = vec![
            // Never interactive, never a progress bar on stdout.
            "--silent".into(),
            "--show-error".into(),
            // Follow redirects, but not forever.
            "--location".into(),
            "--max-redirs".into(),
            MAX_REDIRECTS.to_string(),
            // A redirect target is chosen by the server, so the scheme has to
            // be constrained here as well as at parse time.
            "--proto".into(),
            "=http,https".into(),
            "--proto-redir".into(),
            "=http,https".into(),
            // Anonymous, always. Whatever this machine has configured is not
            // this crate's to send.
            "--no-netrc".into(),
            "--disable".into(),
            "--compressed".into(),
            "--connect-timeout".into(),
            CONNECT_TIMEOUT.as_secs().to_string(),
            "--max-time".into(),
            self.timeout.as_secs().to_string(),
            "--max-filesize".into(),
            self.max_bytes.to_string(),
            "--user-agent".into(),
            crate::USER_AGENT.to_string(),
            // The URL that finally answered, so redirects are visible to the
            // caller rather than silently rewriting what it asked for.
            "--write-out".into(),
            "%{url_effective}".into(),
            "--dump-header".into(),
            "-".into(),
        ];
        if self.head_only {
            args.push("--head".into());
        }
        args.push("--".into());
        args.push(self.url.to_string());
        args
    }

    /// Perform the request.
    ///
    /// # Errors
    ///
    /// When `curl` is missing, the request failed at the transport level, or
    /// the response was larger than the cap.
    pub fn send(&self) -> Result<Response, FetchError> {
        let output = Command::new("curl")
            .args(self.args())
            .stdin(Stdio::null())
            .output()
            .map_err(|error| {
                FetchError(format!(
                    "could not run curl (the web tools need it on PATH): {error}"
                ))
            })?;

        if !output.status.success() {
            let reason = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let reason = if reason.is_empty() {
                format!("curl exited with {}", output.status)
            } else {
                reason
            };
            return Err(FetchError(format!("{}: {reason}", self.url)));
        }

        // Body may be any bytes; replace what is not UTF-8 rather than failing.
        // A page with one bad byte is still a page worth reading.
        let combined = String::from_utf8_lossy(&output.stdout).into_owned();
        parse_response(&self.url, &combined)
    }
}

/// Split curl's combined header/body/write-out stream into a response.
fn parse_response(requested: &Url, combined: &str) -> Result<Response, FetchError> {
    // `--write-out` is appended after the body, and we asked for exactly the
    // effective URL with no separator, so it is peeled from the end first.
    let (rest, effective) = match combined.rfind("http") {
        Some(at) if Url::parse(combined[at..].trim()).is_some() => {
            (&combined[..at], combined[at..].trim().to_string())
        }
        _ => (combined, requested.to_string()),
    };
    let url = Url::parse(&effective).unwrap_or_else(|| requested.clone());

    // With `--location`, one header block per hop. The last one is the page's.
    let headers_end = rest.rfind("\r\n\r\n").or_else(|| rest.rfind("\n\n"));
    let (header_text, body) = match headers_end {
        Some(at) => {
            let skip = if rest[at..].starts_with("\r\n\r\n") {
                4
            } else {
                2
            };
            (&rest[..at], &rest[at + skip..])
        }
        None => (rest, ""),
    };
    let last_block = header_text
        .rfind("\r\nHTTP/")
        .or_else(|| header_text.rfind("\nHTTP/"))
        .map_or(header_text, |at| &header_text[at + 1..]);

    let mut status = 0u16;
    let mut headers = Vec::new();
    for line in last_block.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("HTTP/") {
            status = rest
                .split_whitespace()
                .nth(1)
                .and_then(|code| code.parse().ok())
                .unwrap_or(0);
            // A new status line means a new hop: everything before it belonged
            // to a redirect and is not this page's.
            headers.clear();
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }

    if status == 0 {
        return Err(FetchError(format!("{requested}: no HTTP status in reply")));
    }

    Ok(Response {
        url,
        status,
        headers,
        body: body.to_string(),
    })
}

/// Whether `curl` is available at all.
#[must_use]
pub fn available() -> bool {
    Command::new("curl")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(raw: &str) -> Url {
        Url::parse(raw).expect("parses")
    }

    /// Every limit that keeps a fetch from becoming a download, a hang, or a
    /// loop is actually passed. These are policy, and a policy that is not on
    /// the command line is not in force.
    #[test]
    fn every_limit_is_actually_passed_to_curl() {
        let args = Request::get(url("https://example.com/")).args();
        let joined = args.join(" ");
        assert!(joined.contains("--max-time 20"), "{joined}");
        assert!(joined.contains("--connect-timeout 8"), "{joined}");
        assert!(
            joined.contains(&format!("--max-filesize {MAX_BYTES}")),
            "{joined}"
        );
        assert!(joined.contains("--max-redirs 5"), "{joined}");
    }

    /// A redirect target is the server's choice, so the scheme must be pinned
    /// on the way back as well as on the way out. Without `--proto-redir` a
    /// page could redirect a fetch onto `file:///etc/passwd`.
    #[test]
    fn a_redirect_cannot_walk_the_fetch_off_http() {
        let joined = Request::get(url("https://example.com/")).args().join(" ");
        assert!(joined.contains("--proto =http,https"), "{joined}");
        assert!(joined.contains("--proto-redir =http,https"), "{joined}");
    }

    /// This crate is always an anonymous visitor. Whatever credentials the
    /// machine has configured are not its to send.
    #[test]
    fn nothing_authenticated_is_ever_attached() {
        let joined = Request::get(url("https://example.com/")).args().join(" ");
        assert!(joined.contains("--no-netrc"), "{joined}");
        assert!(joined.contains("--disable"), "{joined}");
        for forbidden in ["--cookie", "--user ", "--netrc", "--anyauth"] {
            assert!(!joined.contains(forbidden), "sent {forbidden}");
        }
    }

    /// It identifies itself honestly and does not borrow a browser's name.
    #[test]
    fn the_request_says_who_it_is() {
        let args = Request::get(url("https://example.com/")).args();
        let at = args.iter().position(|a| a == "--user-agent").expect("set");
        assert_eq!(args[at + 1], crate::USER_AGENT);
        assert!(!args[at + 1].contains("Mozilla"));
    }

    /// `--` before the URL, so a URL beginning with `-` cannot become a flag.
    #[test]
    fn the_url_cannot_be_read_as_an_option() {
        let args = Request::get(url("https://example.com/")).args();
        let last = args.len() - 1;
        assert_eq!(args[last - 1], "--");
        assert_eq!(args[last], "https://example.com/");
    }

    #[test]
    fn a_head_request_asks_only_for_headers() {
        assert!(Request::head(url("https://example.com/"))
            .args()
            .contains(&"--head".to_string()));
        assert!(!Request::get(url("https://example.com/"))
            .args()
            .contains(&"--head".to_string()));
    }

    /// With `--location` the stream holds one header block per hop, and the
    /// page's is the LAST. Taking the first would report the redirect's 301 and
    /// the redirect's headers as if they were the document's.
    #[test]
    fn a_redirect_chain_reports_the_final_hop() {
        let combined = concat!(
            "HTTP/1.1 301 Moved Permanently\r\n",
            "location: https://example.com/final\r\n",
            "content-type: text/plain\r\n",
            "\r\n",
            "HTTP/1.1 200 OK\r\n",
            "content-type: text/html; charset=utf-8\r\n",
            "\r\n",
            "<html>hello</html>",
            "https://example.com/final"
        );
        let response = parse_response(&url("https://example.com/start"), combined).expect("parses");
        assert_eq!(response.status, 200);
        assert_eq!(response.url.to_string(), "https://example.com/final");
        assert_eq!(response.content_type(), "text/html");
        assert!(response.is_html());
        assert_eq!(response.body, "<html>hello</html>");
        // The redirect's own header must not be attributed to the page.
        assert_eq!(response.header("location"), None);
    }

    #[test]
    fn a_simple_response_parses() {
        let combined = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/html\r\n",
            "X-Robots-Tag: noindex\r\n",
            "\r\n",
            "<h1>x</h1>",
            "https://example.com/a"
        );
        let response = parse_response(&url("https://example.com/a"), combined).expect("parses");
        assert_eq!(response.status, 200);
        assert_eq!(response.body, "<h1>x</h1>");
        // Header names fold so lookups do not depend on the server's casing.
        assert_eq!(response.header("content-type"), Some("text/html"));
        assert!(response.noindex());
    }

    /// `noindex` in the header applies to responses the HTML parser never
    /// sees, which is why it is checked here.
    #[test]
    fn the_header_form_of_noindex_is_honoured() {
        let make = |tag: &str| {
            parse_response(
                &url("https://example.com/a"),
                &format!("HTTP/1.1 200 OK\r\nx-robots-tag: {tag}\r\n\r\nbodyhttps://example.com/a"),
            )
            .expect("parses")
        };
        assert!(make("noindex").noindex());
        assert!(make("none").noindex());
        assert!(make("NoIndex, nofollow").noindex());
        assert!(!make("nofollow").noindex());
        assert!(!make("all").noindex());
    }

    /// Being told to come back later is only meaningful on the statuses that
    /// mean it.
    #[test]
    fn retry_after_is_read_only_where_it_applies() {
        let make = |status: u16, after: &str| Response {
            url: url("https://example.com/a"),
            status,
            headers: vec![("retry-after".into(), after.into())],
            body: String::new(),
        };
        assert_eq!(make(429, "30").retry_after(), Some(Duration::from_secs(30)));
        assert_eq!(make(503, "5").retry_after(), Some(Duration::from_secs(5)));
        assert_eq!(make(200, "30").retry_after(), None);
        // The HTTP-date form gets the caller's default backoff rather than a
        // wrong number.
        assert_eq!(
            make(429, "Wed, 21 Oct 2026 07:28:00 GMT").retry_after(),
            None
        );
    }

    #[test]
    fn a_reply_with_no_status_is_an_error_rather_than_an_empty_page() {
        assert!(parse_response(&url("https://example.com/a"), "nonsense").is_err());
    }

    /// The machine this is built on needs curl, and so does every machine that
    /// runs the web tools. Better to know here than at the first fetch.
    #[test]
    fn curl_is_present() {
        assert!(available(), "the web tools need curl on PATH");
    }
}
