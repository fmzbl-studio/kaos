//! The imaginary space of an Aeon, as something a person can see and tend.
//!
//! The planner already keeps the space (see [`crate::ritual`]): a `{ … }`
//! block in a mystery is a design note it reads and never casts, and
//! `(imagine draft)` is the dry run that reports what a draft would cast
//! without casting it. Those notes and drafts live scattered through the
//! Rebis an Aeon keeps — its rituals, the project's rituals, its genesis — so
//! this module gathers them into one list and gives each the handful of
//! things a person does to an idea:
//!
//! - **dry run** it: plan what it holds apart and read the rites it would
//!   cast, or the refusal it would meet — no rite applied, no model called;
//! - **edit** it in place, **realize** it (the braces or the `imagine` come
//!   off and its forms become part of the mystery), or **forget** it;
//! - **imagine** a new one into a ritual.
//!
//! Every change rewrites the file it lives in, and only after the edited
//! file still parses as Rebis. An idea is named `SOURCE#N` — `main#1`, the
//! first idea in the ritual `main`; `genesis#2` — and every change also
//! carries the text the person saw, so an idea that moved underneath them is
//! refused rather than clobbered. The shell (`kaos pleroma imaginary`), the
//! TUI (`/pleroma imaginary`) and both Multiverse interfaces call these same
//! functions.

use std::path::{Path, PathBuf};

use crate::ritual::{self, Officiant};
use crate::universes::{Registry, Universe};

/// The two shapes an idea takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `{ … }`: a design note. It plans to zero rites.
    Note,
    /// `(imagine draft)`: a draft the planner reports on and never casts.
    Draft,
}

impl Kind {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Draft => "draft",
        }
    }
}

/// Where an idea is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The name ideas are addressed by: a ritual's name, or `genesis`.
    pub name: String,
    /// What a person reads: `ritual main`, `project ritual main`, `genesis`.
    pub label: String,
    pub path: PathBuf,
}

/// One idea in the imaginary space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Idea {
    /// `SOURCE#N`, the address every command takes.
    pub id: String,
    pub kind: Kind,
    pub place: Place,
    /// The whole form as written: `{ … }` or `(imagine …)`.
    pub text: String,
    /// What it holds: the block's forms, or the draft.
    pub body: String,
    /// Byte span of [`Self::text`] in its file.
    pub span: (usize, usize),
    /// The line it starts on, from 1.
    pub line: usize,
}

impl Idea {
    /// Words alone: a note holding only quoted text, which has nothing to
    /// plan and nothing to realize.
    #[must_use]
    pub fn prose(&self) -> bool {
        match rebis_lang::parse(&self.text) {
            Ok(rebis_lang::Expr::Imaginary(items)) => items
                .iter()
                .all(|item| matches!(item, rebis_lang::Expr::Prompt(_))),
            _ => false,
        }
    }

    /// One line a person reads first.
    #[must_use]
    pub fn gist(&self) -> String {
        let flat = self.body.split_whitespace().collect::<Vec<_>>().join(" ");
        let flat = flat.trim_matches('"');
        if flat.chars().count() > 96 {
            format!("{}…", flat.chars().take(95).collect::<String>())
        } else {
            flat.to_string()
        }
    }
}

/// What a dry run found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reading {
    /// The rites it would cast, described, in order. None for prose.
    Rites(Vec<String>),
    /// The refusal it would meet.
    Refused(String),
    /// It asks a model, so a plan would show nothing true.
    Thinks,
}

impl Reading {
    /// The reading in a line or a few.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Rites(rites) if rites.is_empty() => "imagined 0 rites, nothing applied".into(),
            Self::Rites(rites) => {
                let mut out = format!("imagined {} rite(s), nothing applied", rites.len());
                for (n, rite) in rites.iter().enumerate() {
                    out.push_str(&format!("\n  {}. {rite}", n + 1));
                }
                out
            }
            Self::Refused(why) => format!("imagined, refused — nothing applied: {why}"),
            Self::Thinks => "it asks a model, so a dry run would spend nothing and show nothing \
                             true — realize it and enact the ritual to see what it decides"
                .into(),
        }
    }
}

