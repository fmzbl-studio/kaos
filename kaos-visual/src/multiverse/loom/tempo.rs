//! Tempo: how fast a part's time runs, shown where the part is drawn and
//! bent from there.
//!
//! The **tempo chip** goes on every track header and strip: `×1` faint when
//! the part runs with the wall, `×2` when its own clock is bent, `×2→×6`
//! when the chain above multiplies it again, `FROZEN` when it stands still
//! itself and `STILL` when something above it does (the hover names what).
//! Clicking a chip opens the **tempo popover** for that clock: the factors
//! down its chain, what it reads, a detent for every rate a person could
//! set with the ones out of reach greyed and saying why, Freeze or Thaw,
//! Restore, and the leaps this Pleroma allows. Every control issues a
//! [`Command`] — nothing here casts on its own.

use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use kaos_universe::atlas::Atlas;
use kaos_universe::time::{self, Change, Rate, Scope, Window};

use super::command::Command;
use super::now_ms;
use crate::multiverse::Studio;
use crate::theme::{Ink, State};

/// The popover while it is open: which clock, and where it hangs from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Popover {
    pub(crate) scope: Scope,
    /// The top-left corner it is drawn at: under the chip that opened it.
    pub(crate) at: Pos2,
    /// The frame it opened on, so the click that opened it does not close it.
    opened: u64,
}

/// How a clock stands, in a word or two: what the chip says.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Pace {
    /// Runs with the wall: nothing in its chain is bent.
    Plain,
    /// Runs at `own` against its parent, `rate` against the wall.
    Runs { own: Rate, rate: f64 },
    /// Its own clock stands frozen.
    Frozen,
    /// Something above it stands frozen, and it with it.
    Still { by: Scope },
}

impl Pace {
    /// How a clock of the Atlas stands at `wall`.
    pub(crate) fn of(atlas: &Atlas, scope: &Scope, wall: u64) -> Self {
        let Some(node) = atlas.find_scope(scope) else {
            return Self::Plain;
        };
        let reading = atlas.reading(node.id, wall);
        let own = atlas
            .time()
            .clock(scope)
            .map_or(Rate::ONE, time::Clock::rate);
        match reading.frozen_by {
            Some(by) if &by == scope => Self::Frozen,
            Some(by) => Self::Still { by },
            None if own == Rate::ONE && (reading.rate - 1.0).abs() < 1e-9 => Self::Plain,
            None => Self::Runs {
                own,
                rate: reading.rate,
            },
        }
    }

    /// The chip's text.
    pub(crate) fn chip(&self) -> String {
        match self {
            Self::Plain => "×1".into(),
            Self::Runs { own, rate } if (own.value() - rate).abs() < 1e-9 => {
                format!("×{}", own.label())
            }
            Self::Runs { own, rate } => format!("×{}→×{}", own.label(), rate_label(*rate)),
            Self::Frozen => "FROZEN".into(),
            Self::Still { .. } => "STILL".into(),
        }
    }

    /// Whether it stands still, by itself or with what is above it.
    pub(crate) fn stands(&self) -> bool {
        matches!(self, Self::Frozen | Self::Still { .. })
    }
}

/// A leap as its button says it, in the largest whole unit: "1m", "6h", "7d".
pub(crate) fn leap_label(seconds: u64) -> String {
    match seconds {
        s if s >= 86_400 && s % 86_400 == 0 => format!("{}d", s / 86_400),
        s if s >= 3_600 && s % 3_600 == 0 => format!("{}h", s / 3_600),
        s if s >= 60 && s % 60 == 0 => format!("{}m", s / 60),
        s => format!("{s}s"),
    }
}

/// A rate against the wall as the chip writes it: "6", "1/2", "0.375".
pub(crate) fn rate_label(rate: f64) -> String {
    if rate > 0.0 && rate < 1.0 && (1.0 / rate).fract().abs() < 1e-9 {
        format!("1/{}", (1.0 / rate).round())
    } else {
        time::label(rate)
    }
}

