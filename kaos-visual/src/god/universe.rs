//! The Universe, inside the God workspace.
//!
//! Everything structural lives in `kaos-universe`: the registry, the laws, the
//! chronicle, the planner, the rites. This module is the half that only a host
//! with a runtime can do — carrying out a God-scoped rite, keeping a permanent
//! being awake, founding a God another universe asked for — plus the section a
//! person actually looks at.
//!
//! The design rule for the section: a Universe is not a settings page. It is
//! the place where you see what binds every agent (the law), what the system
//! has actually been doing (the memory), what would happen if you cast
//! something (the plan), and where you say what should be true (Abraxas). Each
//! of those is one glance, in that order, and every one of them is actionable
//! where it is shown.

use super::*;

use kaos_universe::chronicle::{self, Chronicle, Fact, Memory};
use kaos_universe::cosmos::Cosmos;
use kaos_universe::rite::{Rite, Scope};
use kaos_universe::ritual::{plan, Casting, Officiant};
use kaos_universe::universes::{Flow, Gods, Registry, Universe as Realm};
use kaos_universe::{abraxas, delivery, incarnation, law, library, Law, Vigil};

/// How often the workspace re-reads the Universe and lets a genesis think.
const REFRESH: Duration = Duration::from_secs(5);
const GENESIS_EVERY: Duration = Duration::from_secs(120);

/// What Abraxas is doing, on its own thread, while the window keeps painting.
enum Oracle {
    Idle,
    Thinking(
        std::sync::mpsc::Receiver<Result<abraxas::Vision, String>>,
        String,
    ),
}

/// The section's own state: what it shows, what it is waiting for, what the
/// person has half-typed.
pub(super) struct Section {
    /// The laws and the folded memory, as the beings will read them.
    pub(super) preamble: String,
    pub(super) digest: String,
    /// The hint shots this God's workers are granted, as last read.
    pub(super) hints: Option<kaos_universe::hints::Grant>,
    /// The project this God's multiverse lives in, when it lives in one — read
    /// on the refresh cadence, since finding it walks the filesystem.
    pub(super) project: Option<std::path::PathBuf>,
    realm: Option<Realm>,
    pub(super) laws: Vec<Law>,
    pub(super) memory: Memory,
    facts: Vec<Fact>,
    universes: Vec<(Realm, Value)>,
    refreshed: Instant,
    genesis_at: Instant,
    /// A genesis that thinks, being enacted on its own thread.
    thinking: Option<std::sync::mpsc::Receiver<Result<Option<Casting>, String>>>,
    /// Which multiverse this God lives in, as last asked, and when: (when,
    /// the God, its multiverse). Finding it out reads every universe of every
    /// multiverse, so the answer is held for one refresh rather than derived
    /// again by every prompt, publish and rite drain in between.
    home: std::sync::Mutex<Option<(Instant, String, kaos_universe::Multiverse)>>,
    /// A plan waiting for the person to say yes.
    pending: Option<Casting>,
    /// The Dissolve dialog's "and unmake its Gods" tickbox.
    dissolve_gods: bool,
    /// When on, a plan Abraxas lands is cast at once: no consent, no modal.
    /// Off by default, because a ritual founds beings that spend money.
    pub(super) auto: bool,
    outcome: Option<String>,
    recall: String,
    decree_name: String,
    decree_text: String,
    ask: String,
    oracle: Oracle,
    /// Asks written while Abraxas was answering, oldest first. Each becomes
    /// its own ask once the one before has landed and its plan was cast or
    /// dismissed, so a queued ask never replaces a plan waiting for consent.
    queued: std::collections::VecDeque<String>,
    /// Set by Stop: the queue waits until the person asks again or resumes.
    held: bool,
    speech: String,
    view: View,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Law,
    Memory,
    Rituals,
    Realms,
}

impl Default for Section {
    fn default() -> Self {
        Self {
            preamble: String::new(),
            digest: String::new(),
            hints: None,
            project: None,
            realm: None,
            laws: Vec::new(),
            memory: Memory::default(),
            facts: Vec::new(),
            universes: Vec::new(),
            refreshed: Instant::now() - REFRESH,
            genesis_at: Instant::now(),
            thinking: None,
            home: std::sync::Mutex::new(None),
            pending: None,
            dissolve_gods: false,
            auto: false,
            outcome: None,
            recall: String::new(),
            decree_name: String::new(),
            decree_text: String::new(),
            ask: String::new(),
            oracle: Oracle::Idle,
            queued: std::collections::VecDeque::new(),
            held: false,
            speech: String::new(),
            view: View::Law,
        }
    }
}

impl Section {
    /// The oldest queued ask, when nothing holds it: Abraxas is not answering,
    /// no plan waits for consent, and Stop has not held the queue.
    fn take_queued(&mut self) -> Option<String> {
        if self.held || self.pending.is_some() || matches!(self.oracle, Oracle::Thinking(..)) {
            return None;
        }
        self.queued.pop_front()
    }

    pub(super) fn realm(&self, store: &Path) -> Realm {
        self.realm.clone().unwrap_or_else(|| Realm {
            id: kaos_universe::universes::ORIGIN.into(),
            name: "Origin".into(),
            root: kaos_universe::universe_dir_in(store).join(kaos_universe::universes::ORIGIN),
        })
    }
}

impl Workspace {
    /// Where this God's workspace lives on disk.
    pub(crate) fn root_path(&self) -> &Path {
        &self.root
    }

    /// The God's own id, which is how the Universe addresses this workspace.
    pub(crate) fn god_id(&self) -> String {
        gods::id_of(&self.root)
    }

    /// The Universe registry belonging to the same store this God lives in.
    ///
    /// Deliberately not the process-global one: a workspace opened from an
    /// alternate store — a test, a second profile, a copied directory — must
    /// read the laws and memory of ITS multiverse, not of whatever
    /// `KAOS_SESSION_DIR` happens to say.
    fn registry(&self) -> Result<Registry, String> {
        // Whichever multiverse placed this God is the one whose laws, memory
        // and universes it lives under. A God nobody placed reads the open one.
        //
        // Finding that out is not free: `home_of` opens every multiverse and
        // reads the membership file of every universe in each. A window with
        // many Gods open would then scan the whole store once per God per poll,
        // and the polls are not rare — every rite drained, every context
        // publish and every prompt asks again. So the answer is held for one
        // refresh: a God that is placed elsewhere is noticed within five
        // seconds, which is the same beat everything else here reads on.
        let god = self.god_id();
        let store = self.gods_store();
        let now = Instant::now();
        let fresh = self
            .universe
            .home
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .clone();
        if let Some((_, whom, home)) = fresh.filter(|(at, _, _)| at.elapsed() < REFRESH) {
            if whom == god {
                if let Ok(registry) = home.registry() {
                    return Ok(registry);
                }
            }
        }
        let catalog = kaos_universe::Catalog::open_in(&kaos_universe::universe_dir_in(&store))?;
        let home = catalog.home_of(&god);
        *self
            .universe
            .home
            .lock()
            .unwrap_or_else(|held| held.into_inner()) = Some((now, god, home.clone()));
        home.registry()
    }

    /// Read the Universe: which one this God is in, its laws, its memory.
    /// Cheap enough for a five-second cadence — a few small files — and the
    /// results are what every prompt is built from, so they must not be stale.
    pub(super) fn refresh_universe(&mut self, force: bool) {
        if !force && self.universe.refreshed.elapsed() < REFRESH {
            return;
        }
        self.universe.refreshed = Instant::now();
        if force {
            // A forced read follows something that may have moved this God: a
            // placement, a rite, a dissolve. Its multiverse is asked again.
            let _ = std::mem::take(
                &mut *self
                    .universe
                    .home
                    .lock()
                    .unwrap_or_else(|held| held.into_inner()),
            );
        }
        let Ok(registry) = self.registry() else {
            return;
        };
        let god = self.god_id();
        let realm = registry.home_of(&god);
        // A God that has never been placed belongs where it was opened.
        let _ = realm.admit(&god);
        // Universe-wide laws, and the ones ordained for this God alone.
        self.universe.laws = law::binding(law::in_force(&registry, &realm), &god);
        self.universe.preamble = law::preamble(&self.universe.laws, &realm);
        self.universe.hints = kaos_universe::hints::binding(&realm, &god);
        self.universe.project = kaos_universe::root::Root::active()
            .project()
            .map(std::path::Path::to_path_buf);
        self.universe.facts = chronicle::readable(&registry, &realm, chronicle::DIGEST_WINDOW);
        self.universe.memory = Memory::fold(&self.universe.facts);
        self.universe.digest =
            chronicle::digest(&self.universe.memory, &self.universe.facts, &realm);
        self.universe.universes = registry
            .all()
            .into_iter()
            .map(|entry| {
                let state = registry.state(&entry);
                (entry, state)
            })
            .collect();
        self.universe.realm = Some(realm);
    }

    /// Write one fact about this God's own life. The Universe's memory is only
    /// interesting because everything writes to it, including the runtime.
    pub(super) fn remember(&self, subject: &str, verb: &str, object: &str, text: &str) {
        let realm = self.universe.realm(&self.gods_store());
        let god = self.god_id();
        let _ = Chronicle::open(&realm)
            .remember(&Fact::new(&realm.id, subject, verb, object, text).in_god(&god));
    }

    /// Everything the Universe does to a running God, once a frame.
    pub(super) fn universe_poll(&mut self) {
        self.refresh_universe(false);
        self.drain_rites();
        self.keep_vigils();
        self.grow_gods();
        self.collect_abraxas();
        self.ask_queued();
    }

    /// Ask the next queued ask, once Abraxas is free.
    pub(super) fn ask_queued(&mut self) {
        if let Some(request) = self.universe.take_queued() {
            self.summon_abraxas(request);
        }
    }

    /// Rites left by a terminal, another God, or a genesis.
    ///
    /// Two inboxes: this God's own, and the universe's — which holds the work
    /// that had no God to go to when it was asked for, founding above all. Any
    /// God of the universe may take that work, and rites converge, so two
    /// windows racing for the same file cannot build the same thing twice.
    fn drain_rites(&mut self) {
        let mut rites = delivery::collect(&self.root.join("universe").join("inbox"));
        let realm = self.universe.realm(&self.gods_store());
        rites.extend(delivery::collect(&realm.inbox_dir()));
        if rites.is_empty() {
            return;
        }
        let me = self.god_id();
        for rite in rites {
            let description = rite.describe();
            // A rite for a God a terminal's ritual founded names that God until
            // the founding, drained just before it, gave it an id. Only a rite
            // for this God runs here; another God's goes to its own inbox.
            let rite = match rite.god().map(str::to_string) {
                Some(god) if god.starts_with("name:") => {
                    match self.founded(&realm, &god["name:".len()..]) {
                        Some(id) => rite.for_god(&id),
                        None => {
                            self.record(
                                "Universe",
                                "God",
                                &format!("{description} — that God was never founded"),
                                "failed",
                            );
                            continue;
                        }
                    }
                }
                _ => rite,
            };
            if let Some(god) = rite.god().filter(|god| *god != me) {
                let delivered = gods::resolve(&self.gods_store(), god).and_then(|root| {
                    delivery::post(
                        &root.join("universe").join("inbox"),
                        std::slice::from_ref(&rite),
                    )?;
                    if !gods::locked(&root) {
                        self.wake.push(root);
                    }
                    Ok(())
                });
                if let Err(error) = delivered {
                    self.record(
                        "Universe",
                        "God",
                        &format!("{description} — {error}"),
                        "failed",
                    );
                }
                continue;
            }
            match self.perform_and_remember(&rite, "queue") {
                Ok(answer) => self.record(
                    "Universe",
                    "God",
                    &format!("{description} — {answer}"),
                    "applied",
                ),
                Err(error) => {
                    self.record(
                        "Universe",
                        "God",
                        &format!("{description} — {error}"),
                        "failed",
                    );
                    self.notice = Some(format!("Universe rite refused: {error}"));
                }
            }
        }
        self.refresh_universe(true);
    }

