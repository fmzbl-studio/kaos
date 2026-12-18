//! The Chain panel (`Bottom::Time`): time, as the selection lives it.
//!
//! Four parts, read from the Atlas each frame and never from the disk:
//!
//! - **Chain** — an insert chain from the person down to the selected part:
//!   the person's own reach first, then one cell for each clock above and
//!   including the selection, each with its own rate, the rate so far down
//!   the chain, its depth and the window a being standing there would have,
//!   and the controls to bend it — an octave slower or faster, Freeze or
//!   Thaw, Leap… and Restore. A bar over the cells draws how the rates
//!   multiply on the log2 axis rates are drawn on.
//! - **Bent clocks** — every clock of the Pleroma that is not running with
//!   its parent, each with Restore, and "Restore all…" behind a confirm.
//! - **Eras** — the kept history of one clock (the selection's own, or the
//!   cell clicked last): when each era began by the wall, what the clock
//!   read then, its rate, whether it stood; a trimmed history is hatched and
//!   called a guess, never filled in.
//! - **Next** — what falls due soonest by the wall, said in the being's own
//!   time and the wall's, with what stands still listed as never and the one
//!   shortcut that changes it.
//!
//! Every control here issues a [`Command`] (or opens the tempo popover,
//! which does); the person's reach, not a being's window, is what greys a
//! control, with the framework's own refusal on hover.

use eframe::egui;
use egui::{Align2, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use kaos_universe::atlas::{Atlas, DueKind, NodeId};
use kaos_universe::simulation::Key;
use kaos_universe::time::{self, Change, Rate, Scope, Window};

use super::command::Command;
use super::tempo::{hatch, leap_label, pill, rate_label, tempo_chip};
use super::{clip, counted, now_ms};
use crate::multiverse::Studio;
use crate::theme::{blend, Ink, State};

/// How tall the panel under the main area opens: the stock height, or a
/// shot's taller one.
pub(super) fn detail_height() -> f32 {
    #[cfg(test)]
    if let Some(height) = tests::SHOT_HEIGHT.with(std::cell::Cell::get) {
        return height;
    }
    262.0
}

/// What the Chain panel keeps between frames.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Panel {
    /// The clock whose eras are shown; the selection's own when `None`.
    pub(super) focus: Option<Scope>,
    /// "Restore all…" asked: the clocks it would restore, as they were
    /// listed when asked, waiting for the confirm.
    pub(super) confirm: Option<Vec<Scope>>,
}

/// One clock that is not running with its parent.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Bent {
    pub(super) scope: Scope,
    pub(super) title: String,
    pub(super) key: Option<Key>,
    /// How it stands, in a few words: "×2", "frozen at ×1/2", "leapt +1h".
    pub(super) what: String,
    /// The wall moment its current era began, when that can be told.
    pub(super) since: Option<u64>,
    /// Whether Restore would change anything: a clock that only leapt runs
    /// with its parent already, and a leap is never taken back.
    pub(super) restorable: bool,
}

/// One kept era of a clock, as the history table shows it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct EraRow {
    /// The wall moment it began; `None` when the chain above never read it.
    pub(super) wall: Option<u64>,
    /// What the clock read as it began (after any leap then).
    pub(super) reads: u64,
    pub(super) rate: Rate,
    pub(super) frozen: bool,
    /// How far it leapt as it began, in its own ms.
    pub(super) leap_ms: u64,
}

/// The kept history of one clock.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct History {
    pub(super) title: String,
    /// Newest first.
    pub(super) rows: Vec<EraRow>,
    /// Older eras were let go: before `horizon` the history is a guess.
    pub(super) trimmed: bool,
    pub(super) horizon: Option<u64>,
}

/// One line of the forecast.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Next {
    pub(super) key: Option<Key>,
    /// When by the wall; `None` while its time stands still.
    pub(super) wall_at: Option<u64>,
    /// "Archon 0.1 watch in 12m of its time = 3m wall (×4)".
    pub(super) text: String,
    /// The framework's own reason, for the hover.
    pub(super) why: String,
    /// The one change that moves it: Thaw what freezes it, or Freeze it.
    pub(super) fix: Option<(Scope, Change)>,
}

/// A clock reading or a wall moment as "02:01:26".
fn at_clock(ms: u64) -> String {
    let text = crate::timestamp::millis(ms);
    text.get(11..19).map_or(text.clone(), str::to_string)
}

/// Milliseconds as the forecast says them: "12m", "3h", "40s".
fn ms_span(ms: u64) -> String {
    time::span(ms.div_ceil(1_000))
}

/// The leap an era began with, in its own ms.
fn leap_of(clock: &time::Clock, n: usize) -> u64 {
    if n == 0 {
        return 0;
    }
    let era = &clock.eras[n];
    era.base.saturating_sub(clock.local_before(era.at))
}

/// Every clock of the Pleroma not running with its parent, in tree order;
/// clocks of parts no longer in the Atlas last.
pub(super) fn bent_clocks(atlas: &Atlas) -> Vec<Bent> {
    let time = atlas.time();
    let mut out: Vec<(u32, Bent)> = Vec::new();
    for (scope, clock) in time.clocks() {
        let last = clock.eras.len().checked_sub(1);
        let leapt = last.map_or(0, |n| leap_of(clock, n));
        if clock.plain() && leapt == 0 {
            continue;
        }
        let node = atlas.find_scope(scope);
        let rate = clock.rate();
        let what = match (clock.frozen(), rate == Rate::ONE) {
            (true, true) => "frozen".to_string(),
            (true, false) => format!("frozen at ×{}", rate.label()),
            (false, false) => format!("×{}", rate.label()),
            (false, true) => format!("leapt +{}", leap_label(leapt / 1_000)),
        };
        let since = node.zip(clock.eras.last()).and_then(|(node, era)| {
            let above = &node.chain[..node.chain.len().saturating_sub(1)];
            time.wall_of(above, era.at)
        });
        out.push((
            node.map_or(u32::MAX, |n| n.id.0),
            Bent {
                scope: scope.clone(),
                title: node.map_or_else(|| scope.describe(), kaos_universe::atlas::Node::title),
                key: node.and_then(|n| n.key.clone()),
                what,
                since,
                restorable: !clock.plain(),
            },
        ));
    }
    out.sort_by_key(|(order, _)| *order);
    out.into_iter().map(|(_, bent)| bent).collect()
}

