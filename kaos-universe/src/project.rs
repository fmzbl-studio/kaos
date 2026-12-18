//! A Pleroma kept in a repository: its manifest, its dependencies, and the
//! commands that only make sense for one — `init`, `check`, `test`, `deps`.
//!
//! The manifest (`.pleroma/manifest.rebis`) is Rebis, evaluated by a host
//! of its own that plans nothing and fires no model: every form is a
//! declaration — what the project is, what it builds on. See
//! `(# pleroma/manifest)`.
//!
//! A dependency is another project: a directory holding `.pleroma/`, named
//! by a path relative to this one or by a git url pinned to a revision. Its
//! `modules/` become importable here, and its own dependencies after it, so a
//! Pleroma is built on another the way a crate is built on a crate —
//! without either seeing the other's Archons.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::command::Ink;
use crate::root::Root;

/// How deep dependencies of dependencies are followed. A cycle is cut by the
/// visited set long before this; the bound is for a chain nobody meant.
const DEEPEST: usize = 8;

/// What a manifest declares.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    pub name: String,
    pub purpose: String,
    pub depends: Vec<Dependency>,
    pub uses_collection: bool,
    pub default_model: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dependency {
    /// What the project calls it.
    pub name: String,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A project directory, relative to the one that depends on it.
    Path(String),
    /// A repository, and the revision it is pinned to.
    Git { url: String, rev: String },
}

impl Dependency {
    /// The project directory this dependency lives in, when it is on disk.
    #[must_use]
    pub fn dir(&self, from: &Root) -> Option<PathBuf> {
        let project = from.project()?;
        match &self.source {
            Source::Path(path) => Some(project.join(path)),
            Source::Git { rev, .. } => Some(from.state().join("deps").join(format!(
                "{}@{}",
                crate::universes::Registry::slug(&self.name),
                rev.chars().take(12).collect::<String>()
            ))),
        }
    }
}

/// Read a project's manifest.
///
/// # Errors
///
/// Returns a message when the root is not a project, or its manifest does not
/// parse or declares something it cannot.
pub fn manifest(root: &Root) -> Result<Manifest, String> {
    let path = root.manifest().ok_or("this is not a project Pleroma")?;
    let source = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    read_manifest(&source)
}

/// Evaluate a manifest's source.
///
/// # Errors
///
/// Returns the parse error, a refusal, or a runtime diagnostic.
pub fn read_manifest(source: &str) -> Result<Manifest, String> {
    let expression = rebis_lang::parse(&format!("((# pleroma/manifest) {source})"))
        .map_err(|error| format!("manifest: {error}"))?;
    let host = ManifestHost {
        manifest: RefCell::new(Manifest::default()),
        failure: RefCell::new(None),
    };
    let result = rebis_lang::orchestrate_with_limits(
        &expression,
        &mut rebis_lang::Record::from_texts::<&str>(&[]),
        &host,
        &Framework,
        rebis_lang::RuntimeLimits::standard().with_model_calls(256),
        &mut |_| {},
    );
    if let Some(failure) = host.failure.into_inner() {
        return Err(format!("manifest: {failure}"));
    }
    if let Some(diagnostic) = result.diagnostics.first() {
        return Err(format!("manifest: {diagnostic}"));
    }
    Ok(host.manifest.into_inner())
}

/// The framework alone — what a manifest may import.
struct Framework;
impl rebis_lang::ModuleResolver for Framework {
    fn resolve(&self, module: &rebis_lang::ModuleName) -> Result<Option<String>, String> {
        Ok(crate::library::bundled(module.as_str()).map(str::to_string))
    }
}

struct ManifestHost {
    manifest: RefCell<Manifest>,
    failure: RefCell<Option<String>>,
}

impl rebis_lang::Oracle for ManifestHost {
    fn fire(&self, prompt: &str) -> Option<String> {
        match self.declare(prompt) {
            Ok(answer) => Some(answer),
            Err(error) => {
                self.failure.borrow_mut().get_or_insert(error);
                None
            }
        }
    }
}

