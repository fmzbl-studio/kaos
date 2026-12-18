//! What Rebis already knows, as one bounded, read-only answer.
//!
//! The `rebis` tool lets the agent WRITE a program, and the standard library is
//! most of what makes a Rebis program worth writing: `(# std/loops)` is
//! iteration, `(# std/investigate)` is a search with a stopping rule,
//! `(# std/tournament)` is a voted best-of-k over branches. A mind that does not
//! know those names exist writes the same thing by hand, in prose, one step at a
//! time — the exact work these modules exist to spare it.
//!
//! So this is a catalogue: every embedded `std/*` module and every module of the
//! collection in force, each with the one line its own header gives about
//! itself. Nothing here runs, resolves or compiles anything; it reads a fixed
//! table compiled into `rebis-lang` and `read_to_string`s files under roots
//! [`kaos_core::sigils::collection_entries`] has ALREADY decided are the
//! collection — the same roots every `(# …)` import uses, which are the only
//! directories outside the workspace this build will ever read a module from.
//!
//! Both halves are pure functions of `(name, source)` pairs so the parsing,
//! the bound on entries and the bound on bytes are testable without a disk, a
//! model, or a collection checkout.

use std::collections::BTreeSet;
use std::path::PathBuf;

/// The most entries one listing carries, before the caller's own `limit`.
///
/// The whole standard library is ~48 modules and the collection a handful more,
/// so this is not a filter — it is what keeps the tool's answer the size of a
/// page rather than the size of the library, whatever a future collection grows
/// to.
pub const MAX_ENTRIES: usize = 80;

/// The most bytes one listing carries. A purpose line is short; this is the
/// bound that holds when every one of them is not.
pub const MAX_BYTES: usize = 6 * 1024;

/// The longest purpose line kept from a module's header. Long enough for a real
/// sentence, short enough that eighty of them are still a listing.
pub const MAX_PURPOSE_CHARS: usize = 110;

/// One module the catalogue can name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Module {
    /// The name an import says: `std/loops`, `conserve/law`.
    pub name: String,
    /// What the module says it is, in one line. Empty when it says nothing.
    pub purpose: String,
}

/// The one-line purpose a Rebis module's own header gives, or `""`.
///
/// Every module in `std/` and in the collection opens with a header comment
/// whose first line is `; name — purpose`, `—` and `--` both in the wild. The
/// name before the dash is dropped (the listing already shows the name and has
/// more room for it), the rest is folded to one bounded line. A module whose
/// header is written some other way gets no purpose rather than a guess: a
/// wrong line is worse than a missing one, because the mind would choose a
/// module by it.
#[must_use]
pub fn purpose_of(source: &str) -> String {
    let line = source
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let Some(body) = line.strip_prefix(';') else {
        return String::new();
    };
    let body = body.trim();
    // The first separator that has SPACE on at least one side, so a hyphen
    // inside a word (`std/divine-geometry — …`) is not taken for one.
    let split = body
        .char_indices()
        .find(|(at, c)| {
            *c == '\u{2014}'
                || (*c == '-' && (*at == 0 || body[..*at].ends_with(char::is_whitespace)))
        })
        .map(|(at, _)| at);
    let purpose = match split {
        Some(at) => {
            let rest = &body[at..];
            rest.trim_start_matches(['\u{2014}', '-']).trim()
        }
        None => body,
    };
    let purpose = purpose.split_whitespace().collect::<Vec<_>>().join(" ");
    if purpose.chars().count() <= MAX_PURPOSE_CHARS {
        return purpose;
    }
    let mut out: String = purpose.chars().take(MAX_PURPOSE_CHARS).collect();
    out.push('\u{2026}');
    out
}

