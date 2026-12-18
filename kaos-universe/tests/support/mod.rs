//! A whole Kaos on disk, in a temporary directory, torn down when it drops.
//!
//! Every test in this suite builds one of these rather than a Registry in
//! isolation, because the bugs worth catching here live *between* the layers:
//! a catalogue that opens one level too high, a God that belongs to two
//! multiverses, a law that reaches a universe it was never decreed in. A
//! Registry on its own cannot show any of them.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use kaos_universe::cosmos::Cosmos;
use kaos_universe::delivery::Landing;
use kaos_universe::ritual::{
    enact, perform, plan, Casting, Enactment, Mind, Officiant, Performance,
};
use kaos_universe::universes::{Registry, Universe};
use kaos_universe::{Catalog, Multiverse, Rite};

/// A scratch Kaos: a God store, the `.universe` catalogue beside it, and the
/// primordial multiverse inside that — the exact layout a real install has.
pub struct World {
    root: PathBuf,
    /// `<root>/god`, which is what `god_store()` is in a real install.
    pub store: PathBuf,
}

impl World {
    #[must_use]
    pub fn new(label: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "kaos-suite-{label}-{}-{}",
            std::process::id(),
            kaos_universe::stamp()
        ));
        let store = root.join("god");
        std::fs::create_dir_all(&store).expect("a scratch God store");
        let world = Self { root, store };
        // Opening it once writes the catalogue and the primordial `origin`,
        // so every test starts from the state a fresh install is in.
        let _ = world.catalog();
        world
    }

    /// `<store>/.universe`: the catalogue's directory, and the primordial
    /// multiverse's registry directory. They are the same directory, which is
    /// the fact most of this suite exists to pin down.
    #[must_use]
    pub fn universe_dir(&self) -> PathBuf {
        kaos_universe::universe_dir_in(&self.store)
    }

    #[must_use]
    pub fn catalog(&self) -> Catalog {
        Catalog::open_in(&self.universe_dir()).expect("the catalogue opens")
    }

    #[must_use]
    pub fn primordial(&self) -> Multiverse {
        self.catalog()
            .resolve(kaos_universe::multiverse::PRIMORDIAL)
            .expect("the primordial multiverse is always catalogued")
    }

    /// Write a God workspace into the store and answer its id. It has one
    /// being — itself — which is all any rite in this suite needs.
    pub fn found(&self, id: &str, name: &str) -> String {
        let root = self.store.join(id);
        std::fs::create_dir_all(&root).expect("a God directory");
        std::fs::write(
            root.join("workspace.json"),
            serde_json::json!({"version":1,"cwd":"/tmp","agents":[
                {"id":0,"name":name,"role":"manager","manager":null,"status":"idle","task":"","queue":[]}]})
            .to_string(),
        )
        .expect("a God workspace");
        std::fs::write(
            root.join("meta.json"),
            serde_json::json!({ "name": name }).to_string(),
        )
        .expect("a God name");
        id.to_string()
    }

    /// Put a worker in a God's workspace, the way a landed `summon` would.
    ///
    /// Tests about rites that ADDRESS a being — charge, bind, consecrate —
    /// need one that is already there, and `cast` cannot make it: a rite
    /// inside a God is handed to the God, and no God is running here.
    pub fn summon(&self, god: &str, name: &str) {
        let path = self.store.join(god).join("workspace.json");
        let mut workspace: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).expect("a God workspace"))
                .expect("a God workspace is JSON");
        let agents = workspace["agents"].as_array_mut().expect("its beings");
        let id = agents.len();
        agents.push(serde_json::json!({
            "id": id, "name": name, "role": "worker", "manager": 0,
            "status": "idle", "task": "", "queue": []
        }));
        std::fs::write(&path, workspace.to_string()).expect("a God workspace");
    }

    /// Plan `source` as `god` would cast it in `universe`, against this
    /// world's real files. Nothing is applied.
    ///
    /// # Errors
    ///
    /// Returns exactly what the planner refused with.
    pub fn plan(
        &self,
        registry: &Registry,
        universe: &Universe,
        god: &str,
        source: &str,
    ) -> Result<Casting, String> {
        let cosmos = Cosmos::read_in(&self.store, registry);
        let officiant = Officiant {
            registry,
            cosmos: &cosmos,
            universe: universe.clone(),
            god: god.to_string(),
            by: "suite".into(),
        };
        plan(source, &officiant)
    }

    /// Enact a mystery that thinks, with `mind` answering it.
    ///
    /// # Errors
    ///
    /// Returns the planner's refusal.
    pub fn enact(
        &self,
        registry: &Registry,
        universe: &Universe,
        god: &str,
        source: &str,
        mind: std::rc::Rc<dyn Mind>,
        most: usize,
    ) -> Result<Enactment, String> {
        let cosmos = Cosmos::read_in(&self.store, registry);
        let officiant = Officiant {
            registry,
            cosmos: &cosmos,
            universe: universe.clone(),
            god: god.to_string(),
            by: "suite".into(),
        };
        enact(source, &officiant, mind, most)
    }

    /// Perform a program Angel's program on a charge.
    ///
    /// # Errors
    ///
    /// Returns the performance's refusal.
    #[allow(clippy::too_many_arguments)]
    pub fn perform(
        &self,
        registry: &Registry,
        universe: &Universe,
        god: &str,
        program: &str,
        charge: &str,
        mind: std::rc::Rc<dyn Mind>,
        most: usize,
    ) -> Result<Performance, String> {
        let cosmos = Cosmos::read_in(&self.store, registry);
        let officiant = Officiant {
            registry,
            cosmos: &cosmos,
            universe: universe.clone(),
            god: god.to_string(),
            by: "suite".into(),
        };
        perform(program, charge, &officiant, mind, most)
    }

    /// Plan and apply, the way a host does. Rites that need a running God are
    /// recorded rather than carried out, so a test can say which ones a
    /// terminal would have to hand on.
    ///
    /// # Errors
    ///
    /// Returns the planner's refusal, or the first rite that would not land.
    pub fn cast(
        &self,
        registry: &mut Registry,
        universe: &Universe,
        god: &str,
        source: &str,
    ) -> Result<Landed, String> {
        let casting = self.plan(registry, universe, god, source)?;
        let mut host = Unattended::default();
        let outcome = kaos_universe::delivery::apply(registry, &casting, &mut host);
        if !outcome.failed.is_empty() {
            return Err(outcome
                .failed
                .iter()
                .map(|(rite, why)| format!("{rite}: {why}"))
                .collect::<Vec<_>>()
                .join("\n"));
        }
        Ok(Landed {
            rites: casting.rites,
            handed_on: host.handed_on,
        })
    }
}

