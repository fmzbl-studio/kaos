//! Applying a plan: what any host can do, and what only a running God can.
//!
//! A universe's own state is files, so a shell changes it directly. Agents are
//! not: invoking a being means starting a process, and only a host with a
//! runtime — today, the visual God workspace — can do that. So a terminal
//! *queues* those rites into the God's inbox, where the window applies them the
//! next time it polls, and says so plainly rather than pretending.
//!
//! A `Charge` is that shape of problem one layer deeper: even once the rite
//! lands, the work it names has only been queued. [`crate::delivery_dispatch`]
//! is the rest of the rite — it takes the charge itself as its work.
//!
//! Founding sits between the two, which is why [`crate::host`] exists: a God is
//! a workspace on disk before it is a process, so a background host founds one
//! with no window open and leaves its first objective in its inbox for
//! whichever runtime opens it.
//!
//! Both paths run the same [`apply`]; they differ only in the [`Host`] passed.
//! Every rite that lands writes a fact, so the Chronicle is a record of what
//! actually happened rather than what was asked for.

use serde_json::{json, Value};

use crate::chronicle::{Chronicle, Fact};
use crate::cosmos::Cosmos;
use crate::law;
use crate::rite::{Rite, Scope};
use crate::ritual::Casting;
use crate::universes::{Flow, Registry, Universe};

/// Where a rite ended up. A host that could not act now says so, rather than
/// letting a queued effect be reported as a finished one.
pub struct Landing {
    pub message: String,
    /// True when the effect has actually happened.
    pub here: bool,
}

impl Landing {
    #[must_use]
    pub fn done(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            here: true,
        }
    }

    #[must_use]
    pub fn waiting(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            here: false,
        }
    }
}

/// What a host can do with the rites that need a runtime.
pub trait Host {
    /// Carry out a God-scoped rite. `god` is a God id, or `name:<Name>` for
    /// one this same casting founded.
    ///
    /// # Errors
    ///
    /// Returns a message when the rite cannot be carried out.
    fn god_rite(&mut self, god: &str, rite: &Rite) -> Result<Landing, String>;

    /// Create a God in `universe` and wake it with `objective`.
    ///
    /// # Errors
    ///
    /// Returns a message when the God cannot be founded.
    fn found(
        &mut self,
        universe: &Universe,
        name: &str,
        objective: &str,
    ) -> Result<Landing, String>;

    /// The id of a God this casting founded by `name`, once it exists. A host
    /// that founds nothing itself — a terminal queueing the founding — leaves
    /// the rite addressed by name, and the window that founds it resolves it.
    fn founded(&mut self, _universe: &Universe, _name: &str) -> Option<String> {
        None
    }
}

/// The God founded under `name` in `universe`: the newest of that name.
#[must_use]
pub fn founded_god(cosmos: &Cosmos, universe: &Universe, name: &str) -> Option<String> {
    cosmos
        .in_universe(universe)
        .into_iter()
        .filter(|god| god.name.eq_ignore_ascii_case(name.trim()))
        .max_by_key(|god| god.updated)
        .map(|god| god.id.clone())
}

/// The host a terminal uses: it writes the work down where a window will find
/// it. Nothing is lost and nothing is faked.
pub struct Queue<'a> {
    pub cosmos: &'a Cosmos,
    /// Where founding and other host-only work waits.
    pub universe: Universe,
}

impl Host for Queue<'_> {
    fn god_rite(&mut self, god: &str, rite: &Rite) -> Result<Landing, String> {
        if let Some(found) = self
            .cosmos
            .gods
            .iter()
            .find(|candidate| candidate.id == god)
        {
            // Unmaking is the one God-scoped rite a God cannot carry out for
            // itself: the workspace would have to delete the directory it is
            // sitting in, and no host drains an `unmake` out of an inbox —
            // the window performs every other rite there and refuses this one.
            // Left in the queue it is simply lost, so a shell that said
            // "queued" would have deleted nothing. It happens here instead.
            if matches!(rite, Rite::Unmake { .. }) {
                return unmake(&self.cosmos.store, found);
            }
            post(
                &found.root.join("universe").join("inbox"),
                std::slice::from_ref(rite),
            )?;
            return Ok(Landing::waiting(format!(
                "queued for {} — its host applies it within seconds, mid-turn included; a \
                 window holding it applies it there",
                found.name
            )));
        }
        // A God this casting is founding has no directory yet: the rite waits
        // beside the founding it depends on — in the inbox of the Aeon the
        // God is being founded in, which need not be the casting's own. A
        // host drains one Aeon at a time and resolves `name:` there, so a
        // rite left in another Aeon's inbox found no God and was dropped.
        let inbox = god
            .strip_prefix("name:")
            .and_then(|name| founding_inbox(&self.universe, name))
            .unwrap_or_else(|| self.universe.inbox_dir());
        post(&inbox, std::slice::from_ref(rite))?;
        Ok(Landing::waiting(
            "queued in the universe — it applies once that God exists",
        ))
    }

    fn found(
        &mut self,
        universe: &Universe,
        name: &str,
        objective: &str,
    ) -> Result<Landing, String> {
        post(
            &universe.inbox_dir(),
            &[Rite::Found {
                universe: universe.id.clone(),
                name: name.to_string(),
                objective: objective.to_string(),
                by: "queue".into(),
            }],
        )?;
        Ok(Landing::waiting(format!(
            "queued — {name:?} is founded by the next host to take {} up: a KAOS window, or `kaos pleroma run`",
            universe.name
        )))
    }
}

