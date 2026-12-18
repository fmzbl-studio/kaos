//! The arrangement: the Pleroma on a timeline.
//!
//! An Aeon is a folder track, an Archon a track inside it, an Angel a lane
//! inside that. A clip is one turn, paired out of the chronicle: the event
//! that handed work out opens it, the answer or failure that came back closes
//! it, and a turn still running when the playhead reaches it is live — red,
//! and growing. Rites are markers on the lane above the tracks.
//!
//! The wheel scrolls the tracks, Ctrl+wheel zooms time around the pointer,
//! Shift+wheel pans it, Alt+wheel sizes the tracks. Dragging the ruler selects
//! a stretch of time (Events reads it); dragging the lanes pans. A click on
//! the ruler sets the cursor; a clip selects its turn, a double click opens its
//! God, and a right click offers the turn's controls.
//!
//! Time is drawn where it bends. Every header carries its clock's tempo chip;
//! a part standing frozen has its lane hatched from the moment it froze, its
//! clips dimmed under it. A **tempo lane** under a track (its menu, or View ›
//! Show tempo lanes) steps the clock's pace on a log2 axis across the visible
//! range: frozen stretches hatched, leaps marked ▲, history the clock let go
//! hatched "trimmed" rather than invented; only the stretch at the playhead
//! has a handle, and releasing it bends the clock to the nearest rate this
//! Pleroma allows. Under the wall ruler, the **warp ruler** ticks the selected
//! chain's own time — crowding where it runs fast, gone where it stands,
//! broken at leaps — and dragging forward along it asks for a leap.

use std::collections::{BTreeSet, HashMap};

use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use kaos_universe::atlas::{Atlas, Node};
use kaos_universe::chronicle::Fact;
use kaos_universe::simulation::Key;
use kaos_universe::time::{self, Change, Rate, Scope, Segment, Window};

use super::command::Command;
use super::tempo::{hatch, rate_label, tempo_chip};
use super::{clip, counted, now_ms, paint_cell, Bottom, Cell, Model, Thread};
use crate::multiverse::{Ask, Request, Studio};
use crate::theme::{Ink, State};

pub(super) const MINUTE: u64 = 60_000;
pub(super) const HOUR: u64 = 60 * MINUTE;
pub(super) const DAY: u64 = 24 * HOUR;

const HEADER: f32 = 236.0;
const RULER: f32 = 28.0;
const MARKERS: f32 = 22.0;
/// The warp ruler: the selected chain's own time, under the wall's.
const WARP: f32 = 20.0;
/// A tempo lane under a track.
const TEMPO_LANE: f32 = 40.0;
/// How far a tempo handle is dragged for one octave.
const OCTAVE_PX: f32 = 14.0;
const FOLDER: f32 = 30.0;
const LANE: f32 = 26.0;
/// How long a turn whose end the chronicle never recorded is drawn for.
const UNKNOWN_LENGTH: u64 = 2 * MINUTE;
/// The most clips kept: the newest, which are the ones on screen.
const CLIPS_KEPT: usize = 6_000;

/// How a turn ended, as far as the chronicle says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Outcome {
    Done,
    Failed,
    /// Opened, and nothing closed it: live when its Angel is at work.
    Open,
}

/// Which turn: stable across rebuilds, so a selection survives new facts.
#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub(super) struct ClipKey {
    pub(super) god: String,
    pub(super) being: Option<u64>,
    pub(super) start: u64,
}

/// One turn.
#[derive(Clone, Debug)]
pub(super) struct Clip {
    pub(super) key: ClipKey,
    pub(super) aeon: String,
    pub(super) end: Option<u64>,
    pub(super) outcome: Outcome,
    pub(super) opened: Option<Fact>,
    pub(super) closed: Option<Fact>,
}

impl Clip {
    pub(super) fn start(&self) -> u64 {
        self.key.start
    }

    /// Where the clip ends on screen: its close, now when it is live, or a
    /// short stretch when the chronicle never said.
    pub(super) fn drawn_end(&self, live: bool, now: u64) -> u64 {
        match (self.end, live) {
            (Some(end), _) => end.max(self.start() + 1_000),
            (None, true) => now,
            (None, false) => self.start() + UNKNOWN_LENGTH,
        }
    }

    /// Whether the turn is running now: nothing closed it, nothing replaced
    /// it, and its Angel is at work.
    pub(super) fn live(&self, working: bool) -> bool {
        self.outcome == Outcome::Open && self.end.is_none() && working
    }

    /// The word a clip carries: how it ended.
    pub(super) fn word(&self, live: bool) -> &str {
        match (self.outcome, live) {
            (Outcome::Done, _) => self.closed.as_ref().map_or("answered", |f| f.verb.as_str()),
            (Outcome::Failed, _) => "failed",
            (Outcome::Open, true) => "live",
            (Outcome::Open, false) => "no end recorded",
        }
    }
}

/// A rite on the marker lane.
#[derive(Clone, Debug)]
pub(super) struct Marker {
    pub(super) at: u64,
    pub(super) label: String,
    pub(super) fact: Fact,
}

/// The chronicle, paired into turns.
#[derive(Default)]
pub(crate) struct Session {
    pub(super) clips: Vec<Clip>,
    pub(super) markers: Vec<Marker>,
    /// Facts no Archon could be found for, by Aeon: ticks on its folder.
    pub(super) loose: Vec<(String, u64, Thread)>,
    stamp: (usize, u64, u64),
}

impl Session {
    /// Pair again when the facts or the model moved.
    pub(super) fn follow(&mut self, model: &Model, facts: &[Fact]) {
        let stamp = (facts.len(), facts.last().map_or(0, |f| f.at), model.stamp);
        if stamp == self.stamp {
            return;
        }
        *self = Self::pair(model, facts);
        self.stamp = stamp;
    }

    fn pair(model: &Model, facts: &[Fact]) -> Self {
        let mut ids: HashMap<&str, &str> = HashMap::new();
        for archon in model.aeons.iter().flat_map(|aeon| &aeon.archons) {
            ids.insert(archon.id.as_str(), archon.id.as_str());
            ids.insert(archon.name.as_str(), archon.id.as_str());
        }
        let mut session = Session::default();
        let mut open: HashMap<(String, Option<u64>), usize> = HashMap::new();
        for fact in facts {
            let thread = Thread::of(&fact.verb);
            if thread == Thread::Rite {
                session.markers.push(Marker {
                    at: fact.at,
                    label: clip(&format!("{} {}", fact.verb, fact.object), 28),
                    fact: fact.clone(),
                });
                continue;
            }
            let god = [
                fact.god.as_str(),
                fact.object.as_str(),
                fact.subject.as_str(),
            ]
            .into_iter()
            .find_map(|candidate| ids.get(candidate).copied());
            let Some(god) = god else {
                session.loose.push((fact.universe.clone(), fact.at, thread));
                continue;
            };
            let being = fact.subject.parse::<u64>().ok().or_else(|| {
                model
                    .archon(god)
                    .and_then(|archon| archon.angels.iter().find(|a| a.name == fact.subject))
                    .map(|angel| angel.id)
            });
            let slot = (god.to_string(), being);
            match thread {
                Thread::Work => {
                    // Handed out again before an answer: the turn before it
                    // never recorded its end. It stays open-ended, drawn
                    // short, and is no longer the one that can be live.
                    if let Some(index) = open.remove(&slot) {
                        let turn = &mut session.clips[index];
                        turn.end = Some(fact.at.min(turn.key.start + UNKNOWN_LENGTH));
                    }
                    open.insert(slot.clone(), session.clips.len());
                    session.clips.push(Clip {
                        key: ClipKey {
                            god: slot.0,
                            being: slot.1,
                            start: fact.at,
                        },
                        aeon: fact.universe.clone(),
                        end: None,
                        outcome: Outcome::Open,
                        opened: Some(fact.clone()),
                        closed: None,
                    });
                }
                Thread::Outcome | Thread::Failure => {
                    let outcome = if thread == Thread::Failure {
                        Outcome::Failed
                    } else {
                        Outcome::Done
                    };
                    if let Some(index) = open.remove(&slot) {
                        let turn = &mut session.clips[index];
                        turn.end = Some(fact.at);
                        turn.outcome = outcome;
                        turn.closed = Some(fact.clone());
                    } else {
                        // An answer with no recorded start: a short clip
                        // ending where it was recorded.
                        session.clips.push(Clip {
                            key: ClipKey {
                                god: slot.0,
                                being: slot.1,
                                start: fact.at.saturating_sub(30_000),
                            },
                            aeon: fact.universe.clone(),
                            end: Some(fact.at),
                            outcome,
                            opened: None,
                            closed: Some(fact.clone()),
                        });
                    }
                }
                Thread::Rite => {}
            }
        }
        if session.clips.len() > CLIPS_KEPT {
            session.clips.drain(..session.clips.len() - CLIPS_KEPT);
        }
        session
    }

    pub(super) fn find(&self, key: &ClipKey) -> Option<&Clip> {
        self.clips.iter().find(|clip| &clip.key == key)
    }
}

/// What a drag started on decides what it does.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Drag {
    /// Selecting time from this instant.
    Select(u64),
    Pan,
    /// Pulling the selected chain's time ahead along the warp ruler, from
    /// this wall instant.
    Warp(u64),
}

/// A tempo handle being dragged: whose clock, the rate it had, how far the
/// pointer has gone, and the rate it would set — snapped to what the
/// Pleroma allows — if released now.
#[derive(Clone, Debug, PartialEq)]
struct Bend {
    key: Key,
    own: Rate,
    dragged: f32,
    preview: Rate,
}

/// What a right click was on, for the menu it opens.
#[derive(Clone, Debug)]
enum Target {
    Clip(ClipKey),
    Track(String),
    /// An Aeon's or an Angel's header: its clock's controls.
    Clock(Key),
}

/// Where the arrangement is looking.
pub(crate) struct View {
    span: u64,
    /// The right edge, or `None` to follow now.
    end: Option<u64>,
    pub(super) cursor: Option<u64>,
    pub(super) selection: Option<(u64, u64)>,
    scroll: f32,
    track: f32,
    drag: Option<Drag>,
    pub(super) clip: Option<ClipKey>,
    menu: Option<Target>,
    /// Tempo lanes opened under single tracks, by the part's key.
    pub(super) tempo_lanes: BTreeSet<Key>,
    /// A tempo lane under every Aeon and Archon (View › Show tempo lanes).
    pub(super) tempo_all: bool,
    bend: Option<Bend>,
    /// Where each header's tempo chip was drawn this frame, for tests.
    #[cfg(test)]
    pub(super) chips: Vec<(Key, Rect)>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            span: 3 * HOUR,
            end: None,
            cursor: None,
            selection: None,
            scroll: 0.0,
            track: 58.0,
            drag: None,
            clip: None,
            menu: None,
            tempo_lanes: BTreeSet::new(),
            tempo_all: false,
            bend: None,
            #[cfg(test)]
            chips: Vec::new(),
        }
    }
}

impl View {
    pub(super) fn follow(&mut self) {
        self.end = None;
    }

    pub(super) fn following(&self) -> bool {
        self.end.is_none()
    }

    /// The stretch of time in view.
    pub(super) fn range(&self, now: u64) -> (u64, u64) {
        let end = self.end.unwrap_or(now);
        (end.saturating_sub(self.span), end)
    }

    /// Zoom by `factor` around `anchor` (0 left edge … 1 right edge).
    pub(super) fn zoom(&mut self, factor: f32, anchor: f32, now: u64) {
        let (start, _) = self.range(now);
        let span = ((self.span as f32 * factor) as u64).clamp(5 * MINUTE, 30 * DAY);
        let pinned = start as f64 + self.span as f64 * f64::from(anchor);
        let end = pinned + span as f64 * (1.0 - f64::from(anchor));
        self.span = span;
        if self.end.is_some() || anchor < 0.97 {
            self.end = Some(end as u64).filter(|end| *end < now);
        }
    }

    fn pan(&mut self, ms: f64, now: u64) {
        let end = self.end.unwrap_or(now) as f64 + ms;
        self.end = (end < now as f64).then_some(end as u64);
    }

    /// Whether a tempo lane is drawn under the part `key` names; `angel`
    /// says it is an Angel's, which only its own toggle opens.
    pub(super) fn tempo_shown(&self, key: &Key, angel: bool) -> bool {
        (self.tempo_all && !angel) || self.tempo_lanes.contains(key)
    }

    /// Open or shut the tempo lane under one part.
    pub(super) fn toggle_tempo(&mut self, key: Key) {
        if !self.tempo_lanes.remove(&key) {
            self.tempo_lanes.insert(key);
        }
    }

    pub(super) fn show(&mut self, start: u64, end: u64, now: u64) {
        self.span = (end.saturating_sub(start)).max(5 * MINUTE);
        let right = end + self.span / 20;
        self.end = (right < now).then_some(right);
    }
}