impl ManifestHost {
    fn declare(&self, prompt: &str) -> Result<String, String> {
        let (verb, fields) = crate::ritual::fields_of(prompt)
            .ok_or("a manifest declares; it fires no models — use (# pleroma/manifest)")?;
        let get = |key: &str| fields.get(key).cloned().unwrap_or_default();
        let mut manifest = self.manifest.borrow_mut();
        match verb.as_str() {
            "project" => {
                manifest.name = get("name");
                manifest.purpose = get("purpose");
            }
            "depends" => {
                let name = get("as");
                if name.trim().is_empty() {
                    return Err("a dependency needs a name".into());
                }
                let source = if get("git").trim().is_empty() {
                    let path = get("path");
                    if path.trim().is_empty() {
                        return Err(format!("dependency {name:?} names no path or git url"));
                    }
                    Source::Path(path)
                } else {
                    let rev = get("rev");
                    if rev.trim().is_empty() {
                        return Err(format!(
                            "dependency {name:?} must be pinned to a revision; a moving branch would make this project mean something different tomorrow"
                        ));
                    }
                    Source::Git {
                        url: get("git"),
                        rev,
                    }
                };
                manifest.depends.retain(|dep| dep.name != name);
                manifest.depends.push(Dependency { name, source });
            }
            "uses-collection" => manifest.uses_collection = true,
            "default-model" => manifest.default_model = get("model"),
            other => return Err(format!("a manifest cannot declare {other:?}")),
        }
        Ok(verb)
    }
}

/// Where a project's modules are looked for, most specific first: its own,
/// then each dependency's with that dependency's own after it. And whether
/// the machine's collection is visible — only when the project said so.
///
/// A dependency that is missing or unreadable contributes nothing rather than
/// failing every plan; `kaos pleroma check` and `deps` report it.
#[must_use]
pub fn module_roots(root: &Root) -> (Vec<PathBuf>, bool) {
    let mut roots = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let collection = walk(root, 0, &mut roots, &mut seen);
    (roots, collection)
}

fn walk(
    root: &Root,
    depth: usize,
    roots: &mut Vec<PathBuf>,
    seen: &mut std::collections::BTreeSet<PathBuf>,
) -> bool {
    let Some(project) = root.project() else {
        return false;
    };
    let key = project
        .canonicalize()
        .unwrap_or_else(|_| project.to_path_buf());
    if depth > DEEPEST || !seen.insert(key) {
        return false;
    }
    if let Some(modules) = root.modules() {
        roots.push(modules);
    }
    let Ok(manifest) = manifest(root) else {
        return false;
    };
    for dependency in &manifest.depends {
        if let Some(dir) = dependency.dir(root) {
            // A dependency's own `(uses-collection)` is its business, not its
            // dependents': what this project resolves stays this project's say.
            walk(&Root::Project(dir), depth + 1, roots, seen);
        }
    }
    manifest.uses_collection && depth == 0
}

/// Fetch every git dependency that is not on disk yet, at its pinned revision.
///
/// # Errors
///
/// Returns the first dependency that could not be fetched.
pub fn fetch(root: &Root) -> Result<Vec<String>, String> {
    let manifest = manifest(root)?;
    let mut lines = Vec::new();
    for dependency in &manifest.depends {
        let dir = dependency.dir(root).ok_or("not a project")?;
        match &dependency.source {
            Source::Path(path) => {
                let state = if dir
                    .join(crate::root::DIR)
                    .join(crate::root::MANIFEST)
                    .is_file()
                {
                    "found"
                } else {
                    "MISSING — no .pleroma/manifest.rebis there"
                };
                lines.push(format!("{} → {path} ({state})", dependency.name));
            }
            Source::Git { url, rev } => {
                if dir.is_dir() {
                    lines.push(format!(
                        "{} → {url} @ {rev} (already fetched)",
                        dependency.name
                    ));
                    continue;
                }
                std::fs::create_dir_all(dir.parent().unwrap_or(&dir)).map_err(|e| e.to_string())?;
                let git = |args: &[&str], cwd: &Path| -> Result<(), String> {
                    let done = std::process::Command::new("git")
                        .args(args)
                        .current_dir(cwd)
                        .output()
                        .map_err(|e| e.to_string())?;
                    if done.status.success() {
                        Ok(())
                    } else {
                        Err(String::from_utf8_lossy(&done.stderr).trim().to_string())
                    }
                };
                let parent = dir.parent().unwrap_or(&dir).to_path_buf();
                let target = dir.to_string_lossy().into_owned();
                git(&["clone", "--quiet", url, &target], &parent)
                    .and_then(|()| git(&["checkout", "--quiet", rev], &dir))
                    .map_err(|error| {
                        let _ = std::fs::remove_dir_all(&dir);
                        format!("{}: {error}", dependency.name)
                    })?;
                lines.push(format!("{} → {url} @ {rev} (fetched)", dependency.name));
            }
        }
    }
    Ok(lines)
}

