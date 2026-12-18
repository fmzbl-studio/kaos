//! Contour, as components: the handful of shapes every surface of Kaos is
//! built from, so a page reads the same wherever it is opened.
//!
//! The rules come from the design library:
//! black and white, red for a person or a decision that can't be undone, green
//! for ready and done, and greys for everything else. Hairlines
//! group, type ranks, whitespace separates; cards are used where a thing can
//! be picked up, not around every section. Controls have 6 px corners and
//! panels 12. The one graphic motif is the golden spiral, measured rather
//! than drawn by eye, and there is only ever one of it in a composition.

use eframe::egui;
use egui::{Color32, Pos2, Rect, Response, RichText, Sense, Stroke, Ui, Vec2};

use crate::theme::{Ink, State};

/// Busy indicators are background status, not a request to render the entire
/// workspace at the display's maximum refresh rate. Input still wakes egui.
pub(crate) fn spinner(ui: &mut Ui) -> Response {
    let size = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::new(egui::WidgetType::ProgressIndicator));
    spinner_at(ui, rect);
    response
}

pub(crate) fn spinner_at(ui: &Ui, rect: Rect) {
    if ui.is_rect_visible(rect) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
        let phase =
            ui.input(|input| (input.time * 10.0).floor() / 10.0) as f32 * std::f32::consts::TAU;
        let radius = (rect.size().min_elem() * 0.5 - 2.0).max(0.0);
        let points = (0..20)
            .map(|n| {
                let angle = phase + n as f32 / 19.0 * std::f32::consts::TAU * 0.75;
                rect.center() + radius * Vec2::angled(angle)
            })
            .collect();
        ui.painter().add(egui::Shape::line(
            points,
            Stroke::new(3.0, ui.visuals().strong_text_color()),
        ));
    }
}

/// The widest a page's column grows. Past this, lines are too long to read
/// and forms too far from their labels; the page centres in what is left.
pub(crate) const READABLE: f32 = 920.0;

/// Contour's spacing steps.
pub(crate) mod space {
    pub(crate) const S: f32 = 8.0;
    pub(crate) const M: f32 = 12.0;
    pub(crate) const L: f32 = 16.0;
    pub(crate) const XL: f32 = 24.0;
    pub(crate) const XXL: f32 = 32.0;
}

/// A page title: Inter Tight, the display face.
pub(crate) fn title(text: &str, k: Ink, size: f32) -> RichText {
    RichText::new(text)
        .font(kaos_system::ui::theme::semibold(size))
        .color(k.ink)
}

/// A short functional signpost: mono, uppercase, quiet.
pub(crate) fn signpost(text: &str, k: Ink) -> RichText {
    RichText::new(text.to_uppercase())
        .monospace()
        .size(10.5)
        .color(k.faint)
}

/// The editorial accent: EB Garamond italic, for a word or a short phrase.
pub(crate) fn editorial(text: &str, k: Ink, size: f32) -> RichText {
    RichText::new(text)
        .font(kaos_system::ui::theme::editorial(size))
        .color(k.mid)
}

/// A page's header: its title, what it is for, and its actions at the right,
/// with a hairline under it all.
pub(crate) fn page_header(
    ui: &mut Ui,
    k: Ink,
    heading: &str,
    about: &str,
    actions: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(title(heading, k, 26.0));
            if !about.is_empty() {
                ui.add_space(2.0);
                ui.label(RichText::new(about).color(k.mid).size(13.5));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            actions(ui);
        });
    });
    ui.add_space(space::L);
    rule(ui, k);
    ui.add_space(space::XL);
}

/// A section inside a page: a signpost, an optional note beside it.
pub(crate) fn section(ui: &mut Ui, k: Ink, name: &str, note: &str) {
    ui.horizontal(|ui| {
        ui.label(signpost(name, k));
        if !note.is_empty() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(note).size(11.5).color(k.faint));
            });
        }
    });
    ui.add_space(space::S);
}

/// A full-width hairline in the quiet border tone.
pub(crate) fn rule(ui: &mut Ui, k: Ink) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .hline(rect.x_range(), rect.center().y, Stroke::new(1.0, k.rule));
}

/// A state, as a label with its dot on its own quiet wash. Colour is never
/// the only thing that says it: the words are always there.
pub(crate) fn badge(ui: &mut Ui, k: Ink, state: State, text: &str) -> Response {
    let colour = k.state(state);
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_string(), egui::FontId::proportional(11.5), colour);
    let size = Vec2::new(galley.size().x + 22.0, 20.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, 10.0, k.wash(state));
    ui.painter()
        .circle_filled(Pos2::new(rect.left() + 9.0, rect.center().y), 3.0, colour);
    ui.painter().galley(
        Pos2::new(rect.left() + 16.0, rect.center().y - galley.size().y * 0.5),
        galley,
        colour,
    );
    response
}

