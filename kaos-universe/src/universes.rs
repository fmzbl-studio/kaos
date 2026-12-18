//! Universes: named sandboxes, their state, and the bonds between them.
//!
//! A Universe is a directory and a name. Inside it are the laws in force, the
//! rituals someone has written, the chronicle of what happened, the castings
//! waiting for a host, and the list of Gods that belong to it. Nothing about a
//! God's own workspace changes when it joins one: membership is recorded here,
//! so a Universe can be created, forked, emptied or deleted without touching a
//! single running agent.
//!
//! Universes are not isolated by default — that is the whole point of having
//! more than one. A **bond** from A to B lets A's beings read B's laws, B's
//! memory, or hear B's proclamations, according to the bond's flow. Bonds are
//! directed (A reading B does not make B read A), transitive up to a bounded
//! depth, and cycle-safe, so two universes may bond to each other without
//! either one's laws multiplying.
//!
//! `origin` always exists and cannot be deleted: a God that has never been
//! placed anywhere is in `origin`, so there is no such thing as a being outside
//! the Universe.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::{atomic_write, stamp};

/// The Universe every God starts in.
pub const ORIGIN: &str = "origin";

/// How far a bond carries. Bonds compose, but not forever: a law six universes
/// away is not a law anybody meant to be under.
pub const MAX_BOND_DEPTH: usize = 4;

/// What dissolving a universe does to the Gods that belonged to it.
///
/// The default is the careful one: a God is a workspace with running work in
/// it, and no sandbox owns that. [`Gods::Unmake`] is the same removal taken one
/// step further, for the moment the experiment is over *and* its workers are
/// spent — it is what `--gods` says, and it refuses rather than tearing a
/// workspace out from under a window that is holding it open.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Gods {
    /// They keep their workspaces and return to `origin`.
    #[default]
    Return,
    /// Their workspaces are deleted with the universe.
    Unmake,
}

impl Gods {
    /// The word a person types, and the word the protocol writes.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Return => "return",
            Self::Unmake => "unmake",
        }
    }

    /// Read one back from a casting file, or from what a person typed. Anything
    /// that is not a word for unmaking is the careful default — including a
    /// casting written before this option existed.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        match text.trim().to_lowercase().as_str() {
            "unmake" | "unmade" | "delete" | "yes" | "all" => Self::Unmake,
            _ => Self::Return,
        }
    }
}

/// What crosses a bond.
///
/// A bond is not a merge. Each flow is a separate decision, because "your laws
/// bind my beings" and "I can read your memory" are different amounts of trust.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Flow {
    /// The other universe's laws bind this one's beings.
    Law,
    /// The other universe's chronicle is readable from this one.
    Memory,
    /// Proclamations cast there reach the Gods here.
    Proclaim,
}

impl Flow {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Law => "law",
            Self::Memory => "memory",
            Self::Proclaim => "proclaim",
        }
    }

    /// Parse a comma-separated flow list; `all` is every flow.
    ///
    /// # Errors
    ///
    /// Returns the offending word when it names no flow.
    pub fn parse_set(text: &str) -> Result<BTreeSet<Self>, String> {
        let text = text.trim();
        if text.is_empty() || text == "all" {
            return Ok([Self::Law, Self::Memory, Self::Proclaim]
                .into_iter()
                .collect());
        }
        text.split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(|part| match part {
                "law" | "laws" => Ok(Self::Law),
                "memory" | "chronicle" => Ok(Self::Memory),
                "proclaim" | "proclamations" | "voice" => Ok(Self::Proclaim),
                other => Err(format!(
                    "unknown flow {other:?}; use law, memory, proclaim, or all"
                )),
            })
            .collect()
    }

    fn parse(label: &str) -> Option<Self> {
        match label {
            "law" => Some(Self::Law),
            "memory" => Some(Self::Memory),
            "proclaim" => Some(Self::Proclaim),
            _ => None,
        }
    }
}

/// One universe: its identity and where its files are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Universe {
    /// The directory name: lowercase, hyphenated, unique in the registry.
    pub id: String,
    /// What a person calls it.
    pub name: String,
    pub root: PathBuf,
}

impl Universe {
    /// The Aeon's Fates, kept as Rebis (see [`crate::law`]).
    pub fn laws_path(&self) -> PathBuf {
        self.root.join("fates.rebis")
    }
    /// Where Fates were kept as JSON before they were Rebis: read while no
    /// `fates.rebis` exists, removed by the first decree after.
    pub fn legacy_laws_path(&self) -> PathBuf {
        self.root.join("laws.json")
    }
    pub fn hints_path(&self) -> PathBuf {
        self.root.join("hints.json")
    }
    pub fn members_path(&self) -> PathBuf {
        self.root.join("members.json")
    }
    pub fn rituals_dir(&self) -> PathBuf {
        self.root.join("rituals")
    }
    pub fn chronicle_dir(&self) -> PathBuf {
        self.root.join("chronicle")
    }
    pub fn casts_dir(&self) -> PathBuf {
        self.root.join("casts")
    }
    /// Work only a running host can do — founding a God, waking one — left
    /// here by a terminal that has no agents of its own.
    pub fn inbox_dir(&self) -> PathBuf {
        self.root.join("inbox")
    }
    /// The full text of every answer a dispatched being gave in this
    /// universe, one file per dispatch. The chronicle keeps only a head;
    /// this keeps the whole.
    pub fn answers_dir(&self) -> PathBuf {
        self.root.join("answers")
    }