/// The kept history of one clock: `None` when the Atlas holds no part
/// keeping it.
pub(super) fn history(atlas: &Atlas, scope: &Scope) -> Option<History> {
    let node = atlas.find_scope(scope)?;
    let time = atlas.time();
    let above = &node.chain[..node.chain.len().saturating_sub(1)];
    let Some(clock) = time.clock(scope) else {
        return Some(History {
            title: node.title(),
            rows: Vec::new(),
            trimmed: false,
            horizon: None,
        });
    };
    let rows = clock
        .eras
        .iter()
        .enumerate()
        .rev()
        .map(|(n, era)| EraRow {
            wall: time.wall_of(above, era.at),
            reads: era.base,
            rate: era.rate,
            frozen: era.frozen,
            leap_ms: leap_of(clock, n),
        })
        .collect();
    Some(History {
        title: node.title(),
        rows,
        trimmed: clock.trimmed(),
        horizon: time.horizon_of(&node.chain),
    })
}

/// What falls due next, soonest first, in words that hold both times.
pub(super) fn next(atlas: &Atlas, now: u64) -> Vec<Next> {
    atlas
        .forecast(now)
        .into_iter()
        .map(|due| {
            let node = atlas.node(due.node);
            let title = node.title();
            let what = match due.kind {
                DueKind::Vigil => "watch",
                DueKind::Genesis => "genesis",
            };
            let reading = atlas.reading(node.id, now);
            let (text, fix) = match due.wall_at {
                None => match reading.frozen_by.clone() {
                    Some(by) => {
                        let name = atlas
                            .find_scope(&by)
                            .map_or_else(|| by.describe(), kaos_universe::atlas::Node::title);
                        (
                            format!("{title} {what}: never — {name} is frozen"),
                            Some((by, Change::Thaw)),
                        )
                    }
                    None => (
                        format!("{title} {what}: never — its time stands still"),
                        None,
                    ),
                },
                Some(at) => {
                    let wall = at.saturating_sub(now);
                    let text = if wall == 0 {
                        format!("{title} {what} due now")
                    } else if (reading.rate - 1.0).abs() < 1e-9 {
                        format!("{title} {what} in {}", ms_span(wall))
                    } else {
                        let own = atlas.time().elapsed(&node.chain, now, at);
                        format!(
                            "{title} {what} in {} of its time = {} wall (×{})",
                            ms_span(own),
                            ms_span(wall),
                            rate_label(reading.rate)
                        )
                    };
                    (text, Some((node.scope().clone(), Change::Freeze)))
                }
            };
            Next {
                key: node.key.clone(),
                wall_at: due.wall_at,
                text,
                why: due.why,
                fix,
            }
        })
        .collect()
}

/// What a click in the panel asked for, done once the frame is drawn.
enum Act {
    Issue(Command),
    Popover(Scope, Rect),
    Focus(Scope),
    Select(Key),
    Ask(Vec<Scope>),
    Confirm(bool),
}

/// Two columns side by side when there is room, one above the other when
/// there is not.
fn pair<T>(
    ui: &mut egui::Ui,
    state: &mut T,
    left: impl FnOnce(&mut egui::Ui, &mut T),
    right: impl FnOnce(&mut egui::Ui, &mut T),
) {
    let width = ui.available_width();
    let gap = 16.0;
    if width < 820.0 {
        ui.vertical(|ui| {
            ui.set_width(width);
            left(ui, state);
        });
        ui.add_space(12.0);
        ui.vertical(|ui| {
            ui.set_width(width);
            right(ui, state);
        });
        return;
    }
    let left_width = ((width - gap) * 0.56).floor();
    ui.horizontal_top(|ui| {
        let spacing = ui.spacing().item_spacing.x;
        ui.vertical(|ui| {
            ui.set_width(left_width);
            left(ui, state);
        });
        ui.add_space((gap - 2.0 * spacing).max(0.0));
        ui.vertical(|ui| {
            ui.set_width(width - gap - left_width);
            right(ui, state);
        });
    });
}

/// A column's heading: a signpost and a quiet note beside it.
fn heading(ui: &mut egui::Ui, k: Ink, title: &str, note: &str) {
    ui.horizontal(|ui| {
        ui.label(crate::kit::signpost(title, k));
        ui.label(RichText::new(note).size(11.5).color(k.faint));
    });
}

/// A pill that is greyed and hatched when `allowed` refuses, saying why.
fn gated(ui: &mut egui::Ui, k: Ink, text: &str, allowed: Result<(), String>, tip: &str) -> bool {
    let response = ui
        .add_enabled_ui(allowed.is_ok(), |ui| pill(ui, k, text, false))
        .inner;
    match allowed {
        Ok(()) => response.on_hover_text(tip).clicked(),
        Err(why) => {
            response.on_disabled_hover_text(why);
            false
        }
    }
}