/// Fill `rect` with a diagonal hatch, the mark of time standing still —
/// never left to colour alone. Clipped to the rect; cheap for any size.
pub(crate) fn hatch(painter: &egui::Painter, rect: Rect, colour: Color32, gap: f32) {
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let gap = gap.max(2.0);
    let span = rect.width() + rect.height();
    let mut x = rect.left() - rect.height();
    while x < rect.left() + span {
        painter.line_segment(
            [
                Pos2::new(x, rect.bottom()),
                Pos2::new(x + rect.height(), rect.top()),
            ],
            Stroke::new(1.0, colour),
        );
        x += gap;
    }
}

/// The tempo chip for one clock. `atlas` is `None` before the Atlas is read:
/// the chip says `×1`, faint, which is what an unread file means. Returns
/// its response; the caller opens the popover on a click
/// ([`Studio::loom_tempo_open`]) so it can draw with the Studio borrowed.
pub(crate) fn tempo_chip(
    ui: &mut egui::Ui,
    k: Ink,
    atlas: Option<&Atlas>,
    scope: &Scope,
) -> egui::Response {
    let now = now_ms();
    let pace = atlas.map_or(Pace::Plain, |atlas| Pace::of(atlas, scope, now));
    let text = pace.chip();
    let tone = match &pace {
        Pace::Plain => k.faint,
        Pace::Runs { .. } => k.ink,
        Pace::Frozen => k.focus(),
        Pace::Still { .. } => k.mid,
    };
    let font = FontId::monospace(10.5);
    let galley = ui.painter().layout_no_wrap(text, font, tone);
    let size = Vec2::new(galley.size().x + 12.0, 18.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter_at(rect);
    let hovered = response.hovered();
    let fill = match &pace {
        Pace::Frozen => k.wash(State::Info),
        _ if hovered => crate::theme::blend(k.fill, k.chrome, 0.4),
        _ => k.fill,
    };
    painter.rect(
        rect,
        4.0,
        fill,
        Stroke::new(1.0, if hovered { k.control() } else { k.rule }),
    );
    if pace.stands() {
        hatch(
            &painter,
            rect.shrink(1.0),
            crate::theme::blend(fill, k.mid, 0.25),
            5.0,
        );
    }
    painter.galley(rect.center() - galley.size() * 0.5, galley, tone);
    let tip = match (&pace, atlas.and_then(|a| a.find_scope(scope))) {
        (_, None) => "Its clock runs with the wall. Click to bend it".to_string(),
        (Pace::Plain, Some(node)) => format!(
            "{} runs with the wall. Click to bend its time",
            node.title()
        ),
        (Pace::Runs { own, rate }, Some(node)) => {
            format!(
                "{} runs ×{} against its parent, ×{} against the wall. Click to bend it",
                node.title(),
                own.label(),
                rate_label(*rate)
            )
        }
        (Pace::Frozen, Some(node)) => format!(
            "{}'s own time stands frozen: no watch counts, charges wait. Click to thaw it",
            node.title()
        ),
        (Pace::Still { by }, Some(node)) => format!(
            "{} stands still · {} is frozen",
            node.title(),
            by.describe()
        ),
    };
    response
        .on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The width the popover is drawn at.
const WIDTH: f32 = 380.0;

impl Studio {
    /// Open the tempo popover for `scope`, hanging under `from` (the chip's
    /// rect, or any rect the control that asked for it occupies).
    pub(crate) fn loom_tempo_open(&mut self, scope: Scope, from: Rect, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        let x = from
            .left()
            .min(screen.right() - WIDTH - 12.0)
            .max(screen.left() + 12.0);
        let y = (from.bottom() + 6.0)
            .min(screen.bottom() - 380.0)
            .max(screen.top() + 12.0);
        self.loom.tempo = Some(Popover {
            scope,
            at: Pos2::new(x, y),
            opened: ctx.cumulative_pass_nr(),
        });
    }

    /// The popover, while one is open. Drawn over everything; Esc or a click
    /// outside closes it.
    pub(crate) fn loom_tempo_popover(&mut self, ctx: &egui::Context, k: Ink) {
        let Some(open) = self.loom.tempo.clone() else {
            return;
        };
        let atlas = self.loom.atlas.clone();
        let reach = self.loom_reach();
        let now = now_ms();
        let mut issued: Option<Command> = None;
        let mut close = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let shown = egui::Area::new(egui::Id::new("loom-tempo-popover"))
            .order(egui::Order::Foreground)
            .fixed_pos(open.at)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(k.chrome)
                    .stroke(Stroke::new(1.0, k.rule))
                    .rounding(10.0)
                    .inner_margin(egui::Margin::same(14.0))
                    .shadow(egui::epaint::Shadow {
                        offset: Vec2::new(0.0, 8.0),
                        blur: 24.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(if k.dark() { 110 } else { 36 }),
                    })
                    .show(ui, |ui| {
                        ui.set_width(WIDTH - 28.0);
                        ui.spacing_mut().item_spacing.y = 6.0;
                        issued = popover_body(
                            ui,
                            k,
                            atlas.as_deref(),
                            &open.scope,
                            reach,
                            now,
                            &mut close,
                        );
                    });
            });
        let outside = ctx.input(|i| {
            i.pointer.any_click()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| !shown.response.rect.contains(p))
        });
        if outside && ctx.cumulative_pass_nr() > open.opened + 1 {
            close = true;
        }
        if let Some(command) = issued {
            // Refused or done, the status bar says which.
            let _ = self.issue(command);
        }
        if close {
            self.loom.tempo = None;
        }
    }
}

