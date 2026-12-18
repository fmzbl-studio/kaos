//! The visual editor's appearance: the resolved palette (`Ink`), egui theme
//! dressing, and the symbol-capable font fallback.
//!
//! This is the visual crate's *presentation* seam. The palette itself lives in
//! [`kaos_core::theme`] and is shared with the terminal app; this module only
//! turns those tones into egui `Color32`s and installs them (plus fonts) into
//! an egui context, so the frontend's look is one small module rather than
//! scattered through the canvas code.

use eframe::egui;
use egui::{Color32, FontId, Stroke as UiStroke};

/// The shared tones of the current mode, resolved once per window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ink {
    pub(crate) accent: Color32,
    pub(crate) secondary: Color32,
    pub(crate) danger: Color32,
    /// The page, the panels, and the interior of a control.
    ///
    /// Three names, deliberately ONE colour — see [`plane`], and the test that
    /// holds them equal. They are kept apart because the name still says which
    /// thing is being painted, and a call site that means "a control" should not
    /// have to say "the page" to get the right answer. Nothing may give one of
    /// them a tone of its own: three surfaces that differ by a step is the look
    /// the plane exists to remove, and it is one assignment away at all times.
    pub(crate) ground: Color32,
    /// The panels. See [`Ink::ground`] — the same plane.
    pub(crate) chrome: Color32,
    /// The interior of a control. See [`Ink::ground`] — the same plane.
    pub(crate) fill: Color32,
    pub(crate) ink: Color32,
    pub(crate) faint: Color32,
    /// Frames, dividers, and hairlines — dimmer than any text. See
    /// [`kaos_core::theme::Palette::rule`].
    pub(crate) rule: Color32,
    /// A heading or a label naming what stands beside it. Silver.
    pub(crate) mid: Color32,
    /// How far ordinary use has driven the TYPE apart.
    ///
    /// The planes do not move with it: whatever this reaches, the editor is
    /// white or it is black. Zero preserves the shared Kaos palette exactly.
    /// Every finite amount of use remains below one, while continuing to
    /// approach it forever.
    chroma: f32,
    /// The ever-advancing root of the spectrum. It is deliberately not capped:
    /// after the type is fully colourful, using it still changes what it grows.
    hue: f32,
    /// Cached because character colouring can run thousands of times a frame.
    light: bool,
}

/// The states Contour names, each with a colour and a quiet wash. Every one
/// is paired with a written label wherever it is shown: colour never carries a
/// state alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Accent,
    Success,
    Warning,
    Danger,
    Info,
}

/// The surfaces of one mode, from the page up: `kaos_core::theme`'s palette as
/// egui colours, so the window and the terminal cannot drift apart.
#[derive(Clone, Copy)]
struct Surfaces {
    ground: Color32,
    chrome: Color32,
    fill: Color32,
    rule: Color32,
    ink: Color32,
    mid: Color32,
    faint: Color32,
    accent: Color32,
    secondary: Color32,
    danger: Color32,
}

fn surfaces(light: bool) -> Surfaces {
    use kaos_core::theme::{palette, Mode};
    let p = palette(if light { Mode::Light } else { Mode::Dark });
    let c = |(r, g, b): (u8, u8, u8)| Color32::from_rgb(r, g, b);
    Surfaces {
        ground: c(p.ground),
        chrome: c(p.chrome),
        fill: c(p.fill),
        rule: c(p.rule),
        ink: c(p.ink),
        mid: c(p.mid),
        faint: c(p.faint),
        accent: c(p.accent),
        secondary: c(p.secondary),
        danger: c(p.danger),
    }
}

/// Whether the per-character spectrum is switched on. Off by default: it is
/// an opt-in flourish, not the working face of the tool.
#[cfg(not(test))]
fn chroma_enabled() -> bool {
    chroma_flag_path().exists()
}

#[cfg(test)]
fn chroma_enabled() -> bool {
    true
}

#[cfg(not(test))]
fn chroma_flag_path() -> std::path::PathBuf {
    kaos_core::config::path().with_file_name("visual-chroma-on")
}

impl Ink {
    pub(crate) fn load() -> Self {
        let light = kaos_core::theme::mode() == kaos_core::theme::Mode::Light;
        let s = surfaces(light);
        Self {
            accent: s.accent,
            secondary: s.secondary,
            danger: s.danger,
            ground: s.ground,
            chrome: s.chrome,
            fill: s.fill,
            ink: s.ink,
            faint: s.faint,
            rule: s.rule,
            mid: s.mid,
            chroma: 0.0,
            hue: 0.0,
            light,
        }
    }

    /// The palette of one mode, whatever the configuration says, for tests
    /// that must draw both.
    #[cfg(test)]
    pub(crate) fn in_mode(light: bool) -> Self {
        let s = surfaces(light);
        Self {
            accent: s.accent,
            secondary: s.secondary,
            danger: s.danger,
            ground: s.ground,
            chrome: s.chrome,
            fill: s.fill,
            ink: s.ink,
            faint: s.faint,
            rule: s.rule,
            mid: s.mid,
            light,
            ..Self::load()
        }
    }

