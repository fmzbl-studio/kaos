//! The Atlas: one Pleroma as one immutable picture.
//!
//! Every surface that shows a Pleroma asks the same questions of it — what
//! is in it, where each part stands in the chain, how fast each part's time
//! runs and how far it may bend it, who brought which Archon forth, which
//! Fates bind it, which hosts keep it running, what falls due next. The
//! Atlas answers all of them from one snapshot, built off any window's
//! thread from files already read, so two panels never disagree and no
//! frame waits on a disk.
//!
//! It holds structure and eras, never readings: a reading depends on the
//! wall, and [`Atlas::reading`] is a handful of map lookups, cheap enough
//! for every frame. What it is built from is kept in [`Sections`], each
//! re-read only when its file's [`Seal`] moved, and carried forward by
//! `Arc` otherwise — so a quiet Pleroma costs a `stat` per file.
//!
//! The tree is Pleroma › Aeon › Archon › Power › Angel. A Power is a being
//! with beings reporting to it; its clock stands between its Archon's and
//! theirs. Depths are [`crate::dominion::depth_of`]'s, the same formula the
//! framework judges a being's reach by.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use kaos_core::tokens::Usage;
use serde_json::{json, Value};

use crate::cosmos::God;
use crate::dominion::Begetting;
use crate::law::Law;
use crate::simulation::Key;
use crate::time::{self, Scope, Time, Window};
use crate::{Multiverse, Universe, Vigil};

/// A file as last seen: its length and when it was written. Both, as
/// [`crate::cosmos::Stamp`] keeps them: two writes inside one tick of the
/// filesystem's clock are told apart by their bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seal {
    pub len: u64,
    pub modified: SystemTime,
}

impl Seal {
    /// The seal of `path`, or `None` when there is no such file.
    #[must_use]
    pub fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        Some(Self {
            len: meta.len(),
            modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        })
    }
}

/// The catalogue a registry belongs to: the registry itself for the
/// primordial Pleroma, its parent for any other (see
/// [`crate::Catalog::around`]). Where the lineage ledger lives.
#[must_use]
pub fn catalogue_of(registry_root: &Path) -> PathBuf {
    if registry_root
        .file_name()
        .is_some_and(|name| name == ".universe")
    {
        registry_root.to_path_buf()
    } else {
        registry_root
            .parent()
            .map_or_else(|| registry_root.to_path_buf(), Path::to_path_buf)
    }
}

/// An imaginary plane forked from this Pleroma's store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaneRef {
    pub id: String,
    pub label: String,
    /// 1 for a plane of a real Pleroma, one more for each plane it is in.
    pub depth: usize,
    pub made: u64,
}

/// A background host that tends some of this Pleroma.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostRef {
    pub id: String,
    pub pid: u32,
    pub label: String,
    /// Seconds since the epoch.
    pub started: u64,
    pub scope: crate::host::Scope,
}

/// Which sections to read again whatever their seals say: what a surface
/// asks for right after it changed one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Force {
    pub time: bool,
    /// Lineage, Fates, genesis beats, planes and hosts.
    pub cold: bool,
}

/// What an Atlas is built from, besides the households: each section with
/// the seal it was read at, shared by `Arc` from one build to the next.
#[derive(Clone, Debug, Default)]
pub struct Sections {
    pub time: Arc<Time>,
    time_seal: Option<Seal>,
    pub lineage: Arc<Vec<Begetting>>,
    lineage_seal: Option<Seal>,
    /// Each Aeon's own Fates, by Aeon id.
    pub fates: BTreeMap<String, Arc<Vec<Law>>>,
    fates_seals: BTreeMap<String, Option<Seal>>,
    /// Each Aeon's hint grants (Sophia), universe-wide first, by Aeon id.
    pub hints: BTreeMap<String, Arc<Vec<crate::hints::Grant>>>,
    hints_seals: BTreeMap<String, Option<Seal>>,
    /// Each Aeon's last genesis beat, `(aeon ms, wall ms)`, by Aeon id.
    pub beats: BTreeMap<String, Option<(u64, u64)>>,
    beats_seals: BTreeMap<String, Option<Seal>>,
    pub planes: Arc<Vec<PlaneRef>>,
    pub hosts: Arc<Vec<HostRef>>,
    /// When the listings (planes, hosts) were last taken.
    listed: Option<std::time::Instant>,
    /// Whether anything was ever read from disk into these.
    read: bool,
}

/// How often the listings that have no one file to seal — the planes
/// directory and the process table — are taken again.
const LISTINGS_EVERY: std::time::Duration = std::time::Duration::from_secs(10);

impl Sections {
    /// Bring every section up to what is on disk: a `stat` for each file,
    /// a read only where its seal moved (or `force` names it). Answers
    /// whether anything was read anew.
    pub fn refresh(&mut self, root: &Path, universes: &[Universe], force: Force) -> bool {
        let mut moved = false;
        let path = root.join(time::FILE);
        let seal = Seal::of(&path);
        if force.time || !self.read || seal != self.time_seal {
            let read = Time::of(root);
            if *self.time != read {
                self.time = Arc::new(read);
                moved = true;
            }
            self.time_seal = seal;
        }
        self.read = true;
        let catalogue = catalogue_of(root);
        let ledger = Seal::of(&catalogue.join("lineage.rebis"))
            .or_else(|| Seal::of(&catalogue.join("lineage.jsonl")));
        if force.cold || ledger != self.lineage_seal {
            let read = crate::dominion::lineage(&catalogue);
            if *self.lineage != read {
                self.lineage = Arc::new(read);
                moved = true;
            }
            self.lineage_seal = ledger;
        }
        self.fates
            .retain(|aeon, _| universes.iter().any(|u| &u.id == aeon));
        self.beats
            .retain(|aeon, _| universes.iter().any(|u| &u.id == aeon));
        self.hints
            .retain(|aeon, _| universes.iter().any(|u| &u.id == aeon));
        for universe in universes {
            let seal =
                Seal::of(&universe.laws_path()).or_else(|| Seal::of(&universe.legacy_laws_path()));
            if force.cold
                || !self.fates.contains_key(&universe.id)
                || self.fates_seals.get(&universe.id) != Some(&seal)
            {
                let read = crate::law::read(universe);
                if self
                    .fates
                    .get(&universe.id)
                    .is_none_or(|kept| **kept != read)
                {
                    self.fates.insert(universe.id.clone(), Arc::new(read));
                    moved = true;
                }
                self.fates_seals.insert(universe.id.clone(), seal);
            }
            let seal = Seal::of(&universe.hints_path());
            if force.cold
                || !self.hints.contains_key(&universe.id)
                || self.hints_seals.get(&universe.id) != Some(&seal)
            {
                let read = crate::hints::read(universe);
                if self
                    .hints
                    .get(&universe.id)
                    .is_none_or(|kept| **kept != read)
                {
                    self.hints.insert(universe.id.clone(), Arc::new(read));
                    moved = true;
                }
                self.hints_seals.insert(universe.id.clone(), seal);
            }
            let path = universe.root.join("genesis.beat");
            let seal = Seal::of(&path);
            if force.cold
                || !self.beats.contains_key(&universe.id)
                || self.beats_seals.get(&universe.id) != Some(&seal)
            {
                let beat = std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| {
                        crate::record::read(&text)
                            .into_iter()
                            .find(|form| form.head == "beat")
                    })
                    .and_then(|form| {
                        Some((
                            form.at(0).parse::<u64>().ok()?,
                            form.at(1).parse::<u64>().ok()?,
                        ))
                    });
                if self.beats.get(&universe.id) != Some(&beat) {
                    self.beats.insert(universe.id.clone(), beat);
                    moved = true;
                }
                self.beats_seals.insert(universe.id.clone(), seal);
            }
        }
        if force.cold || self.listed.is_none_or(|at| at.elapsed() >= LISTINGS_EVERY) {
            self.listed = Some(std::time::Instant::now());
            let store = crate::god_store_of(root);
            let planes: Vec<PlaneRef> = crate::plane::Plane::all()
                .into_iter()
                .filter(|plane| plane.from_store == store)
                .map(|plane| PlaneRef {
                    depth: plane.depth(),
                    id: plane.id,
                    label: plane.label,
                    made: plane.made,
                })
                .collect();
            if *self.planes != planes {
                self.planes = Arc::new(planes);
                moved = true;
            }
            let here = crate::root::Root::for_registry(root);
            let hosts: Vec<HostRef> = crate::host::running()
                .into_iter()
                .filter(|record| crate::host::root_of(&record.argv) == here)
                .map(|record| HostRef {
                    scope: crate::host::Scope::of(&record.argv),
                    id: record.id,
                    pid: record.pid,
                    label: record.label,
                    started: record.started,
                })
                .collect();
            if *self.hosts != hosts {
                self.hosts = Arc::new(hosts);
                moved = true;
            }
        }
        moved
    }

    /// Sections held in memory, for a fixture or a test: these clocks,
    /// this ledger, nothing else.
    #[must_use]
    pub fn of(time: Time, lineage: Vec<Begetting>) -> Self {
        Self {
            time: Arc::new(time),
            lineage: Arc::new(lineage),
            ..Self::default()
        }
    }
}

