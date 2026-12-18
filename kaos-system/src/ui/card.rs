//! Semantic faces for the system graph.
//!
//! A graph should explain its own execution model before someone opens an
//! inspector. These drawings are deliberately diagrammatic: requests look
//! like requests, an ensemble shows independent candidates converging, a
//! policy shows the rules it applies, and a saved component contains a small
//! system. They are not decoration and they do not borrow a metaphor from a
//! different domain.
//!
//! The controls are part of that contract. Their visuals are drawn from the
//! exact rectangles in [`crate::ui::controls`], which are also the hit areas
//! used by the canvas. A value that can be changed is therefore always visible
//! where it can be changed.

use crate::spec::{Effort, Element};
use crate::ui::{controls, theme::Ink};
use egui::{Align2, FontId, Pos2, Rect, Stroke, Vec2};

/// The working area assigned to an element.
///
/// Size communicates structural complexity, not visual ornament: adaptive
/// work and an ensemble have room to show their decision paths, while a
/// persistence marker remains compact.
#[must_use]
pub fn size(kind: &Element) -> Vec2 {
    match kind {
        Element::Escalate { .. } => Vec2::new(206.0, 152.0),
        Element::Panel { voices, .. } => Vec2::new(96.0 + f32::from(*voices) * 30.0, 158.0),
        Element::Verify { .. } => Vec2::new(168.0, 126.0),
        Element::Agent { .. } => Vec2::new(172.0, 134.0),
        Element::Source { .. } => Vec2::new(152.0, 112.0),
        Element::Refine { .. } => Vec2::new(136.0, 128.0),
        Element::Component { .. } => Vec2::new(152.0, 124.0),
        Element::Router { .. } => Vec2::new(146.0, 92.0),
        Element::Author { .. } => Vec2::new(150.0, 122.0),
        Element::Recall { .. } => Vec2::new(124.0, 114.0),
        Element::Policy(_) => Vec2::new(146.0, 94.0),
        Element::Recorder { .. } => Vec2::new(134.0, 98.0),
        Element::Private => Vec2::new(100.0, 74.0),
        Element::Keep => Vec2::new(104.0, 74.0),
        Element::Out => Vec2::new(90.0, 78.0),
    }
}

/// Draw the semantic face below an element's type strip.
pub fn draw(painter: &egui::Painter, face: Rect, kind: &Element, ink: Ink, live: bool, phase: f32) {
    match kind {
        Element::Source { .. } => request(painter, face, ink, live, phase),
        Element::Out => answer(painter, face, ink, live),
        Element::Agent { effort, .. } => agent(painter, face, *effort, ink, live, phase),
        Element::Author { scope, .. } => metaprogram(painter, face, *scope, ink, live, phase),
        Element::Panel { voices, effort, .. } => ensemble(painter, face, *voices, *effort, ink),
        Element::Escalate { effort, .. } => adaptive(painter, face, *effort, ink, live, phase),
        Element::Verify { effort, .. } => assurance(painter, face, *effort, ink, live),
        Element::Refine { rounds, .. } => iteration(painter, face, *rounds, ink, live, phase),
        Element::Router { lean, .. } => route(painter, face, *lean, ink),
        Element::Recall { .. } => context(painter, face, ink, live, phase),
        Element::Keep => persist(painter, face, ink),
        Element::Private => private_scope(painter, face, ink),
        Element::Recorder { armed } => evaluation(painter, face, *armed, ink, live, phase),
        Element::Policy(_) => policy(painter, face, ink),
        // A component's price is asked of the language rather than read off
        // the element, because an element that stored one could disagree
        // with the source printed beside it.
        Element::Component { source, .. } => component(
            painter,
            face,
            crate::spec::cost::of_source(source).fires,
            ink,
            live,
            phase,
        ),
    }

    draw_controls(painter, face, kind, ink);
}

/// Compatibility renderer for callers that previously wanted a compact face.
///
/// The framework no longer has a separate, text-only representation: the
/// diagram carries the same information at every zoom level.
pub fn minimal_draw(
    painter: &egui::Painter,
    face: Rect,
    kind: &Element,
    ink: Ink,
    live: bool,
    phase: f32,
) {
    draw(painter, face, kind, ink, live, phase);
}