/// How the chain's rates multiply: a lane for each factor, top first, its
/// arrow running from the product so far to the product with it, on the
/// log2 axis rates are drawn on (×1/64 … ×64); the product lands on the
/// axis under them. A factor at ×1 is a tick, not an arrow. A frozen factor
/// hatches its lane on from where it stands, and the product is "still".
fn multiply_bar(ui: &mut egui::Ui, k: Ink, factors: &[(String, Rate, bool)]) {
    let lane = 7.0;
    let width = ui.available_width();
    let lanes = factors.len().max(1) as f32 * lane;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, lanes + 30.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let left = rect.left() + 30.0;
    let right = rect.right() - 30.0;
    let x_of =
        |octaves: f64| left + ((octaves as f32 + 6.0) / 12.0).clamp(0.0, 1.0) * (right - left);
    let axis_y = rect.top() + lanes + 8.0;
    for octave in (-6..=6).step_by(3) {
        let x = x_of(f64::from(octave));
        let unit = octave == 0;
        painter.vline(
            x,
            rect.top()..=axis_y + 3.0,
            Stroke::new(
                1.0,
                if unit {
                    blend(k.chrome, k.mid, 0.5)
                } else {
                    blend(k.chrome, k.rule, 0.6)
                },
            ),
        );
        painter.text(
            Pos2::new(x, axis_y + 6.0),
            Align2::CENTER_TOP,
            format!("×{}", Rate::of_octaves(octave).label()),
            FontId::monospace(9.0),
            if unit { k.mid } else { k.faint },
        );
    }
    painter.hline(left..=right, axis_y, Stroke::new(1.0, k.rule));
    let mut at = 0.0_f64;
    let mut still: Option<&str> = None;
    let mut tips = Vec::new();
    for (n, (name, rate, frozen)) in factors.iter().enumerate() {
        let y = rect.top() + lane * (n as f32 + 0.5);
        tips.push(if *frozen {
            format!("{name} frozen")
        } else {
            format!("{name} ×{}", rate.label())
        });
        if still.is_some() {
            continue;
        }
        let from = at;
        at += rate.octaves();
        let (x0, x1) = (x_of(from), x_of(at));
        let tone = if *rate == Rate::ONE {
            k.faint
        } else {
            k.secondary
        };
        if (x1 - x0).abs() > 1.0 {
            painter.line_segment([Pos2::new(x0, y), Pos2::new(x1, y)], Stroke::new(2.5, tone));
            let dir = (x1 - x0).signum();
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(x1 + dir * 2.0, y),
                    Pos2::new(x1 - dir * 3.5, y - 3.5),
                    Pos2::new(x1 - dir * 3.5, y + 3.5),
                ],
                tone,
                Stroke::NONE,
            ));
        } else {
            painter.vline(x0, y - 2.5..=y + 2.5, Stroke::new(1.5, tone));
        }
        if *frozen {
            still = Some(name);
            let band = Rect::from_min_max(Pos2::new(x1, rect.top()), Pos2::new(right, axis_y));
            hatch(&painter, band, blend(k.chrome, k.mid, 0.3), 5.0);
        }
    }
    let product = 2f64.powf(at);
    let tip = Pos2::new(x_of(at), axis_y);
    painter.vline(
        tip.x,
        rect.top()..=axis_y,
        Stroke::new(1.0, blend(k.chrome, k.ink, 0.35)),
    );
    let label = match still {
        Some(name) => format!("still · {name} frozen"),
        None => format!("×{}", rate_label(product)),
    };
    if still.is_some() {
        painter.circle(tip, 4.5, k.chrome, Stroke::new(1.5, k.focus()));
    } else {
        painter.circle_filled(tip, 4.5, k.ink);
    }
    let galley = painter.layout_no_wrap(label, FontId::monospace(10.5), k.ink);
    let x = if tip.x + 8.0 + galley.size().x <= rect.right() {
        tip.x + 8.0
    } else {
        tip.x - 8.0 - galley.size().x
    };
    // On the axis itself, beside the product: the lanes stay clear above
    // and the scale below.
    let top = axis_y - galley.size().y * 0.5;
    painter.rect_filled(
        Rect::from_min_size(Pos2::new(x - 3.0, top), galley.size() + Vec2::new(6.0, 0.0)),
        2.0,
        k.chrome,
    );
    painter.galley(Pos2::new(x, top), galley, k.ink);
    response.on_hover_text(format!(
        "{} = {}",
        tips.join(" · "),
        if still.is_some() {
            "still".into()
        } else {
            format!("×{}", rate_label(product))
        }
    ));
}

impl Studio {
    pub(super) fn loom_chain(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let k = ink;
        let Some(atlas) = self.loom.atlas.clone() else {
            ui.label(RichText::new("Reading the clocks…").color(k.faint));
            return;
        };
        let now = now_ms();
        let reach = atlas.reach();
        let scope = self.loom_time_scope();
        let node = atlas
            .find_scope(&scope)
            .unwrap_or_else(|| atlas.pleroma_node());
        let focus = self
            .loom
            .chain
            .focus
            .clone()
            .filter(|focus| atlas.find_scope(focus).is_some())
            .unwrap_or_else(|| node.scope().clone());
        let confirm = self.loom.chain.confirm.clone();
        let mut acts: Vec<Act> = Vec::new();
        egui::ScrollArea::vertical()
            .id_salt("loom-chain")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // The chain at the left; what is bent, and the focused clock's
                // eras, at the right; what falls due next across the foot.
                pair(
                    ui,
                    &mut acts,
                    |ui, acts| chain_column(ui, k, &atlas, node.id, &focus, reach, now, acts),
                    |ui, acts| {
                        bent_column(ui, k, &atlas, confirm.as_deref(), reach, acts);
                        ui.add_space(12.0);
                        history_column(ui, k, &atlas, &focus);
                    },
                );
                ui.add_space(12.0);
                next_column(ui, k, &atlas, reach, now, &mut acts);
            });
        for act in acts {
            match act {
                Act::Issue(command) => {
                    // Refused or done, the status bar says which.
                    let _ = self.issue(command);
                }
                Act::Popover(scope, rect) => self.loom_tempo_open(scope, rect, ui.ctx()),
                Act::Focus(scope) => self.loom.chain.focus = Some(scope),
                Act::Select(key) => {
                    self.loom.chain.focus = None;
                    self.loom_select(key);
                }
                Act::Ask(scopes) => self.loom.chain.confirm = Some(scopes),
                Act::Confirm(yes) => {
                    if yes {
                        self.loom_chain_restore_all();
                    } else {
                        self.loom.chain.confirm = None;
                    }
                }
            }
        }
    }

    /// The confirmed "Restore all": one Restore issued for each clock the
    /// confirm listed, each its own casting and its own undo. Returns how
    /// many went out; the ones refused say why in the status bar.
    pub(super) fn loom_chain_restore_all(&mut self) -> usize {
        let scopes = self.loom.chain.confirm.take().unwrap_or_default();
        let restored = scopes
            .into_iter()
            .filter(|scope| {
                self.issue(Command::Clock {
                    scope: scope.clone(),
                    rate: Rate::ONE,
                    frozen: false,
                })
                .is_ok()
            })
            .count();
        self.note(format!(
            "Loom: restored {}",
            counted(restored, "clock", "clocks")
        ));
        restored
    }
}

