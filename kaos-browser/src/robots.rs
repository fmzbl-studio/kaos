//! `robots.txt` — parsed, and actually obeyed.
//!
//! This is the file that decides what this crate may read. It is not advisory
//! here and it is not a setting: [`Policy::allows`] is called before every
//! fetch, and there is no flag that turns it off. A crawler with an override
//! for this is a crawler whose politeness is decoration.
//!
//! # The rules, as the de-facto standard has them
//!
//! Records are groups of `User-agent:` lines followed by rules. A crawler obeys
//! the group whose agent name it matches, or `*` if none matches — **not both**,
//! which is the mistake that makes a crawler ignore a site-specific block.
//!
//! Within the chosen group, the **longest matching path wins**, and `Allow`
//! beats `Disallow` when both match at the same length. That is what lets a
//! site write "none of /admin, except /admin/public".
//!
//! `Disallow:` with an empty value means *allow everything* — it is the
//! spelling for "I have no restrictions", and reading it as "disallow the empty
//! prefix", which every path starts with, would forbid the entire site.
//!
//! # What a missing file means
//!
//! No robots.txt, or a 404, means **allowed**. That is the standard's answer
//! and the right one: absence of a restriction is not a restriction. But a
//! *failure to ask* — a timeout, a connection refused, a 500 — is not absence,
//! and this crate treats it as disallowed. The difference matters: one is a
//! site saying "no rules", the other is us not knowing what the rules are.

use std::collections::HashMap;
use std::time::Duration;

/// The name this crate matches groups against.
///
/// Just the product token, without version or URL — that is how agent matching
/// is specified, and a site writing `User-agent: kaos-browser` expects it to
/// work regardless of which build is asking.
pub const AGENT: &str = "kaos-browser";

/// One rule from a group.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Rule {
    /// The path prefix, possibly with `*` and `$`.
    pattern: String,
    /// Whether matching means allowed.
    allow: bool,
}

/// What one host permits.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Policy {
    rules: Vec<Rule>,
    /// The group's `Crawl-delay`, when it named one.
    crawl_delay: Option<Duration>,
    /// Every `Sitemap:` line. These are host-wide, not per-group.
    sitemaps: Vec<String>,
    /// Set when we could not find out what the rules are.
    unknown: bool,
}

impl Policy {
    /// A host that allows everything — what a 404 on robots.txt means.
    #[must_use]
    pub fn permissive() -> Self {
        Self::default()
    }

    /// A host whose rules could not be read, so nothing may be fetched.
    ///
    /// Not the same as [`Self::permissive`]: see the module note. A site that
    /// says "no rules" and a site we failed to ask are different situations and
    /// must not collapse into the same answer.
    #[must_use]
    pub fn unknown() -> Self {
        Self {
            unknown: true,
            ..Self::default()
        }
    }

    /// Whether the rules are known at all.
    #[must_use]
    pub const fn is_known(&self) -> bool {
        !self.unknown
    }

    /// Parse a `robots.txt` for this crate's agent.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        // Groups are collected per agent name, because consecutive
        // `User-agent:` lines share the rules that follow them.
        let mut groups: HashMap<String, Vec<Rule>> = HashMap::new();
        let mut delays: HashMap<String, Duration> = HashMap::new();
        let mut sitemaps: Vec<String> = Vec::new();

        let mut current: Vec<String> = Vec::new();
        // A rule line closes the run of agent names above it; the next
        // `User-agent:` after a rule starts a new group.
        let mut naming = false;

        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let Some((field, value)) = line.split_once(':') else {
                continue;
            };
            let field = field.trim().to_ascii_lowercase();
            let value = value.trim();

