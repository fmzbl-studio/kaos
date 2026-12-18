//! The Map: an expandable hierarchy, with a nested Rooms overview.
//!
//! The hierarchy canvas lives in `patch`; the Rooms overview below answers what a
//! person asks first. What is here, how much of it, what is working, what
//! does each thing say? Every body is a room sized by how much it holds,
//! nested the way the chain nests (a multiverse holds universes, a universe
//! Gods, a God its agents), so the hierarchy is read as containment and the
//! weight of each part as area, with no legend. Every room has room for its
//! name, what is live in it, and its last line. A click flies into a room and
//! the whole frame becomes it; right-click or Escape flies back out. A
//! double-click opens complete controls and output in the item inspector. Live work is
//! the only red, and facts in flight cross the rooms as they happen.

#[path = "patch.rs"]
mod patch;

use eframe::egui::{self, Color32, Pos2, Rect};

use super::tree::{Action, Grove, Layers, Limb, Spot};
use super::Inspector;
use crate::theme::Ink;

/// A room gets its children drawn inside it only when it is at least this big
/// on screen; below it the room is a card that summarises them.
const OPEN_W: f32 = 150.0;
const OPEN_H: f32 = 96.0;
/// The band at the top of an open room, where its name and counts are written.
const HEADER: f32 = 26.0;
const PAD: f32 = 5.0;
const GAP: f32 = 4.0;
/// How long a flight between rooms takes.
const FLIGHT: f64 = 0.42;
/// The deepest the map nests in one frame; deeper rooms are a click away.
const DEEPEST: usize = 6;

pub(crate) struct Map {
    pub(super) modular: bool,
    pub(super) expanded: bool,
    patch: patch::Patch,
    pub(super) moved: bool,
    pub(super) dirty: bool,
    /// The rooms flown into, outermost first. Empty is the whole view.
    path: Vec<Spot>,
    /// The flight in progress: where the new view started on screen, and when.
    flight: Option<(Rect, Rect, f64)>,
    hovered: Option<Spot>,
    /// The card open on a room, and where the hand was.
    card: Option<(Spot, Pos2)>,
    /// Only rooms with live work in them, the rest drawn faint.
    pub(crate) live_only: bool,
    query: String,
    /// Last drawn field, also used by navigation and pointer tests.
    field: Option<Rect>,
    bounds: Option<Rect>,
}

impl Default for Map {
    fn default() -> Self {
        Self {
            modular: true,
            expanded: false,
            patch: patch::Patch::default(),
            moved: false,
            dirty: false,
            path: Vec::new(),
            flight: None,
            hovered: None,
            card: None,
            live_only: false,
            query: String::new(),
            field: None,
            bounds: None,
        }
    }
}

/// A room, once placed.
struct Room<'a> {
    limb: &'a Limb,
    rect: Rect,
    /// Its children were drawn inside it.
    open: bool,
    live: usize,
}

/// How much a body weighs on the map: everything it holds, plus itself, so an
/// empty God still gets a room.
fn weight(limb: &Limb) -> f32 {
    limb.count() as f32
}

/// How many bodies under (and including) this one are working right now.
fn live(limb: &Limb) -> usize {
    usize::from(limb.hot) + limb.children.iter().map(live).sum::<usize>()
}

/// Squarified treemap (Bruls, Huizing, van Wijk): lay rows along the short
/// side, adding a child to the row while it improves the worst aspect ratio.
/// Rooms come out close to square, which is what lets each one hold a name.
fn squarify(weights: &[f32], rect: Rect) -> Vec<Rect> {
    let total: f32 = weights.iter().sum();
    if weights.is_empty() || total <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return vec![Rect::NOTHING; weights.len()];
    }
    let scale = rect.width() * rect.height() / total;
    let mut order: Vec<usize> = (0..weights.len()).collect();
    order.sort_by(|a, b| weights[*b].total_cmp(&weights[*a]));
    let mut out = vec![Rect::NOTHING; weights.len()];
    let mut free = rect;
    let mut i = 0;
    while i < order.len() {
        let short = free.width().min(free.height());
        let worst = |row: &[usize]| {
            let sum: f32 = row.iter().map(|k| weights[*k] * scale).sum();
            let (max, min) = row.iter().fold((0f32, f32::MAX), |(hi, lo), k| {
                let area = weights[*k] * scale;
                (hi.max(area), lo.min(area))
            });
            let s2 = short * short;
            (s2 * max / (sum * sum)).max(sum * sum / (s2 * min))
        };
        let mut row = vec![order[i]];
        let mut j = i + 1;
        while j < order.len() {
            let mut grown = row.clone();
            grown.push(order[j]);
            if worst(&grown) > worst(&row) {
                break;
            }
            row = grown;
            j += 1;
        }
        let sum: f32 = row.iter().map(|k| weights[*k] * scale).sum();
        if free.width() >= free.height() {
            // A column down the left of what is free.
            let w = (sum / free.height()).min(free.width());
            let mut y = free.top();
            for k in &row {
                let h = weights[*k] * scale / w;
                out[*k] = Rect::from_min_size(egui::pos2(free.left(), y), egui::vec2(w, h));
                y += h;
            }
            free.min.x += w;
        } else {
            // A row across the top of what is free.
            let h = (sum / free.width()).min(free.height());
            let mut x = free.left();
            for k in &row {
                let w = weights[*k] * scale / h;
                out[*k] = Rect::from_min_size(egui::pos2(x, free.top()), egui::vec2(w, h));
                x += w;
            }
            free.min.y += h;
        }
        i = j;
    }
    out
}

/// Lay rooms inside `rect` for these bodies and, recursively, theirs.
fn lay<'a>(limbs: &[&'a Limb], rect: Rect, depth: usize, rooms: &mut Vec<Room<'a>>) {
    let weights: Vec<f32> = limbs.iter().map(|limb| weight(limb)).collect();
    for (limb, cell) in limbs.iter().zip(squarify(&weights, rect)) {
        let room = cell.shrink(GAP * 0.5);
        if room.width() < 2.0 || room.height() < 2.0 {
            continue;
        }
        let open = !limb.children.is_empty()
            && depth < DEEPEST
            && room.width() >= OPEN_W
            && room.height() >= OPEN_H;
        rooms.push(Room {
            limb,
            rect: room,
            open,
            live: live(limb),
        });
        if open {
            let inner = Rect::from_min_max(
                room.min + egui::vec2(PAD, HEADER),
                room.max - egui::vec2(PAD, PAD),
            );
            let children: Vec<&Limb> = limb.children.iter().collect();
            lay(&children, inner, depth + 1, rooms);
        }
    }
}

