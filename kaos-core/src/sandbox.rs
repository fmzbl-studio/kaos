//! A run's own directory — everything a run needs, in one place Kaos owns.
//!
//! A run used to be described by the terminal that happened to start it. Its
//! program was the text in a buffer, its module root was wherever that buffer
//! had been opened from, its journal and its input channel were files in
//! `/tmp` named after the process id of the app, and its working directory was
//! whatever directory the person was standing in. None of those survive the app
//! closing, and none of them mean the same thing in a second terminal — so
//! opening Kaos somewhere else and finding the run still listed was finding a
//! row that could be watched dying and not resumed, answered, or understood.
//! That is the "broken" run: the process was fine, the description of it was
//! made of things only one window knew.
//!
//! A sandbox is the answer, and it is a directory:
//!
//! ```text
//! ~/.kaos/runs/sandboxes/<id>/
//!     manifest     where this run came from and what it may resolve against
//!     program.rebis  the exact source it was launched with
//!     checkpoint   prompts already answered, so a resume does not pay twice
//!     directive    standing guidance for the unfinished prompts
//!     inlet        values delivered to `(& port)`
//!     nest         programs this run has asked to have run beneath it
//! ```
//!
//! Every path in it is absolute and none of it is keyed on a process id, a
//! window, or a current directory. So any later Kaos — a different terminal, a
//! different directory, the visual desk, `kaos processes` in a script — opens
//! the directory and has the whole run: what to re-launch, where it resolves
//! its imports, what it has already answered, where to deliver the next answer,
//! and which run it was opened by.
//!
//! # Isolation, and what it is not
//!
//! "Sandbox" here means *self-contained*, not *confined*. A run carries its own
//! state instead of borrowing the frontend's, so two runs cannot tread on each
//! other's journal or steal each other's delivered input, and neither depends
//! on the app that started them still existing. What a run may READ is a
//! separate question with a separate answer — [`crate::run_model::Access`] —
//! and this module deliberately does not pretend to be that. A directory is not
//! a jail, and calling it one would be the kind of claim that gets believed.
//!
//! # It is found through the registry
//!
//! The process registry already files per-process side-channels by name
//! ([`crate::processes::set_control`]). The sandbox is filed the same way, under
//! [`crate::processes::SANDBOX_CONTROL`], so finding a run's directory from
//! nothing but a pid or a registry id is one read and needs no new format, no
//! index, and no daemon.
//!
//! # Nothing here is thrown away automatically
//!
//! The registry reaps dead records — that is right, a corpse is not news — but
//! a sandbox is not bookkeeping about a process, it is the work. Its journal is
//! what makes a finished-or-killed run resumable without paying for every
//! prompt again. So [`crate::processes::forget`] drops the record and leaves
//! the directory, and a sandbox is removed only when a person deletes the run
//! it belongs to ([`Sandbox::discard`]).

use std::path::{Path, PathBuf};

/// Where run sandboxes live: beside the run records, under the same
/// `KAOS_SESSION_DIR` override, so pointing Kaos's state somewhere else moves
/// all of it rather than most of it.
#[must_use]
pub fn root() -> PathBuf {
    crate::run_model::store::dir().join("sandboxes")
}

/// Environment variable naming the directory a run has been given.
///
/// How a child learns which sandbox is its own. The channels inside it are
/// already handed down one variable at a time — the journal, the inlet, the
/// nest file — and this is the directory holding them, stated once so the run
/// can do the one thing none of those let it do: FILE ITSELF against the
/// registry.
///
/// That matters because the parent is not always in a position to. A detached
/// run is spawned by a launcher that knows the registry id it claimed, so it
/// can file the link itself. An ATTACHED run is not: the terminal app does not
/// reserve an identity for its children, so the child mints its own inside
/// [`crate::processes::register_self`] and the parent never learns it. The link
/// could therefore only be written by the one process that knows both halves —
/// the child — which is the same reason registration itself lives there.
///
/// Without it, an attached run that outlived its app (a rebis child leads its
/// own process group, so an abruptly closed terminal never signals it) was
/// adopted by the next Kaos with no way back to its directory: program read off
/// an argv, no module root, no journal, no channels. Which is the whole of the
/// original complaint, for the ordinary kind of run rather than the background
/// kind.
pub const PATH_ENV: &str = "KAOS_RUN_SANDBOX";

