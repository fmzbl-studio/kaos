//! Long lists drawn at the cost of what is on screen.
//!
//! An immediate-mode transcript lays out every message every frame. A
//! conversation of a few hundred turns — Markdown parsed, tables measured,
//! traces folded — spent 20 ms a frame doing it in a release build, most of it
//! on turns scrolled far out of sight, and it grew with every turn.
//!
//! [`rows`] draws only the rows near the visible part of the scroll area. Each
//! row's height is remembered once it has been drawn, keyed by what the row
//! is (the caller's key, which should change whenever the row's content does)
//! and the width it was drawn at; a row off screen is a blank of that height,
//! so the scrollbar and the position within the conversation stay true. A row
//! never drawn yet stands in at an estimate until it comes near the screen,
//! where it is measured for real.

use eframe::egui;
use egui::{Sense, Ui, Vec2};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

/// How far past the visible part rows are still drawn, so a scroll does not
/// reach an unmeasured row within one frame.
const MARGIN: f32 = 800.0;

/// Draw `count` rows of varying height, laying out only those near the
/// screen. `key(i)` names row `i`'s content; `estimate(i)` guesses its height
/// before it has been drawn once.
pub(crate) fn rows(
    ui: &mut Ui,
    salt: impl Hash,
    count: usize,
    key: impl Fn(usize) -> u64,
    estimate: impl Fn(usize) -> f32,
    mut draw: impl FnMut(&mut Ui, usize),
) {
    let id = ui.make_persistent_id(("lazy-rows", salt));
    let known: HashMap<u64, f32> = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    let mut kept = HashMap::with_capacity(count);
    let near = ui.clip_rect().expand2(Vec2::new(0.0, MARGIN));
    let width = ui.available_width();
    let spacing = ui.spacing().item_spacing.y;
    // Rows off screen in a run become one blank, not one each: a long list
    // then costs a handful of allocations a frame, whatever its length.
    let mut blank = 0.0;
    let mut blanks = 0usize;
    let flush = |ui: &mut Ui, blank: &mut f32, blanks: &mut usize| {
        if *blanks > 0 {
            let height = *blank + spacing * (*blanks as f32 - 1.0);
            ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
            *blank = 0.0;
            *blanks = 0;
        }
    };
    for i in 0..count {
        let row = keyed(key(i), width);
        let top = ui.cursor().top()
            + if blanks > 0 {
                blank + spacing * blanks as f32
            } else {
                0.0
            };
        let height = known.get(&row).copied();
        let guess = height.unwrap_or_else(|| estimate(i).max(1.0));
        if top > near.bottom() || top + guess < near.top() {
            blank += guess;
            blanks += 1;
            if let Some(height) = height {
                kept.insert(row, height);
            }
            continue;
        }
        flush(ui, &mut blank, &mut blanks);
        let drawn = ui.scope(|ui| draw(ui, i)).response.rect.height();
        kept.insert(row, drawn.max(0.0));
    }
    flush(ui, &mut blank, &mut blanks);
    ui.data_mut(|d| d.insert_temp(id, kept));
}

fn keyed(key: u64, width: f32) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    // Heights depend on the width text wraps at.
    (width.round() as i32).hash(&mut hasher);
    hasher.finish()
}

/// A row's key from the things that decide how it looks.
pub(crate) fn key_of(parts: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// A rough height for text not yet drawn, from its length alone — free to
/// ask every frame.
pub(crate) fn estimate_len(len: usize, width: f32) -> f32 {
    let per_line = (width / 7.5).max(20.0);
    (len as f32 / per_line).ceil() * 19.0 + 40.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Off-screen rows are not drawn, yet the list keeps its full height, and
    /// a row drawn once is measured, not guessed, from then on.
    #[test]
    fn only_rows_near_the_screen_are_drawn() {
        let ctx = crate::test_context();
        let mut drawn = Vec::new();
        let mut total = 0.0;
        for _ in 0..3 {
            drawn.clear();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600.0, 400.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let scroll = egui::ScrollArea::vertical().show(ui, |ui| {
                            rows(
                                ui,
                                "t",
                                1000,
                                |i| i as u64,
                                |_| 50.0,
                                |ui, i| {
                                    drawn.push(i);
                                    ui.add_sized(
                                        Vec2::new(200.0, 40.0),
                                        egui::Label::new(format!("row {i}")),
                                    );
                                },
                            );
                        });
                        total = scroll.content_size.y;
                    });
                },
            );
        }
        assert!(
            drawn.len() < 60,
            "only the rows near the screen: {}",
            drawn.len()
        );
        assert!(drawn.contains(&0));
        assert!(!drawn.contains(&999));
        // 1000 rows at their measured or estimated height, plus spacing.
        assert!(total > 40_000.0, "the list keeps its full height: {total}");
    }
}