/// The local clock's offset from UTC at an instant, in ms, read from the same
/// conversion every timestamp in the app uses.
fn local_offset(at: u64) -> i64 {
    let text = crate::timestamp::millis(at);
    let parts = (
        text.get(11..13).and_then(|s| s.parse::<i64>().ok()),
        text.get(14..16).and_then(|s| s.parse::<i64>().ok()),
    );
    let (Some(h), Some(m)) = parts else { return 0 };
    let utc_minutes = ((at / MINUTE) % (24 * 60)) as i64;
    let mut offset = h * 60 + m - utc_minutes;
    if offset > 12 * 60 {
        offset -= 24 * 60;
    } else if offset < -12 * 60 {
        offset += 24 * 60;
    }
    offset * MINUTE as i64
}

fn tick_label(at: u64, step: u64) -> String {
    let text = crate::timestamp::millis(at);
    if step >= DAY {
        text.get(5..10).unwrap_or_default().replace('-', "/")
    } else {
        text.get(11..16).unwrap_or_default().to_string()
    }
}

pub(super) fn tick_step(span: u64) -> u64 {
    [
        MINUTE,
        2 * MINUTE,
        5 * MINUTE,
        10 * MINUTE,
        15 * MINUTE,
        30 * MINUTE,
        HOUR,
        2 * HOUR,
        3 * HOUR,
        6 * HOUR,
        12 * HOUR,
        DAY,
        2 * DAY,
    ]
    .into_iter()
    .find(|step| span / step <= 12)
    .unwrap_or(7 * DAY)
}

/// A clip's colours: its fill, and its edge.
fn clip_tone(outcome: Outcome, live: bool, k: Ink) -> (Color32, Color32) {
    let edge = match (outcome, live) {
        // A finished clip is history, not news: a screen of them in green would
        // spend far more than the few percent Contour allows. Failures stay red.
        (Outcome::Done, _) => k.mid,
        (Outcome::Failed, _) => k.danger,
        (Outcome::Open, true) => k.accent,
        (Outcome::Open, false) => k.mid,
    };
    let amount = if live {
        0.34
    } else if outcome == Outcome::Open {
        0.14
    } else {
        0.26
    };
    (crate::theme::blend(k.ground, edge, amount), edge)
}

/// One row of the arrangement.
#[derive(Clone, Copy, Debug)]
enum Row {
    Aeon(usize),
    Archon(usize, usize),
    Angel(usize, usize, usize),
    /// The tempo lane under an Aeon, an Archon (`g`) or an Angel (`g`, `n`).
    Tempo(usize, Option<usize>, Option<usize>),
}

impl Row {
    /// The key of the part a row draws, in `model`.
    fn key(self, model: &Model) -> &Key {
        match self {
            Row::Aeon(a) | Row::Tempo(a, None, _) => &model.aeons[a].key,
            Row::Archon(a, g) | Row::Tempo(a, Some(g), None) => &model.aeons[a].archons[g].key,
            Row::Angel(a, g, n) | Row::Tempo(a, Some(g), Some(n)) => {
                &model.aeons[a].archons[g].angels[n].key
            }
        }
    }
}

/// A small toggle on a track header: a letter in a square, lit when on.
#[allow(clippy::too_many_arguments)]
fn toggle(
    ui: &mut egui::Ui,
    k: Ink,
    rect: Rect,
    id: egui::Id,
    letter: &str,
    on: bool,
    lit: Color32,
    tip: &str,
) -> bool {
    let response = ui.interact(rect, id, Sense::click()).on_hover_text(tip);
    let painter = ui.painter();
    let fill = if on {
        lit
    } else if response.hovered() {
        crate::theme::blend(k.chrome, k.fill, 0.9)
    } else {
        k.chrome
    };
    painter.rect(
        rect,
        3.0,
        fill,
        Stroke::new(1.0, if on { lit } else { k.rule }),
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        letter,
        FontId::monospace(10.5),
        if on { k.on_accent() } else { k.mid },
    );
    response.clicked()
}

fn chevron(painter: &egui::Painter, centre: Pos2, open: bool, colour: Color32) {
    let c = centre;
    let points = if open {
        vec![
            c + Vec2::new(-3.5, -1.5),
            c + Vec2::new(3.5, -1.5),
            c + Vec2::new(0.0, 2.5),
        ]
    } else {
        vec![
            c + Vec2::new(-1.5, -3.5),
            c + Vec2::new(2.5, 0.0),
            c + Vec2::new(-1.5, 3.5),
        ]
    };
    painter.add(egui::Shape::convex_polygon(points, colour, Stroke::NONE));
}

/// What a click in the arrangement asked the place to do, after the frame.
enum Ask2 {
    Select(Key),
    /// A header clicked with the keys held: select, or pick with Ctrl/Shift.
    Pick(Key, egui::Modifiers),
    SelectClip(ClipKey, Key),
    TempoOpen(Scope, Rect),
    TempoLane(Key),
    Issue(Command),
    Fold(String),
    Open(String),
    Mute(String),
    Solo(String),
    Arm(String),
    OpenGod(std::path::PathBuf),
    Order(std::path::PathBuf, crate::god::Order),
    Charge {
        god: String,
        being: u64,
        label: String,
        universe: String,
    },
}