/// Every run directory on this machine, newest first.
///
/// The registry cannot answer this: `processes::forget` reaps a record when its
/// process dies, so the list of runs a person could pick up again is exactly the
/// list of sandboxes, not the list of records. Deliberately unfiltered by
/// liveness — a finished or killed run is the usual thing someone wants back.
#[must_use]
pub fn all() -> Vec<Sandbox> {
    let Ok(entries) = std::fs::read_dir(root()) else {
        return Vec::new();
    };
    let mut found: Vec<(std::time::SystemTime, Sandbox)> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| {
            let when = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            (when, Sandbox::at(entry.path()))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, sandbox)| sandbox).collect()
}

/// The sandbox this process was given, if it was given one.
#[must_use]
pub fn from_env() -> Option<Sandbox> {
    let dir = std::env::var_os(PATH_ENV).map(PathBuf::from)?;
    (!dir.as_os_str().is_empty()).then(|| Sandbox::at(dir))
}

/// The file a run's program is kept in.
///
/// `.rebis` so that a person who goes looking gets an editor that understands
/// it, and so the directory reads as the run rather than as scratch.
const PROGRAM: &str = "program.rebis";

/// What a run needs to know about itself that is not in its program.
///
/// Written once at launch and read by whoever picks the run up later. Every
/// path is stored as it was resolved at launch — absolute — because the whole
/// point is that the reader is standing somewhere else.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Manifest {
    /// The directory the run was started from, and therefore the one its
    /// relative reads and writes meant something against.
    ///
    /// Kept so a resume lands where the run was, not where the person now
    /// happens to be. A run that wrote `notes/today.md` must keep writing to
    /// the same file when it is continued from a different terminal.
    pub cwd: PathBuf,
    /// The directory `(# loki/tools)` resolves against.
    ///
    /// Separate from `cwd` because it is a different fact: the program's own
    /// modules live beside the program, which need not be where it was run
    /// from. Absent for a program typed into a buffer that was never a file,
    /// which genuinely has no root of its own.
    pub program_root: Option<PathBuf>,
    /// The file the program was read from, when it came from one. Used to find
    /// that project's `settings.env` again on a later launch.
    pub source_path: Option<PathBuf>,
    /// The prompt journal this run commits to. Named here rather than assumed,
    /// because a run attached to a saved sigil keeps the sigil's durable
    /// journal instead of the sandbox's own.
    pub checkpoint: Option<PathBuf>,
    /// The registry id of the run that asked for this one.
    ///
    /// This is what makes a sub-run still a sub-run in a Kaos that never saw
    /// the parent start. Lineage used to live only in the frontend's memory, so
    /// closing the window flattened the tree: every child came back on the next
    /// open as a root, listed beside the run that had opened it with nothing
    /// left to say it belonged underneath.
    pub parent: Option<String>,
    /// What to call the run in a list.
    pub label: String,
    /// The flags the run was launched with, in order, without the program.
    ///
    /// The manifest already says where a run was and what it read; this is the
    /// last thing needed to start it AGAIN, and it was the piece missing. The
    /// process record carries an argv, but `processes::forget` reaps a record
    /// the moment the process dies — which is precisely when a resume is
    /// wanted — so the flags have to live where the rest of the run's identity
    /// does. A run resumed without them is a different run: `--allow-tools`
    /// decides whether it can act at all, and `--think` decides how it reasons.
    pub flags: Vec<String>,
    /// The model the run was configured with, when it was configured with one.
    ///
    /// A resume in a fresh terminal has none of the launching shell's
    /// environment, so without this it silently falls back to whatever the
    /// config file names — and comes back as a DIFFERENT run. That is not a
    /// cosmetic difference: the prompt journal keys its entries by the model,
    /// so a resumed run whose model changed matches nothing, replays nothing,
    /// and pays for every prompt it had already answered.
    ///
    /// Measured: resuming with the launching shell's `KAOS_MODEL` replayed all
    /// four recorded prompts; the identical resume from a clean environment
    /// replayed none and re-asked a different model.
    pub model: Option<String>,
}