/// Where a node sits in the Atlas: an index into its arena. The Pleroma is
/// always [`NodeId::PLEROMA`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u32);

impl NodeId {
    pub const PLEROMA: Self = Self(0);

    fn index(self) -> usize {
        self.0 as usize
    }
}

/// What a node is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Pleroma,
    Aeon,
    Archon,
    /// A being with beings reporting to it.
    Power,
    Angel,
}

impl Kind {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Pleroma => "Pleroma",
            Self::Aeon => "Aeon",
            Self::Archon => "Archon",
            Self::Power => "Power",
            Self::Angel => "Angel",
        }
    }
}

/// How many beings at or under a node are in each state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub beings: usize,
    /// A turn in flight.
    pub working: usize,
    /// Work queued or about to start, none running.
    pub waiting: usize,
    /// Paused or held.
    pub held: usize,
    pub failed: usize,
}

impl Tally {
    fn add(&mut self, other: Self) {
        self.beings += other.beings;
        self.working += other.working;
        self.waiting += other.waiting;
        self.held += other.held;
        self.failed += other.failed;
    }

    fn of(being: &crate::Being) -> Self {
        let mut tally = Self {
            beings: 1,
            ..Self::default()
        };
        if being.status == "failed" {
            tally.failed = 1;
        } else if being.paused || being.held {
            tally.held = 1;
        } else if being.working() {
            tally.working = 1;
        } else if being.busy() {
            tally.waiting = 1;
        }
        tally
    }
}

/// What a being is doing, as its household last said.
#[derive(Clone, Debug, PartialEq)]
pub struct BeingFacts {
    pub status: String,
    pub task: String,
    pub model: String,
    pub role: String,
    pub paused: bool,
    pub held: bool,
    pub queued: usize,
    pub vigil: Option<Vigil>,
    pub runtime_pid: Option<u32>,
}

/// What an Archon is, beyond its beings.
#[derive(Clone, Debug, PartialEq)]
pub struct ArchonFacts {
    pub root: PathBuf,
    pub auto: bool,
    pub held: bool,
    /// Whether some window holds its workspace.
    pub open: bool,
    pub programs: Vec<String>,
    /// How many generations of begetting stand above it.
    pub generation: u64,
    /// The Archon that brought it forth, by id, if one did.
    pub begetter: Option<String>,
}

/// One part of the Pleroma.
#[derive(Clone, Debug)]
pub struct Node {
    pub id: NodeId,
    pub kind: Kind,
    /// How every other surface names it; `None` for the Pleroma. An Archon
    /// is `Key::God`, a Power or Angel `Key::Being`.
    pub key: Option<Key>,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub name: String,
    /// The Aeon it is in, by id (its own for an Aeon).
    pub aeon: Option<String>,
    /// The Archon it is of, by id (its own for an Archon).
    pub god: Option<String>,
    /// Its id in its Archon's household, for a Power or Angel.
    pub being: Option<u64>,
    /// The clocks above and including its own, top first: what its time is
    /// read through. Its own clock is the last.
    pub chain: Vec<Scope>,
    /// How far below the top of everything it stands.
    pub depth: u32,
    /// How far a being standing here may bend time (none for the Pleroma
    /// and Aeons, which are not beings: theirs is what a being at that depth
    /// would have).
    pub window: Window,
    /// Whether its own clock is bent: dilated, frozen or leapt.
    pub bent: bool,
    pub being_facts: Option<BeingFacts>,
    pub archon: Option<ArchonFacts>,
    /// What it spent itself, and what everything at or under it spent.
    pub spend: Usage,
    pub rolled: Usage,
    pub tally: Tally,
    /// Fates of its own in force: an Aeon's Aeon-wide ones, an Archon's own.
    pub fates: usize,
}

impl Node {
    /// Its own clock: the last of its chain.
    #[must_use]
    pub fn scope(&self) -> &Scope {
        self.chain.last().unwrap_or(&Scope::Pleroma)
    }

    /// "Archon Ledger", "Aeon Lab", "the Pleroma".
    #[must_use]
    pub fn title(&self) -> String {
        let kind = self.kind.label();
        // A name that already says what it is ("Archon 1.1") is not said twice.
        if self
            .name
            .split_whitespace()
            .next()
            .is_some_and(|word| word.eq_ignore_ascii_case(kind))
        {
            return self.name.clone();
        }
        match self.kind {
            Kind::Pleroma => format!("the Pleroma {}", self.name),
            _ => format!("{kind} {}", self.name),
        }
    }
}

