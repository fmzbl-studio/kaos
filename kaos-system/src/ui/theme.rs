//! The Contour palette and type system for the system studio.
//!
//! The field names remain compatible with the studio's existing price model:
//! `gold` is the paid-action role, rendered in the ink because primary actions
//! are black; `free` uses the brand's green. The visual editor holds a matching palette test so the
//! embedded studio and its host cannot drift apart.

use egui::Color32;

#[derive(Clone, Copy)]
pub struct Ink {
    pub paper: Color32,
    pub panel: Color32,
    pub sunk: Color32,
    pub ink: Color32,
    pub dim: Color32,
    pub faint: Color32,
    pub rule: Color32,
    /// Costs money. Nothing else.
    pub gold: Color32,
    pub gold_dim: Color32,
    /// Information, links, and keyboard focus.
    pub info: Color32,
    /// A quiet information wash, including the person's side of a chat.
    pub info_dim: Color32,
    /// Free, and worth noticing that it is free.
    pub free: Color32,
}

impl Ink {
    fn of(mode: kaos_core::theme::Mode, soft: (u8, u8, u8)) -> Ink {
        let p = kaos_core::theme::palette(mode);
        let c = |(r, g, b): (u8, u8, u8)| Color32::from_rgb(r, g, b);
        Ink {
            paper: c(p.ground),
            panel: c(p.chrome),
            sunk: c(p.fill),
            ink: c(p.ink),
            dim: c(p.mid),
            faint: c(p.faint),
            rule: c(p.rule),
            gold: c(p.accent),
            gold_dim: c(soft),
            info: c(p.secondary),
            info_dim: c(soft),
            free: c(p.success),
        }
    }

    /// White, black, greys, and green for what is free.
    #[must_use]
    pub fn light() -> Ink {
        Self::of(kaos_core::theme::Mode::Light, (245, 245, 245))
    }

    /// The same, turned over.
    #[must_use]
    pub fn dark() -> Ink {
        Self::of(kaos_core::theme::Mode::Dark, (36, 36, 36))
    }

    /// The colour a price is written in: the ink when it costs, green when it
    /// is free.
    #[must_use]
    pub fn price(&self, fires: u32) -> Color32 {
        if fires == 0 {
            self.free
        } else {
            self.gold
        }
    }
}

/// The embedded Contour faces. IBM Plex Sans handles interface text, Inter
/// Tight handles titles, and IBM Plex Mono handles code and aligned values.
const PLEX: &[u8] = include_bytes!("../../assets/fonts/contour/plex-sans-regular.ttf");
const PLEX_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/contour/plex-sans-medium.ttf");
const INTER_TIGHT: &[u8] = include_bytes!("../../assets/fonts/contour/inter-tight-medium.ttf");
const MONO: &[u8] = include_bytes!("../../assets/fonts/contour/plex-mono-regular.ttf");
/// EB Garamond Italic: Contour's editorial accent — a word or a short phrase,
/// never a paragraph and never code.
const GARAMOND_ITALIC: &[u8] = include_bytes!("../../assets/fonts/contour/eb-garamond-italic.ttf");

/// The family for a medium-weight label: tabs, buttons that lead a toolbar.
pub const MEDIUM: &str = "kaos-medium";
/// The family for a heading or a title.
pub const SEMIBOLD: &str = "kaos-semibold";
/// The family for the editorial accent.
pub const EDITORIAL: &str = "kaos-editorial";

/// System faces with wide symbol coverage, appended after the brand faces so
/// the box-drawing and geometric glyphs the UI uses for state never render
/// as tofu. Only single-face `.ttf` files: a `.ttc` collection would fail to
/// parse inside the font stack.
const SYMBOL_FALLBACK: &[&str] = &[
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/freefont/FreeSans.ttf",
    "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
    "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
    "/Library/Fonts/Arial Unicode.ttf",
    "C:\\Windows\\Fonts\\seguisym.ttf",
];

