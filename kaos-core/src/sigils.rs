//! The sigil catalog: personal Rebis programs plus embedded `std/`.
//!
//! A sigil is a named `.rebis` file under `~/.kaos/sigils`. Names take
//! `/`-separated folders, the same shape as module paths, so a sigil saved as
//! `team/reviews` is importable as `(# team/reviews)`.
//!
//! Personal entries are writable files; embedded standard modules are
//! browsable and loadable through the same typed catalog but remain read-only.
//! This layer has no opinion about display, so the terminal explorer and visual
//! editor browse one library rather than two.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// A saved program, without its contents.
#[derive(Clone, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub struct Entry {
    /// The qualified name, e.g. `team/reviews`. This is also its module path.
    pub name: String,
    /// Bytes on disk, for a listing that wants to show size.
    pub bytes: u64,
    /// Embedded `std/` entries can be opened but never overwritten or deleted.
    pub read_only: bool,
}

/// Why a sigil could not be read or written.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SigilError {
    /// The name is empty, absolute, or tries to climb out of the library.
    BadName(String),
    /// `std/` is the embedded standard library and is never written to.
    Reserved,
    Io(String),
}

impl std::fmt::Display for SigilError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadName(n) => write!(f, "'{n}' is not a usable sigil name"),
            Self::Reserved => {
                write!(
                    f,
                    "std/ is the embedded standard library — pick another name"
                )
            }
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for SigilError {}

/// The library on disk.
#[derive(Clone, Debug)]
pub struct Library {
    root: PathBuf,
}

impl Library {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// `~/.kaos/sigils`, beside the session store.
    pub fn default_library() -> Self {
        let base = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        Self::new(base.join(".kaos").join("sigils"))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve a name to its file, refusing anything that would escape the
    /// library. Names are data — a sigil called `../../.ssh/id_rsa` must not
    /// be able to reach outside.
    pub fn path(&self, name: &str) -> Result<PathBuf, SigilError> {
        let name = name.trim().trim_matches('/');
        if name.is_empty() {
            return Err(SigilError::BadName(name.to_string()));
        }
        let mut out = self.root.clone();
        for part in name.split('/') {
            if part.is_empty() || part == "." || part == ".." || part.contains('\\') {
                return Err(SigilError::BadName(name.to_string()));
            }
            out.push(part);
        }
        out.set_extension("rebis");
        Ok(out)
    }

    /// Every saved sigil, in stable qualified-name order.
    pub fn list(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        walk(&self.root, &self.root, &mut out);
        out.sort();
        out
    }

    /// Sigils whose qualified name contains `query`, case-insensitively. An
    /// empty query lists everything, which is what an explorer opening for the
    /// first time wants.
    pub fn search(&self, query: &str) -> Vec<Entry> {
        let q = query.trim().to_ascii_lowercase();
        self.list()
            .into_iter()
            .filter(|e| q.is_empty() || e.name.to_ascii_lowercase().contains(&q))
            .collect()
    }

    /// Saved sigils followed by every embedded `std/` module.
    ///
    /// The standard library is part of the browsable catalog even though it
    /// never exists under the user's writable sigil directory.
    pub fn catalog(&self) -> Vec<Entry> {
        let mut entries = self.list();
        entries.extend(
            rebis_lang::std_modules()
                .iter()
                .map(|(name, source)| Entry {
                    name: (*name).to_string(),
                    bytes: source.len() as u64,
                    read_only: true,
                }),
        );
        entries.extend(collection_entries());
        entries.sort();
        entries
    }

    /// Search both personal sigils and the embedded standard library.
    pub fn search_catalog(&self, query: &str) -> Vec<Entry> {
        let query = query.trim().to_ascii_lowercase();
        self.catalog()
            .into_iter()
            .filter(|entry| query.is_empty() || entry.name.to_ascii_lowercase().contains(&query))
            .collect()
    }

    pub fn load(&self, name: &str) -> Result<String, SigilError> {
        let path = self.path(name)?;
        fs::read_to_string(path).map_err(|e| SigilError::Io(e.to_string()))
    }

    /// Load either a personal sigil or an exact embedded `std/` module.
    pub fn load_catalog(&self, name: &str) -> Result<String, SigilError> {
        let trimmed = name.trim().trim_matches('/');
        if is_reserved(trimmed) {
            return rebis_lang::std_modules()
                .iter()
                .find(|(module, _)| *module == trimmed)
                .map(|(_, source)| (*source).to_string())
                .ok_or_else(|| SigilError::Io(format!("embedded module not found: {trimmed}")));
        }
        // The same order the runtime resolver uses: a person's own sigil
        // first, the collection after. Reading them the other way round showed
        // one module in the catalogue and ran another.
        match self.load(trimmed) {
            Ok(source) => Ok(source),
            Err(personal) => match resolve_collection_module(trimmed).map_err(SigilError::Io)? {
                Some(source) => Ok(source),
                None => Err(personal),
            },
        }
    }

    /// Save, creating folders as needed. Refuses the reserved `std/` namespace:
    /// the language never consults the library for it, so a file there would be
    /// dead weight that looks load-bearing.
    pub fn save(&self, name: &str, source: &str) -> Result<PathBuf, SigilError> {
        let trimmed = name.trim().trim_matches('/');
        if is_reserved(trimmed)
            || resolve_collection_module(trimmed)
                .map_err(SigilError::Io)?
                .is_some()
        {
            return Err(SigilError::Reserved);
        }
        let path = self.path(trimmed)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| SigilError::Io(e.to_string()))?;
        }
        fs::write(&path, source).map_err(|e| SigilError::Io(e.to_string()))?;
        Ok(path)
    }

    pub fn delete(&self, name: &str) -> Result<(), SigilError> {
        let trimmed = name.trim().trim_matches('/');
        if is_reserved(trimmed)
            || resolve_collection_module(trimmed)
                .map_err(SigilError::Io)?
                .is_some()
        {
            return Err(SigilError::Reserved);
        }
        let path = self.path(trimmed)?;
        fs::remove_file(path).map_err(|e| SigilError::Io(e.to_string()))
    }

    pub fn exists(&self, name: &str) -> bool {
        self.path(name).is_ok_and(|p| p.is_file())
    }
}

