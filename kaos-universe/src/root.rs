//! Where a Pleroma lives: the machine's home, or a project that carries its own.
//!
//! The Pleroma — every Aeon, Archon and Angel — used to have exactly one home,
//! `<session store>/god/.universe`, shared by every project on the machine.
//! That made it impossible to keep one *with* the code it works on, to hand one
//! to somebody in a repository, or to build a second on the first without the
//! two seeing each other's Archons.
//!
//! A **project root** is a directory carrying `.pleroma/`:
//!
//! ```text
//! my-project/
//!   .pleroma/
//!     manifest.rebis   what this Pleroma is and what it builds on
//!     modules/         its own Rebis modules, imported as (# name)
//!     rituals/         castable mysteries; main.rebis is the declared world
//!     tests/           trials, run by `kaos pleroma test`
//!     state/           runtime state, git-ignored: Archons, Aeons, hosts, chats
//! ```
//!
//! Everything declarative is committed; everything the Pleroma *does* lives
//! under `state/`. The **home root** is what anything outside a project gets.
//!
//! # Which root is active
//!
//! In order: a thread's [`Root::scoped`] override (tests); `KAOS_PLEROMA`,
//! naming a project directory or its `.pleroma` (or `home`, which pins the
//! machine's own even inside a project); the nearest ancestor of the working
//! directory that holds a manifest, the way git
//! finds `.git`; otherwise home. The answer is what [`crate::god_store`] and
//! every default built on it read, so one decision here moves the CLI, the
//! Demiurge (the background host), Abraxas and the visual workspace together.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

/// The directory a project's Pleroma lives in.
pub const DIR: &str = ".pleroma";
/// Its manifest, inside [`DIR`].
pub const MANIFEST: &str = "manifest.rebis";
/// The environment variable that names a project root outright.
pub const ENV: &str = "KAOS_PLEROMA";
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Root {
    /// The machine's own Pleroma, under the session store.
    Home,
    /// A project's: the directory that holds `.pleroma/`.
    Project(PathBuf),
}

thread_local! {
    static OVERRIDE: RefCell<Option<Root>> = const { RefCell::new(None) };
}

impl Root {
    /// Keep subprocesses in the selected catalogue even when their working
    /// directory belongs to a different project (or the home catalogue).
    #[must_use]
    pub fn for_registry(registry: &Path) -> Self {
        let store = crate::god_store_of(registry);
        let project = store
            .parent()
            .filter(|state| state.file_name().is_some_and(|name| name == "state"))
            .and_then(Path::parent)
            .filter(|meta| meta.file_name().is_some_and(|name| name == DIR))
            .and_then(Path::parent);
        project.map_or(Self::Home, |dir| Self::Project(dir.to_path_buf()))
    }

    /// The root in force for this thread.
    #[must_use]
    pub fn active() -> Self {
        if let Some(root) = OVERRIDE.with(|cell| cell.borrow().clone()) {
            return root;
        }
        if let Some(named) = std::env::var_os(ENV).filter(|value| !value.is_empty()) {
            if named == "home" {
                return Self::Home;
            }
            let named = PathBuf::from(named);
            let project = if named.file_name().is_some_and(|name| name == DIR) {
                named.parent().map(Path::to_path_buf).unwrap_or(named)
            } else {
                named
            };
            return Self::Project(absolute(&project));
        }
        std::env::current_dir()
            .ok()
            .and_then(|cwd| Self::find(&cwd))
            .unwrap_or(Self::Home)
    }

    /// Whether this thread is under a [`Self::scoped`] override. A command run
    /// under one must not export its root to the process environment, where
    /// every other thread would see it.
    #[must_use]
    pub fn overridden() -> bool {
        OVERRIDE.with(|cell| cell.borrow().is_some())
    }

    /// The nearest project at or above `from`, if any.
    #[must_use]
    pub fn find(from: &Path) -> Option<Self> {
        let mut here = Some(from);
        while let Some(dir) = here {
            if dir.join(DIR).join(MANIFEST).is_file() {
                return Some(Self::Project(dir.to_path_buf()));
            }
            here = dir.parent();
        }
        None
    }

    /// Run `f` with this root active on the current thread, whatever the
    /// environment says. What a test uses to stand a project up in a scratch
    /// directory without racing every other test over one process variable.
    pub fn scoped<T>(&self, f: impl FnOnce() -> T) -> T {
        let previous = OVERRIDE.with(|cell| cell.replace(Some(self.clone())));
        struct Restore(Option<Root>);
        impl Drop for Restore {
            fn drop(&mut self) {
                let previous = self.0.take();
                OVERRIDE.with(|cell| *cell.borrow_mut() = previous);
            }
        }
        let _restore = Restore(previous);
        f()
    }

