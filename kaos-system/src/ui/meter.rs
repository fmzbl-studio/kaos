//! The meter: what a system will spend, before it spends it.
//!
//! Two numbers, because the language's cost is a pair and collapsing it
//! would hide the one distinction a person can act on: **calls** is how
//! many times a model is asked, **weighted** is what those calls cost given
//! the deliberation each was told to use. Turning effort up moves the
//! second and leaves the first alone.

use crate::spec::{cost, Graph};
use crate::ui::theme::Ink;

#[derive(Default)]
pub struct Meter {
    /// A ceiling, if one is set. Zero is off.
    pub ceiling: u32,
}

impl Meter {
    pub fn show(&mut self, ui: &mut egui::Ui, graph: &Graph, ink: Ink) {
        let price = cost::of_graph(graph);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("{}", price.fires))
                    .font(crate::ui::theme::weighted(
                        ui.ctx(),
                        crate::ui::theme::semibold(28.0),
                    ))
                    .color(ink.price(price.fires)),
            );
            ui.vertical(|ui| {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("calls · floor")
                        .size(11.0)
                        .color(ink.faint),
                );
                if price.weight != price.fires {
                    ui.label(
                        egui::RichText::new(format!("{} weighted", price.weight))
                            .size(12.0)
                            .monospace()
                            .color(ink.dim),
                    );
                }
            });
        });

        ui.add_space(3.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("ceiling").size(11.5).color(ink.faint));
            ui.add(egui::Slider::new(&mut self.ceiling, 0..=32).show_value(false));
            ui.label(
                egui::RichText::new(if self.ceiling == 0 {
                    "off".into()
                } else {
                    format!("{}", self.ceiling)
                })
                .size(12.0)
                .monospace()
                .color(ink.dim),
            );
        });

        if self.ceiling > 0 && price.fires > self.ceiling {
            ui.label(
                egui::RichText::new(
                    "Over the ceiling — and this is a floor, so the system really does exceed it. \
                     The refusal cannot be a false alarm.",
                )
                .size(11.5)
                .color(ink.gold),
            );
        } else if price.unbounded {
            ui.label(
                egui::RichText::new(
                    "A loop is in the system. One pass is counted, because how many it takes is \
                     not knowable before the run — unbounded above.",
                )
                .size(11.5)
                .color(ink.gold),
            );
        } else {
            ui.label(
                egui::RichText::new(
                    "A floor: what this cannot avoid spending. It may spend more; never less.",
                )
                .size(11.5)
                .color(ink.faint),
            );
        }

        let problems = cost::diagnostics(graph);
        if !problems.is_empty() {
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(format!("{} to settle", problems.len()))
                    .size(11.5)
                    .color(ink.faint),
            );
            for p in problems.iter().take(3) {
                ui.label(egui::RichText::new(shorten(p)).size(11.5).color(ink.dim));
            }
        }
    }
}

/// The checker's diagnostics carry a hint and a doc reference, which is
/// right in a terminal and too long for a panel. The sentence before the
/// dash is the finding itself.
fn shorten(message: &str) -> String {
    message
        .split(" — hint:")
        .next()
        .unwrap_or(message)
        .to_string()
}
