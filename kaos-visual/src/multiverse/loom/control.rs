//! Control: one act over many bodies.
//!
//! A DAW acts on a selection of tracks as readily as on one; so does the
//! Loom. Whatever is picked (Ctrl- and Shift-click anywhere a body is drawn)
//! — or, with nothing picked, the one selected — is what the Selection menu,
//! the palette and the right-click on a picked body act on: freeze, thaw,
//! hasten, slow or restore every clock; hold or release, Auto on or off;
//! retry the failed, resume the held; charge or attune them all with one
//! message or one model; stop them; banish them.
//!
//! Every batch is the real verbs, sent the way each part of the system takes
//! them. What has an exact inverse (a clock, a hold, Auto, a pause) goes out
//! at once through [`Studio::issue`] as one [`Command::Batch`], so Ctrl+Z
//! takes the whole of it back. Everything else asks first with one card —
//! [`Ask::Batch`] — grouped per Aeon, the targets the framework would refuse
//! listed beside the reason, and a destructive batch confirmed only by
//! typing how many it destroys. How far a batch must ask is its [`Cover`],
//! derived from the rites themselves, so a new rite cannot slip past it.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use eframe::egui;
use egui::RichText;
use kaos_universe::rite::Rite;
use kaos_universe::simulation::Key;
use kaos_universe::time::{Change, Rate, Window};

use super::command::{AgentAct, Command};
use super::{counted, Cell};
use crate::multiverse::{Ask, Studio};
use crate::theme::Ink;

/// How far an act must ask before it is done, from least to most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Cover {
    /// Done at once: nothing is lost, and nothing to take back.
    Open,
    /// Done at once, and Ctrl+Z takes it back exactly.
    Undoable,
    /// Asks first: it ends, drops or replaces something.
    Confirm,
    /// Asks first, and only a typed count confirms it: it destroys work.
    Destructive,
}

impl Cover {
    /// What a rite asks of a person. Exhaustive on purpose: a new rite must
    /// be placed here before it compiles.
    pub(crate) fn of(rite: &Rite) -> Self {
        match rite {
            Rite::Banish { .. }
            | Rite::Erase { .. }
            | Rite::Unmake { .. }
            | Rite::Forget { .. }
            | Rite::Dissolve { .. } => Self::Destructive,
            Rite::Tempo {
                change: Change::Leap(_),
                ..
            } => Self::Confirm,
            Rite::Tempo { .. } => Self::Undoable,
            Rite::DropQueue { .. }
            | Rite::RetireQueue { .. }
            | Rite::Release { .. }
            | Rite::Repeal { .. }
            | Rite::Withhold { .. }
            | Rite::Unbond { .. }
            | Rite::Place { .. }
            | Rite::Wake { .. }
            | Rite::Decree { .. } => Self::Confirm,
            // Stewardship changes who tends the whole Pleroma.
            Rite::Remember { verb, .. } if verb == kaos_universe::steward::VERB => Self::Confirm,
            Rite::Remember { .. }
            | Rite::Invoke { .. }
            | Rite::Charge { .. }
            | Rite::Prioritize { .. }
            | Rite::Sequence { .. }
            | Rite::PushQueue { .. }
            | Rite::RemakeQueue { .. }
            | Rite::Bind { .. }
            | Rite::Consecrate { .. }
            | Rite::Resume { .. }
            | Rite::Attune { .. }
            | Rite::Inscribe { .. }
            | Rite::Found { .. }
            | Rite::Grant { .. }
            | Rite::Proclaim { .. }
            | Rite::Create { .. }
            | Rite::Pleroma { .. }
            | Rite::Bond { .. }
            | Rite::Plane { .. }
            | Rite::InPlane { .. }
            | Rite::Breathe
            | Rite::Demiurge
            | Rite::AbraxasEvery { .. }
            | Rite::AbraxasWatch { .. } => Self::Open,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Open => "applies at once",
            Self::Undoable => "applies at once; Ctrl+Z takes it back",
            Self::Confirm => "asks first; it cannot be undone",
            Self::Destructive => "destroys work; it cannot be undone",
        }
    }
}

/// What a batch card needs typed before it can go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Input {
    Nothing,
    /// One message, sent to every target as its charge.
    Message,
    /// One model, attuned to every target.
    Model,
    /// The words a queued item must hold to be retired.
    Needle,
}

/// One verb the Selection menu has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verb {
    Freeze,
    Thaw,
    Faster,
    Slower,
    Restore,
    Hold,
    Release,
    AutoOn,
    AutoOff,
    Retry,
    Resume,
    Charge,
    Attune,
    Stop,
    Banish,
}