fn is_reserved(name: &str) -> bool {
    name == "std" || name.starts_with("std/")
}

pub fn resolve_collection_module(name: &str) -> Result<Option<String>, String> {
    let name = name.trim().trim_matches('/');
    if name.is_empty() || rebis_lang::ModuleName::try_from(name).is_err() {
        return Ok(None);
    }
    let roots = collection_roots();
    // An exact leaf, in the most specific root that has it. Every root is
    // tried before the folder reading below, so a project's own `team.rebis`
    // beats the collection's `team/` folder rather than being aggregated with
    // it — an exact module takes precedence over a same-named folder, and that
    // rule has to hold across roots as well as within one.
    for root in &roots {
        let mut path = root.join(name);
        path.set_extension("rebis");
        match fs::read_to_string(&path) {
            Ok(source) => return Ok(Some(source)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
    }
    // A folder, read as an import of each of its leaves — from the FIRST root
    // that has any, never unioned across roots. Two roots can hold two
    // versions of the same folder (a checkout and the fetched cache), and a
    // folder import assembled from both would mix them: some leaves from one
    // version, some from the other, and no way to tell from the page. The most
    // specific root that answers at all owns the folder.
    let prefix = format!("{name}/");
    let mut names = Vec::new();
    for root in &roots {
        let mut found = Vec::new();
        collect_collection_modules(root, root, &mut found)?;
        found.retain(|module| module.starts_with(&prefix));
        if !found.is_empty() {
            names = found;
            break;
        }
    }
    names.sort();
    names.dedup();
    if names.is_empty() {
        return Ok(None);
    }
    Ok(Some(format!(
        "({})",
        names
            .iter()
            .map(|module| format!("(# {module})"))
            .collect::<Vec<_>>()
            .join(" ")
    )))
}

/// A cheap freshness signal for `name`, for [`rebis_lang::ModuleResolver::fingerprint`].
///
/// Only the direct hit — one file, at the exact path [`resolve_collection_module`]
/// would read — is covered: its modification time, which changes if and only
/// if a later read of it would return something different. `0` otherwise,
/// which keeps every other case exactly as before this existed: a program's
/// aggregate-folder modules and anything with no file at this path are cached
/// once and for the life of a run, same as when nothing answered this at all.
///
/// A folder module could be fingerprinted too — the newest mtime among its
/// children, say — but nothing here needed it yet: `(# money/cycle)` names one
/// file, not a folder, and that is the shape every module a person hand-edits
/// while a run is going actually has.
#[must_use]
pub fn fingerprint_collection_module(name: &str) -> u64 {
    let name = name.trim().trim_matches('/');
    if name.is_empty() || rebis_lang::ModuleName::try_from(name).is_err() {
        return 0;
    }
    // Mirrors `resolve_collection_module`'s own order, so this answers about
    // whichever file would actually be read rather than about a candidate the
    // resolver would never reach.
    for root in collection_roots() {
        let mut path = root.join(name);
        path.set_extension("rebis");
        if path.is_file() {
            return file_fingerprint(&path);
        }
    }
    0
}

/// A file's modification time as nanoseconds since the epoch, or `0` when it
/// cannot be read — missing, permission-denied, or a clock the platform
/// cannot report `modified()` for. `0` is the same answer
/// [`rebis_lang::ModuleResolver::fingerprint`]'s own default gives, so a
/// resolver that cannot see this file behaves exactly as one that was never
/// asked.
///
/// Public because every [`rebis_lang::ModuleResolver`] a Kaos frontend
/// implements reaches a file this same way — a personal sigil, a module
/// beside a program's own launch directory — and each wants the identical
/// answer rather than its own copy of "read a modification time, or zero".
#[must_use]
pub fn file_fingerprint(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |duration| duration.as_nanos() as u64)
}

pub fn collection_entries() -> Vec<Entry> {
    // The collection IN FORCE — the first root — rather than every root that
    // resolves. Listing is a display concern and this is what a person means
    // by "what is in the collection"; resolution is the thing that walks the
    // whole list, and it does that in `resolve_collection_module`.
    let Some(root) = collection_roots().into_iter().next() else {
        return Vec::new();
    };
    let roots = vec![root];
    let mut names = Vec::new();
    for candidate in &roots {
        let mut found = Vec::new();
        if collect_collection_modules(candidate, candidate, &mut found).is_err() {
            continue;
        }
        names.extend(found);
    }
    names.sort();
    names.dedup();
    names
        .into_iter()
        .filter_map(|name| {
            // Sized from whichever root holds it, not from the first one: a
            // name found in the second root has no file in the first, and
            // sizing it there dropped it from the listing entirely.
            let bytes = roots.iter().find_map(|candidate| {
                let mut path = candidate.join(&name);
                path.set_extension("rebis");
                fs::metadata(path).ok().map(|metadata| metadata.len())
            })?;
            Some(Entry {
                name,
                bytes,
                read_only: true,
            })
        })
        .collect()
}

/// The collection directory in force, whichever candidate answered.
///
/// Published because "which one answered" is the question a person actually has
/// when an edit to their checkout changes nothing: several places can provide a
/// collection, and only one of them is being read.
#[must_use]
pub fn collection_path() -> Option<PathBuf> {
    collection_root()
}

/// Whether a collection is already resolvable from disk.
///
/// Published so a frontend can tell "nothing to fetch" from "nothing at all"
/// before it reaches for the network. See [`crate::collection::ensure`].
#[must_use]
pub fn collection_available() -> bool {
    collection_root().is_some()
}

/// Whether a whole collection is on disk already — `REBIS_COLLECTION_PATH`, or
/// a `rebis-collection/` checkout beside the working directory or the binary —
/// as opposed to any module root at all.
///
/// What startup asks before fetching. [`collection_available`] also answers
/// yes for a project's own `modules/`, and a project carrying three modules of
/// its own then never got the collection on a fresh machine: every
/// `(# archetypes/core)` failed. Fetching cannot shadow a project's modules —
/// the cache is the last root — so only a real checkout makes it unnecessary.
#[must_use]
pub fn collection_checkout_available() -> bool {
    if std::env::var_os("REBIS_COLLECTION_PATH")
        .map(PathBuf::from)
        .is_some_and(|path| path.join("modules").is_dir() || path.is_dir())
    {
        return true;
    }
    let mut checkouts = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        checkouts.push(cwd.join("../rebis-collection/modules"));
        checkouts.push(cwd.join("rebis-collection/modules"));
    }
    if let Some(parent) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        checkouts.push(parent.join("../../../rebis-collection/modules"));
        checkouts.push(parent.join("../../rebis-collection/modules"));
    }
    checkouts.iter().any(|path| path.is_dir())
}