/// Draw an element icon for the palette and type strip.
///
/// Icons are intentionally small versions of the same semantic forms used
/// on the canvas, not font glyphs whose appearance changes across systems.
pub fn icon(painter: &egui::Painter, at: Pos2, r: f32, kind: &Element, ink: Ink) {
    let stroke = Stroke::new((r * 0.2).clamp(0.9, 1.4), ink.dim);
    let fine = Stroke::new((r * 0.14).clamp(0.7, 1.1), ink.faint);
    match kind {
        Element::Source { .. } => {
            let card =
                Rect::from_center_size(at + Vec2::new(r * 0.2, 0.0), Vec2::new(r * 1.1, r * 1.35));
            painter.rect_stroke(card, r * 0.12, stroke);
            arrow(
                painter,
                at - Vec2::new(r, 0.0),
                card.left_center(),
                ink.dim,
                1.0,
                r * 0.28,
            );
            painter.line_segment(
                [
                    Pos2::new(card.left() + r * 0.18, at.y - r * 0.22),
                    Pos2::new(card.right() - r * 0.16, at.y - r * 0.22),
                ],
                fine,
            );
        }
        Element::Out => {
            let card =
                Rect::from_center_size(at - Vec2::new(r * 0.15, 0.0), Vec2::new(r * 1.05, r * 1.3));
            painter.rect_stroke(card, r * 0.12, stroke);
            arrow(
                painter,
                card.right_center(),
                at + Vec2::new(r, 0.0),
                ink.dim,
                1.0,
                r * 0.3,
            );
        }
        Element::Agent { .. } => {
            let cell = Rect::from_center_size(at, Vec2::splat(r * 1.4));
            painter.rect_stroke(cell, r * 0.16, stroke);
            painter.circle_stroke(at - Vec2::new(r * 0.28, 0.0), r * 0.2, fine);
            arrow(
                painter,
                at,
                at + Vec2::new(r * 0.42, 0.0),
                ink.dim,
                1.0,
                r * 0.18,
            );
        }
        Element::Author { .. } => {
            let left = at - Vec2::new(r * 0.68, 0.0);
            let right = at + Vec2::new(r * 0.68, 0.0);
            painter.line_segment([left + Vec2::new(r * 0.22, -r * 0.55), left], stroke);
            painter.line_segment([left, left + Vec2::new(r * 0.22, r * 0.55)], stroke);
            painter.line_segment([right - Vec2::new(r * 0.22, -r * 0.55), right], stroke);
            painter.line_segment([right, right - Vec2::new(r * 0.22, r * 0.55)], stroke);
            painter.line_segment(
                [at - Vec2::new(r * 0.28, 0.0), at + Vec2::new(r * 0.28, 0.0)],
                fine,
            );
        }
        Element::Panel { .. } => {
            for i in 0..3 {
                let card = Rect::from_center_size(
                    at + Vec2::new((i as f32 - 1.0) * r * 0.56, -r * 0.18),
                    Vec2::new(r * 0.45, r * 0.62),
                );
                painter.rect_stroke(card, r * 0.08, fine);
                arrow(
                    painter,
                    card.center_bottom(),
                    at + Vec2::new(0.0, r * 0.58),
                    ink.dim,
                    0.8,
                    r * 0.14,
                );
            }
            painter.circle_stroke(at + Vec2::new(0.0, r * 0.58), r * 0.18, stroke);
        }
        Element::Escalate { .. } => {
            let check = diamond(at, r * 0.42, r * 0.42);
            painter.add(egui::Shape::closed_line(check, stroke));
            arrow(
                painter,
                at - Vec2::new(r, 0.0),
                at - Vec2::new(r * 0.42, 0.0),
                ink.dim,
                1.0,
                r * 0.2,
            );
            arrow(
                painter,
                at + Vec2::new(r * 0.42, 0.0),
                at + Vec2::new(r, -r * 0.42),
                ink.dim,
                1.0,
                r * 0.2,
            );
            arrow(
                painter,
                at + Vec2::new(r * 0.42, 0.0),
                at + Vec2::new(r, r * 0.42),
                ink.dim,
                1.0,
                r * 0.2,
            );
        }
        Element::Verify { .. } => shield_icon(painter, at, r, stroke, fine),
        Element::Refine { .. } => loop_icon(painter, at, r, ink),
        Element::Router { .. } => {
            let gate = diamond(at, r * 0.38, r * 0.38);
            painter.add(egui::Shape::closed_line(gate, stroke));
            arrow(
                painter,
                at - Vec2::new(r, 0.0),
                at - Vec2::new(r * 0.38, 0.0),
                ink.dim,
                1.0,
                r * 0.2,
            );
            arrow(
                painter,
                at + Vec2::new(r * 0.38, 0.0),
                at + Vec2::new(r, -r * 0.52),
                ink.dim,
                1.0,
                r * 0.2,
            );
            arrow(
                painter,
                at + Vec2::new(r * 0.38, 0.0),
                at + Vec2::new(r, r * 0.52),
                ink.dim,
                1.0,
                r * 0.2,
            );
        }
        Element::Recall { .. } => {
            for i in 0..3 {
                let card = Rect::from_center_size(
                    at + Vec2::new((i as f32 - 1.0) * r * 0.13, (1.0 - i as f32) * r * 0.14),
                    Vec2::new(r * 1.25, r * 0.52),
                );
                painter.rect_stroke(card, r * 0.08, fine);
            }
            arrow(
                painter,
                at + Vec2::new(r * 0.72, 0.0),
                at + Vec2::new(r, 0.0),
                ink.dim,
                1.0,
                r * 0.2,
            );
        }
        Element::Keep => {
            let store = Rect::from_center_size(at, Vec2::new(r * 1.45, r * 0.95));
            painter.rect_stroke(store, r * 0.15, stroke);
            painter.line_segment(
                [
                    Pos2::new(store.left(), store.center().y),
                    Pos2::new(store.right(), store.center().y),
                ],
                fine,
            );
            painter.circle_filled(at + Vec2::new(r * 0.4, -r * 0.22), r * 0.11, ink.dim);
        }
        Element::Private => {
            let body =
                Rect::from_center_size(at + Vec2::new(0.0, r * 0.18), Vec2::new(r * 1.15, r * 0.9));
            painter.rect_stroke(body, r * 0.1, stroke);
            let arc = arc_points(
                at + Vec2::new(0.0, -r * 0.1),
                r * 0.38,
                std::f32::consts::PI,
                std::f32::consts::TAU,
                8,
            );
            painter.add(egui::Shape::line(arc, stroke));
        }
        Element::Recorder { .. } => {
            let sheet = Rect::from_center_size(at, Vec2::new(r * 1.25, r * 1.55));
            painter.rect_stroke(sheet, r * 0.08, stroke);
            for i in 0..2 {
                let y = sheet.top() + r * (0.45 + i as f32 * 0.42);
                painter.line_segment(
                    [
                        Pos2::new(sheet.left() + r * 0.22, y),
                        Pos2::new(sheet.right() - r * 0.2, y),
                    ],
                    fine,
                );
            }
            check_mark(
                painter,
                at + Vec2::new(-r * 0.37, -r * 0.28),
                r * 0.16,
                ink.dim,
            );
        }
        Element::Policy(_) => {
            for i in 0..4 {
                let x = at.x + (i as f32 - 1.5) * r * 0.48;
                painter.line_segment(
                    [Pos2::new(x, at.y - r * 0.62), Pos2::new(x, at.y + r * 0.62)],
                    fine,
                );
                painter.circle_stroke(Pos2::new(x, at.y), r * 0.15, stroke);
            }
        }
        Element::Component { .. } => {
            let outer = Rect::from_center_size(at, Vec2::splat(r * 1.6));
            let inner = outer.shrink(r * 0.3);
            painter.rect_stroke(outer, r * 0.1, stroke);
            painter.rect_stroke(inner, r * 0.08, fine);
            arrow(
                painter,
                inner.left_center(),
                inner.right_center(),
                ink.dim,
                0.9,
                r * 0.18,
            );
        }
    }
}

// ── semantic faces ───────────────────────────────────────────────────────