impl Manifest {
    /// The directory to launch or relaunch this run in.
    ///
    /// The recorded one when it is still there, and the sandbox itself when it
    /// is not — a checkout that has been moved or deleted must not send the run
    /// into whatever directory the reader is standing in, which is how a run
    /// comes back "working" against the wrong project entirely. The sandbox
    /// always exists, is always Kaos's own, and is empty of anything the run
    /// could damage by mistake.
    #[must_use]
    pub fn working_dir(&self, sandbox: &Sandbox) -> PathBuf {
        if self.cwd.is_dir() {
            self.cwd.clone()
        } else {
            sandbox.dir().to_path_buf()
        }
    }

    /// The module root to hand the child, when the recorded one still exists.
    #[must_use]
    pub fn resolved_program_root(&self) -> Option<PathBuf> {
        self.program_root.clone().filter(|root| root.is_dir())
    }

    /// The manifest as it is stored: `key value` lines, like a process record —
    /// greppable, and readable by a person who found the directory and is
    /// working out what it is.
    #[must_use]
    pub fn encode(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "cwd {}\n",
            one_line(&self.cwd.display().to_string())
        ));
        if let Some(root) = &self.program_root {
            out.push_str(&format!("root {}\n", one_line(&root.display().to_string())));
        }
        if let Some(path) = &self.source_path {
            out.push_str(&format!(
                "source {}\n",
                one_line(&path.display().to_string())
            ));
        }
        if let Some(path) = &self.checkpoint {
            out.push_str(&format!(
                "checkpoint {}\n",
                one_line(&path.display().to_string())
            ));
        }
        if let Some(parent) = &self.parent {
            out.push_str(&format!("parent {}\n", one_line(parent)));
        }
        out.push_str(&format!("label {}\n", one_line(&self.label)));
        // Repeated rather than one joined line, so a flag containing a space
        // survives the round trip without this file needing a quoting rule.
        for flag in &self.flags {
            out.push_str(&format!("flag {}\n", one_line(flag)));
        }
        if let Some(model) = &self.model {
            out.push_str(&format!("model {}\n", one_line(model)));
        }
        out
    }

    /// Read a manifest back. Unknown keys are ignored, so a directory written
    /// by a later Kaos is still usable by this one.
    #[must_use]
    pub fn decode(text: &str) -> Self {
        let mut manifest = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once(' ') else {
                continue;
            };
            match key {
                "cwd" => manifest.cwd = PathBuf::from(value),
                "root" => manifest.program_root = Some(PathBuf::from(value)),
                "source" => manifest.source_path = Some(PathBuf::from(value)),
                "checkpoint" => manifest.checkpoint = Some(PathBuf::from(value)),
                "parent" => manifest.parent = Some(value.to_string()),
                "label" => manifest.label = value.to_string(),
                "flag" => manifest.flags.push(value.to_string()),
                "model" => manifest.model = Some(value.to_string()),
                _ => {}
            }
        }
        manifest
    }
}

/// One run's directory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sandbox {
    dir: PathBuf,
}