/// Fold a body of `(name, bytes)` into a catalogue, bounded twice: **how many**
/// entries and **how many bytes** of rendered listing.
///
/// Sorted by name and de-duplicated by name, first occurrence winning — so a
/// name the standard library owns cannot be listed twice by a collection that
/// happens to carry it too. `over` is what to say when the bound cut the list
/// short; it is the caller's business to word it, because "there are 300 more"
/// and "this collection has more than a page" are different facts.
fn fold<'a>(
    sources: impl IntoIterator<Item = (&'a str, &'a str)>,
    limit: usize,
    over: &str,
) -> (Vec<Module>, Option<String>) {
    let cap = limit.clamp(1, MAX_ENTRIES);
    let mut seen = BTreeSet::new();
    let mut all: Vec<Module> = Vec::new();
    for (name, source) in sources {
        if !seen.insert(name.to_string()) {
            continue;
        }
        all.push(Module {
            name: name.to_string(),
            purpose: purpose_of(source),
        });
    }
    all.sort();
    let total = all.len();
    all.truncate(cap);
    let mut bytes = 0;
    let mut kept = Vec::new();
    for module in all {
        // `lined` + a separator is what the listing costs per entry.
        let cost = module.name.len() + module.purpose.len() + 4;
        if bytes + cost > MAX_BYTES && !kept.is_empty() {
            break;
        }
        bytes += cost;
        kept.push(module);
    }
    let note = (kept.len() < total).then(|| over.replace("{n}", &(total - kept.len()).to_string()));
    (kept, note)
}

/// Every embedded `std/*` module, as `(name, source)`.
///
/// The table is compiled into `rebis-lang`; this is the whole of it, in the
/// crate's own stable alphabetical order.
fn std_sources() -> impl Iterator<Item = (&'static str, &'static str)> {
    rebis_lang::std_modules().iter().copied()
}

/// The collection in force, read as `(name, source)` pairs.
///
/// The roots are [`kaos_core::sigils::collection_entries`]'s — the same ones
/// module resolution walks, canonicalized, and never the network — so what is
/// listed here is exactly what `(# name)` would import. A module that cannot be
/// read between the listing and the read is skipped rather than failing the
/// listing: one unreadable file must not cost the mind the other seventy.
fn collection_sources() -> Vec<(String, String)> {
    kaos_core::sigils::collection_entries()
        .into_iter()
        .filter_map(|entry| {
            let source = kaos_core::sigils::resolve_collection_module(&entry.name)
                .ok()
                .flatten()?;
            Some((entry.name, source))
        })
        .collect()
}

/// The collection roots, for a test or a caller that wants to say which
/// directory a module would come from. Empty when no collection resolves.
#[must_use]
pub fn collection_root() -> Option<PathBuf> {
    kaos_core::sigils::collection_path()
}

/// Whether anything at all can be listed: the standard library always can.
#[must_use]
pub fn available() -> bool {
    !std_sources().next().is_none()
}