fn request(painter: &egui::Painter, face: Rect, ink: Ink, live: bool, phase: f32) {
    let sheet = face.shrink2(Vec2::new(face.width() * 0.16, face.height() * 0.16));
    painter.rect_filled(sheet, 2.0, ink.sunk);
    painter.rect_stroke(sheet, 2.0, Stroke::new(1.1, ink.ink));
    let x = sheet.left() + sheet.width() * 0.22;
    arrow(
        painter,
        Pos2::new(sheet.left() + sheet.width() * 0.08, sheet.center().y),
        Pos2::new(x, sheet.center().y),
        ink.dim,
        1.1,
        4.0,
    );
    for (i, width) in [0.55, 0.72, 0.38].into_iter().enumerate() {
        let y = sheet.top() + sheet.height() * (0.28 + i as f32 * 0.19);
        painter.line_segment(
            [
                Pos2::new(x + 4.0, y),
                Pos2::new(sheet.left() + sheet.width() * (0.28 + width), y),
            ],
            Stroke::new(1.0, ink.dim),
        );
    }
    if live {
        let cursor_x = sheet.left() + sheet.width() * (0.55 + 0.14 * phase.sin());
        painter.line_segment(
            [
                Pos2::new(cursor_x, sheet.bottom() - sheet.height() * 0.2),
                Pos2::new(cursor_x, sheet.bottom() - sheet.height() * 0.08),
            ],
            Stroke::new(1.0, ink.ink),
        );
    }
    face_label(painter, face, "REQUEST", ink);
}

fn answer(painter: &egui::Painter, face: Rect, ink: Ink, live: bool) {
    let sheet = face.shrink2(Vec2::new(face.width() * 0.18, face.height() * 0.16));
    painter.rect_filled(sheet, 2.0, ink.sunk);
    painter.rect_stroke(sheet, 2.0, Stroke::new(1.1, ink.ink));
    for (i, width) in [0.62, 0.78, 0.48].into_iter().enumerate() {
        let y = sheet.top() + sheet.height() * (0.25 + i as f32 * 0.2);
        painter.line_segment(
            [
                Pos2::new(sheet.left() + 5.0, y),
                Pos2::new(sheet.left() + sheet.width() * width, y),
            ],
            Stroke::new(1.0, ink.dim),
        );
    }
    arrow(
        painter,
        Pos2::new(sheet.right() - 2.0, sheet.center().y),
        face.right_center() - Vec2::new(5.0, 0.0),
        if live { ink.ink } else { ink.dim },
        1.3,
        4.0,
    );
    face_label(painter, face, "ANSWER", ink);
}

fn agent(painter: &egui::Painter, face: Rect, effort: Effort, ink: Ink, live: bool, phase: f32) {
    let area = Rect::from_min_max(
        face.min + Vec2::new(9.0, 8.0),
        face.max - Vec2::new(54.0, 26.0),
    );
    painter.rect_filled(area, 2.0, ink.sunk);
    painter.rect_stroke(area, 2.0, Stroke::new(1.0, ink.ink));
    let input = Rect::from_center_size(
        Pos2::new(area.left() + area.width() * 0.22, area.center().y),
        Vec2::new(area.width() * 0.25, area.height() * 0.46),
    );
    let model = Rect::from_center_size(
        Pos2::new(area.left() + area.width() * 0.57, area.center().y),
        Vec2::new(area.width() * 0.26, area.height() * 0.58),
    );
    let result = Rect::from_center_size(
        Pos2::new(area.left() + area.width() * 0.84, area.center().y),
        Vec2::new(area.width() * 0.15, area.height() * 0.4),
    );
    for (box_, text) in [(input, "ASK"), (model, "MODEL"), (result, "OUT")] {
        painter.rect_stroke(box_, 1.5, Stroke::new(0.9, ink.dim));
        centered(painter, box_.center(), text, 6.5, ink.faint);
    }
    arrow(
        painter,
        input.right_center(),
        model.left_center(),
        ink.dim,
        1.0,
        3.0,
    );
    arrow(
        painter,
        model.right_center(),
        result.left_center(),
        ink.dim,
        1.0,
        3.0,
    );
    let stages = effort.index() + 1;
    for i in 0..4 {
        let p = Pos2::new(area.left() + 8.0 + i as f32 * 8.0, area.bottom() - 7.0);
        painter.circle_filled(p, 2.0, if i < stages { ink.gold } else { ink.rule });
    }
    if live {
        let pulse_x = area.left() + area.width() * (0.26 + 0.52 * ((phase.sin() + 1.0) * 0.5));
        painter.circle_filled(Pos2::new(pulse_x, area.center().y), 2.0, ink.ink);
    }
    face_label(painter, face, "MODEL CALL", ink);
}

fn metaprogram(painter: &egui::Painter, face: Rect, scope: u8, ink: Ink, live: bool, phase: f32) {
    let sheet = Rect::from_min_max(
        face.min + Vec2::new(9.0, 8.0),
        face.max - Vec2::new(51.0, 22.0),
    );
    painter.rect_filled(sheet, 2.0, ink.sunk);
    painter.rect_stroke(sheet, 2.0, Stroke::new(1.0, ink.ink));
    let left = sheet.left() + 11.0;
    let right = sheet.right() - 9.0;
    for row in 0..3 {
        let y = sheet.top() + 10.0 + row as f32 * 10.0;
        let start = left + row as f32 * 5.0;
        painter.line_segment(
            [Pos2::new(start, y), Pos2::new(right - row as f32 * 8.0, y)],
            Stroke::new(1.0, if live && row == 2 { ink.ink } else { ink.dim }),
        );
        painter.circle_filled(Pos2::new(left - 4.0, y), 1.5, ink.faint);
    }
    let level = usize::from(scope.min(3)) + 1;
    for i in 0..4 {
        let x = sheet.left() + 13.0 + i as f32 * 16.0;
        let y = sheet.bottom() - 9.0;
        painter.rect_filled(
            Rect::from_center_size(Pos2::new(x, y), Vec2::new(9.0, 5.0)),
            1.0,
            if i < level { ink.dim } else { ink.rule },
        );
    }
    if live {
        let x = sheet.left() + 15.0 + (phase.sin() + 1.0) * 0.5 * (sheet.width() - 30.0);
        painter.circle_filled(Pos2::new(x, sheet.bottom() - 9.0), 1.8, ink.ink);
    }
    face_label(painter, face, "BUILD → RUN", ink);
}

