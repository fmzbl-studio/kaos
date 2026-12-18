//! The mixer: a channel strip per Archon, a bus per Aeon, the Pleroma as
//! master.
//!
//! A strip reads top to bottom as a hardware console's does. Its instrument is
//! the model its lead thinks with; its inserts are the Rebis programs it has
//! inscribed; its voices are its Angels, one cell each. Two meters stand in
//! the middle — the share of its voices at work, and the events it put in the
//! chronicle over the last two minutes — each holding its peak a moment. Mute
//! holds its new work, Solo shows only it, Arm is Auto, and Talk charges its
//! lead.
//!
//! Every strip, bus and the master carries its clock: the tempo chip (click
//! to bend it), a rate stepper an octave down or up — greyed with the
//! window's own refusal at its edge — and FRZ, which freezes that clock.
//! A CLIP light comes on where a watch, at the pace its time runs, would
//! fire faster than a vigil may: being time outruns what is realised. The
//! master reads the Pleroma's clock and the fastest anything here runs.

use std::collections::HashMap;
use std::time::Instant;

use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use kaos_universe::atlas::{Atlas, NodeId};
use kaos_universe::chronicle::Fact;
use kaos_universe::time::{self, Change, Rate, Scope, Window};
use kaos_universe::vigil::MINIMUM_SECONDS;

use super::arrange::Session;
use super::command::Command;
use super::tempo::{hatch, rate_label, tempo_chip};
use super::transport::{meter, ClockRead};
use super::{clip, counted, now_ms, paint_cell, spent, Archon, Bottom, Cell, Counts, Model};
use crate::multiverse::{Ask, Studio};
use crate::theme::Ink;

/// Events in two minutes that fill an activity meter.
const FULL_SCALE: f32 = 24.0;
const RECENT: u64 = 120_000;

/// What the meters hold between frames: each strip's recent events, and the
/// peaks they reached.
#[derive(Default)]
pub(crate) struct Meters {
    activity: HashMap<String, usize>,
    by_aeon: HashMap<String, usize>,
    master: usize,
    peaks: std::cell::RefCell<HashMap<String, (f32, Instant)>>,
    stamp: (usize, u64, u64),
    /// Turns that ended in the last hour, and how many of them failed.
    pub(super) turns_hour: usize,
    pub(super) failed_hour: usize,
    /// Each Archon's last half hour, a minute a column: turns touched, and
    /// turns failed.
    history: HashMap<String, [(u16, u16); TRACE]>,
    /// Each Archon's failures in the last hour.
    failed_by: HashMap<String, usize>,
}

/// Minutes in a strip's trace.
const TRACE: usize = 30;

impl Meters {
    /// Count the last two minutes again when the chronicle moved, or a second
    /// has passed and the window slid.
    pub(super) fn follow(&mut self, session: &Session, facts: &[Fact]) {
        let now = now_ms();
        let stamp = (facts.len(), facts.last().map_or(0, |f| f.at), now / 1_000);
        if stamp == self.stamp {
            return;
        }
        self.stamp = stamp;
        self.activity.clear();
        self.by_aeon.clear();
        self.master = facts
            .iter()
            .rev()
            .take_while(|f| f.at + RECENT >= now)
            .count();
        for fact in facts.iter().rev().take_while(|f| f.at + RECENT >= now) {
            *self.by_aeon.entry(fact.universe.clone()).or_default() += 1;
        }
        self.history.clear();
        self.failed_by.clear();
        self.turns_hour = 0;
        self.failed_hour = 0;
        for turn in &session.clips {
            if let Some(end) = turn.end.filter(|at| at + 60 * 60_000 >= now) {
                let failed = turn.outcome == super::arrange::Outcome::Failed;
                self.turns_hour += 1;
                if failed {
                    self.failed_hour += 1;
                    *self.failed_by.entry(turn.key.god.clone()).or_default() += 1;
                }
                let ago = (now.saturating_sub(end) / 60_000) as usize;
                if ago < TRACE {
                    let column = &mut self
                        .history
                        .entry(turn.key.god.clone())
                        .or_insert([(0, 0); TRACE])[TRACE - 1 - ago];
                    column.0 += 1;
                    column.1 += u16::from(failed);
                }
            }
            if turn.end.is_none() && turn.start() + TRACE as u64 * 60_000 >= now {
                let ago = (now.saturating_sub(turn.start()) / 60_000) as usize;
                if ago < TRACE {
                    self.history
                        .entry(turn.key.god.clone())
                        .or_insert([(0, 0); TRACE])[TRACE - 1 - ago]
                        .0 += 1;
                }
            }
            let recent = |at: u64| at + RECENT >= now;
            let touched = usize::from(turn.opened.as_ref().is_some_and(|f| recent(f.at)))
                + usize::from(turn.closed.as_ref().is_some_and(|f| recent(f.at)));
            if touched > 0 {
                *self.activity.entry(turn.key.god.clone()).or_default() += touched;
            }
        }
    }

    fn activity(&self, god: &str) -> f32 {
        (*self.activity.get(god).unwrap_or(&0) as f32 / FULL_SCALE).min(1.0)
    }

    fn aeon(&self, universe: &str) -> f32 {
        (*self.by_aeon.get(universe).unwrap_or(&0) as f32 / (FULL_SCALE * 2.0)).min(1.0)
    }

    pub(super) fn master_activity(&self) -> f32 {
        (self.master as f32 / (FULL_SCALE * 3.0)).min(1.0)
    }

    /// The peak a meter shows: held for a second and a half, then falling.
    pub(super) fn peak(&self, key: &str, level: f32) -> f32 {
        let mut peaks = self.peaks.borrow_mut();
        let entry = peaks
            .entry(key.to_string())
            .or_insert((level, Instant::now()));
        let held = entry.1.elapsed().as_secs_f32();
        let shown = if held < 1.5 {
            entry.0
        } else {
            (entry.0 - (held - 1.5) * 0.4).max(0.0)
        };
        if level >= shown {
            *entry = (level, Instant::now());
            level
        } else {
            shown
        }
    }