/// The font stack every Kaos window wears.
///
/// Brand faces first, egui's bundled faces next (they carry the emoji and a
/// few arrows Inter lacks), then the first system symbol face found. Pure
/// data, so a test can check the order without a window.
#[must_use]
pub fn font_definitions() -> egui::FontDefinitions {
    // Built once: the symbol fallback is read from disk, and a window that
    // re-dresses itself should not go back to the disk to do it.
    static DEFINITIONS: std::sync::OnceLock<egui::FontDefinitions> = std::sync::OnceLock::new();
    DEFINITIONS.get_or_init(build_font_definitions).clone()
}

fn build_font_definitions() -> egui::FontDefinitions {
    use egui::{FontData, FontFamily};
    let mut fonts = egui::FontDefinitions::default();
    for (name, bytes) in [
        ("plex-sans", PLEX),
        ("plex-sans-medium", PLEX_MEDIUM),
        ("inter-tight", INTER_TIGHT),
        ("plex-mono", MONO),
        ("eb-garamond-italic", GARAMOND_ITALIC),
    ] {
        fonts
            .font_data
            .insert(name.to_string(), FontData::from_static(bytes));
    }
    let fallback = SYMBOL_FALLBACK.iter().find_map(|path| {
        std::fs::read(path)
            .ok()
            .map(|bytes| ((*path).to_string(), bytes))
    });
    if let Some((name, bytes)) = &fallback {
        fonts
            .font_data
            .insert(name.clone(), FontData::from_owned(bytes.clone()));
    }
    let bundled_proportional = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let bundled_monospace = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    let stack = |lead: &str, bundled: &[String]| {
        let mut family = vec![lead.to_string()];
        for name in bundled
            .iter()
            .chain(std::iter::once(&"plex-sans".to_string()))
        {
            if !family.contains(name) {
                family.push(name.clone());
            }
        }
        if let Some((name, _)) = &fallback {
            family.push(name.clone());
        }
        family
    };
    fonts.families.insert(
        FontFamily::Proportional,
        stack("plex-sans", &bundled_proportional),
    );
    fonts.families.insert(
        FontFamily::Monospace,
        stack("plex-mono", &bundled_monospace),
    );
    fonts.families.insert(
        FontFamily::Name(MEDIUM.into()),
        stack("plex-sans-medium", &bundled_proportional),
    );
    fonts.families.insert(
        FontFamily::Name(SEMIBOLD.into()),
        stack("inter-tight", &bundled_proportional),
    );
    fonts.families.insert(
        FontFamily::Name(EDITORIAL.into()),
        stack("eb-garamond-italic", &bundled_proportional),
    );
    fonts
}

/// Install the Kaos font stack into a context. Once per window: fonts are
/// re-rasterised when they change, so this does not belong in a frame loop.
pub fn install_fonts(ctx: &egui::Context) {
    ctx.set_fonts(font_definitions());
    ctx.data_mut(|data| data.insert_temp(fonts_installed_id(), true));
}

/// Install the font stack unless this context already wears it. Safe to call
/// from a style install that runs many times.
pub fn ensure_fonts(ctx: &egui::Context) {
    if !ctx.data(|data| data.get_temp::<bool>(fonts_installed_id()).unwrap_or(false)) {
        install_fonts(ctx);
    }
}

fn fonts_installed_id() -> egui::Id {
    egui::Id::new("kaos-fonts-installed")
}

/// `font`, or the same size in the plain face when its weight is not bound in
/// this context. A widget shared with hosts that never installed the Kaos
/// stack (and a context's first frame, before fonts apply) must not panic
/// over a weight.
#[must_use]
pub fn weighted(ctx: &egui::Context, font: egui::FontId) -> egui::FontId {
    match &font.family {
        egui::FontFamily::Name(_)
            if !ctx.fonts(|fonts| fonts.families().contains(&font.family)) =>
        {
            egui::FontId::proportional(font.size)
        }
        _ => font,
    }
}

/// A font id in the medium weight.
#[must_use]
pub fn medium(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(MEDIUM.into()))
}

/// A font id in the semibold weight.
#[must_use]
pub fn semibold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(SEMIBOLD.into()))
}