fn ensemble(painter: &egui::Painter, face: Rect, voices: u8, effort: Effort, ink: Ink) {
    let join_y = face.bottom() - 31.0;
    let source = Pos2::new(face.left() + 10.0, face.top() + 14.0);
    let judge = Rect::from_center_size(
        Pos2::new(face.center().x, join_y),
        Vec2::new((face.width() * 0.27).clamp(34.0, 55.0), 14.0),
    );
    painter.rect_filled(judge, 1.5, ink.sunk);
    painter.rect_stroke(judge, 1.5, Stroke::new(1.0, ink.ink));
    centered(painter, judge.center(), "JUDGE", 6.5, ink.dim);
    let spread = (face.width() - 30.0) / f32::from(voices.max(2));
    for i in 0..voices.max(2) {
        let x = face.left() + 15.0 + (f32::from(i) + 0.5) * spread;
        let start = Pos2::new(x, face.top() + 18.0);
        arrow(painter, source, start, ink.rule, 0.8, 2.0);
        arrow(
            painter,
            Pos2::new(x, face.bottom() - 46.0),
            judge.center_top(),
            ink.dim,
            0.9,
            2.5,
        );
    }
    arrow(
        painter,
        judge.right_center(),
        face.right_center() - Vec2::new(7.0, 0.0),
        ink.dim,
        1.0,
        3.0,
    );
    let effort_tag = format!("{} ×{}", effort.label(), effort.weight());
    centered(
        painter,
        Pos2::new(face.left() + 24.0, face.bottom() - 8.0),
        &effort_tag,
        6.0,
        ink.faint,
    );
}

fn adaptive(painter: &egui::Painter, face: Rect, effort: Effort, ink: Ink, live: bool, phase: f32) {
    let y = face.top() + face.height() * 0.34;
    let first = Rect::from_center_size(
        Pos2::new(face.left() + face.width() * 0.23, y),
        Vec2::new(face.width() * 0.22, 24.0),
    );
    let check = Pos2::new(face.center().x, y);
    let second = Rect::from_center_size(
        Pos2::new(
            face.left() + face.width() * 0.76,
            face.top() + face.height() * 0.22,
        ),
        Vec2::new(face.width() * 0.22, 22.0),
    );
    let settle = Rect::from_center_size(
        Pos2::new(
            face.left() + face.width() * 0.76,
            face.top() + face.height() * 0.61,
        ),
        Vec2::new(face.width() * 0.22, 22.0),
    );
    for (box_, text) in [(first, "FIRST"), (second, "DEEPEN"), (settle, "SETTLE")] {
        painter.rect_filled(box_, 1.5, ink.sunk);
        painter.rect_stroke(box_, 1.5, Stroke::new(0.9, ink.dim));
        centered(painter, box_.center(), text, 6.0, ink.faint);
    }
    arrow(
        painter,
        face.left_center() + Vec2::new(5.0, -face.height() * 0.16),
        first.left_center(),
        ink.dim,
        1.0,
        3.0,
    );
    arrow(
        painter,
        first.right_center(),
        check - Vec2::new(10.0, 0.0),
        ink.dim,
        1.0,
        3.0,
    );
    let gate = diamond(check, 10.0, 10.0);
    painter.add(egui::Shape::closed_line(gate, Stroke::new(1.1, ink.ink)));
    centered(painter, check, "?", 7.0, ink.dim);
    arrow(
        painter,
        check + Vec2::new(10.0, -3.0),
        second.left_center(),
        ink.dim,
        0.9,
        3.0,
    );
    arrow(
        painter,
        check + Vec2::new(10.0, 3.0),
        settle.left_center(),
        ink.dim,
        0.9,
        3.0,
    );
    arrow(
        painter,
        second.right_center(),
        face.right_center() - Vec2::new(7.0, face.height() * 0.28),
        ink.dim,
        0.9,
        3.0,
    );
    arrow(
        painter,
        settle.right_center(),
        face.right_center() - Vec2::new(7.0, face.height() * 0.09),
        ink.dim,
        0.9,
        3.0,
    );
    let line_y = face.bottom() - 16.0;
    painter.line_segment(
        [
            Pos2::new(face.left() + 12.0, line_y),
            Pos2::new(face.right() - 50.0, line_y),
        ],
        Stroke::new(1.0, ink.rule),
    );
    centered(
        painter,
        Pos2::new(face.left() + 49.0, line_y - 7.0),
        &format!("CHECK · {}", effort.label()),
        6.2,
        ink.faint,
    );
    if live {
        let pulse = Pos2::new(
            face.left() + face.width() * (0.3 + 0.22 * ((phase.sin() + 1.0) * 0.5)),
            y,
        );
        painter.circle_filled(pulse, 2.0, ink.ink);
    }
}

fn assurance(painter: &egui::Painter, face: Rect, effort: Effort, ink: Ink, live: bool) {
    let center = Pos2::new(face.center().x - 12.0, face.top() + face.height() * 0.42);
    let w = (face.width() * 0.2).clamp(17.0, 30.0);
    let h = (face.height() * 0.28).clamp(18.0, 28.0);
    let shield = vec![
        center + Vec2::new(-w, -h),
        center + Vec2::new(w, -h),
        center + Vec2::new(w * 0.88, h * 0.2),
        center + Vec2::new(0.0, h),
        center + Vec2::new(-w * 0.88, h * 0.2),
    ];
    painter.add(egui::Shape::convex_polygon(
        shield.clone(),
        ink.sunk,
        Stroke::NONE,
    ));
    painter.add(egui::Shape::closed_line(shield, Stroke::new(1.2, ink.ink)));
    check_mark(painter, center, h * 0.32, ink.dim);
    let work = Rect::from_center_size(
        Pos2::new(face.left() + 26.0, center.y),
        Vec2::new(24.0, 16.0),
    );
    painter.rect_stroke(work, 1.5, Stroke::new(0.9, ink.dim));
    centered(painter, work.center(), "WORK", 5.5, ink.faint);
    arrow(
        painter,
        work.right_center(),
        center - Vec2::new(w + 2.0, 0.0),
        ink.dim,
        1.0,
        3.0,
    );
    let corrected = Rect::from_center_size(
        Pos2::new(face.right() - 36.0, center.y),
        Vec2::new(29.0, 16.0),
    );
    painter.rect_stroke(corrected, 1.5, Stroke::new(0.9, ink.dim));
    centered(painter, corrected.center(), "FIX", 5.5, ink.faint);
    arrow(
        painter,
        center + Vec2::new(w + 1.0, 0.0),
        corrected.left_center(),
        ink.dim,
        1.0,
        3.0,
    );
    centered(
        painter,
        Pos2::new(face.center().x - 12.0, face.bottom() - 10.0),
        &format!("REQUEST CHECK · {}", effort.label()),
        6.2,
        if live { ink.dim } else { ink.faint },
    );
}

