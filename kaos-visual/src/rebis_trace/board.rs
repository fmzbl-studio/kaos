//! A bounded, serpentine path through recorded evaluator events.
//! Playback moves only the trace cursor. It has no access to the runner.
use super::{Doing, Ink, Trace};
use eframe::egui::{self, Align2, FontId, Sense, Stroke};
use std::time::Duration;

const INTERVAL: f64 = 0.85;
const ROWS: usize = 3;

fn cell(index: usize, columns: usize) -> (usize, usize) {
    let row = index / columns;
    let col = index % columns;
    (if row % 2 == 0 { col } else { columns - 1 - col }, row)
}

fn symbol(doing: Doing) -> &'static str {
    match doing {
        Doing::Prompt => "?",
        Doing::Writing | Doing::Expanded => "><",
        Doing::Macro => "~",
        Doing::Bind => "=",
        Doing::Module => "#",
        Doing::Input => "&",
        Doing::Close => "</>",
        Doing::Rescue => "%?",
        Doing::Route => "/",
        Doing::Mediate => "[]",
        Doing::Invert => "^",
        Doing::Supersede => "*",
        Doing::Invariant => "@",
        Doing::Diagnostic => "!",
    }
}

pub(super) fn show(ui: &mut egui::Ui, k: Ink, trace: &mut Trace, run: u64) {
    let Some(mut at) = trace.current() else {
        return;
    };
    let last = trace.steps.len() - 1;
    let id = ui.make_persistent_id(("rebis-replay", run));
    let mut next = ui.data(|d| d.get_temp::<f64>(id));
    let now = ui.input(|i| i.time);
    if next.is_some_and(|t| now >= t) {
        at = (at + 1).min(last);
        next = (at < last).then_some(now + INTERVAL);
    }
    let mut follow = trace.viewing.is_none() && at == last;
    ui.horizontal_wrapped(|ui| {
        if ui.add_enabled(at > 0, egui::Button::new("Back")).clicked() {
            at -= 1;
            next = None;
            follow = false;
        }
        let button = if next.is_some() {
            "Pause"
        } else if at == last {
            "Replay"
        } else {
            "Play"
        };
        if ui.button(button).clicked() {
            if next.take().is_none() {
                if at == last {
                    at = 0;
                }
                next = Some(now + INTERVAL);
            }
            follow = false;
        }
        if ui
            .add_enabled(at < last, egui::Button::new("Next"))
            .clicked()
        {
            at += 1;
            next = None;
            follow = false;
        }
        if ui
            .button("Latest")
            .on_hover_text("Follow incoming steps")
            .clicked()
        {
            at = last;
            next = None;
            follow = true;
        }
        ui.colored_label(k.mid, format!("{} / {}", at + 1, last + 1));
    });
    let width = ui.available_width().max(1.);
    let cols = ((width / 34.) as usize).clamp(1, 16);
    let start = at / (cols * ROWS) * (cols * ROWS);
    let count = (last + 1 - start).min(cols * ROWS);
    let rows = count.div_ceil(cols);
    let (area, _) = ui.allocate_exact_size(egui::vec2(width, rows as f32 * 34.), Sense::hover());
    let pitch = (width / cols as f32).min(44.);
    let mut previous: Option<egui::Pos2> = None;
    for local in 0..count {
        let index = start + local;
        let (x, y) = cell(local, cols);
        let pos = area.min + egui::vec2((x as f32 + 0.5) * pitch, (y as f32 + 0.5) * 34.);
        let event = &trace.steps[index];
        let hit = ui
            .interact(
                egui::Rect::from_center_size(pos, egui::vec2(pitch.min(32.), 32.)),
                id.with(index),
                Sense::click(),
            )
            .on_hover_text(format!(
                "{} · {}\n{}",
                index + 1,
                event.doing.verb(),
                super::clip(&event.detail, 100)
            ));
        if hit.clicked() {
            at = index;
            next = None;
            follow = false;
        }
        let painter = ui.painter();
        if let Some(prev) = previous {
            let unit = (pos - prev).normalized();
            painter.line_segment(
                [prev + unit * 14., pos - unit * 14.],
                Stroke::new(1., k.faint),
            );
        }
        previous = Some(pos);
        let tone = match event.doing {
            Doing::Diagnostic | Doing::Invariant => k.danger,
            Doing::Prompt | Doing::Writing => k.accent,
            _ => k.ink,
        };
        if index == at || hit.hovered() {
            painter.circle_stroke(
                pos,
                15.,
                Stroke::new(if index == at { 2. } else { 1. }, k.accent),
            );
        }
        painter.circle_filled(
            pos,
            12.,
            tone.gamma_multiply(if index <= at { 0.17 } else { 0.05 }),
        );
        painter.circle_stroke(
            pos,
            12.,
            Stroke::new(1., if index <= at { tone } else { k.faint }),
        );
        painter.text(
            pos,
            Align2::CENTER_CENTER,
            symbol(event.doing),
            FontId::monospace(11.),
            tone,
        );
    }
    if last + 1 > cols * ROWS {
        let mut step = at + 1;
        if ui
            .add(egui::Slider::new(&mut step, 1..=last + 1).show_value(false))
            .changed()
        {
            at = step - 1;
            next = None;
            follow = false;
        }
    }
    trace.viewing = (!follow && at < last).then_some(at);
    if let Some(time) = next {
        ui.data_mut(|d| d.insert_temp(id, time));
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64((time - now).max(0.)));
    } else {
        ui.data_mut(|d| d.remove::<f64>(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selecting_a_stone_pauses_playback_and_preserves_the_trace() {
        let mut trace = Trace::new(r#"(-> "First" "Last")"#);
        trace.feed(&[
            "event    prompt started · abstraction 1 · First".into(),
            "answer   one".into(),
            "event    prompt started · abstraction 2 · Last".into(),
            "answer   two".into(),
        ]);
        assert_eq!(trace.current(), Some(1));
        let ctx = egui::Context::default();
        let mut key = egui::Id::NULL;
        let mut frame = |time, events, trace: &mut Trace| {
            let _ = ctx.run(
                egui::RawInput {
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        key = ui.make_persistent_id(("rebis-replay", 7_u64));
                        show(ui, Ink::in_mode(true), trace, 7);
                    });
                },
            );
            key
        };
        let id = frame(0., vec![], &mut trace);
        let pos = ctx.read_response(id.with(0_usize)).unwrap().rect.center();
        ctx.data_mut(|d| d.insert_temp(id, 0.5_f64));
        for (time, pressed) in [(0.1, true), (0.2, false)] {
            frame(
                time,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
                &mut trace,
            );
        }
        frame(1., vec![], &mut trace);
        assert_eq!(trace.current(), Some(0));
        assert_eq!(trace.steps.len(), 2);
        assert!(ctx.data(|d| d.get_temp::<f64>(id)).is_none());
    }

    #[test]
    fn board_visits_each_stone_once_without_jumping_between_rows() {
        for cols in 1..=16 {
            let path: Vec<_> = (0..cols * ROWS).map(|i| cell(i, cols)).collect();
            assert_eq!(
                path.iter().collect::<std::collections::HashSet<_>>().len(),
                path.len()
            );
            assert!(path
                .windows(2)
                .all(|p| p[0].0.abs_diff(p[1].0) + p[0].1.abs_diff(p[1].1) == 1));
        }
    }
}