impl Studio {
    /// The arrangement page.
    pub(super) fn loom_arrange(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let now = now_ms();
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        let lanes_left = rect.left() + HEADER;
        let plot = Rect::from_min_max(
            Pos2::new(lanes_left, rect.top()),
            Pos2::new(rect.right() - 10.0, rect.bottom()),
        );
        let tracks_top = rect.top() + RULER + WARP + MARKERS;
        let tracks = Rect::from_min_max(Pos2::new(rect.left(), tracks_top), rect.right_bottom());
        let selected = self.selected.clone();
        let atlas = self.loom.atlas.clone();
        let atlas = atlas.as_deref();
        let reach = self.loom_reach();
        let warp_scope = self.loom_time_scope();
        let modifiers = ui.input(|i| i.modifiers);
        let super::Loom {
            arrange: view,
            model,
            session,
            solo,
            folded,
            opened,
            bottom,
            picked,
            facts,
            ..
        } = &mut self.loom;
        let (model, session, solo, folded, opened, picked, facts) = (
            &*model, &*session, &*solo, &*folded, &*opened, &*picked, &*facts,
        );
        let audible = |id: &str| solo.is_empty() || solo.contains(id);
        let chosen_key = |key: &Key| selected.as_ref() == Some(key) || picked.contains(key);

        // The wheel: scroll, zoom, pan, size.
        if response.hovered() {
            let (delta, modifiers, pointer) =
                ui.input(|i| (i.smooth_scroll_delta, i.modifiers, i.pointer.hover_pos()));
            let wheel = if delta.y.abs() > delta.x.abs() {
                delta.y
            } else {
                delta.x
            };
            if wheel.abs() > 0.1 {
                if modifiers.command || modifiers.ctrl {
                    let anchor = pointer.map_or(1.0, |p| {
                        ((p.x - plot.left()) / plot.width()).clamp(0.0, 1.0)
                    });
                    view.zoom((-wheel * 0.003).exp(), anchor, now);
                } else if modifiers.shift || delta.x.abs() > delta.y.abs() {
                    view.pan(
                        -f64::from(wheel) / f64::from(plot.width()) * view.span as f64,
                        now,
                    );
                } else if modifiers.alt {
                    view.track = (view.track + wheel * 0.1).clamp(36.0, 140.0);
                } else {
                    view.scroll -= wheel;
                }
            }
        }

        // The rows, as the folds and the solo leave them.
        let mut rows: Vec<(Row, f32)> = Vec::new();
        for (a, aeon) in model.aeons.iter().enumerate() {
            let audible: Vec<usize> = (0..aeon.archons.len())
                .filter(|g| audible(&aeon.archons[*g].id))
                .collect();
            if audible.is_empty() && !solo.is_empty() {
                continue;
            }
            rows.push((Row::Aeon(a), FOLDER));
            if view.tempo_shown(&aeon.key, false) {
                rows.push((Row::Tempo(a, None, None), TEMPO_LANE));
            }
            if folded.contains(&aeon.id) {
                continue;
            }
            for g in audible {
                let archon = &aeon.archons[g];
                rows.push((Row::Archon(a, g), view.track));
                if view.tempo_shown(&archon.key, false) {
                    rows.push((Row::Tempo(a, Some(g), None), TEMPO_LANE));
                }
                if opened.contains(&archon.id) {
                    for (n, angel) in archon.angels.iter().enumerate() {
                        rows.push((Row::Angel(a, g, n), LANE));
                        if view.tempo_shown(&angel.key, true) {
                            rows.push((Row::Tempo(a, Some(g), Some(n)), TEMPO_LANE));
                        }
                    }
                }
            }
        }
        let total: f32 = rows.iter().map(|(_, h)| h).sum();
        view.scroll = view
            .scroll
            .clamp(0.0, (total - tracks.height() + 40.0).max(0.0));
        let (start, end) = view.range(now);
        let span = view.span.max(1);
        let x_of =
            |at: u64| plot.left() + (at.saturating_sub(start)) as f32 / span as f32 * plot.width();
        let t_of = |x: f32| {
            start + (((x - plot.left()) / plot.width()).clamp(0.0, 1.0) * span as f32) as u64
        };

        // Grounds.
        painter.rect_filled(
            Rect::from_min_max(rect.left_top(), Pos2::new(lanes_left, rect.bottom())),
            0.0,
            ink.chrome,
        );
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(lanes_left, rect.top()),
                Pos2::new(rect.right(), tracks_top),
            ),
            0.0,
            crate::theme::blend(ink.ground, ink.fill, 0.45),
        );
        painter.vline(lanes_left, rect.y_range(), Stroke::new(1.0, ink.rule));
        painter.hline(rect.x_range(), tracks_top - 0.5, Stroke::new(1.0, ink.rule));
        painter.hline(
            Pos2::new(lanes_left, 0.0).x..=rect.right(),
            rect.top() + RULER - 0.5,
            Stroke::new(1.0, crate::theme::blend(ink.ground, ink.rule, 0.7)),
        );

        // The ruler, its gridlines through the tracks.
        let step = tick_step(span);
        let minor = (step / 4).max(MINUTE / 2);
        let offset = local_offset(end);
        let mut tick = (((start as i64 + offset).div_euclid(minor as i64) + 1) * minor as i64
            - offset)
            .max(0) as u64;
        while tick <= end {
            let x = x_of(tick);
            let major = ((tick as i64 + offset).rem_euclid(step as i64)) == 0;
            if major {
                painter.vline(
                    x,
                    (rect.top() + 6.0)..=rect.bottom(),
                    Stroke::new(1.0, crate::theme::blend(ink.ground, ink.rule, 0.6)),
                );
                painter.text(
                    Pos2::new(x + 4.0, rect.top() + 4.0),
                    Align2::LEFT_TOP,
                    tick_label(tick, step),
                    FontId::monospace(10.0),
                    ink.mid,
                );
            } else {
                painter.vline(
                    x,
                    (rect.top() + RULER - 7.0)..=(rect.top() + RULER - 1.0),
                    Stroke::new(1.0, ink.rule),
                );
            }
            tick += minor;
        }
        painter.text(
            rect.left_top() + Vec2::new(12.0, 6.0),
            Align2::LEFT_TOP,
            "TRACKS",
            FontId::monospace(10.0),
            ink.faint,
        );
        painter.text(
            Pos2::new(lanes_left - 10.0, rect.top() + 6.0),
            Align2::RIGHT_TOP,
            counted(
                rows.iter()
                    .filter(|(r, _)| matches!(r, Row::Archon(..)))
                    .count(),
                "track",
                "tracks",
            ),
            FontId::proportional(11.0),
            ink.faint,
        );
        painter.text(
            rect.left_top() + Vec2::new(12.0, RULER + WARP + 4.0),
            Align2::LEFT_TOP,
            "RITES",
            FontId::monospace(10.0),
            ink.faint,
        );

        // The warp ruler: the selected chain's own time.
        let warp_band = Rect::from_min_max(
            Pos2::new(plot.left(), rect.top() + RULER),
            Pos2::new(plot.right(), rect.top() + RULER + WARP),
        );
        painter.hline(
            lanes_left..=rect.right(),
            warp_band.bottom() - 0.5,
            Stroke::new(1.0, crate::theme::blend(ink.ground, ink.rule, 0.7)),
        );
        let warp_node = atlas.and_then(|atlas| atlas.find_scope(&warp_scope));
        let warp_head = Rect::from_min_max(
            Pos2::new(rect.left(), warp_band.top()),
            Pos2::new(lanes_left, warp_band.bottom()),
        );
        painter.text(
            warp_head.left_center() + Vec2::new(12.0, 0.0),
            Align2::LEFT_CENTER,
            "WARP",
            FontId::monospace(10.0),
            ink.faint,
        );
        painter.text(
            Pos2::new(lanes_left - 10.0, warp_head.center().y),
            Align2::RIGHT_CENTER,
            clip(
                &warp_node.map_or_else(
                    || "reading the clocks…".to_string(),
                    |n| format!("{}'s time", n.title()),
                ),
                26,
            ),
            FontId::proportional(10.5),
            if warp_node.is_some() {
                ink.mid
            } else {
                ink.faint
            },
        );
        if let (Some(atlas), Some(node)) = (atlas, warp_node) {
            paint_warp(
                &painter,
                warp_band,
                atlas,
                node,
                (start, end.min(now)),
                &x_of,
                ink,
            );
        }

        // Markers: rites, flags on their own lane.
        let mut label_end = f32::MIN;
        let mut hovered_marker: Option<&Marker> = None;
        let pointer = response.hover_pos();
        for marker in session
            .markers
            .iter()
            .filter(|m| m.at >= start && m.at <= end)
        {
            let x = x_of(marker.at);
            let top = rect.top() + RULER + WARP + 3.0;
            painter.vline(
                x,
                top..=(top + MARKERS - 6.0),
                Stroke::new(1.2, ink.secondary),
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(x, top),
                    Pos2::new(x + 7.0, top + 3.5),
                    Pos2::new(x, top + 7.0),
                ],
                ink.secondary,
                Stroke::NONE,
            ));
            if x > label_end + 6.0 {
                let galley = painter.layout_no_wrap(
                    marker.label.clone(),
                    FontId::proportional(10.5),
                    ink.secondary,
                );
                if x + 10.0 + galley.size().x < plot.right() {
                    label_end = x + 10.0 + galley.size().x;
                    painter.galley(Pos2::new(x + 10.0, top), galley, ink.secondary);
                }
            }
            if pointer.is_some_and(|p| (p.x - x).abs() < 5.0 && p.y >= top && p.y <= top + MARKERS)
            {
                hovered_marker = Some(marker);
            }
        }

        // The tracks.
        let clip_painter = painter.with_clip_rect(Rect::from_min_max(
            Pos2::new(rect.left(), tracks_top),
            rect.right_bottom(),
        ));
        let mut y = tracks_top - view.scroll;
        let pulse = super::pulse(ui);
        let mut hovered_clip: Option<(ClipKey, Rect)> = None;
        let mut hovered_track: Option<String> = None;
        let mut hovered_leap: Option<String> = None;
        #[cfg(test)]
        view.chips.clear();
        let mut asks: Vec<Ask2> = Vec::new();
        let chosen_clip = view.clip.clone();
        let angel_working = |god: &str, being: Option<u64>| {
            model.archon(god).is_some_and(|archon| {
                archon
                    .angels
                    .iter()
                    .any(|a| being.is_none_or(|b| b == a.id) && a.cell == Cell::Working)
            })
        };
        for (index, (row, height)) in rows.iter().enumerate() {
            let band =
                Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), *height));
            y += height;
            if band.bottom() < tracks_top || band.top() > rect.bottom() {
                continue;
            }
            let header = Rect::from_min_max(band.left_top(), Pos2::new(lanes_left, band.bottom()));
            let lane = Rect::from_min_max(
                Pos2::new(lanes_left, band.top()),
                Pos2::new(plot.right(), band.bottom()),
            );
            let p = &clip_painter;
            let key = row.key(model);
            let node = atlas.and_then(|atlas| atlas.find(key));
            // How the part's time ran over the visible range, from where its
            // history is kept: never a guess before that.
            let horizon = match (atlas, node) {
                (Some(atlas), Some(node)) => atlas.time().horizon_of(&node.chain),
                _ => None,
            };
            let segments = match (atlas, node) {
                (Some(atlas), Some(node)) => {
                    atlas.segments(node.id, start.max(horizon.unwrap_or(0)), end.min(now))
                }
                _ => Vec::new(),
            };
            let tracks_clip = clip_painter.clip_rect();
            match *row {
                Row::Aeon(a) => {
                    let aeon = &model.aeons[a];
                    p.rect_filled(band, 0.0, crate::theme::blend(ink.ground, ink.fill, 0.6));
                    p.hline(band.x_range(), band.top(), Stroke::new(1.0, ink.rule));
                    let open = !folded.contains(&aeon.id);
                    let fold = Rect::from_center_size(
                        Pos2::new(header.left() + 14.0, header.center().y),
                        Vec2::splat(16.0),
                    );
                    chevron(p, fold.center(), open, ink.mid);
                    if ui
                        .interact(fold, ui.id().with(("loom-fold", a)), Sense::click())
                        .clicked()
                    {
                        asks.push(Ask2::Fold(aeon.id.clone()));
                    }
                    let name_x = picked_mark(
                        p,
                        picked.contains(&aeon.key),
                        Pos2::new(header.left() + 26.0, header.center().y),
                        ink,
                    );
                    let chip = header_chip(
                        ui,
                        ink,
                        atlas,
                        node,
                        header.right() - 58.0,
                        header.center().y,
                        tracks_clip,
                        ("loom-aeon-tempo", a),
                    );
                    let chip_left = chip
                        .as_ref()
                        .map_or(header.right() - 60.0, |(r, _)| r.rect.left());
                    #[cfg(test)]
                    if let Some((r, _)) = &chip {
                        view.chips.push((key.clone(), r.rect));
                    }
                    if let Some((r, scope)) = chip {
                        if r.clicked() {
                            asks.push(Ask2::TempoOpen(scope, r.rect));
                        }
                    }
                    let counts = aeon.counts();
                    let tally = p.text(
                        Pos2::new(chip_left - 6.0, header.center().y),
                        Align2::RIGHT_CENTER,
                        format!("{} · {}", aeon.archons.len(), counts.total()),
                        FontId::monospace(10.5),
                        ink.faint,
                    );
                    let room = ((tally.left() - 6.0 - name_x) / 7.4).max(4.0) as usize;
                    p.text(
                        Pos2::new(name_x, header.center().y),
                        Align2::LEFT_CENTER,
                        clip(&aeon.name, room.min(18)),
                        kaos_system::ui::theme::semibold(13.0),
                        ink.ink,
                    );
                    let hit = ui.interact(
                        Rect::from_min_max(
                            header.left_top() + Vec2::new(24.0, 0.0),
                            Pos2::new(chip_left - 2.0, header.bottom()),
                        ),
                        ui.id().with(("loom-aeon-head", a)),
                        Sense::click(),
                    );
                    if hit.clicked() {
                        asks.push(Ask2::Pick(aeon.key.clone(), modifiers));
                    }
                    if hit.secondary_clicked() {
                        view.menu = Some(Target::Clock(aeon.key.clone()));
                    }
                    // M holds every Archon of the Aeon; S solos them all.
                    let all_held = !aeon.archons.is_empty() && aeon.archons.iter().all(|g| g.held);
                    let all_solo = !aeon.archons.is_empty()
                        && aeon.archons.iter().all(|g| solo.contains(&g.id));
                    let m = Rect::from_min_size(
                        Pos2::new(header.right() - 54.0, header.center().y - 9.0),
                        Vec2::new(20.0, 18.0),
                    );
                    let s = m.translate(Vec2::new(24.0, 0.0));
                    if toggle(
                        ui,
                        ink,
                        m,
                        ui.id().with(("loom-aeon-m", a)),
                        "M",
                        all_held,
                        ink.warning(),
                        "Mute the Aeon: hold new work in every Archon of it",
                    ) {
                        for archon in &aeon.archons {
                            if archon.held == all_held {
                                asks.push(Ask2::Mute(archon.id.clone()));
                            }
                        }
                    }
                    if toggle(
                        ui,
                        ink,
                        s,
                        ui.id().with(("loom-aeon-s", a)),
                        "S",
                        all_solo,
                        ink.focus(),
                        "Solo the Aeon: show only its Archons",
                    ) {
                        for archon in &aeon.archons {
                            if solo.contains(&archon.id) == all_solo {
                                asks.push(Ask2::Solo(archon.id.clone()));
                            }
                        }
                    }
                    // The folder's lane: every turn of its Archons, flattened.
                    for turn in session.clips.iter().filter(|c| c.aeon == aeon.id) {
                        let live = turn.live(angel_working(&turn.key.god, turn.key.being));
                        let (x0, x1) = (x_of(turn.start()), x_of(turn.drawn_end(live, now)));
                        if x1 < lane.left() || x0 > lane.right() {
                            continue;
                        }
                        let (_, edge) = clip_tone(turn.outcome, live, ink);
                        let bar = Rect::from_min_max(
                            Pos2::new(x0.max(lane.left()), lane.center().y - 3.0),
                            Pos2::new(x1.min(lane.right()).max(x0 + 2.0), lane.center().y + 3.0),
                        );
                        p.rect_filled(bar, 1.0, crate::theme::blend(ink.ground, edge, 0.55));
                    }
                    for (universe, at, thread) in &session.loose {
                        if universe == &aeon.id && *at >= start && *at <= end {
                            let x = x_of(*at);
                            p.vline(
                                x,
                                (lane.bottom() - 7.0)..=(lane.bottom() - 2.0),
                                Stroke::new(1.0, thread.colour(ink)),
                            );
                        }
                    }
                    paint_still(p, lane, &segments, start, &x_of, ink);
                }
                Row::Archon(a, g) => {
                    let archon = &model.aeons[a].archons[g];
                    let counts = archon.counts();
                    let chosen = chosen_key(&archon.key);
                    if index % 2 == 0 {
                        p.rect_filled(lane, 0.0, crate::theme::blend(ink.ground, ink.fill, 0.18));
                    }
                    p.rect_filled(
                        header,
                        0.0,
                        if chosen {
                            ink.wash(State::Info)
                        } else {
                            ink.chrome
                        },
                    );
                    p.hline(
                        band.x_range(),
                        band.top(),
                        Stroke::new(1.0, crate::theme::blend(ink.ground, ink.rule, 0.8)),
                    );
                    // The colour strip: the loudest state in the household.
                    let strip = if counts.of(Cell::Failed) > 0 {
                        ink.danger
                    } else if counts.of(Cell::Working) > 0 {
                        ink.accent
                    } else if archon.held || counts.of(Cell::Held) > 0 {
                        ink.warning()
                    } else {
                        crate::theme::blend(ink.chrome, ink.mid, 0.4)
                    };
                    p.rect_filled(
                        Rect::from_min_size(
                            header.left_top() + Vec2::new(0.0, 1.0),
                            Vec2::new(4.0, header.height() - 2.0),
                        ),
                        0.0,
                        strip,
                    );
                    let opened = opened.contains(&archon.id);
                    let disclose = Rect::from_center_size(
                        Pos2::new(header.left() + 16.0, header.top() + 15.0),
                        Vec2::splat(16.0),
                    );
                    chevron(p, disclose.center(), opened, ink.mid);
                    if ui
                        .interact(disclose, ui.id().with(("loom-open", a, g)), Sense::click())
                        .on_hover_text("Show each Angel on its own lane")
                        .clicked()
                    {
                        asks.push(Ask2::Open(archon.id.clone()));
                    }
                    let name_x = picked_mark(
                        p,
                        picked.contains(&archon.key),
                        Pos2::new(header.left() + 28.0, header.top() + 15.0),
                        ink,
                    );
                    let tall = band.height() >= 46.0;
                    let buttons_top = if tall {
                        header.bottom() - 24.0
                    } else {
                        header.center().y - 9.0
                    };
                    // Its clock, left of M S A.
                    let chip = header_chip(
                        ui,
                        ink,
                        atlas,
                        node,
                        header.right() - 86.0,
                        buttons_top + 9.0,
                        tracks_clip,
                        ("loom-track-tempo", a, g),
                    );
                    let chip_left = chip
                        .as_ref()
                        .map_or(header.right() - 86.0, |(r, _)| r.rect.left());
                    #[cfg(test)]
                    if let Some((r, _)) = &chip {
                        view.chips.push((key.clone(), r.rect));
                    }
                    if let Some((r, scope)) = chip {
                        if r.clicked() {
                            asks.push(Ask2::TempoOpen(scope, r.rect));
                        }
                    }
                    let name_room = if tall {
                        header.right() - 18.0
                    } else {
                        chip_left - 4.0
                    };
                    let fits = |right: f32, x: f32, per: f32| ((right - x) / per).max(4.0) as usize;
                    p.text(
                        Pos2::new(name_x, header.top() + 8.0),
                        Align2::LEFT_TOP,
                        clip(&archon.name, fits(name_room, name_x, 7.6).min(20)),
                        kaos_system::ui::theme::medium(13.0),
                        ink.ink,
                    );
                    let lead = archon
                        .angels
                        .iter()
                        .find(|a| a.manager)
                        .map_or("", |a| a.model.as_str());
                    if tall {
                        // The model's line meets the chip's row: it ends before it.
                        p.text(
                            Pos2::new(header.left() + 28.0, header.top() + 26.0),
                            Align2::LEFT_TOP,
                            clip(
                                if lead.is_empty() {
                                    "default model"
                                } else {
                                    lead
                                },
                                fits(chip_left - 6.0, header.left() + 28.0, 5.8).min(20),
                            ),
                            FontId::monospace(9.5),
                            ink.faint,
                        );
                    }
                    let hit = ui.interact(
                        Rect::from_min_max(
                            header.left_top() + Vec2::new(26.0, 0.0),
                            Pos2::new(chip_left - 2.0, header.bottom()),
                        ),
                        ui.id().with(("loom-track-head", a, g)),
                        Sense::click(),
                    );
                    if hit.clicked() {
                        asks.push(Ask2::Pick(archon.key.clone(), modifiers));
                    }
                    if hit.secondary_clicked() {
                        view.menu = Some(Target::Track(archon.id.clone()));
                    }
                    let m = Rect::from_min_size(
                        Pos2::new(header.right() - 82.0, buttons_top),
                        Vec2::new(20.0, 18.0),
                    );
                    let s = m.translate(Vec2::new(23.0, 0.0));
                    let arm = s.translate(Vec2::new(23.0, 0.0));
                    if toggle(
                        ui,
                        ink,
                        m,
                        ui.id().with(("loom-m", a, g)),
                        "M",
                        archon.held,
                        ink.warning(),
                        "Mute: hold this Archon's new work (M)",
                    ) {
                        asks.push(Ask2::Mute(archon.id.clone()));
                    }
                    if toggle(
                        ui,
                        ink,
                        s,
                        ui.id().with(("loom-s", a, g)),
                        "S",
                        solo.contains(&archon.id),
                        ink.focus(),
                        "Solo: show only soloed tracks — nothing else stops (S)",
                    ) {
                        asks.push(Ask2::Solo(archon.id.clone()));
                    }
                    if toggle(
                        ui,
                        ink,
                        arm,
                        ui.id().with(("loom-a", a, g)),
                        "A",
                        archon.auto,
                        ink.accent,
                        "Arm: Auto — the Archon coordinates its objective without asking",
                    ) {
                        asks.push(Ask2::Arm(archon.id.clone()));
                    }
                    // Its meter: voices at work in the household.
                    let level = if counts.total() == 0 {
                        0.0
                    } else {
                        counts.of(Cell::Working) as f32 / counts.total() as f32
                    };
                    let meter = Rect::from_min_size(
                        Pos2::new(header.right() - 12.0, header.top() + 6.0),
                        Vec2::new(6.0, header.height() - 12.0),
                    );
                    super::transport::meter(p, meter, level, 0.0, ink);
                    // Its clips, packed into as many voices as fit.
                    let turns: Vec<&Clip> = session
                        .clips
                        .iter()
                        .filter(|c| c.key.god == archon.id)
                        .collect();
                    let voices = (((lane.height() - 8.0) / 11.0).floor() as usize).max(1);
                    let mut ends = vec![0.0f32; voices];
                    for turn in turns {
                        let live = turn.live(angel_working(&turn.key.god, turn.key.being));
                        let (x0, x1) = (x_of(turn.start()), x_of(turn.drawn_end(live, now)));
                        if x1 < lane.left() || x0 > lane.right() {
                            continue;
                        }
                        let voice = ends.iter().position(|e| *e <= x0).unwrap_or(voices - 1);
                        ends[voice] = x1 + 1.0;
                        let h = (lane.height() - 8.0) / voices as f32;
                        let r = Rect::from_min_max(
                            Pos2::new(x0.max(lane.left()), lane.top() + 4.0 + h * voice as f32),
                            Pos2::new(
                                x1.min(lane.right()).max(x0 + 3.0),
                                lane.top() + 4.0 + h * (voice + 1) as f32 - 1.5,
                            ),
                        );
                        let angel = turn
                            .key
                            .being
                            .and_then(|b| archon.angels.iter().find(|a| a.id == b));
                        let name = angel.map_or("", |a| a.name.as_str());
                        paint_clip(
                            p,
                            r,
                            turn,
                            live,
                            chosen_clip.as_ref() == Some(&turn.key),
                            name,
                            ink,
                            pulse,
                        );
                        if pointer.is_some_and(|q| r.contains(q)) {
                            hovered_clip = Some((turn.key.clone(), r));
                        }
                    }
                    paint_still(p, lane, &segments, start, &x_of, ink);
                    if pointer.is_some_and(|q| lane.contains(q)) {
                        hovered_track = Some(archon.id.clone());
                    }
                }
                Row::Angel(a, g, n) => {
                    let archon = &model.aeons[a].archons[g];
                    let angel = &archon.angels[n];
                    let chosen = chosen_key(&angel.key);
                    p.rect_filled(
                        header,
                        0.0,
                        if chosen {
                            ink.wash(State::Info)
                        } else {
                            crate::theme::blend(ink.chrome, ink.fill, 0.25)
                        },
                    );
                    p.hline(
                        lane.x_range(),
                        band.top(),
                        Stroke::new(1.0, crate::theme::blend(ink.ground, ink.rule, 0.45)),
                    );
                    picked_mark(
                        p,
                        picked.contains(&angel.key),
                        Pos2::new(header.left() + 16.0, header.center().y),
                        ink,
                    );
                    let cell = Rect::from_center_size(
                        Pos2::new(header.left() + 38.0, header.center().y),
                        Vec2::splat(10.0),
                    );
                    paint_cell(
                        p,
                        cell,
                        angel,
                        ink,
                        if angel.cell == Cell::Working {
                            pulse
                        } else {
                            0.0
                        },
                    );
                    let chip = header_chip(
                        ui,
                        ink,
                        atlas,
                        node,
                        header.right() - 8.0,
                        header.center().y,
                        tracks_clip,
                        ("loom-angel-tempo", a, g, n),
                    );
                    let chip_left = chip
                        .as_ref()
                        .map_or(header.right() - 8.0, |(r, _)| r.rect.left());
                    #[cfg(test)]
                    if let Some((r, _)) = &chip {
                        view.chips.push((key.clone(), r.rect));
                    }
                    if let Some((r, scope)) = chip {
                        if r.clicked() {
                            asks.push(Ask2::TempoOpen(scope, r.rect));
                        }
                    }
                    let model_text = p.text(
                        Pos2::new(chip_left - 6.0, header.center().y),
                        Align2::RIGHT_CENTER,
                        clip(&angel.model, 12),
                        FontId::monospace(9.0),
                        ink.faint,
                    );
                    let room = ((model_text.left() - 6.0 - (header.left() + 50.0)) / 6.4).max(4.0)
                        as usize;
                    p.text(
                        Pos2::new(header.left() + 50.0, header.center().y),
                        Align2::LEFT_CENTER,
                        clip(&angel.name, room.min(16)),
                        FontId::proportional(12.0),
                        ink.ink,
                    );
                    let hit = ui
                        .interact(
                            Rect::from_min_max(
                                header.left_top(),
                                Pos2::new(chip_left - 2.0, header.bottom()),
                            ),
                            ui.id().with(("loom-angel-head", a, g, n)),
                            Sense::click(),
                        )
                        .on_hover_text(super::angel_tip(angel));
                    if hit.clicked() {
                        asks.push(Ask2::Pick(angel.key.clone(), modifiers));
                    }
                    if hit.secondary_clicked() {
                        view.menu = Some(Target::Clock(angel.key.clone()));
                    }
                    for turn in session
                        .clips
                        .iter()
                        .filter(|c| c.key.god == archon.id && c.key.being == Some(angel.id))
                    {
                        let live = turn.live(angel.cell == Cell::Working);
                        let (x0, x1) = (x_of(turn.start()), x_of(turn.drawn_end(live, now)));
                        if x1 < lane.left() || x0 > lane.right() {
                            continue;
                        }
                        let r = Rect::from_min_max(
                            Pos2::new(x0.max(lane.left()), lane.top() + 3.0),
                            Pos2::new(x1.min(lane.right()).max(x0 + 3.0), lane.bottom() - 3.0),
                        );
                        paint_clip(
                            p,
                            r,
                            turn,
                            live,
                            chosen_clip.as_ref() == Some(&turn.key),
                            "",
                            ink,
                            pulse,
                        );
                        if pointer.is_some_and(|q| r.contains(q)) {
                            hovered_clip = Some((turn.key.clone(), r));
                        }
                    }
                    paint_still(p, lane, &segments, start, &x_of, ink);
                    if pointer.is_some_and(|q| lane.contains(q)) {
                        hovered_track = Some(archon.id.clone());
                    }
                }
                Row::Tempo(..) => {
                    let indent = match *row {
                        Row::Tempo(_, None, _) => 26.0,
                        Row::Tempo(_, Some(_), None) => 28.0,
                        _ => 50.0,
                    };
                    p.rect_filled(header, 0.0, crate::theme::blend(ink.chrome, ink.fill, 0.15));
                    p.rect_filled(lane, 0.0, crate::theme::blend(ink.ground, ink.fill, 0.08));
                    p.hline(
                        band.x_range(),
                        band.top(),
                        Stroke::new(1.0, crate::theme::blend(ink.ground, ink.rule, 0.45)),
                    );
                    let shut = Rect::from_center_size(
                        Pos2::new(header.right() - 16.0, header.center().y),
                        Vec2::splat(16.0),
                    );
                    p.text(
                        shut.center(),
                        Align2::CENTER_CENTER,
                        "×",
                        FontId::proportional(13.0),
                        ink.faint,
                    );
                    if ui
                        .interact(
                            shut,
                            ui.id().with(("loom-tempo-shut", index)),
                            Sense::click(),
                        )
                        .on_hover_text("Hide this tempo lane")
                        .clicked()
                    {
                        asks.push(Ask2::TempoLane(key.clone()));
                    }
                    let (Some(atlas), Some(node)) = (atlas, node) else {
                        p.text(
                            Pos2::new(header.left() + indent, header.center().y),
                            Align2::LEFT_CENTER,
                            "TEMPO · reading…",
                            FontId::monospace(9.5),
                            ink.faint,
                        );
                        continue;
                    };
                    p.text(
                        Pos2::new(header.left() + indent, header.top() + 7.0),
                        Align2::LEFT_TOP,
                        "TEMPO",
                        FontId::monospace(9.5),
                        ink.faint,
                    );
                    let pace = super::tempo::Pace::of(atlas, node.scope(), now);
                    p.text(
                        Pos2::new(header.left() + indent, header.bottom() - 7.0),
                        Align2::LEFT_BOTTOM,
                        clip(&format!("{} · {}", node.title(), pace.chip()), 26),
                        FontId::proportional(10.5),
                        ink.mid,
                    );
                    let lane_view = TempoView {
                        lane,
                        start,
                        end,
                        now,
                        horizon,
                        x_of: &x_of,
                    };
                    let hint = paint_tempo_lane(p, &lane_view, &segments, facts, node, ink);
                    // The stretch at the playhead, and nothing else, can be bent here.
                    if let Some(bent) = tempo_handle(
                        ui,
                        p,
                        &lane_view,
                        &segments,
                        node,
                        atlas,
                        reach,
                        &mut view.bend,
                        key,
                        ink,
                    ) {
                        asks.push(Ask2::Issue(bent));
                    }
                    if let Some(q) = pointer {
                        if let Some((_, text)) = hint
                            .into_iter()
                            .find(|(at, _)| (q.x - at.x).abs() < 7.0 && (q.y - at.y).abs() < 9.0)
                        {
                            hovered_leap = Some(text);
                        }
                    }
                }
            }
        }
        if rows.is_empty() {
            painter.text(
                Pos2::new(plot.center().x, tracks_top + 60.0),
                Align2::CENTER_CENTER,
                if solo.is_empty() {
                    "No Archon here yet — ask Abraxas to found one."
                } else {
                    "Nothing soloed is here."
                },
                kaos_system::ui::theme::editorial(16.0),
                ink.mid,
            );
        }

        // The selection, the cursor and the playhead, over everything.
        if let Some((a, b)) = view.selection {
            let (x0, x1) = (
                x_of(a.min(b)).max(plot.left()),
                x_of(a.max(b)).min(plot.right()),
            );
            if x1 > x0 {
                painter.rect_filled(
                    Rect::from_min_max(Pos2::new(x0, rect.top()), Pos2::new(x1, rect.bottom())),
                    0.0,
                    crate::theme::blend(ink.ground, ink.focus(), 0.12).gamma_multiply(0.55),
                );
                painter.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(x0, rect.top() + RULER - 6.0),
                        Pos2::new(x1, rect.top() + RULER - 1.0),
                    ),
                    1.0,
                    ink.focus(),
                );
            }
        }
        if let Some(at) = view.cursor.filter(|at| *at >= start && *at <= end) {
            let x = x_of(at);
            painter.vline(
                x,
                (rect.top() + 2.0)..=rect.bottom(),
                Stroke::new(1.0, ink.focus()),
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(x - 5.0, rect.top() + 2.0),
                    Pos2::new(x + 5.0, rect.top() + 2.0),
                    Pos2::new(x, rect.top() + 9.0),
                ],
                ink.focus(),
                Stroke::NONE,
            ));
        }
        if now >= start && now <= end + 1_000 {
            let x = x_of(now).min(plot.right());
            painter.vline(
                x,
                (rect.top() + RULER - 10.0)..=rect.bottom(),
                Stroke::new(1.5, ink.accent),
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(x - 6.0, rect.top() + RULER - 12.0),
                    Pos2::new(x + 6.0, rect.top() + RULER - 12.0),
                    Pos2::new(x, rect.top() + RULER - 4.0),
                ],
                ink.accent,
                Stroke::NONE,
            ));
        }

        // Gestures.
        let on_ruler = |p: Pos2| p.y < rect.top() + RULER && p.x >= plot.left();
        let on_warp = |p: Pos2| warp_band.contains(p);
        if response.drag_started() {
            if let Some(p) = response.interact_pointer_pos() {
                view.drag = Some(if on_ruler(p) {
                    Drag::Select(t_of(p.x))
                } else if on_warp(p) && warp_node.is_some() {
                    Drag::Warp(t_of(p.x))
                } else {
                    Drag::Pan
                });
            }
        }
        // A leap pulled along the warp ruler: how far, in the chain's own
        // time at the pace it runs now, capped at what this Pleroma may leap.
        let warp_pull = |from: u64, to: u64| -> Option<u64> {
            let (atlas, node) = (atlas?, warp_node?);
            let rate = atlas.reading(node.id, now).rate;
            Some(warp_leap(to.saturating_sub(from), rate, reach))
        };
        if let (Some(Drag::Warp(from)), Some(p)) =
            (view.drag, response.interact_pointer_pos().or(pointer))
        {
            let to = t_of(p.x);
            let x0 = x_of(from);
            let band = Rect::from_min_max(
                Pos2::new(x0.min(p.x), warp_band.top() + 1.0),
                Pos2::new(x0.max(p.x), warp_band.bottom() - 1.0),
            );
            painter.rect_filled(
                band,
                2.0,
                crate::theme::blend(ink.ground, ink.focus(), 0.22),
            );
            let text = if to <= from {
                "time does not run back".to_string()
            } else {
                match warp_pull(from, to) {
                    Some(0) | None => "pull further to leap".to_string(),
                    Some(seconds) if seconds >= reach.horizon => {
                        format!("leap +{} · at most", leap_words(seconds))
                    }
                    Some(seconds) => format!("leap +{}", leap_words(seconds)),
                }
            };
            painter.text(
                Pos2::new(p.x + 8.0, warp_band.center().y),
                Align2::LEFT_CENTER,
                text,
                FontId::monospace(10.0),
                ink.focus(),
            );
        }
        if response.dragged() {
            match view.drag {
                Some(Drag::Select(from)) => {
                    if let Some(p) = response.interact_pointer_pos() {
                        view.selection = Some((from, t_of(p.x)));
                    }
                }
                Some(Drag::Pan) => {
                    let d = response.drag_delta();
                    view.pan(-f64::from(d.x) / f64::from(plot.width()) * span as f64, now);
                    view.scroll -= d.y;
                }
                // Drawn as it is pulled, above; asked for on release.
                Some(Drag::Warp(_)) | None => {}
            }
        }
        if response.drag_stopped() {
            if let (Some(Drag::Warp(from)), Some(p)) = (view.drag, response.interact_pointer_pos())
            {
                let to = t_of(p.x);
                if let Some(seconds) = warp_pull(from, to).filter(|s| *s > 0 && to > from) {
                    asks.push(Ask2::Issue(Command::Tempo {
                        scope: warp_scope.clone(),
                        change: Change::Leap(seconds),
                    }));
                }
            } else if let Some((a, b)) = view.selection {
                if a.abs_diff(b) < 1_000 {
                    view.selection = None;
                } else {
                    view.selection = Some((a.min(b), a.max(b)));
                    *bottom = Bottom::Events;
                }
            }
            view.drag = None;
        }
        if response.clicked() {
            if let Some(p) = response.interact_pointer_pos() {
                if on_ruler(p) || on_warp(p) {
                    view.cursor = Some(t_of(p.x));
                } else if let Some((key, _)) = &hovered_clip {
                    let being = key.being.map_or(Key::God(key.god.clone()), |b| {
                        Key::Being(key.god.clone(), b)
                    });
                    asks.push(Ask2::SelectClip(key.clone(), being));
                } else if let Some(god) = &hovered_track {
                    asks.push(Ask2::Select(Key::God(god.clone())));
                }
            }
        }
        if response.double_clicked() {
            if let Some(root) = hovered_clip
                .as_ref()
                .and_then(|(key, _)| model.archon(&key.god))
                .map(|a| a.root.clone())
            {
                asks.push(Ask2::OpenGod(root));
            } else if pointer.is_some_and(on_ruler) {
                view.selection = None;
            }
        }
        if response.secondary_clicked() {
            view.menu = hovered_clip
                .as_ref()
                .map(|(key, _)| Target::Clip(key.clone()))
                .or_else(|| hovered_track.clone().map(Target::Track));
        }
        if let Some(Drag::Pan) = view.drag {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if pointer.is_some_and(on_ruler) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        } else if pointer.is_some_and(on_warp) && warp_node.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeEast);
        } else if hovered_clip.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        // Hover: what a clip or a rite was.
        if let Some((key, _)) = &hovered_clip {
            if let Some(turn) = session.find(key) {
                let live = turn.live(angel_working(&turn.key.god, turn.key.being));
                let archon = model.archon(&turn.key.god);
                let angel = turn
                    .key
                    .being
                    .and_then(|b| archon.and_then(|a| a.angels.iter().find(|x| x.id == b)));
                let title = format!(
                    "{}{}",
                    angel.map_or_else(|| "A turn".to_string(), |a| a.name.clone()),
                    archon.map_or_else(String::new, |a| format!(" · {}", a.name))
                );
                let state = turn.word(live);
                let when = format!(
                    "{} → {}",
                    crate::timestamp::millis(turn.start())
                        .get(11..19)
                        .unwrap_or_default(),
                    turn.end.map_or_else(
                        || if live { "now".into() } else { "?".into() },
                        |e| crate::timestamp::millis(e)
                            .get(11..19)
                            .unwrap_or_default()
                            .to_string()
                    ),
                );
                let text = turn
                    .closed
                    .as_ref()
                    .or(turn.opened.as_ref())
                    .map(|f| f.text.clone())
                    .unwrap_or_default();
                response.clone().on_hover_ui_at_pointer(|ui| {
                    ui.set_max_width(360.0);
                    ui.label(
                        egui::RichText::new(title)
                            .font(kaos_system::ui::theme::medium(13.0))
                            .color(ink.ink),
                    );
                    ui.label(
                        egui::RichText::new(format!("{state} · {when}"))
                            .size(11.5)
                            .color(ink.mid),
                    );
                    if !text.trim().is_empty() {
                        ui.label(
                            egui::RichText::new(clip(text.trim(), 240))
                                .size(12.0)
                                .color(ink.mid),
                        );
                    }
                    ui.label(
                        egui::RichText::new(
                            "Double-click opens the God · right-click for controls",
                        )
                        .size(10.5)
                        .color(ink.faint),
                    );
                });
            }
        } else if let Some(text) = hovered_leap {
            response.clone().on_hover_ui_at_pointer(|ui| {
                ui.set_max_width(360.0);
                ui.label(egui::RichText::new(text).size(12.0).color(ink.ink));
            });
        } else if let (Some(q), Some(atlas), Some(node), None) =
            (pointer.filter(|q| on_warp(*q)), atlas, warp_node, view.drag)
        {
            let at = t_of(q.x);
            let reading = atlas.reading(node.id, at);
            let pace = if reading.frozen() {
                "stands still".to_string()
            } else {
                format!("×{}", rate_label(reading.rate))
            };
            let read = crate::timestamp::millis(reading.now);
            let wall = crate::timestamp::millis(at);
            response.clone().on_hover_ui_at_pointer(|ui| {
                ui.set_max_width(360.0);
                ui.label(
                    egui::RichText::new(format!(
                        "{} reads {}",
                        node.title(),
                        read.get(5..19).unwrap_or(&read)
                    ))
                    .font(kaos_system::ui::theme::medium(12.5))
                    .color(ink.ink),
                );
                ui.label(
                    egui::RichText::new(format!(
                        "wall {} · {pace}",
                        wall.get(11..19).unwrap_or(&wall)
                    ))
                    .size(11.5)
                    .color(ink.mid),
                );
                ui.label(
                    egui::RichText::new("Drag forward to leap its time ahead · it asks first")
                        .size(10.5)
                        .color(ink.faint),
                );
            });
        } else if let Some(marker) = hovered_marker {
            let fact = marker.fact.clone();
            response.clone().on_hover_ui_at_pointer(|ui| {
                ui.set_max_width(360.0);
                ui.label(
                    egui::RichText::new(format!("{} {} {}", fact.subject, fact.verb, fact.object))
                        .font(kaos_system::ui::theme::medium(13.0))
                        .color(ink.secondary),
                );
                ui.label(
                    egui::RichText::new(crate::timestamp::millis(fact.at))
                        .size(11.0)
                        .color(ink.faint),
                );
                if !fact.text.trim().is_empty() {
                    ui.label(
                        egui::RichText::new(clip(fact.text.trim(), 240))
                            .size(12.0)
                            .color(ink.mid),
                    );
                }
            });
        }

        // The context menu, for whatever was right-clicked.
        let menu = view.menu.clone();
        response.context_menu(|ui| match &menu {
            Some(Target::Clip(key)) => {
                let Some(archon) = model.archon(&key.god) else {
                    return;
                };
                let angel = key
                    .being
                    .and_then(|b| archon.angels.iter().find(|a| a.id == b));
                ui.label(
                    egui::RichText::new(angel.map_or(archon.name.as_str(), |a| a.name.as_str()))
                        .strong(),
                );
                if let Some(angel) = angel {
                    if ui.button("Focus this Angel").clicked() {
                        asks.push(Ask2::Select(angel.key.clone()));
                        ui.close_menu();
                    }
                    if ui
                        .button("Charge…")
                        .on_hover_text("Give it a message; it wakes to act on it")
                        .clicked()
                    {
                        asks.push(Ask2::Charge {
                            god: archon.id.clone(),
                            being: angel.id,
                            label: angel.name.clone(),
                            universe: archon.universe.clone(),
                        });
                        ui.close_menu();
                    }
                    ui.separator();
                    for (action, label, tip) in [
                        ("retry", "Retry the turn", "Run its last assignment again"),
                        (
                            if angel.cell == Cell::Held {
                                "resume"
                            } else {
                                "pause"
                            },
                            if angel.cell == Cell::Held {
                                "Resume"
                            } else {
                                "Pause"
                            },
                            "Pause or resume it and its branch",
                        ),
                        ("stop", "Stop", "Stop it and its branch"),
                    ] {
                        if ui.button(label).on_hover_text(tip).clicked() {
                            asks.push(Ask2::Order(
                                archon.root.clone(),
                                crate::god::Order::Agent {
                                    id: angel.id,
                                    action: action.into(),
                                },
                            ));
                            ui.close_menu();
                        }
                    }
                    ui.separator();
                }
                if let Some(turn) = session.find(key) {
                    if ui.button("Select its time").clicked() {
                        let live = turn.end.is_none();
                        view.selection = Some((turn.start(), turn.drawn_end(live, now)));
                        *bottom = Bottom::Events;
                        ui.close_menu();
                    }
                }
                if ui.button("Open the God").clicked() {
                    asks.push(Ask2::OpenGod(archon.root.clone()));
                    ui.close_menu();
                }
            }
            Some(Target::Track(god)) => {
                let Some(archon) = model.archon(god) else {
                    return;
                };
                ui.label(egui::RichText::new(&archon.name).strong());
                if ui
                    .button(if archon.held {
                        "Unmute (release new work)"
                    } else {
                        "Mute (hold new work)"
                    })
                    .clicked()
                {
                    asks.push(Ask2::Mute(archon.id.clone()));
                    ui.close_menu();
                }
                if ui
                    .button(if solo.contains(&archon.id) {
                        "Unsolo"
                    } else {
                        "Solo"
                    })
                    .clicked()
                {
                    asks.push(Ask2::Solo(archon.id.clone()));
                    ui.close_menu();
                }
                if ui
                    .button(if archon.auto {
                        "Disarm (Auto off)"
                    } else {
                        "Arm (Auto on)"
                    })
                    .clicked()
                {
                    asks.push(Ask2::Arm(archon.id.clone()));
                    ui.close_menu();
                }
                ui.separator();
                if let Some(lead) = archon.angels.iter().find(|a| a.manager) {
                    if ui.button("Charge the lead…").clicked() {
                        asks.push(Ask2::Charge {
                            god: archon.id.clone(),
                            being: lead.id,
                            label: lead.name.clone(),
                            universe: archon.universe.clone(),
                        });
                        ui.close_menu();
                    }
                }
                if ui
                    .button(if opened.contains(&archon.id) {
                        "Hide Angel lanes"
                    } else {
                        "Show Angel lanes"
                    })
                    .clicked()
                {
                    asks.push(Ask2::Open(archon.id.clone()));
                    ui.close_menu();
                }
                clock_items(ui, &archon.key, atlas, view, &mut asks);
                if ui.button("Open the God").clicked() {
                    asks.push(Ask2::OpenGod(archon.root.clone()));
                    ui.close_menu();
                }
            }
            Some(Target::Clock(key)) => {
                let title = atlas
                    .and_then(|a| a.find(key))
                    .map_or_else(|| "Its clock".to_string(), Node::title);
                ui.label(egui::RichText::new(title).strong());
                clock_items(ui, key, atlas, view, &mut asks);
            }
            None => {
                ui.label(egui::RichText::new("Right-click a clip or a track").color(ink.faint));
            }
        });

        for ask in asks {
            match ask {
                Ask2::Select(key) => self.loom_select(key),
                Ask2::Pick(key, modifiers) => self.loom_pick(key, modifiers),
                Ask2::TempoOpen(scope, from) => self.loom_tempo_open(scope, from, ui.ctx()),
                Ask2::TempoLane(key) => self.loom.arrange.toggle_tempo(key),
                Ask2::Issue(command) => {
                    // Refused or done, the status bar says which.
                    let _ = self.issue(command);
                }
                Ask2::SelectClip(clip, key) => {
                    self.loom.arrange.clip = Some(clip);
                    self.loom.bottom = Bottom::Clip;
                    self.loom_select(key);
                }
                Ask2::Fold(id) => {
                    if !self.loom.folded.remove(&id) {
                        self.loom.folded.insert(id);
                    }
                }
                Ask2::Open(id) => {
                    if !self.loom.opened.remove(&id) {
                        self.loom.opened.insert(id);
                    }
                }
                Ask2::Mute(id) => self.loom_mute(&id),
                Ask2::Solo(id) => self.loom_solo(&id),
                Ask2::Arm(id) => self.loom_arm(&id),
                Ask2::OpenGod(root) => self.requests.push(Request::OpenGod(root)),
                Ask2::Order(root, order) => self.order(&root, order),
                Ask2::Charge {
                    god,
                    being,
                    label,
                    universe,
                } => {
                    self.ask(Ask::Charge {
                        god,
                        being,
                        label,
                        universe,
                    });
                }
            }
        }
    }
}

