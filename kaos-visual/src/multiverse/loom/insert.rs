//! The Insert menu's composers: a new imaginary plane, a fast dream, and
//! Abraxas's standing work — each a few fields that become real rites.
//!
//! The rest of Insert (a new Aeon, Archon or Angel, and Remove) raises the
//! questions the Studio already asks; these three have no question of their
//! own, so they are composed here. A fast dream is the `fast-dream` pattern of
//! `pleroma/time` written out as the rites it makes — open a plane, then cast
//! in it a dilation of its whole time and an Archon enthroned with the
//! objective — and its rate is offered only as far as the plane's own chain
//! depth may set it: a dream runs one level deeper than whoever dreams it.

use eframe::egui;
use egui::{RichText, Vec2};
use kaos_universe::rite::Rite;
use kaos_universe::time::{Change, Rate, Window};

use crate::multiverse::Studio;
use crate::theme::Ink;

/// Which composer is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    Plane,
    Dream,
    Standing,
}

/// A fast dream, as it is being written: shared by the Insert menu's
/// composer and the Planes view.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Dream {
    pub(crate) name: String,
    pub(crate) objective: String,
    pub(crate) rate: Rate,
}

impl Default for Dream {
    fn default() -> Self {
        Self {
            name: String::new(),
            objective: String::new(),
            rate: Rate { num: 8, den: 1 },
        }
    }
}

/// The Insert composers' state.
#[derive(Default)]
pub(crate) struct Composer {
    pub(crate) open: Option<Form>,
    pub(crate) plane: String,
    pub(crate) blank: bool,
    pub(crate) dream: Dream,
    /// Standing work: minutes between turns, and the task.
    pub(crate) every: String,
    pub(crate) task: String,
    pub(crate) error: Option<String>,
}

/// The window a dream's time is bent in: one level deeper than here, as
/// the plane it opens stands one level further from the top.
pub(crate) fn dream_window(here: Window) -> Window {
    Window::at(here.depth + 1)
}

/// Text that can stand inside a Rebis string as it is.
fn plain(what: &str, text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(format!("A dream needs its {what}"));
    }
    if text.contains('"') || text.contains('\\') {
        return Err(format!(
            "A dream's {what} cannot hold a double quote or a backslash"
        ));
    }
    Ok(text.to_string())
}

/// The rites a fast dream makes, refused in the framework's words when the
/// rate is past what the plane may set.
pub(crate) fn dream_rites(dream: &Dream, here: Window) -> Result<Vec<Rite>, String> {
    let name = plain("name", &dream.name)?;
    let objective = plain("objective", &dream.objective)?;
    dream_window(here).admits(&Change::Dilate(dream.rate))?;
    let source = format!(
        "((dilate (pleroma-clock) \"{}\") (enthrone \"{name}\" \"{objective}\"))",
        dream.rate.label()
    );
    Ok(vec![
        Rite::Plane {
            name: name.clone(),
            mirror: String::new(),
            blank: false,
        },
        Rite::InPlane {
            plane: name,
            source,
        },
    ])
}

/// The dream's fields: name, objective, and the rate detents of the
/// plane's window — any it does not reach hatched, with its refusal.
/// Answers whether "Dream" was pressed.
pub(crate) fn dream_fields(
    ui: &mut egui::Ui,
    ink: Ink,
    dream: &mut Dream,
    here: Window,
    id: &str,
) -> bool {
    let window = dream_window(here);
    ui.label(RichText::new("Name").size(11.5).color(ink.mid));
    ui.add(
        egui::TextEdit::singleline(&mut dream.name)
            .id_salt((id, "name"))
            .hint_text("Checkout rewrite")
            .desired_width(f32::INFINITY),
    );
    ui.label(
        RichText::new("Objective: what its Archon is enthroned to do")
            .size(11.5)
            .color(ink.mid),
    );
    ui.add(
        egui::TextEdit::multiline(&mut dream.objective)
            .id_salt((id, "objective"))
            .hint_text("Rewrite the checkout flow and prove it against the tests")
            .desired_rows(2)
            .desired_width(f32::INFINITY),
    );
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Its time runs at").size(11.5).color(ink.mid));
        for octave in 0..=6 {
            let rate = Rate::of_octaves(octave);
            let admitted = window.admits(&Change::Dilate(rate));
            let response = ui
                .add_enabled_ui(admitted.is_ok(), |ui| {
                    super::tempo::pill(ui, ink, &format!("×{}", rate.label()), dream.rate == rate)
                })
                .inner;
            if admitted.is_err() {
                super::tempo::hatch(
                    ui.painter(),
                    response.rect.shrink(1.0),
                    crate::theme::blend(ink.chrome, ink.faint, 0.45),
                    4.0,
                );
            }
            let response = match &admitted {
                Ok(()) => response.on_hover_text(format!(
                    "A day of the dream in {} of yours",
                    kaos_universe::time::span((86_400.0 / rate.value()) as u64)
                )),
                Err(why) => response.on_disabled_hover_text(why.as_str()),
            };
            if response.clicked() {
                dream.rate = rate;
            }
        }
    });
    ui.label(
        RichText::new(format!(
            "The plane stands at chain depth {}: its time may run ×1/{} to ×{}.",
            window.depth, window.fastest, window.fastest
        ))
        .size(11.0)
        .color(ink.faint),
    );
    ui.add_space(6.0);
    let ready = dream_rites(dream, here);
    let pressed = ui
        .add_enabled_ui(ready.is_ok(), |ui| crate::kit::primary(ui, ink, "Dream"))
        .inner
        .on_hover_text(
            "Open the plane, bend its time and enthrone the Archon there: nothing it does is kept",
        )
        .on_disabled_hover_text(ready.as_ref().err().map_or("", String::as_str))
        .clicked();
    pressed
}