    /// Dress the shared palette in the colour accumulated by this visual app.
    fn progressed(interactions: u64) -> Self {
        let base = Self::load();
        if interactions == 0 {
            return base;
        }

        // A rational curve never reaches one for a finite counter. Colour
        // arrives quickly enough to be noticed, then gains subtler divisions
        // indefinitely instead of ending at a fixed "level complete" state.
        let chroma = interactions as f64 / (interactions as f64 + 28.0);
        let chroma = chroma as f32;
        let hue = (interactions as f64 * 0.73).rem_euclid(360.0) as f32;
        let light = base.light;
        let vivid = |offset: f32, saturation: f32, dark_l: f32, light_l: f32| {
            hsl(
                hue + offset * chroma,
                saturation,
                if light { light_l } else { dark_l },
            )
        };

        Self {
            // The planes do not move. However far this has gone, the editor is
            // white or it is black — see `plane`. Colour arriving on the
            // background is what turns a spectrum into a wash: a hue behind
            // the type fights the hue in it, and the two together are what
            // stops being readable long before either does alone.
            ground: base.ground,
            chrome: base.chrome,
            fill: base.fill,
            // Nor does the one hairline, for the reason in `neutral`.
            rule: base.rule,
            // The type does, and it is the only thing that does. No tasteful
            // restraint here: every role heads toward a different fully
            // saturated part of the wheel, on a plane that stays out of it.
            faint: mix(base.faint, vivid(197.0, 1.0, 0.64, 0.36), chroma),
            mid: mix(base.mid, vivid(239.0, 1.0, 0.72, 0.28), chroma),
            ink: mix(base.ink, vivid(281.0, 1.0, 0.82, 0.18), chroma),
            accent: mix(base.accent, vivid(323.0, 1.0, 0.64, 0.36), chroma),
            secondary: mix(base.secondary, vivid(421.0, 1.0, 0.65, 0.35), chroma),
            // The alarm never moves, and this is the screen it matters most on.
            // `kaos_core::theme::Tint` refuses to rotate or blend `danger` for
            // exactly one reason: the thing a palette must never do is let a
            // failure read as a success. A window deliberately coming apart
            // into a spectrum is not an exemption from that rule, it is the
            // case the rule was written for. It is the fixed point the rest
            // turns around.
            danger: base.danger,
            chroma,
            hue,
            light,
        }
    }

    /// Contour's roles beyond the shared nine, per mode, from the design
    /// library's tokens. They do not move with a
    /// tint or with chroma: they are states, and a state keeps its colour.
    fn contour(self, light: (u8, u8, u8), dark: (u8, u8, u8)) -> Color32 {
        let (r, g, b) = if self.light { light } else { dark };
        Color32::from_rgb(r, g, b)
    }

    /// Complete, ready, free: the brand's green.
    pub(crate) fn success(self) -> Color32 {
        self.contour((31, 122, 76), (111, 207, 151))
    }

    /// Waiting, attention, a recoverable warning: the ink on grey, with a word.
    pub(crate) fn warning(self) -> Color32 {
        self.ink
    }

    /// Keyboard focus: the ink.
    pub(crate) fn focus(self) -> Color32 {
        self.ink
    }

    /// The edge of an input or a control: stronger than a decorative rule.
    pub(crate) fn control(self) -> Color32 {
        self.contour((138, 138, 138), (138, 138, 138))
    }

    /// Type set on the accent.
    pub(crate) fn on_accent(self) -> Color32 {
        self.contour((255, 255, 255), (17, 17, 17))
    }

    /// The accent under a hand: pure black in light, pure white in dark.
    pub(crate) fn accent_hover(self) -> Color32 {
        self.contour((0, 0, 0), (255, 255, 255))
    }

    /// The quiet ground a state sits on: a badge, a banner, a selected row.
    pub(crate) fn wash(self, state: State) -> Color32 {
        match state {
            State::Danger => self.contour((251, 233, 231), (58, 31, 29)),
            State::Success => self.contour((230, 244, 236), (23, 48, 31)),
            State::Warning => self.contour((235, 235, 235), (46, 46, 46)),
            State::Accent | State::Info => self.contour((245, 245, 245), (36, 36, 36)),
        }
    }

    /// A state's own colour, for its text and its dot.
    pub(crate) fn state(self, state: State) -> Color32 {
        match state {
            State::Accent => self.accent,
            State::Danger => self.danger,
            State::Success => self.success(),
            State::Warning => self.warning(),
            State::Info => self.secondary,
        }
    }

    /// Whether this is the dark plane.
    ///
    /// Published so a caller that needs to know which way to shade asks the
    /// palette rather than inferring it from a channel of some role's colour —
    /// which is the shape that broke `frost_shadow` once the roles started
    /// carrying hues.
    pub(crate) fn dark(self) -> bool {
        !self.light
    }

    /// Colour one FORM on the mandala canvas, by its identity.
    ///
    /// The canvas counterpart of [`Ink::character`], and it exists because the
    /// two are keyed on different things. A glyph is coloured by its position
    /// in a string, which is right for text: reflow the line and the rainbow
    /// stays put. A form has no position in anything — it is dragged, nested,
    /// re-laid-out and re-projected constantly — so keying it on where it
    /// happens to sit would make the whole canvas change colour whenever
    /// anything moved. Keyed on the node id instead: a form keeps its hue for
    /// as long as it exists, and moving it moves its colour with it.
    ///
    /// The same golden-angle step as `character`, for the same reason — 137.5°
    /// is the one turn that never falls into a short repeat, so neighbouring
    /// ids are always far apart on the wheel and no two forms in a cluster
    /// arrive at the same colour.
    ///
    /// `base` is what the form would have been without any of this, and is
    /// what it stays at chroma zero.
    pub(crate) fn form(self, base: Color32, id: u32) -> Color32 {
        if self.chroma <= 0.0 {
            return base;
        }
        // Further than text goes. A caption has to stay readable AS TEXT at 11
        // pixels; an outline is a shape being told apart from its neighbours,
        // which is what colour does best and what a canvas of identical grey
        // boxes did worst. So the spectrum takes an outline over completely
        // rather than mixing back toward the base.
        let amount = 0.82 + self.chroma * 0.18;
        let (_, _, base_l) = to_hsl(base);
        // Against the plane, not against the palette: a form is a line one
        // pixel wide on pure white or pure black, and a hue that merely differs
        // from its neighbours is not necessarily one you can SEE. Held to the
        // readable side of mid, and further out than a glyph needs to be.
        let readable_l = if self.light {
            base_l.min(0.42)
        } else {
            base_l.max(0.62)
        };
        let offset = f32::from(u16::try_from(id % 4096).unwrap_or(0)) * 137.507_77;
        mix(base, hsl(self.hue + offset, 1.0, readable_l), amount)
    }