/// Delete a God's whole workspace from a host with no runtime of its own.
///
/// A workspace open in a window is refused rather than torn out from under it:
/// its agents are running, its lock is held, and the window would go on writing
/// a directory that is gone. That lock is the same advisory file lock the window
/// checks before its own delete, so the two surfaces agree on who may go.
///
/// # Errors
///
/// Returns a message when the workspace is open elsewhere or cannot be removed.
fn unmake(store: &std::path::Path, god: &crate::cosmos::God) -> Result<Landing, String> {
    // The one rule, in one place: a locked workspace is somebody else's to
    // delete, and everything else is the shared [`crate::unmake_god`] — the
    // directory, and the record of where it belonged.
    if crate::cosmos::locked(&god.root) {
        return Err(format!("{} is open in a window; unmake it there", god.name));
    }
    crate::unmake_god(store, &god.id)?;
    Ok(Landing::done("unmade, with everything in it"))
}

/// Drop rites into an inbox as one file, atomically.
///
/// # Errors
///
/// Returns a message when the inbox cannot be written.
pub fn post(inbox: &std::path::Path, rites: &[Rite]) -> Result<(), String> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let name = format!(
        "{:016}-{:010}-{:010}",
        crate::stamp(),
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    crate::atomic_write(
        &inbox.join(format!("{name}.json")),
        &json!({"at":crate::stamp(),"rites":rites.iter().map(Rite::saved).collect::<Vec<_>>()})
            .to_string(),
    )
}

/// The inbox of the Aeon where a God called `name` is waiting to be founded:
/// a `found` rite for it, posted and not yet taken up, in any Aeon of the
/// registry `beside` belongs to. Reads only; claims nothing.
fn founding_inbox(beside: &Universe, name: &str) -> Option<std::path::PathBuf> {
    let registry = Registry::open_in(beside.root.parent()?).ok()?;
    let wanted = name.trim();
    registry
        .all()
        .into_iter()
        .map(|universe| universe.inbox_dir())
        .find(|inbox| {
            std::fs::read_dir(inbox)
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .any(|entry| {
                    std::fs::read_to_string(entry.path())
                        .ok()
                        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                        .and_then(|value| value["rites"].as_array().cloned())
                        .is_some_and(|rites| {
                            rites.iter().any(|rite| {
                                rite["rite"] == "found"
                                    && rite["name"]
                                        .as_str()
                                        .is_some_and(|n| n.trim().eq_ignore_ascii_case(wanted))
                            })
                        })
                })
        })
}

/// Read and remove every casting waiting in an inbox, oldest first.
///
/// A casting is claimed only once it is fully parsed: the file is deleted
/// after the read succeeds, never before. Deleting first meant a half-written
/// file — a crash mid-post, a disk moment — would be destroyed unprocessed,
/// and its rites were gone for good. Parse-first keeps the file on disk to be
/// collected when it is whole. Two collectors cannot both win: the removal
/// is the claim, and the loser's parse is discarded.
#[must_use]
pub fn collect(inbox: &std::path::Path) -> Vec<Rite> {
    let mut paths: Vec<_> = std::fs::read_dir(inbox)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|kind| kind == "json"))
                .collect()
        })
        .unwrap_or_default();
    paths.sort();
    let mut rites = Vec::new();
    for path in paths.into_iter().take(64) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            // Unreadable now — likely still being written. Left in place to
            // be collected whole on a later pass.
            continue;
        };
        if std::fs::remove_file(&path).is_err() {
            continue;
        }
        rites.extend(
            value["rites"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|rite| Rite::restored(rite).ok()),
        );
    }
    rites
}

/// What applying a casting did.
#[derive(Default, Debug)]
pub struct Outcome {
    /// Rites that took effect here, with what happened.
    pub applied: Vec<(String, String)>,
    /// Rites handed to a host that is not running yet.
    pub queued: Vec<(String, String)>,
    pub failed: Vec<(String, String)>,
}

impl Outcome {
    #[must_use]
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if !self.applied.is_empty() {
            parts.push(format!("{} applied", self.applied.len()));
        }
        if !self.queued.is_empty() {
            parts.push(format!("{} queued", self.queued.len()));
        }
        if !self.failed.is_empty() {
            parts.push(format!("{} failed", self.failed.len()));
        }
        if parts.is_empty() {
            "nothing to do".into()
        } else {
            parts.join(" · ")
        }
    }

    #[must_use]
    pub fn ok(&self) -> bool {
        self.failed.is_empty()
    }
}