// ── commands ─────────────────────────────────────────────────────────────

/// `kaos pleroma init [DIR]`.
///
/// # Errors
///
/// Returns a message when the directory already holds a project.
pub fn init_command(rest: &str, ink: Ink) -> Result<String, String> {
    let dir = if rest.trim().is_empty() {
        std::env::current_dir().map_err(|e| e.to_string())?
    } else {
        PathBuf::from(rest.trim())
    };
    let root = Root::init(&dir, "")?;
    let project = root.project().unwrap_or(&dir).display().to_string();
    Ok(format!(
        "\n  {} {}\n\n  {}\n  {}\n\n  {}\n  {}\n  {}\n  {}\n",
        ink.title("✦ PLEROMA"),
        ink.strong(&project),
        ink.faint(".pleroma/ holds the manifest, modules, mysteries and trials;"),
        ink.faint(".pleroma/state/ holds what it does, and is git-ignored."),
        "kaos pleroma check      type-check every module, mystery and trial",
        "kaos pleroma test       run the trials in .pleroma/tests",
        "kaos pleroma up         cast rituals/main.rebis, the declared world",
        "kaos pleroma run        the Demiurge: a background host for this project alone",
    ))
}

/// `kaos pleroma root` — which Pleroma a command here acts in.
#[must_use]
pub fn root_command(ink: Ink) -> String {
    let root = Root::active();
    let mut out = format!(
        "\n  {} {}\n",
        ink.title("✦ ROOT"),
        ink.strong(&root.describe())
    );
    let _ = writeln!(
        out,
        "  {} {}",
        ink.faint("gods"),
        root.god_store().display()
    );
    if root.project().is_some() {
        match manifest(&root) {
            Ok(manifest) => {
                let _ = writeln!(
                    out,
                    "  {} {} — {}",
                    ink.faint("project"),
                    manifest.name,
                    manifest.purpose
                );
                for dependency in &manifest.depends {
                    let _ = writeln!(
                        out,
                        "  {} {} {}",
                        ink.faint("depends"),
                        dependency.name,
                        dependency
                            .dir(&root)
                            .map(|dir| dir.display().to_string())
                            .unwrap_or_default()
                    );
                }
                if manifest.uses_collection {
                    let _ = writeln!(
                        out,
                        "  {} the machine's rebis collection",
                        ink.faint("uses")
                    );
                }
            }
            Err(error) => {
                let _ = writeln!(out, "  {} {error}", ink.warn("manifest"));
            }
        }
    }
    out
}

/// One `.rebis` file a project carries, and what kind of file it is.
struct Unit {
    path: PathBuf,
    kind: &'static str,
}