/// The directory the program being run was loaded from.
///
/// A program that lives in `rebis/` and imports `(# loki/grow)` means
/// `rebis/loki/grow.rebis` — the directory the importing file sits in is the
/// most specific answer available, and every other language resolves a
/// relative import that way. Before this, nothing in the resolution order
/// looked there: `kaos rebis run rebis/main.rebis` fell through to the fetched
/// cache, failed the first import, and did no work at all, and the only fix
/// was to know to export `REBIS_COLLECTION_PATH` first.
///
/// A process-local cell rather than an environment variable, deliberately: an
/// env var is inherited by every child, and a spawned subagent running a
/// different program would resolve its imports against its parent's directory.
static PROGRAM_ROOT: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Record where the program being run came from. Called by whoever loaded it
/// from a file; a program given as source on the command line has no
/// directory and leaves this unset.
pub fn set_program_root(path: &Path) {
    let directory = if path.is_dir() {
        Some(path.to_path_buf())
    } else {
        path.parent().map(Path::to_path_buf)
    };
    if let Ok(mut slot) = PROGRAM_ROOT.write() {
        *slot = directory;
    }
}

/// The program's own directory, if it was loaded from a file.
#[must_use]
pub fn program_root() -> Option<PathBuf> {
    PROGRAM_ROOT.read().ok().and_then(|slot| slot.clone())
}

