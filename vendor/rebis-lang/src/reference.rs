//! The language's own written reference, compiled in.
//!
//! A host that wants to put Rebis in front of a model needs the reference, and
//! there are only three ways for it to get there. It can vendor a copy, which
//! is two texts that were identical on the day somebody remembered to update
//! both. It can be pointed at a checkout, which is a path per machine, silently
//! inert when unset, and a reference that may describe a different version of
//! the language than the one the host actually links. Or the reference can
//! travel with the crate.
//!
//! This is the third. `include_str!` reads these files from the repository at
//! build time, so the text exists in exactly one place, arrives without
//! configuration, and is pinned to the same revision as the parser that
//! implements it — a host cannot end up describing operators its own
//! `rebis_lang` does not have.
//!
//! It is a curated list, not the repository. `paper/examples-paper.md` alone is
//! larger than everything here combined, and every PDF and rendered HTML is
//! excluded: this is a reference to reason from, not an archive.

/// One document, as `(name, text)`.
///
/// The name is the repository-relative path, so a host can label what it is
/// showing a model and a reader can go and find the original.
pub type Document = (&'static str, &'static str);

/// The reference, in reading order.
///
/// `README.md` first, as the orientation anyone wants before the detail;
/// `paper/systems-paper.md` last, as the deepest, most narrative account of
/// the language as a whole — `paper/category-paper.md`, narrower and
/// specific to the type system, sits just before it. A host joining these
/// end to end gets something that reads in a sensible order rather than a
/// bag of files.
pub const REFERENCE: &[Document] = &[
    ("README.md", include_str!("../README.md")),
    ("docs/SPEC.md", include_str!("../docs/SPEC.md")),
    ("docs/REFERENCE.md", include_str!("../docs/REFERENCE.md")),
    ("docs/GUIDE.md", include_str!("../docs/GUIDE.md")),
    ("docs/STD.md", include_str!("../docs/STD.md")),
    ("docs/STD_API.md", include_str!("../docs/STD_API.md")),
    (
        "docs/STD_CONTEXT.md",
        include_str!("../docs/STD_CONTEXT.md"),
    ),
    (
        "docs/AGENT_GUIDE.md",
        include_str!("../docs/AGENT_GUIDE.md"),
    ),
    ("docs/HOSTS.md", include_str!("../docs/HOSTS.md")),
    ("docs/PLAN_LISP.md", include_str!("../docs/PLAN_LISP.md")),
    ("docs/ALGEBRA.md", include_str!("../docs/ALGEBRA.md")),
    ("docs/CATEGORY.md", include_str!("../docs/CATEGORY.md")),
    (
        "paper/category-paper.md",
        include_str!("../paper/category-paper.md"),
    ),
    (
        "paper/systems-paper.md",
        include_str!("../paper/systems-paper.md"),
    ),
];

/// The reference as one document, each file under a `## file:` heading.
///
/// Built on demand rather than held as a second `const`: a host that never asks
/// for it should not carry a second copy of every byte, and one that does ask
/// is about to spend far more than this on a model call.
#[must_use]
pub fn joined() -> String {
    let mut out = String::with_capacity(bytes() + REFERENCE.len() * 32);
    for (name, text) in REFERENCE {
        out.push_str("## file: ");
        out.push_str(name);
        out.push_str("\n\n");
        out.push_str(text);
        out.push_str("\n\n");
    }
    out
}

/// How large the reference is, before any joining.
///
/// Published because the number is a decision a host has to make: this is on
/// the order of a hundred thousand tokens, paid on every turn it is attached
/// to, and a host offering it as a toggle should be able to say what the toggle
/// costs without measuring it itself.
#[must_use]
pub fn bytes() -> usize {
    REFERENCE.iter().map(|(_, text)| text.len()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_document_is_present_and_not_empty() {
        // `include_str!` fails the build for a missing file, so the risk here
        // is not absence but a file that was emptied or truncated.
        for (name, text) in REFERENCE {
            assert!(
                text.len() > 1024,
                "{name} is {} bytes, which is not a document",
                text.len()
            );
        }
    }

    #[test]
    fn the_reference_leads_with_the_readme_and_ends_with_the_paper() {
        assert_eq!(REFERENCE.first().map(|(name, _)| *name), Some("README.md"));
        assert_eq!(
            REFERENCE.last().map(|(name, _)| *name),
            Some("paper/systems-paper.md")
        );
    }

    #[test]
    fn the_joined_reference_labels_each_file_and_carries_every_byte() {
        let joined = joined();
        for (name, text) in REFERENCE {
            assert!(joined.contains(&format!("## file: {name}")), "{name}");
            assert!(joined.contains(*text), "{name} lost content in the join");
        }
        assert!(joined.len() >= bytes());
    }

    #[test]
    fn the_reference_actually_describes_the_operators_this_crate_parses() {
        // The reason for compiling it in rather than reading a checkout: the
        // text and the parser cannot drift apart across revisions. A spot check
        // that they agree today is what makes that claim testable at all.
        let joined = joined();
        for form in [
            "(-> ", "(<- ", "(% ", "(= ", "(+ ", "(? ", "(?~ ", "?< ", "(! ", "(# ", "(~ ",
        ] {
            assert!(joined.contains(form), "the reference never shows {form}");
        }
    }
}