impl Verb {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 15] = [
        Self::Freeze,
        Self::Thaw,
        Self::Faster,
        Self::Slower,
        Self::Restore,
        Self::Hold,
        Self::Release,
        Self::AutoOn,
        Self::AutoOff,
        Self::Retry,
        Self::Resume,
        Self::Charge,
        Self::Attune,
        Self::Stop,
        Self::Banish,
    ];

    /// Its menu name, the same wherever it is listed.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Freeze => "Freeze the picked",
            Self::Thaw => "Thaw the picked",
            Self::Faster => "Hasten the picked",
            Self::Slower => "Slow the picked",
            Self::Restore => "Restore the picked clocks",
            Self::Hold => "Hold the picked",
            Self::Release => "Release the picked",
            Self::AutoOn => "Auto on for the picked",
            Self::AutoOff => "Auto off for the picked",
            Self::Retry => "Retry the picked failed",
            Self::Resume => "Resume the picked held",
            Self::Charge => "Charge all…",
            Self::Attune => "Attune all…",
            Self::Stop => "Stop the picked…",
            Self::Banish => "Banish the picked…",
        }
    }

    /// The word that leads its dynamic name: "Freeze 4 picked".
    fn lead(self) -> &'static str {
        match self {
            Self::Freeze => "Freeze",
            Self::Thaw => "Thaw",
            Self::Faster => "Hasten",
            Self::Slower => "Slow",
            Self::Restore => "Restore",
            Self::Hold => "Hold",
            Self::Release => "Release",
            Self::AutoOn => "Auto on:",
            Self::AutoOff => "Auto off:",
            Self::Retry => "Retry failed in",
            Self::Resume => "Resume held in",
            Self::Charge => "Charge",
            Self::Attune => "Attune",
            Self::Stop => "Stop",
            Self::Banish => "Banish",
        }
    }

    pub(crate) fn about(self) -> &'static str {
        match self {
            Self::Freeze => "Stand every picked clock still — no watch counts, charges wait. Ctrl+Z thaws them all",
            Self::Thaw => "Let every picked frozen clock run again",
            Self::Faster => "Every picked clock to the next power of two up, as far as your reach allows",
            Self::Slower => "Every picked clock to the next power of two down, as far as your reach allows",
            Self::Restore => "Thaw every picked clock and run it at its parent's pace",
            Self::Hold => "Hold the picked Archons' new work and pause the picked Angels. Ctrl+Z releases them",
            Self::Release => "Release the picked Archons and resume the picked Angels",
            Self::AutoOn => "The picked Archons coordinate on their own",
            Self::AutoOff => "The picked Archons ask before they coordinate",
            Self::Retry => "Every failed Angel in the picked bodies runs its last turn again",
            Self::Resume => "Every held Angel in the picked bodies goes on",
            Self::Charge => "One message, sent as a charge to every picked Angel (an Archon's goes to its lead)",
            Self::Attune => "One model for every picked Angel or Archon, from its next turn",
            Self::Stop => "Stop the picked Angels' turns and every agent of the picked Archons (asks first)",
            Self::Banish => "Stop every picked Angel and its branch for good (asks, and wants the count typed)",
        }
    }
}

/// A batch as built over the targets: the commands that go at once, or the
/// rites and orders that ask first, and what was left out and why.
#[derive(Debug, Default)]
pub(crate) struct Built {
    pub(crate) commands: Vec<Command>,
    pub(crate) rites: Vec<(String, Rite)>,
    pub(crate) orders: Vec<(String, PathBuf, String, crate::god::Order)>,
    /// (what, why) for every target the batch leaves out.
    pub(crate) refused: Vec<(String, String)>,
}

impl Built {
    fn is_empty(&self) -> bool {
        self.commands.is_empty() && self.rites.is_empty() && self.orders.is_empty()
    }

    fn refuse(&mut self, what: impl Into<String>, why: impl Into<String>) {
        self.refused.push((what.into(), why.into()));
    }
}

/// A window's bound in words: "may set ×1/8–×8, leap 21h".
pub(crate) fn window_words(window: &Window) -> String {
    if !window.open() {
        return "may bend nothing at this depth".into();
    }
    format!(
        "may set ×1/{}–×{}, leap {}",
        window.fastest,
        window.fastest,
        kaos_universe::time::span(window.horizon)
    )
}

/// The steward of the open Pleroma, read off the window.
#[derive(Default)]
pub(crate) struct Control {
    pub(crate) steward: Option<String>,
    steward_job: Option<Receiver<Option<String>>>,
    steward_at: Option<Instant>,
    steward_for: String,
    pinned: bool,
}

/// How often the steward is read again while the Lineage shelf is open.
const STEWARD_EVERY: Duration = Duration::from_secs(5);

impl Control {
    /// Read the steward on a thread when due: the catalogue is a file.
    pub(crate) fn follow(
        &mut self,
        root: &std::path::Path,
        open: &str,
        wake: Option<&egui::Context>,
    ) {
        if self.pinned {
            return;
        }
        if let Some(job) = &self.steward_job {
            if let Ok(steward) = job.try_recv() {
                self.steward = steward;
                self.steward_job = None;
            }
        }
        if self.steward_for != open {
            self.steward_for = open.to_string();
            self.steward = None;
            self.steward_at = None;
            self.steward_job = None;
        }
        let due = self
            .steward_at
            .is_none_or(|at| at.elapsed() >= STEWARD_EVERY);
        if due && self.steward_job.is_none() {
            self.steward_at = Some(Instant::now());
            let root = root.to_path_buf();
            let wake = wake.cloned();
            let (send, receive) = channel();
            std::thread::spawn(move || {
                let steward = kaos_universe::multiverse::Catalog::around(&root)
                    .ok()
                    .and_then(|(catalog, multiverse)| {
                        kaos_universe::steward::of(&catalog, &multiverse)
                    });
                let _ = send.send(steward);
                if let Some(wake) = wake {
                    wake.request_repaint();
                }
            });
            self.steward_job = Some(receive);
        }
    }

    /// Who reads as steward, for a test or a shot: nothing is read after.
    #[cfg(test)]
    pub(crate) fn pin(&mut self, steward: Option<String>) {
        self.pinned = true;
        self.steward = steward;
    }

    /// Note a steward just named, before the catalogue is read again.
    pub(crate) fn named(&mut self, god: &str) {
        self.steward = Some(god.to_string());
        self.steward_at = Some(Instant::now());
    }
}