/// Every place an Aeon writes Rebis that can hold ideas: the project's
/// rituals, the Aeon's own, and its genesis.
#[must_use]
pub fn places(universe: &Universe) -> Vec<Place> {
    let mut places = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if let Some(dir) = crate::root::Root::active().rituals() {
        for (name, path) in rebis_files(&dir) {
            seen.insert(name.clone());
            places.push(Place {
                label: format!("project ritual {name}"),
                name,
                path,
            });
        }
    }
    for (name, path) in crate::library::written(universe) {
        // A project's ritual shadows the Aeon's of the same name, as it does
        // for every read.
        if seen.insert(name.clone()) {
            places.push(Place {
                label: format!("ritual {name}"),
                name,
                path,
            });
        }
    }
    let genesis = universe.root.join("genesis.rebis");
    if genesis.is_file() {
        places.push(Place {
            name: "genesis".into(),
            label: "genesis".into(),
            path: genesis,
        });
    }
    places
}

/// Every idea in an Aeon, place by place, in the order written.
#[must_use]
pub fn ideas(universe: &Universe) -> Vec<Idea> {
    places(universe)
        .into_iter()
        .flat_map(|place| {
            let source = std::fs::read_to_string(&place.path).unwrap_or_default();
            found(&source, &place)
        })
        .collect()
}

/// The ideas in a piece of Rebis that lives in no file — a mystery as it was
/// proposed — addressed `NAME#N`. They can be read and dry run; edits need a
/// file, so they are for ideas found through [`ideas`].
#[must_use]
pub fn in_source(source: &str, name: &str) -> Vec<Idea> {
    let place = Place {
        name: name.into(),
        label: name.into(),
        path: PathBuf::new(),
    };
    found(source, &place)
}

/// One idea by its `SOURCE#N` address.
///
/// # Errors
///
/// Returns a message when no idea has that address.
pub fn find(universe: &Universe, id: &str) -> Result<Idea, String> {
    let id = id.trim();
    ideas(universe)
        .into_iter()
        .find(|idea| idea.id == id)
        .ok_or_else(|| {
            format!(
                "{} imagines nothing at {id:?} — `kaos pleroma imaginary` lists them",
                universe.name
            )
        })
}

/// Plan what an idea holds, apart, and say what it would do. Nothing is
/// applied and no model is called.
#[must_use]
pub fn dry_run(idea: &Idea, officiant: &Officiant) -> Reading {
    if idea.prose() {
        return Reading::Rites(Vec::new());
    }
    if ritual::thinks(&idea.body) {
        return Reading::Thinks;
    }
    match ritual::plan(&idea.body, officiant) {
        Ok(casting) => Reading::Rites(
            casting
                .rites
                .iter()
                .map(crate::rite::Rite::describe)
                .collect(),
        ),
        Err(why) => Reading::Refused(why),
    }
}

/// Replace an idea with `text`: a new idea, its forms realized, or nothing.
///
/// # Errors
///
/// Returns a message when the idea changed since `seen` was read, or the
/// edited file would no longer be Rebis.
fn rewrite(idea: &Idea, seen: &str, text: &str) -> Result<(), String> {
    let source = std::fs::read_to_string(&idea.place.path).map_err(|e| e.to_string())?;
    let (mut start, mut end) = idea.span;
    if source.get(start..end) != Some(seen) {
        return Err(format!(
            "{} changed since you read it — read it again",
            idea.id
        ));
    }
    if text.is_empty() {
        // An idea alone on its lines takes those lines with it, and one blank
        // line before it, so forgetting leaves no hole.
        let line_start = source[..start].rfind('\n').map_or(0, |n| n + 1);
        let line_end = source[end..]
            .find('\n')
            .map_or(source.len(), |n| end + n + 1);
        if source[line_start..start].trim().is_empty() && source[end..line_end].trim().is_empty() {
            start = line_start;
            end = line_end;
            if source[..start].ends_with("\n\n") {
                start -= 1;
            }
        }
    }
    let mut edited = String::with_capacity(source.len() + text.len());
    edited.push_str(&source[..start]);
    edited.push_str(text);
    edited.push_str(&source[end..]);
    if edited.trim().is_empty() {
        // The idea was the whole of its file: an empty file is no mystery,
        // but an empty ritual is still a ritual, so keep it as a blank list.
        edited = "()\n".into();
    }
    rebis_lang::parse(&edited)
        .map_err(|error| format!("that would leave {} unreadable: {error}", idea.place.label))?;
    crate::atomic_write(&idea.place.path, &edited)
}