/// What falls due next.
#[derive(Clone, Debug, PartialEq)]
pub struct Due {
    pub node: NodeId,
    pub kind: DueKind,
    /// When by the wall, or `None` when its time stands still.
    pub wall_at: Option<u64>,
    /// In words: "every 10m of its own time · ×4" or "frozen by Aeon lab".
    pub why: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DueKind {
    /// A permanent being's watch.
    Vigil,
    /// An Aeon's genesis, beating on the Aeon's own time.
    Genesis,
}

/// One thing that moved between two Atlases.
#[derive(Clone, Debug, PartialEq)]
pub enum Delta {
    Born(Key),
    Gone(Key),
    /// A being's status changed.
    Status {
        key: Key,
        from: String,
        to: String,
    },
    /// A clock was bent, put back, or let go.
    Clock {
        scope: Scope,
        from: Option<time::Clock>,
        to: Option<time::Clock>,
    },
    /// A Fate came into force, was changed or was repealed.
    Fate {
        aeon: String,
        name: String,
        change: FateChange,
    },
    Host {
        id: String,
        up: bool,
    },
    Plane {
        id: String,
        up: bool,
    },
    Begot(Begetting),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FateChange {
    Decreed,
    Changed,
    Repealed,
}

/// Counters, one per section, bumped whenever that section changed from
/// the Atlas before: a page caches on the ones it reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Revs {
    pub tree: u64,
    pub time: u64,
    pub lineage: u64,
    pub fates: u64,
    pub beats: u64,
    pub planes: u64,
    pub hosts: u64,
}

/// The households an Atlas is built over: what a window has read already.
#[derive(Clone, Debug)]
pub struct Inputs {
    pub pleroma: Multiverse,
    pub universes: Vec<Universe>,
    pub gods: Vec<Arc<God>>,
    pub sections: Sections,
    /// The imaginary-plane depth the Pleroma stands at; see
    /// [`plane_depth_of`].
    pub plane_depth: u32,
}

/// The chain depth of the Pleroma at `registry_root`: this process's own
/// plane depth, or the depth of the plane the registry lies in when that is
/// deeper — a window in the real world looking into a plane is bounded as
/// a being in it would be.
#[must_use]
pub fn plane_depth_of(registry_root: &Path) -> u32 {
    let inside = crate::plane::Plane::of_registry(registry_root).map_or(0, |plane| {
        u32::try_from(plane.depth()).unwrap_or(time::CHAIN)
    });
    time::plane_depth().max(inside)
}

/// One Pleroma, whole, at one moment.
#[derive(Clone, Debug)]
pub struct Atlas {
    /// Bumps whenever anything in it changed from the Atlas it was built on.
    pub generation: u64,
    pub revs: Revs,
    pub pleroma: Multiverse,
    pub plane_depth: u32,
    pub sections: Sections,
    nodes: Vec<Node>,
    by_key: HashMap<Key, NodeId>,
    by_scope: HashMap<Scope, NodeId>,
    /// A fingerprint of the households, to tell a moved tree from a still one.
    tree_print: u64,
}

impl Atlas {
    /// Build the picture from what is already read. `prev` lends its
    /// generation and revisions, so a page can tell what moved.
    #[must_use]
    pub fn build(inputs: Inputs, prev: Option<&Self>) -> Self {
        let Inputs {
            pleroma,
            universes,
            gods,
            sections,
            plane_depth,
        } = inputs;
        let tree_print = fingerprint(&universes, &gods);
        let time = sections.time.clone();
        let ledger = sections.lineage.clone();
        let mut atlas = Self {
            generation: 0,
            revs: Revs::default(),
            pleroma,
            plane_depth,
            sections,
            nodes: Vec::new(),
            by_key: HashMap::new(),
            by_scope: HashMap::new(),
            tree_print,
        };
        let pleroma_name = atlas.pleroma.name.clone();
        atlas.push(NodeSeed {
            kind: Kind::Pleroma,
            key: None,
            parent: None,
            name: pleroma_name,
            aeon: None,
            god: None,
            being: None,
            chain: vec![Scope::Pleroma],
            depth: plane_depth.saturating_add(1),
        });
        // Aeons in the registry's order; one more for any Archon placed in
        // an Aeon the registry does not list, named by its id.
        let mut aeons: Vec<(String, String)> = universes
            .iter()
            .map(|u| (u.id.clone(), u.name.clone()))
            .collect();
        for god in &gods {
            if !aeons.iter().any(|(id, _)| *id == god.universe) {
                aeons.push((god.universe.clone(), god.universe.clone()));
            }
        }
        for (id, name) in &aeons {
            let fates = atlas.sections.fates.get(id).map_or(0, |laws| {
                laws.iter().filter(|law| law.god.is_empty()).count()
            });
            let node = atlas.push(NodeSeed {
                kind: Kind::Aeon,
                key: Some(Key::Universe(id.clone())),
                parent: Some(NodeId::PLEROMA),
                name: name.clone(),
                aeon: Some(id.clone()),
                god: None,
                being: None,
                chain: time::chain(Some(id), None, &[]),
                depth: plane_depth.saturating_add(2),
            });
            atlas.nodes[node.index()].fates = fates;
        }
        let mut gods: Vec<&Arc<God>> = gods.iter().collect();
        gods.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.id.cmp(&b.id))
        });
        for god in gods {
            let Some(&aeon) = atlas.by_key.get(&Key::Universe(god.universe.clone())) else {
                continue;
            };
            let archon = atlas.push(NodeSeed {
                kind: Kind::Archon,
                key: Some(Key::God(god.id.clone())),
                parent: Some(aeon),
                name: god.name.clone(),
                aeon: Some(god.universe.clone()),
                god: Some(god.id.clone()),
                being: None,
                chain: time::chain(Some(&god.universe), Some(&god.id), &[]),
                depth: crate::dominion::depth_of(plane_depth, &ledger, &god.id, 0),
            });
            let fates = atlas.sections.fates.get(&god.universe).map_or(0, |laws| {
                laws.iter().filter(|law| law.god == god.id).count()
            });
            {
                let node = &mut atlas.nodes[archon.index()];
                node.fates = fates;
                node.archon = Some(ArchonFacts {
                    root: god.root.clone(),
                    auto: god.auto,
                    held: god.held,
                    open: god.open,
                    programs: god.programs.clone(),
                    generation: crate::dominion::depth(&ledger, &god.id),
                    begetter: ledger
                        .iter()
                        .rev()
                        .find(|entry| {
                            entry.kind == "archon" && entry.id == god.id && entry.by_god != god.id
                        })
                        .map(|entry| entry.by_god.clone()),
                });
            }
            // Being 0 is the Archon itself: the same node, by either key.
            atlas.by_key.insert(Key::Being(god.id.clone(), 0), archon);
            atlas.household(god, archon, plane_depth, &ledger);
        }
        atlas.roll(NodeId::PLEROMA);
        for node in &mut atlas.nodes {
            node.bent = time
                .clock(node.chain.last().unwrap_or(&Scope::Pleroma))
                .is_some_and(|clock| !clock.plain() || clock.trimmed());
        }
        if let Some(prev) = prev {
            atlas.revs = prev.revs;
            let mut moved = false;
            let mut bump = |rev: &mut u64, changed: bool| {
                if changed {
                    *rev += 1;
                    moved = true;
                }
            };
            bump(
                &mut atlas.revs.tree,
                prev.tree_print != atlas.tree_print || prev.plane_depth != atlas.plane_depth,
            );
            bump(
                &mut atlas.revs.time,
                !Arc::ptr_eq(&prev.sections.time, &atlas.sections.time)
                    && *prev.sections.time != *atlas.sections.time,
            );
            bump(
                &mut atlas.revs.lineage,
                !Arc::ptr_eq(&prev.sections.lineage, &atlas.sections.lineage),
            );
            bump(
                &mut atlas.revs.fates,
                prev.sections.fates != atlas.sections.fates
                    || prev.sections.hints != atlas.sections.hints,
            );
            bump(
                &mut atlas.revs.beats,
                prev.sections.beats != atlas.sections.beats,
            );
            bump(
                &mut atlas.revs.planes,
                !Arc::ptr_eq(&prev.sections.planes, &atlas.sections.planes),
            );
            bump(
                &mut atlas.revs.hosts,
                !Arc::ptr_eq(&prev.sections.hosts, &atlas.sections.hosts),
            );
            atlas.generation = prev.generation + u64::from(moved);
        }
        atlas
    }

    /// Read a Pleroma whole, from disk: what `kaos pleroma atlas` prints.
    #[must_use]
    pub fn read(pleroma: &Multiverse, registry: &crate::Registry, cosmos: &crate::Cosmos) -> Self {
        let universes = registry.all();
        let mut sections = Sections::default();
        sections.refresh(
            &registry.root,
            &universes,
            Force {
                time: true,
                cold: true,
            },
        );
        Self::build(
            Inputs {
                pleroma: pleroma.clone(),
                universes,
                gods: cosmos.gods.clone(),
                sections,
                plane_depth: plane_depth_of(&registry.root),
            },
            None,
        )
    }

    /// Whether the households it was built over are the ones given: a
    /// reader asks before building again over a cosmos that did not move.
    #[must_use]
    pub fn built_over(&self, universes: &[Universe], gods: &[Arc<God>]) -> bool {
        self.tree_print == fingerprint(universes, gods)
    }

    fn push(&mut self, seed: NodeSeed) -> NodeId {
        let id = NodeId(u32::try_from(self.nodes.len()).unwrap_or(u32::MAX));
        if let Some(parent) = seed.parent {
            self.nodes[parent.index()].children.push(id);
        }
        if let Some(key) = &seed.key {
            self.by_key.entry(key.clone()).or_insert(id);
        }
        let scope = seed.chain.last().cloned().unwrap_or(Scope::Pleroma);
        self.by_scope.entry(scope).or_insert(id);
        self.nodes.push(Node {
            id,
            kind: seed.kind,
            key: seed.key,
            parent: seed.parent,
            children: Vec::new(),
            name: seed.name,
            aeon: seed.aeon,
            god: seed.god,
            being: seed.being,
            chain: seed.chain,
            depth: seed.depth,
            window: Window::at(seed.depth),
            bent: false,
            being_facts: None,
            archon: None,
            spend: Usage::default(),
            rolled: Usage::default(),
            tally: Tally::default(),
            fates: 0,
        });
        id
    }

    /// An Archon's beings, nested under the Powers they report to.
    fn household(&mut self, god: &God, archon: NodeId, plane_depth: u32, ledger: &[Begetting]) {
        let beings: Vec<(u64, String, Option<u64>)> = god
            .beings
            .iter()
            .map(|b| (b.id, b.name.clone(), b.manager))
            .collect();
        let present = |id: u64| god.beings.iter().any(|b| b.id == id && b.id != 0);
        // Top-down: whoever reports to the Archon (or to nobody here) first.
        let mut placed: HashMap<u64, NodeId> = HashMap::new();
        let mut waiting: Vec<&crate::Being> = god.beings.iter().filter(|b| b.id != 0).collect();
        waiting.sort_by_key(|b| (b.manager.is_some_and(present), b.id));
        // Archon's own spend (being 0) stays on the Archon.
        if let Some(lord) = god.beings.iter().find(|b| b.id == 0) {
            let node = &mut self.nodes[archon.index()];
            node.spend = lord.tokens;
            node.tally = Tally::of(lord);
            node.being_facts = Some(facts_of(lord));
        }
        // A being whose manager is not placed yet waits a round; a round
        // that places nobody is a loop, and what is left hangs under the
        // Archon rather than nowhere.
        let mut stuck = false;
        while !waiting.is_empty() {
            let mut rest = Vec::new();
            let before = waiting.len();
            for being in waiting {
                let parent = match being.manager.filter(|id| present(*id)) {
                    None => Some(archon),
                    Some(manager) => placed.get(&manager).copied(),
                };
                let parent = match parent {
                    Some(parent) => parent,
                    None if stuck => archon,
                    None => {
                        rest.push(being);
                        continue;
                    }
                };
                let branch = time::branch(&beings, being.id);
                let branch = if branch.is_empty() {
                    vec![being.name.clone()]
                } else {
                    branch
                };
                let kind = if god
                    .beings
                    .iter()
                    .any(|b| b.manager == Some(being.id) && b.id != being.id)
                {
                    Kind::Power
                } else {
                    Kind::Angel
                };
                let node = self.push(NodeSeed {
                    kind,
                    key: Some(Key::Being(god.id.clone(), being.id)),
                    parent: Some(parent),
                    name: being.name.clone(),
                    aeon: Some(god.universe.clone()),
                    god: Some(god.id.clone()),
                    being: Some(being.id),
                    chain: time::chain(Some(&god.universe), Some(&god.id), &branch),
                    depth: crate::dominion::depth_of(plane_depth, ledger, &god.id, branch.len()),
                });
                let entry = &mut self.nodes[node.index()];
                entry.spend = being.tokens;
                entry.tally = Tally::of(being);
                entry.being_facts = Some(facts_of(being));
                placed.insert(being.id, node);
            }
            stuck = rest.len() == before;
            waiting = rest;
        }
    }

    /// Sum spend and states up the tree.
    fn roll(&mut self, id: NodeId) -> (Usage, Tally) {
        let children = self.nodes[id.index()].children.clone();
        let (mut spend, mut tally) = (self.nodes[id.index()].spend, self.nodes[id.index()].tally);
        for child in children {
            let (s, t) = self.roll(child);
            spend = spend + s;
            tally.add(t);
        }
        let node = &mut self.nodes[id.index()];
        node.rolled = spend;
        node.tally = tally;
        (spend, tally)
    }

    // ── queries ──────────────────────────────────────────────────────────

    /// Every node, in tree order: the Pleroma, then each Aeon followed by
    /// its Archons, each followed by its household top-down.
    #[must_use]
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    #[must_use]
    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }

    #[must_use]
    pub fn pleroma_node(&self) -> &Node {
        &self.nodes[0]
    }

    /// The node a key names. `Key::Being(god, 0)` is its Archon.
    #[must_use]
    pub fn find(&self, key: &Key) -> Option<&Node> {
        self.by_key.get(key).map(|id| self.node(*id))
    }

    /// The node whose own clock `scope` is.
    #[must_use]
    pub fn find_scope(&self, scope: &Scope) -> Option<&Node> {
        self.by_scope.get(scope).map(|id| self.node(*id))
    }

    /// The clock a key's part keeps: `Key::Universe` an Aeon's, `Key::God`
    /// an Archon's, `Key::Being` its own. `None` for a key it does not hold.
    #[must_use]
    pub fn scope_of(&self, key: &Key) -> Option<Scope> {
        self.find(key).map(|node| node.scope().clone())
    }

    /// Its nodes in tree order, from `id` down.
    #[must_use]
    pub fn subtree(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = vec![id];
        let mut at = 0;
        while at < out.len() {
            out.extend(self.node(out[at]).children.iter().copied());
            at += 1;
        }
        out
    }

    /// What a person may bend from here: the window at the Pleroma's plane
    /// depth, the same bound the planner and delivery hold a cast to.
    #[must_use]
    pub fn reach(&self) -> Window {
        Window::at(self.plane_depth)
    }

    /// The clocks, as last read.
    #[must_use]
    pub fn time(&self) -> &Time {
        &self.sections.time
    }

    /// What a node's chain reads when the wall reads `wall`.
    #[must_use]
    pub fn reading(&self, id: NodeId, wall: u64) -> time::Reading {
        self.time().reading(&self.node(id).chain, wall)
    }

    /// How a node's chain ran between two walls; see [`Time::segments`].
    #[must_use]
    pub fn segments(&self, id: NodeId, from: u64, to: u64) -> Vec<time::Segment> {
        self.time().segments(&self.node(id).chain, from, to)
    }

    /// Each level of a node's chain as `(scope, its own rate, frozen)`: the
    /// factors whose product is its rate.
    #[must_use]
    pub fn factors(&self, id: NodeId) -> Vec<(Scope, time::Rate, bool)> {
        self.node(id)
            .chain
            .iter()
            .map(|scope| {
                let clock = self.time().clock(scope);
                (
                    scope.clone(),
                    clock.map_or(time::Rate::ONE, time::Clock::rate),
                    clock.is_some_and(time::Clock::frozen),
                )
            })
            .collect()
    }

    /// The Archon that brought a node's Archon forth, if one did and it is
    /// in this Pleroma.
    #[must_use]
    pub fn begetter(&self, id: NodeId) -> Option<NodeId> {
        let by = self.node(id).archon.as_ref()?.begetter.clone()?;
        self.by_key.get(&Key::God(by)).copied()
    }

    /// The Archons a node's Archon brought forth that are in this Pleroma.
    #[must_use]
    pub fn begot(&self, id: NodeId) -> Vec<NodeId> {
        let Some(god) = self
            .node(id)
            .god
            .clone()
            .filter(|_| self.node(id).kind == Kind::Archon)
        else {
            return Vec::new();
        };
        self.nodes
            .iter()
            .filter(|node| {
                node.archon
                    .as_ref()
                    .is_some_and(|facts| facts.begetter.as_deref() == Some(god.as_str()))
            })
            .map(|node| node.id)
            .collect()
    }

    /// The hosts tending a node's Aeon (every host covering the Pleroma, for
    /// the Pleroma itself).
    #[must_use]
    pub fn hosts_covering(&self, id: NodeId) -> Vec<&HostRef> {
        let node = self.node(id);
        let pleroma = (self.pleroma.id.as_str(), self.pleroma.name.as_str());
        self.sections
            .hosts
            .iter()
            .filter(|host| match &node.aeon {
                None => host.scope.multiverse.as_deref().is_none_or(|mv| {
                    mv.eq_ignore_ascii_case(pleroma.0) || mv.eq_ignore_ascii_case(pleroma.1)
                }),
                Some(aeon) => {
                    let name = self
                        .find(&Key::Universe(aeon.clone()))
                        .map_or(aeon.as_str(), |n| n.name.as_str());
                    host.scope.covers(pleroma, (aeon, name))
                }
            })
            .collect()
    }

    /// What falls due next by the wall, soonest first; what stands still
    /// last. Vigils by their being's own time, floored by the wallet's
    /// minute; an Aeon's genesis by the Aeon's, once its time is bent.
    #[must_use]
    pub fn forecast(&self, now: u64) -> Vec<Due> {
        let time = self.time();
        let mut out = Vec::new();
        for node in &self.nodes {
            let Some(vigil) = node
                .being_facts
                .as_ref()
                .and_then(|facts| facts.vigil.as_ref())
            else {
                continue;
            };
            let every = vigil.every * 1000;
            let floor = vigil
                .last
                .saturating_add(crate::vigil::MINIMUM_SECONDS * 1000);
            let (wall_at, why) = if vigil.last == 0 {
                (Some(now), "never fired: at once".to_string())
            } else if time.still() {
                (
                    Some(vigil.last + every),
                    format!("every {} of the wall", time::span(vigil.every)),
                )
            } else {
                let target = time
                    .reading(&node.chain, vigil.last)
                    .now
                    .saturating_add(every);
                match time.wall_of(&node.chain, target) {
                    Some(wall) => {
                        let rate = time.reading(&node.chain, now).rate;
                        (
                            Some(wall.max(floor)),
                            format!(
                                "every {} of its own time · ×{}",
                                time::span(vigil.every),
                                time::label(rate)
                            ),
                        )
                    }
                    None => {
                        let by = time.reading(&node.chain, now).frozen_by;
                        (
                            None,
                            by.map_or_else(
                                || "its time stands still".into(),
                                |by| format!("frozen by {}", by.describe()),
                            ),
                        )
                    }
                }
            };
            out.push(Due {
                node: node.id,
                kind: DueKind::Vigil,
                wall_at,
                why,
            });
        }
        if !time.still() {
            for node in self.nodes.iter().filter(|node| node.kind == Kind::Aeon) {
                let Some(aeon) = &node.aeon else { continue };
                let beat = self.sections.beats.get(aeon).copied().flatten();
                let reading = time.reading(&node.chain, now);
                let (wall_at, why) = match beat {
                    _ if reading.frozen() => (
                        None,
                        format!(
                            "frozen by {}",
                            reading
                                .frozen_by
                                .as_ref()
                                .map_or_else(String::new, Scope::describe)
                        ),
                    ),
                    None => (Some(now), "no beat yet: on the next host pass".to_string()),
                    Some((aeon_ms, wall_ms)) => {
                        let target = aeon_ms.saturating_add(crate::host::GENESIS_EVERY * 1000);
                        let floor = wall_ms.saturating_add(crate::host::EVERY * 1000);
                        (
                            time.wall_of(&node.chain, target)
                                .map(|wall| wall.max(floor)),
                            format!(
                                "every {} of the Aeon's time · ×{}",
                                time::span(crate::host::GENESIS_EVERY),
                                time::label(reading.rate)
                            ),
                        )
                    }
                };
                out.push(Due {
                    node: node.id,
                    kind: DueKind::Genesis,
                    wall_at,
                    why,
                });
            }
        }
        out.sort_by_key(|due| {
            (
                due.wall_at.is_none(),
                due.wall_at.unwrap_or(u64::MAX),
                due.node,
            )
        });
        out
    }

    /// What a leap of `seconds` on a node's own clock, taken at `now`, would
    /// bring due on the next beat: the watches at or under it whose interval
    /// it carries them past, and the Aeons whose genesis it would beat. What
    /// a person is told before a change that cannot be undone.
    #[must_use]
    pub fn falls_due(&self, id: NodeId, seconds: u64, now: u64) -> Vec<NodeId> {
        let mut leapt = self.time().clone();
        leapt.alter(&self.node(id).chain, &time::Change::Leap(seconds), now);
        let mut out = Vec::new();
        for below in self.subtree(id) {
            let node = self.node(below);
            if let Some(vigil) = node
                .being_facts
                .as_ref()
                .and_then(|facts| facts.vigil.as_ref())
            {
                let lived = |time: &Time| time.elapsed(&node.chain, vigil.last, now);
                let busy = node.tally.working + node.tally.waiting > 0;
                if !vigil.due_after(now, busy, lived(self.time()))
                    && vigil.due_after(now, busy, lived(&leapt))
                {
                    out.push(below);
                }
            }
            if node.kind == Kind::Aeon {
                let Some(Some((aeon_ms, _))) = node
                    .aeon
                    .as_ref()
                    .and_then(|aeon| self.sections.beats.get(aeon))
                else {
                    continue;
                };
                let due = |time: &Time| {
                    time.reading(&node.chain, now).now.saturating_sub(*aeon_ms)
                        >= crate::host::GENESIS_EVERY * 1000
                };
                if !due(self.time()) && due(&leapt) {
                    out.push(below);
                }
            }
        }
        out
    }

    /// What moved since `prev`: the beings born and gone, statuses, clocks,
    /// Fates, hosts, planes and begettings. Empty for the same picture.
    #[must_use]
    pub fn diff(&self, prev: &Self) -> Vec<Delta> {
        let mut out = Vec::new();
        for node in &prev.nodes {
            if let Some(key) = &node.key {
                if !self.by_key.contains_key(key) {
                    out.push(Delta::Gone(key.clone()));
                }
            }
        }
        for node in &self.nodes {
            let Some(key) = &node.key else { continue };
            match prev.find(key) {
                None => out.push(Delta::Born(key.clone())),
                Some(before) => {
                    if let (Some(a), Some(b)) = (&before.being_facts, &node.being_facts) {
                        if a.status != b.status {
                            out.push(Delta::Status {
                                key: key.clone(),
                                from: a.status.clone(),
                                to: b.status.clone(),
                            });
                        }
                    }
                }
            }
        }
        let (old, new) = (prev.time(), self.time());
        let scopes: std::collections::BTreeSet<&Scope> = old
            .clocks()
            .map(|(s, _)| s)
            .chain(new.clocks().map(|(s, _)| s))
            .collect();
        for scope in scopes {
            let (from, to) = (old.clock(scope), new.clock(scope));
            if from != to {
                out.push(Delta::Clock {
                    scope: scope.clone(),
                    from: from.cloned(),
                    to: to.cloned(),
                });
            }
        }
        let aeons: std::collections::BTreeSet<&String> = prev
            .sections
            .fates
            .keys()
            .chain(self.sections.fates.keys())
            .collect();
        for aeon in aeons {
            let empty = Vec::new();
            let before = prev
                .sections
                .fates
                .get(aeon)
                .map_or(&empty, |laws| laws.as_ref());
            let after = self
                .sections
                .fates
                .get(aeon)
                .map_or(&empty, |laws| laws.as_ref());
            for law in after {
                match before
                    .iter()
                    .find(|old| old.name == law.name && old.god == law.god)
                {
                    None => out.push(Delta::Fate {
                        aeon: aeon.clone(),
                        name: law.name.clone(),
                        change: FateChange::Decreed,
                    }),
                    Some(old) if old.text != law.text => {
                        out.push(Delta::Fate {
                            aeon: aeon.clone(),
                            name: law.name.clone(),
                            change: FateChange::Changed,
                        });
                    }
                    Some(_) => {}
                }
            }
            for law in before.iter().filter(|old| {
                !after
                    .iter()
                    .any(|new| new.name == old.name && new.god == old.god)
            }) {
                out.push(Delta::Fate {
                    aeon: aeon.clone(),
                    name: law.name.clone(),
                    change: FateChange::Repealed,
                });
            }
        }
        for host in self
            .sections
            .hosts
            .iter()
            .filter(|h| !prev.sections.hosts.iter().any(|o| o.id == h.id))
        {
            out.push(Delta::Host {
                id: host.id.clone(),
                up: true,
            });
        }
        for host in prev
            .sections
            .hosts
            .iter()
            .filter(|o| !self.sections.hosts.iter().any(|h| h.id == o.id))
        {
            out.push(Delta::Host {
                id: host.id.clone(),
                up: false,
            });
        }
        for plane in self
            .sections
            .planes
            .iter()
            .filter(|p| !prev.sections.planes.iter().any(|o| o.id == p.id))
        {
            out.push(Delta::Plane {
                id: plane.id.clone(),
                up: true,
            });
        }
        for plane in prev
            .sections
            .planes
            .iter()
            .filter(|o| !self.sections.planes.iter().any(|p| p.id == o.id))
        {
            out.push(Delta::Plane {
                id: plane.id.clone(),
                up: false,
            });
        }
        for begetting in self
            .sections
            .lineage
            .iter()
            .skip(prev.sections.lineage.len())
        {
            out.push(Delta::Begot(begetting.clone()));
        }
        out
    }

    /// The picture as JSON: `kaos pleroma atlas --json`.
    #[must_use]
    pub fn to_json(&self, now: u64) -> Value {
        let nodes: Vec<Value> = self
            .nodes
            .iter()
            .map(|node| {
                let reading = self.reading(node.id, now);
                json!({
                    "id": node.id.0,
                    "kind": node.kind.label(),
                    "name": node.name,
                    "parent": node.parent.map(|p| p.0),
                    "aeon": node.aeon,
                    "god": node.god,
                    "being": node.being,
                    "clock": node.scope().key(),
                    "chain": node.chain.iter().map(Scope::key).collect::<Vec<_>>(),
                    "depth": node.depth,
                    "window": {"fastest": node.window.fastest, "horizon": node.window.horizon},
                    "bent": node.bent,
                    "reading": {"now": reading.now, "rate": reading.rate, "frozen_by": reading.frozen_by.as_ref().map(Scope::key), "lead": reading.lead(now)},
                    "status": node.being_facts.as_ref().map(|f| f.status.clone()),
                    "beings": node.tally.beings,
                    "working": node.tally.working,
                    "failed": node.tally.failed,
                    "fates": node.fates,
                    "tokens": node.rolled.prompt + node.rolled.output,
                })
            })
            .collect();
        let due: Vec<Value> = self
            .forecast(now)
            .into_iter()
            .map(|due| json!({"node": due.node.0, "kind": format!("{:?}", due.kind).to_lowercase(), "wall_at": due.wall_at, "why": due.why}))
            .collect();
        json!({
            "pleroma": {"id": self.pleroma.id, "name": self.pleroma.name},
            "plane_depth": self.plane_depth,
            "reach": {"fastest": self.reach().fastest, "horizon": self.reach().horizon},
            "fastest": self.time().fastest(),
            "nodes": nodes,
            "due": due,
            "lineage": self.sections.lineage.len(),
            "planes": self.sections.planes.iter().map(|p| json!({"id": p.id, "label": p.label, "depth": p.depth})).collect::<Vec<_>>(),
            "hosts": self.sections.hosts.iter().map(|h| json!({"id": h.id, "pid": h.pid, "scope": h.scope.describe()})).collect::<Vec<_>>(),
        })
    }

    /// The picture as a person reads it: the tree, each part with its
    /// depth, its time and how far it may bend it.
    #[must_use]
    pub fn render(&self, now: u64) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        for node in &self.nodes {
            let mut level = 0;
            let mut at = node.parent;
            while let Some(parent) = at {
                level += 1;
                at = self.node(parent).parent;
            }
            let reading = self.reading(node.id, now);
            let pace = match &reading.frozen_by {
                Some(by) if by == node.scope() => "frozen".to_string(),
                Some(by) => format!("still with {}", by.describe()),
                None => format!("×{}", time::label(reading.rate)),
            };
            let reach = if node.window.open() {
                format!(
                    "may bend ×1/{0}–×{0}, leap {1}",
                    node.window.fastest,
                    time::span(node.window.horizon)
                )
            } else {
                "may bend nothing".into()
            };
            let _ = writeln!(
                out,
                "{}{} {}  d{} · {}{} · {}",
                "  ".repeat(level),
                node.kind.label(),
                node.name,
                node.depth,
                pace,
                if node.bent { " · bent" } else { "" },
                reach
            );
        }
        let due = self.forecast(now);
        if !due.is_empty() {
            let _ = writeln!(out, "\nNext:");
            for due in due.iter().take(12) {
                let when = due.wall_at.map_or_else(
                    || "never while it stands".into(),
                    |at| {
                        if at <= now {
                            "now".into()
                        } else {
                            format!("in {}", time::span((at - now) / 1000))
                        }
                    },
                );
                let _ = writeln!(
                    out,
                    "  {:?} {} — {when} ({})",
                    due.kind,
                    self.node(due.node).name,
                    due.why
                );
            }
        }
        out
    }
}