fn iteration(painter: &egui::Painter, face: Rect, rounds: u8, ink: Ink, live: bool, phase: f32) {
    let center = Pos2::new(face.center().x, face.top() + face.height() * 0.43);
    let radius = (face.width().min(face.height()) * 0.31).clamp(24.0, 39.0);
    let arc = arc_points(center, radius, -2.55, 2.65, 28);
    painter.add(egui::Shape::line(arc, Stroke::new(1.2, ink.dim)));
    let start = center + Vec2::new(2.65_f32.cos(), 2.65_f32.sin()) * radius;
    let end = center + Vec2::new(2.65_f32.cos(), 2.65_f32.sin()) * (radius - 1.0);
    arrow(painter, start - Vec2::new(7.0, 0.0), end, ink.dim, 1.1, 3.5);
    let draft = Rect::from_center_size(
        Pos2::new(face.left() + 22.0, face.top() + 22.0),
        Vec2::new(25.0, 14.0),
    );
    let settled = Rect::from_center_size(
        Pos2::new(face.right() - 23.0, face.bottom() - 27.0),
        Vec2::new(29.0, 14.0),
    );
    for (box_, text) in [(draft, "DRAFT"), (settled, "SETTLE")] {
        painter.rect_stroke(box_, 1.5, Stroke::new(0.8, ink.faint));
        centered(painter, box_.center(), text, 5.4, ink.faint);
    }
    arrow(
        painter,
        draft.right_center(),
        center - Vec2::new(radius * 0.52, radius * 0.36),
        ink.rule,
        0.8,
        2.5,
    );
    arrow(
        painter,
        center + Vec2::new(radius * 0.5, radius * 0.38),
        settled.left_center(),
        ink.rule,
        0.8,
        2.5,
    );
    if live {
        let angle = phase * 1.6;
        painter.circle_filled(
            center + Vec2::new(angle.cos(), angle.sin()) * radius,
            2.0,
            ink.ink,
        );
    }
    face_label(
        painter,
        face,
        &format!("UP TO {} REVISIONS", rounds.max(1)),
        ink,
    );
}

fn route(painter: &egui::Painter, face: Rect, lean: u8, ink: Ink) {
    let gate = Pos2::new(face.center().x, face.top() + face.height() * 0.5);
    let width = (face.width() * 0.15).clamp(12.0, 20.0);
    let height = (face.height() * 0.23).clamp(11.0, 18.0);
    painter.add(egui::Shape::convex_polygon(
        diamond(gate, width, height),
        ink.sunk,
        Stroke::NONE,
    ));
    painter.add(egui::Shape::closed_line(
        diamond(gate, width, height),
        Stroke::new(1.1, ink.ink),
    ));
    centered(painter, gate, "IF", 6.5, ink.dim);
    arrow(
        painter,
        face.left_center() + Vec2::new(6.0, 0.0),
        gate - Vec2::new(width, 0.0),
        ink.dim,
        1.0,
        3.0,
    );
    let upper = Pos2::new(face.right() - 9.0, face.top() + face.height() * 0.27);
    let lower = Pos2::new(face.right() - 9.0, face.top() + face.height() * 0.73);
    arrow(
        painter,
        gate + Vec2::new(width, -height * 0.4),
        upper,
        ink.dim,
        1.0,
        3.0,
    );
    arrow(
        painter,
        gate + Vec2::new(width, height * 0.4),
        lower,
        ink.dim,
        1.0,
        3.0,
    );
    centered(
        painter,
        Pos2::new(face.right() - 18.0, upper.y - 7.0),
        "A",
        6.0,
        if lean == 0 { ink.dim } else { ink.faint },
    );
    centered(
        painter,
        Pos2::new(face.right() - 18.0, lower.y + 7.0),
        "B",
        6.0,
        if lean == 2 { ink.dim } else { ink.faint },
    );
}

fn context(painter: &egui::Painter, face: Rect, ink: Ink, live: bool, phase: f32) {
    let base = Rect::from_min_size(
        face.min + Vec2::new(face.width() * 0.19, face.height() * 0.23),
        Vec2::new(face.width() * 0.53, face.height() * 0.47),
    );
    for i in 0..3 {
        let card = base.translate(Vec2::new(i as f32 * 4.0, -(i as f32) * 4.0));
        painter.rect_filled(card, 1.5, ink.sunk);
        painter.rect_stroke(
            card,
            1.5,
            Stroke::new(0.9, if i == 2 { ink.ink } else { ink.rule }),
        );
        painter.line_segment(
            [
                Pos2::new(card.left() + 7.0, card.top() + 9.0),
                Pos2::new(card.right() - 7.0, card.top() + 9.0),
            ],
            Stroke::new(0.8, ink.faint),
        );
    }
    arrow(
        painter,
        Pos2::new(base.right() + 12.0, base.center().y),
        face.right_center() - Vec2::new(6.0, 0.0),
        ink.dim,
        1.0,
        3.0,
    );
    if live {
        painter.circle_filled(
            Pos2::new(
                base.left() + 10.0 + (phase.sin() + 1.0) * 0.5 * (base.width() - 20.0),
                base.center().y,
            ),
            1.8,
            ink.ink,
        );
    }
    face_label(painter, face, "CONTEXT", ink);
}

fn persist(painter: &egui::Painter, face: Rect, ink: Ink) {
    let store = Rect::from_center_size(
        Pos2::new(face.center().x, face.top() + face.height() * 0.42),
        Vec2::new(face.width() * 0.58, face.height() * 0.34),
    );
    painter.rect_filled(store, 3.0, ink.sunk);
    painter.rect_stroke(store, 3.0, Stroke::new(1.1, ink.ink));
    let ellipse_center = Pos2::new(store.center().x, store.top());
    let ellipse = (0..=18)
        .map(|i| {
            let angle = i as f32 / 18.0 * std::f32::consts::TAU;
            ellipse_center
                + Vec2::new(
                    angle.cos() * store.width() * 0.5,
                    angle.sin() * store.height() * 0.175,
                )
        })
        .collect();
    painter.add(egui::Shape::closed_line(ellipse, Stroke::new(1.0, ink.dim)));
    painter.line_segment(
        [
            Pos2::new(store.left(), store.center().y),
            Pos2::new(store.right(), store.center().y),
        ],
        Stroke::new(0.9, ink.rule),
    );
    painter.circle_filled(store.right_top() + Vec2::new(-7.0, 7.0), 2.2, ink.dim);
    face_label(painter, face, "PERSIST", ink);
}

