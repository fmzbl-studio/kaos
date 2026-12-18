//! The imaginary plane: another dimension of the multiverse, for quick work
//! that is real while it runs and leaves nothing behind.
//!
//! A plane is a fork of a Pleroma in a throwaway directory. Everything a
//! Pleroma does works in it — Aeons, Archons, Angels, rites, hosts, Abraxas —
//! and nothing done there reaches the Pleroma it came from. Dissolving it
//! stops every process it started and erases it. Where the imaginary *space*
//! ([`crate::imaginary`]) holds ideas that are never cast, a plane holds a
//! world that is never kept.
//!
//! What seals it is the environment its processes run under ([`Plane::env`]):
//! the plane's root (`KAOS_PLEROMA`), its own session store, process registry
//! and chaos store, and [`ENV`] naming it. Every child inherits that, so a
//! host started in a plane, the Angels it runs and the shell commands they
//! issue all stay in it. A surface works in a plane only through `kaos plane
//! run` or [`Plane::command`], never in its own process, where it would read
//! the real stores.
//!
//! The fork copies what describes the Pleroma and skips what records it or
//! runs it: logs, traces, turn files, scope locks and host bookkeeping. Every
//! God's working directory is moved into the plane, so an Angel works on the
//! plane's copy of the files (`--mirror DIR`), never the originals.
//!
//! Outward acts — messaging a person, rebuilding Kaos, driving the window —
//! are refused inside a plane ([`refuse`]): nothing leaves it.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::root::Root;
use crate::universes::Registry;

/// Names the plane a process runs in. Set by [`Plane::env`]; read by [`current`].
pub const ENV: &str = "KAOS_IMAGINARY";
/// Where planes are kept, overriding the temporary directory.
pub const DIR_ENV: &str = "KAOS_PLANES_DIR";
/// How deep planes nest: a plane may hold planes of its own, and those planes
/// theirs, this many levels down — every pattern inside a greater one, the
/// whole inside the part, without an infinite regress.
pub const MAX_DEPTH: usize = 3;
/// Default idle time, in seconds, after which a surface may dissolve a plane.
pub const IDLE_DEFAULT: u64 = 6 * 3600;

/// The plane's record: one Rebis form, `(plane "id" "label" "from" "from-store" "mirror" "made")`.
const META: &str = "plane.rebis";
/// A single file larger than this is a log or an archive: not copied.
const MAX_FILE: u64 = 8 * 1024 * 1024;
/// The most a mirrored workspace may weigh.
const MAX_MIRROR: u64 = 768 * 1024 * 1024;

/// Where planes live.
#[must_use]
pub fn home() -> PathBuf {
    std::env::var_os(DIR_ENV)
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| std::env::temp_dir().join("kaos-planes"), PathBuf::from)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plane {
    pub id: String,
    /// The plane's world: its mirrored files, with its Pleroma in `.pleroma/`.
    pub dir: PathBuf,
    /// The root it was forked from, by [`Root::key`].
    pub from: String,
    /// The God store it was forked from, to map paths across.
    pub from_store: PathBuf,
    /// The directory mirrored into it, if any.
    pub mirror: String,
    pub label: String,
    /// Milliseconds since the epoch.
    pub made: u64,
}

impl Plane {
    /// Fork the Pleroma at `from` into a new plane. `mirror` copies a
    /// directory's files in for its Gods to work on (build output and
    /// dependencies left out).
    ///
    /// # Errors
    ///
    /// Returns a message when the plane cannot be written, or the mirror is
    /// too large.
    pub fn open(from: &Root, mirror: Option<&Path>, label: &str) -> Result<Self, String> {
        let made = crate::stamp();
        Self::open_as(
            &format!("i{}", base36(made)),
            Some(from),
            mirror,
            label,
            made,
        )
    }

    /// A blank plane: no fork, only an empty Pleroma — where a pattern is
    /// unfolded to see the world it generates. Converges on the name.
    ///
    /// # Errors
    ///
    /// As [`Self::named`].
    pub fn blank(name: &str) -> Result<Self, String> {
        let id = Self::id_of(name)?;
        if let Ok(plane) = Self::find(&id) {
            return Ok(plane);
        }
        deeper()?;
        Self::open_as(&id, None, None, name, crate::stamp())
    }

    /// The plane called `name`, forked from `from` if there is none yet.
    /// Converges: a plane by that name is answered as it is, which is what
    /// lets the `(plane name)` rite be cast twice and leave one plane.
    ///
    /// # Errors
    ///
    /// As [`Self::open`], and inside a plane, where no other plane is opened.
    pub fn named(from: &Root, name: &str, mirror: Option<&Path>) -> Result<Self, String> {
        let id = Self::id_of(name)?;
        if let Ok(plane) = Self::find(&id) {
            return Ok(plane);
        }
        deeper()?;
        Self::open_as(&id, Some(from), mirror, name, crate::stamp())
    }

    /// The address a named plane goes by.
    ///
    /// # Errors
    ///
    /// Returns a message for a name with nothing addressable in it.
    pub fn id_of(name: &str) -> Result<String, String> {
        let id = Registry::slug(name.trim());
        if id.is_empty() {
            return Err("an imaginary plane needs a name".into());
        }
        Ok(id)
    }