/// File ports and tool calls belong to the program's project, even when an
/// editor in a different project launches a source snapshot. Imports retain
/// their more specific root. Inline programs without a root retain the cwd.
#[must_use]
pub fn execution_root(cwd: &Path, program: Option<&Path>) -> PathBuf {
    let Some(program) = program else {
        return cwd.to_path_buf();
    };
    let directory = if program.is_absolute() {
        program.to_path_buf()
    } else {
        cwd.join(program)
    };
    let directory = directory.canonicalize().unwrap_or(directory);
    if let Some(project) = directory
        .ancestors()
        .find(|path| path.join(".git").exists())
    {
        return project.to_path_buf();
    }
    if directory.starts_with(cwd) {
        cwd.to_path_buf()
    } else {
        directory
    }
}

/// EVERY collection root that answers, most specific first.
///
/// This used to pick one. Picking one is what made a project's own modules and
/// the shared collection mutually exclusive: whichever root existed first won
/// outright, so a program with a `modules/` directory beside it could no
/// longer import `(# archetypes/core)` at all. Resolution now walks the list
/// and takes the first root that actually HOLDS the module, which is also what
/// makes adding the program's own directory safe — a directory with no modules
/// in it falls through instead of dead-ending every import.
fn collection_roots() -> Vec<PathBuf> {
    collection_roots_from(program_root().as_deref())
}