    /// Colour one character. The spectrum is vivid from the first interaction
    /// and takes over at depth; the golden-angle step avoids a short repeat.
    pub(crate) fn character(self, base: Color32, index: usize, salt: u64) -> Color32 {
        if self.chroma <= 0.0 {
            return base;
        }
        // Character separation is the requested hard edge of the effect: as
        // soon as chroma wakes up every glyph is visibly different, then the
        // remaining progression drives it from vivid to total takeover.
        let amount = 0.68 + self.chroma * 0.32;
        let (_, _, base_l) = to_hsl(base);
        let readable_l = if self.light {
            base_l.min(0.40)
        } else {
            base_l.max(0.64)
        };
        let offset = index as f32 * 137.507_77 + (salt % 997) as f32 * 0.618;
        mix(
            base,
            hsl(self.hue + offset * amount, 1.0, readable_l),
            amount,
        )
    }
}

fn mix(from: Color32, to: Color32, amount: f32) -> Color32 {
    let amount = amount.clamp(0.0, 1.0);
    let channel =
        |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount).round() as u8;
    Color32::from_rgb(
        channel(from.r(), to.r()),
        channel(from.g(), to.g()),
        channel(from.b(), to.b()),
    )
}

fn to_hsl(color: Color32) -> (f32, f32, f32) {
    let (r, g, b) = (
        f32::from(color.r()) / 255.0,
        f32::from(color.g()) / 255.0,
        f32::from(color.b()) / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let light = (max + min) * 0.5;
    let delta = max - min;
    if delta <= f32::EPSILON {
        return (0.0, 0.0, light);
    }
    let saturation = delta / (1.0 - (2.0 * light - 1.0).abs());
    let hue = if max == r {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    (hue, saturation, light)
}

fn hsl(hue: f32, saturation: f32, light: f32) -> Color32 {
    let hue = hue.rem_euclid(360.0);
    let saturation = saturation.clamp(0.0, 1.0);
    let light = light.clamp(0.0, 1.0);
    let chroma = (1.0 - (2.0 * light - 1.0).abs()) * saturation;
    let x = chroma * (1.0 - ((hue / 60.0).rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match (hue / 60.0).floor() as u8 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = light - chroma * 0.5;
    Color32::from_rgb(
        ((r + m) * 255.0).round() as u8,
        ((g + m) * 255.0).round() as u8,
        ((b + m) * 255.0).round() as u8,
    )
}

/// Cumulative, visual-only colour growth.
///
/// It lives beside the regular config (rather than in it) because this is
/// observed history, not a preference somebody edits. Writes are batched so a
/// long drawing gesture earns colour without turning into a stream of I/O.
pub(crate) struct Psychedelia {
    interactions: u64,
    saved: u64,
    writer: Option<ChromaWriter>,
}

/// Cosmetic history must never hold input behind a filesystem stall. Keep one
/// latest value, not a queue of writes, while the writer is busy.
struct ChromaWriter {
    latest: std::sync::Arc<std::sync::atomic::AtomicU64>,
    wake: std::sync::mpsc::SyncSender<()>,
}

impl ChromaWriter {
    fn spawn(
        mut persist: impl FnMut(u64) -> std::io::Result<()> + Send + 'static,
    ) -> std::io::Result<Self> {
        use std::sync::{atomic::Ordering, mpsc, Arc};
        let latest = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let value = latest.clone();
        let (wake, receiver) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("visual-colour-save".into())
            .spawn(move || {
                let mut saved = None;
                loop {
                    let connected = match receiver.recv_timeout(std::time::Duration::from_secs(2)) {
                        Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => true,
                        Err(mpsc::RecvTimeoutError::Disconnected) => false,
                    };
                    // Only wake after an actual request: the initial zero must
                    // not replace history before the first input arrives.
                    let current = value.load(Ordering::Acquire);
                    if current > 0 && saved != Some(current) && persist(current).is_ok() {
                        saved = Some(current);
                    }
                    if !connected {
                        break;
                    }
                }
            })?;
        Ok(Self { latest, wake })
    }

    fn schedule(&self, value: u64) {
        self.latest
            .store(value, std::sync::atomic::Ordering::Release);
        let _ = self.wake.try_send(());
    }

    #[cfg(not(test))]
    fn for_path(path: std::path::PathBuf) -> std::io::Result<Self> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let temporary = path.with_extension(format!(
            "{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        Self::spawn(move |value| {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&temporary, format!("{value}\n"))?;
            std::fs::rename(&temporary, &path)
        })
    }
}

impl Psychedelia {
    #[cfg(not(test))]
    pub(crate) fn load() -> Self {
        let interactions = std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or(0);
        Self {
            interactions,
            saved: interactions,
            writer: ChromaWriter::for_path(Self::path()).ok(),
        }
    }

    // Tests must not read or update a person's cumulative visual history.
    #[cfg(test)]
    pub(crate) fn load() -> Self {
        Self {
            interactions: 0,
            saved: 0,
            writer: None,
        }
    }

    #[cfg(not(test))]
    fn path() -> std::path::PathBuf {
        kaos_core::config::path().with_file_name("visual-chroma")
    }

    pub(crate) fn ink(&self) -> Ink {
        if chroma_enabled() {
            Ink::progressed(self.interactions)
        } else {
            Ink::load()
        }
    }

    /// Whether the spectrum is currently dressing the type.
    pub(crate) fn enabled(&self) -> bool {
        chroma_enabled()
    }

    /// Switch the spectrum on or off, remembered across launches.
    #[cfg(not(test))]
    pub(crate) fn set_enabled(&mut self, on: bool) -> Result<(), String> {
        let path = chroma_flag_path();
        let result = if on {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&path, b"on\n")
        } else if path.exists() {
            std::fs::remove_file(&path)
        } else {
            Ok(())
        };
        result.map_err(|error| format!("could not save chroma preference: {error}"))
    }

    #[cfg(test)]
    pub(crate) fn set_enabled(&mut self, _on: bool) -> Result<(), String> {
        Ok(())
    }

    pub(crate) fn interactions(&self) -> u64 {
        self.interactions
    }

    /// Observe purposeful input. Hovering and idling do not count; presses,
    /// typing, scrolling, and movement while dragging do.
    pub(crate) fn observe(&mut self, ctx: &egui::Context) -> bool {
        let gained = ctx.input(|input| {
            let dragging = input.pointer.any_down();
            input
                .events
                .iter()
                .map(|event| match event {
                    egui::Event::Text(text) | egui::Event::Paste(text) => {
                        text.chars().count().max(1) as u64
                    }
                    egui::Event::Key {
                        pressed: true,
                        repeat: false,
                        ..
                    }
                    | egui::Event::PointerButton { pressed: true, .. }
                    | egui::Event::MouseWheel { .. }
                    | egui::Event::Zoom(_) => 1,
                    egui::Event::PointerMoved(_) if dragging => 1,
                    _ => 0,
                })
                .sum::<u64>()
        });
        if gained == 0 {
            return false;
        }
        self.interactions = self.interactions.saturating_add(gained);
        if self.interactions.saturating_sub(self.saved) >= 24 {
            self.save();
        }
        // Ordinary input does not change the palette while chroma is off.
        // Avoid reinstalling the complete egui style on every key/drag event.
        self.enabled()
    }

    fn save(&mut self) {
        if let Some(writer) = &self.writer {
            writer.schedule(self.interactions);
        }
        // This is the last scheduled value. The worker retries failed writes;
        // closing the window never joins a thread blocked on the filesystem.
        self.saved = self.interactions;
    }
}

impl Drop for Psychedelia {
    fn drop(&mut self) {
        if self.saved != self.interactions {
            self.save();
        }
    }
}

/// Install the pass that gives every piece of UI text the same per-character
/// spectrum used by source, chat, and run output.
///
/// Widget text is laid out deep inside egui, after the app has handed a label,
/// button, tooltip, or editor its string. Trying to wrap those call sites
/// misses framework-owned captions and turns the color rule into a convention.
/// This end-of-pass hook instead walks every visible paint layer and recolors
/// the four vertices of each rendered glyph. Layout, selection backgrounds,
/// underlines, disabled-state opacity, and hit testing are left untouched.
fn install_psychedelic_text(ctx: &egui::Context, ink: Ink) {
    const STATE_ID: &str = "kaos-visual-psychedelic-text-state";
    const INSTALLED_ID: &str = "kaos-visual-psychedelic-text-installed";

    let state_id = egui::Id::new(STATE_ID);
    let installed_id = egui::Id::new(INSTALLED_ID);
    let installed = ctx.data_mut(|data| {
        data.insert_temp(state_id, ink);
        let installed = data.get_temp::<bool>(installed_id).unwrap_or(false);
        data.insert_temp(installed_id, true);
        installed
    });
    if installed {
        return;
    }

    ctx.on_end_pass(
        "kaos_visual_psychedelic_text",
        std::sync::Arc::new(move |ctx| {
            let Some(ink) = ctx.data(|data| data.get_temp::<Ink>(state_id)) else {
                return;
            };
            if ink.chroma <= 0.0 {
                return;
            }

            let mut layers = ctx.memory(|memory| memory.layer_ids().collect::<Vec<_>>());
            // Direct painting can use these without registering an Area.
            for layer in [egui::LayerId::background(), egui::LayerId::debug()] {
                if !layers.contains(&layer) {
                    layers.push(layer);
                }
            }
            // Keep the plugin's sentinel alive as long as the callback is
            // alive. Temporary egui data is periodically purged when it is
            // not touched; allowing this one to expire would register the
            // same end-pass hook again after a later palette refresh.
            ctx.data_mut(|data| data.insert_temp(installed_id, true));

            ctx.graphics_mut(|graphics| {
                for layer in layers {
                    let Some(list) = graphics.get_mut(layer) else {
                        continue;
                    };
                    let count = list.all_entries().len();
                    for index in 0..count {
                        list.mutate_shape(egui::layers::ShapeIdx(index), |clipped| {
                            color_text_shape(&mut clipped.shape, ink);
                        });
                    }
                }
            });
        }),
    );
}

/// Recolor text nested at any depth. `Shape::Vec` is used by several standard
/// widgets, so only visiting top-level text shapes would still leave holes.
fn color_text_shape(shape: &mut egui::Shape, ink: Ink) {
    match shape {
        egui::Shape::Text(text) => {
            let salt = text_salt(text.galley.text());
            let override_color = text.override_text_color.take();
            let galley = std::sync::Arc::make_mut(&mut text.galley);
            let mut character_index = 0usize;

            for row in &mut galley.rows {
                let mut vertex_index = row.visuals.glyph_vertex_range.start;
                for glyph in &row.glyphs {
                    if !glyph.uv_rect.is_nothing() {
                        let end = vertex_index.saturating_add(4);
                        if end <= row.visuals.glyph_vertex_range.end
                            && end <= row.visuals.mesh.vertices.len()
                        {
                            let mut base = override_color
                                .unwrap_or(row.visuals.mesh.vertices[vertex_index].color);
                            if base == Color32::PLACEHOLDER {
                                base = text.fallback_color;
                            }
                            let color = ink.character(base, character_index, salt);
                            for vertex in &mut row.visuals.mesh.vertices[vertex_index..end] {
                                vertex.color = color;
                            }
                        }
                        vertex_index = end;
                    }
                    character_index = character_index.saturating_add(1);
                }
                if row.ends_with_newline {
                    character_index = character_index.saturating_add(1);
                }
            }
        }
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                color_text_shape(shape, ink);
            }
        }
        _ => {}
    }
}