/// Write `text` in an idea's place. `text` is held the way [`block`] holds it.
///
/// # Errors
///
/// As `rewrite`, or for empty text.
pub fn edit(universe: &Universe, id: &str, seen: &str, text: &str) -> Result<Idea, String> {
    let idea = find(universe, id)?;
    let held = match idea.kind {
        Kind::Note => block(text)?,
        Kind::Draft => format!("(imagine {})", text.trim()),
    };
    rewrite(&idea, seen, &held)?;
    find(universe, id)
}

/// Bring an idea out of the space: its forms become part of the mystery and
/// are cast with it from now on.
///
/// # Errors
///
/// Prose cannot be realized; otherwise as `rewrite`.
pub fn realize(universe: &Universe, id: &str, seen: &str) -> Result<String, String> {
    let idea = find(universe, id)?;
    if idea.prose() {
        return Err(format!(
            "{} is words alone — write a rite into it before it can be realized",
            idea.id
        ));
    }
    let body = idea.body.trim();
    let body = body.strip_prefix(['\'', '`']).unwrap_or(body);
    rewrite(&idea, seen, body)?;
    Ok(format!(
        "{} realized into {}: it is cast with it from now on",
        idea.id, idea.place.label
    ))
}

/// Let an idea go.
///
/// # Errors
///
/// As `rewrite`.
pub fn forget(universe: &Universe, id: &str, seen: &str) -> Result<String, String> {
    let idea = find(universe, id)?;
    rewrite(&idea, seen, "")?;
    Ok(format!("{} forgotten from {}", idea.id, idea.place.label))
}

/// Imagine a new note at the end of a ritual — the Aeon's own, created when
/// it does not exist yet. A file of notes plans to nothing, so a new ritual
/// made this way is safe to keep.
///
/// # Errors
///
/// Returns a message for an empty name or text, or a file that cannot be
/// written.
pub fn imagine(universe: &Universe, ritual: &str, text: &str) -> Result<Idea, String> {
    let ritual = ritual.trim().trim_end_matches(".rebis");
    if ritual.is_empty() {
        return Err("name the ritual the idea goes in".into());
    }
    let held = block(text)?;
    let place = places(universe)
        .into_iter()
        .find(|place| place.name == ritual || place.name == Registry::slug(ritual));
    let (path, source) = match &place {
        Some(place) => (
            place.path.clone(),
            std::fs::read_to_string(&place.path).unwrap_or_default(),
        ),
        None => (
            universe
                .rituals_dir()
                .join(format!("{}.rebis", Registry::slug(ritual))),
            String::new(),
        ),
    };
    let mut edited = source.trim_end().to_string();
    if !edited.is_empty() {
        edited.push_str("\n\n");
    }
    edited.push_str(&held);
    edited.push('\n');
    rebis_lang::parse(&edited).map_err(|error| format!("that would not be Rebis: {error}"))?;
    crate::atomic_write(&path, &edited)?;
    ideas(universe)
        .into_iter()
        .rfind(|idea| idea.place.path == path)
        .ok_or_else(|| "the idea was written but could not be read back".into())
}