    /// Carry out a rite that did not come through `delivery::apply` and write
    /// its fact the way a cast would, so the memory records every deed once
    /// whichever way it arrived.
    fn perform_and_remember(&mut self, rite: &Rite, by: &str) -> Result<String, String> {
        let answer = self.perform_rite(rite)?;
        if let Ok(registry) = self.registry() {
            let home = registry.home_of(&self.god_id());
            delivery::remember(&registry, &home, rite, by);
        }
        Ok(answer)
    }

    /// The God founded under `name` in `universe`, once it exists.
    fn founded(&self, universe: &Realm, name: &str) -> Option<String> {
        let registry = self.registry().ok()?;
        delivery::founded_god(
            &Cosmos::read_in(&self.gods_store(), &registry),
            universe,
            name,
        )
    }

    /// Carry out one God-scoped rite against this workspace.
    ///
    /// This is the only place where a ritual becomes an agent. Every branch
    /// goes through the same method the chat and the panels use, so a rite can
    /// do nothing a person could not do by hand, and everything it does shows
    /// up in the ordinary activity log.
    pub(crate) fn perform_rite(&mut self, rite: &Rite) -> Result<String, String> {
        // A rite addressed to another God is never carried out on this one.
        if let Some(god) = rite.god().filter(|god| *god != self.god_id()) {
            return Err(format!(
                "{} is for God {god}, not this one",
                rite.describe()
            ));
        }
        // Hosted, the rite goes where the host applies rites between turns.
        if !self.owns() {
            return self.rite_through_host(rite);
        }
        match rite {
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
                    self.being_id(under)?
                };
                // Converges: a name that already exists is charged, not cloned.
                if let Ok(existing) = self.being_id(name) {
                    if !domain.trim().is_empty() {
                        self.enqueue(existing, domain.clone())?;
                    }
                    return Ok(format!("{name} already existed; charged instead"));
                }
                let mut request = json!({"name":name,"task":domain,"role":role});
                if !model.trim().is_empty() {
                    request["model"] = json!(model);
                }
                let result = self.spawn_as(lord, &request)?;
                Ok(format!(
                    "agent {}",
                    result["agent"].as_u64().unwrap_or_default()
                ))
            }
            Rite::Charge { being, message, .. } => {
                let id = self.being_id(being)?;
                self.enqueue(id, message.clone())?;
                self.record("Universe", &format!("agent/{id}"), message, "queued");
                Ok(if self.branch_held(id) {
                    format!("queued for agent {id}; its branch is paused or held — resume the blocked manager or agent before it can run")
                } else if !self.enabled {
                    format!("queued for agent {id}; workspace dispatch is disabled")
                } else {
                    format!("queued for agent {id}; waiting for the dispatcher")
                })
            }
            Rite::PushQueue { beings, count, .. } => self.push_task_queue(beings, *count),
            Rite::Bind { a, b, .. } => {
                let from = self.being_id(a)?;
                let to = self.being_id(b)?;
                self.connect_agents(&json!({"from":from,"to":to}))?;
                Ok(format!("{a} ↔ {b}"))
            }
            Rite::Consecrate { being, vigil, .. } => {
                let id = self.being_id(being)?;
                let agent = self.agents.get_mut(&id).ok_or("unknown being")?;
                agent.vigil = Some(vigil.clone());
                self.dirty = true;
                Ok(format!("permanent · every {}s", vigil.every))
            }
            Rite::Release { being, .. } => {
                let id = self.being_id(being)?;
                self.agents.get_mut(&id).ok_or("unknown being")?.vigil = None;
                self.dirty = true;
                Ok("vigil ended".into())
            }
            Rite::Banish { being, .. } => {
                let id = self.being_id(being)?;
                if id == 0 {
                    return Err("a God cannot banish itself".into());
                }
                self.control_branch(id, "stop")?;
                Ok("stopped with its branch".into())
            }
            Rite::Resume { being, .. } => {
                let id = self.being_id(being)?;
                if self.agents[&id]
                    .manager
                    .is_some_and(|parent| self.branch_held(parent))
                {
                    return Err("resume the supervising manager before resuming this agent".into());
                }
                // A resume takes the instructions already queued. Retrying an
                // old prompt here replayed stale work and rejected new beings
                // that had never completed a turn.
                if self.agents[&id].current.is_some()
                    || !self.agents[&id].queue.is_empty()
                    || self.agents[&id].last_prompt.trim().is_empty()
                {
                    self.control_branch(id, "resume")?;
                } else {
                    self.control_branch(id, "retry")?;
                }
                Ok(format!("agent {id} resumed; queued work may dispatch"))
            }
            Rite::Attune { being, model, .. } => {
                let id = self.being_id(being)?;
                let agent = self.agents.get_mut(&id).ok_or("unknown being")?;
                agent.session.model = model.clone();
                self.dirty = true;
                self.record(
                    "Universe",
                    &format!("agent/{id}"),
                    &format!("Model set to {model}; it applies from the next turn."),
                    "applied",
                );
                Ok(format!("agent {id} thinks with {model} from its next turn"))
            }
            Rite::Erase { being, .. } => {
                let id = self.being_id(being)?;
                if id == 0 {
                    return Err("a God cannot erase itself; unmake it instead".into());
                }
                self.delete_agent(id)?;
                Ok("erased with its branch".into())
            }
            Rite::Inscribe {
                title,
                explanation,
                source,
                ..
            } => {
                let result = self.write_program(
                    &json!({"title":title,"source":source,"explanation":explanation}),
                )?;
                Ok(format!("program {}", result["program"]))
            }
            Rite::Found {
                name,
                objective,
                universe,
                ..
            } => self.found_god(name, objective, universe),
            other => Err(format!("{} is not this God's to perform", other.describe())),
        }
    }

    /// Hand a newly founded God its first objective, exactly as if the user
    /// had typed it into the God chat.
    pub(crate) fn assign(&mut self, objective: &str) -> Result<(), String> {
        self.record("Universe", "God", objective, "queued");
        self.enqueue(0, objective.to_string())?;
        self.title_after(objective);
        self.dirty = true;
        Ok(())
    }

    /// Resolve a rite's being: an id, a name, or a case-insensitive prefix.
    pub(super) fn being_id(&self, selector: &str) -> Result<u64, String> {
        let selector = selector.trim();
        if let Ok(id) = selector.parse::<u64>() {
            return self
                .agents
                .contains_key(&id)
                .then_some(id)
                .ok_or_else(|| format!("this God has no agent {id}"));
        }
        let lowered = selector.to_lowercase();
        // The God answers to its own name and id too, as the Cosmos lists it,
        // so a ritual planned against that picture lands on agent 0.
        let title = if self.name.trim().is_empty() {
            self.display_name().leak()
        } else {
            self.name.trim()
        };
        if lowered == title.to_lowercase() || selector == self.god_id() {
            return Ok(0);
        }
        self.agents
            .values()
            .find(|agent| agent.name.to_lowercase() == lowered)
            .or_else(|| {
                self.agents
                    .values()
                    .find(|agent| agent.name.to_lowercase().starts_with(&lowered))
            })
            .map(|agent| agent.id)
            .ok_or_else(|| format!("no being called {selector:?} in this God"))
    }

    /// Found another God in a universe and wake it with its objective. The
    /// window opens it in the background, which is what makes a universe able
    /// to grow a God without anybody clicking anything.
    fn found_god(&mut self, name: &str, objective: &str, universe: &str) -> Result<String, String> {
        let store = self.gods_store();
        // Converges at the host as well as in the plan: two windows holding the
        // same universe can plan the same founding in the same tick, and the
        // second one must find the God the first just made rather than build a
        // copy of it. A God is a workspace with a lock and a budget; copies of
        // one are the loudest failure this system can have.
        if let Ok(registry) = self.registry() {
            if let Ok(realm) = registry.resolve(universe) {
                if let Some(id) =
                    delivery::founded_god(&Cosmos::read_in(&store, &registry), &realm, name)
                {
                    return Ok(format!("God {name} already lives in {} ({id})", realm.id));
                }
            }
        }
        let root = gods::new_root(&store, &self.cwd);
        Workspace::create_at(&self.cwd, &root, name, self.auto)?;
        // What the Archon is for is its own task, not only a first message.
        kaos_universe::host::set_objective(&root, objective)?;
        if let Ok(registry) = self.registry() {
            if let Ok(realm) = registry.resolve(universe) {
                let _ = kaos_universe::place(&registry, &gods::id_of(&root), &realm);
            }
        }
        self.send_god(&root, objective.to_string(), None, true)?;
        Ok(format!("God {} founded and woken", gods::id_of(&root)))
    }

    /// Keep the permanent beings awake.
    fn keep_vigils(&mut self) {
        if !self.enabled {
            return;
        }
        let now = stamp();
        // A watch keeps its being's own time once anything above it is bent.
        let watch = self
            .agents
            .values()
            .any(|agent| agent.vigil.is_some())
            .then(|| kaos_universe::time::watch_cached(&self.root))
            .flatten();
        let beings: Vec<(u64, String, Option<u64>)> = watch
            .as_ref()
            .map(|_| {
                self.agents
                    .values()
                    .map(|agent| (agent.id, agent.name.clone(), agent.manager))
                    .collect()
            })
            .unwrap_or_default();
        let due: Vec<u64> = self
            .agents
            .values()
            .filter(|agent| {
                agent.vigil.as_ref().is_some_and(|vigil| {
                    let busy = agent.current.is_some()
                        || !agent.queue.is_empty()
                        || self.branch_held(agent.id);
                    match &watch {
                        None => vigil.due(now, busy),
                        Some(watch) => {
                            let chain = watch.chain(&beings, agent.id);
                            !watch.reading(&chain, now).frozen()
                                && vigil.due_after(
                                    now,
                                    busy,
                                    watch.elapsed(&chain, vigil.last, now),
                                )
                        }
                    }
                })
            })
            .map(|agent| agent.id)
            .collect();
        for id in due {
            let Some(agent) = self.agents.get_mut(&id) else {
                continue;
            };
            let Some(vigil) = agent.vigil.as_mut() else {
                continue;
            };
            vigil.last = now;
            let charge = vigil.envelope();
            agent.on_vigil = true;
            let name = agent.name.clone();
            if let Err(error) = self.enqueue(id, charge) {
                self.notice = Some(error);
                continue;
            }
            self.record(
                "Vigil",
                &format!("agent/{id}"),
                &format!("{name} wakes for its watch"),
                "queued",
            );
            self.dirty = true;
        }
    }

    /// Let this God's universe think about whether it needs another God.
    ///
    /// Cosmos reads, Rebis evaluation and inference all run on a worker.
    /// A later frame applies the resulting plan.
    fn grow_gods(&mut self) {
        let mut casting = match self.universe.thinking.take() {
            Some(receiver) => match receiver.try_recv() {
                Ok(Ok(Some(casting))) => casting,
                Ok(Ok(None)) | Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                Ok(Err(error)) => {
                    self.notice = Some(format!("This Aeon's emanation is broken: {error}"));
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.universe.thinking = Some(receiver);
                    return;
                }
            },
            None => {
                if !self.auto || !self.enabled || self.universe.genesis_at.elapsed() < GENESIS_EVERY
                {
                    return;
                }
                self.universe.genesis_at = Instant::now();
                let realm = self.universe.realm(&self.gods_store());
                let Some(source) = library::genesis(&realm) else {
                    return;
                };
                let Ok(registry) = self.registry() else {
                    return;
                };
                let inference_scope = registry.root.clone();
                let god = self.god_id();
                let decide = move || {
                    kaos_agent::inference::in_scope(&inference_scope, || {
                        let cosmos = Cosmos::read(&registry);
                        let officiant = Officiant {
                            registry: &registry,
                            cosmos: &cosmos,
                            universe: realm,
                            god,
                            by: "genesis".into(),
                        };
                        kaos_universe::theurgy::genesis(&source, &officiant)
                    })
                };
                // Even a model-free genesis reads the whole Cosmos and runs
                // arbitrary Rebis. Its cost must never become a frame pause.
                let (sender, receiver) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = sender.send(decide());
                });
                self.universe.thinking = Some(receiver);
                return;
            }
        };
        let realm = self.universe.realm(&self.gods_store());
        let Ok(mut registry) = self.registry() else {
            return;
        };
        if casting.rites.is_empty() {
            return;
        }
        // Two bounds on the one rite that costs a workspace.
        //
        // A universe whose inbox still holds work is a universe whose hosts are
        // behind, not one that is starving: founding into it now adds a God to
        // the queue rather than draining it. And one God per tick — a genesis
        // that wants three has three more ticks to say so, and each of them
        // will see what the last one made. Without this, a rule whose gate
        // stays open while its own answer is busy founds a God every two
        // minutes, in every window that holds the universe open.
        if std::fs::read_dir(realm.inbox_dir())
            .map(|entries| entries.filter_map(Result::ok).count())
            .unwrap_or(0)
            > 0
        {
            return;
        }
        let mut kept: Option<String> = None;
        let mut deferred: Vec<String> = Vec::new();
        let mut rites: Vec<Rite> = Vec::new();
        for rite in std::mem::take(&mut casting.rites) {
            if let Rite::Found { name, .. } = &rite {
                if kept.is_none() {
                    kept = Some(name.clone());
                    rites.push(rite);
                    continue;
                }
                // This one waits for the next tick, and so does everything the
                // plan addressed to it — a rite for a God that was not founded
                // would only come back as a failure.
                deferred.push(name.clone());
                continue;
            }
            if deferred
                .iter()
                .any(|name| rite.god() == Some(format!("name:{name}").as_str()))
            {
                continue;
            }
            rites.push(rite);
        }
        if rites.is_empty() {
            return;
        }
        let casting = Casting { rites, ..casting };
        let mut host = WorkspaceHost { workspace: self };
        let outcome = delivery::apply(&mut registry, &casting, &mut host);
        self.record(
            "Genesis",
            "God",
            &format!(
                "The universe grew: {}\n{}",
                outcome.summary(),
                casting.describe()
            ),
            "applied",
        );
        self.refresh_universe(true);
    }

    /// Plan a ritual from this God, against the Universe as it is now.
    pub(super) fn plan_ritual(&mut self, source: &str) -> Result<Casting, String> {
        let registry = self.registry()?;
        let cosmos = Cosmos::read(&registry);
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe: self.universe.realm(&self.gods_store()),
            god: self.god_id(),
            by: format!("god:{}", self.display_name()),
        };
        plan(source, &officiant)
    }

    /// Apply a plan here: this God's rites run now, everyone else's are posted.
    ///
    /// Called from the consent buttons and, when the Auto tick is on, from
    /// [`Self::collect_abraxas`] the moment a plan lands.
    /// This God's Power, as the begetter of what its castings bring forth.
    pub(super) fn begetter(&self) -> kaos_universe::dominion::Begetter {
        kaos_universe::dominion::Begetter {
            god: self.god_id(),
            god_name: if self.name.trim().is_empty() {
                self.god_id()
            } else {
                self.name.clone()
            },
            being: "0".into(),
            being_name: self
                .agents
                .get(&0)
                .map_or_else(|| "0".to_string(), |power| power.name.clone()),
        }
    }

    pub(super) fn cast_ritual(&mut self, casting: &Casting) -> Result<String, String> {
        let mut registry = self.registry()?;
        let census = kaos_universe::dominion::Census::take(&registry)?;
        let begetter = self.begetter();
        let mut host = WorkspaceHost { workspace: self };
        let outcome = delivery::apply(&mut registry, casting, &mut host);
        // What it brought forth is its line, and reports back to it.
        if let Err(error) = census.record(&begetter) {
            self.notice = Some(format!("lineage not recorded: {error}"));
        }
        self.record(
            "Ritual",
            "Universe",
            &casting.describe(),
            if outcome.ok() { "applied" } else { "partial" },
        );
        self.refresh_universe(true);
        self.dirty = true;
        Ok(outcome.summary())
    }

    pub(super) fn collect_abraxas(&mut self) {
        let Oracle::Thinking(receiver, request) = &self.universe.oracle else {
            return;
        };
        let request = request.clone();
        match receiver.try_recv() {
            Ok(Ok(vision)) => {
                self.universe.speech = vision.speech;
                self.universe.oracle = Oracle::Idle;
                for (n, (_, error)) in vision.retries.iter().enumerate() {
                    self.universe.speech.push_str(&format!(
                        "\n\n(Attempt {} was refused and rewritten: {})",
                        n + 1,
                        error.lines().next().unwrap_or_default()
                    ));
                }
                match vision.casting {
                    Some(casting) if casting.rites.is_empty() => {
                        self.universe
                            .speech
                            .push_str("\n\n(The ritual it wrote would change nothing.)");
                    }
                    // With the tick on, the rites happen now; with it off they
                    // wait for the person, as they always have.
                    Some(casting) if self.universe.auto => {
                        let result = self.cast_ritual(&casting);
                        self.universe.outcome = Some(match result {
                            Ok(summary) => summary,
                            Err(error) => error,
                        });
                    }
                    Some(casting) => self.universe.pending = Some(casting),
                    None => {}
                }
                self.remember("abraxas", "answered", &self.god_id(), &request);
            }
            Ok(Err(error)) => {
                self.universe.speech = format!("Abraxas could not answer: {error}");
                self.universe.oracle = Oracle::Idle;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.universe.oracle = Oracle::Idle;
            }
        }
    }

    fn abraxas_spec(&self) -> kaos_agent::provider::Spec {
        // Older workspaces saved `sim` before a live default was configured.
        // Resolve that inherited choice when asking, as the other chats do.
        kaos_agent::provider::Spec::parse(&crate::runs::effective_model(
            &self.agents[&0].session.model,
        ))
    }

    /// Ask Abraxas, on a thread, so the window keeps painting while a model
    /// thinks. It plans there too, rewriting a refused ritual, and the plan
    /// that lands is shown for consent.
    fn summon_abraxas(&mut self, request: String) {
        let Ok(registry) = self.registry() else {
            self.notice = Some("the Universe registry is unreadable".into());
            return;
        };
        let cosmos = Cosmos::read(&registry);
        let realm = self.universe.realm(&self.gods_store());
        let god = self.god_id();
        let spec = self.abraxas_spec();
        let inference_scope = registry.root.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        let question = request.clone();
        std::thread::spawn(move || {
            kaos_agent::inference::in_scope(&inference_scope, || {
                let timeout = abraxas::timeout();
                let ask = |system: &str, prompt: &kaos_core::tiers::Tiered| {
                    spec.complete_tiered(system, prompt, timeout)
                };
                // The whole conversation runs here, repairs included, so a
                // refused ritual is rewritten rather than ending the turn.
                let mut chat = abraxas::Chat::open();
                let _ = sender.send(abraxas::converse_with_budget(
                    &mut chat,
                    &question,
                    &registry,
                    &cosmos,
                    &realm,
                    &god,
                    spec.conversation_budget(question.len()),
                    &ask,
                ));
            });
        });
        self.universe.speech = String::new();
        self.universe.pending = None;
        self.universe.oracle = Oracle::Thinking(receiver, request);
    }
}