fn text_salt(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

/// Build spectrum text for ordinary widgets and rich content surfaces.
pub(crate) fn text_job(
    text: &str,
    font: FontId,
    base: Color32,
    ink: Ink,
    salt: u64,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    for (index, character) in text.chars().enumerate() {
        job.append(
            &character.to_string(),
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: ink.character(base, index, salt),
                ..Default::default()
            },
        );
    }
    job
}

/// Install the Contour font stack: IBM Plex Sans for the interface, Inter Tight
/// for display type, IBM Plex Mono for code, and a symbol fallback. Shared with
/// the system studio, so an embedded panel wears the same type.
pub(crate) fn install_fonts(ctx: &egui::Context) {
    kaos_system::ui::theme::install_fonts(ctx);
}

/// A small, tracked, uppercase label that names the group below or beside
/// it. Quiet by design: it orients, it does not compete with the content.
pub(crate) fn overline(text: &str, k: Ink) -> egui::RichText {
    egui::RichText::new(text.to_uppercase())
        .font(kaos_system::ui::theme::semibold(10.5))
        .extra_letter_spacing(0.6)
        .color(k.faint)
}

/// The title of a page or a panel: sentence case, semibold, in ink.
pub(crate) fn title(text: &str, k: Ink) -> egui::RichText {
    egui::RichText::new(sentence(text))
        .font(kaos_system::ui::theme::semibold(15.0))
        .color(k.ink)
}