/// The Selection menu's verbs as a right-click menu on a picked body: each
/// named for what it acts on, and faint with the reason when it cannot.
/// Returns the verb chosen; the caller runs it once the Studio is free.
pub(crate) fn batch_items(ui: &mut egui::Ui, s: &Studio) -> Option<Verb> {
    let mut chosen = None;
    if let Some(summary) = s.loom_picked_summary() {
        ui.label(RichText::new(summary).strong());
    }
    let groups: [&[Verb]; 4] = [
        &[
            Verb::Freeze,
            Verb::Thaw,
            Verb::Faster,
            Verb::Slower,
            Verb::Restore,
        ],
        &[Verb::Hold, Verb::Release, Verb::AutoOn, Verb::AutoOff],
        &[Verb::Retry, Verb::Resume, Verb::Charge, Verb::Attune],
        &[Verb::Stop, Verb::Banish],
    ];
    for (n, group) in groups.iter().enumerate() {
        if n > 0 {
            ui.separator();
        }
        for verb in *group {
            let ready = s.loom_batch_ready(*verb);
            let response =
                ui.add_enabled(ready.is_ok(), egui::Button::new(s.loom_batch_shown(*verb)));
            let response = match &ready {
                Ok(()) => response.on_hover_text(verb.about()),
                Err(why) => response.on_disabled_hover_text(why),
            };
            if response.clicked() {
                chosen = Some(*verb);
                ui.close_menu();
            }
        }
    }
    chosen
}

impl Studio {
    /// What a batch acts on: the picked bodies, or the one selected.
    pub(crate) fn loom_targets(&self) -> Vec<Key> {
        if !self.loom.picked.is_empty() {
            return self.loom.picked.iter().cloned().collect();
        }
        self.selected
            .iter()
            .filter(|key| self.loom.model.holds(key))
            .cloned()
            .collect()
    }

    /// The picked bodies, counted by kind: "4 Archons, 2 Angels picked".
    /// `None` while nothing is picked.
    pub(crate) fn loom_picked_summary(&self) -> Option<String> {
        if self.loom.picked.is_empty() {
            return None;
        }
        let (mut aeons, mut archons, mut angels) = (0, 0, 0);
        for key in &self.loom.picked {
            match key {
                Key::Universe(_) => aeons += 1,
                Key::God(_) => archons += 1,
                Key::Being(..) => angels += 1,
                Key::Law(..) => {}
            }
        }
        let parts: Vec<String> = [
            (aeons, "Aeon", "Aeons"),
            (archons, "Archon", "Archons"),
            (angels, "Angel", "Angels"),
        ]
        .into_iter()
        .filter(|(n, ..)| *n > 0)
        .map(|(n, one, many)| counted(n, one, many))
        .collect();
        Some(format!("{} picked", parts.join(", ")))
    }

    /// A body's name as a person reads it.
    fn loom_name(&self, key: &Key) -> String {
        match key {
            Key::Universe(id) => self
                .loom
                .model
                .aeons
                .iter()
                .find(|a| &a.id == id)
                .map_or_else(|| id.clone(), |a| format!("Aeon {}", a.name)),
            Key::God(god) => self
                .loom
                .model
                .archon(god)
                .map_or_else(|| god.clone(), |a| a.name.clone()),
            Key::Being(god, id) => self
                .loom
                .model
                .archon(god)
                .and_then(|a| {
                    a.angels
                        .iter()
                        .find(|angel| angel.id == *id)
                        .map(|angel| format!("{} of {}", angel.name, a.name))
                })
                .unwrap_or_else(|| format!("{god}/{id}")),
            Key::Law(_, name) => name.clone(),
        }
    }

    /// The verb's name as the palette and the menus show it now: "Freeze 4
    /// picked", or "Freeze Archon 1.1" for the selection alone.
    pub(crate) fn loom_batch_shown(&self, verb: Verb) -> String {
        let targets = self.loom_targets();
        let ellipsis = if matches!(
            verb,
            Verb::Charge | Verb::Attune | Verb::Stop | Verb::Banish
        ) {
            "…"
        } else {
            ""
        };
        match targets.as_slice() {
            [] => verb.name().to_string(),
            [one] if self.loom.picked.is_empty() => {
                format!("{} {}{ellipsis}", verb.lead(), self.loom_name(one))
            }
            many => format!("{} {} picked{ellipsis}", verb.lead(), many.len()),
        }
    }

    /// The Archons a target covers: an Aeon's every one, an Archon itself.
    fn loom_archons_of(&self, key: &Key) -> Vec<String> {
        match key {
            Key::Universe(id) => self
                .loom
                .model
                .aeons
                .iter()
                .filter(|a| &a.id == id)
                .flat_map(|a| a.archons.iter().map(|g| g.id.clone()))
                .collect(),
            Key::God(god) => vec![god.clone()],
            _ => Vec::new(),
        }
    }