impl Sandbox {
    /// Make a new sandbox, with a name nothing else has.
    ///
    /// Time-ordered, so a listing of the root reads chronologically, and minted
    /// by CREATING the directory rather than by checking whether the name is
    /// free — `create_dir` fails if it exists, which is one atomic answer where
    /// look-then-make is two and can be interleaved by a second Kaos starting a
    /// run in the same second.
    ///
    /// # Errors
    ///
    /// When the root cannot be created, or no free name is found — the second
    /// only happens if the filesystem is refusing writes, since the suffix
    /// walks until it lands.
    pub fn create() -> Result<Self, String> {
        let root = root();
        std::fs::create_dir_all(&root)
            .map_err(|error| format!("could not create {}: {error}", root.display()))?;
        let stamp = crate::processes::now_secs();
        for attempt in 0..4096 {
            let name = if attempt == 0 {
                format!("{stamp:x}")
            } else {
                format!("{stamp:x}-{attempt}")
            };
            let dir = root.join(name);
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(Self { dir }),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(format!("could not create {}: {error}", dir.display())),
            }
        }
        Err("could not name a run sandbox".to_string())
    }

    /// A sandbox at a directory that already exists, or is about to.
    ///
    /// The way back in for a caller that kept the path — a restored run row, or
    /// a registry control entry.
    #[must_use]
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// The sandbox belonging to a registered process, if it has one.
    ///
    /// The lookup a second Kaos does: from a registry id — the only name a run
    /// has once the window that started it is gone — to the whole run.
    #[must_use]
    pub fn of_process(id: &str) -> Option<Self> {
        let dir = crate::processes::control(id, crate::processes::SANDBOX_CONTROL)?;
        dir.is_dir().then(|| Self::at(dir))
    }

    /// File this sandbox against a process, so it can be found from the
    /// registry alone.
    ///
    /// # Errors
    ///
    /// When the control entry cannot be written.
    pub fn attach(&self, process: &str) -> Result<(), String> {
        crate::processes::set_control(process, crate::processes::SANDBOX_CONTROL, &self.dir)
    }

    /// Where this run lives.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The program, exactly as it was launched.
    #[must_use]
    pub fn program(&self) -> PathBuf {
        self.dir.join(PROGRAM)
    }

    /// Prompts already answered.
    #[must_use]
    pub fn checkpoint(&self) -> PathBuf {
        self.dir.join("checkpoint")
    }

    /// Standing guidance for the prompts that have not run yet.
    #[must_use]
    pub fn directive(&self) -> PathBuf {
        self.dir.join("directive")
    }

    /// Where a value delivered to `(& port)` is left for the child.
    #[must_use]
    pub fn inlet(&self) -> PathBuf {
        self.dir.join("inlet")
    }

    /// Where the child asks for runs beneath it — see [`crate::nest`].
    #[must_use]
    pub fn nest(&self) -> PathBuf {
        self.dir.join("nest")
    }

    /// Where the manifest is kept.
    #[must_use]
    pub fn manifest_path(&self) -> PathBuf {
        self.dir.join("manifest")
    }

    /// Keep the source, so the run can be started again by something that never
    /// had the buffer it was typed in.
    ///
    /// # Errors
    ///
    /// When the directory cannot be created or the file cannot be written.
    pub fn write_program(&self, source: &str) -> Result<(), String> {
        self.ensure()?;
        std::fs::write(self.program(), source)
            .map_err(|error| format!("could not keep the program: {error}"))
    }

    /// The source this run was launched with, if it was kept.
    #[must_use]
    pub fn source(&self) -> Option<String> {
        std::fs::read_to_string(self.program())
            .ok()
            .filter(|text| !text.trim().is_empty())
    }

    /// Write what this run needs to know about itself.
    ///
    /// # Errors
    ///
    /// When the directory cannot be created or the file cannot be written.
    pub fn write_manifest(&self, manifest: &Manifest) -> Result<(), String> {
        self.ensure()?;
        std::fs::write(self.manifest_path(), manifest.encode())
            .map_err(|error| format!("could not record the run: {error}"))
    }

    /// What this run knows about itself. `None` when there is no manifest —
    /// a directory from before this existed, or one half-written by a crash.
    #[must_use]
    pub fn manifest(&self) -> Option<Manifest> {
        std::fs::read_to_string(self.manifest_path())
            .ok()
            .map(|text| Manifest::decode(&text))
    }

    /// Clear the channels a previous process left behind, keeping the journal.
    ///
    /// Called before a relaunch. An inlet still holding a value would be read
    /// by the new process as an answer to a question it has not asked yet, and
    /// a nest file still holding a request would open the same child run a
    /// second time. The checkpoint is the opposite: it is exactly what a
    /// relaunch is for.
    pub fn clear_channels(&self) {
        let _ = std::fs::remove_file(self.inlet());
        let _ = std::fs::remove_file(self.nest());
    }

    /// Delete the run and everything it carried.
    ///
    /// Only ever from a person removing the run. Automatic sweeps must not
    /// reach this: the journal in here is what makes a run resumable, and a
    /// registry reaper that took it would silently turn "continue this" into
    /// "pay for all of it again".
    pub fn discard(&self) {
        // The pointers first, then the thing they point at, so nothing is ever
        // left naming a directory that has gone.
        crate::processes::drop_controls_at(&self.dir);
        let _ = std::fs::remove_dir_all(&self.dir);
    }

    fn ensure(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|error| format!("could not create {}: {error}", self.dir.display()))
    }
}

