//! The Stalls panel (`Bottom::Stalls`): every being that waits on something
//! nobody is doing, with the one fix its reason names.
//!
//! The diagnosis is the framework's own ([`kaos_universe::stall`]): a queue
//! under a paused or held manager, a muted God, a frozen clock, a charge
//! parked after its last failure, a turn with no step for many minutes,
//! nothing hosting the Pleroma. A [`Desk`] reads it for every Archon of the
//! open Pleroma on a thread of its own, every few seconds — never on the
//! window's thread — and the panel lists it grouped by Archon. Each row
//! carries exactly one fix, the one its cause names: Resume and Release go
//! through [`Studio::issue`] like every other Loom control (so Ctrl+Z takes
//! them back), Thaw is a Tempo command refused in the framework's words when
//! the clock is out of reach, and Revive, Raise, Wake and Restart are the
//! Demiurge's own verbs ([`kaos_universe::demiurge::command`]), run on a
//! thread with their answer written to the Log.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Align2, FontId, Pos2, RichText, Sense, Stroke, Vec2};
use kaos_universe::atlas::Atlas;
use kaos_universe::cosmos::God;
use kaos_universe::simulation::Key;
use kaos_universe::stall::{Cause, Fix, Stall};
use kaos_universe::time::{Change, Watch};

use super::command::{AgentAct, Command};
use super::{clip, counted};
use crate::multiverse::{Ask, Request, Studio};
use crate::theme::{Ink, State};

/// How often the desk reads the stalls again.
const EVERY: Duration = Duration::from_secs(5);

/// One stalled being, with where it sits in the Loom.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub(crate) stall: Stall,
    /// Its Archon's name and its Aeon, for the group header.
    pub(crate) archon: String,
    pub(crate) aeon: String,
    /// Its own name, without the Archon.
    pub(crate) name: String,
}

impl Row {
    pub(crate) fn key(&self) -> Key {
        Key::Being(self.stall.god.clone(), self.stall.being)
    }
}

/// Keeps the stalls of the open Pleroma current, off the window's thread,
/// and runs the Demiurge's verbs the fixes call for.
#[derive(Default)]
pub(crate) struct Desk {
    /// The last reading; borrow per frame.
    pub(crate) rows: Arc<Vec<Row>>,
    /// When the last reading landed.
    pub(crate) read_at: Option<Instant>,
    job: Option<Receiver<Vec<Row>>>,
    asked: Option<Instant>,
    /// Which Pleroma the rows are of.
    root: PathBuf,
    /// A test's rows stand in for the disk.
    pinned: bool,
    /// The Demiurge verbs on their way, and what each is called.
    acts: Vec<(String, Receiver<Result<String, String>>)>,
    /// Kinds of cause the person hid from the list.
    pub(crate) hidden: std::collections::BTreeSet<&'static str>,
    /// The verbs a test asked for, instead of running them.
    #[cfg(test)]
    pub(crate) ran: Vec<Vec<String>>,
}

impl Desk {
    /// Read again on the next frame: after a fix landed.
    pub(crate) fn force(&mut self) {
        self.asked = None;
    }