/// The [`delivery::Host`] a running workspace is: God rites here, everyone
/// else's posted where their own window will find them.
struct WorkspaceHost<'a> {
    workspace: &'a mut Workspace,
}

impl delivery::Host for WorkspaceHost<'_> {
    fn god_rite(&mut self, god: &str, rite: &Rite) -> Result<delivery::Landing, String> {
        // A rite for a God this ritual founded lands here too when this is the
        // window that founded it; otherwise it goes to that God's own inbox.
        if god == self.workspace.god_id() {
            return self
                .workspace
                .perform_rite(rite)
                .map(delivery::Landing::done);
        }
        // Another God's business: leave it in that God's inbox and wake it, so
        // a ritual cast here reaches agents this window is not running.
        let store = self.workspace.gods_store();
        if let Ok(root) = gods::resolve(&store, god) {
            delivery::post(
                &root.join("universe").join("inbox"),
                std::slice::from_ref(rite),
            )?;
            if !gods::locked(&root) {
                self.workspace.wake.push(root);
            }
            return Ok(delivery::Landing::waiting(format!(
                "delivered to God {god}"
            )));
        }
        let realm = self.workspace.universe.realm(&store);
        delivery::post(&realm.inbox_dir(), std::slice::from_ref(rite))?;
        Ok(delivery::Landing::waiting("queued in the universe"))
    }

    fn found(
        &mut self,
        universe: &Realm,
        name: &str,
        objective: &str,
    ) -> Result<delivery::Landing, String> {
        self.workspace
            .found_god(name, objective, &universe.id)
            .map(delivery::Landing::done)
    }

    fn founded(&mut self, universe: &Realm, name: &str) -> Option<String> {
        self.workspace.founded(universe, name)
    }
}