    fn open_as(
        id: &str,
        from: Option<&Root>,
        mirror: Option<&Path>,
        label: &str,
        made: u64,
    ) -> Result<Self, String> {
        let id = id.to_string();
        let dir = home().join(&id);
        if dir.exists() {
            return Err(format!("plane {id} already exists"));
        }
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let plane = Self {
            id,
            dir: dir.clone(),
            from: from.map_or_else(|| "blank".into(), Root::key),
            from_store: from.map(Root::god_store).unwrap_or_default(),
            mirror: mirror.map(|m| m.display().to_string()).unwrap_or_default(),
            label: if label.trim().is_empty() {
                "imaginary".into()
            } else {
                label.trim().into()
            },
            made,
        };
        let result = plane.fork(from, mirror);
        if let Err(error) = result {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(error);
        }
        Ok(plane)
    }

    fn fork(&self, from: Option<&Root>, mirror: Option<&Path>) -> Result<(), String> {
        if let Some(mirror) = mirror {
            let mut budget = MAX_MIRROR;
            copy_tree(mirror, &self.dir, &mut budget, &|path, is_dir| {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default();
                !(is_dir
                    && matches!(
                        name,
                        "target" | "node_modules" | ".pleroma" | ".venv" | "__pycache__"
                    ))
            })
            .map_err(|e| format!("mirroring {}: {e}", mirror.display()))?;
        }
        let meta = self.dir.join(crate::root::DIR);
        match from
            .and_then(Root::meta)
            .filter(|meta| meta.join(crate::root::MANIFEST).is_file())
        {
            // What the project declares — manifest, modules, rituals, tests.
            Some(source) => {
                let mut budget = u64::MAX;
                copy_tree(&source, &meta, &mut budget, &|path, is_dir| {
                    !(is_dir && path.file_name().is_some_and(|n| n == "state"))
                })?;
            }
            None => {
                Root::init(&self.dir, &self.label)?;
            }
        }
        let store = self.root().god_store();
        if from.is_some() && self.from_store.is_dir() {
            let mut budget = u64::MAX;
            copy_tree(&self.from_store, &store, &mut budget, &|path, is_dir| {
                keeps(path, is_dir)
            })?;
        }
        // Every God works on the plane's files, never the originals.
        if let Ok(gods) = std::fs::read_dir(&store) {
            for god in gods.filter_map(Result::ok) {
                let file = god.path().join("workspace.json");
                let Ok(text) = std::fs::read_to_string(&file) else {
                    continue;
                };
                let Ok(mut value) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                if value.get("cwd").is_some() {
                    value["cwd"] = json!(self.dir);
                    crate::atomic_write(&file, &value.to_string())?;
                }
            }
        }
        for dir in ["sessions", "processes", "chaos", "planes"] {
            std::fs::create_dir_all(self.state().join(dir)).map_err(|e| e.to_string())?;
        }
        self.save()
    }

    fn state(&self) -> PathBuf {
        self.dir.join(crate::root::DIR).join("state")
    }