fn private_scope(painter: &egui::Painter, face: Rect, ink: Ink) {
    let boundary = face.shrink2(Vec2::new(face.width() * 0.16, face.height() * 0.19));
    painter.rect_filled(boundary, boundary.height() * 0.24, ink.sunk);
    painter.rect_stroke(
        boundary,
        boundary.height() * 0.24,
        Stroke::new(1.1, ink.ink),
    );
    let lock_body = Rect::from_center_size(
        Pos2::new(boundary.center().x, boundary.center().y + 6.0),
        Vec2::new(boundary.width() * 0.3, boundary.height() * 0.34),
    );
    painter.rect_stroke(lock_body, 1.5, Stroke::new(1.0, ink.dim));
    let arc = arc_points(
        Pos2::new(
            lock_body.center().x,
            lock_body.top() + lock_body.height() * 0.18,
        ),
        lock_body.width() * 0.32,
        std::f32::consts::PI,
        std::f32::consts::TAU,
        10,
    );
    painter.add(egui::Shape::line(arc, Stroke::new(1.0, ink.dim)));
    painter.circle_filled(lock_body.center(), 1.6, ink.dim);
    face_label(painter, face, "PRIVATE", ink);
}

fn evaluation(painter: &egui::Painter, face: Rect, armed: bool, ink: Ink, live: bool, phase: f32) {
    let ledger = Rect::from_min_max(
        face.min + Vec2::new(12.0, 8.0),
        face.max - Vec2::new(12.0, 35.0),
    );
    painter.rect_filled(ledger, 1.5, ink.sunk);
    painter.rect_stroke(ledger, 1.5, Stroke::new(1.0, ink.ink));
    for i in 0..3 {
        let y = ledger.top() + 10.0 + i as f32 * 11.0;
        painter.rect_stroke(
            Rect::from_center_size(Pos2::new(ledger.left() + 10.0, y), Vec2::splat(4.5)),
            0.6,
            Stroke::new(0.8, if armed { ink.dim } else { ink.rule }),
        );
        painter.line_segment(
            [
                Pos2::new(ledger.left() + 17.0, y),
                Pos2::new(ledger.right() - 8.0, y),
            ],
            Stroke::new(0.8, ink.faint),
        );
    }
    if live && armed {
        let y = ledger.top() + 10.0 + ((phase.sin() + 1.0) * 0.5 * 2.0).round() * 11.0;
        painter.circle_filled(Pos2::new(ledger.left() + 10.0, y), 1.8, ink.ink);
    }
    face_label(painter, face, "EVALUATION", ink);
}

fn policy(painter: &egui::Painter, face: Rect, ink: Ink) {
    let y = face.bottom() - 14.0;
    painter.line_segment(
        [
            Pos2::new(face.left() + 9.0, y),
            Pos2::new(face.right() - 9.0, y),
        ],
        Stroke::new(1.0, ink.rule),
    );
    for i in 0..4 {
        let x = face.left() + face.width() * (0.18 + i as f32 * 0.215);
        arrow(
            painter,
            Pos2::new(x, y - 4.0),
            Pos2::new(x, y - 10.0),
            ink.faint,
            0.8,
            2.0,
        );
    }
    face_label(painter, face, "POLICY LAYER", ink);
}

fn component(painter: &egui::Painter, face: Rect, fires: u32, ink: Ink, live: bool, phase: f32) {
    let outer = face.shrink2(Vec2::new(face.width() * 0.14, face.height() * 0.16));
    painter.rect_filled(outer, 2.0, ink.sunk);
    painter.rect_stroke(outer, 2.0, Stroke::new(1.1, ink.ink));
    let first = Rect::from_center_size(
        Pos2::new(outer.left() + outer.width() * 0.22, outer.center().y),
        Vec2::new(outer.width() * 0.18, outer.height() * 0.32),
    );
    let second = Rect::from_center_size(
        Pos2::new(outer.center().x, outer.center().y),
        Vec2::new(outer.width() * 0.2, outer.height() * 0.42),
    );
    let third = Rect::from_center_size(
        Pos2::new(outer.right() - outer.width() * 0.2, outer.center().y),
        Vec2::new(outer.width() * 0.16, outer.height() * 0.28),
    );
    for box_ in [first, second, third] {
        painter.rect_stroke(box_, 1.0, Stroke::new(0.9, ink.dim));
    }
    arrow(
        painter,
        first.right_center(),
        second.left_center(),
        ink.dim,
        0.9,
        3.0,
    );
    arrow(
        painter,
        second.right_center(),
        third.left_center(),
        ink.dim,
        0.9,
        3.0,
    );
    if live {
        let x = outer.left() + 8.0 + (phase.sin() + 1.0) * 0.5 * (outer.width() - 16.0);
        painter.circle_filled(Pos2::new(x, outer.bottom() - 8.0), 1.8, ink.ink);
    }
    face_label(
        painter,
        face,
        &if fires == 0 {
            "COMPONENT".into()
        } else {
            format!("COMPONENT · {fires} CALLS")
        },
        ink,
    );
}

// ── controls ─────────────────────────────────────────────────────────────

/// Draw all controls in the same geometry that receives pointer input.
fn draw_controls(painter: &egui::Painter, face: Rect, kind: &Element, ink: Ink) {
    let scale = face_scale(face, kind);
    let logical_face = face.size() / scale;
    for control in controls::of(kind, logical_face) {
        let rect = Rect::from_min_size(
            face.min + control.at.min.to_vec2() * scale,
            control.at.size() * scale,
        );
        let value = controls::value(kind, control.knob);
        match (kind, control.knob) {
            (Element::Panel { voices, .. }, controls::Knob::Deliberation) => {
                ensemble_parameter(painter, rect, *voices, value, ink)
            }
            (Element::Refine { .. }, controls::Knob::Rounds) => {
                iteration_parameter(painter, rect, value, ink)
            }
            _ if control.vertical => vertical_parameter(painter, rect, control.knob, value, ink),
            _ => horizontal_parameter(painter, rect, control.knob, value, ink),
        }
    }
}

/// The floor supplies faces at their current zoom. Recover its logical
/// coordinate space so control rectangles remain aligned at every zoom level.
fn face_scale(face: Rect, kind: &Element) -> f32 {
    let nominal = size(kind);
    (face.width() / nominal.x.max(1.0)).max(0.01)
}