    /// The Gods that belong to this universe, in the order they joined.
    #[must_use]
    pub fn members(&self) -> Vec<String> {
        let Some(data) = std::fs::read_to_string(self.members_path())
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        else {
            return Vec::new();
        };
        data["gods"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|god| god.as_str().map(str::to_string))
            .collect()
    }

    /// Record that `god` belongs here. Idempotent, like every rite.
    ///
    /// # Errors
    ///
    /// Returns a message when the membership file cannot be written.
    pub fn admit(&self, god: &str) -> Result<(), String> {
        let mut gods = self.members();
        if gods.iter().any(|member| member == god) {
            return Ok(());
        }
        gods.push(god.to_string());
        atomic_write(
            &self.members_path(),
            &json!({"gods":gods,"updated":stamp()}).to_string(),
        )
    }

    /// Remove `god` from this universe, if it was here.
    ///
    /// Writing the file when nothing was removed would make this a rewrite of
    /// every universe's membership rather than a departure. Placing a God
    /// expels it from every universe it is *not* going to — and the sweep runs
    /// across every multiverse — so a no-op here is the difference between one
    /// small write and hundreds, every time anything is placed.
    ///
    /// # Errors
    ///
    /// Returns a message when the membership file cannot be written.
    pub fn expel(&self, god: &str) -> Result<(), String> {
        let members = self.members();
        if !members.iter().any(|member| member == god) {
            return Ok(());
        }
        let gods: Vec<String> = members.into_iter().filter(|m| m != god).collect();
        self.set_members(&gods)
    }

    /// Write this universe's membership whole.
    ///
    /// The one write [`admit`](Self::admit) and [`expel`](Self::expel) share,
    /// and what lets a bulk departure rewrite a members file once instead of
    /// once per God leaving it.
    ///
    /// # Errors
    ///
    /// Returns a message when the membership file cannot be written.
    pub fn set_members(&self, gods: &[String]) -> Result<(), String> {
        atomic_write(
            &self.members_path(),
            &json!({"gods":gods,"updated":stamp()}).to_string(),
        )
    }
}

/// Every universe, which one is active, and how they are bonded.
///
/// The registry is one small JSON file rewritten atomically. It is state a
/// person edits rarely and reads constantly, which is exactly the shape that
/// should not be a database.
pub struct Registry {
    /// `<god store>/.universe`
    pub root: PathBuf,
    value: Value,
}

impl Registry {
    /// Open the registry under the default God store, creating `origin`.
    ///
    /// # Errors
    ///
    /// Returns a message when the registry cannot be read or created.
    pub fn open() -> Result<Self, String> {
        Self::open_in(&crate::universe_dir())
    }

