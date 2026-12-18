//! A multiverse as a portable Rebis project — the shape `~/code/loki` has.
//!
//! A multiverse's state is already files under one directory: `registry.json`,
//! one folder per universe, each with `laws.json`, `members.json`,
//! `rituals/*.rebis`, `chronicle/*.tsv` and `genesis.rebis`. Nothing needs
//! converting to be carried in git or copied between machines.
//!
//! What a directory alone does not give a person is a *program* — one file
//! they can read, version and cast elsewhere that says what this world is.
//! [`export`] writes that program: every universe of the multiverse as the
//! Rebis that would rebuild it, laws, bonds, Gods, vigils, links, genesis and
//! all. That is the whole project: the folder is the state, the program is
//! the source. Neither half needs Kaos to read.
//!
//! [`import`] is the other half: cast a project's program into a catalogue
//! and the world it names is built — universes created, laws decreed, Gods
//! founded, beings invited, vigils consecrated — converging on names, so
//! casting it twice changes nothing. A founding is files, so an import
//! carries a God out in full; only the *turns* are left for the first window
//! that opens it, and its first objective waits in its own inbox for that.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::cosmos::Cosmos;
use crate::delivery::{self, Host, Landing};
use crate::multiverse::Catalog;
use crate::rite::Rite;
use crate::universes::Registry;

/// The file a materialised program is written to, inside the project.
pub const PROGRAM: &str = "multiverse.rebis";

/// The folder an exported project carries, inside the project: one
/// subdirectory per universe, its memory copied whole.
pub const UNIVERSES_DIR: &str = "universes";

/// The source of a materialisation: the multiverse as it is right now, or one
/// carried in a project directory on disk.
#[derive(Debug, Default)]
pub enum Source {
    /// The multiverse currently open, or the one `--mv` names.
    #[default]
    Here,
    /// A project directory: its `multiverse.rebis` is the program; the
    /// optional `universes/` folder carries each universe's memory — the
    /// chronicles and rituals a casting cannot speak.
    Project(PathBuf),
}

/// A multiverse made source, ready to be carried.
#[derive(Debug)]
pub struct MultiverseSource {
    /// The multiverse's id, as the program's header names it.
    pub id: String,
    pub name: String,
}

impl MultiverseSource {
    /// Read the multiverse `which` names out of `catalog`.
    ///
    /// A `Source::Here` reads the multiverse as it is on disk. A project
    /// imports the same way it exports: its `multiverse.rebis` is the truth
    /// about the shape, so it is cast, and the world it names is built in
    /// `catalog`.
    ///
    /// # Errors
    ///
    /// Returns a message when the multiverse is unknown, its registry cannot
    /// be read, or a project's program does not plan.
    pub fn open(catalog: &Catalog, which: Source) -> Result<Self, String> {
        match which {
            Source::Here => {
                let here = catalog.open_one();
                Ok(Self {
                    id: here.id.clone(),
                    name: here.name.clone(),
                })
            }
            Source::Project(project) => incarnate(&catalog.root, &project),
        }
    }

    /// A project directory holding a materialised multiverse, whether it was
    /// written by [`export`] or is simply a checkout of one. Reading one is
    /// cheap: the program's header names the world, and nothing on disk has
    /// to exist yet.
    ///
    /// # Errors
    ///
    /// Returns a message when the directory has no program in it.
    pub fn project_at(project: &Path) -> Result<Self, String> {
        let program = project.join(PROGRAM);
        let text = std::fs::read_to_string(&program).map_err(|_| {
            format!(
                "{} is not a materialised multiverse: no {PROGRAM}",
                project.display()
            )
        })?;
        let header = |prefix: &str, fallback: &str| -> String {
            text.lines()
                .find_map(|line| line.strip_prefix(prefix))
                .map(str::to_string)
                .unwrap_or_else(|| fallback.to_string())
        };
        let id = header(";; multiverse ", "project");
        Ok(Self {
            name: header(";; name ", &id),
            id,
        })
    }
}