fn ensemble_parameter(painter: &egui::Painter, rect: Rect, voices: u8, effort: u8, ink: Ink) {
    painter.rect_filled(rect, 2.0, ink.sunk);
    painter.rect_stroke(rect, 2.0, Stroke::new(0.9, ink.dim));
    let n = usize::from(voices.max(2));
    let gap = (rect.width() * 0.04).max(2.0);
    let width = ((rect.width() - gap * (n as f32 + 1.0)) / n as f32).max(7.0);
    let card_h = (rect.height() * 0.54).max(15.0);
    let y = rect.top() + rect.height() * 0.34;
    for i in 0..n {
        let card = Rect::from_min_size(
            Pos2::new(rect.left() + gap + i as f32 * (width + gap), y),
            Vec2::new(width, card_h),
        );
        painter.rect_filled(card, 1.0, ink.panel);
        painter.rect_stroke(card, 1.0, Stroke::new(0.75, ink.faint));
        for row in 0..2 {
            let ly = card.top() + card.height() * (0.32 + row as f32 * 0.25);
            painter.line_segment(
                [
                    Pos2::new(card.left() + 2.0, ly),
                    Pos2::new(card.right() - 2.0, ly),
                ],
                Stroke::new(0.65, ink.faint),
            );
        }
        arrow(
            painter,
            card.center_bottom(),
            Pos2::new(card.center().x, rect.bottom() - 6.0),
            ink.rule,
            0.65,
            2.0,
        );
    }
    centered(
        painter,
        Pos2::new(rect.left() + 5.0, rect.top() + 6.0),
        "INDEPENDENT",
        5.2,
        ink.faint,
    );
    let effort_label = effort_value(effort);
    centered(
        painter,
        Pos2::new(rect.right() - 12.0, rect.top() + 6.0),
        effort_label,
        5.5,
        ink.gold,
    );
}

fn iteration_parameter(painter: &egui::Painter, rect: Rect, value: u8, ink: Ink) {
    let center = rect.center();
    let radius = rect.width().min(rect.height()) * 0.37;
    painter.circle_filled(center, radius, ink.sunk);
    painter.circle_stroke(center, radius, Stroke::new(1.0, ink.gold));
    let arc = arc_points(center, radius + 3.0, -2.2, 2.3, 18);
    painter.add(egui::Shape::line(arc, Stroke::new(0.9, ink.dim)));
    let angle = -2.2 + (f32::from(value) / 3.0) * 4.5;
    let marker = center + Vec2::new(angle.cos(), angle.sin()) * (radius - 4.0);
    painter.line_segment([center, marker], Stroke::new(1.2, ink.gold));
    centered(
        painter,
        center + Vec2::new(0.0, -5.0),
        "LOOP",
        5.5,
        ink.faint,
    );
    centered(
        painter,
        center + Vec2::new(0.0, 6.0),
        &format!("{}×", value + 1),
        6.5,
        ink.gold,
    );
}

fn vertical_parameter(
    painter: &egui::Painter,
    rect: Rect,
    knob: controls::Knob,
    value: u8,
    ink: Ink,
) {
    painter.rect_filled(rect, 2.0, ink.sunk);
    painter.rect_stroke(rect, 2.0, Stroke::new(0.9, parameter_tone(knob, ink)));
    let label_y = rect.top() + (rect.height() * 0.16).min(6.0);
    centered(
        painter,
        Pos2::new(rect.center().x, label_y),
        parameter_label(knob),
        4.9,
        ink.faint,
    );
    let rail = Rect::from_center_size(
        Pos2::new(rect.center().x, rect.center().y + rect.height() * 0.06),
        Vec2::new(3.0, (rect.height() * 0.43).max(7.0)),
    );
    painter.rect_filled(rail, 1.5, ink.panel);
    painter.rect_stroke(rail, 1.5, Stroke::new(0.65, ink.rule));
    let fraction = parameter_fraction(knob, value);
    let dot = Pos2::new(rail.center().x, rail.bottom() - rail.height() * fraction);
    painter.circle_filled(dot, 2.2, parameter_tone(knob, ink));
    let value_y = rect.bottom() - (rect.height() * 0.15).min(5.0);
    centered(
        painter,
        Pos2::new(rect.center().x, value_y),
        parameter_value(knob, value),
        5.0,
        parameter_tone(knob, ink),
    );
}

fn horizontal_parameter(
    painter: &egui::Painter,
    rect: Rect,
    knob: controls::Knob,
    value: u8,
    ink: Ink,
) {
    painter.rect_filled(rect, 2.0, ink.sunk);
    painter.rect_stroke(rect, 2.0, Stroke::new(0.9, parameter_tone(knob, ink)));
    let text_y = rect.center().y;
    painter.text(
        Pos2::new(rect.left() + 4.0, text_y),
        Align2::LEFT_CENTER,
        parameter_label(knob),
        FontId::monospace((rect.height() * 0.29).clamp(4.8, 6.8)),
        ink.faint,
    );
    let steps = parameter_steps(knob);
    let track_left = rect.left() + rect.width() * 0.43;
    let track_right = rect.right() - rect.width() * 0.2;
    let y = rect.center().y;
    painter.line_segment(
        [Pos2::new(track_left, y), Pos2::new(track_right, y)],
        Stroke::new(0.8, ink.rule),
    );
    for i in 0..=steps {
        let x = egui::lerp(track_left..=track_right, i as f32 / steps as f32);
        painter.circle_filled(Pos2::new(x, y), 1.3, ink.faint);
    }
    let at = egui::lerp(track_left..=track_right, parameter_fraction(knob, value));
    painter.circle_filled(Pos2::new(at, y), 2.5, parameter_tone(knob, ink));
    painter.text(
        Pos2::new(rect.right() - 3.0, text_y),
        Align2::RIGHT_CENTER,
        parameter_value(knob, value),
        FontId::monospace((rect.height() * 0.3).clamp(5.0, 7.0)),
        parameter_tone(knob, ink),
    );
}

fn parameter_label(knob: controls::Knob) -> &'static str {
    match knob {
        controls::Knob::Deliberation => "THINK",
        controls::Knob::Voices => "TAKES",
        controls::Knob::Scope => "SCOPE",
        controls::Knob::Lean => "PREFER",
        controls::Knob::Rounds => "ROUNDS",
        controls::Knob::Record => "CAPTURE",
        controls::Knob::Space => "CONTEXT",
        controls::Knob::Gate => "RULE",
        controls::Knob::Drive => "EFFORT",
        controls::Knob::Limit => "LIMIT",
    }
}