    /// Build a batch over the targets, refusing with the framework's words
    /// what it would refuse.
    pub(crate) fn loom_batch_build(&self, verb: Verb) -> Built {
        let mut built = Built::default();
        let targets = self.loom_targets();
        let reach = self.loom_reach();
        let push = |built: &mut Built, command: Command| {
            if !built.commands.contains(&command) {
                built.commands.push(command);
            }
        };
        for key in &targets {
            let name = self.loom_name(key);
            match verb {
                Verb::Freeze | Verb::Thaw | Verb::Faster | Verb::Slower | Verb::Restore => {
                    let Some(scope) = self.loom_clock(key) else {
                        built.refuse(name, "its clock is not read yet");
                        continue;
                    };
                    let (rate, frozen) = self
                        .loom
                        .atlas
                        .as_deref()
                        .and_then(|atlas| atlas.time().clock(&scope))
                        .map_or((Rate::ONE, false), |c| (c.rate(), c.frozen()));
                    let command = match verb {
                        Verb::Freeze => Command::Tempo {
                            scope,
                            change: Change::Freeze,
                        },
                        Verb::Thaw if !frozen => {
                            built.refuse(name, "it is not frozen");
                            continue;
                        }
                        Verb::Thaw => Command::Tempo {
                            scope,
                            change: Change::Thaw,
                        },
                        Verb::Restore => Command::Clock {
                            scope,
                            rate: Rate::ONE,
                            frozen: false,
                        },
                        _ => match reach.step(rate, verb == Verb::Faster) {
                            Ok(next) => Command::Tempo {
                                scope,
                                change: Change::Dilate(next),
                            },
                            Err(why) => {
                                built.refuse(name, why);
                                continue;
                            }
                        },
                    };
                    match command.plan(self) {
                        Ok(_) => push(&mut built, command),
                        Err(why) => built.refuse(name, why),
                    }
                }
                Verb::Hold | Verb::Release | Verb::AutoOn | Verb::AutoOff => {
                    let on = matches!(verb, Verb::Hold | Verb::AutoOn);
                    let hold = matches!(verb, Verb::Hold | Verb::Release);
                    let mut commands = Vec::new();
                    match key {
                        Key::Being(god, id) if hold => {
                            commands.push(Command::Agent {
                                archon: god.clone(),
                                being: *id,
                                act: if on {
                                    AgentAct::Pause
                                } else {
                                    AgentAct::Resume
                                },
                            });
                        }
                        Key::Being(..) => {
                            built.refuse(name, "Auto is an Archon's, not an Angel's");
                            continue;
                        }
                        _ => {
                            for archon in self.loom_archons_of(key) {
                                commands.push(if hold {
                                    Command::Hold { archon, on }
                                } else {
                                    Command::Auto { archon, on }
                                });
                            }
                        }
                    }
                    for command in commands {
                        match command.plan(self) {
                            Ok(_) => push(&mut built, command),
                            Err(why) => built.refuse(name.clone(), why),
                        }
                    }
                }
                Verb::Retry | Verb::Resume => {
                    let want = if verb == Verb::Retry {
                        Cell::Failed
                    } else {
                        Cell::Held
                    };
                    let act = if verb == Verb::Retry {
                        AgentAct::Retry
                    } else {
                        AgentAct::Resume
                    };
                    let angels: Vec<(String, u64)> = match key {
                        Key::Being(god, id) => {
                            let cell = self
                                .loom
                                .model
                                .archon(god)
                                .and_then(|a| a.angels.iter().find(|x| x.id == *id))
                                .map(|a| a.cell);
                            if cell != Some(want) {
                                built.refuse(
                                    name,
                                    if want == Cell::Failed {
                                        "it has not failed"
                                    } else {
                                        "it is not held"
                                    },
                                );
                                continue;
                            }
                            vec![(god.clone(), *id)]
                        }
                        _ => self
                            .loom_archons_of(key)
                            .iter()
                            .filter_map(|god| self.loom.model.archon(god))
                            .flat_map(|archon| {
                                archon
                                    .angels
                                    .iter()
                                    .filter(|a| a.cell == want)
                                    .map(|a| (archon.id.clone(), a.id))
                            })
                            .collect(),
                    };
                    for (archon, being) in angels {
                        push(&mut built, Command::Agent { archon, being, act });
                    }
                }
                Verb::Charge | Verb::Attune => {
                    let (god, being, universe) = match key {
                        Key::Being(god, id) => match self.loom.model.archon(god) {
                            Some(archon) => (god.clone(), id.to_string(), archon.universe.clone()),
                            None => continue,
                        },
                        Key::God(god) => match self.loom.model.archon(god) {
                            Some(archon) if verb == Verb::Attune => {
                                (god.clone(), "0".to_string(), archon.universe.clone())
                            }
                            Some(archon) => match archon.angels.iter().find(|a| a.manager) {
                                Some(lead) => {
                                    (god.clone(), lead.id.to_string(), archon.universe.clone())
                                }
                                None => {
                                    built.refuse(name, "it has no lead to charge");
                                    continue;
                                }
                            },
                            None => continue,
                        },
                        _ => {
                            built.refuse(
                                name,
                                if verb == Verb::Charge {
                                    "an Aeon is proclaimed to, not charged"
                                } else {
                                    "an Aeon thinks with no model of its own"
                                },
                            );
                            continue;
                        }
                    };
                    let rite = if verb == Verb::Charge {
                        Rite::Charge {
                            god,
                            being,
                            message: String::new(),
                        }
                    } else {
                        Rite::Attune {
                            god,
                            being,
                            model: String::new(),
                        }
                    };
                    if !built.rites.iter().any(|(_, r)| *r == rite) {
                        built.rites.push((universe, rite));
                    }
                }
                Verb::Stop => match key {
                    Key::Being(god, id) => {
                        if let Some(archon) = self.loom.model.archon(god) {
                            built.orders.push((
                                archon.universe.clone(),
                                archon.root.clone(),
                                format!("Stop {name}"),
                                crate::god::Order::Agent {
                                    id: *id,
                                    action: "stop".into(),
                                },
                            ));
                        }
                    }
                    _ => {
                        for god in self.loom_archons_of(key) {
                            if let Some(archon) = self.loom.model.archon(&god) {
                                if !built
                                    .orders
                                    .iter()
                                    .any(|(_, root, ..)| *root == archon.root)
                                {
                                    built.orders.push((
                                        archon.universe.clone(),
                                        archon.root.clone(),
                                        format!(
                                            "Stop every agent of {} and hold its new work",
                                            archon.name
                                        ),
                                        crate::god::Order::StopAll,
                                    ));
                                }
                            }
                        }
                    }
                },
                Verb::Banish => match key {
                    Key::Being(god, id) => {
                        if let Some(archon) = self.loom.model.archon(god) {
                            built.rites.push((
                                archon.universe.clone(),
                                Rite::Banish {
                                    god: god.clone(),
                                    being: id.to_string(),
                                },
                            ));
                        }
                    }
                    _ => built.refuse(
                        name,
                        "Banish stops one Angel and its branch; an Archon is unmade, not banished",
                    ),
                },
            }
        }
        // An Angel stopped on its own as well as with its whole Archon is
        // one order too many.
        let all: Vec<PathBuf> = built
            .orders
            .iter()
            .filter(|o| o.3 == crate::god::Order::StopAll)
            .map(|o| o.1.clone())
            .collect();
        built
            .orders
            .retain(|o| o.3 == crate::god::Order::StopAll || !all.contains(&o.1));
        built
    }