            match field.as_str() {
                "user-agent" => {
                    if !naming {
                        current.clear();
                    }
                    naming = true;
                    current.push(value.to_ascii_lowercase());
                }
                "allow" | "disallow" => {
                    naming = false;
                    if current.is_empty() {
                        continue;
                    }
                    // An empty `Disallow:` is the spelling for "no
                    // restrictions" and must not become a rule matching
                    // every path.
                    if value.is_empty() {
                        if field == "disallow" {
                            continue;
                        }
                        continue;
                    }
                    let rule = Rule {
                        pattern: value.to_string(),
                        allow: field == "allow",
                    };
                    for agent in &current {
                        groups.entry(agent.clone()).or_default().push(rule.clone());
                    }
                }
                "crawl-delay" => {
                    naming = false;
                    if let Ok(seconds) = value.parse::<f64>() {
                        if seconds.is_finite() && seconds >= 0.0 {
                            for agent in &current {
                                delays.insert(agent.clone(), Duration::from_secs_f64(seconds));
                            }
                        }
                    }
                }
                // Host-wide, and valid outside any group.
                "sitemap" => sitemaps.push(value.to_string()),
                _ => {}
            }
        }

        // The most specific group that names us, else the wildcard. Never both:
        // a site that writes rules for us has replaced the wildcard, not added
        // to it.
        let chosen = if groups.contains_key(AGENT) {
            AGENT
        } else {
            "*"
        };

        Self {
            rules: groups.get(chosen).cloned().unwrap_or_default(),
            crawl_delay: delays.get(chosen).copied(),
            sitemaps,
            unknown: false,
        }
    }

    /// Whether a path may be fetched.
    ///
    /// Longest match wins; `Allow` wins ties. A host whose rules are unknown
    /// allows nothing.
    #[must_use]
    pub fn allows(&self, path_and_query: &str) -> bool {
        if self.unknown {
            return false;
        }
        let mut best: Option<(usize, bool)> = None;
        for rule in &self.rules {
            let Some(length) = match_length(&rule.pattern, path_and_query) else {
                continue;
            };
            let better = match best {
                None => true,
                // Longer is more specific. At equal length, Allow wins — which
                // is what makes "all of /a except /a/b, but /a/b/c after all"
                // expressible.
                Some((best_length, best_allow)) => {
                    length > best_length || (length == best_length && rule.allow && !best_allow)
                }
            };
            if better {
                best = Some((length, rule.allow));
            }
        }
        best.is_none_or(|(_, allow)| allow)
    }

    /// The delay this host asked for between requests, if any.
    #[must_use]
    pub const fn crawl_delay(&self) -> Option<Duration> {
        self.crawl_delay
    }

    /// Every sitemap the file advertised.
    #[must_use]
    pub fn sitemaps(&self) -> &[String] {
        &self.sitemaps
    }
}