/// Flatten anything that would break the one-fact-per-line format.
fn one_line(text: &str) -> String {
    text.replace(['\n', '\r'], " ")
}

#[cfg(test)]
mod tests {

    /// The flags survive the round trip, so a resumed run is the same run.
    ///
    /// Without them a resume is a different program: `--allow-tools` decides
    /// whether it may act at all. They cannot come from the process record —
    /// `processes::forget` reaps that when the process dies, which is exactly
    /// when a resume is wanted — so the manifest is the only place they can
    /// live.
    #[test]
    fn a_manifest_carries_the_flags_a_resume_needs() {
        let manifest = Manifest {
            cwd: PathBuf::from("/home/someone/project"),
            program_root: Some(PathBuf::from("/home/someone/project/rebis")),
            source_path: Some(PathBuf::from("/home/someone/project/rebis/main.rebis")),
            checkpoint: Some(PathBuf::from("/state/run-21.checkpoint")),
            parent: None,
            label: "the work".to_string(),
            flags: vec![
                "--allow-tools".to_string(),
                "--auto".to_string(),
                "--think=max".to_string(),
            ],
            model: Some("ollama:gemma4:12b".to_string()),
        };
        let read_back = Manifest::decode(&manifest.encode());
        assert_eq!(read_back, manifest);
        assert_eq!(read_back.flags.len(), 3, "every flag, in order");
        // The model is part of the run's identity: the prompt journal keys its
        // entries by it, so a resume that loses it replays nothing and pays
        // twice for every prompt already answered.
        assert_eq!(read_back.model.as_deref(), Some("ollama:gemma4:12b"));

        // A manifest written before flags existed still decodes, with none —
        // the format promises unknown keys are ignored and missing ones default.
        let old = "cwd /p\nlabel old\n";
        let decoded = Manifest::decode(old);
        assert!(decoded.flags.is_empty());
        assert_eq!(decoded.cwd, PathBuf::from("/p"));

        // A flag containing a space survives, which is why they are stored one
        // per line rather than joined.
        let spaced = Manifest {
            flags: vec!["--note=two words".to_string()],
            model: None,
            ..Manifest::default()
        };
        assert_eq!(Manifest::decode(&spaced.encode()).flags, spaced.flags);
    }

    use super::*;

