//! The transport: the controls that start and stop the whole Pleroma, and the
//! display that says how it is running.
//!
//! Every button is the real control. Play resumes a paused Pleroma and starts
//! the host that keeps it running; Pause holds it, losing nothing; Stop asks,
//! then stops every agent and host; Record arms Auto-accept; Loop keeps work
//! going when Kaos closes; Seq runs every model call in sequence. Time, the
//! snowflake beside Pause, freezes the Pleroma's own clock — every watch,
//! genesis and charge waits while turns in flight finish — where Pause stops
//! new work and lets time run on.
//!
//! The LCD reads the wall at the cursor, the Pleroma's own clock there, its
//! tempo (the rate it runs against the wall, or FROZEN) and its lead on the
//! wall, the voices at work, the token rate and the transport's state. With
//! a track selected, a second row reads that part's own clock the same way.
//! A reading older than the kept history is marked `≈`: a guess, not a fact.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};

use kaos_universe::atlas::{Atlas, NodeId};
use kaos_universe::time::{self, Change, Scope};

use super::command::Command;
use super::tempo::{hatch, rate_label};
use super::{counted, now_ms, segmented, Bottom, Cell, Page};
use crate::multiverse::{Ask, Request, Studio};
use crate::theme::Ink;

/// What the transport keeps between frames: token totals over the last two
/// minutes, so the LCD can say how fast the Pleroma is spending.
#[derive(Default)]
pub(crate) struct Gauges {
    samples: VecDeque<(Instant, u64)>,
}

impl Gauges {
    fn sample(&mut self, total: u64) {
        let now = Instant::now();
        if self
            .samples
            .back()
            .is_none_or(|(at, _)| at.elapsed() >= Duration::from_millis(500))
        {
            self.samples.push_back((now, total));
        }
        while self
            .samples
            .front()
            .is_some_and(|(at, _)| at.elapsed() > Duration::from_secs(120))
        {
            self.samples.pop_front();
        }
    }

    /// Tokens per minute over what was sampled, once there is a span to read.
    pub(super) fn per_minute(&self) -> Option<f64> {
        let (first, last) = (self.samples.front()?, self.samples.back()?);
        let minutes = last.0.duration_since(first.0).as_secs_f64() / 60.0;
        (minutes >= 0.1).then(|| last.1.saturating_sub(first.1) as f64 / minutes)
    }
}

/// The transport's state, as the LCD says it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Running {
    Playing,
    Paused,
    Idle,
}

impl Running {
    fn label(self) -> &'static str {
        match self {
            Self::Playing => "PLAYING",
            Self::Paused => "PAUSED",
            Self::Idle => "STOPPED",
        }
    }
}

/// The shapes on the transport's buttons.
#[derive(Clone, Copy)]
enum Glyph {
    Browser,
    Play,
    Pause,
    Stop,
    Record,
    Loop,
    Follow,
    Seq,
    /// A snowflake: time stands still.
    Time,
}