    pub(super) fn master_peak(&self, level: f32) -> f32 {
        self.peak("\u{0}master", level)
    }

    /// An Archon's last half hour, as small bars: turns that ended or ran in
    /// each minute, the failed share in red, the newest at the right.
    pub(super) fn trace(&self, painter: &egui::Painter, rect: Rect, god: &str, k: Ink) {
        painter.rect_filled(rect, 3.0, crate::theme::blend(k.fill, k.ground, 0.4));
        painter.text(
            rect.left_top() + Vec2::new(3.0, 2.0),
            Align2::LEFT_TOP,
            "30M",
            FontId::monospace(7.5),
            k.faint,
        );
        let Some(columns) = self.history.get(god) else {
            return;
        };
        let peak = columns.iter().map(|c| c.0).max().unwrap_or(0).max(1) as f32;
        let w = rect.width() / TRACE as f32;
        for (n, (all, failed)) in columns.iter().enumerate() {
            if *all == 0 {
                continue;
            }
            let h = (rect.height() - 4.0) * *all as f32 / peak;
            let x = rect.left() + w * n as f32;
            let bar = Rect::from_min_max(
                Pos2::new(x + 0.5, rect.bottom() - 2.0 - h),
                Pos2::new(x + w - 0.5, rect.bottom() - 2.0),
            );
            painter.rect_filled(bar, 0.0, k.success());
            if *failed > 0 {
                let fh = h * *failed as f32 / *all as f32;
                painter.rect_filled(
                    Rect::from_min_max(Pos2::new(bar.left(), bar.bottom() - fh), bar.max),
                    0.0,
                    k.danger,
                );
            }
        }
    }
}

/// What a click on the console asked for, after the frame.
enum Do {
    /// A click on a strip, bus or voice, with the keys held: Ctrl and Shift
    /// pick, a plain click selects.
    Pick(kaos_universe::simulation::Key, egui::Modifiers),
    /// Open the tempo popover for a clock, under a rect.
    Tempo(Scope, Rect),
    /// A change through [`Studio::issue`].
    Issue(Command),
    Devices(kaos_universe::simulation::Key),
    Mute(String),
    Solo(String),
    Arm(String),
    Retry(String),
    Talk {
        god: String,
        being: u64,
        label: String,
        universe: String,
    },
}

const STRIP: f32 = 112.0;
const BUS: f32 = 124.0;
const MASTER: f32 = 140.0;

/// A model's short name: what follows its provider.
fn instrument(model: &str) -> String {
    if model.is_empty() {
        return "default".into();
    }
    model.rsplit(['/', ':']).next().unwrap_or(model).to_string()
}