    /// Open the registry at an explicit path.
    ///
    /// # Errors
    ///
    /// Returns a message when the registry cannot be read or created.
    pub fn open_in(root: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let path = root.join("registry.json");
        let value = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str::<Value>(&text)
                .map_err(|e| format!("the universe registry is unreadable: {e}"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Null,
            Err(e) => return Err(e.to_string()),
        };
        let mut registry = Self {
            root: root.to_path_buf(),
            value: if value.is_object() {
                value
            } else {
                json!({"version":1,"active":ORIGIN,"universes":[],"bonds":[]})
            },
        };
        if registry.find(ORIGIN).is_none() {
            registry.create(ORIGIN, "Origin")?;
        }
        Ok(registry)
    }

    fn path(&self) -> PathBuf {
        self.root.join("registry.json")
    }

    fn save(&self) -> Result<(), String> {
        atomic_write(&self.path(), &self.value.to_string())
    }

    fn entries(&self) -> &[Value] {
        self.value["universes"]
            .as_array()
            .map_or(&[], |v| v.as_slice())
    }

    fn find(&self, id: &str) -> Option<Value> {
        self.entries()
            .iter()
            .find(|entry| entry["id"].as_str() == Some(id))
            .cloned()
    }

    fn universe_of(&self, entry: &Value) -> Universe {
        let id = entry["id"].as_str().unwrap_or_default().to_string();
        Universe {
            name: entry["name"]
                .as_str()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(&id)
                .to_string(),
            root: self.root.join(&id),
            id,
        }
    }

    /// Every universe, oldest first.
    #[must_use]
    pub fn all(&self) -> Vec<Universe> {
        self.entries()
            .iter()
            .map(|entry| self.universe_of(entry))
            .collect()
    }

    /// The universe a bare command acts on.
    #[must_use]
    pub fn active(&self) -> Universe {
        let active = self.value["active"].as_str().unwrap_or(ORIGIN).to_string();
        self.find(&active)
            .or_else(|| self.find(ORIGIN))
            .map(|entry| self.universe_of(&entry))
            .unwrap_or_else(|| Universe {
                id: ORIGIN.into(),
                name: "Origin".into(),
                root: self.root.join(ORIGIN),
            })
    }

    /// Its state, for listings: counts a person actually wants to see.
    #[must_use]
    pub fn state(&self, universe: &Universe) -> Value {
        let entry = self.find(&universe.id).unwrap_or(Value::Null);
        // The store this registry's Gods actually live in, rather than the
        // default one: a registry opened on a scratch directory has its own,
        // and asking the default there counts a stranger's Gods.
        let store = crate::god_store_of(&self.root);
        let spent = universe
            .members()
            .iter()
            .fold(kaos_core::tokens::Usage::default(), |total, god| {
                total + crate::cosmos::tokens_of(&store.join(god))
            });
        json!({
            "id": universe.id,
            "name": universe.name,
            "created": entry["created"],
            "forked_from": entry["forked_from"],
            "active": self.active().id == universe.id,
            "gods": universe.members().len(),
            "laws": crate::law::read(universe).len(),
            "rituals": crate::library::written(universe).len(),
            // Ideas held in its imaginary space: notes and drafts, never cast.
            "imagined": crate::imaginary::ideas(universe).len(),
            "facts": crate::chronicle::Chronicle::open(universe).len(),
            // What the Gods of this universe have spent, in and out. Read from
            // their workspaces rather than counted here: a universe does not
            // run models, its Gods do, and this is their sum.
            "tokens_in": spent.prompt,
            "tokens_out": spent.output,
            "calls": spent.calls,
            "bonds": self.bonds_from(&universe.id).into_iter()
                .map(|(to, flows)| json!({"to":to,"flows":flows.iter().map(|f| f.label()).collect::<Vec<_>>()}))
                .collect::<Vec<_>>(),
        })
    }

    /// Turn what a person typed into a universe: an id, a name, a unique
    /// prefix, or empty for the active one.
    ///
    /// # Errors
    ///
    /// Returns a message when nothing matches, or when a prefix is ambiguous.
    pub fn resolve(&self, selector: &str) -> Result<Universe, String> {
        let selector = selector.trim();
        if selector.is_empty() || selector == "." {
            return Ok(self.active());
        }
        let lowered = selector.to_lowercase();
        let mut matches: Vec<Universe> = self
            .all()
            .into_iter()
            .filter(|universe| {
                universe.id == lowered
                    || universe.name.to_lowercase() == lowered
                    || universe.id.starts_with(&lowered)
            })
            .collect();
        matches.dedup_by(|a, b| a.id == b.id);
        match matches.len() {
            0 => Err(format!("no universe called {selector:?}")),
            1 => Ok(matches.remove(0)),
            _ => Err(format!(
                "{selector:?} matches {}",
                matches
                    .iter()
                    .map(|universe| universe.id.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }

    /// A directory name that is safe, stable and recognisable.
    #[must_use]
    pub fn slug(name: &str) -> String {
        let mut slug = String::new();
        for ch in name.trim().to_lowercase().chars() {
            if ch.is_ascii_alphanumeric() {
                slug.push(ch);
            } else if !slug.ends_with('-') {
                slug.push('-');
            }
        }
        let slug = slug.trim_matches('-').to_string();
        if slug.is_empty() {
            format!("universe-{:x}", stamp())
        } else {
            slug.chars().take(48).collect()
        }
    }

    /// Whether `<root>/<id>` is another multiverse's own directory.
    ///
    /// The primordial multiverse *is* this registry's directory, so its
    /// universes' folders sit beside its multiverses' — `<.universe>/books` and
    /// `<.universe>/far-shore` are siblings with nothing but a `registry.json`
    /// inside to tell them apart. A universe whose slug lands on a multiverse
    /// therefore opens a second registry inside the first one's world, and
    /// dissolving it would take that whole world with it.
    fn holds_a_multiverse(&self, id: &str) -> bool {
        let folder = self.root.join(id);
        folder != self.root && folder.join("registry.json").is_file()
    }

    /// Make a universe. The id is derived from the name and made unique.
    ///
    /// # Errors
    ///
    /// Returns a message when the registry or the new directory cannot be written.
    pub fn create(&mut self, id: &str, name: &str) -> Result<Universe, String> {
        let mut id = Self::slug(id);
        // Uniqueness among universes, and among the multiverses that share this
        // directory: `Catalog::create` refuses a multiverse that would move into
        // a universe's folder, and this refuses the other direction.
        if self.find(&id).is_some() || self.holds_a_multiverse(&id) {
            id = format!("{id}-{:x}", stamp());
        }
        let entry = json!({"id":id,"name":name.trim(),"created":stamp()});
        let universe = self.universe_of(&entry);
        std::fs::create_dir_all(universe.rituals_dir()).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(universe.chronicle_dir()).map_err(|e| e.to_string())?;
        self.value["universes"]
            .as_array_mut()
            .ok_or("the universe registry is malformed")?
            .push(entry);
        self.save()?;
        Ok(universe)
    }

    /// Copy a universe's laws, hint grant and rituals into a new one, leaving its Gods and
    /// its memory behind. A fork is a place to try a different set of rules on
    /// the same ideas, which is what a sandbox is for.
    ///
    /// # Errors
    ///
    /// Returns a message when the source is unknown or the copy fails.
    pub fn fork(&mut self, source: &Universe, name: &str) -> Result<Universe, String> {
        let forked = self.create(name, name)?;
        for (from, to) in [
            (source.laws_path(), forked.laws_path()),
            (source.legacy_laws_path(), forked.legacy_laws_path()),
        ] {
            if from.is_file() {
                std::fs::copy(from, to).map_err(|e| e.to_string())?;
            }
        }
        // The hint grants are rules of the game too; only the universe-wide
        // one is meaningful in a fork, which holds none of the source's Gods.
        if let Some(grant) = crate::hints::read(source)
            .into_iter()
            .find(|g| g.god.is_empty())
        {
            crate::hints::grant(&forked, &grant)?;
        }
        for (name, source_path) in crate::library::written(source) {
            let text = std::fs::read_to_string(&source_path).map_err(|e| e.to_string())?;
            atomic_write(&forked.rituals_dir().join(format!("{name}.rebis")), &text)?;
        }
        let index = self
            .entries()
            .iter()
            .position(|entry| entry["id"].as_str() == Some(forked.id.as_str()))
            .ok_or("the forked universe vanished from the registry")?;
        self.value["universes"][index]["forked_from"] = json!(source.id);
        self.save()?;
        Ok(forked)
    }

    /// Give a universe a new name. Its id, and so its directory, stays.
    ///
    /// # Errors
    ///
    /// Returns a message when the name is empty, the universe is unknown, or
    /// the registry cannot be written.
    pub fn rename(&mut self, universe: &Universe, name: &str) -> Result<Universe, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a universe needs a name".into());
        }
        let index = self
            .entries()
            .iter()
            .position(|entry| entry["id"].as_str() == Some(universe.id.as_str()))
            .ok_or_else(|| format!("no universe {}", universe.id))?;
        self.value["universes"][index]["name"] = json!(name);
        self.save()?;
        Ok(Universe {
            name: name.to_string(),
            ..universe.clone()
        })
    }

    /// Make `universe` the one bare commands act on.
    ///
    /// # Errors
    ///
    /// Returns a message when the registry cannot be written.
    pub fn activate(&mut self, universe: &Universe) -> Result<(), String> {
        self.value["active"] = json!(universe.id);
        self.save()
    }

    /// Delete a universe and everything in it. Its Gods are not deleted by
    /// default: they return to `origin`, because a God is a workspace with
    /// running work in it and no sandbox owns that. [`Gods::Unmake`] says this
    /// person means the whole of it — the Gods go too, workspaces and all.
    ///
    /// Unmaking is checked *before* anything is removed: a God open in a window
    /// is refused with the universe still on disk and still holding its Gods,
    /// rather than half-dissolved with its members loose in `origin`.
    ///
    /// `origin` itself never goes — every God needs somewhere to be — but that
    /// is a guard on the *universe*, not on its Gods: asked to unmake them, this
    /// unmakes every God placed in `origin` and leaves it standing, empty.
    /// Asked to only return them, there is nowhere further to return to, so
    /// that combination is refused instead of silently doing nothing.
    ///
    /// # Errors
    ///
    /// Returns a message when the universe is `origin` and its Gods are not
    /// being unmade, when a God it holds is open elsewhere, or when removal
    /// fails.
    pub fn delete_with(&mut self, universe: &Universe, gods: Gods) -> Result<Vec<String>, String> {
        if universe.id == ORIGIN {
            return match gods {
                Gods::Return => {
                    Err("origin cannot be dissolved; every God would have nowhere to be".into())
                }
                Gods::Unmake => {
                    // A God shows as origin's two ways: admitted here by name,
                    // or simply unclaimed anywhere else — which is every God
                    // nobody ever placed, the common case. Unmaking only the
                    // first kind would leave the second sitting there, still
                    // listed as origin's, looking exactly like nothing happened.
                    let store = crate::god_store_of(&self.root);
                    let placements = self.placements();
                    let displaced: Vec<String> = std::fs::read_dir(&store)
                        .map(|entries| {
                            entries
                                .filter_map(Result::ok)
                                .map(|entry| entry.path())
                                .filter(|path| path.is_dir() && crate::cosmos::valid_id(path))
                                .filter_map(|path| {
                                    path.file_name()
                                        .map(|name| name.to_string_lossy().into_owned())
                                })
                                .filter(|id| placements.get(id).is_none_or(|home| home == ORIGIN))
                                .collect()
                        })
                        .unwrap_or_default();
                    crate::unmake_gods(&store, &displaced)?;
                    Ok(displaced)
                }
            };
        }
        // Removing the folder would remove a whole multiverse with it. `create`
        // no longer allows the two to share a name, so this only fires on a
        // registry written before that rule — and it is the one guard here that
        // cannot be recovered from by re-creating anything.
        if self.holds_a_multiverse(&universe.id) {
            return Err(format!(
                "{} is also the multiverse {id}; dissolve that with `kaos pleroma multiverse rm {id} --force` instead",
                universe.name,
                id = universe.id
            ));
        }
        let displaced = universe.members();
        match gods {
            Gods::Return => {
                let origin = self.resolve(ORIGIN)?;
                for god in &displaced {
                    origin.admit(god)?;
                }
            }
            Gods::Unmake => {
                // Ask first, take afterwards. Deleting as a loop went would
                // leave a universe half-dissolved on the first God somebody is
                // still working in: some workspaces gone, the folder still
                // there, the survivors loose in `origin` — a state no second
                // command can put back. That refusal is whole inside
                // `unmake_gods`, which also cuts every record in one pass.
                let store = crate::god_store_of(&self.root);
                crate::unmake_gods(&store, &displaced)?;
            }
        }
        if universe.root.exists() {
            std::fs::remove_dir_all(&universe.root).map_err(|e| e.to_string())?;
        }
        let universes: Vec<Value> = self
            .entries()
            .iter()
            .filter(|entry| entry["id"].as_str() != Some(universe.id.as_str()))
            .cloned()
            .collect();
        self.value["universes"] = json!(universes);
        let bonds: Vec<Value> = self
            .bond_entries()
            .iter()
            .filter(|bond| {
                bond["from"].as_str() != Some(universe.id.as_str())
                    && bond["to"].as_str() != Some(universe.id.as_str())
            })
            .cloned()
            .collect();
        self.value["bonds"] = json!(bonds);
        if self.value["active"].as_str() == Some(universe.id.as_str()) {
            self.value["active"] = json!(ORIGIN);
        }
        self.save()?;
        Ok(displaced)
    }

    /// Delete a universe, keeping its Gods. The answer [`Self::delete_with`] gives
    /// when nothing was said about them, which is most of the time.
    ///
    /// # Errors
    ///
    /// As [`Self::delete_with`].
    pub fn delete(&mut self, universe: &Universe) -> Result<Vec<String>, String> {
        self.delete_with(universe, Gods::Return)
    }

    fn bond_entries(&self) -> &[Value] {
        self.value["bonds"].as_array().map_or(&[], |v| v.as_slice())
    }

    /// Bond `from` to `to`: `from`'s beings now receive whatever the flows
    /// name. Re-bonding replaces the flows rather than adding a second bond.
    ///
    /// # Errors
    ///
    /// Returns a message when the two are the same universe, or on write failure.
    pub fn bond(
        &mut self,
        from: &Universe,
        to: &Universe,
        flows: &BTreeSet<Flow>,
    ) -> Result<(), String> {
        if from.id == to.id {
            return Err("a universe is already connected to itself".into());
        }
        if flows.is_empty() {
            return Err("a bond with no flows would carry nothing".into());
        }
        let mut bonds: Vec<Value> = self
            .bond_entries()
            .iter()
            .filter(|bond| {
                bond["from"].as_str() != Some(from.id.as_str())
                    || bond["to"].as_str() != Some(to.id.as_str())
            })
            .cloned()
            .collect();
        bonds.push(json!({"from":from.id,"to":to.id,
            "flows":flows.iter().map(|flow| flow.label()).collect::<Vec<_>>(),"at":stamp()}));
        self.value["bonds"] = json!(bonds);
        self.save()
    }

    /// Remove the bond from one universe to another.
    ///
    /// # Errors
    ///
    /// Returns a message when there was no such bond, or on write failure.
    pub fn unbond(&mut self, from: &Universe, to: &Universe) -> Result<(), String> {
        let before = self.bond_entries().len();
        let bonds: Vec<Value> = self
            .bond_entries()
            .iter()
            .filter(|bond| {
                bond["from"].as_str() != Some(from.id.as_str())
                    || bond["to"].as_str() != Some(to.id.as_str())
            })
            .cloned()
            .collect();
        if bonds.len() == before {
            return Err(format!("{} is not bonded to {}", from.id, to.id));
        }
        self.value["bonds"] = json!(bonds);
        self.save()
    }

    fn bond_target(bond: &Value) -> Option<(&str, BTreeSet<Flow>)> {
        let to = bond["to"].as_str()?;
        let flows = bond["flows"]
            .as_array()?
            .iter()
            .filter_map(|flow| Flow::parse(flow.as_str()?))
            .collect();
        Some((to, flows))
    }

    /// Index once for a whole-world listing or a traversal. Per-source order
    /// remains the registry order, including ties in breadth-first searches.
    pub(crate) fn outgoing(&self) -> BTreeMap<&str, Vec<(&str, BTreeSet<Flow>)>> {
        let mut result = BTreeMap::new();
        for bond in self.bond_entries() {
            if let (Some(from), Some(target)) = (bond["from"].as_str(), Self::bond_target(bond)) {
                result.entry(from).or_insert_with(Vec::new).push(target);
            }
        }
        result
    }

    /// The bonds leading out of `id`.
    #[must_use]
    pub fn bonds_from(&self, id: &str) -> Vec<(String, BTreeSet<Flow>)> {
        self.bond_entries()
            .iter()
            .filter(|bond| bond["from"].as_str() == Some(id))
            .filter_map(Self::bond_target)
            .map(|(to, flows)| (to.to_owned(), flows))
            .collect()
    }

    /// Every universe whose `flow` reaches `universe`, nearest first, the
    /// universe itself included.
    ///
    /// Breadth-first with a visited set and a depth bound: a cycle of bonds is
    /// a normal thing for people to build and must not be a hang.
    #[must_use]
    pub fn reach(&self, universe: &Universe, flow: Flow) -> Vec<Universe> {
        let mut seen: BTreeSet<&str> = [universe.id.as_str()].into_iter().collect();
        let mut found = vec![universe.clone()];
        let mut queue = VecDeque::from([(universe.id.as_str(), 0)]);
        let outgoing = self.outgoing();
        if !outgoing.contains_key(universe.id.as_str()) {
            return found;
        }
        let by_id: BTreeMap<_, _> = self
            .entries()
            .iter()
            .filter_map(|entry| Some((entry["id"].as_str()?, entry)))
            .collect();
        while let Some((id, depth)) = queue.pop_front() {
            if depth >= MAX_BOND_DEPTH {
                continue;
            }
            for &(next, ref flows) in outgoing.get(id).into_iter().flatten() {
                if !flows.contains(&flow) || !seen.insert(next) {
                    continue;
                }
                if let Some(entry) = by_id.get(next) {
                    found.push(self.universe_of(entry));
                    queue.push_back((next, depth + 1));
                }
            }
        }
        found
    }

    /// Which universe a God belongs to, and `origin` when nobody claimed it.
    #[must_use]
    pub fn home_of(&self, god: &str) -> Universe {
        self.all()
            .into_iter()
            .find(|universe| universe.members().iter().any(|member| member == god))
            .unwrap_or_else(|| self.active_or_origin())
    }

    fn active_or_origin(&self) -> Universe {
        self.find(ORIGIN)
            .map(|entry| self.universe_of(&entry))
            .unwrap_or_else(|| self.active())
    }

    /// Move a God into a universe, removing it from wherever it was.
    ///
    /// # Errors
    ///
    /// Returns a message when a membership file cannot be written.
    pub fn place(&self, god: &str, universe: &Universe) -> Result<(), String> {
        for other in self.all() {
            if other.id != universe.id {
                other.expel(god)?;
            }
        }
        universe.admit(god)
    }

    /// Every God, with the universe it belongs to.
    #[must_use]
    pub fn placements(&self) -> BTreeMap<String, String> {
        let mut placements = BTreeMap::new();
        for universe in self.all() {
            for god in universe.members() {
                placements.insert(god, universe.id.clone());
            }
        }
        placements
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry(root: &Path) -> Registry {
        Registry::open_in(root).expect("open the registry")
    }

    #[test]
    fn universes_are_created_forked_activated_and_deleted_with_their_gods_kept() {
        let root = std::env::temp_dir().join(format!("kaos-universes-{}", stamp()));
        let mut registry = registry(&root);
        assert_eq!(registry.active().id, ORIGIN);

        let sandbox = registry.create("Wild Sandbox", "Wild Sandbox").unwrap();
        assert_eq!(sandbox.id, "wild-sandbox");
        registry.activate(&sandbox).unwrap();
        assert_eq!(registry.resolve("").unwrap().id, "wild-sandbox");
        assert_eq!(registry.resolve("wild").unwrap().id, "wild-sandbox");

        sandbox.admit("abcd").unwrap();
        assert_eq!(registry.home_of("abcd").id, "wild-sandbox");
        crate::law::decree(
            &sandbox,
            &crate::Law::new("quiet", "Say less.", &sandbox.id),
        )
        .unwrap();

        let fork = registry.fork(&sandbox, "Quiet Fork").unwrap();
        assert_eq!(crate::law::read(&fork).len(), 1, "laws fork");
        assert!(fork.members().is_empty(), "gods do not fork");

        // Deleting the active universe returns its Gods to origin.
        let displaced = registry.delete(&sandbox).unwrap();
        assert_eq!(displaced, vec!["abcd".to_string()]);
        assert_eq!(registry.active().id, ORIGIN);
        assert_eq!(registry.home_of("abcd").id, ORIGIN);
        assert!(registry.delete(&registry.resolve(ORIGIN).unwrap()).is_err());
        std::fs::remove_dir_all(&root).ok();
    }

    /// The same removal asked for all the way down. `--gods` is not a hint
    /// that a God might be deleted: it deletes the workspace, and the record
    /// of where it belonged, and refuses a God a window is holding.
    #[test]
    fn dissolving_a_universe_with_its_gods_deletes_their_workspaces_and_keeps_a_locked_one() {
        let root = std::env::temp_dir().join(format!("kaos-raze-{}", stamp()));
        // The layout a real install has: `<store>/god/<id>` beside
        // `<store>/god/.universe`, which is where this must find the store.
        let store = root.join("god");
        std::fs::create_dir_all(&store).unwrap();
        let universe_dir = crate::universe_dir_in(&store);
        assert_eq!(crate::god_store_of(&universe_dir), store);

        let mut registry = registry(&universe_dir);
        let sandbox = registry.create("Wild Sandbox", "Wild Sandbox").unwrap();
        let workspace = |id: &str, name: &str| {
            let root = store.join(id);
            std::fs::create_dir_all(&root).unwrap();
            std::fs::write(
                root.join("workspace.json"),
                json!({"version":1,"cwd":"/tmp","agents":[]}).to_string(),
            )
            .unwrap();
            std::fs::write(root.join("meta.json"), json!({"name":name}).to_string()).unwrap();
            root
        };
        let free = workspace("abcd", "Ledger");
        let held = workspace("beef", "Keeper");
        sandbox.admit("abcd").unwrap();
        sandbox.admit("beef").unwrap();

        // A God open in a window is refused — and the refusal is the whole
        // universe, not half of it. The lock is the same advisory file lock
        // `cosmos::locked` answers with, held here on another handle.
        let handle = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(held.join("workspace.lock"))
            .expect("a lock file");
        handle.lock().expect("hold the workspace");
        let refused = registry.delete_with(&sandbox, Gods::Unmake);
        assert!(refused.is_err(), "{refused:?}");
        assert!(free.is_dir(), "nothing was taken");
        assert_eq!(sandbox.members().len(), 2, "and nothing was displaced");
        drop(handle);

        let displaced = registry.delete_with(&sandbox, Gods::Unmake).unwrap();
        assert_eq!(displaced, vec!["abcd".to_string(), "beef".to_string()]);
        assert!(!free.exists(), "the God's own work goes with it");
        assert!(!held.exists());
        assert!(!sandbox.root.exists());
        assert!(
            registry.home_of("abcd").members().is_empty(),
            "and no record of it is left"
        );
        assert_eq!(
            registry.placements().len(),
            0,
            "nothing counts a God that is gone"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// `origin` is never a membership file anyone writes: it is the answer
    /// every unplaced God gets by default. Unmaking origin's Gods has to
    /// reach those too, or the ones nobody ever `place`d — most of them, in
    /// an install that has never touched Universes — sit untouched and still
    /// look exactly like nothing happened.
    #[test]
    fn unmaking_origins_gods_reaches_ones_never_explicitly_placed_there() {
        let root = std::env::temp_dir().join(format!("kaos-origin-unmake-{}", stamp()));
        let store = root.join("god");
        std::fs::create_dir_all(&store).unwrap();
        let universe_dir = crate::universe_dir_in(&store);
        let mut registry = registry(&universe_dir);
        let origin = registry.resolve(ORIGIN).unwrap();
        let workspace = |id: &str, name: &str| {
            let root = store.join(id);
            std::fs::create_dir_all(&root).unwrap();
            std::fs::write(
                root.join("workspace.json"),
                json!({"version":1,"cwd":"/tmp","agents":[]}).to_string(),
            )
            .unwrap();
            std::fs::write(root.join("meta.json"), json!({"name":name}).to_string()).unwrap();
            root
        };
        // Never admitted anywhere: the common, unplaced God.
        let drifting = workspace("abcd", "Drifter");
        // Explicitly admitted to origin by name: the other way in.
        let admitted = workspace("beef", "Admitted");
        origin.admit("beef").unwrap();
        // Placed in a different universe entirely: origin must leave it be.
        let elsewhere_universe = registry.create("Elsewhere", "Elsewhere").unwrap();
        let elsewhere = workspace("1234", "Elsewhere God");
        elsewhere_universe.admit("1234").unwrap();
        assert!(
            registry.delete_with(&origin, Gods::Return).is_err(),
            "origin returning its Gods to itself is refused, not a silent no-op"
        );

        let mut displaced = registry.delete_with(&origin, Gods::Unmake).unwrap();
        displaced.sort();
        assert_eq!(displaced, vec!["abcd".to_string(), "beef".to_string()]);
        assert!(!drifting.exists(), "an unplaced God is still origin's");
        assert!(!admitted.exists());
        assert!(elsewhere.is_dir(), "a God placed elsewhere is not origin's");
        assert!(
            registry.resolve(ORIGIN).is_ok(),
            "origin itself stays standing"
        );
        assert_eq!(
            registry.home_of("1234").id,
            elsewhere_universe.id,
            "the other universe's membership is untouched"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// Hundreds of Gods is hundreds of workspaces, each a few hundred files.
    /// Erasing them where they stand is tens of thousands of unlinks on
    /// whatever thread asked — in a window, the one that paints. They are moved
    /// aside instead, so the call returns in the time it takes to rename them
    /// and nothing lists them from that moment on, whatever is still being
    /// erased behind it.
    #[test]
    fn unmaking_many_gods_stops_listing_them_at_once_and_erases_them_after() {
        let root = std::env::temp_dir().join(format!("kaos-bulk-unmake-{}", stamp()));
        let store = root.join("god");
        std::fs::create_dir_all(&store).unwrap();
        let universe_dir = crate::universe_dir_in(&store);
        let mut registry = registry(&universe_dir);
        let origin = registry.resolve(ORIGIN).unwrap();
        for n in 0..40u32 {
            let god = store.join(format!("{n:08x}"));
            std::fs::create_dir_all(god.join("sessions")).unwrap();
            std::fs::write(
                god.join("workspace.json"),
                json!({"version":1,"cwd":"/tmp","agents":[]}).to_string(),
            )
            .unwrap();
            std::fs::write(god.join("meta.json"), json!({"name":n}).to_string()).unwrap();
            for file in 0..8 {
                std::fs::write(god.join("sessions").join(format!("{file}.json")), "{}").unwrap();
            }
            origin.admit(&format!("{n:08x}")).unwrap();
        }

        let displaced = registry.delete_with(&origin, Gods::Unmake).unwrap();
        assert_eq!(displaced.len(), 40);
        let listed = |store: &Path| {
            std::fs::read_dir(store)
                .unwrap()
                .filter_map(Result::ok)
                .filter(|entry| crate::cosmos::valid_id(&entry.path()))
                .count()
        };
        assert_eq!(listed(&store), 0, "nothing is a God any more");
        assert!(
            origin.members().is_empty(),
            "and one sweep cut every record"
        );

        crate::finish_unmaking();
        assert!(
            !store.join(".unmade").exists(),
            "what was moved aside is erased, not kept"
        );
        assert_eq!(
            std::fs::read_dir(&store)
                .unwrap()
                .filter_map(Result::ok)
                .filter(|entry| entry.path().is_dir() && entry.file_name() != ".universe")
                .count(),
            0,
            "and the store is left with nothing but the Universe"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn bonds_carry_only_their_flows_and_survive_cycles() {
        let root = std::env::temp_dir().join(format!("kaos-bonds-{}", stamp()));
        let mut registry = registry(&root);
        let a = registry.create("a", "A").unwrap();
        let b = registry.create("b", "B").unwrap();
        let c = registry.create("c", "C").unwrap();
        registry
            .bond(&a, &b, &Flow::parse_set("law,memory").unwrap())
            .unwrap();
        registry
            .bond(&b, &c, &Flow::parse_set("law").unwrap())
            .unwrap();
        // A cycle: b back to a. The reach must still terminate.
        registry
            .bond(&c, &a, &Flow::parse_set("all").unwrap())
            .unwrap();

        let law_reach: Vec<String> = registry
            .reach(&a, Flow::Law)
            .into_iter()
            .map(|u| u.id)
            .collect();
        assert_eq!(law_reach, vec!["a", "b", "c"]);
        let memory_reach: Vec<String> = registry
            .reach(&a, Flow::Memory)
            .into_iter()
            .map(|u| u.id)
            .collect();
        assert_eq!(
            memory_reach,
            vec!["a", "b"],
            "memory stops where the flow does"
        );
        assert_eq!(registry.reach(&a, Flow::Proclaim).len(), 1);

        registry.unbond(&a, &b).unwrap();
        assert_eq!(registry.reach(&a, Flow::Law).len(), 1);
        assert!(registry.unbond(&a, &b).is_err());
        std::fs::remove_dir_all(&root).ok();
    }
}