/// Write the program and copy every universe's own files into the project.
///
/// The program is the source — every universe of the multiverse as the Rebis
/// that would rebuild it, castable anywhere. The `universes/` folder beside
/// it is the memory — chronicles, rituals, genesis, the files a casting
/// cannot speak. Together they are the whole world, and both are plain files
/// a repository can version. `project` is where the world lands, typically a
/// checkout: `~/code/loki`.
///
/// # Errors
///
/// Returns the message of the first file that could not be written, or of the
/// first universe whose state could not be read.
pub fn export(
    catalog: &Catalog,
    which: Source,
    project: &Path,
) -> Result<MultiverseSource, String> {
    let (root, id, name) = match &which {
        Source::Here => {
            let here = catalog.open_one();
            (catalog.root.clone(), here.id.clone(), here.name.clone())
        }
        Source::Project(_) => {
            return Err(
                "exporting a project takes a multiverse that lives here, not another project"
                    .into(),
            )
        }
    };
    let registry = Registry::open_in(&root)?;
    let source = materialise(&registry, &id, &name)?;
    std::fs::create_dir_all(project).map_err(|e| e.to_string())?;
    crate::atomic_write(&project.join(PROGRAM), &source)?;
    for universe in registry.all() {
        copy_universe(&universe, &project.join(UNIVERSES_DIR).join(&universe.id))?;
    }
    Ok(MultiverseSource { id, name })
}

/// Build a multiverse from a project directory that carries one.
///
/// The program is cast into `catalog`, so universes are created, laws
/// decreed, Gods founded and their households invited — and every universe
/// the export took files for gets its memory laid back over the fresh shape.
/// Casting the same project twice builds the same world twice: every rite
/// converges, so the second pass finds what the first made and changes
/// nothing.
///
/// # Errors
///
/// Returns the planner's refusal, or the message of the first file that
/// could not be written.
pub fn import(catalog: &Catalog, project: &Path) -> Result<MultiverseSource, String> {
    incarnate(&catalog.root, project)
}

/// [`import`], into one multiverse of the catalogue rather than the first.
///
/// # Errors
///
/// See [`import`].
pub fn import_into(
    multiverse: &crate::Multiverse,
    project: &Path,
) -> Result<MultiverseSource, String> {
    incarnate(&multiverse.root, project)
}

/// Cast a project's program into `catalog` and read back the world it built.
///
/// # Errors
///
/// Returns the planner's refusal, or the message of the first rite that
/// failed to land.
fn incarnate(registry_root: &Path, project: &Path) -> Result<MultiverseSource, String> {
    let program = project.join(PROGRAM);
    let text = std::fs::read_to_string(&program)
        .map_err(|error| format!("{}: {error}", program.display()))?;
    let mut registry = Registry::open_in(registry_root)?;
    let origin = registry.active();
    // This catalogue's own God store, not whatever the process default is: a
    // test, a host, or a shell pointed at a scratch world must read that
    // world's Gods, and never the ones beside the open window.
    let cosmos = Cosmos::read_in(&crate::god_store_of(registry_root), &registry);
    let officiant = crate::ritual::Officiant {
        registry: &registry,
        cosmos: &cosmos,
        universe: origin,
        god: String::new(),
        by: "migration".into(),
    };
    let casting = crate::ritual::plan(&text, &officiant)?;
    let mut host = Queue {
        catalog: registry_root.to_path_buf(),
        project: project.to_path_buf(),
        founded: BTreeMap::new(),
    };
    let outcome = delivery::apply(&mut registry, &casting, &mut host);
    if !outcome.failed.is_empty() {
        return Err(outcome
            .failed
            .iter()
            .map(|(rite, why)| format!("{rite}: {why}"))
            .collect::<Vec<_>>()
            .join("; "));
    }
    // The memory the export carried goes over the universes the casting made,
    // after the casting rather than during it: a chronicle file the casting
    // itself wrote would be overwritten mid-plan otherwise.
    for universe in Registry::open_in(registry_root)?.all() {
        let carried = project.join(UNIVERSES_DIR).join(&universe.id);
        if carried.is_dir() {
            restore_universe(&carried, &universe)?;
        }
    }
    // The identity the program's own header names: what crossed was the
    // project, and the project is what says which world it is.
    let header = |prefix: &str, fallback: &str| -> String {
        text.lines()
            .find_map(|line| line.strip_prefix(prefix))
            .map(str::to_string)
            .unwrap_or_else(|| fallback.to_string())
    };
    let id = header(";; multiverse ", "project");
    Ok(MultiverseSource {
        name: header(";; name ", &id),
        id,
    })
}

