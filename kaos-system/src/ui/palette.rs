//! The palette: what you can put in a system.
//!
//! Ordered by what you should reach for, not alphabetically and not by
//! implementation. Shapes come before bare agents because the point of this
//! framework is that you rarely need a bare agent — and a palette that led
//! with `agent` would teach the opposite of what it believes.

use crate::spec::{compile, cost, Element, Family};
use crate::ui::{theme::Ink, Intent};

pub struct Palette {
    palette: Vec<Element>,
}

impl Default for Palette {
    fn default() -> Self {
        Palette {
            palette: Element::palette(),
        }
    }
}

impl Palette {
    pub fn show(&mut self, ui: &mut egui::Ui, ink: Ink) -> Vec<Intent> {
        let mut intents = Vec::new();
        let mut family = None;
        for kind in &self.palette {
            if family != Some(kind.family()) {
                family = Some(kind.family());
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(match kind.family() {
                        Family::Ends => "ENDS",
                        Family::Agents => "VOICES",
                        Family::Shapes => "SHAPES",
                        Family::Memory => "MEMORY",
                        Family::Policies => "SENDS",
                    })
                    .font(crate::ui::theme::weighted(
                        ui.ctx(),
                        crate::ui::theme::semibold(10.5),
                    ))
                    .extra_letter_spacing(0.6)
                    .color(ink.faint),
                );
            }
            // Priced through the language, like everything else — a rail
            // that quoted numbers of its own would be a second source of
            // truth, and the first one to drift.
            let price = cost::of_source(&format!(
                "(\n  {}\n)",
                compile::element(kind, compile::Feed::Nothing)
            ));
            // One hit target owns the complete entry. Selectable labels used
            // to sit above a late `interact`, so dragging selected the words
            // and clicks never reached the palette.
            let row = ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    let (spot, _) =
                        ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    crate::ui::card::icon(ui.painter(), spot.center(), 5.5, kind, ink);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(kind.kind()).size(13.0).color(ink.ink),
                        )
                        .selectable(false),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(if price.is_free() {
                                    "free".to_string()
                                } else {
                                    format!("{}", price.fires)
                                })
                                .size(11.5)
                                .monospace()
                                .color(ink.price(price.fires)),
                            )
                            .selectable(false),
                        );
                    });
                });
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(kind.blurb())
                            .size(11.5)
                            .color(ink.faint),
                    )
                    .selectable(false),
                );
            });
            let hit = ui.interact(
                row.response.rect,
                ui.id().with(("place", kind.kind())),
                egui::Sense::click(),
            );
            if hit.clicked() {
                intents.push(Intent::Place {
                    element: kind.clone(),
                    x: 48.0,
                    y: 48.0,
                });
            }
            hit.on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(kind.note());
            ui.add_space(2.0);
            ui.separator();
        }

        // ── the shelf ────────────────────────────────────────────────
        //
        // What the language offers beyond what the palette can place. A
        // studio that showed only its own elements would leave the
        // largest part of Rebis invisible — and a person should be able to
        // see that a shape exists, and that it is not here yet, without
        // reading a repository.
        let (reachable, total) = crate::spec::library::reach();
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(format!("LIBRARY  {reachable}/{total}"))
                .size(11.0)
                .color(ink.faint),
        );
        ui.separator();
        for module in crate::spec::library::SHELF {
            let placed = module.element.is_some();
            let row = ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(module.name.trim_start_matches("std/"))
                        .size(12.0)
                        .color(if placed { ink.ink } else { ink.faint }),
                );
                if let Some(kind) = module.element {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(kind).size(11.0).color(ink.dim));
                    });
                }
            });
            row.response.on_hover_text(match module.element {
                Some(kind) => format!("{}\n\nOn the floor as `{kind}`.", module.about),
                None => format!(
                    "{}\n\nIn the language, not yet in the system — reachable by writing it.",
                    module.about
                ),
            });
        }
        intents
    }
}
