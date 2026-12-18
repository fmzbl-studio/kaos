//! Abraxas writes Markdown for a rich chat; Telegram reads a small HTML
//! subset. This sets one as the other — headings, lists, task ticks, tables,
//! callouts, code — and lifts the picture fences out to be drawn.
//!
//! Every block is rendered on its own and is balanced on its own, so a long
//! answer can be cut between blocks without leaving a tag open.

use crate::draw::{self, Visual};

/// Telegram counts UTF-16 units against 4096; leave room for the tags a
/// split block adds.
pub const LIMIT: usize = 3800;

#[derive(Debug, PartialEq)]
pub enum Part {
    /// One message of balanced Telegram HTML.
    Text(String),
    Picture(Visual),
}

#[derive(Debug, PartialEq)]
enum Block {
    Html(String),
    /// A list item, kept tight with its neighbours.
    Item(String),
    Pre(String, String),
    Picture(Visual),
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() && !matches!(c, '\n' | '\t') => {}
            c => out.push(c),
        }
    }
    out
}

/// The text a reader would see: tags dropped, entities read. The fallback
/// when Telegram refuses a message's markup.
pub fn plain(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Inline Markdown: code spans, links, bold, italic, strike.
pub fn inline(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let find = |from: usize, pat: &[char]| -> Option<usize> {
        (from..chars.len().saturating_sub(pat.len() - 1))
            .find(|k| chars[*k..*k + pat.len()] == *pat)
    };
    let slice = |a: usize, b: usize| chars[a..b].iter().collect::<String>();
    let word = |k: usize| chars.get(k).is_some_and(|c| c.is_alphanumeric());
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() && "\\`*_~[]()#>!|-".contains(chars[i + 1]) {
            out.push_str(&escape(&chars[i + 1].to_string()));
            i += 2;
            continue;
        }
        if c == '`' {
            if let Some(end) = find(i + 1, &['`']) {
                out.push_str(&format!("<code>{}</code>", escape(&slice(i + 1, end))));
                i = end + 1;
                continue;
            }
        }
        if c == '[' {
            if let Some(close) = find(i + 1, &[']']) {
                if chars.get(close + 1) == Some(&'(') {
                    if let Some(end) = find(close + 2, &[')']) {
                        let url = slice(close + 2, end);
                        let label = inline(&slice(i + 1, close));
                        let safe = ["https://", "http://", "tg://", "mailto:"]
                            .iter()
                            .any(|p| url.starts_with(p))
                            && !url.contains(['"', '<', '>', ' ']);
                        if safe {
                            out.push_str(&format!("<a href=\"{}\">{label}</a>", escape(&url)));
                        } else {
                            out.push_str(&label);
                        }
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        let mut paired = false;
        for (pat, tag) in [
            (&['*', '*'][..], "b"),
            (&['_', '_'][..], "b"),
            (&['~', '~'][..], "s"),
        ] {
            if chars[i..].starts_with(pat) && !(pat[0] == '_' && word(i.wrapping_sub(1))) {
                if let Some(end) = find(i + 2, pat) {
                    if end > i + 2 && !chars[i + 2].is_whitespace() {
                        out.push_str(&format!("<{tag}>{}</{tag}>", inline(&slice(i + 2, end))));
                        i = end + 2;
                        paired = true;
                        break;
                    }
                }
            }
        }
        if paired {
            continue;
        }
        if (c == '*' || c == '_')
            && chars
                .get(i + 1)
                .is_some_and(|n| !n.is_whitespace() && *n != c)
            && !(c == '_' && word(i.wrapping_sub(1)))
        {
            let close = (i + 2..chars.len()).find(|k| {
                chars[*k] == c
                    && !chars[*k - 1].is_whitespace()
                    && chars.get(*k + 1) != Some(&c)
                    && !(c == '_' && word(*k + 1))
            });
            if let Some(end) = close {
                out.push_str(&format!("<i>{}</i>", inline(&slice(i + 1, end))));
                i = end + 1;
                continue;
            }
        }
        out.push_str(&escape(&c.to_string()));
        i += 1;
    }
    out
}

/// Inline markers removed, for monospaced cells where tags cannot go.
fn bare(text: &str) -> String {
    plain(&inline(text))
}

fn heading(line: &str) -> Option<&str> {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    (1..=6)
        .contains(&hashes)
        .then(|| &line[hashes..])
        .filter(|rest| rest.starts_with(' '))
        .map(str::trim)
}

fn rule(line: &str) -> bool {
    let t: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    t.len() >= 3
        && (t.chars().all(|c| c == '-')
            || t.chars().all(|c| c == '*')
            || t.chars().all(|c| c == '_'))
}

fn item(line: &str) -> Option<String> {
    let indent = line.len() - line.trim_start().len();
    let depth = indent / 2;
    let t = line.trim_start();
    let (marker, rest) = if let Some(rest) = t
        .strip_prefix("- ")
        .or_else(|| t.strip_prefix("* "))
        .or_else(|| t.strip_prefix("+ "))
    {
        (["•", "◦", "▪"][depth.min(2)].to_string(), rest)
    } else {
        let digits = t.chars().take_while(char::is_ascii_digit).count();
        if digits == 0 || digits > 3 {
            return None;
        }
        let rest = t[digits..]
            .strip_prefix(". ")
            .or_else(|| t[digits..].strip_prefix(") "))?;
        (format!("{}.", &t[..digits]), rest)
    };
    let (marker, rest) = if let Some(rest) = rest.strip_prefix("[ ] ") {
        ("☐".to_string(), rest)
    } else if let Some(rest) = rest
        .strip_prefix("[x] ")
        .or_else(|| rest.strip_prefix("[X] "))
    {
        ("☑".to_string(), rest)
    } else {
        (marker, rest)
    };
    Some(format!("{}{marker} {}", "   ".repeat(depth), inline(rest)))
}

fn cells(line: &str) -> Vec<String> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(|cell| bare(cell.trim()))
        .collect()
}

fn separator(line: &str) -> bool {
    let t = line.trim();
    t.starts_with('|') && t.contains('-') && t.chars().all(|c| "|-: ".contains(c))
}

/// A table as aligned monospace: Telegram has no table markup, and a phone
/// reads columns that line up.
fn table(rows: &[Vec<String>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut widths = vec![0usize; columns];
    for row in rows {
        for (k, cell) in row.iter().enumerate() {
            widths[k] = widths[k].max(cell.chars().count().min(28));
        }
    }
    let mut out = Vec::new();
    for (r, row) in rows.iter().enumerate() {
        let line = (0..columns)
            .map(|k| {
                let cell = row.get(k).map_or("", String::as_str);
                let cut: String = if cell.chars().count() > 28 {
                    format!("{}…", cell.chars().take(27).collect::<String>())
                } else {
                    cell.to_string()
                };
                format!("{cut:<w$}", w = widths[k])
            })
            .collect::<Vec<_>>()
            .join("  ");
        out.push(line.trim_end().to_string());
        if r == 0 && rows.len() > 1 {
            out.push(
                widths
                    .iter()
                    .map(|w| "─".repeat(*w))
                    .collect::<Vec<_>>()
                    .join("  "),
            );
        }
    }
    out.join("\n")
}

fn callout(lines: &[String]) -> String {
    let first = lines.first().map(String::as_str).unwrap_or_default().trim();
    let kinds = [
        ("[!NOTE]", "ℹ️ Note"),
        ("[!TIP]", "💡 Tip"),
        ("[!IMPORTANT]", "❗ Important"),
        ("[!WARNING]", "⚠️ Warning"),
        ("[!CAUTION]", "🛑 Caution"),
    ];
    let upper = first.to_uppercase();
    for (marker, label) in kinds {
        if let Some(rest) = upper.strip_prefix(marker) {
            let rest = &first[first.len() - rest.len()..];
            let mut body: Vec<String> = Vec::new();
            if !rest.trim().is_empty() {
                body.push(rest.trim().to_string());
            }
            body.extend(lines[1..].iter().cloned());
            return format!(
                "<blockquote><b>{label}</b>\n{}</blockquote>",
                body.iter()
                    .map(|l| inline(l))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
        }
    }
    format!(
        "<blockquote>{}</blockquote>",
        lines
            .iter()
            .map(|l| inline(l))
            .collect::<Vec<_>>()
            .join("\n")
    )
}

fn blocks(markdown: &str) -> Vec<Block> {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut out = Vec::new();
    let mut paragraph: Vec<String> = Vec::new();
    let flush = |paragraph: &mut Vec<String>, out: &mut Vec<Block>| {
        if !paragraph.is_empty() {
            out.push(Block::Html(
                paragraph
                    .iter()
                    .map(|l| inline(l))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ));
            paragraph.clear();
        }
    };
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let t = line.trim();
        if t.starts_with("```") || t.starts_with("~~~") {
            flush(&mut paragraph, &mut out);
            let fence = &t[..3];
            let lang = t[3..]
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_lowercase();
            let mut body = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with(fence) {
                body.push(lines[i]);
                i += 1;
            }
            i += 1; // the closing fence, or the end
            match draw::is_visual(&lang)
                .then(|| draw::fenced(&lang, &body))
                .flatten()
            {
                Some(visual) => out.push(Block::Picture(visual)),
                None => out.push(Block::Pre(lang, body.join("\n"))),
            }
            continue;
        }
        if t.is_empty() {
            flush(&mut paragraph, &mut out);
            i += 1;
            continue;
        }
        if t.starts_with('|') && lines.get(i + 1).is_some_and(|next| separator(next)) {
            flush(&mut paragraph, &mut out);
            let mut rows = vec![cells(t)];
            i += 2;
            while i < lines.len() && lines[i].trim().starts_with('|') {
                rows.push(cells(lines[i]));
                i += 1;
            }
            out.push(Block::Pre(String::new(), table(&rows)));
            continue;
        }
        if let Some(text) = heading(t) {
            flush(&mut paragraph, &mut out);
            out.push(Block::Html(format!("<b>{}</b>", inline(text))));
            i += 1;
            continue;
        }
        if rule(t) {
            flush(&mut paragraph, &mut out);
            out.push(Block::Html("──────────".into()));
            i += 1;
            continue;
        }
        if t.starts_with('>') {
            flush(&mut paragraph, &mut out);
            let mut quoted = Vec::new();
            while i < lines.len() && lines[i].trim_start().starts_with('>') {
                quoted.push(lines[i].trim_start()[1..].trim().to_string());
                i += 1;
            }
            out.push(Block::Html(callout(&quoted)));
            continue;
        }
        if let Some(text) = item(line) {
            flush(&mut paragraph, &mut out);
            out.push(Block::Item(text));
            i += 1;
            continue;
        }
        paragraph.push(t.to_string());
        i += 1;
    }
    flush(&mut paragraph, &mut out);
    out
}

fn pre(lang: &str, body: &str) -> String {
    let lang: String = lang
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    if lang.is_empty() {
        format!("<pre>{}</pre>", escape(body))
    } else {
        format!(
            "<pre><code class=\"language-{lang}\">{}</code></pre>",
            escape(body)
        )
    }
}

/// Split a long code body into several fenced pieces, on line boundaries.
fn split_pre(lang: &str, body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for line in body.lines() {
        let line: String = if units(&escape(line)) > LIMIT - 100 {
            line.chars().take(1500).collect()
        } else {
            line.to_string()
        };
        if !current.is_empty() && units(&escape(&current)) + units(&escape(&line)) + 64 > LIMIT {
            out.push(pre(lang, &current));
            current.clear();
        }
        if !current.is_empty() {
            current.push('\n');
        }
        current.push_str(&line);
    }
    if !current.is_empty() || out.is_empty() {
        out.push(pre(lang, &current));
    }
    out
}

/// Plain lines, escaped, cut to fit: the last resort for one huge block.
fn split_plain(html: &str) -> Vec<String> {
    let text = escape(&plain(html));
    let mut out = Vec::new();
    let mut current = String::new();
    for c in text.chars() {
        if units(&current) + c.len_utf16() > LIMIT {
            // Never cut through an entity.
            let cut = current
                .rfind('&')
                .filter(|k| !current[*k..].contains(';'))
                .unwrap_or(current.len());
            let rest = current.split_off(cut);
            out.push(std::mem::take(&mut current));
            current = rest;
        }
        current.push(c);
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// Markdown in, messages and pictures out, in reading order.
pub fn render(markdown: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut message = String::new();
    let mut last_item = false;
    let push = |message: &mut String, parts: &mut Vec<Part>, html: String, tight: bool| {
        let sep = if message.is_empty() {
            ""
        } else if tight {
            "\n"
        } else {
            "\n\n"
        };
        if units(message) + units(sep) + units(&html) > LIMIT && !message.is_empty() {
            parts.push(Part::Text(std::mem::take(message)));
            message.push_str(&html);
        } else {
            message.push_str(sep);
            message.push_str(&html);
        }
    };
    for block in blocks(markdown) {
        let tight = matches!(block, Block::Item(_)) && last_item;
        last_item = matches!(block, Block::Item(_));
        match block {
            Block::Picture(visual) => {
                if !message.is_empty() {
                    parts.push(Part::Text(std::mem::take(&mut message)));
                }
                parts.push(Part::Picture(visual));
            }
            Block::Pre(lang, body) => {
                for piece in split_pre(&lang, &body) {
                    push(&mut message, &mut parts, piece, false);
                }
            }
            Block::Html(html) | Block::Item(html) => {
                if units(&html) > LIMIT {
                    for piece in split_plain(&html) {
                        push(&mut message, &mut parts, piece, false);
                    }
                } else {
                    push(&mut message, &mut parts, html, tight);
                }
            }
        }
    }
    if !message.trim().is_empty() {
        parts.push(Part::Text(message));
    }
    parts
}

/// A long trace or log as a collapsed quote: present, but out of the way.
pub fn folded(title: &str, body: &str) -> String {
    let mut body = escape(body.trim());
    let budget = LIMIT - units(title) - 80;
    if units(&body) > budget {
        let kept: String = body
            .chars()
            .rev()
            .take(budget - 2)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let start = kept.find('\n').map_or(0, |k| k + 1);
        body = format!("…{}", &kept[start..]);
    }
    format!(
        "<b>{}</b>\n<blockquote expandable>{body}</blockquote>",
        escape(title)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(parts: &[Part]) -> Vec<&str> {
        parts
            .iter()
            .filter_map(|p| match p {
                Part::Text(t) => Some(t.as_str()),
                Part::Picture(_) => None,
            })
            .collect()
    }

    /// Every opened tag closes, in order: what Telegram checks.
    fn balanced(html: &str) -> bool {
        let mut stack = Vec::new();
        let mut rest = html;
        while let Some(start) = rest.find('<') {
            let end = rest[start..].find('>').map(|e| start + e).unwrap();
            let tag = &rest[start + 1..end];
            if let Some(name) = tag.strip_prefix('/') {
                if stack.pop() != Some(name.to_string()) {
                    return false;
                }
            } else {
                stack.push(tag.split_whitespace().next().unwrap().to_string());
            }
            rest = &rest[end + 1..];
        }
        stack.is_empty()
    }

    #[test]
    fn inline_markdown_becomes_telegram_html() {
        assert_eq!(inline("It is **ready** now"), "It is <b>ready</b> now");
        assert_eq!(inline("*one* and _two_"), "<i>one</i> and <i>two</i>");
        assert_eq!(inline("snake_case_name stays"), "snake_case_name stays");
        assert_eq!(
            inline("run `a < b && c`"),
            "run <code>a &lt; b &amp;&amp; c</code>"
        );
        assert_eq!(
            inline("[docs](https://x.y/a?b=1&c)"),
            "<a href=\"https://x.y/a?b=1&amp;c\">docs</a>"
        );
        assert_eq!(
            inline("[bad](javascript:alert)"),
            "bad",
            "only real links become links"
        );
        assert_eq!(inline("2 * 3 * 4"), "2 * 3 * 4");
        assert_eq!(
            inline("~~gone~~ **a *b* c**"),
            "<s>gone</s> <b>a <i>b</i> c</b>"
        );
        assert_eq!(inline("unclosed **bold"), "unclosed **bold");
        assert_eq!(inline("<script>"), "&lt;script&gt;");
    }

    #[test]
    fn answers_keep_their_structure() {
        let parts = render("# Plan\n\nIt is **ready**.\n\n- one\n  - two\n- [x] done\n\n1. first\n2. second\n\n| Aeon | Spend |\n|---|---:|\n| Origin | **0.42** |\n\n> [!WARNING] careful\n> here\n\n```rust\nfn x() { a < b }\n```\n---");
        let text = texts(&parts).join("");
        assert!(
            text.starts_with("<b>Plan</b>\n\nIt is <b>ready</b>."),
            "{text}"
        );
        assert!(text.contains("• one\n   ◦ two\n☑ done"), "{text}");
        assert!(text.contains("1. first\n2. second"));
        assert!(
            text.contains("<pre>Aeon    Spend\n──────  ─────\nOrigin  0.42</pre>"),
            "{text}"
        );
        assert!(
            text.contains("<blockquote><b>⚠️ Warning</b>\ncareful\nhere</blockquote>"),
            "{text}"
        );
        assert!(
            text.contains("<pre><code class=\"language-rust\">fn x() { a &lt; b }</code></pre>")
        );
        assert!(text.ends_with("──────────"));
        assert!(balanced(&text));
    }

    #[test]
    fn picture_fences_are_lifted_out_in_order() {
        let parts = render(
            "Before\n\n```chart\ntitle: Spend\nA: 1\nB: 2\n```\nAfter\n\n```chart\nno numbers\n```",
        );
        assert!(matches!(&parts[0], Part::Text(t) if t == "Before"));
        assert!(matches!(&parts[1], Part::Picture(v) if v.caption() == "Spend"));
        assert!(
            matches!(&parts[2], Part::Text(t) if t.starts_with("After") && t.contains("<pre><code class=\"language-chart\">no numbers"))
        );
    }

    #[test]
    fn long_answers_split_between_balanced_blocks() {
        let mut answer = String::new();
        for n in 0..400 {
            answer.push_str(&format!(
                "Paragraph {n} with **bold** and `code` & more.\n\n"
            ));
        }
        answer.push_str(&format!("```\n{}\n```\n", "line of code <x>\n".repeat(800)));
        answer.push_str(&"word ".repeat(2000));
        let parts = render(&answer);
        assert!(parts.len() > 5);
        for text in texts(&parts) {
            assert!(units(text) <= LIMIT + 64, "{}", units(text));
            assert!(balanced(text), "{text}");
        }
        let all: String = texts(&parts).iter().map(|t| plain(t)).collect();
        assert!(all.contains("Paragraph 399"));
        assert_eq!(
            all.matches("line of code <x>").count(),
            800,
            "code survives the split whole"
        );
    }

    #[test]
    fn plain_is_the_safe_fallback() {
        assert_eq!(
            plain("<b>a &lt; b</b> &amp; <a href=\"x\">c</a>"),
            "a < b & c"
        );
        let folded = folded("Trace", &"step\n".repeat(2000));
        assert!(units(&folded) <= LIMIT);
        assert!(balanced(&folded));
    }
}