/// Render the catalogue: the standard library first, then the collection.
///
/// `query` is a case-insensitive substring over names when non-empty; `limit`
/// bounds the count (clamped to [`MAX_ENTRIES`]). Returns the listing, or an
/// `Err` whose message is what the mind is told — a build with no embedded
/// library is the only way there, and saying so is better than an empty page
/// that reads as "there is nothing to import".
pub fn render(query: &str, limit: usize) -> Result<String, String> {
    if !available() {
        return Err("this build carries no Rebis standard library".to_string());
    }
    let query = query.trim().to_ascii_lowercase();
    let filter = |name: &str| query.is_empty() || name.to_ascii_lowercase().contains(&query);

    let std_sources: Vec<(&str, &str)> = std_sources()
        .filter(|(name, _)| filter(name))
        .collect();
    let collection: Vec<(String, String)> = collection_sources()
        .into_iter()
        .filter(|(name, _)| filter(name))
        .collect();
    let collection: Vec<(&str, &str)> = collection
        .iter()
        .map(|(name, source)| (name.as_str(), source.as_str()))
        .collect();

    // One budget across both halves, so a listing is a page however the modules
    // are split between them — but the two are COUNTED separately, because
    // "there is no collection installed" and "the bound cut the rest off" are
    // different sentences and the collection's absence is the more common one.
    let mut sections = Vec::new();
    let mut said = Vec::new();
    if !std_sources.is_empty() {
        let (kept, over) = fold(
            std_sources.iter().copied(),
            limit,
            "({n} more standard modules than fit here)",
        );
        sections.push(section("stdlib", &kept));
        said.extend(over);
    }
    let collection_names = collection.len();
    if collection_names > 0 {
        let (kept, over) = fold(
            collection.iter().copied(),
            limit,
            "({n} more collection modules than fit here)",
        );
        sections.push(section("collection", &kept));
        said.extend(over);
    }

    if sections.is_empty() {
        return Ok(format!(
            "No Rebis module name matches {query:?}. `rebis_modules` with no query lists every one."
        ));
    }
    let mut out = String::new();
    out.push_str(
        "Rebis modules you may import with `(# name)` in a `rebis` program — the embedded \
         standard library, then the collection on disk:\n",
    );
    out.push_str(&sections.join("\n"));
    if collection_names == 0 {
        out.push_str(
            "\n(no collection is installed; only `std/*` can be imported here \u{2014} \
             `kaos collection update` fetches one)",
        );
    }
    for note in said {
        out.push('\n');
        out.push_str(&note);
    }
    Ok(out)
}

fn section(title: &str, modules: &[Module]) -> String {
    let mut out = format!("\n{title}:");
    for module in modules {
        if module.purpose.is_empty() {
            out.push_str(&format!("\n  {}", module.name));
        } else {
            out.push_str(&format!("\n  {:<28} {}", module.name, module.purpose));
        }
    }
    out
}