/// What the popover says and offers. Returns the command a control asked
/// for this frame.
fn popover_body(
    ui: &mut egui::Ui,
    k: Ink,
    atlas: Option<&Atlas>,
    scope: &Scope,
    reach: Window,
    now: u64,
    close: &mut bool,
) -> Option<Command> {
    let mut issued = None;
    let node = atlas.and_then(|atlas| atlas.find_scope(scope));
    let title = node.map_or_else(|| scope.describe(), kaos_universe::atlas::Node::title);
    let (own, frozen) = atlas
        .and_then(|atlas| atlas.time().clock(scope))
        .map_or((Rate::ONE, false), |clock| (clock.rate(), clock.frozen()));
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(&title)
                .font(kaos_system::ui::theme::semibold(15.0))
                .color(k.ink),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(
                    egui::Label::new(
                        egui::RichText::new("Esc")
                            .font(FontId::monospace(10.5))
                            .color(k.faint),
                    )
                    .sense(Sense::click()),
                )
                .on_hover_text("Close")
                .clicked()
            {
                *close = true;
            }
        });
    });
    // The factors down the chain, and their product.
    if let (Some(atlas), Some(node)) = (atlas, node) {
        let factors: Vec<String> = atlas
            .factors(node.id)
            .iter()
            .map(|(scope, rate, frozen)| {
                let name = atlas
                    .find_scope(scope)
                    .map_or_else(|| scope.describe(), |n| n.title());
                if *frozen {
                    format!("{name} frozen")
                } else {
                    format!("{name} ×{}", rate.label())
                }
            })
            .collect();
        let reading = atlas.reading(node.id, now);
        let product = if reading.frozen() {
            "still".to_string()
        } else {
            format!("×{}", rate_label(reading.rate))
        };
        ui.label(
            egui::RichText::new(format!("{} = {product}", factors.join(" · ")))
                .size(12.0)
                .color(k.mid),
        );
        let lead = reading.lead(now);
        let ahead = match lead {
            0 => "with the wall".to_string(),
            l if l > 0 => format!("{} ahead of the wall", time::span(l.unsigned_abs())),
            l => format!("{} behind the wall", time::span(l.unsigned_abs())),
        };
        let clock = crate::timestamp::millis(reading.now);
        ui.label(
            egui::RichText::new(format!(
                "reads {} · {ahead}",
                clock.get(11..19).unwrap_or(&clock)
            ))
            .font(FontId::monospace(11.5))
            .color(k.ink),
        );
    } else {
        ui.label(
            egui::RichText::new("Reading the clocks…")
                .size(12.0)
                .color(k.faint),
        );
    }
    ui.add_space(4.0);
    ui.label(crate::kit::signpost("Rate against its parent", k));
    if let Some(rate) = detents(ui, k, own, reach) {
        issued = Some(Command::Tempo {
            scope: scope.clone(),
            change: Change::Dilate(rate),
        });
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let change = if frozen { Change::Thaw } else { Change::Freeze };
        let word = if frozen { "Thaw" } else { "Freeze" };
        let allowed = reach.admits(&change);
        let response = ui
            .add_enabled_ui(allowed.is_ok(), |ui| crate::kit::quiet(ui, k, word))
            .inner
            .on_hover_text(if frozen {
                "Its time runs again, at the rate it had"
            } else {
                "Its time stands still: no watch counts, charges wait"
            });
        let response = match &allowed {
            Err(why) => response.on_disabled_hover_text(why),
            Ok(()) => response,
        };
        if response.clicked() {
            issued = Some(Command::Tempo {
                scope: scope.clone(),
                change,
            });
        }
        let plain = own == Rate::ONE && !frozen;
        let restore = ui
            .add_enabled_ui(!plain, |ui| crate::kit::quiet(ui, k, "Restore"))
            .inner
            .on_hover_text("Thaw it and run it at its parent's pace again")
            .on_disabled_hover_text("Its clock already runs at its parent's pace");
        if restore.clicked() {
            issued = Some(Command::Clock {
                scope: scope.clone(),
                rate: Rate::ONE,
                frozen: false,
            });
        }
    });
    ui.add_space(2.0);
    ui.label(crate::kit::signpost("Leap forward", k));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (seconds, allowed) in reach.leaps() {
            let label = format!("+{}", leap_label(seconds));
            let change = Change::Leap(seconds);
            let response = ui
                .add_enabled_ui(allowed, |ui| pill(ui, k, &label, false))
                .inner;
            let response = match reach.admits(&change) {
                Err(why) => response.on_disabled_hover_text(why),
                Ok(()) => response.on_hover_text(format!(
                    "Move its time {} ahead at once; asks first, as it cannot be undone",
                    time::span(seconds)
                )),
            };
            if response.clicked() {
                issued = Some(Command::Tempo {
                    scope: scope.clone(),
                    change,
                });
            }
        }
    });
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new("Pause holds new work while time runs on. Freeze stops this time: no watch counts, charges wait.")
            .size(11.5)
            .color(k.faint),
    );
    issued
}