/// What a node is made from, before it has an id.
struct NodeSeed {
    kind: Kind,
    key: Option<Key>,
    parent: Option<NodeId>,
    name: String,
    aeon: Option<String>,
    god: Option<String>,
    being: Option<u64>,
    chain: Vec<Scope>,
    depth: u32,
}

fn facts_of(being: &crate::Being) -> BeingFacts {
    BeingFacts {
        status: being.status.clone(),
        task: being.task.clone(),
        model: being.model.clone(),
        role: being.role.clone(),
        paused: being.paused,
        held: being.held,
        queued: being.queued,
        vigil: being.vigil.clone(),
        runtime_pid: being.runtime_pid,
    }
}

/// The households' fingerprint: a God is replaced by a new `Arc` whenever
/// it is read anew, so its address and stamp move exactly when it did.
fn fingerprint(universes: &[Universe], gods: &[Arc<God>]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for universe in universes {
        universe.id.hash(&mut hasher);
        universe.name.hash(&mut hasher);
    }
    for god in gods {
        (Arc::as_ptr(god) as usize).hash(&mut hasher);
        god.updated.hash(&mut hasher);
        god.universe.hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cosmos::Being;
    use crate::time::{Change, Rate};

    fn being(id: u64, name: &str, manager: Option<u64>) -> Being {
        Being {
            id,
            name: name.into(),
            role: if manager.is_none() {
                "manager".into()
            } else {
                "worker".into()
            },
            manager,
            task: String::new(),
            status: if id == 2 {
                "running".into()
            } else {
                "idle".into()
            },
            model: String::new(),
            paused: false,
            held: false,
            queued: 0,
            runtime_pid: None,
            vigil: (id == 3).then(|| Vigil {
                every: 3_600,
                charge: "Look.".into(),
                last: 1_000_000,
            }),
            tokens: Usage {
                prompt: 10,
                output: 5,
                calls: 1,
                ..Usage::default()
            },
        }
    }

    fn god(id: &str, name: &str, universe: &str) -> Arc<God> {
        Arc::new(God {
            id: id.into(),
            name: name.into(),
            root: PathBuf::from("/nowhere").join(id),
            cwd: PathBuf::from("/nowhere"),
            universe: universe.into(),
            // Ledger (0) › Power (1) › Scribe (2), Warden (3) straight under it.
            beings: vec![
                being(0, name, None),
                being(1, "Power", Some(0)),
                being(2, "Scribe", Some(1)),
                being(3, "Warden", Some(0)),
            ],
            links: Vec::new(),
            programs: Vec::new(),
            auto: true,
            held: false,
            open: false,
            updated: 1,
        })
    }

    fn fixture(time: Time) -> Atlas {
        let lineage = vec![Begetting {
            kind: "archon".into(),
            id: "c3d4".into(),
            name: "Child".into(),
            pleroma: "home".into(),
            by_god: "a1b2".into(),
            by_being: "0".into(),
            by_name: "Ledger/Ledger".into(),
            at: 1,
        }];
        let universes = vec![
            Universe {
                id: "lab".into(),
                name: "Lab".into(),
                root: PathBuf::from("/nowhere/lab"),
            },
            Universe {
                id: "quiet".into(),
                name: "Quiet".into(),
                root: PathBuf::from("/nowhere/quiet"),
            },
        ];
        Atlas::build(
            Inputs {
                pleroma: Multiverse {
                    id: "home".into(),
                    name: "Home".into(),
                    root: PathBuf::from("/nowhere"),
                },
                universes,
                gods: vec![god("a1b2", "Ledger", "lab"), god("c3d4", "Child", "lab")],
                sections: Sections::of(time, lineage),
                plane_depth: 0,
            },
            None,
        )
    }

    #[test]
    fn every_node_stands_where_the_framework_says_it_does() {
        let atlas = fixture(Time::default());
        let kinds: Vec<(Kind, &str)> = atlas
            .nodes()
            .iter()
            .map(|n| (n.kind, n.name.as_str()))
            .collect();
        assert_eq!(kinds[0], (Kind::Pleroma, "Home"));
        assert!(
            kinds.contains(&(Kind::Power, "Power")),
            "a being with reports is a Power: {kinds:?}"
        );
        assert!(
            kinds.contains(&(Kind::Aeon, "Quiet")),
            "an empty Aeon is still there"
        );
        for node in atlas.nodes() {
            // The chain is the one `time::chain` gives for that being.
            let expected = match (&node.aeon, &node.god, node.being) {
                (None, _, _) => vec![Scope::Pleroma],
                (Some(aeon), None, _) => time::chain(Some(aeon), None, &[]),
                (Some(aeon), Some(god), None) => time::chain(Some(aeon), Some(god), &[]),
                (Some(aeon), Some(god), Some(id)) => {
                    let beings = vec![
                        (0, "x".to_string(), None),
                        (1, "Power".to_string(), Some(0)),
                        (2, "Scribe".to_string(), Some(1)),
                        (3, "Warden".to_string(), Some(0)),
                    ];
                    time::chain(Some(aeon), Some(god), &time::branch(&beings, id))
                }
            };
            assert_eq!(node.chain, expected, "{}", node.name);
            // And the depth is the dominion's: plane 0, Pleroma 1, Aeon 2,
            // Archon 3 + its generations, +1 for each level down.
            let begets = |god: &str| crate::dominion::depth(&atlas.sections.lineage, god) as u32;
            let depth = match node.kind {
                Kind::Pleroma => 1,
                Kind::Aeon => 2,
                _ => 3 + begets(node.god.as_deref().unwrap()) + (node.chain.len() as u32 - 3),
            };
            assert_eq!(node.depth, depth, "{} {:?}", node.name, node.kind);
            assert_eq!(node.window, Window::at(depth));
        }
        let child = atlas.find(&Key::God("c3d4".into())).unwrap();
        assert_eq!(child.depth, 4, "a begotten Archon stands one deeper");
        assert_eq!(
            atlas
                .begetter(child.id)
                .map(|id| atlas.node(id).name.clone())
                .as_deref(),
            Some("Ledger")
        );
        let ledger = atlas.find(&Key::God("a1b2".into())).unwrap();
        assert_eq!(atlas.begot(ledger.id), vec![child.id]);
        assert_eq!(
            atlas.find(&Key::Being("a1b2".into(), 0)).unwrap().id,
            ledger.id,
            "being 0 is its Archon"
        );
        let scribe = atlas.find(&Key::Being("a1b2".into(), 2)).unwrap();
        assert_eq!(scribe.depth, 5);
        assert_eq!(atlas.node(scribe.parent.unwrap()).name, "Power");
        assert_eq!(
            atlas.scope_of(&Key::Being("a1b2".into(), 2)),
            Some(Scope::Angel {
                god: "a1b2".into(),
                being: "Scribe".into()
            })
        );
        assert_eq!(
            atlas.find_scope(&Scope::Archon("a1b2".into())).unwrap().id,
            ledger.id
        );
        // Spend and states roll up.
        let lab = atlas.find(&Key::Universe("lab".into())).unwrap();
        assert_eq!(lab.tally.beings, 8);
        assert_eq!(lab.tally.working, 2);
        assert_eq!(lab.rolled.prompt, 80);
        assert_eq!(atlas.pleroma_node().tally.beings, 8);
    }

    #[test]
    fn readings_compose_and_a_frozen_power_stills_its_angels() {
        let wall = 10_000_000;
        let mut time = Time::default();
        time.alter(
            &time::chain(Some("lab"), None, &[]),
            &Change::Dilate(Rate::parse("2").unwrap()),
            wall,
        );
        time.alter(
            &time::chain(Some("lab"), Some("a1b2"), &[]),
            &Change::Dilate(Rate::parse("3").unwrap()),
            wall,
        );
        let atlas = fixture(time.clone());
        let warden = atlas.find(&Key::Being("a1b2".into(), 3)).unwrap().id;
        assert!((atlas.reading(warden, wall + 1_000).rate - 6.0).abs() < 1e-9);
        let factors: Vec<String> = atlas
            .factors(warden)
            .iter()
            .map(|(_, rate, _)| rate.label())
            .collect();
        assert_eq!(factors, ["1", "2", "3", "1"]);
        let power = time::chain(Some("lab"), Some("a1b2"), &["Power".into()]);
        time.alter(&power, &Change::Freeze, wall + 2_000);
        let atlas = fixture(time);
        let scribe = atlas.find(&Key::Being("a1b2".into(), 2)).unwrap().id;
        let reading = atlas.reading(scribe, wall + 5_000);
        assert_eq!(
            reading.frozen_by,
            Some(Scope::Angel {
                god: "a1b2".into(),
                being: "Power".into()
            })
        );
        let archon = atlas.find(&Key::God("a1b2".into())).unwrap();
        assert!(
            !atlas.reading(archon.id, wall + 5_000).frozen(),
            "the Archon runs on"
        );
        assert!(archon.bent && atlas.find(&Key::Being("a1b2".into(), 1)).unwrap().bent);
        assert!(!atlas.find(&Key::Being("a1b2".into(), 3)).unwrap().bent);
    }

    #[test]
    fn the_forecast_reads_watches_on_their_own_time() {
        // The Warden watches every hour and last fired at T; under ×4 it is
        // due a quarter of an hour of the wall later.
        let t = 1_000_000;
        let mut time = Time::default();
        time.alter(
            &time::chain(Some("lab"), Some("a1b2"), &[]),
            &Change::Dilate(Rate::parse("4").unwrap()),
            t - 1,
        );
        let atlas = fixture(time.clone());
        let warden = atlas.find(&Key::Being("a1b2".into(), 3)).unwrap().id;
        let due = atlas
            .forecast(t + 1_000)
            .into_iter()
            .find(|due| due.node == warden && due.kind == DueKind::Vigil)
            .unwrap();
        let at = due.wall_at.unwrap();
        assert!((t + 899_000..=t + 901_000).contains(&at), "{due:?}");
        // A leap of the Archon's hour carries its Warden past its watch.
        let archon = atlas.find(&Key::God("a1b2".into())).unwrap().id;
        assert!(atlas.falls_due(archon, 60, t + 120_000).is_empty());
        assert_eq!(atlas.falls_due(archon, 3_600, t + 120_000), vec![warden]);
        // Frozen above it, it never falls due, and the reason names who froze it.
        time.alter(
            &time::chain(Some("lab"), None, &[]),
            &Change::Freeze,
            t + 2_000,
        );
        let atlas = fixture(time);
        let due = atlas
            .forecast(t + 3_000)
            .into_iter()
            .find(|due| due.node == warden && due.kind == DueKind::Vigil)
            .unwrap();
        assert_eq!(due.wall_at, None);
        assert!(due.why.contains("aeon lab"), "{due:?}");
        assert!(
            atlas
                .forecast(t)
                .iter()
                .any(|due| due.kind == DueKind::Genesis),
            "a bent Aeon's genesis is foreseen"
        );
    }

    #[test]
    fn a_diff_names_exactly_what_moved() {
        let before = fixture(Time::default());
        assert!(before.diff(&before).is_empty());
        let mut time = Time::default();
        time.alter(&time::chain(Some("lab"), None, &[]), &Change::Freeze, 5);
        let after = Atlas::build(
            Inputs {
                pleroma: before.pleroma.clone(),
                universes: vec![Universe {
                    id: "lab".into(),
                    name: "Lab".into(),
                    root: PathBuf::from("/nowhere/lab"),
                }],
                gods: vec![god("a1b2", "Ledger", "lab")],
                sections: Sections::of(time, before.sections.lineage.to_vec()),
                plane_depth: 0,
            },
            Some(&before),
        );
        let deltas = after.diff(&before);
        assert_eq!(
            deltas
                .iter()
                .filter(|d| matches!(d, Delta::Clock { .. }))
                .count(),
            1,
            "{deltas:?}"
        );
        assert!(deltas.contains(&Delta::Gone(Key::God("c3d4".into()))));
        assert!(deltas.contains(&Delta::Gone(Key::Universe("quiet".into()))));
        assert_eq!(after.generation, before.generation + 1);
        assert_eq!(after.revs.time, before.revs.time + 1);
        assert_eq!(after.revs.tree, before.revs.tree + 1);
        assert_eq!(
            after.revs.lineage,
            before.revs.lineage + 1,
            "a ledger read anew counts as moved"
        );
        assert!(
            after.render(10).contains("Aeon Lab  d2 · frozen · bent"),
            "{}",
            after.render(10)
        );
        assert_eq!(after.to_json(10)["nodes"][0]["kind"], "Pleroma");
    }

    #[test]
    fn sections_are_read_again_only_when_their_files_move() {
        let root = std::env::temp_dir().join(format!(
            "kaos-atlas-seal-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        let registry = crate::Registry::open_in(&root.join(".universe")).unwrap();
        let universes = registry.all();
        let mut sections = Sections::default();
        sections.refresh(&registry.root, &universes, Force::default());
        let time = sections.time.clone();
        assert!(
            !sections.refresh(&registry.root, &universes, Force::default()),
            "nothing moved: nothing read"
        );
        assert!(Arc::ptr_eq(&time, &sections.time));
        let mut bent = Time::of(&registry.root);
        bent.alter(
            &[Scope::Pleroma],
            &Change::Dilate(Rate::parse("2").unwrap()),
            crate::stamp(),
        );
        bent.save().unwrap();
        assert!(sections.refresh(&registry.root, &universes, Force::default()));
        assert!(
            (sections
                .time
                .reading(&[Scope::Pleroma], crate::stamp())
                .rate
                - 2.0)
                .abs()
                < 1e-9
        );
        std::fs::remove_dir_all(&root).ok();
    }
}