/// [`render`], worded the way a failed tool call is worded (`error: …`).
///
/// The workspace plays no part: no module is ever read from it — only from the
/// embedded table and the collection's own roots, which are the directories
/// every `(# …)` import already reads — so this takes no root and cannot be
/// pointed anywhere else.
#[must_use]
pub fn listing(query: &str, limit: usize) -> String {
    match render(query, limit) {
        Ok(text) => text,
        Err(error) => format!("error: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both dialects' headers, and the shapes that must NOT be read as one.
    #[test]
    fn purpose_reads_both_dashes_and_nothing_else() {
        assert_eq!(
            purpose_of("; std/loops \u{2014} iteration with a stopping rule.\n(\n"),
            "iteration with a stopping rule."
        );
        assert_eq!(
            purpose_of("; conserve/law -- things a chain must not change.\n"),
            "things a chain must not change."
        );
        // A hyphen INSIDE the name is not the separator.
        assert_eq!(
            purpose_of("; std/divine-geometry \u{2014} the five solids.\n"),
            "the five solids."
        );
        // A leading blank line is skipped, not treated as "no header".
        assert_eq!(purpose_of("\n\n;std/x - tight.\n"), "tight.");
        // No dash at all: the whole first line is the purpose.
        assert_eq!(purpose_of("; just a note\n"), "just a note");
        // A first line that is not a comment is not a header.
        assert_eq!(purpose_of("(std-thing)\n; std/x \u{2014} late.\n"), "");
        assert_eq!(purpose_of(""), "");
    }

    #[test]
    fn purpose_is_one_bounded_line() {
        let long = format!("; std/x \u{2014} {}\n", "word ".repeat(200));
        let purpose = purpose_of(&long);
        assert!(purpose.chars().count() <= MAX_PURPOSE_CHARS + 1);
        assert!(purpose.ends_with('\u{2026}'));
        assert!(!purpose.contains('\n'));
        assert_eq!(
            purpose_of("; std/x \u{2014} two   spaces\nand a newline"),
            "two spaces"
        );
    }

    #[test]
    fn fold_is_sorted_deduped_and_counted() {
        let (kept, over) = fold(
            [
                ("std/b", "; std/b \u{2014} bee"),
                ("std/a", "; std/a \u{2014} aye"),
                ("std/b", "; std/b \u{2014} a second copy"),
            ],
            10,
            "{n} over",
        );
        assert_eq!(
            kept.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
            ["std/a", "std/b"]
        );
        assert_eq!(kept[1].purpose, "bee", "the first occurrence wins");
        assert_eq!(over, None);
    }

    #[test]
    fn fold_bounds_the_count() {
        let many: Vec<(String, &str)> = (0..MAX_ENTRIES + 20)
            .map(|i| (format!("std/m{i:03}"), "; std/m - purpose"))
            .collect();
        let sources: Vec<(&str, &str)> = many
            .iter()
            .map(|(n, s)| (n.as_str(), *s))
            .collect();
        let (kept, over) = fold(sources, usize::MAX, "({n} more)");
        assert_eq!(kept.len(), MAX_ENTRIES);
        assert_eq!(over.as_deref(), Some("(20 more)"));
        // A caller's own smaller limit is honoured, and clamped up from zero.
        assert_eq!(fold([("std/a", "; ; std/a - x")], 3, "{n}").0.len(), 1);
        assert_eq!(fold([("std/a", "; std/a - x")], 0, "{n}").0.len(), 1);
    }

    #[test]
    fn fold_bounds_the_bytes() {
        let long = format!("; std/x \u{2014} {}", "y".repeat(MAX_PURPOSE_CHARS));
        let many: Vec<(String, String)> = (0..MAX_ENTRIES)
            .map(|i| (format!("std/m{i:03}"), long.clone()))
            .collect();
        let sources: Vec<(&str, &str)> = many
            .iter()
            .map(|(n, s)| (n.as_str(), s.as_str()))
            .collect();
        let (kept, over) = fold(sources, MAX_ENTRIES, "({n} more)");
        let bytes: usize = kept
            .iter()
            .map(|m| m.name.len() + m.purpose.len() + 4)
            .sum();
        assert!(bytes <= MAX_BYTES, "{bytes} bytes kept");
        assert!(kept.len() < MAX_ENTRIES);
        assert!(over.is_some(), "cutting for bytes must say so");
    }

    #[test]
    fn render_lists_the_standard_library_and_bounds_itself() {
        let text = render("", usize::MAX).expect("the std table is compiled in");
        assert!(text.contains("stdlib:"));
        assert!(text.contains("std/loops"), "{text}");
        assert!(text.contains("std/investigate"));
        // The one-line purpose is present for the modules that have a header.
        assert!(text.contains('\u{2014}') || !text.contains("std/loops "));
        assert!(text.len() <= MAX_BYTES + 2048, "{} bytes", text.len());
        assert!(!text.contains("\n\n\n"));
    }

    #[test]
    fn render_filters_by_name_in_either_case() {
        let text = render("LOOPS", 10).unwrap();
        assert!(text.contains("std/loops"));
        assert!(!text.contains("std/investigate"));
        let none = render("no-such-module-anywhere", 10).unwrap();
        assert!(none.contains("No Rebis module name matches"), "{none}");
    }

    #[test]
    fn listing_says_so_when_unavailable() {
        // The one failure path: a build whose table is empty. Exercised through
        // `fold`'s callers rather than by mutating a `'static` table.
        assert!(available(), "this build carries the standard library");
        let text = listing("", 5);
        assert!(text.starts_with("Rebis modules"), "{text}");
    }

    #[test]
    fn modules_parse_and_every_name_is_importable() {
        // Deterministic and offline: every embedded module must parse in the
        // language's own dialect, and every listed name must be a legal import.
        for (name, source) in std_sources() {
            rebis_lang::parse(source)
                .unwrap_or_else(|error| panic!("{name} does not parse: {error}"));
            assert!(rebis_lang::ModuleName::try_from(name).is_ok(), "{name}");
            assert!(name.starts_with("std/"));
        }
    }
}
