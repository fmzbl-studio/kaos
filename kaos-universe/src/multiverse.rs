//! Multiverses: more than one of everything.
//!
//! A universe holds Gods; a **multiverse** holds universes. Everything below a
//! multiverse — its universes, their bonds, which one is active, their laws,
//! their memory — lives inside its own directory, so two multiverses share
//! nothing at all. That is the point: a multiverse is the largest sandbox
//! there is, and the one you can throw away without touching the other.
//!
//! Only one thing is above them, and it is not a directory: Abraxas, which
//! speaks to all of them.
//!
//! The first multiverse is the root itself, so a Kaos that predates this has
//! exactly one multiverse and nothing to migrate.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::universes::{Gods, Registry};
use crate::{atomic_write, stamp};

/// The id of the multiverse that was here before there were several.
pub const PRIMORDIAL: &str = "primordial";

/// One multiverse: a name, and the directory its registry lives in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Multiverse {
    pub id: String,
    pub name: String,
    pub root: PathBuf,
}

impl Multiverse {
    /// Its registry of universes.
    ///
    /// # Errors
    ///
    /// Returns a message when the registry cannot be read or created.
    pub fn registry(&self) -> Result<Registry, String> {
        Registry::open_in(&self.root)
    }

    /// Its registry, only if this multiverse's world is actually on disk.
    ///
    /// [`registry`](Self::registry) creates what it opens, which is right for
    /// the one caller that means to found a world — `Catalog::create` — and
    /// wrong for every sweep that walks the catalogue looking for a God: such a
    /// sweep on a multiverse that has just been dissolved would rebuild its
    /// directory, with a fresh `registry.json` and a fresh `origin`, after the
    /// rite that deleted it had finished. An orphan world, invisible to
    /// `multiverses` and no longer removable by name.
    pub(crate) fn registry_where_it_exists(&self) -> Option<Registry> {
        self.root
            .is_dir()
            .then(|| Registry::open_in(&self.root))
            .and_then(Result::ok)
    }
}

/// Whether the multiverse owning `registry` is paused, read directly from
/// its `catalog.json` without creating or rewriting anything. A dispatch pass
/// asks this first so a paused multiverse runs nothing, logs nothing and
/// schedules nothing even when a caller bypassed `Scope::registries`.
#[must_use]
pub fn paused_registry(registry: &Path) -> bool {
    let named = registry
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| name != ".universe");
    let (root, id) = match named {
        Some(id) => match registry.parent() {
            Some(parent) => (parent.to_path_buf(), id),
            None => return false,
        },
        None => (registry.to_path_buf(), PRIMORDIAL.to_string()),
    };
    let Ok(text) = std::fs::read_to_string(root.join("catalog.json")) else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    let Some(entries) = value["multiverses"].as_array() else {
        return false;
    };
    entries
        .iter()
        .find(|entry| entry["id"].as_str() == Some(id.as_str()))
        .is_some_and(|entry| entry["paused"].as_bool().unwrap_or(false))
}

/// Every multiverse, and which one is open.
pub struct Catalog {
    /// `<god store>/.universe`
    pub root: PathBuf,
    value: Value,
}

impl Catalog {
    /// Open the catalogue under the default God store.
    ///
    /// # Errors
    ///
    /// Returns a message when it cannot be read or created.
    pub fn open() -> Result<Self, String> {
        Self::open_in(&crate::universe_dir())
    }