/// One transport button: a square with its glyph, lit when on.
fn button(
    ui: &mut egui::Ui,
    k: Ink,
    glyph: Glyph,
    on: bool,
    lit: Color32,
    tip: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(34.0, 30.0), Sense::click());
    let painter = ui.painter();
    let hovered = response.hovered();
    let fill = if on {
        crate::theme::blend(k.chrome, lit, 0.16)
    } else if hovered {
        crate::theme::blend(k.chrome, k.fill, 0.8)
    } else {
        k.chrome
    };
    painter.rect(
        rect,
        6.0,
        fill,
        Stroke::new(
            1.0,
            if on {
                lit
            } else if hovered {
                k.control()
            } else {
                k.rule
            },
        ),
    );
    let c = rect.center();
    let tone = if on { lit } else { k.ink };
    match glyph {
        Glyph::Browser => {
            for dy in [-5.0, 0.0, 5.0] {
                painter.line_segment(
                    [c + Vec2::new(-7.0, dy), c + Vec2::new(7.0, dy)],
                    Stroke::new(1.6, tone),
                );
            }
        }
        Glyph::Play => {
            painter.add(egui::Shape::convex_polygon(
                vec![
                    c + Vec2::new(-5.0, -7.0),
                    c + Vec2::new(7.0, 0.0),
                    c + Vec2::new(-5.0, 7.0),
                ],
                tone,
                Stroke::NONE,
            ));
        }
        Glyph::Pause => {
            for dx in [-4.0, 4.0] {
                painter.rect_filled(
                    Rect::from_center_size(c + Vec2::new(dx, 0.0), Vec2::new(4.0, 13.0)),
                    1.0,
                    tone,
                );
            }
        }
        Glyph::Stop => {
            painter.rect_filled(Rect::from_center_size(c, Vec2::splat(12.0)), 1.5, tone);
        }
        Glyph::Record => {
            painter.circle_filled(
                c,
                6.5,
                if on {
                    lit
                } else {
                    crate::theme::blend(k.chrome, k.accent, 0.75)
                },
            );
        }
        Glyph::Loop => {
            let r = Rect::from_center_size(c, Vec2::new(16.0, 10.0));
            painter.rect_stroke(r, 4.0, Stroke::new(1.6, tone));
            painter.add(egui::Shape::convex_polygon(
                vec![
                    r.right_top() + Vec2::new(-6.0, -4.0),
                    r.right_top() + Vec2::new(-1.0, 0.0),
                    r.right_top() + Vec2::new(-6.0, 4.0),
                ],
                tone,
                Stroke::NONE,
            ));
        }
        Glyph::Follow => {
            painter.line_segment(
                [c + Vec2::new(2.0, -8.0), c + Vec2::new(2.0, 8.0)],
                Stroke::new(1.6, tone),
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    c + Vec2::new(-3.0, -8.0),
                    c + Vec2::new(7.0, -8.0),
                    c + Vec2::new(2.0, -3.0),
                ],
                tone,
                Stroke::NONE,
            ));
            painter.line_segment(
                [c + Vec2::new(-8.0, 3.0), c + Vec2::new(-2.0, 3.0)],
                Stroke::new(1.4, tone),
            );
        }
        Glyph::Seq => {
            painter.text(
                c,
                Align2::CENTER_CENTER,
                "SEQ",
                FontId::monospace(10.0),
                tone,
            );
        }
        Glyph::Time => {
            // Three crossed bars with a tick each way at their ends.
            for n in 0..3 {
                let angle = std::f32::consts::FRAC_PI_3 * n as f32 + std::f32::consts::FRAC_PI_2;
                let dir = Vec2::angled(angle);
                painter.line_segment([c - dir * 8.0, c + dir * 8.0], Stroke::new(1.5, tone));
                for end in [-1.0, 1.0] {
                    let fork = c + dir * 4.5 * end;
                    let side = Vec2::new(-dir.y, dir.x) * 2.8;
                    let out = dir * 2.8 * end;
                    painter.line_segment([fork, fork + out + side], Stroke::new(1.2, tone));
                    painter.line_segment([fork, fork + out - side], Stroke::new(1.2, tone));
                }
            }
        }
    }
    response
        .on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The red chip that counts stalls; faint at none. Opens the Stalls panel.
fn stall_chip(ui: &mut egui::Ui, k: Ink, stalls: usize) -> egui::Response {
    let text = if stalls == 0 {
        "0 STALLS".to_string()
    } else {
        format!("{stalls} STALLED")
    };
    let galley = ui.painter().layout_no_wrap(
        text,
        FontId::monospace(10.5),
        if stalls == 0 { k.faint } else { k.on_accent() },
    );
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(galley.size().x + 16.0, 22.0), Sense::click());
    let fill = if stalls == 0 { k.chrome } else { k.danger };
    ui.painter().rect(
        rect,
        11.0,
        fill,
        Stroke::new(1.0, if stalls == 0 { k.rule } else { k.danger }),
    );
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, k.ink);
    let tip = if stalls == 0 {
        "Stalls — nothing stands stalled. Click for the Stalls panel (9)".to_string()
    } else {
        format!("Stalls — {} waiting on something that will not come by itself. Click for each one's fix (9)", counted(stalls, "being is", "beings are"))
    };
    response
        .on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A vertical meter: segments that light from the bottom, moss into amber
/// into red, with a peak line.
pub(super) fn meter(painter: &egui::Painter, rect: Rect, level: f32, peak: f32, k: Ink) {
    painter.rect_filled(rect, 2.0, crate::theme::blend(k.fill, k.ground, 0.4));
    let segments = ((rect.height() / 4.0) as usize).max(4);
    let step = rect.height() / segments as f32;
    let lit = (level.clamp(0.0, 1.0) * segments as f32).round() as usize;
    for n in 0..segments {
        let y = rect.bottom() - step * (n + 1) as f32;
        let part = Rect::from_min_size(
            Pos2::new(rect.left() + 1.0, y + 1.0),
            Vec2::new(rect.width() - 2.0, step - 1.5),
        );
        let at = n as f32 / segments as f32;
        let colour = if at >= 0.85 {
            k.accent
        } else if at >= 0.6 {
            k.warning()
        } else {
            k.success()
        };
        painter.rect_filled(
            part,
            0.5,
            if n < lit {
                colour
            } else {
                crate::theme::blend(k.fill, colour, 0.12)
            },
        );
    }
    if peak > 0.0 {
        let y = rect.bottom() - rect.height() * peak.clamp(0.0, 1.0);
        painter.hline(rect.x_range(), y, Stroke::new(1.5, k.ink));
    }
}