/// One clip: a rounded body in its outcome's wash, a solid top edge, and its
/// name where there is room.
#[allow(clippy::too_many_arguments)]
fn paint_clip(
    p: &egui::Painter,
    r: Rect,
    turn: &Clip,
    live: bool,
    chosen: bool,
    name: &str,
    k: Ink,
    pulse: f32,
) {
    let (fill, edge) = clip_tone(turn.outcome, live, k);
    p.rect(
        r,
        3.0,
        fill,
        Stroke::new(1.0, crate::theme::blend(fill, edge, 0.55)),
    );
    p.rect_filled(
        Rect::from_min_size(r.left_top(), Vec2::new(r.width(), 2.5_f32.min(r.height()))),
        1.5,
        edge,
    );
    if live {
        p.circle_filled(
            Pos2::new(r.right(), r.center().y),
            2.5 + pulse * 1.5,
            k.accent,
        );
    }
    if r.width() > 34.0 && r.height() >= 10.0 {
        let words = if name.is_empty() {
            turn.word(live).to_string()
        } else {
            format!("{name} · {}", turn.word(live))
        };
        let fits = ((r.width() - 8.0) / 5.6) as usize;
        p.with_clip_rect(r).text(
            Pos2::new(r.left() + 4.0, r.center().y + 1.0),
            Align2::LEFT_CENTER,
            clip(&words, fits.max(3)),
            FontId::proportional((r.height() - 2.0).clamp(8.5, 11.0)),
            k.ink,
        );
    }
    if chosen {
        p.rect_stroke(r.expand(1.5), 4.0, Stroke::new(1.6, k.focus()));
    }
}

