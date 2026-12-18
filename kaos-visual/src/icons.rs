//! The icon set.
//!
//! Every icon is a 24×24 stroked SVG embedded in the binary, drawn white and
//! tinted at paint time, so one rasterisation serves every colour and state.
//! Rasterisation goes through `resvg` (already in the build for PDF export) at
//! the exact physical pixel size it is shown at, and the texture is cached per
//! icon and size — a toolbar costs one upload per icon, not one per frame.
//!
//! The product app icon is the Kaos plate.

use eframe::egui;
use egui::{Color32, Pos2, Rect, Response, Sense, Ui, Vec2};

const APP_ICON: &str = include_str!("../assets/brand/kaos-app-icon.svg");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Icon {
    Home,
    Refresh,
    ChevronDown,
    Chat,
    Mandala,
    Code,
    Sparkles,
    Star,
    Pen,
    Grid,
    Waveform,
    Layers,
    Hierarchy,
    Activity,
    Zap,
    Terminal,
    #[cfg_attr(not(feature = "browser"), allow(dead_code))]
    Globe,
    Sliders,
    Fork,
    Plus,
    Close,
    Search,
    Folder,
    Cpu,
    Layout,
    Float,
    External,
    Sun,
    Moon,
    Droplet,
    Play,
    Stop,
    Mic,
    Download,
    Trash,
    Focus,
    FileText,
    ChevronLeft,
    ChevronRight,
    Cube,
    /// Loom: tracks of clips under a playhead.
    Loom,
}