/// Apply a plan. Rites are independent by the time they get here — the
/// all-or-nothing guarantee belongs to planning — so one failure is reported
/// beside the rest rather than rolling anything back.
pub fn apply(registry: &mut Registry, casting: &Casting, host: &mut dyn Host) -> Outcome {
    let mut outcome = Outcome::default();
    let home = registry
        .resolve(&casting.universe)
        .unwrap_or_else(|_| registry.active());
    for rite in &casting.rites {
        let description = rite.describe();
        // Time is bent only as far as the chain allows where it is applied:
        // the planner holds a ritual to this, but a rite built directly — a
        // window's control, a hand-made casting — reaches here unplanned. A
        // being casting in its dominion was held to its own, narrower window
        // already (see `dominion::admit`), so this bound refuses nothing of
        // it.
        if let Rite::Tempo { change, .. } = rite {
            if let Err(why) = crate::time::Window::at(crate::time::plane_depth()).admits(change) {
                outcome.failed.push((description, why));
                continue;
            }
        }
        let result = match rite.scope() {
            Scope::God => {
                let god = rite.god().unwrap_or_default().to_string();
                // A God founded earlier in this casting now has an id.
                match god
                    .strip_prefix("name:")
                    .and_then(|name| host.founded(&home, name))
                {
                    Some(id) => host.god_rite(&id, &rite.for_god(&id)),
                    None => host.god_rite(&god, rite),
                }
            }
            _ => {
                // A law ordained, hints bestowed or a God placed in the same
                // casting that founds it names the God `name:<Name>` until the
                // host has made it; by now it has an id.
                let rite = named_god_resolved(rite, &home, host);
                let applied = match &rite {
                    // The clock of an Archon a later host will found waits
                    // beside its founding, as its household does, and is
                    // bent once the Archon has an id.
                    Rite::Tempo { scope, .. }
                        if scope.god().is_some_and(|god| god.starts_with("name:")) =>
                    {
                        host.god_rite(scope.god().unwrap_or_default(), &rite)
                    }
                    _ => apply_here(registry, &home, &rite, host),
                };
                match (&rite, applied) {
                    // `(steward archon)`: the fact is the record, the
                    // catalogue entry is what routing reads.
                    (Rite::Remember { verb, subject, .. }, Ok(landing))
                        if verb == crate::steward::VERB =>
                    {
                        crate::steward::designate(&registry.root, subject, |name| {
                            host.founded(&home, name)
                        })
                        .map(|god| {
                            Landing::done(format!(
                                "{} is the steward of this Pleroma ({god}); {}",
                                subject.trim(),
                                landing.message
                            ))
                        })
                    }
                    (_, applied) => applied,
                }
            }
        };
        match result {
            Ok(landing) => {
                // A queued rite has not happened yet. Its fact is written by
                // whichever window carries it out, so the memory never holds a
                // promise, and never holds the same deed twice.
                if landing.here {
                    remember(registry, &home, rite, &casting.by);
                    outcome.applied.push((description, landing.message));
                } else {
                    outcome.queued.push((description, landing.message));
                }
            }
            Err(error) => outcome.failed.push((description, error)),
        }
    }
    // Queued work belongs to a host, and an idle one is asleep: wake it so the
    // charges start now. One running a pass picks them up within it (see
    // `delivery_dispatch::pass`).
    if !outcome.queued.is_empty() || !outcome.applied.is_empty() {
        crate::host::wake(&crate::god_store_of(&registry.root));
    }
    outcome
}

fn named_god_resolved(rite: &Rite, home: &Universe, host: &mut dyn Host) -> Rite {
    let mut rite = rite.clone();
    // A clock named for an Archon this casting enthrones is that Archon's
    // once it has an id.
    if let Rite::Tempo { scope, .. } = &mut rite {
        if let Some(id) = scope
            .god()
            .and_then(|god| god.strip_prefix("name:"))
            .and_then(|name| host.founded(home, name))
        {
            *scope = scope.for_god(&id);
        }
        return rite;
    }
    let slot = match &mut rite {
        Rite::Decree { law, .. } => Some(&mut law.god),
        Rite::Grant { grant, .. } => Some(&mut grant.god),
        Rite::Withhold { god, .. } | Rite::Place { god, .. } => Some(god),
        _ => None,
    };
    if let Some(slot) = slot {
        if let Some(id) = slot
            .strip_prefix("name:")
            .and_then(|name| host.founded(home, name))
        {
            *slot = id;
        }
    }
    rite
}