/// A small toggle-shaped button: mono text in a rounded rect, filled when on.
pub(crate) fn pill(ui: &mut egui::Ui, k: Ink, text: &str, on: bool) -> egui::Response {
    let enabled = ui.is_enabled();
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::monospace(11.0), k.ink);
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(galley.size().x + 14.0, 22.0), Sense::click());
    let hovered = response.hovered() && enabled;
    let fill = if on {
        k.wash(State::Info)
    } else if hovered {
        crate::theme::blend(k.fill, k.chrome, 0.4)
    } else {
        k.fill
    };
    ui.painter().rect(
        rect,
        5.0,
        fill,
        Stroke::new(
            1.0,
            if on {
                k.focus()
            } else if hovered {
                k.control()
            } else {
                k.rule
            },
        ),
    );
    let tone = if !enabled {
        k.faint
    } else if on {
        k.focus()
    } else {
        k.ink
    };
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, tone);
    if !enabled {
        hatch(
            ui.painter(),
            rect.shrink(1.0),
            crate::theme::blend(k.fill, k.mid, 0.18),
            6.0,
        );
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// The rate detents on one log2 track: every power of two from ×1/64 to
/// ×64, the ones `reach` does not take drawn greyed and hatched with the
/// refusal on hover, the current rate marked. Returns a picked rate.
fn detents(ui: &mut egui::Ui, k: Ink, current: Rate, reach: Window) -> Option<Rate> {
    let all = Window::at(0).rates();
    let width = ui.available_width();
    let (track, _) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::hover());
    let painter = ui.painter_at(track);
    let step = track.width() / all.len() as f32;
    let line_y = track.top() + 12.0;
    painter.hline(
        track.x_range().shrink(step * 0.5),
        line_y,
        Stroke::new(1.0, k.rule),
    );
    let mut picked = None;
    for (n, rate) in all.iter().enumerate() {
        let centre = Pos2::new(track.left() + step * (n as f32 + 0.5), line_y);
        let cell = Rect::from_center_size(
            Pos2::new(centre.x, track.top() + 20.0),
            Vec2::new(step, 40.0),
        );
        let allowed = reach.admits(&Change::Dilate(*rate));
        let response = ui.interact(
            cell,
            ui.id().with(("tempo-detent", n)),
            if allowed.is_ok() {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let on = *rate == current;
        let unit = *rate == Rate::ONE;
        let tone = match (&allowed, on) {
            (_, true) => k.focus(),
            (Err(_), _) => k.faint,
            (Ok(()), _) if response.hovered() => k.ink,
            _ => k.mid,
        };
        if allowed.is_err() {
            hatch(
                &painter,
                Rect::from_center_size(centre, Vec2::new(step - 2.0, 10.0)),
                crate::theme::blend(k.chrome, k.mid, 0.25),
                4.0,
            );
        }
        let r = if on {
            5.0
        } else if unit {
            4.0
        } else {
            3.0
        };
        if on {
            painter.circle_filled(centre, r, tone);
        } else {
            painter.circle(centre, r, k.chrome, Stroke::new(1.2, tone));
        }
        // Labels on every other detent, and always on ×1 and the current.
        if n % 2 == 0 || on || unit {
            painter.text(
                Pos2::new(centre.x, line_y + 10.0),
                Align2::CENTER_TOP,
                rate.label(),
                FontId::monospace(9.5),
                tone,
            );
        }
        let response = match allowed {
            Err(why) => response.on_hover_text(why),
            Ok(()) => response
                .on_hover_text(format!("×{} against its parent", rate.label()))
                .on_hover_cursor(egui::CursorIcon::PointingHand),
        };
        if response.clicked() && !on {
            picked = Some(*rate);
        }
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multiverse::loom::atlas::tests::pin_time_fixture;
    use crate::multiverse::loom::tests::populate;
    use kaos_universe::simulation::Key;

    #[test]
    fn the_chip_says_how_each_clock_of_the_fixture_stands() {
        let store = std::env::temp_dir().join(format!(
            "kaos-loom-tempo-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&store).unwrap();
        let mut studio = Studio::open_in(store.clone());
        populate(&mut studio, &store);
        pin_time_fixture(&mut studio);
        let atlas = studio.loom.atlas.clone().unwrap();
        let now = now_ms();
        let pace = |key: Key| {
            let scope = atlas.scope_of(&key).unwrap();
            Pace::of(&atlas, &scope, now).chip()
        };
        assert_eq!(pace(Key::Universe("kenoma".into())), "×2");
        assert_eq!(
            pace(Key::God("kenoma-2".into())),
            "×1→×2",
            "its own ×1, ×2 down the chain"
        );
        assert_eq!(pace(Key::Being("kenoma-0".into(), 10)), "×1/2→×1");
        assert_eq!(pace(Key::God("kenoma-1".into())), "FROZEN");
        assert_eq!(pace(Key::Being("kenoma-1".into(), 10)), "STILL");
        assert_eq!(pace(Key::God("origin-0".into())), "×1");
        assert_eq!(rate_label(0.5), "1/2");
        assert_eq!(rate_label(6.0), "6");
        assert_eq!(
            kaos_universe::time::LEAPS.map(leap_label),
            ["1m", "10m", "1h", "6h", "1d", "7d"]
        );
        let _ = std::fs::remove_dir_all(store);
    }
}