    /// Points the whole of Kaos's state at a scratch directory for one test.
    ///
    /// `KAOS_SESSION_DIR` is process-wide, so these tests share the crate's
    /// registry lock rather than racing each other over it.
    fn scratch(name: &str) -> (PathBuf, std::sync::MutexGuard<'static, ()>) {
        let guard = crate::SESSION_DIR_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = std::env::temp_dir().join(format!(
            "kaos-sandbox-{name}-{}-{}",
            std::process::id(),
            crate::processes::now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch");
        std::env::set_var("KAOS_SESSION_DIR", &dir);
        (dir, guard)
    }

    fn done(dir: &Path) {
        std::env::remove_var("KAOS_SESSION_DIR");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_run_carries_everything_it_needs_to_be_picked_up_elsewhere() {
        let (dir, _guard) = scratch("carries");
        let sandbox = Sandbox::create().expect("creates");
        sandbox.write_program("(\"work\")").expect("keeps source");
        sandbox
            .write_manifest(&Manifest {
                cwd: PathBuf::from("/home/somebody/project"),
                program_root: Some(PathBuf::from("/home/somebody/project/sigils")),
                source_path: Some(PathBuf::from("/home/somebody/project/sigils/main.rebis")),
                checkpoint: None,
                parent: Some("abc".to_string()),
                label: "the work".to_string(),
                flags: vec!["--allow-tools".to_string()],
                model: None,
            })
            .expect("records");

        // What a Kaos opened in a different directory has: the path, and
        // nothing else. It must still be able to say what the run is.
        let found = Sandbox::at(sandbox.dir());
        assert_eq!(found.source().as_deref(), Some("(\"work\")"));
        let manifest = found.manifest().expect("manifest");
        assert_eq!(manifest.cwd, PathBuf::from("/home/somebody/project"));
        assert_eq!(
            manifest.program_root,
            Some(PathBuf::from("/home/somebody/project/sigils"))
        );
        assert_eq!(manifest.parent.as_deref(), Some("abc"));
        assert_eq!(manifest.label, "the work");
        done(&dir);
    }

    #[test]
    fn a_run_whose_directory_is_gone_falls_back_to_its_own_sandbox() {
        let (dir, _guard) = scratch("fallback");
        let sandbox = Sandbox::create().expect("creates");
        let manifest = Manifest {
            cwd: PathBuf::from("/nowhere/that/exists"),
            ..Manifest::default()
        };
        // Never the reader's current directory: a run relaunched into whatever
        // terminal happened to open it is a run working on the wrong project.
        assert_eq!(manifest.working_dir(&sandbox), sandbox.dir());

        let here = Manifest {
            cwd: dir.clone(),
            ..Manifest::default()
        };
        assert_eq!(here.working_dir(&sandbox), dir);
        done(&dir);
    }

    #[test]
    fn two_sandboxes_made_in_the_same_second_are_two_directories() {
        let (dir, _guard) = scratch("unique");
        let first = Sandbox::create().expect("first");
        let second = Sandbox::create().expect("second");
        assert_ne!(first.dir(), second.dir());
        assert!(first.dir().is_dir() && second.dir().is_dir());
        done(&dir);
    }

    #[test]
    fn a_relaunch_keeps_the_journal_and_drops_the_stale_channels() {
        let (dir, _guard) = scratch("relaunch");
        let sandbox = Sandbox::create().expect("creates");
        std::fs::write(sandbox.checkpoint(), "answered").expect("journal");
        std::fs::write(sandbox.inlet(), "yes").expect("inlet");
        std::fs::write(sandbox.nest(), "a request").expect("nest");

        sandbox.clear_channels();

        // An answer to a question the next process has not asked would be
        // taken as an answer to its first one; a leftover request would open
        // the same child run twice.
        assert!(!sandbox.inlet().exists());
        assert!(!sandbox.nest().exists());
        // The journal is the reason to relaunch rather than restart.
        assert_eq!(
            std::fs::read_to_string(sandbox.checkpoint())
                .ok()
                .as_deref(),
            Some("answered")
        );
        done(&dir);
    }

    #[test]
    fn a_manifest_round_trips_and_survives_an_unknown_key() {
        let manifest = Manifest {
            cwd: PathBuf::from("/a/b"),
            program_root: Some(PathBuf::from("/a")),
            source_path: None,
            checkpoint: Some(PathBuf::from("/a/j")),
            parent: None,
            label: "one line".to_string(),
            flags: vec!["--auto".to_string()],
            model: None,
        };
        assert_eq!(Manifest::decode(&manifest.encode()), manifest);

        let forward = format!("{}colour purple\n", manifest.encode());
        assert_eq!(Manifest::decode(&forward), manifest);
    }
}
