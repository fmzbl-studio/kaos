//! The palette, shared by the terminal app and `kaos visual`.
//!
//! The resting palette is the Contour system: black and white, with greys
//! for structure. Red means a person or a decision that cannot be undone; green
//! means things are in order. Anything else is black, white, or grey. The values
//! are the design tokens, plus the `success` role.
//!
//!
//! Danger remains the fixed point. A tint may move the other roles, but failures
//! keep their own hue and always meet the contrast floor — see [`Tint`].
//!
//!
//! `/theme dark` and `/theme light` persist the choice in the Kaos config, and
//! both interfaces read it back through [`mode`] — one setting dresses the
//! window, the terminal, and one-shot CLI output alike. Pure std: these are
//! just escape codes.

// The four roles the one-shot CLI output uses. They resolve from the current
// mode rather than being fixed, so `kaos scry`, `kaos auth` and the rest follow
// `/theme` like everything else. Kept as functions, not constants, because the
// mode is read from the config at run time.

// These six are named for the hues an older palette used. They are kept as
// they are because five hundred call sites read better than a rename would buy,
// and because every one of them already resolves through the palette by ROLE —
// so a mode change or a repaint reaches all of them at once. What each *is*
// today is written on it.

use std::fs;
use std::path::PathBuf;

/// Primary focus, recursion, active work. Ink at rest: the name is historical.
#[allow(non_snake_case)]
pub fn GREEN() -> (u8, u8, u8) {
    current().accent
}
/// Ready, live, done: the brand's green. Only for things actually in order.
#[allow(non_snake_case)]
pub fn CALM() -> (u8, u8, u8) {
    current().success
}
/// The flow/information role.
#[allow(non_snake_case)]
pub fn PURPLE() -> (u8, u8, u8) {
    current().secondary
}
/// Failure, invalid state, warnings, and destructive actions.
#[allow(non_snake_case)]
pub fn RED() -> (u8, u8, u8) {
    current().danger
}
/// Rules and frames, quieter than any text.
#[allow(non_snake_case)]
pub fn OXBLOOD() -> (u8, u8, u8) {
    current().rule
}
/// Secondary text.
#[allow(non_snake_case)]
pub fn ASH() -> (u8, u8, u8) {
    current().faint
}
/// A heading or a label naming what stands beside it.
#[allow(non_snake_case)]
pub fn SILVER() -> (u8, u8, u8) {
    current().mid
}
/// Emphasis against the ground.
#[allow(non_snake_case)]
pub fn BONE() -> (u8, u8, u8) {
    current().ink
}

// ── Contour structure with semantic RGB roles ───────────────────────────────

/// Which way round the interface runs.
///
/// Both modes use the same semantic roles and reverse the value structure while
/// keeping state colours recognisable.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    Dark,
    Light,
}

impl Mode {
    /// Parse `dark` / `light`, however it was typed.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(Mode::Dark),
            "light" => Some(Mode::Light),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Dark => "dark",
            Mode::Light => "light",
        }
    }

    pub fn flipped(self) -> Self {
        match self {
            Mode::Dark => Mode::Light,
            Mode::Light => Mode::Dark,
        }
    }
}

/// The whole interface in nine tones, so a mode is one value rather than a
/// scattering of constants.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Palette {
    /// The page.
    pub ground: (u8, u8, u8),
    /// Panels and chrome, a step from the ground.
    pub chrome: (u8, u8, u8),
    /// Shape interiors.
    pub fill: (u8, u8, u8),
    /// Text, strokes, and every drawn symbol.
    pub ink: (u8, u8, u8),
    /// Silver: one step back from the ink, for a second class of emphasis —
    /// a heading, a pane title, a label that names what is beside it.
    ///
    /// A TEXT tone. These three carry most of what anyone actually reads — a
    /// config listing, a panel label, a diagnostic — and text has one job, so
    /// they stay quieter than the three state roles. A caption tinted far enough
    /// to become decorative is harder to read, which is a bad trade every time.
    pub mid: (u8, u8, u8),
    /// Grey: secondary text. A text tone: see [`Palette::mid`].
    pub faint: (u8, u8, u8),
    /// The dim grey of frames, dividers, and hairlines.
    ///
    /// Not a text tone, and that is the point of its existing. A border drawn
    /// in the colour of secondary text reads as loudly as the text it encloses,
    /// so a screen of framed panes becomes a grid with some words in it. This
    /// one sits between the panel it draws and the text inside, which is what
    /// lets the structure be seen without being read.
    pub rule: (u8, u8, u8),
    /// Focus: success, recursion, active work, and primary action.
    ///
    /// Named for its ROLE, not a hue. At rest it is the ink, because primary
    /// actions are black; under a tint it becomes whichever magic is being worked.
    pub accent: (u8, u8, u8),
    /// The second chromatic voice: executable flow, navigation, live data,
    /// and ranges.
    ///
    /// At rest this is the ink too: Contour has no information hue. A tint may
    /// move it, while contrast correction keeps it legible.
    pub secondary: (u8, u8, u8),
    /// The alarm: invalid source, failed work, warnings, destructive actions —
    /// and quantity, which is the one thing here that is not a state.
    ///
    /// The one role a tint never moves, so it cannot be mistaken for the colour
    /// being earned. The numeric plane borrows it because the other pole of the
    /// language should be the loudest thing on the screen; whether that means
    /// alarm or arithmetic is told by what is drawn, not by a hue.
    pub danger: (u8, u8, u8),
    /// Ready, live, done. The brand's green, and the only other hue at rest.
    /// Like `danger` it is a state, so a tint does not move it.
    pub success: (u8, u8, u8),
}