/// A font id in the editorial italic: EB Garamond, for a word or a phrase.
#[must_use]
pub fn editorial(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(EDITORIAL.into()))
}

/// The Kaos type scale. Shared with the visual editor so a label is the same
/// size in the studio as it is around it.
pub fn install_type_scale(style: &mut egui::Style) {
    use egui::{FontFamily::Monospace, FontFamily::Proportional, FontId, TextStyle};
    style.text_styles = [
        (TextStyle::Heading, semibold(20.0)),
        (TextStyle::Body, FontId::new(14.0, Proportional)),
        (TextStyle::Button, medium(13.5)),
        (TextStyle::Small, FontId::new(12.0, Proportional)),
        (TextStyle::Monospace, FontId::new(12.5, Monospace)),
    ]
    .into();
}

/// Dress egui for the studio when it owns its window.
///
/// The same Contour dress as Kaos Visual: 6 px corners, black and white planes,
/// the ink at the edge of active controls, and floating surfaces that lift off
/// the work with a shadow. Embedded in Kaos Visual, the host's install is
/// the one that counts and this is never called.
pub fn install(ctx: &egui::Context, ink: Ink, light: bool) {
    ensure_fonts(ctx);
    let mut visuals = if light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    let mix = |from: Color32, to: Color32, amount: f32| {
        let channel =
            |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount).round() as u8;
        Color32::from_rgb(
            channel(from.r(), to.r()),
            channel(from.g(), to.g()),
            channel(from.b(), to.b()),
        )
    };
    let fill = if light {
        ink.sunk
    } else {
        mix(ink.panel, ink.ink, 0.06)
    };
    visuals.panel_fill = ink.panel;
    visuals.window_fill = if light { ink.paper } else { ink.panel };
    visuals.extreme_bg_color = if light { ink.paper } else { ink.sunk };
    visuals.faint_bg_color = mix(ink.panel, fill, 0.5);
    visuals.code_bg_color = fill;
    visuals.override_text_color = Some(ink.ink);
    visuals.window_stroke = egui::Stroke::new(1.0, ink.rule);
    let shade: u8 = if light { 36 } else { 140 };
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
        color: Color32::from_black_alpha((u16::from(shade) * 3 / 4) as u8),
    };
    visuals.window_rounding = egui::Rounding::same(12.0);
    visuals.menu_rounding = egui::Rounding::same(6.0);
    visuals.selection.bg_fill = mix(ink.panel, ink.gold, if light { 0.16 } else { 0.30 });
    visuals.selection.stroke = egui::Stroke::new(1.5, ink.info);
    visuals.hyperlink_color = ink.info;
    visuals.text_cursor.stroke = egui::Stroke::new(2.0, ink.info);

    let hover = mix(fill, ink.ink, if light { 0.05 } else { 0.07 });
    let press = mix(fill, ink.gold, if light { 0.16 } else { 0.24 });
    for w in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        w.rounding = egui::Rounding::same(6.0);
        w.expansion = 0.0;
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = egui::Stroke::new(1.0, ink.rule);
        w.fg_stroke = egui::Stroke::new(1.0, ink.ink);
    }
    visuals.widgets.noninteractive.bg_fill = ink.panel;
    visuals.widgets.noninteractive.weak_bg_fill = ink.panel;
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, ink.dim);
    visuals.widgets.hovered.bg_fill = hover;
    visuals.widgets.hovered.weak_bg_fill = hover;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, mix(ink.rule, ink.faint, 0.5));
    visuals.widgets.active.bg_fill = press;
    visuals.widgets.active.weak_bg_fill = press;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, ink.gold);
    visuals.widgets.open.bg_fill = hover;
    visuals.widgets.open.weak_bg_fill = hover;
    visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0, ink.gold);

    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    install_type_scale(&mut style);
    style.spacing.item_spacing = egui::vec2(6.0, 5.0);
    style.spacing.button_padding = egui::vec2(8.0, 3.0);
    style.spacing.interact_size.y = 30.0;
    // A minimum of 40 pads every short label to the same width, which is
    // the difference between a toolbar and a form.
    style.spacing.interact_size.x = 0.0;
    style.spacing.window_margin = egui::Margin::same(12.0);
    style.spacing.menu_margin = egui::Margin::same(6.0);
    style.spacing.indent = 14.0;
    style.spacing.icon_width = 14.0;
    style.spacing.icon_width_inner = 8.0;
    style.spacing.icon_spacing = 6.0;
    style.spacing.scroll = egui::style::ScrollStyle {
        bar_width: 6.0,
        floating_allocated_width: 6.0,
        // A handle drawn with the panel fill is too close to the track in
        // light mode. Use the ink stroke, which remains visible in both modes.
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
    };
    style.interaction.tooltip_delay = 0.35;
    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_scrollbars_use_contrasting_ink_in_both_themes() {
        for (mode, ink, light) in [("light", Ink::light(), true), ("dark", Ink::dark(), false)] {
            let ctx = egui::Context::default();
            install(&ctx, ink, light);
            let style = ctx.style();
            assert!(
                style.spacing.scroll.foreground_color,
                "{mode} scrollbar handle does not use ink"
            );
            let handle = style.visuals.widgets.inactive.fg_stroke.color;
            let track = style.visuals.extreme_bg_color;
            assert!(
                kaos_core::theme::contrast_ratio(
                    (handle.r(), handle.g(), handle.b()),
                    (track.r(), track.g(), track.b()),
                ) >= 4.5,
                "{mode} scrollbar handle is not visible against its track"
            );
        }
    }

    #[test]
    fn the_palette_uses_contour_roles() {
        let light = Ink::light();
        assert_eq!(light.paper, Color32::WHITE);
        assert_eq!(light.gold, Color32::from_rgb(17, 17, 17));
        assert_eq!(light.free, Color32::from_rgb(31, 122, 76));
        let dark = Ink::dark();
        assert_eq!(dark.paper, Color32::from_rgb(17, 17, 17));
        assert_eq!(dark.gold, Color32::from_rgb(245, 245, 245));
        assert_eq!(dark.free, Color32::from_rgb(111, 207, 151));
    }

    /// The two modes are inversions, not two different designs.
    #[test]
    fn dark_is_the_same_palette_turned_over() {
        let (l, d) = (Ink::light(), Ink::dark());
        assert!(l.paper.r() > 0xF0 && d.paper.r() < 0x30, "paper flips");
        assert!(l.ink.r() < 0x38 && d.ink.r() > 0xE0, "ink flips");
    }

    /// Free is green and costing is the ink, in both modes.
    #[test]
    fn price_roles_are_semantically_distinct() {
        for ink in [Ink::light(), Ink::dark()] {
            assert_eq!(ink.price(0), ink.free, "free must use the success role");
            assert_eq!(ink.price(3), ink.gold, "spending must use the action role");
        }
    }

    /// Every family leads with a brand face and still reaches egui's own
    /// faces, so nothing the bundled fonts could draw turns into tofu.
    #[test]
    fn every_family_leads_with_a_brand_face_and_keeps_the_bundled_ones() {
        let fonts = font_definitions();
        let bundled = egui::FontDefinitions::default();
        for (family, lead) in [
            (egui::FontFamily::Proportional, "plex-sans"),
            (egui::FontFamily::Monospace, "plex-mono"),
            (egui::FontFamily::Name(MEDIUM.into()), "plex-sans-medium"),
            (egui::FontFamily::Name(SEMIBOLD.into()), "inter-tight"),
            (
                egui::FontFamily::Name(EDITORIAL.into()),
                "eb-garamond-italic",
            ),
        ] {
            let stack = &fonts.families[&family];
            assert_eq!(stack[0], lead, "{family:?}");
            for name in &bundled.families[&egui::FontFamily::Proportional] {
                assert!(
                    family == egui::FontFamily::Monospace || stack.contains(name),
                    "{family:?} lost {name}"
                );
            }
        }
    }
}