/// The tempo chip of a header's clock, right-aligned to `right` and centred
/// on `y`, clipped to the tracks. `None` until the Atlas holds the part.
#[allow(clippy::too_many_arguments)]
fn header_chip(
    ui: &mut egui::Ui,
    k: Ink,
    atlas: Option<&Atlas>,
    node: Option<&Node>,
    right: f32,
    y: f32,
    clip_rect: Rect,
    id: impl std::hash::Hash,
) -> Option<(egui::Response, Scope)> {
    let node = node?;
    let area = Rect::from_min_max(Pos2::new(right - 120.0, y - 9.0), Pos2::new(right, y + 9.0));
    if !clip_rect.intersects(area) {
        return None;
    }
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id)
            .max_rect(area)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    child.set_clip_rect(clip_rect.intersect(ui.clip_rect()));
    let scope = node.scope().clone();
    Some((tempo_chip(&mut child, k, atlas, &scope), scope))
}

/// The mark of a picked header: a filled square with a check, so a pick
/// never rests on colour alone. Returns where the name starts after it.
fn picked_mark(p: &egui::Painter, on: bool, at: Pos2, k: Ink) -> f32 {
    if !on {
        return at.x;
    }
    let r = Rect::from_min_size(Pos2::new(at.x, at.y - 6.0), Vec2::splat(12.0));
    p.rect_filled(r, 3.0, k.focus());
    let c = r.center();
    p.line_segment(
        [c + Vec2::new(-3.2, 0.2), c + Vec2::new(-0.8, 2.6)],
        Stroke::new(1.6, k.on_accent()),
    );
    p.line_segment(
        [c + Vec2::new(-0.8, 2.6), c + Vec2::new(3.4, -2.6)],
        Stroke::new(1.6, k.on_accent()),
    );
    at.x + 17.0
}