/// The one primary action of a place: black with white type, reversed in dark.
pub(crate) fn primary(ui: &mut Ui, k: Ink, text: &str) -> Response {
    let enabled = ui.is_enabled();
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        kaos_system::ui::theme::weighted(ui.ctx(), kaos_system::ui::theme::medium(13.5)),
        k.on_accent(),
    );
    let size = Vec2::new(galley.size().x + 28.0, 34.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = if !enabled {
        crate::theme::blend(k.fill, k.accent, 0.35)
    } else if response.hovered() {
        k.accent_hover()
    } else {
        k.accent
    };
    ui.painter().rect_filled(rect, 6.0, fill);
    if response.has_focus() {
        ui.painter()
            .rect_stroke(rect.expand(2.0), 8.0, Stroke::new(2.0, k.focus()));
    }
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, k.on_accent());
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// A secondary action: an outline in the control tone.
pub(crate) fn quiet(ui: &mut Ui, k: Ink, text: &str) -> Response {
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_string(), egui::FontId::proportional(13.0), k.ink);
    let size = Vec2::new(galley.size().x + 22.0, 30.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hovered = response.hovered() && ui.is_enabled();
    ui.painter().rect(
        rect,
        6.0,
        if hovered {
            ui.visuals().widgets.hovered.weak_bg_fill
        } else {
            Color32::TRANSPARENT
        },
        Stroke::new(1.0, if hovered { k.ink } else { k.control() }),
    );
    let colour = if ui.is_enabled() { k.ink } else { k.faint };
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, colour);
    response
}

/// Somewhere with nothing in it yet: a short editorial line, a plain
/// sentence about what will be here, and the ways to begin.
pub(crate) fn empty(ui: &mut Ui, k: Ink, line: &str, body: &str, actions: impl FnOnce(&mut Ui)) {
    ui.vertical_centered(|ui| {
        ui.add_space(space::XXL);
        ui.label(editorial(line, k, 22.0));
        ui.add_space(space::S);
        ui.label(RichText::new(body).color(k.mid).size(13.5));
        ui.add_space(space::L);
        ui.horizontal(|ui| {
            // Centre the row of actions under the text.
            ui.spacing_mut().item_spacing.x = space::S;
            actions(ui);
        });
    });
}

/// The golden spiral: `r(θ) = a·e^(bθ)` with `b = 2·ln(φ)/π`, so each quarter
/// turn multiplies the radius by exactly φ. Drawn from its pole outward, in a
/// hairline, clipped to `clip`. One per composition; it may run off an edge.
pub(crate) fn spiral(ui: &Ui, clip: Rect, pole: Pos2, a: f32, turns: f32, colour: Color32) {
    const PHI: f32 = 1.618_034;
    let b = 2.0 * PHI.ln() / std::f32::consts::PI;
    let steps = (turns * 96.0) as usize;
    let points: Vec<Pos2> = (0..=steps)
        .map(|n| {
            let theta = n as f32 / 96.0 * std::f32::consts::TAU;
            let r = a * (b * theta).exp();
            pole + Vec2::new(theta.cos(), -theta.sin()) * r
        })
        .collect();
    ui.painter_at(clip)
        .add(egui::Shape::line(points, Stroke::new(1.0, colour)));
}

#[cfg(test)]
mod tests {
    #[test]
    fn status_spinner_schedules_a_bounded_animation_rate() {
        let ctx = crate::test_context();
        for frame in 0..6 {
            let output = ctx.run(
                egui::RawInput {
                    time: Some(frame as f64 * 0.1),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        super::spinner(ui);
                    });
                },
            );
            if frame > 2 {
                assert!(
                    output.viewport_output[&egui::ViewportId::ROOT].repaint_delay
                        >= std::time::Duration::from_millis(40)
                );
            }
        }
    }

    use super::*;

    /// The spiral is the measured one: every quarter turn the radius grows by
    /// exactly φ.
    #[test]
    fn the_spiral_grows_by_phi_every_quarter_turn() {
        const PHI: f32 = 1.618_034;
        let b = 2.0 * PHI.ln() / std::f32::consts::PI;
        let r = |theta: f32| (b * theta).exp();
        for quarter in 0..8 {
            let theta = quarter as f32 * std::f32::consts::FRAC_PI_2;
            let ratio = r(theta + std::f32::consts::FRAC_PI_2) / r(theta);
            assert!((ratio - PHI).abs() < 1e-4, "{ratio}");
        }
    }

    /// Every state reads on its own wash, in both modes, and never by colour
    /// alone: the badge always carries its words.
    #[test]
    fn every_state_reads_on_its_wash() {
        let rgb = |c: Color32| (c.r(), c.g(), c.b());
        for light in [true, false] {
            let k = Ink::in_mode(light);
            for state in [
                State::Accent,
                State::Success,
                State::Warning,
                State::Danger,
                State::Info,
            ] {
                let ratio =
                    kaos_core::theme::contrast_ratio(rgb(k.state(state)), rgb(k.wash(state)));
                assert!(ratio >= 4.0, "light={light} {state:?} reads at {ratio:.2}");
            }
            let ratio = kaos_core::theme::contrast_ratio(rgb(k.on_accent()), rgb(k.accent));
            assert!(ratio >= 4.5, "light={light} type on the accent: {ratio:.2}");
        }
    }
}