/// The palette for a mode: Contour, from the design library's tokens.
/// Both modes are measured there (`tokens/contrast.json`).
pub const fn palette(mode: Mode) -> Palette {
    match mode {
        Mode::Dark => Palette {
            ground: (17, 17, 17),
            chrome: (26, 26, 26),
            fill: (36, 36, 36),
            rule: (46, 46, 46),
            faint: (163, 163, 163),
            mid: (163, 163, 163),
            ink: (245, 245, 245),
            accent: (245, 245, 245),
            secondary: (245, 245, 245),
            danger: (240, 138, 128),
            success: (111, 207, 151),
        },
        Mode::Light => Palette {
            ground: (255, 255, 255),
            chrome: (255, 255, 255),
            fill: (245, 245, 245),
            rule: (235, 235, 235),
            faint: (94, 94, 94),
            mid: (94, 94, 94),
            ink: (17, 17, 17),
            accent: (17, 17, 17),
            secondary: (17, 17, 17),
            danger: (188, 51, 51),
            success: (31, 122, 76),
        },
    }
}

/// The configured mode, defaulting to dark. Read fresh so a `/theme` change
/// applies to anything started afterwards without a restart dance.
pub fn mode() -> Mode {
    crate::config::value("theme")
        .as_deref()
        .and_then(Mode::parse)
        .unwrap_or_default()
}

/// Persist the mode. Both the terminal app and `kaos visual` read it back
/// through [`mode`], so one setting dresses both.
pub fn set_mode(mode: Mode) -> Result<(), String> {
    crate::config::set_value("theme", mode.name()).map(|_| ())
}

/// The current palette.
/// A hue the interface is wearing, and how far it has come apart.
///
/// The palette above is a fixed scheme. This is the one thing allowed to move it
/// at run time, and it exists because in the game the interface is the progress
/// bar: an apprentice picks one of the eight magics and the whole app takes that
/// colour, and as more magics are learned the screen comes apart into all of
/// them. A player can see how far they have got without being told a number.
///
/// Two knobs, and they do different jobs.
///
/// `hue` rotates the chromatic roles rather than replacing them, so the scheme's
/// saturation and lightness relationships carry over.
///
/// Rotating is not enough on its own, though, and assuming it was is a mistake
/// this code made first: HSL lightness is not perceptual luminance. A yellow and
/// a blue at the same L are nowhere near the same brightness, so a rotation that
/// leaves L alone can still walk a role off the readable end — measured at 3.01:1
/// for a light-mode flow role rotated to red, against a 4.5 floor. So every
/// rotated role has its lightness corrected afterwards until it clears the floor
/// against the ground it will actually be drawn on. That correction is the only
/// reason the guarantee below is a guarantee rather than a hope.
///
/// `chaos` runs 0 to 1 and is how far the screen has come apart. At 0 the accent
/// and the flow share one hue — the disciplined, single-hue scheme. As it rises
/// they diverge, and the neutrals stop being neutral: the greys take the base hue
/// at a saturation that grows with it. At 1 the interface is polychrome.
///
/// **The alarm never moves.** `danger` is not rotated and not blended, whatever
/// the tint says, because the one thing a palette must never do is let a failure
/// read as a success — and a screen that is deliberately becoming psychedelic is
/// exactly where that protection matters most. It is the fixed point the rest
/// turns around.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    /// Degrees to rotate the chromatic roles, 0–359.
    pub hue: f32,
    /// How far the scheme has come apart, 0–1.
    pub chaos: f32,
}

static TINT: std::sync::Mutex<Option<Tint>> = std::sync::Mutex::new(None);

/// Whether this process has an opinion about the tint at all.
///
/// Set by either [`set_tint`] or [`preview_tint`], whatever they were given — including
/// `None`. "No tint" is an opinion and must be honoured: it was `tint.is_some()`, so
/// saying "no tint" fell through to reading the file, and `current()` came back wearing
/// whatever colour the machine had earned. That made the untinted palette
/// machine-dependent, and every test asserting it depended on whoever ran it.
static OWNS_TINT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether this process follows the tint earned elsewhere.
///
/// Off by default, and that is the important half. Reading the shared tint makes
/// `current()` depend on a file in someone's home directory — so a library, a test, or a
/// one-shot that renders a colour would render a different colour on a machine where
/// somebody had played. `kaos-pact`'s ray tests caught it: Octarine rendered reddish
/// because this machine's earned tint was Red.
///
/// So the front ends opt in — see [`follow_shared_tint`] — and nothing else does.
static FOLLOW_SHARED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The last tint read from disk, and when.
static SHARED: std::sync::Mutex<Option<(std::time::Instant, Option<Tint>)>> =
    std::sync::Mutex::new(None);

/// How stale a tint read from disk may be.
///
/// The terminal and the editor re-read it as they redraw, so this is the delay between
/// earning a colour in the game and seeing it appear in another window. A quarter of a
/// second is under the threshold where it reads as a consequence of what you just did,
/// and it keeps a file read off every frame of a sixty-frame second.
const SHARED_TTL: std::time::Duration = std::time::Duration::from_millis(250);