/// A lead on the wall as the LCD writes it: `±0`, `+40m`, `−3h`, and past a
/// day `+2d 02:10`, so a long lead keeps its hours and minutes.
pub(crate) fn lead_label(seconds: i64) -> String {
    let sign = if seconds < 0 { "−" } else { "+" };
    let abs = seconds.unsigned_abs();
    match abs {
        0 => "±0".into(),
        a if a < 86_400 => format!("{sign}{}", time::span(a)),
        a => format!(
            "{sign}{}d {:02}:{:02}",
            a / 86_400,
            a % 86_400 / 3_600,
            a % 3_600 / 60
        ),
    }
}

/// One clock of the Atlas read at one wall moment, as the LCD shows it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ClockRead {
    /// Its own time then, in ms.
    pub(crate) reads: u64,
    /// Against the wall, 0 while it stands.
    pub(crate) rate: f64,
    /// The highest clock of its chain that stood frozen then.
    pub(crate) frozen_by: Option<Scope>,
    /// Its own clock, which `frozen_by` is when it stood frozen itself.
    pub(crate) own: Scope,
    /// Seconds ahead of the wall (behind when negative).
    pub(crate) lead: i64,
    /// Read before the kept history begins: a guess, never invented as ×1.
    pub(crate) guessed: bool,
}

impl ClockRead {
    pub(crate) fn of(atlas: &Atlas, id: NodeId, at: u64) -> Self {
        let node = atlas.node(id);
        let reading = atlas.reading(id, at);
        let guessed = atlas
            .time()
            .horizon_of(&node.chain)
            .is_some_and(|horizon| at < horizon);
        Self {
            reads: reading.now,
            rate: reading.rate,
            lead: reading.lead(at),
            frozen_by: reading.frozen_by,
            own: node.scope().clone(),
            guessed,
        }
    }

    fn mark(&self) -> &'static str {
        if self.guessed {
            "≈"
        } else {
            ""
        }
    }

    /// Its time of day: `14:03:22`, `≈14:03:22` before the kept history.
    pub(crate) fn clock(&self) -> String {
        let stamp = crate::timestamp::millis(self.reads);
        format!("{}{}", self.mark(), stamp.get(11..19).unwrap_or("--:--:--"))
    }

    /// Its tempo: `×2`, `×1/2`, `FROZEN` when its own clock stands, `STILL`
    /// when one above it does.
    pub(crate) fn tempo(&self) -> String {
        match &self.frozen_by {
            Some(by) if *by == self.own => "FROZEN".into(),
            Some(_) => "STILL".into(),
            None => format!("{}×{}", self.mark(), rate_label(self.rate)),
        }
    }

    pub(crate) fn lead(&self) -> String {
        format!("{}{}", self.mark(), lead_label(self.lead))
    }
}

impl Studio {
    /// Whether the open Pleroma is paused, as its catalogue says.
    pub(super) fn loom_paused(&self) -> bool {
        self.multiverses
            .iter()
            .find(|(m, _)| m.id == self.open.id)
            .is_some_and(|(_, state)| state["paused"].as_bool().unwrap_or(false))
    }

    pub(super) fn loom_running(&self) -> Running {
        if self.loom_paused() {
            Running::Paused
        } else if self.host_of_multiverse().is_some()
            || self.loom.model.counts().of(Cell::Working) > 0
        {
            Running::Playing
        } else {
            Running::Idle
        }
    }

    /// Play: resume a paused Pleroma and start the host that keeps it running.
    pub(super) fn loom_play(&mut self) {
        let open = self.open.clone();
        if self.loom_paused() {
            match self.catalog().and_then(|mut catalog| catalog.resume(&open)) {
                Ok(()) => self.landed(format!("{} resumed", open.name)),
                Err(error) => self.notice = Some(error),
            }
        }
        self.loom_start_host();
        self.stale();
    }

    /// Pause: nothing in the Pleroma runs until Play; nothing is lost.
    pub(super) fn loom_pause(&mut self) {
        let open = self.open.clone();
        match self.catalog().and_then(|mut catalog| catalog.pause(&open)) {
            Ok(()) => self.landed(format!("{} paused", open.name)),
            Err(error) => self.notice = Some(error),
        }
        self.stale();
    }

    pub(super) fn loom_play_pause(&mut self) {
        if self.loom_running() == Running::Playing {
            self.loom_pause();
        } else {
            self.loom_play();
        }
    }