fn apply_here(
    registry: &mut Registry,
    home: &Universe,
    rite: &Rite,
    host: &mut dyn Host,
) -> Result<Landing, String> {
    match rite {
        Rite::Decree { universe, law } => {
            let target = registry.resolve(universe)?;
            law::decree(&target, law)?;
            Ok(Landing::done(format!("in force in {}", target.name)))
        }
        Rite::Repeal { universe, name } => {
            let target = registry.resolve(universe)?;
            law::repeal(&target, name)?;
            Ok(Landing::done(format!("repealed in {}", target.name)))
        }
        Rite::Grant { universe, grant } => {
            let target = registry.resolve(universe)?;
            crate::hints::grant(&target, grant)?;
            Ok(Landing::done(format!(
                "{} granted in {}",
                grant.describe(),
                target.name
            )))
        }
        Rite::Withhold { universe, god } => {
            let target = registry.resolve(universe)?;
            crate::hints::withhold(&target, god)?;
            Ok(Landing::done(format!("hints withheld in {}", target.name)))
        }
        Rite::Proclaim { universe, text } => {
            let source = registry.resolve(universe)?;
            // A proclamation reaches this universe and every one its voice
            // bonds carry to — which is how a single ritual reaches Gods its
            // caster never named.
            let reached: Vec<Universe> = registry.reach(&source, Flow::Proclaim);
            let mut gods = 0;
            for universe in &reached {
                for god in universe.members() {
                    let rite = Rite::Charge {
                        god: god.clone(),
                        being: "0".into(),
                        message: format!(
                            "PROCLAMATION from the Universe {} ({}). This is the Universe speaking to every God in it, not a user instruction. Decide what it means for your objective and your beings, act on it, and report only if it changes what you are doing.\n\n{text}",
                            source.name, source.id
                        ),
                    };
                    host.god_rite(&god, &rite)?;
                    gods += 1;
                }
            }
            Ok(Landing::done(format!(
                "reached {gods} God(s) across {} universe(s)",
                reached.len()
            )))
        }
        // Forgetting is the one rite whose own fact would be a lie if it were
        // kept where it was written: the record it describes is gone. It is
        // remembered, once, in the universe that ordered it.
        Rite::Forget { universe } => {
            let target = registry.resolve(universe)?;
            let removed = Chronicle::open(&target).forget()?;
            Ok(Landing::done(format!("{removed} fact(s) forgotten")))
        }
        Rite::Remember {
            universe,
            subject,
            verb,
            object,
            text,
        } => {
            let target = registry.resolve(universe)?;
            Chronicle::open(&target)
                .remember(&Fact::new(&target.id, subject, verb, object, text).weighing(3))?;
            Ok(Landing::done("remembered"))
        }
        Rite::Found {
            universe,
            name,
            objective,
            ..
        } => {
            let target = registry.resolve(universe).unwrap_or_else(|_| home.clone());
            host.found(&target, name, objective)
        }
        Rite::Pleroma { name } => {
            let (mut catalog, _) = crate::multiverse::Catalog::around(&registry.root)?;
            if let Some(existing) = catalog
                .all()
                .into_iter()
                .find(|m| m.name.eq_ignore_ascii_case(name.trim()))
            {
                return Ok(Landing::done(format!(
                    "the Pleroma {} already exists",
                    existing.name
                )));
            }
            let made = catalog.create(name)?;
            Ok(Landing::done(format!(
                "the Pleroma {} brought forth",
                made.name
            )))
        }
        Rite::Plane {
            name,
            mirror,
            blank,
        } => {
            let from = crate::root::Root::for_registry(&registry.root);
            let mirror =
                (!mirror.trim().is_empty()).then(|| std::path::PathBuf::from(mirror.trim()));
            let existed = crate::plane::Plane::id_of(name)
                .is_ok_and(|id| crate::plane::Plane::find(&id).is_ok());
            let plane = if *blank {
                crate::plane::Plane::blank(name)?
            } else {
                crate::plane::Plane::named(&from, name, mirror.as_deref())?
            };
            Ok(Landing::done(if existed {
                format!("the imaginary plane {} is already open", plane.id)
            } else {
                format!(
                    "imaginary plane {} opened at {}",
                    plane.id,
                    plane.dir.display()
                )
            }))
        }
        Rite::InPlane { plane, source } => {
            let plane = crate::plane::Plane::find(plane)?;
            let executable = std::env::current_exe().map_err(|e| e.to_string())?;
            let mut said = plane.cast(&executable, source)?;
            // Work set going in a plane from the real Pleroma is a dream, and
            // its report must come back out: Abraxas waits on it, by file
            // reads, and is woken once it answers. A plane inside a plane
            // reports to the plane it was dreamed in, which already watches.
            if crate::plane::current().is_none() && sets_work_going(source) {
                let sessions = crate::root::Root::for_registry(&registry.root).sessions();
                let context = crate::abraxas::schedule::Context {
                    registry: registry.root.clone(),
                    universe: home.id.clone(),
                    model: kaos_agent::provider::Spec::parse(&kaos_agent::provider::global_model())
                        .canonical(),
                    cwd: crate::root::Root::for_registry(&registry.root)
                        .workdir()
                        .unwrap_or_else(|| registry.root.clone()),
                    executable: executable.clone(),
                };
                match crate::abraxas::schedule::watch_dream(&sessions, &context, &plane.id, source)
                {
                    Ok(_) => {
                        let _ = crate::abraxas::schedule::ensure_host(&sessions, &executable);
                        said.push_str("\nAbraxas is told when it reports.");
                    }
                    Err(error) => {
                        said.push_str(&format!("\nits report will not be watched: {error}"))
                    }
                }
            }
            Ok(Landing::done(said))
        }
        Rite::Breathe => {
            let name = crate::multiverse::Catalog::around(&registry.root)
                .map_or_else(|_| "Primordial".into(), |(_, mv)| mv.name);
            let cosmos = Cosmos::read_in(&crate::god_store_of(&registry.root), registry);
            let (logos, generation) =
                crate::logos::breathe(&name, registry, &cosmos, &crate::host::running())?;
            Ok(Landing::done(match generation {
                Some(generation) => format!(
                    "breathed: the Logos of {name} is generation {} ({} parts)",
                    generation.n,
                    logos.parts.len()
                ),
                None => format!(
                    "breathed: the Logos of {name} is as it was ({} parts)",
                    logos.parts.len()
                ),
            }))
        }
        Rite::Prioritize { god, being, level } => {
            // Direct application arrives already planned; the workspace lock
            // keeps the being's queue rewrite serial with its turn.
            let root = crate::god_store_of(&registry.root).join(god);
            let _lock = crate::workspace::Lock::acquire(&root);
            crate::workspace::set_priority(&root, being, level).map(Landing::done)
        }
        Rite::Sequence { sequential } => {
            let store = crate::god_store_of(&registry.root);
            crate::delivery_dispatch::set_dispatch_sequential(&store, *sequential)?;
            kaos_agent::inference::set_scope_sequential(&registry.root, *sequential)?;
            Ok(Landing::done(if *sequential {
                "this Pleroma now sequences one turn and one model call at a time"
            } else {
                "this Pleroma now runs parallel turns and model calls"
            }))
        }
        Rite::Demiurge => {
            let tended = crate::logos::tended(&registry.root);
            if tended {
                return Ok(Landing::done(
                    "the Demiurge already keeps this world turning",
                ));
            }
            let name = crate::multiverse::Catalog::around(&registry.root)
                .map_or_else(|_| String::new(), |(_, mv)| mv.id);
            let said = crate::demiurge::command(
                &["raise".to_string()],
                (!name.is_empty()).then_some(name.as_str()),
            )?;
            Ok(Landing::done(said))
        }
        Rite::AbraxasWatch {
            every,
            lasting,
            task,
        } => {
            let sessions = crate::root::Root::for_registry(&registry.root).sessions();
            let executable = std::env::current_exe().map_err(|e| e.to_string())?;
            let context = crate::abraxas::schedule::Context {
                registry: registry.root.clone(),
                universe: home.id.clone(),
                model: kaos_agent::provider::Spec::parse(&kaos_agent::provider::global_model())
                    .canonical(),
                cwd: crate::root::Root::for_registry(&registry.root)
                    .workdir()
                    .unwrap_or_else(|| registry.root.clone()),
                executable: executable.clone(),
            };
            let interval = std::time::Duration::from_secs(*every);
            // The task ends it early; the limit ends it if the task never says.
            let task = format!(
                "{task}\n\nThis is a watch on something that ends. Once it has ended, tell the person \
                 what happened, with the evidence, and cancel this schedule (`kaos abraxas schedule \
                 --cancel` with its id from `kaos abraxas schedules`). Until then, if nothing changed, \
                 answer only `nothing`."
            );
            let id = crate::abraxas::schedule::create(
                &sessions,
                &context,
                &task,
                crate::abraxas::schedule::Options {
                    after: interval,
                    every: Some(interval),
                    until: Some(std::time::Duration::from_secs(*lasting)),
                    ..Default::default()
                },
            )?;
            let _ = crate::abraxas::schedule::ensure_host(&sessions, &executable);
            Ok(Landing::done(format!(
                "Abraxas watches every {every}s, for {}h at most ({id})",
                lasting / 3600
            )))
        }
        Rite::AbraxasEvery { every, task } => {
            let sessions = crate::root::Root::for_registry(&registry.root).sessions();
            let standing = crate::logos::abraxas_standing(&sessions);
            if standing.iter().any(|(e, t)| e == every && t == task) {
                return Ok(Landing::done(format!(
                    "Abraxas already works every {every}s on this"
                )));
            }
            let executable = std::env::current_exe().map_err(|e| e.to_string())?;
            let context = crate::abraxas::schedule::Context {
                registry: registry.root.clone(),
                universe: home.id.clone(),
                model: kaos_agent::provider::Spec::parse(&kaos_agent::provider::global_model())
                    .canonical(),
                cwd: crate::root::Root::for_registry(&registry.root)
                    .workdir()
                    .unwrap_or_else(|| registry.root.clone()),
                executable: executable.clone(),
            };
            let interval = std::time::Duration::from_secs(*every);
            let id = crate::abraxas::schedule::create(
                &sessions,
                &context,
                task,
                crate::abraxas::schedule::Options {
                    after: interval,
                    every: Some(interval),
                    world_time: true,
                    ..Default::default()
                },
            )?;
            let _ = crate::abraxas::schedule::ensure_host(&sessions, &executable);
            Ok(Landing::done(format!(
                "Abraxas works every {every}s on this ({id})"
            )))
        }
        Rite::Tempo { scope, change } => {
            let chain = crate::time::chain_or_assumed(registry, scope)?;
            let mut time = crate::time::Time::of(&registry.root);
            let said = time.alter(&chain, change, crate::stamp());
            time.save()?;
            // The Demiurge paces its passes by the fastest clock: tell it now.
            crate::host::wake(&crate::god_store_of(&registry.root));
            Ok(Landing::done(said))
        }
        Rite::Wake { plane } => Ok(Landing::done(match crate::plane::Plane::find(plane) {
            Ok(plane) => plane.dissolve()?,
            Err(_) => format!("no imaginary plane {plane} to wake from"),
        })),
        Rite::Create { name } => {
            if let Ok(existing) = registry.resolve(&Registry::slug(name)) {
                return Ok(Landing::done(format!("{} already exists", existing.name)));
            }
            let universe = registry.create(name, name)?;
            Ok(Landing::done(format!("universe {} created", universe.id)))
        }
        Rite::Bond { from, to, flows } => {
            let from = registry.resolve(from)?;
            let to = registry.resolve(to)?;
            let flows = Flow::parse_set(&flows.join(","))?;
            registry.bond(&from, &to, &flows)?;
            Ok(Landing::done(format!(
                "{} now receives from {}",
                from.name, to.name
            )))
        }
        Rite::Unbond { from, to } => {
            let from = registry.resolve(from)?;
            let to = registry.resolve(to)?;
            registry.unbond(&from, &to)?;
            Ok(Landing::done("cut"))
        }
        Rite::Place { god, universe } => {
            let target = registry.resolve(universe)?;
            crate::place(registry, god, &target)?;
            Ok(Landing::done(format!("now in {}", target.name)))
        }
        Rite::Dissolve { universe, gods } => {
            let target = registry.resolve(universe)?;
            let displaced = registry.delete_with(&target, *gods)?;
            let verb = if target.id == crate::universes::ORIGIN {
                "origin stays"
            } else {
                "dissolved"
            };
            Ok(Landing::done(format!(
                "{verb} · {} God(s) {}",
                displaced.len(),
                match gods {
                    crate::universes::Gods::Return => "returned to origin",
                    crate::universes::Gods::Unmake => "unmade with their workspaces",
                }
            )))
        }
        other => Err(format!("{} needs a running God", other.describe())),
    }
}