    /// Whether a verb would do anything now, and why not.
    pub(crate) fn loom_batch_ready(&self, verb: Verb) -> Result<(), String> {
        if self.loom_targets().is_empty() {
            return Err("Pick bodies first (Ctrl- or Shift-click), or select one".into());
        }
        let built = self.loom_batch_build(verb);
        if built.is_empty() {
            return Err(match built.refused.first() {
                Some((what, why)) if built.refused.len() == 1 => format!("{what}: {why}"),
                Some((_, why)) => format!(
                    "None of the {}: {why}",
                    counted(built.refused.len(), "target", "targets")
                ),
                None => "Nothing in the targets to act on".into(),
            });
        }
        Ok(())
    }

    /// Do a verb over the targets: at once when every part can be undone,
    /// otherwise with one card that asks first.
    ///
    /// # Errors
    ///
    /// Why nothing was done; the same words go to the status bar.
    pub(crate) fn loom_batch(&mut self, verb: Verb) -> Result<(), String> {
        if let Err(why) = self.loom_batch_ready(verb) {
            self.notice = Some(why.clone());
            return Err(why);
        }
        let label = self
            .loom_batch_shown(verb)
            .trim_end_matches('…')
            .to_string();
        let built = self.loom_batch_build(verb);
        if !built.commands.is_empty() {
            let left = built.refused.clone();
            self.issue(Command::Batch {
                label,
                commands: built.commands,
            })?;
            if !left.is_empty() {
                self.notice = Some(format!(
                    "Left out {}: {}",
                    counted(left.len(), "target", "targets"),
                    left.iter()
                        .map(|(what, why)| format!("{what} — {why}"))
                        .collect::<Vec<_>>()
                        .join("; ")
                ));
            }
            return Ok(());
        }
        let input = match verb {
            Verb::Charge => Input::Message,
            Verb::Attune => Input::Model,
            _ => Input::Nothing,
        };
        self.loom_ask_batch(label, built, input);
        Ok(())
    }

    /// Put a built batch of rites and orders to the person, or — when it
    /// needs nothing typed and nothing in it must ask — send it at once.
    pub(crate) fn loom_ask_batch(&mut self, label: String, built: Built, input: Input) {
        let cover = built
            .rites
            .iter()
            .map(|(_, rite)| Cover::of(rite))
            .chain(built.orders.iter().map(|_| Cover::Confirm))
            .max()
            .unwrap_or(Cover::Open);
        if cover < Cover::Confirm && input == Input::Nothing {
            self.loom_send_batch(&label, built.rites, built.orders);
            return;
        }
        self.ask(Ask::Batch {
            label,
            rites: built.rites,
            orders: built.orders,
            refused: built.refused,
            cover,
            input,
        });
    }

    /// Send a batch's rites — one casting per Aeon — and its orders.
    fn loom_send_batch(
        &mut self,
        label: &str,
        rites: Vec<(String, Rite)>,
        orders: Vec<(String, PathBuf, String, crate::god::Order)>,
    ) {
        let mut castings: Vec<(String, Vec<Rite>)> = Vec::new();
        for (universe, rite) in rites {
            match castings.iter_mut().find(|(u, _)| *u == universe) {
                Some((_, joined)) => joined.push(rite),
                None => castings.push((universe, vec![rite])),
            }
        }
        for (universe, rites) in castings {
            self.cast_all(rites, &universe, "loom");
        }
        for (_, root, _, order) in orders {
            self.order(&root, order);
        }
        self.note(format!("Loom: {label}"));
        self.stale();
    }

    /// Pick every body in the model.
    pub(crate) fn loom_pick_all(&mut self) {
        self.loom.picked = self.loom.model.order().into_iter().collect();
    }

    /// Pick every body not picked, and drop the rest.
    pub(crate) fn loom_pick_invert(&mut self) {
        let picked = std::mem::take(&mut self.loom.picked);
        self.loom.picked = self
            .loom
            .model
            .order()
            .into_iter()
            .filter(|key| !picked.contains(key))
            .collect();
    }

    // ---- The batch card (Ask::Batch), drawn by the Studio's dialog ----