fn parameter_value(knob: controls::Knob, value: u8) -> &'static str {
    match knob {
        controls::Knob::Deliberation => effort_value(value),
        controls::Knob::Voices => match value.min(3) {
            0 => "2",
            1 => "3",
            2 => "4",
            _ => "5",
        },
        controls::Knob::Scope => match value.min(3) {
            0 => "CHAIN",
            1 => "CHOICE",
            2 => "PRODUCT",
            _ => "FULL",
        },
        controls::Knob::Lean => match value.min(2) {
            0 => "A",
            1 => "EVEN",
            _ => "B",
        },
        controls::Knob::Rounds => match value.min(3) {
            0 => "1×",
            1 => "2×",
            2 => "3×",
            _ => "4×",
        },
        controls::Knob::Record | controls::Knob::Space | controls::Knob::Gate => {
            if value == 0 {
                "OFF"
            } else {
                "ON"
            }
        }
        controls::Knob::Drive => match value.min(4) {
            0 => "OFF",
            1 => "LOW",
            2 => "MED",
            3 => "HIGH",
            _ => "MAX",
        },
        controls::Knob::Limit => match value.min(4) {
            0 => "NONE",
            1 => "256",
            2 => "512",
            3 => "1K",
            _ => "2K",
        },
    }
}

fn effort_value(value: u8) -> &'static str {
    match value.min(3) {
        0 => "LOW",
        1 => "MED",
        2 => "HIGH",
        _ => "MAX",
    }
}

fn parameter_steps(knob: controls::Knob) -> u8 {
    match knob {
        controls::Knob::Deliberation
        | controls::Knob::Scope
        | controls::Knob::Rounds
        | controls::Knob::Voices => 3,
        controls::Knob::Lean => 2,
        controls::Knob::Record | controls::Knob::Space | controls::Knob::Gate => 1,
        controls::Knob::Drive | controls::Knob::Limit => 4,
    }
}

fn parameter_fraction(knob: controls::Knob, value: u8) -> f32 {
    f32::from(value.min(parameter_steps(knob))) / f32::from(parameter_steps(knob).max(1))
}

fn parameter_tone(knob: controls::Knob, ink: Ink) -> egui::Color32 {
    match knob {
        // These settings directly increase paid model work. Gold preserves
        // the application's single colour contract: it means spend.
        controls::Knob::Deliberation
        | controls::Knob::Voices
        | controls::Knob::Rounds
        | controls::Knob::Drive => ink.gold,
        controls::Knob::Scope => ink.dim,
        controls::Knob::Lean
        | controls::Knob::Record
        | controls::Knob::Space
        | controls::Knob::Gate
        | controls::Knob::Limit => ink.dim,
    }
}

// ── drawing primitives ───────────────────────────────────────────────────

fn face_label(painter: &egui::Painter, face: Rect, text: &str, ink: Ink) {
    centered(
        painter,
        Pos2::new(face.center().x, face.bottom() - 8.0),
        text,
        6.5,
        ink.faint,
    );
}

fn centered(painter: &egui::Painter, at: Pos2, text: &str, size: f32, color: egui::Color32) {
    painter.text(
        at,
        Align2::CENTER_CENTER,
        text,
        FontId::monospace(size),
        color,
    );
}

fn arrow(
    painter: &egui::Painter,
    from: Pos2,
    to: Pos2,
    color: egui::Color32,
    width: f32,
    head: f32,
) {
    let delta = to - from;
    let length = delta.length();
    if length <= 0.01 {
        return;
    }
    let direction = delta / length;
    let normal = Vec2::new(-direction.y, direction.x);
    painter.line_segment([from, to], Stroke::new(width, color));
    painter.line_segment(
        [to, to - direction * head + normal * head * 0.56],
        Stroke::new(width, color),
    );
    painter.line_segment(
        [to, to - direction * head - normal * head * 0.56],
        Stroke::new(width, color),
    );
}

fn diamond(center: Pos2, half_width: f32, half_height: f32) -> Vec<Pos2> {
    vec![
        center - Vec2::new(half_width, 0.0),
        center - Vec2::new(0.0, half_height),
        center + Vec2::new(half_width, 0.0),
        center + Vec2::new(0.0, half_height),
    ]
}

fn arc_points(center: Pos2, radius: f32, from: f32, to: f32, steps: usize) -> Vec<Pos2> {
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps.max(1) as f32;
            let angle = from + (to - from) * t;
            center + Vec2::new(angle.cos(), angle.sin()) * radius
        })
        .collect()
}

fn check_mark(painter: &egui::Painter, center: Pos2, r: f32, color: egui::Color32) {
    painter.add(egui::Shape::line(
        vec![
            center + Vec2::new(-r, 0.0),
            center + Vec2::new(-r * 0.25, r * 0.65),
            center + Vec2::new(r, -r * 0.72),
        ],
        Stroke::new(1.15, color),
    ));
}

fn shield_icon(painter: &egui::Painter, at: Pos2, r: f32, stroke: Stroke, fine: Stroke) {
    let points = vec![
        at + Vec2::new(-r * 0.65, -r * 0.65),
        at + Vec2::new(r * 0.65, -r * 0.65),
        at + Vec2::new(r * 0.52, r * 0.18),
        at + Vec2::new(0.0, r * 0.72),
        at + Vec2::new(-r * 0.52, r * 0.18),
    ];
    painter.add(egui::Shape::closed_line(points, stroke));
    painter.add(egui::Shape::line(
        vec![
            at + Vec2::new(-r * 0.28, 0.0),
            at + Vec2::new(-r * 0.05, r * 0.25),
            at + Vec2::new(r * 0.34, -r * 0.3),
        ],
        fine,
    ));
}

fn loop_icon(painter: &egui::Painter, at: Pos2, r: f32, ink: Ink) {
    let arc = arc_points(at, r * 0.7, -2.25, 2.55, 16);
    painter.add(egui::Shape::line(arc, Stroke::new(1.0, ink.dim)));
    let tip = at + Vec2::new(2.55_f32.cos(), 2.55_f32.sin()) * r * 0.7;
    arrow(
        painter,
        tip - Vec2::new(r * 0.32, -r * 0.1),
        tip,
        ink.dim,
        1.0,
        r * 0.22,
    );
}