    /// The project directory, for a project root.
    #[must_use]
    pub fn project(&self) -> Option<&Path> {
        match self {
            Self::Home => None,
            Self::Project(dir) => Some(dir),
        }
    }

    /// `.pleroma/`, for a project.
    #[must_use]
    pub fn meta(&self) -> Option<PathBuf> {
        self.project().map(|project| project.join(DIR))
    }

    /// Where this root keeps what it does rather than what it declares.
    #[must_use]
    pub fn state(&self) -> PathBuf {
        match self {
            Self::Home => kaos_core::sessions::Store::default_store()
                .dir()
                .to_path_buf(),
            Self::Project(dir) => dir.join(DIR).join("state"),
        }
    }

    /// The God store: every God's workspace, beside `.universe/`.
    #[must_use]
    pub fn god_store(&self) -> PathBuf {
        self.state().join("god")
    }

    /// Where the root's own conversations live — Abraxas's chat, its timers.
    #[must_use]
    pub fn sessions(&self) -> PathBuf {
        match self {
            Self::Home => self.state(),
            Self::Project(_) => self.state().join("sessions"),
        }
    }

    /// The directory a God founded here works in, when nothing better is
    /// known. A project's Gods work on the project; home keeps its old rule,
    /// the directory the founding process was started in.
    #[must_use]
    pub fn workdir(&self) -> Option<PathBuf> {
        self.project().map(Path::to_path_buf)
    }

    /// How a background host records which root it tends, so two projects'
    /// hosts are never mistaken for each other.
    #[must_use]
    pub fn key(&self) -> String {
        match self {
            Self::Home => "home".into(),
            Self::Project(dir) => dir.display().to_string(),
        }
    }

    /// The inverse of [`Self::key`].
    #[must_use]
    pub fn from_key(key: &str) -> Self {
        if key.is_empty() || key == "home" {
            Self::Home
        } else {
            Self::Project(PathBuf::from(key))
        }
    }

    /// One line a person can read.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Home => format!("home ({})", self.god_store().display()),
            Self::Project(dir) => format!("project {}", dir.display()),
        }
    }

    #[must_use]
    pub fn manifest(&self) -> Option<PathBuf> {
        self.meta().map(|meta| meta.join(MANIFEST))
    }
    #[must_use]
    pub fn modules(&self) -> Option<PathBuf> {
        self.meta().map(|meta| meta.join("modules"))
    }
    #[must_use]
    pub fn rituals(&self) -> Option<PathBuf> {
        self.meta().map(|meta| meta.join("rituals"))
    }
    #[must_use]
    pub fn tests(&self) -> Option<PathBuf> {
        self.meta().map(|meta| meta.join("tests"))
    }

    /// Stand a new project up in `dir`: the layout, a manifest naming it, a
    /// declared world, a module, a test and a `.gitignore` for the state. An
    /// existing project is left exactly as it is.
    ///
    /// # Errors
    ///
    /// Returns a message when `dir` already holds a project, or a file cannot
    /// be written.
    pub fn init(dir: &Path, name: &str) -> Result<Self, String> {
        let dir = absolute(dir);
        if dir.join(DIR).join(MANIFEST).exists() {
            return Err(format!("{} already holds a Pleroma", dir.display()));
        }
        let meta = dir.join(DIR);
        let name = if name.trim().is_empty() {
            dir.file_name()
                .map_or_else(|| "pleroma".into(), |n| n.to_string_lossy().into_owned())
        } else {
            name.trim().to_string()
        };
        let slug = crate::universes::Registry::slug(&name);
        let files: [(&str, String); 6] = [
            (".gitignore", "state/\n".into()),
            (MANIFEST, scaffold::manifest(&name)),
            ("rituals/main.rebis", scaffold::main(&slug)),
            (
                &format!("modules/{slug}/court.rebis"),
                scaffold::module(&slug),
            ),
            ("tests/world.rebis", scaffold::test(&slug)),
            ("README.md", scaffold::readme(&name, &slug)),
        ];
        for (path, text) in &files {
            let path = meta.join(path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(&path, text).map_err(|e| e.to_string())?;
        }
        std::fs::create_dir_all(meta.join("state")).map_err(|e| e.to_string())?;
        Ok(Self::Project(dir))
    }
}

