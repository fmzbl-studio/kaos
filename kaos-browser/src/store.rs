//! Keeping the index between sessions.
//!
//! An index you have to rebuild every time is not an index — the whole reason a
//! crawled corpus beats a search API is that the crawling is paid for once.
//!
//! # A text format, not a binary one
//!
//! Records separated by control characters, which cannot occur in the fields
//! because [`crate::html`] strips them out of extracted text and URLs cannot
//! contain them. It is greppable, diffable, and survives being looked at, which
//! a packed binary format is not — and at this scale the parse cost is
//! irrelevant next to the crawl that produced it.
//!
//! The postings are **not** stored. They are rebuilt from the documents on
//! load, because they are derived data: storing them would double the file and
//! create the possibility of a file whose index disagrees with its own text.

use std::path::{Path, PathBuf};

use crate::index::Index;
use crate::url::Url;

/// Between fields of one record. A unit separator, which no field can hold.
const FIELD: char = '\u{1f}';
/// Between records. A record separator, likewise.
const RECORD: char = '\u{1e}';

/// The format version, so a future change can refuse an old file rather than
/// misread it.
const VERSION: &str = "kaos-browser-index/1";

/// Where the default corpus lives.
#[must_use]
pub fn default_path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".kaos").join("browser").join("index.txt")
}

/// Write an index.
///
/// # Errors
///
/// When the directory cannot be created or the file cannot be written.
pub fn save(index: &Index, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    }
    let mut out = String::from(VERSION);
    out.push(RECORD);
    for document in index.documents() {
        // An emptied slot — a page that was replaced — is not written out.
        if document.length == 0 && document.text.is_empty() {
            continue;
        }
        out.push_str(&document.url.to_string());
        out.push(FIELD);
        out.push_str(&document.title);
        out.push(FIELD);
        out.push_str(&document.summary);
        out.push(FIELD);
        out.push_str(&document.text);
        out.push(RECORD);
    }
    // Written beside and renamed, so an interrupted save leaves the previous
    // index intact rather than a half-written one.
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, out)
        .map_err(|error| format!("could not write {}: {error}", temporary.display()))?;
    std::fs::rename(&temporary, path)
        .map_err(|error| format!("could not replace {}: {error}", path.display()))?;
    Ok(())
}

/// Read an index, rebuilding its postings.
///
/// A missing file is an empty index rather than an error: the first run of a
/// tool that has never crawled has nothing, which is not a failure.
///
/// # Errors
///
/// When the file exists but is not this format.
pub fn load(path: &Path) -> Result<Index, String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Ok(Index::new());
    };
    let mut records = text.split(RECORD);
    let version = records.next().unwrap_or("").trim();
    if version != VERSION {
        return Err(format!(
            "{}: not a {VERSION} file (found {version:?})",
            path.display()
        ));
    }
    let mut index = Index::new();
    for record in records {
        if record.trim().is_empty() {
            continue;
        }
        let mut fields = record.split(FIELD);
        let (Some(url), Some(title), Some(summary), Some(body)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let Some(url) = Url::parse(url) else {
            continue;
        };
        index.add(&url, title, summary, body);
    }
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("kaos-browser-{}-{name}", std::process::id()))
    }

    fn url(raw: &str) -> Url {
        Url::parse(raw).expect("parses")
    }

    #[test]
    fn an_index_survives_a_round_trip_and_is_still_searchable() {
        let path = temp("round-trip.txt");
        let mut index = Index::new();
        index.add(
            &url("https://example.com/a"),
            "Ownership",
            "How memory works.",
            "The borrow checker enforces ownership rules at compile time.",
        );
        index.add(
            &url("https://example.com/b"),
            "Bread",
            "",
            "Flour and water.",
        );
        save(&index, &path).expect("saves");

        let loaded = load(&path).expect("loads");
        assert_eq!(loaded.len(), 2);
        let hits = loaded.search("borrow checker", 5);
        assert_eq!(hits[0].url.to_string(), "https://example.com/a");
        assert_eq!(loaded.documents()[0].summary, "How memory works.");
        let _ = std::fs::remove_file(&path);
    }

    /// A tool that has never crawled has an empty corpus, not a broken one.
    #[test]
    fn a_missing_file_is_an_empty_index_rather_than_an_error() {
        let index = load(&temp("definitely-absent.txt")).expect("no error");
        assert!(index.is_empty());
    }

    /// Better to refuse than to misread. A future format change must not
    /// silently produce a corpus of nonsense.
    #[test]
    fn a_foreign_file_is_refused_rather_than_misread() {
        let path = temp("foreign.txt");
        std::fs::write(&path, "some other program's file\nwith lines").expect("writes");
        assert!(load(&path).is_err());
        let _ = std::fs::remove_file(&path);
    }

    /// A replaced page must not come back from the file it was replaced in.
    #[test]
    fn a_replaced_document_is_not_written_out() {
        let path = temp("replaced.txt");
        let mut index = Index::new();
        index.add(&url("https://example.com/a"), "Old", "", "alpha content");
        index.add(&url("https://example.com/a"), "New", "", "beta content");
        save(&index, &path).expect("saves");

        let loaded = load(&path).expect("loads");
        assert!(
            loaded.search("alpha", 5).is_empty(),
            "the old text came back"
        );
        assert_eq!(loaded.search("beta", 5).len(), 1);
        let _ = std::fs::remove_file(&path);
    }

    /// Text with newlines and punctuation must not break the record framing.
    #[test]
    fn multiline_text_survives_the_framing() {
        let path = temp("multiline.txt");
        let mut index = Index::new();
        index.add(
            &url("https://example.com/a"),
            "Title",
            "",
            "First paragraph.\n\nSecond paragraph with, punctuation; and \"quotes\".",
        );
        save(&index, &path).expect("saves");
        let loaded = load(&path).expect("loads");
        assert_eq!(loaded.len(), 1);
        assert!(loaded.documents()[0].text.contains("Second paragraph"));
        assert!(loaded.documents()[0].text.contains('\n'));
        let _ = std::fs::remove_file(&path);
    }

    /// An interrupted save must not destroy the previous index.
    #[test]
    fn saving_replaces_atomically() {
        let path = temp("atomic.txt");
        let mut first = Index::new();
        first.add(&url("https://example.com/a"), "A", "", "original");
        save(&first, &path).expect("saves");

        let mut second = Index::new();
        second.add(&url("https://example.com/b"), "B", "", "replacement");
        save(&second, &path).expect("saves again");

        assert_eq!(load(&path).expect("loads").len(), 1);
        // No temporary left behind.
        assert!(!path.with_extension("tmp").exists());
        let _ = std::fs::remove_file(&path);
    }
}