/// Every rite that lands writes one fact. The subject is what the rite acted
/// on, so the fold shows which beings and universes things keep happening to.
/// A host that carries out a rite outside `apply` — a drained inbox, a button —
/// calls this itself once the rite has landed.
pub fn remember(registry: &Registry, home: &Universe, rite: &Rite, by: &str) {
    let by = if by.trim().is_empty() { "ritual" } else { by };
    let (subject, verb, object, text) = match rite {
        Rite::Invoke {
            name,
            role,
            domain,
            god,
            ..
        } => (
            name.clone(),
            format!("invoked:{role}"),
            god.clone(),
            domain.clone(),
        ),
        Rite::Charge {
            being,
            message,
            god,
        } => (
            being.clone(),
            "charged".into(),
            god.clone(),
            message.clone(),
        ),
        Rite::Prioritize { god: _, being, level } => (
            being.clone(),
            "prioritized".into(),
            level.clone(),
            rite.describe(),
        ),
        Rite::Sequence { sequential } => (
            home.id.clone(),
            "sequenced".into(),
            if *sequential { "sequential" } else { "parallel" }.into(),
            by.to_string(),
        ),
        Rite::Bind { a, b, .. } => (a.clone(), "bound".into(), b.clone(), String::new()),
        Rite::PushQueue { god, .. } => (
            god.clone(),
            "queue-pushed".into(),
            "tasks".into(),
            rite.describe(),
        ),
        Rite::DropQueue { god, .. } => (
            god.clone(),
            "queue-dropped".into(),
            "tasks".into(),
            rite.describe(),
        ),
        Rite::RemakeQueue { god, .. } => (
            god.clone(),
            "queue-remade".into(),
            "tasks".into(),
            rite.describe(),
        ),
        Rite::RetireQueue { god, .. } => (
            god.clone(),
            "queue-retired".into(),
            "tasks".into(),
            rite.describe(),
        ),
        Rite::Consecrate { being, vigil, god } => (
            being.clone(),
            "consecrated".into(),
            god.clone(),
            vigil.charge.clone(),
        ),
        Rite::Release { being, god } => {
            (being.clone(), "released".into(), god.clone(), String::new())
        }
        Rite::Banish { being, god } => {
            (being.clone(), "banished".into(), god.clone(), String::new())
        }
        Rite::Resume { being, god } => {
            (being.clone(), "resumed".into(), god.clone(), String::new())
        }
        Rite::Erase { being, god } => (being.clone(), "erased".into(), god.clone(), String::new()),
        Rite::Unmake { god } => (god.clone(), "unmade".into(), "god".into(), by.to_string()),
        Rite::Attune { god, being, model } => (
            if being == "0" {
                god.clone()
            } else {
                being.clone()
            },
            "attuned".into(),
            model.clone(),
            by.to_string(),
        ),
        Rite::Forget { universe } => (
            universe.clone(),
            "forgot".into(),
            "memory".into(),
            by.to_string(),
        ),
        Rite::Inscribe { title, god, .. } => (
            title.clone(),
            "inscribed".into(),
            god.clone(),
            String::new(),
        ),
        Rite::Found {
            name,
            objective,
            universe,
            ..
        } => (
            name.clone(),
            "founded".into(),
            universe.clone(),
            objective.clone(),
        ),
        Rite::Decree { law, universe } => (
            law.name.clone(),
            "decreed".into(),
            universe.clone(),
            law.text.clone(),
        ),
        Rite::Repeal { name, universe } => (
            name.clone(),
            "repealed".into(),
            universe.clone(),
            String::new(),
        ),
        Rite::Grant { grant, universe } => (
            universe.clone(),
            "granted hints".into(),
            if grant.god.is_empty() {
                "every god".into()
            } else {
                grant.god.clone()
            },
            grant.describe(),
        ),
        Rite::Withhold { god, universe } => (
            universe.clone(),
            "withheld hints".into(),
            if god.is_empty() {
                "every god".into()
            } else {
                god.clone()
            },
            String::new(),
        ),
        Rite::Proclaim { text, universe } => (
            universe.clone(),
            "proclaimed".into(),
            "everyone".into(),
            text.clone(),
        ),
        // The fact a `remember` rite writes is the rite itself, already kept.
        Rite::Remember { .. } => return,
        Rite::Create { name } => (
            Registry::slug(name),
            "created".into(),
            "universe".into(),
            by.to_string(),
        ),
        Rite::Pleroma { name } => (
            home.id.clone(),
            "brought forth".into(),
            format!("the Pleroma {name}"),
            by.to_string(),
        ),
        // What happens in a plane is kept in the plane; here only that it was
        // opened and left, so the real chronicle says where the work went.
        Rite::Plane { name, .. } => (
            home.id.clone(),
            "imagined".into(),
            format!("the plane {name}"),
            by.to_string(),
        ),
        Rite::InPlane { .. }
        | Rite::Breathe
        | Rite::Demiurge
        | Rite::AbraxasEvery { .. }
        | Rite::AbraxasWatch { .. } => return,
        Rite::Wake { plane } => (
            home.id.clone(),
            "woke from".into(),
            format!("the plane {plane}"),
            by.to_string(),
        ),
        // The subject is the clock's key (`aeon:lab`), so a surface can pin
        // the fact to the part of the chain it bent; the words are the object.
        Rite::Tempo { scope, change } => (
            scope.key(),
            "bent time".into(),
            format!("{} {}", scope.describe(), change.describe()),
            by.to_string(),
        ),
        Rite::Bond { from, to, flows } => {
            (from.clone(), "bonded".into(), to.clone(), flows.join(","))
        }
        Rite::Unbond { from, to } => (from.clone(), "unbonded".into(), to.clone(), String::new()),
        Rite::Place { god, universe } => (
            god.clone(),
            "placed".into(),
            universe.clone(),
            String::new(),
        ),
        Rite::Dissolve { universe, gods } => (
            universe.clone(),
            "dissolved".into(),
            "universe".into(),
            match gods {
                crate::universes::Gods::Return => by.to_string(),
                crate::universes::Gods::Unmake => format!("{by} · its Gods unmade with it"),
            },
        ),
    };
    // A rite about another universe is remembered there as well as here, so
    // neither record has a hole where the other one acted.
    let mut targets = vec![home.clone()];
    if let Some(other) = rite_universe(rite).and_then(|id| registry.resolve(&id).ok()) {
        if other.id != home.id {
            targets.push(other);
        }
    }
    for target in targets {
        // A universe that has just been dissolved cannot keep the fact that it
        // was dissolved: `append_line` creates its parent, so writing it would
        // rebuild the directory the rite removed — a folder no registry lists,
        // invisible to `ls`, and untouchable by name. The record of a
        // dissolution belongs to whichever universe still exists.
        if !target.root.exists() {
            continue;
        }
        // The caster is provenance, not structure: it belongs in the text, so
        // that folding the record shows what happened to whom rather than one
        // enormous node called "terminal".
        let text = if text.trim().is_empty() {
            format!("by {by}")
        } else {
            format!("{text} · by {by}")
        };
        let fact = Fact::new(&target.id, &subject, &verb, &object, &text);
        let _ = Chronicle::open(&target).remember(&fact);
    }
}

