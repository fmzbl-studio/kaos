//! HTML to readable text, and the links out of it.
//!
//! Not a DOM. A tolerant scanner that walks the markup once and keeps the three
//! things a reader wants: the title, the prose, and where the page points. Real
//! HTML is malformed far more often than not, so nothing here fails on bad
//! input — it only ever produces less.
//!
//! # What is thrown away, and why
//!
//! `<script>` and `<style>` contents are dropped entirely: they are not prose,
//! and a page's JavaScript is frequently larger than its text, so leaving it in
//! means an agent's context filling with minified code. `<nav>`, `<header>`,
//! `<footer>` and `<aside>` are dropped too — the same navigation chrome on
//! every page of a site is noise that makes every document look alike, which is
//! exactly what ruins a search index built from them.
//!
//! # Block structure is preserved as blank lines
//!
//! A paragraph boundary is information. Flattening a document to one run of
//! words costs an agent the ability to quote a paragraph, and costs an indexer
//! the ability to snippet one.

use crate::url::Url;

/// Everything read out of one page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    /// `<title>`, trimmed. Empty when the page has none.
    pub title: String,
    /// The prose, with block structure kept as blank lines.
    pub text: String,
    /// Absolute links, in document order, deduplicated.
    pub links: Vec<Url>,
    /// Whether the page asked not to be indexed.
    pub noindex: bool,
    /// Whether the page asked that its links not be followed.
    pub nofollow: bool,
    /// `<link rel="canonical">`, resolved, when the page names one.
    pub canonical: Option<Url>,
    /// `<meta name="description">`, when present. A hand-written summary beats
    /// a machine-cut one, so an indexer prefers this for a snippet.
    pub description: String,
}

impl Page {
    /// Roughly how much prose there is, in words.
    #[must_use]
    pub fn word_count(&self) -> usize {
        self.text.split_whitespace().count()
    }

    /// Whether this looks like a shell whose content JavaScript would fill in.
    ///
    /// The signal that decides whether a page is worth re-fetching through the
    /// browser. Deliberately conservative — rendering is expensive and slow, so
    /// this must not fire on a page that is merely short. A document with a
    /// handful of words but several script tags is the shape of an unrendered
    /// single-page application; a short page with no scripts is just short.
    #[must_use]
    pub fn looks_unrendered(&self, script_count: usize) -> bool {
        self.word_count() < 40 && script_count >= 2
    }
}

/// Tags whose *contents* are not prose and are dropped wholesale.
const OPAQUE: &[&str] = &["script", "style", "noscript", "template", "svg", "canvas"];

/// Tags that are site chrome rather than the document.
const CHROME: &[&str] = &["nav", "header", "footer", "aside"];

/// Tags that end a block, so the text keeps its paragraph structure.
const BLOCK: &[&str] = &[
    "p",
    "div",
    "br",
    "li",
    "tr",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "section",
    "article",
    "blockquote",
    "pre",
    "table",
    "ul",
    "ol",
    "dl",
    "dd",
    "dt",
    "hr",
    "figure",
    "main",
];