/// The plural a count wants.
fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What a closed room says about what it holds, in one line.
fn summary(limb: &Limb, live: usize) -> String {
    let inside = limb.count().saturating_sub(1);
    match (inside, live) {
        (0, 0) => String::new(),
        (0, _) => "working".into(),
        (n, 0) => counted(n, "inside", "inside"),
        (n, l) => format!("{} · {l} live", counted(n, "inside", "inside")),
    }
}

/// Cut a line to the room it has, by measured width.
fn fit_text(ui: &egui::Ui, text: &str, font: &egui::FontId, room: f32) -> String {
    let width = |s: &str| {
        ui.fonts(|f| {
            f.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE)
                .size()
                .x
        })
    };
    if room <= 8.0 || text.is_empty() {
        return String::new();
    }
    if width(text) <= room {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate: String = chars[..mid].iter().collect::<String>() + "…";
        if width(&candidate) <= room {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    // A word cut to one or two letters is noise, not a name.
    if lo < 3 {
        String::new()
    } else {
        chars[..lo].iter().collect::<String>() + "…"
    }
}

fn ease(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    1.0 - (1.0 - u).powi(3)
}

impl Map {
    pub(super) fn set_inspector_open(&mut self, open: bool) {
        self.patch.inspector_open = open;
    }

    pub(super) fn saved(&self) -> serde_json::Value {
        serde_json::json!({"modular": self.modular, "expanded": self.expanded, "patch": self.patch.saved()})
    }

    pub(super) fn restore(&mut self, value: &serde_json::Value) {
        self.modular = value["modular"].as_bool().unwrap_or(true);
        self.expanded = value["expanded"].as_bool().unwrap_or(false);
        self.patch.restore(&value["patch"]);
    }

    pub(super) fn inspector_bounds(&self) -> Option<Rect> {
        self.modular
            .then_some(self.patch.inspector_bounds)
            .flatten()
    }

    pub(super) fn bounds(&self) -> Option<Rect> {
        self.bounds
    }

    /// The rack modules playable this frame: only the expanded hierarchy
    /// holds the rest of the Multiverse.
    pub(super) fn frames(&self) -> &[super::rack::Frame] {
        if self.modular {
            &self.patch.frames
        } else {
            &[]
        }
    }

    pub(super) fn rack(&self) -> &[super::rack::Module] {
        self.patch.rack()
    }

    pub(super) fn retarget(&mut self, id: u64, source: Option<Spot>) {
        self.patch.retarget(id, source);
        self.moved |= std::mem::take(&mut self.patch.moved);
        self.dirty |= self.moved;
    }

    /// Back to the whole view.
    pub(crate) fn fit(&mut self) {
        self.patch.fit();
        self.path.clear();
        self.flight = None;
        self.card = None;
    }

    /// The room the frame is showing, if any: the deepest one on the path that
    /// still exists.
    fn here<'a>(&mut self, grove: &'a Grove) -> Option<&'a Limb> {
        while let Some(spot) = self.path.last() {
            if let Some(limb) = grove.roots.iter().find_map(|root| find(root, spot)) {
                return Some(limb);
            }
            self.path.pop();
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        ink: Ink,
        grove: &Grove,
        layers: Layers,
        selected: Option<&Spot>,
        height: f32,
        unread: bool,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        let available = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        let bounds = Rect::from_min_size(
            available.min,
            egui::vec2(
                available.width().max(1.0),
                height.min(available.height()).max(1.0),
            ),
        );
        self.bounds = Some(bounds);
        let original_clip = ui.clip_rect();
        ui.set_clip_rect(original_clip.intersect(bounds));
        ui.horizontal_wrapped(|ui| {
            self.moved |= ui
                .selectable_value(&mut self.modular, true, "Hierarchy")
                .changed();
            self.moved |= ui
                .selectable_value(&mut self.modular, false, "Rooms")
                .changed();
        });
        self.dirty |= self.moved;
        if self.modular {
            self.patch.rack_live = self.expanded;
            let actions = self
                .patch
                .ui(ui, ink, grove, layers, selected, bounds, unread);
            self.moved |= std::mem::take(&mut self.patch.moved);
            self.dirty |= self.moved;
            ui.set_clip_rect(original_clip);
            return actions;
        }
        ui.set_clip_rect(original_clip);
        let top = bounds.top();
        self.here(grove);
        let mut climb = None;
        let mut jump = None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!self.path.is_empty(), egui::Button::new("Back"))
                .clicked()
            {
                climb = Some(self.path.len().saturating_sub(1));
            }
            if ui.button("All rooms").clicked() {
                climb = Some(0);
            }
            if let Some(spot) = self.path.last() {
                if ui.button("Inspect this room").clicked() {
                    actions.push(Action::Inspect(spot.clone(), Inspector::Detail));
                }
            }
            ui.checkbox(&mut self.live_only, "Highlight working");
        });
        ui.horizontal(|ui| {
            let room = (ui.available_width() - 55.0).max(1.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Find name, ID, kind or status…")
                    .desired_width(room),
            );
            if ui.small_button("Clear").clicked() {
                self.query.clear();
            }
        });
        if !self.query.trim().is_empty() {
            let matches = search(grove, &self.query, layers.all);
            ui.small(format!("{} matches", matches.len()));
            egui::ScrollArea::vertical()
                .id_salt("map-search")
                .max_height((height * 0.25).clamp(40.0, 150.0))
                .show_rows(ui, 23.0, matches.len(), |ui, range| {
                    for index in range {
                        let limb = matches[index];
                        ui.horizontal(|ui| {
                            if ui.small_button("Inspect").clicked() {
                                actions.push(Action::Inspect(limb.spot.clone(), Inspector::Detail));
                            }
                            if ui
                                .add(
                                    egui::Button::new(format!(
                                        "{} · {} · {}",
                                        limb.label, limb.kind, limb.spot.multiverse
                                    ))
                                    .truncate(),
                                )
                                .on_hover_text(&limb.note)
                                .clicked()
                            {
                                jump = Some(limb.spot.clone());
                            }
                        });
                    }
                });
        }
        let used = ui.cursor().top() - top;
        let (frame, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), (bounds.height() - used).max(0.0)),
            egui::Sense::click(),
        );
        let painter = ui.painter_at(frame);
        painter.rect_stroke(frame, 6.0, egui::Stroke::new(1.0, ink.rule));
        let time = ui.input(|i| i.time);
        FRAME_TIME.with(|t| t.set(time));

        // The way back up: every room on the path, as words.
        let crumbs = Rect::from_min_size(
            frame.min + egui::vec2(10.0, 6.0),
            egui::vec2(frame.width() - 20.0, 22.0),
        );
        let field = Rect::from_min_max(
            egui::pos2(frame.left() + 8.0, crumbs.bottom() + 6.0),
            frame.max - egui::vec2(8.0, 24.0),
        );
        if !field.is_positive() {
            if let Some((spot, at)) = self.card.clone() {
                if let Some(limb) = grove.roots.iter().find_map(|root| find(root, &spot)) {
                    actions.extend(self.card_ui(ui, ink, grove, limb, at));
                }
            }
            return actions;
        }

        self.field = Some(field);
        if let Some(n) = climb.take() {
            self.fly_out_to(n, field);
        }
        if let Some(spot) = jump {
            self.visit(grove, &spot, field.left_top());
        }
        let here = self.here(grove);
        let rooted: Vec<&Limb> = match here {
            Some(limb) if !limb.children.is_empty() => limb.children.iter().collect(),
            Some(limb) => vec![limb],
            None if layers.all => grove.roots.iter().collect(),
            None => grove.roots.iter().take(1).collect(),
        };
        let mut rooms = Vec::with_capacity(rooted.iter().map(|l| l.count()).sum());
        lay(&rooted, field, 0, &mut rooms);

        // A flight: the new view grows out of (or shrinks into) the room it
        // came from, so the eye never loses its place.
        let mut warp: Option<(Rect, Rect, f32)> = None;
        if let Some((from, to, start)) = self.flight {
            let u = ease(((time - start) / FLIGHT) as f32);
            if u >= 1.0 {
                self.flight = None;
            } else {
                warp = Some((from, to, u));
            }
        }
        let flying = warp.is_some();
        let map_rect = |r: Rect| match warp {
            None => r,
            Some((from, to, u)) => {
                let k = (
                    lerp(from.width() / to.width(), 1.0, u),
                    lerp(from.height() / to.height(), 1.0, u),
                );
                let a = (lerp(from.min.x, to.min.x, u), lerp(from.min.y, to.min.y, u));
                Rect::from_min_max(
                    egui::pos2(
                        a.0 + (r.min.x - to.min.x) * k.0,
                        a.1 + (r.min.y - to.min.y) * k.1,
                    ),
                    egui::pos2(
                        a.0 + (r.max.x - to.min.x) * k.0,
                        a.1 + (r.max.y - to.min.y) * k.1,
                    ),
                )
            }
        };

        let pointer = response.hover_pos().filter(|p| field.contains(*p));
        let mut over: Option<(usize, Rect)> = None;
        let accent = ink.accent;
        let motion_time = if layers.animate { time } else { 0.0 };
        let pulse = ((motion_time * 3.0).sin() * 0.5 + 0.5) as f32;
        let clip = painter.with_clip_rect(field.expand(1.0));
        for (index, room) in rooms.iter().enumerate() {
            let rect = map_rect(room.rect);
            if !rect.intersects(field) {
                continue;
            }
            let limb = room.limb;
            let faint = self.live_only && room.live == 0;
            let alpha = if faint { 0.28 } else { 1.0 };
            if pointer.is_some_and(|p| rect.contains(p)) {
                over = Some((index, rect));
            }
            let hue = super::tone(&limb.universe, 0.62, 1.0);
            let ground = if room.open { ink.ground } else { ink.fill };
            clip.rect_filled(rect, 6.0, ground);
            // The universe's own colour, as a thin edge on the left.
            clip.rect_filled(
                Rect::from_min_size(
                    rect.min,
                    egui::vec2(3.0_f32.min(rect.width()), rect.height()),
                ),
                egui::Rounding {
                    nw: 6.0,
                    sw: 6.0,
                    ne: 0.0,
                    se: 0.0,
                },
                hue.gamma_multiply(0.85 * alpha),
            );
            let chosen = selected == Some(&limb.spot);
            let lit = self.hovered.as_ref() == Some(&limb.spot);
            let edge = if chosen {
                egui::Stroke::new(2.0, accent)
            } else if room.live > 0 && !room.open {
                egui::Stroke::new(1.0 + pulse, accent.gamma_multiply(0.55 + 0.4 * pulse))
            } else if lit {
                egui::Stroke::new(1.5, ink.ink.gamma_multiply(0.7))
            } else {
                egui::Stroke::new(1.0, ink.rule.gamma_multiply(alpha))
            };
            clip.rect_stroke(rect, 6.0, edge);

            // Words: the name, then what is live, then the last line.
            let text = ink.ink.gamma_multiply(alpha);
            let quiet = ink.faint.gamma_multiply(alpha);
            let x = rect.left() + 10.0;
            let room_w = rect.width() - 20.0;
            let name_size = if room.open {
                13.0
            } else {
                (rect.height() * 0.2).clamp(11.0, 17.0)
            };
            let name_font = egui::FontId::proportional(name_size);
            if rect.height() >= 18.0 {
                // A dot for live work leads the name.
                let mut name_x = x;
                if limb.hot {
                    clip.circle_filled(
                        egui::pos2(x + 4.0, rect.top() + 6.0 + name_size * 0.6),
                        3.5 + pulse,
                        accent,
                    );
                    name_x += 13.0;
                }
                let name_room = if room.open { room_w * 0.52 } else { room_w };
                let name = fit_text(ui, &limb.label, &name_font, name_room - (name_x - x));
                clip.text(
                    egui::pos2(name_x, rect.top() + 6.0),
                    egui::Align2::LEFT_TOP,
                    name,
                    name_font.clone(),
                    text,
                );
                if room.open {
                    // The header's right side: what is inside and what is live.
                    let tally = summary(limb, room.live);
                    let small = egui::FontId::proportional(11.0);
                    let tally = fit_text(ui, &tally, &small, (room_w * 0.45).max(0.0));
                    clip.text(
                        egui::pos2(rect.right() - 10.0, rect.top() + 8.0),
                        egui::Align2::RIGHT_TOP,
                        tally,
                        small,
                        if room.live > 0 {
                            accent.gamma_multiply(alpha)
                        } else {
                            quiet
                        },
                    );
                } else {
                    let small = egui::FontId::proportional(11.0);
                    let mut y = rect.top() + 10.0 + name_size;
                    let kind = fit_text(ui, limb.kind, &small, room_w);
                    if rect.height() >= 44.0 {
                        clip.text(
                            egui::pos2(x, y),
                            egui::Align2::LEFT_TOP,
                            kind,
                            small.clone(),
                            quiet,
                        );
                        y += 15.0;
                    }
                    let tally = summary(limb, room.live);
                    if rect.height() >= 62.0 && !tally.is_empty() {
                        clip.text(
                            egui::pos2(x, y),
                            egui::Align2::LEFT_TOP,
                            fit_text(ui, &tally, &small, room_w),
                            small.clone(),
                            if room.live > 0 {
                                accent.gamma_multiply(alpha)
                            } else {
                                quiet
                            },
                        );
                        y += 15.0;
                    }
                    // The last thing it said, or its note.
                    let said = limb
                        .performed
                        .as_ref()
                        .map(|p| p.said.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&limb.note);
                    let body = egui::FontId::proportional(12.0);
                    let lines = ((rect.bottom() - 8.0 - y) / 16.0).floor() as usize;
                    if lines > 0 && !said.is_empty() {
                        let mut rest = said;
                        for n in 0..lines.min(3) {
                            let last = n + 1 == lines.min(3);
                            let line = if last {
                                fit_text(ui, rest, &body, room_w)
                            } else {
                                // Break at the last space that fits.
                                let fitted = fit_text(ui, rest, &body, room_w);
                                let whole = fitted.trim_end_matches('…');
                                match whole.rfind(' ') {
                                    Some(cut) if whole.len() < rest.len() => {
                                        rest[..cut].to_string()
                                    }
                                    _ => fitted.clone(),
                                }
                            };
                            if line.is_empty() {
                                break;
                            }
                            let taken = line.trim_end_matches('…').len();
                            clip.text(
                                egui::pos2(x, y),
                                egui::Align2::LEFT_TOP,
                                &line,
                                body.clone(),
                                text.gamma_multiply(0.85),
                            );
                            y += 16.0;
                            rest = rest.get(taken..).unwrap_or("").trim_start();
                            if rest.is_empty() {
                                break;
                            }
                        }
                    }
                    if limb.program.is_some() && rect.height() >= 30.0 && rect.width() >= 90.0 {
                        clip.text(
                            rect.right_top() + egui::vec2(-8.0, 7.0),
                            egui::Align2::RIGHT_TOP,
                            "Rebis",
                            small,
                            quiet,
                        );
                    }
                }
            }
        }

        // Facts in flight, crossing between rooms as they happen.
        let mut live_ties = false;
        if layers.talk && !flying {
            let centre = |spot: &Spot| {
                rooms
                    .iter()
                    .rfind(|room| room.limb.spot == *spot || room.limb.find_spot(spot))
                    .map(|room| room.rect.center())
            };
            for (from, to, verb) in &grove.talk {
                let (Some(a), Some(b)) = (centre(from), centre(to)) else {
                    continue;
                };
                if a.distance(b) < 4.0 {
                    continue;
                }
                live_ties = true;
                let lift = a.distance(b) * 0.25;
                let bow = egui::pos2((a.x + b.x) * 0.5, (a.y + b.y) * 0.5 - lift);
                clip.add(egui::epaint::QuadraticBezierShape::from_points_stroke(
                    [a, bow, b],
                    false,
                    Color32::TRANSPARENT,
                    egui::Stroke::new(1.5, accent.gamma_multiply(0.55)),
                ));
                for k in 0..3 {
                    let t = ((motion_time * 0.45) as f32 + k as f32 / 3.0).fract();
                    let s = 1.0 - t;
                    let p = egui::pos2(
                        s * s * a.x + 2.0 * s * t * bow.x + t * t * b.x,
                        s * s * a.y + 2.0 * s * t * bow.y + t * t * b.y,
                    );
                    clip.circle_filled(p, 3.0, accent);
                }
                clip.text(
                    bow,
                    egui::Align2::CENTER_BOTTOM,
                    verb,
                    egui::FontId::proportional(11.0),
                    accent,
                );
            }
        }

        // Scrollable breadcrumbs keep every ancestor reachable in a narrow panel.
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(crumbs), |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("map-breadcrumbs")
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .small_button(if layers.all {
                                "Everything"
                            } else {
                                "Multiverse"
                            })
                            .clicked()
                        {
                            climb = Some(0);
                        }
                        for (n, spot) in self.path.iter().enumerate() {
                            ui.label("›");
                            let label = grove
                                .roots
                                .iter()
                                .find_map(|root| find(root, spot))
                                .map_or("…", |limb| limb.label.as_str());
                            if ui.small_button(label).clicked() {
                                climb = Some(n + 1);
                            }
                        }
                    });
                });
        });
        let total_live: usize = rooted.iter().map(|l| live(l)).sum();
        let total: usize = rooted.iter().map(|l| l.count()).sum();
        let footer = format!("{total} items · {total_live} working · click: info / explore · double-click: controls · right-click: back");
        let font = egui::FontId::proportional(10.0);
        painter.text(
            frame.left_bottom() + egui::vec2(10.0, -6.0),
            egui::Align2::LEFT_BOTTOM,
            fit_text(ui, &footer, &font, (frame.width() - 20.0).max(0.0)),
            font,
            ink.faint,
        );
        if rooms.is_empty() {
            painter.text(
                field.center(),
                egui::Align2::CENTER_CENTER,
                if unread {
                    "Reading the store…"
                } else {
                    "Nothing has grown here yet."
                },
                egui::FontId::proportional(12.0),
                ink.faint,
            );
        }

        // The hand.
        self.hovered = over.as_ref().map(|(i, _)| rooms[*i].limb.spot.clone());
        let escape = response.hovered() && ui.input(|i| i.key_pressed(egui::Key::Escape));
        if let Some(n) = climb {
            self.fly_out_to(n, field);
        } else if (response.secondary_clicked() || escape) && !self.path.is_empty() {
            self.fly_out_to(self.path.len() - 1, field);
        } else if response.double_clicked() {
            if let Some((i, _)) = over {
                let spot = rooms[i].limb.spot.clone();
                actions.push(Action::Inspect(spot, Inspector::Detail));
                self.card = None;
            }
        } else if response.clicked() {
            match (over, pointer) {
                (Some((i, rect)), Some(at)) => {
                    // Every room opens a card; containers also fly in. The full
                    // ancestry survives jumps into deeply nested rooms.
                    let limb = rooms[i].limb;
                    if !limb.children.is_empty() {
                        self.fly_in(grove, limb, rect, field);
                    }
                    self.card = Some((limb.spot.clone(), at));
                }
                _ => self.card = None,
            }
        }
        if let Some((spot, at)) = self.card.clone() {
            match grove.roots.iter().find_map(|root| find(root, &spot)) {
                Some(limb) => actions.extend(self.card_ui(ui, ink, grove, limb, at)),
                None => self.card = None,
            }
        }
        if flying || (layers.animate && (live_ties || total_live > 0)) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(if flying {
                    33
                } else {
                    100
                }));
        }
        actions
    }

    fn fly_in(&mut self, grove: &Grove, limb: &Limb, from: Rect, field: Rect) {
        self.path = lineage(grove, &limb.spot);
        self.flight = Some((from, field, now()));
        self.card = None;
    }

    /// Fly back out to depth `n` of the path (0 is the whole view). The view
    /// that comes back starts with the room you were in filling the frame and
    /// shrinks it back into its place.
    fn fly_out_to(&mut self, n: usize, field: Rect) {
        let leaving = self.path.get(n).cloned();
        self.path.truncate(n);
        self.card = None;
        // Where the room we left will sit is only known once the parent is
        // laid out, next frame; a short inverse flight from a frame-filling
        // rect towards the field reads the same to the eye.
        if leaving.is_some() {
            let grown = field.expand2(field.size() * 0.6);
            self.flight = Some((grown, field, now()));
        }
    }

    fn visit(&mut self, grove: &Grove, spot: &Spot, at: Pos2) {
        self.path = lineage(grove, spot);
        self.flight = None;
        self.card = Some((spot.clone(), at));
    }

    fn card_ui(
        &mut self,
        ui: &mut egui::Ui,
        ink: Ink,
        grove: &Grove,
        limb: &Limb,
        at: Pos2,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        let mut open = true;
        let mut jump = None;
        let bounds = self
            .bounds
            .unwrap_or_else(|| ui.clip_rect())
            .intersect(ui.ctx().screen_rect())
            .shrink(4.0);
        let size = (bounds.size() - egui::vec2(24.0, 56.0))
            .max(egui::vec2(1.0, 1.0))
            .min(egui::vec2(380.0, 390.0));
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.card = None;
            return actions;
        }
        egui::Window::new("Map item")
            .id(egui::Id::new(("map-card", &limb.spot)))
            .open(&mut open)
            .default_pos(at + egui::vec2(12.0, 12.0))
            .min_size(egui::Vec2::ZERO)
            .fixed_size(size)
            .vscroll(true)
            .hscroll(true)
            .collapsible(false)
            .constrain_to(bounds)
            .show(ui.ctx(), |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                ui.set_max_width(size.x);
                ui.strong(format!("{} · {}", limb.label, limb.kind));
                ui.horizontal_wrapped(|ui| {
                    for (label, tab) in [
                        ("Details & controls", Inspector::Detail),
                        ("Output & chat", Inspector::Output),
                        ("Activity", Inspector::Activity),
                    ] {
                        if ui.button(label).clicked() {
                            actions.push(Action::Inspect(limb.spot.clone(), tab));
                        }
                    }
                    if ui.button("Open workspace").clicked() {
                        // Inspect first also selects multiverse roots correctly.
                        actions.push(Action::Inspect(limb.spot.clone(), Inspector::Detail));
                        actions.push(Action::Open(limb.spot.clone()));
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt(("map-card-body", &limb.spot))
                    .min_scrolled_height(0.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.colored_label(
                            if limb.hot { ink.accent } else { ink.faint },
                            summary(limb, live(limb)),
                        );
                        ui.label(&limb.note);
                        let id = identity(&limb.spot);
                        ui.label(format!("ID: {id}"));
                        if ui.small_button("Copy ID").clicked() {
                            ui.output_mut(|o| o.copied_text = id);
                        }
                        ui.separator();
                        ui.strong("Location");
                        for spot in lineage(grove, &limb.spot) {
                            if let Some(parent) =
                                grove.roots.iter().find_map(|root| find(root, &spot))
                            {
                                if ui
                                    .selectable_label(
                                        spot == limb.spot,
                                        format!("{} · {}", parent.label, parent.kind),
                                    )
                                    .clicked()
                                {
                                    jump = Some(spot);
                                }
                            }
                        }
                        if !limb.children.is_empty() {
                            ui.strong(format!("Inside ({})", limb.children.len()));
                            // Virtualized: every child is reachable without laying out a
                            // thousand controls just to open a large multiverse's card.
                            egui::ScrollArea::vertical()
                                .id_salt("map-children")
                                .max_height(150.0)
                                .show_rows(ui, 23.0, limb.children.len(), |ui, range| {
                                    for n in range {
                                        let child = &limb.children[n];
                                        if ui
                                            .add(
                                                egui::Button::new(format!(
                                                    "{} · {}{}",
                                                    child.label,
                                                    child.kind,
                                                    if child.hot { " · working" } else { "" }
                                                ))
                                                .truncate(),
                                            )
                                            .on_hover_text(&child.note)
                                            .clicked()
                                        {
                                            jump = Some(child.spot.clone());
                                        }
                                    }
                                });
                        }
                        let mut relation = |from: &Spot, to: &Spot, label: &str| {
                            let (peer, direction) = if *from == limb.spot {
                                (to, "to")
                            } else if *to == limb.spot {
                                (from, "from")
                            } else {
                                return;
                            };
                            if let Some(other) =
                                grove.roots.iter().find_map(|root| find(root, peer))
                            {
                                if ui
                                    .button(format!("{label} {direction} {}", other.label))
                                    .clicked()
                                {
                                    jump = Some(peer.clone());
                                }
                            }
                        };
                        for (from, to, what) in &grove.bonds {
                            relation(from, to, &format!("Receives {what}"));
                        }
                        for (from, to) in &grove.links {
                            relation(from, to, "Peer link");
                        }
                        for (from, to, what) in &grove.talk {
                            relation(from, to, what);
                        }
                        if let Some(performed) = &limb.performed {
                            ui.separator();
                            ui.strong("Last execution");
                            ui.small(crate::timestamp::millis(performed.at));
                            ui.label(format!("Asked: {}", performed.charge));
                            ui.label(&performed.said);
                            for (who, said) in &performed.asked {
                                ui.label(format!("{who}: {said}"));
                            }
                            for rite in &performed.rites {
                                ui.label(rite);
                            }
                        }
                        if let Some(program) = &limb.program {
                            ui.collapsing("Rebis source", |ui| {
                                if ui.small_button("Copy source").clicked() {
                                    ui.output_mut(|o| o.copied_text = program.clone());
                                }
                                crate::paint_rebis_source(ui, program, ink);
                            });
                        }
                    });
            });
        if let Some(spot) = jump {
            self.visit(grove, &spot, at);
        }
        if !open || !actions.is_empty() {
            self.card = None;
        }
        actions
    }
}