fn slot(painter: &egui::Painter, rect: Rect, text: &str, filled: bool, k: Ink, tone: Color32) {
    if filled {
        painter.rect(
            rect,
            3.0,
            crate::theme::blend(k.chrome, tone, 0.12),
            Stroke::new(1.0, crate::theme::blend(k.chrome, tone, 0.45)),
        );
        painter.with_clip_rect(rect.shrink(2.0)).text(
            Pos2::new(rect.left() + 6.0, rect.center().y),
            Align2::LEFT_CENTER,
            text,
            FontId::proportional(11.0),
            k.ink,
        );
    } else {
        painter.rect_stroke(
            rect,
            3.0,
            Stroke::new(1.0, crate::theme::blend(k.chrome, k.rule, 0.8)),
        );
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "—",
            FontId::proportional(10.0),
            k.faint,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn button(
    ui: &mut egui::Ui,
    k: Ink,
    rect: Rect,
    id: egui::Id,
    label: &str,
    on: bool,
    lit: Color32,
    tip: &str,
) -> bool {
    let response = ui.interact(rect, id, Sense::click()).on_hover_text(tip);
    let fill = if on {
        lit
    } else if response.hovered() {
        crate::theme::blend(k.chrome, k.fill, 0.9)
    } else {
        k.chrome
    };
    ui.painter().rect(
        rect,
        4.0,
        fill,
        Stroke::new(1.0, if on { lit } else { k.control() }),
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::monospace(10.5),
        if on { k.on_accent() } else { k.ink },
    );
    response.clicked()
}

/// The meter pair and its readouts, in `rect`.
fn meters(
    painter: &egui::Painter,
    rect: Rect,
    voices: f32,
    activity: f32,
    peaks: (f32, f32),
    readouts: (&str, &str),
    k: Ink,
) {
    let width = 12.0;
    let gap = 8.0;
    let total = width * 2.0 + gap;
    let left = rect.center().x - total * 0.5;
    let body = Rect::from_min_max(
        Pos2::new(left, rect.top() + 14.0),
        Pos2::new(left + total, rect.bottom() - 22.0),
    );
    // The scale, in quarters, at the left.
    for q in 0..=4 {
        let y = body.bottom() - body.height() * q as f32 / 4.0;
        painter.hline(
            (body.left() - 8.0)..=(body.left() - 3.0),
            y,
            Stroke::new(1.0, k.rule),
        );
    }
    meter(
        painter,
        Rect::from_min_size(body.left_top(), Vec2::new(width, body.height())),
        voices,
        peaks.0,
        k,
    );
    meter(
        painter,
        Rect::from_min_size(
            body.left_top() + Vec2::new(width + gap, 0.0),
            Vec2::new(width, body.height()),
        ),
        activity,
        peaks.1,
        k,
    );
    painter.text(
        Pos2::new(body.left() + width * 0.5, rect.top()),
        Align2::CENTER_TOP,
        "V",
        FontId::monospace(9.0),
        k.faint,
    );
    painter.text(
        Pos2::new(body.right() - width * 0.5, rect.top()),
        Align2::CENTER_TOP,
        "E",
        FontId::monospace(9.0),
        k.faint,
    );
    painter.text(
        Pos2::new(rect.center().x, rect.bottom() - 10.0),
        Align2::CENTER_CENTER,
        format!("{} · {}", readouts.0, readouts.1),
        FontId::monospace(10.0),
        k.mid,
    );
}

/// Where a watch outruns what a vigil may realise: the being whose watch,
/// at the pace its time runs, would fire most often against the wall.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Clipping {
    pub(crate) being: String,
    /// Its watch, in its own seconds.
    pub(crate) every: u64,
    /// How fast its time runs against the wall.
    pub(crate) rate: f64,
    /// How many beings under the strip clip.
    pub(crate) count: usize,
}

impl Clipping {
    /// The wall seconds between its watches, at that pace.
    pub(crate) fn wall_seconds(&self) -> f64 {
        self.every as f64 / self.rate
    }

    pub(crate) fn tip(&self) -> String {
        format!(
            "CLIP — {} keeps watch every {} of its own time; at ×{} that is every {:.0}s of the wall, under the {MINIMUM_SECONDS}s a vigil may fire at. Its watches come at most once a minute, so its time runs ahead of what is realised.{}",
            self.being,
            time::span(self.every),
            rate_label(self.rate),
            self.wall_seconds(),
            if self.count > 1 { format!("\n{} beings here clip.", self.count) } else { String::new() }
        )
    }
}

/// Whether anything at or under `id` clips at `now`, and the worst of it.
pub(crate) fn clipping(atlas: &Atlas, id: NodeId, now: u64) -> Option<Clipping> {
    let mut worst: Option<Clipping> = None;
    let mut count = 0;
    for n in atlas.subtree(id) {
        let node = atlas.node(n);
        let Some(vigil) = node
            .being_facts
            .as_ref()
            .and_then(|facts| facts.vigil.as_ref())
        else {
            continue;
        };
        let rate = atlas.reading(n, now).rate;
        if rate <= 0.0 || vigil.every as f64 / rate >= MINIMUM_SECONDS as f64 - 1e-9 {
            continue;
        }
        count += 1;
        let here = Clipping {
            being: node.title(),
            every: vigil.every,
            rate,
            count: 0,
        };
        if worst
            .as_ref()
            .is_none_or(|w| here.wall_seconds() < w.wall_seconds())
        {
            worst = Some(here);
        }
    }
    worst.map(|w| Clipping { count, ..w })
}

/// A small square button that may be refused: greyed and hatched then, its
/// hover the refusal. Returns whether it was clicked.
#[allow(clippy::too_many_arguments)]
fn guarded(
    ui: &mut egui::Ui,
    k: Ink,
    rect: Rect,
    id: egui::Id,
    label: &str,
    on: bool,
    allowed: Result<(), String>,
    tip: &str,
) -> bool {
    let response = ui.interact(
        rect,
        id,
        if allowed.is_ok() {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let fill = if on {
        k.wash(crate::theme::State::Info)
    } else if response.hovered() && allowed.is_ok() {
        crate::theme::blend(k.chrome, k.fill, 0.9)
    } else {
        k.chrome
    };
    ui.painter().rect(
        rect,
        4.0,
        fill,
        Stroke::new(1.0, if on { k.focus() } else { k.control() }),
    );
    let tone = if allowed.is_err() {
        k.faint
    } else if on {
        k.focus()
    } else {
        k.ink
    };
    if allowed.is_err() {
        hatch(
            ui.painter(),
            rect.shrink(1.0),
            crate::theme::blend(k.chrome, k.mid, 0.22),
            5.0,
        );
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::monospace(10.5),
        tone,
    );
    match allowed {
        Err(why) => {
            response.on_hover_text(why);
            false
        }
        Ok(()) => response
            .on_hover_text(tip)
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked(),
    }
}

/// The height [`time_controls`] takes.
const TIME_ROWS: f32 = 58.0;

/// A clock's controls on the console, from `top` across `left..left+width`:
/// a TIME label with the CLIP light, the tempo chip, then − FRZ +.
#[allow(clippy::too_many_arguments)]
fn time_controls(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    k: Ink,
    atlas: Option<&Atlas>,
    scope: &Scope,
    clip: Option<&Clipping>,
    reach: Window,
    (left, top, width): (f32, f32, f32),
    salt: impl std::hash::Hash + Copy,
    asks: &mut Vec<Do>,
) {
    painter.text(
        Pos2::new(left, top),
        Align2::LEFT_TOP,
        "TIME",
        FontId::monospace(8.5),
        k.faint,
    );
    // The CLIP light.
    let led = Pos2::new(left + width - 4.0, top + 5.0);
    painter.text(
        led - Vec2::new(8.0, 0.0),
        Align2::RIGHT_CENTER,
        "CLIP",
        FontId::monospace(8.0),
        if clip.is_some() { k.danger } else { k.faint },
    );
    if clip.is_some() {
        painter.circle_filled(led, 4.0, k.danger);
    } else {
        painter.circle(
            led,
            3.5,
            crate::theme::blend(k.chrome, k.danger, 0.1),
            Stroke::new(1.0, crate::theme::blend(k.chrome, k.mid, 0.5)),
        );
    }
    let led_hit = ui.interact(
        Rect::from_center_size(led - Vec2::new(14.0, 0.0), Vec2::new(40.0, 12.0)),
        ui.id().with(("loom-clip", salt)),
        Sense::hover(),
    );
    led_hit.on_hover_text(clip.map_or_else(
        || format!("CLIP — lights when a watch here, at the pace its time runs, would fire faster than a vigil may (every {MINIMUM_SECONDS}s of the wall)"),
        Clipping::tip,
    ));
    // The chip.
    let chip_rect = Rect::from_min_size(Pos2::new(left, top + 13.0), Vec2::new(width, 18.0));
    let chip = ui
        .allocate_new_ui(egui::UiBuilder::new().max_rect(chip_rect), |ui| {
            tempo_chip(ui, k, atlas, scope)
        })
        .inner;
    if chip.clicked() {
        asks.push(Do::Tempo(scope.clone(), chip.rect));
    }
    // − FRZ +
    let (own, frozen) = atlas
        .and_then(|a| a.time().clock(scope))
        .map_or((Rate::ONE, false), |c| (c.rate(), c.frozen()));
    let w = (width - 8.0) / 3.0;
    let slower = Rect::from_min_size(Pos2::new(left, top + 36.0), Vec2::new(w, 20.0));
    let frz = slower.translate(Vec2::new(w + 4.0, 0.0));
    let faster = frz.translate(Vec2::new(w + 4.0, 0.0));
    for (rect, up) in [(slower, false), (faster, true)] {
        let next = reach.step(own, up);
        let tip = match &next {
            Ok(rate) => format!(
                "{} an octave: ×{} against its parent",
                if up { "Faster" } else { "Slower" },
                rate.label()
            ),
            Err(_) => String::new(),
        };
        if guarded(
            ui,
            k,
            rect,
            ui.id().with(("loom-step", salt, up)),
            if up { "+" } else { "−" },
            false,
            next.as_ref().map(|_| ()).map_err(Clone::clone),
            &tip,
        ) {
            if let Ok(rate) = next {
                asks.push(Do::Issue(Command::Tempo {
                    scope: scope.clone(),
                    change: Change::Dilate(rate),
                }));
            }
        }
    }
    let change = if frozen { Change::Thaw } else { Change::Freeze };
    let tip = if frozen {
        "FRZ — its own time stands frozen; click to let it run again".to_string()
    } else {
        "FRZ — freeze its own time: no watch counts, no genesis falls, charges wait. Pause (M) holds new work while time runs on".to_string()
    };
    if guarded(
        ui,
        k,
        frz,
        ui.id().with(("loom-frz", salt)),
        "FRZ",
        frozen,
        reach.admits(&change),
        &tip,
    ) {
        asks.push(Do::Issue(Command::Tempo {
            scope: scope.clone(),
            change,
        }));
    }
}

/// The filled check a picked strip carries: picked is said by a mark, not
/// colour alone.
fn picked_check(painter: &egui::Painter, centre: Pos2, k: Ink) {
    painter.circle_filled(centre, 7.0, k.focus());
    let tone = k.on_accent();
    painter.line_segment(
        [centre + Vec2::new(-3.5, 0.0), centre + Vec2::new(-1.0, 2.5)],
        Stroke::new(1.6, tone),
    );
    painter.line_segment(
        [centre + Vec2::new(-1.0, 2.5), centre + Vec2::new(3.5, -2.5)],
        Stroke::new(1.6, tone),
    );
}

impl Studio {
    /// The mixer page.
    pub(super) fn loom_mixer(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let mut asks: Vec<Do> = Vec::new();
        let selected = self.selected.clone();
        let pulse = super::pulse(ui);
        let atlas = self.loom.atlas.clone();
        let reach = self.loom_reach();
        let now = now_ms();
        let model: &Model = &self.loom.model;
        let width: f32 = model
            .aeons
            .iter()
            .map(|aeon| {
                let strips = aeon
                    .archons
                    .iter()
                    .filter(|a| self.loom.audible(&a.id))
                    .count() as f32;
                strips * (STRIP + 4.0) + BUS + 16.0
            })
            .sum::<f32>()
            + MASTER
            + 24.0;
        egui::ScrollArea::both()
            .id_salt("loom-mixer")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let height = ui.available_height().max(560.0);
                let (area, _) = ui.allocate_exact_size(Vec2::new(width.max(ui.available_width()), height), Sense::hover());
                let painter = ui.painter_at(area);
                painter.rect_filled(area, 0.0, crate::theme::blend(ink.ground, ink.fill, 0.35));
                let mut x = area.left() + 12.0;
                let top = area.top() + 10.0;
                let bottom = area.bottom() - 10.0;
                for (a, aeon) in model.aeons.iter().enumerate() {
                    let strips: Vec<(usize, &Archon)> = aeon.archons.iter().enumerate().filter(|(_, g)| self.loom.audible(&g.id)).collect();
                    if strips.is_empty() && !self.loom.solo.is_empty() {
                        continue;
                    }
                    for (g, archon) in strips {
                        let rect = Rect::from_min_max(Pos2::new(x, top), Pos2::new(x + STRIP, bottom));
                        let chosen = self.loom.picked.contains(&archon.key)
                            || selected.as_ref().is_some_and(|key| key == &archon.key || archon.angels.iter().any(|an| &an.key == key));
                        self.loom_strip(ui, &painter, rect, archon, chosen, (a, g), pulse, ink, &mut asks);
                        x += STRIP + 4.0;
                    }
                    // The Aeon's bus.
                    let rect = Rect::from_min_max(Pos2::new(x, top), Pos2::new(x + BUS, bottom));
                    let picked = self.loom.picked.contains(&aeon.key);
                    let chosen = picked || selected.as_ref() == Some(&aeon.key);
                    painter.rect(rect, 8.0, crate::theme::blend(ink.chrome, ink.fill, 0.55), Stroke::new(if chosen { 1.6 } else { 1.0 }, if chosen { ink.focus() } else { ink.rule }));
                    if picked {
                        picked_check(&painter, rect.right_top() + Vec2::new(-14.0, 14.0), ink);
                    }
                    painter.text(rect.left_top() + Vec2::new(10.0, 10.0), Align2::LEFT_TOP, "AEON BUS", FontId::monospace(9.0), ink.faint);
                    painter.text(rect.left_top() + Vec2::new(10.0, 24.0), Align2::LEFT_TOP, clip(&aeon.name, 14), kaos_system::ui::theme::semibold(14.0), ink.ink);
                    let counts: Counts = aeon.counts();
                    painter.text(rect.left_top() + Vec2::new(10.0, 46.0), Align2::LEFT_TOP, counted(aeon.archons.len(), "Archon", "Archons"), FontId::proportional(11.0), ink.mid);
                    painter.text(rect.left_top() + Vec2::new(10.0, 62.0), Align2::LEFT_TOP, counted(counts.total(), "Angel", "Angels"), FontId::proportional(11.0), ink.mid);
                    painter.text(rect.left_top() + Vec2::new(10.0, 78.0), Align2::LEFT_TOP, format!("{} tokens", spent(aeon.spend)), FontId::proportional(11.0), ink.mid);
                    let head = ui.interact(Rect::from_min_size(rect.left_top(), Vec2::new(rect.width(), 96.0)), ui.id().with(("loom-bus", a)), Sense::click());
                    if head.clicked() {
                        asks.push(Do::Pick(aeon.key.clone(), ui.input(|i| i.modifiers)));
                    }
                    let scope = Scope::Aeon(aeon.id.clone());
                    let clipped = atlas.as_deref().and_then(|a| clipping(a, a.find(&aeon.key)?.id, now));
                    time_controls(
                        ui,
                        &painter,
                        ink,
                        atlas.as_deref(),
                        &scope,
                        clipped.as_ref(),
                        reach,
                        (rect.left() + 10.0, rect.top() + 98.0, rect.width() - 20.0),
                        ("bus", a),
                        &mut asks,
                    );
                    let voices = if counts.total() == 0 { 0.0 } else { counts.of(Cell::Working) as f32 / counts.total() as f32 };
                    let activity = self.loom.meters.aeon(&aeon.id);
                    let meter_rect = Rect::from_min_max(rect.left_top() + Vec2::new(10.0, 108.0 + TIME_ROWS), Pos2::new(rect.right() - 10.0, rect.bottom() - 64.0));
                    meters(
                        &painter,
                        meter_rect,
                        voices,
                        activity,
                        (self.loom.meters.peak(&format!("bus-v-{}", aeon.id), voices), self.loom.meters.peak(&format!("bus-e-{}", aeon.id), activity)),
                        (&format!("{}/{}", counts.of(Cell::Working), counts.total()), &format!("{}e", self.loom.meters.by_aeon.get(&aeon.id).copied().unwrap_or(0))),
                        ink,
                    );
                    let all_held = !aeon.archons.is_empty() && aeon.archons.iter().all(|g| g.held);
                    let all_solo = !aeon.archons.is_empty() && aeon.archons.iter().all(|g| self.loom.solo.contains(&g.id));
                    let m = Rect::from_min_size(Pos2::new(rect.left() + 10.0, rect.bottom() - 54.0), Vec2::new((rect.width() - 26.0) / 2.0, 22.0));
                    let s = m.translate(Vec2::new(m.width() + 6.0, 0.0));
                    if button(ui, ink, m, ui.id().with(("loom-bus-m", a)), "M", all_held, ink.warning(), "Mute the bus: hold new work in every Archon of this Aeon") {
                        for archon in &aeon.archons {
                            if archon.held == all_held {
                                asks.push(Do::Mute(archon.id.clone()));
                            }
                        }
                    }
                    if button(ui, ink, s, ui.id().with(("loom-bus-s", a)), "S", all_solo, ink.focus(), "Solo the bus: show only this Aeon's Archons") {
                        for archon in &aeon.archons {
                            if self.loom.solo.contains(&archon.id) == all_solo {
                                asks.push(Do::Solo(archon.id.clone()));
                            }
                        }
                    }
                    painter.text(Pos2::new(rect.center().x, rect.bottom() - 16.0), Align2::CENTER_CENTER, counts_line(counts), FontId::proportional(10.5), ink.faint);
                    x += BUS + 16.0;
                }
                // The master.
                let rect = Rect::from_min_max(Pos2::new(x, top), Pos2::new(x + MASTER, bottom));
                painter.rect(rect, 8.0, ink.chrome, Stroke::new(1.5, ink.ink));
                painter.text(rect.left_top() + Vec2::new(12.0, 10.0), Align2::LEFT_TOP, "MASTER", FontId::monospace(9.0), ink.faint);
                painter.text(rect.left_top() + Vec2::new(12.0, 24.0), Align2::LEFT_TOP, clip(&self.open.name, 14), kaos_system::ui::theme::semibold(15.0), ink.ink);
                let counts = model.counts();
                let running = self.loom_running();
                painter.text(
                    rect.left_top() + Vec2::new(12.0, 48.0),
                    Align2::LEFT_TOP,
                    match running {
                        super::transport::Running::Playing => "playing",
                        super::transport::Running::Paused => "paused",
                        super::transport::Running::Idle => "stopped",
                    },
                    FontId::proportional(11.5),
                    match running {
                        super::transport::Running::Playing => ink.success(),
                        super::transport::Running::Paused => ink.warning(),
                        super::transport::Running::Idle => ink.mid,
                    },
                );
                painter.text(rect.left_top() + Vec2::new(12.0, 66.0), Align2::LEFT_TOP, format!("{} tokens", spent(model.spend())), FontId::proportional(11.0), ink.mid);
                // The Pleroma's own clock, and the fastest anything here runs.
                let pleroma = atlas.as_deref().map(|a| ClockRead::of(a, NodeId::PLEROMA, now));
                let reads = Rect::from_min_size(rect.left_top() + Vec2::new(12.0, 86.0), Vec2::new(rect.width() - 24.0, 30.0));
                painter.text(reads.left_top(), Align2::LEFT_TOP, "PLEROMA", FontId::monospace(8.5), ink.faint);
                painter.text(
                    reads.right_top(),
                    Align2::RIGHT_TOP,
                    pleroma.as_ref().map_or_else(|| "--:--:--".into(), ClockRead::clock),
                    FontId::monospace(10.5),
                    ink.ink,
                );
                let fastest = atlas.as_deref().map_or(1.0, |a| a.time().fastest());
                painter.text(reads.left_top() + Vec2::new(0.0, 16.0), Align2::LEFT_TOP, "FASTEST", FontId::monospace(8.5), ink.faint);
                painter.text(
                    reads.right_top() + Vec2::new(0.0, 16.0),
                    Align2::RIGHT_TOP,
                    format!("×{}", rate_label(fastest)),
                    FontId::monospace(10.5),
                    if fastest > 1.0 + 1e-9 { ink.accent } else { ink.ink },
                );
                ui.interact(reads, ui.id().with("loom-master-time"), Sense::hover()).on_hover_text(format!(
                    "The Pleroma's own clock{}, and the fastest anything here can run against the wall (×{}): the fastest clock of each level, multiplied down — what the Demiurge paces its passes by",
                    pleroma.as_ref().map_or_else(String::new, |r| format!(" reads {} ({} on the wall)", r.clock(), r.lead())),
                    rate_label(fastest)
                ));
                let clipped = atlas.as_deref().and_then(|a| clipping(a, NodeId::PLEROMA, now));
                time_controls(
                    ui,
                    &painter,
                    ink,
                    atlas.as_deref(),
                    &Scope::Pleroma,
                    clipped.as_ref(),
                    reach,
                    (rect.left() + 12.0, rect.top() + 124.0, rect.width() - 24.0),
                    "master",
                    &mut asks,
                );
                let voices = if counts.total() == 0 { 0.0 } else { counts.of(Cell::Working) as f32 / counts.total() as f32 };
                let activity = self.loom.meters.master_activity();
                meters(
                    &painter,
                    Rect::from_min_max(rect.left_top() + Vec2::new(12.0, 134.0 + TIME_ROWS), Pos2::new(rect.right() - 12.0, rect.bottom() - 30.0)),
                    voices,
                    activity,
                    (self.loom.meters.master_peak(voices), self.loom.meters.peak("\u{0}master-e", activity)),
                    (&format!("{}/{}", counts.of(Cell::Working), counts.total()), &format!("{}e", self.loom.meters.master)),
                    ink,
                );
                painter.text(Pos2::new(rect.center().x, rect.bottom() - 14.0), Align2::CENTER_CENTER, counts_line(counts), FontId::proportional(10.5), ink.faint);
            });
        for ask in asks {
            match ask {
                Do::Pick(key, modifiers) => self.loom_pick(key, modifiers),
                Do::Tempo(scope, from) => self.loom_tempo_open(scope, from, ui.ctx()),
                Do::Issue(command) => {
                    // Refused or done, the status bar says which.
                    let _ = self.issue(command);
                }
                Do::Devices(key) => {
                    self.loom.bottom = Bottom::Devices;
                    self.loom_select(key);
                }
                Do::Mute(id) => self.loom_mute(&id),
                Do::Solo(id) => self.loom_solo(&id),
                Do::Arm(id) => self.loom_arm(&id),
                Do::Retry(id) => {
                    self.loom_retry_failed(Some(&id));
                }
                Do::Talk {
                    god,
                    being,
                    label,
                    universe,
                } => self.ask(Ask::Charge {
                    god,
                    being,
                    label,
                    universe,
                }),
            }
        }
    }

    /// One Archon's channel strip.
    #[allow(clippy::too_many_arguments)]
    fn loom_strip(
        &self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        rect: Rect,
        archon: &Archon,
        chosen: bool,
        at: (usize, usize),
        pulse: f32,
        ink: Ink,
        asks: &mut Vec<Do>,
    ) {
        let counts = archon.counts();
        let working = counts.of(Cell::Working);
        painter.rect(
            rect,
            8.0,
            ink.chrome,
            Stroke::new(
                if chosen { 1.6 } else { 1.0 },
                if chosen { ink.focus() } else { ink.rule },
            ),
        );
        // The state strip along the top edge, as on the track.
        let strip = if counts.of(Cell::Failed) > 0 {
            ink.danger
        } else if working > 0 {
            ink.accent
        } else if archon.held || counts.of(Cell::Held) > 0 {
            ink.warning()
        } else {
            crate::theme::blend(ink.chrome, ink.mid, 0.4)
        };
        painter.rect_filled(
            Rect::from_min_size(
                rect.left_top() + Vec2::new(8.0, 0.0),
                Vec2::new(rect.width() - 16.0, 3.0),
            ),
            1.0,
            strip,
        );
        let left = rect.left() + 8.0;
        let inner = rect.width() - 16.0;
        let mut y = rect.top() + 12.0;
        let name_chars = if self.loom.picked.contains(&archon.key) {
            11
        } else {
            14
        };
        painter.text(
            Pos2::new(left, y),
            Align2::LEFT_TOP,
            clip(&archon.name, name_chars),
            kaos_system::ui::theme::medium(12.5),
            ink.ink,
        );
        y += 17.0;
        painter.text(
            Pos2::new(left, y),
            Align2::LEFT_TOP,
            clip(&archon.universe, 16),
            FontId::monospace(9.0),
            ink.faint,
        );
        y += 18.0;
        let head = ui.interact(
            Rect::from_min_max(rect.left_top(), Pos2::new(rect.right(), y)),
            ui.id().with(("loom-strip", at)),
            Sense::click(),
        );
        if head.clicked() {
            asks.push(Do::Pick(archon.key.clone(), ui.input(|i| i.modifiers)));
        }
        if self.loom.picked.contains(&archon.key) {
            picked_check(painter, rect.right_top() + Vec2::new(-12.0, 13.0), ink);
        }
        // Its clock.
        let atlas = self.loom.atlas.as_deref();
        let scope = self
            .loom_clock(&archon.key)
            .unwrap_or_else(|| Scope::Archon(archon.id.clone()));
        let clipped = atlas.and_then(|a| clipping(a, a.find(&archon.key)?.id, now_ms()));
        time_controls(
            ui,
            painter,
            ink,
            atlas,
            &scope,
            clipped.as_ref(),
            self.loom_reach(),
            (left, y, inner),
            ("strip", at),
            asks,
        );
        y += TIME_ROWS + 6.0;
        // Instrument and inserts.
        painter.text(
            Pos2::new(left, y),
            Align2::LEFT_TOP,
            "INSTRUMENT",
            FontId::monospace(8.5),
            ink.faint,
        );
        y += 12.0;
        let lead = archon.angels.iter().find(|a| a.manager);
        let model = lead.map_or("", |a| a.model.as_str());
        let r = Rect::from_min_size(Pos2::new(left, y), Vec2::new(inner, 22.0));
        slot(painter, r, &instrument(model), true, ink, ink.secondary);
        if ui
            .interact(r, ui.id().with(("loom-instrument", at)), Sense::click())
            .on_hover_text(format!(
                "{}\nClick for the device chain",
                if model.is_empty() {
                    "the default model"
                } else {
                    model
                }
            ))
            .clicked()
        {
            asks.push(Do::Devices(archon.key.clone()));
        }
        y += 28.0;
        painter.text(
            Pos2::new(left, y),
            Align2::LEFT_TOP,
            "INSERTS",
            FontId::monospace(8.5),
            ink.faint,
        );
        y += 12.0;
        for n in 0..3 {
            let r = Rect::from_min_size(Pos2::new(left, y), Vec2::new(inner, 18.0));
            match archon.programs.get(n) {
                Some(title) => {
                    let label = if n == 2 && archon.programs.len() > 3 {
                        format!("+{} more", archon.programs.len() - 2)
                    } else {
                        clip(title, 15)
                    };
                    slot(painter, r, &label, true, ink, ink.accent);
                    if ui
                        .interact(r, ui.id().with(("loom-insert", at, n)), Sense::click())
                        .on_hover_text(format!("Rebis program: {title}"))
                        .clicked()
                    {
                        asks.push(Do::Devices(archon.key.clone()));
                    }
                }
                None => slot(painter, r, "", false, ink, ink.accent),
            }
            y += 21.0;
        }
        y += 6.0;
        // Voices: its Angels, one cell each.
        painter.text(
            Pos2::new(left, y),
            Align2::LEFT_TOP,
            "VOICES",
            FontId::monospace(8.5),
            ink.faint,
        );
        y += 12.0;
        let cell = 11.0;
        let per_row = ((inner + 3.0) / (cell + 3.0)).floor().max(1.0) as usize;
        let shown = archon.angels.len().min(per_row * 3);
        for (n, angel) in archon.angels.iter().take(shown).enumerate() {
            let r = Rect::from_min_size(
                Pos2::new(
                    left + (n % per_row) as f32 * (cell + 3.0),
                    y + (n / per_row) as f32 * (cell + 3.0),
                ),
                Vec2::splat(cell),
            );
            paint_cell(
                painter,
                r.shrink(0.5),
                angel,
                ink,
                if angel.cell == Cell::Working {
                    pulse
                } else {
                    0.0
                },
            );
            let hit = ui
                .interact(r, ui.id().with(("loom-voice", at, n)), Sense::click())
                .on_hover_text(super::angel_tip(angel));
            if hit.clicked() {
                asks.push(Do::Pick(angel.key.clone(), ui.input(|i| i.modifiers)));
            }
        }
        let rows = shown.div_ceil(per_row).max(1);
        if archon.angels.len() > shown {
            painter.text(
                Pos2::new(rect.right() - 8.0, y + rows as f32 * (cell + 3.0)),
                Align2::RIGHT_TOP,
                format!("+{}", archon.angels.len() - shown),
                FontId::monospace(9.0),
                ink.faint,
            );
        }
        y += rows as f32 * (cell + 3.0) + 14.0;
        // The meters.
        let voices = if counts.total() == 0 {
            0.0
        } else {
            working as f32 / counts.total() as f32
        };
        let activity = self.loom.meters.activity(&archon.id);
        let meter_rect = Rect::from_min_max(
            Pos2::new(left, y),
            Pos2::new(rect.right() - 8.0, rect.bottom() - 138.0),
        );
        // The trace: its last half hour, a minute a column.
        let trace = Rect::from_min_max(
            Pos2::new(left, rect.bottom() - 128.0),
            Pos2::new(rect.right() - 8.0, rect.bottom() - 96.0),
        );
        self.loom.meters.trace(painter, trace, &archon.id, ink);
        ui.interact(trace, ui.id().with(("loom-trace", at)), Sense::hover()).on_hover_text(format!(
            "{} — turns each minute over the last half hour; red where they failed.\n{} failed in the last hour",
            archon.name,
            self.loom.meters.failed_by.get(&archon.id).copied().unwrap_or(0)
        ));
        if meter_rect.height() > 60.0 {
            meters(
                painter,
                meter_rect,
                voices,
                activity,
                (
                    self.loom.meters.peak(&format!("v-{}", archon.id), voices),
                    self.loom.meters.peak(&format!("e-{}", archon.id), activity),
                ),
                (
                    &format!("{working}/{}", counts.total()),
                    &format!(
                        "{}e",
                        self.loom
                            .meters
                            .activity
                            .get(&archon.id)
                            .copied()
                            .unwrap_or(0)
                    ),
                ),
                ink,
            );
        }
        // M · S · A, then talkback, then what it has spent.
        let row = rect.bottom() - 84.0;
        let w = (inner - 8.0) / 3.0;
        let m = Rect::from_min_size(Pos2::new(left, row), Vec2::new(w, 22.0));
        let s = m.translate(Vec2::new(w + 4.0, 0.0));
        let arm = s.translate(Vec2::new(w + 4.0, 0.0));
        if button(
            ui,
            ink,
            m,
            ui.id().with(("loom-strip-m", at)),
            "M",
            archon.held,
            ink.warning(),
            "Mute: hold this Archon's new work",
        ) {
            asks.push(Do::Mute(archon.id.clone()));
        }
        if button(
            ui,
            ink,
            s,
            ui.id().with(("loom-strip-s", at)),
            "S",
            self.loom.solo.contains(&archon.id),
            ink.focus(),
            "Solo: show only soloed strips — nothing else stops",
        ) {
            asks.push(Do::Solo(archon.id.clone()));
        }
        if button(
            ui,
            ink,
            arm,
            ui.id().with(("loom-strip-a", at)),
            "A",
            archon.auto,
            ink.accent,
            "Arm: Auto — the Archon coordinates without asking",
        ) {
            asks.push(Do::Arm(archon.id.clone()));
        }
        let failed = counts.of(Cell::Failed);
        let talk = if failed > 0 {
            let w = (inner - 4.0) / 2.0;
            let retry =
                Rect::from_min_size(Pos2::new(left + w + 4.0, row + 28.0), Vec2::new(w, 22.0));
            if button(
                ui,
                ink,
                retry,
                ui.id().with(("loom-retry", at)),
                &format!("RETRY {failed}"),
                false,
                ink.accent,
                &format!(
                    "Retry {} in {}",
                    counted(failed, "failed Angel", "failed Angels"),
                    archon.name
                ),
            ) {
                asks.push(Do::Retry(archon.id.clone()));
            }
            Rect::from_min_size(Pos2::new(left, row + 28.0), Vec2::new(w, 22.0))
        } else {
            Rect::from_min_size(Pos2::new(left, row + 28.0), Vec2::new(inner, 22.0))
        };
        if let Some(lead) = lead {
            if button(
                ui,
                ink,
                talk,
                ui.id().with(("loom-talk", at)),
                "TALK",
                false,
                ink.focus(),
                &format!("Talkback: charge {} with a message", lead.name),
            ) {
                asks.push(Do::Talk {
                    god: archon.id.clone(),
                    being: lead.id,
                    label: lead.name.clone(),
                    universe: archon.universe.clone(),
                });
            }
        }
        painter.text(
            Pos2::new(rect.center().x, rect.bottom() - 18.0),
            Align2::CENTER_CENTER,
            format!("{} tok", spent(archon.spend)),
            FontId::monospace(10.0),
            ink.mid,
        );
    }
}

/// The non-idle states of a set, in words.
fn counts_line(counts: Counts) -> String {
    let parts: Vec<String> = Cell::ALL
        .iter()
        .filter(|cell| **cell != Cell::Idle && counts.of(**cell) > 0)
        .map(|cell| format!("{} {}", counts.of(*cell), cell.label()))
        .collect();
    if parts.is_empty() {
        "all idle".into()
    } else {
        parts.join(" · ")
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn instruments_read_by_their_short_name() {
        assert_eq!(instrument("openrouter:z-ai/glm-5.3-flash"), "glm-5.3-flash");
        assert_eq!(instrument("ollama:qwen3:14b"), "14b");
        assert_eq!(instrument(""), "default");
    }

    /// The time fixture, with a standing watch of a minute on the Lead of
    /// `kenoma-2` (×2: it would fire every 30s), of `kenoma-1` (frozen) and
    /// of `origin-0` (×1). Pins the Atlas over those households.
    pub(crate) fn pin_vigil_fixture(studio: &mut Studio) {
        for god in &mut studio.world.gods {
            if ["kenoma-2", "kenoma-1", "origin-0"].contains(&god.id.as_str()) {
                let god = std::sync::Arc::make_mut(god);
                god.beings[0].vigil =
                    Some(kaos_universe::vigil::Vigil::new(60, "Watch the settlements").unwrap());
            }
        }
        crate::multiverse::loom::atlas::tests::pin_time_fixture(studio);
    }

    /// The Mixer's and transport's cases in `loom_shots`.
    pub(crate) fn shot(studio: &mut Studio, name: &str, n: usize) {
        use kaos_universe::simulation::Key;
        match (name, n) {
            ("mixer-time", 0) => pin_vigil_fixture(studio),
            ("mixer-time", 21) => {
                studio.loom_select(Key::God("origin-1".into()));
                studio.loom_pick(Key::God("kenoma-2".into()), egui::Modifiers::CTRL);
            }
            ("transport-frozen", 0) => {
                let now = now_ms() / 60_000 * 60_000;
                let mut time = crate::multiverse::loom::atlas::tests::fixture_time(now);
                time.alter(&[Scope::Pleroma], &Change::Freeze, now - 10 * 60_000);
                crate::multiverse::loom::atlas::tests::pin_atlas(studio, time);
            }
            ("transport-frozen", 21) => studio.loom_select(Key::Being("kenoma-0".into(), 10)),
            _ => {}
        }
    }

    #[test]
    fn a_watch_faster_than_a_vigil_may_fire_clips_and_a_frozen_one_does_not() {
        let store = std::env::temp_dir().join(format!(
            "kaos-loom-mixer-clip-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&store).unwrap();
        let mut studio = Studio::open_in(store.clone());
        crate::multiverse::loom::tests::populate(&mut studio, &store);
        pin_vigil_fixture(&mut studio);
        let atlas = studio.loom.atlas.clone().unwrap();
        let now = now_ms();
        let at = |key: kaos_universe::simulation::Key| {
            clipping(&atlas, atlas.find(&key).unwrap().id, now)
        };
        let clip = at(kaos_universe::simulation::Key::God("kenoma-2".into()))
            .expect("×2 on a minute's watch");
        assert!((clip.wall_seconds() - 30.0).abs() < 1e-6, "{clip:?}");
        assert!(
            clip.tip().contains("every 30s of the wall"),
            "{}",
            clip.tip()
        );
        assert_eq!(
            at(kaos_universe::simulation::Key::God("kenoma-1".into())),
            None,
            "frozen time fires nothing"
        );
        assert_eq!(
            at(kaos_universe::simulation::Key::God("origin-0".into())),
            None,
            "×1 keeps the minute"
        );
        // The Aeon bus and the master gather what clips under them.
        assert_eq!(
            at(kaos_universe::simulation::Key::Universe("kenoma".into())).map(|c| c.count),
            Some(1)
        );
        assert_eq!(
            clipping(&atlas, NodeId::PLEROMA, now).map(|c| c.count),
            Some(1)
        );
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn a_peak_holds_then_falls() {
        let meters = Meters::default();
        assert_eq!(meters.peak("x", 0.8), 0.8);
        assert_eq!(meters.peak("x", 0.2), 0.8, "held");
    }
}