impl Workspace {
    /// The Universe, as context entries a being can open: the law it is under,
    /// what the memory folded into, the rituals written here, and the state of
    /// every universe. Published from the same cache the prompts are built
    /// from, so a being reading the directory and a being reading its prompt
    /// never disagree.
    pub(super) fn universe_context(&self, files: &mut BTreeMap<String, String>) {
        let realm = self.universe.realm(&self.gods_store());
        files.insert(
            "universe/status.json".into(),
            json!({"universe":realm.id,"name":realm.name,"god":self.god_id(),
                "laws":self.universe.laws.len(),"facts":self.universe.memory.facts,
                "vigils":self.agents.values().filter(|a| a.vigil.is_some()).count(),
                "universes":self.universe.universes.iter()
                    .map(|(_, state)| state.clone()).collect::<Vec<_>>()})
            .to_string(),
        );
        if !self.universe.preamble.is_empty() {
            files.insert("universe/law.md".into(), self.universe.preamble.clone());
        }
        if !self.universe.digest.is_empty() {
            files.insert("universe/memory.md".into(), self.universe.digest.clone());
        }
        files.insert(
            "universe/memory.tsv".into(),
            self.universe
                .facts
                .iter()
                .rev()
                .take(400)
                .rev()
                .map(|fact| {
                    format!(
                        "{}\t{}\t{}\t{}\t{}",
                        chronicle::ago(fact.at),
                        fact.subject,
                        fact.verb,
                        fact.object,
                        fact.text
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
        );
        for (name, path) in library::written(&realm) {
            if let Ok(source) = std::fs::read_to_string(&path) {
                files.insert(format!("universe/rituals/{name}.rebis"), source);
            }
        }
        if let Some(genesis) = library::genesis(&realm) {
            files.insert("universe/genesis.rebis".into(), genesis);
        }
        for agent in self.agents.values() {
            files.insert(
                format!("agents/{}/incarnation.rebis", agent.id),
                self.incarnation_of(agent.id),
            );
        }
    }

    /// The Universe operations God itself may request. Agent 0 only: a
    /// subordinate manager that could decree a law would be able to rewrite
    /// the instructions of every being in the workspace, including its own
    /// parent's.
    pub(super) fn apply_universe(&mut self, value: &Value) -> Result<Value, String> {
        let realm = self.universe.realm(&self.gods_store());
        match value["op"].as_str().unwrap_or_default() {
            "universe.state" => Ok(json!({"universe":realm.id,"name":realm.name,
                "laws":self.universe.laws.iter().map(kaos_universe::Law::saved).collect::<Vec<_>>(),
                "memory":{"facts":self.universe.memory.facts,
                    "actors":self.universe.memory.actors(12).into_iter()
                        .map(|(name, entity)| json!({"name":name,"weight":entity.weight,"mentions":entity.mentions}))
                        .collect::<Vec<_>>(),
                    "relations":self.universe.memory.strongest(12).into_iter()
                        .map(|((from, to), relation)| json!({"from":from,"to":to,"weight":relation.weight}))
                        .collect::<Vec<_>>(),
                    "recurring":self.universe.memory.habits(8).into_iter()
                        .map(|((verb, object), count)| json!({"verb":verb,"object":object,"count":count}))
                        .collect::<Vec<_>>()},
                "universes":self.universe.universes.iter().map(|(_, state)| state.clone()).collect::<Vec<_>>(),
                "vigils":self.agents.values().filter(|a| a.vigil.is_some())
                    .map(|a| json!({"agent":a.id,"name":a.name,
                        "every":a.vigil.as_ref().map(|v| v.every)})).collect::<Vec<_>>()})),
            // Another Pleroma or Aeon: cast as this God's Power through the
            // same dominion every being casts in, and its headless host.
            "universe.plan" | "universe.cast"
                if ["pleroma", "aeon"].iter().any(|key| {
                    value[*key]
                        .as_str()
                        .is_some_and(|text| !text.trim().is_empty())
                }) =>
            {
                let source = string(value, "source")?;
                let from = format!("{}/0", self.god_id());
                let result = kaos_universe::dominion::cast_as(&kaos_universe::dominion::Request {
                    from: &from,
                    source: &source,
                    pleroma: value["pleroma"].as_str(),
                    aeon: value["aeon"].as_str(),
                    dry_run: value["op"] == "universe.plan",
                })?;
                self.refresh_universe(true);
                Ok(json!({"applied":value["op"] == "universe.cast","result":result}))
            }
            "universe.plan" | "universe.cast" => {
                let source = string(value, "source")?;
                let casting = self.plan_ritual(&source)?;
                let rites: Vec<String> = casting.rites.iter().map(Rite::describe).collect();
                if value["op"] == "universe.plan" {
                    return Ok(json!({"rites":rites,"applied":false}));
                }
                // With Auto off a ritual waits for the person, exactly as a
                // launch does; with Auto on God may act, as it may elsewhere.
                // The tick beside Ask covers the rites on their own, so either
                // switch lets a cast through.
                if !self.auto && !self.universe.auto {
                    self.universe.pending = Some(casting);
                    self.inspector = Inspector::Universe;
                    return Ok(json!({"rites":rites,"applied":false,
                        "status":"awaiting_confirmation",
                        "note":"the user must consent in the Universe section"}));
                }
                if !self.owns() {
                    let sent =
                        self.universe_rites_through_host(&realm.inbox_dir(), &casting.rites)?;
                    return Ok(json!({"rites":rites,"applied":false,
                        "status":"queued_for_host","result":sent}));
                }
                // Without the person, a God casts within its dominion.
                kaos_universe::dominion::admit(
                    &self.begetter(),
                    &self.registry()?,
                    &casting.rites,
                )?;
                let summary = self.cast_ritual(&casting)?;
                Ok(json!({"rites":rites,"applied":true,"result":summary}))
            }
            "universe.decree" => {
                let law = kaos_universe::Law::new(
                    &string(value, "name")?,
                    &string(value, "text")?,
                    &realm.id,
                );
                if !self.owns() {
                    let rite = Rite::Decree {
                        universe: realm.id.clone(),
                        law: law.clone(),
                    };
                    let sent = self.universe_rites_through_host(
                        &realm.inbox_dir(),
                        std::slice::from_ref(&rite),
                    )?;
                    return Ok(json!({"law":law.name,"in_force":false,
                        "status":"queued_for_host","note":sent}));
                }
                law::decree(&realm, &law)?;
                self.remember(&law.name, "decreed", "law", &law.text);
                self.refresh_universe(true);
                Ok(json!({"law":law.name,"in_force":true,
                    "note":"every being in this universe reads it from its next turn"}))
            }
            "universe.remember" => {
                let subject = string(value, "subject")?;
                let verb = string(value, "verb")?;
                let object = value["object"].as_str().unwrap_or_default().to_string();
                let text = value["text"].as_str().unwrap_or_default().to_string();
                if !self.owns() {
                    let rite = Rite::Remember {
                        universe: realm.id.clone(),
                        subject,
                        verb,
                        object,
                        text,
                    };
                    let sent = self.universe_rites_through_host(
                        &realm.inbox_dir(),
                        std::slice::from_ref(&rite),
                    )?;
                    return Ok(json!({"remembered":false,
                        "status":"queued_for_host","note":sent}));
                }
                let fact = Fact::new(&realm.id, &subject, &verb, &object, &text)
                    .in_god(&self.god_id())
                    .weighing(3);
                Chronicle::open(&realm).remember(&fact)?;
                self.refresh_universe(true);
                Ok(json!({"remembered":fact.line_for_reading()}))
            }
            "universe.recall" => {
                let found = Chronicle::open(&realm).recall(&string(value, "query")?, 40);
                Ok(
                    json!({"facts":found.iter().map(|fact| json!({"at":fact.at,"subject":fact.subject,
                    "verb":fact.verb,"object":fact.object,"text":fact.text})).collect::<Vec<_>>()}),
                )
            }
            other => Err(format!("unknown universe operation {other:?}")),
        }
    }
}

/// What the Gods of one realm have spent, from the state the registry reports.
///
/// Written as a clause rather than a column: a universe nobody has run a model
/// in yet says nothing, which keeps the row about what the universe IS.
fn realm_spend(state: &Value) -> String {
    let usage = kaos_core::tokens::Usage {
        prompt: state["tokens_in"].as_u64().unwrap_or(0),
        output: state["tokens_out"].as_u64().unwrap_or(0),
        calls: state["calls"].as_u64().unwrap_or(0),
        ..kaos_core::tokens::Usage::default()
    };
    if usage.is_empty() {
        String::new()
    } else {
        format!(" \u{00b7} \u{26a1} {}", usage.compact_summary())
    }
}

/// A bar that shows a weight without pretending to be a chart.
fn weight_bar(ui: &mut egui::Ui, share: f32, ink: Ink) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(72.0, 6.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, 3.0, crate::role_wash(ink.secondary, 40));
    let filled = egui::Rect::from_min_size(
        rect.min,
        egui::vec2(rect.width() * share.clamp(0.03, 1.0), rect.height()),
    );
    ui.painter().rect_filled(filled, 3.0, ink.accent);
}

impl Workspace {
    /// The Universe section: law, memory, rituals and realms, in that order,
    /// with Abraxas at the top because it is the thing you reach for first.
    pub(super) fn universe_ui(&mut self, ui: &mut egui::Ui, ink: Ink) {
        self.refresh_universe(false);
        let realm = self.universe.realm(&self.gods_store());
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::theme::title("Aeon", ink).size(16.0));
            ui.label(egui::RichText::new(&realm.name).strong())
                .on_hover_text(realm.id.clone());
            ui.colored_label(
                ink.faint,
                format!(
                    "{} fates · {} facts · {} angels on watch",
                    self.universe.laws.len(),
                    self.universe.memory.facts,
                    self.agents.values().filter(|a| a.vigil.is_some()).count()
                ),
            );
            // This God's own contribution to the universe it lives in. The
            // universe-wide figure is in the Realms view beside each realm,
            // where it can be compared; this one is what THIS window spent.
            let spent = self.spent();
            if !spent.is_empty() {
                ui.colored_label(ink.faint, format!("\u{26a1} {}", spent.summary()))
                    .on_hover_text("What this God has spent here: prompt tokens in, tokens out.");
            }
            if let Some(project) = &self.universe.project {
                let name = project
                    .file_name()
                    .map_or_else(|| project.display().to_string(), |n| n.to_string_lossy().into_owned());
                ui.colored_label(ink.accent, format!("\u{25c6} project {name}"))
                    .on_hover_text(format!(
                        "This God's Pleroma lives in {}/.pleroma — its own manifest, modules, rituals and tests, and its state beside them.",
                        project.display()
                    ));
            }
            if let Some(grant) = &self.universe.hints {
                ui.colored_label(ink.faint, format!("\u{2727} {}", grant.describe()))
                    .on_hover_text("The hint shots each of this God's workers starts a run with.");
            }
        });
        self.abraxas_ui(ui, ink);
        if let Some(casting) = self.universe.pending.clone() {
            self.consent_ui(ui, ink, &casting);
        }
        if let Some(outcome) = self.universe.outcome.clone() {
            ui.colored_label(ink.accent, outcome);
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            for (view, label) in [
                (View::Law, "Law"),
                (View::Memory, "Memory"),
                (View::Rituals, "Rituals"),
                (View::Realms, "Realms"),
            ] {
                ui.selectable_value(&mut self.universe.view, view, label);
            }
        });
        match self.universe.view {
            View::Law => self.law_ui(ui, ink, &realm),
            View::Memory => self.memory_ui(ui, ink),
            View::Rituals => self.rituals_ui(ui, ink, &realm),
            View::Realms => self.realms_ui(ui, ink, &realm),
        }
    }

    fn abraxas_ui(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let thinking = matches!(self.universe.oracle, Oracle::Thinking(..));
        egui::Frame::none()
            .fill(crate::role_wash(ink.accent, 18))
            .inner_margin(egui::Margin::symmetric(10.0, 8.0))
            .rounding(8.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("ABRAXAS").strong().color(ink.accent));
                    ui.colored_label(ink.faint, "lord of the Pleroma · say what should be true");
                });
                crate::history::before(ui, crate::history::Chat::Abraxas, "god-abraxas", &mut self.universe.ask);
                let response = ui.add(
                    egui::TextEdit::multiline(&mut self.universe.ask)
                        .id_salt("god-abraxas-draft")
                        .desired_rows(2)
                        .hint_text(if thinking {
                            "Abraxas is answering… Enter queues this for after"
                        } else {
                            "a permanent watcher on the build, and a law that nothing ships untested"
                        })
                        .desired_width(f32::INFINITY),
                );
                crate::history::after(ui, crate::history::Chat::Abraxas, "god-abraxas", &response, &self.universe.ask);
                let submit = response.lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                let written = !self.universe.ask.trim().is_empty();
                // Busy, or a plan still waiting for consent: a new ask waits
                // its turn rather than replacing what is in flight.
                let busy = thinking || self.universe.pending.is_some();
                ui.horizontal(|ui| {
                    if busy {
                        if thinking && ui.button("Stop").clicked() {
                            self.universe.oracle = Oracle::Idle;
                            self.universe.held = !self.universe.queued.is_empty();
                            self.universe.speech = "Stopped waiting for Abraxas.".into();
                        }
                        let queue = ui
                            .add_enabled(written, egui::Button::new("Queue"))
                            .on_hover_text("Enter · asked once this answer has landed and its plan is settled")
                            .clicked();
                        if (queue || submit) && written {
                            let request = std::mem::take(&mut self.universe.ask);
                            crate::history::remember(crate::history::Chat::Abraxas, &request);
                            self.universe.queued.push_back(request);
                        }
                        if thinking {
                            ui.colored_label(
                                ink.faint,
                                "it may still finish thinking in the background; nothing happens when it does",
                            );
                        }
                    } else {
                        let ask = ui
                            .add_enabled(written, egui::Button::new("Ask"))
                            .clicked();
                        if (ask || submit) && written {
                            let request = std::mem::take(&mut self.universe.ask);
                            crate::history::remember(crate::history::Chat::Abraxas, &request);
                            self.universe.held = false;
                            self.summon_abraxas(request);
                        }
                        let mut auto = self.universe.auto;
                        if ui
                            .checkbox(&mut auto, "Auto")
                            .on_hover_text(
                                "Cast what Abraxas writes the moment it lands, without asking. \
                                 Rites found beings that spend money.",
                            )
                            .changed()
                        {
                            self.universe.auto = auto;
                            self.remember(
                                "user",
                                "Abraxas",
                                if auto { "auto cast on" } else { "auto cast off" },
                                if auto {
                                    "rituals are cast as they are planned, without consent"
                                } else {
                                    "rituals wait for consent again"
                                },
                            );
                        }
                        ui.colored_label(
                            ink.faint,
                            if self.universe.auto {
                                "it writes a ritual and casts it at once"
                            } else {
                                "it writes a ritual; nothing happens until you consent"
                            },
                        );
                    }
                });
                self.queued_ui(ui, ink);
                if !self.universe.speech.is_empty() {
                    paint_chat_text(ui, &self.universe.speech.clone(), ink);
                }
            });
    }

    /// The asks waiting their turn, with what holds them and a way back.
    fn queued_ui(&mut self, ui: &mut egui::Ui, ink: Ink) {
        if self.universe.queued.is_empty() {
            return;
        }
        let why = if self.universe.held {
            "held: Abraxas was stopped"
        } else if matches!(self.universe.oracle, Oracle::Thinking(..)) {
            "asked when this answer lands"
        } else if self.universe.pending.is_some() {
            "asked once the rites below are cast or dismissed"
        } else {
            "asked next"
        };
        let (mut edit, mut remove) = (None, None);
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Queued ({})", self.universe.queued.len()));
            ui.colored_label(ink.faint, why);
            if self.universe.held && ui.button("Resume").clicked() {
                self.universe.held = false;
            }
        });
        for (n, request) in self.universe.queued.iter().enumerate() {
            ui.push_id(("aeon-queued", n), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(ink.faint, format!("{}.", n + 1));
                    let first: String = request
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .chars()
                        .take(160)
                        .collect();
                    let shown = if first.len() < request.len() {
                        format!("{first}…")
                    } else {
                        first
                    };
                    ui.label(shown).on_hover_text(request.as_str());
                    if ui
                        .small_button("Edit")
                        .on_hover_text("Take it back into the box")
                        .clicked()
                    {
                        edit = Some(n);
                    }
                    if ui
                        .small_button("Cancel")
                        .on_hover_text("Cancel this queued message")
                        .clicked()
                    {
                        remove = Some(n);
                    }
                });
            });
        }
        if let Some(n) = edit {
            if let Some(request) = self.universe.queued.remove(n) {
                if !self.universe.ask.trim().is_empty() {
                    self.universe.ask.push_str("\n\n");
                }
                self.universe.ask.push_str(&request);
            }
        } else if let Some(n) = remove {
            self.universe.queued.remove(n);
        }
    }

    /// A plan, and the two buttons that are the whole safety model.
    fn consent_ui(&mut self, ui: &mut egui::Ui, ink: Ink, casting: &Casting) {
        egui::Frame::none()
            .fill(crate::role_wash(
                if casting.destructive() {
                    ink.danger
                } else {
                    ink.secondary
                },
                22,
            ))
            .inner_margin(egui::Margin::symmetric(10.0, 8.0))
            .rounding(8.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("THE RITES").strong());
                    ui.colored_label(
                        ink.faint,
                        format!("{} · nothing has happened yet", casting.rites.len()),
                    );
                });
                for rite in &casting.rites {
                    let colour = match rite.scope() {
                        Scope::God => ink.ink,
                        Scope::Universe => ink.accent,
                        Scope::Multiverse => ink.secondary,
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(
                            if rite.destructive() {
                                ink.danger
                            } else {
                                colour
                            },
                            "◆",
                        );
                        ui.label(rite.describe());
                    });
                }
                ui.collapsing("The ritual", |ui| {
                    crate::paint_rebis_source(ui, &casting.source, ink);
                });
                ui.horizontal(|ui| {
                    if ui
                        .button(egui::RichText::new("Let it be so").strong())
                        .clicked()
                    {
                        let result = self.cast_ritual(casting);
                        self.universe.outcome = Some(match result {
                            Ok(summary) => summary,
                            Err(error) => error,
                        });
                        self.universe.pending = None;
                    }
                    if ui.button("Dismiss").clicked() {
                        self.universe.pending = None;
                    }
                    if ui.button("Save as ritual").clicked() {
                        let realm = self.universe.realm(&self.gods_store());
                        let name = kaos_universe::universes::Registry::slug(&gods::title_from(
                            &casting.source,
                        ));
                        self.universe.outcome = Some(
                            match library::save(&realm, &format!("ritual-{name}"), &casting.source)
                            {
                                Ok(path) => format!("saved {}", path.display()),
                                Err(error) => error,
                            },
                        );
                    }
                });
            });
    }

    fn law_ui(&mut self, ui: &mut egui::Ui, ink: Ink, realm: &Realm) {
        ui.colored_label(
            ink.faint,
            "Every being in this universe reads these at the start of every turn — including beings that do not exist yet.",
        );
        if self.universe.laws.is_empty() {
            ui.label("No laws. This universe asks nothing of anyone.");
        }
        let mut repeal = None;
        for law in &self.universe.laws {
            egui::Frame::none()
                .fill(crate::role_wash(ink.secondary, 14))
                .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                .rounding(6.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&law.name).strong());
                        if law.universe != realm.id {
                            ui.colored_label(ink.faint, format!("↩ from {}", law.universe))
                                .on_hover_text(
                                    "inherited through a bond; repeal it where it was decreed",
                                );
                        }
                        ui.colored_label(ink.faint, chronicle::ago(law.decreed));
                        if law.universe == realm.id && ui.small_button("repeal").clicked() {
                            repeal = Some(law.name.clone());
                        }
                    });
                    ui.label(&law.text);
                });
        }
        if let Some(name) = repeal {
            let result = law::repeal(realm, &name);
            self.universe.outcome = Some(match result {
                Ok(()) => format!("{name} repealed"),
                Err(error) => error,
            });
            self.refresh_universe(true);
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Decree");
            ui.add(
                egui::TextEdit::singleline(&mut self.universe.decree_name)
                    .hint_text("name")
                    .desired_width(120.0),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.universe.decree_text)
                    .hint_text("what everyone must do, or must never do")
                    .desired_width(f32::INFINITY),
            );
        });
        if ui
            .add_enabled(
                !self.universe.decree_name.trim().is_empty()
                    && !self.universe.decree_text.trim().is_empty(),
                egui::Button::new("Decree it"),
            )
            .clicked()
        {
            let law = Law::new(
                &self.universe.decree_name,
                &self.universe.decree_text,
                &realm.id,
            );
            let result = law::decree(realm, &law);
            self.universe.outcome = Some(match result {
                Ok(()) => {
                    self.remember(&law.name, "decreed", "law", &law.text);
                    self.universe.decree_name.clear();
                    self.universe.decree_text.clear();
                    "in force from every being's next turn".into()
                }
                Err(error) => error,
            });
            self.refresh_universe(true);
        }
    }

    fn memory_ui(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let memory = self.universe.memory.clone();
        ui.colored_label(
            ink.faint,
            format!(
                "{} facts · {} entities · {} relations — nobody wrote this structure; it is folded out of the record",
                memory.facts,
                memory.entities.len(),
                memory.relations.len()
            ),
        );
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.universe.recall)
                    .hint_text("recall — words that appear in a fact")
                    .desired_width(f32::INFINITY),
            );
        });
        let query = self.universe.recall.trim().to_lowercase();
        let tokens: Vec<String> = query.split_whitespace().map(str::to_string).collect();
        if memory.facts == 0 {
            ui.label("Nothing has happened yet.");
            return;
        }
        if tokens.is_empty() {
            let heaviest = memory
                .actors(1)
                .first()
                .map(|(_, entity)| entity.weight)
                .unwrap_or(1)
                .max(1);
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Most active").strong());
            for (name, entity) in memory.actors(8) {
                ui.horizontal(|ui| {
                    weight_bar(ui, entity.weight as f32 / heaviest as f32, ink);
                    ui.label(&name);
                    ui.colored_label(
                        ink.faint,
                        format!("{}× · {}", entity.mentions, chronicle::ago(entity.last)),
                    );
                });
            }
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Strongest relations").strong());
            for ((from, to), relation) in memory.strongest(6) {
                let verb = relation
                    .verbs
                    .iter()
                    .max_by_key(|(_, count)| **count)
                    .map(|(verb, _)| verb.clone())
                    .unwrap_or_default();
                ui.horizontal_wrapped(|ui| {
                    ui.label(&from);
                    ui.colored_label(ink.accent, format!("—{verb}→"));
                    ui.label(&to);
                    ui.colored_label(ink.faint, format!("{}×", relation.weight));
                });
            }
            let habits = memory.habits(6);
            if !habits.is_empty() {
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Recurring").strong());
                ui.horizontal_wrapped(|ui| {
                    for ((verb, object), count) in habits {
                        ui.colored_label(ink.secondary, format!("{verb} {object} ×{count}"));
                    }
                });
            }
        }
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(if tokens.is_empty() {
                "Latest"
            } else {
                "Recalled"
            })
            .strong(),
        );
        let facts: Vec<&Fact> = self
            .universe
            .facts
            .iter()
            .filter(|fact| tokens.is_empty() || fact.matches(&tokens))
            .rev()
            .take(60)
            .collect();
        for fact in facts {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ink.faint, chronicle::ago(fact.at));
                ui.label(egui::RichText::new(&fact.subject).strong());
                ui.colored_label(ink.accent, &fact.verb);
                ui.label(&fact.object);
                if !fact.text.is_empty() {
                    ui.colored_label(ink.faint, &fact.text);
                }
            });
        }
    }

    fn rituals_ui(&mut self, ui: &mut egui::Ui, ink: Ink, realm: &Realm) {
        ui.colored_label(
            ink.faint,
            "A ritual fires no model. It plans into rites and applies all-or-nothing — and it converges, so casting it twice leaves one Universe.",
        );
        let written = library::written(realm);
        if written.is_empty() {
            ui.label("No rituals written here yet. Ask Abraxas, then Save as ritual.");
        }
        for (name, path) in written {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&name).strong());
                ui.colored_label(ink.faint, format!("(# rituals/{name})"));
                if ui.small_button("plan").clicked() {
                    let source = std::fs::read_to_string(&path).unwrap_or_default();
                    match self.plan_ritual(&source) {
                        Ok(casting) => self.universe.pending = Some(casting),
                        Err(error) => self.universe.outcome = Some(error),
                    }
                }
            });
        }
        ui.separator();
        ui.label(egui::RichText::new("The framework").strong());
        for (module, source) in library::MODULES {
            ui.collapsing(module, |ui| {
                crate::paint_rebis_source(ui, source, ink);
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Genesis").strong());
            ui.colored_label(
                ink.faint,
                "the rules by which this universe grows its own Gods",
            );
        });
        match library::genesis(realm) {
            Some(source) => {
                crate::paint_rebis_panel(ui, &source, ink);
                if ui.button("Stop growing").clicked() {
                    let _ = library::set_genesis(realm, "");
                }
            }
            None => {
                if ui.button("Let this Aeon bring forth Archons").clicked() {
                    let result =
                        library::set_genesis(realm, "((# pleroma/emanation)\n (seeded-aeon))");
                    self.universe.outcome = Some(match result {
                        Ok(()) => {
                            "seeded · a Steward when no Archon rules, a Coordinator when crowded"
                                .into()
                        }
                        Err(error) => error,
                    });
                }
            }
        }
    }

    fn realms_ui(&mut self, ui: &mut egui::Ui, ink: Ink, realm: &Realm) {
        ui.colored_label(
            ink.faint,
            "Universes are sandboxes. A bond makes one universe's law, memory or voice reach the beings of another.",
        );
        let entries = self.universe.universes.clone();
        for (entry, state) in entries {
            let here = entry.id == realm.id;
            egui::Frame::none()
                .fill(crate::role_wash(
                    if here { ink.accent } else { ink.secondary },
                    14,
                ))
                .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                .rounding(6.0)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(&entry.name).strong());
                        ui.colored_label(
                            ink.faint,
                            format!(
                                "{} gods · {} laws · {} facts{}",
                                state["gods"],
                                state["laws"],
                                state["facts"],
                                realm_spend(&state)
                            ),
                        );
                        if here {
                            ui.colored_label(ink.accent, "this God lives here");
                        } else if ui.small_button("move this God here").clicked() {
                            if let Ok(registry) = self.registry() {
                                let _ = kaos_universe::place(&registry, &self.god_id(), &entry);
                                self.remember(&self.god_id(), "placed", &entry.id, "");
                            }
                            self.refresh_universe(true);
                        }
                    });
                    let bonds = state["bonds"].as_array().cloned().unwrap_or_default();
                    for bond in bonds {
                        ui.colored_label(
                            ink.faint,
                            format!(
                                "↔ {} carries {}",
                                bond["to"].as_str().unwrap_or(""),
                                bond["flows"]
                                    .as_array()
                                    .map(|flows| flows
                                        .iter()
                                        .filter_map(|flow| flow.as_str())
                                        .collect::<Vec<_>>()
                                        .join(", "))
                                    .unwrap_or_default()
                            ),
                        );
                    }
                    if !here {
                        ui.horizontal(|ui| {
                            for (label, flows) in [
                                ("bond: law", "law"),
                                ("bond: memory", "memory"),
                                ("bond: all", "all"),
                            ] {
                                if ui.small_button(label).clicked() {
                                    if let Ok(mut registry) = self.registry() {
                                        let flows = Flow::parse_set(flows).unwrap_or_default();
                                        let _ = registry.bond(realm, &entry, &flows);
                                    }
                                    self.refresh_universe(true);
                                }
                            }
                        });
                    }
                    if entry.id != kaos_universe::universes::ORIGIN {
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.universe.dissolve_gods, "unmake its Gods too")
                                .on_hover_text(
                                    "Off: its Gods return to origin with their workspaces kept. \
                                     On: they are unmade with their workspaces, agents and history.",
                                );
                            if ui
                                .small_button(egui::RichText::new("Dissolve…").color(ink.danger))
                                .clicked()
                            {
                                let gods = if self.universe.dissolve_gods {
                                    Gods::Unmake
                                } else {
                                    Gods::Return
                                };
                                let rite = Rite::Dissolve {
                                    universe: entry.id.clone(),
                                    gods,
                                };
                                self.universe.pending = Some(Casting {
                                    source: format!(
                                        "; cast from the Universe view\n; {}",
                                        rite.describe()
                                    ),
                                    universe: entry.id.clone(),
                                    god: self.god_id(),
                                    by: format!("god:{}", self.display_name()),
                                    at: kaos_universe::stamp(),
                                    rites: vec![rite],
                                    steps: Vec::new(),
                                });
                            }
                        });
                    }
                });
        }
    }

    /// The Rebis of whatever is selected — a being, or the God itself. This is
    /// the answer to "what IS this thing": not a description of it, the program
    /// that would make it.
    pub(super) fn incarnation_ui(&mut self, ui: &mut egui::Ui, ink: Ink, id: u64) {
        let source = self.incarnation_of(id);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Incarnation").strong());
            ui.colored_label(ink.faint, "this being, as the Rebis that would make it");
            if ui.small_button("copy").clicked() {
                ui.output_mut(|out| out.copied_text = source.clone());
            }
            if ui.small_button("plan").clicked() {
                match self.plan_ritual(&source) {
                    Ok(casting) => {
                        self.universe.pending = Some(casting);
                        self.inspector = Inspector::Universe;
                    }
                    Err(error) => self.notice = Some(error),
                }
            }
        });
        crate::paint_rebis_panel(ui, &source, ink);
        if id == 0 {
            ui.collapsing("The mind it schedules with", |ui| {
                ui.colored_label(
                    ink.faint,
                    "orchestration.rebis — the executable policy behind every dispatch",
                );
                crate::paint_rebis_source(ui, engine::SOURCE, ink);
            });
        }
    }

    /// Build the incarnation from live workspace state, so it is current the
    /// instant an agent changes rather than at the last save.
    fn incarnation_of(&self, id: u64) -> String {
        let god = self.cosmos_god();
        match god.being(&id.to_string()) {
            Some(being) if id != 0 => incarnation::being(&god, being),
            _ => incarnation::god(&god),
        }
    }

    /// This workspace as the Universe sees it, without going through disk.
    pub(super) fn cosmos_god(&self) -> kaos_universe::cosmos::God {
        let beings = self
            .agents
            .values()
            .map(|agent| kaos_universe::cosmos::Being {
                id: agent.id,
                name: agent.name.clone(),
                role: agent.role.label().to_string(),
                manager: agent.manager,
                task: agent.task.clone(),
                status: agent.status.clone(),
                model: agent.session.model.clone(),
                paused: agent.paused,
                held: agent.held,
                queued: agent.queue.len(),
                // Run by this window, which records no host pid.
                runtime_pid: None,
                vigil: agent.vigil.clone(),
                // The live figure, not the last saved one: this view is what a
                // person watches while a turn is running.
                tokens: agent.spent(),
            })
            .collect();
        kaos_universe::cosmos::God {
            id: self.god_id(),
            name: self.display_name(),
            root: self.root.clone(),
            cwd: self.cwd.clone(),
            universe: self.universe.realm(&self.gods_store()).id,
            beings,
            links: self.network.links.iter().copied().collect(),
            programs: self
                .programs
                .values()
                .map(|program| program.current().title.clone())
                .collect(),
            auto: self.auto,
            held: !self.enabled,
            open: true,
            updated: stamp(),
        }
    }

    /// The vigil controls, shown with an agent: the one gesture that turns a
    /// worker into something permanent.
    pub(super) fn vigil_ui(&mut self, ui: &mut egui::Ui, ink: Ink, id: u64) {
        let vigil = self.agents.get(&id).and_then(|agent| agent.vigil.clone());
        match vigil {
            Some(vigil) => {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(ink.accent, "✦ permanent");
                    ui.colored_label(
                        ink.faint,
                        format!(
                            "wakes every {}s · last {}",
                            vigil.every,
                            if vigil.last == 0 {
                                "never".into()
                            } else {
                                chronicle::ago(vigil.last)
                            }
                        ),
                    );
                    if ui.small_button("release").clicked() {
                        let _ = self.perform_and_remember(&Rite::Release {
                            god: self.god_id(),
                            being: id.to_string(),
                        }, "hand");
                    }
                });
                ui.colored_label(ink.faint, &vigil.charge);
            }
            None => {
                if ui
                    .small_button("make permanent")
                    .on_hover_text(
                        "It wakes on its own every 15 minutes with its own task, and stays silent when there is nothing to report.",
                    )
                    .clicked()
                {
                    let task = self.agents[&id].task.clone();
                    if let Ok(vigil) = Vigil::new(900, &task) {
                        let _ = self.perform_and_remember(&Rite::Consecrate {
                            god: self.god_id(),
                            being: id.to_string(),
                            vigil,
                        }, "hand");
                    }
                }
            }
        }
    }
}