/// The insert chain: the person, then every clock down to the selection.
#[allow(clippy::too_many_arguments)]
fn chain_column(
    ui: &mut egui::Ui,
    k: Ink,
    atlas: &Atlas,
    id: NodeId,
    focus: &Scope,
    reach: Window,
    now: u64,
    acts: &mut Vec<Act>,
) {
    let node = atlas.node(id);
    let reading = atlas.reading(id, now);
    let pace = match &reading.frozen_by {
        Some(by) => format!(
            "stands still: {} is frozen",
            atlas
                .find_scope(by)
                .map_or_else(|| by.describe(), kaos_universe::atlas::Node::title)
        ),
        None => format!("lives ×{} against the wall", rate_label(reading.rate)),
    };
    heading(ui, k, &format!("Chain · {}", node.title()), &pace);
    let factors = atlas.factors(id);
    let named: Vec<(String, Rate, bool)> = factors
        .iter()
        .map(|(scope, rate, frozen)| {
            (
                atlas
                    .find_scope(scope)
                    .map_or_else(|| scope.describe(), kaos_universe::atlas::Node::title),
                *rate,
                *frozen,
            )
        })
        .collect();
    multiply_bar(ui, k, &named);
    // The person, at the head of the chain: what they may bend.
    let you = if reach.open() {
        format!(
            "bend any clock below from ×1/{0} to ×{0}, leap up to {1}",
            reach.fastest,
            time::span(reach.horizon)
        )
    } else {
        "may bend no clock from this plane".into()
    };
    let (rect, _) = cell(ui, k, false, 28.0);
    let painter = ui.painter_at(rect);
    painter.text(
        Pos2::new(rect.left() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        format!("d{}", reach.depth),
        FontId::monospace(10.5),
        k.faint,
    );
    let name = painter.text(
        Pos2::new(rect.left() + 32.0, rect.center().y),
        Align2::LEFT_CENTER,
        "You",
        kaos_system::ui::theme::medium(13.0),
        k.ink,
    );
    painter.text(
        Pos2::new(name.right() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        you,
        FontId::proportional(11.5),
        k.mid,
    );
    let mut so_far = 1.0_f64;
    let mut stood = false;
    for (scope, own, frozen) in factors {
        so_far *= own.value();
        stood |= frozen;
        let part = atlas.find_scope(&scope);
        let depth = part.map_or(0, |p| p.depth);
        let window = Window::at(depth);
        let focused = scope == *focus;
        let (rect, response) = cell(ui, k, focused, 46.0);
        let line = Rect::from_min_max(
            Pos2::new(rect.left() + 8.0, rect.top() + 4.0),
            Pos2::new(rect.right() - 6.0, rect.top() + 26.0),
        );
        // The controls first, from the right, so the words take what is left.
        let mut controls = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(line)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        controls.spacing_mut().item_spacing.x = 4.0;
        cell_controls(&mut controls, k, &scope, own, frozen, reach, acts);
        let words_right = controls.min_rect().left() - 8.0;
        let words = Rect::from_min_max(
            line.min,
            Pos2::new(words_right.max(line.left() + 40.0), line.bottom()),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(words)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        child.set_clip_rect(words.intersect(ui.clip_rect()));
        child.spacing_mut().item_spacing.x = 6.0;
        child.label(
            RichText::new(format!("d{depth}"))
                .font(FontId::monospace(10.5))
                .color(k.faint),
        );
        let title = part.map_or_else(|| scope.describe(), kaos_universe::atlas::Node::title);
        child.label(
            RichText::new(clip(&title, 20))
                .font(kaos_system::ui::theme::medium(13.0))
                .color(k.ink),
        );
        let chip = tempo_chip(&mut child, k, Some(atlas), &scope);
        if chip.clicked() {
            acts.push(Act::Popover(scope.clone(), chip.rect));
        }
        let product = if stood {
            "still so far".to_string()
        } else {
            format!("×{} so far", rate_label(so_far))
        };
        child.label(
            RichText::new(product)
                .font(FontId::monospace(10.5))
                .color(k.mid),
        );
        let reach_words = if window.open() {
            format!(
                "a being here may set ×1/{0}–×{0}, leap {1}",
                window.fastest,
                time::span(window.horizon)
            )
        } else {
            "a being here cannot bend time".into()
        };
        let painter = ui.painter_at(rect);
        let shown = painter.text(
            Pos2::new(rect.left() + 32.0, rect.top() + 35.0),
            Align2::LEFT_CENTER,
            reach_words,
            FontId::proportional(11.0),
            k.faint,
        );
        if focused {
            painter.text(
                Pos2::new(shown.right() + 8.0, shown.center().y),
                Align2::LEFT_CENTER,
                "· ERAS SHOWN",
                FontId::monospace(9.5),
                k.focus(),
            );
        }
        let response = response
            .on_hover_text(format!("{title} — click to show its eras"))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            acts.push(Act::Focus(scope.clone()));
        }
    }
}

/// A cell's controls, right to left: Restore, Leap…, Freeze or Thaw, and
/// an octave faster or slower. Each greyed with the refusal when the
/// person's reach does not take it.
fn cell_controls(
    ui: &mut egui::Ui,
    k: Ink,
    scope: &Scope,
    own: Rate,
    frozen: bool,
    reach: Window,
    acts: &mut Vec<Act>,
) {
    let plain = own == Rate::ONE && !frozen;
    let restore = if plain {
        Err("Its clock already runs at its parent's pace".to_string())
    } else {
        reach.admits(&Change::Thaw)
    };
    if gated(
        ui,
        k,
        "Restore",
        restore,
        "Thaw it and run it at its parent's pace again",
    ) {
        acts.push(Act::Issue(Command::Clock {
            scope: scope.clone(),
            rate: Rate::ONE,
            frozen: false,
        }));
    }
    let leap = ui
        .add_enabled_ui(reach.open() && reach.horizon > 0, |ui| {
            pill(ui, k, "Leap…", false)
        })
        .inner
        .on_hover_text("Move its time ahead: pick how far; it asks first, as it cannot be undone")
        .on_disabled_hover_text(
            reach
                .admits(&Change::Leap(time::LEAPS[0]))
                .err()
                .unwrap_or_default(),
        );
    if leap.clicked() {
        acts.push(Act::Popover(scope.clone(), leap.rect));
    }
    let (word, change, tip) = if frozen {
        (
            "Thaw",
            Change::Thaw,
            "Its time runs again, at the rate it had",
        )
    } else {
        (
            "Freeze",
            Change::Freeze,
            "Its time stands still: no watch counts, charges wait",
        )
    };
    if gated(ui, k, word, reach.admits(&change), tip) {
        acts.push(Act::Issue(Command::Tempo {
            scope: scope.clone(),
            change,
        }));
    }
    for (word, up) in [("+", true), ("−", false)] {
        let next = reach.step(own, up);
        let tip = next
            .as_ref()
            .map(|r| format!("Run it ×{} against its parent", r.label()))
            .unwrap_or_default();
        if let (true, Ok(rate)) = (gated(ui, k, word, next.clone().map(|_| ()), &tip), next) {
            acts.push(Act::Issue(Command::Tempo {
                scope: scope.clone(),
                change: Change::Dilate(rate),
            }));
        }
    }
}

/// A cell of the chain: a hairline box `height` tall across the column,
/// washed and outlined when its eras are the ones shown (and marked so in
/// words, not by colour alone). Its whole area answers a click.
fn cell(ui: &mut egui::Ui, k: Ink, focused: bool, height: f32) -> (Rect, egui::Response) {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    let fill = if focused {
        k.wash(State::Info)
    } else if response.hovered() {
        blend(k.ground, k.fill, 0.5)
    } else {
        k.ground
    };
    ui.painter().rect(
        rect,
        6.0,
        fill,
        Stroke::new(1.0, if focused { k.focus() } else { k.rule }),
    );
    (rect, response)
}

/// Every bent clock of the Pleroma, each with Restore, and "Restore all…".
fn bent_column(
    ui: &mut egui::Ui,
    k: Ink,
    atlas: &Atlas,
    confirm: Option<&[Scope]>,
    reach: Window,
    acts: &mut Vec<Act>,
) {
    let bent = bent_clocks(atlas);
    let restorable: Vec<Scope> = bent
        .iter()
        .filter(|b| b.restorable)
        .map(|b| b.scope.clone())
        .collect();
    ui.horizontal(|ui| {
        ui.label(crate::kit::signpost("Bent clocks", k));
        ui.label(
            RichText::new(counted(bent.len(), "clock", "clocks"))
                .size(11.5)
                .color(k.faint),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let allowed = if restorable.is_empty() {
                Err("No clock here can be put back".to_string())
            } else {
                reach.admits(&Change::Thaw)
            };
            if confirm.is_none()
                && gated(
                    ui,
                    k,
                    "Restore all…",
                    allowed,
                    "Put every bent clock back to its parent's pace; asks first",
                )
            {
                acts.push(Act::Ask(restorable.clone()));
            }
        });
    });
    if let Some(scopes) = confirm {
        egui::Frame::none()
            .fill(k.wash(State::Warning))
            .stroke(Stroke::new(1.0, k.warning()))
            .rounding(6.0)
            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(format!(
                        "Restore {} to their parents' pace? Each is its own casting, thawed and set to ×1; each can be undone. Leaps stay.",
                        counted(scopes.len(), "clock", "clocks")
                    ))
                    .size(12.0)
                    .color(k.ink),
                );
                ui.horizontal(|ui| {
                    if pill(ui, k, &format!("Restore {}", scopes.len()), true).clicked() {
                        acts.push(Act::Confirm(true));
                    }
                    if pill(ui, k, "Cancel", false).clicked() {
                        acts.push(Act::Confirm(false));
                    }
                });
            });
        ui.add_space(4.0);
    }
    if bent.is_empty() {
        ui.add_space(8.0);
        ui.label(
            RichText::new("Every clock runs with its parent.")
                .size(12.5)
                .color(k.mid),
        );
        ui.label(
            RichText::new("Bend one from any tempo chip, the Time menu, or T on the selection.")
                .size(11.5)
                .color(k.faint),
        );
        return;
    }
    for (n, clock) in bent.iter().enumerate() {
        let (row, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
        if response.hovered() {
            ui.painter()
                .rect_filled(row, 4.0, blend(k.chrome, k.fill, 0.6));
        }
        if n > 0 {
            ui.painter().hline(
                row.x_range(),
                row.top(),
                Stroke::new(1.0, blend(k.chrome, k.rule, 0.6)),
            );
        }
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row.shrink2(Vec2::new(4.0, 2.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        child.spacing_mut().item_spacing.x = 6.0;
        child.label(
            RichText::new(clip(&clock.title, 20))
                .size(12.5)
                .color(k.ink),
        );
        let chip = tempo_chip(&mut child, k, Some(atlas), &clock.scope);
        if chip.clicked() {
            acts.push(Act::Popover(clock.scope.clone(), chip.rect));
        }
        let since = clock
            .since
            .map_or_else(String::new, |at| format!(" · since {}", at_clock(at)));
        child.label(
            RichText::new(format!("{}{since}", clock.what))
                .font(FontId::monospace(10.5))
                .color(k.mid),
        );
        child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let allowed = if clock.restorable {
                reach.admits(&Change::Thaw)
            } else {
                Err("It runs with its parent; a leap is never taken back".to_string())
            };
            if gated(
                ui,
                k,
                "Restore",
                allowed,
                "Thaw it and run it at its parent's pace again",
            ) {
                acts.push(Act::Issue(Command::Clock {
                    scope: clock.scope.clone(),
                    rate: Rate::ONE,
                    frozen: false,
                }));
            }
        });
        let response = response.on_hover_text(format!(
            "{} — click to select it and show its eras",
            clock.title
        ));
        if response.clicked() {
            match &clock.key {
                Some(key) => acts.push(Act::Select(key.clone())),
                None => acts.push(Act::Focus(clock.scope.clone())),
            }
            if clock.key.is_some() {
                acts.push(Act::Focus(clock.scope.clone()));
            }
        }
    }
}