/// Over a track's clips, where its time stood still: dimmed and hatched
/// from the moment it froze, an edge where the freeze began.
fn paint_still(
    p: &egui::Painter,
    lane: Rect,
    segments: &[Segment],
    start: u64,
    x_of: &dyn Fn(u64) -> f32,
    k: Ink,
) {
    for segment in segments.iter().filter(|s| s.frozen_by.is_some()) {
        let (x0, x1) = (
            x_of(segment.from).max(lane.left()),
            x_of(segment.to).min(lane.right()),
        );
        if x1 - x0 < 0.5 {
            continue;
        }
        let r = Rect::from_min_max(
            Pos2::new(x0, lane.top() + 1.0),
            Pos2::new(x1, lane.bottom()),
        );
        p.rect_filled(r, 0.0, k.ground.gamma_multiply(0.55));
        hatch(p, r, crate::theme::blend(k.ground, k.mid, 0.3), 7.0);
        if segment.from > start {
            p.vline(x0, r.y_range(), Stroke::new(1.5, k.focus()));
        }
        if x1 - x0 > 70.0 && lane.height() >= 22.0 {
            p.text(
                Pos2::new(x0 + 6.0, lane.top() + 4.0),
                Align2::LEFT_TOP,
                "frozen",
                FontId::monospace(9.5),
                k.focus(),
            );
        }
    }
}

/// Hatch what is before a clock's horizon: history it let go, never drawn
/// as though it ran at ×1.
fn paint_trimmed(
    p: &egui::Painter,
    band: Rect,
    horizon: Option<u64>,
    start: u64,
    x_of: &dyn Fn(u64) -> f32,
    k: Ink,
) {
    let Some(horizon) = horizon.filter(|h| *h > start) else {
        return;
    };
    let x = x_of(horizon).min(band.right());
    let r = Rect::from_min_max(band.left_top(), Pos2::new(x, band.bottom()));
    if r.width() < 1.0 {
        return;
    }
    hatch(p, r, crate::theme::blend(k.ground, k.rule, 0.8), 5.0);
    if r.width() > 60.0 {
        let text = p.layout_no_wrap("trimmed".into(), FontId::monospace(9.5), k.faint);
        let at = Pos2::new(
            r.right() - text.size().x - 6.0,
            r.center().y - text.size().y * 0.5,
        );
        p.rect_filled(
            Rect::from_min_size(at, text.size()).expand(2.0),
            2.0,
            k.ground,
        );
        p.galley(at, text, k.faint);
    }
}

/// The warp ruler: ticks in the chain's own time. Where it runs fast they
/// crowd, where it stands they are gone, at a leap the ruler breaks.
fn paint_warp(
    p: &egui::Painter,
    band: Rect,
    atlas: &Atlas,
    node: &Node,
    (start, end): (u64, u64),
    x_of: &dyn Fn(u64) -> f32,
    k: Ink,
) {
    p.rect_filled(band, 0.0, crate::theme::blend(k.ground, k.fill, 0.3));
    let horizon = atlas.time().horizon_of(&node.chain);
    paint_trimmed(p, band, horizon, start, x_of, k);
    let from = start.max(horizon.unwrap_or(0));
    let segments = atlas.segments(node.id, from, end);
    let span = end.saturating_sub(start).max(1);
    let step = tick_step(span);
    let px_per_ms = band.width() / span as f32;
    let mut label_end = f32::MIN;
    for segment in &segments {
        let (x0, x1) = (x_of(segment.from), x_of(segment.to));
        // A leap: the ruler breaks, and says how far.
        if segment.leap_ms > 0 && segment.from > from && x0 >= band.left() && x0 <= band.right() {
            p.rect_filled(
                Rect::from_min_max(
                    Pos2::new(x0 - 3.0, band.top()),
                    Pos2::new(x0 + 3.0, band.bottom()),
                ),
                0.0,
                k.ground,
            );
            for dx in [-3.0, 3.0] {
                p.line_segment(
                    [
                        Pos2::new(x0 + dx - 2.0, band.bottom() - 2.0),
                        Pos2::new(x0 + dx + 2.0, band.top() + 2.0),
                    ],
                    Stroke::new(1.2, k.secondary),
                );
            }
            p.text(
                Pos2::new(x0 + 6.0, band.bottom() - 2.0),
                Align2::LEFT_BOTTOM,
                format!("+{}", leap_words(segment.leap_ms / 1000)),
                FontId::monospace(9.0),
                k.secondary,
            );
            label_end = label_end.max(x0 + 40.0);
        }
        if segment.frozen_by.is_some() {
            let r = Rect::from_min_max(
                Pos2::new(x0.max(band.left()), band.top() + 4.0),
                Pos2::new(x1.min(band.right()), band.bottom() - 4.0),
            );
            if r.width() > 1.0 {
                hatch(p, r, crate::theme::blend(k.ground, k.mid, 0.25), 6.0);
                if r.width() > 70.0 {
                    p.text(
                        Pos2::new(r.left() + 6.0, band.center().y),
                        Align2::LEFT_CENTER,
                        "stands still",
                        FontId::monospace(9.5),
                        k.focus(),
                    );
                }
            }
        } else {
            // Its own ms per wall ms: the ticks' spacing shrinks by it.
            let gap = step as f32 * px_per_ms / segment.rate as f32;
            let thin = (3.0 / gap).ceil().max(1.0) as u64;
            let local_from = segment.reads;
            let local_to = segment.reads + segment.lived();
            let offset = local_offset(local_from);
            let mut tick =
                ((local_from as i64 + offset).div_euclid(step as i64) + 1) * step as i64 - offset;
            let mut n = 0u64;
            while tick >= 0 && (tick as u64) <= local_to {
                let local = tick as u64;
                let wall = segment.from as f64 + (local - local_from) as f64 / segment.rate;
                let x = x_of(wall as u64);
                if x >= band.left() && x <= band.right() && n.is_multiple_of(thin) {
                    let major = n.is_multiple_of(thin * 4) || gap * thin as f32 > 40.0;
                    let h = if major { 7.0 } else { 4.0 };
                    p.vline(
                        x,
                        (band.bottom() - h)..=(band.bottom() - 1.0),
                        Stroke::new(1.0, if major { k.mid } else { k.rule }),
                    );
                    if x > label_end + 10.0 && x + 34.0 < band.right() {
                        let galley = p.layout_no_wrap(
                            tick_label(local, step),
                            FontId::monospace(9.5),
                            k.mid,
                        );
                        let w = galley.size().x;
                        p.galley(Pos2::new(x + 3.0, band.top() + 2.0), galley, k.mid);
                        label_end = x + 3.0 + w;
                    }
                }
                tick += step as i64;
                n += 1;
            }
        }
    }
}

/// A leap as a person reads it, exactly: "1h", "1h 13m", "2d 6h".
fn leap_words(seconds: u64) -> String {
    let parts: Vec<String> = [
        (seconds / 86_400, "d"),
        (seconds % 86_400 / 3_600, "h"),
        (seconds % 3_600 / 60, "m"),
    ]
    .iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, unit)| format!("{n}{unit}"))
    .collect();
    if parts.is_empty() || !seconds.is_multiple_of(60) {
        time::span(seconds)
    } else {
        parts.join(" ")
    }
}

/// How far a drag of `wall_ms` along the warp ruler leaps the chain: that
/// much of its own time at the pace it runs now (the wall's while it stands
/// still), in whole minutes, capped at the farthest leap `reach` takes.
fn warp_leap(wall_ms: u64, rate: f64, reach: Window) -> u64 {
    let rate = if rate > 0.0 { rate } else { 1.0 };
    let seconds = (wall_ms as f64 * rate / 1000.0) as u64 / 60 * 60;
    seconds.min(reach.horizon)
}

/// What a tempo lane draws over.
struct TempoView<'a> {
    lane: Rect,
    start: u64,
    end: u64,
    now: u64,
    horizon: Option<u64>,
    x_of: &'a dyn Fn(u64) -> f32,
}

/// The log2 axis a lane's step line is drawn on: at least two octaves each
/// way, more when the stretches in view go further.
fn octave_range(segments: &[Segment]) -> (f64, f64) {
    segments
        .iter()
        .filter(|s| s.frozen_by.is_none())
        .fold((-2.0_f64, 2.0_f64), |(lo, hi), s| {
            let o = s.rate.log2();
            (lo.min(o.floor()), hi.max(o.ceil()))
        })
}