impl Icon {
    fn body(self) -> &'static str {
        match self {
            Icon::Home => {
                r#"<path d="M3 10.5 12 3l9 7.5"/><path d="M5 9v10a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V9"/><path d="M10 21v-6h4v6"/>"#
            }
            Icon::Refresh => r#"<path d="M21 12a9 9 0 1 1-2.6-6.4L21 8"/><path d="M21 3v5h-5"/>"#,
            Icon::ChevronDown => r#"<path d="m6 9 6 6 6-6"/>"#,
            Icon::Chat => {
                r#"<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>"#
            }
            Icon::Mandala => {
                r#"<circle cx="12" cy="12" r="3"/><circle cx="12" cy="12" r="9"/><path d="M12 3v6M12 15v6M3 12h6M15 12h6"/>"#
            }
            Icon::Code => r#"<path d="m16 18 6-6-6-6"/><path d="m8 6-6 6 6 6"/>"#,
            Icon::Sparkles => {
                r#"<path d="M11 3l1.9 5.1L18 10l-5.1 1.9L11 17l-1.9-5.1L4 10l5.1-1.9z"/><path d="M19 14l.8 2.2L22 17l-2.2.8L19 20l-.8-2.2L16 17l2.2-.8z"/>"#
            }
            Icon::Star => {
                r#"<path d="M12 2l2.9 6.9 7.1.4-5.5 4.8 1.7 6.9L12 17.3 5.8 21l1.7-6.9L2 9.3l7.1-.4z"/>"#
            }
            Icon::Pen => {
                r#"<path d="M12 20h9"/><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4z"/>"#
            }
            Icon::Grid => {
                r#"<rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/>"#
            }
            Icon::Waveform => r#"<path d="M2 12h1M6 8v8M10 4v16M14 7v10M18 10v4M21 12h1"/>"#,
            Icon::Layers => {
                r#"<path d="M12 2 2 7l10 5 10-5z"/><path d="m2 17 10 5 10-5"/><path d="m2 12 10 5 10-5"/>"#
            }
            Icon::Hierarchy => {
                r#"<circle cx="12" cy="5" r="2.5"/><circle cx="5" cy="19" r="2.5"/><circle cx="19" cy="19" r="2.5"/><path d="M12 7.5v4M12 11.5 6.5 17M12 11.5l5.5 5.5"/>"#
            }
            Icon::Activity => r#"<path d="M22 12h-4l-3 9L9 3l-3 9H2"/>"#,
            Icon::Zap => r#"<path d="M13 2 3 14h9l-1 8 10-12h-9z"/>"#,
            Icon::Terminal => {
                r#"<rect x="2" y="4" width="20" height="16" rx="2"/><path d="m6 9 3 3-3 3M12 15h6"/>"#
            }
            Icon::Globe => {
                r#"<circle cx="12" cy="12" r="10"/><path d="M2 12h20"/><path d="M12 2a15 15 0 0 1 4 10 15 15 0 0 1-4 10 15 15 0 0 1-4-10 15 15 0 0 1 4-10z"/>"#
            }
            Icon::Sliders => {
                r#"<path d="M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M1 14h6M9 8h6M17 16h6"/>"#
            }
            Icon::Fork => {
                r#"<circle cx="6" cy="5" r="2.5"/><circle cx="18" cy="5" r="2.5"/><circle cx="12" cy="19" r="2.5"/><path d="M6 7.5V9a3 3 0 0 0 3 3h6a3 3 0 0 0 3-3V7.5M12 12v4.5"/>"#
            }
            Icon::Plus => r#"<path d="M12 5v14M5 12h14"/>"#,
            Icon::Close => r#"<path d="M18 6 6 18M6 6l12 12"/>"#,
            Icon::Search => r#"<circle cx="11" cy="11" r="7"/><path d="m21 21-4.3-4.3"/>"#,
            Icon::Folder => {
                r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"#
            }
            Icon::Cpu => {
                r#"<rect x="6" y="6" width="12" height="12" rx="2"/><path d="M9 2v4M15 2v4M9 18v4M15 18v4M2 9h4M2 15h4M18 9h4M18 15h4"/>"#
            }
            Icon::Layout => {
                r#"<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M9 3v18M9 12h12"/>"#
            }
            Icon::Float => {
                r#"<rect x="2" y="4" width="20" height="16" rx="2"/><rect x="11" y="11" width="8" height="6" rx="1"/>"#
            }
            Icon::External => {
                r#"<path d="M15 3h6v6M10 14 21 3M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>"#
            }
            Icon::Sun => {
                r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>"#
            }
            Icon::Moon => r#"<path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z"/>"#,
            Icon::Droplet => {
                r#"<path d="M12 2.7c3.6 4 6 7.2 6 10.3a6 6 0 0 1-12 0c0-3.1 2.4-6.3 6-10.3z"/>"#
            }
            Icon::Play => r#"<path d="M7 4.5v15l12-7.5z"/>"#,
            Icon::Stop => r#"<rect x="5" y="5" width="14" height="14" rx="2"/>"#,
            Icon::Mic => {
                r#"<rect x="9" y="2" width="6" height="12" rx="3"/><path d="M19 10v2a7 7 0 0 1-14 0v-2M12 19v3M8 22h8"/>"#
            }
            Icon::Download => {
                r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4M7 10l5 5 5-5M12 15V3"/>"#
            }
            Icon::Trash => {
                r#"<path d="M3 6h18M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/>"#
            }
            Icon::Focus => {
                r#"<path d="M3 7V5a2 2 0 0 1 2-2h2M17 3h2a2 2 0 0 1 2 2v2M21 17v2a2 2 0 0 1-2 2h-2M7 21H5a2 2 0 0 1-2-2v-2"/><circle cx="12" cy="12" r="3"/>"#
            }
            Icon::FileText => {
                r#"<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6M16 13H8M16 17H8M10 9H8"/>"#
            }
            Icon::ChevronLeft => r#"<path d="m15 18-6-6 6-6"/>"#,
            Icon::ChevronRight => r#"<path d="m9 18 6-6-6-6"/>"#,
            Icon::Cube => {
                r#"<path d="M21 16V8l-9-5-9 5v8l9 5z"/><path d="M3.3 7 12 12l8.7-5M12 22V12"/>"#
            }
            Icon::Loom => {
                r#"<rect x="2.5" y="4" width="19" height="16" rx="2"/><path d="M5.5 8.5h6M9 12h8.5M5.5 15.5h5"/><path d="M14.5 2.5v19"/>"#
            }
        }
    }

    fn svg(self) -> String {
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">{}</svg>"##,
            self.body()
        )
    }
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Art {
    Icon(Icon),
}

/// Rasterise an SVG to a square premultiplied image `px` pixels on a side.
fn rasterise(svg: &str, px: u32) -> Option<egui::ColorImage> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(px, px)?;
    let size = tree.size();
    let scale = px as f32 / size.width().max(size.height());
    let offset = (
        (px as f32 - size.width() * scale) * 0.5,
        (px as f32 - size.height() * scale) * 0.5,
    );
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, offset.0, offset.1),
        &mut pixmap.as_mut(),
    );
    Some(egui::ColorImage::from_rgba_premultiplied(
        [px as usize, px as usize],
        pixmap.data(),
    ))
}