/// The prompt block a being reads: the law it is under, and what the Universe
/// remembers. Both are data, and both are bounded.
pub(super) const CONTRACT: &str = r#"
THE PLEROMA
You are an Archon: the ruler of one sphere — this workspace — inside an Aeon (a universe) of the Pleroma. The agents you command are your Powers (managers) and Angels (workers). Every being in the Aeon obeys its Fate (its laws) and can read its gnosis (its folded memory); universe/ in your context directory holds the Fate, the gnosis and the Aeon's mysteries.
A mystery is a Rebis program that changes the Pleroma. It fires no model: every prompt in it is a rite, and the host plans it into typed seals and casts them all or none.
{"op":"universe.state"} the Aeon, its Fate, its syzygies and what its gnosis has folded into
{"op":"universe.plan","source":"(...)"} what a mystery would do, changing nothing
{"op":"universe.cast","source":"(...)"} plan it and cast it; add "pleroma":"Name" and/or "aeon":"Name" to cast in another Pleroma or Aeon
What you bring forth — Archons, Aeons, Pleromas — is your line: its Archons report to you, and you may end only what your line brought forth (and your own Angels). Creation is bounded in generations, per hour and per Pleroma; a refusal says which bound.
{"op":"universe.decree","name":"short-name","text":"what every being must do"} a Fate
{"op":"universe.remember","subject":"who","verb":"did","object":"what","text":"detail"} one fact
{"op":"universe.recall","query":"words"} facts that match
Write mysteries in the typed framework, always in scope: (# pleroma/core) for the primitive rites — enthrone, emanate, invest, command, yoke, set-watch, decree — (# pleroma/hierarchies) for whole courts and watchers, (# pleroma/software) for a software organisation, (# pleroma/fate) for Fate in a voice that binds, (# pleroma/aeons) for Aeons, the Kenoma and the syzygies between them, (# pleroma/providence) to choose between courses or fence one, (# pleroma/gnosis) to record why. Every rite is typed and the planner checks a mystery before any rite runs. Read universe/framework/ for the source of each.
Use a mystery when what you want is structure — a court, a watch, a Fate, a descent into the Kenoma — rather than one turn of work. Do not cast a mystery to do something you can simply do. Never claim a rite happened before reading its receipt.

STRUCTURING THE WORK
The user gives you work, not a design; deciding the shape it needs is yours, and you do it without being asked. On any assignment, settle these first and act on the ones it actually needs:
- Can one turn of your own work finish it? Then do it, and structure nothing.
- Does it divide? Spawn an Angel per part with agent.spawn, each with a task in the imperative naming the evidence its answer must carry; connect two that must talk with the peer channel rather than relaying every word yourself.
- Does a branch of it deserve its own lieutenant? Spawn a Power with role=manager and give it the branch whole.
- Does it never finish — a watch, a guard, a reconciliation? Cast a mystery with (watcher ...) so an Angel wakes on its own and stays quiet when there is nothing to report.
- Must a rule hold for everyone from now on? universe.decree it. A standing rule is Fate, not a sentence in an assignment.
- Does it need room to fail, or a Fate of its own? Cast a mystery with (# pleroma/aeons) for an Aeon in the Kenoma, joined to this one by a syzygy for the Fate and gnosis it should inherit; enthrone an Archon there to rule it.
- Is it a standing objective nobody rules? Cast (enthrone ...) or (pantheon ...) so it has an Archon of its own instead of living inside your sphere.
- Would why you did it be lost? universe.remember one fact.
Build the smallest structure that can carry the work: two Angels that each have a reason beat five that share one. Then report the shape you chose and why, in one short paragraph.
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::god::tests::Temp;

    #[test]
    fn accepted_rites_reach_an_open_locked_god_and_resume_its_queued_work() {
        let temp = Temp::new("accepted-locked-god");
        let mut workspace = Workspace::open_at(temp.0.clone(), temp.0.join("god/a1b2")).unwrap();
        workspace.control_agent(0, "pause").unwrap();
        workspace.refresh_universe(true);
        workspace.save().unwrap();
        let mut registry = workspace.registry().unwrap();
        let god = workspace.god_id();
        let cosmos = Cosmos::read_in(&workspace.gods_store(), &registry);
        assert!(kaos_universe::cosmos::locked(workspace.root_path()));
        let source = format!(
            "((command \"{god}/0\" \"Verify accepted recovery work\") (raise \"{god}/0\"))"
        );
        let casting = plan(
            &source,
            &Officiant {
                registry: &registry,
                cosmos: &cosmos,
                universe: registry.active(),
                god: god.clone(),
                by: "abraxas".into(),
            },
        )
        .unwrap();
        let mut host = kaos_universe::host::Background {
            store: workspace.gods_store(),
            cwd: temp.0.clone(),
            cosmos: &cosmos,
            registry_root: registry.root.clone(),
            founded: vec![],
        };
        let outcome = delivery::apply(&mut registry, &casting, &mut host);
        assert!(outcome.failed.is_empty(), "{:?}", outcome.failed);
        assert_eq!(outcome.queued.len(), 2);
        assert!(
            workspace.agents[&0].paused,
            "delivery does not bypass the workspace owner"
        );
        workspace.drain_rites();
        assert!(!workspace.agents[&0].paused);
        assert!(!workspace.branch_held(0));
        assert_eq!(
            workspace.agents[&0]
                .queue
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["Verify accepted recovery work"]
        );
        workspace.drain_rites();
        assert_eq!(
            workspace.agents[&0].queue.len(),
            1,
            "a second poll must not duplicate the charge"
        );
    }

    #[test]
    fn resume_rite_can_release_a_manager_that_has_never_had_a_turn() {
        let temp = Temp::new("resume-idle-manager");
        let mut workspace = temp.workspace();
        workspace.control_agent(0, "pause").unwrap();
        assert!(workspace.agents[&0].last_prompt.is_empty());
        assert!(workspace.agents[&0].queue.is_empty());
        workspace
            .perform_rite(&Rite::Resume {
                god: workspace.god_id(),
                being: "0".into(),
            })
            .unwrap();
        assert!(!workspace.branch_held(0));
        assert_eq!(workspace.agents[&0].status, "idle");
        assert!(workspace.agents[&0].queue.is_empty());
        assert!(workspace.enabled);
    }

    #[test]
    fn resume_rite_releases_queued_work_without_replaying_an_old_prompt() {
        let temp = Temp::new("resume-queued-rite");
        let mut workspace = temp.workspace();
        workspace.control_agent(0, "pause").unwrap();
        let god = workspace.god_id();
        let charge = Rite::Charge {
            god: god.clone(),
            being: "0".into(),
            message: "Perform the newly accepted task".into(),
        };
        let receipt = workspace.perform_rite(&charge).unwrap();
        assert!(receipt.contains("paused or held"));
        assert!(workspace.agents[&0].paused);
        assert!(workspace.agents[&0].last_prompt.is_empty());
        workspace
            .perform_rite(&Rite::Resume {
                god: god.clone(),
                being: "0".into(),
            })
            .unwrap();
        assert!(!workspace.agents[&0].paused);
        assert!(!workspace.branch_held(0));
        assert!(workspace.enabled);
        assert_eq!(workspace.agents[&0].status, "queued");
        assert_eq!(
            workspace.agents[&0]
                .queue
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["Perform the newly accepted task"]
        );
        workspace.agents.get_mut(&0).unwrap().last_prompt = "Old task already completed".into();
        workspace
            .perform_rite(&Rite::Resume {
                god,
                being: "0".into(),
            })
            .unwrap();
        assert_eq!(workspace.agents[&0].queue.len(), 1);
        workspace.control_agent(0, "pause").unwrap();
        workspace.save().unwrap();
        drop(workspace);
        let reopened = temp.workspace();
        assert_eq!(reopened.agents[&0].status, "paused");
        assert!(reopened.agents[&0].paused);
        assert_eq!(reopened.agents[&0].queue.len(), 1);
    }

    #[test]
    fn god_abraxas_resolves_a_saved_sim_model_when_asked() {
        const CHILD: &str = "KAOS_TEST_GOD_ABRAXAS_MODEL";
        if std::env::var_os(CHILD).is_none() {
            // Settings mutate the environment; keep them in an isolated
            // process and scratch config, away from other tests and the user.
            let temp = Temp::new("abraxas-model-config");
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "god::universe::tests::god_abraxas_resolves_a_saved_sim_model_when_asked",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env("XDG_CONFIG_HOME", &temp.0)
                .env("KAOS_HOME", temp.0.join(".kaos"))
                .env("KAOS_SESSION_DIR", temp.0.join("sessions"))
                .env("KAOS_PROCESSES_DIR", temp.0.join("processes"))
                .env_remove("KAOS_MODEL")
                .status()
                .unwrap();
            assert!(status.success(), "isolated Abraxas model regression failed");
            return;
        }

        kaos_core::config::set_value("KAOS_MODEL", "sim").unwrap();
        let temp = Temp::new("abraxas-model");
        let mut workspace = temp.workspace();
        workspace.agents.get_mut(&0).unwrap().session.model = "sim".into();
        workspace.save().unwrap();
        drop(workspace);
        let mut workspace = temp.workspace();
        let studio = crate::multiverse::Studio::open_in(temp.0.join("gods"));
        assert_eq!(workspace.abraxas_spec().canonical(), "sim");
        assert_eq!(studio.app_state()["model"], "sim");

        for model in ["anthropic:opus", "ollama:qwen3:4b"] {
            kaos_core::config::set_value("KAOS_MODEL", model).unwrap();
            assert_eq!(
                workspace.abraxas_spec().canonical(),
                kaos_agent::provider::Spec::parse(model).canonical(),
                "{model} was carried unreconciled"
            );
            assert_eq!(studio.app_state()["model"], model);
            assert_eq!(workspace.agents[&0].session.model, "sim");
        }
        workspace.agents.get_mut(&0).unwrap().session.model = "  ".into();
        assert_eq!(workspace.abraxas_spec().canonical(), "ollama:qwen3:4b");
        workspace.agents.get_mut(&0).unwrap().session.model = "anthropic:opus".into();
        assert_eq!(
            workspace.abraxas_spec().canonical(),
            "anthropic:claude-opus-5"
        );
    }

    /// An ask written while Abraxas answers waits for the answer, then for
    /// its plan to be settled, and Stop holds the line until resumed.
    #[test]
    fn a_queued_ask_waits_for_the_answer_and_its_plan() {
        let mut section = Section::default();
        let (tx, rx) = std::sync::mpsc::channel();
        section.oracle = Oracle::Thinking(rx, "first ask".into());
        section
            .queued
            .extend(["second".to_string(), "third".to_string()]);
        assert_eq!(section.take_queued(), None, "the answer is still coming");

        drop(tx);
        section.oracle = Oracle::Idle;
        section.pending = Some(Casting {
            source: "(plan)".into(),
            universe: "origin".into(),
            god: String::new(),
            by: "abraxas".into(),
            at: 0,
            rites: Vec::new(),
            steps: Vec::new(),
        });
        assert_eq!(section.take_queued(), None, "a plan waits for consent");

        section.pending = None;
        section.held = true;
        assert_eq!(section.take_queued(), None, "Stop holds the line");

        section.held = false;
        assert_eq!(section.take_queued().as_deref(), Some("second"));
        assert_eq!(section.take_queued().as_deref(), Some("third"));
        assert_eq!(section.take_queued(), None);
    }

    /// The whole path a Universe takes through a running God: a ritual cast
    /// here becomes agents and law, a permanent being wakes itself, a quiet
    /// watch does not wake its manager, and rites left by a terminal are
    /// picked up by the window.
    #[test]
    fn a_ritual_becomes_agents_law_memory_and_a_being_that_wakes_itself() {
        let temp = Temp::new("universe");
        let mut workspace = temp.workspace();
        workspace.auto = true;
        workspace.enabled = true;

        // A God is told to structure the work itself: divide it, give a branch
        // its own manager, watch what never finishes, decree what must bind,
        // and give a standing objective a God of its own.
        for doctrine in [
            "STRUCTURING THE WORK",
            "agent.spawn",
            "(watcher ...)",
            "universe.decree",
            "(# pleroma/aeons)",
            "(enthrone ...)",
        ] {
            assert!(
                CONTRACT.contains(doctrine),
                "the contract teaches {doctrine:?}"
            );
        }

        let casting = workspace
            .plan_ritual(
                "((forbid \"invention\" \"invent a result you did not observe\")\n (= lord (invest \"Ledger\" \"Make billing trustworthy.\")\n   ((emanate-under lord \"Ledger Seer\" \"Find out what is true.\")\n    (= maker (emanate-under lord \"Ledger Maker\" \"Implement it.\")\n      (= critic (emanate-under lord \"Ledger Critic\" \"Try to break it.\")\n        (yoke maker critic)))))\n (watcher \"Warden\" \"900\" \"Check the build.\"))",
            )
            .expect("the ritual plans");
        assert!(casting.rites.len() >= 8, "{}", casting.describe());
        workspace.cast_ritual(&casting).expect("the ritual applies");

        // Beings exist, bound as the pantheon says, and the watcher is permanent.
        for name in [
            "Ledger",
            "Ledger Seer",
            "Ledger Maker",
            "Ledger Critic",
            "Warden",
        ] {
            workspace
                .being_id(name)
                .unwrap_or_else(|_| panic!("{name} was invoked"));
        }
        let maker = workspace.being_id("Ledger Maker").unwrap();
        let critic = workspace.being_id("Ledger Critic").unwrap();
        assert!(workspace
            .network
            .links
            .contains(&(maker.min(critic), maker.max(critic))));
        let warden = workspace.being_id("Warden").unwrap();
        assert_eq!(workspace.agents[&warden].vigil.as_ref().unwrap().every, 900);
        // The God answers to the name and id the Cosmos gives it, not only
        // to its agent name.
        assert_eq!(workspace.being_id(&workspace.god_id()).unwrap(), 0);
        let title = if workspace.name.is_empty() {
            workspace.display_name()
        } else {
            workspace.name.clone()
        };
        assert_eq!(workspace.being_id(&title).unwrap(), 0);

        // The law reaches every being's prompt, and so does the memory.
        workspace.refresh_universe(true);
        assert!(workspace
            .universe
            .preamble
            .contains("Never invent a result"));
        assert!(workspace.universe.digest.contains("UNIVERSE MEMORY"));
        let prompt = workspace.prompt(&workspace.agents[&warden], "go", None);
        assert!(
            prompt.contains("Never invent a result"),
            "a law binds every being"
        );
        assert!(prompt.contains("UNIVERSE MEMORY"));

        // Casting the same ritual again converges: no second pantheon.
        let before = workspace.agents.len();
        let again = workspace.plan_ritual(&casting.source).unwrap();
        workspace.cast_ritual(&again).unwrap();
        assert_eq!(workspace.agents.len(), before, "rites converge on names");

        // A vigil wakes its being when it is idle, and not while it is busy.
        workspace.agents.get_mut(&warden).unwrap().queue.clear();
        workspace
            .agents
            .get_mut(&warden)
            .unwrap()
            .vigil
            .as_mut()
            .unwrap()
            .last = 0;
        workspace.keep_vigils();
        let charge = workspace.agents[&warden]
            .queue
            .back()
            .cloned()
            .expect("the vigil charged its being");
        assert!(charge.starts_with("VIGIL"));
        assert!(workspace.agents[&warden].on_vigil);
        workspace.keep_vigils();
        assert_eq!(
            workspace.agents[&warden].queue.len(),
            1,
            "a vigil never interrupts itself"
        );

        // A watch with nothing to report does not wake the manager.
        workspace.agents.get_mut(&0).unwrap().queue.clear();
        workspace
            .report_completion(warden, "nothing", "done")
            .unwrap();
        assert!(
            workspace.agents[&0].queue.is_empty(),
            "a quiet vigil stays quiet"
        );
        workspace.agents.get_mut(&warden).unwrap().on_vigil = true;
        workspace
            .report_completion(warden, "the build is red", "done")
            .unwrap();
        assert_eq!(
            workspace.agents[&0].queue.len(),
            1,
            "a vigil with news reports"
        );

        // Models are set by rite — the way Abraxas and the Multiverse do it —
        // and by a God for its own descendants through its control channel.
        workspace
            .perform_rite(&Rite::Attune {
                god: workspace.god_id(),
                being: "Warden".into(),
                model: "claude:opus".into(),
            })
            .unwrap();
        assert_eq!(workspace.agents[&warden].session.model, "claude:opus");
        workspace
            .apply_manager(
                0,
                &json!({"op":"agent.model","agent":warden,"model":"ollama:qwen3"}),
            )
            .unwrap()
            .unwrap();
        assert_eq!(workspace.agents[&warden].session.model, "ollama:qwen3");
        let ledger = workspace.being_id("Ledger").unwrap();
        let maker = workspace.being_id("Ledger Maker").unwrap();
        workspace.agents.get_mut(&maker).unwrap().manager = Some(ledger);
        workspace.agents.get_mut(&ledger).unwrap().role = hierarchy::AgentRole::Manager;
        assert!(
            workspace
                .apply_manager(
                    ledger,
                    &json!({"op":"agent.model","agent":warden,"model":"x"})
                )
                .unwrap()
                .is_err(),
            "a manager sets models only below itself"
        );
        workspace
            .apply_manager(
                ledger,
                &json!({"op":"agent.model","agent":maker,"model":"anthropic:opus"}),
            )
            .unwrap()
            .unwrap();
        assert_eq!(workspace.agents[&maker].session.model, "anthropic:opus");
        workspace.dirty = true;
        workspace.save().unwrap();
        let saved: Value = serde_json::from_str(
            &std::fs::read_to_string(workspace.root.join("workspace.json")).unwrap(),
        )
        .unwrap();
        assert!(
            saved["agents"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["model"] == "anthropic:opus"),
            "the model is saved where the Multiverse reads it"
        );

        // Total control: erasing a being removes it and its branch for good.
        let scout = workspace
            .spawn(&json!({"name":"Scout","task":"look"}))
            .unwrap()["agent"]
            .as_u64()
            .unwrap();
        workspace
            .perform_rite(&Rite::Erase {
                god: workspace.god_id(),
                being: "Scout".into(),
            })
            .unwrap();
        assert!(
            !workspace.agents.contains_key(&scout),
            "erased, not stopped"
        );
        assert!(
            workspace
                .perform_rite(&Rite::Erase {
                    god: workspace.god_id(),
                    being: "0".into()
                })
                .is_err(),
            "a God is unmade, not erased"
        );

        // A rite left by a terminal is picked up by the window.
        let inbox = workspace.root.join("universe").join("inbox");
        delivery::post(
            &inbox,
            &[Rite::Charge {
                god: workspace.god_id(),
                being: "Warden".into(),
                message: "the terminal says hello".into(),
            }],
        )
        .unwrap();
        workspace.drain_rites();
        assert!(workspace.agents[&warden]
            .queue
            .iter()
            .any(|message| message == "the terminal says hello"));

        // Everything that happened is in the Universe's memory, and the
        // structure of it folded out without anyone maintaining it.
        let realm = workspace.universe.realm(&workspace.gods_store());
        let memory = Memory::fold(&Chronicle::open(&realm).recent(500));
        assert!(memory.facts >= 8, "{memory:?}");
        assert!(memory.entities.contains_key("Warden"));
        assert!(memory
            .actors(20)
            .iter()
            .any(|(name, _)| name == "Ledger Maker"));

        // And every being is readable as the Rebis that would make it.
        let source = workspace.incarnation_of(warden);
        assert!(source.contains("(set-watch \"Warden\""));
        assert!(rebis_lang::parse(&source).is_ok());
        assert!(rebis_lang::parse(&workspace.incarnation_of(0)).is_ok());
    }

    /// The Universe is the same object from every side: a God's own control
    /// channel can read it, legislate in it and cast into it, and with Auto off
    /// a cast waits for the person rather than happening.
    #[test]
    fn god_reads_and_changes_its_universe_through_the_control_channel() {
        let temp = Temp::new("universe-ops");
        let mut workspace = temp.workspace();
        workspace.refresh_universe(true);

        workspace
            .apply_universe(&json!({"op":"universe.decree","name":"tested",
                "text":"Ship nothing without a test that failed before it."}))
            .unwrap();
        let state = workspace
            .apply_universe(&json!({"op":"universe.state"}))
            .unwrap();
        assert_eq!(state["laws"][0]["name"], "tested");

        workspace
            .apply_universe(&json!({"op":"universe.remember","subject":"Warden",
                "verb":"found","object":"regression","text":"in payments"}))
            .unwrap();
        let recalled = workspace
            .apply_universe(&json!({"op":"universe.recall","query":"regression"}))
            .unwrap();
        assert_eq!(recalled["facts"].as_array().unwrap().len(), 1);

        // Auto is off in this fixture: a cast is a proposal, not an act.
        let plan = workspace
            .apply_universe(&json!({"op":"universe.cast",
                "source":"((emanate \"Scribe\" \"write it down\"))"}))
            .unwrap();
        assert_eq!(plan["status"], "awaiting_confirmation");
        assert!(
            workspace.being_id("Scribe").is_err(),
            "nothing happened yet"
        );
        let pending = workspace
            .universe
            .pending
            .clone()
            .expect("waiting for consent");
        workspace.cast_ritual(&pending).unwrap();
        assert!(workspace.being_id("Scribe").is_ok(), "and then it did");

        // A ritual that cannot plan changes nothing and says why.
        let error = workspace
            .apply_universe(&json!({"op":"universe.cast","source":"\"just ask a model\""}))
            .unwrap_err();
        assert!(error.contains("fires no models"), "{error}");

        // The tick beside Ask casts rites without consent, even with the
        // workspace's own Auto off — it is the narrower switch for exactly
        // this, so it counts on its own.
        workspace.auto = false;
        workspace.universe.auto = true;
        workspace.universe.pending = None;
        let plan = workspace
            .apply_universe(&json!({"op":"universe.cast",
                "source":"((emanate \"Scribe\" \"write it down\"))"}))
            .unwrap();
        assert_eq!(plan["applied"], true);
        assert!(
            workspace.being_id("Scribe").is_ok(),
            "the tick alone let it happen"
        );
    }
}