/// The kept eras of the focused clock, newest first.
fn history_column(ui: &mut egui::Ui, k: Ink, atlas: &Atlas, focus: &Scope) {
    let Some(history) = history(atlas, focus) else {
        heading(ui, k, "Eras", "");
        ui.label(
            RichText::new("That clock's part is gone from the Pleroma.")
                .size(12.0)
                .color(k.mid),
        );
        return;
    };
    heading(
        ui,
        k,
        &format!("Eras · {}", history.title),
        &counted(history.rows.len(), "era kept", "eras kept"),
    );
    if history.rows.is_empty() {
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!(
                "{} keeps no clock of its own yet: it reads its parent's time.",
                history.title
            ))
            .size(12.0)
            .color(k.mid),
        );
        return;
    }
    let width = ui.available_width();
    let columns = [
        ("FROM (WALL)", 0.0),
        ("READS", 0.27),
        ("LEAP", 0.52),
        ("RATE", 0.68),
        ("STATE", 0.84),
    ];
    let (head, _) = ui.allocate_exact_size(Vec2::new(width, 16.0), Sense::hover());
    for (label, at) in columns {
        ui.painter().text(
            Pos2::new(head.left() + 4.0 + head.width() * at, head.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::monospace(9.0),
            k.faint,
        );
    }
    ui.painter()
        .hline(head.x_range(), head.bottom(), Stroke::new(1.0, k.rule));
    let shown = 12;
    for row in history.rows.iter().take(shown) {
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 20.0), Sense::hover());
        let painter = ui.painter_at(rect);
        let x = |at: f32| rect.left() + 4.0 + rect.width() * at;
        let y = rect.center().y;
        let mono = FontId::monospace(10.5);
        painter.text(
            Pos2::new(x(0.0), y),
            Align2::LEFT_CENTER,
            row.wall.map_or_else(|| "—".to_string(), at_clock),
            mono.clone(),
            k.ink,
        );
        painter.text(
            Pos2::new(x(0.27), y),
            Align2::LEFT_CENTER,
            at_clock(row.reads),
            mono.clone(),
            k.mid,
        );
        if row.leap_ms > 0 {
            painter.text(
                Pos2::new(x(0.52), y),
                Align2::LEFT_CENTER,
                format!("▲ +{}", leap_label(row.leap_ms / 1_000)),
                mono.clone(),
                k.ink,
            );
        }
        painter.text(
            Pos2::new(x(0.68), y),
            Align2::LEFT_CENTER,
            format!("×{}", row.rate.label()),
            mono.clone(),
            k.ink,
        );
        let state = Rect::from_min_size(
            Pos2::new(x(0.84) - 3.0, y - 8.0),
            Vec2::new((rect.right() - x(0.84)).max(40.0), 16.0),
        );
        if row.frozen {
            painter.rect_filled(state, 3.0, k.wash(State::Info));
            hatch(
                &painter,
                state,
                blend(k.wash(State::Info), k.mid, 0.25),
                5.0,
            );
            painter.text(
                Pos2::new(x(0.84), y),
                Align2::LEFT_CENTER,
                "FROZEN",
                mono,
                k.focus(),
            );
        } else {
            painter.text(
                Pos2::new(x(0.84), y),
                Align2::LEFT_CENTER,
                "runs",
                mono,
                k.mid,
            );
        }
        let leap = if row.leap_ms > 0 {
            format!(", leapt {} ahead", leap_label(row.leap_ms / 1_000))
        } else {
            String::new()
        };
        response.on_hover_text(format!(
            "From {} by the wall it read {}{leap}, ran ×{} against its parent{}",
            row.wall.map_or_else(
                || "a moment the chain above never read".to_string(),
                at_clock
            ),
            at_clock(row.reads),
            row.rate.label(),
            if row.frozen { ", and stood frozen" } else { "" }
        ));
    }
    if history.rows.len() > shown {
        ui.label(
            RichText::new(format!(
                "{} older",
                counted(history.rows.len() - shown, "era", "eras")
            ))
            .size(11.0)
            .color(k.faint),
        );
    }
    // Where the kept history ends: a guess hatched, or the clock's start.
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 20.0), Sense::hover());
    let painter = ui.painter_at(rect);
    if history.trimmed {
        hatch(&painter, rect, blend(k.chrome, k.mid, 0.3), 6.0);
        let before = history.horizon.map_or_else(String::new, |at| {
            format!(": before {} its history is a guess", at_clock(at))
        });
        painter.text(
            Pos2::new(rect.left() + 4.0, rect.center().y),
            Align2::LEFT_CENTER,
            format!("trimmed — older eras let go{before}"),
            FontId::monospace(10.0),
            k.mid,
        );
        response.on_hover_text("A clock keeps its last eras only. What it read before them is not known exactly, so it is not drawn as if it were");
    } else {
        let first = history
            .rows
            .last()
            .and_then(|row| row.wall)
            .map_or_else(String::new, |at| format!("before {} ", at_clock(at)));
        painter.text(
            Pos2::new(rect.left() + 4.0, rect.center().y),
            Align2::LEFT_CENTER,
            format!("{first}it ran with its parent"),
            FontId::proportional(11.0),
            k.faint,
        );
    }
}