    /// Whether a Demiurge verb is still on its way.
    pub(crate) fn busy(&self) -> bool {
        !self.acts.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn pin(&mut self, rows: Vec<Row>) {
        self.pinned = true;
        self.rows = Arc::new(rows);
        self.read_at = Some(Instant::now());
    }
}

/// Every stall of `gods`, read now. `atlas` gives each God's time when the
/// Loom has read it; without it each God's clocks are read from disk.
pub(crate) fn survey(gods: &[Arc<God>], hosted: bool, atlas: Option<&Atlas>, now: u64) -> Vec<Row> {
    let mut rows = Vec::new();
    for god in gods {
        let stalls = match atlas {
            Some(atlas) => {
                let aeon = atlas
                    .find(&Key::God(god.id.clone()))
                    .and_then(|node| node.aeon.clone())
                    .unwrap_or_else(|| god.universe.clone());
                let watch = (!atlas.time().still())
                    .then(|| Watch::new(atlas.time().clone(), &aeon, &god.id));
                kaos_universe::stall::diagnose_in(god, hosted, now, watch.as_ref())
            }
            None => kaos_universe::stall::diagnose(god, hosted, now),
        };
        for stall in stalls {
            let name = god
                .beings
                .iter()
                .find(|being| being.id == stall.being)
                .map_or_else(
                    || {
                        stall
                            .address
                            .rsplit('/')
                            .next()
                            .unwrap_or_default()
                            .to_string()
                    },
                    |being| being.name.clone(),
                );
            rows.push(Row {
                archon: god.name.clone(),
                aeon: god.universe.clone(),
                name,
                stall,
            });
        }
    }
    rows
}

/// What a fix is called on its button, and what it does.
fn fix_words(fix: &Fix, row: &Row, holder: Option<&str>) -> (String, String) {
    match fix {
        Fix::Restart => ("Restart…".into(), "Replace this Pleroma's Demiurge with a fresh one; the hung turn is requeued (asks first)".into()),
        Fix::Open => ("Open".into(), format!("Open {} in its own tab: a person answers there, and its window runs it", row.archon)),
        Fix::Revive { address } => {
            let whom = address.rsplit('/').next().unwrap_or_default();
            if whom == row.name {
                ("Revive".into(), format!("Raise {address} in place: its parked charges go back in its queue"))
            } else {
                (format!("Revive {}", clip(whom, 14)), format!("Raise {address}, which holds this branch, in place"))
            }
        }
        Fix::Resume { .. } => match holder {
            Some(name) if name != row.name => (format!("Resume {}", clip(name, 14)), format!("Resume {name}, which is paused and holds this branch")),
            _ => ("Resume".into(), format!("Resume {}: it is paused", row.name)),
        },
        Fix::Release => ("Release hold".into(), format!("Let {} take new work again: it is muted from dispatch", row.archon)),
        Fix::Thaw(scope) => ("Thaw".into(), format!("Let {}'s time run again; everything below it runs with it", scope.describe())),
        Fix::Raise => ("Raise".into(), "Unpause this Pleroma and start its Demiurge, or wake it".into()),
        Fix::Wake => ("Wake now".into(), "Make every running Demiurge pass now instead of after its sleep".into()),
    }
}

/// The tone a cause wears, beside its word: never the colour alone.
fn tone(cause: &Cause) -> State {
    match cause {
        Cause::Hung { .. } | Cause::Parked { .. } => State::Danger,
        Cause::Holder { .. } | Cause::Muted | Cause::Unhosted => State::Warning,
        Cause::Confirmation | Cause::Window | Cause::Background => State::Accent,
        Cause::Retrying { .. } | Cause::Frozen { .. } => State::Info,
    }
}

impl Studio {
    /// Collect a finished reading and Demiurge answers; start the next
    /// reading when it is due. A channel poll and a clock read per frame.
    pub(super) fn loom_stalls_follow(&mut self) {
        let mut answers = Vec::new();
        self.loom
            .stalls
            .acts
            .retain(|(label, act)| match act.try_recv() {
                Ok(result) => {
                    answers.push((label.clone(), result));
                    false
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => true,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    answers.push((label.clone(), Err("the Demiurge gave no answer".into())));
                    false
                }
            });
        for (label, result) in answers {
            match result {
                Ok(text) => {
                    let first = text
                        .lines()
                        .find(|line| !line.trim().is_empty())
                        .unwrap_or("done")
                        .trim()
                        .to_string();
                    self.landed(format!("Demiurge: {label} — {}", clip(&first, 160)));
                }
                Err(why) => {
                    self.note(format!("Demiurge: {label} failed — {why}"));
                    self.notice = Some(format!("Demiurge {label}: {}", clip(&why, 200)));
                }
            }
            self.loom.stalls.force();
        }
        let desk = &mut self.loom.stalls;
        if desk.pinned {
            return;
        }
        if let Some(job) = &desk.job {
            match job.try_recv() {
                Ok(rows) => {
                    if *desk.rows != rows {
                        desk.rows = Arc::new(rows);
                    }
                    desk.read_at = Some(Instant::now());
                    desk.job = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => desk.job = None,
            }
        }
        if desk.root != self.open.root {
            desk.root = self.open.root.clone();
            desk.rows = Arc::default();
            desk.read_at = None;
            desk.asked = None;
        }
        if desk.asked.is_some_and(|at| at.elapsed() < EVERY) {
            return;
        }
        desk.asked = Some(Instant::now());
        let gods = self.world.gods.clone();
        let atlas = self.loom.atlas.clone();
        let pleroma = self.open.clone();
        let wake = self.wake.clone();
        let (send, receive) = channel();
        std::thread::spawn(move || {
            // Hosted: the Pleroma is not paused and some Demiurge tends it.
            let hosted = kaos_universe::Catalog::open().map_or_else(
                |_| !kaos_universe::host::running().is_empty(),
                |catalog| {
                    !catalog.is_paused(&pleroma)
                        && !kaos_universe::demiurge::tending(&catalog, &pleroma).is_empty()
                },
            );
            let rows = survey(&gods, hosted, atlas.as_deref(), kaos_universe::stamp());
            if send.send(rows).is_ok() {
                if let Some(wake) = wake {
                    wake.request_repaint();
                }
            }
        });
        desk.job = Some(receive);
    }

    /// How many beings stand stalled: the transport's chip.
    pub(crate) fn loom_stall_count(&self) -> usize {
        self.loom.stalls.rows.len()
    }

    /// Run one Demiurge verb for the open Pleroma on a thread; its answer
    /// goes to the Log (and the status bar when it fails).
    pub(crate) fn loom_demiurge(&mut self, words: Vec<String>, label: String) {
        self.note(format!("Demiurge: {label}…"));
        #[cfg(test)]
        {
            self.loom.stalls.ran.push(words);
        }
        #[cfg(not(test))]
        {
            let pleroma = self.open.id.clone();
            let wake = self.wake.clone();
            let (send, receive) = channel();
            std::thread::spawn(move || {
                let result = kaos_universe::demiurge::command(&words, Some(&pleroma));
                let _ = send.send(result);
                if let Some(wake) = wake {
                    wake.request_repaint();
                }
            });
            self.loom.stalls.acts.push((label, receive));
        }
    }

    /// Put one fix in motion.
    fn loom_fix(&mut self, row: &Row, fix: Fix) {
        let god = row.stall.god.clone();
        match fix {
            Fix::Restart => self.ask(Ask::Demiurge {
                verb: "restart",
                label: "Restart the Demiurge".into(),
            }),
            Fix::Open => {
                if let Some(found) = self.world.gods.iter().find(|g| g.id == god) {
                    self.requests.push(Request::OpenGod(found.root.clone()));
                }
            }
            Fix::Revive { address } => self.loom_demiurge(
                vec!["revive".into(), address.clone()],
                format!("revive {address}"),
            ),
            Fix::Resume { being } => {
                let _ = self.issue(Command::Agent {
                    archon: god,
                    being,
                    act: AgentAct::Resume,
                });
            }
            Fix::Release => {
                let _ = self.issue(Command::Hold {
                    archon: god,
                    on: false,
                });
            }
            Fix::Thaw(scope) => {
                let _ = self.issue(Command::Tempo {
                    scope,
                    change: Change::Thaw,
                });
            }
            Fix::Raise => self.loom_demiurge(vec!["raise".into()], "raise".into()),
            Fix::Wake => self.loom_demiurge(vec!["wake".into()], "wake".into()),
        }
        self.loom.stalls.force();
    }

    /// Whether a fix can be done now: the commands' own preflight, so a
    /// clock out of reach reads greyed with the framework's refusal.
    fn loom_fix_ready(&self, row: &Row, fix: &Fix) -> Result<(), String> {
        let god = row.stall.god.clone();
        let command = match fix {
            Fix::Resume { being } => Command::Agent {
                archon: god,
                being: *being,
                act: AgentAct::Resume,
            },
            Fix::Release => Command::Hold {
                archon: god,
                on: false,
            },
            Fix::Thaw(scope) => Command::Tempo {
                scope: scope.clone(),
                change: Change::Thaw,
            },
            Fix::Revive { .. } | Fix::Raise | Fix::Wake | Fix::Restart
                if self.loom.stalls.busy() =>
            {
                return Err("The Demiurge is answering the last fix".into())
            }
            _ => return Ok(()),
        };
        command.plan(self).map(|_| ())
    }

    pub(super) fn loom_stalls(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let rows = self.loom.stalls.rows.clone();
        let read = self.loom.stalls.read_at;
        let busy = self.loom.stalls.busy();
        // The kinds present, with how many of each: the filter pills.
        let mut kinds: Vec<(&'static str, usize, State)> = Vec::new();
        for row in rows.iter() {
            let kind = row.stall.cause.kind();
            match kinds.iter_mut().find(|(k, ..)| *k == kind) {
                Some(entry) => entry.1 += 1,
                None => kinds.push((kind, 1, tone(&row.stall.cause))),
            }
        }
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if rows.is_empty() { "Nothing stalled".to_string() } else { format!("{} not moving", counted(rows.len(), "being", "beings")) })
                    .font(kaos_system::ui::theme::medium(13.0))
                    .color(ink.ink),
            );
            ui.label(
                RichText::new(match read {
                    Some(at) => format!("read {}s ago", at.elapsed().as_secs()),
                    None => "reading…".into(),
                })
                .size(11.5)
                .color(ink.faint),
            );
            ui.add_space(8.0);
            for (kind, count, _) in &kinds {
                let shown = !self.loom.stalls.hidden.contains(*kind);
                if super::tempo::pill(ui, ink, &format!("{kind} {count}"), shown)
                    .on_hover_text(if shown { format!("Hide the {kind} rows") } else { format!("Show the {kind} rows") })
                    .clicked()
                {
                    if shown {
                        self.loom.stalls.hidden.insert(kind);
                    } else {
                        self.loom.stalls.hidden.remove(kind);
                    }
                }
            }
            if busy {
                ui.spinner();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let revivable = rows.iter().any(|row| matches!(row.stall.fix(), Fix::Revive { .. }));
                if ui
                    .add_enabled(revivable && !busy, egui::Button::new("Revive all"))
                    .on_hover_text("Raise every sleeping being of this Pleroma — paused, held, failed, stopped — then its Demiurge")
                    .on_disabled_hover_text(if busy { "The Demiurge is answering the last fix" } else { "No stalled being here is one a revive raises" })
                    .clicked()
                {
                    self.loom_demiurge(vec!["revive".into(), "--all".into()], "revive all".into());
                }
                if ui.button("Read now").on_hover_text("Diagnose every Archon again now").clicked() {
                    self.loom.stalls.force();
                }
            });
        });
        ui.add_space(2.0);
        if rows.is_empty() {
            ui.add_space(10.0);
            ui.label(crate::kit::editorial(
                if read.is_some() {
                    "Every being with work is moving, or simply in line."
                } else {
                    "Reading what waits…"
                },
                ink,
                15.0,
            ));
            ui.label(
                RichText::new("A being shows here when it has work and something nobody is doing stands in its way: a paused manager, a muted God, a frozen clock, a parked charge, a hung turn, no host.")
                    .size(12.0)
                    .color(ink.mid),
            );
            return;
        }
        // Grouped by Archon, in the strata's order; any the model does not
        // hold (yet) last.
        let mut order: Vec<String> = self
            .loom
            .model
            .aeons
            .iter()
            .flat_map(|a| a.archons.iter().map(|x| x.id.clone()))
            .collect();
        for row in rows.iter() {
            if !order.contains(&row.stall.god) {
                order.push(row.stall.god.clone());
            }
        }
        let shown: Vec<&Row> = order
            .iter()
            .flat_map(|god| rows.iter().filter(move |row| &row.stall.god == god))
            .filter(|row| !self.loom.stalls.hidden.contains(row.stall.cause.kind()))
            .collect();
        // The table's columns: Archon (on a group's first row), cause, being, why, fix.
        const ROW: f32 = 30.0;
        const FIX: f32 = 138.0;
        let columns = [("ARCHON", 118.0), ("CAUSE", 82.0), ("BEING", 112.0)];
        let header = ui
            .allocate_exact_size(Vec2::new(ui.available_width(), 16.0), Sense::hover())
            .0;
        let mut x = header.left() + 6.0;
        for (label, width) in columns {
            ui.painter().text(
                Pos2::new(x, header.center().y),
                Align2::LEFT_CENTER,
                label,
                FontId::monospace(9.5),
                ink.faint,
            );
            x += width;
        }
        ui.painter().text(
            Pos2::new(x, header.center().y),
            Align2::LEFT_CENTER,
            "WHY",
            FontId::monospace(9.5),
            ink.faint,
        );
        ui.painter().text(
            Pos2::new(header.right() - 8.0, header.center().y),
            Align2::RIGHT_CENTER,
            "THE FIX",
            FontId::monospace(9.5),
            ink.faint,
        );
        ui.painter().hline(
            header.x_range(),
            header.bottom(),
            Stroke::new(1.0, ink.rule),
        );
        let mut act: Option<(Row, Fix)> = None;
        let mut pick: Option<(Key, egui::Modifiers)> = None;
        egui::ScrollArea::vertical()
            .id_salt("loom-stalls")
            .auto_shrink([false, false])
            .show_rows(ui, ROW, shown.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                // Clear of the scroll bar, so the fix column is never cut.
                let width = (ui.available_width() - 14.0).max(320.0);
                for n in range {
                    let row = shown[n];
                    let first = n == 0 || shown[n - 1].stall.god != row.stall.god;
                    let fix = row.stall.fix();
                    let holder = match &row.stall.cause {
                        Cause::Holder { name, .. } => Some(name.as_str()),
                        _ => None,
                    };
                    let (label, about) = fix_words(&fix, row, holder);
                    let ready = self.loom_fix_ready(row, &fix);
                    let selected = self.loom_selected(&row.key());
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::new(width, ROW), Sense::click());
                    let painter = ui.painter_at(rect);
                    if first && n > 0 {
                        painter.hline(
                            rect.x_range(),
                            rect.top(),
                            Stroke::new(1.0, crate::theme::blend(ink.chrome, ink.rule, 0.6)),
                        );
                    }
                    if selected {
                        painter.rect_filled(
                            rect.shrink2(Vec2::new(0.0, 1.0)),
                            4.0,
                            crate::theme::blend(ink.chrome, ink.accent, 0.10),
                        );
                        painter.rect_stroke(
                            rect.shrink(1.0),
                            4.0,
                            Stroke::new(1.0, crate::theme::blend(ink.rule, ink.accent, 0.55)),
                        );
                    } else if response.hovered() {
                        painter.rect_filled(
                            rect,
                            4.0,
                            crate::theme::blend(ink.chrome, ink.fill, 0.7),
                        );
                    }
                    let mut x = rect.left() + 6.0;
                    if first {
                        painter.text(
                            Pos2::new(x, rect.center().y),
                            Align2::LEFT_CENTER,
                            clip(&row.archon, 15),
                            kaos_system::ui::theme::medium(12.0),
                            ink.ink,
                        );
                    }
                    x += columns[0].1;
                    // The cause's word on its tone: never the colour alone.
                    let state = tone(&row.stall.cause);
                    let tag = painter.layout_no_wrap(
                        row.stall.cause.kind().to_uppercase(),
                        FontId::monospace(9.5),
                        ink.state(state),
                    );
                    let tag_rect = egui::Rect::from_min_size(
                        Pos2::new(x, rect.center().y - 8.0),
                        Vec2::new(tag.size().x + 12.0, 16.0),
                    );
                    painter.rect_filled(tag_rect, 8.0, ink.wash(state));
                    if matches!(row.stall.cause, Cause::Frozen { .. }) {
                        super::tempo::hatch(
                            &painter,
                            tag_rect.shrink(1.5),
                            crate::theme::blend(ink.wash(state), ink.state(state), 0.3),
                            5.0,
                        );
                    }
                    painter.galley(
                        Pos2::new(
                            tag_rect.left() + 6.0,
                            tag_rect.center().y - tag.size().y * 0.5,
                        ),
                        tag,
                        ink.state(state),
                    );
                    x += columns[1].1;
                    painter.text(
                        Pos2::new(x, rect.center().y),
                        Align2::LEFT_CENTER,
                        clip(&row.name, 14),
                        FontId::proportional(12.0),
                        ink.ink,
                    );
                    x += columns[2].1;
                    let room = ((rect.right() - FIX - 10.0 - x) / 6.2).max(8.0) as usize;
                    painter.text(
                        Pos2::new(x, rect.center().y),
                        Align2::LEFT_CENTER,
                        clip(&row.stall.reason, room),
                        FontId::proportional(11.5),
                        ink.mid,
                    );
                    // The one fix, at the right.
                    let button = egui::Rect::from_min_max(
                        Pos2::new(rect.right() - FIX, rect.top() + 1.0),
                        Pos2::new(rect.right() - 4.0, rect.bottom() - 1.0),
                    );
                    let clicked = ui
                        .put(
                            button,
                            egui::Button::new(RichText::new(&label).size(12.0)).sense(
                                if ready.is_ok() {
                                    Sense::click()
                                } else {
                                    Sense::hover()
                                },
                            ),
                        )
                        .on_hover_text(match &ready {
                            Ok(()) => about.clone(),
                            Err(why) => why.clone(),
                        });
                    if ready.is_err() {
                        super::tempo::hatch(
                            ui.painter(),
                            button.shrink(2.0),
                            crate::theme::blend(ink.chrome, ink.faint, 0.35),
                            5.0,
                        );
                    }
                    if clicked.clicked() && ready.is_ok() {
                        act = Some((row.clone(), fix.clone()));
                    }
                    if response.on_hover_text(&row.stall.reason).clicked() {
                        pick = Some((row.key(), ui.input(|i| i.modifiers)));
                    }
                }
            });
        if let Some((key, modifiers)) = pick {
            self.loom_pick(key, modifiers);
        }
        if let Some((row, fix)) = act {
            self.loom_fix(&row, fix);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::now_ms;
    use super::*;
    use crate::multiverse::loom::atlas::tests::pin_time_fixture;
    use crate::multiverse::loom::tests::populate;
    use kaos_universe::time::Scope;
    use serde_json::json;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kaos-loom-stalls-{name}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Write each fixture God's workspace as its households say, so the
    /// framework's diagnosis reads real files: failed Angels carry a parked
    /// charge, a paused Angel has a charge waiting, and Archon 2.1 (muted)
    /// has work to hold.
    pub(crate) fn stage_workspaces(studio: &mut Studio) {
        for god in &studio.world.gods {
            let agents: Vec<serde_json::Value> = god
                .beings
                .iter()
                .map(|being| {
                    let mut agent = json!({
                        "id": being.id,
                        "name": being.name,
                        "manager": being.manager,
                        "status": if being.status == "queued" { "idle" } else { being.status.as_str() },
                        // Archon 2.1 is muted: give its first Angel work to hold.
                        "queue": (0..being.queued.max(usize::from((god.id == "ledger-1" && being.id == 10) || being.paused))).map(|n| format!("charge {n}")).collect::<Vec<_>>(),
                        "paused": being.paused,
                        "held": being.held,
                    });
                    if being.status == "failed" {
                        agent["parked"] = json!([{"charge": "verify the fix", "reason": "failed 3 times: timed out"}]);
                    }
                    agent
                })
                .collect();
            std::fs::create_dir_all(&god.root).unwrap();
            std::fs::write(
                god.root.join("workspace.json"),
                json!({"version": 1, "cwd": "/tmp", "agents": agents}).to_string(),
            )
            .unwrap();
        }
    }

    /// The fixture's stalls, read through the framework and pinned.
    pub(crate) fn pin_stalls(studio: &mut Studio) {
        stage_workspaces(studio);
        let rows = survey(
            &studio.world.gods,
            true,
            studio.loom.atlas.as_deref(),
            now_ms(),
        );
        studio.loom.stalls.pin(rows);
    }

    /// The time fixture's clocks, with Fates and a hint grant in Kenoma:
    /// what the Devices panel's FATES and HINTS read.
    pub(crate) fn pin_fates(studio: &mut Studio) {
        use kaos_universe::hints::Grant;
        use kaos_universe::law::Law;
        let now = now_ms() / 60_000 * 60_000;
        let mut sections = kaos_universe::atlas::Sections::of(
            crate::multiverse::loom::atlas::tests::fixture_time(now),
            Vec::new(),
        );
        sections.fates.insert(
            "kenoma".into(),
            Arc::new(vec![
                Law::new(
                    "tests-first",
                    "Every change lands with a test that fails without it.",
                    "kenoma",
                ),
                Law::new(
                    "no-secrets",
                    "Never write a credential into a file, a log or a message.",
                    "kenoma",
                ),
                Law::new(
                    "ledger-voice",
                    "Report in plain sentences, the numbers first.",
                    "kenoma",
                )
                .for_god("kenoma-0"),
                Law::new(
                    "other-archon",
                    "Binds Archon 1.1 alone, so it is not shown here.",
                    "kenoma",
                )
                .for_god("kenoma-1"),
            ]),
        );
        sections.hints.insert(
            "kenoma".into(),
            Arc::new(vec![Grant::new(3, 8, "openrouter:z-ai/glm-5.3").unwrap()]),
        );
        let built = Atlas::build(
            kaos_universe::atlas::Inputs {
                pleroma: studio.open.clone(),
                universes: studio.universes.iter().map(|(u, _)| u.clone()).collect(),
                gods: studio.world.gods.clone(),
                sections,
                plane_depth: 0,
            },
            None,
        );
        let loom = &mut studio.loom;
        loom.atlas_reader.pin(&mut loom.atlas, built);
    }

    /// What `loom_shots` does for this file's cases.
    pub(crate) fn shot(studio: &mut Studio, name: &str, n: usize) {
        match (name, n) {
            ("stalls", 0) => {
                pin_time_fixture(studio);
                pin_stalls(studio);
            }
            ("stalls", 21) => {
                // The many parked rows hidden, so the other causes show.
                studio.loom.stalls.hidden.insert("parked");
                let first = studio
                    .loom
                    .stalls
                    .rows
                    .iter()
                    .find(|row| row.stall.god == "kenoma-1")
                    .map(Row::key);
                if let Some(key) = first {
                    studio.loom_select(key);
                }
            }
            ("devices-fates", 0) => {
                pin_fates(studio);
                // The whole chain in view: Abraxas's column shut.
                studio.loom.shell.abraxas = false;
            }
            ("devices-fates", 21) => {
                studio.loom.devices.decree = Some(crate::multiverse::loom::detail::Decree {
                    name: "cite-sources".into(),
                    text: "Every figure in a report names where it came from.".into(),
                    alone: true,
                });
            }
            ("insert-dream", 0) => pin_time_fixture(studio),
            ("insert-dream", 21) => {
                studio.loom_insert(crate::multiverse::loom::insert::Form::Dream);
                studio.loom.insert.dream = crate::multiverse::loom::insert::Dream {
                    name: "Checkout rewrite".into(),
                    objective: "Rewrite the checkout flow and prove it against the payment tests."
                        .into(),
                    rate: kaos_universe::time::Rate { num: 16, den: 1 },
                };
            }
            _ => {}
        }
    }

    fn peopled(name: &str) -> (Studio, PathBuf) {
        let store = scratch(name);
        let mut studio = Studio::open_in(store.clone());
        populate(&mut studio, &store);
        let open = studio.open.id.clone();
        studio
            .loom
            .refresh(&open, &studio.universes, &studio.world, &studio.grove, None);
        pin_time_fixture(&mut studio);
        pin_stalls(&mut studio);
        studio.requests.clear();
        (studio, store)
    }

    #[test]
    fn the_desk_reads_each_cause_with_its_one_fix() {
        let (studio, store) = peopled("causes");
        let rows = studio.loom.stalls.rows.clone();
        assert_eq!(studio.loom_stall_count(), rows.len());
        // Archon 1.1 (kenoma-1) stands frozen: its queued Angels wait on its clock.
        // (A paused one there is held first: Resume, as dispatch checks holds first.)
        let frozen: Vec<&Row> = rows
            .iter()
            .filter(|row| {
                row.stall.god == "kenoma-1"
                    && row.stall.queued > 0
                    && !matches!(row.stall.cause, Cause::Holder { .. })
            })
            .collect();
        assert!(!frozen.is_empty(), "{rows:?}");
        for row in &frozen {
            assert_eq!(
                row.stall.fix(),
                Fix::Thaw(Scope::Archon("kenoma-1".into())),
                "{row:?}"
            );
        }
        // Archon 2.1 is muted: Release.
        let muted: Vec<&Row> = rows
            .iter()
            .filter(|row| row.stall.god == "ledger-1" && row.stall.cause == Cause::Muted)
            .collect();
        assert!(
            !muted.is_empty() && muted.iter().all(|row| row.stall.fix() == Fix::Release),
            "{muted:?}"
        );
        // Archon 0.1's Angel 0 is paused with a charge waiting: Resume it.
        let paused = rows
            .iter()
            .find(|row| row.stall.god == "origin-1" && row.stall.being == 10)
            .expect("the paused Angel");
        assert_eq!(paused.stall.fix(), Fix::Resume { being: 10 });
        assert!(studio.loom_fix_ready(paused, &paused.stall.fix()).is_ok());
        // A failed Angel with a parked charge: Revive it.
        assert!(rows.iter().any(|row| matches!(&row.stall.fix(), Fix::Revive { address } if address.ends_with(&format!("/{}", row.name)))));
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn each_fix_goes_the_way_its_part_of_the_system_takes_it() {
        let (mut studio, store) = peopled("fixes");
        let rows = studio.loom.stalls.rows.clone();
        let find = |fix: fn(&Fix) -> bool| {
            rows.iter()
                .find(|row| fix(&row.stall.fix()))
                .cloned()
                .unwrap()
        };
        // Thaw: a Tempo cast by the Loom, kept to undo.
        let frozen = find(|fix| matches!(fix, Fix::Thaw(_)));
        assert!(studio.loom_fix_ready(&frozen, &frozen.stall.fix()).is_ok());
        studio.loom_fix(&frozen, frozen.stall.fix());
        assert!(studio.requests.iter().any(|r| matches!(r, Request::Cast(c, _) if c.rites == vec![kaos_universe::rite::Rite::Tempo { scope: Scope::Archon("kenoma-1".into()), change: Change::Thaw }])));
        assert_eq!(studio.loom.ledger.done.len(), 1);
        // Release: the Hold order to the God's own workspace.
        let muted = find(|fix| matches!(fix, Fix::Release));
        studio.loom_fix(&muted, Fix::Release);
        assert!(matches!(
            studio.requests.last(),
            Some(Request::Order {
                order: crate::god::Order::Hold(false),
                ..
            })
        ));
        // Revive: the Demiurge's own verb, naming the being.
        let parked = find(|fix| matches!(fix, Fix::Revive { .. }));
        studio.loom_fix(&parked, parked.stall.fix());
        assert_eq!(studio.loom.stalls.ran.last().unwrap()[0], "revive");
        assert_eq!(
            studio.loom.stalls.ran.last().unwrap()[1],
            parked.stall.address
        );
        // Restart asks first.
        studio.loom_fix(&parked, Fix::Restart);
        assert!(matches!(
            &studio.ask,
            Some(Ask::Demiurge {
                verb: "restart",
                ..
            })
        ));
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn a_thaw_past_the_reach_is_greyed_with_the_frameworks_words() {
        let (mut studio, store) = peopled("reach");
        // The fixture freezes an Archon; stand the window in a plane deep
        // enough that nothing may be bent, and the Thaw reads why.
        let now = now_ms() / 60_000 * 60_000;
        let time = crate::multiverse::loom::atlas::tests::fixture_time(now);
        let built = kaos_universe::atlas::Atlas::build(
            kaos_universe::atlas::Inputs {
                pleroma: studio.open.clone(),
                universes: studio.universes.iter().map(|(u, _)| u.clone()).collect(),
                gods: studio.world.gods.clone(),
                sections: kaos_universe::atlas::Sections::of(time, Vec::new()),
                plane_depth: kaos_universe::time::CHAIN,
            },
            None,
        );
        let loom = &mut studio.loom;
        loom.atlas_reader.pin(&mut loom.atlas, built);
        let rows = studio.loom.stalls.rows.clone();
        let frozen = rows
            .iter()
            .find(|row| matches!(row.stall.fix(), Fix::Thaw(_)))
            .unwrap();
        let refused = studio
            .loom_fix_ready(frozen, &frozen.stall.fix())
            .unwrap_err();
        assert!(refused.contains("depth"), "{refused}");
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }
}