    /// The catalogue a registry belongs to, and which multiverse that registry
    /// is — the two things anything holding only a [`Registry`] needs before it
    /// can say a word about the multiverse around it.
    ///
    /// The primordial multiverse's registry *is* the catalogue's own directory
    /// (`<store>/.universe`); every other one is a folder inside it. Reading
    /// the parent unconditionally therefore opens a catalogue one level too
    /// high for the primordial case — at the God store, where it creates a
    /// second, empty `catalog.json` that answers no question correctly. The
    /// directory name is what tells the two apart.
    ///
    /// # Errors
    ///
    /// Returns a message when the catalogue cannot be opened or when the
    /// registry is not one of its multiverses.
    pub fn around(registry: &Path) -> Result<(Self, Multiverse), String> {
        let named = registry
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| name != ".universe");
        let (root, id) = match named {
            Some(id) => (
                registry
                    .parent()
                    .ok_or("a multiverse directory has no catalogue above it")?
                    .to_path_buf(),
                id,
            ),
            None => (registry.to_path_buf(), PRIMORDIAL.to_string()),
        };
        let catalog = Self::open_in(&root)?;
        // By id exactly, never by prefix: this is a directory name, not
        // something a person typed, and one multiverse whose id prefixes
        // another's must not make the answer ambiguous.
        let entry = catalog.find(&id).ok_or_else(|| {
            format!(
                "no multiverse {id:?} in the catalogue at {}",
                root.display()
            )
        })?;
        let multiverse = catalog.multiverse_of(&entry);
        Ok((catalog, multiverse))
    }

    /// Open the catalogue at an explicit root.
    ///
    /// # Errors
    ///
    /// Returns a message when it cannot be read or created.
    pub fn open_in(root: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let value = match std::fs::read_to_string(root.join("catalog.json")) {
            Ok(text) => serde_json::from_str::<Value>(&text)
                .map_err(|e| format!("the multiverse catalogue is unreadable: {e}"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Null,
            Err(e) => return Err(e.to_string()),
        };
        let mut catalog = Self {
            root: root.to_path_buf(),
            value: if value.is_object() {
                value
            } else {
                // The root registry, already there or not, is the first
                // multiverse. Its directory is "." so nothing moves.
                json!({"version":1,"open":PRIMORDIAL,
                    "multiverses":[{"id":PRIMORDIAL,"name":"Primordial","dir":".","created":stamp()}]})
            },
        };
        if catalog.find(PRIMORDIAL).is_none() {
            catalog
                .entries_mut()?
                .push(json!({"id":PRIMORDIAL,"name":"Primordial","dir":".","created":stamp()}));
            catalog.save()?;
        }
        Ok(catalog)
    }

    fn save(&self) -> Result<(), String> {
        atomic_write(&self.root.join("catalog.json"), &self.value.to_string())
    }

    fn entries(&self) -> &[Value] {
        self.value["multiverses"]
            .as_array()
            .map_or(&[], |all| all.as_slice())
    }

    fn entries_mut(&mut self) -> Result<&mut Vec<Value>, String> {
        self.value["multiverses"]
            .as_array_mut()
            .ok_or_else(|| "the multiverse catalogue is malformed".to_string())
    }

    fn find(&self, id: &str) -> Option<Value> {
        self.entries()
            .iter()
            .find(|entry| entry["id"].as_str() == Some(id))
            .cloned()
    }

    fn multiverse_of(&self, entry: &Value) -> Multiverse {
        let id = entry["id"].as_str().unwrap_or_default().to_string();
        let dir = entry["dir"].as_str().unwrap_or(".");
        Multiverse {
            name: entry["name"]
                .as_str()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(&id)
                .to_string(),
            root: if dir == "." {
                self.root.clone()
            } else {
                self.root.join(dir)
            },
            id,
        }
    }

    /// Every multiverse, oldest first.
    #[must_use]
    pub fn all(&self) -> Vec<Multiverse> {
        self.entries()
            .iter()
            .map(|entry| self.multiverse_of(entry))
            .collect()
    }

    /// The one the window and the terminal act on.
    #[must_use]
    pub fn open_one(&self) -> Multiverse {
        let open = self.value["open"]
            .as_str()
            .unwrap_or(PRIMORDIAL)
            .to_string();
        self.find(&open)
            .or_else(|| self.find(PRIMORDIAL))
            .map(|entry| self.multiverse_of(&entry))
            .unwrap_or_else(|| Multiverse {
                id: PRIMORDIAL.into(),
                name: "Primordial".into(),
                root: self.root.clone(),
            })
    }

    /// Resolve an id, a name, or a unique prefix; empty for the open one.
    ///
    /// # Errors
    ///
    /// Returns a message when nothing matches or a prefix is ambiguous.
    pub fn resolve(&self, selector: &str) -> Result<Multiverse, String> {
        let selector = selector.trim();
        if selector.is_empty() || selector == "." {
            return Ok(self.open_one());
        }
        let lowered = selector.to_lowercase();
        let matches: Vec<Multiverse> = self
            .all()
            .into_iter()
            .filter(|mv| {
                mv.id == lowered || mv.name.to_lowercase() == lowered || mv.id.starts_with(&lowered)
            })
            .collect();
        match matches.len() {
            0 => Err(format!("no multiverse called {selector:?}")),
            1 => Ok(matches.into_iter().next().expect("one match")),
            _ => Err(format!(
                "{selector:?} matches {}",
                matches
                    .iter()
                    .map(|mv| mv.id.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }

    /// Make a multiverse: its own directory, its own registry, its own origin.
    ///
    /// # Errors
    ///
    /// Returns a message when the catalogue or the new directory cannot be written.
    pub fn create(&mut self, name: &str) -> Result<Multiverse, String> {
        let mut id = Registry::slug(name);
        // A multiverse's directory is a sibling of the primordial one's
        // universes, because the primordial multiverse *is* this directory. So
        // an id is unusable when anything already occupies that folder — a
        // universe called `origin` is the one that happens in practice, and a
        // multiverse named "Origin" that quietly moved into it would put two
        // registries in one place.
        if id == PRIMORDIAL || self.find(&id).is_some() || self.root.join(&id).exists() {
            id = format!("{id}-{:x}", stamp());
        }
        let entry = json!({"id":id,"name":name.trim(),"dir":id,"created":stamp()});
        let multiverse = self.multiverse_of(&entry);
        // Opening its registry creates the directory and its `origin`.
        multiverse.registry()?;
        self.entries_mut()?.push(entry);
        self.save()?;
        Ok(multiverse)
    }

    /// Give a multiverse a new name. Its id and directory stay.
    ///
    /// # Errors
    ///
    /// Returns a message when the name is empty, the multiverse is unknown, or
    /// the catalogue cannot be written.
    pub fn rename(&mut self, multiverse: &Multiverse, name: &str) -> Result<Multiverse, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a multiverse needs a name".into());
        }
        let entry = self
            .entries_mut()?
            .iter_mut()
            .find(|entry| entry["id"].as_str() == Some(multiverse.id.as_str()))
            .ok_or_else(|| format!("no multiverse {}", multiverse.id))?;
        entry["name"] = json!(name);
        self.save()?;
        Ok(Multiverse {
            name: name.to_string(),
            ..multiverse.clone()
        })
    }

    /// Open a different multiverse.
    ///
    /// # Errors
    ///
    /// Returns a message when the catalogue cannot be written.
    pub fn enter(&mut self, multiverse: &Multiverse) -> Result<(), String> {
        self.value["open"] = json!(multiverse.id);
        self.save()
    }

    /// Whether a multiverse is paused. Nothing in a paused multiverse runs:
    /// its vigils hold their charges and its workers wait, and nothing of
    /// what they were is lost. The flag is one field on the catalogue entry,
    /// so it survives a restart like everything else about the multiverse
    /// does — and a multiverse that has never heard of pausing is running.
    #[must_use]
    pub fn is_paused(&self, multiverse: &Multiverse) -> bool {
        self.find(&multiverse.id)
            .is_some_and(|entry| entry["paused"].as_bool().unwrap_or(false))
    }

    /// The God id recorded as this multiverse's steward: the Archon that
    /// tends this Pleroma. See [`crate::steward`], which also checks the
    /// God still exists. Abraxas may address any being; the steward is a
    /// peer, not a gate.
    #[must_use]
    pub fn steward_id(&self, multiverse: &Multiverse) -> Option<String> {
        self.find(&multiverse.id)
            .and_then(|entry| entry["steward"].as_str().map(str::to_string))
            .filter(|id| !id.trim().is_empty())
    }

    /// Record (or with `None`, clear) a multiverse's steward.
    ///
    /// # Errors
    ///
    /// Returns a message when the multiverse is unknown or the catalogue
    /// cannot be written.
    pub fn set_steward(
        &mut self,
        multiverse: &Multiverse,
        god: Option<&str>,
    ) -> Result<(), String> {
        let entry = self
            .entries_mut()?
            .iter_mut()
            .find(|entry| entry["id"].as_str() == Some(multiverse.id.as_str()))
            .ok_or_else(|| format!("no multiverse {}", multiverse.id))?;
        entry["steward"] = god.map_or(Value::Null, |god| json!(god));
        self.save()
    }

    /// Pause a multiverse: nothing in it runs until it is resumed.
    ///
    /// # Errors
    ///
    /// Returns a message when the multiverse is unknown or the catalogue
    /// cannot be written.
    pub fn pause(&mut self, multiverse: &Multiverse) -> Result<(), String> {
        self.set_paused(multiverse, true)
    }

    /// Resume a paused multiverse.
    ///
    /// # Errors
    ///
    /// Returns a message when the multiverse is unknown or the catalogue
    /// cannot be written.
    pub fn resume(&mut self, multiverse: &Multiverse) -> Result<(), String> {
        self.set_paused(multiverse, false)
    }

    fn set_paused(&mut self, multiverse: &Multiverse, paused: bool) -> Result<(), String> {
        let entry = self
            .entries_mut()?
            .iter_mut()
            .find(|entry| entry["id"].as_str() == Some(multiverse.id.as_str()))
            .ok_or_else(|| format!("no multiverse {}", multiverse.id))?;
        entry["paused"] = json!(paused);
        self.save()
    }

    /// Delete a multiverse and every universe in it. The Gods that belonged to
    /// its universes are not deleted by default — a God is a workspace with
    /// work in it — they simply belong to nothing until something places them.
    /// [`Gods::Unmake`] is the same removal asked for all the way down: every
    /// God of every universe in this multiverse loses its workspace too.
    ///
    /// The primordial one can go too: you have total control of the system.
    /// Its directory is the catalogue's own, so it is emptied rather than
    /// removed — every universe in it deleted, a fresh `origin` left behind —
    /// and it stays in the catalogue, because something must be open.
    ///
    /// Unmaking is checked before anything is removed, so a multiverse holding
    /// one God that a window has open is refused whole rather than half-taken.
    ///
    /// # Errors
    ///
    /// Returns a message when a God it holds is open elsewhere, or when
    /// removal fails.
    pub fn dissolve_with(
        &mut self,
        multiverse: &Multiverse,
        gods: Gods,
    ) -> Result<Vec<String>, String> {
        let displaced: Vec<String> = multiverse
            .registry_where_it_exists()
            .map_or_else(Vec::new, |registry| {
                registry.placements().into_keys().collect()
            });
        if matches!(gods, Gods::Unmake) {
            // Refuse before taking anything, on the first God somebody is still
            // working in — otherwise the multiverse goes and its open God does
            // not, which is the half-done state the flag was meant to avoid.
            let store = crate::god_store_of(&multiverse.root);
            for god in &displaced {
                crate::refuse_open(&store, god).map_err(|error| {
                    format!("{error}; dissolve without --gods, or unmake that God first")
                })?;
            }
        }
        if multiverse.root == self.root {
            // The primordial one: take its universes, keep the catalogue.
            let mut registry = multiverse.registry()?;
            for universe in registry.all() {
                if universe.root.exists() {
                    std::fs::remove_dir_all(&universe.root).map_err(|e| e.to_string())?;
                }
            }
            let path = self.root.join("registry.json");
            match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
                _ => {}
            }
            // Re-opening writes a fresh registry with nothing but `origin`.
            registry = multiverse.registry()?;
            let _ = registry.all();
            if matches!(gods, Gods::Unmake) {
                let store = crate::god_store_of(&multiverse.root);
                crate::unmake_gods(&store, &displaced)?;
            }
            return Ok(displaced);
        }
        if multiverse.root.exists() {
            std::fs::remove_dir_all(&multiverse.root).map_err(|e| e.to_string())?;
        }
        // Its universes went with the directory, and so the records of which
        // Gods belonged to them. What is left of a God when its multiverse is
        // dissolved with `--gods` is the workspace itself, out there in the
        // store with nothing pointing at it: a God nothing owns and no listing
        // can find. So this is the one branch that has to ask for them by hand.
        if matches!(gods, Gods::Unmake) {
            let store = crate::god_store_of(&multiverse.root);
            crate::unmake_gods(&store, &displaced)?;
        }
        let kept: Vec<Value> = self
            .entries()
            .iter()
            .filter(|entry| entry["id"].as_str() != Some(multiverse.id.as_str()))
            .cloned()
            .collect();
        self.value["multiverses"] = json!(kept);
        if self.value["open"].as_str() == Some(multiverse.id.as_str()) {
            self.value["open"] = json!(PRIMORDIAL);
        }
        self.save()?;
        Ok(displaced)
    }

    /// Dissolve a multiverse, keeping its Gods' workspaces. What
    /// [`Self::dissolve_with`] does when nothing was said about them.
    ///
    /// # Errors
    ///
    /// As [`Self::dissolve_with`].
    pub fn dissolve(&mut self, multiverse: &Multiverse) -> Result<Vec<String>, String> {
        self.dissolve_with(multiverse, Gods::Return)
    }

    /// Make `keep` the only multiverse that claims `god`.
    ///
    /// A registry can only expel a God from its own universes, so placing one
    /// without this would leave it belonging to a universe in another
    /// multiverse as well — and reading its laws from whichever was found
    /// first. A being belongs to exactly one place in the chain.
    ///
    /// # Errors
    ///
    /// Returns a message when a membership file cannot be written.
    pub fn claim(&self, god: &str, keep: &Multiverse) -> Result<(), String> {
        for multiverse in self.all() {
            if multiverse.id == keep.id {
                continue;
            }
            if let Some(registry) = multiverse.registry_where_it_exists() {
                for universe in registry.all() {
                    universe.expel(god)?;
                }
            }
        }
        Ok(())
    }

    /// Which multiverse a God is in, by looking for it in each one's
    /// placements. A God belongs to at most one universe, and a universe to
    /// exactly one multiverse, so the first hit is the answer.
    #[must_use]
    pub fn home_of(&self, god: &str) -> Multiverse {
        for multiverse in self.all() {
            if multiverse
                .registry_where_it_exists()
                .is_some_and(|registry| {
                    registry
                        .all()
                        .iter()
                        .any(|world| world.members().iter().any(|member| member == god))
                })
            {
                return multiverse;
            }
        }
        self.open_one()
    }

    /// Counts for a listing: universes, Gods placed, laws.
    #[must_use]
    pub fn state(&self, multiverse: &Multiverse) -> Value {
        // A multiverse whose directory is gone has nothing to count. Opening
        // its registry to ask would put it back on disk.
        let Some(registry) = multiverse.registry_where_it_exists() else {
            return json!({"id":multiverse.id,"name":multiverse.name,"universes":0,"gods":0,"laws":0,"paused":self.is_paused(multiverse)});
        };
        let universes = registry.all();
        // What every God of this multiverse has spent, in and out, summed from
        // their workspaces. Read here the way a universe's own state reads its
        // Gods: a multiverse does not run models, the Gods below it do, and a
        // listing that stops the roll-up at the universe leaves the largest
        // sandbox the only one without a price.
        let store = crate::god_store_of(&multiverse.root);
        // Use one membership snapshot for both the count and the bill. A
        // workspace in two membership files during a move is still one bill.
        let members: std::collections::BTreeSet<_> =
            universes.iter().flat_map(|world| world.members()).collect();
        let spent = members
            .iter()
            .fold(kaos_core::tokens::Usage::default(), |total, god| {
                total + crate::cosmos::tokens_of(&store.join(god))
            });
        json!({
            "id": multiverse.id,
            "name": multiverse.name,
            "open": self.open_one().id == multiverse.id,
            "paused": self.is_paused(multiverse),
            "universes": universes.len(),
            "gods": members.len(),
            "laws": universes.iter().map(|universe| crate::law::read(universe).len()).sum::<usize>(),
            "facts": universes.iter().map(|universe| crate::chronicle::Chronicle::open(universe).len()).sum::<usize>(),
            "tokens_in": spent.prompt,
            "tokens_out": spent.output,
            "calls": spent.calls,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiverses_are_separate_worlds_with_the_first_one_where_it_always_was() {
        let root = std::env::temp_dir().join(format!(
            "kaos-multiverse-{}-{}",
            std::process::id(),
            stamp()
        ));
        // A Kaos that predates multiverses: a registry at the root.
        let mut before = Registry::open_in(&root).unwrap();
        let aeon = before.create("Aeon", "Aeon").unwrap();
        crate::law::decree(&aeon, &crate::Law::new("tested", "Ship tests.", &aeon.id)).unwrap();

        let mut catalog = Catalog::open_in(&root).unwrap();
        assert_eq!(
            catalog.all().len(),
            1,
            "what was there is the first multiverse"
        );
        let first = catalog.open_one();
        assert_eq!(first.id, PRIMORDIAL);
        assert_eq!(first.root, root, "and it did not move");
        assert!(
            first.registry().unwrap().resolve("aeon").is_ok(),
            "its universes are untouched"
        );

        // A second multiverse shares nothing.
        let other = catalog.create("Far Shore").unwrap();
        assert_eq!(other.id, "far-shore");
        assert!(
            other.registry().unwrap().resolve("aeon").is_err(),
            "separate registries"
        );
        assert_eq!(
            other.registry().unwrap().all().len(),
            1,
            "it starts with its own origin"
        );
        catalog.enter(&other).unwrap();
        assert_eq!(
            Catalog::open_in(&root).unwrap().open_one().id,
            "far-shore",
            "which one is open survives"
        );
        assert_eq!(catalog.resolve("far").unwrap().id, "far-shore");
        assert_eq!(catalog.state(&first)["universes"], 2);

        // A God is found in whichever multiverse placed it.
        let far_origin = other
            .registry()
            .unwrap()
            .resolve(crate::universes::ORIGIN)
            .unwrap();
        far_origin.admit("beef").unwrap();
        first
            .registry()
            .unwrap()
            .resolve("aeon")
            .unwrap()
            .admit("a1b2")
            .unwrap();
        assert_eq!(catalog.home_of("beef").id, "far-shore");
        // A God moved between multiverses belongs to exactly one of them.
        first
            .registry()
            .unwrap()
            .resolve("aeon")
            .unwrap()
            .admit("beef")
            .unwrap();
        catalog.claim("beef", &first).unwrap();
        assert_eq!(catalog.home_of("beef").id, PRIMORDIAL);
        assert!(far_origin.members().iter().all(|member| member != "beef"));
        first
            .registry()
            .unwrap()
            .resolve("aeon")
            .unwrap()
            .expel("beef")
            .unwrap();
        far_origin.admit("beef").unwrap();
        assert_eq!(catalog.home_of("a1b2").id, PRIMORDIAL);

        // Dissolving one takes its universes and leaves the other alone.
        let displaced = catalog.dissolve(&other).unwrap();
        assert_eq!(displaced, vec!["beef".to_string()]);
        assert!(!other.root.exists());
        assert_eq!(
            catalog.open_one().id,
            PRIMORDIAL,
            "you end up back where everything starts"
        );

        // Even the first one can go: it is emptied rather than removed, since
        // its directory is the catalogue's, and it comes back as a bare origin.
        assert_eq!(catalog.dissolve(&first).unwrap(), vec!["a1b2".to_string()]);
        assert!(
            first.registry().unwrap().resolve("aeon").is_err(),
            "its universes went"
        );
        assert_eq!(
            first.registry().unwrap().all().len(),
            1,
            "a fresh origin is left"
        );
        assert_eq!(catalog.all().len(), 1, "and it is still in the catalogue");
        assert_eq!(catalog.open_one().id, PRIMORDIAL);
        std::fs::remove_dir_all(&root).ok();
    }

    /// A multiverse listing prices its Gods from their workspaces, the same way
    /// a universe's own state does — and does not inherit another multiverse's
    /// spending, because two multiverses share nothing at all.
    #[test]
    fn a_multiverse_state_carries_its_gods_tokens() {
        let root =
            std::env::temp_dir().join(format!("kaos-mv-tokens-{}-{}", std::process::id(), stamp()));
        let mut before = Registry::open_in(&root).unwrap();
        let aeon = before.create("Aeon", "Aeon").unwrap();

        let god = "1a2b3c4d";
        let dir = root.join(god);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("workspace.json"),
            serde_json::json!({"agents":[{"id":0,"tokens":{"in":1200,"out":340,"calls":2,"cached":800}}]}).to_string(),
        )
        .unwrap();
        aeon.admit(god).unwrap();
        // During a move the same workspace may appear in both snapshots.
        before
            .create("Transit", "Transit")
            .unwrap()
            .admit(god)
            .unwrap();

        let mut catalog = Catalog::open_in(&root).unwrap();
        let state = catalog.state(&catalog.open_one());
        assert_eq!(state["gods"], 1);
        assert_eq!(state["tokens_in"], 1200);
        assert_eq!(state["tokens_out"], 340);
        assert_eq!(state["calls"], 2);

        let other = catalog.create("Far Shore").unwrap();
        let other_state = catalog.state(&other);
        assert_eq!(other_state["tokens_in"], 0);
        assert_eq!(other_state["tokens_out"], 0);
        std::fs::remove_dir_all(&root).ok();
    }

    /// Pausing is a fact of the multiverse, not of the window: it is written
    /// into the catalogue, it shows in the multiverse's state, and it
    /// survives the catalogue being closed and opened again. A catalogue
    /// that predates pausing opens with every multiverse running.
    #[test]
    fn a_paused_multiverse_stays_paused_across_a_restart() {
        let root =
            std::env::temp_dir().join(format!("kaos-mv-pause-{}-{}", std::process::id(), stamp()));
        let mut catalog = Catalog::open_in(&root).unwrap();
        let first = catalog.open_one();
        let other = catalog.create("Far Shore").unwrap();

        // Fresh: everything runs, and pausing one does not touch another.
        assert!(!catalog.is_paused(&first));
        assert!(!catalog.is_paused(&other));
        catalog.pause(&other).unwrap();
        assert!(catalog.is_paused(&other), "paused is paused");
        assert!(
            !catalog.is_paused(&first),
            "one multiverse's pause is its own"
        );
        assert_eq!(catalog.state(&other)["paused"], true);
        assert_eq!(catalog.state(&first)["paused"], false);

        // The pause is on disk: a brand-new catalogue wakes up and finds it
        // still set, and knows how to lift it.
        let mut reopened = Catalog::open_in(&root).unwrap();
        assert!(reopened.is_paused(&other), "the pause survives a restart");
        assert!(!reopened.is_paused(&first), "and so does the running");
        reopened.resume(&other).unwrap();
        assert!(!reopened.is_paused(&other));
        assert!(
            !Catalog::open_in(&root).unwrap().is_paused(&other),
            "the resume survives a restart too"
        );

        // A pause flips cleanly back and forth.
        reopened.pause(&other).unwrap();
        reopened.resume(&other).unwrap();
        assert!(!reopened.is_paused(&other), "an even number of pauses runs");

        // Resuming a running multiverse is a no-op, not an error; the
        // default answers for multiverses that predate the flag entirely.
        reopened.resume(&first).unwrap();
        assert!(!reopened.is_paused(&first));
        std::fs::remove_dir_all(&root).ok();
    }
}