fn identity(spot: &Spot) -> String {
    use kaos_universe::simulation::Key;
    let item = match &spot.key {
        None => return spot.multiverse.clone(),
        Some(Key::Universe(id)) => format!("universe/{id}"),
        Some(Key::God(id)) => format!("god/{id}"),
        Some(Key::Being(god, id)) => format!("god/{god}/being/{id}"),
        Some(Key::Law(universe, name)) => format!("universe/{universe}/law/{name}"),
    };
    format!("{}/{item}", spot.multiverse)
}

/// The complete ancestry, even when the pointer jumps straight to a deep room.
fn lineage(grove: &Grove, spot: &Spot) -> Vec<Spot> {
    fn walk(limb: &Limb, spot: &Spot, path: &mut Vec<Spot>) -> bool {
        path.push(limb.spot.clone());
        if limb.spot == *spot || limb.children.iter().any(|c| walk(c, spot, path)) {
            return true;
        }
        path.pop();
        false
    }
    let mut path = Vec::new();
    for root in &grove.roots {
        if walk(root, spot, &mut path) {
            break;
        }
    }
    path
}

fn search<'a>(grove: &'a Grove, query: &str, all: bool) -> Vec<&'a Limb> {
    fn walk<'a>(limb: &'a Limb, words: &[&str], matches: &mut Vec<&'a Limb>) {
        let haystack = format!(
            "{} {} {} {}",
            limb.label,
            limb.kind,
            limb.note,
            identity(&limb.spot)
        )
        .to_lowercase();
        if words.iter().all(|word| haystack.contains(word)) {
            matches.push(limb);
        }
        for child in &limb.children {
            walk(child, words, matches);
        }
    }
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let words: Vec<_> = query.split_whitespace().collect();
    let mut matches = Vec::new();
    for root in grove.roots.iter().take(if all { usize::MAX } else { 1 }) {
        walk(root, &words, &mut matches);
    }
    matches
}