/// The materialisation host: an import is the one host that carries out every
/// rite it is given. A God is a workspace on disk before it is a process, so
/// founding writes it in full; inviting a being into it is a line in that
/// same workspace, and a line is all an import needs — the turns are left
/// for the first window that opens the God.
struct Queue {
    /// The catalogue the world is being built in; its parent is the God store.
    /// A registry is opened fresh wherever a rite needs one, because the
    /// casting's own copy is already borrowed by [`delivery::apply`].
    catalog: PathBuf,
    /// The project the program came from — the directory a founded God's
    /// workspace names as its own.
    project: PathBuf,
    /// `lowercased name → id` for every God this casting founded, so the
    /// rites below a founding can address it by name before the disk knows.
    founded: BTreeMap<String, String>,
}

impl Host for Queue {
    fn god_rite(&mut self, god: &str, rite: &Rite) -> Result<Landing, String> {
        apply_directly(&self.catalog, &self.founded, god, rite)
    }

    fn found(
        &mut self,
        universe: &crate::universes::Universe,
        name: &str,
        objective: &str,
    ) -> Result<Landing, String> {
        // Converges: a God of this name in this universe is not founded twice.
        // The map is filled as the casting goes, because the Cosmos on disk
        // cannot know about a God this same program founded a moment ago.
        if let Some(id) = self
            .founded
            .get(&name.trim().to_lowercase())
            .cloned()
            .or_else(|| {
                // The God store this catalogue belongs to, not the process's
                // default one: an import into a scratch or project root must
                // not converge on a God that lives somewhere else entirely.
                let registry = Registry::open_in(&self.catalog).ok()?;
                let cosmos = Cosmos::read_in(&crate::god_store_of(&self.catalog), &registry);
                delivery::founded_god(&cosmos, universe, name)
            })
        {
            // The mapping is recorded even on convergence: a second pass
            // founds nothing, but the household below it still addresses its
            // beings by name, and those names have to resolve to this God.
            self.founded.insert(name.trim().to_lowercase(), id.clone());
            return Ok(Landing::done(format!(
                "{name} already lives in {} ({id})",
                universe.name
            )));
        }
        let id = crate::host::found_god(&crate::god_store_of(&self.catalog), &self.project, name)?;
        crate::place(&Registry::open_in(&self.catalog)?, &id, universe)?;
        if !objective.trim().is_empty() {
            delivery::post(
                &crate::god_store_of(&self.catalog)
                    .join(&id)
                    .join("universe")
                    .join("inbox"),
                &[Rite::Charge {
                    god: id.clone(),
                    being: "0".into(),
                    message: objective.to_string(),
                }],
            )?;
        }
        self.founded.insert(name.trim().to_lowercase(), id.clone());
        Ok(Landing::done(format!(
            "God {id} founded in {} · its objective waits in its inbox",
            universe.name
        )))
    }

    fn founded(&mut self, _universe: &crate::universes::Universe, name: &str) -> Option<String> {
        self.founded.get(&name.trim().to_lowercase()).cloned()
    }
}