    /// Record: arm Auto-accept, so the rites Abraxas writes are applied as
    /// they arrive. Destructive ones still wait.
    pub(super) fn loom_record(&mut self) {
        let on = !self.auto_accept;
        self.set_auto_accept(on);
    }

    /// Loop: keep agents and queues running when Kaos closes.
    pub(super) fn loom_loop(&mut self) {
        let on = !self.keep_working;
        match kaos_universe::abraxas::keep_working(&self.oracle_session_dir, on) {
            Ok(()) => self.keep_working = on,
            Err(error) => self.notice = Some(error),
        }
    }

    /// Seq: every model call on the machine, one at a time.
    pub(super) fn loom_seq(&mut self) {
        let on = !self.sequential;
        match kaos_agent::inference::set_sequential(on) {
            Ok(()) => {
                self.sequential = on;
                self.sequential_read = Instant::now();
                self.requests.push(Request::ReconcileSequencer {
                    root: kaos_universe::root::Root::active(),
                });
            }
            Err(error) => self.notice = Some(error),
        }
    }

    /// How many stalls the open Pleroma has, for the transport's red chip:
    /// `None` until the Stalls desk has read them once.
    pub(super) fn loom_transport_stalls(&self) -> Option<usize> {
        self.loom.stalls.read_at.map(|_| self.loom_stall_count())
    }

    /// Whether the Pleroma's own clock stands frozen, as the Atlas last read.
    pub(super) fn loom_pleroma_frozen(&self) -> bool {
        self.loom
            .atlas
            .as_deref()
            .and_then(|atlas| atlas.time().clock(&Scope::Pleroma))
            .is_some_and(time::Clock::frozen)
    }

    /// The Time key: freeze the Pleroma's clock, or thaw it — through
    /// [`Studio::issue`], so it is planned, logged and undone like any other.
    pub(super) fn loom_time_key(&mut self) {
        let change = if self.loom_pleroma_frozen() {
            Change::Thaw
        } else {
            Change::Freeze
        };
        let _ = self.issue(Command::Tempo {
            scope: Scope::Pleroma,
            change,
        });
    }