fn now() -> f64 {
    // A flight is timed against the frame clock, which every caller reads from
    // the same context; the start is taken from the next frame's `time`, so a
    // monotonic stand-in here only needs to be comparable with it.
    FRAME_TIME.with(|t| t.get())
}

thread_local! {
    /// The time of the frame being drawn, set at the top of every `ui` call.
    static FRAME_TIME: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

fn lerp(a: f32, b: f32, u: f32) -> f32 {
    a + (b - a) * u
}

fn find<'a>(limb: &'a Limb, spot: &Spot) -> Option<&'a Limb> {
    if limb.spot == *spot {
        return Some(limb);
    }
    limb.children.iter().find_map(|child| find(child, spot))
}

impl Limb {
    /// Whether `spot` hangs somewhere under this body.
    fn find_spot(&self, spot: &Spot) -> bool {
        self.children
            .iter()
            .any(|child| child.spot == *spot || child.find_spot(spot))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multiverse::heavens::tests::grove;
    use crate::multiverse::shot::{rasterise, Atlas};
    use kaos_universe::simulation::Key;

    #[test]
    fn squarify_fills_the_rect_in_proportion_without_overlap() {
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 500.0));
        let weights = [40.0, 25.0, 15.0, 10.0, 6.0, 3.0, 1.0];
        let cells = squarify(&weights, rect);
        let total: f32 = weights.iter().sum();
        for (w, cell) in weights.iter().zip(&cells) {
            let want = rect.area() * w / total;
            assert!(
                (cell.area() - want).abs() < 1.0,
                "{cell:?} should hold {want}"
            );
            assert!(
                rect.expand(0.01).contains_rect(*cell),
                "{cell:?} leaves the rect"
            );
        }
        for (i, a) in cells.iter().enumerate() {
            for b in &cells[i + 1..] {
                let both = a.intersect(*b);
                assert!(
                    both.width() < 0.5 || both.height() < 0.5,
                    "{a:?} overlaps {b:?}"
                );
            }
        }
        // Squarified: no room is a sliver.
        for cell in &cells {
            let aspect = cell.width().max(cell.height()) / cell.width().min(cell.height());
            assert!(aspect < 4.5, "{cell:?} is a sliver ({aspect})");
        }
    }

    #[test]
    fn rooms_nest_inside_their_parents_and_count_live_work() {
        let grove = grove(3, 4);
        let roots: Vec<&Limb> = grove.roots.iter().collect();
        let mut rooms = Vec::new();
        lay(
            &roots,
            Rect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 1000.0)),
            0,
            &mut rooms,
        );
        let home = rooms.iter().find(|r| r.limb.label == "Home").unwrap();
        assert!(home.open, "the big multiverse opens to show its universes");
        assert!(home.live >= 3, "live work is counted up the chain");
        for room in &rooms {
            for parent in rooms
                .iter()
                .filter(|p| p.open && p.limb.children.iter().any(|c| c.spot == room.limb.spot))
            {
                assert!(
                    parent.rect.expand(0.5).contains_rect(room.rect),
                    "{} spills out of {}",
                    room.limb.label,
                    parent.limb.label
                );
            }
        }
    }

    fn framed(
        ctx: &egui::Context,
        map: &mut Map,
        grove: &Grove,
        events: Vec<egui::Event>,
        time: f64,
        ink: Ink,
    ) -> (Vec<Action>, egui::FullOutput) {
        let mut actions = Vec::new();
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1100.0, 780.0))),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    actions = map.ui(ui, ink, grove, Layers::default(), None, 740.0, false);
                });
            },
        );
        (actions, output)
    }

    fn press(at: Pos2, button: egui::PointerButton) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button,
                pressed: true,
                modifiers: Default::default(),
            },
            egui::Event::PointerButton {
                pos: at,
                button,
                pressed: false,
                modifiers: Default::default(),
            },
        ]
    }

    /// Where a room's centre is on screen when the map shows `grove` whole.
    fn centre_of(grove: &Grove, field: Rect, label: &str) -> Pos2 {
        let roots: Vec<&Limb> = grove.roots.iter().collect();
        let mut rooms = Vec::new();
        lay(&roots, field, 0, &mut rooms);
        let room = rooms.iter().find(|r| r.limb.label == label).unwrap();
        egui::pos2(room.rect.center().x, room.rect.top() + 8.0)
    }

    #[test]
    fn a_click_flies_in_and_a_right_click_flies_out() {
        let grove = grove(3, 4);
        let ink = Ink::in_mode(true);
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(1.0);
        let mut map = Map {
            modular: false,
            ..Map::default()
        };
        let mut t = 1.0;
        framed(&ctx, &mut map, &grove, vec![], t, ink);
        let at = centre_of(&grove, map.field.unwrap(), "Kenoma");
        t += 0.1;
        framed(
            &ctx,
            &mut map,
            &grove,
            vec![egui::Event::PointerMoved(at)],
            t,
            ink,
        );
        t += 0.1;
        framed(
            &ctx,
            &mut map,
            &grove,
            press(at, egui::PointerButton::Primary),
            t,
            ink,
        );
        assert_eq!(
            map.path.len(),
            2,
            "a click on a room with something in it flies into it"
        );
        assert_eq!(
            map.path[1],
            Spot::at("home", Key::Universe("kenoma".into()))
        );
        map.card = None;
        t += 1.0;
        framed(&ctx, &mut map, &grove, vec![], t, ink);
        t += 0.1;
        framed(
            &ctx,
            &mut map,
            &grove,
            press(egui::pos2(550.0, 400.0), egui::PointerButton::Secondary),
            t,
            ink,
        );
        assert_eq!(
            map.path,
            vec![Spot::multiverse("home")],
            "a right-click returns to the actual parent"
        );
    }

    fn text_at(output: &egui::FullOutput, label: &str) -> Pos2 {
        output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.galley.rect.translate(text.pos.to_vec2()).center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing visible control {label}"))
    }

    #[test]
    fn map_cards_fit_a_split_panel_after_resizing_and_can_be_closed() {
        let grove = grove(2, 20);
        let ctx = crate::test_context();
        ctx.style_mut(|s| s.animation_time = 0.0);
        let mut map = Map {
            modular: false,
            ..Map::default()
        };
        let spot = grove.roots[0].spot.clone();
        let id = egui::Id::new(("map-card", &spot));
        let mut tick = 0.0;
        let mut atlas = super::super::shot::Atlas::default();
        for size in [
            egui::vec2(650.0, 600.0),
            egui::vec2(300.0, 240.0),
            egui::vec2(210.0, 170.0),
        ] {
            let panel = Rect::from_min_size(egui::pos2(500.0, 170.0), size);
            map.card = Some((spot.clone(), panel.right_bottom()));
            let mut frame = |map: &mut Map, events| {
                tick += 0.1;
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            egui::vec2(1280.0, 900.0),
                        )),
                        time: Some(tick),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.label("Sibling panel remains outside the Map popup");
                            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(panel), |ui| {
                                ui.set_clip_rect(panel);
                                map.ui(
                                    ui,
                                    Ink::load(),
                                    &grove,
                                    Layers::default(),
                                    None,
                                    panel.height(),
                                    false,
                                );
                            });
                        });
                    },
                )
            };
            let mut output = None;
            for _ in 0..5 {
                let drawn = frame(&mut map, vec![]);
                atlas.absorb(&drawn);
                output = Some(drawn);
            }
            let card = egui::containers::AreaState::load(&ctx, id).unwrap().rect();
            assert!(
                panel.contains_rect(card),
                "popup escaped split panel: {card:?}, {panel:?}"
            );
            let close = egui::pos2(card.right() - 14.0, card.top() + 14.0);
            frame(&mut map, press(close, egui::PointerButton::Primary));
            assert!(map.card.is_none(), "close button unreachable in {size:?}");
            if let Some(dir) = std::env::var_os("KAOS_LAYOUT_SHOTS") {
                let dir = std::path::PathBuf::from(dir);
                std::fs::create_dir_all(&dir).unwrap();
                super::super::shot::rasterise(&ctx, output.unwrap(), Ink::load(), &atlas)
                    .save_png(dir.join(format!("map-card-{}-{}.png", size.x, size.y)))
                    .unwrap();
            }
        }
    }

    #[test]
    fn every_kind_has_reachable_controls_and_output_in_a_narrow_window() {
        let mut grove = grove(2, 3);
        grove.roots[0].children[0].hang(
            Limb::new(
                Spot::at("home", Key::Law("origin".into(), "quiet".into())),
                "Quiet",
                "law",
                "origin",
            )
            .noting("A long law must remain readable. ".repeat(150)),
        );
        let mut spots = vec![
            grove.roots[0].spot.clone(),
            grove.roots[0].children[0].spot.clone(),
        ];
        fn collect(limb: &Limb, spots: &mut Vec<Spot>) {
            if matches!(
                limb.spot.key,
                Some(Key::God(_) | Key::Being(_, _) | Key::Law(_, _))
            ) && !spots.iter().any(|spot| {
                std::mem::discriminant(&spot.key) == std::mem::discriminant(&limb.spot.key)
                    && spot == &limb.spot
            }) {
                spots.push(limb.spot.clone());
            }
            for child in &limb.children {
                collect(child, spots);
            }
        }
        collect(&grove.roots[0], &mut spots);
        for spot in spots {
            for (label, tab) in [
                ("Details & controls", Inspector::Detail),
                ("Output & chat", Inspector::Output),
            ] {
                let ctx = crate::test_context();
                let mut map = Map {
                    modular: false,
                    ..Map::default()
                };
                map.card = Some((spot.clone(), egui::pos2(340.0, 540.0)));
                let mut t = 1.0;
                let mut frame = |map: &mut Map, events| {
                    t += 0.1;
                    let mut actions = Vec::new();
                    let output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(
                                Pos2::ZERO,
                                egui::vec2(360.0, 600.0),
                            )),
                            time: Some(t),
                            events,
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                actions = map.ui(
                                    ui,
                                    Ink::in_mode(true),
                                    &grove,
                                    Layers::default(),
                                    None,
                                    540.0,
                                    false,
                                );
                            });
                        },
                    );
                    (actions, output)
                };
                for _ in 0..3 {
                    frame(&mut map, vec![]);
                }
                let (_, output) = frame(&mut map, vec![]);
                let at = text_at(&output, label);
                assert!(
                    Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(360.0, 600.0)).contains(at),
                    "{label} is clipped for {spot:?}: {at:?}"
                );
                frame(&mut map, vec![egui::Event::PointerMoved(at)]);
                let (actions, _) = frame(&mut map, press(at, egui::PointerButton::Primary));
                assert_eq!(
                    actions,
                    vec![Action::Inspect(spot.clone(), tab)],
                    "{label} targets its own item"
                );
                assert!(map.card.is_none());
            }
        }
    }

    #[test]
    fn search_reaches_small_deep_items_and_preserves_their_ancestry() {
        let grove = grove(4, 10);
        let all = search(&grove, "being/", true);
        assert!(!all.is_empty());
        let leaf = all.last().unwrap();
        let matches = search(&grove, &identity(&leaf.spot).to_uppercase(), true);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].spot, leaf.spot);
        let path = lineage(&grove, &leaf.spot);
        assert!(path.len() >= 4);
        for pair in path.windows(2) {
            let parent = grove
                .roots
                .iter()
                .find_map(|root| find(root, &pair[0]))
                .unwrap();
            assert!(parent.children.iter().any(|child| child.spot == pair[1]));
        }
        let ctx = crate::test_context();
        let mut map = Map {
            modular: false,
            ..Map::default()
        };
        map.query = identity(&leaf.spot);
        let mut output = framed(&ctx, &mut map, &grove, vec![], 1.0, Ink::in_mode(true)).1;
        for n in 0..3 {
            output = framed(
                &ctx,
                &mut map,
                &grove,
                vec![],
                1.1 + n as f64 * 0.1,
                Ink::in_mode(true),
            )
            .1;
        }
        let at = text_at(&output, "Inspect");
        framed(
            &ctx,
            &mut map,
            &grove,
            vec![egui::Event::PointerMoved(at)],
            1.5,
            Ink::in_mode(true),
        );
        let (actions, _) = framed(
            &ctx,
            &mut map,
            &grove,
            press(at, egui::PointerButton::Primary),
            1.6,
            Ink::in_mode(true),
        );
        assert_eq!(
            actions,
            vec![Action::Inspect(leaf.spot.clone(), Inspector::Detail)]
        );
        map.visit(&grove, &leaf.spot, Pos2::ZERO);
        assert_eq!(map.path, path);
        map.fly_out_to(path.len() - 1, map.field.unwrap());
        assert_eq!(map.path.last(), path.get(path.len() - 2));
    }

    /// The map as a person sees it, in both themes: set KAOS_SKY_SHOTS to a
    /// directory.
    #[test]
    fn shots() {
        let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for light in [true, false] {
            let ink = Ink::in_mode(light);
            let mode = if light { "light" } else { "dark" };
            let grove = grove(5, 7);
            let ctx = egui::Context::default();
            crate::theme::install_theme(&ctx, ink);
            crate::theme::install_fonts(&ctx);
            ctx.set_pixels_per_point(1.0);
            let mut map = Map {
                modular: false,
                ..Map::default()
            };
            let mut atlas = Atlas::default();
            let mut t = 1.0;
            let mut shoot = |map: &mut Map, name: &str, events: Vec<egui::Event>, t: f64| {
                let (_, output) = framed(&ctx, map, &grove, events, t, ink);
                atlas.absorb(&output);
                if !name.is_empty() {
                    rasterise(&ctx, output, ink, &atlas)
                        .save_png(dir.join(format!("map-{mode}-{name}.png")))
                        .unwrap();
                }
            };
            shoot(&mut map, "", vec![], t);
            t += 0.1;
            shoot(&mut map, "01-whole", vec![], t);
            let at = centre_of(&grove, map.field.unwrap(), "Kenoma");
            t += 0.1;
            shoot(&mut map, "02-hover", vec![egui::Event::PointerMoved(at)], t);
            t += 0.1;
            shoot(&mut map, "", press(at, egui::PointerButton::Primary), t);
            t += 0.2;
            shoot(&mut map, "03-flying-in", vec![], t);
            t += 1.0;
            shoot(&mut map, "04-universe", vec![], t);
            map.card = None;
            // Into one God: its agents as cards, the working one red.
            let roots = &grove.roots[0].children[1].children[0];
            let god = roots.spot.clone();
            map.path.push(god);
            t += 1.0;
            shoot(&mut map, "05-god", vec![], t);
            map.card = Some((map.path.last().unwrap().clone(), egui::pos2(850.0, 600.0)));
            shoot(&mut map, "", vec![], t + 0.1);
            shoot(&mut map, "06-details", vec![], t + 0.2);
            map.query = "being/".into();
            map.card = None;
            shoot(&mut map, "07-search", vec![], t + 0.3);
        }
    }
}