/// Carry out a God-scoped rite on the workspace itself.
///
/// An import is the one cast that is *meant* to reach into workspaces: the
/// program is a declaration of what the world holds, and a household that
/// arrives as a fresh workspace with an empty roster would be a world that
/// lost its people in the move. So the four rites a household is built from
/// are applied here, against the files, the same way a window applies an
/// inbox rite:
///
/// - `invoke` invites a being, converging on its name;
/// - `charge` queues a message in the being's own queue;
/// - `bind` links two beings;
/// - `consecrate` sets a being's vigil.
///
/// Anything else is refused rather than dropped: an import that quietly
/// skipped a rite would build a world that was not the one the program said.
fn apply_directly(
    catalog: &Path,
    founded: &BTreeMap<String, String>,
    god: &str,
    rite: &Rite,
) -> Result<Landing, String> {
    let store = crate::god_store_of(catalog);
    let id = match god.strip_prefix("name:") {
        Some(name) => match founded.get(&name.to_lowercase()).cloned() {
            Some(id) => id,
            // A converged second pass found the God on disk and planned no
            // founding, so the map is empty; the name still answers, in the
            // world this program builds. A name nothing answers to is the
            // only refusal.
            None => {
                let registry = Registry::open_in(catalog)?;
                delivery::founded_god(
                    &Cosmos::read_in(&store, &registry),
                    &registry.active(),
                    name,
                )
                .ok_or_else(|| format!("no God {name:?} was founded by this program"))?
            }
        },
        None => {
            // An id this program founded by name is itself, not a God of the
            // casting universe — and an id that exists is a God that arrived.
            if founded.values().any(|founded| founded == god) {
                god.to_string()
            } else {
                Cosmos::read_in(&store, &Registry::open_in(catalog)?)
                    .gods
                    .iter()
                    .find(|candidate| candidate.id == god)
                    .ok_or_else(|| {
                        format!(
                            "no God {god} in the world this program builds — the rite was dropped"
                        )
                    })?
                    .id
                    .clone()
            }
        }
    };
    // The same writer lock the visual workspace and the background host
    // take: a God open in a window is written by that window, not over it.
    let _held = crate::workspace::Lock::acquire(&store.join(&id))?;
    let root = store.join(&id).join("workspace.json");
    let text =
        std::fs::read_to_string(&root).map_err(|error| format!("{}: {error}", root.display()))?;
    let mut state: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| format!("{} is unreadable: {error}", root.display()))?;
    let landing = match rite {
        Rite::Invoke {
            name,
            role,
            under,
            model,
            domain,
            ..
        } => {
            let lord = if under.trim().is_empty() {
                0
            } else {
                being_id(&state, under)?
            };
            // Converges: a name that already exists is not cloned. Its task
            // is its standing one, already written; re-importing charges
            // nobody twice.
            if being_id(&state, name).is_ok() {
                return Ok(Landing::done(format!("{name} already lives in {id}")));
            }
            let next = state["agents"]
                .as_array()
                .and_then(|agents| agents.iter().filter_map(|a| a["id"].as_u64()).max())
                .unwrap_or(0)
                + 1;
            let lord_model = state["agents"]
                .as_array()
                .and_then(|agents| {
                    agents
                        .iter()
                        .find(|agent| agent["id"].as_u64() == Some(lord))
                })
                .and_then(|lord| lord["session"]["model"].as_str().or(lord["model"].as_str()))
                .unwrap_or("sim")
                .to_string();
            let model = match model.trim() {
                "" => lord_model,
                given => given.to_string(),
            };
            let being = serde_json::json!({
                "id": next,
                "name": name.trim(),
                "role": if role == "manager" { "manager" } else { "worker" },
                "manager": if lord == 0 { serde_json::Value::Null } else { serde_json::json!(lord) },
                "status": "idle",
                "task": domain.trim(),
                "queue": [],
                "session": {"model": model},
            });
            state["agents"]
                .as_array_mut()
                .ok_or("the workspace is malformed")?
                .push(being);
            Landing::done(format!("{name} invited into {id}"))
        }
        Rite::Charge { being, message, .. } => {
            let id = being_id(&state, being)?;
            let agent = agent_mut(&mut state, id)?;
            agent["queue"]
                .as_array_mut()
                .ok_or("the being's queue is malformed")?
                .push(serde_json::json!(message));
            Landing::done(format!("{being} charged"))
        }
        Rite::Bind { a, b, .. } => {
            let a = being_id(&state, a)?;
            let b = being_id(&state, b)?;
            // A freshly founded workspace has no network yet; the first bind
            // makes one rather than refusing a world half-carried.
            if state["network"]["links"].is_null() {
                state["network"]["links"] = serde_json::json!([]);
            }
            let links = state["network"]["links"]
                .as_array_mut()
                .ok_or("the workspace's links are malformed")?;
            let pair = serde_json::json!([a, b]);
            if !links.contains(&pair) {
                links.push(pair);
            }
            Landing::done("bound")
        }
        Rite::Consecrate { being, vigil, .. } => {
            let id = being_id(&state, being)?;
            let agent = agent_mut(&mut state, id)?;
            agent["vigil"] =
                serde_json::json!({"every": vigil.every, "charge": vigil.charge, "last": 0});
            Landing::done(format!("{being} keeps vigil · every {}s", vigil.every))
        }
        other => {
            return Err(format!(
                "{} is not a rite a materialised world can carry; it is left out rather than faked",
                other.describe()
            ))
        }
    };
    crate::atomic_write(&root, &state.to_string())?;
    Ok(landing)
}