fn octave_y(lane: Rect, (lo, hi): (f64, f64), octave: f64) -> f32 {
    let t = ((octave - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
    lane.bottom() - 6.0 - t * (lane.height() - 12.0)
}

/// A tempo lane: the pace of a part's clock against the wall as a step
/// line on a log2 axis, frozen stretches hatched, leaps marked ▲ and what
/// was let go hatched "trimmed". Returns each leap marker's place and what
/// its hover says.
fn paint_tempo_lane(
    p: &egui::Painter,
    v: &TempoView<'_>,
    segments: &[Segment],
    facts: &[Fact],
    node: &Node,
    k: Ink,
) -> Vec<(Pos2, String)> {
    let lane = v.lane;
    let range = octave_range(segments);
    let unit = octave_y(lane, range, 0.0);
    // The ×1 rule, and the axis's ends.
    let mut x = lane.left();
    while x < lane.right() {
        p.hline(
            x..=(x + 4.0).min(lane.right()),
            unit,
            Stroke::new(1.0, crate::theme::blend(k.ground, k.rule, 0.8)),
        );
        x += 8.0;
    }
    for (octave, at) in [(range.1, lane.top() + 2.0), (range.0, lane.bottom() - 12.0)] {
        p.text(
            Pos2::new(lane.left() + 3.0, at),
            Align2::LEFT_TOP,
            format!("×{}", rate_label(2f64.powf(octave))),
            FontId::monospace(8.5),
            k.faint,
        );
    }
    paint_trimmed(p, lane, v.horizon, v.start, v.x_of, k);
    let mut marks = Vec::new();
    let mut last: Option<(f32, f32)> = None;
    let mut label_end = lane.left() + 30.0;
    for segment in segments {
        let (x0, x1) = (
            (v.x_of)(segment.from).max(lane.left()),
            (v.x_of)(segment.to).min(lane.right()),
        );
        if segment.frozen_by.is_some() {
            let r = Rect::from_min_max(
                Pos2::new(x0, lane.top() + 2.0),
                Pos2::new(x1, lane.bottom() - 2.0),
            );
            if r.width() > 0.5 {
                hatch(p, r, crate::theme::blend(k.ground, k.focus(), 0.35), 6.0);
                p.hline(
                    r.x_range(),
                    lane.bottom() - 3.0,
                    Stroke::new(2.0, k.focus()),
                );
                if r.width() > 50.0 {
                    let by = segment
                        .frozen_by
                        .as_ref()
                        .filter(|by| *by != node.scope())
                        .map_or(String::new(), |by| format!(" · {}", by.describe()));
                    p.with_clip_rect(r.intersect(p.clip_rect())).text(
                        Pos2::new(r.left() + 6.0, lane.top() + 4.0),
                        Align2::LEFT_TOP,
                        format!("frozen{by}"),
                        FontId::monospace(9.5),
                        k.focus(),
                    );
                }
            }
            last = None;
        } else {
            let y = octave_y(lane, range, segment.rate.log2());
            if let Some((px, py)) = last {
                if (px - x0).abs() < 1.5 {
                    p.vline(x0, py.min(y)..=py.max(y), Stroke::new(1.6, k.accent));
                }
            }
            p.hline(x0..=x1, y, Stroke::new(1.8, k.accent));
            if x1 - x0 > 30.0 && x0 > label_end {
                let text = if (segment.own.value() - segment.rate).abs() < 1e-9 {
                    format!("×{}", segment.own.label())
                } else {
                    format!("×{}→×{}", segment.own.label(), rate_label(segment.rate))
                };
                let galley = p.layout_no_wrap(text, FontId::monospace(9.5), k.ink);
                let at = if y - lane.top() > 14.0 {
                    Pos2::new(x0 + 4.0, y - 13.0)
                } else {
                    Pos2::new(x0 + 4.0, y + 3.0)
                };
                label_end = at.x + galley.size().x + 6.0;
                p.galley(at, galley, k.ink);
            }
            last = Some((x1, y));
        }
        if segment.leap_ms > 0 && segment.from >= v.start && segment.from <= v.end {
            let x = (v.x_of)(segment.from);
            let base = lane.bottom() - 2.0;
            p.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(x, base - 8.0),
                    Pos2::new(x + 5.0, base),
                    Pos2::new(x - 5.0, base),
                ],
                k.secondary,
                Stroke::NONE,
            ));
            p.vline(
                x,
                (lane.top() + 2.0)..=(base - 8.0),
                Stroke::new(1.0, crate::theme::blend(k.ground, k.secondary, 0.6)),
            );
            let keys: Vec<String> = node.chain.iter().map(Scope::key).collect();
            let fact = facts
                .iter()
                .rev()
                .filter(|f| {
                    f.verb == "bent time"
                        && keys.contains(&f.subject)
                        && f.at.abs_diff(segment.from) <= 120_000
                })
                .min_by_key(|f| f.at.abs_diff(segment.from));
            let when = crate::timestamp::millis(segment.from);
            let mut text = format!(
                "Leapt +{} at {}",
                leap_words(segment.leap_ms / 1000),
                when.get(11..19).unwrap_or(&when)
            );
            if let Some(fact) = fact {
                text.push_str(&format!(
                    "\n{} — by {}",
                    fact.object,
                    if fact.text.trim().is_empty() {
                        "someone unrecorded"
                    } else {
                        fact.text.trim()
                    }
                ));
            }
            text.push_str("\nA leap moves a clock ahead at once; time does not run back.");
            marks.push((Pos2::new(x, base - 4.0), text));
        }
    }
    marks
}

/// The handle on the stretch at the playhead: dragged up or down it
/// previews the clock an octave per notch, snapped to the rates this
/// Pleroma allows; released, it gives the command that sets it. Frozen, or
/// with the playhead out of view, there is no handle.
#[allow(clippy::too_many_arguments)]
fn tempo_handle(
    ui: &mut egui::Ui,
    p: &egui::Painter,
    v: &TempoView<'_>,
    segments: &[Segment],
    node: &Node,
    atlas: &Atlas,
    reach: Window,
    bend: &mut Option<Bend>,
    key: &Key,
    k: Ink,
) -> Option<Command> {
    let lane = v.lane;
    if v.now < v.start || v.now > v.end + 1_000 {
        return None;
    }
    let segment = segments
        .last()
        .filter(|s| s.to + 1_000 >= v.now && s.frozen_by.is_none())?;
    let own = atlas
        .time()
        .clock(node.scope())
        .map_or(Rate::ONE, time::Clock::rate);
    let range = octave_range(segments);
    let x = (v.x_of)(v.now).min(lane.right()) - 10.0;
    let y = octave_y(lane, range, segment.rate.log2());
    let grip = Rect::from_center_size(Pos2::new(x, y), Vec2::new(14.0, 12.0));
    let response = ui.interact(
        grip,
        ui.id().with(("loom-tempo-handle", key)),
        Sense::drag(),
    );
    let rates = reach.rates();
    if response.drag_started() {
        *bend = Some(Bend {
            key: key.clone(),
            own,
            dragged: 0.0,
            preview: own,
        });
    }
    let mut issued = None;
    if response.dragged() {
        if let Some(b) = bend.as_mut().filter(|b| &b.key == key) {
            b.dragged += response.drag_delta().y;
            let steps = (-b.dragged / OCTAVE_PX).round() as i32;
            let target = (b.own.octaves().round() as i32 + steps) as f64;
            // The nearest rate the Pleroma allows: its detents run in octaves.
            b.preview = rates
                .iter()
                .copied()
                .min_by(|r1, r2| {
                    (r1.octaves() - target)
                        .abs()
                        .total_cmp(&(r2.octaves() - target).abs())
                })
                .unwrap_or(Rate::ONE);
        }
    }
    if response.drag_stopped() {
        if let Some(b) = bend.take().filter(|b| &b.key == key) {
            if b.preview != b.own {
                issued = Some(Command::Tempo {
                    scope: node.scope().clone(),
                    change: Change::Dilate(b.preview),
                });
            }
        }
    }
    let preview = bend
        .as_ref()
        .filter(|b| &b.key == key)
        .map(|b| b.preview)
        .filter(|r| *r != own);
    if let Some(preview) = preview {
        let effective = segment.rate / own.value() * preview.value();
        let py = octave_y(lane, range, effective.log2());
        let x0 = (v.x_of)(segment.from).max(lane.left());
        let mut dx = x0;
        while dx < x {
            p.hline(dx..=(dx + 5.0).min(x), py, Stroke::new(1.6, k.focus()));
            dx += 9.0;
        }
        let text = format!("×{} → ×{} · release to set", own.label(), preview.label());
        p.text(
            Pos2::new(x - 14.0, py - 3.0),
            Align2::RIGHT_BOTTOM,
            text,
            FontId::monospace(10.0),
            k.focus(),
        );
    }
    let active = response.hovered() || response.dragged();
    let fill = if active { k.focus() } else { k.chrome };
    p.rect(grip, 3.0, fill, Stroke::new(1.2, k.focus()));
    for dy in [-2.5, 0.0, 2.5] {
        p.hline(
            (grip.left() + 3.5)..=(grip.right() - 3.5),
            grip.center().y + dy,
            Stroke::new(1.0, if active { k.on_accent() } else { k.focus() }),
        );
    }
    let tip = if reach.open() {
        format!(
            "Drag up or down to bend {}'s own rate (now ×{}); release sets it",
            node.title(),
            own.label()
        )
    } else {
        reach
            .admits(&Change::Dilate(Rate::ONE))
            .err()
            .unwrap_or_default()
    };
    response
        .on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::ResizeVertical);
    issued
}

/// The clock items of a header's menu: its tempo lane and its popover.
fn clock_items(
    ui: &mut egui::Ui,
    key: &Key,
    atlas: Option<&Atlas>,
    view: &View,
    asks: &mut Vec<Ask2>,
) {
    ui.separator();
    let angel = matches!(key, Key::Being(..));
    if ui
        .button(if view.tempo_shown(key, angel) {
            "Hide tempo lane"
        } else {
            "Show tempo lane"
        })
        .clicked()
    {
        asks.push(Ask2::TempoLane(key.clone()));
        ui.close_menu();
    }
    if let Some(scope) = atlas.and_then(|atlas| atlas.scope_of(key)) {
        if ui
            .button("Tempo…")
            .on_hover_text("Bend this clock: rate, freeze, leap")
            .clicked()
        {
            let from = ui.min_rect();
            asks.push(Ask2::TempoOpen(scope, from));
            ui.close_menu();
        }
    }
}