fn absolute(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

/// What `init` writes. Each file is a working example of the thing it holds,
/// so a new project plans, tests and runs before anybody edits it.
mod scaffold {
    pub fn manifest(name: &str) -> String {
        format!(
            r#"; The manifest: what this Pleroma is and what it builds on.
; It is Rebis, evaluated with no models; each line is a declaration.
(
  (# pleroma/manifest)
  (project "{name}" "What this Pleroma is for, in one line.")
  ; Build on another Pleroma's modules: its modules/ become importable here.
  ;   (depends "shared" "../shared")                        a path
  ;   (depends-git "forge" "https://example.com/forge.git" "<commit>")  pinned
  ; The machine's rebis collection is not visible unless you say so:
  ;   (uses-collection)
)
"#
        )
    }

    pub fn main(slug: &str) -> String {
        format!(
            r#"; The declared world: `kaos pleroma up` casts this mystery. Rites converge,
; so casting it again changes only what drifted.
(
  (# {slug}/court)
  (constitution)
  (court "{slug}" "Keep this project's tests green and its docs true.")
)
"#
        )
    }

    pub fn module(slug: &str) -> String {
        format!(
            r#"; {slug}/court — this project's own vocabulary, built on the Pleroma.
(
  (# pleroma)

  ; (court name objective) — an Archon with a Builder and a Reviewer, yoked.
  (_ court ([Court] Name Text) Archon)
  (~ court (name objective)
    (in-archon (enthrone name objective)
      (= builder (emanate "Builder" objective)
         (= reviewer (emanate "Reviewer" "Review every change the Builder makes against the Fate in force.")
            (yoke builder reviewer)))))
)
"#
        )
    }

    pub fn test(slug: &str) -> String {
        format!(
            r#"; A trial: it plans a mystery, never casts it, and judges what would happen.
(
  (# {slug}/court)
  (test "the declared world enthrones one court"
    '(court "{slug}" "Keep the tests green.")
    '((expect-rites "enthrone" "1")
      (expect-rites "emanate" "2")
      (expect-rites "yoke" "1")
      (expect-at-most "4")
      (expect-reversible)))
)
"#
        )
    }

    pub fn readme(name: &str, slug: &str) -> String {
        format!(
            "# {name} — a Kaos Pleroma\n\n\
             ```sh\n\
             kaos pleroma check        # type- and budget-check every module, mystery and trial\n\
             kaos pleroma test         # run tests/*.rebis against the planner\n\
             kaos pleroma plan main    # what the declared world would do\n\
             kaos pleroma up           # cast it (rites converge)\n\
             kaos pleroma run          # the Demiurge: a background host for this project only\n\
             ```\n\n\
             Modules in `modules/` are imported as `(# {slug}/court)`. Runtime state is in\n\
             `state/` and is git-ignored.\n"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_location_pins_home_or_project_independently_of_working_directory() {
        for suffix in ["", "pm-lab", "pm-lab/universes/research"] {
            assert_eq!(
                Root::for_registry(&Path::new("/tmp/sessions/god/.universe").join(suffix)),
                Root::Home
            );
            assert_eq!(
                Root::for_registry(
                    &Path::new("/tmp/project/.pleroma/state/god/.universe").join(suffix)
                ),
                Root::Project(PathBuf::from("/tmp/project"))
            );
        }
    }

    #[test]
    fn a_project_is_found_from_below_and_its_state_stays_inside_it() {
        let scratch = std::env::temp_dir().join(format!("kaos-root-{}", crate::stamp()));
        let root = Root::init(&scratch.join("acme"), "Acme").unwrap();
        let deep = scratch.join("acme/src/deep");
        std::fs::create_dir_all(&deep).unwrap();
        assert_eq!(Root::find(&deep), Some(root.clone()));
        assert_eq!(Root::find(&scratch), None, "nothing above the project");
        assert!(root
            .god_store()
            .starts_with(scratch.join("acme/.pleroma/state")));
        assert!(root.sessions().starts_with(root.state()));
        assert_eq!(
            root.workdir().as_deref(),
            Some(scratch.join("acme").as_path())
        );
        assert!(
            Root::init(&scratch.join("acme"), "Again").is_err(),
            "never overwritten"
        );
        assert_eq!(Root::from_key(&root.key()), root);
        assert_eq!(Root::from_key("home"), Root::Home);
        let ignore = std::fs::read_to_string(scratch.join("acme/.pleroma/.gitignore")).unwrap();
        assert_eq!(ignore.trim(), "state/");
        std::fs::remove_dir_all(&scratch).ok();
    }

    #[test]
    fn a_scoped_root_is_this_threads_alone_and_is_restored() {
        let project = Root::Project(PathBuf::from("/nowhere/acme"));
        let inside = project.scoped(|| {
            assert_eq!(
                crate::god_store(),
                PathBuf::from("/nowhere/acme/.pleroma/state/god")
            );
            std::thread::spawn(|| Root::active() == Root::Project(PathBuf::from("/nowhere/acme")))
                .join()
                .unwrap()
        });
        assert!(!inside, "another thread does not see this one's override");
        assert_ne!(Root::active(), project, "restored on the way out");
    }
}