/// Read one page.
///
/// `base` is the URL it was fetched from, used to resolve relative links.
#[must_use]
pub fn parse(source: &str, base: &Url) -> Page {
    let mut page = Page::default();
    let mut text = String::with_capacity(source.len() / 4);
    let mut seen: Vec<Url> = Vec::new();
    // How deep inside chrome we are. Nested `<nav>` inside `<footer>` must not
    // let the closing tag of the inner one turn prose back on.
    let mut chrome_depth = 0usize;
    let mut script_count = 0usize;

    let bytes = source.as_bytes();
    let mut at = 0usize;
    while at < bytes.len() {
        let Some(open) = source[at..].find('<').map(|found| at + found) else {
            if chrome_depth == 0 {
                push_text(&mut text, &source[at..]);
            }
            break;
        };
        if open > at && chrome_depth == 0 {
            push_text(&mut text, &source[at..open]);
        }

        // A comment, which may legally contain `>`.
        if source[open..].starts_with("<!--") {
            at = source[open..]
                .find("-->")
                .map_or(source.len(), |found| open + found + 3);
            continue;
        }

        let Some(close) = source[open..].find('>').map(|found| open + found) else {
            break;
        };
        let raw = &source[open + 1..close];
        at = close + 1;

        let closing = raw.starts_with('/');
        let name = tag_name(raw);
        if name.is_empty() {
            continue;
        }

        if OPAQUE.contains(&name.as_str()) {
            if name == "script" {
                script_count += 1;
            }
            if !closing && !raw.ends_with('/') {
                // Skip to the matching close, so the contents never become text.
                let end = format!("</{name}");
                at = source[at..]
                    .to_ascii_lowercase()
                    .find(&end)
                    .map_or(source.len(), |found| at + found);
            }
            continue;
        }

        if CHROME.contains(&name.as_str()) {
            if closing {
                chrome_depth = chrome_depth.saturating_sub(1);
            } else if !raw.ends_with('/') {
                chrome_depth += 1;
            }
            continue;
        }

        if BLOCK.contains(&name.as_str()) {
            end_block(&mut text);
        }

        if closing {
            continue;
        }

        match name.as_str() {
            "title" => {
                if let Some(end) = source[at..].to_ascii_lowercase().find("</title") {
                    if page.title.is_empty() {
                        page.title = decode(source[at..at + end].trim());
                    }
                    at += end;
                }
            }
            "a" => {
                // Links are collected even inside chrome: a navigation menu is
                // poor prose and perfectly good structure for a crawler.
                if let Some(href) = attribute(raw, "href") {
                    if let Some(url) = base.join(&decode(&href)) {
                        if !seen.contains(&url) {
                            seen.push(url);
                        }
                    }
                }
            }
            "meta" => read_meta(raw, &mut page),
            "link" => {
                if attribute(raw, "rel").is_some_and(|rel| rel.eq_ignore_ascii_case("canonical")) {
                    page.canonical =
                        attribute(raw, "href").and_then(|href| base.join(&decode(&href)));
                }
            }
            // An image's alt text is the only description of it that exists,
            // and on a page that is mostly images it is the only text at all.
            "img" => {
                if let Some(alt) = attribute(raw, "alt") {
                    let alt = decode(&alt);
                    if !alt.trim().is_empty() {
                        push_text(&mut text, &format!(" {alt} "));
                    }
                }
            }
            _ => {}
        }
    }

    page.links = seen;
    page.text = tidy(&text);
    let _ = script_count;
    page
}

/// How many `<script>` tags a source contains, for [`Page::looks_unrendered`].
#[must_use]
pub fn script_count(source: &str) -> usize {
    source.to_ascii_lowercase().matches("<script").count()
}

/// Read the `<meta>` tags that change how a page may be used.
fn read_meta(raw: &str, page: &mut Page) {
    let name = attribute(raw, "name")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let content = attribute(raw, "content").unwrap_or_default();
    match name.as_str() {
        // `robots` binds every crawler; a bare product token binds only us.
        "robots" | AGENT_META => {
            let content = content.to_ascii_lowercase();
            for directive in content.split(',') {
                match directive.trim() {
                    "noindex" | "none" => page.noindex = true,
                    "nofollow" => page.nofollow = true,
                    _ => {}
                }
            }
            if content.trim() == "none" {
                page.nofollow = true;
            }
        }
        "description" => {
            if page.description.is_empty() {
                page.description = decode(&content);
            }
        }
        _ => {}
    }
}

/// The `<meta name>` a site would use to address this crate specifically.
const AGENT_META: &str = crate::robots::AGENT;

/// The lowercased tag name from a raw tag body.
fn tag_name(raw: &str) -> String {
    raw.trim_start_matches('/')
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase()
}

/// One attribute's value, quoted or bare.
fn attribute(raw: &str, name: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    let mut from = 0usize;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        // Must be preceded by whitespace, or `href` would match `data-href`.
        if at > 0 && !lower.as_bytes()[at - 1].is_ascii_whitespace() {
            continue;
        }
        let rest = raw[at + name.len()..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        let value = match rest.chars().next() {
            Some(quote @ ('"' | '\'')) => rest[1..]
                .find(quote)
                .map(|end| rest[1..1 + end].to_string())?,
            _ => rest
                .chars()
                .take_while(|c| !c.is_ascii_whitespace() && *c != '>')
                .collect(),
        };
        return Some(value);
    }
    None
}