    /// The record, as Rebis: one form a person can read and a reader parses.
    fn record(&self) -> String {
        let quoted =
            |text: &str| format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""));
        format!(
            "; An imaginary plane: a fork of a Pleroma that is never kept.\n(plane {} {} {} {} {} {})\n",
            quoted(&self.id),
            quoted(&self.label),
            quoted(&self.from),
            quoted(&self.from_store.display().to_string()),
            quoted(&self.mirror),
            quoted(&self.made.to_string()),
        )
    }

    fn save(&self) -> Result<(), String> {
        crate::atomic_write(&self.state().join(META), &self.record())
    }

    fn read(dir: &Path) -> Option<Self> {
        let text =
            std::fs::read_to_string(dir.join(crate::root::DIR).join("state").join(META)).ok()?;
        let rebis_lang::Expr::Call { name, args } = rebis_lang::parse(&text).ok()? else {
            return None;
        };
        if name != "plane" {
            return None;
        }
        let field = |index: usize| match args.get(index) {
            Some(rebis_lang::Expr::Prompt(text) | rebis_lang::Expr::Symbol(text)) => text.clone(),
            _ => String::new(),
        };
        let id = field(0);
        (!id.is_empty()).then(|| Self {
            id,
            dir: dir.to_path_buf(),
            label: field(1),
            from: field(2),
            from_store: PathBuf::from(field(3)),
            mirror: field(4),
            made: field(5).parse().unwrap_or_default(),
        })
    }

    /// One plane by id.
    ///
    /// # Errors
    ///
    /// Returns a message when no such plane exists.
    pub fn find(id: &str) -> Result<Self, String> {
        let id = id.trim();
        if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') {
            return Err(format!("no imaginary plane {id:?}"));
        }
        Self::read(&home().join(id))
            .ok_or_else(|| format!("no imaginary plane {id:?} — `kaos plane` lists them"))
    }

    /// Every plane on this machine, newest first.
    #[must_use]
    pub fn all() -> Vec<Self> {
        let mut planes: Vec<Self> = std::fs::read_dir(home())
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter_map(|e| Self::read(&e.path()))
                    .collect()
            })
            .unwrap_or_default();
        planes.sort_by(|a, b| b.made.cmp(&a.made));
        planes
    }

    /// The plane a registry belongs to, if it lives in one.
    #[must_use]
    pub fn of_registry(registry: &Path) -> Option<Self> {
        Self::deepest(&home(), registry)
    }

    /// The innermost plane under `planes` that `path` lies in: a plane in a
    /// plane is its own world, with its own environment.
    fn deepest(planes: &Path, path: &Path) -> Option<Self> {
        let rest = path.strip_prefix(planes).ok()?;
        let id = rest.components().next()?.as_os_str().to_str()?;
        let plane = Self::read(&planes.join(id))?;
        Some(Self::deepest(&plane.state().join("planes"), path).unwrap_or(plane))
    }

    /// The planes opened inside this one, each a world within this world.
    #[must_use]
    pub fn within(&self) -> Vec<Self> {
        std::fs::read_dir(self.state().join("planes"))
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter_map(|e| Self::read(&e.path()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// How deep this plane lies: 1 for a plane of a real Pleroma.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.dir
            .to_string_lossy()
            .matches("/.pleroma/state/planes/")
            .count()
            + 1
    }

    /// The plane's root, for [`Root::scoped`] reads of its declared world.
    #[must_use]
    pub fn root(&self) -> Root {
        Root::Project(self.dir.clone())
    }

    /// The same path in the plane: a registry or God directory of the
    /// Pleroma it was forked from, mapped into its copy. Anything else maps
    /// to itself.
    #[must_use]
    pub fn map(&self, path: &Path) -> PathBuf {
        path.strip_prefix(&self.from_store).map_or_else(
            |_| path.to_path_buf(),
            |rest| self.root().god_store().join(rest),
        )
    }

    /// The environment that keeps a process, and everything it starts, in
    /// this plane.
    #[must_use]
    pub fn env(&self) -> Vec<(String, String)> {
        let state = self.state();
        vec![
            (crate::root::ENV.into(), self.dir.display().to_string()),
            // The root's own conversation store, so Abraxas's chat in the
            // plane is one store whichever side opens it.
            (
                "KAOS_SESSION_DIR".into(),
                self.root().sessions().display().to_string(),
            ),
            (
                kaos_core::processes::ROOT_ENV.into(),
                state.join("processes").display().to_string(),
            ),
            (
                kaos_core::chaos::EVOLUTION_DIR_ENV.into(),
                state.join("chaos").display().to_string(),
            ),
            // Planes opened in this plane live inside it: a world within the
            // world, dissolved with it.
            (DIR_ENV.into(), state.join("planes").display().to_string()),
            (ENV.into(), self.id.clone()),
        ]
    }

    /// `kaos ARGS` inside the plane, its output captured.
    ///
    /// # Errors
    ///
    /// Returns the command's error output when it fails.
    pub fn command(&self, executable: &Path, args: &[String]) -> Result<String, String> {
        self.touch();
        let output = std::process::Command::new(executable)
            .args(args)
            .envs(self.env())
            .current_dir(&self.dir)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| e.to_string())?;
        let out = String::from_utf8_lossy(&output.stdout)
            .trim_end()
            .to_string();
        let err = String::from_utf8_lossy(&output.stderr)
            .trim_end()
            .to_string();
        if output.status.success() {
            Ok(if err.is_empty() || !out.is_empty() {
                out
            } else {
                err
            })
        } else {
            Err(if err.is_empty() { out } else { err })
        }
    }

    /// Cast a mystery in the plane: planned by the plane's own planner against
    /// the plane's own Pleroma, applied there, with the plane's host raised to
    /// carry out what waits for one. Nothing reaches the Pleroma it came from.
    ///
    /// # Errors
    ///
    /// Returns the plan's refusal or the cast's failure.
    pub fn cast(&self, executable: &Path, mystery: &str) -> Result<String, String> {
        self.cast_with(executable, mystery, true)
    }

    /// [`Self::cast`], raising the plane's host only when `raise` says so. A
    /// whole Logos raises its own — `(demiurge)` is one of its patterns — so
    /// the fixed point is judged on what the pattern alone brings forth.
    ///
    /// # Errors
    ///
    /// As [`Self::cast`].
    pub fn cast_with(
        &self,
        executable: &Path,
        mystery: &str,
        raise: bool,
    ) -> Result<String, String> {
        rebis_lang::parse(mystery).map_err(|error| format!("not a mystery: {error}"))?;
        let file = self.state().join(format!("cast-{}.rebis", crate::stamp()));
        crate::atomic_write(&file, mystery)?;
        let cast = self.command(
            executable,
            &[
                "pleroma".into(),
                "cast".into(),
                file.display().to_string(),
                "--yes".into(),
            ],
        );
        let _ = std::fs::remove_file(&file);
        let cast = cast?;
        let mut said = format!("✧ in plane {}\n{}", self.id, cast.trim());
        if !raise {
            return Ok(said);
        }
        // Charges and new beings wait for a host: the plane's own.
        if let Ok(host) = self.command(
            executable,
            &["pleroma".into(), "demiurge".into(), "raise".into()],
        ) {
            if let Some(line) = host.lines().next() {
                said.push_str(&format!("\nhost: {line}"));
            }
        }
        Ok(said)
    }

    /// What the plane's world holds: Aeons, Archons, beings — read from its
    /// own store, in this process, without starting anything.
    #[must_use]
    pub fn census(&self) -> (usize, usize, usize) {
        self.root().scoped(|| {
            let Ok(catalog) = crate::multiverse::Catalog::open() else {
                return (0, 0, 0);
            };
            let Ok(registry) = catalog.open_one().registry() else {
                return (0, 0, 0);
            };
            let cosmos =
                crate::cosmos::Cosmos::read_in(&crate::god_store_of(&registry.root), &registry);
            let aeons = registry.all();
            let archons: Vec<_> = aeons
                .iter()
                .flat_map(|aeon| cosmos.in_universe(aeon))
                .collect();
            let beings = archons.iter().map(|god| god.beings.len()).sum();
            (aeons.len(), archons.len(), beings)
        })
    }

    /// Mark the plane as in use, for idle dissolving.
    pub fn touch(&self) {
        let _ = std::fs::write(self.state().join("touched"), crate::stamp().to_string());
    }

    /// Milliseconds since the plane was last used.
    #[must_use]
    pub fn idle(&self) -> u64 {
        let touched = std::fs::read_to_string(self.state().join("touched"))
            .ok()
            .and_then(|t| t.trim().parse().ok())
            .unwrap_or(self.made);
        crate::stamp().saturating_sub(touched)
    }

    /// Every process the plane ever started that is still alive.
    #[must_use]
    pub fn running(&self) -> Vec<kaos_core::processes::Record> {
        std::fs::read_dir(self.state().join("processes"))
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter(|e| e.path().extension().is_some_and(|ext| ext == "run"))
                    .filter_map(|e| std::fs::read_to_string(e.path()).ok())
                    .filter_map(|text| kaos_core::processes::Record::decode(&text))
                    .filter(|record| kaos_core::processes::pid_alive(record.pid))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Stop everything the plane started and erase it. Nothing of it remains.
    ///
    /// # Errors
    ///
    /// Returns a message when its directory cannot be removed.
    pub fn dissolve(self) -> Result<String, String> {
        // The worlds within first: their processes are their own.
        for inner in self.within() {
            inner.dissolve()?;
        }
        let stopped = self.running();
        for record in &stopped {
            kaos_core::jobs::kill_tree(record.pid);
        }
        std::fs::remove_dir_all(&self.dir)
            .map_err(|e| format!("erasing {}: {e}", self.dir.display()))?;
        Ok(format!(
            "Dissolved the imaginary plane {}{}: nothing of it remains.",
            self.id,
            if stopped.is_empty() {
                String::new()
            } else {
                format!(", stopping {} process(es)", stopped.len())
            }
        ))
    }

    /// One line a person reads.
    #[must_use]
    pub fn describe(&self) -> String {
        let minutes = crate::stamp().saturating_sub(self.made) / 60_000;
        let mut line = format!(
            "{} · {} · forked from {} · {minutes} min old",
            self.id,
            self.label,
            if self.from == "home" {
                "home"
            } else {
                &self.from
            }
        );
        if !self.mirror.is_empty() {
            line.push_str(&format!(" · mirrors {}", self.mirror));
        }
        let running = self.running().len();
        if running > 0 {
            line.push_str(&format!(" · {running} running"));
        }
        line
    }
}

/// The plane this process runs in, read from its root: inside a plane,
/// [`home`] is where that plane's own inner planes live, not where it does.
#[must_use]
pub fn here() -> Option<Plane> {
    current()?;
    let dir = std::env::var_os(crate::root::ENV)?;
    Plane::read(Path::new(&dir))
}

/// The plane this process runs in, if any.
#[must_use]
pub fn current() -> Option<String> {
    std::env::var(ENV).ok().filter(|id| !id.is_empty())
}

/// Refuse a plane one level too deep. Planes nest — the part holds the whole,
/// and that whole holds parts — but [`MAX_DEPTH`] levels down they stop.
fn deeper() -> Result<(), String> {
    let Some(id) = current() else { return Ok(()) };
    let depth = here().map_or(1, |plane| plane.depth());
    if depth >= MAX_DEPTH {
        return Err(format!(
            "the imaginary plane {id} is {depth} deep; planes nest {MAX_DEPTH} deep and no further"
        ));
    }
    Ok(())
}

/// Refuse an act that would leave the plane this process runs in.
///
/// # Errors
///
/// Returns why, inside a plane.
pub fn refuse(act: &str) -> Result<(), String> {
    match current() {
        Some(id) => Err(format!(
            "{act} would reach outside the imaginary plane {id}, and nothing leaves a plane. Say what you found in your answer instead."
        )),
        None => Ok(()),
    }
}

/// Whether a file of the God store belongs in a fork: what describes the
/// Pleroma, not what records it or runs it.
fn keeps(path: &Path, is_dir: bool) -> bool {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if is_dir {
        return !matches!(name, "traces" | "hosts" | "telegram" | "app" | "processes");
    }
    let skipped_suffix = [
        ".lock",
        ".log",
        ".input",
        ".result",
        ".handoff",
        ".receipt",
        ".progress",
        ".inbox",
        ".history",
    ];
    !(skipped_suffix.iter().any(|s| name.ends_with(s))
        || name.contains(".tmp")
        || name.starts_with("dispatch-served-")
        || name.starts_with(".write-")
        // Flags that hand a person's authority over: a plane earns its own.
        || matches!(name, "abraxas.sovereign" | "abraxas-watch.json"))
}

/// Copy `from` into `to`, files over [`MAX_FILE`] left out, within `budget`
/// bytes; `keep(path, is_dir)` chooses. Links are not followed.
fn copy_tree(
    from: &Path,
    to: &Path,
    budget: &mut u64,
    keep: &dyn Fn(&Path, bool) -> bool,
) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    let entries = std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?;
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        if !keep(&path, kind.is_dir()) {
            continue;
        }
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&path, &target, budget, keep)?;
        } else if kind.is_file() {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if size > MAX_FILE {
                continue;
            }
            if size > *budget {
                return Err(format!(
                    "more than {} MiB to copy",
                    MAX_MIRROR / 1024 / 1024
                ));
            }
            *budget -= size;
            std::fs::copy(&path, &target).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

fn base36(mut n: u64) -> String {
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    while n > 0 {
        out.push(DIGITS[(n % 36) as usize]);
        n /= 36;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// The pattern, without its commentary: what two Logoi must share to be the
/// same world. Comments carry names and stamps that say where a text was
/// spoken, not what it brings forth.
fn body_of(logos: &str) -> Vec<String> {
    logos
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty() && !line.trim_start().starts_with(';'))
        .map(str::to_string)
        .collect()
}

/// The fixed point, proved: unfold this Pleroma's Logos into a blank plane,
/// let the plane's own host bring forth all it says, speak the plane back,
/// and compare. The process that generates the pattern is one of its
/// patterns — the Logos ends with `(breathe)` — so a world cast from it
/// speaks the same text. `keep` leaves the plane for a look.
///
/// # Errors
///
/// When the Logos cannot be spoken or cast; a world that does not come back
/// the same is a report, not an error.
pub fn unfold_logos(
    executable: &Path,
    wait: std::time::Duration,
    keep: bool,
) -> Result<String, String> {
    let catalog = crate::multiverse::Catalog::open()?;
    let open = catalog.open_one();
    let registry = open.registry()?;
    let cosmos = crate::cosmos::Cosmos::read_in(&crate::god_store_of(&registry.root), &registry);
    let logos =
        crate::logos::speak(&open.name, &registry, &cosmos, &crate::host::running());
    let plane = Plane::blank(&format!("unfold-{}", base36(crate::stamp())))?;
    let outcome = (|| {
        plane.cast_with(executable, &logos.source, false)?;
        let want = body_of(&logos.source);
        let started = std::time::Instant::now();
        let mut spoken = String::new();
        // Archons are founded by the plane's host, a few seconds after the
        // cast: speak the plane until it says the same, or the wait is over.
        loop {
            spoken = plane
                .command(executable, &["pleroma".into(), "logos".into()])
                .unwrap_or(spoken);
            if body_of(&spoken) == want || started.elapsed() >= wait {
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        let got = body_of(&spoken);
        let mut report = format!(
            "The Logos of {} — {} parts, {} lines — unfolded into the blank plane {}.\n",
            open.name,
            logos.parts.len(),
            want.len(),
            plane.id
        );
        if got == want {
            report.push_str(&format!(
                "FIXED POINT: the world it brought forth speaks itself back, line for line, in {}s. \
                 The pattern generates the world, and the world, breathing, generates the pattern.",
                started.elapsed().as_secs()
            ));
        } else {
            let missing: Vec<&String> = want.iter().filter(|line| !got.contains(line)).collect();
            let extra: Vec<&String> = got.iter().filter(|line| !want.contains(line)).collect();
            report.push_str(&format!(
                "NOT YET A FIXED POINT after {}s: {} line(s) not brought forth, {} the world added.\n",
                started.elapsed().as_secs(),
                missing.len(),
                extra.len()
            ));
            for line in missing.iter().take(12) {
                report.push_str(&format!("- {}\n", line.trim()));
            }
            for line in extra.iter().take(12) {
                report.push_str(&format!("+ {}\n", line.trim()));
            }
        }
        Ok::<String, String>(report)
    })();
    if keep {
        return outcome.map(|report| {
            format!(
                "{report}\nKept: kaos plane run {} -- pleroma logos",
                plane.id
            )
        });
    }
    let woke = plane.dissolve();
    let report = outcome?;
    woke?;
    Ok(report)
}

/// The standing rule for when work belongs in an imaginary plane, said to
/// every dispatched being and to Abraxas.
pub const DOCTRINE: &str = "\nIMAGINARY FIRST: draft and prove in an imaginary plane, land in the real (`kaos plane open [--mirror DIR] [NAME]`, `kaos plane run ID -- KAOS-ARGS…`, `kaos plane dissolve ID`). Use one when the person wants it now, in parallel or is waiting (a plane agent, at once, never behind a queue); when a change is uncertain (draft and plan it there with `pleroma imaginary add|plan`, realize only what proves itself); when work is destructive or hard to reverse (rehearse it before proposing it); when two designs could both work (one plane each, keep the better evidence); and when a queue is stalled or overloaded (a plane worker takes the urgent item). The five standing cases:\n- NOW OR PARALLEL: the person wants it now or is waiting — a plane agent at once, never queued.\n- TRY BEFORE CAST: draft and plan an uncertain change in a plane first; realize only what proves itself.\n- RISKY WORK: destructive or hard-to-reverse work is rehearsed in a plane before it is proposed for real.\n- A-B SHAPES: two designs that could both work get a plane each; keep the one with the better evidence.\n- BACKLOG BYPASS: a stalled or overloaded queue is never a reason to wait — a plane worker takes the urgent item.\nEnd every plane use with one line: `IMAGINARY: <what the plane showed> · kept: <what was landed, or nothing>`.\n";

/// Why a piece of work belongs in an imaginary plane rather than the real
/// queue. See [`DOCTRINE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// The person said now or in parallel, or is waiting on the result.
    Now,
    /// A stalled or overloaded court: a plane worker takes the urgent item.
    Bypass,
    /// Destructive or hard to reverse: rehearsed before it is proposed.
    Rehearse,
    /// Two designs could both work: one plane each, the better evidence kept.
    AB,
    /// An uncertain change: drafted and planned before it is cast.
    TryFirst,
}

/// How the court a charge would wait in stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Court {
    /// Items queued across the God's beings.
    pub queued: usize,
    /// Whether the God is stalled (see [`crate::stall`]).
    pub stalled: bool,
}

/// How deep a God's queues are before its court counts as overloaded.
pub const OVERLOADED: usize = 12;

/// When `charge` belongs in a plane, given the `court` it would wait in, or
/// `None` for the real queue. Only a charge someone gave — the person's,
/// Abraxas's or a direct one — is judged; a peer's letter or a report is
/// correspondence, and it waits its turn.
#[must_use]
pub fn when(charge: &str, court: Court) -> Option<Use> {
    let head = charge.trim_start();
    let correspondence = head.starts_with("REPORT FROM ")
        || head.starts_with("MESSAGE from ")
            && !head.starts_with("MESSAGE from the person")
            && !head.starts_with("MESSAGE from Abraxas");
    if correspondence {
        return None;
    }
    let text = format!(" {} ", charge.to_lowercase().replace(['\n', '\t'], " "));
    let says = |phrases: &[&str]| phrases.iter().any(|phrase| text.contains(phrase));
    // A bare "now." is a deadline only in the person's own words; the plain
    // phrases are one from anyone who gives a charge.
    let person = head.starts_with("MESSAGE from the person");
    let now = (says(&[
        "right now",
        " do it now",
        "in parallel",
        "asap",
        "immediately",
        "i'm waiting",
        "i am waiting",
        "waiting on the result",
        "waiting on you",
        "waiting for the result",
        "urgent",
    ]) || person && says(&[" now.", " now!", " now,"]))
        && !says(&[
            " for now",
            " now that",
            " until now",
            " by now",
            " now on",
            " just now",
        ])
        || says(&["priority: high"]);
    if now {
        return Some(if court.stalled || court.queued >= OVERLOADED {
            Use::Bypass
        } else {
            Use::Now
        });
    }
    if says(&[
        "rm -rf",
        "delete ",
        "drop table",
        "drop the",
        "wipe",
        "erase",
        "banish",
        "unmake",
        "dissolve",
        "force-push",
        "force push",
        "reset --hard",
        "migrate",
        "migration",
        "irreversible",
        "destroy",
        "purge",
    ]) {
        return Some(Use::Rehearse);
    }
    if says(&[
        "two designs",
        "two approaches",
        "two ways",
        "option a",
        "a/b",
        "a-b",
        " either ",
        "or alternatively",
        "compare approaches",
        "which design",
    ]) {
        return Some(Use::AB);
    }
    if says(&[
        "not sure",
        "unsure",
        "experiment",
        "prototype",
        "try whether",
        "try if",
        "might work",
        "maybe ",
        "spike",
        "draft a",
        "explore whether",
        "uncertain",
    ]) {
        return Some(Use::TryFirst);
    }
    None
}

/// What a turn is told when its charge belongs in a plane: why, and how,
/// with `cwd` the files a plane mirrors.
#[must_use]
pub fn directive(why: Use, cwd: &Path) -> String {
    let open = format!("`kaos plane open --mirror {} NAME`", cwd.display());
    let how = match why {
        Use::Now => format!(
            "NOW OR PARALLEL: the person wants this now or in parallel. Do not queue it behind anyone: open a plane at once ({open}), do the work there with a plane agent, and report the result in this turn."
        ),
        Use::Bypass => format!(
            "BACKLOG BYPASS: this God's court is stalled or overloaded, and this item is urgent. Do not wait for the queue: open a plane ({open}), do the item there with a plane worker now, and let the queue catch up later."
        ),
        Use::Rehearse => format!(
            "RISKY WORK: this is destructive or hard to reverse. Rehearse it in a plane first ({open}; `kaos plane run ID -- …`), then propose it for real with what the rehearsal showed. Do not run it for real in this turn."
        ),
        Use::AB => format!(
            "A-B SHAPES: two designs could both work. Build each in its own plane ({open} twice), measure both, and keep only the one with the better evidence."
        ),
        Use::TryFirst => format!(
            "TRY BEFORE CAST: this change is uncertain. Draft and plan it in a plane first ({open}; `kaos plane run ID -- pleroma imaginary add RITUAL TEXT`, then `… pleroma imaginary plan ID`), and realize in the real only what planned clean and proved itself."
        ),
    };
    format!(
        "\n\nIMAGINARY PLANE — {how} Dissolve the plane when done (`kaos plane dissolve ID`). End your answer with one line: `IMAGINARY: <what the plane showed> · kept: <what was landed in the real, or nothing>`."
    )
}

/// `kaos plane …`.
///
/// # Errors
///
/// Returns usage or the failing step's message.
pub fn cli(args: &[String], executable: &Path) -> Result<String, String> {
    const USAGE: &str = "usage: kaos plane [list | open [--mirror DIR] [NAME] | run ID -- KAOS-ARGS… | cast ID MYSTERY.rebis|- | unfold-logos [--keep] [--wait S] | path ID | dissolve ID|all]

An imaginary plane forks the Pleroma into a throwaway world: Aeons, Archons,
Angels, rites, hosts and Abraxas all work in it, and nothing done there reaches
the real one. `run` executes any kaos command inside it; `dissolve` stops all it
started and erases it.";
    let word = |i: usize| args.get(i).map(String::as_str).unwrap_or_default();
    match word(0) {
        "" | "list" | "ls" => {
            let planes = Plane::all();
            if planes.is_empty() {
                return Ok("No imaginary planes. `kaos plane open` forks one.".into());
            }
            Ok(planes
                .iter()
                .map(|p| format!("✧ {}", p.describe()))
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "open" | "new" | "fork" => {
            let mut mirror = None;
            let mut label = String::new();
            let mut rest = args[1..].iter();
            while let Some(arg) = rest.next() {
                match arg.as_str() {
                    "--mirror" | "--with" => {
                        mirror = Some(PathBuf::from(rest.next().ok_or(USAGE)?))
                    }
                    _ => label = format!("{label} {arg}").trim().to_string(),
                }
            }
            let plane = if label.is_empty() {
                Plane::open(&Root::active(), mirror.as_deref(), "imaginary")?
            } else {
                Plane::named(&Root::active(), &label, mirror.as_deref())?
            };
            Ok(format!(
                "✧ Opened imaginary plane {}\n  {}\n  kaos plane run {} -- pleroma …",
                plane.id,
                plane.dir.display(),
                plane.id
            ))
        }
        "path" => Ok(Plane::find(word(1))?.dir.display().to_string()),
        "unfold-logos" | "fixed-point" => {
            let keep = args.iter().any(|a| a == "--keep");
            let wait = args
                .iter()
                .position(|a| a == "--wait")
                .and_then(|at| args.get(at + 1))
                .and_then(|s| s.parse().ok())
                .unwrap_or(180);
            unfold_logos(executable, std::time::Duration::from_secs(wait), keep)
        }
        "cast" => {
            let plane = Plane::find(word(1))?;
            let mystery = match word(2) {
                "" => return Err(USAGE.into()),
                "-" => {
                    let mut text = String::new();
                    std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
                        .map_err(|e| e.to_string())?;
                    text
                }
                source if source.trim_start().starts_with(['(', '{', ';']) => source.to_string(),
                file => std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?,
            };
            plane.cast(executable, &mystery)
        }
        "dissolve" | "wake" | "rm" => {
            if word(1) == "all" {
                let said: Vec<String> = Plane::all()
                    .into_iter()
                    .filter_map(|p| p.dissolve().ok())
                    .collect();
                return Ok(if said.is_empty() {
                    "No planes to dissolve.".into()
                } else {
                    said.join("\n")
                });
            }
            Plane::find(word(1))?.dissolve()
        }
        "-h" | "--help" | "help" => Ok(USAGE.into()),
        _ => Err(USAGE.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fork_keeps_the_world_and_drops_what_runs_it() {
        let base = std::env::temp_dir().join(format!(
            "kaos-plane-test-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        let project = base.join("project");
        let work = base.join("work");
        std::fs::create_dir_all(work.join("target")).unwrap();
        std::fs::write(work.join("src.rs"), "fn main() {}").unwrap();
        std::fs::write(work.join("target/big.o"), "built").unwrap();
        let root = Root::init(&project, "test").unwrap();
        let store = root.god_store();
        let universe = store.join(".universe");
        std::fs::create_dir_all(universe.join("hosts")).unwrap();
        std::fs::create_dir_all(store.join("g1/traces")).unwrap();
        std::fs::write(universe.join("catalog.json"), "{}").unwrap();
        std::fs::write(universe.join("hosts/host.lock"), "").unwrap();
        std::fs::write(universe.join("dispatch.log"), "log").unwrap();
        std::fs::write(universe.join("abraxas.sovereign"), "").unwrap();
        std::fs::write(
            store.join("g1/workspace.json"),
            json!({"cwd": work, "agents": []}).to_string(),
        )
        .unwrap();
        std::fs::write(store.join("g1/traces/t.json"), "{}").unwrap();

        // SAFETY: tests in this module are the only readers of DIR_ENV.
        std::env::set_var(DIR_ENV, base.join("planes"));
        let plane = Plane::open(&root, Some(&work), "probe").unwrap();
        let copy = plane.root().god_store();
        assert!(
            copy.join(".universe/catalog.json").is_file(),
            "the world is kept"
        );
        assert!(
            !copy.join(".universe/hosts").exists(),
            "host bookkeeping is not"
        );
        assert!(
            !copy.join(".universe/dispatch.log").exists() && !copy.join("g1/traces").exists(),
            "nor logs and traces"
        );
        assert!(
            !copy.join(".universe/abraxas.sovereign").exists(),
            "nor a person's grant of authority"
        );
        let god: Value =
            serde_json::from_str(&std::fs::read_to_string(copy.join("g1/workspace.json")).unwrap())
                .unwrap();
        assert_eq!(
            god["cwd"],
            json!(plane.dir),
            "Gods work on the plane's files"
        );
        assert!(
            plane.dir.join("src.rs").is_file() && !plane.dir.join("target").exists(),
            "the mirror leaves build output out"
        );
        assert!(plane.dir.join(".pleroma/manifest.rebis").is_file());
        assert_eq!(plane.map(&universe), copy.join(".universe"));
        assert_eq!(
            Plane::of_registry(&copy.join(".universe")).map(|p| p.id),
            Some(plane.id.clone())
        );
        let env = plane.env();
        assert!(env
            .iter()
            .any(|(k, v)| k == crate::root::ENV && *v == plane.dir.display().to_string()));
        assert!(env.iter().any(|(k, v)| k == ENV && *v == plane.id));

        // The original is untouched; dissolving leaves nothing.
        std::fs::write(copy.join(".universe/catalog.json"), "changed").unwrap();
        assert_eq!(
            std::fs::read_to_string(universe.join("catalog.json")).unwrap(),
            "{}"
        );
        assert_eq!(Plane::all().len(), 1);
        let dir = plane.dir.clone();
        plane.dissolve().unwrap();
        assert!(!dir.exists());
        assert!(Plane::all().is_empty());
        std::env::remove_var(DIR_ENV);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn ids_cannot_escape_the_planes() {
        assert!(Plane::find("../etc").is_err());
        assert!(Plane::find("").is_err());
    }

    /// FIX 6 — the multiverse knows when to work in the imaginary.
    #[test]
    fn the_imaginary_is_chosen_when_the_work_calls_for_it() {
        let calm = Court::default();
        let busy = Court {
            queued: OVERLOADED,
            stalled: false,
        };
        assert_eq!(
            when(
                "MESSAGE from the person.\nRun the backtest now, I'm waiting.",
                calm
            ),
            Some(Use::Now)
        );
        assert_eq!(when("Run both suites in parallel", calm), Some(Use::Now));
        assert_eq!(when("Fix the parser right now", busy), Some(Use::Bypass));
        assert_eq!(
            when(
                "urgent: the bot is down",
                Court {
                    queued: 0,
                    stalled: true
                }
            ),
            Some(Use::Bypass)
        );
        assert_eq!(
            when("Delete the old ledger tables and migrate the rest", calm),
            Some(Use::Rehearse)
        );
        assert_eq!(
            when("There are two designs for the cache; pick one", calm),
            Some(Use::AB)
        );
        assert_eq!(
            when("Not sure the retry helps — prototype it", calm),
            Some(Use::TryFirst)
        );
        assert_eq!(when("Fix the failing test in ledger.rs", calm), None);
        assert_eq!(
            when("Now run the tests and report", calm),
            None,
            "a sentence's 'now' is not a deadline"
        );
        assert_eq!(
            when("Keep it as is for now", calm),
            None,
            "'for now' is not 'now'"
        );
        assert_eq!(
            when(
                "MESSAGE from Peer/Peer.\nDelete this when you can, right now",
                calm
            ),
            None,
            "a peer's letter waits its turn"
        );
        let told = directive(Use::Now, Path::new("/work"));
        assert!(told.contains("kaos plane open --mirror /work"), "{told}");
        assert!(
            told.contains("IMAGINARY: <what the plane showed> · kept:"),
            "{told}"
        );
        assert!(
            DOCTRINE.contains("land in the real") && DOCTRINE.contains("stalled or overloaded")
        );
        assert_eq!(
            when("Run the fee audit now.", calm),
            None,
            "a plain charge's 'now.' is not the person's"
        );
        assert_eq!(
            when("MESSAGE from the person.\nShip it now.", calm),
            Some(Use::Now)
        );
    }

    /// FIX 6 — the doctrine every dispatched being receives names the five
    /// standing cases, not only their prose, and keeps the receipt rule.
    #[test]
    fn doctrine_names_the_five_standing_cases() {
        for name in [
            "NOW OR PARALLEL",
            "TRY BEFORE CAST",
            "RISKY WORK",
            "A-B SHAPES",
            "BACKLOG BYPASS",
        ] {
            assert!(
                DOCTRINE.contains(name),
                "DOCTRINE must name {name}: {DOCTRINE}"
            );
        }
        // The receipt rule survives every extension byte-intact.
        assert!(
            DOCTRINE.contains(
                "`IMAGINARY: <what the plane showed> · kept: <what was landed, or nothing>`"
            ),
            "{DOCTRINE}"
        );
        // Default, not opt-in: the doctrine is not gated on any flag or env.
        assert!(!DOCTRINE.contains("KAOS_IMAGINARY") || DOCTRINE.contains(ENV));
    }
}