impl Studio {
    /// Open one of Insert's composers.
    pub(super) fn loom_insert(&mut self, form: Form) {
        self.loom.insert.open = Some(form);
        self.loom.insert.error = None;
    }

    /// Cast a fast dream from this Pleroma.
    pub(crate) fn loom_dream(&mut self, dream: &Dream) -> Result<(), String> {
        let rites = dream_rites(dream, self.loom_reach())?;
        let label = format!(
            "Fast dream {} at ×{}",
            dream.name.trim(),
            dream.rate.label()
        );
        self.cast_all(rites, "", "loom");
        self.note(format!("Loom: {label}"));
        Ok(())
    }

    /// Open an imaginary plane, forked from this Pleroma or blank.
    pub(super) fn loom_new_plane(&mut self, name: &str, blank: bool) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("A plane needs a name".into());
        }
        self.cast_all(
            vec![Rite::Plane {
                name: name.to_string(),
                mirror: String::new(),
                blank,
            }],
            "",
            "loom",
        );
        self.note(format!(
            "Loom: imaginary plane {name} opened{}",
            if blank { " blank" } else { "" }
        ));
        Ok(())
    }

    /// Give Abraxas standing work here: a turn every `minutes` on `task`.
    pub(super) fn loom_standing(&mut self, minutes: &str, task: &str) -> Result<(), String> {
        let minutes: u64 = minutes
            .trim()
            .parse()
            .ok()
            .filter(|m| *m > 0)
            .ok_or("Every how many minutes? A whole number, 1 or more")?;
        let task = task.trim();
        if task.is_empty() {
            return Err("Standing work needs its task".into());
        }
        self.cast_all(
            vec![Rite::AbraxasEvery {
                every: minutes * 60,
                task: task.to_string(),
            }],
            "",
            "loom",
        );
        self.note(format!(
            "Loom: Abraxas every {minutes} min · {}",
            super::clip(task, 60)
        ));
        Ok(())
    }

    /// The open composer, as a card over the Loom.
    pub(super) fn loom_insert_card(&mut self, ctx: &egui::Context, ink: Ink) {
        let Some(form) = self.loom.insert.open else {
            return;
        };
        let mut close = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let here = self.loom_reach();
        let mut done: Option<Result<(), String>> = None;
        let mut composer = std::mem::take(&mut self.loom.insert);
        super::shell::modal(ctx, ink, "loom-insert", 520.0, &mut close, |ui| {
            egui::Frame::none().inner_margin(egui::Margin::same(18.0)).show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                let (title, about) = match form {
                    Form::Plane => ("New imaginary plane", "A fork of this Pleroma where everything really runs and nothing is kept."),
                    Form::Dream => ("Fast dream", "A plane with an Archon at work in it, its whole time running faster: an idea lived through before the real world could."),
                    Form::Standing => ("Standing work", "Abraxas takes a turn on this task every so often, on the Pleroma's own time."),
                };
                ui.label(crate::kit::title(title, ink, 18.0));
                ui.label(RichText::new(about).size(12.0).color(ink.mid));
                ui.add_space(6.0);
                match form {
                    Form::Plane => {
                        ui.add(egui::TextEdit::singleline(&mut composer.plane).hint_text("plane name").desired_width(f32::INFINITY));
                        ui.checkbox(&mut composer.blank, "Blank: an empty Pleroma instead of a fork of this one");
                        let window = dream_window(here);
                        ui.label(
                            RichText::new(format!(
                                "Inside it everyone stands one level deeper: chain depth {}, bending ×1/{} to ×{} and leaping {} at most.",
                                window.depth,
                                window.fastest,
                                window.fastest,
                                kaos_universe::time::span(window.horizon)
                            ))
                            .size(11.0)
                            .color(ink.faint),
                        );
                        if crate::kit::primary(ui, ink, "Open plane").clicked() {
                            done = Some(self.loom_new_plane(&composer.plane, composer.blank));
                        }
                    }
                    Form::Dream => {
                        if dream_fields(ui, ink, &mut composer.dream, here, "loom-insert-dream") {
                            done = Some(self.loom_dream(&composer.dream));
                        }
                    }
                    Form::Standing => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Every").size(12.0).color(ink.mid));
                            ui.add(egui::TextEdit::singleline(&mut composer.every).hint_text("60").desired_width(60.0));
                            ui.label(RichText::new("minutes of the Pleroma's time").size(12.0).color(ink.mid));
                        });
                        ui.add(egui::TextEdit::multiline(&mut composer.task).hint_text("Read the Monitor and tell me what changed").desired_rows(3).desired_width(f32::INFINITY));
                        if crate::kit::primary(ui, ink, "Give it").clicked() {
                            done = Some(self.loom_standing(&composer.every, &composer.task));
                        }
                    }
                }
                if let Some(error) = &composer.error {
                    ui.colored_label(ink.danger, error);
                }
            });
        });
        match done {
            Some(Ok(())) => composer = Composer::default(),
            Some(Err(why)) => composer.error = Some(why),
            None if close => composer = Composer::default(),
            None => {}
        }
        self.loom.insert = composer;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multiverse::loom::tests::populate;
    use crate::multiverse::Request;

    #[test]
    fn a_fast_dream_is_the_rites_its_pattern_makes_within_the_planes_window() {
        let here = Window::at(0);
        let dream = Dream {
            name: "Checkout".into(),
            objective: "Rewrite checkout".into(),
            rate: Rate { num: 16, den: 1 },
        };
        let rites = dream_rites(&dream, here).unwrap();
        assert_eq!(
            rites[0],
            Rite::Plane {
                name: "Checkout".into(),
                mirror: String::new(),
                blank: false
            }
        );
        assert_eq!(
            rites[1],
            Rite::InPlane {
                plane: "Checkout".into(),
                source:
                    "((dilate (pleroma-clock) \"16\") (enthrone \"Checkout\" \"Rewrite checkout\"))"
                        .into()
            }
        );
        // The plane stands at depth 1: ×32 is as far as it goes, ×64 is not.
        let past = dream_rites(
            &Dream {
                rate: Rate { num: 64, den: 1 },
                ..dream.clone()
            },
            here,
        )
        .unwrap_err();
        assert!(past.contains("chain depth 1"), "{past}");
        assert!(dream_rites(
            &Dream {
                name: "a\"b".into(),
                ..dream
            },
            here
        )
        .unwrap_err()
        .contains("double quote"));
    }

    #[test]
    fn the_composers_cast_by_the_loom() {
        let store = std::env::temp_dir().join(format!(
            "kaos-loom-insert-{}-{}",
            std::process::id(),
            super::super::now_ms()
        ));
        std::fs::create_dir_all(&store).unwrap();
        let mut studio = Studio::open_in(store.clone());
        populate(&mut studio, &store);
        studio.requests.clear();
        studio.loom_standing("30", "Read the Monitor").unwrap();
        studio.loom_new_plane("Sandbox", true).unwrap();
        assert!(studio.loom_standing("0", "x").is_err());
        let rites: Vec<Rite> = studio
            .requests
            .iter()
            .filter_map(|r| match r {
                Request::Cast(casting, _) if casting.by == "loom" => Some(casting.rites.clone()),
                _ => None,
            })
            .flatten()
            .collect();
        assert_eq!(
            rites[0],
            Rite::AbraxasEvery {
                every: 1_800,
                task: "Read the Monitor".into()
            }
        );
        assert_eq!(
            rites[1],
            Rite::Plane {
                name: "Sandbox".into(),
                mirror: String::new(),
                blank: true
            }
        );
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }
}