/// Append text, collapsing runs of whitespace as we go.
fn push_text(out: &mut String, raw: &str) {
    for character in decode(raw).chars() {
        if character.is_whitespace() {
            if !out.ends_with(' ') && !out.ends_with('\n') && !out.is_empty() {
                out.push(' ');
            }
        } else {
            out.push(character);
        }
    }
}

/// Close the current block, without stacking blank lines.
fn end_block(out: &mut String) {
    while out.ends_with(' ') {
        out.pop();
    }
    if !out.is_empty() && !out.ends_with("\n\n") {
        out.push('\n');
        if !out.ends_with("\n\n") {
            out.push('\n');
        }
    }
}

/// Final pass: trim, and never more than one blank line.
fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blanks = 0usize;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            blanks += 1;
            continue;
        }
        if blanks > 0 && !out.is_empty() {
            out.push_str("\n\n");
        }
        blanks = 0;
        out.push_str(line);
    }
    out
}

/// Decode the entities that actually appear in prose.
///
/// Named entities beyond these five are rare enough in body text that a table
/// of them would be more code than value; numeric forms cover the rest.
fn decode(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let window = &tail.as_bytes()[..tail.len().min(12)];
        let Some(end) = window.iter().position(|&byte| byte == b';') else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let entity = &tail[1..end];
        let decoded = match entity.to_ascii_lowercase().as_str() {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            other => other
                .strip_prefix('#')
                .and_then(|number| match number.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => number.parse().ok(),
                })
                .and_then(char::from_u32),
        };
        match decoded {
            Some(character) => out.push(character),
            None => out.push_str(&tail[..=end]),
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://example.com/docs/page.html").expect("parses")
    }

    #[test]
    fn the_title_and_prose_come_out() {
        let page = parse(
            "<html><head><title>  Hello &amp; Goodbye </title></head><body><p>First.</p><p>Second.</p></body></html>",
            &base(),
        );
        assert_eq!(page.title, "Hello & Goodbye");
        assert_eq!(page.text, "First.\n\nSecond.");
    }

    /// A page's JavaScript is often larger than its prose. Leaving it in fills
    /// an agent's context with minified code.
    #[test]
    fn script_and_style_contents_never_become_text() {
        let page = parse(
            "<body><script>var x = 'NOTPROSE';</script><style>.a{color:red}</style><p>Real.</p></body>",
            &base(),
        );
        assert_eq!(page.text, "Real.");
        assert!(!page.text.contains("NOTPROSE"));
        assert!(!page.text.contains("color"));
    }

    /// The same menu on every page makes every document look alike, which is
    /// what ruins an index built from them.
    #[test]
    fn site_chrome_is_dropped_but_its_links_are_kept() {
        let page = parse(
            "<body><nav><a href='/home'>Home</a> MENUTEXT</nav><p>Body.</p><footer>FOOTERTEXT</footer></body>",
            &base(),
        );
        assert_eq!(page.text, "Body.");
        assert!(!page.text.contains("MENUTEXT"));
        assert!(!page.text.contains("FOOTERTEXT"));
        // Still worth following.
        assert_eq!(page.links.len(), 1);
        assert_eq!(page.links[0].to_string(), "https://example.com/home");
    }

    /// Nested chrome must not turn prose back on when the inner tag closes.
    #[test]
    fn nested_chrome_does_not_leak_prose() {
        let page = parse(
            "<body><footer><nav>A</nav>STILLCHROME</footer><p>Body.</p></body>",
            &base(),
        );
        assert!(!page.text.contains("STILLCHROME"));
        assert_eq!(page.text, "Body.");
    }

    #[test]
    fn links_resolve_against_the_page_and_deduplicate() {
        let page = parse(
            "<a href='next.html'>a</a><a href='/top'>b</a><a href='next.html'>dup</a><a href='mailto:x@y.z'>no</a>",
            &base(),
        );
        let found: Vec<String> = page.links.iter().map(ToString::to_string).collect();
        assert_eq!(
            found,
            vec![
                "https://example.com/docs/next.html".to_string(),
                "https://example.com/top".to_string()
            ]
        );
    }

    /// The page's own opinion about being indexed is binding, and it is the
    /// only place some sites state it.
    #[test]
    fn meta_robots_is_read() {
        let page = parse("<meta name='robots' content='noindex, nofollow'>", &base());
        assert!(page.noindex);
        assert!(page.nofollow);

        let none = parse("<meta name=robots content=none>", &base());
        assert!(none.noindex);
        assert!(none.nofollow);

        let ok = parse("<meta name='robots' content='index,follow'>", &base());
        assert!(!ok.noindex);
        assert!(!ok.nofollow);
    }

    #[test]
    fn canonical_and_description_are_captured() {
        let page = parse(
            "<link rel='canonical' href='/docs/real.html'><meta name='description' content='A summary.'>",
            &base(),
        );
        assert_eq!(
            page.canonical.map(|url| url.to_string()),
            Some("https://example.com/docs/real.html".to_string())
        );
        assert_eq!(page.description, "A summary.");
    }

    /// `href` must not match `data-href`, or a page's data attributes become
    /// links it never had.
    #[test]
    fn a_prefixed_attribute_is_not_the_attribute() {
        let page = parse("<a data-href='/wrong' href='/right'>x</a>", &base());
        assert_eq!(page.links.len(), 1);
        assert_eq!(page.links[0].to_string(), "https://example.com/right");
    }

    #[test]
    fn unquoted_and_single_quoted_attributes_both_work() {
        let page = parse("<a href=/bare>x</a><a href='/single'>y</a>", &base());
        let found: Vec<String> = page.links.iter().map(ToString::to_string).collect();
        assert_eq!(
            found,
            vec!["https://example.com/bare", "https://example.com/single"]
        );
    }

    #[test]
    fn entities_decode_including_numeric_forms() {
        let page = parse(
            "<p>a &lt; b &amp;&amp; c &#65; &#x42; &nbsp;end</p>",
            &base(),
        );
        assert!(page.text.contains("a < b && c A B"), "{}", page.text);
    }

    /// Real HTML is malformed constantly. Nothing here may panic on it.
    #[test]
    fn malformed_markup_produces_less_rather_than_failing() {
        for bad in [
            "<p>unclosed",
            "<<>>",
            "<a href=>x</a>",
            "<!-- unterminated comment",
            "<script>never closed",
            "",
            "plain text with no tags at all",
        ] {
            let _ = parse(bad, &base());
        }
        assert_eq!(parse("plain text", &base()).text, "plain text");
    }

    /// Comments can contain `>`, so they must be skipped as a unit.
    #[test]
    fn a_comment_containing_a_bracket_is_skipped_whole() {
        let page = parse("<p>before</p><!-- a > b --><p>after</p>", &base());
        assert_eq!(page.text, "before\n\nafter");
    }

    /// Alt text is the only description of an image that exists, and on an
    /// image-heavy page it is the only text at all.
    #[test]
    fn image_alt_text_is_kept() {
        let page = parse("<p><img src='x.png' alt='A diagram'> caption</p>", &base());
        assert!(page.text.contains("A diagram"), "{}", page.text);
    }

    /// Conservative on purpose: rendering is slow, so a short page with no
    /// scripts must not trigger it.
    #[test]
    fn an_empty_shell_is_distinguished_from_a_merely_short_page() {
        let shell = parse(
            "<body><div id=root></div><script src=a.js></script><script src=b.js></script></body>",
            &base(),
        );
        assert!(shell.looks_unrendered(script_count(
            "<script src=a.js></script><script src=b.js></script>"
        )));

        let short = parse("<body><p>Short but real.</p></body>", &base());
        assert!(!short.looks_unrendered(0));

        let long: String = std::iter::repeat_n("word ", 100).collect();
        let full = parse(
            &format!("<body><p>{long}</p><script></script><script></script></body>"),
            &base(),
        );
        assert!(!full.looks_unrendered(2));
    }

    #[test]
    fn blank_lines_never_stack() {
        let page = parse(
            "<div></div><div></div><p>a</p><div></div><div></div><p>b</p>",
            &base(),
        );
        assert_eq!(page.text, "a\n\nb");
        assert!(!page.text.contains("\n\n\n"));
    }

    #[test]
    fn an_entity_near_a_multibyte_character_decodes() {
        assert_eq!(decode("&#x27;s 289\u{2013}173"), "'s 289\u{2013}173");
    }
}