    /// The transport bar.
    pub(super) fn loom_transport(&mut self, ui: &mut egui::Ui, ink: Ink) {
        // Another window or Settings may have flipped the sequencer.
        if self.sequential_read.elapsed() >= Duration::from_secs(1) {
            let current = kaos_agent::inference::sequential();
            if current != self.sequential {
                self.sequential = current;
                self.requests.push(Request::ReconcileSequencer {
                    root: kaos_universe::root::Root::active(),
                });
            }
            self.sequential_read = Instant::now();
        }
        let spend = self.loom.model.spend();
        self.loom.transport.sample(spend.prompt + spend.output);
        let running = self.loom_running();
        let counts = self.loom.model.counts();
        let working = counts.of(Cell::Working);
        let now = now_ms();
        let events = self
            .loom
            .facts
            .iter()
            .rev()
            .take_while(|f| f.at + 10 * 60_000 >= now)
            .count() as f64
            / 10.0;
        let atlas = self.loom.atlas.clone();
        let height = 70.0;
        let (bar, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
        ui.painter().rect_filled(bar, 0.0, ink.chrome);
        ui.painter().hline(
            bar.x_range(),
            bar.bottom() - 0.5,
            Stroke::new(1.0, ink.rule),
        );
        let mut inner = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(bar.shrink2(Vec2::new(12.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let ui = &mut inner;
        ui.spacing_mut().item_spacing.x = 6.0;
        if button(
            ui,
            ink,
            Glyph::Browser,
            self.loom.browser,
            ink.focus(),
            "Browser — tracks, instruments, programs, rituals (B)",
        )
        .clicked()
        {
            self.loom.browser = !self.loom.browser;
        }
        ui.add_space(10.0);
        let playing = running == Running::Playing;
        if button(
            ui,
            ink,
            Glyph::Play,
            playing,
            ink.success(),
            "Play — resume the Pleroma and start the host that keeps it running (Space)",
        )
        .clicked()
        {
            self.loom_play();
        }
        if button(ui, ink, Glyph::Pause, running == Running::Paused, ink.warning(), "Pause — no new work is handed out until Play; time runs on and nothing is lost (Space)").clicked() {
            self.loom_pause();
        }
        let frozen = self.loom_pleroma_frozen();
        let reach = self.loom_reach();
        let time_tip = match reach.admits(&if frozen { Change::Thaw } else { Change::Freeze }) {
            Err(why) => format!("Time — {why}"),
            Ok(()) if frozen => "Time — the Pleroma's clock stands frozen: no watch counts, no genesis falls, charges wait. Click to let it run again (Shift+Space)".to_string(),
            Ok(()) => "Time — freeze the Pleroma's own clock and everything under it: no watch counts, no genesis falls, charges wait, turns in flight finish. Unlike Pause, which stops new work while time runs on (Shift+Space)".to_string(),
        };
        if button(ui, ink, Glyph::Time, frozen, ink.focus(), &time_tip).clicked() {
            self.loom_time_key();
        }
        if button(
            ui,
            ink,
            Glyph::Stop,
            false,
            ink.danger,
            "Stop — stop every agent and host of this Pleroma, including queued work (asks first)",
        )
        .clicked()
        {
            self.ask = Some(Ask::StopMultiverse {
                multiverse: self.open.id.clone(),
                label: self.open.name.clone(),
            });
        }
        if button(ui, ink, Glyph::Record, self.auto_accept, ink.accent, "Record — arm Auto-accept: rites Abraxas writes apply as they arrive; destructive ones still wait").clicked() {
            self.loom_record();
        }
        if button(
            ui,
            ink,
            Glyph::Loop,
            self.keep_working,
            ink.focus(),
            "Loop — keep agents and queues running when Kaos closes",
        )
        .clicked()
        {
            self.loom_loop();
        }
        if let Some(stalls) = self.loom_transport_stalls() {
            if stall_chip(ui, ink, stalls).clicked() {
                self.loom.detail = true;
                self.loom.bottom = Bottom::Stalls;
            }
        }
        ui.add_space(10.0);
        // The LCD: the wall and the Pleroma's own clock on top, the selected
        // part's own clock under it, both read at the cursor when one is set.
        let (lcd, lcd_response) = ui.allocate_exact_size(Vec2::new(636.0, 60.0), Sense::click());
        let painter = ui.painter_at(lcd);
        painter.rect(
            lcd,
            6.0,
            crate::theme::blend(ink.fill, ink.ground, 0.35),
            Stroke::new(
                1.0,
                if lcd_response.hovered() {
                    ink.control()
                } else {
                    ink.rule
                },
            ),
        );
        let at = self.loom.arrange.cursor.unwrap_or(now);
        let wall = crate::timestamp::millis(at);
        let rate = self.loom.transport.per_minute();
        let (turns, failed) = (self.loom.meters.turns_hour, self.loom.meters.failed_hour);
        let pleroma = atlas
            .as_deref()
            .map(|atlas| ClockRead::of(atlas, NodeId::PLEROMA, at));
        let stands = |read: &ClockRead| {
            if read.frozen_by.as_ref() == Some(&read.own) {
                ink.focus()
            } else {
                ink.mid
            }
        };
        let fields: [(&str, String, Color32); 8] = [
            (
                if self.loom.arrange.cursor.is_some() {
                    "CURSOR"
                } else {
                    "WALL"
                },
                wall.get(11..19).unwrap_or("--:--:--").to_string(),
                ink.ink,
            ),
            (
                "PLEROMA",
                pleroma
                    .as_ref()
                    .map_or_else(|| "--:--:--".into(), ClockRead::clock),
                ink.ink,
            ),
            (
                "TEMPO",
                pleroma
                    .as_ref()
                    .map_or_else(|| "×1".into(), ClockRead::tempo),
                match &pleroma {
                    Some(read) if read.frozen_by.is_some() => stands(read),
                    Some(read) if (read.rate - 1.0).abs() > 1e-9 => ink.ink,
                    _ => ink.mid,
                },
            ),
            (
                "LEAD",
                pleroma
                    .as_ref()
                    .map_or_else(|| "±0".into(), ClockRead::lead),
                ink.ink,
            ),
            (
                "VOICES",
                format!("{working}/{}", counts.total()),
                if working > 0 { ink.accent } else { ink.ink },
            ),
            (
                "TOK/MIN",
                rate.filter(|r| *r > 0.0)
                    .map_or_else(|| "—".to_string(), |r| kaos_core::tokens::compact(r as u64)),
                ink.ink,
            ),
            (
                "FAIL/H",
                failed.to_string(),
                if failed > 0 { ink.danger } else { ink.ink },
            ),
            (
                "STATE",
                running.label().to_string(),
                match running {
                    Running::Playing => ink.success(),
                    Running::Paused => ink.warning(),
                    Running::Idle => ink.mid,
                },
            ),
        ];
        let widths = [88.0, 92.0, 72.0, 78.0, 72.0, 72.0, 56.0, 90.0];
        let mut columns = [0.0_f32; 8];
        let mut x = lcd.left() + 12.0;
        if pleroma
            .as_ref()
            .is_some_and(|read| read.frozen_by.is_some())
        {
            // Under the TEMPO field: the mark of time standing still.
            let left = x + widths[..2].iter().sum::<f32>();
            let r = Rect::from_min_size(
                Pos2::new(left - 4.0, lcd.top() + 4.0),
                Vec2::new(widths[2] - 6.0, 32.0),
            );
            hatch(
                &painter,
                r,
                crate::theme::blend(ink.fill, ink.focus(), 0.16),
                6.0,
            );
        }
        for (n, ((label, value, colour), width)) in fields.iter().zip(widths).enumerate() {
            columns[n] = x;
            painter.text(
                Pos2::new(x, lcd.top() + 6.0),
                Align2::LEFT_TOP,
                *label,
                FontId::monospace(9.0),
                ink.faint,
            );
            painter.text(
                Pos2::new(x, lcd.top() + 17.0),
                Align2::LEFT_TOP,
                value,
                FontId::monospace(15.0),
                *colour,
            );
            x += width;
        }
        // The second row: the selected part's own clock.
        let row = lcd.top() + 39.0;
        painter.hline(
            (lcd.left() + 8.0)..=(lcd.right() - 8.0),
            row - 2.0,
            Stroke::new(1.0, crate::theme::blend(ink.fill, ink.rule, 0.6)),
        );
        let part = atlas
            .as_deref()
            .zip(self.selected.as_ref())
            .and_then(|(atlas, key)| atlas.find(key))
            .filter(|node| node.kind != kaos_universe::atlas::Kind::Pleroma);
        let small = FontId::monospace(10.5);
        let mut part_rect = None;
        match (part, atlas.as_deref()) {
            (Some(node), Some(atlas)) => {
                let read = ClockRead::of(atlas, node.id, at);
                let own = atlas
                    .time()
                    .clock(node.scope())
                    .map_or(time::Rate::ONE, time::Clock::rate);
                painter.text(
                    Pos2::new(columns[0], row + 2.0),
                    Align2::LEFT_TOP,
                    super::clip(&node.title(), 14),
                    small.clone(),
                    ink.ink,
                );
                painter.text(
                    Pos2::new(columns[1], row + 2.0),
                    Align2::LEFT_TOP,
                    read.clock(),
                    small.clone(),
                    ink.ink,
                );
                let tone = if read.frozen_by.is_some() {
                    stands(&read)
                } else {
                    ink.ink
                };
                painter.text(
                    Pos2::new(columns[2], row + 2.0),
                    Align2::LEFT_TOP,
                    read.tempo(),
                    small.clone(),
                    tone,
                );
                painter.text(
                    Pos2::new(columns[3], row + 2.0),
                    Align2::LEFT_TOP,
                    read.lead(),
                    small.clone(),
                    ink.ink,
                );
                painter.text(
                    Pos2::new(columns[4], row + 2.0),
                    Align2::LEFT_TOP,
                    format!(
                        "own ×{} · depth {} · may set ×1/{}–×{}",
                        own.label(),
                        node.depth,
                        node.window.fastest,
                        node.window.fastest
                    ),
                    FontId::monospace(9.5),
                    ink.mid,
                );
                part_rect = Some(Rect::from_min_max(
                    Pos2::new(lcd.left(), row - 2.0),
                    lcd.right_bottom(),
                ));
            }
            _ => {
                let said = if atlas.is_none() {
                    "Reading the clocks…"
                } else {
                    "Select a track to read its own clock here"
                };
                painter.text(
                    Pos2::new(columns[0], row + 2.0),
                    Align2::LEFT_TOP,
                    said,
                    small,
                    ink.faint,
                );
            }
        }
        // The TEMPO field and the second row open the tempo popover.
        let tempo_rect = Rect::from_min_size(
            Pos2::new(columns[2] - 4.0, lcd.top() + 2.0),
            Vec2::new(widths[2] - 4.0, 36.0),
        );
        let tempo_hit = ui
            .interact(tempo_rect, ui.id().with("loom-lcd-tempo"), Sense::click())
            .on_hover_text("The Pleroma's tempo: how fast its own clock runs against the wall. Click to bend it")
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if tempo_hit.clicked() {
            self.loom_tempo_open(Scope::Pleroma, tempo_rect, ui.ctx());
        }
        if let (Some(r), Some(node)) = (part_rect, part) {
            let hit = ui
                .interact(r, ui.id().with("loom-lcd-part"), Sense::click())
                .on_hover_text(format!(
                    "{} — its own clock{}. Click to bend its time",
                    node.title(),
                    if self.loom.arrange.cursor.is_some() {
                        ", read at the cursor"
                    } else {
                        ""
                    }
                ))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if hit.clicked() {
                self.loom_tempo_open(node.scope().clone(), r, ui.ctx());
            }
        }
        if lcd_response
            .on_hover_text(format!(
                "The display. Wall: the wall clock{at_cursor}. Pleroma: the Pleroma's own clock there; Tempo: how fast it runs against the wall; Lead: how far ahead of the wall it reads. ≈ marks a reading older than the history kept.\nTurns/h: {turns} turns ended in the last hour; Fail/h: {failed} of them failed. {events:.1} chronicle events a minute.\nClick for the Monitor.",
                at_cursor = if self.loom.arrange.cursor.is_some() { " at the cursor" } else { "" },
            ))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            self.loom.page = Page::Monitor;
        }
        ui.add_space(14.0);
        let options = [
            (Page::Arrange, "Arrange", "The timeline: every Archon a track, every turn a clip (Tab)"),
            (Page::Session, "Session", "The launcher: every Archon a column of its Angels' turns, rituals as scenes"),
            (Page::Mixer, "Mixer", "The console: a strip per Archon, a bus per Aeon, the Pleroma as master (Tab)"),
            (Page::Editor, "Editor", "Rebis: compose, check, cast and save rituals"),
            (Page::Monitor, "Monitor", "The Pleroma live: figures, throughput, live turns, failures, hosts and schedules (Alt+5)"),
        ];
        if let Some(page) = segmented(ui, ink, &options, self.loom.page) {
            self.loom.page = page;
        }
        ui.add_space(6.0);
        if button(
            ui,
            ink,
            Glyph::Follow,
            self.loom.arrange.following(),
            ink.focus(),
            "Follow — keep the playhead (now) in view (F, Home)",
        )
        .clicked()
        {
            self.loom.arrange.follow();
        }
        if button(
            ui,
            ink,
            Glyph::Seq,
            self.sequential,
            ink.focus(),
            "Seq — run every model call on this machine one at a time; saved as KAOS_SEQUENTIAL",
        )
        .clicked()
        {
            self.loom_seq();
        }
        // The right end: what the Pleroma is saying, its pulse and its level.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let level = if counts.total() == 0 { 0.0 } else { working as f32 / counts.total() as f32 };
            let (master, _) = ui.allocate_exact_size(Vec2::new(26.0, 44.0), Sense::hover());
            let left = Rect::from_min_size(master.left_top(), Vec2::new(11.0, master.height()));
            let right = Rect::from_min_size(master.left_top() + Vec2::new(14.0, 0.0), Vec2::new(11.0, master.height()));
            let activity = self.loom.meters.master_activity();
            meter(ui.painter(), left, level, self.loom.meters.master_peak(level), ink);
            meter(ui.painter(), right, activity, 0.0, ink);
            let master_tip = ui.interact(master, ui.id().with("loom-master-meter"), Sense::hover());
            master_tip.on_hover_text(format!(
                "Master — left: voices at work ({working} of {}); right: chronicle events in the last two minutes",
                counts.total()
            ));
            // A narrow window drops the pulse, then the words, before
            // anything squeezes.
            if ui.available_width() < 150.0 {
                return;
            }
            ui.add_space(10.0);
            if ui.available_width() >= 330.0 {
                let (pulse, _) = ui.allocate_exact_size(Vec2::new(170.0, 44.0), Sense::hover());
                super::arrange::sparkline(&ui.painter_at(pulse), pulse, &self.loom.facts, ink);
                ui.add_space(12.0);
            }
            let failed = counts.of(Cell::Failed);
            let awaiting = usize::from(self.pending.is_some()) + self.waiting.len() + self.staged.len();
            let (said, tone) = if self.unread {
                ("Reading the store…".to_string(), ink.mid)
            } else if failed > 0 {
                (format!("{} you", counted(failed, "failure needs", "failures need")), ink.danger)
            } else if awaiting > 0 {
                (format!("{} for consent", counted(awaiting, "plan waits", "plans wait")), ink.warning())
            } else if working > 0 {
                (format!("{} at work", counted(working, "voice", "voices")), ink.accent)
            } else {
                ("Calm.".to_string(), ink.mid)
            };
            ui.vertical(|ui| {
                ui.add_space(8.0);
                ui.add(egui::Label::new(egui::RichText::new(&self.open.name).font(kaos_system::ui::theme::semibold(16.0)).color(ink.ink)).truncate());
                ui.add(egui::Label::new(egui::RichText::new(said).font(kaos_system::ui::theme::editorial(13.5)).color(tone)).truncate());
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multiverse::loom::atlas::tests::{fixture_time, pin_atlas, pin_time_fixture};
    use crate::multiverse::loom::tests::populate;
    use crate::multiverse::Request;
    use kaos_universe::rite::Rite;
    use kaos_universe::simulation::Key;
    use kaos_universe::time::{chain, Rate};

    fn peopled(name: &str) -> (Studio, std::path::PathBuf) {
        let store = std::env::temp_dir().join(format!(
            "kaos-loom-transport-{name}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&store).unwrap();
        let mut studio = Studio::open_in(store.clone());
        populate(&mut studio, &store);
        pin_time_fixture(&mut studio);
        studio.requests.clear();
        (studio, store)
    }

    #[test]
    fn a_lead_reads_in_spans_and_past_a_day_keeps_its_hours() {
        assert_eq!(lead_label(0), "±0");
        assert_eq!(lead_label(40 * 60), "+40m");
        assert_eq!(lead_label(-3 * 3_600), "−3h");
        assert_eq!(
            lead_label(2 * 86_400 + 2 * 3_600 + 10 * 60 + 7),
            "+2d 02:10"
        );
        assert_eq!(lead_label(-(86_400 + 5 * 60)), "−1d 00:05");
    }

    #[test]
    fn the_lcd_reads_each_clock_now_and_at_the_cursor() {
        let (studio, store) = peopled("reads");
        let atlas = studio.loom.atlas.clone().unwrap();
        let now = now_ms() / 60_000 * 60_000;
        let read = |key: Key, at: u64| ClockRead::of(&atlas, atlas.find(&key).unwrap().id, at);
        let pleroma = ClockRead::of(&atlas, NodeId::PLEROMA, now);
        assert_eq!(
            (pleroma.tempo(), pleroma.lead()),
            ("×1".to_string(), "±0".to_string()),
            "the Pleroma runs with the wall"
        );
        let kenoma = read(Key::Universe("kenoma".into()), now);
        assert_eq!(
            (kenoma.tempo(), kenoma.lead()),
            ("×2".to_string(), "+3h".to_string()),
            "×2 for three hours"
        );
        assert_eq!(read(Key::God("kenoma-1".into()), now).tempo(), "FROZEN");
        assert_eq!(
            read(Key::Being("kenoma-1".into(), 10), now).tempo(),
            "STILL"
        );
        // Fifty minutes ago, before it froze, Archon 1.1 ran with its Aeon.
        assert_eq!(
            read(Key::God("kenoma-1".into()), now - 50 * 60_000).tempo(),
            "×2"
        );
        let leapt = read(Key::God("kenoma-0".into()), now);
        assert!(
            leapt.lead > 3 * 3_600 + 3_000,
            "an hour leapt on top of ×2: {}",
            leapt.lead
        );
        assert!(!leapt.guessed && !leapt.clock().starts_with('≈'));
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn a_reading_older_than_the_kept_history_is_marked_a_guess() {
        let (mut studio, store) = peopled("trimmed");
        let now = now_ms() / 60_000 * 60_000;
        let mut time = fixture_time(now);
        let origin = chain(Some("origin"), None, &[]);
        for n in 0..70_u64 {
            let rate = if n % 2 == 0 {
                Rate { num: 2, den: 1 }
            } else {
                Rate::ONE
            };
            time.alter(&origin, &Change::Dilate(rate), now - (200 - n) * 60_000);
        }
        let horizon = time.horizon_of(&origin).expect("trimmed");
        pin_atlas(&mut studio, time);
        let atlas = studio.loom.atlas.clone().unwrap();
        let id = atlas.find(&Key::Universe("origin".into())).unwrap().id;
        let before = ClockRead::of(&atlas, id, horizon - 60_000);
        assert!(
            before.guessed && before.clock().starts_with('≈') && before.lead().starts_with('≈')
        );
        assert!(!ClockRead::of(&atlas, id, now).guessed);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn the_time_key_freezes_the_pleroma_and_thaws_it_through_issue() {
        let (mut studio, store) = peopled("key");
        assert!(!studio.loom_pleroma_frozen());
        studio.loom_time_key();
        let cast: Vec<Rite> = studio
            .requests
            .iter()
            .filter_map(|r| match r {
                Request::Cast(casting, _) => Some(casting.rites.clone()),
                _ => None,
            })
            .flatten()
            .collect();
        assert_eq!(
            cast,
            vec![Rite::Tempo {
                scope: Scope::Pleroma,
                change: Change::Freeze
            }]
        );
        assert_eq!(
            studio.loom.ledger.done.len(),
            1,
            "undoable like any command"
        );
        // Once it stands frozen, the same key thaws it.
        let now = now_ms() / 60_000 * 60_000;
        let mut time = fixture_time(now);
        time.alter(&[Scope::Pleroma], &Change::Freeze, now);
        pin_atlas(&mut studio, time);
        assert!(studio.loom_pleroma_frozen());
        studio.requests.clear();
        studio.loom_time_key();
        assert!(
            matches!(studio.requests.last(), Some(Request::Cast(c, _)) if c.rites == vec![Rite::Tempo { scope: Scope::Pleroma, change: Change::Thaw }])
        );
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }
}