fn texture(ctx: &egui::Context, art: Art, points: f32) -> Option<egui::TextureId> {
    let px = (points * ctx.pixels_per_point()).round().clamp(8.0, 512.0) as u32;
    let id = egui::Id::new(("kaos-visual-icon", art, px));
    if let Some(handle) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return Some(handle.id());
    }
    let image = match art {
        Art::Icon(icon) => rasterise(&icon.svg(), px)?,
    };
    let handle = ctx.load_texture(format!("icon-{px}"), image, egui::TextureOptions::LINEAR);
    let texture = handle.id();
    ctx.data_mut(|data| data.insert_temp(id, handle));
    Some(texture)
}

const UV: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

/// Paint an icon into `rect`, tinted.
pub(crate) fn paint(ui: &Ui, icon: Icon, rect: Rect, tint: Color32) {
    if let Some(texture) = texture(ui.ctx(), Art::Icon(icon), rect.width().max(rect.height())) {
        ui.painter().image(texture, rect, UV, tint);
    }
}

/// Rasterise the endorsed product icon for the operating-system window.
pub(crate) fn app_icon() -> egui::IconData {
    let image = rasterise(APP_ICON, 256).expect("embedded Kaos app icon must rasterise");
    let rgba = image
        .pixels
        .iter()
        .flat_map(Color32::to_srgba_unmultiplied)
        .collect();
    egui::IconData {
        rgba,
        width: 256,
        height: 256,
    }
}

/// An inline icon image, sized in points, for `Button::image_and_text`.
pub(crate) fn image(
    ctx: &egui::Context,
    icon: Icon,
    size: f32,
    tint: Color32,
) -> egui::Image<'static> {
    let texture = texture(ctx, Art::Icon(icon), size).unwrap_or_default();
    egui::Image::new(egui::load::SizedTexture::new(texture, Vec2::splat(size))).tint(tint)
}

/// A square, borderless icon button: quiet at rest, a soft plate on hover,
/// the accent while it is on.
pub(crate) fn button(ui: &mut Ui, icon: Icon, hint: &str) -> Response {
    toggle(ui, icon, false, hint)
}

pub(crate) fn toggle(ui: &mut Ui, icon: Icon, on: bool, hint: &str) -> Response {
    let side = ui.spacing().interact_size.y.max(22.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    let visuals = ui.visuals();
    let hovered = response.hovered() && ui.is_enabled();
    if on || hovered {
        let fill = if on {
            visuals.selection.bg_fill
        } else {
            visuals.widgets.hovered.weak_bg_fill
        };
        ui.painter()
            .rect_filled(rect, visuals.widgets.hovered.rounding, fill);
    }
    let tint = if !ui.is_enabled() {
        visuals.weak_text_color()
    } else if on {
        visuals.selection.stroke.color
    } else if hovered {
        visuals.strong_text_color()
    } else {
        visuals.text_color()
    };
    paint(
        ui,
        icon,
        Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
        tint,
    );
    response.on_hover_text(hint)
}

/// A labelled button with a leading icon. The label is kept as real text so
/// screen readers and the OCR-driven desktop tests still find it.
pub(crate) fn labeled(ui: &mut Ui, icon: Icon, text: impl Into<egui::WidgetText>) -> Response {
    let tint = ui.visuals().text_color();
    let image = image(ui.ctx(), icon, 14.0, tint);
    ui.add(egui::Button::image_and_text(image, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: &[Icon] = &[
        Icon::Chat,
        Icon::Mandala,
        Icon::Code,
        Icon::Sparkles,
        Icon::Star,
        Icon::Pen,
        Icon::Grid,
        Icon::Waveform,
        Icon::Layers,
        Icon::Hierarchy,
        Icon::Activity,
        Icon::Zap,
        Icon::Terminal,
        Icon::Globe,
        Icon::Sliders,
        Icon::Fork,
        Icon::Plus,
        Icon::Close,
        Icon::Search,
        Icon::Folder,
        Icon::Cpu,
        Icon::Layout,
        Icon::Float,
        Icon::External,
        Icon::Sun,
        Icon::Moon,
        Icon::Droplet,
        Icon::Play,
        Icon::Stop,
        Icon::Mic,
        Icon::Download,
        Icon::Trash,
        Icon::Focus,
        Icon::FileText,
        Icon::ChevronLeft,
        Icon::ChevronRight,
        Icon::Cube,
        Icon::Loom,
    ];

    /// A malformed path would rasterise to nothing and ship as a blank square.
    #[test]
    fn every_icon_parses_and_draws_visible_pixels() {
        for icon in ALL {
            let image =
                rasterise(&icon.svg(), 32).unwrap_or_else(|| panic!("{icon:?} did not parse"));
            let inked = image.pixels.iter().filter(|p| p.a() > 0).count();
            assert!(inked > 20, "{icon:?} drew {inked} pixels");
        }
    }
}