/// Which agent a being's name or id is, in a workspace being rebuilt.
fn being_id(state: &serde_json::Value, being: &str) -> Result<u64, String> {
    let being = being.trim();
    if let Ok(id) = being.parse::<u64>() {
        return Ok(id);
    }
    let lowered = being.to_lowercase();
    state["agents"]
        .as_array()
        .and_then(|agents| {
            agents.iter().find(|agent| {
                agent["name"]
                    .as_str()
                    .is_some_and(|name| name.to_lowercase() == lowered)
            })
        })
        .and_then(|agent| agent["id"].as_u64())
        .ok_or_else(|| format!("no being called {being:?} in the workspace this program builds"))
}

fn agent_mut(state: &mut serde_json::Value, id: u64) -> Result<&mut serde_json::Value, String> {
    state["agents"]
        .as_array_mut()
        .and_then(|agents| {
            agents
                .iter_mut()
                .find(|agent| agent["id"].as_u64() == Some(id))
        })
        .ok_or_else(|| format!("no agent {id} in the workspace this program builds"))
}

/// The multiverse as one Rebis program: castable, converging, readable.
///
/// # Errors
///
/// Returns a message when a universe's own state cannot be read.
fn materialise(registry: &Registry, id: &str, name: &str) -> Result<String, String> {
    let mut program = format!(
        ";; multiverse {}\n;; name {}\n;; a materialised Kaos Pleroma: cast this mystery anywhere\n;; and the world it names is built, converging on ids and names.\n;; The universes/ folder beside this file carries each Aeon's\n;; gnosis, mysteries and emanation — the memory casting cannot speak.\n\n(# pleroma/core)\n(# pleroma/aeons)\n(# pleroma/fate)\n(# pleroma/gnosis)\n\n",
        id, name
    );
    let mut universes = registry.all();
    // Origin first, so the world a program builds always has its root
    // universe before anything that bonds to it.
    universes
        .sort_by_key(|universe| (universe.id != crate::universes::ORIGIN, universe.id.clone()));
    let cosmos = Cosmos::read_in(&crate::god_store_of(&registry.root), registry);
    // Every world is created before anything that reaches between them: a
    // bond to a universe the plan has not yet made is a refusal at plan time,
    // and a program should read as "these worlds exist; here is what each
    // holds; here is how they are joined".
    program.push_str("; the worlds, before anything that reaches between them:\n");
    for each in &universes {
        program.push_str(&format!(
            "(aeon {})\n",
            crate::incarnation::quote(&each.name)
        ));
    }
    program.push('\n');
    for each in &universes {
        program.push_str(&crate::incarnation::universe(registry, each, &cosmos));
        program.push('\n');
    }
    Ok(program)
}

/// Copy a universe's own files into `dest`, so a program cast elsewhere can
/// also carry its memory. The registry and the members list are deliberately
/// left behind: they are the *old* world's truth about who is who, and the
/// casting writes the new one.
///
/// # Errors
///
/// Returns the message of the first file that could not be copied.
/// Lay a carried universe's memory over the universe the casting rebuilt.
/// The inverse of [`copy_universe`]'s direction: the project's chronicles,
/// rituals and genesis become this world's again.
///
/// # Errors
///
/// Returns the message of the first file that could not be copied.
fn restore_universe(source: &Path, universe: &crate::universes::Universe) -> Result<(), String> {
    copy_tree(&source.join("chronicle"), &universe.chronicle_dir())?;
    copy_tree(&source.join("rituals"), &universe.rituals_dir())?;
    copy_tree(&source.join("casts"), &universe.casts_dir())?;
    copy_file(&source.join("fates.rebis"), &universe.laws_path())?;
    copy_file(&source.join("laws.json"), &universe.legacy_laws_path())?;
    copy_file(
        &source.join("genesis.rebis"),
        &universe.root.join("genesis.rebis"),
    )?;
    Ok(())
}

/// Copy a universe's own files into `dest`, so a program cast elsewhere can
/// also carry its memory. The registry and the members list are deliberately
/// left behind: they are the *old* world's truth about who is who, and the
/// casting writes the new one.
///
/// # Errors
///
/// Returns the message of the first file that could not be copied.
fn copy_universe(universe: &crate::universes::Universe, dest: &Path) -> Result<(), String> {
    copy_tree(&universe.chronicle_dir(), &dest.join("chronicle"))?;
    copy_tree(&universe.rituals_dir(), &dest.join("rituals"))?;
    copy_tree(&universe.casts_dir(), &dest.join("casts"))?;
    copy_file(&universe.laws_path(), &dest.join("fates.rebis"))?;
    copy_file(&universe.legacy_laws_path(), &dest.join("laws.json"))?;
    copy_file(
        &universe.root.join("genesis.rebis"),
        &dest.join("genesis.rebis"),
    )?;
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    if !from.is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(from).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let dest = to.join(entry.file_name());
        if path.is_dir() {
            copy_tree(&path, &dest)?;
        } else {
            copy_file(&path, &dest)?;
        }
    }
    Ok(())
}

fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    if !from.is_file() {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::copy(from, to).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multiverse::Catalog;

    fn scratch(label: &str) -> (std::path::PathBuf, Catalog) {
        let root = std::env::temp_dir().join(format!(
            "kaos-migration-{label}-{}-{}",
            crate::stamp(),
            std::process::id()
        ));
        let store = root.join("god");
        std::fs::create_dir_all(&store).unwrap();
        let catalog = Catalog::open_in(&crate::universe_dir_in(&store)).unwrap();
        (root, catalog)
    }

    /// A God workspace, as the Cosmos reads one, with a vigil and a link in
    /// it — the shape a materialisation is meant to keep.
    fn god(store: &Path, id: &str, name: &str, task: &str) -> String {
        let root = store.join(id);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("workspace.json"),
            serde_json::json!({"version":1,"cwd":"/tmp","agents":[
                {"id":0,"name":name,"role":"manager","manager":null,"status":"idle","task":task,"queue":[]},
                {"id":1,"name":"Scribe","role":"worker","manager":0,"status":"idle","task":"Write it down.","queue":[],
                 "session":{"model":"claude"}},
                {"id":2,"name":"Watcher","role":"worker","manager":0,"status":"idle","task":"Watch.","queue":[],
                 "session":{"model":"claude"},
                 "vigil":{"every":900,"charge":"Check the books","last":0}}],
                "network":{"links":[[1,2]]}})
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            root.join("meta.json"),
            serde_json::json!({"name":name}).to_string(),
        )
        .unwrap();
        id.to_string()
    }

    /// The round trip, whole: a multiverse with laws, a bond, a God with a
    /// vigil and a chronicle exports to a project, and that project imports
    /// into a *different* store as the same world.
    #[test]
    fn an_import_lands_in_the_multiverse_it_is_aimed_at() {
        let (home, catalog) = scratch("aimed-out");
        let store = home.join("god");
        let registry = catalog.open_one().registry().unwrap();
        let god = god(&store, "c3d4", "Ledger", "Keep the books.");
        crate::place(&registry, &god, &registry.active()).unwrap();
        let project = home.join("project");
        export(&catalog, Source::Here, &project).unwrap();

        let (other_root, mut other) = scratch("aimed-in");
        let second = other.create("Second").unwrap();
        import_into(&second, &project).unwrap();
        let cosmos = Cosmos::read_in(&other_root.join("god"), &second.registry().unwrap());
        let ledger = cosmos
            .gods
            .iter()
            .find(|god| god.name == "Ledger")
            .expect("the God was built");
        let other = Catalog::open_in(&other.root).unwrap();
        assert_eq!(
            other.home_of(&ledger.id).id,
            second.id,
            "it belongs to the multiverse named, not the first one"
        );
        std::fs::remove_dir_all(&home).ok();
        std::fs::remove_dir_all(&other_root).ok();
    }

    #[test]
    fn a_multiverse_exports_to_a_project_and_imports_as_itself() {
        let (home, catalog) = scratch("roundtrip");
        let store = home.join("god");
        let here = catalog.open_one();
        let mut registry = here.registry().unwrap();
        let origin = registry.active();
        let god = god(&store, "a1b2", "Ledger", "Keep the books.");
        crate::place(&registry, &god, &origin).unwrap();
        crate::law::decree(
            &origin,
            &crate::Law::new("tested", "Ship tests.", &origin.id),
        )
        .unwrap();
        let sandbox = registry.create("sandbox", "Sandbox").unwrap();
        registry
            .bond(
                &origin,
                &sandbox,
                &crate::universes::Flow::parse_set("law").unwrap(),
            )
            .unwrap();
        crate::chronicle::Chronicle::open(&origin)
            .remember(&crate::chronicle::Fact::new(
                &origin.id,
                "Ledger",
                "closed",
                "the month",
                "it balanced",
            ))
            .unwrap();

        let project = home.join("loki");
        let exported = export(&catalog, Source::Here, &project).unwrap();
        assert_eq!(exported.id, here.id);
        assert!(project.join(PROGRAM).is_file(), "the program is written");
        let program = std::fs::read_to_string(project.join(PROGRAM)).unwrap();
        assert!(program.contains(&format!(";; multiverse {}", here.id)));
        assert!(
            program.contains("(enthrone-in \"origin\" \"Ledger\" \"Keep the books.\")"),
            "the God's shape is in the program:\n{program}"
        );
        assert!(
            project
                .join(UNIVERSES_DIR)
                .join("origin")
                .join("chronicle")
                .is_dir(),
            "the memory is carried beside the program"
        );

        // A different store entirely: the project is all that crosses.
        let (other_root, other_catalog) = scratch("roundtrip-in");
        let built = import(&other_catalog, &project).unwrap();
        assert_eq!(built.id, here.id);
        let other_registry = other_catalog.open_one().registry().unwrap();
        let rebuilt = other_registry.resolve("origin").unwrap();
        let laws = crate::law::read(&rebuilt);
        assert!(
            laws.iter().any(|law| law.name == "tested"),
            "the law came with the shape: {laws:?}"
        );
        let cosmos = Cosmos::read_in(&other_root.join("god"), &other_registry);
        let ledger = cosmos
            .in_universe(&rebuilt)
            .into_iter()
            .find(|god| god.name == "Ledger")
            .expect("the God was founded by the casting");
        let watcher = ledger
            .beings
            .iter()
            .find(|being| being.name == "Watcher")
            .expect("the household came with it");
        assert!(
            watcher.vigil.is_some(),
            "a vigil is shape, and shape is what a migration keeps"
        );
        let remembered = crate::chronicle::Chronicle::open(&rebuilt).recall("closed the month", 10);
        assert!(
            remembered.iter().any(|fact| fact.text == "it balanced"),
            "the chronicle folder is laid over the rebuilt universe: {remembered:?}"
        );
        std::fs::remove_dir_all(&home).ok();
        std::fs::remove_dir_all(&other_root).ok();
    }

    /// The whole point of convergence: importing the same project twice does
    /// not build two of anything — no second universe, no second God, no
    /// duplicate law.
    #[test]
    fn importing_the_same_project_twice_builds_one_world() {
        let (home, catalog) = scratch("converge");
        let store = home.join("god");
        let here = catalog.open_one();
        let registry = here.registry().unwrap();
        let origin = registry.active();
        let god = god(&store, "beef", "Ledger", "Keep the books.");
        crate::place(&registry, &god, &origin).unwrap();

        let project = home.join("loki");
        export(&catalog, Source::Here, &project).unwrap();

        let (other_root, other_catalog) = scratch("converge-in");
        import(&other_catalog, &project).unwrap();
        let gods_after_one = Cosmos::read_in(
            &other_root.join("god"),
            &other_catalog.open_one().registry().unwrap(),
        )
        .gods
        .len();
        import(&other_catalog, &project).unwrap();
        let registry = other_catalog.open_one().registry().unwrap();
        let universe = registry.active();
        assert_eq!(universe.members().len(), 1, "one God, not one per import");
        assert_eq!(
            Cosmos::read_in(&other_root.join("god"), &registry)
                .gods
                .len(),
            gods_after_one,
            "and the store holds exactly what the first import built"
        );
        std::fs::remove_dir_all(&home).ok();
        std::fs::remove_dir_all(&other_root).ok();
    }

    /// A directory without the program is not a project, and is told apart
    /// from one by name rather than by failing somewhere deeper.
    #[test]
    fn a_project_is_a_directory_with_a_program_in_it() {
        let (home, _catalog) = scratch("not-a-project");
        let empty = home.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        let error = MultiverseSource::project_at(&empty).unwrap_err();
        assert!(error.contains(PROGRAM), "{error}");
        assert!(MultiverseSource::project_at(&home.join("loki")).is_err());

        // And one with a program in it reads its header, cheaply.
        let project = home.join("loki");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(
            project.join(PROGRAM),
            ";; multiverse far-shore\n;; name Far Shore\n(# pleroma/core)\n",
        )
        .unwrap();
        let read = MultiverseSource::project_at(&project).unwrap();
        assert_eq!(read.id, "far-shore");
        assert_eq!(read.name, "Far Shore");
        std::fs::remove_dir_all(&home).ok();
    }
}