/// What a cast did.
pub struct Landed {
    pub rites: Vec<Rite>,
    /// Rites a running God would have had to carry out.
    pub handed_on: Vec<Rite>,
}

/// A host with nothing running: it accepts God-scoped work and remembers it,
/// which is what lets a test assert on the rites without opening a window.
#[derive(Default)]
pub struct Unattended {
    pub handed_on: Vec<Rite>,
}

impl kaos_universe::delivery::Host for Unattended {
    fn god_rite(&mut self, _god: &str, rite: &Rite) -> Result<Landing, String> {
        self.handed_on.push(rite.clone());
        Ok(Landing::waiting("no God is open in this test"))
    }

    fn found(
        &mut self,
        _universe: &Universe,
        name: &str,
        _objective: &str,
    ) -> Result<Landing, String> {
        Ok(Landing::waiting(format!("{name} would be founded")))
    }
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.root).ok();
    }
}

/// Every `(~ name (params) …)` a bundled module defines, as `(name, arity)`.
#[must_use]
pub fn bundled_macros() -> Vec<(String, String, Vec<String>)> {
    let mut all = Vec::new();
    for (module, source) in kaos_universe::library::MODULES {
        for line in source.lines() {
            let Some(rest) = line.trim().strip_prefix("(~ ") else {
                continue;
            };
            let Some((name, rest)) = rest.split_once(' ') else {
                continue;
            };
            let Some(parameters) = rest.trim_start().strip_prefix('(') else {
                continue;
            };
            let parameters = parameters.split(')').next().unwrap_or_default();
            all.push((
                module.to_string(),
                name.to_string(),
                parameters
                    .split_whitespace()
                    .map(str::to_string)
                    .collect::<Vec<_>>(),
            ));
        }
    }
    all
}

/// Whether a refusal is the planner saying "this program does not typecheck"
/// rather than "this universe will not do that". The first kind is a defect in
/// the framework or in how it is described; the second is the planner working.
#[must_use]
pub fn is_language_refusal(error: &str) -> bool {
    error.contains("arity mismatch") || error.contains("type mismatch")
}

#[must_use]
pub fn exists(path: &Path) -> bool {
    path.exists()
}