/// What falls due next, with the one shortcut that changes each.
fn next_column(
    ui: &mut egui::Ui,
    k: Ink,
    atlas: &Atlas,
    reach: Window,
    now: u64,
    acts: &mut Vec<Act>,
) {
    let lines = next(atlas, now);
    let still = lines.iter().filter(|line| line.wall_at.is_none()).count();
    heading(
        ui,
        k,
        "Next",
        &format!("{} due · {} standing still", lines.len() - still, still),
    );
    if lines.is_empty() {
        ui.add_space(4.0);
        ui.label(RichText::new("Nothing keeps a watch here, and no Aeon's time is bent: nothing falls due by time.").size(12.0).color(k.mid));
        return;
    }
    let shown = 10;
    for (n, line) in lines.iter().take(shown).enumerate() {
        let (row, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::click());
        if response.hovered() {
            ui.painter()
                .rect_filled(row, 4.0, blend(k.chrome, k.fill, 0.6));
        }
        if n > 0 {
            ui.painter().hline(
                row.x_range(),
                row.top(),
                Stroke::new(1.0, blend(k.chrome, k.rule, 0.6)),
            );
        }
        let when = match line.wall_at {
            None => "never".to_string(),
            Some(at) if at <= now => "now".to_string(),
            Some(at) => format!("in {}", ms_span(at - now)),
        };
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row.shrink2(Vec2::new(4.0, 1.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        child.spacing_mut().item_spacing.x = 6.0;
        let (slot, _) = child.allocate_exact_size(Vec2::new(54.0, 18.0), Sense::hover());
        if line.wall_at.is_none() {
            hatch(child.painter(), slot, blend(k.chrome, k.mid, 0.25), 5.0);
        }
        child.painter().text(
            slot.left_center() + Vec2::new(3.0, 0.0),
            Align2::LEFT_CENTER,
            &when,
            FontId::monospace(10.5),
            if line.wall_at.is_none() {
                k.focus()
            } else {
                k.ink
            },
        );
        let room = ((child.available_width() - 70.0) / 6.2).max(12.0) as usize;
        child.label(
            RichText::new(clip(&line.text, room))
                .size(12.0)
                .color(k.ink),
        );
        child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some((scope, change)) = &line.fix {
                let (word, tip) = match change {
                    Change::Thaw => (
                        "Thaw",
                        format!("Thaw {}: its time runs again", scope.describe()),
                    ),
                    _ => (
                        "Freeze",
                        "Freeze its clock: the watch stops counting".to_string(),
                    ),
                };
                if gated(ui, k, word, reach.admits(change), &tip) {
                    acts.push(Act::Issue(Command::Tempo {
                        scope: scope.clone(),
                        change: change.clone(),
                    }));
                }
            }
        });
        let response = response.on_hover_text(format!("{}\n{}", line.text, line.why));
        if response.clicked() {
            if let Some(key) = &line.key {
                acts.push(Act::Select(key.clone()));
            }
        }
    }
    if lines.len() > shown {
        ui.label(
            RichText::new(format!("{} more", lines.len() - shown))
                .size(11.0)
                .color(k.faint),
        );
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::multiverse::loom::atlas::tests::{pin_atlas, pin_time_fixture};
    use crate::multiverse::loom::tests::populate;
    use crate::multiverse::Request;
    use kaos_universe::rite::Rite;

    fn peopled(name: &str) -> (Studio, std::path::PathBuf) {
        let store = std::env::temp_dir().join(format!(
            "kaos-loom-chain-{name}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&store).unwrap();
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

    fn cast(studio: &Studio) -> Vec<Rite> {
        studio
            .requests
            .iter()
            .filter_map(|r| match r {
                Request::Cast(casting, _) => Some(casting.rites.clone()),
                _ => None,
            })
            .flatten()
            .collect()
    }

    thread_local! {
        /// The panel height a shot opens with, while one is set.
        pub(crate) static SHOT_HEIGHT: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
    }

    /// Watches on two Leads — one under Kenoma's ×2, one under the frozen
    /// Archon 1.1 — over the time fixture, pinned.
    fn watched(studio: &mut Studio) {
        let minute = 60_000;
        let now = now_ms() / minute * minute;
        let mut gods = studio.world.gods.clone();
        for god in &mut gods {
            if god.id == "kenoma-2" || god.id == "kenoma-1" {
                let mut changed = (**god).clone();
                changed.beings[0].vigil = Some(kaos_universe::vigil::Vigil {
                    every: 1_800,
                    charge: "look".into(),
                    last: now - 5 * minute,
                });
                *god = std::sync::Arc::new(changed);
            }
        }
        studio.world.gods = gods;
        pin_atlas(
            studio,
            crate::multiverse::loom::atlas::tests::fixture_time(now),
        );
    }

    /// The `loom_shots` cases this panel stages: "chain" (the panel, tall,
    /// over Angel 0 of the leapt Archon 0.0) and "monitor-time".
    pub(crate) fn shot(studio: &mut Studio, name: &str, n: usize) {
        if n == 0 {
            SHOT_HEIGHT.with(|h| h.set((name == "chain").then_some(600.0)));
            if matches!(name, "chain" | "monitor-time") {
                watched(studio);
            }
        }
        if n == 21 {
            match name {
                "chain" => studio.loom_select(Key::Being("kenoma-0".into(), 10)),
                "monitor-time" => studio.loom_select(Key::God("kenoma-1".into())),
                _ => {}
            }
        }
    }

    #[test]
    fn the_bent_list_names_every_clock_off_its_parents_pace() {
        let (studio, store) = peopled("bent");
        let atlas = studio.loom.atlas.clone().unwrap();
        let bent = bent_clocks(&atlas);
        let by = |scope: &Scope| {
            bent.iter()
                .find(|b| &b.scope == scope)
                .unwrap_or_else(|| panic!("{scope:?} in {bent:?}"))
                .clone()
        };
        assert_eq!(bent.len(), 4, "{bent:?}");
        assert_eq!(by(&Scope::Aeon("kenoma".into())).what, "×2");
        assert_eq!(by(&Scope::Archon("kenoma-1".into())).what, "frozen");
        let leapt = by(&Scope::Archon("kenoma-0".into()));
        assert_eq!(leapt.what, "leapt +1h");
        assert!(!leapt.restorable, "a leap is not put back");
        assert_eq!(
            by(&Scope::Angel {
                god: "kenoma-0".into(),
                being: "Angel 0".into()
            })
            .what,
            "×1/2"
        );
        // Tree order: the Aeon before its Archons.
        assert_eq!(bent[0].scope, Scope::Aeon("kenoma".into()));
        let now = now_ms() / 60_000 * 60_000;
        assert_eq!(
            by(&Scope::Archon("kenoma-1".into())).since,
            Some(now - 40 * 60_000),
            "began 40 minutes ago by the wall"
        );
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn the_era_history_reads_each_era_by_the_wall_and_marks_a_leap() {
        let (studio, store) = peopled("history");
        let atlas = studio.loom.atlas.clone().unwrap();
        let now = now_ms() / 60_000 * 60_000;
        let leapt = history(&atlas, &Scope::Archon("kenoma-0".into())).unwrap();
        assert!(!leapt.trimmed, "a first leap is no trimmed history");
        assert_eq!(leapt.rows.len(), 2);
        assert_eq!(leapt.rows[0].leap_ms, 3_600_000);
        assert_eq!(leapt.rows[0].wall, Some(now - 60 * 60_000));
        let frozen = history(&atlas, &Scope::Archon("kenoma-1".into())).unwrap();
        assert!(frozen.rows[0].frozen);
        assert_eq!(
            frozen.rows[0].wall,
            Some(now - 40 * 60_000),
            "Kenoma's ×2 is read back to the wall"
        );
        let plain = history(&atlas, &Scope::Archon("origin-0".into())).unwrap();
        assert!(plain.rows.is_empty());
        assert!(history(&atlas, &Scope::Archon("nobody".into())).is_none());
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn the_forecast_says_both_times_and_never_for_what_stands_still() {
        let (mut studio, store) = peopled("next");
        watched(&mut studio);
        let now = now_ms() / 60_000 * 60_000;
        let atlas = studio.loom.atlas.clone().unwrap();
        let lines = next(&atlas, now);
        let running = lines
            .iter()
            .find(|l| l.key == Some(Key::Being("kenoma-2".into(), 1)))
            .unwrap_or_else(|| panic!("{lines:?}"));
        assert!(
            running.text.contains("of its time = ") && running.text.contains("(×2)"),
            "{}",
            running.text
        );
        assert_eq!(
            running.fix,
            Some((
                Scope::Angel {
                    god: "kenoma-2".into(),
                    being: "Lead".into()
                },
                Change::Freeze
            )),
            "its own clock"
        );
        let still = lines
            .iter()
            .find(|l| l.key == Some(Key::Being("kenoma-1".into(), 1)))
            .unwrap();
        assert!(
            still.text.contains("never — Archon") && still.text.ends_with("is frozen"),
            "{}",
            still.text
        );
        assert_eq!(
            still.fix,
            Some((Scope::Archon("kenoma-1".into()), Change::Thaw))
        );
        assert_eq!(still.wall_at, None);
        assert_eq!(
            lines.last().unwrap().wall_at,
            None,
            "what stands still comes last"
        );
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn restore_all_asks_then_casts_one_restore_per_clock() {
        let (mut studio, store) = peopled("restore");
        let ctx = crate::test_context();
        let ink = Ink::in_mode(true);
        studio.loom.bottom = crate::multiverse::loom::Bottom::Time;
        let restorable: Vec<Scope> = bent_clocks(&studio.loom.atlas.clone().unwrap())
            .into_iter()
            .filter(|b| b.restorable)
            .map(|b| b.scope)
            .collect();
        assert_eq!(restorable.len(), 3);
        studio.loom.chain.confirm = Some(restorable);
        // Drawn, the confirm waits; nothing is cast yet.
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| studio.loom_chain(ui, ink));
        });
        assert!(cast(&studio).is_empty());
        assert!(studio.loom.chain.confirm.is_some());
        // Confirmed: one Clock command for each, each undoable.
        assert_eq!(studio.loom_chain_restore_all(), 3);
        assert!(studio.loom.chain.confirm.is_none());
        let rites = cast(&studio);
        assert!(
            rites.contains(&Rite::Tempo {
                scope: Scope::Archon("kenoma-1".into()),
                change: Change::Thaw
            }),
            "{rites:?}"
        );
        assert!(
            rites.contains(&Rite::Tempo {
                scope: Scope::Aeon("kenoma".into()),
                change: Change::Dilate(Rate::ONE)
            }),
            "{rites:?}"
        );
        assert_eq!(studio.loom.ledger.done.len(), 3);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn the_chain_panel_draws_over_the_fixture_without_casting() {
        let (mut studio, store) = peopled("draw");
        studio.loom_select(Key::Being("kenoma-0".into(), 10));
        let ctx = crate::test_context();
        for light in [true, false] {
            let ink = Ink::in_mode(light);
            for _ in 0..2 {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(1200.0, 400.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| studio.loom_chain(ui, ink));
                    },
                );
            }
        }
        assert!(studio.requests.is_empty(), "drawing sends nothing");
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }
}