    /// The card's title; its first word is the confirming button's.
    pub(crate) fn loom_batch_title(ask: &Ask) -> &'static str {
        match ask {
            Ask::Batch {
                input: Input::Message,
                ..
            } => "Charge all",
            Ask::Batch {
                input: Input::Model,
                ..
            } => "Attune all",
            Ask::Batch {
                input: Input::Needle,
                ..
            } => "Retire queued work?",
            Ask::Batch {
                cover: Cover::Destructive,
                ..
            } => "Destroy work?",
            _ => "Apply to all?",
        }
    }

    /// Whether the card may be confirmed: what it needs is typed.
    pub(crate) fn loom_batch_answered(&self, ask: &Ask) -> bool {
        let Ask::Batch {
            rites,
            orders,
            cover,
            input,
            ..
        } = ask
        else {
            return true;
        };
        let typed = self.name.trim();
        let input_ok = match input {
            Input::Model | Input::Needle => !typed.is_empty(),
            Input::Message | Input::Nothing => true,
        };
        input_ok
            && (*cover != Cover::Destructive || typed == (rites.len() + orders.len()).to_string())
    }

    /// The card's body: the targets grouped per Aeon, what is left out and
    /// why, the castings it takes, and what must be typed.
    pub(crate) fn loom_batch_body(&mut self, ui: &mut egui::Ui, k: Ink, ask: &Ask) {
        let Ask::Batch {
            label,
            rites,
            orders,
            refused,
            cover,
            input,
        } = ask
        else {
            return;
        };
        let count = rites.len() + orders.len();
        let mut aeons: Vec<String> = Vec::new();
        for universe in rites
            .iter()
            .map(|(u, _)| u)
            .chain(orders.iter().map(|o| &o.0))
        {
            if !aeons.contains(universe) {
                aeons.push(universe.clone());
            }
        }
        ui.label(RichText::new(label).strong().color(k.ink));
        ui.label(
            RichText::new(format!(
                "{} · {}",
                counted(count, "act", "acts"),
                cover.word()
            ))
            .size(11.5)
            .color(if *cover == Cover::Destructive {
                k.danger
            } else {
                k.mid
            }),
        );
        if aeons.len() > 1 && !rites.is_empty() {
            ui.label(
                RichText::new(format!(
                    "Across {} Aeons this is {} castings, one per Aeon: each lands, or fails, on its own.",
                    aeons.len(),
                    aeons.len()
                ))
                .size(11.5)
                .color(k.warning()),
            );
        }
        let atlas = self.loom.atlas.clone();
        let now = super::now_ms();
        let mut frozen = 0;
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .id_salt("loom-batch-card")
            .max_height(220.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for aeon in &aeons {
                    let name = self
                        .loom
                        .model
                        .aeons
                        .iter()
                        .find(|a| &a.id == aeon)
                        .map_or(aeon.as_str(), |a| a.name.as_str());
                    ui.label(crate::kit::signpost(&format!("Aeon {name}"), k));
                    for (_, rite) in rites.iter().filter(|(u, _)| u == aeon) {
                        let stands = match rite {
                            Rite::Charge { god, being, .. } => {
                                let key =
                                    Key::Being(god.clone(), being.parse().unwrap_or_default());
                                atlas.as_deref().zip(self.loom_clock(&key)).is_some_and(
                                    |(atlas, scope)| {
                                        super::tempo::Pace::of(atlas, &scope, now).stands()
                                    },
                                )
                            }
                            _ => false,
                        };
                        frozen += usize::from(stands);
                        let line = match rite {
                            Rite::Charge { god, being, .. } => format!(
                                "Charge {}",
                                self.loom_name(&Key::Being(
                                    god.clone(),
                                    being.parse().unwrap_or_default()
                                ))
                            ),
                            Rite::Attune { god, being, .. } if being == "0" => {
                                format!("Attune {}", self.loom_name(&Key::God(god.clone())))
                            }
                            Rite::Attune { god, being, .. } => format!(
                                "Attune {}",
                                self.loom_name(&Key::Being(
                                    god.clone(),
                                    being.parse().unwrap_or_default()
                                ))
                            ),
                            rite => rite.describe(),
                        };
                        ui.label(
                            RichText::new(format!(
                                "·  {line}{}",
                                if stands {
                                    "  — time stands: it waits for a thaw"
                                } else {
                                    ""
                                }
                            ))
                            .size(12.0)
                            .color(k.ink),
                        );
                    }
                    for (_, _, what, _) in orders.iter().filter(|o| &o.0 == aeon) {
                        ui.label(RichText::new(format!("·  {what}")).size(12.0).color(k.ink));
                    }
                    ui.add_space(4.0);
                }
                if !refused.is_empty() {
                    ui.label(crate::kit::signpost(
                        &format!("Left out · {}", refused.len()),
                        k,
                    ));
                    for (what, why) in refused {
                        ui.label(
                            RichText::new(format!("·  {what} — {why}"))
                                .size(11.5)
                                .color(k.mid),
                        );
                    }
                }
            });
        if frozen > 0 {
            ui.label(
                RichText::new(format!(
                    "{} under frozen time: the charge is kept and read when its clock thaws.",
                    counted(frozen, "target stands", "targets stand")
                ))
                .size(11.0)
                .color(k.focus()),
            );
        }
        ui.add_space(4.0);
        match input {
            Input::Model => {
                ui.label("Model");
                let choices = kaos_agent::provider::model_choices();
                egui::ComboBox::from_id_salt("loom-batch-model")
                    .width(ui.available_width())
                    .selected_text(if self.name.is_empty() {
                        "Pick a model".to_string()
                    } else {
                        self.name.clone()
                    })
                    .show_ui(ui, |ui| {
                        for model in choices {
                            let chosen = self.name == model;
                            if ui.selectable_label(chosen, &model).clicked() {
                                self.name = model;
                            }
                        }
                    });
            }
            Input::Needle => {
                ui.label("Retire every queued item that holds these words (saved under the Archon's retired/)");
                ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(f32::INFINITY));
            }
            Input::Message | Input::Nothing => {}
        }
        if *cover == Cover::Destructive {
            ui.label(
                RichText::new(format!("This cannot be undone. Type {count} to confirm."))
                    .color(k.danger),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .hint_text(count.to_string())
                    .desired_width(80.0),
            );
        }
    }

    /// Text hint for a card that asks for a message.
    pub(crate) fn loom_batch_text_hint(ask: &Ask) -> (&'static str, bool) {
        match ask {
            Ask::Batch {
                input: Input::Message,
                ..
            } => (
                "What every one of them should do now; each wakes to act on it",
                true,
            ),
            _ => ("", false),
        }
    }

    /// The card was confirmed: fill in what was typed and send it.
    pub(crate) fn loom_batch_apply(&mut self, ask: Ask, name: &str, text: &str) {
        let Ask::Batch {
            label,
            rites,
            orders,
            input,
            ..
        } = ask
        else {
            return;
        };
        let rites = rites
            .into_iter()
            .map(|(universe, rite)| {
                let rite = match (input, rite) {
                    (Input::Message, Rite::Charge { god, being, .. }) => Rite::Charge {
                        god,
                        being,
                        message: text.to_string(),
                    },
                    (Input::Model, Rite::Attune { god, being, .. }) => Rite::Attune {
                        god,
                        being,
                        model: name.to_string(),
                    },
                    (
                        Input::Needle,
                        Rite::RetireQueue {
                            god, beings, keep, ..
                        },
                    ) => Rite::RetireQueue {
                        god,
                        beings,
                        needle: Some(name.to_string()),
                        keep,
                    },
                    (_, rite) => rite,
                };
                (universe, rite)
            })
            .collect::<Vec<(String, Rite)>>();
        // A steward just named reads as one before the catalogue is read again.
        for (_, rite) in &rites {
            if let Rite::Remember { verb, subject, .. } = rite {
                if verb == kaos_universe::steward::VERB {
                    self.loom.control.named(subject);
                }
            }
        }
        self.loom_send_batch(&label, rites, orders);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::multiverse::loom::atlas::tests::pin_time_fixture;
    use crate::multiverse::loom::now_ms;
    use crate::multiverse::loom::tests::populate;
    use crate::multiverse::Request;
    use kaos_universe::time::Scope;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kaos-loom-control-{name}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub(crate) fn peopled(name: &str) -> (Studio, PathBuf) {
        let store = scratch(name);
        let mut studio = Studio::open_in(store.clone());
        populate(&mut studio, &store);
        let open = studio.open.id.clone();
        studio
            .loom
            .refresh(&open, &studio.universes, &studio.world, &studio.grove, None);
        pin_time_fixture(&mut studio);
        studio.requests.clear();
        (studio, store)
    }

    fn cast(studio: &Studio) -> Vec<(String, Vec<Rite>)> {
        studio
            .requests
            .iter()
            .filter_map(|r| match r {
                Request::Cast(casting, _) => {
                    Some((casting.universe.clone(), casting.rites.clone()))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn every_destructive_rite_is_covered_as_destructive() {
        let rites = [
            Rite::Banish {
                god: "g".into(),
                being: "1".into(),
            },
            Rite::Erase {
                god: "g".into(),
                being: "1".into(),
            },
            Rite::Unmake { god: "g".into() },
            Rite::Forget {
                universe: "u".into(),
            },
            Rite::Charge {
                god: "g".into(),
                being: "1".into(),
                message: "m".into(),
            },
            Rite::Tempo {
                scope: Scope::Pleroma,
                change: Change::Freeze,
            },
            Rite::Tempo {
                scope: Scope::Pleroma,
                change: Change::Leap(60),
            },
            Rite::RetireQueue {
                god: "g".into(),
                beings: vec![],
                needle: None,
                keep: 0,
            },
            Rite::Remember {
                universe: "u".into(),
                subject: "g".into(),
                verb: kaos_universe::steward::VERB.into(),
                object: "pleroma".into(),
                text: String::new(),
            },
        ];
        for rite in &rites {
            assert_eq!(
                rite.destructive(),
                Cover::of(rite) == Cover::Destructive,
                "{rite:?}"
            );
        }
        assert_eq!(Cover::of(&rites[5]), Cover::Undoable);
        assert_eq!(
            Cover::of(&rites[6]),
            Cover::Confirm,
            "a leap cannot be taken back"
        );
        assert_eq!(Cover::of(&rites[7]), Cover::Confirm);
        assert_eq!(Cover::of(&rites[8]), Cover::Confirm, "stewardship asks");
    }

    #[test]
    fn a_batch_freeze_goes_at_once_leaves_out_the_frozen_and_undoes_as_one() {
        let (mut studio, store) = peopled("freeze");
        studio.loom.picked = [
            Key::God("kenoma-0".into()),
            Key::God("kenoma-1".into()),
            Key::God("ledger-2".into()),
            Key::Being("origin-1".into(), 10),
        ]
        .into_iter()
        .collect();
        assert_eq!(
            studio.loom_picked_summary().as_deref(),
            Some("3 Archons, 1 Angel picked")
        );
        assert_eq!(studio.loom_batch_shown(Verb::Freeze), "Freeze 4 picked");
        studio.loom_batch(Verb::Freeze).unwrap();
        let castings = cast(&studio);
        // One casting per Aeon: kenoma, ledger, origin.
        assert_eq!(castings.len(), 3, "{castings:?}");
        let rites: Vec<Rite> = castings.iter().flat_map(|(_, r)| r.clone()).collect();
        assert_eq!(
            rites.len(),
            3,
            "kenoma-1 stands frozen already and is left out"
        );
        assert!(!rites.contains(&Rite::Tempo {
            scope: Scope::Archon("kenoma-1".into()),
            change: Change::Freeze
        }));
        assert!(
            studio
                .notice
                .as_deref()
                .is_some_and(|n| n.contains("frozen already")),
            "{:?}",
            studio.notice
        );
        assert_eq!(studio.loom.ledger.done.len(), 1, "one ledger entry");
        studio.requests.clear();
        studio.loom_undo().unwrap();
        let undone: Vec<Rite> = cast(&studio).into_iter().flat_map(|(_, r)| r).collect();
        assert_eq!(undone.len(), 3);
        assert!(
            undone.iter().all(|r| matches!(
                r,
                Rite::Tempo {
                    change: Change::Thaw,
                    ..
                }
            )),
            "{undone:?}"
        );
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn hasten_refuses_past_the_window_with_its_words() {
        let (mut studio, store) = peopled("hasten");
        // ×64 is the edge at depth 0.
        let now = now_ms() / 60_000 * 60_000;
        let mut time = crate::multiverse::loom::atlas::tests::fixture_time(now);
        time.alter(
            &kaos_universe::time::chain(Some("origin"), None, &[]),
            &Change::Dilate(Rate { num: 64, den: 1 }),
            now,
        );
        crate::multiverse::loom::atlas::tests::pin_atlas(&mut studio, time);
        studio.loom.picked = [
            Key::Universe("origin".into()),
            Key::Universe("ledger".into()),
        ]
        .into_iter()
        .collect();
        let built = studio.loom_batch_build(Verb::Faster);
        assert_eq!(built.commands.len(), 1);
        assert_eq!(built.refused.len(), 1);
        assert!(built.refused[0].0.contains("Origin"), "{:?}", built.refused);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn hold_pauses_angels_and_holds_archons_and_auto_refuses_angels() {
        let (mut studio, store) = peopled("hold");
        studio.loom.picked = [
            Key::God("origin-0".into()),
            Key::Being("origin-1".into(), 11),
        ]
        .into_iter()
        .collect();
        let built = studio.loom_batch_build(Verb::Hold);
        assert_eq!(built.commands.len(), 2);
        assert!(built.commands.contains(&Command::Hold {
            archon: "origin-0".into(),
            on: true
        }));
        assert!(built.commands.contains(&Command::Agent {
            archon: "origin-1".into(),
            being: 11,
            act: AgentAct::Pause
        }));
        let auto = studio.loom_batch_build(Verb::AutoOff);
        assert_eq!(auto.refused.len(), 1, "{:?}", auto.refused);
        studio.loom_batch(Verb::Hold).unwrap();
        let orders = studio
            .requests
            .iter()
            .filter(|r| matches!(r, Request::Order { .. }))
            .count();
        assert_eq!(orders, 2);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn banish_asks_with_the_count_typed_and_leaves_archons_out() {
        let (mut studio, store) = peopled("banish");
        studio.loom.picked = [
            Key::God("origin-0".into()),
            Key::Being("origin-1".into(), 10),
            Key::Being("kenoma-2".into(), 11),
        ]
        .into_iter()
        .collect();
        studio.loom_batch(Verb::Banish).unwrap();
        assert!(
            studio.requests.is_empty(),
            "nothing goes before the card is answered"
        );
        let ask = studio.ask.clone().unwrap();
        let Ask::Batch {
            rites,
            refused,
            cover,
            ..
        } = &ask
        else {
            panic!("{ask:?}")
        };
        assert_eq!(*cover, Cover::Destructive);
        assert_eq!(rites.len(), 2);
        assert_eq!(refused.len(), 1);
        assert!(!studio.loom_batch_answered(&ask));
        studio.name = "3".into();
        assert!(!studio.loom_batch_answered(&ask), "the count is 2");
        studio.name = "2".into();
        assert!(studio.loom_batch_answered(&ask));
        studio.loom_batch_apply(ask, "2", "");
        let castings = cast(&studio);
        assert_eq!(castings.len(), 2, "two Aeons: two castings");
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn charge_all_sends_one_message_to_each_and_retry_reaches_the_failed() {
        let (mut studio, store) = peopled("charge");
        studio.loom.picked = [
            Key::God("origin-0".into()),
            Key::Being("origin-0".into(), 10),
            Key::Universe("ledger".into()),
        ]
        .into_iter()
        .collect();
        studio.loom_batch(Verb::Charge).unwrap();
        let ask = studio.ask.clone().unwrap();
        assert!(
            matches!(&ask, Ask::Batch { input: Input::Message, refused, .. } if refused.len() == 1)
        );
        studio.loom_batch_apply(ask, "", "Ship it");
        let rites: Vec<Rite> = cast(&studio).into_iter().flat_map(|(_, r)| r).collect();
        assert_eq!(
            rites,
            vec![
                Rite::Charge {
                    god: "origin-0".into(),
                    being: "1".into(),
                    message: "Ship it".into()
                },
                Rite::Charge {
                    god: "origin-0".into(),
                    being: "10".into(),
                    message: "Ship it".into()
                },
            ]
        );
        // Retry over the whole Pleroma's Aeons reaches every failed Angel.
        studio.loom.picked = studio
            .loom
            .model
            .aeons
            .iter()
            .map(|a| a.key.clone())
            .collect();
        let failed = studio.loom.model.counts().of(Cell::Failed);
        let built = studio.loom_batch_build(Verb::Retry);
        assert_eq!(built.commands.len(), failed);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn picking_all_none_and_inverting() {
        let (mut studio, store) = peopled("pick");
        let all = studio.loom.model.order().len();
        studio.loom_pick_all();
        assert_eq!(studio.loom.picked.len(), all);
        studio.loom.picked.clear();
        studio.loom.picked.insert(Key::God("origin-0".into()));
        studio.loom_pick_invert();
        assert_eq!(studio.loom.picked.len(), all - 1);
        assert!(!studio.loom.picked.contains(&Key::God("origin-0".into())));
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    /// What `loom_shots` does for this file's cases, at frame `n`.
    pub(crate) fn shot(studio: &mut Studio, name: &str, n: usize) {
        match (name, n) {
            ("batch", 0) => pin_time_fixture(studio),
            ("batch", 21) => {
                studio.loom.picked = [
                    Key::God("kenoma-0".into()),
                    Key::God("kenoma-2".into()),
                    Key::Being("origin-1".into(), 10),
                    Key::Being("kenoma-1".into(), 11),
                    Key::Being("ledger-0".into(), 12),
                ]
                .into_iter()
                .collect();
                let _ = studio.loom_batch(Verb::Charge);
                studio.text = "Check your queue and report what is blocked.".into();
            }
            _ => {}
        }
    }
}