fn units(root: &Root) -> Vec<Unit> {
    fn rebis_files(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                rebis_files(&path, out);
            } else if path.extension().is_some_and(|kind| kind == "rebis") {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    for (dir, kind) in [
        (root.modules(), "module"),
        (root.rituals(), "ritual"),
        (root.tests(), "test"),
    ] {
        let mut files = Vec::new();
        if let Some(dir) = dir {
            rebis_files(&dir, &mut files);
        }
        out.extend(files.into_iter().map(|path| Unit { path, kind }));
    }
    out
}

/// Type-check one file with every import resolved the way a plan would.
fn check_unit(unit: &Unit, modules: &crate::library::Modules) -> Result<usize, String> {
    let source = std::fs::read_to_string(&unit.path).map_err(|e| e.to_string())?;
    let parsed = rebis_lang::parse(&source).map_err(|error| error.to_string())?;
    let prelude = if unit.kind == "test" {
        "(# pleroma/test)"
    } else {
        ""
    };
    let wrapped = rebis_lang::parse(&format!("((# pleroma) {prelude} {source})"))
        .map_err(|error| error.to_string())?;
    drop(parsed);
    let merged = rebis_lang::resolve_modules_checked(&wrapped, modules).map_err(|errors| {
        errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    let diagnostics = rebis_lang::typecheck(&merged);
    if let Some(first) = diagnostics.first() {
        return Err(first.message.clone());
    }
    let declared = rebis_lang::signatures(&merged).len();
    Ok(declared)
}

/// `kaos pleroma check` — every module, mystery and trial type-checks, every
/// ritual plans, the manifest reads and its dependencies are there.
///
/// # Errors
///
/// Returns the report when anything failed, so the exit status says so.
pub fn check_command(_rest: &str, ink: Ink) -> Result<String, String> {
    let root = Root::active();
    if root.project().is_none() {
        return Err("not inside a project Pleroma; `kaos pleroma init` makes one".into());
    }
    let mut out = format!(
        "\n  {} {}\n\n",
        ink.title("✦ CHECK"),
        ink.strong(&root.describe())
    );
    let mut failed = 0usize;
    match manifest(&root) {
        Ok(manifest) => {
            let _ = writeln!(out, "  {} manifest · {}", ink.mark("✓"), manifest.name);
            for dependency in &manifest.depends {
                let there = dependency.dir(&root).is_some_and(|dir| {
                    dir.join(crate::root::DIR)
                        .join(crate::root::MANIFEST)
                        .is_file()
                });
                if there {
                    let _ = writeln!(out, "  {} depends {}", ink.mark("✓"), dependency.name);
                } else {
                    failed += 1;
                    let _ = writeln!(
                        out,
                        "  {} depends {} — not on disk; `kaos pleroma deps` fetches git dependencies",
                        ink.warn("✗"),
                        dependency.name
                    );
                }
            }
        }
        Err(error) => {
            failed += 1;
            let _ = writeln!(out, "  {} {error}", ink.warn("✗"));
        }
    }
    let registry = crate::multiverse::Catalog::open()?.open_one().registry()?;
    let universe = registry.active();
    let modules = crate::library::Modules::for_universe(&universe);
    let cosmos = crate::cosmos::Cosmos::read(&registry);
    let officiant = crate::ritual::Officiant {
        registry: &registry,
        cosmos: &cosmos,
        universe: universe.clone(),
        god: String::new(),
        by: "check".into(),
    };
    let meta = root.meta().unwrap_or_default();
    for unit in units(&root) {
        let shown = unit
            .path
            .strip_prefix(&meta)
            .unwrap_or(&unit.path)
            .display()
            .to_string();
        match check_unit(&unit, &modules) {
            Ok(declared) => {
                let planned = if unit.kind == "ritual" {
                    let source = std::fs::read_to_string(&unit.path).unwrap_or_default();
                    match crate::ritual::plan(&source, &officiant) {
                        Ok(casting) => format!(" · plans {} rite(s)", casting.rites.len()),
                        Err(error) => {
                            failed += 1;
                            let _ = writeln!(
                                out,
                                "  {} {shown} — does not plan: {error}",
                                ink.warn("✗")
                            );
                            continue;
                        }
                    }
                } else {
                    String::new()
                };
                let _ = writeln!(
                    out,
                    "  {} {shown} · {declared} signature(s){planned}",
                    ink.mark("✓")
                );
            }
            Err(error) => {
                failed += 1;
                let _ = writeln!(out, "  {} {shown} — {error}", ink.warn("✗"));
            }
        }
    }
    if failed == 0 {
        let _ = writeln!(out, "\n  {}", ink.faint("everything checks"));
        Ok(out)
    } else {
        let _ = writeln!(out, "\n  {failed} problem(s)");
        Err(out)
    }
}

/// `kaos pleroma test [NAME]` — run the project's trials.
///
/// # Errors
///
/// Returns the report when a test failed or a test file could not run.
pub fn test_command(filter: &str, ink: Ink) -> Result<String, String> {
    let root = Root::active();
    let dir = root
        .tests()
        .ok_or("not inside a project Pleroma; `kaos pleroma init` makes one")?;
    let registry = crate::multiverse::Catalog::open()?.open_one().registry()?;
    let universe = registry.active();
    let cosmos = crate::cosmos::Cosmos::read(&registry);
    let officiant = crate::ritual::Officiant {
        registry: &registry,
        cosmos: &cosmos,
        universe,
        god: String::new(),
        by: "test".into(),
    };
    let mut out = format!(
        "\n  {} {}\n\n",
        ink.title("✦ TEST"),
        ink.strong(&root.describe())
    );
    let (mut passed, mut failed) = (0usize, 0usize);
    let files: Vec<Unit> = units(&root)
        .into_iter()
        .filter(|unit| unit.kind == "test")
        .collect();
    if files.is_empty() {
        let _ = writeln!(out, "  {} no tests in {}", ink.faint("·"), dir.display());
    }
    for unit in files {
        let source = std::fs::read_to_string(&unit.path).map_err(|e| e.to_string())?;
        let shown = unit
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        match run_tests(&source, &officiant) {
            Ok(outcomes) => {
                for outcome in outcomes.iter().filter(|outcome| {
                    filter.trim().is_empty() || outcome.name.contains(filter.trim())
                }) {
                    if outcome.passed() {
                        passed += 1;
                        let _ = writeln!(out, "  {} {shown} · {}", ink.mark("✓"), outcome.name);
                    } else {
                        failed += 1;
                        let _ = writeln!(out, "  {} {shown} · {}", ink.warn("✗"), outcome.name);
                        for failure in &outcome.failures {
                            let _ = writeln!(out, "      {failure}");
                        }
                    }
                }
            }
            Err(error) => {
                failed += 1;
                let _ = writeln!(out, "  {} {shown} — could not run: {error}", ink.warn("✗"));
            }
        }
    }
    let _ = writeln!(out, "\n  {passed} passed · {failed} failed");
    if failed == 0 {
        Ok(out)
    } else {
        Err(out)
    }
}

/// Run a test file's source: the framework's test module is always in scope.
///
/// # Errors
///
/// See [`crate::ritual::test`].
pub fn run_tests(
    source: &str,
    officiant: &crate::ritual::Officiant,
) -> Result<Vec<crate::ritual::TestOutcome>, String> {
    crate::ritual::test(&format!("((# pleroma/test)\n{source})"), officiant)
}

/// `kaos pleroma deps` — fetch git dependencies; report path ones.
///
/// # Errors
///
/// Returns the first dependency that could not be fetched.
pub fn deps_command(ink: Ink) -> Result<String, String> {
    let root = Root::active();
    if root.project().is_none() {
        return Err("not inside a project Pleroma".into());
    }
    let lines = fetch(&root)?;
    let mut out = format!(
        "\n  {} {}\n\n",
        ink.title("✦ DEPENDENCIES"),
        ink.strong(&root.describe())
    );
    if lines.is_empty() {
        let _ = writeln!(out, "  {} none declared", ink.faint("·"));
    }
    for line in lines {
        let _ = writeln!(out, "  {line}");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manifest_declares_a_project_and_what_it_builds_on() {
        let manifest = read_manifest(
            r#"(
              (project "acme" "Keep Acme healthy.")
              (depends "shared" "../shared")
              (depends-git "forge" "https://example.com/forge.git" "4f2a9c1")
              (uses-collection)
              (default-model "openrouter:some-model")
            )"#,
        )
        .unwrap();
        assert_eq!(manifest.name, "acme");
        assert_eq!(manifest.depends.len(), 2);
        assert_eq!(manifest.depends[0].source, Source::Path("../shared".into()));
        assert!(matches!(&manifest.depends[1].source, Source::Git { rev, .. } if rev == "4f2a9c1"));
        assert!(manifest.uses_collection);
        assert_eq!(manifest.default_model, "openrouter:some-model");
    }

    #[test]
    fn a_manifest_refuses_an_unpinned_repository_and_model_calls() {
        let unpinned = read_manifest(r#"((depends-git "forge" "https://example.com/f.git" ""))"#);
        assert!(unpinned.unwrap_err().contains("pinned"));
        let prompt = read_manifest(r#"("Write me a manifest.")"#);
        assert!(prompt.unwrap_err().contains("fires no models"));
    }

    #[test]
    fn dependencies_are_followed_depth_first_and_cycles_are_cut() {
        let scratch = std::env::temp_dir().join(format!("kaos-deps-{}", crate::stamp()));
        let a = Root::init(&scratch.join("a"), "a").unwrap();
        let b = Root::init(&scratch.join("b"), "b").unwrap();
        let c = Root::init(&scratch.join("c"), "c").unwrap();
        let write =
            |root: &Root, text: &str| std::fs::write(root.manifest().unwrap(), text).unwrap();
        write(
            &a,
            r#"((project "a" "") (depends "b" "../b") (uses-collection))"#,
        );
        write(
            &b,
            r#"((project "b" "") (depends "c" "../c") (depends "a" "../a"))"#,
        );
        write(&c, r#"((project "c" "") (uses-collection))"#);
        let (roots, collection) = module_roots(&a);
        let names: Vec<String> = roots
            .iter()
            .map(|root| {
                root.parent()
                    .unwrap()
                    .parent()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(
            names,
            ["a", "b", "c"],
            "own first, then depth first, a is not revisited"
        );
        assert!(
            collection,
            "only the root's own manifest can open the collection"
        );
        let (_, from_b) = module_roots(&b);
        assert!(
            !from_b,
            "a dependency cannot open the collection for its dependents"
        );
        std::fs::remove_dir_all(&scratch).ok();
    }
}