/// The `{ … }` block `text` is held as: Rebis forms (text that opens with
/// `(` or `{` and parses) are kept as forms, anything else as a quoted note.
///
/// # Errors
///
/// Returns a message for empty text.
pub fn block(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("an imaginary space needs an expression".into());
    }
    let held = match rebis_lang::parse(text) {
        Ok(rebis_lang::Expr::Imaginary(_)) if text.starts_with('{') => text.to_string(),
        Ok(_) if text.starts_with('(') => format!("{{ {text} }}"),
        _ => format!("{{ {} }}", quoted(text)),
    };
    rebis_lang::parse(&held)
        .map_err(|error| format!("that is not an idea Rebis can hold: {error}"))?;
    Ok(held)
}

fn rebis_files(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut files: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|kind| kind == "rebis"))
                .filter_map(|path| Some((path.file_stem()?.to_string_lossy().into_owned(), path)))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files
}

/// The outermost ideas in `source`. Strings and `;` comments are text, so a
/// brace or an `(imagine` inside one is not an idea; an idea inside another
/// belongs to it and is not listed apart.
fn found(source: &str, place: &Place) -> Vec<Idea> {
    let bytes = source.as_bytes();
    let mut ideas = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => i = past_string(bytes, i),
            b';' => i = past_comment(bytes, i),
            b'{' => {
                let end = closing(bytes, i, b'{', b'}');
                push(&mut ideas, source, place, Kind::Note, i, end);
                i = end;
            }
            b'(' if is_imagine(bytes, i) => {
                let end = closing(bytes, i, b'(', b')');
                push(&mut ideas, source, place, Kind::Draft, i, end);
                i = end;
            }
            _ => i += 1,
        }
    }
    ideas
}

fn push(ideas: &mut Vec<Idea>, source: &str, place: &Place, kind: Kind, start: usize, end: usize) {
    let text = &source[start..end];
    let body = match kind {
        Kind::Note => text.strip_prefix('{').and_then(|t| t.strip_suffix('}')),
        Kind::Draft => text
            .strip_prefix('(')
            .and_then(|t| t.strip_suffix(')'))
            .and_then(|t| t.trim_start().strip_prefix("imagine")),
    }
    .unwrap_or(text)
    .trim()
    .to_string();
    ideas.push(Idea {
        id: format!("{}#{}", place.name, ideas.len() + 1),
        kind,
        place: place.clone(),
        text: text.to_string(),
        body,
        span: (start, end),
        line: source[..start].matches('\n').count() + 1,
    });
}

fn is_imagine(bytes: &[u8], open: usize) -> bool {
    let mut j = open + 1;
    while bytes.get(j).is_some_and(u8::is_ascii_whitespace) {
        j += 1;
    }
    bytes[j..].starts_with(b"imagine")
        && bytes
            .get(j + 7)
            .is_none_or(|b| b.is_ascii_whitespace() || *b == b')')
}