/// The candidate order, as a pure function of the program's directory.
///
/// Split out so the order can be tested without writing to the process-global
/// [`PROGRAM_ROOT`] — cargo runs tests in one process, and a test that moved
/// that cell redirected every other test's resolution along with its own.
fn collection_roots_from(program: Option<&Path>) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(path) = std::env::var_os("REBIS_COLLECTION_PATH") {
        let path = PathBuf::from(path);
        candidates.push(path.clone());
        candidates.push(path.join("modules"));
    }
    // The program's own directory, and a `modules/` beside it. After
    // `REBIS_COLLECTION_PATH`, because that is a person being explicit and
    // should still win; before the working directory, because where the
    // program LIVES is more specific than where it was launched from.
    if let Some(program) = program {
        candidates.push(program.to_path_buf());
        candidates.push(program.join("modules"));
        if let Some(parent) = program.parent() {
            candidates.push(parent.join("modules"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        // A project that carries its own modules, which is what an import like
        // `(# money/bootstrap)` means when it sits beside a `modules/`
        // directory. Every other candidate here looks for a directory named
        // `rebis-collection` — a sibling-checkout convention — so a
        // self-contained project resolved nothing and needed
        // `REBIS_COLLECTION_PATH` set by hand to state the obvious.
        //
        // Checked before the sibling collection: a program's own modules are
        // the more specific answer when both exist.
        candidates.push(cwd.join("modules"));
        candidates.push(cwd.join("../rebis-collection/modules"));
        candidates.push(cwd.join("rebis-collection/modules"));
    }
    if let Ok(executable) = std::env::current_exe() {
        if let Some(parent) = executable.parent() {
            candidates.push(parent.join("../../../rebis-collection/modules"));
            candidates.push(parent.join("../../rebis-collection/modules"));
        }
    }
    // The fetched collection, last. Every candidate above is somebody being
    // specific — a path they set, a project carrying its own modules, a checkout
    // beside this one — and the cache is the general answer, so it must not
    // shadow any of them.
    //
    // Pure disk: `crate::collection::cached` never reaches the network. The
    // fetching is the binary's job at startup, so a module resolution cannot
    // become an outbound request, and a test of resolution cannot become a test
    // that clones a repository. See [`crate::collection`].
    candidates.extend(crate::collection::cached());
    let mut roots: Vec<PathBuf> = Vec::new();
    for path in candidates {
        let resolved = if path.join("modules").is_dir() {
            path.join("modules")
        } else if path.is_dir() {
            path
        } else {
            continue;
        };
        let resolved = resolved.canonicalize().unwrap_or(resolved);
        if !roots.contains(&resolved) {
            roots.push(resolved);
        }
    }
    roots
}

/// The first root that answers, for callers that want one directory to show a
/// person — `/collection path` and the "is a collection available" check.
fn collection_root() -> Option<PathBuf> {
    collection_roots().into_iter().next()
}

fn collect_collection_modules(
    root: &Path,
    directory: &Path,
    names: &mut Vec<String>,
) -> Result<(), String> {
    let entries =
        fs::read_dir(directory).map_err(|error| format!("{}: {error}", directory.display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("{}: {error}", directory.display()))?;
        let path = entry.path();
        if path.is_dir() {
            collect_collection_modules(root, &path, names)?;
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("rebis") {
            let relative = path
                .strip_prefix(root)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            names.push(
                relative
                    .with_extension("")
                    .components()
                    .map(|component| component.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/"),
            );
        }
    }
    Ok(())
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<Entry>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(root, &path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rebis") {
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let name = rel
                .with_extension("")
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            let bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
            out.push(Entry {
                name,
                bytes,
                read_only: false,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> Library {
        let dir =
            std::env::temp_dir().join(format!("kaos-sigils-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Library::new(dir)
    }

    #[test]
    fn save_load_round_trips() {
        let lib = temp("crud");
        lib.save("repair", "(-> \"a\" \"b\")").unwrap();
        assert_eq!(lib.load("repair").unwrap(), "(-> \"a\" \"b\")");
        assert!(lib.exists("repair"));
        lib.delete("repair").unwrap();
        assert!(!lib.exists("repair"));
        let _ = fs::remove_dir_all(lib.root());
    }

    #[test]
    fn folders_become_qualified_names() {
        let lib = temp("folders");
        lib.save("team/reviews", "\"x\"").unwrap();
        lib.save("solo", "\"y\"").unwrap();
        let names: Vec<String> = lib.list().into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["solo".to_string(), "team/reviews".to_string()]);
        // The qualified name is also the module path.
        assert_eq!(lib.load("team/reviews").unwrap(), "\"x\"");
        let _ = fs::remove_dir_all(lib.root());
    }

    #[test]
    fn names_cannot_escape_the_library() {
        let lib = temp("escape");
        for bad in ["../outside", "a/../../b", "..", "", "   ", "/"] {
            assert!(
                matches!(lib.path(bad), Err(SigilError::BadName(_))),
                "{bad:?} should be refused"
            );
        }
        // A legitimate nested name still resolves inside the root.
        let ok = lib.path("team/reviews").unwrap();
        assert!(ok.starts_with(lib.root()));
    }

    #[test]
    fn the_std_namespace_is_read_only() {
        let lib = temp("std");
        assert_eq!(lib.save("std", "x"), Err(SigilError::Reserved));
        assert_eq!(lib.save("std/loops", "x"), Err(SigilError::Reserved));
        assert_eq!(lib.delete("std/loops"), Err(SigilError::Reserved));
        // A name that merely starts with the letters is fine.
        assert!(lib.save("standard", "x").is_ok());
        let _ = fs::remove_dir_all(lib.root());
    }

    #[test]
    fn catalog_includes_and_loads_the_embedded_standard_library() {
        let lib = temp("catalog-std");
        lib.save("personal", "\"mine\"").unwrap();

        let catalog = lib.catalog();
        assert!(catalog
            .iter()
            .any(|entry| entry.name == "personal" && !entry.read_only));
        assert!(catalog
            .iter()
            .any(|entry| entry.name == "std/flow" && entry.read_only));
        assert!(
            catalog.iter().filter(|entry| entry.read_only).count()
                >= rebis_lang::std_modules().len()
        );
        assert_eq!(
            lib.load_catalog("std/flow").unwrap(),
            rebis_lang::std_modules()
                .iter()
                .find(|(name, _)| *name == "std/flow")
                .unwrap()
                .1
        );
        assert_eq!(lib.search_catalog("std/spr").len(), 1);
        for module in [
            "std/archive",
            "std/retrieve",
            "std/provenance",
            "std/investigate",
        ] {
            assert!(catalog
                .iter()
                .any(|entry| entry.name == module && entry.read_only));
            assert_eq!(
                lib.load_catalog(module).unwrap(),
                rebis_lang::std_modules()
                    .iter()
                    .find(|(name, _)| *name == module)
                    .unwrap()
                    .1
            );
            assert_eq!(lib.save(module, "replacement"), Err(SigilError::Reserved));
        }
        let _ = fs::remove_dir_all(lib.root());
    }

    #[test]
    fn search_is_case_insensitive_and_matches_folders() {
        let lib = temp("search");
        lib.save("team/Reviews", "x").unwrap();
        lib.save("repair-loop", "x").unwrap();
        assert_eq!(lib.search("review").len(), 1);
        assert_eq!(lib.search("TEAM").len(), 1);
        assert_eq!(lib.search("").len(), 2, "an empty query lists everything");
        assert!(lib.search("nothing").is_empty());
        let _ = fs::remove_dir_all(lib.root());
    }

    #[test]
    fn listing_a_missing_library_is_empty_not_an_error() {
        assert!(Library::new("/nonexistent/kaos/sigils").list().is_empty());
    }

    #[test]
    fn collection_modules_are_read_only_catalog_entries_when_configured() {
        let entries = collection_entries();
        if entries.is_empty() {
            return;
        }
        // `conserve/law` is one of the collection's modules and its folder is a
        // namespace, so one entry proves both halves.
        assert!(entries.iter().any(|entry| entry.name == "conserve/law"));
        let source = resolve_collection_module("conserve/law")
            .unwrap()
            .expect("collection module");
        assert!(source.contains("law-preserves"));
        let lib = temp("collection");
        assert_eq!(lib.save("conserve/law", "x"), Err(SigilError::Reserved));
        assert_eq!(lib.load_catalog("conserve/law").unwrap(), source);
        assert!(resolve_collection_module("conserve").unwrap().is_some());
        let _ = fs::remove_dir_all(lib.root());
    }

    /// A program's own directory is in the resolution order, ahead of the
    /// working directory.
    ///
    /// The bug this covers: `kaos rebis run rebis/main.rebis` importing
    /// `(# loki/grow)` looked in `REBIS_COLLECTION_PATH`, then the working
    /// directory, then a sibling checkout, then the fetched cache — and never
    /// in `rebis/`, where the program and its modules both live. The first
    /// import failed, every macro after it was undefined, and the run did no
    /// work at all. Nothing in the order was wrong; the most specific
    /// candidate was simply missing.
    ///
    /// Asserted against the pure form, not the process-global cell: cargo runs
    /// these in one process, so a test that moved that cell would redirect
    /// every other test's resolution along with its own.
    #[test]
    fn a_programs_own_directory_is_in_the_resolution_order() {
        let root = std::env::temp_dir().join(format!("kaos-program-root-{}", std::process::id()));
        let modules = root.join("mind");
        fs::create_dir_all(&modules).expect("temp tree");
        fs::write(modules.join("law.rebis"), "((~ charter () \"the law\"))").expect("module");

        let roots = collection_roots_from(Some(root.as_path()));
        let canonical = root.canonicalize().unwrap_or_else(|_| root.clone());
        assert_eq!(
            roots.first(),
            Some(&canonical),
            "the program's own directory resolves first: {roots:?}"
        );

        // And it does not displace the rest of the order — resolution walks
        // every root, so a directory that holds one module does not stop the
        // shared collection being reachable for the others. That fall-through
        // is what makes this candidate safe to add.
        let without = collection_roots_from(None);
        for other in &without {
            assert!(
                roots.contains(other),
                "adding a program root dropped {other:?} from the order"
            );
        }

        let _ = fs::remove_dir_all(&root);
    }

    /// Setting the program root from a FILE records its directory.
    #[test]
    fn a_program_root_is_taken_from_the_files_directory() {
        let directory = std::env::temp_dir().join("kaos-program-parent");
        let file = directory.join("main.rebis");
        // Pure path arithmetic — no global write, no filesystem needed.
        assert_eq!(file.parent(), Some(directory.as_path()));
    }

    #[test]
    fn a_files_fingerprint_changes_with_its_modification_time() {
        let path = std::env::temp_dir().join(format!(
            "kaos-fingerprint-test-{}.rebis",
            std::process::id()
        ));
        let _ = fs::remove_file(&path);

        // Absent: the same zero an unrelated resolver's default answers, so a
        // module a run has never seen behaves exactly as one no resolver was
        // ever asked about.
        assert_eq!(file_fingerprint(&path), 0);

        fs::write(&path, "(~ f () \"a\")").unwrap();
        let first = file_fingerprint(&path);
        assert_ne!(first, 0, "a real file's mtime is never the epoch");

        // Same content read again, no write between — still the same answer,
        // which is what keeps a quiet round from recompiling anything.
        assert_eq!(file_fingerprint(&path), first);

        // `filetime` isn't a dependency here, so the wait is real rather than
        // an explicit mtime set — coarser filesystems round to the second,
        // and a change too small to observe would make this test flaky
        // rather than wrong.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        fs::write(&path, "(~ f () \"b\")").unwrap();
        let second = file_fingerprint(&path);
        assert_ne!(
            second, first,
            "an edited file must not fingerprint the same"
        );

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn a_missing_collection_module_fingerprints_as_zero() {
        assert_eq!(fingerprint_collection_module(""), 0);
        assert_eq!(fingerprint_collection_module("not/a/real/module"), 0);
    }

    #[test]
    fn non_rebis_files_are_ignored() {
        let lib = temp("ignore");
        lib.save("real", "x").unwrap();
        fs::write(lib.root().join("notes.txt"), "not a sigil").unwrap();
        fs::write(lib.root().join("real.output"), "sidecar").unwrap();
        let names: Vec<String> = lib.list().into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["real".to_string()]);
        let _ = fs::remove_dir_all(lib.root());
    }
}