/// How many characters of `path` a robots pattern matches, or `None`.
///
/// Supports the two wildcards in common use: `*` for any run of characters and
/// `$` anchoring the end. The returned length is the pattern's own length,
/// which is what "longest match wins" is measured on.
fn match_length(pattern: &str, path: &str) -> Option<usize> {
    let anchored = pattern.ends_with('$');
    let body = if anchored {
        &pattern[..pattern.len() - 1]
    } else {
        pattern
    };

    if !body.contains('*') {
        let hit = if anchored {
            path == body
        } else {
            path.starts_with(body)
        };
        return hit.then_some(body.len());
    }

    // Walk the literal segments in order, each one found after the last.
    let segments: Vec<&str> = body.split('*').collect();
    let mut at = 0usize;
    for (index, segment) in segments.iter().enumerate() {
        if segment.is_empty() {
            continue;
        }
        // The first segment is anchored at the start; the rest float.
        let found = if index == 0 {
            path.starts_with(segment).then_some(0)
        } else {
            path.get(at..)
                .and_then(|rest| rest.find(segment))
                .map(|at_in| at + at_in)
        }?;
        at = found + segment.len();
    }
    if anchored && at != path.len() {
        // The tail after the last literal must reach exactly the end, which is
        // only possible when the pattern ended with `*`.
        if !body.ends_with('*') {
            return None;
        }
    }
    Some(body.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_rules_allows_everything() {
        let policy = Policy::parse("");
        assert!(policy.allows("/"));
        assert!(policy.allows("/anything/at/all"));
        assert!(policy.is_known());
    }

    /// The single most dangerous misreading in the whole file. `Disallow:` with
    /// nothing after it means "no restrictions"; read as a prefix it matches
    /// every path and silently forbids the entire site.
    #[test]
    fn an_empty_disallow_allows_everything_rather_than_nothing() {
        let policy = Policy::parse("User-agent: *\nDisallow:\n");
        assert!(policy.allows("/"));
        assert!(policy.allows("/admin/secret"));
    }

    #[test]
    fn a_bare_slash_disallows_the_whole_site() {
        let policy = Policy::parse("User-agent: *\nDisallow: /\n");
        assert!(!policy.allows("/"));
        assert!(!policy.allows("/anything"));
    }

    /// Longest match wins, so a site can carve an exception out of a block.
    #[test]
    fn the_longest_matching_rule_decides() {
        let policy = Policy::parse(
            "User-agent: *\nDisallow: /admin\nAllow: /admin/public\nDisallow: /admin/public/private\n",
        );
        assert!(!policy.allows("/admin"));
        assert!(!policy.allows("/admin/users"));
        assert!(policy.allows("/admin/public"));
        assert!(policy.allows("/admin/public/page"));
        assert!(!policy.allows("/admin/public/private/x"));
        assert!(policy.allows("/elsewhere"));
    }

    /// At equal specificity, permission wins. That is the standard's tie-break
    /// and it is what makes overlapping rules predictable.
    #[test]
    fn allow_wins_a_tie_with_disallow() {
        let policy = Policy::parse("User-agent: *\nDisallow: /x\nAllow: /x\n");
        assert!(policy.allows("/x"));
    }

    /// A group naming us REPLACES the wildcard group. Merging them is how a
    /// crawler ends up ignoring a block written specifically for it.
    #[test]
    fn a_group_naming_us_replaces_the_wildcard_group() {
        let policy = Policy::parse(&format!(
            "User-agent: *\nDisallow: /\n\nUser-agent: {AGENT}\nDisallow: /private\n"
        ));
        // The wildcard's blanket ban does not apply to us…
        assert!(policy.allows("/public"));
        // …but our own group's rule does.
        assert!(!policy.allows("/private"));
    }

    /// And when no group names us, the wildcard is what binds.
    #[test]
    fn the_wildcard_group_binds_when_we_are_not_named() {
        let policy = Policy::parse(
            "User-agent: SomeoneElse\nDisallow: /\n\nUser-agent: *\nDisallow: /nope\n",
        );
        assert!(policy.allows("/yes"));
        assert!(!policy.allows("/nope"));
    }

    /// Consecutive agent lines share the rules beneath them.
    #[test]
    fn consecutive_agent_lines_share_one_group() {
        let policy = Policy::parse(&format!(
            "User-agent: other\nUser-agent: {AGENT}\nDisallow: /shared\n"
        ));
        assert!(!policy.allows("/shared"));
    }

    #[test]
    fn wildcards_and_end_anchors_are_understood() {
        let policy = Policy::parse(
            "User-agent: *\nDisallow: /*.pdf$\nDisallow: /tmp/*/cache\nAllow: /docs/*.html$\n",
        );
        assert!(!policy.allows("/paper.pdf"));
        assert!(!policy.allows("/deep/paper.pdf"));
        // `$` anchors: a path that merely contains `.pdf` is not matched.
        assert!(policy.allows("/paper.pdf.html"));
        assert!(!policy.allows("/tmp/a/cache"));
        assert!(policy.allows("/tmp/a/keep"));
    }

    #[test]
    fn comments_and_casing_do_not_confuse_it() {
        let policy = Policy::parse(
            "# a comment\nUSER-AGENT: *\n  DISALLOW: /x   # trailing\n\nCrawl-Delay: 2.5\n",
        );
        assert!(!policy.allows("/x"));
        assert_eq!(policy.crawl_delay(), Some(Duration::from_millis(2500)));
    }

    #[test]
    fn sitemaps_are_collected_wherever_they_appear() {
        let policy = Policy::parse(
            "Sitemap: https://example.com/sitemap.xml\nUser-agent: *\nDisallow: /x\nSitemap: https://example.com/news.xml\n",
        );
        assert_eq!(
            policy.sitemaps(),
            [
                "https://example.com/sitemap.xml".to_string(),
                "https://example.com/news.xml".to_string()
            ]
        );
    }

    /// The distinction that keeps this honest: a site with no rules is not the
    /// same as a site whose rules we failed to read.
    #[test]
    fn unknown_rules_forbid_everything_unlike_absent_rules() {
        let unknown = Policy::unknown();
        assert!(!unknown.allows("/"));
        assert!(!unknown.allows("/anything"));
        assert!(!unknown.is_known());

        let absent = Policy::permissive();
        assert!(absent.allows("/"));
        assert!(absent.allows("/anything"));
        assert!(absent.is_known());
    }

    /// Rules match the query too, which is how a site blocks its search pages.
    #[test]
    fn rules_apply_to_the_query_string() {
        let policy = Policy::parse("User-agent: *\nDisallow: /search?\n");
        assert!(!policy.allows("/search?q=x"));
        assert!(policy.allows("/search"));
    }
}