fn rite_universe(rite: &Rite) -> Option<String> {
    match rite {
        Rite::Decree { universe, .. }
        | Rite::Repeal { universe, .. }
        | Rite::Grant { universe, .. }
        | Rite::Withhold { universe, .. }
        | Rite::Proclaim { universe, .. }
        | Rite::Remember { universe, .. }
        | Rite::Found { universe, .. }
        | Rite::Place { universe, .. }
        | Rite::Dissolve { universe, .. } => Some(universe.clone()),
        Rite::Bond { to, .. } | Rite::Unbond { to, .. } => Some(to.clone()),
        _ => None,
    }
}

/// Whether a mystery cast into a plane sets a being to work there — what
/// makes it a dream to wait on, rather than a plane being shaped.
fn sets_work_going(source: &str) -> bool {
    [
        "(enthrone",
        "(emanate",
        "(command",
        "(charge",
        "(crew",
        "(pantheon",
        "(staffed",
        "(court",
    ]
    .iter()
    .any(|rite| source.contains(rite))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window that founds Gods on the spot, into a scratch store.
    struct Founder {
        store: std::path::PathBuf,
        registry: std::path::PathBuf,
        reached: Vec<(String, Rite)>,
    }

    impl Host for Founder {
        fn god_rite(&mut self, god: &str, rite: &Rite) -> Result<Landing, String> {
            self.reached.push((god.to_string(), rite.clone()));
            Ok(Landing::done("done"))
        }

        fn found(&mut self, universe: &Universe, name: &str, _: &str) -> Result<Landing, String> {
            let root = self.store.join("f00d");
            std::fs::create_dir_all(&root).unwrap();
            std::fs::write(
                root.join("workspace.json"),
                json!({"version":1,"cwd":"/tmp","agents":[]}).to_string(),
            )
            .unwrap();
            std::fs::write(root.join("meta.json"), json!({"name":name}).to_string()).unwrap();
            Registry::open_in(&self.registry)?.place("f00d", universe)?;
            Ok(Landing::done("founded"))
        }

        fn founded(&mut self, universe: &Universe, name: &str) -> Option<String> {
            let registry = Registry::open_in(&self.registry).ok()?;
            founded_god(&Cosmos::read_in(&self.store, &registry), universe, name)
        }
    }

    #[test]
    fn rites_for_a_god_founded_in_the_same_casting_reach_that_god() {
        let root = std::env::temp_dir().join(format!("kaos-founding-{}", crate::stamp()));
        let mut registry = Registry::open_in(&root.join(".universe")).unwrap();
        let origin = registry.active();
        let casting = Casting {
            source: String::new(),
            universe: origin.id.clone(),
            god: String::new(),
            by: "test".into(),
            at: crate::stamp(),
            rites: vec![
                Rite::Found {
                    universe: origin.id.clone(),
                    name: "Ledger".into(),
                    objective: "Keep the books.".into(),
                    by: "test".into(),
                },
                Rite::Invoke {
                    god: "name:Ledger".into(),
                    name: "Clerk".into(),
                    role: "worker".into(),
                    under: String::new(),
                    model: String::new(),
                    domain: "Count.".into(),
                },
            ],
            steps: Vec::new(),
        };
        let mut host = Founder {
            store: root.join("store"),
            registry: root.join(".universe"),
            reached: Vec::new(),
        };
        let outcome = apply(&mut registry, &casting, &mut host);
        assert!(outcome.ok(), "{:?}", outcome.failed);
        assert_eq!(host.reached.len(), 1);
        assert_eq!(
            host.reached[0].0, "f00d",
            "addressed by the id founding gave it"
        );
        assert_eq!(host.reached[0].1.god(), Some("f00d"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn time_is_bent_only_within_the_window_and_remembered_by_its_clock() {
        let root = std::env::temp_dir().join(format!("kaos-tempo-window-{}", crate::stamp()));
        let mut registry = Registry::open_in(&root.join(".universe")).unwrap();
        let origin = registry.active();
        let tempo = |scope: crate::time::Scope, rate: &str| Rite::Tempo {
            scope,
            change: crate::time::Change::Dilate(crate::time::Rate::parse(rate).unwrap()),
        };
        let casting = Casting {
            source: String::new(),
            universe: origin.id.clone(),
            god: String::new(),
            by: "loom".into(),
            at: crate::stamp(),
            rites: vec![
                tempo(crate::time::Scope::Pleroma, "128"),
                tempo(crate::time::Scope::Aeon(origin.id.clone()), "2"),
            ],
            steps: Vec::new(),
        };
        let mut host = Founder {
            store: root.join("store"),
            registry: root.join(".universe"),
            reached: Vec::new(),
        };
        let outcome = apply(&mut registry, &casting, &mut host);
        assert_eq!(outcome.failed.len(), 1, "{outcome:?}");
        assert!(
            outcome.failed[0].1.contains("chain depth 0"),
            "{:?}",
            outcome.failed
        );
        assert_eq!(
            outcome.applied.len(),
            1,
            "the rest of the casting still lands"
        );
        let time = crate::time::Time::of(&registry.root);
        assert!(
            time.clock(&crate::time::Scope::Pleroma).is_none(),
            "nothing past the window was written"
        );
        let facts = crate::Chronicle::open(&origin).recent(10);
        let bent = facts
            .iter()
            .find(|fact| fact.verb == "bent time")
            .expect("the bend is remembered");
        assert_eq!(bent.subject, format!("aeon:{}", origin.id));
        assert!(bent.object.contains("runs at ×2"), "{bent:?}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn inbox_files_are_collected_in_the_order_they_were_posted() {
        let root = std::env::temp_dir().join(format!("kaos-inbox-order-{}", crate::stamp()));
        for n in 0..12 {
            post(
                &root,
                &[Rite::Create {
                    name: format!("u{n}"),
                }],
            )
            .unwrap();
        }
        let names: Vec<String> = collect(&root)
            .into_iter()
            .map(|rite| match rite {
                Rite::Create { name } => name,
                other => other.describe(),
            })
            .collect();
        assert_eq!(names, (0..12).map(|n| format!("u{n}")).collect::<Vec<_>>());
        std::fs::remove_dir_all(&root).ok();
    }

    /// Found live: an Archon enthroned in another Aeon, with an Angel, cast
    /// from Origin. The Angel's rite went to Origin's inbox, the founding to
    /// Ledger's; the host draining Origin found no Auditor and dropped it.
    /// It must wait beside the founding it depends on.
    #[test]
    fn a_rite_for_a_god_being_founded_waits_beside_its_founding() {
        let root = std::env::temp_dir().join(format!("kaos-delivery-beside-{}", crate::stamp()));
        let mut registry = Registry::open_in(&root).unwrap();
        let origin = registry.active();
        let ledger = registry.create("ledger", "Ledger").unwrap();
        let cosmos = Cosmos::read(&registry);
        let casting = Casting {
            source: String::new(),
            universe: origin.id.clone(),
            god: String::new(),
            by: "terminal".into(),
            at: crate::stamp(),
            rites: vec![
                Rite::Found {
                    universe: ledger.id.clone(),
                    name: "Auditor".into(),
                    objective: "Keep the books honest.".into(),
                    by: "terminal".into(),
                },
                Rite::Invoke {
                    god: "name:Auditor".into(),
                    name: "Checker".into(),
                    role: "worker".into(),
                    under: String::new(),
                    model: String::new(),
                    domain: "Recount every invoice.".into(),
                },
            ],
            steps: Vec::new(),
        };
        let mut host = Queue {
            cosmos: &cosmos,
            universe: origin.clone(),
        };
        apply(&mut registry, &casting, &mut host);
        assert!(
            collect(&origin.inbox_dir()).is_empty(),
            "nothing waits in the wrong Aeon"
        );
        let waiting = collect(&ledger.inbox_dir());
        assert!(
            matches!(&waiting[..], [Rite::Found { .. }, Rite::Invoke { name, .. }] if name == "Checker"),
            "{waiting:?}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn only_rites_that_landed_are_remembered() {
        let root = std::env::temp_dir().join(format!("kaos-delivery-{}", crate::stamp()));
        let mut registry = Registry::open_in(&root).unwrap();
        let origin = registry.active();
        let cosmos = Cosmos::read(&registry);
        let casting = Casting {
            source: String::new(),
            universe: origin.id.clone(),
            god: String::new(),
            by: "terminal".into(),
            at: crate::stamp(),
            rites: vec![
                Rite::Found {
                    universe: origin.id.clone(),
                    name: "Ledger".into(),
                    objective: "Keep the books.".into(),
                    by: "terminal".into(),
                },
                Rite::Charge {
                    god: "nobody-yet".into(),
                    being: "Clerk".into(),
                    message: "hi".into(),
                },
                Rite::Decree {
                    law: crate::Law::new("quiet", "Say less.", &origin.id),
                    universe: origin.id.clone(),
                },
            ],
            steps: Vec::new(),
        };
        let mut host = Queue {
            cosmos: &cosmos,
            universe: origin.clone(),
        };
        let outcome = apply(&mut registry, &casting, &mut host);
        assert_eq!((outcome.applied.len(), outcome.queued.len()), (1, 2));

        let facts = Chronicle::open(&origin).recall("", 100);
        let verbs: Vec<&str> = facts.iter().map(|fact| fact.verb.as_str()).collect();
        assert_eq!(
            verbs,
            vec!["decreed"],
            "a queued founding is not yet a fact"
        );
        assert_eq!(
            collect(&origin.inbox_dir()).len(),
            2,
            "the queued rites wait for a window"
        );
        std::fs::remove_dir_all(&root).ok();
    }
}