/// The transport's pulse: six hours of the chronicle as a small area, with
/// failures marked under it.
pub(super) fn sparkline(painter: &egui::Painter, rect: Rect, facts: &[Fact], k: Ink) {
    let end = now_ms();
    let span = 6 * HOUR;
    let start = end - span;
    let bins = 48usize;
    let mut all = vec![0usize; bins];
    let mut failed = vec![0usize; bins];
    for fact in facts.iter().filter(|f| f.at >= start) {
        let bin = ((((fact.at - start) as f64) / span as f64) * bins as f64) as usize;
        let bin = bin.min(bins - 1);
        all[bin] += 1;
        if Thread::of(&fact.verb) == Thread::Failure {
            failed[bin] += 1;
        }
    }
    let total: usize = all.iter().sum();
    painter.text(
        rect.left_top(),
        Align2::LEFT_TOP,
        "PULSE · 6H",
        FontId::monospace(9.5),
        k.faint,
    );
    painter.text(
        rect.right_top(),
        Align2::RIGHT_TOP,
        counted(total, "event", "events"),
        FontId::proportional(10.5),
        k.mid,
    );
    let area = Rect::from_min_max(
        rect.left_top() + Vec2::new(0.0, 16.0),
        rect.right_bottom() - Vec2::new(0.0, 5.0),
    );
    painter.hline(area.x_range(), area.bottom(), Stroke::new(1.0, k.rule));
    let peak = all.iter().copied().max().unwrap_or(0).max(1) as f32;
    let w = area.width() / (bins - 1) as f32;
    let points: Vec<Pos2> = all
        .iter()
        .enumerate()
        .map(|(b, n)| {
            Pos2::new(
                area.left() + w * b as f32,
                area.bottom() - *n as f32 / peak * area.height(),
            )
        })
        .collect();
    if total > 0 {
        for pair in points.windows(2) {
            painter.add(egui::Shape::convex_polygon(
                vec![
                    pair[0],
                    pair[1],
                    Pos2::new(pair[1].x, area.bottom()),
                    Pos2::new(pair[0].x, area.bottom()),
                ],
                crate::theme::blend(k.ground, k.secondary, 0.16),
                Stroke::NONE,
            ));
        }
        painter.add(egui::Shape::line(points, Stroke::new(1.3, k.secondary)));
    } else {
        painter.text(
            area.center(),
            Align2::CENTER_CENTER,
            "quiet",
            kaos_system::ui::theme::editorial(12.0),
            k.faint,
        );
    }
    for (b, n) in failed.iter().enumerate() {
        if *n > 0 {
            let x = area.left() + w * b as f32;
            painter.line_segment(
                [
                    Pos2::new(x, area.bottom() + 1.0),
                    Pos2::new(x, area.bottom() + 4.0),
                ],
                Stroke::new(2.0, k.danger),
            );
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn fact(at: u64, god: &str, subject: &str, verb: &str) -> Fact {
        Fact {
            at,
            universe: "origin".into(),
            god: god.into(),
            subject: subject.into(),
            verb: verb.into(),
            object: String::new(),
            weight: 1,
            text: String::new(),
        }
    }

    #[test]
    fn ticks_stay_few_at_every_zoom() {
        for span in [5 * MINUTE, HOUR, 6 * HOUR, DAY, 7 * DAY, 30 * DAY] {
            let step = tick_step(span);
            assert!(span / step <= 12 || step == 7 * DAY, "{span} by {step}");
        }
    }

    #[test]
    fn verbs_thread_where_a_reader_expects() {
        assert_eq!(Thread::of("dispatched"), Thread::Work);
        assert_eq!(Thread::of("invoked:worker"), Thread::Work);
        assert_eq!(Thread::of("answered"), Thread::Outcome);
        assert_eq!(Thread::of("failed"), Thread::Failure);
        assert_eq!(Thread::of("charged"), Thread::Rite);
        assert_eq!(Thread::of("decreed"), Thread::Rite);
    }

    /// The arrangement's time case in `loom_shots`: the fixture's clocks,
    /// every tempo lane open over the leapt and the frozen Archon (soloed),
    /// a still Angel's lane too, the warp ruler on the leapt Archon, and two
    /// Archons picked.
    pub(crate) fn shot(studio: &mut Studio, name: &str, n: usize) {
        if name != "arrange-time" {
            return;
        }
        let now = now_ms() / MINUTE * MINUTE;
        if n == 0 {
            crate::multiverse::loom::atlas::tests::pin_time_fixture(studio);
        }
        // Who bent what, as the chronicle tells it: the leap's hover names it.
        let bent = |at: u64, subject: &str, object: &str| Fact {
            at,
            universe: "kenoma".into(),
            god: String::new(),
            subject: subject.into(),
            verb: "bent time".into(),
            object: object.into(),
            weight: 1,
            text: "loom".into(),
        };
        studio.loom.facts.extend([
            bent(now - 180 * MINUTE, "aeon:kenoma", "aeon kenoma runs at ×2"),
            bent(
                now - 60 * MINUTE,
                "archon:kenoma-0",
                "archon kenoma-0 leaps 1h",
            ),
            bent(
                now - 40 * MINUTE,
                "archon:kenoma-1",
                "archon kenoma-1 freezes",
            ),
        ]);
        studio.loom.facts.sort_by_key(|f| f.at);
        if n == 21 {
            let view = &mut studio.loom.arrange;
            view.show(now - 4 * HOUR, now, now);
            view.tempo_all = true;
            view.tempo_lanes.insert(Key::Being("kenoma-1".into(), 10));
            studio
                .loom
                .solo
                .extend(["kenoma-0".to_string(), "kenoma-1".to_string()]);
            studio.loom.opened.remove("kenoma-0");
            studio.loom.opened.insert("kenoma-1".into());
            studio.loom_pick(Key::God("kenoma-1".into()), egui::Modifiers::CTRL);
            studio.loom_select(Key::God("kenoma-0".into()));
        }
    }

    /// A pull along the warp ruler leaps the chain's own time at the pace it
    /// runs: whole minutes, the wall's pace while it stands, and never past
    /// what the Pleroma may leap.
    #[test]
    fn a_warp_pull_leaps_what_the_chain_lives_capped_at_the_horizon() {
        let reach = Window::at(1);
        assert_eq!(warp_leap(10 * MINUTE, 1.0, reach), 600);
        assert_eq!(
            warp_leap(10 * MINUTE, 4.0, reach),
            2_400,
            "fast time leaps further per pull"
        );
        assert_eq!(
            warp_leap(10 * MINUTE + 59_000, 1.0, reach),
            600,
            "whole minutes"
        );
        assert_eq!(
            warp_leap(10 * MINUTE, 0.0, reach),
            600,
            "frozen: the wall's pace"
        );
        assert_eq!(
            warp_leap(30 * DAY, 64.0, reach),
            reach.horizon,
            "capped at the window's horizon"
        );
        assert_eq!(
            warp_leap(30 * DAY, 1.0, Window::at(6)),
            0,
            "nothing at the bottom of the chain"
        );
    }

    #[test]
    fn tempo_lanes_open_per_track_and_all_at_once() {
        let mut view = View::default();
        let archon = Key::God("kenoma-0".into());
        let angel = Key::Being("kenoma-0".into(), 10);
        assert!(!view.tempo_shown(&archon, false));
        view.toggle_tempo(archon.clone());
        assert!(view.tempo_shown(&archon, false));
        view.toggle_tempo(archon.clone());
        assert!(!view.tempo_shown(&archon, false));
        view.tempo_all = true;
        assert!(view.tempo_shown(&archon, false));
        assert!(
            !view.tempo_shown(&angel, true),
            "an Angel's lane opens only on its own"
        );
        view.toggle_tempo(angel.clone());
        assert!(view.tempo_shown(&angel, true));
    }

    /// Over the time fixture: the frozen Archon's lane is still from the
    /// moment it froze, the leapt Archon's tempo lane marks its leap with
    /// who bent it, and the log2 axis spans what is in view.
    #[test]
    fn tempo_lanes_draw_the_fixture_as_it_ran() {
        use crate::multiverse::loom::atlas::tests::pin_time_fixture;
        let store = std::env::temp_dir().join(format!(
            "kaos-loom-tempo-lane-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&store).unwrap();
        let mut studio = Studio::open_in(store.clone());
        super::super::tests::populate(&mut studio, &store);
        pin_time_fixture(&mut studio);
        let atlas = studio.loom.atlas.clone().unwrap();
        let now = now_ms() / MINUTE * MINUTE;
        let (start, end) = (now - 3 * HOUR, now);
        // Frozen forty minutes ago, and still.
        let frozen = atlas.find(&Key::God("kenoma-1".into())).unwrap();
        let segments = atlas.segments(frozen.id, start, end);
        let still = segments
            .iter()
            .find(|s| s.frozen_by.is_some())
            .expect("a frozen stretch");
        assert_eq!(still.from, now - 40 * MINUTE);
        assert_eq!(still.to, end);
        // Kenoma ×2 for the whole view: two octaves each way covers it.
        assert_eq!(octave_range(&segments), (-2.0, 2.0));
        // The leap, with who bent it.
        let leapt = atlas.find(&Key::God("kenoma-0".into())).unwrap();
        let segments = atlas.segments(leapt.id, start, end);
        let leap_at = now - 60 * MINUTE;
        assert!(
            segments
                .iter()
                .any(|s| s.from == leap_at && s.leap_ms == 3_600_000),
            "+1h of its own time: {segments:?}"
        );
        let facts = vec![Fact {
            at: leap_at + 400,
            universe: "kenoma".into(),
            god: String::new(),
            subject: "archon:kenoma-0".into(),
            verb: "bent time".into(),
            object: "archon kenoma-0 leaps 1h".into(),
            weight: 1,
            text: "loom".into(),
        }];
        let ctx = egui::Context::default();
        let mut marks = Vec::new();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            let lane = Rect::from_min_size(Pos2::new(200.0, 100.0), Vec2::new(900.0, TEMPO_LANE));
            let x_of = |at: u64| {
                lane.left()
                    + (at.saturating_sub(start)) as f32 / (end - start) as f32 * lane.width()
            };
            let view = TempoView {
                lane,
                start,
                end,
                now,
                horizon: None,
                x_of: &x_of,
            };
            marks = paint_tempo_lane(
                &painter,
                &view,
                &segments,
                &facts,
                leapt,
                Ink::in_mode(true),
            );
        });
        assert_eq!(marks.len(), 1, "one leap in view");
        assert!(marks[0].1.starts_with("Leapt +1h"), "{}", marks[0].1);
        assert!(marks[0].1.contains("by loom"), "{}", marks[0].1);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    /// The whole page draws over the time fixture with every tempo lane
    /// open, and a header's chip opens the popover on its clock.
    #[test]
    fn the_arrangement_draws_time_and_its_chips_open_the_popover() {
        use crate::multiverse::loom::atlas::tests::pin_time_fixture;
        let store = std::env::temp_dir().join(format!(
            "kaos-loom-arrange-time-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&store).unwrap();
        let mut studio = Studio::open_in(store.clone());
        super::super::tests::populate(&mut studio, &store);
        pin_time_fixture(&mut studio);
        studio.loom.arrange.tempo_all = true;
        studio
            .loom
            .folded
            .extend(["origin".to_string(), "ledger".to_string()]);
        studio.loom.opened.insert("kenoma-0".into());
        studio
            .loom
            .arrange
            .toggle_tempo(Key::Being("kenoma-0".into(), 10));
        studio.loom.page = super::super::Page::Arrange;
        let ink = Ink::in_mode(false);
        let ctx = crate::test_context();
        let frame = |studio: &mut Studio, n: u32, events: Vec<egui::Event>| {
            let modifiers = events
                .iter()
                .find_map(|e| {
                    if let egui::Event::PointerButton { modifiers, .. } = e {
                        Some(*modifiers)
                    } else {
                        None
                    }
                })
                .unwrap_or_default();
            let input = egui::RawInput {
                modifiers,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1680.0, 1000.0))),
                time: Some(1.0 + f64::from(n) * 0.1),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| studio.ui(ui, ink));
            });
        };
        // Everything open: every kind of row draws.
        for n in 0..2 {
            frame(&mut studio, n, Vec::new());
        }
        assert!(
            studio
                .loom
                .arrange
                .chips
                .iter()
                .any(|(k, _)| *k == Key::Being("kenoma-0".into(), 10)),
            "Angels carry chips: {:?}",
            studio.loom.arrange.chips
        );
        assert!(
            studio
                .loom
                .arrange
                .chips
                .iter()
                .any(|(k, _)| *k == Key::Universe("kenoma".into())),
            "Aeons carry chips"
        );
        // Only the frozen Archon: click its chip.
        studio.loom.solo.insert("kenoma-1".into());
        frame(&mut studio, 2, Vec::new());
        frame(&mut studio, 3, Vec::new());
        let chip = studio
            .loom
            .arrange
            .chips
            .iter()
            .find(|(k, _)| *k == Key::God("kenoma-1".into()))
            .map(|(_, r)| *r)
            .expect("the frozen Archon's chip");
        let at = chip.center();
        frame(&mut studio, 4, vec![egui::Event::PointerMoved(at)]);
        frame(
            &mut studio,
            5,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        frame(
            &mut studio,
            6,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let open = studio.loom.tempo.as_ref().map(|p| p.scope.clone());
        assert_eq!(
            open,
            Some(Scope::Archon("kenoma-1".into())),
            "the chip opened its clock's popover"
        );
        // A Ctrl-click on the header picks it beside the selection, and the
        // pick is marked; a plain click picks it alone.
        studio.loom.tempo = None;
        studio.loom_select(Key::God("kenoma-0".into()));
        let head = Pos2::new(chip.left() - 30.0, chip.center().y);
        let ctrl = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        let click = |studio: &mut Studio, n: u32, modifiers: egui::Modifiers| {
            frame(studio, n, vec![egui::Event::PointerMoved(head)]);
            frame(
                studio,
                n + 1,
                vec![egui::Event::PointerButton {
                    pos: head,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers,
                }],
            );
            frame(
                studio,
                n + 2,
                vec![egui::Event::PointerButton {
                    pos: head,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers,
                }],
            );
        };
        click(&mut studio, 7, ctrl);
        let picked: Vec<Key> = studio.loom.picked.iter().cloned().collect();
        assert_eq!(
            picked,
            vec![Key::God("kenoma-0".into()), Key::God("kenoma-1".into())]
        );
        click(&mut studio, 10, egui::Modifiers::NONE);
        assert!(studio.loom.picked.is_empty());
        assert_eq!(studio.selected, Some(Key::God("kenoma-1".into())));
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    /// Turns are paired the way the chronicle tells them: handed out, then
    /// answered or failed; handed out again before an answer ends the first;
    /// an answer with no start is still a clip; rites are markers; facts no
    /// Archon owns are loose.
    #[test]
    fn the_chronicle_pairs_into_turns() {
        let store = std::env::temp_dir().join(format!("kaos-loom-pair-{}", std::process::id()));
        std::fs::create_dir_all(&store).unwrap();
        let mut studio = Studio::open_in(store.clone());
        super::super::tests::populate(&mut studio, &store);
        let model = super::super::model_of(&studio.universes, &studio.world, &studio.grove);
        let facts = vec![
            fact(1_000, "origin-0", "10", "dispatched"),
            fact(9_000, "origin-0", "10", "answered"),
            fact(10_000, "origin-0", "11", "dispatched"),
            fact(12_000, "origin-0", "11", "dispatched"),
            fact(20_000, "origin-0", "11", "failed"),
            fact(30_000, "origin-0", "12", "answered"),
            fact(31_000, "-", "Origin", "decreed"),
            fact(32_000, "nobody", "x", "answered"),
        ];
        let session = Session::pair(&model, &facts);
        let of = |being: u64| {
            session
                .clips
                .iter()
                .filter(|c| c.key.being == Some(being))
                .collect::<Vec<_>>()
        };
        assert_eq!(of(10).len(), 1);
        assert_eq!(of(10)[0].outcome, Outcome::Done);
        assert_eq!(of(10)[0].end, Some(9_000));
        assert_eq!(of(11).len(), 2, "re-dispatch ends the first turn");
        assert_eq!(of(11)[0].end, Some(12_000));
        assert_eq!(of(11)[1].outcome, Outcome::Failed);
        assert_eq!(of(12).len(), 1, "an answer without a start is still a turn");
        assert_eq!(session.markers.len(), 1);
        assert_eq!(session.loose.len(), 1);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }
}