fn past_string(bytes: &[u8], open: usize) -> usize {
    let mut i = open + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

fn past_comment(bytes: &[u8], at: usize) -> usize {
    bytes[at..]
        .iter()
        .position(|b| *b == b'\n')
        .map_or(bytes.len(), |n| at + n + 1)
}

/// Just past the delimiter that closes the one at `open`.
fn closing(bytes: &[u8], open: usize, up: u8, down: u8) -> usize {
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            i = past_string(bytes, i);
            continue;
        }
        if b == b';' {
            i = past_comment(bytes, i);
            continue;
        }
        if b == up {
            depth += 1;
        } else if b == down {
            depth -= 1;
            if depth == 0 {
                return i + 1;
            }
        }
        i += 1;
    }
    bytes.len()
}

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => {}
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aeon(ritual: &str) -> Universe {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let universe = Universe {
            id: "dream".into(),
            name: "Dream".into(),
            root: std::env::temp_dir().join(format!(
                "kaos-imaginary-{}-{}-{n}",
                std::process::id(),
                crate::stamp()
            )),
        };
        std::fs::create_dir_all(universe.rituals_dir()).unwrap();
        std::fs::write(universe.rituals_dir().join("main.rebis"), ritual).unwrap();
        universe
    }

    const MAIN: &str = "((# pleroma)\n ; a { brace in a comment is not an idea\n (proclaim \"a {real} line\")\n { \"watch the fee schedule\" }\n { (emanate \"T\" \"probe\") { \"nested\" } }\n (imagine (crew \"Ledger\" \"Make billing honest.\")))\n";

    #[test]
    fn a_mystery_holds_ideas_of_its_own() {
        let ideas = in_source(
            "(fact \"a\" \"b\")\n{ \"why: keep it small\" }\n(imagine (fact \"c\" \"d\"))",
            "mystery",
        );
        assert_eq!(
            ideas.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            ["mystery#1", "mystery#2"]
        );
        assert_eq!(ideas[1].kind, Kind::Draft);
        assert_eq!(ideas[1].line, 3);
    }

    #[test]
    fn notes_and_drafts_are_found_outside_strings_and_comments() {
        let universe = aeon(MAIN);
        let found = ideas(&universe);
        let ids: Vec<(&str, Kind)> = found.iter().map(|i| (i.id.as_str(), i.kind)).collect();
        assert_eq!(
            ids,
            [
                ("main#1", Kind::Note),
                ("main#2", Kind::Note),
                ("main#3", Kind::Draft)
            ],
            "{found:#?}"
        );
        assert!(found[0].prose());
        assert_eq!(found[0].gist(), "watch the fee schedule");
        assert!(!found[1].prose());
        assert_eq!(found[1].line, 5);
        assert_eq!(found[2].body, "(crew \"Ledger\" \"Make billing honest.\")");
    }

    #[test]
    fn realize_unwraps_forget_removes_and_both_keep_rebis() {
        let universe = aeon(MAIN);
        let note = find(&universe, "main#2").unwrap();
        assert!(realize(
            &universe,
            "main#1",
            &find(&universe, "main#1").unwrap().text
        )
        .unwrap_err()
        .contains("words alone"));
        realize(&universe, "main#2", &note.text).unwrap();
        let source = std::fs::read_to_string(universe.rituals_dir().join("main.rebis")).unwrap();
        assert!(
            source.contains(" (emanate \"T\" \"probe\") { \"nested\" }\n"),
            "{source}"
        );
        // The nested note is now an idea of its own; the draft follows it.
        let draft = ideas(&universe)
            .into_iter()
            .find(|i| i.kind == Kind::Draft)
            .unwrap();
        forget(&universe, &draft.id, &draft.text).unwrap();
        let source = std::fs::read_to_string(universe.rituals_dir().join("main.rebis")).unwrap();
        assert!(!source.contains("imagine"));
        // Sharing its line with the list's close, the draft leaves the line.
        assert!(source.ends_with(" { \"nested\" }\n )\n"), "{source:?}");
        // Alone on its lines, an idea takes them and the blank before it.
        let alone = imagine(&universe, "main", "a passing thought").unwrap();
        forget(&universe, &alone.id, &alone.text).unwrap();
        let after = std::fs::read_to_string(universe.rituals_dir().join("main.rebis")).unwrap();
        assert_eq!(after, source.trim_end().to_string() + "\n");
        rebis_lang::parse(&source).unwrap();
    }

    #[test]
    fn a_stale_edit_is_refused_and_imagine_appends_or_creates() {
        let universe = aeon(MAIN);
        assert!(
            edit(&universe, "main#1", "{ \"something else\" }", "new words")
                .unwrap_err()
                .contains("changed since")
        );
        let seen = find(&universe, "main#1").unwrap().text;
        let edited = edit(&universe, "main#1", &seen, "new \"words\"").unwrap();
        assert_eq!(edited.text, "{ \"new \\\"words\\\"\" }");

        let added = imagine(&universe, "main", "(emanate \"U\" \"later\")").unwrap();
        assert_eq!(added.id, "main#4");
        assert_eq!(added.text, "{ (emanate \"U\" \"later\") }");
        let fresh = imagine(&universe, "Sketches", "a half-formed rule").unwrap();
        assert_eq!(fresh.id, "sketches#1");
        assert!(imagine(&universe, "sketches", "   ").is_err());
    }
}