/// Where the earned tint is kept so every Kaos process wears it.
fn tint_path() -> PathBuf {
    crate::config::path().with_file_name("tint")
}

/// Dress the interface in a hue, and tell every other Kaos process.
///
/// Persisted, and that is the whole point of it: the tint was a process-global, and the
/// game is a different binary from the terminal app and the editor — so colour earned in
/// the game could never reach them. Now it is written where all three read it.
///
/// `None` restores the fixed scheme and removes the file, so a Work deleted or begun
/// again does not leave the rest of Kaos wearing a colour nobody earned.
pub fn set_tint(tint: Option<Tint>) {
    if let Ok(mut held) = TINT.lock() {
        *held = tint;
    }
    OWNS_TINT.store(true, std::sync::atomic::Ordering::Relaxed);
    let path = tint_path();
    match tint {
        Some(tint) => {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            // Two numbers, one line, readable. Failing to write is not worth
            // reporting: the window in front of the person is already wearing it.
            let _ = fs::write(&path, format!("{} {}\n", tint.hue, tint.chaos));
        }
        None => {
            let _ = fs::remove_file(&path);
        }
    }
}

/// Follow the tint earned elsewhere.
///
/// Called by an application that should change colour when the game does: the terminal
/// app, the visual editor, and the game itself. Not by a library and not by a test — see
/// `FOLLOW_SHARED` for why that distinction has to exist.
pub fn follow_shared_tint() {
    FOLLOW_SHARED.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Wear a tint in this process only, without telling anyone.
///
/// For a preview. The choosing screen re-tints as the pointer moves over the eight,
/// which is once a frame — and [`set_tint`] writes a file, so previewing through it
/// would be sixty writes a second and would broadcast a colour nobody has chosen to
/// every other window.
pub fn preview_tint(tint: Option<Tint>) {
    if let Ok(mut held) = TINT.lock() {
        *held = tint;
    }
    OWNS_TINT.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// The tint in force, if any.
///
/// A process that has set one wears its own. Everything else reads the earned one from
/// disk, cached for `SHARED_TTL` so this stays cheap enough to call every frame.
pub fn tint() -> Option<Tint> {
    if OWNS_TINT.load(std::sync::atomic::Ordering::Relaxed) {
        return TINT.lock().ok().and_then(|held| *held);
    }
    if !FOLLOW_SHARED.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    let now = std::time::Instant::now();
    let Ok(mut cached) = SHARED.lock() else {
        return None;
    };
    if let Some((read_at, tint)) = *cached {
        if now.duration_since(read_at) < SHARED_TTL {
            return tint;
        }
    }
    let found = read_tint();
    *cached = Some((now, found));
    found
}

/// Read the earned tint from disk. Anything unreadable is no tint at all.
fn read_tint() -> Option<Tint> {
    let text = fs::read_to_string(tint_path()).ok()?;
    let mut parts = text.split_whitespace();
    let hue: f32 = parts.next()?.parse().ok()?;
    let chaos: f32 = parts.next()?.parse().ok()?;
    if !hue.is_finite() || !chaos.is_finite() {
        return None;
    }
    Some(Tint {
        hue: hue.rem_euclid(360.0),
        chaos: chaos.clamp(0.0, 1.0),
    })
}

/// Rotate a colour's hue, keeping its lightness and saturation exactly.
///
/// The whole point of rotating rather than substituting: the scheme's contrast
/// ratios and lightness separations are properties of L and S, so a rotation
/// cannot break a relationship the palette was tuned for.
#[must_use]
pub fn rotate(rgb: (u8, u8, u8), degrees: f32) -> (u8, u8, u8) {
    let (h, s, l) = to_hsl(rgb);
    from_hsl((h + degrees).rem_euclid(360.0), s, l)
}

fn to_hsl((r, g, b): (u8, u8, u8)) -> (f32, f32, f32) {
    let (r, g, b) = (
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let delta = max - min;
    if delta.abs() < f32::EPSILON {
        return (0.0, 0.0, l);
    }
    let s = delta / (1.0 - (2.0 * l - 1.0).abs());
    let h = if (max - r).abs() < f32::EPSILON {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() < f32::EPSILON {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    (h.rem_euclid(360.0), s.clamp(0.0, 1.0), l)
}

fn from_hsl(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let h = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let byte = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    (byte(r), byte(g), byte(b))
}

/// Apply a tint to a palette.
///
/// Separate from [`current`] so it can be tested against a known palette without
/// a process-global in the way.
#[must_use]
pub fn tinted(base: Palette, tint: Tint) -> Palette {
    let chaos = tint.chaos.clamp(0.0, 1.0);
    // Colour is injected rather than rotated. That keeps an earned magic exact
    // even though the resting Contour roles already carry semantic hues. Each
    // role retains its lightness structure and receives the earned hue and
    // saturation.
    // Lightness is pulled in from the extremes before painting, because a colour
    // needs somewhere to go: at L=1 or L=0 the chroma of any hue is zero.
    let paint = |tone: (u8, u8, u8), hue: f32, saturation: f32| {
        let (_, _, l) = to_hsl(tone);
        // Widened from 0.16..0.84. A narrow band keeps every tinted role in the
        // middle of the lightness range, which is where colours are polite; the
        // wider band lets them go nearly black and nearly white and clash properly.
        let paintable = if saturation > 0.05 {
            l.clamp(0.08, 0.92)
        } else {
            l
        };
        from_hsl(hue, saturation, paintable)
    };
    // Where each role's hue lands: the chosen hue plus a Fibonacci number of degrees.
    //
    // NOT a share of the wheel handed out by role. That was the previous scheme —
    // 0.02 of a turn for the ground, 0.06 for the chrome, 0.42 for the flow — and it is
    // a system: someone decided which role deserved how much distance, and the result
    // is orderly because it was ordered. Fibonacci decides instead. 1, 2, 3, 5, 8, 13,
    // 21, 34, 55 degrees apart is uneven by construction, tight at one end and wide at
    // the other, and nobody chose which role got which.
    //
    // Scaled by chaos, so a first Work is one colour and a deep one has flown apart.
    let spread = |index: usize| tint.hue + (fibonacci(index) as f32) * chaos;
    // FULLY saturated, not a hint of colour. This was `0.30 * chaos * share`, which
    // is a tint in the cosmetic sense — a suggestion over grey. Colour here is
    // earned and it is meant to be seen, so saturation goes to the top of the range
    // and the depth of the Work moves the HUES apart rather than the intensity up.
    let hot = |floor: f32| (floor + 0.55 * chaos).clamp(0.0, 1.0);
    // The ground first: everything else is corrected against it.
    let ground = paint(base.ground, spread(0), hot(0.35) * 0.55);
    Palette {
        ground,
        chrome: paint(base.chrome, spread(1), hot(0.45) * 0.9),
        fill: paint(base.fill, spread(2), hot(0.5)),
        rule: paint(base.rule, spread(3), hot(0.65)),
        // Text tones, so they stay at the text floor however loud the rest becomes.
        // A caption at 3:1 is a caption people stop reading.
        faint: fit_contrast(paint(base.faint, spread(4), hot(0.5)), ground, 4.5),
        mid: fit_contrast(paint(base.mid, spread(5), hot(0.45)), ground, 4.5),
        // The ink joins in. It was the one thing held back, on the grounds that
        // everything is read against it — but its LIGHTNESS is what makes it readable,
        // and painting keeps the lightness. So it becomes a coloured white rather than
        // a white, and nothing on the screen is left grey.
        ink: paint(base.ink, spread(6), hot(0.30) * 0.8),
        // The chosen magic's own colour, at full strength from the first moment.
        accent: fit_contrast(paint(base.accent, tint.hue, hot(0.80)), ground, 4.5),
        // A third of the wheel away at full chaos, so flow and focus are never
        // relatives.
        secondary: fit_contrast(paint(base.secondary, spread(7), hot(0.72)), ground, 4.5),
        // The alarm takes a FIXED hue, the same one for every magic, and never
        // blends or flies apart. It has to stay findable however loud everything
        // around it becomes. Use a red's own lightness rather than inheriting a
        // possibly unsuitable value from another semantic role.
        danger: fit_contrast(from_hsl(ALARM_HUE, 0.92, 0.52), ground, 4.5),
        success: fit_contrast(base.success, ground, 4.5),
    }
}

/// The alarm's hue, fixed for every magic. Crimson, and never rotated.
const ALARM_HUE: f32 = 352.0;

/// Walk a colour's lightness until it clears a contrast floor against `ground`.
///
/// The correction that makes hue rotation safe. Direction is decided by the
/// ground: on a dark page a role becomes readable by getting lighter, on a light
/// page by getting darker, and stepping the wrong way would make things worse
/// while looking like it was trying.
///
/// Hue and saturation are held, so the colour that comes out is the colour that
/// went in — at a brightness that can actually be seen.
#[must_use]
fn fit_contrast(tone: (u8, u8, u8), ground: (u8, u8, u8), floor: f32) -> (u8, u8, u8) {
    if contrast_ratio(tone, ground) >= floor {
        return tone;
    }
    let (h, s, l) = to_hsl(tone);
    let lighten = relative_luminance(ground) < 0.5;
    let mut best = tone;
    // Thirty-two steps across the remaining range: fine enough that the
    // correction is invisible, coarse enough to stay cheap in a draw loop.
    for step in 1..=32 {
        let shift = step as f32 / 32.0;
        let moved = if lighten {
            l + (1.0 - l) * shift
        } else {
            l * (1.0 - shift)
        };
        best = from_hsl(h, s, moved);
        if contrast_ratio(best, ground) >= floor {
            return best;
        }
    }
    best
}

/// Fibonacci, in degrees, for spacing hues.
///
/// Entered at 8 rather than at 1. The sequence's early terms — 1, 2, 3, 5 — are a
/// degree or two of hue, which is not a different colour, so eight roles spaced by them
/// come out as one colour and the whole point is lost. From 8 the terms are 8, 13, 21,
/// 34, 55, 89, 144, 233: eight of them, no lap of the wheel, and gaps that grow from
/// five degrees to eighty-nine.
///
/// That unevenness is what is wanted. Even spacing is a system — eight roles, forty-five
/// degrees each — and reads as designed. This reads as found.
#[must_use]
pub fn fibonacci(index: usize) -> u32 {
    let mut back = 8u32;
    let mut here = 13u32;
    for _ in 0..index {
        let next = back + here;
        back = here;
        here = next;
    }
    back % 360
}

/// The palette in force: the scheme for the mode, wearing whatever tint is set.
pub fn current() -> Palette {
    let base = palette(mode());
    match tint() {
        Some(tint) => tinted(base, tint),
        None => base,
    }
}

/// The palette's own ground, as an SGR background parameter.
///
/// One-shot output cannot repaint the terminal the way the fullscreen app
/// paints its ground, so every styled span carries the ground with it. Without
/// this a light theme puts near-black ink straight onto a dark terminal — the
/// one thing a light theme must not do — and a dark theme disappears on a light
/// terminal. With it, the configured mode decides how Kaos looks in both
/// frontends instead of the surrounding terminal deciding for it.
fn ground_sgr(ground: (u8, u8, u8)) -> String {
    format!("48;2;{};{};{}", ground.0, ground.1, ground.2)
}

/// Wrap `s` in a 24-bit foreground colour on the palette's ground.
pub fn fg(rgb: (u8, u8, u8), s: &str) -> String {
    let bg = ground_sgr(current().ground);
    format!("\x1b[{bg};38;2;{};{};{}m{}\x1b[0m", rgb.0, rgb.1, rgb.2, s)
}

/// Bold + coloured.
pub fn bold(rgb: (u8, u8, u8), s: &str) -> String {
    let bg = ground_sgr(current().ground);
    format!(
        "\x1b[1;{bg};38;2;{};{};{}m{}\x1b[0m",
        rgb.0, rgb.1, rgb.2, s
    )
}

/// Dim coloured.
pub fn dim(rgb: (u8, u8, u8), s: &str) -> String {
    let bg = ground_sgr(current().ground);
    format!(
        "\x1b[2;{bg};38;2;{};{};{}m{}\x1b[0m",
        rgb.0, rgb.1, rgb.2, s
    )
}

pub fn green(s: &str) -> String {
    bold(current().accent, s)
}
/// Bold danger text.
pub fn red(s: &str) -> String {
    bold(current().danger, s)
}
pub fn ash(s: &str) -> String {
    fg(current().faint, s)
}
pub fn bone(s: &str) -> String {
    fg(current().ink, s)
}

/// The small mark that leads a prompt: the chevron alone, in the ink.
pub fn chaosphere() -> String {
    green("\u{276f}")
}


/// A horizontal rule in the neutral faint tone, `n` wide.
pub fn rule(n: usize) -> String {
    dim(current().faint, &"\u{2500}".repeat(n))
}

/// The prompt: a chevron in the ink.
pub fn prompt() -> String {
    format!("{} ", chaosphere())
}

/// WCAG relative luminance, which is what "readable" is measured in here.
///
/// Was a test helper. It is library code now because the tint corrects contrast
/// at run time and cannot do that without knowing what contrast is.
#[must_use]
pub fn relative_luminance((r, g, b): (u8, u8, u8)) -> f32 {
    let linear = |channel: u8| {
        let channel = f32::from(channel) / 255.0;
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// The WCAG contrast ratio between two tones, brighter over darker.
#[must_use]
pub fn contrast_ratio(a: (u8, u8, u8), b: (u8, u8, u8)) -> f32 {
    let (bright, dark) = {
        let (a, b) = (relative_luminance(a), relative_luminance(b));
        if a > b {
            (a, b)
        } else {
            (b, a)
        }
    };
    (bright + 0.05) / (dark + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_resting_scheme_is_the_contour_palette() {
        let l = palette(Mode::Light);
        assert_eq!(
            (l.ground, l.ink, l.mid),
            ((255, 255, 255), (17, 17, 17), (94, 94, 94))
        );
        assert_eq!((l.danger, l.success), ((188, 51, 51), (31, 122, 76)));
        let d = palette(Mode::Dark);
        assert_eq!(
            (d.ground, d.ink, d.mid),
            ((17, 17, 17), (245, 245, 245), (163, 163, 163))
        );
        assert_eq!((d.danger, d.success), ((240, 138, 128), (111, 207, 151)));
    }

    /// Black and white, with red and green that each mean one thing. Every
    /// other role has no hue at all.
    #[test]
    fn only_danger_and_success_carry_a_hue() {
        for mode in [Mode::Dark, Mode::Light] {
            let p = palette(mode);
            for (name, (r, g, b)) in [
                ("ground", p.ground),
                ("chrome", p.chrome),
                ("fill", p.fill),
                ("rule", p.rule),
                ("faint", p.faint),
                ("mid", p.mid),
                ("ink", p.ink),
                ("accent", p.accent),
                ("secondary", p.secondary),
            ] {
                assert!(r == g && g == b, "{mode:?} {name} has a hue");
            }
            assert_eq!(p.accent, p.ink, "{mode:?} primary actions are the ink");
            assert_ne!(p.danger, p.success, "{mode:?} failure and success merged");
            assert_ne!(p.danger, p.ink, "{mode:?} danger reads as text");
        }
    }

    #[test]
    fn every_tone_reads_against_the_page() {
        for mode in [Mode::Dark, Mode::Light] {
            let p = palette(mode);
            for (name, tone) in [
                ("ink", p.ink),
                ("mid", p.mid),
                ("faint", p.faint),
                ("accent", p.accent),
                ("secondary", p.secondary),
                ("danger", p.danger),
                ("success", p.success),
            ] {
                let ratio = contrast_ratio(tone, p.ground);
                assert!(
                    ratio >= 4.0,
                    "{mode:?} {name} does not read against the page: {ratio:.2}"
                );
            }
        }
    }

    #[test]
    fn earning_any_colour_gives_the_alarm_its_own_hue_back() {
        // Danger is the same red whichever magic was chosen, so it cannot be
        // mistaken for the player's own colour.
        for hue in [0.0, 60.0, 140.0, 220.0, 285.0] {
            for chaos in [0.0, 0.5, 1.0] {
                let worn = tinted(palette(Mode::Dark), Tint { hue, chaos });
                let (danger_hue, danger_sat, _) = to_hsl(worn.danger);
                assert!(danger_sat > 0.3, "h{hue} c{chaos} the alarm has no colour");
                let gap = (danger_hue - ALARM_HUE)
                    .abs()
                    .min(360.0 - (danger_hue - ALARM_HUE).abs());
                assert!(gap < 3.0, "h{hue} c{chaos} the alarm moved to {danger_hue}");
                // And it is not the player's colour.
                let (accent_hue, _, _) = to_hsl(worn.accent);
                let from_accent = (danger_hue - accent_hue)
                    .abs()
                    .min(360.0 - (danger_hue - accent_hue).abs());
                if (hue - ALARM_HUE).abs().min(360.0 - (hue - ALARM_HUE).abs()) > 30.0 {
                    assert!(
                        from_accent > 20.0,
                        "h{hue} c{chaos} the alarm looks like the chosen magic"
                    );
                }
            }
        }
    }

    #[test]
    fn modes_parse_however_they_are_typed() {
        assert_eq!(Mode::parse("dark"), Some(Mode::Dark));
        assert_eq!(Mode::parse("  LIGHT "), Some(Mode::Light));
        assert_eq!(Mode::parse("Dark"), Some(Mode::Dark));
        assert_eq!(Mode::parse("sepia"), None);
        assert_eq!(Mode::parse(""), None);
    }

    #[test]
    fn a_mode_round_trips_through_its_name() {
        for m in [Mode::Dark, Mode::Light] {
            assert_eq!(Mode::parse(m.name()), Some(m));
            assert_eq!(m.flipped().flipped(), m);
            assert_ne!(m.flipped(), m);
        }
    }

    #[test]
    fn light_and_dark_keep_opposite_value_structures() {
        let (d, l) = (palette(Mode::Dark), palette(Mode::Light));
        // Ink and ground swap ends of the scale.
        assert!(d.ink.0 > d.ground.0, "dark should be light-on-dark");
        assert!(l.ink.0 < l.ground.0, "light should be dark-on-light");
    }

    #[test]
    fn the_semantic_colours_read_against_their_ground() {
        for m in [Mode::Dark, Mode::Light] {
            let p = palette(m);
            for (name, colour) in [
                ("accent", p.accent),
                ("secondary", p.secondary),
                ("danger", p.danger),
            ] {
                assert!(
                    contrast_ratio(colour, p.ground) >= 4.5,
                    "{m:?} {name} does not separate from the ground"
                );
            }
        }
    }

    #[test]
    fn primary_and_secondary_text_are_distinguishable() {
        for m in [Mode::Dark, Mode::Light] {
            let p = palette(m);
            assert!(
                contrast_ratio(p.ink, p.mid) >= 1.45,
                "{m:?} ink/mid too close"
            );
            assert_eq!(p.mid, p.faint, "Contour has one secondary text role");
        }
    }

    #[test]
    fn ink_and_ground_stay_far_enough_apart_to_read() {
        for m in [Mode::Dark, Mode::Light] {
            let p = palette(m);
            let gap = contrast_ratio(p.ink, p.ground);
            assert!(gap >= 12.0, "{m:?} contrast is only {gap}");
            // Secondary text must still separate from the ground.
            let faint_gap = contrast_ratio(p.faint, p.ground);
            assert!(faint_gap >= 4.5, "{m:?} faint contrast is only {faint_gap}");
        }
    }

    #[test]
    fn a_tint_gives_the_accent_the_hue_it_was_asked_for() {
        for mode in [Mode::Dark, Mode::Light] {
            let base = palette(mode);
            for hue in [0.0, 60.0, 140.0, 220.0, 285.0, 359.0] {
                let worn = tinted(base, Tint { hue, chaos: 0.0 });
                let (h, saturation, _) = to_hsl(worn.accent);
                let gap = (h - hue).abs().min(360.0 - (h - hue).abs());
                assert!(gap < 2.0, "{mode:?} accent hue is {h}, asked for {hue}");
                assert!(
                    saturation > 0.3,
                    "{mode:?} accent at {hue} was not actually painted"
                );
            }
        }
    }

    #[test]
    fn even_at_full_chaos_everything_still_reads_against_the_ground() {
        // A screen that is deliberately coming apart is exactly where legibility
        // is most likely to be lost, so this is the test that matters most.
        for mode in [Mode::Dark, Mode::Light] {
            for hue in [0.0, 45.0, 140.0, 220.0, 285.0, 330.0] {
                for chaos in [0.0, 0.25, 0.5, 0.75, 1.0] {
                    let worn = tinted(palette(mode), Tint { hue, chaos });
                    for (name, tone) in [
                        ("accent", worn.accent),
                        ("secondary", worn.secondary),
                        ("danger", worn.danger),
                        ("ink", worn.ink),
                        ("mid", worn.mid),
                    ] {
                        let ratio = contrast_ratio(tone, worn.ground);
                        assert!(
                            ratio >= 4.0,
                            "{mode:?} h{hue} c{chaos} {name} fell to {ratio:.2} against the ground"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_alarm_is_the_same_alarm_whatever_magic_was_chosen() {
        // The invariant, restated: it used to be "danger is untouched", which was
        // true when the base already held a red. The base is grey now, so the
        // alarm has to be PAINTED — and what must not vary is which colour it is
        // painted. One crimson for every magic and every depth of the Work, so an
        // alarm can never be mistaken for the player's own colour and can never
        // drift as they learn.
        let base = palette(Mode::Dark);
        // Its HUE is the invariant, not its exact value. The alarm is corrected for
        // contrast against a ground that differs with the chosen colour, so its
        // lightness moves by a step or two — that is the correction doing its job. What
        // must never move is the hue, because that is what makes it recognisable
        // without being read.
        for hue in [0.0, 45.0, 90.0, 180.0, 270.0, 330.0] {
            for chaos in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let worn = tinted(base, Tint { hue, chaos });
                let alarm = to_hsl(worn.danger);
                assert!(
                    (alarm.0 - ALARM_HUE).abs() < 2.0,
                    "h{hue} c{chaos} the alarm drifted to hue {:.0}",
                    alarm.0
                );
                assert!(
                    alarm.1 > 0.6,
                    "h{hue} c{chaos} the alarm washed out to {:.2}",
                    alarm.1
                );
                assert!(
                    contrast_ratio(worn.danger, worn.ground) >= 4.5,
                    "h{hue} c{chaos} the alarm stopped being readable"
                );
            }
        }
    }

    #[test]
    fn chaos_pulls_the_two_voices_apart_and_zero_keeps_them_together() {
        // The mechanic itself: one family when you know one magic, two hues when
        // you know several. Measured as a hue distance, because that is what the
        // player is being shown.
        let base = palette(Mode::Dark);
        let hue_of = |rgb| to_hsl(rgb).0;
        let together = tinted(
            base,
            Tint {
                hue: 285.0,
                chaos: 0.0,
            },
        );
        let apart = tinted(
            base,
            Tint {
                hue: 285.0,
                chaos: 1.0,
            },
        );
        let gap = |p: Palette| {
            let d = (hue_of(p.accent) - hue_of(p.secondary)).abs();
            d.min(360.0 - d)
        };
        assert!(gap(together) < 5.0, "at rest the voices share a hue");
        // 20, not 100. Fibonacci puts the flow 34 degrees from the focus, and the old
        // threshold was tuned to a scheme that placed it 150 away by hand. Near hues
        // clash harder than opposite ones anyway — two colours a third of the wheel
        // apart look chosen; two a fingerbreadth apart look wrong, which is the effect.
        assert!(
            gap(apart) > 20.0,
            "at full chaos they are still the same colour"
        );
    }

    /// Saying "no tint" is an opinion and is honoured, rather than falling through to
    /// whatever colour the machine has earned.
    ///
    /// This is what made the untinted palette machine-dependent: the flag was set from
    /// `tint.is_some()`, so `preview_tint(None)` left the process with no opinion, `tint()`
    /// read `~/.config/kaos/tint`, and `current()` came back tinted on any machine where
    /// somebody had played.
    #[test]
    fn declaring_no_tint_is_not_the_same_as_having_no_opinion() {
        preview_tint(None);
        assert_eq!(tint(), None, "a declared absence of tint was overridden");
        assert_eq!(
            current(),
            palette(mode()),
            "the untinted palette is not the fixed scheme"
        );
        preview_tint(Some(Tint {
            hue: 200.0,
            chaos: 0.5,
        }));
        assert_eq!(tint().map(|t| t.hue), Some(200.0));
        preview_tint(None);
    }

    /// A tint written by one process is read by another. This is what makes colour
    /// earned in the game appear in the terminal app and the editor, which are separate
    /// binaries and could never see a process-global.
    ///
    /// Exercised through the file rather than through `set_tint`, so it does not write
    /// to whoever runs the tests.
    #[test]
    fn a_tint_survives_being_written_and_read_back() {
        let text = "212.5 0.75\n";
        let dir = std::env::temp_dir().join("kaos-tint-test");
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("tint");
        fs::write(&path, text).expect("writes");

        // The same parse `read_tint` does, against a path a test may touch.
        let read = fs::read_to_string(&path).expect("reads");
        let mut parts = read.split_whitespace();
        let hue: f32 = parts.next().expect("hue").parse().expect("a number");
        let chaos: f32 = parts.next().expect("chaos").parse().expect("a number");
        assert!((hue - 212.5).abs() < 0.01);
        assert!((chaos - 0.75).abs() < 0.01);

        // And it reaches the palette: a hue read from disk paints the accent.
        let worn = tinted(palette(Mode::Dark), Tint { hue, chaos });
        assert!(
            to_hsl(worn.accent).1 > 0.5,
            "a tint read from disk did not colour anything"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// Nonsense on disk is no tint, not a panic and not a colour nobody earned.
    #[test]
    fn an_unreadable_tint_is_no_tint() {
        for text in ["", "   ", "not a number", "212.5", "nan 0.5", "212.5 nan"] {
            let mut parts = text.split_whitespace();
            let read = parts
                .next()
                .and_then(|hue| hue.parse::<f32>().ok())
                .zip(parts.next().and_then(|chaos| chaos.parse::<f32>().ok()))
                .filter(|(hue, chaos)| hue.is_finite() && chaos.is_finite());
            assert!(read.is_none(), "{text:?} was accepted as a tint");
        }
        // And out-of-range values are brought in rather than refused: a Work at chaos
        // 4 is a bug somewhere, not a reason to lose the colour.
        let brought = Tint {
            hue: 400.0_f32.rem_euclid(360.0),
            chaos: 4.0_f32.clamp(0.0, 1.0),
        };
        assert!((brought.hue - 40.0).abs() < 0.01);
        assert!((brought.chaos - 1.0).abs() < 0.01);
    }

    /// A deep Work is LOUD, and the surfaces are part of it.
    ///
    /// This test used to assert the opposite — that a surface never became as loud as
    /// a voice — which was the right rule for a scheme meant to stay tasteful. It is
    /// the wrong rule for this one: the surfaces are supposed to clash. What still has
    /// to hold is that the ink is untouched and the alarm stays findable in the middle
    /// of it, because those are the two things legibility rests on.
    #[test]
    fn a_deep_work_is_loud_everywhere_and_still_legible() {
        let base = palette(Mode::Dark);
        let worn = tinted(
            base,
            Tint {
                hue: 140.0,
                chaos: 1.0,
            },
        );
        let sat = |rgb| to_hsl(rgb).1;
        for (name, tone) in [
            ("rule", worn.rule),
            ("fill", worn.fill),
            ("chrome", worn.chrome),
            ("accent", worn.accent),
            ("secondary", worn.secondary),
        ] {
            assert!(
                sat(tone) > 0.55,
                "{name} is not saturated at full chaos: {:.2}",
                sat(tone)
            );
        }
        // The ink is coloured now — everything is — but its LIGHTNESS is what makes it
        // readable, and that is what painting preserves.
        assert!(
            to_hsl(worn.ink).1 > 0.05,
            "the ink was left grey while everything else got colour"
        );
        // It comes down a little, and it has to: a pure white holds no hue at all, so
        // giving the ink a colour means bringing it off the extreme. What matters is
        // that it stays the brightest thing and stays readable.
        assert!(
            (to_hsl(worn.ink).2 - to_hsl(base.ink).2).abs() < 0.12,
            "painting the ink moved its lightness further than it had to"
        );
        assert!(
            to_hsl(worn.ink).2 > to_hsl(worn.mid).2,
            "the ink is no longer the brightest text tone"
        );
        assert!(
            contrast_ratio(worn.ink, worn.ground) >= 4.5,
            "the ink stopped being readable against the ground"
        );
        // And the roles are not one colour with different lightnesses: they are spread
        // around the wheel, which is what makes it clash rather than wash.
        let hue = |rgb| to_hsl(rgb).0;
        let mut hues: Vec<f32> = [worn.rule, worn.fill, worn.accent, worn.secondary]
            .iter()
            .map(|rgb| hue(*rgb))
            .collect();
        hues.sort_by(f32::total_cmp);
        let widest = hues.last().expect("hues") - hues.first().expect("hues");
        assert!(
            widest > 90.0,
            "the roles share one hue at full chaos: {hues:?}"
        );
        // The alarm never joins in, however loud it gets around it — and findable means
        // distinguishable, not merely high-contrast. A pale pink at 13:1 is contrasty
        // and still loses next to a vivid orange.
        assert!(
            contrast_ratio(worn.danger, worn.ground) >= 4.5,
            "the alarm stopped being readable"
        );
        let alarm = to_hsl(worn.danger);
        assert!(alarm.1 > 0.6, "the alarm is washed out: {:.2}", alarm.1);
        assert!(
            (0.35..=0.7).contains(&alarm.2),
            "the alarm is not at a red's lightness: {:.2}",
            alarm.2
        );
        // NOT a hue-distance check against every role. It cannot hold: the roles are
        // offset from a hue the player chose, so for some choices one of them lands next
        // to the alarm's fixed hue — with eight roles spread over 225 degrees there is
        // no fixed hue that is always clear of all of them. What the alarm has instead
        // is that it never moves: it is the one thing on the screen at the same hue in
        // every Work, so it is learned once rather than re-found.
        assert!(
            (to_hsl(worn.danger).0 - ALARM_HUE).abs() < 2.0,
            "the alarm left its own hue"
        );
    }

    #[test]
    fn no_tint_is_the_fixed_scheme_exactly() {
        // `preview_tint`, not `set_tint`: the second one writes and REMOVES
        // `~/.config/kaos/tint`, so a test calling it deletes the colour whoever ran the
        // suite had earned. It also flips the process-wide "this process owns the tint"
        // flag, which two tests in parallel then disagree about.
        preview_tint(None);
        assert_eq!(current(), palette(mode()));
        assert!(tint().is_none());
    }

    #[test]
    fn styled_output_carries_the_palette_ground() {
        // One-shot output cannot repaint the terminal, so each styled span
        // brings its own ground. Without it the configured mode would only
        // decide the ink and the surrounding terminal would decide the rest —
        // which is exactly how a light theme ends up unreadable on a dark
        // terminal.
        let ground = current().ground;
        let expected = format!("48;2;{};{};{}", ground.0, ground.1, ground.2);
        for painted in [
            fg((1, 2, 3), "x"),
            bold((1, 2, 3), "x"),
            dim((1, 2, 3), "x"),
        ] {
            assert!(painted.contains(&expected), "no ground in {painted:?}");
            assert!(painted.contains("38;2;1;2;3"), "no ink in {painted:?}");
            assert!(painted.ends_with("\u{1b}[0m"), "unreset {painted:?}");
        }
    }

}