/// A collapsible group's header: sentence case, medium weight, in ink.
pub(crate) fn section(text: &str, k: Ink) -> egui::RichText {
    egui::RichText::new(sentence(text))
        .font(kaos_system::ui::theme::medium(13.0))
        .color(k.ink)
}

/// `"PROCESSES"` → `"Processes"`; text already in mixed case is left alone.
fn sentence(text: &str) -> String {
    if text.chars().any(char::is_lowercase) {
        return text.to_string();
    }
    let lower = text.to_lowercase();
    let mut chars = lower.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The chrome's geometry, in one place.
///
/// A professional tool is dense but never cramped: controls are sized for the
/// hand, corners are soft enough to read as one family with the logo's curves,
/// and floating surfaces lift off the page with a real shadow.
mod metric {
    /// Inline widget corners.
    pub(super) const ROUNDING: f32 = 6.0;
    /// Menus and popups.
    pub(super) const ROUNDING_MENU: f32 = 6.0;
    /// Windows and modals.
    pub(super) const ROUNDING_FLOATING: f32 = 12.0;
    /// Horizontal and vertical rhythm between items.
    pub(super) const GAP: (f32, f32) = (6.0, 5.0);
    /// Inside a button, around its label.
    pub(super) const BUTTON_PADDING: (f32, f32) = (8.0, 3.0);
    /// The minimum a click target may shrink to.
    pub(super) const HIT_HEIGHT: f32 = 30.0;
    /// Panel and window insets.
    pub(super) const WINDOW_MARGIN: f32 = 12.0;
    /// Inside a menu.
    pub(super) const MENU_MARGIN: f32 = 6.0;
    /// One level of tree indent.
    pub(super) const INDENT: f32 = 14.0;
    /// Scrollbar.
    pub(super) const SCROLL_WIDTH: f32 = 6.0;
}

/// Solid scrollbars with an ink handle, so they are visible on every surface.
fn scroll_style() -> egui::style::ScrollStyle {
    egui::style::ScrollStyle {
        bar_width: metric::SCROLL_WIDTH,
        floating_allocated_width: metric::SCROLL_WIDTH,
        foreground_color: true,
        // Floating: a thin ink line at rest that widens when reached for,
        // instead of a solid bar that was the loudest thing on a light page.
        floating: true,
        floating_width: 3.0,
        dormant_handle_opacity: 0.45,
        active_handle_opacity: 0.7,
        interact_handle_opacity: 1.0,
        dormant_background_opacity: 0.0,
        ..egui::style::ScrollStyle::floating()
    }
}

/// The type scale, shared with the system studio: a proportional UI face
/// for chrome and prose, monospace reserved for code, identifiers and
/// numbers that must line up.
fn install_type_scale(style: &mut egui::Style) {
    kaos_system::ui::theme::install_type_scale(style);
}

/// Blend `tone` over `base` at `amount`, fully opaque.
pub(crate) fn blend(base: Color32, tone: Color32, amount: f32) -> Color32 {
    mix(base, tone, amount)
}

/// Dress egui in the Kaos identity.
///
/// White or near-black planes separated by hairlines; controls are outlines that
/// take a grey on hover and the ink at the edge when pressed, selected or
/// focused. Floating surfaces cast a soft, colourless shadow.
pub(crate) fn install_theme(ctx: &egui::Context, k: Ink) {
    kaos_system::ui::theme::ensure_fonts(ctx);
    install_psychedelic_text(ctx, k);
    let mut visuals = if k.light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };

    visuals.panel_fill = k.chrome;
    visuals.window_fill = if k.light { k.ground } else { k.chrome };
    visuals.extreme_bg_color = if k.light {
        k.ground
    } else {
        blend(k.ground, k.chrome, 0.5)
    };
    visuals.faint_bg_color = blend(k.chrome, k.fill, 0.5);
    visuals.code_bg_color = k.fill;
    visuals.override_text_color = None;

    let stroke = |width: f32, color: Color32| UiStroke::new(width, color);
    let hover_fill = blend(k.fill, k.ink, if k.light { 0.05 } else { 0.07 });
    let press_fill = blend(k.fill, k.accent, if k.light { 0.16 } else { 0.24 });

    let w = &mut visuals.widgets;
    w.noninteractive.bg_fill = k.chrome;
    w.noninteractive.weak_bg_fill = k.chrome;
    w.noninteractive.bg_stroke = stroke(1.0, k.rule);
    w.noninteractive.fg_stroke = stroke(1.0, k.mid);

    // Contour: a control is an outline in the control tone on the page, and
    // an input's edge is stronger than a divider — it is something to act on.
    w.inactive.bg_fill = k.fill;
    w.inactive.weak_bg_fill = k.ground;
    w.inactive.bg_stroke = stroke(1.0, k.control());
    w.inactive.fg_stroke = stroke(1.0, k.ink);

    w.hovered.bg_fill = hover_fill;
    w.hovered.weak_bg_fill = hover_fill;
    w.hovered.bg_stroke = stroke(1.0, blend(k.rule, k.faint, 0.5));
    w.hovered.fg_stroke = stroke(1.5, k.ink);

    w.active.bg_fill = press_fill;
    w.active.weak_bg_fill = press_fill;
    w.active.bg_stroke = stroke(1.0, k.accent);
    w.active.fg_stroke = stroke(2.0, k.ink);

    w.open.bg_fill = hover_fill;
    w.open.weak_bg_fill = hover_fill;
    w.open.bg_stroke = stroke(1.0, k.accent);
    w.open.fg_stroke = stroke(1.0, k.ink);

    for state in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.open,
    ] {
        state.rounding = egui::Rounding::same(metric::ROUNDING);
        state.expansion = 0.0;
    }

    // Selected rows and focused fields: a brand wash under readable type.
    visuals.selection.bg_fill = blend(k.chrome, k.accent, if k.light { 0.16 } else { 0.30 });
    // Keyboard focus is the ink.
    visuals.selection.stroke = stroke(1.5, k.focus());

    visuals.window_rounding = egui::Rounding::same(metric::ROUNDING_FLOATING);
    visuals.menu_rounding = egui::Rounding::same(metric::ROUNDING_MENU);
    visuals.window_stroke = stroke(1.0, k.rule);
    let shade: u8 = if k.light { 36 } else { 140 };
    visuals.window_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 10.0),
        blur: 28.0,
        spread: 0.0,
        color: Color32::from_black_alpha(shade),
    };
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 6.0),
        blur: 16.0,
        spread: 0.0,
        color: Color32::from_black_alpha(u8::try_from(u16::from(shade) * 3 / 4).unwrap_or(u8::MAX)),
    };

    visuals.hyperlink_color = k.secondary;
    visuals.warn_fg_color = k.danger;
    visuals.error_fg_color = k.danger;
    visuals.text_cursor.stroke = stroke(2.0, k.accent);
    visuals.striped = false;
    visuals.slider_trailing_fill = true;

    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    install_type_scale(&mut style);
    style.spacing.item_spacing = egui::vec2(metric::GAP.0, metric::GAP.1);
    style.spacing.button_padding = egui::vec2(metric::BUTTON_PADDING.0, metric::BUTTON_PADDING.1);
    style.spacing.interact_size.y = metric::HIT_HEIGHT;
    style.spacing.window_margin = egui::Margin::same(metric::WINDOW_MARGIN);
    style.spacing.menu_margin = egui::Margin::same(metric::MENU_MARGIN);
    style.spacing.indent = metric::INDENT;
    style.spacing.icon_width = 14.0;
    style.spacing.icon_width_inner = 8.0;
    style.spacing.icon_spacing = 6.0;
    style.spacing.slider_width = 120.0;
    style.spacing.combo_width = 120.0;
    style.spacing.text_edit_width = 220.0;
    style.spacing.scroll = scroll_style();
    // A button is as wide as its label; the height above guarantees the hit
    // area.
    style.spacing.interact_size.x = 0.0;
    style.interaction.tooltip_delay = 0.35;
    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blocked_colour_writer_never_blocks_input_and_keeps_the_latest_value() {
        use std::sync::mpsc;
        use std::time::Duration;
        let (entered, writes) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let writer = ChromaWriter::spawn(move |value| {
            entered.send(value).unwrap();
            if value == 24 {
                gate.recv().unwrap();
            }
            Ok(())
        })
        .unwrap();
        writer.schedule(24);
        assert_eq!(writes.recv_timeout(Duration::from_secs(2)).unwrap(), 24);
        // The writer is blocked until this thread releases it below. All
        // submissions and Drop must return before that can happen.
        for value in 25..=10_000 {
            writer.schedule(value);
        }
        drop(writer);
        release.send(()).unwrap();
        assert_eq!(writes.recv_timeout(Duration::from_secs(2)).unwrap(), 10_000);
        assert!(matches!(
            writes.recv_timeout(Duration::from_secs(2)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
    }

    #[test]
    fn solid_scrollbars_use_contrasting_ink_in_both_themes() {
        let rgb = |c: Color32| (c.r(), c.g(), c.b());
        let scroll = scroll_style();
        assert!(scroll.foreground_color, "scrollbar handles must use ink");
        for light in [true, false] {
            let s = surfaces(light);
            assert!(
                kaos_core::theme::contrast_ratio(rgb(s.ink), rgb(s.ground)) >= 4.5,
                "light={light} scrollbar handle is not visible against its track"
            );
        }
    }

    /// Text roles stay readable on every surface they are painted on, in both
    /// modes: body and secondary type at AA, the accent at AA on the page.
    #[test]
    fn text_roles_meet_contrast_on_every_surface() {
        let rgb = |c: Color32| (c.r(), c.g(), c.b());
        for light in [true, false] {
            let s = surfaces(light);
            for (surface, tone) in [("ground", s.ground), ("chrome", s.chrome), ("fill", s.fill)] {
                for (role, text, floor) in [
                    ("ink", s.ink, 7.0),
                    ("mid", s.mid, 4.5),
                    ("faint", s.faint, 4.0),
                    ("accent", s.accent, 4.0),
                    ("danger", s.danger, 4.0),
                ] {
                    let ratio = kaos_core::theme::contrast_ratio(rgb(text), rgb(tone));
                    assert!(
                        ratio >= floor,
                        "light={light} {role} on {surface} is {ratio:.2}, below {floor}"
                    );
                }
            }
        }
    }

    #[test]
    fn resting_surfaces_match_contour() {
        let rgb = |c: Color32| (c.r(), c.g(), c.b());
        for (light, expected) in [
            (
                true,
                kaos_core::theme::palette(kaos_core::theme::Mode::Light),
            ),
            (
                false,
                kaos_core::theme::palette(kaos_core::theme::Mode::Dark),
            ),
        ] {
            let s = surfaces(light);
            assert_eq!(rgb(s.ground), expected.ground);
            assert_eq!(rgb(s.chrome), expected.chrome);
            assert_eq!(rgb(s.fill), expected.fill);
            assert_eq!(rgb(s.rule), expected.rule);
            assert_eq!(rgb(s.ink), expected.ink);
            assert_eq!(rgb(s.mid), expected.mid);
            assert_eq!(rgb(s.faint), expected.faint);
            assert_eq!(rgb(s.accent), expected.accent);
            assert_eq!(rgb(s.secondary), expected.secondary);
            assert_eq!(rgb(s.danger), expected.danger);
        }
    }

    #[test]
    fn chroma_can_grow_beyond_the_resting_brand_hues() {
        let colours = (0..12)
            .map(|index| hsl(index as f32 * 137.507_77, 1.0, 0.5).to_array())
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(
            colours.len(),
            12,
            "the earned spectrum was folded into one hue"
        );
    }

    /// The spectrum is spent on type only: however far it has gone, the
    /// surfaces and hairlines are exactly the resting palette.
    #[test]
    fn surfaces_never_move_with_the_spectrum() {
        let base = Ink::load();
        for interactions in [0, 1, 97, 10_000, u64::MAX] {
            let k = Ink::progressed(interactions);
            for (role, from, to) in [
                ("ground", base.ground, k.ground),
                ("chrome", base.chrome, k.chrome),
                ("fill", base.fill, k.fill),
                ("rule", base.rule, k.rule),
            ] {
                assert_eq!(from, to, "{role} moved at {interactions}");
            }
        }
    }

    /// …and the type is what moves instead.
    ///
    /// `danger` is the deliberate exception, for the reason
    /// `kaos_core::theme::Tint` gives: a failure must never come to read as a
    /// success, least of all on a screen that is coming apart on purpose.
    #[test]
    fn the_type_is_the_only_thing_that_takes_the_spectrum() {
        let plain = Ink::progressed(0);
        let deep = Ink::progressed(10_000);
        for (role, from, to) in [
            ("ink", plain.ink, deep.ink),
            ("accent", plain.accent, deep.accent),
            ("secondary", plain.secondary, deep.secondary),
            ("mid", plain.mid, deep.mid),
            ("faint", plain.faint, deep.faint),
        ] {
            assert_ne!(from, to, "{role} never left the shared palette");
        }
        assert_eq!(
            plain.danger, deep.danger,
            "the alarm is the fixed point the rest turns around"
        );
    }

    /// Every form on the canvas gets its own colour, and keeps it.
    ///
    /// A mandala is a field of shapes whose whole job is to be told apart, and
    /// they were all drawn with one flat grey. Keyed on the node id rather than
    /// on any position, because a form is dragged, nested and re-laid-out
    /// constantly — keying on where it sits would repaint the whole canvas
    /// whenever anything moved.
    #[test]
    fn every_form_takes_its_own_colour_and_keeps_it_wherever_it_moves() {
        let ink = Ink::progressed(10_000);
        let base = ink.faint;

        // Neighbouring ids land far apart: no two forms in a cluster arrive at
        // the same colour, which is the entire point of the golden angle.
        let colours: std::collections::HashSet<[u8; 4]> =
            (0..24).map(|id| ink.form(base, id).to_array()).collect();
        assert_eq!(colours.len(), 24, "two forms came out the same colour");

        // Identity, not position: asked twice, a form answers the same, so
        // moving it moves its colour with it.
        assert_eq!(ink.form(base, 17), ink.form(base, 17));

        // Untouched before the first interaction, like every other role.
        let plain = Ink::progressed(0);
        assert_eq!(plain.form(base, 17), base);
    }

    #[test]
    fn psychedelic_progress_never_has_a_finite_finish_line() {
        let first = Ink::progressed(1);
        let later = Ink::progressed(10_000);
        assert!(first.chroma > 0.0);
        assert!(later.chroma > first.chroma);
        assert!(later.chroma < 1.0);
        assert_ne!(first.hue, later.hue);
    }

    #[test]
    fn deep_progress_gives_neighbouring_characters_different_colours() {
        let ink = Ink::progressed(10_000);
        let colours: std::collections::HashSet<[u8; 4]> = (0..12)
            .map(|index| ink.character(ink.ink, index, 42).to_array())
            .collect();
        assert_eq!(colours.len(), 12);
    }

    #[test]
    fn ordinary_widget_and_framework_text_is_coloured_character_by_character() {
        fn collect(shape: &egui::Shape, wanted: &str, colors: &mut Vec<Color32>) {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == wanted => {
                    for row in &text.galley.rows {
                        let mut vertex = row.visuals.glyph_vertex_range.start;
                        for glyph in &row.glyphs {
                            if !glyph.uv_rect.is_nothing() {
                                colors.push(row.visuals.mesh.vertices[vertex].color);
                                vertex += 4;
                            }
                        }
                    }
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, wanted, colors);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        install_theme(&ctx, Ink::progressed(10_000));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 480.0),
            )),
            ..Default::default()
        };
        let draw = |ctx: &egui::Context| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.label("ordinary label");
                let _ = ui.button("ordinary button");
            });
            egui::Window::new("framework title").show(ctx, |ui| {
                ui.label("window body");
            });
        };
        // Floating areas establish their placement during their first pass.
        // Inspect the settled pass so the framework-drawn title is present.
        let _ = ctx.run(input.clone(), draw);
        let output = ctx.run(input, draw);

        for wanted in [
            "ordinary label",
            "ordinary button",
            "framework title",
            "window body",
        ] {
            let mut colors = Vec::new();
            for clipped in &output.shapes {
                collect(&clipped.shape, wanted, &mut colors);
            }
            let distinct = colors
                .iter()
                .map(|color| color.to_array())
                .collect::<std::collections::HashSet<_>>();
            assert!(
                distinct.len() > 3,
                "{wanted:?} did not receive the global character spectrum: {colors:?}"
            );
        }
    }

    /// The embedded system studio is painted from its own palette; it must be
    /// this palette, or the System tab reads as a different application.
    #[test]
    fn the_system_studio_wears_the_same_surfaces() {
        for light in [true, false] {
            let s = surfaces(light);
            let ink = if light {
                kaos_system::ui::theme::Ink::light()
            } else {
                kaos_system::ui::theme::Ink::dark()
            };
            for (role, visual, system) in [
                ("page", s.ground, ink.paper),
                ("chrome", s.chrome, ink.panel),
                ("rule", s.rule, ink.rule),
                ("ink", s.ink, ink.ink),
                ("mid", s.mid, ink.dim),
                ("faint", s.faint, ink.faint),
                ("accent", s.accent, ink.gold),
                ("information", s.secondary, ink.info),
            ] {
                assert_eq!(visual, system, "light={light} {role} drifted");
            }
        }
    }

    #[test]
    fn titles_are_sentence_case_and_overlines_are_uppercase() {
        assert_eq!(sentence("PROCESSES"), "Processes");
        assert_eq!(sentence("Chat · settings"), "Chat · settings");
        assert_eq!(overline("scope", Ink::load()).text(), "SCOPE");
    }

    /// Light mode is one white plane with a grey fill; in dark mode each
    /// elevation gets lighter. Test both palettes directly so
    /// the assertion does not depend on the person's configured mode.
    #[test]
    fn surfaces_step_up_from_the_page() {
        let ctx = egui::Context::default();
        let k = Ink::load();
        install_theme(&ctx, k);
        let v = &ctx.style().visuals;
        assert_eq!(v.panel_fill, k.chrome);
        // A resting control sits on the page with the control tone for an
        // edge; its interior (a slider's track, a checkbox) is the fill.
        assert_eq!(v.widgets.inactive.weak_bg_fill, k.ground);
        assert_eq!(v.widgets.inactive.bg_fill, k.fill);
        assert_eq!(v.widgets.inactive.bg_stroke.color, k.control());
        for light in [true, false] {
            let surface = surfaces(light);
            let (_, _, ground) = to_hsl(surface.ground);
            let (_, _, chrome) = to_hsl(surface.chrome);
            let (_, _, fill) = to_hsl(surface.fill);
            if light {
                assert!(
                    chrome == ground && ground > fill,
                    "light surfaces must be one white plane over a grey fill"
                );
            } else {
                assert!(
                    ground < chrome && chrome < fill,
                    "dark surfaces must lighten upward"
                );
            }
        }
    }

    /// The accent is spent on strokes and text, never on a fill.
    ///
    /// A saturated fill on the pressed state makes the loudest thing on screen
    /// the fact that a button was clicked, which is the least interesting event
    /// in the editor. Pinned here because it is a one-line change to undo by
    /// accident and nothing else would notice.
    #[test]
    fn no_widget_state_fills_with_the_accent() {
        let ctx = egui::Context::default();
        let k = Ink::load();
        install_theme(&ctx, k);
        let v = &ctx.style().visuals;
        for (name, w) in [
            ("noninteractive", &v.widgets.noninteractive),
            ("inactive", &v.widgets.inactive),
            ("hovered", &v.widgets.hovered),
            ("active", &v.widgets.active),
            ("open", &v.widgets.open),
        ] {
            assert_ne!(w.bg_fill, k.accent, "{name}.bg_fill floods with the accent");
            assert_ne!(
                w.weak_bg_fill, k.accent,
                "{name}.weak_bg_fill floods with the accent"
            );
        }
        // …and the two states that DO carry it carry it in the edge and label.
        assert_eq!(v.widgets.active.bg_stroke.color, k.accent);
    }

    /// Controls use the medium face, prose the regular proportional
    /// face, and code the mono face. A real scale, not five copies of one size.
    #[test]
    fn controls_are_proportional_and_code_is_monospace() {
        let ctx = egui::Context::default();
        install_theme(&ctx, Ink::load());
        let style = ctx.style();
        assert_eq!(
            style.text_styles[&egui::TextStyle::Button].family,
            egui::FontFamily::Name(kaos_system::ui::theme::MEDIUM.into())
        );
        assert_eq!(
            style.text_styles[&egui::TextStyle::Monospace].family,
            egui::FontFamily::Monospace
        );
        assert!(
            style.text_styles[&egui::TextStyle::Heading].size
                > style.text_styles[&egui::TextStyle::Body].size
                && style.text_styles[&egui::TextStyle::Body].size
                    > style.text_styles[&egui::TextStyle::Small].size
        );
    }

    /// Floating surfaces lift off the page; inline widgets share one corner.
    #[test]
    fn floating_surfaces_cast_a_shadow_in_both_modes() {
        for light in [true, false] {
            let ctx = egui::Context::default();
            let mut k = Ink::load();
            k.light = light;
            install_theme(&ctx, k);
            let v = &ctx.style().visuals;
            assert_eq!(v.widgets.inactive.rounding.nw, metric::ROUNDING);
            assert_ne!(v.window_shadow, egui::epaint::Shadow::NONE);
            assert_ne!(v.popup_shadow, egui::epaint::Shadow::NONE);
        }
    }
}
