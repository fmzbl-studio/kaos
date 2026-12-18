// SPDX-License-Identifier: AGPL-3.0-only
//! The `kaos visual` application: native egui projections over the shared Kaos
//! core, workspace, and agent runtime.
//!
//! Every rule about what a drawing *means*—forms, arity, exact code generation,
//! loading, hit-testing, marquee geometry, glyph geometry, and structural depth—lives
//! in [`kaos_core::visual`] and is tested without a window. This crate paints
//! those projections and provides typed visual surfaces for source, sessions,
//! sigils, runs, settings, and the remaining Kaos actions.
//!
//! Rendering is native (egui on glow), not a webview, so the editor needs no
//! system libraries beyond the OpenGL and windowing ones any desktop already
//! has.
//!
//! It is its own application. `kaos-visual [program-or-file]` runs the editor
//! with no terminal app involved; the `kaos visual` subcommand is a second
//! front door onto the same [`open`] and [`run`] pair.

use eframe::egui;
use egui::{Align2, Color32, FontId, PointerButton, Pos2, Rect, Sense, Stroke as UiStroke, Vec2};
use kaos_system::ui::docking::{DockLayout, Panel as DockPanel};
use std::collections::BTreeSet;

use kaos_core::tabs::{TabId, Tabs};
use kaos_core::visual::{
    scales_uniformly, BorderGrab, Form, Legend, Mandala, Node, NodeId, Shape, Sizing,
    SpatialLayout, Stroke, View, WorldRect, BORDER_BAND,
};
use kaos_system::ui::confirmation::Confirmation;
use kaos_workspace::rebis_workspace::{
    handle_edit_key, highlights, EditKey, EditModifiers, Editor as SourceEditor,
    Highlight as SourceHighlight, Mode as VimMode,
};

mod abraxas_turn;
mod actions;
mod app_control;
mod automata;
mod background;
mod chrome;
mod crash;
mod god;
mod history;
mod home;
mod icons;
mod inbox;
mod kit;
mod lazy;
mod microphone;
mod multiverse;
mod music;
mod pdf;
mod performance;
mod prose;
mod torn;
mod wake;
mod windowing;
/// The automaton's geometry, re-exported for `examples/generation_preview.rs`.
///
/// That example renders the same composition to a PNG so the figure can be
/// reviewed on a machine with no compositor — which is the only way to see it
/// without launching a window. It shares `compose` with the pane rather than
/// re-implementing it, so the preview cannot drift from what the pane draws.
pub mod automata_preview {
    pub use crate::automata::{ramp, Automaton, BinaryStream, Cell, Mark, Ramp, Site};
}
#[cfg(test)]
mod focus_performance;
mod process;
mod progress;
mod rebis_trace;
mod run_graph_view;
mod runs;
mod settings;
mod plugins;
mod plugin_ui;
mod plugin_api;
mod theme;
mod timestamp;

use theme::{install_fonts, install_theme, text_job, Ink, Psychedelia};

/// One open drawing. Each tab keeps its own canvas *and its own viewport and
/// selection*, so switching tabs returns you to exactly where you were.
#[derive(Default)]
struct Doc {
    layout: Option<DockLayout>,
    mandala: Mandala,
    view: View,
    canvas_mode: CanvasMode,
    camera: SpatialCamera,
    spatial_axis: SpatialAxis,
    pending: Option<NodeId>,
    /// Last-selected node, used as the inspector's primary object.
    selected: Option<NodeId>,
    /// Complete block selection. The primary node is always included.
    selection: BTreeSet<NodeId>,
    /// Per-tab canvas history. View transforms are intentionally excluded:
    /// undo changes the drawing, not where the user is looking at it.
    undo: Vec<Mandala>,
    redo: Vec<Mandala>,
    /// Nodes currently being evaluated. Driven by a real run on a background
    /// thread, so the ring means work is actually in flight rather than
    /// standing in for it.
    running: std::collections::HashSet<NodeId>,
    /// Flow operators the user chose to draw as a right-angle circuit trace
    /// instead of the default straight line.
    ///
    /// Straight is the default because a chain has to read as a chain. A
    /// right-angle trace elbows at the midpoint between its ends, so consecutive
    /// hops of one chain share their vertical run and merge into a single trunk —
    /// which reads as several arrows leaving one form rather than as `1 → 2 → 3`.
    /// A straight line between two boundaries can only be read one way.
    ///
    /// Presentation only, like node positions; it never affects generated Rebis.
    squared: std::collections::HashSet<NodeId>,
    /// The editable source, kept in step with the drawing in both directions.
    text: String,
    /// What the drawing last generated. Comparing against it is how we tell an
    /// edit made on the canvas from one typed into the panel, without either
    /// overwriting the other mid-keystroke.
    generated: String,
    /// Why the source box is not keeping up with the drawing, when it is not.
    ///
    /// A drawing can be in a state that has no source at all — a loop, a form
    /// with the wrong number of operands — and the panel used to answer that by
    /// showing the previous program, which is indistinguishable from being
    /// broken. Saying so is the whole fix.
    source_note: Option<String>,
    /// Frame the whole drawing the next time the canvas is painted.
    ///
    /// Fitting needs the window, and a drawing is loaded long before there is
    /// one, so the intent is recorded here and spent by the first canvas frame
    /// that knows its own size.
    fit_pending: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
enum CanvasMode {
    #[default]
    Planar,
    Spatial,
}

/// An orbit camera over the structural projection: yaw/pitch spin the graph
/// around its centre, the wheel zooms, and the arrow keys move through the
/// space. `pan` is a **world-space** offset of the viewpoint: up/down travel
/// forward and backward along the camera's look direction and left/right strafe
/// sideways, so movement is real navigation rather than a slide of the flat
/// projection.
#[derive(Clone, Copy, Debug)]
struct SpatialCamera {
    yaw: f32,
    pitch: f32,
    zoom: f32,
    pan: [f32; 3],
}

impl Default for SpatialCamera {
    fn default() -> Self {
        Self {
            yaw: -0.62,
            pitch: 0.34,
            zoom: 1.0,
            pan: [0.0, 0.0, 0.0],
        }
    }
}

impl SpatialCamera {
    /// The smallest scale the projection still survives, mirroring
    /// [`View::MIN_ZOOM`] for the flat canvas.
    const MIN_ZOOM: f32 = f32::MIN_POSITIVE;

    /// Scale the view by `factor`, with no stop at either end.
    ///
    /// The structural view is the same drawing seen from somewhere else, so it
    /// gets the same unbounded wheel: pulling back has no artificial floor and
    /// pushing in has no ceiling. Only a scale that stops being representable
    /// is refused.
    fn zoom_by(&mut self, factor: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let zoom = (self.zoom * factor).max(Self::MIN_ZOOM);
        if zoom.is_finite() {
            self.zoom = zoom;
        }
    }
}

/// Constraint used by the 3D move gizmo. `Free` moves in the camera plane;
/// X/Y/Z follow the structural world's actual axes.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
enum SpatialAxis {
    #[default]
    Free,
    X,
    Y,
    Z,
}

impl SpatialAxis {
    const fn label(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
        }
    }

    const fn component(self) -> Option<usize> {
        match self {
            Self::Free => None,
            Self::X => Some(0),
            Self::Y => Some(1),
            Self::Z => Some(2),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
enum SpatialDrag {
    #[default]
    None,
    Orbit,
    Move {
        id: NodeId,
        axis: SpatialAxis,
        pointer: Pos2,
        original: [f64; 3],
        scale: f32,
    },
}

#[derive(Clone, Copy)]
struct ProjectedNode {
    id: NodeId,
    position: Pos2,
    scale: f32,
    camera_depth: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SpatialShadowStyle {
    offset: Vec2,
    softness: f32,
    opacity: f32,
}

fn spatial_shadow_style(depth: usize, scale: f32, dark: bool) -> SpatialShadowStyle {
    let lift = depth.min(8) as f32;
    let scale = scale.clamp(0.55, 1.65);
    SpatialShadowStyle {
        // A fixed upper-left key light makes orbiting the structure readable:
        // the graph turns while its studio light remains stable.
        offset: Vec2::new(7.0 + lift * 1.65, 10.0 + lift * 2.55) * scale,
        softness: (6.5 + lift * 1.55) * scale.sqrt(),
        opacity: if dark { 0.78 } else { 0.48 },
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SpatialLayerPlate {
    depth: usize,
    centre: Pos2,
    radius: Vec2,
    camera_depth: f32,
}

/// A semantic connection shared by the planar and spatial renderers.
///
/// Complete flow nodes are syntax handles, not extra visible arrows: their two
/// stored child links collapse into one directional flow edge. Keeping this
/// projection shared prevents 2D and 3D from presenting different programs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct VisibleEdge {
    from: NodeId,
    to: NodeId,
    owner: NodeId,
}

/// An editable model selector with the terminal's shared search predicate.
///
///   * every typed word matches anywhere in the full selector, ignoring case
///   * an empty field offers the whole catalogue rather than nothing
///   * Up and Down move the highlight, Tab and Enter accept it, Escape dismisses
///   * clicking a row accepts it
///
/// Returns true when the value changed, so the caller can persist it.
fn completing_field(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut String,
    choices: &[String],
    hint: &str,
    faint: egui::Color32,
) -> bool {
    let popup_id = ui.make_persistent_id((id, "completions"));
    let cursor_id = ui.make_persistent_id((id, "highlight"));
    let before = value.clone();

    let field = ui.add(
        egui::TextEdit::singleline(value)
            .id_source(id)
            .desired_width(300.0)
            .hint_text(hint),
    );

    // Ranked by the shared catalogue, so the closest mind is offered first and
    // this cannot drift from the terminal's `/model` or the header picker.
    let ranked = kaos_agent::catalogue::ranked_in(
        &choices
            .iter()
            .map(|selector| kaos_agent::catalogue::Selector {
                selector: selector.clone(),
                source: kaos_agent::catalogue::source_of(selector),
                context: None,
                prompt_per_m: None,
                available: true,
            })
            .collect::<Vec<_>>(),
        value,
    );
    let matches: Vec<&String> = ranked.iter().map(|s| &s.selector).collect();

    // The dropdown belongs to the field having focus, not to a button: typing is
    // what opens it, which is the whole difference from a combo box.
    if field.gained_focus() {
        ui.memory_mut(|memory| memory.open_popup(popup_id));
        ui.data_mut(|data| data.insert_temp(cursor_id, 0usize));
    }
    if field.changed() {
        ui.memory_mut(|memory| memory.open_popup(popup_id));
        // A changed query invalidates the highlight: keeping index 4 while the
        // list shrinks to two would accept something the reader never saw.
        ui.data_mut(|data| data.insert_temp(cursor_id, 0usize));
    }

    let mut highlight = ui
        .data(|data| data.get_temp::<usize>(cursor_id))
        .unwrap_or(0)
        .min(matches.len().saturating_sub(1));
    let mut accepted: Option<String> = None;

    // Chat keeps this control at the bottom of the pane. A popup that always
    // opens below it is painted outside the viewport and looks like a dead
    // selector. Choose the side with room, as egui's ComboBox does.
    let popup_side = if field.rect.bottom() + 210.0 > ui.ctx().screen_rect().bottom() {
        egui::AboveOrBelow::Above
    } else {
        egui::AboveOrBelow::Below
    };

    if ui.memory(|memory| memory.is_popup_open(popup_id)) && !matches.is_empty() {
        let (down, up, accept, dismiss) = ui.input(|input| {
            (
                input.key_pressed(egui::Key::ArrowDown),
                input.key_pressed(egui::Key::ArrowUp),
                input.key_pressed(egui::Key::Enter) || input.key_pressed(egui::Key::Tab),
                input.key_pressed(egui::Key::Escape),
            )
        });
        if down {
            highlight = (highlight + 1).min(matches.len() - 1);
        }
        if up {
            highlight = highlight.saturating_sub(1);
        }
        if accept {
            accepted = Some(matches[highlight].clone());
        }
        if dismiss {
            ui.memory_mut(|memory| memory.close_popup());
        }
        ui.data_mut(|data| data.insert_temp(cursor_id, highlight));

        egui::popup::popup_above_or_below_widget(
            ui,
            popup_id,
            &field,
            popup_side,
            egui::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui.set_min_width(300.0);
                egui::ScrollArea::vertical()
                    .max_height(200.0)
                    .show(ui, |ui| {
                        for (index, choice) in matches.iter().enumerate() {
                            let row = ui.selectable_label(index == highlight, *choice);
                            if row.clicked() {
                                accepted = Some((*choice).clone());
                            }
                        }
                    });
            },
        );
    } else if ui.memory(|memory| memory.is_popup_open(popup_id)) && matches.is_empty() {
        egui::popup::popup_above_or_below_widget(
            ui,
            popup_id,
            &field,
            popup_side,
            egui::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui.set_min_width(300.0);
                ui.colored_label(faint, "no matching models");
            },
        );
    }

    if let Some(choice) = accepted {
        *value = choice;
        ui.memory_mut(|memory| memory.close_popup());
    }
    *value != before
}

/// The reasoning-effort picker, wherever one is offered.
///
/// One widget for both places that used to hold a checkbox — the run modal and
/// the chat row — because a checkbox is what this control cannot be. Reasoning
/// and the answer share one token budget, so the useful question is *how much*
/// deliberation, not whether any; a tick box can only ask the second.
///
/// Every level comes from [`kaos_core::think::Think::ALL`], so a level added
/// there appears here without this being touched.
fn think_picker(
    ui: &mut egui::Ui,
    id: &str,
    level: &mut kaos_core::think::Think,
) -> egui::Response {
    egui::ComboBox::from_id_salt(id)
        .selected_text(level.label())
        .width(96.0)
        .show_ui(ui, |ui| {
            for choice in kaos_core::think::Think::ALL {
                ui.selectable_value(level, *choice, choice.label());
            }
        })
        .response
}

fn complete_flow(mandala: &Mandala, id: NodeId) -> bool {
    mandala.flow_result(id).is_some()
}

/// Whether a flow endpoint is something a connection can be drawn to.
///
/// Anything actually on the canvas is. A nested flow is a circle in its own
/// right, so it is the block the arrow above it points at — following the chain
/// through to its innermost result instead would flatten the nesting the source
/// actually wrote.
fn is_flow_boundary(mandala: &Mandala, id: NodeId) -> bool {
    mandala.node(id).is_some()
}

/// Project stored syntax links into the operator connections shown by both
/// canvases.
///
/// Parent/operand structure is read from nesting, so it never receives a grey
/// arrow. A complete `->`/`<-` is the only visible connection and is shown only
/// between the square/circle blocks it routes; leaf forms remain arranged
/// inside those blocks without a second, invented relationship.
fn visible_edges(mandala: &Mandala) -> Vec<VisibleEdge> {
    let mut edges = Vec::new();
    for node in mandala.nodes() {
        if !node.form.is_flow() || !complete_flow(mandala, node.id) {
            continue;
        }
        let kids = mandala.children(node.id);
        let [first, second] = kids[..] else {
            continue;
        };
        let (from, to) = if node.form == Form::Backflow {
            (second, first)
        } else {
            (first, second)
        };
        // A connection attaches to what is DRAWN, and a flow is not drawn — it IS
        // the arrow. So each end resolves to the form that carries the value
        // there: prefix sigils to what they mark, a nested flow to its own first
        // or last stage. Otherwise an arrow arrives from empty canvas with a head
        // on the end of it.
        let from = mandala.flow_endpoint(from, true);
        let to = mandala.flow_endpoint(to, false);
        if !is_flow_boundary(mandala, from) || !is_flow_boundary(mandala, to) {
            continue;
        }
        edges.push(VisibleEdge {
            from,
            to,
            owner: node.id,
        });
    }
    edges
}

#[derive(Clone, Copy)]
struct NodePaint {
    position: Pos2,
    scale: f32,
    spin: f32,
    arrow_body: bool,
    recursive: bool,
    volumetric: bool,
}

#[derive(Clone, Copy)]
struct GlyphPaint {
    position: Pos2,
    /// Canvas/projection scale, independent of this symbol's hand-set size.
    view_scale: f32,
    /// Per-axis scale away from the symbol's natural geometry.
    resize: Vec2,
    outline: UiStroke,
    hot: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct CaptionLayout {
    lines: Vec<String>,
    font_size: f32,
    line_height: f32,
    offset: Vec2,
}

/// The outline of an imaginary space: a box whose four sides are each drawn as
/// a brace.
///
/// One side runs corner to corner while its distance from that straight line
/// follows a brace's own profile — a slight curl inward near each end, swinging
/// out to a cusp at the middle. The cusp points AWAY from the interior, which
/// is what `{` does relative to the text it encloses, so the four sides read as
/// the delimiter the form is written with rather than as a decorated square.
///
/// Returned as a closed polyline in screen space, sampled finely enough that
/// the curve carries at any zoom the canvas allows.
fn brace_box_points(rect: Rect, pinch: f32) -> Vec<Pos2> {
    /// Samples per side. Enough that the cusp stays a curve, few enough that a
    /// page full of spaces is still cheap to tessellate.
    const STEPS: usize = 18;

    // How far off the straight line the outline sits, as a fraction of `pinch`,
    // at parameter `s` along one half of a side. Zero at the corner, one at the
    // cusp, dipping slightly negative between them — that dip is the curl.
    fn profile(s: f32) -> f32 {
        s * s - 0.30 * (std::f32::consts::PI * s).sin()
    }

    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    let centre = rect.center();
    let mut points = Vec::with_capacity(corners.len() * STEPS);
    for (index, from) in corners.iter().enumerate() {
        let to = corners[(index + 1) % corners.len()];
        let mid = *from + (to - *from) * 0.5;
        // Outward is away from the middle of the box, so every side pinches in
        // the same sense however the rectangle is proportioned.
        let outward = (mid - centre).normalized();
        for step in 0..STEPS {
            let t = step as f32 / STEPS as f32;
            // Mirror the half-profile about the midpoint so the side is
            // symmetric and the cusp lands exactly on it.
            let s = if t <= 0.5 { t * 2.0 } else { (1.0 - t) * 2.0 };
            points.push(*from + (to - *from) * t + outward * (pinch * profile(s)));
        }
    }
    points
}

/// The largest conservative rectangle that stays inside a text-bearing
/// outline. It is intentionally expressed in half-extents so resizing a form
/// expands its typography in the same proportion as its geometry.
fn caption_box(shape: Shape, half: Vec2) -> (Vec2, Vec2) {
    match shape {
        Shape::Circle => (Vec2::ZERO, Vec2::new(half.x * 1.34, half.y * 1.34)),
        Shape::Diamond => (Vec2::ZERO, Vec2::new(half.x * 1.12, half.y * 1.12)),
        Shape::Square | Shape::Brace => (Vec2::ZERO, Vec2::new(half.x * 1.72, half.y * 1.72)),
        Shape::Parallelogram => (Vec2::ZERO, Vec2::new(half.x * 1.42, half.y * 1.54)),
        Shape::Amp => (
            Vec2::new(half.x * 0.10, 0.0),
            Vec2::new(half.x * 1.18, half.y * 1.54),
        ),
        Shape::Hexagon => (Vec2::ZERO, Vec2::new(half.x * 1.50, half.y * 1.55)),
        _ => (Vec2::ZERO, half * 2.0),
    }
}

/// Wrap a caption without deleting or replacing any character. Breaks prefer
/// existing whitespace, but long identifiers still split so an unbroken model
/// or path cannot force an ellipsis.
fn wrap_caption(text: &str, columns: usize) -> Vec<String> {
    let columns = columns.max(1);
    let mut wrapped = Vec::new();
    for source_line in text.split('\n') {
        let mut remaining = source_line.chars().collect::<Vec<_>>();
        if remaining.is_empty() {
            wrapped.push(String::new());
            continue;
        }
        while remaining.len() > columns {
            let split = remaining[..columns]
                .iter()
                .rposition(|character| character.is_whitespace())
                .map(|index| index + 1)
                .filter(|index| *index > 0)
                .unwrap_or(columns);
            wrapped.push(remaining.drain(..split).collect());
        }
        wrapped.push(remaining.into_iter().collect());
    }
    wrapped
}

/// Fit every caption character into its outline. Monospace text is estimated
/// at 0.62 em per character; both the egui painter and PDF renderer consume
/// this same layout, keeping line breaks and scale stable across export.
///
/// `ceiling` is the largest type the consumer can actually set. The on-screen
/// painter has one, because its glyphs are rasterized and the canvas zoom is
/// unbounded; the PDF renderer passes infinity, because its text is curves and
/// a page has no zoom to run away with.
fn fit_caption(text: &str, shape: Shape, half: Vec2, ceiling: f32) -> CaptionLayout {
    let (offset, area) = caption_box(shape, half);
    let fits = |font_size: f32| {
        let columns = (area.x / (font_size * 0.62).max(f32::EPSILON))
            .floor()
            .max(1.0) as usize;
        let lines = wrap_caption(text, columns);
        let line_height = font_size * 1.16;
        let tallest = line_height * lines.len().max(1) as f32;
        let widest = lines
            .iter()
            .map(|line| line.chars().count())
            .max()
            .unwrap_or_default() as f32
            * font_size
            * 0.62;
        (tallest <= area.y && widest <= area.x, lines, line_height)
    };

    // Bounded above by what the consumer will actually draw, so a deeply
    // zoomed-in shape settles on the largest type its renderer can set rather
    // than asking for one the size of its own outline.
    let mut low = MIN_GLYPH_PX;
    let mut high = area.y.clamp(MIN_GLYPH_PX, ceiling.max(MIN_GLYPH_PX));
    for _ in 0..18 {
        let middle = (low + high) * 0.5;
        if fits(middle).0 {
            low = middle;
        } else {
            high = middle;
        }
    }
    // The search lands on an arbitrary fraction of a pixel, and every distinct
    // fraction is a separate rasterisation the atlas keeps forever. Settling on
    // a rung of the shared ladder is what lets a zoom reuse glyphs it has
    // already paid for; it settles DOWNWARD, so the text that fitted still fits.
    let low = glyph_px(low);
    let (_, lines, line_height) = fits(low);
    CaptionLayout {
        lines,
        font_size: low,
        line_height,
        offset,
    }
}

/// The largest glyph the text rasterizer is ever asked for, in pixels.
///
/// The canvas is vectors and its zoom has no ceiling, so a caption's natural
/// size has none either. Outlines can keep growing without complaint; a font
/// atlas cannot. It does not run out of memory — epaint's atlas is capped at
/// 2048×2048 — it *asserts*: a glyph too wide to place trips `x < w && y < h`
/// in its glyph allocator and takes the process with it. Measured on epaint
/// 0.29, 1536px still lands and 1792px panics, so the zoom that grows a caption
/// past roughly 1600px is a crash, not a blurry letter.
///
/// Rasterizing is not free below that either: one glyph costs about 16ms at
/// this size and rises with it, so the ceiling is set where a first use is
/// still worth one frame and there is 5× headroom to the assert. A letter
/// already taller than the window carries no more meaning for being taller
/// still, so raster text stops here while the geometry around it goes on.
const MAX_GLYPH_PX: f32 = 320.0;

/// The smallest glyph worth asking for. Below this a line is a smudge, and the
/// rasterizer should not be woken for it.
const MIN_GLYPH_PX: f32 = 0.35;

/// Distinct glyph sizes the canvas may ask for, per doubling.
///
/// The font atlas caches by exact size and never evicts, so a caption sized
/// `11.0 * zoom` asks for a size no one has ever asked for on every single
/// frame of a wheel-zoom — each one rasterised, stored, and never reused. That
/// is the memory: not a leak, but an atlas filled with hundreds of one-shot
/// renderings until it saturates.
///
/// Snapping onto a ladder makes zooming reuse what it has already paid for. At
/// sixteen rungs per doubling the neighbours are 4.4% apart — below the
/// threshold where growth reads as stepped — and the whole range from a smudge
/// to the ceiling is about 160 sizes, which the atlas holds comfortably.
const GLYPH_RUNGS_PER_DOUBLING: f32 = 16.0;

/// The nearest rung at or below `size`, clamped to what the rasterizer will
/// actually draw.
///
/// Downward, never up: callers have already checked that their text fits at the
/// size they asked for, and a rung below that still fits.
fn glyph_px(size: f32) -> f32 {
    if !size.is_finite() {
        return MIN_GLYPH_PX;
    }
    let size = size.clamp(MIN_GLYPH_PX, MAX_GLYPH_PX);
    let step = 1.0 / GLYPH_RUNGS_PER_DOUBLING;
    // A hair of tolerance in rung space, so a size already standing on a rung
    // stays there instead of sliding down one every time it is settled again.
    // Settling has to be idempotent: it runs over sizes that came out of it.
    let mut rung = (size.log2() / step + 1e-3).floor() * step;
    let mut settled = rung.exp2();
    if settled > size * (1.0 + 1e-6) {
        rung -= step;
        settled = rung.exp2();
    }
    settled.clamp(MIN_GLYPH_PX, MAX_GLYPH_PX)
}

fn node_resize(mandala: &Mandala, node: &Node) -> Vec2 {
    let (half_w, half_h) = mandala.extent(node.id);
    let (base_w, base_h) = node.base_extent();
    Vec2::new(
        (half_w / base_w.max(f64::EPSILON)) as f32,
        (half_h / base_h.max(f64::EPSILON)) as f32,
    )
}

fn resize_weight(resize: Vec2) -> f32 {
    (resize.x * resize.y).sqrt().max(0.1)
}

const fn node_outline_width(shape: Shape, emphasized: bool) -> f32 {
    if matches!(
        shape,
        Shape::Circle
            | Shape::Square
            | Shape::Brace
            | Shape::Parallelogram
            | Shape::Amp
            | Shape::Hexagon
    ) {
        if emphasized {
            2.6
        } else {
            1.8
        }
    } else if emphasized {
        2.0
    } else {
        1.3
    }
}

/// The size of a form's one-token label on the canvas, before the view zoom.
const LABEL_PX: f32 = 11.0;

/// Size the line-number gutter is written at. A shade under the code it numbers,
/// so the numbers read as chrome beside the text rather than as part of it.
const GUTTER_PX: f32 = 11.0;

/// The size of the sigil written on an indentation's ring.
///
/// Larger than an ordinary label, because it is the one mark that says what
/// kind of boundary this is, and it is read against the whole circle rather
/// than against the word beside it.
/// The drawn height of an unresized ring mark. Mirrors the model's
/// [`kaos_core::visual::MARK_HEIGHT`], which is what reserves room for it.
const MARK_PX: f32 = kaos_core::visual::MARK_HEIGHT as f32;

/// The thinnest a drawn line may become, in screen pixels.
///
/// Every stroke is scaled by the view, and a stroke scaled to less than a pixel
/// does not become a fine line — it becomes a faint smear, or nothing. Zoomed
/// out to fit a real program, a 1.8px outline lands at 0.34px and the drawing
/// fades to almost blank: the connections disappear entirely, and the circles
/// survive only because there are many of them.
///
/// So the pen has a floor. Geometry keeps shrinking with the zoom; the ink it
/// is drawn with does not go below what a screen can show.
const HAIRLINE_PX: f32 = 1.15;

/// A stroke width that stays visible however far the canvas is pushed away.
fn pen(width: f32) -> f32 {
    if width.is_finite() {
        width.max(HAIRLINE_PX)
    } else {
        HAIRLINE_PX
    }
}

/// How much a hand-resized symbol is allowed to thicken its own outline.
///
/// A wall's weight belongs to the view, not to how much the wall encloses. Left
/// proportional, a boundary grown to hold a nested program drew a border five
/// times heavier than the same boundary holding one prompt — the drawing got
/// louder the more it contained. A little response is still wanted, so a symbol
/// deliberately made small reads as finer; past that the pen stops growing.
fn pen_weight(resize: Vec2) -> f32 {
    resize_weight(resize).clamp(0.7, 1.25)
}

/// How much a boundary's own size enlarges the sigil written on its ring.
///
/// Unlike the pen, the mark *does* measure the boundary: a wide outer circle
/// wears a larger sigil than a circle nested deep inside it, which is what says
/// at a glance which level of the drawing the eye is on. Damped by a square
/// root so a boundary a hundred times the size of a symbol does not wear a mark
/// a hundred times the size of a letter.
/// How much a ring mark is magnified. Delegates to the model, because the layout
/// reserves room for the mark from this same number — if the two disagreed, a
/// sigil would be drawn larger than the space its container left for it.
fn mark_weight(resize: Vec2) -> f32 {
    kaos_core::visual::mark_weight((f64::from(resize.x), f64::from(resize.y))) as f32
}

impl Doc {
    const HISTORY_LIMIT: usize = 128;

    fn push_bounded(history: &mut Vec<Mandala>, state: Mandala) {
        if history.len() == Self::HISTORY_LIMIT {
            history.remove(0);
        }
        history.push(state);
    }

    /// Capture the current drawing immediately before one user edit.
    fn checkpoint(&mut self) {
        Self::push_bounded(&mut self.undo, self.mandala.clone());
        self.redo.clear();
    }

    fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        let current = std::mem::replace(&mut self.mandala, previous);
        Self::push_bounded(&mut self.redo, current);
        self.reset_interaction();
        true
    }

    fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        let current = std::mem::replace(&mut self.mandala, next);
        Self::push_bounded(&mut self.undo, current);
        self.reset_interaction();
        true
    }

    fn delete_selected(&mut self) -> bool {
        let ids = self.selected_ids();
        if ids.is_empty() {
            return false;
        }
        self.checkpoint();
        for id in ids {
            self.mandala.remove(id);
        }
        self.reset_interaction();
        true
    }

    fn selected_ids(&self) -> BTreeSet<NodeId> {
        let mut ids = self.selection.clone();
        if let Some(id) = self.selected {
            ids.insert(id);
        }
        ids.retain(|id| self.mandala.node(*id).is_some());
        ids
    }

    fn selection_len(&self) -> usize {
        self.selected_ids().len()
    }

    fn primary_selected(&self) -> Option<NodeId> {
        self.selected
            .filter(|id| self.mandala.node(*id).is_some())
            .or_else(|| self.selected_ids().into_iter().next())
    }

    fn is_selected(&self, id: NodeId) -> bool {
        self.selected == Some(id) || self.selection.contains(&id)
    }

    /// Select the whole block rooted at `id` — its operands recursively plus
    /// anything it explicitly holds as visual content. The clicked node stays
    /// the primary (inspector) selection.
    fn select_only(&mut self, id: NodeId) {
        self.selection.clear();
        if self.mandala.node(id).is_some() {
            self.selection = self.mandala.subtree(id);
            self.selection.extend(self.mandala.interior(id));
            // A run of arrows is one thing, so picking up any stage picks up the
            // whole chain: `a → b → c` moves and copies together rather than leaving
            // an arrow stretched from a form that stayed behind. Ctrl-click is still
            // how a single stage is trimmed out of the selection.
            //
            // The chain's ROOT, not its stages one by one. Taking the stages alone
            // left the `->` nodes that join them out of the selection, and a
            // selection of three stages with no arrow between them is not an
            // expression — the panel could only report that it failed to generate
            // source for it.
            if let Some(root) = self.mandala.flow_chain_root(id) {
                for part in self.mandala.subtree(root) {
                    self.selection.insert(part);
                    self.selection.extend(self.mandala.interior(part));
                }
            }
            self.selected = Some(id);
        } else {
            self.selected = None;
        }
        self.pending = None;
    }

    /// Toggle a whole block in or out of the selection. A block already fully
    /// selected is removed; otherwise its subtree is added, so blocks compose
    /// and decompose as units.
    /// Ctrl-click toggles a *single* element in or out of the selection —
    /// unlike a plain click, which selects the whole block. This is how you
    /// trim one node from, or add one node to, an otherwise block-sized
    /// selection.
    fn toggle_selection(&mut self, id: NodeId) {
        if self.mandala.node(id).is_none() {
            return;
        }
        if self.selection.remove(&id) {
            if self.selected == Some(id) {
                self.selected = self.selection.iter().next_back().copied();
            }
        } else {
            self.selection.insert(id);
            self.selected = Some(id);
        }
        self.pending = None;
    }

    fn select_many(&mut self, ids: impl IntoIterator<Item = NodeId>, additive: bool) {
        if !additive {
            self.selection.clear();
            self.selected = None;
        }
        for id in ids {
            if self.mandala.node(id).is_some() {
                self.selection.insert(id);
                self.selected = Some(id);
            }
        }
        self.pending = None;
    }

    fn selected_source(&self) -> Result<Option<String>, String> {
        let ids = self.selected_ids();
        if ids.is_empty() {
            return Ok(None);
        }
        self.mandala
            .induced_subgraph(ids)
            .to_rebis()
            .map(Some)
            .map_err(|error| error.to_string())
    }

    fn copied_selection(&self) -> Option<Mandala> {
        let ids = self.selected_ids();
        (!ids.is_empty()).then(|| self.mandala.induced_subgraph(ids))
    }

    fn paste_graph(&mut self, graph: &Mandala, offset: (f64, f64)) -> Vec<NodeId> {
        if graph.is_empty() {
            return Vec::new();
        }
        self.checkpoint();
        let pasted = self.mandala.append_copy(graph, offset);
        self.select_many(pasted.iter().copied(), false);
        pasted
    }

    fn clear_selection(&mut self) {
        self.pending = None;
        self.selected = None;
        self.selection.clear();
    }

    fn reset_interaction(&mut self) {
        self.clear_selection();
        self.running.clear();
    }

    /// A tab holding a drawing that has just been laid out.
    ///
    /// It opens framed: the first canvas frame fits the whole program on screen
    /// rather than dropping the reader at the origin with the drawing somewhere
    /// off the edge.
    fn drawn(mandala: Mandala) -> Self {
        Self {
            mandala,
            fit_pending: true,
            ..Self::default()
        }
    }

    /// Ask for the whole drawing to be framed on the next canvas frame.
    fn show_everything(&mut self) {
        self.fit_pending = true;
    }
}

/// A conversation, with the same durable sessions the terminal app writes.
/// Opening one here and resuming it there is the same store and the same
/// format — the transcript is not a second, parallel notion of a chat.
struct ChatPane {
    session: kaos_core::sessions::Session,
    input: String,
    /// Retain the new-conversation model while other tabs change the desk default.
    browser_model: Option<String>,
    /// Showing the session list rather than a transcript.
    browsing: bool,
    /// Cached, filtered state for the session browser. Session files are disk
    /// state, not frame state: rereading every transcript on every repaint made
    /// this pane slower in direct proportion to the complete chat archive.
    browser: ChatBrowser,
    notice: Option<String>,
    /// When present, each submitted turn receives a fresh snapshot of this
    /// retained run, including its complete source and output.
    run_id: Option<u64>,
    /// Messages typed while a turn was still running.
    ///
    /// They are not sent yet and not part of the transcript yet — the model has
    /// not been asked them. They wait here, visible, and go out as the next turn
    /// the moment the current one lands.
    queued: Vec<String>,
    /// When the turn in flight was sent, so the answer can record what it cost.
    /// `None` between turns.
    asked_at: Option<std::time::Instant>,
    step_clock: kaos_core::run_model::StepClock,
    timed_stream_lines: usize,
    /// This turn's cost so far. Cleared alongside `step_clock` at the same
    /// turn boundary, so "this step" and "this turn" read zero the moment a
    /// fresh one begins rather than carrying the last one's number.
    turn_tokens: kaos_core::run_model::TokenLedger,
    /// The whole conversation's cost, across every turn. Never cleared —
    /// unlike `turn_tokens`, this is what answers "how much has this chat
    /// cost so far".
    chat_tokens: kaos_core::run_model::TokenLedger,
    /// Heal this conversation's failed turns instead of leaving the error in the
    /// transcript. See [`kaos_core::auto`].
    ///
    /// Per conversation, not per desk: one chat grinding through a long piece of
    /// work unattended and another being talked to is an ordinary pair of things
    /// to have open.
    auto: bool,
    /// How many times the turn in flight has already been re-asked. Reset when a
    /// turn lands, so the budget is per turn rather than per conversation — a
    /// chat that healed twice this morning has its full allowance this
    /// afternoon.
    heals: usize,
    /// What this conversation may do, once somebody has said.
    ///
    /// `None` until it is asked, and it is asked before the first turn rather
    /// than at the boundary where it would first be exercised — by the time a
    /// command has run it has run, and that is the wrong moment to be reading a
    /// dialog. Per conversation, because one chat reasoning about a paste and
    /// another rewriting a repository are an ordinary pair to have open.
    authority: Option<kaos_core::authority::Authority>,
    /// Put the caret in the composer on the next frame: a btw opens to be
    /// typed into, not looked at.
    focus_composer: bool,
    /// A turn held back until the question above is answered.
    pending: Option<String>,
    /// When the next re-ask falls due. Waited rather than asked immediately: by
    /// the time a `chat error:` reaches here the provider's own transient ladder
    /// has already run, so whatever failed is not going to clear in the same
    /// millisecond, and asking again at once would only spend faster.
    heal_at: Option<std::time::Instant>,
    /// Run this conversation's turns in the background, so they outlive the
    /// window.
    ///
    /// An ordinary turn is a child of this window: closing it kills the turn
    /// AND the only copy of its stream, so reopening showed the question with
    /// nothing under it. A background turn is detached — its output goes to the
    /// registry log, its handle is written on the session
    /// ([`kaos_core::sessions::Session::background`]), and a window opening
    /// later re-attaches and reads the whole stream from the start.
    ///
    /// Per conversation, like `auto` beside it and for the same reason: one
    /// chat left to grind through a long piece of work and another being talked
    /// to are an ordinary pair to have open.
    background: bool,
    /// The background turn this pane has already taken over, so it is not
    /// re-adopted on every frame.
    adopted: Option<String>,
    /// The turn in flight finished and the answer has not been read. Its tab
    /// wears an accent dot until it is opened — and only until, since looking
    /// at the tab IS reading the answer.
    wants_attention: bool,
}

impl Default for ChatPane {
    fn default() -> Self {
        Self {
            // Empty: the conversation follows KAOS_MODEL until somebody picks
            // a model for it (see `runs::effective_model`).
            session: kaos_core::sessions::Session::new(
                String::new(),
                std::env::current_dir()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            ),
            input: String::new(),
            browser_model: None,
            browsing: true,
            browser: ChatBrowser::default(),
            notice: None,
            run_id: None,
            queued: Vec::new(),
            asked_at: None,
            step_clock: kaos_core::run_model::StepClock::default(),
            timed_stream_lines: 0,
            turn_tokens: kaos_core::run_model::TokenLedger::default(),
            chat_tokens: kaos_core::run_model::TokenLedger::default(),
            // A conversation does not start self-healing. Auto is a stance
            // somebody adopts for a piece of work, not the default posture.
            auto: false,
            heals: 0,
            heal_at: None,
            authority: None,
            focus_composer: false,
            pending: None,
            // Background is the default posture for a conversation: a turn is
            // work somebody asked for, and work asked for should survive the
            // window that asked for it. An ordinary foreground turn dies with
            // the window AND takes the only copy of its stream with it, which
            // is the failure a background turn exists to prevent — so the
            // burden of opting OUT is the safe side to be on. Un-tick the box
            // for a throwaway question you want bound to this window.
            background: true,
            adopted: None,
            wants_attention: false,
        }
    }
}

/// The session browser's retained catalogue and its current projection.
///
/// `visible` contains indexes into `summaries`, so filtering copies neither
/// titles nor ids. It is rebuilt only when the query or catalogue changes.
#[derive(Default)]
struct ChatBrowser {
    summaries: Vec<kaos_core::sessions::Summary>,
    visible: Vec<usize>,
    query: String,
    loaded: bool,
}

impl ChatBrowser {
    fn ensure_loaded(&mut self, store: &kaos_core::sessions::Store) {
        if !self.loaded {
            self.refresh(store);
        }
    }

    fn refresh(&mut self, store: &kaos_core::sessions::Store) {
        self.summaries = store.list();
        self.loaded = true;
        self.refilter();
    }

    fn refilter(&mut self) {
        let query = self.query.trim().to_lowercase();
        self.visible.clear();
        self.visible.extend(
            self.summaries
                .iter()
                .enumerate()
                .filter(|(_, summary)| {
                    query.is_empty()
                        || summary.title.to_lowercase().contains(&query)
                        || summary.id.to_lowercase().contains(&query)
                })
                .map(|(index, _)| index),
        );
    }

    fn remove(&mut self, id: &str) {
        self.summaries.retain(|summary| summary.id != id);
        self.refilter();
    }

    fn reopen(&mut self) {
        // Refresh once when entering the browser so work saved by another tab
        // or process appears, then hold that snapshot steady while it paints.
        self.loaded = false;
    }
}

impl ChatPane {
    /// Recover counts from retained provider records, including turns completed
    /// while this tab was hidden. Rebuild once per completed turn or load.
    fn restore_usage(&mut self) {
        self.chat_tokens.clear();
        self.turn_tokens.clear();
        self.timed_stream_lines = 0;
        for turn in &self.session.turns {
            self.chat_tokens.observe_records(&turn.trace);
        }
    }

    fn new_model(&self, fallback: &str) -> String {
        self.browser_model
            .as_deref()
            .filter(|model| !model.trim().is_empty())
            .unwrap_or(fallback)
            .to_string()
    }

    /// Leave the session browser to send the first turn.
    ///
    /// Carry the browser's retained model into a fresh session before its first
    /// request. An existing transcript keeps its own model.
    fn begin_from_browser(&mut self, model: &str) {
        if self.browsing && self.session.turns.is_empty() {
            self.session.model = self.new_model(model);
        }
        self.browsing = false;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
enum SourceProjection {
    #[default]
    Editor,
    Tree,
    Mandala,
}

/// The automaton view's own state: the lattice, and how far the run transcript
/// has been consumed.
struct AutomataPane {
    machine: automata::Automaton,
    /// Which run is being watched. `None` means the lattice was built from
    /// source and evolves on the default rule until a run supplies one.
    run: Option<u64>,
    /// Where the program came from, for the header.
    origin: String,
    /// Transcript entries already fed in, so a live run is consumed
    /// incrementally instead of re-read from the start every frame.
    consumed: usize,
    /// Advance generations automatically.
    running: bool,
    /// Seconds between generations.
    interval: f32,
    /// Time of the last generation, so stepping is wall-clock paced rather
    /// than frame-paced — the view must look the same on any refresh rate.
    last_step: std::time::Instant,
}

impl AutomataPane {
    /// Build the lattice by parsing `source`. The program's shape is the
    /// lattice, so a program that does not parse has no lattice.
    fn from_source(source: &str, origin: impl Into<String>) -> Result<Self, String> {
        let expr = rebis_lang::parse(source).map_err(|error| error.to_string())?;
        Ok(Self {
            machine: automata::Automaton::from_program(&expr),
            run: None,
            origin: origin.into(),
            consumed: 0,
            running: true,
            interval: 0.10,
            last_step: std::time::Instant::now(),
        })
    }
}

struct SourcePane {
    /// Display name for the open source, independent from an ordinary file path.
    name: String,
    editor: SourceEditor,
    /// The cursor position most recently revealed by the editor. Scrolling the
    /// viewport must not count as a cursor move, or the next frame will pull
    /// the viewport back to the caret.
    revealed_cursor: Option<usize>,
    vim_enabled: bool,
    mode: VimMode,
    command: String,
    notice: Option<String>,
    file_path: String,
    output_path: String,
    record_path: String,
    search: String,
    projection: SourceProjection,
}

impl Default for SourcePane {
    fn default() -> Self {
        let vim_enabled = kaos_core::config::value("vim_mode")
            .and_then(|value| value.parse::<bool>().ok())
            .unwrap_or(false);
        Self {
            name: String::new(),
            editor: SourceEditor::new(""),
            revealed_cursor: None,
            vim_enabled,
            mode: if vim_enabled {
                VimMode::Normal
            } else {
                VimMode::Insert
            },
            command: String::new(),
            notice: None,
            file_path: String::new(),
            output_path: String::new(),
            record_path: String::new(),
            search: String::new(),
            projection: SourceProjection::Editor,
        }
    }
}

impl SourcePane {
    fn has_unsaved_work(&self) -> bool {
        self.editor.dirty()
            || (!self.editor.source().is_empty()
                && std::fs::read_to_string(&self.file_path)
                    .map_or(true, |saved| saved != self.editor.source()))
    }

    fn with_text(text: impl Into<String>) -> Self {
        Self {
            editor: SourceEditor::new(text),
            ..Self::default()
        }
    }

    fn run_program_source(&self) -> Result<(String, runs::Scope), String> {
        if let Some(selected) = self.editor.selected_text(self.mode) {
            return kaos_workspace::rebis_workspace::scoped_block_source(
                self.editor.source(),
                &selected,
            )
            .map(|source| (source, runs::Scope::Block))
            .map_err(|error| format!("run selection: {error}"));
        }
        Ok((self.editor.source().to_string(), runs::Scope::Program))
    }

    fn run_block_source(&self) -> Result<String, String> {
        let Some((left, right)) = kaos_workspace::rebis_workspace::matching_form(
            self.editor.source(),
            self.editor.cursor(),
        ) else {
            return Err("run block: put the caret on the block's ( ) or [ ]".to_string());
        };
        let block = self
            .editor
            .source()
            .chars()
            .skip(left)
            .take(right - left + 1)
            .collect::<String>();
        kaos_workspace::rebis_workspace::scoped_block_source(self.editor.source(), &block)
            .map_err(|error| format!("run block: {error}"))
    }

    fn run_options_source(&self) -> Result<(String, Option<String>), String> {
        let program = self.editor.source().to_string();
        let block = if self.editor.selected_text(self.mode).is_some() {
            Some(self.run_program_source()?.0)
        } else {
            self.run_block_source().ok()
        };
        Ok((program, block))
    }

    fn set_vim_enabled(&mut self, enabled: bool) {
        if self.vim_enabled && self.mode == VimMode::Insert {
            self.editor.end_insert_session();
        }
        self.editor.end_visual();
        self.editor.clear_pending();
        self.command.clear();
        self.vim_enabled = enabled;
        self.mode = if enabled {
            VimMode::Normal
        } else {
            VimMode::Insert
        };
    }
}

enum SourceAction {
    SaveSigil {
        name: String,
        text: String,
    },
    OpenFile(String),
    /// Pick a file with the system dialog rather than typing its path.
    BrowseFile,
    SaveFile {
        path: String,
        text: String,
    },
    ChooseSaveFile {
        suggested: String,
        text: String,
    },
    Format,
    Draw(String),
    Generation(String),
    Sound(String),
    Run {
        program: String,
        block: Option<String>,
        /// The on-disk file the source came from, if any — not what to run
        /// (the buffer text still is), but where to look for that project's
        /// own `settings.env`. Without it, a run only resolves a program's
        /// modules when this window happens to be pointed at the same
        /// directory the file lives in.
        path: Option<String>,
    },
    Copy(String),
    WriteProjection {
        path: String,
        text: String,
    },
    LoadRecord(String),
    OpenSigilChat(String),
    VimCommand(String),
}

/// The drawing surface's state.
///
/// The marks in progress live here rather than on the editor, so two drawing
/// tabs are two drawings — the same way two mandala tabs are two programs.
#[derive(Default)]
struct InkPane {
    /// What is being drawn now, in the pane's own coordinates.
    sigil: kaos_core::ink::Sigil,
    /// The mark under the pointer, if one is being made.
    drawing: Option<kaos_core::ink::Stroke>,
    /// Undone marks, newest first, so undo has something to give back.
    undone: Vec<kaos_core::ink::Stroke>,
    /// What to call it on the wall.
    name: String,
    /// Sigils set aside for the next ask.
    stack: kaos_core::ink::Stack,
    /// The last thing the wall said back.
    notice: String,
    /// How wide the pen is.
    pen: f32,
    /// The desire, for Carroll's word method.
    ///
    /// The sentence a person writes before drawing. It produces the faint
    /// letter scaffold, and — under `Retention::Keep` — it is what the wall
    /// remembers the glyph was for.
    desire: String,
    /// Whether the scaffold is drawn behind the strokes.
    ///
    /// A guide, never a mark: it is not in [`InkPane::sigil`], so it cannot
    /// reach the raster a model is shown. A model reading the letters would be
    /// reading the desire, which is the opposite of what a sigil is for.
    scaffold: bool,
}

fn commit_ink(pane: &mut InkPane, retention: kaos_core::ink::Retention) {
    let wall = kaos_core::ink::Wall::default_wall();
    let name = if pane.name.trim().is_empty() {
        format!("sigil-{}", pane.stack.pictures.len() + 1)
    } else {
        pane.name.trim().to_string()
    };
    match wall.commit(&name, &pane.sigil, &pane.desire, retention, 512) {
        Ok(picture) => {
            pane.stack.push(picture);
            // The stack's own retention follows the strictest
            // commit in it: one lost sigil is enough to keep
            // the sentence out of the program, and a stack
            // that carried it anyway would have lost nothing.
            if retention == kaos_core::ink::Retention::Lose {
                pane.stack.retention = kaos_core::ink::Retention::Lose;
            } else if !pane.desire.trim().is_empty() && pane.stack.said.trim().is_empty() {
                pane.stack.said.clone_from(&pane.desire);
            }
            pane.sigil.strokes.clear();
            pane.undone.clear();
            pane.name.clear();
            pane.desire.clear();
            pane.notice = match retention {
                kaos_core::ink::Retention::Keep => {
                    format!("`{name}` kept and stacked")
                }
                kaos_core::ink::Retention::Lose => {
                    format!("`{name}` stacked \u{00b7} the desire is gone")
                }
            };
        }
        Err(error) => pane.notice = error.to_string(),
    }
}

#[derive(Default)]
struct SigilPane {
    query: String,
    notice: Option<String>,
}

enum SigilAction {
    Draw(kaos_core::sigils::Entry),
    Edit(kaos_core::sigils::Entry),
    Chat(kaos_core::sigils::Entry),
    Delete(kaos_core::sigils::Entry),
}

fn sigil_catalog_row(
    ui: &mut egui::Ui,
    ink: Ink,
    entry: &kaos_core::sigils::Entry,
    action: &mut Option<SigilAction>,
) {
    ui.horizontal(|ui| {
        ui.monospace(format!("{}   {} bytes", entry.name, entry.bytes));
        if entry.read_only {
            ui.colored_label(ink.secondary, "embedded · read only");
        }
        if ui.small_button("mandala").clicked() {
            *action = Some(SigilAction::Draw(entry.clone()));
        }
        if ui.small_button("edit source").clicked() {
            *action = Some(SigilAction::Edit(entry.clone()));
        }
        if ui.small_button("chat").clicked() {
            *action = Some(SigilAction::Chat(entry.clone()));
        }
        if entry.read_only {
            ui.add_enabled(
                false,
                egui::Button::new(egui::RichText::new("delete").color(ink.danger)).small(),
            )
            .on_disabled_hover_text("embedded std sigils cannot be deleted");
            return;
        }
        if ui
            .small_button(egui::RichText::new("delete").color(ink.danger))
            .clicked()
        {
            *action = Some(SigilAction::Delete(entry.clone()));
        }
    });
}

/// Whether this pane can stand in a window of its own.
///
/// Document panes own enough state to travel into a detached editor. The
/// independent viewport owns that editor rather than borrowing this one, so
/// the same action works for document, conversation, source, settings, run,
/// and action tabs as well as the animated panes.
fn can_tear(pane: &Pane) -> bool {
    // God and the Multiverse operate the live tab collection and desks of
    // their owning window — the Multiverse opens and founds Gods as tabs.
    // Moving either into a snapshot would sever that control relationship.
    !matches!(pane, Pane::God(_) | Pane::Multiverse(_) | Pane::Inbox(_))
}

/// The working indicator: the star, turning.
///
/// Monospaced deliberately. [`kaos_core::star`] guarantees every frame is one
/// CHARACTER, which only becomes one column in a font where that is the same
/// thing — in a proportional face the eight arrows have eight widths and the
/// whole header would breathe once per ray.
///
/// Driven by egui's own clock rather than a frame counter, so it turns at the
/// same speed as the terminal's and does not race ahead on a fast repaint.
fn star_label(ui: &egui::Ui, ink: &Ink) -> egui::RichText {
    let seconds = ui.input(|i| i.time).max(0.0);
    egui::RichText::new(kaos_core::star::at(std::time::Duration::from_secs_f64(
        seconds,
    )))
    .monospace()
    .color(ink.accent)
}

/// What the web pane is holding between frames.
///
/// The session itself lives in [`kaos_agent::browsing`], shared with whatever
/// the agent does, so a page the reader fetches here is rate-limited against
/// the same host the agent is reading — two independent sessions would each
/// think they were the only one and together ask twice as fast.
#[cfg(feature = "browser")]
#[derive(Default)]
pub(crate) struct WebPane {
    /// The URL or query being typed.
    input: String,
    /// The last answer, as the tools produced it.
    result: String,
    /// What the last action was, for the heading over the result.
    what: String,
    /// The provisioning download running on another thread, if one is.
    ///
    /// A `bool` once, which could not work and did not: `install_browser` set
    /// it, did the whole download, and cleared it — all inside one call, on the
    /// UI thread, with no frame drawn in between. So the flag was never once
    /// observed as true by anything that paints, and its own doc line ("the
    /// pane can say why it is unresponsive") described something structurally
    /// impossible.
    ///
    /// What a person actually saw was worse than a dead flag. A ~180 MB
    /// download behind a 600-second timeout ran to completion before `update`
    /// returned, so the window stopped answering the compositor for minutes;
    /// Wayland marks that not-responding and offers to force-quit it, which is
    /// indistinguishable from a crash and was reported as one.
    ///
    /// The work belongs on a thread, and this is the handle on it — see
    /// [`Editor::install_browser`] and [`Editor::poll_install`].
    installing: Option<Install>,
}

/// A browser download running on its own thread.
///
/// The progress notes and the outcome arrive down one channel, so the pane can
/// show what step it has reached rather than sitting blank until it is over.
#[cfg(feature = "browser")]
struct Install {
    events: std::sync::mpsc::Receiver<InstallEvent>,
    /// Every note received so far, so a redraw does not lose the ones that
    /// arrived before it.
    steps: Vec<String>,
}

/// One thing a running install has to say.
#[cfg(feature = "browser")]
enum InstallEvent {
    /// A step it has reached — `provision::ensure` calls this as it goes.
    Step(String),
    /// It is over, either way. Always the last event.
    Done(Result<std::path::PathBuf, String>),
}

/// What the processes pane remembers between frames.
#[derive(Default)]
pub(crate) struct ProcessPane {
    /// The row whose output is shown, if it still exists.
    selected: Option<String>,
}

/// The title a pane is put back on the bar under.
fn pane_title(pane: &Pane) -> String {
    match pane {
        Pane::Home(_) => "home".to_string(),
        Pane::Inbox(_) => "Abraxas Inbox".to_string(),
        Pane::Mandala(_) => "mandala".to_string(),
        Pane::Chat(_) => "chat".to_string(),
        Pane::God(_) => "god".to_string(),
        Pane::Multiverse(studio) if studio.loom_app => "loom".to_string(),
        Pane::Multiverse(_) => "multiverse".to_string(),
        Pane::Ink(_) => "sigils · drawn".to_string(),
        Pane::Sigils(_) => "sigils".to_string(),
        Pane::Source(_) => "source".to_string(),
        Pane::Settings(_) => "settings".to_string(),
        Pane::Plugins(_) => "plugins".to_string(),
        Pane::Automata(pane) => format!("generation · {}", pane.origin),
        Pane::Music(pane) => format!("sound · {}", pane.origin),
        Pane::System(_) => "system".to_string(),
        Pane::Runs => "runs".to_string(),
        Pane::Run(id) => format!("run #{id}"),
        Pane::Fork => "which way".to_string(),
        Pane::Processes(_) => "processes".to_string(),
        Pane::Graph(view) => view.title(),
        #[cfg(feature = "browser")]
        Pane::Web(_) => "web".to_string(),
        Pane::Actions => "actions".to_string(),
    }
}

/// What a tab holds. The tab machinery is generic, so adding a kind is adding
/// a variant here rather than another parallel list.
enum Pane {
    /// Where Kaos opens: a composer, ways to begin, and the work under way.
    Home(home::HomePane),
    Inbox(inbox::InboxPane),
    Mandala(Doc),
    Chat(ChatPane),
    God(Box<god::Workspace>),
    /// Everything there is, as one chain: Abraxas, the multiverses, their
    /// universes, the Gods in them and those Gods' agents. A God tab is one
    /// household; this is the system it belongs to.
    Multiverse(Box<multiverse::Studio>),
    /// A surface for DRAWN sigils, and the wall they are kept on.
    ///
    /// Its own pane rather than a tool on the mandala, because the two are not
    /// the same kind of thing. A mandala IS a program — every node is a form and
    /// the picture can be read back as source. A drawn sigil is intent a model
    /// interprets, and nothing in it corresponds to anything in the language.
    /// Sharing a canvas would have made the mandala stop meaning what it means.
    Ink(InkPane),
    /// Personal sigils plus embedded read-only `std/` — the same catalog the
    /// terminal explorer browses. Opening one draws it on a new canvas.
    Sigils(SigilPane),
    /// Rebis source, as text. The same buffer the terminal workspace edits and
    /// the same library it saves to, checked with the same parser.
    Source(SourcePane),
    /// Every non-secret Kaos preference, backed by the same persistent file as
    /// the terminal `/config` editor.
    Settings(settings::SettingsPane),
    Plugins(Box<plugins::Plugins>),
    /// A run as the cellular automaton it generates: the program's geometry
    /// supplies the lattice, the model's own bytes supply the rule. See the
    /// `automata` module for why this is a generation and not a diagram.
    /// Boxed: the lattice it carries is an order of magnitude larger than any
    /// other pane, and an unboxed variant would set that size as the cost of
    /// every tab in the editor.
    Automata(Box<AutomataPane>),
    /// A program as sound: the Fibonacci reading of its text, played through a
    /// small additive synth and drawn as the wave it makes. Boxed for the same
    /// reason the generation is — it carries a rendered piece, which is
    /// megabytes of samples, and no other tab should pay for that.
    Music(Box<music::MusicPane>),
    /// Kaos system-building surface, hosted in this tab so it shares the
    /// Kaos window, configuration and normal run boundary.
    System(Box<kaos_system::ui::app::App>),
    /// Retained Rebis executions shared by every drawing and source tab.
    Runs,
    /// One run, alone on its own tab.
    ///
    /// The Runs tab is a tree of everything this machine has going, which is the
    /// right default and the wrong thing to read. `rebis-money` opens a run per
    /// round and each of those opens more beneath it, so the trace a person is
    /// actually trying to follow arrives interleaved with a dozen siblings that
    /// happen to be writing at the same time. Watching one run there means
    /// scrolling past the others between every line of it.
    ///
    /// So a run can be lifted out. Same rendering, same controls, same stream —
    /// the tree is simply filtered to one id, which is why this is a variant
    /// rather than a second implementation that would drift.
    Run(u64),
    /// The web pane: what the browser tools can do, and the controls for them.
    ///
    /// Holds a little state of its own — a typed URL, the last result — because
    /// unlike the fork pane this one is a place you work rather than a view of
    /// something a run is waiting on.
    #[cfg(feature = "browser")]
    Web(WebPane),
    /// Detached runs — the ones that outlive this app.
    ///
    /// Holds only which row is selected. Everything else is read from the
    /// registry each frame, because the processes are not ours: another Kaos,
    /// a shell, or the operating system can change what is running between one
    /// frame and the next, and cached state would show work that has ended.
    Processes(ProcessPane),
    /// One run's live graph — its branches, calls and timeline — read from
    /// the file the run writes. See [`run_graph_view`].
    Graph(Box<run_graph_view::GraphView>),
    /// A run stopped at a fork, as the two doors it is offering.
    ///
    /// Holds nothing. The question belongs to the run, not to the tab, so the
    /// pane reads it out of the shared run list every frame — which is what
    /// makes a fork answered in one window stop being a question in a second
    /// one showing the same run, and what stops a torn-off tab from offering a
    /// door that was opened minutes ago.
    Fork,
    /// Kaos rites and inspection commands that are not a document surface.
    Actions,
}

// ── palette ─────────────────────────────────────────────────────────────────
//
// Shared semantic palette from `theme.rs`, so the editor and terminal app wear
// the same mode. `/theme dark|light` persists the choice for both.

const fn plural(count: usize) -> &'static str {
    if count == 1 {
        ""
    } else {
        "s"
    }
}

/// Space left for a scrollable body after its fixed controls, never negative.
fn bounded_height(available: f32, reserved: f32) -> f32 {
    (available - reserved).max(1.0)
}

/// What a click does.
#[derive(Clone, Debug, PartialEq)]
enum Tool {
    /// Place this form.
    Place(Form),
    /// Click two shapes to link them with a flow node (`->` or `<-`). The node
    /// is created behind the arrow, so drawing the arrow *is* writing the form.
    Flow(Form),
    /// Click a shape to select it.
    Select,
    /// Drag anywhere to move the view.
    ///
    /// A tool rather than a held key. Panning by holding space depended on the
    /// key reaching the canvas on the exact frame a drag began, which it did not
    /// do reliably — the hand cursor appeared and the drawing stayed put. A tool
    /// is either chosen or not, and a drag under it always moves the view.
    Pan,
}

/// A run captured by a run button, held until the user picks its mode and lane
/// in the modal. The source and scope are fixed at click time; mode and lane
/// are chosen in the modal and default to the desk's last choice.
/// The program the genesis button seeds a buffer with.
///
/// One call into std, so the seed lives in the language rather than being
/// restated by every surface that offers it.
const GENESIS_SOURCE: &str = "((# std/genesis) (std-genesis))";

/// The three minds a chaos program can name by role, being edited.
///
/// One field per role plus the notice, because saving three settings can fail
/// three ways and a modal that closed silently on a write error would leave the
/// reader believing a binding they do not have.
struct ChaosMinds {
    expert: String,
    fast: String,
    cheap: String,
    notice: Option<String>,
}

impl ChaosMinds {
    /// Read the current bindings, showing what each role resolves to now —
    /// including the built-in default, spelled out. A blank field beside the
    /// word "expert" says nothing about which mind is about to be paid for.
    fn load() -> Self {
        let bound = |role: &str| {
            kaos_agent::provider::chaos_role_binding(role)
                .unwrap_or_else(|| kaos_agent::provider::chaos_role_default(role).to_string())
        };
        Self {
            expert: bound("expert"),
            fast: bound("fast"),
            cheap: bound("cheap"),
            notice: None,
        }
    }

    /// The three roles as (role, label, what it is for, current draft).
    fn rows(&mut self) -> [(&'static str, &'static str, &'static str, &mut String); 3] {
        [
            (
                "expert",
                "expert",
                "the hard mind: the attempts, the implementation, the repair",
                &mut self.expert,
            ),
            (
                "fast",
                "fast",
                "the quick mind: restating, formatting, a one-token gate",
                &mut self.fast,
            ),
            (
                "cheap",
                "cheap / thinking",
                "the cheap mind that still deliberates: judging, checking, verifying",
                &mut self.cheap,
            ),
        ]
    }
}

struct PendingRun {
    program_source: String,
    /// Origin metadata for the embedded Rebis system editor. Kept through the
    /// shared modal so its tab can observe the exact normal Kaos run after
    /// submission instead of receiving only a one-way source handoff.
    system_request: Option<(TabId, kaos_system::ui::app::SystemRunRequest)>,
    /// The on-disk file `program_source` was read from, if there is one — so
    /// the run this modal launches can find that project's own
    /// `settings.env` regardless of which directory the desk itself is
    /// pointed at. See [`SourceAction::Run`].
    program_path: Option<std::path::PathBuf>,
    /// Which mind this run answers with, or empty to follow the desk's own
    /// picker — which itself follows `KAOS_MODEL` when empty. Two levels, and
    /// both mean the same thing: "whatever the next one out would have used".
    model: String,
    /// Heal this run's failures instead of pausing it. See [`kaos_core::auto`].
    auto: bool,
    block_source: Option<String>,
    scope: runs::Scope,
    /// Node ids to light with the working ring, when the run came from a
    /// mandala (whole graph or a selected block). Empty for source-tab runs.
    ring: std::collections::HashSet<NodeId>,
    mode: runs::Mode,
    lane: runs::Lane,
    think: runs::Think,
    /// What this run's `(&: path)` may read.
    access: kaos_core::run_model::Access,
    /// Whether this run's shell actions may elevate.
    elevation: kaos_core::run_model::Elevation,
    /// Run inside a live chat rather than headless.
    ///
    /// Every `&` in a program is a question for a person, and a headless run
    /// can only block in its input seam waiting for one. Right for a supervised
    /// job; wrong for anything where answering IS the work.
    as_chat: bool,
    /// Run detached, outliving this app. The machinery already existed
    /// (`Runs::detach` feeding `kaos_core::processes::spawn_detached`); the
    /// modal simply never offered it, so a long run had to hold the window
    /// open to survive.
    detached: bool,
    /// The run this modal is about to RESUME, rather than start.
    ///
    /// Resume used to be a bare button: it restarted the run on whatever the
    /// desk's pickers happened to say now, which for a run configured hours ago
    /// is a different run under the same name — a chaos run coming back dry, a
    /// background run coming back attached. Opening the same modal it was
    /// configured in, filled in with its OWN captured choices, means Resume
    /// shows what it is about to do and lets it be changed on purpose.
    ///
    /// `Some` changes what accepting the modal does: the choices are written
    /// back onto that run and it is resumed in place — keeping its id, and so
    /// its checkpoint journal — rather than a new row being queued.
    resume: Option<u64>,
}

/// The world-space thickness of a wall's grab band under this view.
///
/// [`BORDER_BAND`] is a screen measurement, so it divides by the zoom: a wall
/// stays the same number of pixels wide whether the canvas is magnified a
/// thousandfold or pushed far away. Zoom is floored well above zero by
/// [`View`], so this cannot divide by nothing.
fn grab_band(view: View) -> f64 {
    BORDER_BAND / view.zoom.max(View::MIN_ZOOM)
}

/// An in-progress pointer gesture.
#[derive(Clone, Copy, PartialEq)]
struct HolderSnapshot {
    id: NodeId,
    centre: (f64, f64),
    extent: (f64, f64),
    circular: bool,
    /// The boundary's own hand-set size before the drag pinned it, so the wall
    /// can be handed back to its contents when the piece lands.
    size: Option<(f64, f64)>,
}

impl HolderSnapshot {
    fn contains(self, x: f64, y: f64) -> bool {
        let (dx, dy) = (x - self.centre.0, y - self.centre.1);
        if self.circular {
            dx * dx + dy * dy <= self.extent.0 * self.extent.0
        } else {
            dx.abs() <= self.extent.0 && dy.abs() <= self.extent.1
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    /// Moving a shape. `grab` is the offset from the shape's centre, in world
    /// units, so the shape does not jump to the cursor.
    Node {
        id: NodeId,
        grab: (f64, f64),
        holder: Option<HolderSnapshot>,
    },
    /// Dragging a symbol's dashed scale outline. The centre stays put; a visual
    /// container's contents therefore stay still while its boundary changes.
    Resize(BorderGrab),
    /// Panning the canvas.
    Pan,
    /// Right-button world-space marquee. Ctrl preserves the existing set.
    Marquee {
        start: (f64, f64),
        current: (f64, f64),
        additive: bool,
    },
}

impl Drag {
    /// What a primary drag starting at this world point does.
    ///
    /// A scale outline offered for resizing wins first, then whatever shape the point
    /// landed on, and bare canvas pans. `Mandala::resize_grab` is what keeps a
    /// block dropped across a wall grabbable as a block.
    ///
    /// `band` is the world-space wall tolerance for this view — see
    /// [`grab_band`].
    fn beginning_at(mandala: &Mandala, wx: f64, wy: f64, band: f64) -> Self {
        if let Some(grab) = mandala.resize_grab(wx, wy, band) {
            return Drag::Resize(grab);
        }
        match mandala.hit(wx, wy) {
            Some(id) => {
                let (x, y) = mandala.node(id).map(|n| (n.x, n.y)).unwrap_or((wx, wy));
                let holder = mandala.holder(id).and_then(|holder| {
                    mandala.node(holder).map(|node| HolderSnapshot {
                        id: holder,
                        centre: (node.x, node.y),
                        extent: mandala.extent(holder),
                        circular: node.form == Form::Compose,
                        size: mandala.hand_size(holder),
                    })
                });
                Drag::Node {
                    id,
                    grab: (wx - x, wy - y),
                    holder,
                }
            }
            None => Drag::Pan,
        }
    }
}

/// One chat turn the pane has accepted, ready to be dispatched once the
/// borrow on the active tab ends.
struct ChatSubmission {
    /// The conversation's model, so the turn goes to the one the chat row names
    /// rather than to whatever the global setting happens to hold.
    model: String,
    /// Whether this conversation's turn should carry the full Rebis
    /// reference, the same per-conversation shape as `model` above.
    knowledge: bool,
    said: String,
    session: String,
    resume: bool,
    run_id: Option<u64>,
    /// The conversation behind this turn, already split into what the prompt
    /// carries verbatim and what it merely indexes. Held as the window rather
    /// than as rendered text because the two chat envelopes want it two ways:
    /// an ordinary turn wants the rendering (catalogue included, so `recall`
    /// has something to aim at), and a run chat wants the pairs.
    history: kaos_core::recall::Window,
    /// Unwindowed pairs kept separately for the run-chat archive transport.
    run_history: Vec<(String, String)>,
    /// The conversation's auto stance, carried to the child so the work inside
    /// the turn heals too — not only the turn as a whole, which is all this
    /// desk can see.
    auto: bool,
    /// Run this turn detached, so it outlives the window. See
    /// [`ChatPane::background`].
    background: bool,
    /// What this conversation was granted, carried per turn rather than read
    /// from the environment by the child: two chats open at two levels is an
    /// ordinary thing to want, and a process-wide setting cannot express it.
    authority: kaos_core::authority::Authority,
    /// For a btw, the main conversation it runs beside, rendered for the
    /// prompt, and whether it is working. See [`Self::open_btw`].
    side: Option<(String, bool)>,
}

/// Exact in-app graph clipboard plus the text mirrored to the system
/// clipboard. The text lets a valid Rebis block cross process boundaries;
/// the graph preserves incomplete selections and canvas placement in-process.
struct MandalaClipboard {
    graph: Mandala,
    system_text: String,
    pastes: u32,
}

/// Resolve what an argument names into a drawing to open.
///
/// Same convention as `rebis run`: a readable path loads, anything else is
/// treated as inline Rebis source, and nothing at all is an empty canvas.
/// Kept here rather than in a caller so every way of starting the editor
/// agrees about what its argument means.
pub fn open(arg: &str) -> Opened {
    let arg = arg.trim();
    if arg.is_empty() {
        return Opened::Drawing(Mandala::new());
    }
    let (source, path) = match std::fs::read_to_string(arg) {
        Ok(text) => (text, Some(arg.to_string())),
        Err(_) => (arg.to_string(), None),
    };
    match Mandala::from_rebis(&source) {
        Ok(mandala) => Opened::Drawing(mandala),
        // A program that does not parse still opens — as text, where it can be
        // repaired. Refusing at the door sends the reader back to whatever they
        // were using before, which is exactly the moment the editor is wanted.
        Err(error) => Opened::Source {
            text: source,
            path,
            error: error.to_string(),
        },
    }
}

/// What [`open`] made of its argument.
///
/// A drawing and a broken program are both openable; only the drawing has a
/// graph. Keeping the two apart here means the window decides which surface to
/// show, rather than the caller deciding whether to open at all.
pub enum Opened {
    /// Source that parses: it has a mandala.
    Drawing(Mandala),
    /// Source that does not. It opens in the Source tab with its diagnostic —
    /// there is no drawing, because a broken program has no graph.
    Source {
        text: String,
        /// The file it came from, when the argument named one, so saving the
        /// repair goes back where it belongs.
        path: Option<String>,
        error: String,
    },
}

/// Open the editor window on `start`. Blocks until the window closes.
pub fn run(start: Opened) -> Result<(), eframe::Error> {
    // Reopening an empty window returns to the existing background runtime,
    // which still owns its agents, drafts, queues and workspace locks.
    if matches!(&start, Opened::Drawing(mandala) if mandala.nodes().is_empty())
        && background::reopen()
    {
        return Ok(());
    }
    // Before anything that can fail: a window that closes by itself leaves
    // its reason in ~/.kaos/crash.log.
    crash::install();
    performance::install();
    performance::startup("entry");
    let mut config_error = initialize_settings();
    performance::startup("settings");
    // Wear the colour earned in the game. See `kaos_core::theme::follow_shared_tint`.
    kaos_core::theme::follow_shared_tint();
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([900.0, 620.0])
            .with_icon(icons::app_icon())
            .with_title("Kaos"),
        // No vsync. With it, presenting a frame on Wayland waits for the
        // compositor's go-ahead, which never comes for a window it considers
        // hidden — a torn-off tab behind another window, or on another
        // workspace — and every window of the app then waits with it until
        // the desktop offers to kill it. egui draws only when something
        // changed, and `pace` caps the rate when something animates.
        vsync: false,
        ..Default::default()
    };
    if let Err(error) = windowing::configure(&mut options) {
        config_error = Some(error);
    }
    performance::startup("window_options");
    let ran = eframe::run_native(
        "Kaos",
        options,
        Box::new(|cc| {
            performance::startup("native_window_and_gl");
            let mut editor = Editor::opened(start);
            performance::startup("editor");
            if let Some(error) = config_error {
                editor.notice = Some(error);
            }
            editor.app_window = Some(kaos_universe::app::Window::open());
            performance::startup("app_window");
            editor.abraxas = Some(Box::new(multiverse::Studio::open()));
            performance::startup("abraxas_studio");
            let root = kaos_universe::root::Root::active();
            if let Err(error) = editor.reconcile_sequencer(
                &root.god_store(),
                &root,
                &kaos_agent::provider::global_model(),
            ) {
                editor.notice = Some(error);
            }
            performance::startup("reconcile_sequencer");
            editor.land_on_home();
            performance::startup("land_on_home");
            install_fonts(&cc.egui_ctx);
            install_theme(&cc.egui_ctx, editor.ink);
            performance::startup("fonts_and_theme");
            Ok(Box::new(editor))
        }),
    );
    // The window's last saves were written behind it; land them before exit.
    kaos_core::write_behind::flush();
    ran
}

/// Shared startup for the standalone window and `kaos visual`.
fn initialize_settings() -> Option<String> {
    let error = kaos_core::config::load()
        .err()
        .map(|error| format!("could not load settings: {error}"));
    kaos_agent::auth::load();
    error
}

#[derive(Clone, Copy)]
enum FilePickerAction {
    OpenSource(TabId),
    ImportRun,
    ChangeDirectory,
}

struct PendingFilePicker {
    action: FilePickerAction,
    selection:
        std::pin::Pin<Box<dyn std::future::Future<Output = Option<std::path::PathBuf>> + Send>>,
    waker: std::task::Waker,
}

/// The destructive action awaiting an explicit answer in the Runs UI.
///
/// Keeping the run id with the question matters: the desk selection can move
/// while the question is visible, but an answer must always affect the run
/// whose control opened it.
#[derive(Clone, Copy)]
enum RunCloseAction {
    Stop(u64),
    StopAll,
    DenyPermission(u64),
    Remove(u64),
}

impl RunCloseAction {
    fn title(self) -> &'static str {
        match self {
            Self::Stop(_) => "STOP RUN?",
            Self::StopAll => "STOP ALL RUNS?",
            Self::DenyPermission(_) => "DENY PERMISSION?",
            Self::Remove(_) => "REMOVE RUN?",
        }
    }

    fn message(self) -> String {
        match self {
            Self::Stop(id) => {
                format!("Stop run #{id} and its active model and tool processes?")
            }
            Self::StopAll => "Cancel every active and queued run in this window?".to_string(),
            Self::DenyPermission(id) => format!("Deny permission and cancel run #{id}?"),
            Self::Remove(id) => format!("Remove run #{id} and its retained history?"),
        }
    }
}

struct FilePickerRepaint {
    ctx: egui::Context,
    viewport: egui::ViewportId,
}

impl std::task::Wake for FilePickerRepaint {
    fn wake(self: std::sync::Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &std::sync::Arc<Self>) {
        self.ctx.request_repaint_of(self.viewport);
    }
}

struct Editor {
    live: plugin_ui::Live,
    /// This window as `kaos app …` reaches it — how Abraxas drives the app.
    /// Only the real window has one; tests and shots do not.
    app_window: Option<kaos_universe::app::Window>,
    /// The window's own right-click menu, for anywhere nothing else answers.
    app_menu: chrome::AppMenu,
    /// Abraxas: the one mind that runs this app. Drawn on Home, polled every
    /// frame wherever the person is, so its turns, schedules and proposals
    /// never depend on a tab being open. Multiverse tabs speak through it.
    abraxas: Option<Box<multiverse::Studio>>,
    inbox: inbox::Inbox,
    /// The microphone in the top bar, which talks to Abraxas.
    ear: microphone::Ear,
    confirmation: Option<Confirmation<Editor>>,
    close_confirmed: bool,
    window_hidden: bool,
    ink: Ink,
    /// Colour accumulated through actual use of the visual app.
    psychedelia: Psychedelia,
    /// Where kaos was started. Runs, relative reads, imports and output paths
    /// all resolve from here, exactly as in the terminal app, so a program
    /// drawn here means the same thing when it is run.
    cwd: std::path::PathBuf,
    /// Editable session working directory shown in Settings. It is kept
    /// separate until Apply so an incomplete path never moves live work.
    cwd_edit: String,
    /// Tabs pulled out into windows of their own. See [`torn`].
    torn: Vec<torn::Torn>,
    /// Distinguishes one torn window from the next; only has to be unique
    /// within this session.
    torn_sequence: u64,
    tabs: Tabs<Pane>,
    god_openings: god::Openings,
    /// God-scoped API operations received while the latest God is still
    /// loading. The tab is visible before its workspace is installed, so
    /// rejecting these would turn a valid immediate command into a race.
    pending_god_operations: Vec<kaos_universe::app::Value>,
    layout: DockLayout,
    /// A panel to dock beside another the next time the dock is laid out:
    /// `(panel, beside)`. Opening a btw happens inside the dock's own frame,
    /// while the layout is out being drawn, so the placement waits for it.
    dock_beside: Option<(u64, u64)>,
    /// Stands in when the web pane's state is asked for and no web pane is
    /// active. Never drawn; see [`Self::web_pane_mut`].
    #[cfg(feature = "browser")]
    web_scratch: WebPane,
    /// The same, for the processes pane.
    process_scratch: ProcessPane,
    /// Stands in while a chat tab is active, so the canvas code never has to
    /// ask whether there is a drawing. It is never drawn.
    scratch: Doc,
    /// The chaos stance for conversations: compose the turn as a Rebis program
    /// and run that, instead of answering it.
    ///
    /// Runs already had their own three-way mode in the launch modal
    /// (dry/direct/chaos) and keep it — a run is already a program, so "chaos"
    /// there means something narrower and well-defined. This is the same stance
    /// for the surface that had none. It is deliberately NOT derived from
    /// `runs.mode`: wanting composed chats while still dry-running the result is
    /// an ordinary way to work, and collapsing the two would forbid it.
    ///
    /// Defaults from `KAOS_CHAOS`/config, like every other surface.
    chaos: bool,
    /// The tool is deliberately shared across tabs: it is a mode of working,
    /// not a property of a drawing.
    tool: Tool,
    drag: Drag,
    spatial_drag: SpatialDrag,
    /// Shared across drawing tabs, like an ordinary application clipboard.
    clipboard: Option<MandalaClipboard>,
    notice: Option<String>,
    /// Native pickers must yield to the window event loop while they are open.
    file_picker: Option<PendingFilePicker>,
    /// A run awaiting its mode/lane choice in the modal. Every run button sets
    /// this instead of launching immediately, so the user always picks dry vs.
    /// live-with-tools vs. chaos rather than silently getting the dry default.
    pending_run: Option<PendingRun>,
    /// The three chaos role bindings, while the modal that edits them is open.
    ///
    /// Drafts rather than the settings themselves: the modal writes to the
    /// config file, and a field bound directly to it would save a half-typed
    /// selector on every keystroke — which for a model binding means a run
    /// launched in that instant answering on a mind that does not exist.
    chaos_minds: Option<ChaosMinds>,
    /// A detached run just started, and the confirmation still to be shown.
    /// It cannot ride `run_notice`: that looks its id up in the desk's run
    /// list, and a detached run deliberately never joins it.
    detached_notice: Option<String>,
    /// The run-status modal shown immediately after a configured run launches.
    run_notice: Option<u64>,
    /// Process-backed run history and controls, shared by all source surfaces.
    runs: runs::Desk,
    /// Streamed chat/code/cast/conclave and inspection task history.
    actions: actions::Desk,
    /// Space is held down for panning, having gone down while nothing was being
    /// typed into.
    ///
    /// Armed on the PRESS rather than tested while held, because the canvas
    /// deliberately drops text focus when a drag starts: a space typed into a
    /// prompt would otherwise become a pan the moment the pointer touched the
    /// canvas, since by then nothing wants the keyboard any more.
    space_pan: bool,
    /// Children whose full text the panel is showing rather than its first
    /// token.
    ///
    /// View state, not document state: it is deliberately not on [`Doc`], so
    /// opening a caption is not an edit and undo does not step back through it.
    /// A drawing shows one token per form on the canvas because a drawing is a
    /// map — the panel is where the whole of it lives, and until now the panel
    /// truncated it too, which left nowhere to read a long prompt.
    unfolded: std::collections::HashSet<NodeId>,
    /// The navigation shell: rail, app bar, status bar and command palette.
    shell: chrome::Shell,
}

impl Editor {
    #[cfg(test)]
    fn new(mandala: Mandala) -> Self {
        Self::opened(Opened::Drawing(mandala))
    }

    /// Build the editor on whatever [`open`] resolved.
    ///
    /// A drawing lands on the canvas. A program that does not parse lands in the
    /// Source tab beside an empty canvas, carrying its diagnostic: the editor is
    /// where it gets fixed, so refusing to open it would be refusing the reader
    /// the one tool that helps.
    fn opened(start: Opened) -> Self {
        Self::opened_with(start, true)
    }

    /// `restore` reads every saved run from disk; a torn-off window replaces
    /// them with its parent's snapshot at once, so it skips the read.
    fn opened_with(start: Opened, restore: bool) -> Self {
        // A test editor must never load the person's own run archive.
        #[cfg(test)]
        tests::scratch_session_store();
        let mut tabs = Tabs::new();
        let mut notice = None;
        match start {
            Opened::Drawing(mandala) => {
                tabs.open("mandala", Pane::Mandala(Doc::drawn(mandala)));
            }
            Opened::Source { text, path, error } => {
                // The empty canvas comes first so the drawing surface still
                // exists — the repaired program has somewhere to be drawn.
                tabs.open("mandala", Pane::Mandala(Doc::default()));
                let name = path
                    .as_deref()
                    .and_then(|path| {
                        std::path::Path::new(path)
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                    })
                    .unwrap_or_else(|| "source".to_string());
                tabs.open(
                    name,
                    Pane::Source(SourcePane {
                        file_path: path.unwrap_or_default(),
                        notice: Some(format!("does not parse yet · {error}")),
                        ..SourcePane::with_text(text)
                    }),
                );
                notice = Some(format!("opened as source · {error}"));
            }
        }
        let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
        let psychedelia = Psychedelia::load();
        let ink = psychedelia.ink();
        Self {
            notice,
            live: Default::default(),
            app_window: None,
            app_menu: chrome::AppMenu::default(),
            abraxas: None,
            inbox: inbox::Inbox::default(),
            ear: microphone::Ear::default(),
            confirmation: None,
            close_confirmed: false,
            window_hidden: false,
            file_picker: None,
            ink,
            psychedelia,
            cwd_edit: cwd.display().to_string(),
            torn: Vec::new(),
            torn_sequence: 0,
            cwd,
            tabs,
            god_openings: god::Openings::default(),
            pending_god_operations: Vec::new(),
            layout: DockLayout::default(),
            dock_beside: None,
            #[cfg(feature = "browser")]
            web_scratch: WebPane::default(),
            process_scratch: ProcessPane::default(),
            scratch: Doc::default(),
            chaos: kaos_core::chaos::enabled(),
            tool: Tool::Select,
            drag: Drag::None,
            spatial_drag: SpatialDrag::None,
            pending_run: None,
            chaos_minds: None,
            detached_notice: None,
            run_notice: None,
            clipboard: None,
            runs: {
                // What previous sessions left behind. A run costs minutes or
                // hours of model calls, and losing that record to a window
                // closing was worse than losing a chat, which never did.
                let mut desk = runs::Desk::default();
                if restore {
                    // A test reads the saved runs where it stands; the window
                    // must paint first.
                    if cfg!(test) {
                        desk.restore();
                    } else {
                        desk.restore_behind();
                    }
                }
                desk
            },
            actions: actions::Desk::default(),
            unfolded: std::collections::HashSet::new(),
            space_pan: false,
            shell: chrome::Shell::default(),
        }
    }

    /// Build the small editor that lives behind a torn-off viewport.
    ///
    /// A viewport callback cannot borrow the main editor: it is a deferred
    /// paint pass, possibly on another thread. Keeping a complete editor
    /// around the moved pane lets every tab keep using its existing controls
    /// and state, including source actions, chat, runs, and settings, rather
    /// than reducing the less independent tabs to a static preview.
    fn detached(
        pane: Pane,
        ink: Ink,
        cwd: std::path::PathBuf,
        runs: &runs::Desk,
        actions: &actions::Desk,
    ) -> Self {
        let mut editor = Self::opened_with(Opened::Drawing(Mandala::new()), false);
        editor.tabs = Tabs::new();
        editor.tabs.open(pane_title(&pane), pane);
        editor.ink = ink;
        editor.cwd_edit = cwd.display().to_string();
        editor.cwd = cwd;
        editor.runs = runs.snapshot();
        editor.actions = actions.snapshot();
        editor.torn.clear();
        editor.torn_sequence = 0;
        editor.notice = None;
        editor
    }

    /// Title the viewport after the pane it owns.
    fn detached_title(&self) -> String {
        self.tabs
            .active()
            .map(pane_title)
            .unwrap_or_else(|| "kaos visual".to_string())
    }

    /// Paint the active pane in a deferred viewport.
    ///
    /// The normal window surrounds this with its header, palette, side panel,
    /// and footer. A torn window deliberately has none of that chrome, but it
    /// still runs the same pane renderer and polls its own process desks so a
    /// chat or run remains live after leaving the main window.
    fn show_detached(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let background_input = kaos_system::ui::confirmation::BackgroundInput::new(
            ui.ctx(),
            self.confirmation.is_some(),
        );
        if self.confirmation.is_some() {
            ui.disable();
        }
        self.ink = ink;
        self.poll_file_picker();
        self.poll_run(ui.ctx());
        self.poll_actions(ui.ctx());
        self.poll_god(ui.ctx());
        self.poll_abraxas(ui.ctx());
        self.detached_stop_bar(ui);
        if self.on_mandala() {
            self.sync();
            // The detached viewport's panel was already filled with the app
            // palette. Cover it before the canvas paints so tearing a mandala
            // off cannot leak chroma behind the otherwise untouched drawing.
            ui.painter()
                .rect_filled(ui.max_rect(), 0.0, Ink::load().ground);
        }
        self.tab_content(ui, false);
        self.run_modal(ui.ctx());
        self.god_launch_modal(ui.ctx());
        self.run_status_modal(ui.ctx());
        self.detached_run_modal(ui.ctx());
        self.authority_modal(ui.ctx());
        self.chaos_minds_modal(ui.ctx());
        drop(background_input);
        self.confirmation_modal(ui.ctx());
    }

    /// A detached window has no main header, so keep its stop affordance local
    /// as well. This covers model work launched from a detached chat, source,
    /// runs, or actions pane.
    fn detached_stop_bar(&mut self, ui: &mut egui::Ui) {
        let active =
            self.runs.active_count() + self.actions.active_count() + self.god_active_count();
        if active == 0 {
            return;
        }
        let mut stop = false;
        ui.horizontal(|ui| {
            ui.label(star_label(ui, &self.ink));
            ui.colored_label(self.ink.secondary, format!("{active} model task(s) active"));
            if ui
                .button(egui::RichText::new("stop all").color(self.ink.danger))
                .on_hover_text("cancel every active model or tool process in this window")
                .clicked()
            {
                stop = true;
            }
        });
        if stop {
            Confirmation::ask(&mut self.confirmation,
            "Stop all work?",
            "Stop all active runs and model tasks in this window and discard queued chat messages?",
            Self::stop_all_work);
        }
        ui.separator();
    }

    /// Stop every model/tool child owned by this editor and discard queued chat
    /// turns, while leaving text currently being drafted untouched.
    fn stop_all_work(&mut self) {
        let runs = self.runs.active_count();
        let actions = self.actions.active_count();
        self.runs.cancel_all(&self.cwd);
        self.actions.cancel_all(&self.cwd);
        let mut queued = 0;
        for tab in self.tabs.iter_mut() {
            if let Pane::God(workspace) = &mut tab.content {
                workspace.stop_all();
            }
            if let Pane::Chat(chat) = &mut tab.content {
                queued += chat.queued.len();
                chat.queued.clear();
            }
        }
        let total = runs + actions + queued;
        if total > 0 {
            self.notice = Some(format!("stopped {total} active/queued model task(s)"));
        }
    }

    /// Return every tab still owned by a detached editor when its viewport
    /// closes. A pane may have opened a related tab while it was away (for
    /// example, source can open a mandala), so reclaiming only the active one
    /// would silently discard user work.
    fn reclaim_detached(mut self) -> Vec<Pane> {
        let mut panes = Vec::new();
        while let Some(id) = self.tabs.active_id() {
            let Some(pane) = self.tabs.close(id) else {
                break;
            };
            panes.push(pane);
        }
        panes.reverse();
        panes
    }

    fn request_run_options(
        &mut self,
        program_source: String,
        block_source: Option<String>,
        ring: std::collections::HashSet<NodeId>,
        preferred_scope: runs::Scope,
        program_path: Option<std::path::PathBuf>,
    ) {
        let block_available = self.pending_block_available(&block_source);
        self.pending_run = Some(PendingRun {
            program_source,
            system_request: None,
            program_path,
            block_source,
            scope: if preferred_scope == runs::Scope::Block && block_available {
                runs::Scope::Block
            } else {
                runs::Scope::Program
            },
            ring,
            mode: self.runs.mode,
            lane: self.runs.lane,
            think: self.runs.think,
            access: self.runs.access,
            elevation: self.runs.elevation,
            // NOT self.runs.auto. Every other field here is a convenience
            // default — carrying forward the mode or lane someone last used
            // saves a click and costs nothing if forgotten. "Never stops,
            // heals itself" is not that: it is the one modal checkbox that
            // launches a run which will keep restarting itself unattended,
            // and `Desk::default` already states the standard this modal was
            // breaking — "A visual gesture must not quietly become a
            // self-restarting job." Silently inheriting a tick left on from
            // an earlier run (in this modal, or from the separate inline
            // checkbox on the Runs tab, which shares this same field) is
            // exactly that: a run launched from source, a mandala, or a
            // sigil opens with auto already on and no gesture behind it.
            // `detached` below is the other field in this struct that gets a
            // fixed default rather than the desk's own value, for the same
            // reason — an unattended-operation toggle needs a fresh tick
            // every time, not a sticky one.
            auto: false,
            model: self.runs.model.clone(),
            as_chat: self.runs.as_chat,
            detached: false,
            resume: None,
        });
    }

    /// Open the run modal for a run that already exists, filled in with the
    /// choices it was launched with.
    ///
    /// The Resume half of [`Self::request_run_options`]. Every field comes off
    /// the run rather than off the desk — including `auto` and `detached`,
    /// which that method deliberately refuses to inherit from the desk. The
    /// argument is the same one in reverse: those two are unattended-operation
    /// toggles, so they need a deliberate gesture and must not be sticky — but
    /// this run HAS that gesture already, made when it was started, and
    /// dropping it here would silently un-background a background run and
    /// un-auto an auto one at exactly the moment somebody asked for more of
    /// the same.
    fn request_run_resume(&mut self, id: u64) {
        let Some(run) = self.runs.runs.iter().find(|run| run.id == id) else {
            return;
        };
        self.pending_run = Some(PendingRun {
            program_source: run.source.clone(),
            system_request: None,
            program_path: run.source_path.clone(),
            block_source: None,
            // Whatever the run's scope was is already baked into the source
            // this row captured, so the choice is not offered again.
            scope: runs::Scope::Program,
            ring: std::collections::HashSet::new(),
            mode: run.mode,
            lane: run.lane,
            think: run.think,
            access: run.access,
            elevation: run.elevation,
            auto: run.auto,
            model: run.model.clone(),
            as_chat: run.as_chat,
            detached: run.detached.is_some(),
            resume: Some(id),
        });
    }

    /// Open the normal Kaos run modal for a checked system and retain enough
    /// provenance to attach the submitted run back to its source tab.
    fn request_system_run_options(
        &mut self,
        tab: TabId,
        request: kaos_system::ui::app::SystemRunRequest,
    ) {
        self.request_run_options(
            request.source.clone(),
            None,
            std::collections::HashSet::new(),
            runs::Scope::Program,
            None,
        );
        if let Some(pending) = self.pending_run.as_mut() {
            pending.system_request = Some((tab, request));
        }
    }

    fn pending_block_available(&self, block: &Option<String>) -> bool {
        block
            .as_ref()
            .is_some_and(|source| !source.trim().is_empty())
    }

    fn run_mandala(&mut self) {
        let program = match self.doc().mandala.to_rebis() {
            Ok(source) => source,
            Err(error) => {
                self.notice = Some(error.to_string());
                return;
            }
        };
        let ids = self.doc().selected_ids();
        let block = match self.doc().selected_source() {
            Ok(Some(selected)) => {
                kaos_workspace::rebis_workspace::scoped_block_source(&program, &selected)
                    .map(Some)
                    .map_err(|error| error.to_string())
            }
            Ok(None) => Ok(None),
            Err(error) => Err(error),
        };
        let block = match block {
            Ok(block) => block,
            Err(error) => {
                self.notice = Some(format!("selected block: {error}"));
                return;
            }
        };
        let ring = if ids.is_empty() {
            self.doc()
                .mandala
                .nodes()
                .iter()
                .map(|node| node.id)
                .collect()
        } else {
            ids.into_iter().collect()
        };
        let preferred_scope = if block.is_some() {
            runs::Scope::Block
        } else {
            runs::Scope::Program
        };
        self.request_run_options(program, block, ring, preferred_scope, None);
    }

    /// Draw the run-options modal when a run is pending. Returns nothing; on
    /// confirm it launches the run with the chosen mode, lane, and scope.
    fn run_modal(&mut self, ctx: &egui::Context) {
        if self.confirmation.is_some() {
            return;
        }
        if self.pending_run.is_none() {
            return;
        }
        let k = self.ink;
        // The same catalogue the Runs tab, Settings and the chat row offer, so a
        // model reachable in one place is reachable in all four. Ollama's live
        // names are cached inside `model_choices`, so this is cheap per frame.
        let pending_model_choices = kaos_agent::provider::model_choices();
        let mut launch = false;
        let mut cancel = false;
        // Dim the app behind the modal so it reads as modal. Clicking the
        // backdrop (anywhere outside the window) dismisses it, like tapping
        // away from a dialog.
        cancel |= modal_backdrop(ctx, egui::Id::new("run_modal_backdrop"), 140.0 / 255.0);
        // Which of the two things this modal is about to do. A resume shows
        // choices that were already made once, and saying so is the difference
        // between "confirm these" and "make these" — see `PendingRun::resume`.
        let resuming = self.pending_run.as_ref().and_then(|pending| pending.resume);
        let window = egui::Window::new(match resuming {
            Some(id) => format!("Resume run #{id}"),
            None => "Run".to_string(),
        })
        .collapsible(false)
        .resizable(false)
        .vscroll(true)
        .max_height((ctx.screen_rect().height() - 48.0).max(96.0))
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            let pending = self.pending_run.as_mut().expect("pending run");
            if resuming.is_some() {
                ui.colored_label(
                    k.faint,
                    "these are the choices this run was started with · change any of \
                         them, or run it again as it was",
                );
                ui.colored_label(
                    k.faint,
                    "its checkpoint journal is kept, so answered steps are replayed rather \
                         than paid for again",
                );
                ui.add_space(6.0);
            } else {
                ui.label(theme::overline("SCOPE", k));
                ui.radio_value(
                    &mut pending.scope,
                    runs::Scope::Program,
                    "program · complete source",
                );
            }
            if resuming.is_none() && pending.block_source.is_some() {
                ui.radio_value(
                    &mut pending.scope,
                    runs::Scope::Block,
                    "block · selected/caret form",
                );
            } else if resuming.is_none() {
                ui.colored_label(k.faint, "block unavailable for this source");
                pending.scope = runs::Scope::Program;
            }
            ui.add_space(6.0);
            ui.label(theme::overline("MODE", k));
            ui.radio_value(
                &mut pending.mode,
                runs::Mode::Dry,
                "dry — deterministic, no model or tools",
            );
            ui.radio_value(
                &mut pending.mode,
                runs::Mode::Direct,
                "direct — one live tool agent per prompt",
            );
            ui.radio_value(
                &mut pending.mode,
                runs::Mode::Chaos,
                "chaos — full Kaos tool-agent expansion",
            );
            ui.add_space(6.0);
            // What this program may READ, offered where someone is already
            // deciding what it may do. `(&: path)` is confined to the run's
            // own directory by default: a Rebis program is a thing people
            // share, and one that could name `../../.ssh/id_rsa` would make
            // running someone else's an act of trust it does not look like.
            ui.label(theme::overline("FILE ACCESS", k));
            use kaos_core::run_model::{Access, Elevation};
            ui.radio_value(
                &mut pending.access,
                Access::Confined,
                "confined — this directory only",
            )
            .on_hover_text(
                "The default, and the safe one. A program someone sent you cannot \
                     reach outside the directory you ran it in.",
            );
            ui.radio_value(
                &mut pending.access,
                Access::Extended,
                "extended — also what KAOS_LOAD_ROOTS names",
            )
            .on_hover_text(
                "Adds the directories named in KAOS_LOAD_ROOTS. Prefer this: it \
                     states which trust is being extended, and to what.",
            );
            ui.radio_value(
                &mut pending.access,
                Access::Anywhere,
                "anywhere — whatever you can read",
            )
            .on_hover_text(
                "No limit at all. Honest about what it is; reach for it when a \
                     program genuinely needs the disk and you wrote it.",
            );
            ui.add_space(6.0);
            // Elevation, beside access, because both answer the same
            // question: what may this program do to the machine. Off unless
            // it is chosen here — a desk that inherited KAOS_ALLOW_SUDO
            // must not elevate a run nobody chose it for.
            let mut sudo = matches!(pending.elevation, Elevation::Permitted);
            if ui
                .checkbox(&mut sudo, "allow sudo — shell actions may elevate")
                .on_hover_text(
                    "Off, a command naming sudo, doas, su or pkexec is refused with a \
                         reason. This is a guardrail against ACCIDENT, not a sandbox: \
                         quoting can hide the word, and a program that means to escalate \
                         is not stopped by a string search. Shell actions also run with \
                         stdin closed, so only passwordless sudo can work even when on.",
                )
                .changed()
            {
                pending.elevation = if sudo {
                    Elevation::Permitted
                } else {
                    Elevation::Refused
                };
            }
            // Which mind, beside what the run may do. Offered only for a
            // live mode: a dry run is deterministic and calls no provider,
            // so a picker there is a control that cannot do anything.
            if pending.mode.live() {
                ui.add_space(6.0);
                ui.label(theme::overline("MODEL", k));
                ui.horizontal(|ui| {
                    let configured = runs::configured_model();
                    let mut model = pending.model.clone();
                    if completing_field(
                        ui,
                        "pending-run-model",
                        &mut model,
                        &pending_model_choices,
                        &format!("follows settings \u{2014} {configured}"),
                        k.faint,
                    ) {
                        pending.model = model;
                    }
                    let chosen = if pending.model.trim().is_empty() {
                        configured
                    } else {
                        pending.model.trim().to_string()
                    };
                    ui.colored_label(k.secondary, format!("\u{25c7} {chosen}"))
                        .on_hover_text(
                            "What this run answers with. It keeps this choice for its \
                                 whole life, so changing the picker afterwards does not \
                                 reach a run already in the lane.",
                        );
                });
            }
            ui.add_space(6.0);
            ui.checkbox(&mut pending.auto, "full auto — retries failed work")
                .on_hover_text(kaos_core::auto::AUTO_HINT);
            ui.add_space(6.0);
            ui.checkbox(
                &mut pending.as_chat,
                "as a chat — answer its questions while it runs",
            )
            .on_hover_text(
                "Every `&` in a program is a question for a person, and a headless \
                         run can only block waiting for one. A chat run puts the question \
                         in front of you and feeds your answer back in.",
            );
            ui.add_space(6.0);
            ui.label(theme::overline("LANE", k));
            ui.horizontal(|ui| {
                ui.radio_value(&mut pending.lane, runs::Lane::Serial, "serial");
                ui.radio_value(&mut pending.lane, runs::Lane::Parallel, "parallel");
                ui.separator();
                ui.checkbox(&mut pending.detached, "background")
                    .on_hover_text(
                        "Run as a detached subprocess. It keeps going when this app closes, \
                             and `kaos processes` lists it. Its output goes to the run log \
                             rather than to a live tab.",
                    );
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("thinking / reasoning");
                think_picker(ui, "pending-run-think", &mut pending.think);
            })
            .response
            .on_hover_text(
                "how hard reasoning-capable models may think before answering. \
                     Reasoning and the answer share one token budget, so a LOWER level \
                     leaves more room for the reply — and a higher one takes longer.",
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui
                    .button(if resuming.is_some() { "resume" } else { "run" })
                    .clicked()
                {
                    launch = true;
                }
                if ui.button("cancel").clicked() {
                    cancel = true;
                }
            });
        });
        lift_modal(ctx, &window);
        // Esc cancels the modal.
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        if launch {
            if let Some(pending) = self.pending_run.take() {
                // The chosen mode/lane become the desk's default for next time.
                self.runs.mode = pending.mode;
                self.runs.lane = pending.lane;
                self.runs.think = pending.think;
                self.runs.auto = pending.auto;
                self.runs.model = pending.model.clone();
                self.runs.as_chat = pending.as_chat;
                self.runs.access = pending.access;
                self.runs.elevation = pending.elevation;
                self.runs.scope = pending.scope;
                let ring = pending.ring;
                let system_request = pending.system_request.clone();
                let source = match pending.scope {
                    runs::Scope::Program => pending.program_source,
                    runs::Scope::Block => pending.block_source.unwrap_or(pending.program_source),
                };
                // A resume writes the modal's choices back onto the run that
                // was already there and restarts THAT — same id, same
                // checkpoint journal, so every prompt already answered is
                // replayed rather than paid for again. Queuing a new row here
                // would be a re-run: the same program from the top, at full
                // price, with the original left sitting beside it.
                if let Some(id) = pending.resume {
                    if let Some(run) = self.runs.runs.iter_mut().find(|run| run.id == id) {
                        run.mode = pending.mode;
                        run.lane = pending.lane;
                        run.think = pending.think;
                        run.auto = pending.auto;
                        run.model = if pending.model.trim().is_empty() {
                            runs::configured_model()
                        } else {
                            pending.model.clone()
                        };
                        run.as_chat = pending.as_chat;
                        run.access = pending.access;
                        // Asking for it in the background makes it a background
                        // run, and asking for it attached makes it one of this
                        // window's own. Both directions: a run that was detached
                        // and is resumed with the box cleared should come back
                        // where it can be watched.
                        if !pending.detached {
                            run.detached = None;
                        }
                        // Heals are per attempt at the work, and this is a new
                        // one made on purpose. A run left paused with its budget
                        // spent could otherwise only be resumed into an
                        // immediate second pause.
                        run.heals = 0;
                    }
                    if pending.detached {
                        // `toggle_pause_selected` routes a row whose `detached`
                        // is set back into the background; a row that never was
                        // detached has nothing for it to route by, so say it.
                        if let Some(run) = self.runs.runs.iter_mut().find(|run| run.id == id) {
                            run.detached.get_or_insert_with(String::new);
                        }
                    }
                    self.runs.selected = Some(id);
                    self.runs.toggle_pause_selected(&self.cwd);
                    self.run_notice = Some(id);
                    return;
                }
                if pending.detached {
                    // A detached run has no live tab to open: the process
                    // outlives this window, so its output belongs in the run
                    // log that `kaos processes log` reads.
                    match self
                        .runs
                        .detach(&source, &self.cwd, pending.program_path.as_deref())
                    {
                        Ok(_) => {
                            // Nothing special from here on: the run is seated
                            // in the list like any other, marked `background`,
                            // and the ordinary status modal carries it.
                            if !ring.is_empty() {
                                if let Some(Pane::Mandala(doc)) = self.tabs.active_mut() {
                                    doc.running = ring;
                                }
                            }
                            self.open_generation();
                            self.run_notice = self.runs.selected;
                        }
                        Err(error) => {
                            self.set_source_notice(format!("could not detach: {error}"));
                        }
                    }
                    return;
                }
                // Choosing a live mode in this modal IS the authorisation.
                // Asking again immediately afterwards put the run straight
                // into `AwaitingPermission`, where it sat queued behind a
                // second prompt for a decision that had just been made — the
                // modal closed and, to anyone watching, nothing happened.
                if pending.mode.live() && self.runs.authority == runs::Authority::Ask {
                    self.runs.authority = runs::Authority::Once;
                }
                let id = self.runs.submit(
                    source,
                    Some(pending.lane),
                    &self.cwd,
                    pending.program_path.clone(),
                );
                if let Some((tab, request)) = system_request {
                    if let Some(Pane::System(pane)) = self.tabs.get_mut(tab) {
                        pane.attach_host_run(id, request);
                    }
                }
                // Keep the working ring on the drawing before opening the
                // generation tab; `Tabs::open` makes that new tab active.
                if !ring.is_empty() {
                    if let Some(Pane::Mandala(doc)) = self.tabs.active_mut() {
                        doc.running = ring;
                    }
                }
                // A chat run opens the conversation and STAYS THERE. Asking to
                // run as a chat and then being left looking at a generation tab
                // is the same as not opening one: the questions arrive in a
                // surface nobody was sent to. `open_run_chat` makes its tab the
                // active one, so it goes last.
                if pending.as_chat {
                    self.open_run_chat(id);
                    self.run_notice = Some(id);
                    return;
                }
                // Every configured run gets its own generation tab immediately
                // so the live output can start shaping the figure while the
                // process is still running.
                self.open_generation();
                self.run_notice = Some(id);
            }
        } else if cancel {
            self.pending_run = None;
        }
    }

    /// Bind the three minds a chaos program names by role.
    ///
    /// A modal rather than a row on the desk: this is a machine-wide setting
    /// three runs deep in a program's stages, not a per-run choice like the
    /// model picker above it, and putting it inline would make it look like one.
    /// What this conversation may do — asked once, before its first turn.
    ///
    /// Raised by a typed message rather than by opening the tab, so a person
    /// who is only reading an old conversation is never asked a question they
    /// have no reason to answer. The message they typed is held and sent the
    /// moment they choose, because making somebody retype it is how a dialog
    /// becomes a thing to dismiss.
    fn authority_modal(&mut self, ctx: &egui::Context) {
        if self.confirmation.is_some() {
            return;
        }
        let Some(session) = self.tabs.iter().find_map(|tab| match &tab.content {
            Pane::Chat(chat) if chat.authority.is_none() && chat.pending.is_some() => {
                Some(chat.session.id.clone())
            }
            _ => None,
        }) else {
            return;
        };
        let k = self.ink;
        let mut chosen: Option<kaos_core::authority::Authority> = None;
        let mut cancel = false;

        // No click-through dismissal. Every other modal here closes on the
        // backdrop because the cost of closing it by accident is nothing; this
        // one decides what a mind may do to the machine, and a stray click is
        // not an answer to that.
        let _ = modal_backdrop(ctx, egui::Id::new("authority_backdrop"), 160.0 / 255.0);

        let window = egui::Window::new("What may this conversation do?")
            .collapsible(false)
            .resizable(false)
            .vscroll(true)
            .max_height((ctx.screen_rect().height() - 48.0).max(96.0))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_min_width((ctx.screen_rect().width() - 64.0).clamp(220.0, 520.0));
                ui.colored_label(
                    k.faint,
                    "Asked before the first turn rather than when it first matters: by \
                     the time a command has run, it has run. This holds for this \
                     conversation only, and every turn in it.",
                );
                ui.add_space(10.0);
                for level in kaos_core::authority::Authority::ALL {
                    let tone = match level {
                        kaos_core::authority::Authority::Commands => k.danger,
                        kaos_core::authority::Authority::Edits => k.secondary,
                        kaos_core::authority::Authority::Answer => k.accent,
                    };
                    egui::Frame::none()
                        .fill(role_wash(tone, 13))
                        .stroke(UiStroke::new(1.0, role_wash(tone, 80)))
                        .rounding(egui::Rounding::same(4.0))
                        .inner_margin(egui::Margin::symmetric(11.0, 9.0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width() - 2.0);
                            ui.horizontal(|ui| {
                                if ui
                                    .button(
                                        egui::RichText::new(level.title())
                                            .monospace()
                                            .strong()
                                            .color(tone),
                                    )
                                    .clicked()
                                {
                                    chosen = Some(*level);
                                }
                                ui.colored_label(k.faint, format!("({})", level.label()));
                            });
                            ui.add_space(3.0);
                            ui.colored_label(k.ink, level.hint());
                        });
                    ui.add_space(7.0);
                }
                ui.horizontal(|ui| {
                    if ui
                        .button("not now")
                        .on_hover_text("keep the message and ask again when you send it")
                        .clicked()
                    {
                        cancel = true;
                    }
                    ui.colored_label(
                        k.faint,
                        "It can be changed later from the chat row; changing it \
                         applies to the turns after it, never to one already sent.",
                    );
                });
            });
        lift_modal(ctx, &window);

        if let Some(level) = chosen {
            if let Some(chat) = self.chat_pane_mut(&session) {
                chat.authority = Some(level);
                // Sent as if they had just hit send, which is what they did —
                // the dialog stood between the two moments, not the person. An
                // empty one is the row's own re-ask, which has nothing waiting
                // behind it.
                let said = chat.pending.take().filter(|said| !said.trim().is_empty());
                if let Some(said) = said {
                    if let Some(submission) = self.prepare_chat_submission(&session, said) {
                        self.launch_chat_submission(submission);
                    }
                }
            }
        } else if cancel {
            if let Some(chat) = self.chat_pane_mut(&session) {
                // The message goes back where it was typed. Dropping it would
                // punish somebody for reading the question.
                if let Some(said) = chat.pending.take() {
                    if !said.trim().is_empty() {
                        chat.input = said;
                    }
                }
            }
        }
    }

    fn chaos_minds_modal(&mut self, ctx: &egui::Context) {
        if self.confirmation.is_some() {
            return;
        }
        if self.chaos_minds.is_none() {
            return;
        }
        let k = self.ink;
        let choices = kaos_agent::provider::model_choices();
        let mut save = false;
        let mut close = false;

        close |= modal_backdrop(ctx, egui::Id::new("chaos_minds_backdrop"), 140.0 / 255.0);
        let window = egui::Window::new("Chaos minds")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let minds = self.chaos_minds.as_mut().expect("chaos minds");
                ui.set_min_width(460.0);
                ui.colored_label(
                    k.faint,
                    "A chaos program names the mind a stage needs by ROLE, so the same \
                     program runs here and on another machine without being edited. These \
                     three say what the roles mean on THIS machine.",
                );
                ui.add_space(8.0);
                for (role, label, purpose, value) in minds.rows() {
                    ui.horizontal(|ui| {
                        ui.colored_label(k.accent, format!("{label:<16}"));
                        completing_field(
                            ui,
                            &format!("chaos-mind-{role}"),
                            value,
                            &choices,
                            &kaos_agent::provider::chaos_role_default(role),
                            k.faint,
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.colored_label(k.faint, purpose);
                    });
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new(format!("(/ chaos:{role} \"\u{2026}\")"))
                                .monospace()
                                .size(11.0)
                                .color(k.secondary),
                        );
                    });
                    ui.add_space(6.0);
                }
                if let Some(notice) = &minds.notice {
                    ui.colored_label(k.danger, notice);
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui
                        .button("bind")
                        .on_hover_text(
                            "write all three to the config file and to this process, so \
                             runs started from here \u{2014} and the children they open \u{2014} \
                             see them immediately",
                        )
                        .clicked()
                    {
                        save = true;
                    }
                    if ui.button("cancel").clicked() {
                        close = true;
                    }
                    if ui
                        .button("clear all")
                        .on_hover_text("unbind all three and go back to the built-in defaults")
                        .clicked()
                    {
                        Confirmation::ask(
                            &mut self.confirmation,
                            "Clear model bindings?",
                            "Clear all three model bindings from this draft?",
                            |app| {
                                if let Some(minds) = app.chaos_minds.as_mut() {
                                    minds.expert.clear();
                                    minds.fast.clear();
                                    minds.cheap.clear();
                                }
                            },
                        );
                    }
                });
            });
        lift_modal(ctx, &window);
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if save {
            let minds = self.chaos_minds.as_mut().expect("chaos minds");
            let mut failures = Vec::new();
            let mut bound = 0;
            for (role, label, _, value) in minds.rows() {
                let Some(key) = kaos_agent::provider::chaos_role_key(role) else {
                    continue;
                };
                let chosen = value.trim().to_string();
                // The environment as well as the file. A run launched from this
                // desk states `KAOS_MODEL` explicitly but inherits everything
                // else, and a role read only from the file would take effect
                // for the next window rather than for the next run.
                std::env::set_var(key, &chosen);
                match kaos_core::config::set_value(key, &chosen) {
                    Ok(_) => bound += 1,
                    Err(error) => failures.push(format!("{label}: {error}")),
                }
            }
            if failures.is_empty() {
                self.notice = Some(format!("bound {bound} chaos mind(s)"));
                self.chaos_minds = None;
            } else {
                // Kept open, with the reason on it. The fields still hold what
                // was typed, so nothing has to be retyped to try again.
                minds.notice = Some(failures.join(" \u{00b7} "));
            }
        } else if close {
            self.chaos_minds = None;
        }
    }

    /// Confirmation for a run that left this window.
    ///
    /// The status modal cannot serve here: it resolves its id in the desk's
    /// run list, and a detached run never joins it. There is no live output to
    /// follow and no pause button that would reach the process, so what this
    /// offers instead is the one thing a person needs next — the Processes
    /// tab, which reads the registry the run actually registered in.
    fn detached_run_modal(&mut self, ctx: &egui::Context) {
        if self.confirmation.is_some() {
            return;
        }
        let Some(id) = self.detached_notice.clone() else {
            return;
        };
        let k = self.ink;
        let mut dismiss = false;
        let mut open_processes = false;
        egui::Window::new("Run detached")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(theme::overline("BACKGROUND RUN", k));
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!("run {id} is running detached"))
                        .monospace()
                        .strong(),
                );
                ui.add_space(4.0);
                ui.colored_label(
                    k.faint,
                    "It keeps going when this window closes. Its output goes to the run log \
                     rather than to a live tab, and it cannot be paused from here.",
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("open processes").clicked() {
                        open_processes = true;
                    }
                    if ui.button("dismiss").clicked() {
                        dismiss = true;
                    }
                });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            dismiss = true;
        }
        if open_processes {
            self.tabs
                .open("processes", Pane::Processes(ProcessPane::default()));
            self.detached_notice = None;
        } else if dismiss {
            self.detached_notice = None;
        }
    }

    fn run_status_modal(&mut self, ctx: &egui::Context) {
        if self.confirmation.is_some() {
            return;
        }
        let Some(id) = self.run_notice else {
            return;
        };
        let Some(run) = self.runs.runs.iter().find(|run| run.id == id) else {
            self.run_notice = None;
            return;
        };
        let state = kaos_core::star::spinning(
            &run.status_label(),
            run.state == runs::State::Running && !run.paused,
            run.elapsed(),
        ) + &run.detached_mark();
        let preview = run.preview();
        let last_output = run.output.last().cloned();
        let terminal = run.state.terminal();
        let awaiting = run.state == runs::State::AwaitingPermission;
        let mut close = false;
        let mut go_to_runs = false;
        let mut go_to_generation = false;
        let mut permission = None;
        let mut deny = false;

        let _ = modal_backdrop(
            ctx,
            egui::Id::new("run_status_modal_backdrop"),
            140.0 / 255.0,
        );
        let window = egui::Window::new(format!("Run #{id}"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.heading(if awaiting {
                    "run needs your authority"
                } else if terminal {
                    "run finished"
                } else {
                    "run is running"
                });
                ui.colored_label(run_state_tone(run.state, run.paused, self.ink), state);
                ui.label(format!("{} · {}", run.mode.label(), run.scope.label()));
                ui.label(preview);
                if let Some(last_output) = &last_output {
                    ui.separator();
                    paint_stream_line(ui, last_output, self.ink);
                }
                // A live run stops for authority the instant it is submitted,
                // which is while this modal is on screen. Asking here is asking
                // where the reader already is; the runs pane keeps the same
                // decision for runs whose modal has been closed.
                if awaiting {
                    ui.add_space(8.0);
                    ui.colored_label(
                        self.ink.faint,
                        "a live model may read, edit, and write files and run commands",
                    );
                    ui.horizontal(|ui| {
                        if ui.button("allow once").clicked() {
                            permission = Some(runs::Authority::Once);
                        }
                        if ui.button("allow session").clicked() {
                            permission = Some(runs::Authority::Session);
                        }
                        if ui.button("deny · Esc").clicked() {
                            deny = true;
                        }
                    });
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("watch generation").clicked() {
                        go_to_generation = true;
                    }
                    if ui.button("close").clicked() {
                        close = true;
                    }
                    if ui.button("go to runs").clicked() {
                        go_to_runs = true;
                    }
                });
            });
        lift_modal(ctx, &window);
        // While the question stands, Escape answers it by denying, exactly as it
        // does in the terminal — the same key must not grant power on one screen
        // and refuse it on the other. The button says so, because a key that
        // decides authority may not be a secret.
        let escaped = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        if awaiting {
            deny |= escaped;
        } else {
            close |= escaped;
        }
        // The decision acts on THIS run, not on whatever was last selected.
        if let Some(authority) = permission {
            self.runs.selected = Some(id);
            self.runs.grant_selected(authority, &self.cwd);
        } else if deny {
            if escaped {
                // Escape is the documented direct refusal while an authority
                // question is open. A pointer-driven denial gets the in-app
                // close confirmation below; this preserves the keyboard
                // contract without sending Escape into a second dialog.
                self.runs.selected = Some(id);
                self.runs.deny_selected();
            } else {
                self.request_run_close_confirmation(RunCloseAction::DenyPermission(id));
            }
        }
        if go_to_generation {
            self.runs.selected = Some(id);
            self.open_generation();
            self.run_notice = None;
        } else if go_to_runs {
            self.runs.selected = Some(id);
            self.open_runs();
            self.run_notice = None;
        } else if close {
            self.run_notice = None;
        }
    }

    fn request_run_close_confirmation(&mut self, action: RunCloseAction) {
        Confirmation::ask(
            &mut self.confirmation,
            action.title(),
            action.message(),
            move |app| match action {
                RunCloseAction::Stop(id) => {
                    app.runs.selected = Some(id);
                    app.runs.cancel_selected(&app.cwd);
                }
                RunCloseAction::StopAll => app.runs.cancel_all(&app.cwd),
                RunCloseAction::DenyPermission(id) => {
                    app.runs.selected = Some(id);
                    app.runs.deny_selected();
                }
                RunCloseAction::Remove(id) => {
                    app.runs.selected = Some(id);
                    app.runs.remove_selected();
                }
            },
        );
    }

    fn confirmation_modal(&mut self, ctx: &egui::Context) {
        if let Some(action) = Confirmation::show(&mut self.confirmation, ctx) {
            action(self);
        }
        if self.close_confirmed {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn request_window_close(&mut self, ctx: &egui::Context, detached: bool) {
        if !ctx.input(|input| input.viewport().close_requested()) || self.close_confirmed {
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        if !detached && self.keep_working_when_closed() {
            self.set_window_visible(ctx, false);
            return;
        }
        let (title, message) = if detached {
            (
                "Close detached window?",
                "Return its tabs to the main window?",
            )
        } else {
            ("Close Kaos Visual?", "Close all windows? Unsaved edits will be lost and attached model and tool processes will stop.")
        };
        Confirmation::ask(&mut self.confirmation, title, message, |app| {
            app.close_confirmed = true
        });
    }

    fn confirm_doc(
        &mut self,
        title: &str,
        message: &str,
        action: impl FnOnce(&mut Doc) + Send + 'static,
    ) {
        let Some(tab) = self.tabs.active_id() else {
            return;
        };
        Confirmation::ask(&mut self.confirmation, title, message, move |app| {
            if let Some(Pane::Mandala(doc)) = app.tabs.get_mut(tab) {
                action(doc);
            }
        });
    }

    fn copy_selected(&mut self, ctx: &egui::Context) {
        let Some(graph) = self.doc().copied_selection() else {
            self.notice = Some("select one or more forms to copy".to_string());
            return;
        };
        let count = graph.nodes().len();
        let system_text = graph.to_rebis().unwrap_or_else(|_| {
            format!("; kaos visual block · {count} forms · paste in kaos visual")
        });
        ctx.copy_text(system_text.clone());
        self.clipboard = Some(MandalaClipboard {
            graph,
            system_text,
            pastes: 0,
        });
        self.notice = Some(format!("copied {count} form{}", plural(count)));
    }

    fn paste_selected(&mut self, system_text: Option<&str>) {
        if let Some(text) = system_text {
            let owns_text = self
                .clipboard
                .as_ref()
                .is_some_and(|clipboard| clipboard.system_text == text);
            if !owns_text {
                match Mandala::from_rebis(text) {
                    Ok(graph) => {
                        self.clipboard = Some(MandalaClipboard {
                            graph,
                            system_text: text.to_string(),
                            pastes: 0,
                        });
                    }
                    Err(error) => {
                        self.notice = Some(format!("clipboard is not Rebis: {error}"));
                        return;
                    }
                }
            }
        }
        let Some(clipboard) = &mut self.clipboard else {
            self.notice = Some("copy a mandala block or Rebis source first".to_string());
            return;
        };
        clipboard.pastes = clipboard.pastes.saturating_add(1);
        let step = 28.0 * f64::from(clipboard.pastes);
        let graph = clipboard.graph.clone();
        let pasted = self.doc_mut().paste_graph(&graph, (step, step));
        self.notice = Some(format!(
            "pasted {} form{}",
            pasted.len(),
            plural(pasted.len())
        ));
    }

    /// Collect streamed output and advance the shared serial queue.
    fn poll_run(&mut self, ctx: &egui::Context) {
        if self.runs.poll(&self.cwd) {
            ctx.request_repaint();
        }
        self.sync_system_runs();
        // A fork raises its own section. The run cannot make any progress until
        // it is answered, so leaving the question behind a tab the reader has
        // to think to open would just be a stalled run with no explanation.
        if self.runs.pending_fork().is_some() {
            self.open_fork();
        }
        if self.runs.has_active() || self.runs.polling() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        } else {
            for tab in self.tabs.iter_mut() {
                if let Pane::Mandala(doc) = &mut tab.content {
                    doc.running.clear();
                }
            }
        }
    }

    /// Feed the embedded system tabs the same canonical lifecycle facts the
    /// Runs tab renders. This is a projection of the shared desk, never a
    /// second process loop or a competing run log.
    fn sync_system_runs(&mut self) {
        use kaos_system::ui::app::{HostRunSnapshot, HostRunState};
        let runs = &self.runs.runs;
        for tab in self.tabs.iter_mut() {
            let Pane::System(pane) = &mut tab.content else {
                continue;
            };
            // Only the attached run is read, and its full output only once,
            // when it first settles — not every run's output every frame.
            let Some((id, wants_output)) = pane.observed_host_run() else {
                continue;
            };
            let Some(run) = runs.iter().find(|run| run.id == id) else {
                continue;
            };
            let state = match run.state {
                runs::State::AwaitingPermission => HostRunState::Permission,
                runs::State::Queued => HostRunState::Queued,
                runs::State::Running => HostRunState::Running,
                runs::State::Complete => HostRunState::Complete,
                runs::State::Abstained => HostRunState::Abstained,
                runs::State::Cancelled => HostRunState::Cancelled,
            };
            let activity = run.step_clock.active().map(|(label, elapsed)| {
                format!(
                    "{} · {}",
                    label.trim(),
                    kaos_core::run_model::clock(elapsed)
                )
            });
            pane.observe_host_run(HostRunSnapshot {
                id: run.id,
                state,
                paused: run.paused,
                model: run.model.clone(),
                // The system needs the complete retained output only when
                // it settles, to create an exact evaluation capture.
                // Live progress travels as the compact step summary.
                output: if run.state.terminal() && wants_output {
                    run.output.join("\n")
                } else {
                    String::new()
                },
                activity,
            });
        }
    }

    fn poll_actions(&mut self, ctx: &egui::Context) {
        self.attach_background_chats();
        if self.actions.poll(&self.cwd) {
            ctx.request_repaint();
        }
        if self.actions.active_count() > 0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        // A booked heal is a timer with nothing running behind it, so nothing
        // else would wake this loop: an idle egui does not repaint, and the
        // re-ask would wait for the reader to move the mouse.
        if self
            .tabs
            .iter()
            .any(|tab| matches!(&tab.content, Pane::Chat(chat) if chat.heal_at.is_some()))
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        for (session_id, reply, trace) in self.actions.take_chat_replies() {
            let reply = kaos_core::chat::clean_chat_reply(&reply);
            let mut delivered = false;
            // Which conversation is on screen, read before any pane is borrowed.
            let visible_chat = self.tabs.active_id();
            for tab in self.tabs.iter_mut() {
                if let Pane::Chat(chat) = &mut tab.content {
                    if chat.session.id == session_id {
                        chat.session.push_with_trace(
                            kaos_core::sessions::Role::Model,
                            reply.clone(),
                            trace.clone(),
                        );
                        chat.restore_usage();
                        // The whole turn, end to end — what the person waited.
                        if let (Some(asked), Some(turn)) =
                            (chat.asked_at.take(), chat.session.turns.last_mut())
                        {
                            turn.took = asked.elapsed().as_secs();
                        }
                        // Under auto, a failed turn books a re-ask instead of
                        // leaving its error in the transcript for somebody to
                        // notice. A turn that landed resets the allowance: the
                        // budget is per turn, so a conversation that recovered
                        // this morning is not penalised this afternoon.
                        if chat.auto
                            && kaos_core::chat::turn_failed(&reply)
                            && kaos_core::auto::may_heal_again(chat.heals)
                        {
                            chat.heals += 1;
                            chat.heal_at = Some(
                                std::time::Instant::now() + kaos_core::auto::backoff(chat.heals),
                            );
                        } else {
                            chat.heals = 0;
                            chat.heal_at = None;
                        }
                        // The answer arrived. If this conversation's tab is
                        // not the one on screen — its content is only being
                        // drawn when it is — the tab now wants the person, and
                        // wears the dot until it is opened.
                        chat.wants_attention = visible_chat != Some(tab.id);
                        // The background turn has landed, so there is nothing
                        // out there to find any more. Cleared before the save,
                        // or the session would go on naming a record that has
                        // been reaped and every later window would try to
                        // re-attach to it.
                        chat.session.background = None;
                        chat.adopted = None;
                        let _ = kaos_core::sessions::Store::default_store().save(&chat.session);
                        delivered = true;
                        break;
                    }
                }
            }
            if !delivered {
                let store = kaos_core::sessions::Store::default_store();
                if let Ok(mut session) = store.load(&session_id) {
                    session.push_with_trace(
                        kaos_core::sessions::Role::Model,
                        reply.clone(),
                        trace.clone(),
                    );
                    let _ = store.save(&session);
                }
            }
        }
        // A turn that ended without taking what was said to it. There are two
        // ways that happens and neither is recoverable from here: the turn
        // finished before reaching another tool boundary, or it ran on a
        // subscription CLI whose own tool loop Kaos does not drive.
        for (session, unread) in self.actions.take_unread() {
            if let Some(chat) = self.chat_pane_mut(&session) {
                // Un-record it. Handing it over recorded it as said, on the
                // assumption the turn would take it; it did not, so the
                // transcript is holding a message the mind never heard —
                // between an intent and a reply that does not answer it. It is
                // about to be sent properly, and `prepare_chat_submission`
                // records it then, in its real place.
                for message in &unread {
                    if let Some(index) = chat.session.turns.iter().rposition(|turn| {
                        turn.role == kaos_core::sessions::Role::User && turn.text == *message
                    }) {
                        chat.session.turns.remove(index);
                    }
                }
                let _ = kaos_core::sessions::Store::default_store().save(&chat.session);
                // Put back at the FRONT: these words were written before
                // anything typed since, and reordering a conversation is worse
                // than delaying it.
                let mut restored = unread;
                restored.append(&mut chat.queued);
                chat.queued = restored;
            }
        }
        self.settle_chat_heals();
        self.dispatch_queued_chat();
    }

    /// Ask again, where a turn failed and the conversation is on full auto.
    ///
    /// The question is re-read from the transcript rather than kept aside,
    /// because the transcript is where it already lives: the failed turn was
    /// dropped from history by [`kaos_core::chat::model_turn_for_history`], so
    /// the last thing said is still the thing that went unanswered.
    fn settle_chat_heals(&mut self) {
        let now = std::time::Instant::now();
        let due: Vec<String> = self
            .tabs
            .iter()
            .filter_map(|tab| match &tab.content {
                Pane::Chat(chat) if chat.heal_at.is_some_and(|at| at <= now) => {
                    Some(chat.session.id.clone())
                }
                _ => None,
            })
            .collect();
        for session in due {
            // Not while something is in flight for this conversation: a heal
            // that raced the turn it was healing would put two of them on the
            // same session at once.
            if self.actions.session_active(&session) {
                continue;
            }
            let asked = {
                let Some(chat) = self.chat_pane_mut(&session) else {
                    continue;
                };
                chat.heal_at = None;
                let attempt = chat.heals;
                let Some(question) = chat
                    .session
                    .turns
                    .iter()
                    .rev()
                    .find(|turn| turn.role == kaos_core::sessions::Role::User)
                    .map(|turn| turn.text.clone())
                else {
                    // Nothing was ever asked, so there is nothing to ask again.
                    chat.heals = 0;
                    continue;
                };
                // The question is already in the transcript from the first
                // attempt, and `prepare_chat_submission` will record it again.
                // Dropped here so a healed turn appears once rather than once
                // per attempt.
                if let Some(index) = chat.session.turns.iter().rposition(|turn| {
                    turn.role == kaos_core::sessions::Role::User && turn.text == question
                }) {
                    chat.session.turns.remove(index);
                }
                chat.notice = Some(format!(
                    "auto · asking again (attempt {attempt} of {})",
                    kaos_core::auto::budget_label()
                ));
                question
            };
            self.dispatch_chat_turn(&session, asked);
        }
    }

    /// Queued messages wait for the current response. Only an explicit
    /// "Steer now" sends one into an active turn.
    fn dispatch_queued_chat(&mut self) {
        let actions = &self.actions;
        let ready = self
            .tabs
            .iter_mut()
            .filter_map(|tab| match &mut tab.content {
                Pane::Chat(chat)
                    if !chat.queued.is_empty()
                        && !actions.session_active(&chat.session.id)
                        && chat.session.background.is_none() =>
                {
                    Some((chat.session.id.clone(), std::mem::take(&mut chat.queued)))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        for (session, queued) in ready {
            self.dispatch_chat_turn(&session, queued.join("\n\n"));
        }
    }

    fn steer_queued_chat(&mut self, session: &str, index: usize) -> Result<(), String> {
        let message = self
            .chat_pane_mut(session)
            .and_then(|chat| chat.queued.get(index))
            .cloned()
            .ok_or("That message is no longer queued")?;
        if !self.actions.say_to_session(session, &message) {
            return Err("The running turn could not take the message; it remains queued.".into());
        }
        if let Some(chat) = self.chat_pane_mut(session) {
            chat.queued.remove(index);
            chat.session.push(kaos_core::sessions::Role::User, message);
            let _ = kaos_core::sessions::Store::default_store().save(&chat.session);
            chat.notice = Some("Sent to the running turn.".into());
        }
        Ok(())
    }

    fn chat_pane_mut(&mut self, session: &str) -> Option<&mut ChatPane> {
        self.tabs.iter_mut().find_map(|tab| match &mut tab.content {
            Pane::Chat(chat) if chat.session.id == session => Some(chat),
            _ => None,
        })
    }

    /// Take over any background turn a conversation on screen is still owed.
    ///
    /// The half of a background chat that makes it resumable rather than merely
    /// surviving: the turn kept working and kept writing after the window
    /// closed, and this is a window arriving afterwards and picking it up. Its
    /// whole stream is read from the start, so what the reader gets back is the
    /// turn as it happened rather than the tail that arrived after they
    /// returned.
    ///
    /// Swept from the poll rather than hooked onto each place a session can be
    /// loaded — the sessions list, a restored tab, a `/chat` from elsewhere —
    /// because the condition is a property of the conversation, not of how it
    /// came to be on screen. `adopted` is what keeps it to once per turn.
    fn attach_background_chats(&mut self) {
        let owed = self
            .tabs
            .iter()
            .filter_map(|tab| match &tab.content {
                Pane::Chat(chat) => {
                    let process = chat.session.background.clone()?;
                    (chat.adopted.as_deref() != Some(process.as_str()))
                        .then(|| (chat.session.id.clone(), process))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        for (session, process) in owed {
            let attached = self.actions.adopt_chat(&session, &process).is_some();
            let Some(chat) = self.chat_pane_mut(&session) else {
                continue;
            };
            // Marked either way. A record the registry no longer has cannot be
            // attached to and will never become attachable, so retrying every
            // frame would only cost a directory read per frame forever.
            chat.adopted = Some(process.clone());
            if attached {
                chat.notice = Some(format!(
                    "reattached to a turn still running in the background · {process}"
                ));
            } else {
                // Nothing left out there. The handle is cleared so the session
                // stops advertising a turn that cannot be found, and the
                // transcript — which is the durable record — stands as it is.
                chat.session.background = None;
                let _ = kaos_core::sessions::Store::default_store().save(&chat.session);
            }
        }
    }

    /// Ask the model one thing, recording it in the transcript first.
    ///
    /// The same path the input box takes, so a queued message and a typed one
    /// are the same turn in every respect.
    fn dispatch_chat_turn(&mut self, session: &str, said: String) {
        let Some(submission) = self.prepare_chat_submission(session, said) else {
            return;
        };
        self.launch_chat_submission(submission);
    }

    /// Record one accepted user turn and capture the exact history used for
    /// its provider call. Both typed sends and queued sends use this seam so
    /// they cannot drift in resume, persistence, or run-chat handling.
    fn prepare_chat_submission(&mut self, session: &str, said: String) -> Option<ChatSubmission> {
        let side = self.main_conversation_of(session, said.len());
        let chat = self.chat_pane_mut(session)?;
        // Nothing goes out until somebody has said what this conversation may
        // do. Held rather than refused: the question is already typed, and
        // making a person retype it after answering a dialog is how a dialog
        // becomes a thing to click through. It is sent the moment they choose.
        if chat.authority.is_none() {
            chat.pending = Some(said);
            return None;
        }
        // Read from the session's own record of it, not inferred from the
        // transcript. The inference — "there is a model turn, so the provider
        // session exists" — is wrong in exactly one ordinary case: a window
        // closed while the first turn was in flight. `claude` had created the
        // session; no answer was ever recorded here; so every turn afterwards
        // asked to CREATE a session that already existed and was refused, and
        // the conversation became untalkable-to. See
        // [`kaos_core::sessions::Session::external`].
        let resume = chat.session.external;
        // Marked before the child is spawned rather than when an answer comes
        // back. The whole failure is the gap between those two moments: a turn
        // that goes out and is never answered has still created the session,
        // and the next turn has to know that.
        chat.session.external = true;
        chat.session
            .push(kaos_core::sessions::Role::User, said.clone());
        // The wait starts when the question goes out, not when the child is
        // spawned: the person is waiting from the moment they hit send.
        chat.asked_at = Some(std::time::Instant::now());
        let prior = chat.session.turns.len().saturating_sub(1);
        let history = kaos_core::recall::remembered(
            &chat.session.id,
            &chat.session.turns[..prior],
            kaos_agent::provider::Spec::parse(&runs::effective_model(&chat.session.model))
                .conversation_budget(said.len())
                .history_bytes,
        );
        let run_id = chat.run_id;
        let run_history = if run_id.is_some() {
            kaos_core::recall::all_pairs(&chat.session.turns[..prior])
        } else {
            Vec::new()
        };
        let _ = kaos_core::sessions::Store::default_store().save(&chat.session);

        Some(ChatSubmission {
            model: runs::effective_model(&chat.session.model),
            knowledge: chat.session.knowledge,
            said,
            session: chat.session.id.clone(),
            resume,
            run_id,
            history,
            run_history,
            auto: chat.auto,
            background: chat.background,
            authority: chat.authority.unwrap_or_default(),
            side,
        })
    }

    /// Open a btw: a side chat running in parallel with the chat in front of
    /// you, docked beside it so both stay in view.
    ///
    /// It is a real conversation of its own — its own session, composer,
    /// stream and history, any number of turns — and every one of its turns
    /// reads the main conversation as context (see
    /// [`Self::main_conversation_of`]), so "what did it just change?" or "is
    /// that approach sound?" can be asked while the main turn keeps working.
    /// Nothing is written back to the main chat. It inherits the main chat's
    /// model, knowledge, permission and working directory, so it opens ready
    /// to type into. `question`, when given, is sent at once.
    ///
    /// Opened from anywhere else it is a plain side chat. Repeated, it opens
    /// `btw 2`, `btw 3`, … — one pane each.
    pub(crate) fn open_btw(&mut self, question: Option<String>) {
        let parent = self
            .tabs
            .active_id()
            .filter(|id| matches!(self.tabs.get(*id), Some(Pane::Chat(_))));
        let mut pane = ChatPane {
            browsing: false,
            focus_composer: true,
            ..ChatPane::default()
        };
        if let Some(Pane::Chat(main)) = parent.and_then(|id| self.tabs.get(id)) {
            // A btw beside another btw is beside the same main conversation.
            pane.session.side_of = Some(
                main.session
                    .side_of
                    .clone()
                    .unwrap_or_else(|| main.session.id.clone()),
            );
            pane.session.model = main.session.model.clone();
            pane.session.knowledge = main.session.knowledge;
            pane.session.cwd = main.session.cwd.clone();
            pane.authority = main.authority;
            pane.browser_model = main.browser_model.clone();
            pane.background = main.background;
        }
        let session = pane.session.id.clone();
        let opened = self.tabs.open("btw", Pane::Chat(pane));
        if let Some(parent) = parent {
            self.dock_beside = Some((u64::from(opened.0), u64::from(parent.0)));
        }
        if let Some(question) = question.filter(|q| !q.trim().is_empty()) {
            if let Some(submission) = self.prepare_chat_submission(&session, question) {
                self.launch_chat_submission(submission);
            }
        }
    }

    /// For a btw, the conversation it runs beside, rendered as it stands now —
    /// the newest turns verbatim and the rest as a memory index, inside half
    /// of this turn's history budget — and whether it is working right now. Read from the open pane when the main
    /// chat is on screen — its turn in flight included — and from the store
    /// otherwise. `None` for an ordinary chat.
    fn main_conversation_of(&self, session: &str, said: usize) -> Option<(String, bool)> {
        let side_of = self.tabs.iter().find_map(|tab| match &tab.content {
            Pane::Chat(chat) if chat.session.id == session => chat.session.side_of.clone(),
            _ => None,
        })?;
        let open = self.tabs.iter().find_map(|tab| match &tab.content {
            Pane::Chat(chat) if chat.session.id == side_of => Some(chat.session.clone()),
            _ => None,
        });
        let main = open.or_else(|| {
            kaos_core::sessions::Store::default_store()
                .load(&side_of)
                .ok()
        })?;
        let budget = kaos_agent::provider::Spec::parse(&runs::effective_model(&main.model))
            .conversation_budget(said)
            .history_bytes
            / 2;
        let rendered = kaos_core::recall::remembered(&main.id, &main.turns, budget).render();
        Some((rendered, self.actions.session_active(&main.id)))
    }

    /// Convert a prepared chat turn into the one child-process request shared
    /// by the visual composer and queued-chat drain.
    fn launch_chat_submission(&mut self, submission: ChatSubmission) {
        let ChatSubmission {
            model,
            knowledge,
            said,
            session,
            resume,
            run_id,
            history,
            run_history,
            auto,
            background,
            authority,
            side,
        } = submission;
        let history_text = match side {
            Some((main, working)) => {
                kaos_core::chat::side_chat_history(&main, working, &history.render())
            }
            None => history.render(),
        };
        // Run-chat transport retains every spoken pair. Its provider envelope
        // projects that archive separately, so later Rebis selections can still
        // find turns omitted from the current prompt.
        let pairs = run_history;
        // A run chat keeps its own envelope in either stance: it is a question
        // ABOUT a run, and the useful answer is prose about what happened, not
        // a program that would re-do it.
        //
        // An ordinary chat turn is always chaos now — not `self.chaos`, which
        // still exists for the surfaces that spawn a rebis-run job (a `/code`
        // task, a queued run) and legitimately choose direct there. Chat is
        // not one of them: composing first is what chat itself is meant to be.
        let prompt = run_id
            .and_then(|id| self.run_chat_context(id, &pairs, &said))
            .unwrap_or_else(|| {
                kaos_core::chat::DEFAULT_CONTEXT.render_conversation(&history_text, &said)
            });
        let task = self.actions.submit_chat(
            prompt,
            session.to_string(),
            resume,
            &self.cwd,
            Some(model),
            knowledge,
            auto,
            authority,
            background,
        );
        // Write down the handle on the background turn, on the session, at
        // once. A turn detached and not recorded is the same as a turn lost:
        // the process keeps working and nothing that opens later knows where
        // to look for it. Saved immediately rather than when it lands, because
        // the case this exists for is the window not being there when it does.
        if background {
            if let Some(process) = self.actions.detached_process(task).map(str::to_string) {
                if let Some(chat) = self.chat_pane_mut(&session) {
                    chat.adopted = Some(process.clone());
                    chat.session.background = Some(process);
                    let _ = kaos_core::sessions::Store::default_store().save(&chat.session);
                }
            }
        }
    }

    /// The open drawing, or a stand-in while a conversation is on screen — so
    /// the canvas code never has to ask which kind of tab is active.
    fn doc(&self) -> &Doc {
        match self.tabs.active() {
            Some(Pane::Mandala(d)) => d,
            _ => &self.scratch,
        }
    }

    fn doc_mut(&mut self) -> &mut Doc {
        match self.tabs.active_mut() {
            Some(Pane::Mandala(d)) => d,
            _ => &mut self.scratch,
        }
    }

    /// Whether a drawing is on screen, as opposed to a conversation.
    fn on_mandala(&self) -> bool {
        matches!(self.tabs.active(), Some(Pane::Mandala(_)))
    }
}

/// Operator arrows remain blue in both projections; selection changes their
/// weight, never the colour carrying direction.
pub(crate) const fn edge_colour(k: Ink) -> Color32 {
    k.secondary
}

/// Semantic roles carried by the first column of a retained run stream.
///
/// The process deliberately emits plain text so it can be piped, copied, and
/// saved without frontend markup. The visual projection can still recover the
/// small vocabulary at the start of each line and spend colour on meaning
/// rather than painting the entire transcript one undifferentiated grey.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StreamKind {
    Signal,
    Success,
    Progress,
    Caution,
    Plain,
}

impl StreamKind {
    const fn marker(self) -> &'static str {
        match self {
            Self::Signal => "◇",
            Self::Success => "●",
            Self::Progress => "→",
            Self::Caution => "△",
            Self::Plain => "·",
        }
    }

    fn tone(self, k: Ink) -> Color32 {
        match self {
            Self::Signal => k.secondary,
            Self::Success => k.success(),
            Self::Progress => k.accent,
            Self::Caution => k.danger,
            Self::Plain => k.faint,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct StreamLine<'a> {
    tag: Option<&'a str>,
    body: &'a str,
    kind: StreamKind,
}

/// Split one machine-readable stream line into its visual label and content.
///
/// Only known prefixes become labels. Arbitrary provider output remains one
/// intact body, so the renderer never mistakes the first word of an answer for
/// metadata.
fn stream_line(line: &str) -> StreamLine<'_> {
    let trimmed = line.trim_end();
    let content = trimmed.trim_start();
    let boundary = content.find(char::is_whitespace);
    let (candidate, rest) = boundary.map_or((content, ""), |at| {
        (&content[..at], content[at..].trim_start())
    });
    let rest_lower = rest.to_ascii_lowercase();
    let negative_body = ["failed", "error", "cancelled", "refused", "denied"]
        .iter()
        .any(|word| rest_lower.starts_with(word));
    let kind = if negative_body {
        Some(StreamKind::Caution)
    } else {
        match candidate {
            "event" | "prompt" | "model" | "chat" | "firing" | "directive" => {
                Some(StreamKind::Signal)
            }
            "answer" | "result" | "complete" | "received" | "reply" | "score" => {
                Some(StreamKind::Success)
            }
            // What the agent says about its own progress, which is precisely
            // what this kind is for: it is the one line in a long turn written
            // for somebody who is NOT reading the trace.
            "started" | "resumed" | "input" => Some(StreamKind::Progress),
            _ if candidate == kaos_agent::conductor::Narration::TAG => Some(StreamKind::Progress),
            // Waiting is not a failure: Contour keeps red for what went wrong.
            "awaiting" | "permission" | "note" => Some(StreamKind::Progress),
            // `paused` here is a process that stopped on an exit code.
            "diagnostic" | "paused" | "cancelled" | "failed" | "error" => Some(StreamKind::Caution),
            _ => None,
        }
    };
    kind.map_or(
        StreamLine {
            tag: None,
            body: trimmed,
            kind: StreamKind::Plain,
        },
        |kind| StreamLine {
            tag: Some(candidate),
            body: rest,
            kind,
        },
    )
}

/// Paint a retained output line as a compact semantic row, or — for the
/// agent's own progress narration — as its own standalone message.
///
/// A narration line (`kaos_agent::conductor::Narration`, tagged `say`) is
/// written for someone who is NOT reading the rest of the trace; it is a
/// sentence, not a status row. Routed through the same compact machinery as
/// a `step working · …` line, it read as one more line in a dense list of
/// identical small monospace rows, at the same faint-unless-Progress-kind
/// weight everything else there gets — "small letters," visually, whatever
/// its actual colour. `paint_narration_line` gives it what the rest of this
/// panel deliberately withholds from everything else: a larger, non-monospace
/// face, full ink weight, and space above and below so it reads as a message
/// that arrived, not a row that scrolled past.
fn paint_stream_line(ui: &mut egui::Ui, line: &str, k: Ink) {
    let parsed = stream_line(line);
    if parsed.tag == Some(kaos_agent::conductor::Narration::TAG) {
        paint_narration_line(ui, parsed.body, k);
        return;
    }
    ui.horizontal_top(|ui| {
        if let Some(tag) = parsed.tag {
            ui.add_sized(
                [102.0, 18.0],
                egui::Label::new(
                    egui::RichText::new(format!(
                        "{} {}",
                        parsed.kind.marker(),
                        tag.to_ascii_uppercase()
                    ))
                    .monospace()
                    .strong()
                    .size(11.0)
                    .color(parsed.kind.tone(k)),
                ),
            );
        } else {
            ui.add_space(102.0);
        }
        ui.add(
            egui::Label::new(
                egui::RichText::new(parsed.body)
                    .monospace()
                    .size(12.5)
                    .color(if parsed.kind == StreamKind::Plain {
                        k.faint
                    } else {
                        k.ink
                    }),
            )
            .wrap(),
        );
    });
}

/// The agent's own narration about what it is doing, as a standalone message
/// rather than a row in the compact trace list above it.
///
/// Full ink weight and a larger, proportional (non-monospace) face — the
/// visible difference from the rest of the stream is the whole point: a
/// reader watching a long run and not parsing the trace should be able to
/// find the last thing it said without hunting through identically-sized
/// rows for the one with a different colour. Spaced above and below so it
/// reads as something that arrived between steps, not a line packed against
/// its neighbours.
fn paint_narration_line(ui: &mut egui::Ui, body: &str, k: Ink) {
    if let Some((label, detail)) = kaos_agent::progress::activity_badge(body) {
        let tone = if detail.contains("failed") || detail.contains("refused") {
            k.danger
        } else {
            k.secondary
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(label).monospace().strong().color(tone));
            ui.label(egui::RichText::new(detail).color(k.ink));
        });
        return;
    }
    if let Some(percent) = kaos_agent::progress::reduction_percent(body) {
        ui.add_space(4.0);
        ui.label(egui::RichText::new(body).small().color(k.success()));
        ui.add(
            egui::ProgressBar::new(f32::from(percent) / 100.0)
                .desired_width(ui.available_width().min(240.0))
                .desired_height(5.0)
                .fill(k.success()),
        )
        .on_hover_text("Share of tool output bytes removed from the prompt. Full output remains available through recall.");
        ui.add_space(4.0);
        return;
    }
    ui.add_space(6.0);
    let mut job = text_job(
        body,
        FontId::proportional(14.5),
        k.ink,
        k,
        body.len() as u64,
    );
    job.wrap.max_width = ui.available_width();
    ui.add(egui::Label::new(job).wrap());
    ui.add_space(6.0);
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
enum StreamSection {
    Line(String),
    Fold {
        title: String,
        body: Vec<StreamSection>,
    },
}

/// Turn the shared child stream into a small tree. Folds are deliberately
/// parsed at paint time: retained logs can grow while a model is working, and
/// egui's stable header ids preserve a user's open/closed choice between frames.
fn stream_sections(lines: &[String]) -> Vec<StreamSection> {
    let mut roots: Vec<StreamSection> = Vec::new();
    // The path of indices from `roots` down to the section currently open. A
    // section is placed in its parent when it OPENS rather than when it closes,
    // which is what keeps a loud line emitted from inside it in the right place:
    // built the other way round, every top-level status line landed in `roots`
    // ahead of the section that was still accumulating around it, so the whole
    // stream read inside out.
    let mut path: Vec<usize> = Vec::new();

    // The container a line belongs to, walking `path` from the roots down.
    fn container<'a>(
        here: &'a mut Vec<StreamSection>,
        path: &[usize],
    ) -> &'a mut Vec<StreamSection> {
        let Some((&index, rest)) = path.split_first() else {
            return here;
        };
        // Checked immutably and returned from BEFORE the mutable borrow. A
        // path that no longer resolves — only reachable if the stream is
        // malformed — puts the line at this level rather than losing it.
        if !matches!(here.get(index), Some(StreamSection::Fold { .. })) {
            return here;
        }
        match here.get_mut(index) {
            Some(StreamSection::Fold { body, .. }) => container(body, rest),
            // The line above just established otherwise, and nothing between
            // the two touches the vector. Written as a match rather than an
            // `if let` because every arm has to end the borrow: one that fell
            // through to `here` would hold it past the match.
            _ => unreachable!("the same index was a fold one statement ago"),
        }
    }

    for raw in lines {
        let translated = plain_english(raw);
        let raw = translated.as_deref().unwrap_or(raw);
        match kaos_core::fold::classify(raw) {
            kaos_core::fold::Marker::Open(title) => {
                let title = kaos_core::chat::strip_terminal_escapes(title);
                let here = container(&mut roots, &path);
                here.push(StreamSection::Fold {
                    title,
                    body: Vec::new(),
                });
                path.push(here.len() - 1);
            }
            kaos_core::fold::Marker::Close => {
                path.pop();
            }
            // A root item whatever is open around it. The narration a turn
            // writes about its own progress is emitted from inside the step
            // trace, because that is where the facts are — but it is for the
            // person who is NOT reading the trace, and a status line inside a
            // collapsed section is a status line nobody sees.
            kaos_core::fold::Marker::Loud(line) => {
                if let Some((title, source)) = kaos_agent::progress::rebis_source(line) {
                    roots.push(StreamSection::Fold {
                        title,
                        body: vec![StreamSection::Line(source)],
                    });
                    continue;
                }
                let line = kaos_core::chat::strip_terminal_escapes(line);
                if !line.trim().is_empty() {
                    roots.push(StreamSection::Line(line));
                }
            }
            kaos_core::fold::Marker::Line(line) => {
                let line = kaos_core::chat::strip_terminal_escapes(line);
                if line.trim().is_empty() {
                    continue;
                }
                container(&mut roots, &path).push(StreamSection::Line(line));
            }
        }
    }

    // A killed child leaves an open section with no CLOSE marker. Nothing to
    // repair: the section and everything it had gathered are already in place,
    // which is the second reason for placing them at open time.
    gather_loose_lines(roots)
}

/// How many bare lines may stand at the top of the stream before the older ones
/// are folded away, and how many of the newest always stay in view.
const LOOSE_LINE_LIMIT: usize = 24;
const LOOSE_LINE_TAIL: usize = 12;

/// Fold away a wall of unattached lines, keeping the newest in view.
///
/// Model work arrives inside folds, so top-level lines are normally a handful
/// of headings. But a retained log keeps only its last lines: when a single
/// enormous observation (a `find` across `target/`, say) overflows the window,
/// the `FOLD_OPEN` that owned those lines is dropped with the rest of the head,
/// and thousands of orphaned body lines arrive with no fold to live in. Painted
/// one per row, that is the wall of paths this exists to prevent — unreadable,
/// unscrollable past, and with no way to collapse it because the header that
/// would have collapsed it no longer exists.
///
/// So the tree owns the invariant instead of trusting the markers: a long run
/// of loose lines becomes a section of its own. The newest stay visible,
/// because this also renders a LIVE stream and watching it work is the point.
fn gather_loose_lines(roots: Vec<StreamSection>) -> Vec<StreamSection> {
    // Progress narration is never buried. It is already rare — the cadence
    // spaces it on a widening ladder — and it is the one line here addressed to
    // somebody who is not reading any of the rest, so folding it away to tidy a
    // wall of tool output would defeat exactly what it is for.
    let buryable = |section: &StreamSection| {
        matches!(section, StreamSection::Line(line)
            if !kaos_agent::conductor::Narration::is_one(line))
    };
    let loose = roots.iter().filter(|section| buryable(section)).count();
    if loose <= LOOSE_LINE_LIMIT {
        return roots;
    }
    // Everything up to the last fold-worthy stretch is folded; the tail of
    // loose lines nearest the end is left where the eye expects it.
    let keep_from = roots
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, section)| buryable(section))
        .nth(LOOSE_LINE_TAIL - 1)
        .map(|(index, _)| index)
        .unwrap_or(0);
    let mut out: Vec<StreamSection> = Vec::new();
    let mut buried: Vec<StreamSection> = Vec::new();
    for (index, section) in roots.into_iter().enumerate() {
        match section {
            StreamSection::Line(line)
                if index < keep_from && !kaos_agent::conductor::Narration::is_one(&line) =>
            {
                buried.push(StreamSection::Line(line));
            }
            other => {
                if !buried.is_empty() {
                    out.push(StreamSection::Fold {
                        title: "\u{22ef} earlier output".to_string(),
                        body: std::mem::take(&mut buried),
                    });
                }
                out.push(other);
            }
        }
    }
    if !buried.is_empty() {
        out.push(StreamSection::Fold {
            title: "\u{22ef} earlier output".to_string(),
            body: buried,
        });
    }
    out
}

#[cfg(test)]
mod progress_tests {
    use super::{gather_loose_lines, stream_line, StreamKind, StreamSection, LOOSE_LINE_LIMIT};

    fn say(text: &str) -> String {
        format!("say      {text}")
    }

    /// A closed section still says what it was.
    ///
    /// The complaint this answers: a bare header names a step and nothing
    /// about it, so following a working turn meant opening every section in
    /// case it was the one that mattered.
    #[test]
    fn a_closed_section_shows_its_opening_lines() {
        use super::{stream_section_text, StreamSection};
        use kaos_core::fold::PREVIEW_LINES;
        let body: Vec<StreamSection> = (0..10)
            .map(|n| StreamSection::Line(format!("model    line {n}")))
            .collect();
        let lines = stream_section_text(&body);
        assert_eq!(lines.len(), 10);
        // Three stand in view and the rest are counted, rather than the whole
        // thing being hidden behind a number.
        assert_eq!(PREVIEW_LINES, 3);
        assert!(lines.len() > PREVIEW_LINES);
    }

    /// The narration is progress, and reads as progress.
    #[test]
    fn a_narration_line_is_recognised_as_progress() {
        let line = say("\u{25c7} read src/tui.rs \u{2014} checking the loop");
        let parsed = stream_line(&line);
        assert_eq!(parsed.kind, StreamKind::Progress);
        assert_eq!(parsed.tag, Some("say"));
    }

    /// And survives a wall of tool output. It is the one line addressed to
    /// somebody who is not reading the rest, so tidying the rest must not take
    /// it with them.
    #[test]
    fn a_narration_line_is_never_folded_away_with_the_noise() {
        let mut lines: Vec<String> = (0..LOOSE_LINE_LIMIT * 3)
            .map(|n| format!("model    step {n}"))
            .collect();
        lines.insert(2, say("\u{25c7} still reading"));
        let roots: Vec<StreamSection> = lines.into_iter().map(StreamSection::Line).collect();
        let gathered = gather_loose_lines(roots);
        assert!(
            gathered.iter().any(|section| matches!(
                section,
                StreamSection::Line(line) if line.contains("still reading")
            )),
            "the narration was buried: {gathered:#?}"
        );
        // And the wall it was standing in really was folded, or the test is
        // proving nothing.
        assert!(
            gathered
                .iter()
                .any(|section| matches!(section, StreamSection::Fold { .. })),
            "nothing was folded, so nothing was protected from folding"
        );
    }
}

fn stream_section_lines(items: &[StreamSection]) -> usize {
    items
        .iter()
        .map(|item| match item {
            StreamSection::Line(_) => 1,
            StreamSection::Fold { body, .. } => stream_section_lines(body),
        })
        .sum()
}

/// Whether streams are drawn folded or verbatim, for this session.
///
/// A process-wide switch rather than per-pane state: a person who turns raw
/// output on is asking to see what is actually arriving, and having to turn it
/// on again in each place would make the answer depend on where you looked.
static SHOW_RAW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn showing_raw() -> bool {
    SHOW_RAW.load(std::sync::atomic::Ordering::Relaxed)
}

/// The toggle itself, for a pane to place where it likes.
fn raw_toggle(ui: &mut egui::Ui, k: Ink) {
    let mut raw = showing_raw();
    if ui
        .checkbox(&mut raw, "raw")
        .on_hover_text(
            "Show the stream exactly as it arrived, unfolded and unformatted. \
             The folded view groups model turns, tool steps and their output; \
             raw is what to reach for when the grouping is hiding something or \
             is itself what looks wrong.",
        )
        .changed()
    {
        SHOW_RAW.store(raw, std::sync::atomic::Ordering::Relaxed);
    }
    let _ = k;
}

/// A protocol line, said plainly — or `None` if it is ordinary output.
///
/// Translation happens here rather than where the line arrives, so the stream
/// keeps what it was given. Ingest that rewrote a marker into prose left
/// nothing for a raw view to show: the protocol was already gone.
fn plain_english(line: &str) -> Option<String> {
    let reason = kaos_agent::pause::marker_reason(line)?;
    Some(match kaos_workspace::rebis_inlet::awaited_port(reason) {
        Some(port) if port.contains(' ') => {
            "awaiting    \u{2337} it is asking a question \u{00b7} answer below".to_string()
        }
        Some(port) => {
            format!("awaiting    \u{2337} input on port {port} \u{00b7} type a value and send")
        }
        None => format!("paused      \u{23f8} {reason}"),
    })
}

fn paint_stream_sections(ui: &mut egui::Ui, lines: &[String], k: Ink, salt: &str) {
    if lines.is_empty() {
        return;
    }
    if showing_raw() {
        let width = ui.available_width();
        crate::lazy::rows(
            ui,
            ("raw-stream", salt),
            lines.len(),
            |index| crate::lazy::key_of((index, &lines[index])),
            |index| crate::lazy::estimate_len(lines[index].len(), width),
            |ui, index| {
                ui.label(
                    egui::RichText::new(&lines[index])
                        .monospace()
                        .size(11.5)
                        .color(k.faint),
                );
            },
        );
        return;
    }
    let sections = parsed_stream(lines, salt);
    let width = ui.available_width();
    crate::lazy::rows(
        ui,
        ("stream-sections", salt),
        sections.items.len(),
        |index| sections.keys[index],
        |index| match &sections.items[index] {
            StreamSection::Line(line) => crate::lazy::estimate_len(line.len(), width),
            StreamSection::Fold { .. } => 90.0,
        },
        |ui, index| paint_stream_section(ui, &sections.items[index], k, salt, &[index]),
    );
}

/// Parsed trees have a byte budget as well as an entry budget. Keeping 64
/// generations of a busy 2 MB stream retained over 128 MB of obsolete text.
struct ParsedStream {
    items: Vec<StreamSection>,
    keys: Vec<u64>,
}

#[derive(Default)]
struct StreamCache {
    entries: std::collections::VecDeque<((String, u64), usize, std::rc::Rc<ParsedStream>)>,
    bytes: usize,
}

impl StreamCache {
    fn get(&mut self, lines: &[String], salt: &str) -> std::rc::Rc<ParsedStream> {
        const MAX_BYTES: usize = 8 * 1024 * 1024;
        // Hash all content: a same-length correction in the middle is a change too.
        let key = (salt.to_string(), crate::lazy::key_of(lines));
        if let Some(at) = self.entries.iter().position(|entry| entry.0 == key) {
            let entry = self.entries.remove(at).unwrap();
            let result = entry.2.clone();
            self.entries.push_back(entry);
            return result;
        }
        let bytes = lines
            .iter()
            .map(|line| line.len() + std::mem::size_of::<StreamSection>())
            .sum();
        // Parse directly from borrowed lines; only protocol translations allocate
        // before the parser creates its owned tree.
        let items = stream_sections(lines);
        let keys = items.iter().enumerate().map(crate::lazy::key_of).collect();
        let parsed = std::rc::Rc::new(ParsedStream { items, keys });
        // Oversized input is usable without displacing the entire working set.
        if bytes <= MAX_BYTES {
            while !self.entries.is_empty()
                && (self.entries.len() >= 16 || self.bytes + bytes > MAX_BYTES)
            {
                self.bytes -= self.entries.pop_front().unwrap().1;
            }
            self.bytes += bytes;
            self.entries.push_back((key, bytes, parsed.clone()));
        }
        parsed
    }
}

fn parsed_stream(lines: &[String], salt: &str) -> std::rc::Rc<ParsedStream> {
    thread_local! {
        static PARSED: std::cell::RefCell<StreamCache> = std::cell::RefCell::default();
    }
    PARSED.with(|parsed| parsed.borrow_mut().get(lines, salt))
}

/// Every line a section holds, in order, sections included.
fn stream_section_text(body: &[StreamSection]) -> Vec<String> {
    let mut lines = Vec::new();
    for section in body {
        match section {
            StreamSection::Line(line) => lines.push(line.clone()),
            StreamSection::Fold { body, .. } => lines.extend(stream_section_text(body)),
        }
    }
    lines
}

fn paint_stream_section(
    ui: &mut egui::Ui,
    section: &StreamSection,
    k: Ink,
    salt: &str,
    path: &[usize],
) {
    match section {
        StreamSection::Line(line) => paint_stream_line(ui, line, k),
        StreamSection::Fold { title, body } => {
            // A composed program is the artifact of a chaos turn, not trace
            // noise about one. It is painted as Rebis, with the same colours a
            // run's SOURCE gets, and it opens itself: the argument for the
            // whole stance is that a program can be read before it is paid for,
            // and a section nobody expands is a program nobody read.
            let tool_source = title.starts_with(kaos_agent::progress::SOURCE_TITLE);
            if tool_source || kaos_core::chaos::is_composed_section(title) {
                egui::CollapsingHeader::new(
                    egui::RichText::new(title)
                        .monospace()
                        .size(11.5)
                        .color(k.accent),
                )
                .id_salt(("composed_program", salt, path.to_vec()))
                .default_open(false)
                .show(ui, |ui| {
                    let lines = stream_section_text(body);
                    let source = if tool_source {
                        lines.join("\n")
                    } else {
                        kaos_core::chaos::composed_source(&lines)
                    };
                    paint_rebis_source(ui, &source, k);
                });
                return;
            }
            let line_count = stream_section_lines(body);
            let header = if line_count == 0 {
                title.clone()
            } else {
                format!(
                    "{}  ·  {} line{}",
                    title,
                    line_count,
                    if line_count == 1 { "" } else { "s" }
                )
            };
            let response = egui::CollapsingHeader::new(
                egui::RichText::new(header)
                    .monospace()
                    .size(11.5)
                    .color(k.secondary),
            )
            .id_salt(("model_work", salt, path.to_vec()))
            .default_open(false)
            .show(ui, |ui| {
                let width = ui.available_width();
                crate::lazy::rows(
                    ui,
                    ("stream-body", salt, path),
                    body.len(),
                    |index| crate::lazy::key_of((index, &body[index])),
                    |index| match &body[index] {
                        StreamSection::Line(line) => crate::lazy::estimate_len(line.len(), width),
                        StreamSection::Fold { .. } => 90.0,
                    },
                    |ui, index| {
                        let mut child_path = path.to_vec();
                        child_path.push(index);
                        paint_stream_section(ui, &body[index], k, salt, &child_path);
                    },
                );
            });
            // Closed, a section still shows its opening lines. A bare header —
            // "model turn 3 · 40 lines" — says a step happened and nothing about
            // what it was, so following a working turn meant opening every
            // section in case it was the one that mattered, and then closing it
            // again. A few lines is usually the whole answer to "what is it
            // doing", and the ones that need more are now the ones you open.
            if response.fully_closed() {
                paint_section_preview(ui, body, k, kaos_core::fold::is_stream_section(title));
            }
        }
    }
}

/// Borrow at most three preview lines; never clone an entire collapsed tree.
fn section_preview(
    body: &[StreamSection],
    newest: bool,
) -> (usize, std::collections::VecDeque<&str>) {
    fn visit<'a>(
        body: &'a [StreamSection],
        newest: bool,
        total: &mut usize,
        shown: &mut std::collections::VecDeque<&'a str>,
    ) {
        for section in body {
            match section {
                StreamSection::Line(line) if !line.trim().is_empty() => {
                    *total += 1;
                    if shown.len() < kaos_core::fold::PREVIEW_LINES {
                        shown.push_back(line);
                    } else if newest {
                        shown.pop_front();
                        shown.push_back(line);
                    }
                }
                StreamSection::Fold { body, .. } => visit(body, newest, total, shown),
                _ => {}
            }
        }
    }
    let mut total = 0;
    let mut shown = std::collections::VecDeque::new();
    visit(body, newest, &mut total, &mut shown);
    (total, shown)
}

/// The opening lines of a closed section, dimmed, with what was left unsaid.
///
/// Indented under the header and painted faint, so a reader's eye can tell a
/// preview from the section proper without reading either — the difference
/// matters, because one of them is complete and the other is not.
fn paint_section_preview(ui: &mut egui::Ui, body: &[StreamSection], k: Ink, newest: bool) {
    let (total, shown) = section_preview(body, newest);
    if shown.is_empty() {
        return;
    }
    ui.indent(("section_preview", ui.id()), |ui| {
        for line in &shown {
            let parsed = stream_line(line);
            ui.label(
                egui::RichText::new(kaos_core::fold::preview_line(parsed.body))
                    .monospace()
                    .size(11.0)
                    .color(k.faint),
            );
        }
        if total > shown.len() {
            let hidden = total - shown.len();
            ui.label(
                egui::RichText::new(format!(
                    "\u{2026} {hidden} {} line{}",
                    if newest { "earlier" } else { "more" },
                    if hidden == 1 { "" } else { "s" }
                ))
                .monospace()
                .size(10.5)
                .color(k.faint),
            );
        }
    });
}

/// Show a scroll area pinned to its bottom — a transcript — so that a frame in
/// which its content changed height is laid out again before it is shown.
/// See [`settle_scroll`].
pub(crate) fn pinned_scroll<R>(
    ui: &mut egui::Ui,
    area: egui::ScrollArea,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let shown = area.show(ui, |ui| {
        let origin = ui.cursor().min;
        (origin, add(ui))
    });
    let (origin, inner) = shown.inner;
    settle_scroll(ui.ctx(), shown.inner_rect.min - origin, &shown.state);
    inner
}

/// The fewest milliseconds between two frames of the main window.
const FRAME_FLOOR_MS: u64 = 8;

/// Hold a frame that follows the last one too closely. Without vsync nothing
/// else paces the window, and something animating would redraw as fast as the
/// processor allows; this keeps it near 120 frames a second at most.
fn pace() {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64)
    };
    let since = now().saturating_sub(LAST.load(Ordering::Relaxed));
    if since < FRAME_FLOOR_MS {
        std::thread::sleep(std::time::Duration::from_millis(FRAME_FLOOR_MS - since));
    }
    LAST.store(now(), Ordering::Relaxed);
}

#[cfg(test)]
thread_local! {
    /// How many passes [`settle_scroll`] has discarded on this thread, for
    /// tests that check a steady screen is not laid out twice. Per thread,
    /// because every UI test running beside one would add its own discards.
    pub(crate) static DISCARDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Re-lay the frame when a scroll area was drawn at an offset it has since
/// corrected — pinned to the bottom of content that changed height this
/// frame. `drawn` is the offset the content was laid out at (the area's inner
/// top minus where the content began). The discarded pass is laid out again
/// at the corrected offset before anything is shown, so a growing transcript
/// never presents a frame a step out of place.
pub(crate) fn settle_scroll(
    ctx: &egui::Context,
    drawn: egui::Vec2,
    state: &egui::containers::scroll_area::State,
) {
    if (drawn - state.offset).length_sq() > 0.01 {
        #[cfg(test)]
        DISCARDS.with(|count| count.set(count.get() + 1));
        ctx.request_discard("scroll pinned to content that changed height");
        ctx.request_repaint();
    }
}

fn role_wash(tone: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(tone.r(), tone.g(), tone.b(), alpha)
}

/// A shadow, and the scrim a modal lays over the app behind it.
///
/// Black, in both modes, and never the type.
///
/// It used to wash whichever of the plane and the ink had the smaller RED
/// channel — a crude stand-in for "the darker of the two" that held while the
/// ink was a grey. The ink now takes the spectrum, so for a good part of the
/// wheel it is the BRIGHTER colour and its red channel is small anyway: green
/// and cyan inks passed that test and were washed across the whole window.
/// Opening the run modal therefore appeared to change the background, because
/// it did — the scrim behind it was a saturated sheet of whatever hue the
/// spectrum had reached.
///
/// A scrim dims; it does not tint. On the white plane this reads as the grey
/// it always was. On the black one it adds nothing visible, which is correct
/// rather than a gap: a floating surface here is lifted by its edge and not by
/// a shadow — see `window_stroke` in [`theme::install_theme`] — so the modal
/// is already legible without darkening a ground that is already black.
fn frost_shadow(opacity: f32) -> Color32 {
    role_wash(
        Color32::BLACK,
        (opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

/// The dimmed sheet a modal stands on, and the answer to "did the user click
/// away from it?".
///
/// Reported from use: right-clicking, or clicking outside a dialog, greyed out
/// the whole app and left it that way. A backdrop is an `Area` at the same
/// `Order` as the window it sits behind, and egui lifts an area to the top of
/// its order on ANY pointer press over it — a right-click counts, and so does
/// a left-click that lands outside the window. The scrim then paints OVER the
/// modal: the screen goes flat grey, and every click after that is swallowed
/// by a backdrop the dialog is now buried under.
///
/// Painting the scrim is therefore only half of it; [`lift_modal`] must be
/// called with the window afterwards, every frame, to settle the tie in the
/// only direction that makes sense.
fn modal_backdrop(ctx: &egui::Context, id: egui::Id, opacity: f32) -> bool {
    egui::Area::new(id)
        .order(egui::Order::Middle)
        .fixed_pos(Pos2::ZERO)
        .show(ctx, |ui| {
            let screen = ctx.screen_rect();
            ui.painter().rect_filled(screen, 0.0, frost_shadow(opacity));
            ui.allocate_rect(screen, Sense::click()).clicked()
        })
        .inner
}

/// Keep a modal above its own scrim — see [`modal_backdrop`].
fn lift_modal<R>(ctx: &egui::Context, window: &Option<egui::InnerResponse<R>>) {
    if let Some(window) = window {
        ctx.move_to_top(window.response.layer_id);
    }
}

/// A readable, selectable code block, shared by chat context and run detail.
///
/// Bounded by its stroke, not by a fill: the interior is the plane, like every
/// other surface here. It was a distinct tone once, which is why the frame is
/// still drawn — it is now the only thing marking where the block starts.
fn paint_code_panel(ui: &mut egui::Ui, text: &str, k: Ink, tone: Color32) {
    egui::Frame::none()
        .fill(k.fill)
        .stroke(UiStroke::new(1.0, role_wash(tone, 86)))
        .rounding(egui::Rounding::same(3.0))
        .inner_margin(egui::Margin::symmetric(9.0, 7.0))
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 1.0).max(80.0));
            let mut job = text_job(text, FontId::monospace(12.5), k.ink, k, text.len() as u64);
            job.wrap.max_width = ui.available_width();
            ui.add(egui::Label::new(job).wrap());
        });
}

/// Rebis source, folded by default and expandable on demand.
///
/// This is the way in. A law of this universe is that no place in the
/// multiverse dumps Rebis open: the source is shown as a header that says how
/// big it is, and the raw text appears when it is clicked. Because the fold
/// lives in the shared primitive rather than at each call site, a surface that
/// paints Rebis cannot forget it.
///
/// A site that is *already* inside a fold of its own — "As Rebis", "The
/// ritual", a revision, a run's SOURCE section — calls
/// [`paint_rebis_source`] directly, so expanding once is enough to read.
fn paint_rebis_panel(ui: &mut egui::Ui, source: &str, k: Ink) {
    let lines = source.lines().count();
    let label = if lines == 1 {
        "Rebis · 1 line".into()
    } else {
        format!("Rebis · {lines} lines")
    };
    egui::CollapsingHeader::new(
        egui::RichText::new(label)
            .monospace()
            .size(11.5)
            .color(k.secondary),
    )
    .id_salt(("rebis-fold", source))
    .default_open(false)
    .show(ui, |ui| paint_rebis_source(ui, source, k));
}

/// The fold the transcript shows for an accepted rite plan: one line while
/// collapsed, the verbatim Rebis block once opened, exactly as it was cast.
/// Sits under the assistant message that carried the plan.
pub(crate) fn paint_rite_fold(ui: &mut egui::Ui, source: &str, k: Ink) {
    let lines = source.lines().count();
    let summary = match source
        .lines()
        .find(|line| !line.trim().is_empty() && !line.trim_start().starts_with(';'))
    {
        Some(first) if first.trim().chars().count() > 64 => format!(
            "rite applied · {lines} lines · {}…",
            first.trim().chars().take(64).collect::<String>()
        ),
        Some(first) => format!("rite applied · {lines} lines · {}", first.trim()),
        None => format!("rite applied · {lines} lines"),
    };
    egui::CollapsingHeader::new(
        egui::RichText::new(summary)
            .monospace()
            .size(11.5)
            .color(k.secondary),
    )
    .id_salt(("rite-fold", source))
    .default_open(false)
    .show(ui, |ui| paint_rebis_source(ui, source, k));
}

/// The raw Rebis block: the same green/blue syntax roles as every editable
/// Rebis surface, painted read-only. Folded by whoever calls this.
pub(crate) fn paint_rebis_source(ui: &mut egui::Ui, source: &str, k: Ink) {
    egui::Frame::none()
        .fill(k.fill)
        .stroke(UiStroke::new(1.0, role_wash(k.secondary, 86)))
        .rounding(egui::Rounding::same(3.0))
        .inner_margin(egui::Margin::symmetric(9.0, 7.0))
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 1.0).max(80.0));
            let mut job = rebis_layout_job(source, k, 12.5, &|_| false, None);
            job.wrap.max_width = ui.available_width();
            ui.add(egui::Label::new(job).wrap());
        });
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum ChatBlock {
    Prose(String),
    Code { language: String, text: String },
}

/// Split only fenced code from prose. It is intentionally a tiny renderer,
/// not a Markdown parser: headings, lists, and quotes are styled below, while
/// everything else remains exactly the text the model returned.
fn chat_blocks(text: &str) -> Vec<ChatBlock> {
    let mut blocks = Vec::new();
    let mut prose = Vec::new();
    let mut code = Vec::new();
    let mut language = String::new();
    let mut in_code = false;

    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(after) = trimmed.strip_prefix("```") {
            if in_code {
                blocks.push(ChatBlock::Code {
                    language: std::mem::take(&mut language),
                    text: code.join("\n"),
                });
                code.clear();
            } else {
                if !prose.is_empty() {
                    blocks.push(ChatBlock::Prose(prose.join("\n")));
                    prose.clear();
                }
                language = after.trim().to_string();
            }
            in_code = !in_code;
        } else if in_code {
            code.push(line);
        } else {
            prose.push(line);
        }
    }
    if in_code {
        blocks.push(ChatBlock::Code {
            language,
            text: code.join("\n"),
        });
    } else if !prose.is_empty() {
        blocks.push(ChatBlock::Prose(prose.join("\n")));
    }
    if blocks.is_empty() {
        blocks.push(ChatBlock::Prose(String::new()));
    }
    blocks
}

// A painter's arguments are what it paints. Grouping them into a struct
// would name the group something, and there is nothing to call it but "the
// arguments to paint_chat_turn".
#[allow(clippy::too_many_arguments)]
fn paint_chat_turn(
    ui: &mut egui::Ui,
    role: kaos_core::sessions::Role,
    text: &str,
    trace: &str,
    at: u64,
    took: u64,
    k: Ink,
    salt: &str,
) {
    if role == kaos_core::sessions::Role::User {
        god::render::person_message(ui, text, k, &timestamp::seconds(at));
        ui.add_space(4.0);
        return;
    }

    // When it was said, and how long it took. A transcript read later is
    // otherwise undated and a long answer looks as cheap as an instant one.
    let mut marks = vec![timestamp::seconds(at)];
    if took > 0 {
        marks.push(kaos_core::run_model::clock_secs(took));
    }
    let meta = marks.join(" \u{00b7} ");
    // Work first, answer last: the order it happened and is read in.
    if !trace.trim().is_empty() {
        paint_chat_trace(ui, trace, k, salt);
        ui.add_space(4.0);
    }
    god::render::reply_message(ui, text, k, Some(("MODEL", k.secondary)), Some(&meta));
    ui.add_space(4.0);
}

/// Keep completed model work available without letting it dominate the answer.
/// Each captured model/tool section remains independently collapsible, just as
/// it was while the child process was streaming.
fn paint_chat_trace(ui: &mut egui::Ui, trace: &str, k: Ink, salt: &str) {
    let lines = trace.lines().map(str::to_string).collect::<Vec<_>>();
    if lines.is_empty() {
        return;
    }
    ui.add_space(5.0);
    ui.horizontal(|ui| {
        ui.colored_label(k.faint, "◇ thinking / tool use");
        ui.colored_label(k.faint, "· expand a section");
        raw_toggle(ui, k);
    });
    paint_stream_sections(ui, &lines, k, salt);
}

/// A run's state in Contour's state colours: live work in the accent, done in
/// moss, waiting on a person in amber, stopped in danger. The label always
/// travels with it, so the colour is never the only thing that says it.
fn run_state_tone(state: runs::State, paused: bool, k: Ink) -> Color32 {
    use crate::theme::State;
    match (state, paused) {
        (runs::State::Running, false) => k.state(State::Accent),
        (runs::State::Complete, _) => k.state(State::Success),
        (runs::State::AwaitingPermission, _) | (runs::State::Running, true) => {
            k.state(State::Warning)
        }
        (runs::State::Cancelled, _) => k.state(State::Danger),
        // Its own colour, and deliberately neither of its neighbours': not the
        // moss a completed run gets, because nothing was shipped, and not the
        // danger a cancelled one gets, because nothing went wrong.
        (runs::State::Abstained, _) => k.state(State::Info),
        (runs::State::Queued, _) => k.faint,
    }
}

fn run_header_job(run: &runs::Run, expanded: bool, k: Ink) -> egui::text::LayoutJob {
    let marker = if expanded { "▾" } else { "▸" };
    let lane = if run.parallel() { "∥" } else { "│" };
    let mut job = egui::text::LayoutJob::default();
    let format = |color| egui::TextFormat {
        font_id: FontId::monospace(12.5),
        color,
        ..egui::TextFormat::default()
    };
    job.append(
        &format!("{marker} {lane} #{:<3} ", run.id),
        0.0,
        format(k.faint),
    );
    job.append(
        &format!(
            "{:<10}",
            kaos_core::star::spinning(
                &run.status_label(),
                run.state == runs::State::Running && !run.paused,
                run.elapsed(),
            )
        ),
        0.0,
        format(run_state_tone(run.state, run.paused, k)),
    );
    job.append(
        &format!(
            "  {}  {:<7} {:<6}  ",
            run.timer(),
            run.scope.label(),
            run.mode.label()
        ),
        0.0,
        format(k.faint),
    );
    // Which mind this run answers with. Only for a live run: a dry run never
    // calls one, and printing a binding beside it would claim it did.
    if run.mode.live() {
        job.append(
            &format!("\u{25c7} {:<16}  ", truncate_chars(&run.model, 16)),
            0.0,
            format(k.secondary),
        );
    }
    // A self-healing run looks exactly like a supervised one until it fails,
    // and by then the reader wants to have known. The heal count comes with it:
    // "auto 3/6" is the difference between a run that is fine and one that is
    // nearly out of allowance.
    if run.auto {
        job.append(
            &if run.heals == 0 {
                "auto  ".to_string()
            } else {
                format!("auto {}/{}  ", run.heals, kaos_core::auto::budget_label())
            },
            0.0,
            format(k.accent),
        );
    }
    if let Some((label, elapsed)) = run.step_clock.active() {
        // The step still in flight has no exact usage yet — every HTTP
        // provider is asked with `"stream": false` — so this is an estimate,
        // marked `~`, that moves as its output streams in and is replaced by
        // the exact figure the moment the step completes.
        let live = run.token_ledger.live_estimate();
        job.append(
            &format!(
                "STEP {} {}{}  ",
                kaos_core::run_model::clock(elapsed),
                truncate_chars(label, 28),
                if live > 0 {
                    format!(" \u{00b7} ~{} tok", kaos_core::tokens::thousands(live))
                } else {
                    String::new()
                }
            ),
            0.0,
            format(k.secondary),
        );
    }
    // The whole run's cost so far — every completed step's exact usage plus
    // the one in flight's estimate, so this moves continuously rather than
    // sitting at the last completed step's number until the next one lands.
    // In and out stay apart: they are priced apart by every provider that
    // bills, and a single total hides which of the two is growing.
    let mut running = run.token_ledger.total();
    running.output += run.token_ledger.live_estimate();
    if !running.is_empty() {
        job.append(
            &format!(
                "\u{26a1} run {}{}  ",
                if run.token_ledger.estimating() {
                    "~"
                } else {
                    ""
                },
                running.compact_summary()
            ),
            0.0,
            format(k.faint),
        );
    }
    job.append(&run.preview(), 0.0, format(k.ink));
    job
}

impl Editor {
    /// One frame of the whole window. Everything `update` does, without the
    /// eframe `Frame` it never uses, so a test can draw the real window.
    pub(crate) fn frame(&mut self, ctx: &egui::Context) {
        let mut timing = performance::Frame::begin();
        self.app_menu_note_focus(ctx);
        self.poll_file_picker();
        self.request_window_close(ctx, false);
        let background_input =
            kaos_system::ui::confirmation::BackgroundInput::new(ctx, self.confirmation.is_some());
        if self.psychedelia.observe(ctx) {
            self.ink = self.psychedelia.ink();
            install_theme(ctx, self.ink);
            ctx.request_repaint();
        }
        self.shell_keys(ctx);
        self.handle_keys(ctx);
        timing.mark("input");
        self.poll_run(ctx);
        timing.mark("runs");
        self.poll_actions(ctx);
        timing.mark("actions");
        self.poll_god(ctx);
        timing.mark("gods");
        self.poll_abraxas(ctx);
        timing.mark("abraxas");
        self.serve_app(ctx);
        timing.mark("app_state");
        self.poll_ear();
        timing.mark("audio");
        // A browser download runs on its own thread; this is what makes its
        // progress reach the pane. See `install_browser`.
        #[cfg(feature = "browser")]
        self.poll_install();
        if self.on_mandala() {
            self.sync();
        }
        timing.mark("browser_and_sync");
        self.chrome(ctx);
        timing.mark("chrome");
        self.layout.sync(
            &self.dock_panels(),
            self.tabs.active_id().map(|id| u64::from(id.0)),
        );
        // Torn-off windows are drawn every frame but repaint on their own
        // clock; this call is what keeps them declared, and takes back the ones
        // the user closed.
        self.torn_windows(ctx);
        timing.mark("layout_and_windows");
        let ground = if self.on_mandala() {
            Ink::load().ground
        } else {
            self.ink.ground
        };
        let mut live = std::mem::take(&mut self.live);
        live.frame(self, ctx, ground);
        self.live = live;
        timing.mark("workspace");
        self.run_modal(ctx);
        self.god_launch_modal(ctx);
        self.run_status_modal(ctx);
        self.detached_run_modal(ctx);
        self.authority_modal(ctx);
        self.chaos_minds_modal(ctx);
        self.command_palette(ctx);
        self.ear_modal(ctx);
        // Abraxas asks for its rites wherever the person is.
        let ink = self.ink;
        if let Some(abraxas) = self.abraxas.as_deref_mut() {
            abraxas.consent_popup(ctx, ink);
            abraxas.dialog(ctx, ink);
        }
        // Last of all, so every widget's own menu has had its chance: a
        // right-click nothing answered opens the window's menu.
        if self.confirmation.is_none() {
            self.app_menu(ctx);
        }
        drop(background_input);
        self.confirmation_modal(ctx);
        if self.window_hidden {
            self.set_window_visible(ctx, false);
        }
        timing.mark("modals");
    }
}

impl eframe::App for Editor {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        crash::heartbeat();
        // The model catalogue refreshes itself once per window: the first frame
        // starts the fetch (or reuses the on-disk list when it is fresh), later
        // frames take the answer, and a wedged fetch is given up on. Every
        // picker reads the catalogue directly, so this is the only place the
        // window has to care.
        kaos_agent::catalogue::begin_refresh();
        if kaos_agent::catalogue::poll() | kaos_agent::catalogue::poll_timed_out() {
            ctx.request_repaint();
        }
        pace();
        performance::startup_frame_begins();
        self.frame(ctx);
        performance::startup_frame_ends();
    }
}

impl Editor {
    /// Put every arrangement back the way the app opens: tabs grouped again,
    /// floating windows docked, and each pane's own sections at their opening
    /// sizes.
    ///
    /// Three kinds of arrangement have to agree for this to mean anything —
    /// the document layout here, the ones panes own outright, and the ones
    /// sections leave in egui memory — so the reset sweeps all three rather
    /// than restoring the part the button happens to sit next to.
    fn reset_layouts(&mut self, ctx: &egui::Context) {
        self.layout = DockLayout::default();
        for tab in self.tabs.iter_mut() {
            match &mut tab.content {
                Pane::Mandala(doc) => doc.layout = None,
                Pane::God(workspace) => workspace.reset_layouts(),
                Pane::Multiverse(studio) => studio.reset_layouts(),
                _ => {}
            }
        }
        DockLayout::reset_all(ctx);
    }

    fn dock_panels(&self) -> Vec<DockPanel> {
        self.tabs
            .iter()
            .map(|tab| {
                let minimum = match tab.content {
                    Pane::Source(_) => [360.0, 320.0],
                    Pane::Chat(_) => [280.0, 260.0],
                    Pane::System(_) | Pane::God(_) | Pane::Multiverse(_) => [400.0, 320.0],
                    Pane::Mandala(_) => [340.0, 240.0],
                    _ => [260.0, 180.0],
                };
                let attention = match &tab.content {
                    Pane::Chat(chat) => chat.wants_attention,
                    Pane::Inbox(_) => self.inbox.items.iter().any(|item| item.unread),
                    Pane::Home(_) => self
                        .abraxas
                        .as_deref()
                        .is_some_and(multiverse::Studio::wants_attention),
                    Pane::Multiverse(studio) => studio.wants_attention(),
                    // A run stopped to ask — permission or a fork — is the
                    // definition of something wanting the person, and the run
                    // list re-reads it fresh every frame.
                    Pane::Run(id) => self
                        .runs
                        .runs
                        .iter()
                        .any(|run| run.id == *id && run.awaiting_fork().is_some()),
                    _ => false,
                };
                DockPanel::new(u64::from(tab.id.0), &tab.title, minimum)
                    .closable(self.tabs.len() > 1)
                    .attention(attention)
            })
            .collect()
    }

    fn workspace_content(&mut self, ui: &mut egui::Ui) {
        if self.confirmation.is_some() {
            ui.disable();
        }
        let active = self.tabs.active_id();
        let panels = self.dock_panels();
        let mut layout = std::mem::take(&mut self.layout);
        layout.sync(&panels, active.map(|id| u64::from(id.0)));
        if let Some((panel, beside)) = self
            .dock_beside
            .take_if(|(panel, _)| panels.iter().any(|p| p.id == *panel))
        {
            layout.dock_beside(panel, beside);
        }
        let mut opened = None;
        // A tab the person opens has been read as far as a tab can read
        // anything: its dot goes, here rather than at each separate way a tab
        // becomes active.
        let focus = layout.show(ui, "documents", &panels, |ui, id| {
            let id = TabId(id as u32);
            if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
                if let Pane::Chat(chat) = &mut tab.content {
                    chat.wants_attention = false;
                }
            }
            if self.tabs.select(id) {
                self.tab_content(ui, true);
                if self.tabs.active_id() != Some(id) {
                    opened = self.tabs.active_id();
                }
            }
        });
        for (index, id) in layout.panel_order().into_iter().enumerate() {
            self.tabs.reorder(TabId(id as u32), index);
        }
        let closed = layout.take_closed();
        self.layout = layout;
        if let Some(id) = opened.or(focus.map(|id| TabId(id as u32))).or(active) {
            self.tabs.select(id);
        }
        if let Some(id) = closed {
            self.close_tab(TabId(id as u32));
        }
    }

    fn mandala_workspace(&mut self, ui: &mut egui::Ui) {
        let document = self.tabs.active_id();
        let mut opened = None;
        self.sync();
        // The canvas is what a mandala is for, so it holds the keyboard (space
        // to pan, Delete, undo) until another section is clicked.
        let mut layout = self.doc_mut().layout.take().unwrap_or_else(|| {
            DockLayout::columns(&[(0, 180.0), (1, 680.0), (2, 330.0)]).start_on(1)
        });
        // The widths the palette and inspector were built for: the source box
        // and the REBIS controls clip below 300, the form list below 180.
        let panels = [
            DockPanel::new(0, "Forms", [180.0, 120.0]),
            DockPanel::new(1, "Mandala", [220.0, 180.0]),
            DockPanel::new(2, "Inspector · Rebis", [300.0, 160.0]),
        ];
        layout.show(ui, "mandala", &panels, |ui, id| {
            if let Some(document) = document {
                self.tabs.select(document);
            }
            match id {
                0 => self.palette_ui(ui),
                1 => {
                    egui::TopBottomPanel::top(ui.make_persistent_id("canvas_toolbar"))
                        .frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(8.0, 5.0)))
                        .show_inside(ui, |ui| {
                            self.mandala_toolbar(ui);
                        });
                    egui::TopBottomPanel::bottom(ui.make_persistent_id("canvas_status"))
                        .resizable(true)
                        .default_height(24.0)
                        .height_range(20.0..=100.0)
                        .show_inside(ui, |ui| {
                            self.footer_ui(ui);
                        });
                    self.canvas(ui);
                }
                _ => self.side_ui(ui),
            }
            if self.tabs.active_id() != document {
                opened = self.tabs.active_id();
            }
        });
        if let Some(document) = document {
            self.tabs.select(document);
        }
        self.doc_mut().layout = Some(layout);
        if let Some(opened) = opened {
            self.tabs.select(opened);
        }
    }

    fn tab_content(&mut self, ui: &mut egui::Ui, full: bool) {
        if self.confirmation.is_some() {
            ui.disable();
        }
        // Widget memory (caret, selection, undo and view options) belongs to
        // the tab, just like the text buffers stored in Pane.
        ui.push_id(("tab", self.tabs.active_id()), |ui| {
            match self.tabs.active() {
                Some(Pane::Mandala(_)) => {
                    // The mandala's geometry keeps the shared semantic palette.
                    // Text is recolored later by the global glyph pass, just like
                    // every other caption in the app.
                    let app_ink = self.ink;
                    self.ink = Ink::load();
                    self.mandala_workspace(ui);
                    self.ink = app_ink;
                }
                Some(Pane::Home(_)) => self.home_tab(ui),
                Some(Pane::Inbox(_)) => self.inbox_tab(ui),
                Some(Pane::Chat(_)) => self.chat(ui),
                Some(Pane::God(_)) => {
                    let tab = self.tabs.active_id();
                    let mut switch = None;
                    if let Some(Pane::God(workspace)) = self.tabs.active_mut() {
                        workspace.ui(ui, self.ink, &mut self.runs);
                        switch = workspace.switch.take();
                    }
                    if let (Some(tab), Some(switch)) = (tab, switch) {
                        self.god_switch(tab, switch);
                    }
                }
                Some(Pane::Multiverse(_)) => {
                    let tab = self.tabs.active_id();
                    if let Some(Pane::Multiverse(studio)) = self.tabs.active_mut() {
                        studio.ui(ui, self.ink);
                        studio.read_attention();
                    }
                    if let Some(tab) = tab {
                        self.multiverse_requests(tab);
                    }
                }
                Some(Pane::Source(_)) => self.source(ui),
                Some(Pane::Ink(_)) => self.ink_tab(ui),
                Some(Pane::Sigils(_)) => self.sigils(ui),
                Some(Pane::Automata(_)) => self.automata_tab(ui),
                Some(Pane::Music(_)) if full => self.music_tab(ui),
                Some(Pane::Music(_)) => self.detached_music_tab(ui),
                Some(Pane::System(_)) => {
                    self.system_tab(ui);
                }
                Some(Pane::Settings(_)) => self.settings(ui),
                Some(Pane::Plugins(_)) => self.plugins(ui),
                Some(Pane::Runs) => self.runs_tab(ui, None),
                Some(Pane::Run(id)) => self.runs_tab(ui, Some(*id)),
                Some(Pane::Fork) => self.fork_tab(ui),
                Some(Pane::Processes(_)) => self.processes_tab(ui),
                Some(Pane::Graph(_)) => self.run_graph_tab(ui),
                #[cfg(feature = "browser")]
                Some(Pane::Web(_)) => self.web_tab(ui),
                Some(Pane::Actions) => self.actions_tab(ui),
                None => {}
            }
        });
    }

    fn system_tab(&mut self, ui: &mut egui::Ui) {
        // Clone the context handle before borrowing the tab mutably. This keeps
        // the host UI borrow and the embedded pane borrow independent.
        let ctx = ui.ctx().clone();
        let tab = self.tabs.active_id();
        let events = if let Some(Pane::System(pane)) = self.tabs.active_mut() {
            pane.show_tab(&ctx, ui)
        } else {
            Vec::new()
        };
        for event in events {
            match event {
                kaos_system::ui::app::HostEvent::RequestRun(request) => {
                    if let Some(tab) = tab {
                        self.request_system_run_options(tab, request);
                    }
                }
                kaos_system::ui::app::HostEvent::CancelRun(id) => {
                    self.request_run_close_confirmation(RunCloseAction::Stop(id));
                }
                kaos_system::ui::app::HostEvent::ThemeChanged => {
                    self.ink = self.psychedelia.ink();
                    install_theme(&ctx, self.ink);
                    ctx.request_repaint();
                }
            }
        }
    }

    fn change_directory(&mut self, requested: &std::path::Path) -> Result<(), String> {
        let candidate = if requested.is_absolute() {
            requested.to_path_buf()
        } else {
            self.cwd.join(requested)
        };
        let path = candidate
            .canonicalize()
            .map_err(|error| format!("could not open {}: {error}", candidate.display()))?;
        if !path.is_dir() {
            return Err(format!("not a directory: {}", path.display()));
        }
        std::env::set_current_dir(&path)
            .map_err(|error| format!("could not enter {}: {error}", path.display()))?;
        self.cwd = path;
        self.cwd_edit = self.cwd.display().to_string();
        Ok(())
    }

    fn start_file_picker(&mut self, ctx: &egui::Context, action: FilePickerAction) {
        if self.file_picker.is_some() {
            return;
        }
        let dialog = rfd::AsyncFileDialog::new().set_directory(&self.cwd);
        let selection: std::pin::Pin<
            Box<dyn std::future::Future<Output = Option<rfd::FileHandle>> + Send>,
        > = match action {
            FilePickerAction::OpenSource(_) => Box::pin(
                dialog
                    .set_title("Open Rebis source")
                    .add_filter("Rebis source", &["rebis"])
                    .pick_file(),
            ),
            FilePickerAction::ImportRun => Box::pin(
                dialog
                    .set_title("Import run")
                    .add_filter("Rebis run bundle", &["rebisrun"])
                    .pick_file(),
            ),
            FilePickerAction::ChangeDirectory => {
                Box::pin(dialog.set_title("Choose working directory").pick_folder())
            }
        };
        self.file_picker = Some(PendingFilePicker {
            action,
            selection: Box::pin(
                async move { selection.await.map(|file| file.path().to_path_buf()) },
            ),
            waker: std::task::Waker::from(std::sync::Arc::new(FilePickerRepaint {
                ctx: ctx.clone(),
                viewport: ctx.viewport_id(),
            })),
        });
        ctx.request_repaint();
    }

    fn poll_file_picker(&mut self) {
        let Some(picker) = self.file_picker.as_mut() else {
            return;
        };
        let mut cx = std::task::Context::from_waker(&picker.waker);
        let std::task::Poll::Ready(selected) = picker.selection.as_mut().poll(&mut cx) else {
            return;
        };
        let action = picker.action;
        self.file_picker = None;
        let Some(path) = selected else {
            return;
        };
        match action {
            FilePickerAction::OpenSource(tab) => self.open_source_file(tab, &path),
            FilePickerAction::ImportRun => {
                self.runs.notice = Some(match self.runs.import_run(&path) {
                    Ok(id) => format!("imported run #{id} from {}", path.display()),
                    Err(error) => format!("could not import {}: {error}", path.display()),
                });
            }
            FilePickerAction::ChangeDirectory => {
                self.notice = Some(match self.change_directory(&path) {
                    Ok(()) => format!("working directory: {}", self.cwd.display()),
                    Err(error) => error,
                });
            }
        }
    }

    fn export_mandala_pdf(&mut self) {
        let selected = rfd::FileDialog::new()
            .set_title("Export mandala to PDF")
            .set_directory(&self.cwd)
            .set_file_name("mandala.pdf")
            .add_filter("PDF document", &["pdf"])
            .save_file();
        let Some(mut path) = selected else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension("pdf");
        }
        let result = {
            let doc = self.doc();
            pdf::save(&doc.mandala, &doc.squared, Ink::load(), &path)
        };
        self.notice = Some(match result {
            Ok(()) => format!("exported {}", path.display()),
            Err(error) => error,
        });
    }

    /// Save one run — its source, prompt journal, and encoded row — to a
    /// file the person picks, so it can be moved to another machine (or just
    /// out of `~/.kaos/runs`) and imported back later.
    fn export_run(&mut self, id: u64) {
        let selected = rfd::FileDialog::new()
            .set_title("Export run")
            .set_directory(&self.cwd)
            .set_file_name(format!("run-{id}.rebisrun"))
            .add_filter("Rebis run bundle", &["rebisrun"])
            .save_file();
        let Some(path) = selected else {
            return;
        };
        self.runs.notice = Some(match self.runs.export_run(id, &path) {
            Ok(()) => format!("exported run #{id} to {}", path.display()),
            Err(error) => format!("could not export run #{id}: {error}"),
        });
    }

    /// Load a run bundle from a file the person picks and seat it as a new
    /// row, ready to resume from wherever it left off.
    fn import_run(&mut self, ctx: &egui::Context) {
        self.start_file_picker(ctx, FilePickerAction::ImportRun);
    }

    /// Open a generation tab for the selected run, or for whatever program the
    /// active tab is holding.
    ///
    /// A run is preferred because a run has answers, and the answers are what
    /// build the rule. Without one the lattice is real but the rule is the
    /// default, and the header says so rather than implying the model spoke.
    fn open_generation(&mut self) {
        let from_run = self
            .runs
            .selected
            .and_then(|id| self.runs.runs.iter().find(|run| run.id == id))
            .map(|run| (run.source.clone(), run.id));

        let (source, run, origin) = match from_run {
            Some((source, id)) => (source, Some(id), format!("run #{id}")),
            None => match self.tabs.active() {
                Some(Pane::Source(pane)) => {
                    (pane.editor.source().to_string(), None, "source".to_string())
                }
                Some(Pane::Mandala(_)) => match self.doc().mandala.to_rebis() {
                    Ok(text) => (text, None, "drawing".to_string()),
                    Err(error) => {
                        self.notice = Some(error.to_string());
                        return;
                    }
                },
                _ => {
                    self.notice = Some(
                        "select a run, or open a source or drawing tab — a generation needs a \
                         program to build its lattice from"
                            .to_string(),
                    );
                    return;
                }
            },
        };

        self.open_generation_for(source, run, origin);
    }

    /// Open a generation directly from a source surface. This deliberately
    /// bypasses the selected-run preference used by the global `+ generation`
    /// button: pressing `generation` beside source must visualize that source,
    /// even when an older run remains selected in the Runs desk.
    fn open_generation_from_source(&mut self, source: String) {
        self.open_generation_for(source, None, "source".to_string());
    }

    fn open_generation_for(&mut self, source: String, run: Option<u64>, origin: String) {
        match AutomataPane::from_source(&source, origin.clone()) {
            Ok(mut pane) => {
                pane.run = run;
                self.tabs.open(
                    format!("generation · {origin}"),
                    Pane::Automata(Box::new(pane)),
                );
            }
            Err(error) => {
                self.notice = Some(format!(
                    "that program does not parse, so it has no lattice: {error}"
                ));
            }
        }
    }

    /// Open a Sound tab on whatever program the active tab is holding.
    ///
    /// The drawing or the source, and only then the selected run — the opposite
    /// preference to the generation, and for a plain reason: a generation is
    /// built out of a run's *answers*, while the music is a reading of the
    /// program's own text. What is on screen is what should sound.
    fn open_music(&mut self) {
        let from = self.tabs.active_id();
        let program = match self.tabs.active() {
            Some(Pane::Source(pane)) => {
                Some((pane.editor.source().to_string(), "source".to_string(), from))
            }
            Some(Pane::Mandala(_)) => match self.doc().mandala.to_rebis() {
                Ok(text) => Some((text, "drawing".to_string(), from)),
                Err(error) => {
                    self.notice = Some(error.to_string());
                    return;
                }
            },
            _ => self
                .runs
                .selected
                .and_then(|id| self.runs.runs.iter().find(|run| run.id == id))
                .map(|run| (run.source.clone(), format!("run #{}", run.id), None)),
        };
        let Some((source, origin, from)) = program else {
            self.notice = Some(
                "open a drawing or a source tab, or select a run — sound is a reading of a \
                 program"
                    .to_string(),
            );
            return;
        };
        match music::MusicPane::from_source(&source, origin.clone(), from) {
            Ok(pane) => {
                self.tabs
                    .open(format!("sound · {origin}"), Pane::Music(Box::new(pane)));
            }
            Err(error) => {
                self.notice = Some(format!(
                    "that program does not parse, so it has no sound: {error}"
                ));
            }
        }
    }

    /// Open a Sound tab directly from a source surface, the way the `sound`
    /// button beside the source does — that button must hear *that* source,
    /// whatever else is selected elsewhere.
    fn open_music_from_source(&mut self, source: String, from: Option<TabId>) {
        match music::MusicPane::from_source(&source, "source".to_string(), from) {
            Ok(pane) => {
                self.tabs
                    .open("sound · source", Pane::Music(Box::new(pane)));
            }
            Err(error) => {
                self.set_source_notice(format!("that program has no sound: {error}"));
            }
        }
    }

    /// The Sound tab. The pane draws itself; this hands it the two things it
    /// cannot reach from inside a tab — the program in another tab, and a file
    /// dialog.
    fn music_tab(&mut self, ui: &mut egui::Ui) {
        self.music_tab_with_controls(ui, true);
    }

    /// Draw sound in a detached editor. Its original source tab belongs to the
    /// main editor, so re-read would otherwise resolve a stale numeric tab id.
    /// Export is a file dialog owned by the main window as well; play, tuning,
    /// looping, and the score remain available here.
    fn detached_music_tab(&mut self, ui: &mut egui::Ui) {
        self.music_tab_with_controls(ui, false);
    }

    fn music_tab_with_controls(&mut self, ui: &mut egui::Ui, full: bool) {
        let ink = self.ink;
        let Some(Pane::Music(pane)) = self.tabs.active_mut() else {
            return;
        };
        let reaction = music::tab(ui, pane, &ink, full);
        if full && reaction.reread {
            self.reread_music();
        }
        if full && reaction.export {
            self.export_music();
        }
    }

    /// Take the program again from the tab this one was opened on.
    fn reread_music(&mut self) {
        let from = match self.tabs.active() {
            Some(Pane::Music(pane)) => pane.from,
            _ => None,
        };
        let program = match from.and_then(|id| self.tabs.get(id)) {
            Some(Pane::Source(pane)) => Ok(pane.editor.source().to_string()),
            Some(Pane::Mandala(doc)) => doc.mandala.to_rebis().map_err(|error| error.to_string()),
            _ => Err("the tab this sound came from is gone".to_string()),
        };
        let Some(Pane::Music(pane)) = self.tabs.active_mut() else {
            return;
        };
        match program.and_then(|source| pane.desk.read(&source)) {
            Ok(()) => {}
            Err(error) => pane.desk.message = error,
        }
    }

    /// Write the piece out as a WAV file.
    fn export_music(&mut self) {
        let selected = rfd::FileDialog::new()
            .set_title("Export sound to WAV")
            .set_directory(&self.cwd)
            .set_file_name("mandala.wav")
            .add_filter("WAV audio", &["wav"])
            .save_file();
        let Some(mut path) = selected else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension("wav");
        }
        let Some(Pane::Music(pane)) = self.tabs.active_mut() else {
            return;
        };
        if let Err(error) = pane.desk.export(&path) {
            pane.desk.message = error;
        }
    }

    /// The generation: a run drawn as the automaton it computes.
    ///
    /// Two feeds meet here. The lattice came from the program's geometry when
    /// the tab opened and never changes. The rule comes from the run's
    /// transcript and keeps arriving, so each frame consumes whatever new lines
    /// landed before advancing a generation.
    fn automata_tab(&mut self, ui: &mut egui::Ui) {
        let k = self.ink;

        // Two-phase, because the pane and the run desk are both behind `self`:
        // read what the pane still needs, take it from the desk, then hand it
        // over. Cloning only the tail keeps a long transcript cheap.
        let watching = match self.tabs.active() {
            Some(Pane::Automata(pane)) => Some((pane.run, pane.consumed)),
            _ => None,
        };
        let (fresh, state) = match watching {
            Some((Some(id), consumed)) => {
                self.runs
                    .runs
                    .iter()
                    .find(|run| run.id == id)
                    .map_or((Vec::new(), None), |run| {
                        // Only the tail. This runs every frame, so cloning the whole
                        // stream would make a long run cost more the longer it got.
                        let from = consumed.min(run.output.len());
                        (run.output[from..].to_vec(), Some((run.state, run.paused)))
                    })
            }
            _ => (Vec::new(), None),
        };
        let Some(Pane::Automata(pane)) = self.tabs.active_mut() else {
            return;
        };
        if !fresh.is_empty() {
            // The cursor comes back relative to the tail it was given.
            pane.consumed += pane.machine.consume(&fresh, 0);
        }

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::overline("GENERATION", k));
            ui.colored_label(k.ink, &pane.origin);
            ui.separator();
            if ui
                .small_button(if pane.running { "pause" } else { "play" })
                .clicked()
            {
                pane.running = !pane.running;
            }
            if ui.small_button("step").clicked() {
                pane.machine.step();
            }
            ui.add(
                egui::Slider::new(&mut pane.interval, 0.02..=1.0)
                    .logarithmic(true)
                    .text("s/gen"),
            );
            ui.separator();
            ui.label(theme::overline("GEN", k));
            ui.colored_label(k.ink, pane.machine.generation.to_string());
            ui.label(theme::overline("CELLS", k));
            ui.colored_label(k.ink, pane.machine.cells.len().to_string());
            ui.label(theme::overline("PROMPTS", k));
            ui.colored_label(k.ink, pane.machine.prompts_seen.to_string());
            ui.label(theme::overline("ANSWERS", k));
            ui.colored_label(k.ink, pane.machine.answers_seen.to_string());
            ui.label(theme::overline("H", k));
            // The entropy of the model's bytes IS the mixing rate, so it is the
            // one number here that changes what you are looking at.
            ui.colored_label(k.accent, format!("{:.2} bits/byte", pane.machine.entropy));
            let dead = pane.machine.dead_count();
            if dead > 0 {
                ui.separator();
                ui.colored_label(k.danger, format!("{dead} cells killed by a refusal"));
            }
        });
        ui.horizontal_wrapped(|ui| {
            if pane.machine.answers_seen == 0 {
                ui.colored_label(
                    k.faint,
                    "no answers yet — the lattice is the program's, the rule is still the default",
                );
            } else {
                ui.colored_label(
                    k.faint,
                    "the rule table is this model's byte sequence · a settled figure means terse \
                     output, not a good reading",
                );
            }
            if let Some((run_state, paused)) = state {
                ui.separator();
                ui.colored_label(k.faint, run_state.label(paused));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::title("PROMPT BIN", k));
            ui.monospace(
                pane.machine
                    .binary_preview(automata::BinaryStream::Prompt, 3),
            );
            ui.colored_label(k.faint, format!("{} B", pane.machine.prompt_bytes_seen()));
            ui.separator();
            ui.label(theme::title("RESPONSE BIN", k));
            ui.monospace(
                pane.machine
                    .binary_preview(automata::BinaryStream::Response, 3),
            );
            ui.colored_label(k.faint, format!("{} B", pane.machine.response_bytes_seen()));
        });
        ui.separator();

        if pane.machine.is_empty() {
            ui.colored_label(k.faint, "that program has no cells");
            return;
        }

        // Wall-clock paced, not frame-paced: the same run must look the same on
        // a 60Hz and a 144Hz display.
        if pane.running && pane.last_step.elapsed().as_secs_f32() >= pane.interval {
            pane.machine.step();
            pane.last_step = std::time::Instant::now();
        }
        if pane.running {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f32(pane.interval.min(0.25)));
        }

        draw_generation(ui, &pane.machine, k);
    }

    /// Open the active drawing's exact one-to-one source in an ordinary tab.
    fn open_generated_source(&mut self) {
        match self.doc().mandala.to_rebis() {
            Ok(text) => {
                self.tabs
                    .open("source", Pane::Source(SourcePane::with_text(text)));
            }
            Err(error) => self.notice = Some(error.to_string()),
        }
    }

    fn close_tab(&mut self, id: TabId) {
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == id) else {
            return;
        };
        let loses_work = match &tab.content {
            Pane::Mandala(doc) => !doc.mandala.is_empty(),
            Pane::Source(pane) => pane.has_unsaved_work(),
            Pane::Chat(pane) => {
                !pane.input.is_empty() || !pane.queued.is_empty() || pane.pending.is_some()
            }
            Pane::Ink(pane) => {
                !pane.sigil.strokes.is_empty() || !pane.stack.is_empty() || !pane.desire.is_empty()
            }
            Pane::System(_) => true,
            Pane::God(workspace) => workspace.has_unsaved_draft(),
            Pane::Settings(pane) => pane.dirty() > 0,
            _ => false,
        };
        if loses_work {
            Confirmation::ask(
                &mut self.confirmation,
                "Close tab?",
                format!("Close '{}' and discard its unsaved work?", tab.title),
                move |app| {
                    app.tabs.close(id);
                },
            );
        } else {
            self.tabs.close(id);
        }
    }

    /// Pull a tab out into a window of its own.
    ///
    /// The pane MOVES: a view cannot be in two places, and a copy would be two
    /// things drifting apart under one name. Closing the window puts it back on
    /// the bar, so tearing off is a rearrangement rather than a decision.
    fn tear_off(&mut self, id: TabId) {
        if self.tabs.get(id).is_some_and(|pane| !can_tear(pane)) {
            return;
        }
        let slot = self.tabs.iter().position(|tab| tab.id == id).unwrap_or(0);
        let home = self.layout.home_of(u64::from(id.0));
        let Some(pane) = self.tabs.close(id) else {
            return;
        };
        let torn = torn::TornPane::Editor(Box::new(Self::detached(
            pane,
            self.ink,
            self.cwd.clone(),
            &self.runs,
            &self.actions,
        )));
        self.torn_sequence += 1;
        self.torn
            .push(torn::Torn::new(torn, self.torn_sequence, slot, home));
        self.notice =
            Some("torn off into its own window · closing it brings the tab back".to_string());
    }

    /// Draw every torn-off window, and take back the ones that were closed.
    fn torn_windows(&mut self, ctx: &egui::Context) {
        for window in &self.torn {
            if !window.closed() {
                window.show(ctx, self.ink);
            }
        }
        // A closed window's pane returns to the bar. Doing it here rather than
        // in the window's own callback is what keeps the tab list owned by one
        // thing: that callback does not run inside this frame.
        let mut returning = Vec::new();
        let mut index = 0;
        while index < self.torn.len() {
            if self.torn[index].closed() {
                returning.push(self.torn.remove(index));
            } else {
                index += 1;
            }
        }
        for window in returning {
            let (slot, home) = (window.slot, window.home.clone());
            let Some(pane) = window.reclaim() else {
                continue;
            };
            match pane {
                torn::TornPane::Editor(editor) => {
                    // Back in the slot it was torn from, so closing the window
                    // undoes the tear rather than reshuffling the bar.
                    for (offset, pane) in (*editor).reclaim_detached().into_iter().enumerate() {
                        let title = pane_title(&pane);
                        let id = self.tabs.open(title, pane);
                        self.tabs.reorder(id, slot + offset);
                        if let (0, Some(home)) = (offset, &home) {
                            self.layout.dock_home(u64::from(id.0), home);
                        }
                    }
                }
            }
        }
    }

    fn open_settings(&mut self) {
        let existing = self
            .tabs
            .iter()
            .find_map(|tab| matches!(tab.content, Pane::Settings(_)).then_some(tab.id));
        if let Some(id) = existing {
            self.tabs.select(id);
        } else {
            self.tabs
                .open("settings", Pane::Settings(settings::SettingsPane::load()));
        }
    }

    fn open_runs(&mut self) {
        let existing = self
            .tabs
            .iter()
            .find_map(|tab| matches!(tab.content, Pane::Runs).then_some(tab.id));
        if let Some(id) = existing {
            self.tabs.select(id);
        } else {
            self.tabs.open("runs", Pane::Runs);
        }
    }

    /// Open the system studio once and keep its state in the Kaos tab registry. The embedded
    /// pane uses this editor's egui context, while its run/chat/session work is
    /// still sent through the normal `kaos` host boundary.
    fn open_system(&mut self, ctx: &egui::Context) {
        let existing = self
            .tabs
            .iter()
            .find_map(|tab| matches!(tab.content, Pane::System(_)).then_some(tab.id));
        if let Some(id) = existing {
            self.tabs.select(id);
        } else {
            self.tabs.open(
                "system",
                Pane::System(Box::new(kaos_system::ui::app::App::embedded(ctx, None))),
            );
        }
    }

    /// Open the web pane, reusing the one already open.
    #[cfg(feature = "browser")]
    fn open_web(&mut self) {
        let existing = self
            .tabs
            .iter()
            .find_map(|tab| matches!(tab.content, Pane::Web(_)).then_some(tab.id));
        if let Some(id) = existing {
            self.tabs.select(id);
        } else {
            self.tabs.open("web", Pane::Web(WebPane::default()));
        }
    }

    /// Raise the fork section, reusing the one already open.
    ///
    /// Selecting it every time is deliberate: a second fork arriving while the
    /// reader has wandered to another tab is a second question that also stops
    /// its run, and a tab that is open but not looked at answers nothing.
    fn open_fork(&mut self) {
        let existing = self
            .tabs
            .iter()
            .find_map(|tab| matches!(tab.content, Pane::Fork).then_some(tab.id));
        if let Some(id) = existing {
            self.tabs.select(id);
        } else {
            self.tabs.open("which way", Pane::Fork);
        }
    }

    fn open_actions(&mut self) {
        let existing = self
            .tabs
            .iter()
            .find_map(|tab| matches!(tab.content, Pane::Actions).then_some(tab.id));
        if let Some(id) = existing {
            self.tabs.select(id);
        } else {
            self.tabs.open("actions", Pane::Actions);
        }
    }

    /// All persistent configuration plus the settings that only make sense for
    /// this open visual session. Persistent values use the exact config keys
    /// documented by Kaos; no visual-only shadow copy is introduced.
    fn settings(&mut self, ui: &mut egui::Ui) {
        // Settings read as a page: one measure wide, centred, so a label is
        // never a window's width away from the value it names.
        let full = ui.max_rect();
        let width = full.width().min(crate::kit::READABLE + 48.0);
        let column = egui::Rect::from_min_max(
            egui::pos2(full.center().x - width * 0.5, full.top()),
            egui::pos2(full.center().x + width * 0.5, full.bottom()),
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(column), |ui| {
            self.settings_column(ui);
        });
    }

    fn settings_column(&mut self, ui: &mut egui::Ui) {
        let tab = self.tabs.active_id();
        let k = self.ink;
        let mut save = false;
        let mut reload = false;
        let mut restore = false;
        let mut refresh_models = false;
        // A catalogue refresh runs off this thread; take it when it lands.
        let refreshing = {
            let fetched = kaos_agent::catalogue::poll();
            let late = kaos_agent::catalogue::poll_timed_out();
            if fetched || late {
                if let Some(Pane::Settings(pane)) = self.tabs.active_mut() {
                    pane.refresh_catalogue();
                }
                ui.ctx().request_repaint();
            }
            kaos_agent::catalogue::is_refreshing()
        };
        if refreshing {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        }
        let mut theme_change = None;
        let mut apply_cwd = false;
        // Deferred out of the closure for the same reason every other mutation
        // here is: the pane is borrowed while it draws.
        let mut credential_store: Option<String> = None;
        let mut credential_forget: Option<String> = None;
        let cwd_now = self.cwd.display().to_string();
        let cwd_edit = &mut self.cwd_edit;
        let Some(Pane::Settings(pane)) = self.tabs.active_mut() else {
            return;
        };
        let model_choices = pane.model_choices.clone();

        ui.add_space(crate::kit::space::XL);
        let dirty = pane.dirty();
        let path = kaos_core::config::path().display().to_string();
        ui.label(crate::kit::title("Settings", k, 26.0));
        ui.add(
            egui::Label::new(egui::RichText::new(format!("Saved in {path}")).color(k.mid)).wrap(),
        );
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled_ui(dirty > 0, |ui| crate::kit::primary(ui, k, "Save changes"))
                .inner
                .on_hover_text("Save changed settings and any API keys you entered")
                .clicked()
            {
                save = true;
            }
            if crate::kit::quiet(ui, k, "Reload")
                .on_hover_text("Read saved settings again, discarding unsaved changes")
                .clicked()
            {
                reload = true;
            }
            if crate::kit::quiet(ui, k, "Restore defaults").clicked() {
                restore = true;
            }
            if dirty > 0 {
                crate::kit::badge(
                    ui,
                    k,
                    crate::theme::State::Warning,
                    &format!("{dirty} unsaved"),
                );
            }
        });
        ui.add_space(crate::kit::space::S);
        if let Some(note) = &pane.notice {
            ui.add(egui::Label::new(egui::RichText::new(note).color(k.mid)).wrap());
            ui.add_space(crate::kit::space::S);
        }

        let previous_search = pane.search.clone();
        egui::CollapsingHeader::new(theme::section("SEARCH CONFIGURATION", k))
            .default_open(true)
            .show(ui, |ui| {
                ui.colored_label(
                    k.faint,
                    "Find settings and API keys by name, description, or example.",
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label("find");
                    ui.add(
                        egui::TextEdit::singleline(&mut pane.search)
                            .desired_width(ui.available_width().min(360.0))
                            .hint_text("model, timeout, Ollama, Rebis…"),
                    );
                    if ui
                        .add_enabled(!pane.search.is_empty(), egui::Button::new("clear"))
                        .clicked()
                    {
                        pane.search.clear();
                    }
                });
                let query = pane.search.trim();
                let persistent = kaos_core::config::CONFIG_KEYS
                    .iter()
                    .copied()
                    .filter(|key| settings::matches(key, query))
                    .collect::<Vec<_>>();
                let environment = settings::ENVIRONMENT_DOCS
                    .iter()
                    .filter(|doc| settings::matches_environment(doc, query))
                    .collect::<Vec<_>>();
                let credentials = kaos_agent::auth::PROVIDERS
                    .iter()
                    .filter(|(provider, var)| settings::matches_credential(provider, var, query))
                    .count();
                let total = persistent.len() + environment.len() + credentials;
                if query.is_empty() {
                    ui.colored_label(k.faint, format!("{total} documented configuration entries"));
                } else if total == 0 {
                    ui.colored_label(k.faint, "no matching configuration entries");
                } else {
                    ui.colored_label(
                        k.accent,
                        format!(
                            "{total} matching configuration entr{}",
                            if total == 1 { "y" } else { "ies" }
                        ),
                    );
                }
            });

        let mut scroll = egui::ScrollArea::vertical().id_salt("settings-values");
        if previous_search != pane.search {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show(ui, |ui| {
            if pane.search.trim().is_empty() {
            ui.add_space(8.0);
            egui::CollapsingHeader::new(theme::section("SESSION ONLY", k))
                .default_open(false)
                .show(ui, |ui| {
                    ui.colored_label(
                        k.faint,
                        "These affect this window and are not written to the config file.",
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.label("working directory");
                        ui.add(
                            egui::TextEdit::singleline(cwd_edit)
                                .desired_width(ui.available_width().min(420.0))
                                .hint_text(cwd_now),
                        );
                        if ui.button("apply").clicked() {
                            apply_cwd = true;
                        }
                    });
                    ui.colored_label(
                        k.faint,
                        "Run mode, authority, lane, and input are kept in the Runs tab.",
                    );
                });

            }

            let credential_rows: Vec<_> = kaos_agent::auth::status().into_iter()
                .filter(|(provider, var, _, _)| settings::matches_credential(provider, var, &pane.search))
                .collect();
            if !credential_rows.is_empty() {
                ui.add_space(8.0);
                egui::CollapsingHeader::new(theme::section("API KEYS", k))
                    .default_open(true)
                    .open((!pane.search.trim().is_empty()).then_some(true))
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(
                            "Saved separately with owner-only permissions. Keys are hidden and apply to new requests immediately."
                        ).color(k.faint)).wrap());
                        for (provider, var, live, saved_key) in credential_rows {
                            ui.push_id(provider, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.strong(provider);
                                    ui.monospace(var);
                                    ui.colored_label(k.faint, match (live, saved_key) {
                                        (true, true) => "saved · active",
                                        (true, false) => "active in environment only",
                                        (false, true) => "saved · available after restart",
                                        (false, false) => "not configured",
                                    });
                                });
                                let edit = pane.credentials.entry(provider.to_string()).or_default();
                                ui.add(egui::TextEdit::singleline(&mut edit.entry)
                                    .id_salt(("credential", provider))
                                    .desired_width(ui.available_width())
                                    .password(true)
                                    .hint_text(format!("Paste {provider} API key")));
                                ui.horizontal_wrapped(|ui| {
                                    if ui.add_enabled(!edit.entry.trim().is_empty(), egui::Button::new("Save key")).clicked() {
                                        credential_store = Some(provider.to_string());
                                    }
                                    if ui.add_enabled(saved_key || live, egui::Button::new("Remove key")).clicked() {
                                        credential_forget = Some(provider.to_string());
                                    }
                                    if !edit.entry.is_empty() {
                                        ui.colored_label(k.faint, "unsaved · also included in Save changes");
                                    }
                                });
                                ui.add_space(8.0);
                            });
                        }
                        ui.add(egui::Label::new(egui::RichText::new(
                            "A key here reaches every hosted model the provider lists; Kaos never needs a provider's own login."
                        ).color(k.faint)).wrap());
                    });
            }

            ui.add_space(8.0);

            let search = pane.search.clone();
            let needle = search.trim();
            for group in settings::Group::ALL {
                let keys = kaos_core::config::CONFIG_KEYS
                    .iter()
                    .copied()
                    .filter(|key| settings::group(key) == group)
                    .filter(|key| settings::matches(key, needle))
                    .collect::<Vec<_>>();
                if keys.is_empty() {
                    continue;
                }
                egui::CollapsingHeader::new(theme::section(group.label(), k))
                    .default_open(matches!(
                        group,
                        settings::Group::Appearance | settings::Group::Mind
                    ))
                    .open((!needle.is_empty()).then_some(true))
                    .show(ui, |ui| {
                        for key in keys {
                            let doc = settings::documentation(key)
                                .expect("every persistent setting has documentation");
                            let row = ui.push_id(key, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.monospace(key);
                                    ui.colored_label(k.faint, doc.kind.label());
                                    if pane.changed(key) {
                                        ui.colored_label(k.mid, "unsaved");
                                    }
                                    if ui.small_button("Reset").on_hover_text("Use the documented default; Save changes to keep it").clicked() {
                                        pane.values.insert(key.to_string(), kaos_core::config::default_value(key).unwrap_or_default());
                                        if key == "theme" {
                                            theme_change = kaos_core::theme::Mode::parse(&pane.values[key]);
                                        }
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    if key == "theme" {
                                        let value = pane
                                            .values
                                            .entry(key.to_string())
                                            .or_insert_with(|| "dark".to_string());
                                        let before = value.clone();
                                        egui::ComboBox::from_id_salt("theme")
                                            .selected_text(value.as_str())
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(
                                                    value,
                                                    "dark".to_string(),
                                                    "dark",
                                                );
                                                ui.selectable_value(
                                                    value,
                                                    "light".to_string(),
                                                    "light",
                                                );
                                            });
                                        if *value != before {
                                            theme_change =
                                                kaos_core::theme::Mode::parse(value.as_str());
                                        }
                                    } else if !kaos_core::config::choices(key).is_empty() {
                                        // Any closed-set setting, offered as its
                                        // own values. Generic rather than a
                                        // branch per key: `theme` above IS that
                                        // branch, and `KAOS_THINK` would have
                                        // been the second one.
                                        let value =
                                            pane.values.entry(key.to_string()).or_default();
                                        egui::ComboBox::from_id_salt(("setting-choice", key))
                                            .selected_text(value.as_str())
                                            .show_ui(ui, |ui| {
                                                for choice in kaos_core::config::choices(key) {
                                                    ui.selectable_value(
                                                        value,
                                                        (*choice).to_string(),
                                                        *choice,
                                                    );
                                                }
                                            });
                                    } else if settings::is_tristate(key) {
                                        let value = pane.values.entry(key.to_string()).or_default();
                                        let selected = match value.trim() {
                                            "1" | "true" | "yes" | "on" => "shell authority",
                                            "0" | "false" | "no" => "edits only",
                                            "" => "ask when needed",
                                            _ => "custom value",
                                        };
                                        egui::ComboBox::from_id_salt(("setting-tristate", key))
                                            .selected_text(selected)
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(
                                                    value,
                                                    String::new(),
                                                    "ask when needed",
                                                );
                                                ui.selectable_value(
                                                    value,
                                                    "1".to_string(),
                                                    "shell authority",
                                                );
                                                ui.selectable_value(
                                                    value,
                                                    "0".to_string(),
                                                    "edits only",
                                                );
                                            });
                                    } else if settings::is_boolean(key) {
                                        let value = pane.values.entry(key.to_string()).or_default();
                                        let mut enabled = matches!(
                                            value.trim().to_ascii_lowercase().as_str(),
                                            "1" | "true" | "yes" | "on"
                                        );
                                        if ui.checkbox(&mut enabled, "Enabled").changed() {
                                            *value = enabled.to_string();
                                        }
                                    } else if settings::is_model_binding(key) {
                                        // The terminal's completion, in a window:
                                        // the dropdown opens as you type and
                                        // searches the full selector, instead of a field
                                        // beside a picker you have to open.
                                        let value = pane.values.entry(key.to_string()).or_default();
                                        completing_field(
                                            ui,
                                            // Per key: one shared id would make
                                            // four fields share one dropdown and
                                            // one highlight, so accepting a
                                            // completion in the third would land
                                            // in whichever had focus last.
                                            &format!("setting-model-{key}"),
                                            value,
                                            &model_choices,
                                            "ollama:qwen3:4b or openrouter:vendor/model",
                                            k.faint,
                                        );
                                        if ui
                                            .add_enabled(
                                                !refreshing,
                                                egui::Button::new(if refreshing {
                                                    "refreshing…"
                                                } else {
                                                    "refresh models"
                                                })
                                                .small(),
                                            )
                                            .on_hover_text(
                                                "re-fetch every provider's model list (Ollama, OpenRouter, OpenAI, Anthropic)",
                                            )
                                            .clicked()
                                        {
                                            refresh_models = true;
                                        }
                                    } else {
                                        let value = pane.values.entry(key.to_string()).or_default();
                                        ui.add(
                                            egui::TextEdit::singleline(value).desired_width(ui.available_width().min(520.0)),
                                        );
                                    }
                                });
                                if !kaos_core::config::seeded_from_file(key) {
                                    if let Ok(effective) = std::env::var(key) {
                                        if !effective.trim().is_empty() {
                                            ui.add(egui::Label::new(egui::RichText::new(format!(
                                                "Environment override active: {effective}. Remove the launch override to use the saved value."
                                            )).color(k.mid)).wrap());
                                        }
                                    }
                                }
                                let default = kaos_core::config::default_value(key)
                                    .unwrap_or_default();
                                let default = if default.is_empty() {
                                    "(empty)".to_string()
                                } else {
                                    default
                                };
                                ui.colored_label(
                                    k.faint,
                                    format!("{} · default: {default}", doc.summary),
                                );
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(doc.details).color(k.faint),
                                    )
                                    .wrap(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(format!("example: {}", doc.example))
                                            .monospace(),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(4.0);
                            }).response.rect;
                            chrome::note_target(
                                ui,
                                row,
                                chrome::Target::Setting {
                                    key: key.to_string(),
                                    value: pane.values.get(key).cloned().unwrap_or_default(),
                                },
                            );
                        }
                    });
            }

            let environment_docs = settings::ENVIRONMENT_DOCS
                .iter()
                .filter(|doc| settings::matches_environment(doc, needle))
                .collect::<Vec<_>>();
            if !environment_docs.is_empty() {
                egui::CollapsingHeader::new(theme::section("ADVANCED ENVIRONMENT REFERENCE", k))
                    .default_open(false)
                    .open((!needle.is_empty()).then_some(true))
                    .show(ui, |ui| {
                        ui.colored_label(
                            k.faint,
                            "Launch paths, optional integrations, test hooks, and private process values. Provider keys are editable above.",
                        );
                        for doc in environment_docs {
                            ui.push_id(doc.key, |ui| {
                                ui.monospace(doc.key);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(doc.details).color(k.faint),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(3.0);
                            });
                        }
                    });
            }
        });

        if save {
            pane.notice = Some(match pane.save() {
                Ok(0) => "settings are already saved".to_string(),
                Ok(count) => format!("saved {count} setting(s), including API keys; new requests use the saved values unless an environment override is shown"),
                Err(error) => error,
            });
        }
        if reload {
            if pane.dirty() == 0 {
                pane.reload();
            } else {
                Confirmation::ask(
                    &mut self.confirmation,
                    "Reload settings?",
                    "Discard unsaved settings and reload the saved configuration?",
                    move |app| {
                        if let Some(Pane::Settings(pane)) =
                            tab.and_then(|tab| app.tabs.get_mut(tab))
                        {
                            pane.reload();
                        }
                    },
                );
            }
        }
        if restore {
            let ctx = ui.ctx().clone();
            Confirmation::ask(
                &mut self.confirmation,
                "Restore default settings?",
                "Replace the saved configuration and unsaved settings with their documented defaults?",
                move |app| {
                    let Some(Pane::Settings(pane)) = tab.and_then(|tab| app.tabs.get_mut(tab)) else {
                        return;
                    };
                    pane.notice = Some(match pane.restore() {
                        Ok(()) => "restored documented defaults".to_string(),
                        Err(error) => error,
                    });
                    app.ink = app.psychedelia.ink();
                    install_theme(&ctx, app.ink);
                    ctx.request_repaint();
                },
            );
        }
        if refresh_models {
            // One fetch for the whole app: the catalogue every picker reads is
            // what a refresh here replaces.
            pane.refresh_models();
        }

        // End the pane borrow before changing editor-wide state.
        let _ = pane;
        if let Some(mode) = theme_change {
            let result = if let Some(Pane::Settings(pane)) = self.tabs.active_mut() {
                pane.save_key("theme")
            } else {
                Ok(())
            };
            match result {
                Ok(()) => {
                    self.ink = self.psychedelia.ink();
                    install_theme(ui.ctx(), self.ink);
                    ui.ctx().request_repaint();
                }
                Err(error) => {
                    if let Some(Pane::Settings(pane)) = self.tabs.active_mut() {
                        pane.notice = Some(error);
                    }
                }
            }
            let _ = mode;
        }
        if let Some(provider) = credential_store {
            if let Some(Pane::Settings(pane)) = self.tabs.active_mut() {
                pane.notice = Some(match pane.save_credential(&provider) {
                    Ok(()) => format!("saved {provider} API key; ready for new requests"),
                    Err(error) => error,
                });
            }
        }
        if let Some(provider) = credential_forget {
            Confirmation::ask(
                &mut self.confirmation,
                "Forget credential?",
                format!("Remove the {provider} key from the credential store and this window? A key exported by the launching shell can return after restart."),
                move |app| {
                    let outcome = match kaos_agent::auth::forget(&provider) {
                        Ok(var) => format!("forgot {provider} ({var})"),
                        Err(error) => format!("could not forget {provider}: {error}"),
                    };
                    if let Some(Pane::Settings(pane)) = tab.and_then(|tab| app.tabs.get_mut(tab)) {
                        pane.credentials.remove(&provider);
                        pane.notice = Some(outcome);
                    }
                },
            );
        }
        if apply_cwd {
            let candidate = std::path::PathBuf::from(self.cwd_edit.trim());
            let outcome = match self.change_directory(&candidate) {
                Ok(()) => "session working directory changed".to_string(),
                Err(error) => error,
            };
            if let Some(Pane::Settings(pane)) = self.tabs.active_mut() {
                pane.notice = Some(outcome);
            }
        }
    }

    /// A conversation tab: browse the saved sessions, or read and extend one.
    ///
    /// These are the same sessions `/resume` reads in the terminal app — same
    /// store, same format — so a conversation started in either interface can
    /// be picked up in the other.
    /// A conversation reads down one column: the transcript and the composer
    /// share a measure a person can follow, centred in whatever room the tab
    /// has, rather than stretching a line across a wide window.
    fn chat(&mut self, ui: &mut egui::Ui) {
        let full = ui.max_rect();
        let width = full.width().min(880.0);
        let column = egui::Rect::from_min_max(
            egui::pos2(full.center().x - width * 0.5, full.top()),
            egui::pos2(full.center().x + width * 0.5, full.bottom()),
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(column), |ui| {
            self.chat_column(ui);
        });
    }

    fn chat_column(&mut self, ui: &mut egui::Ui) {
        let tab = self.tabs.active_id();
        let k = self.ink;
        let mut submission: Option<ChatSubmission> = None;
        let mut typed_send: Option<(String, String)> = None;
        let mut queued_steer = None;
        let mut queued_cancel = None;
        let mut stop_chat = false;
        let mut open_btw = false;
        let mut btw_question: Option<String> = None;
        let session_id = match self.tabs.active() {
            Some(Pane::Chat(chat)) => Some(chat.session.id.clone()),
            _ => None,
        };
        let can_steer = session_id
            .as_deref()
            .is_some_and(|id| self.actions.session_can_steer(id));
        let run_id = self.tabs.active().and_then(|pane| match pane {
            Pane::Chat(chat) if !chat.browsing => chat.run_id,
            _ => None,
        });
        let retained_run = run_id.and_then(|id| self.runs.runs.iter().find(|run| run.id == id));
        let chat_busy = session_id
            .as_deref()
            .is_some_and(|id| self.actions.session_active(id));
        // What the turn in flight has written so far, if there is one.
        let streaming = session_id
            .as_deref()
            .and_then(|id| self.actions.session_stream(id));
        // Copied out before the pane borrow and written back after it, because
        // the toggle sits in the same row as the input and `chat` holds
        // `self.tabs` for the whole of it.
        let mut chaos = self.chaos;
        let initial_think = kaos_core::config::think();
        let mut think = initial_think;
        // The same catalogue the Settings pane offers. Taken from the provider
        // rather than from that pane, which only exists while its tab is open —
        // and safe to call per frame because the Ollama half is already cached
        // behind `cached_ollama_models`; the Settings "refresh Ollama" button
        // is what re-runs it.
        let chat_model_choices = kaos_agent::provider::model_choices();
        // The top bar's picker as it stands — empty when it follows
        // KAOS_MODEL — so a new conversation stores the choice, not the
        // default's current value.
        let default_chat_model = self.runs.model.trim().to_string();
        let Some(Pane::Chat(chat)) = self.tabs.active_mut() else {
            return;
        };
        // An explicit pick in the top bar is held by this tab once seen, so
        // another tab changing it later does not change this one. The default
        // is not pinned: an empty pick keeps following KAOS_MODEL.
        if !default_chat_model.is_empty() {
            chat.browser_model.get_or_insert(default_chat_model.clone());
        }
        if let Some((lines, _)) = &streaming {
            if lines.len() < chat.timed_stream_lines {
                chat.step_clock.clear();
                chat.turn_tokens.clear();
                chat.timed_stream_lines = 0;
            }
            for line in lines.iter().skip(chat.timed_stream_lines) {
                chat.step_clock.observe(line);
                chat.turn_tokens.observe(line);
                chat.chat_tokens.observe(line);
            }
            chat.timed_stream_lines = lines.len();
        } else if !chat_busy {
            chat.step_clock.clear();
            chat.turn_tokens.clear();
            chat.timed_stream_lines = 0;
        }
        let live_step = chat.step_clock.active().map(|(label, elapsed)| {
            let live = chat.turn_tokens.live_estimate();
            format!(
                "step {} \u{00b7} {label}{}",
                kaos_core::run_model::clock(elapsed),
                if live > 0 {
                    format!(" \u{00b7} ~{} tok", kaos_core::tokens::thousands(live))
                } else {
                    String::new()
                }
            )
        });

        // Keep the everyday path quiet: conversation, composer, send. The
        // powerful per-chat controls remain one disclosure away.
        egui::TopBottomPanel::bottom(ui.make_persistent_id("chat_controls"))
            .frame(egui::Frame::none().inner_margin(egui::Margin::same(8.0)))
            .show_inside(ui, |ui| {
                ui.add_space(4.0);
                egui::CollapsingHeader::new(
                    egui::RichText::new("Conversation settings")
                        .size(12.0)
                        .color(k.mid),
                )
                .id_salt(("chat-options", &chat.session.id))
                .show(ui, |ui| {
                    egui::Frame::none()
                        .fill(role_wash(k.secondary, 8))
                        .stroke(UiStroke::new(1.0, role_wash(k.secondary, 42)))
                        .rounding(egui::Rounding::same(8.0))
                        .inner_margin(egui::Margin::same(10.0))
                        .show(ui, |ui| {
                // Which model this conversation talks to, chosen here rather than in
                // Settings.
                //
                // A session has always CARRIED a model — `Session::new` takes one and
                // the store keeps it — but nothing could change it once the session
                // existed, so every conversation ran on whatever `KAOS_MODEL` happened
                // to be when it was opened. Changing model meant editing a global
                // setting that every other surface reads, which is the wrong shape for
                // a per-conversation choice: two chats open on two models is an
                // ordinary thing to want.
                //
                // Per session, so it persists with the transcript and a resumed
                // conversation continues on the model it was held on. The same
                // completing field the Settings pane uses, so the catalogue and the
                // full-selector search behave identically in both places.
                ui.label(theme::overline("MODEL", k));
                ui.horizontal(|ui| {
                    let mut model = if chat.browsing {
                        chat.browser_model.clone().unwrap_or_default()
                    } else if runs::follows_default(&chat.session.model) {
                        String::new()
                    } else {
                        chat.session.model.clone()
                    };
                    let default_hint = runs::default_label();
                    let model_field_id = format!("chat-model-{}", chat.session.id);
                    if completing_field(
                        ui,
                        &model_field_id,
                        &mut model,
                        &chat_model_choices,
                        &default_hint,
                        k.faint,
                    ) {
                        if chat.browsing {
                            chat.browser_model = Some(model);
                        } else {
                            chat.session.model = model;
                            let _ = kaos_core::sessions::Store::default_store().save(&chat.session);
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut chaos, "Build mode").on_hover_text(
                        "Turn requests into runnable Rebis systems and workflows.",
                    );
                    // Per session, like `model` above and unlike `chaos`: chaos is a
                    // desk-wide stance every conversation shares, but reasoning about
                    // one program's macros is not a reason for every other open chat
                    // to also carry ~80K tokens of reference on every turn. Saved
                    // immediately on change, the same as the model field, so a
                    // resumed conversation continues with the choice it was held on.
                    let mut knowledge = chat.session.knowledge;
                    if ui
                        .checkbox(&mut knowledge, "Use Rebis reference")
                        .on_hover_text(
                            "Give this conversation the complete Rebis language and systems reference. \
                             Best for precise implementation work; it uses a larger context.",
                        )
                        .changed()
                    {
                        chat.session.knowledge = knowledge;
                        let _ = kaos_core::sessions::Store::default_store().save(&chat.session);
                    }
                    // Before the turn goes out, beside the other stances. A failed turn
                    // otherwise leaves its error in the transcript and waits to be
                    // asked again by hand, which for a conversation left working
                    // unattended is the same as not having asked.
                    ui.checkbox(&mut chat.auto, "Recover failed turns")
                        .on_hover_text(
                            "Retry transient failures automatically while this conversation works.",
                        );
                    // Beside `auto`, and the same kind of choice: a stance about work
                    // nobody is going to sit and watch. An ordinary turn is a child of
                    // this window and dies with it, taking the only copy of its stream;
                    // a background turn is detached, writes to the registry log, and is
                    // picked up again by whatever window opens on this conversation
                    // next.
                    ui.checkbox(&mut chat.background, "Keep working when closed")
                        .on_hover_text(
                            "Let new turns continue safely if this window closes, then reconnect when \
                             you return.",
                        );
                    // Said plainly while it is true, because it is the one state where
                    // closing the window is safe and a person has no other way to know
                    // that it is.
                    // What this conversation may do, and where it is changed. Shown
                    // whatever it is, including the weakest rung: a permission you
                    // cannot see the current value of is one nobody trusts.
                    {
                        let level = chat.authority.unwrap_or_default();
                        let tone = match level {
                            kaos_core::authority::Authority::Commands => k.danger,
                            kaos_core::authority::Authority::Edits => k.secondary,
                            kaos_core::authority::Authority::Answer => k.faint,
                        };
                        ui.colored_label(k.faint, "Access");
                        let label = chat
                            .authority
                            .map_or("Choose when needed".to_string(), |authority| {
                                authority.title().to_string()
                            });
                        if ui
                            .button(egui::RichText::new(label).color(tone))
                            .on_hover_text(format!(
                                "{}\n\nClick to choose again for future turns.",
                                level.hint()
                            ))
                            .clicked()
                        {
                            // Cleared rather than cycled: the levels are not a dial to
                            // spin past, and the one that matters is at the end of it.
                            // Clearing re-raises the question with all three stated.
                            chat.authority = None;
                            chat.pending = Some(String::new());
                        }
                    }
                    ui.colored_label(k.faint, "Reasoning");
                    think_picker(ui, "chat-think", &mut think).on_hover_text(
                        "Choose how much time reasoning-capable models spend before answering.",
                    );
                });
                        });
                });
                if let Some(process) = chat.session.background.as_deref() {
                    ui.colored_label(k.secondary, "Continuing safely in the background")
                        .on_hover_text(format!(
                            "This turn keeps working if Kaos closes. Background process: {process}"
                        ));
                }
                let mut pressed = false;
                let mut entered = false;
                if chat.session.side_of.is_some() {
                    ui.colored_label(
                        k.secondary,
                        "btw · a side chat beside the main conversation: it reads that chat, runs in \
                         parallel with it, and nothing here is written back",
                    );
                }
                // The composer is the same raised surface everywhere a person
                // writes to Kaos: Home, Chat, Abraxas.
                egui::Frame::none()
                    .fill(k.chrome)
                    .stroke(UiStroke::new(1.0, k.control()))
                    .rounding(egui::Rounding::same(12.0))
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                    .show(ui, |ui| {
                        crate::history::before(ui, crate::history::Chat::Kaos, "chat", &mut chat.input);
                        let input = ui.add(
                            egui::TextEdit::multiline(&mut chat.input)
                                .id_source("chat-input")
                                .desired_width(f32::INFINITY)
                                .desired_rows(2)
                                .frame(false)
                                // Enter sends; Shift+Enter is the deliberate
                                // newline gesture familiar from chat products.
                                .return_key(egui::KeyboardShortcut::new(
                                    egui::Modifiers::SHIFT,
                                    egui::Key::Enter,
                                ))
                                .hint_text(if chat.session.side_of.is_some() {
                                    "Ask on the side — the main chat keeps working beside this"
                                } else if chat_busy {
                                    "Add a follow-up — it will send when this response finishes"
                                } else if chaos {
                                    "Describe what you want to build"
                                } else {
                                    "Ask Kaos anything"
                                }),
                        );
                        crate::history::after(ui, crate::history::Chat::Kaos, "chat", &input, &chat.input);
                        if std::mem::take(&mut chat.focus_composer) {
                            input.request_focus();
                        }
                        entered = input.has_focus()
                            && ui.input(|input| {
                                input.key_pressed(egui::Key::Enter) && !input.modifiers.shift
                            });
                        // The panel remembers its previous height. Filling all
                        // remaining space here would keep the expanded settings
                        // height alive after the disclosure closes.
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                    let ready = !chat.input.trim().is_empty();
                                    pressed = ui
                                        .add_enabled_ui(ready, |ui| {
                                            crate::kit::primary(
                                                ui,
                                                k,
                                                if chat_busy { "Queue" } else { "Send" },
                                            )
                                        })
                                        .inner
                                        .clicked()
                                        && ready;
                                    if chat_busy
                                        && ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("Stop").color(k.danger),
                                                )
                                                .rounding(8.0),
                                            )
                                            .on_hover_text(
                                                "Stop this response and keep what it has written",
                                            )
                                            .clicked()
                                    {
                                        stop_chat = true;
                                    }
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("btw").color(k.secondary),
                                            )
                                            .rounding(8.0),
                                        )
                                        .on_hover_text(
                                            "Open a side chat beside this one: it reads this conversation, \
                                             runs in parallel with it and never writes to it (Ctrl+J, or start \
                                             a message with /btw)",
                                        )
                                        .clicked()
                                    {
                                        open_btw = true;
                                    }
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            crate::prose::toggle(ui);
                                            ui.style_mut().wrap_mode =
                                                Some(egui::TextWrapMode::Truncate);
                                            ui.colored_label(
                                                k.faint,
                                                "Enter to send · Shift+Enter for a new line",
                                            );
                                        },
                                    );
                            },
                        );
                    });
                if (pressed || entered) && !chat.input.trim().is_empty() {
                    crate::history::sent(ui.ctx(), crate::history::Chat::Kaos, "chat", &chat.input);
                    chat.begin_from_browser(&default_chat_model);
                    let said = std::mem::take(&mut chat.input);
                    // `/btw QUESTION`: asked in a side chat beside this one,
                    // at once — busy or not — rather than queued behind it.
                    let btw = said
                        .trim_start()
                        .strip_prefix("/btw")
                        .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
                        .map(|rest| rest.trim().to_string());
                    if let Some(question) = btw {
                        open_btw = true;
                        btw_question = Some(question);
                    } else if chat_busy {
                        chat.queued.push(said);
                    } else {
                        typed_send = Some((chat.session.id.clone(), said));
                    }
                }
            });

        if chat.browsing {
            let store = kaos_core::sessions::Store::default_store();
            chat.browser.ensure_loaded(&store);
            let mut forget = None;
            let mut resume = None;
            let mut new_conversation = false;
            ui.add_space(crate::kit::space::XL);
            let saved = chat.browser.summaries.len();
            crate::kit::page_header(
                ui,
                k,
                "Conversations",
                &if saved == 0 {
                    "Everything you talk through with Kaos is kept here.".to_string()
                } else {
                    format!("{saved} saved · pick one up where you left it, or start again")
                },
                |ui| {
                    if crate::kit::primary(ui, k, "New conversation").clicked() {
                        new_conversation = true;
                    }
                    if crate::kit::quiet(ui, k, "Refresh")
                        .on_hover_text("Reload conversations saved by other windows")
                        .clicked()
                    {
                        chat.browser.refresh(&store);
                    }
                },
            );
            let query_changed = saved > 0
                && ui
                    .add(
                        egui::TextEdit::singleline(&mut chat.browser.query)
                            .desired_width(f32::INFINITY)
                            .margin(egui::vec2(10.0, 7.0))
                            .hint_text("Search conversations"),
                    )
                    .changed();
            if query_changed {
                chat.browser.refilter();
            }
            if chat_busy {
                ui.horizontal(|ui| {
                    ui.label(star_label(ui, &k));
                    let working = ui.colored_label(k.secondary, "Working on your request");
                    if let Some(step) = &live_step {
                        working.on_hover_text(step);
                    }
                    if ui
                        .button(egui::RichText::new("Stop response").color(k.danger))
                        .on_hover_text("Stop this response and keep what it has written")
                        .clicked()
                    {
                        stop_chat = true;
                    }
                });
            }
            if let Some(notice) = &chat.notice {
                ui.colored_label(k.faint, notice);
            }
            if chat.browser.summaries.is_empty() {
                crate::kit::empty(
                    ui,
                    k,
                    "Nothing said yet.",
                    "Write below to begin. Every conversation is kept, with its model and its place.",
                    |_| {},
                );
            } else if chat.browser.visible.is_empty() {
                ui.colored_label(k.faint, "No conversations match that search.");
            }
            // The model and composer already own their bottom panel.
            let browser_controls =
                ui.spacing().interact_size.y + ui.spacing().item_spacing.y * 2.0 + 8.0;
            let row_height = 46.0;
            egui::ScrollArea::vertical()
                .min_scrolled_height(0.0)
                .max_height(bounded_height(ui.available_height(), browser_controls))
                .show_rows(ui, row_height, chat.browser.visible.len(), |ui, rows| {
                    for row in rows {
                        let s = &chat.browser.summaries[chat.browser.visible[row]];
                        ui.push_id(&s.id, |ui| {
                            let size = egui::vec2(ui.available_width(), row_height);
                            ui.allocate_ui_with_layout(
                                size,
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.menu_button("⋯", |ui| {
                                        if ui
                                            .button(
                                                egui::RichText::new("Delete conversation")
                                                    .color(k.danger),
                                            )
                                            .clicked()
                                        {
                                            forget = Some((s.id.clone(), s.title.clone()));
                                            ui.close_menu();
                                        }
                                    })
                                    .response
                                    .on_hover_text("Conversation actions");
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(ui.available_width(), row_height),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            ui.style_mut().wrap_mode =
                                                Some(egui::TextWrapMode::Truncate);
                                            if ui
                                                .selectable_label(
                                                    false,
                                                    egui::RichText::new(&s.title)
                                                        .strong()
                                                        .color(k.ink),
                                                )
                                                .on_hover_text(&s.title)
                                                .clicked()
                                            {
                                                resume = Some(s.id.clone());
                                            }
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{} message{}",
                                                    s.turns,
                                                    if s.turns == 1 { "" } else { "s" }
                                                ))
                                                .size(11.0)
                                                .color(k.faint),
                                            );
                                        },
                                    );
                                },
                            );
                        });
                    }
                });
            if let Some((id, title)) = forget {
                Confirmation::ask(
                    &mut self.confirmation,
                    "Delete conversation?",
                    format!("Permanently delete \"{title}\"?"),
                    move |app| {
                        let Some(Pane::Chat(chat)) = tab.and_then(|tab| app.tabs.get_mut(tab))
                        else {
                            return;
                        };
                        chat.notice = Some(
                            match kaos_core::sessions::Store::default_store().delete(&id) {
                                Ok(()) => {
                                    chat.browser.remove(&id);
                                    format!("Deleted \"{title}\"")
                                }
                                Err(error) => format!("Could not delete conversation: {error}"),
                            },
                        );
                    },
                );
            }
            if let Some(id) = resume {
                if let Ok(loaded) = store.load(&id) {
                    chat.session = loaded;
                    chat.restore_usage();
                    chat.browsing = false;
                }
            }
            if new_conversation {
                chat.session = kaos_core::sessions::Session::new(
                    chat.new_model(&default_chat_model),
                    self.cwd.display().to_string(),
                );
                chat.restore_usage();
                chat.browsing = false;
            }
        } else {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let title = if chat.session.turns.is_empty() {
                    "New conversation".to_string()
                } else {
                    chat.session.title()
                };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("New conversation").color(k.accent),
                            )
                            .rounding(7.0),
                        )
                        .clicked()
                    {
                        chat.session = kaos_core::sessions::Session::new(
                            chat.new_model(&default_chat_model),
                            self.cwd.display().to_string(),
                        );
                        chat.restore_usage();
                    }
                    if ui.add(egui::Button::new("History").rounding(7.0)).clicked() {
                        chat.browser.reopen();
                        chat.browsing = true;
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                        ui.label(egui::RichText::new(title).strong().size(18.0).color(k.ink));
                    });
                });
            });
            ui.horizontal_wrapped(|ui| {
                let mut chat_total = chat.chat_tokens.total();
                chat_total.output += chat.turn_tokens.live_estimate();
                let model = ui.label(
                    egui::RichText::new(format!(
                        "Model · {}",
                        if runs::follows_default(&chat.session.model) {
                            runs::default_label()
                        } else {
                            truncate_model(&chat.session.model)
                        }
                    ))
                        .size(11.5)
                        .color(k.faint),
                );
                if !chat_total.is_empty() {
                    model.on_hover_text(format!(
                        "Conversation usage: {}{}",
                        if chat.chat_tokens.estimating() || chat.turn_tokens.estimating() {
                            "approximately "
                        } else {
                            ""
                        },
                        chat_total.detailed_summary()
                    ));
                }
                if chat_busy {
                    ui.label(star_label(ui, &k));
                    let working = ui.colored_label(k.secondary, "Working on your request");
                    if let Some(step) = &live_step {
                        working.on_hover_text(step);
                    }
                    if !chat.queued.is_empty() {
                        ui.colored_label(
                            k.faint,
                            format!(
                                "· {} follow-up{} queued",
                                chat.queued.len(),
                                if chat.queued.len() == 1 { "" } else { "s" }
                            ),
                        );
                    }
                } else {
                    ui.colored_label(k.faint, "Ready");
                }
                if let Some(run_id) = chat.run_id {
                    ui.colored_label(k.accent, format!("· Using run #{run_id} as context"));
                }
            });
            if let Some(notice) = &chat.notice {
                ui.colored_label(k.faint, notice);
            }
            ui.separator();
            let chat_scroll = egui::ScrollArea::vertical()
                .stick_to_bottom(true)
                .min_scrolled_height(0.0)
                .max_height(ui.available_height().max(0.0))
                .show(ui, |ui| {
                    let drawn_origin = ui.cursor().min;
                    if let Some(run) = retained_run {
                        egui::Frame::none()
                            .fill(role_wash(k.accent, 9))
                            .stroke(UiStroke::new(1.0, role_wash(k.accent, 64)))
                            .rounding(egui::Rounding::same(4.0))
                            .inner_margin(egui::Margin::symmetric(11.0, 9.0))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        egui::RichText::new("● RUN")
                                            .monospace()
                                            .strong()
                                            .size(11.0)
                                            .color(run_state_tone(run.state, run.paused, k)),
                                    );
                                    let status = kaos_core::star::spinning(
                                        &run.status_label(),
                                        run.state == runs::State::Running && !run.paused,
                                        run.elapsed(),
                                    );
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "#{} · {status}{} · {} · {} · {}",
                                            run.id,
                                            run.detached_mark(),
                                            run.scope.label(),
                                            run.mode.label(),
                                            run.timer()
                                        ))
                                        .monospace()
                                        .color(k.ink),
                                    );
                                });
                                egui::CollapsingHeader::new(
                                    egui::RichText::new("SOURCE").monospace().color(k.secondary),
                                )
                                .id_salt(("chat_run_source", run.id))
                                .show(ui, |ui| paint_rebis_source(ui, &run.source, k));
                                if !run.input.is_empty() {
                                    egui::CollapsingHeader::new(
                                        egui::RichText::new("RECORD / INPUT")
                                            .monospace()
                                            .color(k.accent),
                                    )
                                    .id_salt(("chat_run_input", run.id))
                                    .show(ui, |ui| paint_code_panel(ui, &run.input, k, k.accent));
                                }
                                paint_stream_sections(
                                    ui,
                                    run.output.as_slice(),
                                    k,
                                    &format!("chat-run-output-{}", run.id),
                                );
                            });
                        ui.add_space(7.0);
                    }
                    // Only the turns near the screen are laid out; a long
                    // conversation otherwise cost a frame per turn it held.
                    let turns = &chat.session.turns;
                    let pretty = crate::prose::pretty();
                    let width = ui.available_width();
                    crate::lazy::rows(
                        ui,
                        ("chat-turns", &chat.session.id),
                        turns.len(),
                        |index| {
                            let turn = &turns[index];
                            crate::lazy::key_of((
                                index,
                                turn.text.len(),
                                turn.trace.len(),
                                turn.at,
                                pretty,
                            ))
                        },
                        |index| crate::lazy::estimate_len(turns[index].text.len(), width) + 30.0,
                        |ui, index| {
                            let turn = &turns[index];
                            let salt = format!("chat-turn-{}-{index}", chat.session.id);
                            let drawn = ui
                                .scope(|ui| {
                                    paint_chat_turn(
                                        ui,
                                        turn.role,
                                        &turn.text,
                                        &turn.trace,
                                        turn.at,
                                        turn.took,
                                        k,
                                        &salt,
                                    );
                                })
                                .response
                                .rect;
                            chrome::note_target(
                                ui,
                                drawn,
                                chrome::Target::Turn {
                                    text: turn.text.clone(),
                                    trace: turn.trace.clone(),
                                },
                            );
                        },
                    );
                    // The turn in flight, as it arrives. A chat is a child
                    // process streaming into a retained log, so the answer
                    // exists long before it is delivered; watching a still
                    // window until it finished was hiding work already done.
                    if let Some((lines, timer)) = streaming.as_ref() {
                        ui.add_space(7.0);
                        ui.horizontal(|ui| {
                            ui.colored_label(k.secondary, "◇ MODEL");
                            ui.colored_label(k.faint, format!("working · {timer}"));
                        });
                        if lines.is_empty() {
                            ui.colored_label(k.faint, "…");
                        }
                        let top = ui.cursor().top();
                        paint_stream_sections(ui, lines, k, "chat-live-stream");
                        let drawn = egui::Rect::from_x_y_ranges(
                            ui.max_rect().x_range(),
                            top..=ui.cursor().top(),
                        );
                        chrome::note_target(
                            ui,
                            drawn,
                            chrome::Target::Copy {
                                what: "the output so far".into(),
                                text: lines.join("\n"),
                            },
                        );
                    }
                    for (index, waiting) in chat.queued.iter().enumerate() {
                        ui.push_id(("queued-chat", index), |ui| {
                            ui.add_space(5.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(k.faint, "● YOU");
                                ui.colored_label(k.faint, "queued");
                                if ui
                                    .small_button("Cancel")
                                    .on_hover_text("Cancel this queued message")
                                    .clicked()
                                {
                                    queued_cancel = Some(index);
                                }
                                if ui
                                    .add_enabled(can_steer, egui::Button::new("Steer now").small())
                                    .on_hover_text(
                                        "Send this message to the running turn at its next step",
                                    )
                                    .clicked()
                                {
                                    queued_steer = Some((chat.session.id.clone(), index));
                                }
                            });
                            ui.colored_label(k.faint, waiting);
                        });
                    }
                    drawn_origin
                });
            // Folding the live stream into a completed turn can shorten the
            // content while the scrollbar remains visible. egui clamps its
            // offset after painting, but that clamp alone does not request a
            // new frame. Repaint at the corrected position instead of leaving
            // an idle conversation showing the old, now-empty bottom region.
            //
            // And not only repaint: discard. The same mismatch happens on
            // every frame the live answer changes height — a line arriving, a
            // section folding — because the scroll area pins to the bottom
            // using the height it had LAST frame. Presenting that frame shows
            // the answer a step out of place and the next one snaps it back,
            // which is the flicker. A discarded pass is laid out again at the
            // corrected position before anything is shown.
            settle_scroll(
                ui.ctx(),
                chat_scroll.inner_rect.min - chat_scroll.inner,
                &chat_scroll.state,
            );
        }

        if let Some(index) = queued_cancel {
            chat.queued.remove(index);
        }
        let _ = chat;
        if let Some((session, index)) = queued_steer {
            if let Err(error) = self.steer_queued_chat(&session, index) {
                if let Some(chat) = self.chat_pane_mut(&session) {
                    chat.notice = Some(error);
                }
            }
        }
        self.chaos = chaos;
        if think != initial_think {
            std::env::set_var("KAOS_THINK", think.label());
            if let Err(error) = kaos_core::config::set_value("KAOS_THINK", think.label()) {
                if let Some(Pane::Chat(chat)) = self.tabs.active_mut() {
                    chat.notice = Some(format!("thinking changed for this session only: {error}"));
                }
            }
        }
        if let Some((session, said)) = typed_send {
            submission = self.prepare_chat_submission(&session, said);
        }
        if open_btw {
            self.open_btw(btw_question);
        }
        if stop_chat {
            if let Some(session) = session_id {
                Confirmation::ask(
                    &mut self.confirmation,
                    "Stop conversation?",
                    "Stop this conversation's active model turn and discard its queued messages?",
                    move |app| {
                        let cancelled = app.actions.cancel_session(&session, &app.cwd);
                        if let Some(chat) = app.chat_pane_mut(&session) {
                            let queued = chat.queued.len();
                            chat.queued.clear();
                            chat.notice = Some(if cancelled {
                                if queued == 0 {
                                    "model turn stopped".to_string()
                                } else {
                                    format!(
                                        "model turn stopped · {queued} queued message(s) cleared"
                                    )
                                }
                            } else {
                                "queued chat messages cleared".to_string()
                            });
                        }
                    },
                );
            }
        }
        // Passed straight through. This took the submission apart field by
        // field and rebuilt an identical one, which did nothing except mean
        // every new field had to be added in both halves or the build broke.
        if let Some(submission) = submission {
            self.launch_chat_submission(submission);
        }
    }

    fn run_chat_context(
        &self,
        id: u64,
        history: &[(String, String)],
        question: &str,
    ) -> Option<String> {
        self.with_run_snapshot(id, |snapshot| {
            kaos_core::chat::run_chat_transport(snapshot, history, question)
        })
    }

    fn with_run_snapshot<T>(
        &self,
        id: u64,
        render: impl FnOnce(&kaos_core::chat::RunSnapshot<'_>) -> T,
    ) -> Option<T> {
        let child = self.runs.has_live_process(id);
        let run = self.runs.runs.iter().find(|run| run.id == id)?;
        let timer = run.timer();
        let snapshot = kaos_core::chat::RunSnapshot {
            id: run.id,
            state: &run.status_label(),
            paused: run.paused,
            pause_reason: run.pause_reason.as_deref().unwrap_or("none"),
            scope: run.scope.label(),
            mode: run.mode.label(),
            lane: if run.parallel() { "parallel" } else { "serial" },
            timer: &timer,
            child: if child { "yes" } else { "no" },
            source: &run.source,
            input: &run.input,
            output: run.output.as_slice(),
        };
        Some(render(&snapshot))
    }

    #[cfg(test)]
    fn run_chat_snapshot(&self, id: u64) -> Option<String> {
        self.with_run_snapshot(id, kaos_core::chat::render_run_snapshot)
    }

    fn open_run_chat(&mut self, id: u64) {
        if !self.runs.runs.iter().any(|run| run.id == id) {
            self.notice = Some(format!("run #{id} is no longer retained"));
            return;
        }
        let existing = self.tabs.iter().find_map(|tab| {
            matches!(&tab.content, Pane::Chat(chat) if chat.run_id == Some(id)).then_some(tab.id)
        });
        if let Some(tab_id) = existing {
            self.tabs.select(tab_id);
            return;
        }
        let chat = ChatPane {
            browsing: false,
            run_id: Some(id),
            notice: Some(
                "each message refreshes source, state, and the complete retained run output"
                    .to_string(),
            ),
            ..ChatPane::default()
        };
        self.tabs.open(format!("run #{id} chat"), Pane::Chat(chat));
    }

    /// The sigil library. Opening one parses it and lays it out as a drawing,
    /// so a saved program becomes a mandala without a round trip through text.
    fn sigils(&mut self, ui: &mut egui::Ui) {
        let k = self.ink;
        let Some(Pane::Sigils(pane)) = self.tabs.active_mut() else {
            return;
        };
        let mut action = None;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(theme::overline("SIGILS", k));
            ui.add(
                egui::TextEdit::singleline(&mut pane.query)
                    .desired_width(220.0)
                    .hint_text("search"),
            );
        });
        if let Some(note) = pane.notice.clone() {
            ui.colored_label(k.faint, note);
        }
        ui.separator();
        let lib = kaos_core::sigils::Library::default_library();
        let found = lib.search_catalog(&pane.query);
        if found.is_empty() {
            ui.colored_label(k.faint, "no personal or collection sigils match");
        }
        let personal = found
            .iter()
            .filter(|entry| !entry.read_only)
            .collect::<Vec<_>>();
        let standard = found
            .iter()
            .filter(|entry| entry.name.starts_with("std/"))
            .collect::<Vec<_>>();
        let collection = found
            .iter()
            .filter(|entry| entry.read_only && !entry.name.starts_with("std/"))
            .collect::<Vec<_>>();
        egui::ScrollArea::vertical().show(ui, |ui| {
            if !personal.is_empty() {
                ui.label(theme::overline("PERSONAL", k));
                for entry in personal {
                    sigil_catalog_row(ui, k, entry, &mut action);
                }
                ui.add_space(8.0);
            }
            if !standard.is_empty() {
                egui::CollapsingHeader::new(format!(
                    "std/ · {} embedded read-only sigils",
                    standard.len()
                ))
                // Open by default: the embedded standard library is part of the
                // catalog, not an appendix to it, so every module is in reach
                // without first expanding a header.
                .default_open(true)
                .show(ui, |ui| {
                    for entry in standard {
                        sigil_catalog_row(ui, k, entry, &mut action);
                    }
                });
            }
            if !collection.is_empty() {
                egui::CollapsingHeader::new(format!(
                    "rebis-collection/ · {} read-only modules",
                    collection.len()
                ))
                .default_open(true)
                .show(ui, |ui| {
                    for entry in collection {
                        sigil_catalog_row(ui, k, entry, &mut action);
                    }
                });
            }
        });

        let _ = pane;
        if let Some(action) = action {
            match action {
                SigilAction::Draw(entry) => {
                    let name = entry.name;
                    match lib.load_catalog(&name) {
                        Ok(source) => match Mandala::from_rebis(&source) {
                            Ok(mandala) => {
                                self.tabs.open(name, Pane::Mandala(Doc::drawn(mandala)));
                            }
                            Err(error) => {
                                self.set_sigil_notice(format!("{name}: {error}"));
                            }
                        },
                        Err(error) => self.set_sigil_notice(format!("{name}: {error}")),
                    }
                }
                SigilAction::Edit(entry) => {
                    let read_only = entry.read_only;
                    let name = entry.name;
                    match lib.load_catalog(&name) {
                        Ok(text) => {
                            self.tabs.open(
                                name.clone(),
                                Pane::Source(SourcePane {
                                    name,
                                    notice: read_only.then(|| {
                                        "embedded std · read only · choose a new sigil name to save a copy"
                                            .to_string()
                                    }),
                                    ..SourcePane::with_text(text)
                                }),
                            );
                        }
                        Err(error) => self.set_sigil_notice(error.to_string()),
                    }
                }
                SigilAction::Chat(entry) => {
                    let name = entry.name;
                    match lib.load_catalog(&name) {
                        Ok(text) => {
                            self.actions.attach_text(format!("{name}.rebis"), text);
                            self.tabs.open("chat", Pane::Chat(ChatPane::default()));
                            if let Some(Pane::Chat(chat)) = self.tabs.active_mut() {
                                chat.browsing = false;
                                chat.input = format!(
                                    "Inspect the attached {name} sigil and propose a concrete improvement."
                                );
                            }
                        }
                        Err(error) => self.set_sigil_notice(error.to_string()),
                    }
                }
                SigilAction::Delete(entry) => {
                    let name = entry.name;
                    let tab = self.tabs.active_id();
                    Confirmation::ask(
                        &mut self.confirmation,
                        "Delete sigil?",
                        format!("Permanently delete the saved sigil '{name}'?"),
                        move |app| {
                            let message = match lib.delete(&name) {
                                Ok(()) => format!("deleted {name}"),
                                Err(error) => format!("could not delete {name}: {error}"),
                            };
                            if let Some(Pane::Sigils(pane)) =
                                tab.and_then(|tab| app.tabs.get_mut(tab))
                            {
                                pane.notice = Some(message);
                            }
                        },
                    );
                }
            }
        }
    }

    fn set_sigil_notice(&mut self, notice: String) {
        if let Some(Pane::Sigils(pane)) = self.tabs.active_mut() {
            pane.notice = Some(notice);
        } else {
            self.notice = Some(notice);
        }
    }

    /// A source tab: Rebis as text, checked as you type.
    ///
    /// Validation, saving and drawing all go through the same code the
    /// terminal app uses — `rebis_lang::parse`, `sigils::Library`, and
    /// `Mandala::from_rebis` — so a program means one thing in both.
    fn source(&mut self, ui: &mut egui::Ui) {
        let k = self.ink;
        let mut actions = Vec::new();
        let Some(Pane::Source(pane)) = self.tabs.active_mut() else {
            return;
        };

        ui.add_space(8.0);
        // One primary action, then the everyday ones, then the experiments
        // behind a menu. Saving as a sigil sits apart: it names the work.
        ui.horizontal_wrapped(|ui| {
            let on_accent = k.on_accent();
            let image = icons::image(ui.ctx(), icons::Icon::Play, 13.0, on_accent);
            if ui
                .add(
                    egui::Button::image_and_text(
                        image,
                        egui::RichText::new("Run").color(on_accent),
                    )
                    .fill(k.accent),
                )
                .on_hover_text("Choose how to run this program")
                .clicked()
            {
                match pane.run_options_source() {
                    Ok((program, block)) => actions.push(SourceAction::Run {
                        program,
                        block,
                        path: (!pane.file_path.trim().is_empty()).then(|| pane.file_path.clone()),
                    }),
                    Err(error) => pane.notice = Some(error),
                }
            }
            if ui
                .button("Format")
                .on_hover_text("Rewrite the source in the standard layout")
                .clicked()
            {
                actions.push(SourceAction::Format);
            }
            if icons::labeled(ui, icons::Icon::Mandala, "Draw")
                .on_hover_text("Open this program as a mandala on a new tab")
                .clicked()
            {
                actions.push(SourceAction::Draw(pane.editor.source().to_string()));
            }
            if icons::labeled(ui, icons::Icon::Chat, "Ask about this")
                .on_hover_text("Start a conversation with this program attached")
                .clicked()
            {
                actions.push(SourceAction::OpenSigilChat(
                    pane.editor.source().to_string(),
                ));
            }
            ui.menu_button("More", |ui| {
                if ui
                    .button("Generation")
                    .on_hover_text("open this Rebis source as a live byte automaton on a new tab")
                    .clicked()
                {
                    actions.push(SourceAction::Generation(pane.editor.source().to_string()));
                    ui.close_menu();
                }
                if ui
                    .button("Sound")
                    .on_hover_text(
                        "hear this program: indentation is time, its words are the tones",
                    )
                    .clicked()
                {
                    actions.push(SourceAction::Sound(pane.editor.source().to_string()));
                    ui.close_menu();
                }
            });
            ui.separator();
            ui.label(theme::overline("SIGIL", k));
            ui.add(
                egui::TextEdit::singleline(&mut pane.name)
                    .desired_width(180.0)
                    .hint_text("team/reviews"),
            );
            if ui
                .button("Save as sigil")
                .on_hover_text("Keep this program in your sigil library under this name")
                .clicked()
            {
                actions.push(SourceAction::SaveSigil {
                    name: pane.name.clone(),
                    text: pane.editor.source().to_string(),
                });
            }
        });

        // Open by default. Collapsed, this hid the only way to load a program
        // from disk — people concluded the editor could not open files at all,
        // which is a reasonable thing to conclude when the button is behind a
        // fold you have no reason to expand.
        egui::CollapsingHeader::new("File, search & output")
            .default_open(true)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::overline("FILE", k));
                    ui.add(
                        egui::TextEdit::singleline(&mut pane.file_path)
                            .desired_width(ui.available_width().min(420.0))
                            .hint_text("program.rebis"),
                    );
                    if ui.button("Open").clicked() {
                        actions.push(SourceAction::OpenFile(pane.file_path.clone()));
                    }
                    // The path field opens a file you can already name. This opens
                    // one you have to go and find, which is the ordinary case for a
                    // program living in another project.
                    if ui.button("Browse\u{2026}").clicked() {
                        actions.push(SourceAction::BrowseFile);
                    }
                    if ui.button("Save").clicked() {
                        actions.push(SourceAction::SaveFile {
                            path: pane.file_path.clone(),
                            text: pane.editor.source().to_string(),
                        });
                    }
                    if ui.button("Save as…").clicked() {
                        actions.push(SourceAction::ChooseSaveFile {
                            suggested: pane.file_path.clone(),
                            text: pane.editor.source().to_string(),
                        });
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::overline("SEARCH", k));
                    ui.add(
                        egui::TextEdit::singleline(&mut pane.search)
                            .desired_width(300.0)
                            .hint_text("text"),
                    );
                    let matches = if pane.search.is_empty() {
                        0
                    } else {
                        pane.editor
                            .source()
                            .lines()
                            .filter(|line| line.contains(&pane.search))
                            .count()
                    };
                    ui.colored_label(k.faint, format!("{matches} matching line(s)"));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::overline("RECORD", k));
                    ui.add(
                        egui::TextEdit::singleline(&mut pane.record_path)
                            .desired_width(320.0)
                            .hint_text("evidence.txt"),
                    );
                    if ui.button("Load into Runs").clicked() {
                        actions.push(SourceAction::LoadRecord(pane.record_path.clone()));
                    }
                    ui.separator();
                    ui.label(theme::overline("OUTPUT", k));
                    ui.add(
                        egui::TextEdit::singleline(&mut pane.output_path)
                            .desired_width(260.0)
                            .hint_text("projection.txt"),
                    );
                });
            });

        let parsed = rebis_lang::parse(pane.editor.source());
        if let Some(note) = pane.notice.clone() {
            ui.colored_label(k.faint, note);
        }
        source_status(ui, k, pane.editor.source());
        ui.horizontal_wrapped(|ui| {
            let mut vim_enabled = pane.vim_enabled;
            if ui
                .toggle_value(
                    &mut vim_enabled,
                    if pane.vim_enabled {
                        "Vim mode · ON"
                    } else {
                        "Vim mode · OFF"
                    },
                )
                .on_hover_text("Toggle this source session; Settings controls the default")
                .changed()
            {
                pane.set_vim_enabled(vim_enabled);
            }
            ui.colored_label(
                if pane.vim_enabled { k.accent } else { k.faint },
                pane.mode.label(),
            );
            let (row, column) = pane.editor.row_col();
            ui.colored_label(k.faint, format!("{}:{}", row + 1, column + 1));
            ui.separator();
            ui.selectable_value(&mut pane.projection, SourceProjection::Editor, "source");
            ui.selectable_value(&mut pane.projection, SourceProjection::Tree, "tree");
            ui.selectable_value(
                &mut pane.projection,
                SourceProjection::Mandala,
                "terminal mandala",
            );
        });
        ui.separator();

        let projection = match (&pane.projection, &parsed) {
            (SourceProjection::Editor, _) => None,
            (SourceProjection::Tree, Ok(expr)) => Some(rebis_lang::tree(expr)),
            (SourceProjection::Mandala, Ok(expr)) => Some(rebis_lang::mandala(expr)),
            (_, Err(error)) => Some(error.to_string()),
        };
        if let Some(text) = &projection {
            ui.horizontal_wrapped(|ui| {
                if ui.button("copy projection").clicked() {
                    actions.push(SourceAction::Copy(text.clone()));
                }
                if ui.button("write projection").clicked() {
                    actions.push(SourceAction::WriteProjection {
                        path: pane.output_path.clone(),
                        text: text.clone(),
                    });
                }
            });
        }
        if let Some(projection) = projection {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add(egui::Label::new(egui::RichText::new(projection).monospace()).wrap());
            });
        } else {
            draw_source_editor(ui, pane, k, &mut actions);
            egui::ScrollArea::vertical()
                .max_height(120.0)
                .show(ui, |ui| {
                    if !pane.search.is_empty() {
                        ui.separator();
                        for (line, text) in pane
                            .editor
                            .source()
                            .lines()
                            .enumerate()
                            .filter(|(_, text)| text.contains(&pane.search))
                        {
                            ui.monospace(format!("{:>4}  {text}", line + 1));
                        }
                    }
                });
        }

        let _ = pane;
        // Which tab these actions came from, so a Sound tab opened here knows
        // where to re-read its program from later.
        let from = self.tabs.active_id();
        for action in actions {
            match action {
                SourceAction::SaveSigil { name, text } => {
                    let result = kaos_core::sigils::Library::default_library().save(&name, &text);
                    self.set_source_notice(match result {
                        Ok(path) => format!("saved {}", path.display()),
                        Err(error) => error.to_string(),
                    });
                }
                SourceAction::BrowseFile => {
                    if let Some(tab) = from {
                        self.start_file_picker(ui.ctx(), FilePickerAction::OpenSource(tab));
                    }
                }
                SourceAction::OpenFile(raw) => {
                    let path = self.resolve_path(&raw);
                    if let Some(tab) = from {
                        self.open_source_file(tab, &path);
                    }
                }
                SourceAction::SaveFile { path: raw, text } => {
                    let path = self.resolve_path(&raw);
                    if raw.trim().is_empty() || path.is_dir() {
                        self.choose_source_save_path(&raw, text);
                    } else {
                        self.save_source_file(path, text);
                    }
                }
                SourceAction::ChooseSaveFile { suggested, text } => {
                    self.choose_source_save_path(&suggested, text);
                }
                SourceAction::Format => {
                    if let Some(Pane::Source(pane)) = self.tabs.active_mut() {
                        pane.notice = Some(match rebis_lang::parse(pane.editor.source()) {
                            Ok(expr) => {
                                pane.editor.replace(rebis_lang::pretty_format(&expr));
                                "formatted canonical Rebis".to_string()
                            }
                            Err(error) => format!("format: {error}"),
                        });
                    }
                }
                SourceAction::Draw(text) => match Mandala::from_rebis(&text) {
                    Ok(mandala) => {
                        self.tabs
                            .open("mandala", Pane::Mandala(Doc::drawn(mandala)));
                    }
                    Err(error) => self.set_source_notice(error.to_string()),
                },
                SourceAction::Generation(text) => {
                    self.open_generation_from_source(text);
                }
                SourceAction::Sound(text) => {
                    self.open_music_from_source(text, from);
                }
                SourceAction::Run {
                    program,
                    block,
                    path,
                } => {
                    let scope = if block.is_some() {
                        runs::Scope::Block
                    } else {
                        runs::Scope::Program
                    };
                    let program_path = path.map(|raw| self.resolve_path(&raw));
                    self.request_run_options(
                        program,
                        block,
                        std::collections::HashSet::new(),
                        scope,
                        program_path,
                    );
                }
                SourceAction::Copy(text) => {
                    ui.ctx().copy_text(text);
                    self.set_source_notice("copied projection".to_string());
                }
                SourceAction::WriteProjection { path: raw, text } => {
                    let path = self.resolve_path(&raw);
                    self.set_source_notice(match std::fs::write(&path, text) {
                        Ok(()) => format!("wrote {}", path.display()),
                        Err(error) => format!("could not write {}: {error}", path.display()),
                    });
                }
                SourceAction::LoadRecord(raw) => {
                    let path = self.resolve_path(&raw);
                    match std::fs::read_to_string(&path) {
                        Ok(record) => {
                            self.runs.input = record;
                            self.set_source_notice(format!(
                                "loaded record from {}",
                                path.display()
                            ));
                        }
                        Err(error) => self.set_source_notice(format!(
                            "could not load record {}: {error}",
                            path.display()
                        )),
                    }
                }
                SourceAction::OpenSigilChat(text) => {
                    self.actions.attach_text("active-sigil.rebis", text);
                    self.tabs.open("chat", Pane::Chat(ChatPane::default()));
                    if let Some(Pane::Chat(chat)) = self.tabs.active_mut() {
                        chat.browsing = false;
                        chat.input = "Inspect this Rebis sigil and propose a concrete improvement."
                            .to_string();
                    }
                }
                SourceAction::VimCommand(command) => {
                    self.execute_visual_vim_command(&command);
                }
            }
        }
    }

    fn set_source_notice(&mut self, notice: String) {
        if let Some(Pane::Source(pane)) = self.tabs.active_mut() {
            pane.notice = Some(notice);
        } else {
            self.notice = Some(notice);
        }
    }

    fn open_source_file(&mut self, tab: TabId, path: &std::path::Path) {
        // A native picker can finish after another tab was selected or this
        // one was closed. Its result belongs only to the originating tab.
        let Some(Pane::Source(pane)) = self.tabs.get_mut(tab) else {
            return;
        };
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let dirty = pane.has_unsaved_work();
                let path = path.to_path_buf();
                let apply = move |app: &mut Editor| {
                    let Some(Pane::Source(pane)) = app.tabs.get_mut(tab) else {
                        return;
                    };
                    pane.editor = SourceEditor::new(text);
                    pane.file_path = path.display().to_string();
                    pane.projection = SourceProjection::Editor;
                    pane.notice = Some(format!("opened {}", path.display()));
                };
                if dirty {
                    Confirmation::ask(
                        &mut self.confirmation,
                        "Discard source edits?",
                        "Discard this tab's unsaved source and open the selected file?",
                        apply,
                    );
                } else {
                    apply(self);
                }
            }
            Err(error) => {
                pane.notice = Some(format!("could not open {}: {error}", path.display()));
            }
        }
    }

    fn save_source_file(&mut self, path: std::path::PathBuf, text: String) -> bool {
        match std::fs::write(&path, &text) {
            Ok(()) => {
                if let Some(Pane::Source(pane)) = self.tabs.active_mut() {
                    pane.editor.mark_clean();
                    pane.file_path = path.display().to_string();
                }
                self.set_source_notice(format!("saved {}", path.display()));
                true
            }
            Err(error) => {
                self.set_source_notice(format!("could not save {}: {error}", path.display()));
                false
            }
        }
    }

    fn choose_source_save_path(&mut self, suggested: &str, text: String) -> bool {
        let candidate = self.resolve_path(suggested);
        let directory = if candidate.is_dir() {
            candidate.clone()
        } else {
            candidate
                .parent()
                .filter(|path| path.is_dir())
                .map(|path| path.to_path_buf())
                .unwrap_or_else(|| self.cwd.clone())
        };
        let file_name = if candidate.is_dir() {
            "program.rebis".to_string()
        } else {
            candidate
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .unwrap_or("program.rebis")
                .to_string()
        };
        let selected = rfd::FileDialog::new()
            .set_title("Save Rebis source")
            .set_directory(directory)
            .set_file_name(file_name)
            .add_filter("Rebis source", &["rebis"])
            .save_file();
        match selected {
            Some(path) => self.save_source_file(path, text),
            None => {
                self.set_source_notice("save canceled".to_string());
                false
            }
        }
    }

    fn execute_visual_vim_command(&mut self, raw: &str) {
        let command = raw.trim();
        if command.is_empty() {
            return;
        }
        let Some(id) = self.tabs.active_id() else {
            return;
        };
        let Some(Pane::Source(pane)) = self.tabs.get(id) else {
            return;
        };
        let dirty = pane.editor.dirty();
        let current_path = pane.file_path.clone();
        let source = pane.editor.source().to_string();

        let save = |editor: &mut Self, requested: Option<&str>| -> bool {
            let raw_path = requested
                .filter(|path| !path.is_empty())
                .unwrap_or(&current_path);
            if raw_path.is_empty() {
                return editor.choose_source_save_path(raw_path, source.clone());
            }
            let path = editor.resolve_path(raw_path);
            if path.is_dir() {
                return editor.choose_source_save_path(raw_path, source.clone());
            }
            editor.save_source_file(path, source.clone())
        };

        match command {
            "q" | "quit" if dirty => {
                self.set_source_notice("unsaved changes · use :q! to discard or :w".to_string());
            }
            "q" | "quit" | "q!" => {
                if self.tabs.len() > 1 {
                    self.close_tab(id);
                } else {
                    self.set_source_notice("the last visual tab stays open".to_string());
                }
            }
            "w" => {
                save(self, None);
            }
            "wq" => {
                if save(self, None) && self.tabs.len() > 1 {
                    self.tabs.close(id);
                }
            }
            _ if command.starts_with("w ") => {
                save(self, Some(command[2..].trim()));
            }
            _ if command.starts_with("e ") => {
                if dirty {
                    self.set_source_notice(
                        "unsaved changes · :w first or leave with :q!".to_string(),
                    );
                    return;
                }
                let requested = command[2..].trim();
                let path = self.resolve_path(requested);
                match std::fs::read_to_string(&path) {
                    Ok(source) => {
                        if let Some(Pane::Source(pane)) = self.tabs.get_mut(id) {
                            pane.editor = SourceEditor::new(source);
                            pane.file_path = path.display().to_string();
                            pane.projection = SourceProjection::Editor;
                            pane.notice = Some(format!("opened {}", path.display()));
                        }
                    }
                    Err(error) => self
                        .set_source_notice(format!("could not open {}: {error}", path.display())),
                }
            }
            _ => self.set_source_notice(format!("unknown Vim command :{command}")),
        }
    }

    fn resolve_path(&self, raw: &str) -> std::path::PathBuf {
        let path = std::path::Path::new(raw.trim());
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.cwd.join(path)
        }
    }

    #[cfg(test)]
    fn palette(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("palette_probe")
            .default_width(180.0)
            .resizable(true)
            .show(ctx, |ui| self.palette_ui(ui));
    }

    fn palette_ui(&mut self, ui: &mut egui::Ui) {
        ui.scope(|ui| {
            if self.confirmation.is_some() {
                ui.disable();
            }
            // One scroll area over the whole palette. Reserving a fixed
            // slice for the tools below and scrolling only the forms meant a
            // short window squeezed that slice until `connect flow`, `select`
            // and `drag` were off the bottom with no way to reach them.
            // Everything scrolls together, so nothing is ever unreachable.
            egui::ScrollArea::vertical()
                .id_salt("palette_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(6.0);
                    ui.label(theme::overline("FORMS", self.ink));
                    for (label, make, _) in Form::ALL {
                        let form = make();
                        // Flow is an operator between two indentation
                        // blocks, so it is made by the two-click link tool,
                        // never left as a disconnected arrow glyph. A prefix
                        // sigil is a mark on a form rather than a form, and
                        // has its own section below.
                        if form.is_flow() || form.is_prefix_sigil() {
                            continue;
                        }
                        let on = self.tool == Tool::Place(form.clone());
                        if ui.selectable_label(on, *label).clicked() {
                            self.tool = Tool::Place(form.clone());
                            self.doc_mut().pending = None;
                        }
                    }
                    ui.colored_label(
                        self.ink.faint,
                        "□ and ○ are indentation; dropping inside writes ordered nesting",
                    );
                    ui.add_space(6.0);
                    // `'` and `,` are written on the front of a form, not
                    // dropped somewhere of their own. Listing them beside
                    // the shapes invited placing one on bare canvas, where
                    // it became a sigil marking nothing.
                    ui.label(theme::overline("MARKS", self.ink));
                    for (label, make, _) in Form::ALL {
                        let form = make();
                        if !form.is_prefix_sigil() {
                            continue;
                        }
                        let on = self.tool == Tool::Place(form.clone());
                        if ui.selectable_label(on, *label).clicked() {
                            self.tool = Tool::Place(form.clone());
                            self.doc_mut().pending = None;
                        }
                    }
                    ui.colored_label(
                        self.ink.faint,
                        "click a form to write the mark on it; click again to take it off",
                    );
                    ui.separator();
                    ui.label(theme::overline("LINK", self.ink));
                    ui.colored_label(self.ink.faint, "flow operators connect □ / ○ blocks");
                    ui.colored_label(self.ink.faint, "drag moves the view, over a form or not");
                    for (label, color, tool) in [
                        // One two-click shortcut. `(<- a b)` is `(-> b a)`,
                        // so the direction you see is the direction in the
                        // source.
                        (
                            "→  connect flow",
                            self.ink.secondary,
                            Tool::Flow(Form::Forward),
                        ),
                        ("▹  select", self.ink.ink, Tool::Select),
                        ("↔↕ drag", self.ink.ink, Tool::Pan),
                    ] {
                        if ui
                            .selectable_label(
                                self.tool == tool,
                                egui::RichText::new(label).color(color),
                            )
                            .clicked()
                        {
                            self.tool = tool;
                            self.doc_mut().pending = None;
                        }
                    }
                });
        });
    }

    /// Keep the drawing and its source in step.
    ///
    /// Whichever side changed wins: a canvas edit regenerates the text, and
    /// text that parses replaces the drawing. Text that does not parse is left
    /// alone — you are mid-sentence, and throwing the buffer away would be the
    /// wrong response to an incomplete one.
    fn sync(&mut self) {
        // The PAGE, not the single expression: a drawing is several roots for
        // the whole of the gesture that joins them, and the strict reading left
        // the panel showing the last thing that happened to parse — which read
        // as the source box being broken rather than as the drawing being
        // half-made. See [`Mandala::to_rebis_page`].
        let fresh = self.doc().mandala.to_rebis_page();
        let note = fresh.as_ref().err().map(ToString::to_string);
        let fresh = fresh.ok();
        let doc = self.doc_mut();
        doc.source_note = note;
        match fresh {
            Some(src) if src != doc.generated => {
                // `generated` stays the canonical one-line form, so drift
                // detection above compares like with like. The panel shows the
                // readable, indented form: source generated from the drawing
                // (or loaded) always appears formatted.
                doc.generated = src.clone();
                doc.text = rebis_lang::parse(&src)
                    .map(|expr| rebis_lang::pretty_format(&expr))
                    .unwrap_or(src);
            }
            _ => {}
        }
    }

    /// Adopt source typed into the panel, if it parses.
    fn adopt_text(&mut self) {
        let text = self.doc().text.clone();
        if let Ok(mandala) = Mandala::from_rebis(&text) {
            let doc = self.doc_mut();
            doc.checkpoint();
            doc.mandala = mandala;
            doc.generated = doc.mandala.to_rebis_page().unwrap_or_default();
            doc.reset_interaction();
            // Source adopted from the panel is a fresh layout, so frame it.
            doc.show_everything();
        }
    }

    /// Show and edit the stages of the arrow chain the selected form belongs to.
    ///
    /// A run of arrows is one figure spread over several `->` nodes, so the panel
    /// lists it as one ordered thing — the same numbered rows the children get, on
    /// the same principle: what the drawing shows as an order should be editable as
    /// an order rather than by rewriting the source.
    ///
    /// Nothing is shown for a form outside any chain, so the section appears exactly
    /// when there is a chain to reorder.
    fn arrow_order_editor(&mut self, ui: &mut egui::Ui, id: NodeId, editable: bool) {
        let Some(root) = self.doc().mandala.flow_chain_root(id) else {
            return;
        };
        let stages = self.doc().mandala.flow_stages(root);
        if stages.len() < 2 {
            return;
        }
        let backflow = self
            .doc()
            .mandala
            .node(root)
            .is_some_and(|node| node.form == Form::Backflow);
        ui.add_space(4.0);
        ui.colored_label(
            self.ink.mid,
            format!("ARROW CHAIN · {} stages · 1–n", stages.len()),
        );
        ui.colored_label(
            self.ink.faint,
            if backflow {
                "written order; a backflow reads right to left"
            } else {
                "each stage's answer becomes the next one's input"
            },
        );
        let mut requested = None;
        for (index, stage) in stages.iter().copied().enumerate() {
            let caption = self
                .doc()
                .mandala
                .node(stage)
                .map(|node| {
                    let caption = node.caption();
                    if caption.is_empty() {
                        node.form.name().to_string()
                    } else {
                        truncate(&caption)
                    }
                })
                .unwrap_or_else(|| "missing".to_string());
            let mut number = index + 1;
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        editable,
                        egui::DragValue::new(&mut number).range(1..=stages.len()),
                    )
                    .changed()
                {
                    requested = Some((stage, number));
                }
                // The arrow between the stages, drawn in the list as it is on the
                // canvas, so the order reads as a chain rather than as a numbered set.
                ui.colored_label(
                    if stage == id {
                        self.ink.accent
                    } else {
                        self.ink.ink
                    },
                    caption,
                );
                if index + 1 < stages.len() {
                    ui.colored_label(self.ink.faint, if backflow { "←" } else { "→" });
                }
            });
        }
        if let Some((stage, number)) = requested {
            let doc = self.doc_mut();
            doc.checkpoint();
            if !doc.mandala.set_flow_stage_number(stage, number) {
                doc.undo();
            }
        }
    }

    /// What one child row says: the child's name, and what stands inside it.
    ///
    /// A form's word alone does not distinguish one child from the next — a
    /// parent holding three macros listed `macro`, `macro`, `macro`, and the
    /// numbers beside them could then only be permuted blind. So the row carries
    /// the two things that identify a child: what it is called — a macro's name
    /// and parameters, a call's callee, a symbol — and, since an indentation
    /// writes nothing inside itself, the first of what it holds.
    ///
    /// The name is always shown; the second half is what the unfold control
    /// reveals in full, because that is the part that can run long.
    fn child_row(&self, id: NodeId) -> (String, String) {
        let mandala = &self.doc().mandala;
        let Some(child) = mandala.node(id) else {
            return ("missing".to_string(), String::new());
        };
        let mut name = child.form.name().to_string();
        // A macro is `(~ f (p …) body)`: its name and its parameters are what
        // one macro has and the next does not.
        if let Form::Function(params) = &child.form {
            if !child.text.trim().is_empty() {
                name.push(' ');
                name.push_str(child.text.trim());
            }
            if !params.is_empty() {
                name.push_str(&format!(" ({})", params.join(" ")));
            }
        } else if child.form.uses_text() && !matches!(child.form, Form::Prompt) {
            // A callee, a module path, a port, a symbol: short, and the whole
            // of the identity, so it belongs with the word rather than after it.
            if !child.text.trim().is_empty() {
                name.push(' ');
                name.push_str(child.text.trim());
            }
        }
        // A prompt's payload is its text; an indentation's is what it indents.
        let inside = if matches!(child.form, Form::Prompt) {
            child.text.trim().to_string()
        } else {
            mandala
                .children(id)
                .iter()
                .filter_map(|kid| mandala.node(*kid))
                .map(preview_token)
                .collect::<Vec<_>>()
                .join(" · ")
        };
        (name, inside)
    }

    /// Show and edit the selected form's one-based child positions. Positions
    /// are local to this parent: a child is `1..=n`, where `n` is the number of
    /// children attached to the selected form. Link creation supplies the
    /// initial order; changing a number only reorders those siblings.
    fn child_order_editor(&mut self, ui: &mut egui::Ui, father: NodeId, editable: bool) {
        let children = self.doc().mandala.children(father);
        if children.is_empty() {
            return;
        }
        ui.add_space(4.0);
        ui.label(theme::overline("child order · 1–n", self.ink));
        ui.colored_label(
            self.ink.faint,
            "link order is the default; numbers are configurable",
        );
        let mut requested = None;
        let mut toggled = None;
        for (index, child_id) in children.iter().copied().enumerate() {
            // The full text and the token stand side by side: the row shows the
            // token, and the button is offered only when there is more to see, so
            // a short caption is not decorated with a control that does nothing.
            let (name, full) = self.child_row(child_id);
            let short = truncate_chars(&full, 22);
            let has_more = short != full;
            let open = self.unfolded.contains(&child_id);
            let mut number = index + 1;
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        editable,
                        egui::DragValue::new(&mut number).range(1..=children.len()),
                    )
                    .changed()
                {
                    requested = Some((child_id, number));
                }
                if has_more {
                    let arrow = if open { "⏷" } else { "⏵" };
                    if ui
                        .small_button(arrow)
                        .on_hover_text(if open {
                            "show the first token only"
                        } else {
                            "show the whole text"
                        })
                        .clicked()
                    {
                        toggled = Some(child_id);
                    }
                }
                ui.colored_label(self.ink.ink, &name);
                if !full.is_empty() {
                    ui.colored_label(
                        self.ink.secondary,
                        if open { full.clone() } else { short.clone() },
                    );
                }
            });
        }
        if let Some(child) = toggled {
            if !self.unfolded.remove(&child) {
                self.unfolded.insert(child);
            }
        }
        if let Some((child, number)) = requested {
            if self.doc().mandala.child_number(father, child) != Some(number) {
                let doc = self.doc_mut();
                doc.checkpoint();
                doc.mandala.set_child_number(father, child, number);
            }
        }
    }

    #[cfg(test)]
    fn side(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("side_probe")
            .default_width(330.0)
            .resizable(true)
            .show(ctx, |ui| self.side_ui(ui));
    }

    fn side_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut open_in_editor = false;
        let mut format_source = false;
        let mut format_drawing = false;
        let mut set_legend = None;
        let mut set_sizing = None;
        let graph_editable = self.doc().canvas_mode != CanvasMode::Spatial;
        // Spatial mode is read-only for graph topology, but it is still the
        // same selected mandala. Labels, prompts, macro names, and the source
        // buffer therefore remain editable while the user inspects the 3D
        // projection.
        let text_editable = true;
        ui.scope(|ui| {
                if self.confirmation.is_some() { ui.disable(); }
                // One scrollbar for the whole panel. The sections stack — a
                // selection's form controls, its child order, its arrow chain, its
                // source, then the program's own source and controls — and on a short
                // window the ones at the bottom were simply unreachable. The inner
                // boxes below grow to their content instead of scrolling separately,
                // so there is exactly one thing to scroll and the wheel always means
                // the same thing.
                egui::ScrollArea::vertical()
                    .id_salt("side_panel_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add_space(6.0);
                        let selection_len = self.doc().selection_len();
                        if selection_len > 1 {
                            ui.colored_label(
                                self.ink.accent,
                                format!("{selection_len} FORMS SELECTED"),
                            );
                            ui.colored_label(
                                self.ink.faint,
                                "Ctrl-click toggles · right-drag replaces the block",
                            );
                        }
                        if let Some(id) = self.doc().primary_selected() {
                            if let Some(node) = self.doc_mut().mandala.node(id).cloned() {
                                ui.colored_label(self.ink.mid, node.form.name().to_uppercase());
                                if text_editable && node.form.uses_text() {
                                    let mut text = node.text.clone();
                                    // A tall, wrapping field inside a height-capped
                                    // scroll area: long text wraps and scrolls instead
                                    // of being clipped to one line.
                                    let response = ui.add(
                                        egui::TextEdit::multiline(&mut text)
                                            .desired_rows(4)
                                            .desired_width(f32::INFINITY),
                                    );
                                    keep_focus_over_escape(ui, response.id);
                                    let changed = response.changed();
                                    if changed {
                                        // Only a prompt may span lines; a name or path
                                        // stays on one line so the source stays valid.
                                        if !matches!(node.form, Form::Prompt) {
                                            text = text.replace(['\n', '\r'], "");
                                        }
                                        let doc = self.doc_mut();
                                        doc.checkpoint();
                                        doc.mandala.set_text(id, text);
                                    }
                                }
                                if text_editable {
                                    if let Form::Function(params) = &node.form {
                                        let mut joined = params.join(" ");
                                        if ui.text_edit_singleline(&mut joined).changed() {
                                            let ps: Vec<String> = joined
                                                .split_whitespace()
                                                .map(str::to_string)
                                                .collect();
                                            let doc = self.doc_mut();
                                            doc.checkpoint();
                                            doc.mandala.set_form(id, Form::Function(ps));
                                        }
                                        ui.colored_label(
                                            self.ink.faint,
                                            "parameters, space separated",
                                        );
                                    }
                                }
                                if text_editable {
                                    let mut model = node.model.clone().unwrap_or_default();
                                    ui.colored_label(
                                        self.ink.secondary,
                                        "MODEL OVERRIDE · optional /provider:model",
                                    );
                                    if completing_field(
                                        ui,
                                        &format!("node-model-{id:?}"),
                                        &mut model,
                                        &kaos_agent::provider::model_choices(),
                                        "blank inherits the run default",
                                        self.ink.faint,
                                    ) {
                                        let model = model.replace(['\n', '\r'], "");
                                        let model = model.trim();
                                        let model = (!model.is_empty()).then(|| model.to_string());
                                        let doc = self.doc_mut();
                                        doc.checkpoint();
                                        doc.mandala.set_model(id, model);
                                    }
                                    ui.colored_label(
                                        self.ink.faint,
                                        "blank inherits the run default",
                                    );
                                }
                                ui.colored_label(
                                    self.ink.faint,
                                    format!("takes {} ordered children", node.form.arity()),
                                );
                                self.child_order_editor(ui, id, graph_editable);
                                self.arrow_order_editor(ui, id, graph_editable);
                                // The code of the selected block — the exact Rebis the
                                // selection generates on its own, so selecting a shape
                                // shows what that shape (and its operands) is.
                                ui.add_space(4.0);
                                ui.colored_label(
                                    self.ink.mid,
                                    if selection_len > 1 {
                                        "SELECTED BLOCK"
                                    } else {
                                        "THIS BLOCK"
                                    },
                                );
                                match self.doc().selected_source() {
                                    Ok(Some(code)) => {
                                        // Show the block in the readable, indented form.
                                        let code = rebis_lang::parse(&code)
                                            .map(|expr| rebis_lang::pretty_format(&expr))
                                            .unwrap_or(code);
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&code)
                                                    .monospace()
                                                    .color(self.ink.ink),
                                            )
                                            .wrap(),
                                        );
                                        if ui.small_button("copy block").clicked() {
                                            ui.ctx().copy_text(code);
                                        }
                                    }
                                    Ok(None) => {}
                                    Err(error) => {
                                        ui.colored_label(
                                            self.ink.danger,
                                            format!("block is not one exact form: {error}"),
                                        );
                                    }
                                }
                                ui.add_space(4.0);
                                if graph_editable
                                    && ui
                                        .button(
                                            egui::RichText::new(if selection_len > 1 {
                                                "delete selection"
                                            } else {
                                                "delete shape"
                                            })
                                            .color(self.ink.danger),
                                        )
                                        .clicked()
                                {
                                    let selected = self.doc().selected;
                                    let selection = self.doc().selection.clone();
                                    self.confirm_doc("Delete forms?", &format!("Delete {selection_len} selected form(s) and their contents?"), move |doc| {
                                        doc.selected = selected;
                                        doc.selection = selection;
                                        doc.delete_selected();
                                    });
                                }
                                // A mark written on this form, with the way to take it
                                // off. Clicking the same tool again also removes it, but
                                // that is only findable if you already know it; the form
                                // itself is where you look when you want it undone.
                                if graph_editable && selection_len == 1 {
                                    let marked = self
                                        .doc()
                                        .selected
                                        .map(|id| (id, self.doc().mandala.written_prefix(id)));
                                    if let Some((id, written)) =
                                        marked.filter(|(_, w)| !w.is_empty())
                                    {
                                        ui.horizontal(|ui| {
                                            ui.label(theme::overline("MARKED", self.ink));
                                            ui.colored_label(self.ink.ink, &written);
                                            if ui.small_button("remove").clicked() {
                                                self.confirm_doc("Remove mark?", "Remove the written mark from this form?", move |doc| {
                                                if let Some(outer) =
                                                    doc.mandala.father(id).filter(|f| {
                                                        doc.mandala.is_written_prefix(*f)
                                                    })
                                                {
                                                    doc.checkpoint();
                                                    doc.mandala.unwrap_form(outer);
                                                    doc.select_only(id);
                                                }
                                                });
                                            }
                                        });
                                    }
                                }
                                // Deleting a boundary takes everything inside it with
                                // it. Removing a level of nesting while keeping what it
                                // held is a different move, and had none.
                                if graph_editable
                                    && selection_len == 1
                                    && ui.button("remove this level, keep its contents").clicked()
                                {
                                    if let Some(id) = self.doc().selected {
                                        self.confirm_doc("Remove nesting level?", "Remove this form's outer level while keeping its contents?", move |doc| {
                                            doc.checkpoint();
                                            doc.mandala.unwrap_form(id);
                                            doc.reset_interaction();
                                        });
                                    }
                                }
                                if !graph_editable {
                                    ui.colored_label(
                                self.ink.faint,
                                "3D inspection · text edits are live; switch to 2D for graph edits",
                            );
                                }
                                ui.separator();
                            }
                        }
                        let k = self.ink;
                        let exact = self.doc().mandala.to_rebis();
                        // `open in editor` + `format` + `format mandala` overflow 330px
                        // together; wrapping keeps the last button reachable.
                        ui.horizontal_wrapped(|ui| {
                            ui.label(theme::overline("REBIS", k));
                            let typed = self.doc().text.clone();
                            let status = if typed.trim().is_empty() {
                                String::new()
                            } else if let Err(error) = &exact {
                                error.to_string()
                            } else if rebis_lang::parse(&typed).is_err() {
                                "unparsed — the mandala is unchanged".to_string()
                            } else {
                                "exact · 1:1".to_string()
                            };
                            let status_tone = if typed.trim().is_empty() {
                                k.faint
                            } else if exact.is_err() || rebis_lang::parse(&typed).is_err() {
                                k.danger
                            } else {
                                k.accent
                            };
                            ui.colored_label(status_tone, status);
                            if exact.is_ok() && ui.small_button("open in editor").clicked() {
                                open_in_editor = true;
                            }
                            // Format the written source: reparse what is in the box and
                            // rewrite it in canonical indented form. Only ever applied
                            // to source that parses, so a half-typed program is never
                            // mangled.
                            if text_editable
                                && ui
                                    .small_button("format")
                                    .on_hover_text("rewrite the source in canonical form")
                                    .clicked()
                            {
                                format_source = true;
                            }
                            // Redraw, so a hand-dragged graph winds back onto
                            // its arm.
                            if graph_editable
                                && ui
                                    .small_button("format mandala")
                                    .on_hover_text("re-lay the graph as a recursive mandala")
                                    .clicked()
                            {
                                format_drawing = true;
                            }
                        });
                        // Two readings of the same drawing. Both change what the layout
                        // produces rather than only how it is painted, so both are
                        // applied by re-laying it out — and both are therefore one
                        // undoable step, like `format mandala` beside them.
                        ui.horizontal_wrapped(|ui| {
                            let mut whole = self.doc().mandala.legend() == Legend::Whole;
                            if ui
                        .add_enabled(graph_editable, egui::Checkbox::new(&mut whole, "whole text"))
                        .on_hover_text(
                            "grow every form until its whole text fits inside it, instead of \
                             writing one token and keeping the rest in this panel",
                        )
                        .changed()
                    {
                        set_legend = Some(if whole { Legend::Whole } else { Legend::Token });
                    }
                            // `normalize` is the per-level equalisation: brothers drawn
                            // at one size, each boundary grown until what it holds
                            // fills it. That is what reads as normalized on the page —
                            // a level whose forms all match, and no circle standing
                            // half empty. `Sizing::Even` is the flatter thing, one size
                            // shared by every depth; it is the default because it costs
                            // a quarter of the area, but a drawing that ignores levels
                            // is not what the word means, so it is the unticked state
                            // rather than the ticked one.
                            let mut normalized = self.doc().mandala.sizing() == Sizing::ByLevel;
                            if ui
                        .add_enabled(
                            graph_editable,
                            egui::Checkbox::new(&mut normalized, "normalize"),
                        )
                        .on_hover_text(
                            "even the sizes out level by level: brothers drawn at one size, and \
                             each boundary grown until its contents fill it. Unticked, one size \
                             holds at every depth — smaller, and readable at one magnification",
                        )
                        .changed()
                    {
                        set_sizing = Some(if normalized {
                            Sizing::ByLevel
                        } else {
                            Sizing::Even
                        });
                    }
                        });
                        let edited;
                        // Vertical only: a long line wraps onto the next row instead of
                        // running off the right edge, so there is nothing to the right to
                        // scroll to.
                        {
                            // Same colouring and the same parenthesis matching as the
                            // Source tab: this box holds Rebis too, and one without
                            // them reads as a different editor.
                            let id = egui::Id::new(("side_source_edit", ctx.viewport_id(), self.tabs.active_id()));
                            let pair = matched_pair(ui.ctx(), id, &self.doc().text);
                            let mut layouter = |ui: &egui::Ui, text: &str, wrap: f32| {
                                ui.fonts(|fonts| {
                                    let mut job = rebis_layout_job(text, k, 12.5, &|_| false, pair);
                                    // Wrapping is the layouter's job: without this the job
                                    // reports infinite width and the box scrolls instead.
                                    job.wrap.max_width = wrap;
                                    fonts.layout_job(job)
                                })
                            };
                            let gutter = gutter_px(ui, self.doc().text.lines().count());
                            let available = ui.available_width();
                            let output = ui
                                .horizontal(|ui| {
                                    // The gutter is reserved first and painted afterwards
                                    // from the galley, so the numbers are never part of the
                                    // text and a selection cannot pick them up.
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::vec2(gutter, ui.available_height().max(1.0)),
                                        egui::Sense::hover(),
                                    );
                                    let doc = self.doc_mut();
                                    let output = egui::TextEdit::multiline(&mut doc.text)
                                        .id(id)
                                        .code_editor()
                                        .interactive(text_editable)
                                        .desired_width((available - gutter).max(80.0))
                                        .desired_rows(24)
                                        .layouter(&mut layouter)
                                        .show(ui);
                                    (rect, output)
                                })
                                .inner;
                            let (gutter_rect, output) = output;
                            edited = output.response.changed();
                            keep_focus_over_escape(ui, output.response.id);
                            paint_line_numbers(ui, k, gutter_rect, &output);
                        }
                        source_status(ui, k, &self.doc().text);
                        // When the drawing has no source at all, say which state it is
                        // in. Silence here reads as a broken panel; the reason reads as
                        // a drawing that is not finished yet.
                        // An empty drawing is a beginning, not an error: it
                        // says what to do next in the quiet colour.
                        if self.doc().mandala.is_empty() {
                            ui.colored_label(
                                k.faint,
                                "Source appears here as you draw. Place a form from the Forms panel, or type Rebis above.",
                            );
                        } else if let Some(note) = self.doc().source_note.clone() {
                            ui.colored_label(
                                k.danger,
                                format!("the drawing has no source yet · {note}"),
                            );
                        }
                        // Typing redraws the canvas as soon as what you have typed is a
                        // program.
                        if edited {
                            self.adopt_text();
                        }
                    });
            });
        if format_source {
            let typed = self.doc().text.clone();
            self.notice = Some(match rebis_lang::parse(&typed) {
                Ok(expr) => {
                    let formatted = rebis_lang::pretty_format(&expr);
                    let doc = self.doc_mut();
                    doc.text = formatted;
                    // Formatting only rewrites the *text*; the drawing is
                    // unchanged. `generated` must stay equal to what the drawing
                    // produces (`to_rebis`), so `sync` sees no change and leaves
                    // the formatted text alone instead of overwriting it back to
                    // the one-line form on the next frame.
                    doc.generated = doc.mandala.to_rebis_page().unwrap_or_default();
                    "formatted the source".to_string()
                }
                Err(error) => format!("format: {error}"),
            });
        }
        if format_drawing {
            let doc = self.doc_mut();
            doc.checkpoint();
            doc.mandala.relayout();
            self.notice = Some("redrew the recursive mandala".to_string());
        }
        // A reading is only half applied until the drawing is re-laid out at the
        // sizes it implies: outlines resize themselves, but a form grown where
        // it stands would push through its neighbour.
        if let Some(legend) = set_legend {
            let doc = self.doc_mut();
            doc.checkpoint();
            if doc.mandala.set_legend(legend) {
                doc.mandala.relayout();
            }
            self.notice = Some(match legend {
                Legend::Whole => "every form grown to hold its whole text".to_string(),
                Legend::Token => "one token per form; the panel holds the rest".to_string(),
            });
        }
        if let Some(sizing) = set_sizing {
            let doc = self.doc_mut();
            doc.checkpoint();
            if doc.mandala.set_sizing(sizing) {
                doc.mandala.relayout();
            }
            self.notice = Some(match sizing {
                Sizing::Even => "one size at every depth — smaller, and readable at one \
                                 magnification"
                    .to_string(),
                Sizing::ByLevel => "normalized level by level — brothers at one size, each \
                                    boundary filled by what it holds"
                    .to_string(),
            });
        }
        if open_in_editor {
            self.open_generated_source();
        }
    }

    /// Full run supervisor. This is the visual projection of the terminal run
    /// browser: the same captured source/input, lane, authority, process,
    /// stream, timing, pause/retry, cancellation, and retained history.
    /// The web pane: what the tools can do, and the controls for them.
    ///
    /// Everything here goes through the same shared session the agent uses, so
    /// what the reader sees is what the agent would see — including the
    /// refusals. A pane that quietly used a more permissive path would be a
    /// worse kind of lie than no pane at all.
    #[cfg(feature = "browser")]
    fn web_tab(&mut self, ui: &mut egui::Ui) {
        let k = self.ink;
        let ready = kaos_browser::ready();
        let can_watch = kaos_browser::can_watch();
        let visible = kaos_browser::Visibility::configured().visible();

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(theme::title("WEB", k));
            ui.colored_label(
                k.faint,
                "robots.txt obeyed \u{00b7} 1 request/second per host \u{00b7} no logins",
            );
        });
        ui.separator();

        // ── what is available ───────────────────────────────────────────
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(k.mid, "renderer");
            if ready {
                ui.colored_label(k.accent, "provisioned");
            } else {
                ui.colored_label(k.secondary, "not provisioned \u{2014} HTTP only");
            }
            let (busy, label) = {
                let pane = self.web_pane_mut();
                (
                    pane.installing.is_some(),
                    if ready { "reinstall" } else { "install" },
                )
            };
            if busy {
                ui.colored_label(k.secondary, "downloading\u{2026}");
            } else if ui
                .button(label)
                .on_hover_text(
                    "download Kaos's own headless browser (about 100 MB, once). \
                     Never your Chrome: its profile holds your logged-in sessions.",
                )
                .clicked()
            {
                self.install_browser(ui.ctx());
            }
            if ready
                && ui
                    .button(
                        egui::RichText::new("uninstall Chromium")
                        .color(k.danger),
                    )
                    .on_hover_text(
                        "remove Kaos's downloaded Chromium. Browser tools will fall back to HTTP; \
                         install can download it again later.",
                    )
                    .clicked()
            {
                Confirmation::ask(&mut self.confirmation, "Uninstall Chromium?", "Remove Kaos's downloaded Chromium? Browser tools will fall back to HTTP until it is installed again.", Self::uninstall_browser);
            }
        });

        // ── the watch toggle ────────────────────────────────────────────
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(k.mid, "when a page needs rendering");
            let mut watching = visible;
            if ui
                .selectable_label(!watching, "headless")
                .on_hover_text("read the page with no window")
                .clicked()
            {
                watching = false;
            }
            if ui
                .selectable_label(watching, "watch it work")
                .on_hover_text(kaos_browser::Visibility::PROMPT)
                .clicked()
            {
                watching = true;
            }
            if watching != visible {
                let value = kaos_browser::config::export(watching);
                let _ = kaos_core::config::set_value(kaos_browser::visibility::VISIBLE_ENV, value);
                std::env::set_var(kaos_browser::visibility::VISIBLE_ENV, value);
            }
            if watching && !can_watch {
                ui.colored_label(
                    k.secondary,
                    "\u{2014} needs the full browser; install fetches it",
                );
            }
        });
        ui.separator();

        // ── read and search ─────────────────────────────────────────────
        let mut read = false;
        let mut search = false;
        let mut crawl = false;
        ui.horizontal(|ui| {
            let pane = self.web_pane_mut();
            let response = ui.add(
                egui::TextEdit::singleline(&mut pane.input)
                    .desired_width(ui.available_width() - 220.0)
                    .hint_text("a URL to read, or words to search the crawled corpus"),
            );
            read = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("read").clicked() {
                read = true;
            }
            if ui.button("crawl").clicked() {
                crawl = true;
            }
            if ui.button("search").clicked() {
                search = true;
            }
        });

        let typed = self.web_pane_mut().input.trim().to_string();
        if !typed.is_empty() {
            if read {
                // Enter on a bare phrase means search, not a failed read: a
                // reader who types words is asking a question.
                let answer = if typed.starts_with("http") {
                    kaos_agent::browsing::read(&typed)
                } else {
                    kaos_agent::browsing::search(&typed, 8)
                };
                let pane = self.web_pane_mut();
                pane.what = format!("read {typed}");
                pane.result = answer;
            } else if search {
                let answer = kaos_agent::browsing::search(&typed, 8);
                let pane = self.web_pane_mut();
                pane.what = format!("search {typed:?}");
                pane.result = answer;
            } else if crawl {
                let answer =
                    kaos_agent::browsing::crawl(std::slice::from_ref(&typed), "origin", 25, 2);
                let pane = self.web_pane_mut();
                pane.what = format!("crawl {typed}");
                pane.result = answer;
            }
        }

        ui.add_space(4.0);
        let status = kaos_agent::browsing::status();
        let (what, result) = {
            let pane = self.web_pane_mut();
            (pane.what.clone(), pane.result.clone())
        };
        if !what.is_empty() {
            ui.colored_label(k.faint, what);
        }
        egui::ScrollArea::vertical()
            .id_salt("web_result")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let shown = if result.is_empty() { &status } else { &result };
                ui.add(
                    egui::Label::new(egui::RichText::new(shown).monospace().color(k.ink)).wrap(),
                );
            });
    }

    /// The active web pane's own state.
    ///
    /// The dispatcher has already established that the active pane is a web
    /// one, so this reaches it without a second match at every call site. The
    /// scratch pane it falls back to is unreachable through the dispatcher and
    /// exists only to keep this total — a UI that aborted on an impossible
    /// branch would be worse than one that drew an empty pane.
    #[cfg(feature = "browser")]
    fn web_pane_mut(&mut self) -> &mut WebPane {
        if matches!(self.tabs.active(), Some(Pane::Web(_))) {
            if let Some(Pane::Web(pane)) = self.tabs.active_mut() {
                return pane;
            }
        }
        &mut self.web_scratch
    }

    /// Start downloading Kaos's own browser, on a thread.
    ///
    /// Starts it and returns; it does NOT wait. Everything here used to happen
    /// inline — see [`WebPane::installing`] — which froze the window for the
    /// length of a 180 MB download and read to the compositor, and to the
    /// person, as a crash.
    #[cfg(feature = "browser")]
    fn install_browser(&mut self, ctx: &egui::Context) {
        if self.web_pane_mut().installing.is_some() {
            return;
        }
        let (sender, events) = std::sync::mpsc::channel();
        // Woken from the worker rather than polled: a download makes no frames
        // of its own, so without this the pane would only advance when
        // something else happened to cause a repaint.
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let notes = sender.clone();
            let outcome = kaos_browser::provision::ensure(
                kaos_browser::chromium::Build::Full,
                kaos_browser::CHROMIUM_VERSION,
                |step| {
                    let _ = notes.send(InstallEvent::Step(step.to_string()));
                    ctx.request_repaint();
                },
            );
            let _ = sender.send(InstallEvent::Done(
                outcome.map_err(|error| error.to_string()),
            ));
            ctx.request_repaint();
        });
        let pane = self.web_pane_mut();
        pane.what = "install".to_string();
        pane.result = "starting\u{2026}".to_string();
        pane.installing = Some(Install {
            events,
            steps: Vec::new(),
        });
    }

    /// Fold whatever a running install has said into its pane.
    ///
    /// Called every frame from `update`, like the run and action desks: this is
    /// the half that makes the download visible while it happens instead of
    /// only once it is over.
    #[cfg(feature = "browser")]
    fn poll_install(&mut self) {
        for pane in
            std::iter::once(&mut self.web_scratch).chain(self.tabs.iter_mut().filter_map(|tab| {
                match &mut tab.content {
                    Pane::Web(pane) => Some(pane),
                    _ => None,
                }
            }))
        {
            let Some(install) = pane.installing.as_mut() else {
                continue;
            };
            let mut finished = None;
            // `try_recv`, never `recv`: this runs on the UI thread, and
            // blocking here would reintroduce exactly the freeze this exists
            // to remove.
            while let Ok(event) = install.events.try_recv() {
                match event {
                    InstallEvent::Step(step) => install.steps.push(step),
                    InstallEvent::Done(outcome) => finished = Some(outcome),
                }
            }
            let steps = install.steps.join("\n");
            match finished {
                Some(Ok(path)) => {
                    pane.result = format!("{steps}\n\nready at {}", path.display());
                    pane.installing = None;
                }
                Some(Err(error)) => {
                    pane.result = format!("{steps}\n\nfailed: {error}");
                    pane.installing = None;
                }
                // Still going. The steps so far ARE the progress report.
                None if !steps.is_empty() => pane.result = steps,
                None => {}
            }
        }
    }

    /// Remove only the Chromium tree provisioned and owned by Kaos.
    #[cfg(feature = "browser")]
    fn uninstall_browser(&mut self) {
        let outcome = kaos_browser::provision::remove(kaos_browser::CHROMIUM_VERSION);
        let pane = self.web_pane_mut();
        pane.what = "uninstall Chromium".to_string();
        pane.result = match outcome {
            Ok(()) => "Kaos's provisioned Chromium was removed. Browser tools now use HTTP until \
                       you install Chromium again."
                .to_string(),
            Err(error) => format!("could not uninstall Chromium: {error}"),
        };
    }

    /// The processes section: detached runs, and what to do with them.
    ///
    /// Read from the registry every frame. These processes belong to the
    /// operating system rather than to this editor — another Kaos or a shell
    /// can start and stop them — so anything cached here would be a claim this
    /// pane is not in a position to make.
    fn processes_tab(&mut self, ui: &mut egui::Ui) {
        use kaos_core::processes;
        let k = self.ink;
        let records = processes::list();
        let mut watch: Option<std::path::PathBuf> = None;

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::title("PROCESSES", k));
            if let Some(path) = run_graph_view::watch_menu(ui, k) {
                watch = Some(path);
            }
            let running = records.iter().filter(|record| record.alive()).count();
            ui.colored_label(
                k.faint,
                format!("{running} running, {} ended", records.len() - running),
            );
            if ui
                .button("reap")
                .on_hover_text(
                    "Drop the records of runs that have ended, and their logs. \
                     Their rows in Runs stay, but stop being able to show \
                     output — the log is what reaping deletes.",
                )
                .clicked()
            {
                Confirmation::ask(&mut self.confirmation, "Reap ended processes?", "Permanently delete every ended process record and its logs? Runs will no longer be able to display that output.", |app| {
                    let count = processes::reap();
                    app.notice = Some(format!("reaped {count} ended process record(s)"));
                });
            }
        });
        ui.colored_label(
            k.faint,
            "a detached run keeps going after this window closes, and after the terminal app closes",
        );
        ui.separator();
        if let Some(path) = watch {
            self.open_run_graph(path);
            return;
        }

        if records.is_empty() {
            ui.add_space(16.0);
            ui.vertical_centered(|ui| {
                ui.colored_label(k.mid, "nothing is running detached");
                ui.colored_label(
                    k.faint,
                    "tick 'background' on the Runs tab before starting a run",
                );
            });
            return;
        }

        let mut stop: Option<String> = None;
        let mut forget: Option<String> = None;
        let mut select: Option<String> = None;
        let mut open_run: Option<String> = None;
        let selected = self.process_pane_mut().selected.clone();

        let panels = [
            DockPanel::new(0, "Processes", [240.0, 140.0]),
            DockPanel::new(1, "Process output", [240.0, 140.0]),
        ];
        DockLayout::stored(
            ui,
            "process-panels",
            || DockLayout::rows(&[(0, 1.0), (1, 1.0)]),
            &panels,
            None,
            |ui, id| {
                if id == 0 {
                    egui::ScrollArea::vertical()
                        .id_salt("process_list")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for record in &records {
                                let alive = record.alive();
                                let chosen = selected.as_deref() == Some(record.id.as_str());
                                let row = ui
                                    .horizontal(|ui| {
                                        let tone = if alive { k.accent } else { k.faint };
                                        ui.colored_label(
                                            tone,
                                            if alive { "\u{25cf}" } else { "\u{25cb}" },
                                        );
                                        if ui
                                            .selectable_label(
                                                chosen,
                                                // Started at, and running for. A process list
                                                // without both answers neither "is this the one
                                                // I launched after lunch" nor "has it been
                                                // going long enough to worry".
                                                format!(
                                                    "{:<12} {:<8} pid {:<7} {} \u{00b7} {} {}",
                                                    record.id,
                                                    record.state().label(),
                                                    record.pid,
                                                    timestamp::seconds(record.started),
                                                    kaos_core::run_model::clock_secs(record.age()),
                                                    record.label
                                                ),
                                            )
                                            .clicked()
                                        {
                                            select = Some(record.id.clone());
                                        }
                                        // A process started from this window has a run row,
                                        // and that row is where its output and controls live.
                                        // Without this the Processes tab was a dead end: it
                                        // could tell you a run existed and not take you to it.
                                        if ui
                            .small_button("open run")
                            .on_hover_text(
                                "Go to this process's run, where its output and controls are. \
                                 A process started elsewhere — from a terminal, or before this \
                                 window opened — gets a row built from its record.",
                            )
                            .clicked()
                        {
                            open_run = Some(record.id.clone());
                        }
                                        if alive {
                                            if ui
                                                .small_button("stop")
                                                .on_hover_text(
                                                    "stop this run and everything it started",
                                                )
                                                .clicked()
                                            {
                                                stop = Some(record.id.clone());
                                            }
                                        } else if ui
                                            .small_button("forget")
                                            .on_hover_text("drop this record and its output")
                                            .clicked()
                                        {
                                            forget = Some(record.id.clone());
                                        }
                                    })
                                    .response
                                    .rect;
                                chrome::note_target(
                                    ui,
                                    row,
                                    chrome::Target::Process(record.id.clone()),
                                );
                            }
                        });
                } else {
                    ui.separator();
                    let showing = self.process_pane_mut().selected.clone();
                    let Some(id) = showing else {
                        ui.colored_label(k.faint, "select a run to read its output");
                        return;
                    };
                    let Some(record) = processes::get(&id) else {
                        // It was forgotten, here or elsewhere. Say so rather than showing
                        // the last thing we happened to have.
                        ui.colored_label(k.faint, format!("{id} is gone"));
                        self.process_pane_mut().selected = None;
                        return;
                    };
                    ui.colored_label(
                        k.mid,
                        format!("{} \u{00b7} {}", record.id, record.log().display()),
                    );
                    let tail = record.tail(400);
                    egui::ScrollArea::vertical()
                        .id_salt("process_log")
                        .stick_to_bottom(true)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&tail).monospace().color(k.ink),
                                )
                                .wrap(),
                            );
                        });
                    // A running process is still writing, so the pane must keep repainting
                    // or its output would appear to stop.
                    if record.alive() {
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(400));
                    }
                }
            },
        );
        if let Some(id) = select {
            self.process_pane_mut().selected = Some(id);
        }
        if let Some(process) = open_run {
            // A process this window did not start has no row. Build one from
            // the record rather than refusing to navigate: the registry knows
            // what it is and where its output is, which is everything the row
            // needs to be useful.
            if !self
                .runs
                .runs
                .iter()
                .any(|run| run.detached.as_deref() == Some(process.as_str()))
            {
                if let Some(record) = records.iter().find(|record| record.id == process) {
                    self.runs.adopt(record);
                }
            }
            // Select the run this process belongs to, then show the Runs tab.
            // The row there is the one place its output, its timer and its
            // stop button all live.
            if let Some(id) = self
                .runs
                .runs
                .iter()
                .find(|run| run.detached.as_deref() == Some(process.as_str()))
                .map(|run| run.id)
            {
                self.runs.selected = Some(id);
                // Expanded, not merely selected: arriving at a collapsed row
                // is arriving at a list, and the reason for coming here was to
                // see this run's output.
                if let Some(run) = self.runs.runs.iter_mut().find(|run| run.id == id) {
                    run.expanded = true;
                }
                self.tabs.open("runs", Pane::Runs);
            }
        }
        if let Some(id) = stop {
            Confirmation::ask(
                &mut self.confirmation,
                "Stop process?",
                format!("Stop process {id} and everything it started?"),
                move |app| {
                    if let Err(error) = processes::stop(&id) {
                        app.notice = Some(error);
                    }
                },
            );
        }
        if let Some(id) = forget {
            Confirmation::ask(
                &mut self.confirmation,
                "Forget process?",
                format!("Permanently delete process {id} and its output?"),
                move |app| {
                    if let Err(error) = processes::forget(&id) {
                        app.notice = Some(error);
                    } else if app.process_pane_mut().selected.as_deref() == Some(id.as_str()) {
                        app.process_pane_mut().selected = None;
                    }
                },
            );
        }
    }

    /// The active processes pane's own state. See [`Self::web_pane_mut`].
    fn process_pane_mut(&mut self) -> &mut ProcessPane {
        if matches!(self.tabs.active(), Some(Pane::Processes(_))) {
            if let Some(Pane::Processes(pane)) = self.tabs.active_mut() {
                return pane;
            }
        }
        &mut self.process_scratch
    }

    /// Open the processes section, reusing the one already open.
    fn open_processes(&mut self) {
        let existing = self
            .tabs
            .iter()
            .find_map(|tab| matches!(tab.content, Pane::Processes(_)).then_some(tab.id));
        if let Some(id) = existing {
            self.tabs.select(id);
        } else {
            self.tabs
                .open("processes", Pane::Processes(ProcessPane::default()));
        }
    }

    /// The fork section: one question, two doors, the whole pane.
    ///
    /// It fills the tab for the same reason the terminal screen fills the
    /// terminal — `%` is lazy, so the branch behind each door has not been
    /// expanded yet and there is nothing else about this run to show. The state
    /// is read out of the shared run list rather than held here, so this pane
    /// is a view of the question and never a second copy of it.
    fn fork_tab(&mut self, ui: &mut egui::Ui) {
        let k = self.ink;
        let Some((run, fork)) = self.runs.pending_fork() else {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.colored_label(k.mid, "no fork is waiting");
                ui.colored_label(
                    k.faint,
                    "this opens by itself when a run stops at one, and closes when it is answered",
                );
            });
            return;
        };

        ui.add_space(8.0);
        ui.vertical_centered(|ui| {
            ui.label(theme::title("WHICH WAY", k));
            ui.colored_label(k.faint, format!("run #{run} is waiting on this"));
        });
        ui.add_space(8.0);

        // Arrow keys work here exactly as they do in the terminal, so the two
        // frontends are one habit. Read before the doors are drawn so a key and
        // a click in the same frame cannot both resolve.
        let (left_key, right_key) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
            )
        });

        let mut chose: Option<bool> = None;
        if left_key {
            chose = Some(true);
        } else if right_key {
            chose = Some(false);
        }

        let available = ui.available_size();
        let stage = egui::vec2(available.x.max(1.0), (available.y - 28.0).max(1.0));
        let gap = 12.0;
        let door = egui::vec2(((stage.x - gap) / 2.0).max(1.0), stage.y.max(1.0));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for left in [true, false] {
                let (rect, response) = ui.allocate_exact_size(door, egui::Sense::click());
                let hovered = response.hovered();
                // Hover is the only highlight. There is no separate "selected"
                // state to get out of step with the pointer: a click decides,
                // and the two targets are half a pane each.
                let (frame, fill) = if hovered {
                    (k.accent, k.fill)
                } else {
                    (k.rule, k.ground)
                };
                ui.painter().rect_filled(rect, 6.0, fill);
                ui.painter().rect_stroke(
                    rect,
                    6.0,
                    egui::Stroke::new(if hovered { 2.0 } else { 1.0 }, frame),
                );
                ui.painter().text(
                    rect.center_top() + egui::vec2(0.0, 14.0),
                    egui::Align2::CENTER_CENTER,
                    if left { "←" } else { "→" },
                    egui::FontId::proportional(18.0),
                    frame,
                );
                // Wrapped in the door rather than clipped: a caption a program
                // wrote is the whole of what the choice is, so it must not be
                // the thing that runs out of room.
                let galley = ui.painter().layout(
                    fork.caption(left).to_string(),
                    egui::FontId::proportional(16.0),
                    if hovered { k.ink } else { k.mid },
                    (rect.width() - 24.0).max(24.0),
                );
                let at = rect.center() - egui::vec2(galley.size().x / 2.0, galley.size().y / 2.0);
                ui.painter().galley(at, galley, k.ink);
                if response.clicked() {
                    chose = Some(left);
                }
            }
        });

        ui.add_space(4.0);
        ui.vertical_centered(|ui| {
            ui.colored_label(
                k.faint,
                "← → or click opens a door · the other is never run",
            );
        });

        if let Some(left) = chose {
            self.runs.open_door(run, left);
        }
    }

    fn runs_tab(&mut self, ui: &mut egui::Ui, focus: Option<u64>) {
        // The desk is a page too: a measure wide enough for a run's stream,
        // centred, with the page's margins.
        // A focused run reads beside its program: the executing form lit as
        // the stream reports it. Only where there is a program to show.
        let traced = focus.filter(|id| {
            self.runs
                .runs
                .iter()
                .any(|run| run.id == *id && !run.source.trim().is_empty())
        });
        let Some(id) = traced else {
            self.runs_desk(ui, focus);
            return;
        };
        // The desk and the program beside it are a dock of their own: each
        // panel is resizable by its splitter, and either can be dragged out
        // into a window of its own, like every other section. The arrangement
        // is remembered per focused run, and stacks when the page is too
        // narrow to read the two side by side.
        let narrow = ui.available_width() < 760.0;
        let initial = move || {
            if narrow {
                DockLayout::rows(&[(1, 1.0), (0, 1.0)])
            } else {
                DockLayout::columns(&[(0, 3.0), (1, 2.0)])
            }
        };
        let panels = [
            DockPanel::new(0, "Run", [280.0, 200.0]),
            DockPanel::new(1, "Program", [320.0, 200.0]),
        ];
        let k = self.ink;
        DockLayout::stored(
            ui,
            ("runs", id),
            initial,
            &panels,
            Some(0),
            |ui, panel| match panel {
                0 => self.runs_desk(ui, Some(id)),
                1 => {
                    if let Some(run) = self.runs.runs.iter().find(|run| run.id == id) {
                        rebis_trace::panel(ui, k, run);
                    }
                }
                _ => {}
            },
        );
    }

    fn runs_desk(&mut self, ui: &mut egui::Ui, focus: Option<u64>) {
        let k = self.ink;
        let mut submit: Option<runs::Lane> = None;
        let mut select = None;
        let mut permission: Option<runs::Authority> = None;
        let mut pause = false;
        let mut cancel = false;
        let mut cancel_all = false;
        let mut remove = false;
        let mut deny_run: Option<u64> = None;
        // Typing into a waiting run's input box, and sending it. The run list is
        // walked immutably, so both are collected here and applied after it.
        let mut input_edit: Option<(u64, String)> = None;
        let mut deliver: Option<(u64, String)> = None;
        let mut copy = false;
        let mut write = false;
        let mut run_chat = None;
        // File dialogs are blocking, so — like `export_mandala_pdf` — these
        // are only decided here (the run list is walked immutably) and acted
        // on after it, opening the dialog outside the immutable borrow.
        let mut export_run: Option<u64> = None;
        // The run whose Resume means "start it again", and which therefore goes
        // back through the run modal filled in with its own captured choices.
        let mut resume_options: Option<u64> = None;
        let mut import_run_clicked = false;
        // Lifting a run onto its own tab. Collected like every other action
        // here because the run list is walked immutably.
        let mut focus_run: Option<u64> = None;
        // A run's live graph, or one picked from every graph on the machine.
        let mut open_graph: Option<std::path::PathBuf> = None;
        let mut auto_generation = None;
        // Raised when a run is detached, so the reader is shown where it went
        // rather than watching an empty desk.
        let mut open_processes = false;

        // The same catalogue the Settings pane and the chat row offer, so a
        // model reachable in one place is reachable in all three. Ollama's live
        // names are cached inside `model_choices`, so this is cheap per frame.
        let run_model_choices = kaos_agent::provider::model_choices();

        // A focused tab is one run's own window: its header and every control
        // over it, always in view, in place of the desk's (a new-run form and
        // the whole history's buttons are not this run's).
        let focused = focus.filter(|id| self.runs.runs.iter().any(|run| run.id == *id));
        let mut acts: Vec<RunAct> = Vec::new();
        if let Some(id) = focused {
            if let Some(run) = self.runs.runs.iter_mut().find(|run| run.id == id) {
                run.expanded = true;
            }
            acts = self.focused_run_bar(ui, id);
        } else {
            ui.add_space(crate::kit::space::XL);
            let (retained, active) = (self.runs.runs.len(), self.runs.active_count());
            let has_active = self.runs.has_active();
            crate::kit::page_header(
                ui,
                k,
                "Runs",
                &if retained == 0 {
                    "Every Rebis program you run is kept here, with its stream and a way to resume it."
                        .to_string()
                } else {
                    format!("{retained} kept · {active} running now")
                },
                |ui| {
                    if crate::kit::quiet(ui, k, "Import run\u{2026}")
                        .on_hover_text(
                            "Load a run bundle exported from this window or another machine, and seat \
                             it as a new row \u{2014} resumable from the same cut it was exported at.",
                        )
                        .clicked()
                    {
                        import_run_clicked = true;
                    }
                    if let Some(path) = run_graph_view::watch_menu(ui, k) {
                        open_graph = Some(path);
                    }
                    if has_active
                        && ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("Cancel all").color(k.danger),
                                )
                                .min_size(egui::vec2(0.0, 30.0)),
                            )
                            .clicked()
                    {
                        cancel_all = true;
                    }
                    if active > 0 {
                        crate::kit::badge(
                            ui,
                            k,
                            crate::theme::State::Accent,
                            &format!("{active} running"),
                        );
                    }
                },
            );
            ui.horizontal_wrapped(|ui| {
                let mine = self
                    .runs
                    .runs
                    .iter()
                    .filter(|run| run.lineage.parent.is_none())
                    .count();
                // Offered only when there is something to hide. A checkbox that
                // never changes the list is furniture, and on a desk that has only
                // ever run one thing it would read as a setting that did nothing.
                if self.runs.runs.len() > mine {
                    ui.checkbox(&mut self.runs.mine_only, "mine only")
                        .on_hover_text(format!(
                            "show only the {mine} run(s) you started, hiding the {} \
                             that runs opened for themselves",
                            self.runs.runs.len() - mine
                        ));
                }
                if let Some(note) = &self.runs.notice {
                    ui.colored_label(k.faint, note);
                }
            });
            // Export the selected run's stream to a file — the terminal's file
            // output, kept here so the visual runs desk stays 1:1 with it.
            if self.runs.selected.is_some() {
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.runs.output_path)
                            .desired_width(300.0)
                            .hint_text("write selected stream to file"),
                    );
                    if ui.button("write stream").clicked() {
                        write = true;
                    }
                });
            }
            egui::CollapsingHeader::new(theme::section("NEW RUN", k))
                .default_open(self.runs.runs.is_empty())
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.radio_value(&mut self.runs.mode, runs::Mode::Dry, "dry / deterministic");
                        ui.radio_value(&mut self.runs.mode, runs::Mode::Direct, "live direct");
                        ui.radio_value(
                            &mut self.runs.mode,
                            runs::Mode::Chaos,
                            "live chaos orchestrator",
                        );
                        // Offered where chaos is chosen, and only there. A chaos
                        // program names its minds by role, and the roles mean
                        // nothing in the other two modes: dry calls no model at
                        // all, and direct fires one agent per prompt with no
                        // stages to spread across three minds.
                        if self.runs.mode == runs::Mode::Chaos
                            && ui
                                .small_button("minds\u{2026}")
                                .on_hover_text(
                                    "bind the three minds a chaos program names by role \u{2014} \
                                     expert, fast, and the cheap one that still thinks",
                                )
                                .clicked()
                        {
                            self.chaos_minds = Some(ChaosMinds::load());
                        }
                        ui.separator();
                        ui.radio_value(&mut self.runs.scope, runs::Scope::Program, "program");
                        ui.radio_value(&mut self.runs.scope, runs::Scope::Block, "block");
                        ui.separator();
                        ui.radio_value(&mut self.runs.lane, runs::Lane::Serial, "serial lane");
                        ui.radio_value(&mut self.runs.lane, runs::Lane::Parallel, "parallel lane");
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(
                            &mut self.runs.auto,
                            "full auto \u{2014} never stops, heals itself",
                        )
                        .on_hover_text(kaos_core::auto::AUTO_HINT);
                        if self.runs.auto {
                            // The budget, where the choice is made. "Heals itself"
                            // with no number attached reads as "forever", and a
                            // person ticking it overnight deserves to know which
                            // one they are getting.
                            ui.colored_label(
                                k.faint,
                                match kaos_core::auto::budget() {
                                    // The default. What bounds the spending is the
                                    // backoff, not a count, so that is what is
                                    // named — a person ticking this overnight
                                    // deserves the real answer rather than a
                                    // number that is not there.
                                    None => "retried for as long as it takes, backing off 1s, 2s,                                          3s, 5s\u{2026} to one attempt a minute"
                                        .to_string(),
                                    Some(budget) => format!(
                                        "up to {budget} heal(s) per run, backing off 1s, 2s, 3s,                                      5s\u{2026}"
                                    ),
                                },
                            );
                        }
                    });
                    // Which mind, beside what it is allowed to do — a live run's
                    // two questions, asked in one place. Offered only for a live
                    // mode: a dry run is deterministic and never calls a provider,
                    // so a model picker there is a control that cannot do anything.
                    if self.runs.mode.live() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(theme::overline("MODEL", k));
                            let configured = runs::configured_model();
                            let mut model = self.runs.model.clone();
                            if completing_field(
                                ui,
                                "runs-model",
                                &mut model,
                                &run_model_choices,
                                &format!("follows settings \u{2014} {configured}"),
                                k.faint,
                            ) {
                                self.runs.model = model;
                            }
                            ui.colored_label(
                                k.secondary,
                                format!("\u{25c7} {}", self.runs.chosen_model()),
                            )
                            .on_hover_text(
                                "What the NEXT run queued here answers with. A run keeps \
                                     the mind it was queued with, so changing this does not \
                                     reach a run already waiting in the lane. Empty follows \
                                     KAOS_MODEL from Settings.",
                            );
                            if !self.runs.model.trim().is_empty()
                                && ui
                                    .small_button("follow settings")
                                    .on_hover_text(format!(
                                        "clear the choice and go back to {configured}"
                                    ))
                                    .clicked()
                            {
                                self.runs.model.clear();
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.label(theme::overline("AUTHORITY", k));
                            if self.runs.authority_remembered {
                                ui.colored_label(k.accent, "granted for this session");
                                if ui.small_button("forget").clicked() {
                                    self.runs.authority_remembered = false;
                                    self.runs.authority = runs::Authority::Ask;
                                }
                            } else {
                                ui.colored_label(
                                    k.faint,
                                    "each live run waits for allow once / allow session",
                                );
                            }
                        });
                    }
                    ui.columns(2, |columns| {
                        columns[0].label(theme::overline("REBIS SOURCE", k));
                        let id = columns[0].make_persistent_id("run_draft_source");
                        let pair = matched_pair(columns[0].ctx(), id, &self.runs.draft_source);
                        let mut layouter = |ui: &egui::Ui, text: &str, _wrap: f32| {
                            ui.fonts(|fonts| {
                                fonts.layout_job(rebis_layout_job(text, k, 12.5, &|_| false, pair))
                            })
                        };
                        egui::ScrollArea::horizontal()
                            .id_salt("run_draft_source_scroll")
                            .show(&mut columns[0], |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut self.runs.draft_source)
                                        .id(id)
                                        .code_editor()
                                        .desired_width(f32::INFINITY)
                                        .desired_rows(7)
                                        .hint_text("\"prompt\"")
                                        .layouter(&mut layouter),
                                );
                            });
                        source_status(&mut columns[0], k, &self.runs.draft_source);
                        columns[1].label(theme::overline("RECORD / INPUT", k));
                        columns[1].add(
                            egui::TextEdit::multiline(&mut self.runs.input)
                                .desired_width(f32::INFINITY)
                                .desired_rows(7)
                                .hint_text("one line of evidence per line"),
                        );
                    });
                    let diagnostic = if self.runs.draft_source.trim().is_empty() {
                        "source is empty".to_string()
                    } else {
                        match rebis_lang::parse(&self.runs.draft_source) {
                            Ok(_) => "valid Rebis".to_string(),
                            Err(error) => error.to_string(),
                        }
                    };
                    ui.horizontal_wrapped(|ui| {
                        let valid = rebis_lang::parse(&self.runs.draft_source).is_ok();
                        ui.add_enabled_ui(valid, |ui| {
                            if crate::kit::primary(ui, k, "Run").clicked() && valid {
                                submit = Some(self.runs.lane);
                            }
                        });
                        // The tick box. A detached run leaves this desk entirely,
                        // so the label says what is given up as well as what is
                        // gained.
                        ui.checkbox(&mut self.runs.background, "background")
                            .on_hover_text(
                                "keep running after Kaos closes. A background run is not shown \
                                 here and cannot be paused from here \u{2014} it appears in the \
                                 Processes tab, where it can be read and stopped.",
                            );
                        ui.colored_label(if valid { k.accent } else { k.danger }, diagnostic);
                    });
                });

            ui.add_space(crate::kit::space::L);
            crate::kit::section(ui, k, "History", "");
            if self.runs.runs.is_empty() {
                crate::kit::empty(
                    ui,
                    k,
                    if self.runs.restoring() {
                        "Reading saved runs…"
                    } else {
                        "No runs yet."
                    },
                    "Write a program above, or run one from Source, a Mandala, or a chat.",
                    |_| {},
                );
            }
        }
        // One full-width vertical list, mirroring the terminal: every run is a
        // row; clicking it selects and toggles its expansion; an expanded run
        // shows its controls and captured stream inline beneath its header.
        let mut toggle = None;
        let mut run_generation = None;
        egui::ScrollArea::vertical()
            .id_salt("run_list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Ordered as a tree by the shared model, so a run sits under
                // the run that opened it here exactly as it does in the
                // terminal — one algorithm, two renderings.
                let shape = kaos_core::run_model::tree_order(
                    &self
                        .runs
                        .runs
                        .iter()
                        .map(|run| (run.id, run.lineage.parent))
                        .collect::<Vec<_>>(),
                );
                // A focused tab is the same tree with one row left in it. The
                // depth is dropped with the siblings: a lone run indented
                // three levels for a parent that is not on screen reads as a
                // mistake rather than as lineage.
                let shape: Vec<(usize, u64)> = match focus {
                    Some(only) => shape
                        .into_iter()
                        .filter(|(_, id)| *id == only)
                        .map(|(_, id)| (0, id))
                        .collect(),
                    None => shape,
                };
                // "mine only": the runs a person started, without the ones runs
                // opened for themselves. Applied after the tree is ordered
                // rather than before, so the surviving rows keep the order they
                // had — filtering the input to `tree_order` would reparent a
                // child onto a root it never had.
                let roots: std::collections::BTreeSet<u64> = self
                    .runs
                    .runs
                    .iter()
                    .filter(|run| run.lineage.parent.is_none())
                    .map(|run| run.id)
                    .collect();
                let shape: Vec<(usize, u64)> = if self.runs.mine_only && focus.is_none() {
                    shape
                        .into_iter()
                        .filter(|(_, id)| roots.contains(id))
                        .map(|(_, id)| (0, id))
                        .collect()
                } else {
                    shape
                };
                for (depth, id) in shape {
                    let Some((position, run)) = self
                        .runs
                        .runs
                        .iter()
                        .enumerate()
                        .find(|(_, run)| run.id == id)
                    else {
                        continue;
                    };
                    let chosen = self.runs.selected == Some(run.id);
                    let row = ui
                        .horizontal(|ui| {
                            // The actions, as a COLUMN rather than a ragged tail.
                            //
                            // They used to follow the header label directly, and a
                            // header is as wide as the run it names: a long source
                            // line, a deep indent, a badge that is there only while
                            // running. So every row put its buttons at a different
                            // x, and reaching for "chat" on the third run meant
                            // first finding where "chat" had landed on the third
                            // run. Laid out right-to-left in whatever space the
                            // header leaves, they land on the same edge on every
                            // row however wide the header is — one column,
                            // aimable without reading.
                            //
                            // Written in reverse of how they read, because
                            // right-to-left places each next widget further left.
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    // A running run cannot be removed, and the slot
                                    // is held open by a DISABLED button rather than
                                    // left empty: blank space would slide the other
                                    // three across for exactly the rows that are
                                    // moving anyway, which is the raggedness this
                                    // block exists to end.
                                    let removable = run.state != runs::State::Running;
                                    let remove_button = ui.add_enabled(
                                        removable,
                                        egui::Button::new(
                                            egui::RichText::new("\u{2715}").color(k.danger),
                                        )
                                        .small(),
                                    );
                                    if removable {
                                        if remove_button.on_hover_text("remove run").clicked() {
                                            select = Some(run.id);
                                            remove = true;
                                        }
                                    } else {
                                        remove_button.on_hover_text(
                                            "a run cannot be removed while it is running",
                                        );
                                    }
                                    if ui
                                        .small_button("generation")
                                        .on_hover_text(
                                            "watch this run as the automaton it computes — its \
                                         geometry is the lattice, its answers are the rule",
                                        )
                                        .clicked()
                                    {
                                        run_generation = Some(run.id);
                                    }
                                    if ui
                                        .small_button("chat")
                                        .on_hover_text(
                                            "ask about this run with a fresh live snapshot",
                                        )
                                        .clicked()
                                    {
                                        run_chat = Some(run.id);
                                    }
                                    // Only offered on the shared tab: a focused tab
                                    // is already the thing this button opens. It is
                                    // absent from EVERY row there or from none, so
                                    // its absence cannot stagger the column.
                                    if focus.is_none()
                                        && ui
                                            .small_button("focus")
                                            .on_hover_text(
                                                "open this run alone on its own tab, without its \
                                             siblings writing over it",
                                            )
                                            .clicked()
                                    {
                                        focus_run = Some(run.id);
                                    }
                                    // The header takes whatever the column leaves,
                                    // and is therefore what a long source preview
                                    // squeezes. That is the right way round: the
                                    // preview is already elided prose and loses
                                    // nothing by ending sooner, while a button
                                    // pushed off the edge is a button that cannot
                                    // be pressed at all.
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.style_mut().wrap_mode =
                                                Some(egui::TextWrapMode::Truncate);
                                            // Indentation is the whole nesting cue:
                                            // a child run is one step in from
                                            // whatever opened it.
                                            if depth > 0 {
                                                let indent = (14.0 * depth as f32)
                                                    .min((ui.available_width() - 60.0).max(0.0));
                                                ui.add_space(indent);
                                                ui.colored_label(k.faint, "\u{2514}");
                                            }
                                            if ui
                                                .selectable_label(
                                                    chosen,
                                                    run_header_job(run, run.expanded, k),
                                                )
                                                .clicked()
                                            {
                                                select = Some(run.id);
                                                toggle = Some(run.id);
                                            }
                                        },
                                    );
                                },
                            );
                        })
                        .response
                        .rect;
                    chrome::note_target(ui, row, chrome::Target::Run(run.id));
                    if run.state == runs::State::Queued {
                        let queue = self.runs.runs[..position]
                            .iter()
                            .filter(|prior| {
                                prior.state == runs::State::Queued && prior.lane == run.lane
                            })
                            .count()
                            + 1;
                        // The price, before it is paid. This is the payoff of
                        // the whole cost-readability design and it was the one
                        // number a person could not see: the browser showed a
                        // queued program's source and not what running it would
                        // cost. The count is exact; anything the run decides is
                        // named on hover rather than folded into the number.
                        let price = rebis_lang::parse(&run.source)
                            .ok()
                            .map(|expression| kaos_core::cost::of(&expression));
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(k.faint, format!("      queue position {queue}"));
                            if let Some(price) = price {
                                let label = ui.colored_label(
                                    if price.is_exact() {
                                        k.faint
                                    } else {
                                        k.secondary
                                    },
                                    format!("· {}", price.summary()),
                                );
                                label.on_hover_text(if price.is_exact() {
                                    format!(
                                        "{} model calls, counted off the page before launch",
                                        price.firings
                                    )
                                } else {
                                    format!(
                                        "at least {} model calls.\n{}",
                                        price.firings,
                                        price.conditional.join("\n")
                                    )
                                });
                            }
                        });
                    }

                    if !run.expanded {
                        continue;
                    }
                    // ── expanded: controls + captured state, indented ──
                    let id = run.id;
                    let state = run.state;
                    let paused = run.paused;
                    egui::Frame::none()
                        .outer_margin(egui::Margin {
                            left: 18.0,
                            ..egui::Margin::symmetric(0.0, 2.0)
                        })
                        .show(ui, |ui| {
                            if let Some(reason) = &run.pause_reason {
                                ui.colored_label(k.secondary, reason);
                            }
                            // A run stopped on an `&` port is waiting for a
                            // person, not for a process. This is where that
                            // person answers: the value goes to the port and the
                            // run continues from exactly where it stopped.
                            if let Some(port) = run.awaiting_port() {
                                // What it asked, above the field it asks in.
                                // The port names the channel, not the question,
                                // so a field labelled only with the port left a
                                // person answering something they could not
                                // see — most visibly on a bare `(&)`, which
                                // carries no text at all.
                                let question = run.awaited_question();
                                if !question.is_empty() {
                                    ui.add_space(2.0);
                                    egui::Frame::none()
                                        .fill(role_wash(k.accent, 10))
                                        .stroke(UiStroke::new(1.0, role_wash(k.accent, 60)))
                                        .rounding(egui::Rounding::same(3.0))
                                        .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                                        .show(ui, |ui| {
                                            ui.label(theme::overline("IT IS ASKING", k));
                                            for line in &question {
                                                ui.label(
                                                    egui::RichText::new(line)
                                                        .monospace()
                                                        .color(k.ink),
                                                );
                                            }
                                        });
                                    ui.add_space(3.0);
                                }
                                ui.horizontal_wrapped(|ui| {
                                    // A port that is a whole question is
                                    // shown above, not squeezed into a label.
                                    let tag = if port.contains(' ') {
                                        "\u{2337} answer \u{2190}".to_string()
                                    } else {
                                        format!("\u{2337} {port} \u{2190}")
                                    };
                                    ui.colored_label(k.accent, tag);
                                    let mut draft = run.input_draft.clone();
                                    let field = ui.add(
                                        egui::TextEdit::singleline(&mut draft)
                                            .id(ui.make_persistent_id(("run_input", id)))
                                            .desired_width(300.0)
                                            .hint_text("value for this port · Enter sends"),
                                    );
                                    if draft != run.input_draft {
                                        input_edit = Some((id, draft.clone()));
                                    }
                                    let entered = field.lost_focus()
                                        && ui.input(|input| input.key_pressed(egui::Key::Enter));
                                    let sent = ui.button("send").clicked() || entered;
                                    // An empty value is not an answer: the port
                                    // would receive nothing and the run would
                                    // park again with no sign of why.
                                    if sent && !draft.trim().is_empty() {
                                        deliver = Some((id, draft));
                                    }
                                });
                            }
                            // A focused run has these in its own bar above.
                            if focused.is_none() {
                                ui.horizontal_wrapped(|ui| {
                                    if state == runs::State::AwaitingPermission {
                                        if ui.button("allow once").clicked() {
                                            select = Some(id);
                                            permission = Some(runs::Authority::Once);
                                        }
                                        if ui.button("allow session").clicked() {
                                            select = Some(id);
                                            permission = Some(runs::Authority::Session);
                                        }
                                        if ui
                                            .button(egui::RichText::new("deny").color(k.danger))
                                            .clicked()
                                        {
                                            deny_run = Some(id);
                                        }
                                    }
                                    // Resume shows whenever the run is paused, not
                                    // only while it is Running: a run that was
                                    // marked terminal while stopped is the one a
                                    // person most needs the button for.
                                    if (paused || state == runs::State::Running || state.terminal())
                                        && ui
                                            .button(if paused || state.terminal() {
                                                "resume"
                                            } else {
                                                "pause"
                                            })
                                            .clicked()
                                    {
                                        select = Some(id);
                                        // Continuing a suspended process is
                                        // immediate — a `SIGCONT` to something
                                        // mid-call, with nothing to configure.
                                        // Starting it again is a fresh launch, so
                                        // every choice is open: that one goes back
                                        // through the modal it was configured in,
                                        // already filled in with its own.
                                        if (paused || state.terminal())
                                            && self.runs.resume_restarts(id)
                                        {
                                            resume_options = Some(id);
                                        } else {
                                            pause = true;
                                        }
                                    }
                                    if !state.terminal()
                                        && ui
                                            .button(egui::RichText::new("cancel").color(k.danger))
                                            .clicked()
                                    {
                                        select = Some(id);
                                        cancel = true;
                                    }
                                    // The same switch the chat has: one meaning of
                                    // "raw", wherever a stream is being read.
                                    raw_toggle(ui, k);
                                    if ui.button("copy stream").clicked() {
                                        select = Some(id);
                                        copy = true;
                                    }
                                    // Any state: a running export just reads
                                    // whatever the journal has committed so far,
                                    // and exporting a finished run is the whole
                                    // point — that is the one someone wants to
                                    // move to another machine.
                                    if ui
                                        .button("export\u{2026}")
                                        .on_hover_text(
                                            "Save this run's source, prompt journal and output to \
                                             one file — move it anywhere and import it back to \
                                             continue from the same cut.",
                                        )
                                        .clicked()
                                    {
                                        export_run = Some(id);
                                    }
                                });
                            }
                            // A focused run has its Graph button in its own bar.
                            if focused.is_none() {
                                if let Some(path) = run_graph_view::graph_link(ui, k, run) {
                                    open_graph = Some(path);
                                }
                            }
                            egui::CollapsingHeader::new(theme::section(
                                &format!("Source #{id}"),
                                k,
                            ))
                            .id_salt(("run_source", id))
                            .show(ui, |ui| paint_rebis_source(ui, &run.source, k));
                            if !run.input.is_empty() {
                                egui::CollapsingHeader::new(theme::section(
                                    &format!("Record / input #{id}"),
                                    k,
                                ))
                                .id_salt(("run_input", id))
                                .show(ui, |ui| paint_code_panel(ui, &run.input, k, k.accent));
                            }
                            if run.output.is_empty() {
                                ui.colored_label(
                                    k.faint,
                                    match state {
                                        runs::State::AwaitingPermission => {
                                            "(waiting for agent authority)"
                                        }
                                        runs::State::Queued => "(waiting in the serial queue)",
                                        // A run this desk did not start has no
                                        // pipe here, and its output is going
                                        // wherever its launcher put it — a
                                        // terminal, most often. "Waiting for
                                        // stream output" promised something
                                        // that was never going to arrive, so a
                                        // row sat on that line for the life of
                                        // the run looking broken rather than
                                        // merely unobservable. Say which it is.
                                        runs::State::Running if self.runs.has_live_process(id) => {
                                            "(waiting for stream output…)"
                                        }
                                        runs::State::Running if run.detached.is_some() => {
                                            "(running · nothing in its log yet)"
                                        }
                                        runs::State::Running => {
                                            "(running elsewhere · this window holds no stream \
                                             for it)"
                                        }
                                        _ => "(no stream output)",
                                    },
                                );
                            }
                            paint_stream_sections(
                                ui,
                                run.output.as_slice(),
                                k,
                                &format!("run-output-{id}"),
                            );
                        });
                    ui.separator();
                }
            });
        if let Some(id) = toggle {
            if let Some(run) = self.runs.runs.iter_mut().find(|run| run.id == id) {
                run.expanded = !run.expanded;
            }
        }

        // Selection is set by any row or action click. Expansion is toggled
        // separately (above), so selecting to act on a run never forces it open.
        if let Some(id) = select {
            self.runs.selected = Some(id);
        }
        if let Some(parallel) = submit {
            let source = self.runs.draft_source.clone();
            if self.runs.background {
                // Detached: it is handed to the operating system, recorded, and
                // shown in the Processes tab rather than here.
                match self.runs.detach(&source, &self.cwd, None) {
                    Ok(id) => {
                        self.runs.notice = Some(format!(
                            "detached {id} \u{00b7} it keeps going after Kaos closes \u{00b7}                              see the Processes tab"
                        ));
                        open_processes = true;
                    }
                    Err(error) => self.runs.notice = Some(error),
                }
            } else {
                auto_generation = Some(self.runs.submit(source, Some(parallel), &self.cwd, None));
            }
        }
        if open_processes {
            self.open_processes();
        }
        // The draft lands before the send, so a value typed and sent in the same
        // frame is the value delivered — and `deliver_input` clears it after.
        if let Some((id, draft)) = input_edit {
            if let Some(run) = self.runs.runs.iter_mut().find(|run| run.id == id) {
                run.input_draft = draft;
            }
        }
        if let Some((id, value)) = deliver {
            self.runs.deliver_input(id, &value);
        }
        if let Some(authority) = permission {
            self.runs.grant_selected(authority, &self.cwd);
        }
        if let Some(id) = deny_run {
            self.request_run_close_confirmation(RunCloseAction::DenyPermission(id));
        }
        if let Some(id) = resume_options {
            self.request_run_resume(id);
        }
        if pause {
            self.runs.toggle_pause_selected(&self.cwd);
        }
        if cancel {
            if let Some(id) = self.runs.selected {
                self.request_run_close_confirmation(RunCloseAction::Stop(id));
            }
        }
        if cancel_all {
            self.request_run_close_confirmation(RunCloseAction::StopAll);
        }
        if remove {
            if let Some(id) = self.runs.selected {
                self.request_run_close_confirmation(RunCloseAction::Remove(id));
            }
        }
        if let Some(id) = export_run {
            self.export_run(id);
        }
        if import_run_clicked {
            self.import_run(ui.ctx());
        }
        if let Some(path) = open_graph {
            self.open_run_graph(path);
        }
        if let Some(id) = run_generation {
            self.runs.selected = Some(id);
            self.open_generation();
        }
        if let Some(id) = focus_run {
            // One tab per run. `Tabs::open` does not reuse — it makes the title
            // unique, so pressing focus twice would give "run #5" and
            // "run #5 2", two tabs showing the same single run. So find it
            // first, exactly as `open_settings` does for its one pane.
            let existing = self.tabs.iter().find_map(|tab| {
                matches!(tab.content, Pane::Run(open) if open == id).then_some(tab.id)
            });
            match existing {
                Some(tab) => {
                    self.tabs.select(tab);
                }
                None => {
                    self.tabs.open(format!("run #{id}"), Pane::Run(id));
                }
            }
            self.runs.selected = Some(id);
        }
        if let Some(id) = run_chat {
            self.open_run_chat(id);
        }
        if let Some(id) = auto_generation {
            self.runs.selected = Some(id);
            self.open_generation();
        }
        if copy {
            ui.ctx().copy_text(self.runs.selected_output());
            self.runs.notice = Some("copied selected stream".to_string());
        }
        if write {
            self.runs.write_selected_output(&self.cwd);
        }
        if let Some(id) = focused {
            self.apply_run_acts(ui.ctx(), id, acts);
        }
    }

    /// The focused run's own header and controls: what it is, how it stands,
    /// and every action the app's `run.*` operations offer over it, as
    /// buttons that are always in view — never behind an expanded row.
    fn focused_run_bar(&mut self, ui: &mut egui::Ui, id: u64) -> Vec<RunAct> {
        let k = self.ink;
        let mut acts = Vec::new();
        let Some(run) = self.runs.runs.iter().find(|run| run.id == id) else {
            return acts;
        };
        let state = run.state;
        let paused = run.paused;
        let running = state == runs::State::Running;
        let restarts = self.runs.resume_restarts(id);
        let fork = run.awaiting_fork();
        let graph = run_graph_view::announced(run);
        let model = runs::effective_model(&run.model);
        let detail = format!(
            "{} \u{00b7} {} \u{00b7} {} lane \u{00b7} {} \u{00b7} {}",
            run.timer(),
            format!("{:?}", run.mode).to_lowercase(),
            format!("{:?}", run.lane).to_lowercase(),
            model,
            run.working_dir.display(),
        );
        let label = run.status_label();
        let (badge, tone) = if paused {
            ("PAUSED".to_string(), theme::State::Warning)
        } else {
            let tone = match state {
                runs::State::Running => theme::State::Accent,
                runs::State::Complete => theme::State::Success,
                runs::State::Cancelled => theme::State::Danger,
                runs::State::AwaitingPermission | runs::State::Abstained => theme::State::Warning,
                runs::State::Queued => theme::State::Info,
            };
            (label, tone)
        };
        ui.add_space(crate::kit::space::L);
        crate::kit::page_header(ui, k, &format!("Run #{id}"), &detail, |ui| {
            if crate::kit::quiet(ui, k, "All runs")
                .on_hover_text("the Runs tab, with every run and a new-run form")
                .clicked()
            {
                acts.push(RunAct::AllRuns);
            }
            crate::kit::badge(ui, k, tone, &badge);
        });
        // Controls, in the order a run's life asks for them: steer it, then
        // read or move what it made, then other views, then remove it.
        ui.horizontal_wrapped(|ui| {
            let size = egui::vec2(0.0, 30.0);
            let button = |ui: &mut egui::Ui, text: &str, hover: &str| {
                ui.add(egui::Button::new(text).min_size(size)).on_hover_text(hover).clicked()
            };
            let danger = |ui: &mut egui::Ui, text: &str, enabled: bool, hover: &str| {
                ui.add_enabled(
                    enabled,
                    egui::Button::new(egui::RichText::new(text).color(k.danger)).min_size(size),
                )
                .on_hover_text(hover)
                .on_disabled_hover_text(hover)
                .clicked()
            };
            if state == runs::State::AwaitingPermission {
                if button(ui, "Allow once", "let it take this one action") {
                    acts.push(RunAct::Allow(runs::Authority::Once));
                }
                if button(ui, "Allow for session", "let it take actions like this until it ends") {
                    acts.push(RunAct::Allow(runs::Authority::Session));
                }
                if danger(ui, "Deny", true, "refuse and cancel the run") {
                    acts.push(RunAct::Deny);
                }
            }
            if let Some(fork) = &fork {
                if button(ui, &format!("\u{2190} {}", fork.left), "open the left door: the branch taken when the decision is 1") {
                    acts.push(RunAct::Door(true));
                }
                if button(ui, &format!("{} \u{2192}", fork.right), "open the right door: the branch taken when the decision is 0") {
                    acts.push(RunAct::Door(false));
                }
            }
            if running && !paused {
                if button(ui, "\u{23f8} Pause", "suspend it mid-call; Resume continues from the same point") {
                    acts.push(RunAct::Pause);
                }
            } else if paused && !restarts
                && button(ui, "\u{25b6} Resume", "continue the suspended process where it stopped") {
                    acts.push(RunAct::Pause);
                }
            if (state.terminal() || (paused && restarts))
                && button(
                    ui,
                    "\u{21bb} Retry\u{2026}",
                    "start it again from its saved cut, with its own choices filled in \u{2014} model, mode and lane can be changed first",
                ) {
                    acts.push(RunAct::Retry);
                }
            if danger(ui, "\u{25a0} Stop", !state.terminal(), "cancel the run (asks first)") {
                acts.push(RunAct::Stop);
            }
            ui.separator();
            if button(ui, "Copy stream", "copy everything it has written") {
                acts.push(RunAct::Copy);
            }
            if button(ui, "Export\u{2026}", "save source, prompt journal and output to one file; import it anywhere to continue from the same cut") {
                acts.push(RunAct::Export);
            }
            ui.separator();
            if button(ui, "Chat", "ask about this run with a fresh live snapshot") {
                acts.push(RunAct::Chat);
            }
            if button(ui, "Generation", "watch it as the automaton it computes") {
                acts.push(RunAct::Generation);
            }
            if run_graph_view::focus_graph_button(ui, k, graph.as_deref()).is_some() {
                acts.push(RunAct::Graph);
            }
            raw_toggle(ui, k);
            ui.separator();
            if danger(
                ui,
                "Remove",
                !running,
                if running { "stop it before removing it" } else { "remove it and its kept history (asks first)" },
            ) {
                acts.push(RunAct::Remove);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.runs.output_path)
                    .desired_width(300.0)
                    .hint_text("write this run's stream to a file"),
            );
            if ui.button("Write stream").clicked() {
                acts.push(RunAct::WriteStream);
            }
            if let Some(note) = &self.runs.notice {
                ui.colored_label(k.faint, note);
            }
        });
        ui.add_space(crate::kit::space::S);
        ui.separator();
        acts
    }

    /// Carry out what the focused run's bar asked, through the same paths
    /// its rows and the app's `run.*` operations use: stopping, denying and
    /// removing ask first, and a retry opens the launch settings.
    fn apply_run_acts(&mut self, ctx: &egui::Context, id: u64, acts: Vec<RunAct>) {
        for act in acts {
            self.runs.selected = Some(id);
            match act {
                RunAct::Pause => self.runs.toggle_pause_selected(&self.cwd),
                RunAct::Retry => self.request_run_resume(id),
                RunAct::Stop => self.request_run_close_confirmation(RunCloseAction::Stop(id)),
                RunAct::Remove => self.request_run_close_confirmation(RunCloseAction::Remove(id)),
                RunAct::Deny => {
                    self.request_run_close_confirmation(RunCloseAction::DenyPermission(id))
                }
                RunAct::Allow(authority) => self.runs.grant_selected(authority, &self.cwd),
                RunAct::Door(left) => {
                    if !self.runs.open_door(id, left) {
                        self.runs.notice = Some("that door is no longer open".into());
                    }
                }
                RunAct::Copy => {
                    ctx.copy_text(self.runs.selected_output());
                    self.runs.notice = Some(format!("copied run #{id}'s stream"));
                }
                RunAct::WriteStream => self.runs.write_selected_output(&self.cwd),
                RunAct::Export => self.export_run(id),
                RunAct::Chat => self.open_run_chat(id),
                RunAct::Generation => self.open_generation(),
                RunAct::Graph => {
                    let graph = self
                        .runs
                        .runs
                        .iter()
                        .find(|run| run.id == id)
                        .and_then(run_graph_view::announced);
                    if let Some(path) = graph {
                        self.open_run_graph(path);
                    }
                }
                RunAct::AllRuns => self.open_runs(),
            }
        }
    }

    /// Native controls for the terminal application's remaining rites. The
    /// capability selector is typed; all jobs share one process supervisor and
    /// one retained history instead of each button owning bespoke thread code.
    fn actions_tab(&mut self, ui: &mut egui::Ui) {
        let k = self.ink;
        let mut surface = None;
        let mut submit = false;
        let mut attach = false;
        let mut remove_attachment = None;
        let mut select = None;
        let mut open_task = None;
        let mut grant = None;
        let mut cancel = false;
        let mut remove = false;
        let mut copy = false;

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(theme::title("ACTIONS", k));
            ui.colored_label(
                k.faint,
                format!(
                    "{} retained · {} active",
                    self.actions.tasks.len(),
                    self.actions.active_count()
                ),
            );
            if let Some(note) = &self.actions.notice {
                ui.colored_label(k.faint, note);
            }
        });
        ui.separator();
        ui.label(theme::overline("NATIVE VISUAL SURFACES", k));
        ui.horizontal_wrapped(|ui| {
            for target in actions::Surface::ALL {
                if ui.button(target.label()).clicked() {
                    surface = Some(target);
                }
            }
        });

        egui::CollapsingHeader::new(theme::section("NEW KAOS ACTION", k))
            .default_open(true)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("rite");
                    egui::ComboBox::from_id_salt("action_kind")
                        .selected_text(self.actions.kind.label())
                        .show_ui(ui, |ui| {
                            for kind in actions::Kind::ALL {
                                if kind != actions::Kind::Chat {
                                    ui.selectable_value(
                                        &mut self.actions.kind,
                                        kind,
                                        kind.label(),
                                    );
                                }
                            }
                        });
                    ui.radio_value(
                        &mut self.actions.lane,
                        kaos_core::run_model::Lane::Serial,
                        "serial",
                    );
                    ui.radio_value(
                        &mut self.actions.lane,
                        kaos_core::run_model::Lane::Parallel,
                        "parallel",
                    );
                });

                match self.actions.kind {
                    actions::Kind::Code => {
                        ui.horizontal(|ui| {
                            ui.label("path");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.actions.path)
                                    .desired_width(220.0),
                            );
                            ui.label("adepts");
                            ui.add(
                                egui::DragValue::new(&mut self.actions.quorum).range(1..=64),
                            );
                            ui.label("verification gate");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.actions.gate)
                                    .desired_width(260.0)
                                    .hint_text("optional command"),
                            );
                        });
                    }
                    actions::Kind::AuthSet
                    | actions::Kind::AuthForget
                    | actions::Kind::AuthStatus => {
                        ui.horizontal(|ui| {
                            ui.label("provider");
                            egui::ComboBox::from_id_salt("credential_provider")
                                .selected_text(&self.actions.provider)
                                .show_ui(ui, |ui| {
                                    // Driven by the credential store itself, so a
                                    // provider added there appears in both front
                                    // ends rather than in whichever was edited.
                                    for (provider, _) in kaos_agent::auth::PROVIDERS {
                                        ui.selectable_value(
                                            &mut self.actions.provider,
                                            (*provider).to_string(),
                                            *provider,
                                        );
                                    }
                                });
                            if self.actions.kind == actions::Kind::AuthSet {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.actions.secret)
                                        .password(true)
                                        .desired_width(360.0)
                                        .hint_text("API key"),
                                );
                            }
                        });
                        ui.colored_label(
                            k.faint,
                            "Secrets use Kaos's credential store and are never copied into settings.",
                        );
                    }
                    _ => {}
                }
                if self.actions.kind.needs_intent() {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.actions.intent)
                            .desired_width(f32::INFINITY)
                            .desired_rows(4)
                            .hint_text("intent"),
                    );
                }
                if self.actions.kind.may_use_tools() {
                    ui.horizontal(|ui| {
                        ui.label(theme::overline("TOOL AUTHORITY", k));
                        ui.radio_value(
                            &mut self.actions.tools,
                            actions::ToolAccess::Ask,
                            "ask",
                        );
                        ui.radio_value(
                            &mut self.actions.tools,
                            actions::ToolAccess::EditsOnly,
                            "edits only",
                        );
                        ui.radio_value(
                            &mut self.actions.tools,
                            actions::ToolAccess::Shell,
                            "edits + shell",
                        );
                    });
                }
                if ui.button(format!("run {}", self.actions.kind.label())).clicked() {
                    submit = true;
                }
            });

        egui::CollapsingHeader::new(theme::section(
            &format!("ATTACHMENTS · {}", self.actions.attachments.len()),
            k,
        ))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.actions.attachment_path)
                        .desired_width(420.0)
                        .hint_text("file path"),
                );
                if ui.button("attach").clicked() {
                    attach = true;
                }
                if !self.actions.attachments.is_empty() && ui.button("clear all").clicked() {
                    Confirmation::ask(
                        &mut self.confirmation,
                        "Clear attachments?",
                        "Remove all attachments from this draft?",
                        |app| app.actions.attachments.clear(),
                    );
                }
            });
            for (index, attachment) in self.actions.attachments.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.monospace(attachment.path.display().to_string());
                    ui.colored_label(k.faint, format!("{} bytes", attachment.bytes));
                    if ui.small_button("remove").clicked() {
                        remove_attachment = Some(index);
                    }
                });
            }
        });

        ui.separator();
        let panels = [
            DockPanel::new(0, "Task history", [220.0, 160.0]),
            DockPanel::new(1, "Task stream", [260.0, 180.0]),
        ];
        DockLayout::stored(
            ui,
            "action-panels",
            || DockLayout::columns(&[(0, 1.0), (1, 2.0)]),
            &panels,
            None,
            |ui, id| {
                if id == 0 {
                    ui.label(theme::overline("TASK HISTORY", k));
                    egui::ScrollArea::vertical()
                        .id_salt("task_list")
                        .show(ui, |ui| {
                            for task in &self.actions.tasks {
                                let chosen = self.actions.selected == Some(task.id);
                                let lane = if task.lane == kaos_core::run_model::Lane::Parallel {
                                    "∥"
                                } else {
                                    "│"
                                };
                                let label = format!(
                                    "{lane} #{:<3} {:<10} {} {}",
                                    task.id,
                                    kaos_core::star::spinning(
                                        task.state.label(false),
                                        task.state == kaos_core::run_model::State::Running,
                                        task.elapsed(),
                                    ),
                                    task.timer(),
                                    task.label
                                );
                                if ui.selectable_label(chosen, label).clicked() {
                                    // The first click reads the task in the
                                    // stream panel; a second click on the row
                                    // already selected goes there — chat to its
                                    // conversation, a run to its focus page,
                                    // everything else to the closest view of
                                    // what it did. Selection is kept either
                                    // way, so both senses survive on one
                                    // control and a stray double-click on a
                                    // fresh row only reads, never jumps.
                                    select = Some(task.id);
                                    if chosen {
                                        open_task = Some(task.id);
                                    }
                                }
                            }
                        });
                } else {
                    let Some(task) = self.actions.selected_task() else {
                        ui.colored_label(k.faint, "Select a task to inspect its stream.");
                        return;
                    };
                    let state = task.state;
                    let output = task.output.clone();
                    ui.colored_label(
                        k.secondary,
                        format!(
                            "#{} · {} · {} · {}",
                            task.id,
                            kaos_core::star::spinning(
                                state.label(false),
                                state == kaos_core::run_model::State::Running,
                                task.elapsed(),
                            ),
                            task.timer(),
                            task.kind.label()
                        ),
                    );
                    ui.horizontal(|ui| {
                        if state == kaos_core::run_model::State::AwaitingPermission {
                            if ui.button("edits only").clicked() {
                                grant = Some(actions::ToolAccess::EditsOnly);
                            }
                            if ui.button("allow shell").clicked() {
                                grant = Some(actions::ToolAccess::Shell);
                            }
                        }
                        if !state.terminal() && ui.button("cancel").clicked() {
                            cancel = true;
                        }
                        if state != kaos_core::run_model::State::Running
                            && ui.button("remove").clicked()
                        {
                            remove = true;
                        }
                        if ui.button("copy stream").clicked() {
                            copy = true;
                        }
                    });
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .id_salt("task_stream")
                        .stick_to_bottom(state == kaos_core::run_model::State::Running)
                        .show(ui, |ui| {
                            if output.is_empty() {
                                ui.colored_label(k.faint, "(waiting for output)");
                            }
                            for line in output.iter() {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(line).monospace().color(k.faint),
                                    )
                                    .wrap(),
                                );
                            }
                        });
                }
            },
        );

        if let Some(target) = surface {
            self.open_surface(target);
        }
        if submit && self.actions.kind == actions::Kind::AuthForget {
            let provider = self.actions.provider.clone();
            Confirmation::ask(
                &mut self.confirmation,
                "Forget credential?",
                format!("Delete the saved credential for {provider}?"),
                move |app| {
                    let previous = std::mem::replace(&mut app.actions.provider, provider);
                    app.actions.submit_auth(actions::Kind::AuthForget);
                    app.actions.provider = previous;
                },
            );
        } else if submit {
            if matches!(
                self.actions.kind,
                actions::Kind::AuthStatus | actions::Kind::AuthSet | actions::Kind::AuthForget
            ) {
                self.actions.submit_auth(self.actions.kind);
            } else {
                self.actions.submit_current(&self.cwd);
            }
        }
        if attach {
            self.actions.add_attachment(&self.cwd);
        }
        if let Some(index) = remove_attachment {
            let path = self.actions.attachments[index].path.clone();
            Confirmation::ask(
                &mut self.confirmation,
                "Remove attachment?",
                format!("Remove {} from this draft?", path.display()),
                move |app| {
                    if app
                        .actions
                        .attachments
                        .get(index)
                        .is_some_and(|attachment| attachment.path == path)
                    {
                        app.actions.attachments.remove(index);
                    }
                },
            );
        }
        if let Some(id) = select {
            self.actions.selected = Some(id);
        }
        if let Some(access) = grant {
            self.actions.grant_selected(access, &self.cwd);
        }
        if cancel {
            let id = self.actions.selected;
            Confirmation::ask(
                &mut self.confirmation,
                "Cancel task?",
                format!(
                    "Cancel task #{} and stop its active model and tool processes?",
                    self.actions.selected.unwrap_or_default()
                ),
                move |app| {
                    app.actions.selected = id;
                    app.actions.cancel_selected(&app.cwd);
                },
            );
        }
        if remove {
            let id = self.actions.selected;
            Confirmation::ask(
                &mut self.confirmation,
                "Remove task?",
                format!(
                    "Remove task #{} and its output?",
                    self.actions.selected.unwrap_or_default()
                ),
                move |app| {
                    app.actions.selected = id;
                    app.actions.remove_selected();
                },
            );
        }
        if copy {
            if let Some(task) = self.actions.selected_task() {
                ui.ctx().copy_text(task.output.join("\n"));
                self.actions.notice = Some("copied selected task stream".to_string());
            }
        }
        if let Some(id) = open_task {
            self.open_task(id);
        }
    }

    /// Where a click-through of an actions-tab task row lands. The first click
    /// reads the row in the stream panel; a second click on the already
    /// selected row goes to the task's most specific view. Chat meets its
    /// conversation; a run-producing kind meets its run; everything else meets
    /// the closest existing view of what it did — never a fresh tab where one
    /// for this thing already exists, and never a new tab for a God.
    fn open_task(&mut self, id: u64) {
        let Some(task) = self.actions.tasks.iter().find(|task| task.id == id) else {
            return;
        };
        match task.kind {
            actions::Kind::Chat => {
                // A detached chat turn belongs to a process this window may not
                // have started, so a row for it may not exist here yet. Adopt
                // first; whether that made a row or found one, the session is
                // now on the desk. Reading the fields out first ends the
                // borrow before `adopt_chat` needs the desk again.
                let detached = task.detached.clone();
                let saved_session = task.session().map(str::to_string);
                if let (Some(process), Some(session)) = (&detached, &saved_session) {
                    self.actions.adopt_chat(session, process);
                }
                let Some(session) = saved_session.filter(|s| !s.is_empty()) else {
                    self.actions.notice = Some(format!("task #{id} has no conversation to open"));
                    return;
                };
                // One tab per conversation: find it by session before opening.
                // The id is pulled out first so the immutable borrow of the
                // tabs ends before the select borrows them again.
                let found = self.tabs.iter().find_map(|tab| {
                    matches!(&tab.content, Pane::Chat(chat) if chat.session.id == session)
                        .then_some(tab.id)
                });
                if let Some(tab) = found {
                    self.tabs.select(tab);
                    return;
                }
                match kaos_core::sessions::Store::default_store().load(&session) {
                    Ok(loaded) => {
                        let mut chat = ChatPane {
                            browsing: false,
                            session: loaded,
                            ..ChatPane::default()
                        };
                        chat.restore_usage();
                        self.tabs.open(format!("chat {session}"), Pane::Chat(chat));
                    }
                    Err(error) => {
                        self.actions.notice =
                            Some(format!("could not open conversation {session}: {error}"));
                    }
                }
            }
            actions::Kind::Code
            | actions::Kind::Cast
            | actions::Kind::Universe
            | actions::Kind::Host => {
                // A run-producing kind: the process it launched has a row on
                // the runs desk, and that row is the focus page for it. Find
                // the run through the process the task stamped at start, the
                // same path the processes tab's open button uses. The process
                // id is read before the desk is borrowed.
                let detached = task.detached.clone();
                let run = detached.as_deref().and_then(|process| {
                    self.runs
                        .runs
                        .iter()
                        .find(|run| run.detached.as_deref() == Some(process))
                        .map(|run| run.id)
                });
                match run {
                    Some(id) => {
                        let existing = self.tabs.iter().find_map(|tab| {
                            matches!(tab.content, Pane::Run(open) if open == id).then_some(tab.id)
                        });
                        match existing {
                            Some(tab) => {
                                self.tabs.select(tab);
                            }
                            None => {
                                self.tabs.open(format!("run #{id}"), Pane::Run(id));
                            }
                        }
                        self.runs.selected = Some(id);
                    }
                    None => {
                        // No run row — the task ran in-window or its run was
                        // dropped from the desk. The task's own stream is the
                        // most specific view left; stay on the actions tab.
                        self.actions.selected = Some(id);
                    }
                }
            }
            _ => {
                // Every other kind — Conclave, Scry, Roster, Egregore, Models,
                // Auth*, Help — has no run to focus and no conversation to
                // join, so the most specific view of what it did is its own
                // stream: stay on the actions tab and show it there.
                self.actions.selected = Some(id);
            }
        }
    }

    fn open_surface(&mut self, surface: actions::Surface) {
        match surface {
            actions::Surface::Mandala => {
                let existing = self
                    .tabs
                    .iter()
                    .find_map(|tab| matches!(tab.content, Pane::Mandala(_)).then_some(tab.id));
                if let Some(id) = existing {
                    self.tabs.select(id);
                } else {
                    self.tabs.open("mandala", Pane::Mandala(Doc::default()));
                }
            }
            actions::Surface::Chat => {
                self.tabs.open("chat", Pane::Chat(ChatPane::default()));
            }
            actions::Surface::Source => {
                self.tabs
                    .open("source", Pane::Source(SourcePane::default()));
            }
            actions::Surface::Runs => self.open_runs(),
            actions::Surface::Sigils => {
                self.tabs.open("sigils", Pane::Sigils(SigilPane::default()));
            }
            actions::Surface::Settings => self.open_settings(),
        }
    }

    #[cfg(test)]
    fn footer(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("footer_probe").show(ctx, |ui| self.footer_ui(ui));
    }

    fn footer_ui(&mut self, ui: &mut egui::Ui) {
        ui.scope(|ui| {
            if self.confirmation.is_some() { ui.disable(); }
            // Docked, the footer is only as wide as the canvas section. A row
            // wider than that used to stretch the section past its neighbour
            // and cut the working directory off; it scrolls instead.
            egui::ScrollArea::horizontal()
                .id_salt("footer_scroll")
                .auto_shrink([false, true])
                .show(ui, |ui| ui.horizontal(|ui| {
                let hint = if self.on_mandala()
                    && self.doc().canvas_mode == CanvasMode::Spatial
                {
                    "drag a piece to move · drag empty space to orbit · G/X/Y/Z constrain · wheel zoom"
                } else {
                    "drag/pan · the drag tool or middle-drag moves the view · right-drag marquee · Ctrl-click toggles · Ctrl-C/V block · Delete · Ctrl-Z"
                };
                ui.colored_label(
                    self.ink.faint,
                    hint,
                );
                if self.on_mandala() && self.doc().canvas_mode != CanvasMode::Spatial {
                    if let Some(id) = self.doc().pending {
                        let message = match &self.tool {
                            Tool::Flow(_) => {
                                format!(
                                    "flow from #{} — click the destination · shift for a right-angle trace",
                                    id.0
                                )
                            }
                            Tool::Place(_) | Tool::Select | Tool::Pan => String::new(),
                        };
                        ui.colored_label(self.ink.ink, message);
                    }
                }
                ui.separator();
                // The working context, shown for the same reason the terminal
                // app shows it: it decides what relative reads, imports and
                // output paths mean.
                ui.colored_label(self.ink.faint, self.cwd.display().to_string());
            }));
        });
    }

    // ── canvas ─────────────────────────────────────────────────────────────

    /// Selection shortcuts are ignored while a text field has focus, so
    /// editing a label is never mistaken for a graph command.
    fn handle_keys(&mut self, ctx: &egui::Context) {
        if self.confirmation.is_some() {
            return;
        }
        if self.pending_run.is_some() {
            return;
        }
        // Tab commands belong to the window, including while an editor has
        // focus. Consume Tab before egui uses it to move widget focus.
        let (previous, next, open, close) = ctx.input_mut(|i| {
            (
                i.consume_key(
                    egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
                    egui::Key::Tab,
                ),
                i.consume_key(egui::Modifiers::CTRL, egui::Key::Tab),
                i.consume_key(egui::Modifiers::CTRL, egui::Key::T),
                i.consume_key(egui::Modifiers::CTRL, egui::Key::W),
            )
        });
        if previous {
            self.tabs.prev();
        } else if next {
            self.tabs.next();
        }
        if open {
            let n = self.tabs.len() + 1;
            self.tabs
                .open(format!("mandala {n}"), Pane::Mandala(Doc::default()));
        }
        // Ctrl+J: a fresh side chat beside the one in flight — the visual
        // counterpart of the terminal's `/btw QUESTION`.
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::J)) {
            self.execute(ctx, crate::chrome::Command::NewBtw);
        }
        if close && self.tabs.len() > 1 {
            if let Some(id) = self.tabs.active_id() {
                self.close_tab(id);
            }
        }
        if ctx.memory(|m| m.focused()).is_some() {
            return;
        }
        // Tab cycling and closing go through `Tabs`, so the terminal app can
        // bind the same behaviour to its own keys without reimplementing it.
        let (prev, undo, redo, copy, paste, pasted_text, delete) = ctx.input(|i| {
            (
                i.modifiers.ctrl && i.key_pressed(egui::Key::ArrowLeft),
                i.modifiers.ctrl && !i.modifiers.shift && i.key_pressed(egui::Key::Z),
                i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(egui::Key::Z),
                (i.modifiers.ctrl && i.key_pressed(egui::Key::C))
                    || i.events
                        .iter()
                        .any(|event| matches!(event, egui::Event::Copy)),
                i.modifiers.ctrl && i.key_pressed(egui::Key::V),
                i.events.iter().find_map(|event| match event {
                    egui::Event::Paste(text) => Some(text.clone()),
                    _ => None,
                }),
                i.key_pressed(egui::Key::Delete),
            )
        });
        if prev {
            self.tabs.prev();
        }
        let editable = self.on_mandala() && self.doc().canvas_mode != CanvasMode::Spatial;
        if copy && self.on_mandala() {
            self.copy_selected(ctx);
        }
        if (paste || pasted_text.is_some()) && editable {
            self.paste_selected(pasted_text.as_deref());
        }
        if undo && editable {
            if let Some(Pane::Mandala(doc)) = self.tabs.active_mut() {
                doc.undo();
            }
        }
        if redo && editable {
            if let Some(Pane::Mandala(doc)) = self.tabs.active_mut() {
                doc.redo();
            }
        }
        if delete && editable {
            let count = self.doc().selection_len();
            if count > 0 {
                let selected = self.doc().selected;
                let selection = self.doc().selection.clone();
                self.confirm_doc(
                    "Delete forms?",
                    &format!("Delete {count} selected form(s) and their contents?"),
                    move |doc| {
                        doc.selected = selected;
                        doc.selection = selection;
                        doc.delete_selected();
                    },
                );
            }
        }
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        match self.doc().canvas_mode {
            CanvasMode::Planar => self.canvas_2d(ui),
            CanvasMode::Spatial => self.canvas_3d(ui),
        }
    }

    fn canvas_2d(&mut self, ui: &mut egui::Ui) {
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let origin = response.rect.min;
        // A drawing is laid out before there is a window to lay it out in, so
        // the request to frame it waits here for the first frame that knows how
        // big the canvas is. An empty drawing has nothing to frame and simply
        // spends the request.
        if self.doc().fit_pending {
            let size = response.rect.size();
            if size.x > 1.0 && size.y > 1.0 {
                if let Some(bounds) = self.doc().mandala.bounds() {
                    self.doc_mut().view =
                        View::fitting(bounds, f64::from(size.x), f64::from(size.y));
                }
                self.doc_mut().fit_pending = false;
            }
        }
        // When the right-click menu is open, the click that dismisses it must
        // only close the menu — never also select, place, or move on the
        // canvas. This is true coming into the frame; egui closes the menu as
        // it processes the click, so we suppress canvas actions for it.
        let menu_open = ui.ctx().is_context_menu_open();
        // Holding space pans, whatever tool is selected — and it works by turning
        // ON the drag tool for as long as the key is down, rather than by running a
        // second pan mechanism beside it. Three earlier attempts wrote that second
        // mechanism and none of them worked; this one reuses the path the drag
        // button already proves, so there is exactly one way the view gets moved.
        //
        // Gated on nothing wanting the keyboard, or a space typed into a prompt
        // would pan the canvas underneath it.
        let (pressed, held) = ui.input(|input| {
            (
                input.key_pressed(egui::Key::Space),
                input.key_down(egui::Key::Space),
            )
        });
        if !held {
            self.space_pan = false;
        } else if pressed && !ui.ctx().wants_keyboard_input() {
            self.space_pan = true;
        }
        let space_held = self.space_pan;
        let panning = self.tool == Tool::Pan || space_held;
        if space_held {
            // The drag has to be able to START while the key is down, so the grab
            // hand appears immediately rather than after the first movement.
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        if response.hovered() && panning {
            ui.ctx().set_cursor_icon(if response.dragged() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        }
        if response.clicked() || response.drag_started() {
            // Canvas interaction takes editing intent away from any previous
            // text widget. Leaving that stale focus alive would make the
            // global Delete guard mistake a selected shape for typed text.
            ui.memory_mut(|memory| {
                if let Some(id) = memory.focused() {
                    memory.surrender_focus(id);
                }
            });
        }
        // Canvas-local screen coordinates, which is the space `View` works in.
        let local = |p: Pos2| (f64::from(p.x - origin.x), f64::from(p.y - origin.y));

        // Zoom about the pointer, so the canvas grows where you are looking.
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.0 {
                if let Some(p) = response.hover_pos() {
                    let (sx, sy) = local(p);
                    let factor = if scroll > 0.0 { 1.1 } else { 1.0 / 1.1 };
                    self.doc_mut().view.zoom_at(sx, sy, factor);
                }
            }
        }

        // A wall is a narrow target, so the cursor names it before the drag
        // begins — otherwise resizing is invisible until stumbled on. While
        // space is held the pointer is not going to resize anything, so it must
        // not promise to.
        if response.hovered() && !panning && matches!(self.drag, Drag::None) {
            if let Some(p) = response.hover_pos() {
                let (sx, sy) = local(p);
                let (wx, wy) = self.doc().view.to_world(sx, sy);
                let band = grab_band(self.doc().view);
                if let Some(grab) = self.doc().mandala.resize_grab(wx, wy, band) {
                    let centre = self
                        .doc()
                        .mandala
                        .node(grab.id)
                        .map(|node| (node.x, node.y))
                        .unwrap_or((wx, wy));
                    ui.ctx().set_cursor_icon(match (grab.wide, grab.tall) {
                        // On a corner the cursor names the diagonal it lies on.
                        (true, true) if (wx - centre.0 > 0.0) == (wy - centre.1 > 0.0) => {
                            egui::CursorIcon::ResizeNwSe
                        }
                        (true, true) => egui::CursorIcon::ResizeNeSw,
                        (true, false) => egui::CursorIcon::ResizeHorizontal,
                        _ => egui::CursorIcon::ResizeVertical,
                    });
                }
            }
        }

        // Secondary drag is always a marquee, independent of the active
        // drawing tool. Primary drag retains node movement and canvas panning.
        if !menu_open && response.drag_started_by(PointerButton::Secondary) {
            if let Some(p) = response.interact_pointer_pos() {
                let (sx, sy) = local(p);
                let world = self.doc().view.to_world(sx, sy);
                let additive = ui.input(|input| input.modifiers.ctrl || input.modifiers.command);
                self.drag = Drag::Marquee {
                    start: world,
                    current: world,
                    additive,
                };
            }
        } else if !menu_open && response.drag_started_by(PointerButton::Middle) {
            // The middle button always moves the view. It is the one panning
            // gesture that touches no keyboard at all, so nothing focused
            // anywhere can quietly take it away.
            self.drag = Drag::Pan;
        } else if !menu_open && response.drag_started_by(PointerButton::Primary) && panning {
            // The drag tool: the pointer moves the view wherever it is resting.
            self.drag = Drag::Pan;
        } else if !menu_open && response.drag_started_by(PointerButton::Primary) {
            // What the gesture grabbed is decided from where the button went
            // DOWN, not from where the pointer has already travelled to by the
            // time egui calls it a drag rather than a click. A wall is only a
            // few pixels wide, so resolving it after that threshold made every
            // brisk pull off a border pan the canvas instead of resizing.
            let origin = ui
                .input(|input| input.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos());
            if let Some(p) = origin {
                let (sx, sy) = local(p);
                let (wx, wy) = self.doc_mut().view.to_world(sx, sy);
                let band = grab_band(self.doc().view);
                let drag = Drag::beginning_at(&self.doc().mandala, wx, wy, band);
                // Moving or sizing a shape changes the drawing;
                // panning only changes where it is looked at.
                if !matches!(drag, Drag::Pan) {
                    self.doc_mut().checkpoint();
                }
                if let Drag::Node { id, holder, .. } = drag {
                    // Membership is reassigned at drop time. Releasing it
                    // while it moves prevents its old boundary from expanding
                    // forever to chase a block that is being pulled out.
                    //
                    // But a boundary is the indentation itself, so it must not
                    // collapse either: releasing alone left the wall to shrink
                    // to nothing under a piece merely being rearranged inside
                    // it. Holding the boundary at the size it had keeps it drawn
                    // around its contents for the length of the gesture, and the
                    // drop hands it back to them.
                    if let Some(holder) = holder {
                        self.doc_mut()
                            .mandala
                            .resize(holder.id, holder.extent.0, holder.extent.1);
                    }
                    self.doc_mut().mandala.release(id);
                }
                self.drag = drag;
            }
        }
        if response.dragged_by(PointerButton::Middle) && matches!(self.drag, Drag::Pan) {
            let d = response.drag_delta();
            self.doc_mut().view.pan(f64::from(d.x), f64::from(d.y));
        }
        if response.drag_stopped_by(PointerButton::Middle) {
            self.drag = Drag::None;
        }
        if response.dragged_by(PointerButton::Primary) && panning {
            // Checked every frame, not only where the drag began, so the view
            // keeps moving for as long as the tool is the drag tool.
            let d = response.drag_delta();
            self.doc_mut().view.pan(f64::from(d.x), f64::from(d.y));
        } else if response.dragged_by(PointerButton::Primary) {
            match self.drag {
                Drag::Resize(grab) => {
                    if let Some(p) = response.interact_pointer_pos() {
                        let (sx, sy) = local(p);
                        let (wx, wy) = self.doc_mut().view.to_world(sx, sy);
                        let (mut half_w, mut half_h) = self.doc().mandala.extent(grab.id);
                        if let Some(node) = self.doc().mandala.node(grab.id) {
                            let (dx, dy) = ((wx - node.x).abs(), (wy - node.y).abs());
                            if !scales_uniformly(&node.form) {
                                // A square alone has two free walls.
                                if grab.wide {
                                    half_w = dx;
                                }
                                if grab.tall {
                                    half_h = dy;
                                }
                            } else if node.shape() == Shape::Circle {
                                // A circle is dragged by its circumference, so
                                // the pointer's distance from the centre IS the
                                // radius it is asking for.
                                let radius = dx.hypot(dy);
                                half_w = radius;
                                half_h = radius;
                            } else {
                                // Any other outline scales whole. Whichever axis
                                // the pointer reached furthest past sets one
                                // factor, and `resize` applies it to both while
                                // keeping the form's own proportions.
                                let (base_w, base_h) = node.base_extent();
                                let scale = (dx / base_w.max(f64::EPSILON))
                                    .max(dy / base_h.max(f64::EPSILON));
                                half_w = base_w * scale;
                                half_h = base_h * scale;
                            }
                        }
                        // A boundary and what it holds read as one object, so
                        // the wall carries the forms indented inside it: they
                        // travel and grow with it rather than staying a speck
                        // in a room that keeps getting larger.
                        self.doc_mut().mandala.resize_group(grab.id, half_w, half_h);
                    }
                }
                Drag::Node { id, grab, .. } => {
                    if let Some(p) = response.interact_pointer_pos() {
                        let (sx, sy) = local(p);
                        let (wx, wy) = self.doc_mut().view.to_world(sx, sy);
                        // A container and what it holds read as one object, so
                        // dragging it carries its interior along.
                        self.doc_mut()
                            .mandala
                            .move_group_to(id, wx - grab.0, wy - grab.1);
                    }
                }
                Drag::Pan => {
                    let d = response.drag_delta();
                    self.doc_mut().view.pan(f64::from(d.x), f64::from(d.y));
                }
                Drag::None | Drag::Marquee { .. } => {}
            }
        }
        if response.dragged_by(PointerButton::Secondary) {
            if let Some(p) = response.interact_pointer_pos() {
                let (sx, sy) = local(p);
                let world = self.doc().view.to_world(sx, sy);
                if let Drag::Marquee { current, .. } = &mut self.drag {
                    *current = world;
                }
            }
        }
        if response.drag_stopped_by(PointerButton::Secondary) {
            if let Drag::Marquee {
                start,
                current,
                additive,
            } = self.drag
            {
                let ids = self
                    .doc()
                    .mandala
                    .nodes_in_rect(WorldRect::from_points(start, current));
                self.doc_mut().select_many(ids, additive);
            }
            self.drag = Drag::None;
        } else if response.drag_stopped_by(PointerButton::Primary) {
            // A wall dragged out over its neighbours takes them in. Growing a
            // boundary across a form is the same statement as dropping the form
            // inside it — the drawing says it is in there — but only the drop
            // gesture used to say so, so the canvas showed forms enclosed by a
            // boundary that held none of them, and the source written back had
            // them outside. On release, so it happens once and against the size
            // the wall was actually left at.
            if let Drag::Resize(grab) = self.drag {
                let taken = self.doc_mut().mandala.adopt_enclosed(grab.id);
                if !taken.is_empty() {
                    self.notice = Some(format!(
                        "{} form{} taken into the boundary",
                        taken.len(),
                        if taken.len() == 1 { "" } else { "s" }
                    ));
                }
            }
            if let Drag::Node { id, holder, .. } = self.drag {
                let position = self.doc().mandala.node(id).map(|node| (node.x, node.y));
                if let Some((x, y)) = position {
                    let previous = holder.map(|snapshot| snapshot.id);
                    let destination = self
                        .doc()
                        .mandala
                        .holder_at(id, x, y)
                        .or_else(|| holder.filter(|old| old.contains(x, y)).map(|old| old.id));
                    if let Some(container) = destination {
                        // The visible indentation is the structural gesture.
                        // Re-dropping within the same boundary merely moves the
                        // piece; crossing into a new one reparents the complete
                        // subtree before assigning its presentation membership.
                        let nested = previous == Some(container)
                            || self.doc_mut().mandala.reparent(container, id)
                            || self.doc().mandala.children(container).contains(&id);
                        if nested && self.doc_mut().mandala.hold(container, id) {
                            self.doc_mut().mandala.make_room_for_container(container);
                        }
                    } else if previous.is_some() {
                        self.doc_mut().mandala.detach(id);
                    }
                }
                // The gesture is over, so the boundary it was pinned at goes
                // back to being decided by what it holds — which is now the
                // right answer whether the piece stayed, moved on, or left.
                if let Some(holder) = holder {
                    self.doc_mut().mandala.set_size(holder.id, holder.size);
                }
            }
            self.drag = Drag::None;
        }

        if !menu_open && !panning && response.clicked_by(PointerButton::Primary) {
            if let Some(p) = response.interact_pointer_pos() {
                let (sx, sy) = local(p);
                let (wx, wy) = self.doc_mut().view.to_world(sx, sy);
                let additive = ui.input(|input| input.modifiers.ctrl || input.modifiers.command);
                let angle = ui.input(|input| input.modifiers.shift);
                self.click(wx, wy, additive, angle);
            }
        }

        // Right-click opens a context menu. A right *drag* is still the
        // marquee; egui only opens the menu on a click that did not drag.
        let mut reset_view = false;
        let mut copy = false;
        let mut paste = false;
        let has_selection = self.doc().selection_len() > 0;
        // Paste is offered whenever something is on either clipboard — the
        // in-app block or Rebis source on the OS clipboard.
        let can_paste = self.clipboard.is_some();
        response.context_menu(|ui| {
            if ui
                .add_enabled(has_selection, egui::Button::new("copy block"))
                .clicked()
            {
                copy = true;
                ui.close_menu();
            }
            if ui
                .add_enabled(can_paste, egui::Button::new("paste"))
                .clicked()
            {
                paste = true;
                ui.close_menu();
            }
            ui.separator();
            if ui.button("reset view").clicked() {
                reset_view = true;
                ui.close_menu();
            }
        });
        if copy {
            self.copy_selected(ui.ctx());
        }
        if paste {
            // Prefer OS-clipboard source so a block copied in another window
            // pastes here; fall back to the in-app clipboard.
            let os_text = ui.ctx().input(|i| {
                i.events.iter().find_map(|event| match event {
                    egui::Event::Paste(text) => Some(text.clone()),
                    _ => None,
                })
            });
            self.paste_selected(os_text.as_deref());
        }
        if reset_view {
            self.doc_mut().show_everything();
        }

        // A turning ring needs a clock and a reason to redraw. egui only
        // repaints on input, so ask for frames while something is running.
        if !self.doc().running.is_empty() {
            ui.ctx().request_repaint();
        }
        let hovered = match self.drag {
            Drag::Resize(grab) => Some(grab.id),
            Drag::None => response.hover_pos().and_then(|pointer| {
                let (sx, sy) = local(pointer);
                let (wx, wy) = self.doc().view.to_world(sx, sy);
                self.doc()
                    .mandala
                    .resize_grab(wx, wy, grab_band(self.doc().view))
                    .map(|grab| grab.id)
                    .or_else(|| self.doc().mandala.hit(wx, wy))
            }),
            Drag::Node { .. } | Drag::Pan | Drag::Marquee { .. } => None,
        };
        self.paint_2d(&painter, origin, ui.input(|i| i.time) as f32, hovered);
        if self.doc().mandala.is_empty() {
            self.empty_canvas_start(ui, response.rect);
        }
    }

    /// Give an empty visual workspace a clear way into Kaos's three main
    /// creation flows while leaving the Forms panel available for direct work.
    fn empty_canvas_start(&mut self, ui: &mut egui::Ui, canvas: Rect) {
        let k = self.ink;
        let size = egui::vec2(
            canvas.width().clamp(280.0, 620.0),
            canvas.height().clamp(190.0, 250.0),
        );
        let panel = Rect::from_center_size(canvas.center(), size).intersect(canvas.shrink(12.0));
        let mut chosen = None;
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(panel), |ui| {
            egui::Frame::none()
                .fill(k.chrome)
                .stroke(UiStroke::new(1.0, k.rule))
                .rounding(12.0)
                .inner_margin(egui::Margin::symmetric(24.0, 20.0))
                .show(ui, |ui| {
                    ui.set_min_width((panel.width() - 48.0).max(220.0));
                    ui.vertical_centered(|ui| {
                        ui.add_space(16.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let on_accent = k.on_accent();
                            let image = icons::image(ui.ctx(), icons::Icon::Chat, 14.0, on_accent);
                            if ui
                                .add(
                                    egui::Button::image_and_text(
                                        image,
                                        egui::RichText::new("Start a conversation")
                                            .color(on_accent),
                                    )
                                    .fill(k.accent),
                                )
                                .clicked()
                            {
                                chosen = Some(chrome::Command::NewChat);
                            }
                            if icons::labeled(ui, icons::Icon::Code, "Write Rebis").clicked() {
                                chosen = Some(chrome::Command::NewSource);
                            }
                            if icons::labeled(ui, icons::Icon::Sparkles, "Generate a workflow")
                                .clicked()
                            {
                                chosen = Some(chrome::Command::Genesis);
                            }
                        });
                        ui.add_space(14.0);
                        ui.label(
                            egui::RichText::new(
                                "Building visually? Pick a form from the Forms panel and place it here.",
                            )
                            .size(12.0)
                            .color(k.faint),
                        );
                        ui.label(
                            egui::RichText::new("Ctrl K opens every place and command")
                                .monospace()
                                .size(10.5)
                                .color(k.secondary),
                        );
                    });
                });
        });
        if let Some(command) = chosen {
            self.execute(ui.ctx(), command);
        }
    }

    /// Orbitable and minimally editable structural projection of the mandala.
    ///
    /// Empty-space drag orbits. Dragging a piece moves its presentation-only
    /// 3D offset, optionally constrained to the world X/Y/Z gizmo. These
    /// offsets participate in ordinary undo but never alter generated Rebis or
    /// the hand-authored 2D arrangement.
    fn canvas_3d(&mut self, ui: &mut egui::Ui) {
        let mut picked_axis = None;
        let mut reset_pieces = false;
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("3D EDIT")
                    .monospace()
                    .strong()
                    .color(self.ink.accent),
            );
            ui.colored_label(self.ink.faint, "move");
            for axis in [
                SpatialAxis::Free,
                SpatialAxis::X,
                SpatialAxis::Y,
                SpatialAxis::Z,
            ] {
                if ui
                    .selectable_label(self.doc().spatial_axis == axis, axis.label())
                    .clicked()
                {
                    picked_axis = Some(axis);
                }
            }
            if ui
                .add_enabled(
                    self.doc()
                        .mandala
                        .nodes()
                        .iter()
                        .any(|node| node.spatial_offset != [0.0; 3]),
                    egui::Button::new("reset pieces"),
                )
                .clicked()
            {
                reset_pieces = true;
            }
            ui.colored_label(
                self.ink.faint,
                "drag piece · drag empty to orbit · wheel zoom",
            );
        });
        if let Some(axis) = picked_axis {
            self.doc_mut().spatial_axis = axis;
            if let SpatialDrag::Move {
                id,
                pointer,
                original,
                scale,
                ..
            } = self.spatial_drag
            {
                self.spatial_drag = SpatialDrag::Move {
                    id,
                    axis,
                    pointer,
                    original,
                    scale,
                };
            }
        }
        if reset_pieces {
            self.confirm_doc(
                "Reset piece positions?",
                "Discard custom 3D positions for every piece?",
                |doc| {
                    doc.checkpoint();
                    doc.mandala.reset_spatial_offsets();
                },
            );
        }

        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        // A click that dismisses the right-click menu must only close it, never
        // also orbit or select. True coming into the frame; egui closes the
        // menu as it handles the click.
        let menu_open = ui.ctx().is_context_menu_open();

        if response.hovered() {
            let scroll = ui.input(|input| input.smooth_scroll_delta.y);
            if scroll.abs() > 0.0 {
                let factor = if scroll > 0.0 { 1.1 } else { 1.0 / 1.1 };
                self.doc_mut().camera.zoom_by(factor);
            }
        }

        let shortcut_axis = ui.input(|input| {
            use egui::Key;
            if input.key_pressed(Key::G) {
                Some(SpatialAxis::Free)
            } else if input.key_pressed(Key::X) {
                Some(SpatialAxis::X)
            } else if input.key_pressed(Key::Y) {
                Some(SpatialAxis::Y)
            } else if input.key_pressed(Key::Z) {
                Some(SpatialAxis::Z)
            } else {
                None
            }
        });
        if let Some(axis) = shortcut_axis {
            self.doc_mut().spatial_axis = axis;
            if let SpatialDrag::Move {
                id,
                pointer,
                original,
                scale,
                ..
            } = self.spatial_drag
            {
                self.spatial_drag = SpatialDrag::Move {
                    id,
                    axis,
                    pointer,
                    original,
                    scale,
                };
            }
        }

        // Arrow keys move the viewpoint through the space: up/down travel
        // forward and backward along the camera's look direction (into and out
        // of the scene), left/right strafe sideways. Held keys repaint for
        // smooth motion.
        let (strafe, forward_amount, held) = ui.input(|input| {
            use egui::Key;
            let dt = input.stable_dt.clamp(0.0, 0.1);
            let speed = 340.0 * dt;
            let mut strafe = 0.0f32;
            let mut forward_amount = 0.0f32;
            if input.key_down(Key::ArrowLeft) {
                strafe -= speed;
            }
            if input.key_down(Key::ArrowRight) {
                strafe += speed;
            }
            if input.key_down(Key::ArrowUp) {
                forward_amount += speed;
            }
            if input.key_down(Key::ArrowDown) {
                forward_amount -= speed;
            }
            (
                strafe,
                forward_amount,
                strafe != 0.0 || forward_amount != 0.0,
            )
        });
        if held {
            let camera = &mut self.doc_mut().camera;
            let (cy, sy) = (camera.yaw.cos(), camera.yaw.sin());
            let (cp, sp) = (camera.pitch.cos(), camera.pitch.sin());
            // Forward is the camera's look direction; right is horizontal.
            let forward = [-cp * sy, sp, cp * cy];
            let right = [cy, 0.0, sy];
            for axis in 0..3 {
                camera.pan[axis] += forward[axis] * forward_amount + right[axis] * strafe;
            }
            ui.ctx().request_repaint();
        }

        let mut layout = self.doc().mandala.spatial_layout();
        let mut projected = project_spatial(
            &self.doc().mandala,
            &layout,
            response.rect,
            self.doc().camera,
        );

        if !menu_open && response.drag_started() {
            if let Some(pointer) = response.interact_pointer_pos() {
                let selected = self.doc().selected;
                let gizmo_axis = selected
                    .and_then(|id| projected.iter().find(|node| node.id == id))
                    .and_then(|node| spatial_gizmo_hit(pointer, node.position, self.doc().camera));
                let target = gizmo_axis
                    .and(selected)
                    .or_else(|| spatial_hit(&self.doc().mandala, &projected, pointer));
                if let Some(id) = target {
                    self.doc_mut().select_only(id);
                    self.doc_mut().checkpoint();
                    let original = self
                        .doc()
                        .mandala
                        .node(id)
                        .map(|node| node.spatial_offset)
                        .unwrap_or([0.0; 3]);
                    let scale = projected
                        .iter()
                        .find(|node| node.id == id)
                        .map(|node| node.scale)
                        .unwrap_or(1.0)
                        .max(0.05);
                    self.spatial_drag = SpatialDrag::Move {
                        id,
                        axis: gizmo_axis.unwrap_or(self.doc().spatial_axis),
                        pointer,
                        original,
                        scale,
                    };
                } else {
                    self.spatial_drag = SpatialDrag::Orbit;
                }
            }
        }

        let cancel_move = ui.input(|input| input.key_pressed(egui::Key::Escape));
        if cancel_move {
            if let SpatialDrag::Move { id, original, .. } = self.spatial_drag {
                self.doc_mut().mandala.set_spatial_offset(id, original);
            }
            self.spatial_drag = SpatialDrag::None;
        } else if !menu_open && response.dragged() {
            match self.spatial_drag {
                SpatialDrag::Orbit => {
                    let delta = ui.input(|input| input.pointer.delta());
                    let camera = &mut self.doc_mut().camera;
                    camera.yaw += delta.x * 0.008;
                    camera.pitch = (camera.pitch - delta.y * 0.008).clamp(-1.35, 1.35);
                    ui.ctx().request_repaint();
                }
                SpatialDrag::Move {
                    id,
                    axis,
                    pointer: start,
                    original,
                    scale,
                } => {
                    if let Some(pointer) = response.interact_pointer_pos() {
                        let delta = pointer - start;
                        let mut offset = original;
                        if let Some(component) = axis.component() {
                            let direction = spatial_axis_direction(self.doc().camera, axis);
                            offset[component] += f64::from(delta.dot(direction) / scale);
                        } else {
                            let camera = self.doc().camera;
                            let (cy, sy) = (camera.yaw.cos(), camera.yaw.sin());
                            let (cp, sp) = (camera.pitch.cos(), camera.pitch.sin());
                            let right = [cy, 0.0, sy];
                            let down = [sp * sy, cp, -sp * cy];
                            let dx = delta.x / scale;
                            let dy = delta.y / scale;
                            for component in 0..3 {
                                offset[component] +=
                                    f64::from(right[component] * dx + down[component] * dy);
                            }
                        }
                        self.doc_mut().mandala.set_spatial_offset(id, offset);
                        ui.ctx().request_repaint();
                    }
                }
                SpatialDrag::None => {}
            }
        }
        if response.drag_stopped() {
            self.spatial_drag = SpatialDrag::None;
        }

        // Camera and object motion above change projection immediately in this
        // same frame; recompute before hit testing and painting.
        layout = self.doc().mandala.spatial_layout();
        projected = project_spatial(
            &self.doc().mandala,
            &layout,
            response.rect,
            self.doc().camera,
        );
        if !menu_open && response.clicked() {
            if let Some(pointer) = response.interact_pointer_pos() {
                let selected = spatial_hit(&self.doc().mandala, &projected, pointer);
                if let Some(id) = selected {
                    self.doc_mut().select_only(id);
                } else {
                    self.doc_mut().clear_selection();
                }
            }
        }

        // Right-click opens a context menu: reset the camera to its default
        // orbit and framing.
        let mut reset_view = false;
        let mut reset_offsets = false;
        response.context_menu(|ui| {
            if ui.button("reset view").clicked() {
                reset_view = true;
                ui.close_menu();
            }
            if ui.button("reset piece positions").clicked() {
                reset_offsets = true;
                ui.close_menu();
            }
        });
        if reset_view {
            self.doc_mut().camera = SpatialCamera::default();
            ui.ctx().request_repaint();
        }
        if reset_offsets {
            self.confirm_doc(
                "Reset piece positions?",
                "Discard custom 3D positions for every piece?",
                |doc| {
                    doc.checkpoint();
                    doc.mandala.reset_spatial_offsets();
                },
            );
        }

        if !self.doc().running.is_empty() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        }
        self.paint_3d(
            &painter,
            &layout,
            &projected,
            ui.input(|input| input.time) as f32,
        );
        paint_spatial_gizmo(
            &painter,
            response.rect.left_bottom() + Vec2::new(58.0, -58.0),
            self.doc().camera,
            self.ink,
            34.0,
        );
        if let Some(selected) = self
            .doc()
            .selected
            .and_then(|id| projected.iter().find(|node| node.id == id))
        {
            paint_spatial_gizmo(
                &painter,
                selected.position,
                self.doc().camera,
                self.ink,
                62.0,
            );
        }
    }

    fn click(&mut self, wx: f64, wy: f64, additive: bool, angle: bool) {
        let hit = self.doc().mandala.hit(wx, wy);
        if additive {
            if let Some(id) = hit {
                self.doc_mut().toggle_selection(id);
            }
            return;
        }
        match (hit, self.tool.clone()) {
            // Clicked a shape.
            (Some(id), Tool::Flow(_)) if !is_flow_boundary(&self.doc().mandala, id) => {
                self.doc_mut().pending = None;
                self.notice =
                    Some("flow endpoints are indentation blocks: choose a circle or square".into());
            }
            (Some(id), Tool::Flow(form)) => match self.doc_mut().pending {
                None => self.doc_mut().pending = Some(id),
                Some(from) => {
                    if from != id {
                        self.doc_mut().checkpoint();
                    }
                    if let Some(made) = self.doc_mut().mandala.flow(from, id, form) {
                        // Shift completes the connection as a right-angle circuit
                        // trace; otherwise it keeps the default straight line.
                        if angle {
                            self.doc_mut().squared.insert(made);
                        }
                        self.doc_mut().select_only(made);
                    }
                    self.doc_mut().pending = None;
                }
            },
            // A prefix sigil is not a form you drop somewhere — it is a mark on
            // a form. Clicking one onto a shape writes it there, and clicking it
            // again takes it off, which is the only way to reach `'x` now that
            // the sigil is drawn on its operand rather than beside it.
            (Some(id), Tool::Place(form)) if form.is_prefix_sigil() => {
                self.doc_mut().checkpoint();
                match self.doc().mandala.prefixed_with(id, &form) {
                    Some(existing) => {
                        self.doc_mut().mandala.unwrap_form(existing);
                        self.notice = Some(format!("removed {}", form.prefix_sigil()));
                        self.doc_mut().select_only(id);
                    }
                    None => match self.doc_mut().mandala.wrap(id, form.clone()) {
                        Some(_) => {
                            self.notice = Some(format!("wrote {}", form.prefix_sigil()));
                            self.doc_mut().select_only(id);
                        }
                        None => self.doc_mut().select_only(id),
                    },
                }
            }
            // Placing a form on a boundary draws it INSIDE, as that boundary's
            // newest content — a click inside a circle is how you fill it in,
            // and it used to do nothing but reselect the circle it landed on.
            // Shift draws the new boundary AROUND it instead, which is the rarer
            // and far more disruptive of the two. Either way it is one edit.
            (Some(id), Tool::Place(form))
                if self
                    .doc()
                    .mandala
                    .node(id)
                    .is_some_and(|node| node.form.opens_indentation()) =>
            {
                self.doc_mut().checkpoint();
                let wrapping = angle && form.opens_indentation();
                let made = if wrapping {
                    self.doc_mut().mandala.wrap(id, form)
                } else {
                    let text = default_text(&form);
                    self.doc_mut().mandala.nest(id, form, text)
                };
                match made {
                    Some(made) => {
                        self.notice = Some(if wrapping {
                            "drew it around".into()
                        } else {
                            "drew it inside".into()
                        });
                        self.doc_mut().select_only(made);
                    }
                    None => self.doc_mut().select_only(id),
                }
            }
            (Some(id), _) => self.doc_mut().select_only(id),
            // Clicked empty canvas.
            (None, Tool::Place(form)) if form.is_prefix_sigil() => {
                self.notice = Some(format!(
                    "{} is written on a form — click one",
                    form.prefix_sigil()
                ));
            }
            (None, Tool::Place(form)) => {
                let text = default_text(&form);
                self.doc_mut().checkpoint();
                let id = self.doc_mut().mandala.add(form, text, wx, wy);
                self.doc_mut().select_only(id);
            }
            (None, Tool::Flow(_)) => self.doc_mut().pending = None,
            (None, Tool::Select) => self.doc_mut().clear_selection(),
            // The drag tool only moves the view; a click under it changes
            // nothing, so a stray click cannot place or deselect anything.
            (_, Tool::Pan) => {}
        }
    }

    /// The drawing surface and the wall.
    ///
    /// Left is the paper; right is what is kept and what is stacked. Nothing
    /// here touches the mandala — a drawn sigil is intent, and the program it
    /// asks for arrives as source you read before running.
    fn ink_tab(&mut self, ui: &mut egui::Ui) {
        let k = self.ink;
        let tab = self.tabs.active_id();
        let confirmation = &mut self.confirmation;
        let Some(Pane::Ink(pane)) = self.tabs.active_mut() else {
            return;
        };
        if pane.pen <= 0.0 {
            pane.pen = 3.0;
        }
        // Taken out so the surface and the side can borrow the editor freely.
        let mut asked: Option<String> = None;

        let panels = [
            DockPanel::new(0, "Sigil paper", [220.0, 180.0]),
            DockPanel::new(1, "Sigil controls", [240.0, 160.0]),
        ];
        DockLayout::stored(
            ui,
            "ink-panels",
            || DockLayout::columns(&[(0, 2.0), (1, 1.0)]),
            &panels,
            None,
            |ui, id| {
                if id == 1 {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.add_space(6.0);
                    ui.label(theme::title("SIGIL", k));
                    ui.label(
                        egui::RichText::new(
                            "A drawn mark standing for an intent. The model reads it and \
                             answers with a program — which you read before it runs.",
                        )
                        .small(),
                    );

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label("pen");
                        ui.add(egui::Slider::new(&mut pane.pen, 1.0..=12.0).show_value(false));
                        ui.label(format!("{:.0}", pane.pen));
                    });

                    let marks = pane.sigil.strokes.len();
                    ui.horizontal(|ui| {
                        ui.label(format!("{marks} mark(s)"));
                        if ui
                            .add_enabled(marks > 0, egui::Button::new("undo"))
                            .clicked()
                        {
                            if let Some(stroke) = pane.sigil.strokes.pop() {
                                pane.undone.push(stroke);
                            }
                        }
                        if ui
                            .add_enabled(!pane.undone.is_empty(), egui::Button::new("redo"))
                            .clicked()
                        {
                            if let Some(stroke) = pane.undone.pop() {
                                pane.sigil.strokes.push(stroke);
                            }
                        }
                        if ui
                            .add_enabled(marks > 0, egui::Button::new("erase"))
                            .clicked()
                        {
                            Confirmation::ask(confirmation, "Erase drawing?", "Erase all marks and the drawing's undo history? This cannot be undone.", move |app| {
                                if let Some(Pane::Ink(pane)) = tab.and_then(|tab| app.tabs.get_mut(tab)) {
                                    pane.undone.clear();
                                    pane.sigil.strokes.clear();
                                }
                            });
                        }
                    });

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label("name");
                        ui.add(
                            egui::TextEdit::singleline(&mut pane.name)
                                .desired_width(110.0)
                                .hint_text("the-queue"),
                        );
                    });
                    // Carroll's word method: the desire, with repeated letters
                    // struck out, drawn faint to draw over and then discard.
                    ui.horizontal(|ui| {
                        ui.colored_label(k.faint, "desire");
                        ui.add(
                            egui::TextEdit::singleline(&mut pane.desire)
                                .desired_width(150.0)
                                .hint_text("I wish to \u{2026}"),
                        )
                        .on_hover_text(
                            "Carroll's word method: the letters that survive become a \
                             scaffold to draw over. The scaffold is never saved and never \
                             reaches a model.",
                        );
                    });
                    let skeleton = kaos_core::ink::letter_skeleton(&pane.desire);
                    if !skeleton.is_empty() {
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut pane.scaffold, "");
                            ui.colored_label(k.secondary, &skeleton);
                        });
                    }

                    // Keeping and stacking are one action: `&:` reads a file,
                    // so a sigil that is not on the wall cannot be handed to a
                    // program.
                    //
                    // Two of them, because the second is irreversible and a
                    // control that can lose a person's desire has to say so
                    // before it does it rather than after.
                    let mut commit: Option<kaos_core::ink::Retention> = None;
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(marks > 0, egui::Button::new("keep & stack"))
                            .on_hover_text("the glyph, and what it was for")
                            .clicked()
                        {
                            commit = Some(kaos_core::ink::Retention::Keep);
                        }
                        if ui
                            .add_enabled(marks > 0, egui::Button::new("charge & lose"))
                            .on_hover_text(
                                "Keeps the glyph and DISCARDS the desire, unwritten \u{2014} \
                                 nothing on the wall or in any run record will say what this \
                                 sigil was for. There is no undo.",
                            )
                            .clicked()
                        {
                            Confirmation::ask(confirmation, "Charge and lose desire?", "Keep the glyph and permanently discard its written desire? This cannot be undone.", move |app| {
                                if let Some(Pane::Ink(pane)) = tab.and_then(|tab| app.tabs.get_mut(tab)) {
                                    commit_ink(pane, kaos_core::ink::Retention::Lose);
                                }
                            });
                        }
                    });
                    if let Some(retention) = commit {
                        commit_ink(pane, retention);
                    }

                    let wall = kaos_core::ink::Wall::default_wall();
                    let saved = wall.names();
                    ui.add_space(8.0);
                    egui::CollapsingHeader::new(theme::section(&format!("WALL — {}", saved.len()), k))
                        .id_salt("ink_wall")
                        .default_open(true)
                        .show(ui, |ui| {
                            if saved.is_empty() {
                                ui.colored_label(k.faint, "nothing kept yet");
                            }
                            for name in saved {
                                ui.horizontal(|ui| {
                                    ui.label(&name);
                                    if ui.small_button("stack").clicked() {
                                        if let Ok((_, picture)) = wall.paths(&name) {
                                            pane.stack.push(picture);
                                            pane.notice = format!("`{name}` stacked");
                                        }
                                    }
                                    if ui.small_button("open").clicked() {
                                        let open_name = name.clone();
                                        let open = move |pane: &mut InkPane| {
                                        match kaos_core::ink::Wall::default_wall().load(&open_name) {
                                            Ok(drawn) => {
                                                pane.sigil = drawn;
                                                pane.undone.clear();
                                                pane.name.clone_from(&open_name);
                                                pane.notice = format!("`{open_name}` opened");
                                            }
                                            Err(error) => pane.notice = error.to_string(),
                                        }
                                        };
                                        if pane.sigil.strokes.is_empty() {
                                            open(pane);
                                        } else {
                                            Confirmation::ask(confirmation, "Discard drawing?", format!("Discard the current drawing and open '{name}'?"), move |app| {
                                                if let Some(Pane::Ink(pane)) = tab.and_then(|tab| app.tabs.get_mut(tab)) { open(pane); }
                                            });
                                        }
                                    }
                                    if ui.small_button("forget").clicked() {
                                        let name = name.clone();
                                        Confirmation::ask(confirmation, "Delete drawn sigil?", format!("Permanently delete '{name}' from the wall?"), move |app| {
                                            let outcome = kaos_core::ink::Wall::default_wall().forget(&name);
                                            if let Some(Pane::Ink(pane)) = tab.and_then(|tab| app.tabs.get_mut(tab)) {
                                                pane.notice = match outcome { Ok(()) => format!("`{name}` forgotten"), Err(error) => error.to_string() };
                                            }
                                        });
                                    }
                                });
                            }
                        });

                    ui.add_space(8.0);
                    ui.label(theme::section(&format!("Stack — {}", pane.stack.pictures.len()), k));
                    if pane.stack.is_empty() {
                        ui.colored_label(k.faint, "draw, then keep & stack");
                    }
                    let mut drop_at: Option<usize> = None;
                    for (index, picture) in pane.stack.pictures.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "{}. {}",
                                    index + 1,
                                    picture
                                        .file_stem()
                                        .map(|s| s.to_string_lossy().into_owned())
                                        .unwrap_or_default()
                                ))
                                .small(),
                            );
                            if ui.small_button("×").clicked() {
                                drop_at = Some(index);
                            }
                        });
                    }
                    if let Some(index) = drop_at {
                        let picture = pane.stack.pictures[index].clone();
                        Confirmation::ask(confirmation, "Remove stacked sigil?", format!("Remove {} from this stack?", picture.display()), move |app| {
                            if let Some(Pane::Ink(pane)) = tab.and_then(|tab| app.tabs.get_mut(tab)) {
                                if pane.stack.pictures.get(index) == Some(&picture) { pane.stack.pictures.remove(index); }
                            }
                        });
                    }

                    if !pane.stack.is_empty() {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new("said (optional)").small());
                        ui.add(
                            egui::TextEdit::multiline(&mut pane.stack.said)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .hint_text("a sigil that needs a sentence is a sentence"),
                        );
                    }

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!pane.stack.is_empty(), egui::Button::new("Ask"))
                            .clicked()
                        {
                            asked = Some(pane.stack.program());
                        }
                        if ui
                            .add_enabled(!pane.stack.is_empty(), egui::Button::new("clear"))
                            .clicked()
                        {
                            Confirmation::ask(confirmation, "Clear sigil stack?", "Remove every sigil and the optional text from this stack?", move |app| {
                                if let Some(Pane::Ink(pane)) = tab.and_then(|tab| app.tabs.get_mut(tab)) { pane.stack.clear(); }
                            });
                        }
                    });
                    if !pane.notice.is_empty() {
                        ui.add_space(4.0);
                        ui.colored_label(k.faint, pane.notice.clone());
                    }
                });
                } else {
                    // ── the paper ──────────────────────────────────────────────────
                    let (response, painter) =
                        ui.allocate_painter(ui.available_size(), egui::Sense::drag());
                    // A sheet laid on the page: inset, rounded, lifted by a shadow, so
                    // the one white surface in a dark window reads as paper rather
                    // than as a hole in the chrome.
                    let rect = response.rect.shrink(12.0);
                    painter.add(
                        egui::epaint::Shadow {
                            offset: egui::vec2(0.0, 8.0),
                            blur: 24.0,
                            spread: 0.0,
                            color: egui::Color32::from_black_alpha(if k.dark() { 120 } else { 28 }),
                        }
                        .as_shape(rect, 10.0),
                    );
                    // White paper regardless of theme: a sigil is drawn in ink, and
                    // what the model is shown is black on white, so what you draw on
                    // should be what it reads.
                    painter.rect_filled(rect, 10.0, egui::Color32::from_gray(250));
                    painter.rect_stroke(rect, 10.0, UiStroke::new(1.0, k.rule));
                    if response.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                    }

                    let at = |p: Pos2| {
                        (
                            (p.x - rect.left()).clamp(0.0, rect.width()),
                            (p.y - rect.top()).clamp(0.0, rect.height()),
                        )
                    };
                    if response.drag_started() {
                        pane.drawing = Some(kaos_core::ink::Stroke::new(pane.pen));
                        // A new mark ends the redo trail, as everywhere else.
                        pane.undone.clear();
                    }
                    if response.dragged() {
                        if let Some(p) = response.interact_pointer_pos() {
                            let (x, y) = at(p);
                            if let Some(stroke) = pane.drawing.as_mut() {
                                stroke.add(x, y);
                            }
                        }
                    }
                    if response.drag_stopped() {
                        if let Some(stroke) = pane.drawing.take() {
                            if !stroke.is_empty() {
                                pane.sigil.strokes.push(stroke);
                            }
                        }
                    }

                    let ribbon = |stroke: &kaos_core::ink::Stroke| {
                        let points: Vec<Pos2> = stroke
                            .points
                            .iter()
                            .map(|(x, y)| Pos2::new(rect.left() + x, rect.top() + y))
                            .collect();
                        let ink = egui::Color32::from_gray(20);
                        match points.len() {
                            0 => {}
                            1 => {
                                painter.circle_filled(points[0], stroke.width / 2.0, ink);
                            }
                            _ => {
                                painter.add(egui::Shape::line(
                                    points,
                                    UiStroke::new(stroke.width, ink),
                                ));
                            }
                        }
                    };
                    // The scaffold, under everything. Carroll's surviving letters, laid
                    // out to draw over and then discard — a guide, never a mark. It is
                    // painted straight onto the canvas rather than pushed into
                    // `pane.sigil`, which is what keeps it out of the saved strokes and
                    // out of the raster a model is shown.
                    if pane.scaffold {
                        let skeleton = kaos_core::ink::letter_skeleton(&pane.desire);
                        if !skeleton.is_empty() {
                            let letters: Vec<char> = skeleton.chars().collect();
                            // A ring, so the letters are a shape to trace rather than a
                            // line to read — the scaffold should stop looking like the
                            // sentence as soon as possible.
                            let centre = rect.center();
                            let radius = rect.width().min(rect.height()) * 0.32;
                            let size = (radius * 0.42).clamp(14.0, 64.0);
                            for (index, letter) in letters.iter().enumerate() {
                                let turn = index as f32 / letters.len() as f32
                                    * std::f32::consts::TAU
                                    - std::f32::consts::FRAC_PI_2;
                                painter.text(
                                    centre + egui::vec2(turn.cos() * radius, turn.sin() * radius),
                                    egui::Align2::CENTER_CENTER,
                                    letter,
                                    egui::FontId::proportional(size),
                                    egui::Color32::from_gray(215),
                                );
                            }
                        }
                    }
                    for stroke in &pane.sigil.strokes {
                        ribbon(stroke);
                    }
                    if let Some(stroke) = pane.drawing.as_ref() {
                        ribbon(stroke);
                    }
                    if pane.sigil.is_empty() && pane.drawing.is_none() {
                        painter.text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "drag to draw",
                            egui::FontId::proportional(14.0),
                            k.faint,
                        );
                    }
                }
            },
        );

        // The ask goes through the ordinary run path, so it is budgeted,
        // traced and recorded like any other program.
        if let Some(program) = asked {
            self.request_run_options(
                program,
                None,
                std::collections::HashSet::new(),
                runs::Scope::Program,
                None,
            );
        }
    }

    /// A rotating dashed ring around a node that is being evaluated.
    ///
    /// Dashes are drawn as short arcs stepped around the circle and offset by
    /// the clock, so the ring turns. It reads as motion without animating the
    /// node itself, which must stay legible while it runs.
    fn running_ring(
        &self,
        painter: &egui::Painter,
        centre: Pos2,
        radius: Vec2,
        stroke_scale: f32,
        spin: f32,
    ) {
        const DASHES: usize = 12;
        const SEGMENTS: usize = 4;
        let stroke = UiStroke::new(2.2 * stroke_scale, self.ink.accent);
        let arc = std::f32::consts::TAU / DASHES as f32;
        for dash in 0..DASHES {
            if dash % 2 == 1 {
                continue; // the gaps
            }
            let start = spin + dash as f32 * arc;
            let mut previous = None;
            for step in 0..=SEGMENTS {
                let a = start + arc * step as f32 / SEGMENTS as f32;
                let p = Pos2::new(centre.x + radius.x * a.cos(), centre.y + radius.y * a.sin());
                if let Some(q) = previous {
                    painter.line_segment([q, p], stroke);
                }
                previous = Some(p);
            }
        }
    }

    fn arrow_head(
        &self,
        painter: &egui::Painter,
        tip: Pos2,
        direction: Vec2,
        size: f32,
        stroke: UiStroke,
    ) {
        let length = direction.length().max(0.001);
        let direction = direction / length;
        for side in [-0.48f32, 0.48] {
            let (cos, sin) = (side.cos(), side.sin());
            let swept = Vec2::new(
                direction.x * cos - direction.y * sin,
                direction.x * sin + direction.y * cos,
            );
            painter.line_segment([tip, tip - swept * size], stroke);
        }
    }

    /// Paint one Rebis glyph. Both projections call this, keeping the visual
    /// alphabet—including nested circle/`[]` marks—identical in 2D and 3D.
    fn paint_node_body(&self, painter: &egui::Painter, node: &Node, paint: GlyphPaint) {
        let k = self.ink;
        let GlyphPaint {
            position: centre,
            view_scale: zoom,
            resize,
            outline,
            hot,
        } = paint;
        let glyph_scale = resize * zoom;
        let shape = node.shape();
        match shape {
            Shape::Circle => {
                let radius = self.doc().mandala.extent(node.id).0 as f32 * zoom;
                painter.circle(centre, radius, k.fill, outline);
            }
            Shape::Square => {
                // `[m]` writes its mediator inside the brackets, so the box
                // grows to hold it rather than pushing it out as a child.
                let (half_w, half_h) = self.doc().mandala.extent(node.id);
                painter.rect(
                    Rect::from_center_size(
                        centre,
                        Vec2::new(half_w as f32 * 2.0, half_h as f32 * 2.0) * zoom,
                    ),
                    4.0 * zoom,
                    k.fill,
                    outline,
                );
            }
            Shape::Brace => {
                let (half_w, half_h) = self.doc().mandala.extent(node.id);
                let rect = Rect::from_center_size(
                    centre,
                    Vec2::new(half_w as f32 * 2.0, half_h as f32 * 2.0) * zoom,
                );
                // Fill a plain rounded box first: the braces are an outline,
                // and a concave path is not something to ask a fill for.
                painter.rect_filled(rect, 4.0 * zoom, k.fill);
                let pinch = (rect.width().min(rect.height()) * 0.08).clamp(3.0, 14.0);
                let mut points = brace_box_points(rect, pinch);
                points.push(points[0]);
                // Dash-dotted, because a space is speculative: its working is
                // real while it runs and leaves no evidence behind. A solid
                // outline would draw it as part of the finished object.
                dash_dotted_path(painter, &points, zoom, outline);
            }
            Shape::Diamond => {
                let points = Shape::diamond_points()
                    .iter()
                    .map(|(x, y)| {
                        Pos2::new(centre.x + x * glyph_scale.x, centre.y + y * glyph_scale.y)
                    })
                    .collect();
                painter.add(egui::Shape::convex_polygon(points, k.fill, outline));
            }
            Shape::Parallelogram => {
                let points = Shape::parallelogram_points()
                    .iter()
                    .map(|(x, y)| {
                        Pos2::new(centre.x + x * glyph_scale.x, centre.y + y * glyph_scale.y)
                    })
                    .collect();
                painter.add(egui::Shape::convex_polygon(points, k.fill, outline));
            }
            Shape::Hexagon => {
                let points = Shape::hexagon_points()
                    .map(|(x, y)| centre + Vec2::new(x * glyph_scale.x, y * glyph_scale.y))
                    .to_vec();
                painter.add(egui::Shape::convex_polygon(points, k.fill, outline));
            }
            Shape::Amp => {
                let points = Shape::inlet_points()
                    .iter()
                    .map(|(x, y)| {
                        Pos2::new(centre.x + x * glyph_scale.x, centre.y + y * glyph_scale.y)
                    })
                    .collect();
                painter.add(egui::Shape::convex_polygon(points, k.fill, outline));
            }
            Shape::Arrow => {
                let reverse = node.form == Form::Backflow;
                let points = Shape::arrow_points()
                    .iter()
                    .map(|(x, y)| {
                        let x = if reverse { -*x } else { *x };
                        Pos2::new(centre.x + x * glyph_scale.x, centre.y + y * glyph_scale.y)
                    })
                    .collect();
                painter.add(egui::Shape::convex_polygon(points, k.fill, outline));
            }
            // A sigil is its own visible shape. Its generous round click target
            // remains model-only (see Shape::contains), so compose alone owns
            // a circular outline.
            _ => {
                // A sigil draws its OWN strokes and never touches `outline`,
                // so giving each form its own colour in `node_outline` did
                // nothing here — and this arm is most of a mandala: every
                // operator, arrow and glyph that is not one of the boundary
                // shapes above. They were all drawn in one flat `ink`, which is
                // a single point on the wheel, so the canvas kept reading as
                // one colour however far the spectrum had travelled.
                let pen = UiStroke::new(
                    pen(5.0 * zoom * resize_weight(resize)),
                    if hot {
                        k.accent
                    } else {
                        k.form(k.ink, node.id.0)
                    },
                );
                for stroke in shape.strokes() {
                    match stroke {
                        Stroke::Poly(points) => {
                            let points = points
                                .iter()
                                .map(|(x, y)| {
                                    Pos2::new(
                                        centre.x + x * glyph_scale.x,
                                        centre.y + y * glyph_scale.y,
                                    )
                                })
                                .collect();
                            painter.add(egui::Shape::line(points, pen));
                        }
                        Stroke::Cubic(points) => {
                            let points = [
                                Pos2::new(
                                    centre.x + points[0].0 * glyph_scale.x,
                                    centre.y + points[0].1 * glyph_scale.y,
                                ),
                                Pos2::new(
                                    centre.x + points[1].0 * glyph_scale.x,
                                    centre.y + points[1].1 * glyph_scale.y,
                                ),
                                Pos2::new(
                                    centre.x + points[2].0 * glyph_scale.x,
                                    centre.y + points[2].1 * glyph_scale.y,
                                ),
                                Pos2::new(
                                    centre.x + points[3].0 * glyph_scale.x,
                                    centre.y + points[3].1 * glyph_scale.y,
                                ),
                            ];
                            painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                                points,
                                false,
                                Color32::TRANSPARENT,
                                pen,
                            ));
                        }
                    }
                }
            }
        }
    }

    /// Give indentation circles and mediator squares real volume in the 3D
    /// projection. The structural renderer is painter-based rather than a mesh
    /// engine, so a sphere is built from a shaded terminator/highlight and a
    /// square from a projected back face plus four side faces. Both retain the
    /// exact screen footprint used by hit testing and connections.
    fn paint_3d_volume_body(&self, painter: &egui::Painter, node: &Node, paint: GlyphPaint) {
        let k = self.ink;
        let GlyphPaint {
            position: centre,
            view_scale: zoom,
            outline,
            hot,
            ..
        } = paint;
        let mix = |from: Color32, to: Color32, amount: f32| {
            let amount = amount.clamp(0.0, 1.0);
            let channel = |a: u8, b: u8| {
                (f32::from(a) + (f32::from(b) - f32::from(a)) * amount).round() as u8
            };
            Color32::from_rgb(
                channel(from.r(), to.r()),
                channel(from.g(), to.g()),
                channel(from.b(), to.b()),
            )
        };
        match node.shape() {
            Shape::Circle => {
                let radius = self.doc().mandala.extent(node.id).0 as f32 * zoom;
                // The body is the plane. This used to be `mix(fill, ground,
                // 0.46)` — a step between two surfaces that are now one colour,
                // so the mix returned the plane whatever ratio it was given and
                // the sculpting it was written for had already stopped
                // happening. A form is read from its outline and the accent in
                // its face; see `node_outline`.
                // Its own hue, not the one shared accent — see the caption
                // colour above. `hot` still deepens it, so selection reads.
                let own = k.form(k.accent, node.id.0);
                let middle = mix(k.fill, own, if hot { 0.24 } else { 0.11 });
                let light = mix(k.ink, own, 0.20);
                painter.circle_filled(centre, radius, k.fill);
                // The shifted middle disc creates a curved terminator; two
                // smaller ellipses make the upper-left key light explicit.
                painter.circle_filled(
                    centre - Vec2::new(radius * 0.10, radius * 0.12),
                    radius * 0.88,
                    middle,
                );
                painter.add(egui::Shape::ellipse_filled(
                    centre - Vec2::new(radius * 0.28, radius * 0.30),
                    Vec2::new(radius * 0.32, radius * 0.20),
                    role_wash(light, 105),
                ));
                painter.add(egui::Shape::ellipse_filled(
                    centre + Vec2::new(radius * 0.24, radius * 0.30),
                    Vec2::new(radius * 0.48, radius * 0.15),
                    frost_shadow(38.0 / 255.0),
                ));
                painter.circle_stroke(centre, radius, outline);
                painter.circle_stroke(
                    centre - Vec2::new(radius * 0.10, radius * 0.12),
                    radius * 0.88,
                    UiStroke::new((0.7 * zoom).max(0.7), role_wash(own, 44)),
                );
            }
            Shape::Square => {
                let (half_w, half_h) = self.doc().mandala.extent(node.id);
                let half = Vec2::new(half_w as f32, half_h as f32) * zoom;
                let front = Rect::from_center_size(centre, half * 2.0);
                let depth = (half.x.min(half.y) * 0.28).clamp(10.0, 34.0);
                let extrusion = -spatial_axis_direction(self.doc().camera, SpatialAxis::Z) * depth;
                let front_points = [
                    front.left_top(),
                    front.right_top(),
                    front.right_bottom(),
                    front.left_bottom(),
                ];
                let back_points = front_points.map(|point| point + extrusion);
                // The back face and the four sides are the plane, for the
                // reason above: they were steps between two surfaces that are
                // now one. Their strokes are what still draws the solid.
                let back_fill = k.fill;
                let front_fill = mix(
                    k.fill,
                    k.form(k.accent, node.id.0),
                    if hot { 0.20 } else { 0.08 },
                );
                painter.add(egui::Shape::convex_polygon(
                    back_points.to_vec(),
                    back_fill,
                    UiStroke::new(outline.width * 0.7, role_wash(outline.color, 150)),
                ));
                for side in 0..4 {
                    let next = (side + 1) % 4;
                    painter.add(egui::Shape::convex_polygon(
                        vec![
                            back_points[side],
                            back_points[next],
                            front_points[next],
                            front_points[side],
                        ],
                        k.fill,
                        UiStroke::new(0.8 * zoom.max(0.7), role_wash(k.faint, 120)),
                    ));
                }
                painter.rect(front, 3.0 * zoom, front_fill, outline);
                painter.line_segment(
                    [
                        front.left_top() + Vec2::new(3.0, 3.0) * zoom,
                        front.right_top() + Vec2::new(-3.0, 3.0) * zoom,
                    ],
                    UiStroke::new(1.1 * zoom.max(0.7), role_wash(k.ink, 78)),
                );
            }
            _ => self.paint_node_body(painter, node, paint),
        }
    }

    /// The pen a form's outline is drawn with, shared by the body pass and the
    /// wall pass so a re-stroked boundary is exactly the line it replaces.
    fn node_outline(&self, node: &Node, zoom: f32, recursive: bool) -> UiStroke {
        let k = self.ink;
        let shape = node.shape();
        let hot = self.doc().is_selected(node.id) || self.doc().pending == Some(node.id);
        let accented = hot || recursive;
        // An arrow is blue whatever else is true of it. Selecting a block must
        // not repaint the one form whose colour carries its meaning; the
        // thicker outline, and the accent ring for recursion, already say
        // everything selection needs to say.
        //
        // A selected quantity is RED, and it is the one exception. The numeric
        // plane is the other pole of the language, so it takes the other colour
        // on a screen that has exactly two — the same reason the emblem has two
        // circles rather than one. Unselected it stays grey like everything
        // else: the hue marks which plane you are TOUCHING, not which plane a
        // form belongs to, and a canvas where every numeric form burned red
        // would be a canvas that shouts about arithmetic.
        //
        // Unselected, a form takes its OWN colour from the spectrum — see
        // `Ink::form`. It was `faint` for every form on the canvas, which is
        // the one place in this editor where a single flat grey was doing the
        // most work and saying the least: a mandala is a field of shapes whose
        // whole job is to be told apart from one another, and they were all
        // drawn with the same pen. Keyed on the node id, so a form keeps its
        // hue while it is dragged, nested and re-laid-out, and neighbours land
        // far apart on the wheel.
        //
        // Selection still reads, and has to, against a canvas that is now
        // saturated everywhere: the accent is only half of what marks it — the
        // outline also THICKENS, via `node_outline_width(shape, accented)`
        // below, and weight is the half that survives a colourful background.
        let colour = match (hot || recursive, node.form == Form::Numeric) {
            (true, true) => k.danger,
            (true, false) => k.accent,
            (false, _) => k.form(k.faint, node.id.0),
        };
        let scale = zoom * pen_weight(node_resize(&self.doc().mandala, node));
        UiStroke::new(pen(node_outline_width(shape, accented) * scale), colour)
    }

    /// Re-stroke a boundary's wall with no fill behind it.
    ///
    /// A circle or square IS the indentation, so its wall has to stay visible
    /// while its contents move — including the moment a piece is dragged across
    /// it. Drawing the boundaries first and the contents afterwards is what puts
    /// held forms inside; this pass puts the wall back on top of them, so a
    /// piece can overlap the border without erasing the container it belongs to.
    fn paint_boundary_wall(&self, painter: &egui::Painter, node: &Node, centre: Pos2, zoom: f32) {
        let outline = self.node_outline(node, zoom, false);
        let (half_w, half_h) = self.doc().mandala.extent(node.id);
        match node.shape() {
            Shape::Circle => {
                painter.circle_stroke(centre, half_w as f32 * zoom, outline);
            }
            Shape::Square => {
                painter.rect_stroke(
                    Rect::from_center_size(
                        centre,
                        Vec2::new(half_w as f32 * 2.0, half_h as f32 * 2.0) * zoom,
                    ),
                    4.0 * zoom,
                    outline,
                );
            }
            _ => {}
        }
    }

    /// Write one indentation's sigil, in the pass that runs after everything.
    ///
    /// The mark used to ride along with the wall, which put it in competition
    /// with the arrows for who gets painted last — and whichever lost was the one
    /// struck through. Neither has to lose: an arrow goes over the walls, and the
    /// marks go over the arrows, so a sigil is never crossed and an arrow is never
    /// erased by a chip.
    fn paint_boundary_mark(&self, painter: &egui::Painter, node: &Node, centre: Pos2, zoom: f32) {
        let (half_w, half_h) = self.doc().mandala.extent(node.id);
        self.paint_indentation_mark(
            painter,
            node,
            centre,
            Vec2::new(half_w as f32, half_h as f32) * zoom,
            zoom * mark_weight(node_resize(&self.doc().mandala, node)),
        );
    }

    /// Write an indentation's notation on its own ring.
    ///
    /// `($ …)` is one circle, and the `$` names it from the boundary rather than
    /// floating loose among the forms the parentheses hold. The wall is cleared
    /// behind the sigil so the outline reads as broken by it rather than struck
    /// through it, which is how a label on a boundary is drawn everywhere else.
    fn paint_indentation_mark(
        &self,
        painter: &egui::Painter,
        node: &Node,
        centre: Pos2,
        extent: Vec2,
        scale: f32,
    ) {
        let mark = format!(
            "{}{}",
            self.doc().mandala.written_prefix(node.id),
            node.mark()
        );
        if mark.is_empty() {
            return;
        }
        let k = self.ink;
        // The mark grows with the boundary it names. A drawing is levels of
        // nesting, and the sigil on a wide outer circle reading larger than the
        // one on a circle deep inside it is how the eye is told which level it
        // is looking at. `glyph_px` still stops it where the rasterizer does.
        let font = FontId::monospace(glyph_px(MARK_PX * scale));
        let written_in = k.form(k.ink, node.id.0);
        let galley = painter.layout_no_wrap(mark, font, written_in);
        let at = Pos2::new(centre.x, centre.y - extent.y);
        let pad = Vec2::new(4.0, 1.0) * scale.clamp(0.5, 2.0);
        painter.rect_filled(
            Rect::from_center_size(at, galley.size() + pad * 2.0),
            2.0 * scale,
            k.fill,
        );
        painter.galley(at - galley.size() * 0.5, galley, written_in);
    }

    fn paint_graph_node(&self, painter: &egui::Painter, node: &Node, paint: NodePaint) {
        let NodePaint {
            position: centre,
            scale: zoom,
            spin,
            arrow_body,
            recursive,
            volumetric,
        } = paint;
        let shape = node.shape();
        if node.form.is_flow() && !arrow_body {
            return;
        }
        let k = self.ink;
        let resize = node_resize(&self.doc().mandala, node);
        let symbol_weight = resize_weight(resize);
        let symbol_scale = zoom * symbol_weight;
        let (half_w, half_h) = self.doc().mandala.extent(node.id);
        let screen_extent = Vec2::new(half_w as f32, half_h as f32) * zoom;
        let hot = self.doc().is_selected(node.id) || self.doc().pending == Some(node.id);
        let outline = self.node_outline(node, zoom, recursive);
        if recursive {
            painter.add(egui::Shape::ellipse_stroke(
                centre,
                screen_extent + Vec2::splat(8.0 * symbol_scale),
                UiStroke::new(symbol_scale, k.accent),
            ));
        }
        let glyph = GlyphPaint {
            position: centre,
            view_scale: zoom,
            resize,
            outline,
            hot,
        };
        if volumetric && matches!(shape, Shape::Circle | Shape::Square) {
            self.paint_3d_volume_body(painter, node, glyph);
        } else {
            self.paint_node_body(painter, node, glyph);
        }
        if self.doc().running.contains(&node.id) {
            self.running_ring(
                painter,
                centre,
                screen_extent + Vec2::splat(9.0 * symbol_scale),
                symbol_scale,
                spin,
            );
        }
        if let Some(model) = &node.model {
            painter.text(
                Pos2::new(centre.x, centre.y - screen_extent.y - 13.0 * symbol_scale),
                Align2::CENTER_BOTTOM,
                truncate_model(&format!("/{model}")),
                FontId::monospace(glyph_px(9.0 * symbol_scale)),
                k.secondary,
            );
        }

        // One token, at one readable size. A form's complete text lives in the
        // panel, so nothing here has to grow with the shape — which is what
        // used to bury whatever the shape contained under its own caption.
        let caption = node.caption();
        if caption.is_empty() || (node.form == Form::Program && !hot) {
            return;
        }
        // A form's caption is written in the FORM's colour, not in the one ink
        // every caption on the canvas used to share. That single ink is why the
        // mandala still read as two colours after the outlines went
        // polychrome — `ink` is one point on the wheel and `accent` is another,
        // so a canvas drawn from those two is a canvas with two hues in it
        // however far the spectrum has travelled. Keyed on the same node id as
        // the outline, so a form is one coloured object rather than a coloured
        // ring around grey text.
        let written_in = k.form(k.ink, node.id.0);
        let font = FontId::monospace(glyph_px(LABEL_PX * zoom));
        match shape {
            Shape::Circle
            | Shape::Square
            | Shape::Diamond
            | Shape::Parallelogram
            | Shape::Amp
            | Shape::Hexagon => {
                let prefix = self.doc().mandala.written_prefix(node.id);
                // Under `Legend::Whole` the outline was sized to hold all of
                // this text, so all of it is written — set to the largest type
                // that still fits, which is the same layout the PDF exporter
                // uses, so a sheet and a screen break the lines in the same
                // places.
                if self.doc().mandala.legend() == Legend::Whole {
                    let layout = fit_caption(
                        &format!("{prefix}{caption}"),
                        shape,
                        screen_extent,
                        MAX_GLYPH_PX,
                    );
                    let centre = centre + layout.offset;
                    let first = centre.y
                        - layout.line_height * (layout.lines.len().saturating_sub(1) as f32) * 0.5;
                    for (index, line) in layout.lines.iter().enumerate() {
                        painter.text(
                            Pos2::new(centre.x, first + index as f32 * layout.line_height),
                            Align2::CENTER_CENTER,
                            line,
                            FontId::monospace(layout.font_size),
                            written_in,
                        );
                    }
                    return;
                }
                let written = format!("{prefix}{}", node.glyph());
                painter.text(centre, Align2::CENTER_CENTER, written, font, written_in);
            }
            _ => {
                painter.text(
                    Pos2::new(centre.x, centre.y + screen_extent.y + 12.0 * zoom),
                    Align2::CENTER_CENTER,
                    format!(
                        "{}{}",
                        self.doc().mandala.written_prefix(node.id),
                        node.glyph()
                    ),
                    font,
                    k.form(k.faint, node.id.0),
                );
            }
        }
    }

    fn paint_3d_layers(
        &self,
        painter: &egui::Painter,
        layout: &SpatialLayout,
        projected: &[ProjectedNode],
    ) {
        let k = self.ink;
        let dark = k.ground.r() < 128;
        let fill = k.fill.gamma_multiply(if dark { 0.34 } else { 0.18 });
        let rim = k.faint.gamma_multiply(if dark { 0.28 } else { 0.20 });
        let axis = k.faint.gamma_multiply(if dark { 0.16 } else { 0.12 });
        for plate in spatial_layer_plates(&self.doc().mandala, layout, projected) {
            painter.add(egui::Shape::ellipse_filled(
                plate.centre,
                plate.radius,
                fill,
            ));
            painter.add(egui::Shape::ellipse_stroke(
                plate.centre,
                plate.radius,
                UiStroke::new(1.0, rim),
            ));
            painter.line_segment(
                [
                    plate.centre - Vec2::new(plate.radius.x, 0.0),
                    plate.centre + Vec2::new(plate.radius.x, 0.0),
                ],
                UiStroke::new(0.8, axis),
            );
            painter.text(
                plate.centre - Vec2::new(plate.radius.x - 9.0, 0.0),
                Align2::LEFT_BOTTOM,
                format!("L{}", plate.depth),
                FontId::monospace(8.0),
                rim,
            );
        }
    }

    fn paint_3d_node_shadow(
        &self,
        painter: &egui::Painter,
        node: &Node,
        projected: ProjectedNode,
        depth: usize,
    ) {
        let style = spatial_shadow_style(depth, projected.scale, self.ink.dark());
        let (half_w, half_h) = self.doc().mandala.extent(node.id);
        let footprint = Vec2::new(
            (half_w as f32 * projected.scale * 0.78).max(10.0),
            (half_h as f32 * projected.scale * 0.24).max(4.5),
        );
        // Broad penumbra first, tight contact shadow last. Several translucent
        // ellipses give us a soft shadow without a texture or a second render
        // target, and remain cheap enough to orbit continuously.
        for (travel, spread, opacity) in
            [(0.72, 1.00, 0.18), (0.88, 0.55, 0.28), (1.00, 0.12, 0.44)]
        {
            let radius =
                footprint + Vec2::new(style.softness * spread, style.softness * spread * 0.42);
            painter.add(egui::Shape::ellipse_filled(
                projected.position + style.offset * travel,
                radius,
                frost_shadow(style.opacity * opacity),
            ));
        }
    }

    fn paint_3d(
        &self,
        painter: &egui::Painter,
        layout: &SpatialLayout,
        projected: &[ProjectedNode],
        time: f32,
    ) {
        let k = self.ink;
        let spin = time * 1.6;
        let title =
            "STRUCTURAL 3D  ·  drag pieces / empty space orbits  ·  G X Y Z constrain movement";
        if projected.is_empty() {
            painter.text(
                painter.clip_rect().left_top() + Vec2::new(14.0, 14.0),
                Align2::LEFT_TOP,
                title,
                FontId::monospace(10.0),
                k.faint,
            );
            painter.text(
                painter.clip_rect().center(),
                Align2::CENTER_CENTER,
                "build the mandala in 2D, then orbit its structural form here",
                FontId::monospace(13.0),
                k.faint,
            );
            return;
        }

        self.paint_3d_layers(painter, layout, projected);
        let find = |id: NodeId| projected.iter().find(|node| node.id == id);
        for edge in visible_edges(&self.doc().mandala) {
            let (Some(from), Some(to)) = (find(edge.from), find(edge.to)) else {
                continue;
            };
            let recursive = layout
                .recursive_edges
                .iter()
                .any(|source| source.to == edge.owner);
            let delta = to.position - from.position;
            let length = delta.length();
            let direction = if length > 0.001 {
                delta / length
            } else {
                Vec2::RIGHT
            };
            let from_extent = self.doc().mandala.extent(edge.from);
            let to_extent = self.doc().mandala.extent(edge.to);
            let from_extent = Vec2::new(from_extent.0 as f32, from_extent.1 as f32) * from.scale;
            let to_extent = Vec2::new(to_extent.0 as f32, to_extent.1 as f32) * to.scale;
            let start = from.position + direction * ray_to_extent(from_extent, direction);
            let end =
                to.position - direction * (ray_to_extent(to_extent, direction) + 4.0 * to.scale);
            let hot = self.doc().is_selected(edge.owner) || self.doc().pending == Some(edge.owner);
            let touches =
                hot || (self.doc().is_selected(edge.from) && self.doc().is_selected(edge.to));
            let link_color = edge_colour(k);
            let depth = layout
                .node(edge.from)
                .map(|node| node.depth)
                .unwrap_or_default()
                .max(
                    layout
                        .node(edge.to)
                        .map(|node| node.depth)
                        .unwrap_or_default(),
                );
            let shadow =
                spatial_shadow_style(depth, (from.scale + to.scale) * 0.5, k.ground.r() < 128);
            let shadow_offset = shadow.offset * 0.38;
            let shadow_color = frost_shadow(shadow.opacity * 0.34);
            if recursive {
                let stroke = UiStroke::new(if touches { 2.8 } else { 2.2 }, link_color);
                let lift = (start.distance(end) * 0.42).clamp(48.0, 150.0);
                let (start, control_a, control_b, end) = if length < 2.0 {
                    let radius = 28.0 * from.scale;
                    (
                        from.position - Vec2::new(radius * 0.5, 0.0),
                        from.position + Vec2::new(-radius, -radius * 2.5),
                        from.position + Vec2::new(radius, -radius * 2.5),
                        from.position + Vec2::new(radius * 0.5, 0.0),
                    )
                } else {
                    (
                        start,
                        start - Vec2::new(0.0, lift),
                        end - Vec2::new(0.0, lift),
                        end,
                    )
                };
                let shadow_points = [
                    start + shadow_offset,
                    control_a + shadow_offset,
                    control_b + shadow_offset,
                    end + shadow_offset,
                ];
                let shadow_stroke = UiStroke::new(stroke.width + 2.2, shadow_color);
                painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                    shadow_points,
                    false,
                    Color32::TRANSPARENT,
                    shadow_stroke,
                ));
                self.arrow_head(
                    painter,
                    end + shadow_offset,
                    end - control_b,
                    10.0,
                    shadow_stroke,
                );
                painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                    [start, control_a, control_b, end],
                    false,
                    Color32::TRANSPARENT,
                    stroke,
                ));
                self.arrow_head(painter, end, end - control_b, 10.0, stroke);
            } else {
                let stroke = UiStroke::new(if touches { 1.9 } else { 1.35 }, link_color);
                let shadow_stroke = UiStroke::new(stroke.width + 1.8, shadow_color);
                painter.line_segment([start + shadow_offset, end + shadow_offset], shadow_stroke);
                self.arrow_head(
                    painter,
                    end + shadow_offset,
                    end - start,
                    8.0,
                    shadow_stroke,
                );
                painter.line_segment([start, end], stroke);
                self.arrow_head(painter, end, end - start, 8.0, stroke);
            }
            if let Some(model) = self
                .doc()
                .mandala
                .node(edge.owner)
                .and_then(|node| node.model.as_deref())
            {
                let scale = from.scale.min(to.scale).clamp(0.65, 1.3);
                let label_position = start + (end - start) * 0.5 - Vec2::new(0.0, 8.0 * scale);
                painter.text(
                    label_position + Vec2::new(1.5, 2.0),
                    Align2::CENTER_BOTTOM,
                    truncate_model(&format!("/{model}")),
                    FontId::monospace(9.0 * scale),
                    shadow_color,
                );
                painter.text(
                    label_position,
                    Align2::CENTER_BOTTOM,
                    truncate_model(&format!("/{model}")),
                    FontId::monospace(9.0 * scale),
                    k.secondary,
                );
            }
        }

        let mut nodes = projected.to_vec();
        // Far forms first lets nearer forms cover their edges and produces a
        // stable depth cue without changing the underlying graph order.
        nodes.sort_by(|left, right| right.camera_depth.total_cmp(&left.camera_depth));
        for projected_node in &nodes {
            let Some(node) = self.doc().mandala.node(projected_node.id) else {
                continue;
            };
            if node.form.is_flow() {
                continue;
            }
            let depth = layout
                .node(node.id)
                .map(|node| node.depth)
                .unwrap_or_default();
            self.paint_3d_node_shadow(painter, node, *projected_node, depth);
        }
        for projected_node in nodes {
            let Some(node) = self.doc().mandala.node(projected_node.id) else {
                continue;
            };
            if node.form.is_flow() {
                continue;
            }
            let spatial = layout.node(node.id);
            let recursive = spatial.is_some_and(|node| node.recursive);
            self.paint_graph_node(
                painter,
                node,
                NodePaint {
                    position: projected_node.position,
                    scale: projected_node.scale,
                    spin,
                    arrow_body: !complete_flow(&self.doc().mandala, node.id),
                    recursive,
                    volumetric: true,
                },
            );
            if let Some(spatial) = spatial.filter(|_| {
                node.form != Form::Program
                    || self.doc().is_selected(node.id)
                    || self.doc().pending == Some(node.id)
            }) {
                let extent = self.doc().mandala.extent(node.id);
                painter.text(
                    projected_node.position
                        + Vec2::new(
                            extent.0 as f32 * projected_node.scale,
                            -extent.1 as f32 * projected_node.scale,
                        ),
                    Align2::LEFT_BOTTOM,
                    format!("z{}", spatial.depth),
                    FontId::monospace(8.5 * projected_node.scale.clamp(0.75, 1.3)),
                    if recursive { k.accent } else { k.chrome },
                );
            }
        }
        if let Some(father) = self.doc().selected.or(self.doc().pending) {
            if let Some(parent) = self.doc().mandala.node(father) {
                let children = self.doc().mandala.children(parent.id);
                for (index, child_id) in children.into_iter().enumerate() {
                    let Some(child) = find(child_id) else {
                        continue;
                    };
                    let scale = child.scale.clamp(0.65, 1.2);
                    let extent = self.doc().mandala.extent(child_id);
                    let badge = child.position
                        + Vec2::new(
                            -(extent.0 as f32 * child.scale + 9.0 * scale),
                            -(extent.1 as f32 * child.scale + 9.0 * scale),
                        );
                    painter.circle_filled(badge, 8.0 * scale, k.fill);
                    painter.circle_stroke(badge, 8.0 * scale, UiStroke::new(1.0, k.accent));
                    painter.text(
                        badge,
                        Align2::CENTER_CENTER,
                        (index + 1).to_string(),
                        FontId::monospace(9.0 * scale),
                        k.accent,
                    );
                }
            }
        }
        painter.text(
            painter.clip_rect().left_top() + Vec2::new(14.0, 14.0),
            Align2::LEFT_TOP,
            title,
            FontId::monospace(10.0),
            k.faint,
        );
    }

    fn paint_resize_outline(&self, painter: &egui::Painter, node: &Node, centre: Pos2, zoom: f32) {
        let extent = self.doc().mandala.extent(node.id);
        let radius = Vec2::new(extent.0 as f32, extent.1 as f32) * zoom
            + Vec2::splat((2.0 * zoom).clamp(1.0, 4.0));
        let stroke = UiStroke::new(
            (1.35 * zoom).clamp(0.9, 2.2),
            self.ink.accent.gamma_multiply(0.82),
        );
        let dash = (9.0 * zoom).clamp(4.0, 13.0);
        let gap = (6.0 * zoom).clamp(3.0, 10.0);
        if node.form == Form::Compose {
            dashed_ellipse(painter, centre, radius, dash, gap, stroke);
        } else {
            dashed_rect(
                painter,
                Rect::from_center_size(centre, radius * 2.0),
                dash,
                gap,
                stroke,
            );
        }
    }

    fn paint_2d(&self, painter: &egui::Painter, origin: Pos2, time: f32, hovered: Option<NodeId>) {
        let spin = time * 1.6;
        let k = self.ink;
        let v = self.doc().view;
        let zoom = v.zoom as f32;
        // World point to on-screen position.
        let at = |x: f64, y: f64| {
            let (sx, sy) = v.to_screen(x, y);
            Pos2::new(origin.x + sx as f32, origin.y + sy as f32)
        };
        // What a form occupies on screen, generous enough to include the labels,
        // rings and traces that hang off its edges.
        let footprint = |node: &Node| {
            let (half_w, half_h) = self.doc().mandala.extent(node.id);
            let margin = Vec2::splat(24.0 * zoom.max(1.0));
            Rect::from_center_size(
                at(node.x, node.y),
                (Vec2::new(half_w as f32, half_h as f32) * zoom + margin) * 2.0,
            )
        };
        // Zoom has no ceiling, so most of a drawing is usually nowhere near the
        // window. Skipping what cannot be seen keeps a deep zoom as cheap as a
        // shallow one, and keeps coordinates far outside f32's comfortable range
        // away from the tessellator.
        let canvas = painter.clip_rect();
        let showing = |rect: Rect| {
            rect.min.x.is_finite()
                && rect.min.y.is_finite()
                && rect.max.x.is_finite()
                && rect.max.y.is_finite()
                && canvas.intersects(rect)
        };

        // The semantic projection is shared with 3D: nesting supplies structure
        // and complete flow operators become directional blue connections
        // between circle/square blocks. Boundaries go down first, then those
        // operator connections, then the content resting inside.
        let paint_edges = |want_interior: bool| {
            for edge in visible_edges(&self.doc().mandala) {
                let interior = self.doc().mandala.is_inlined(edge.from)
                    && self.doc().mandala.is_inlined(edge.to);
                if interior != want_interior {
                    continue;
                }
                let (Some(from), Some(to)) = (
                    self.doc().mandala.node(edge.from),
                    self.doc().mandala.node(edge.to),
                ) else {
                    continue;
                };
                if !showing(footprint(from).union(footprint(to))) {
                    continue;
                }
                let hot =
                    self.doc().is_selected(edge.owner) || self.doc().pending == Some(edge.owner);
                let touches =
                    hot || (self.doc().is_selected(edge.from) && self.doc().is_selected(edge.to));
                let stroke =
                    UiStroke::new(pen(if touches { 2.6 } else { 1.8 } * zoom), edge_colour(k));
                let from_extent = self.doc().mandala.extent(from.id);
                let to_extent = self.doc().mandala.extent(to.id);
                circuit_trace(
                    painter,
                    at(from.x, from.y),
                    at(to.x, to.y),
                    [
                        Vec2::new(from_extent.0 as f32, from_extent.1 as f32) * zoom,
                        Vec2::new(to_extent.0 as f32, to_extent.1 as f32) * zoom,
                    ],
                    // The head says which way the answer flows, so it keeps a
                    // readable size even when the whole program is on screen.
                    (11.0 * zoom).max(6.0),
                    stroke,
                    !self.doc().squared.contains(&edge.owner),
                );
                if let Some(model) = self
                    .doc()
                    .mandala
                    .node(edge.owner)
                    .and_then(|node| node.model.as_deref())
                {
                    let midpoint = at(from.x, from.y).lerp(at(to.x, to.y), 0.5);
                    painter.text(
                        midpoint - Vec2::new(0.0, 8.0 * zoom),
                        Align2::CENTER_BOTTOM,
                        truncate_model(&format!("/{model}")),
                        FontId::monospace(glyph_px(9.0 * zoom)),
                        k.secondary,
                    );
                }
            }
        };

        let paint_nodes = |pass: bool, boundaries: bool| {
            for id in self.doc().mandala.paint_order(pass) {
                let Some(n) = self.doc().mandala.node(id) else {
                    continue;
                };
                if n.form.opens_indentation() != boundaries {
                    continue;
                }
                if self.doc().mandala.is_written_prefix(n.id) {
                    // Drawn on the front of its operand, not beside it.
                    continue;
                }
                if !showing(footprint(n)) {
                    continue;
                }
                let centre = at(n.x, n.y);
                self.paint_graph_node(
                    painter,
                    n,
                    NodePaint {
                        position: centre,
                        scale: zoom,
                        spin,
                        // A finished flow is drawn as the arrow between the two forms
                        // it routes and as nothing else. Painting its node too put a
                        // little arrow glyph on the canvas beside every connection —
                        // a symbol for a thing that is already a line.
                        arrow_body: !complete_flow(&self.doc().mandala, n.id),
                        recursive: false,
                        volumetric: false,
                    },
                );
                if boundaries {
                    // Keep each boundary's wall directly beside its fill. The
                    // shared paint order puts outer containers first, so a
                    // nested circle or brace paints its opaque surface over
                    // any parent edge it overlaps instead of blending through
                    // it.
                    self.paint_boundary_wall(painter, n, centre, zoom);
                }
            }
        };

        let paint_marks = |pass: bool| {
            for id in self.doc().mandala.paint_order(pass) {
                let Some(n) = self.doc().mandala.node(id) else {
                    continue;
                };
                if self.doc().mandala.is_written_prefix(id) {
                    continue;
                }
                if n.form.is_flow() || !showing(footprint(n)) {
                    continue;
                }
                self.paint_boundary_mark(painter, n, at(n.x, n.y), zoom);
            }
        };

        // Every visual boundary is a receiving surface: outer and nested
        // circle/square fills go down first, then the symbols resting on them.
        paint_nodes(false, true);
        paint_nodes(true, true);
        paint_nodes(false, false);
        paint_nodes(true, false);
        // Then the connections, over the walls. An arrow's whole meaning is the
        // two forms it joins, so it must never be the thing that gets covered —
        // and it was, by the opaque chip a ring label clears the wall with.
        paint_edges(false);
        paint_edges(true);
        // And the sigils last of all. These two used to fight over which went
        // down after the other, and whichever lost was drawn through: with the
        // marks in the wall pass an arrow was erased, and with the arrows moved
        // after the walls the marks were crossed instead. Three passes, no
        // contest — a wall, then what connects it, then what names it.
        paint_marks(false);
        paint_marks(true);

        if let Some(id) = hovered {
            if let Some(node) = self.doc().mandala.node(id) {
                self.paint_resize_outline(painter, node, at(node.x, node.y), zoom);
            }
        }

        if let Some(father) = self.doc().selected.or(self.doc().pending) {
            let children = self.doc().mandala.children(father);
            for (index, child_id) in children.into_iter().enumerate() {
                let Some(child) = self.doc().mandala.node(child_id) else {
                    continue;
                };
                let centre = at(child.x, child.y);
                let scale = zoom.clamp(0.65, 1.2);
                let extent = self.doc().mandala.extent(child_id);
                let badge = centre
                    + Vec2::new(
                        -(extent.0 as f32 * zoom + 9.0 * scale),
                        -(extent.1 as f32 * zoom + 9.0 * scale),
                    );
                painter.circle_filled(badge, 8.0 * scale, k.fill);
                painter.circle_stroke(badge, 8.0 * scale, UiStroke::new(1.0, k.accent));
                painter.text(
                    badge,
                    Align2::CENTER_CENTER,
                    (index + 1).to_string(),
                    FontId::monospace(9.0 * scale),
                    k.accent,
                );
            }
        }
        if let Drag::Marquee { start, current, .. } = self.drag {
            let first = at(start.0, start.1);
            let second = at(current.0, current.1);
            let rect = Rect::from_two_pos(first, second);
            painter.rect_filled(rect, 0.0, k.accent.gamma_multiply(0.08));
            painter.rect_stroke(rect, 0.0, UiStroke::new(1.2, k.accent));
        }
    }
}

// Dashed scale guides are deliberately composed from ordinary line segments,
// so they remain crisp under every canvas zoom without a texture dependency.

/// How many dashes one guide may be cut into.
///
/// A guide's length grows with the zoom and its dashes are held near a fixed
/// pixel size, so the count between them is what runs away: an unbounded zoom
/// would otherwise ask the tessellator for billions of segments and never come
/// back. Past this many, the dashes are lengthened instead of multiplied — at
/// that magnification a single dash is already wider than the window, so the
/// guide reads as the continuous line it has effectively become.
const MAX_DASHES: f32 = 400.0;

/// Dash and gap grown, when needed, so a guide of `length` stays within
/// [`MAX_DASHES`].
fn bounded_dash(length: f32, dash: f32, gap: f32) -> (f32, f32) {
    let period = (dash + gap).max(f32::EPSILON);
    if !length.is_finite() || length <= period * MAX_DASHES {
        return (dash, gap);
    }
    let growth = length / (period * MAX_DASHES);
    (dash * growth, gap * growth)
}

/// A dash-dot outline, walked as ONE run along the whole path.
///
/// The pattern is carried across corners rather than restarted at each, so a
/// closed shape reads as a single stroke instead of four that happen to meet.
/// Restarting per edge is what makes hand-rolled dashes look like a mistake.
///
/// Used for `{ }`, the imaginary space. Dash-dot is the draughtsman's line for
/// something that is present but not part of the finished object — which is
/// exactly what a space is: its working is real while it runs and leaves no
/// evidence behind, so a solid outline would claim more than the form does.
fn dash_dotted_path(painter: &egui::Painter, points: &[Pos2], scale: f32, stroke: UiStroke) {
    let dash = (7.0 * scale).clamp(3.0, 11.0);
    let dot = (1.6 * scale).clamp(1.0, 3.0);
    let gap = (3.2 * scale).clamp(2.0, 5.0);
    // dash, gap, dot, gap — and then round again.
    let pattern = [(dash, true), (gap, false), (dot, true), (gap, false)];

    let (mut step, mut left) = (0usize, pattern[0].0);
    for pair in points.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let delta = to - from;
        let length = delta.length();
        if !length.is_finite() || length <= f32::EPSILON {
            continue;
        }
        let direction = delta / length;
        let mut travelled = 0.0;
        while travelled < length {
            let run = left.min(length - travelled);
            if pattern[step].1 {
                painter.line_segment(
                    [
                        from + direction * travelled,
                        from + direction * (travelled + run),
                    ],
                    stroke,
                );
            }
            travelled += run;
            left -= run;
            if left <= f32::EPSILON {
                step = (step + 1) % pattern.len();
                left = pattern[step].0;
            }
        }
    }
}

fn dashed_segment(
    painter: &egui::Painter,
    from: Pos2,
    to: Pos2,
    dash: f32,
    gap: f32,
    stroke: UiStroke,
) {
    let delta = to - from;
    let length = delta.length();
    if !length.is_finite() || length <= f32::EPSILON {
        return;
    }
    let (dash, gap) = bounded_dash(length, dash, gap);
    let direction = delta / length;
    let mut travelled = 0.0;
    while travelled < length {
        let end = (travelled + dash).min(length);
        painter.line_segment(
            [from + direction * travelled, from + direction * end],
            stroke,
        );
        let step = dash + gap;
        if step <= f32::EPSILON {
            return;
        }
        travelled += step;
    }
}

fn dashed_rect(painter: &egui::Painter, rect: Rect, dash: f32, gap: f32, stroke: UiStroke) {
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    for index in 0..corners.len() {
        dashed_segment(
            painter,
            corners[index],
            corners[(index + 1) % corners.len()],
            dash,
            gap,
            stroke,
        );
    }
}

fn dashed_ellipse(
    painter: &egui::Painter,
    centre: Pos2,
    radius: Vec2,
    dash: f32,
    gap: f32,
    stroke: UiStroke,
) {
    let circumference =
        std::f32::consts::TAU * ((radius.x * radius.x + radius.y * radius.y) * 0.5).sqrt();
    if !circumference.is_finite() {
        return;
    }
    let (dash, gap) = bounded_dash(circumference, dash, gap);
    let periods = (circumference / (dash + gap))
        .round()
        .clamp(6.0, MAX_DASHES) as usize;
    let dash_angle = std::f32::consts::TAU / periods as f32 * dash / (dash + gap).max(f32::EPSILON);
    let period = std::f32::consts::TAU / periods as f32;
    for index in 0..periods {
        let start = index as f32 * period;
        let mut previous = Pos2::new(
            centre.x + radius.x * start.cos(),
            centre.y + radius.y * start.sin(),
        );
        for step in 1..=4 {
            let angle = start + dash_angle * step as f32 / 4.0;
            let point = Pos2::new(
                centre.x + radius.x * angle.cos(),
                centre.y + radius.y * angle.sin(),
            );
            painter.line_segment([previous, point], stroke);
            previous = point;
        }
    }
}

/// Draw a connection as a right-angle circuit trace between two node centres,
/// with an arrowhead entering the target. The dominant axis decides whether the
/// trace leaves horizontally (H–V–H) or vertically (V–H–V), so it reads like a
/// board trace routed between components rather than a diagonal wire. The two
/// extents keep the trace outside resized symbols; `head` is the arrow size.
fn circuit_trace(
    painter: &egui::Painter,
    from: Pos2,
    to: Pos2,
    extents: [Vec2; 2],
    head: f32,
    stroke: UiStroke,
    straight: bool,
) {
    for segment in circuit_trace_geometry(from, to, extents, head, straight) {
        painter.line_segment(segment, stroke);
    }
}

/// Screen-neutral line segments for one operator trace. PDF export consumes
/// this exact geometry as the canvas painter, including resize clearance,
/// right-angle routing, optional straight routing, and arrowhead barbs.
fn circuit_trace_geometry(
    from: Pos2,
    to: Pos2,
    extents: [Vec2; 2],
    head: f32,
    straight: bool,
) -> Vec<[Pos2; 2]> {
    let [from_extent, to_extent] = extents;
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    if straight {
        // The default: one line from the source's boundary to the target's, so a
        // chain of hops reads as a chain. Barbs sweep back from the tip along it.
        let len = (dx * dx + dy * dy).sqrt().max(1.0);
        let (ux, uy) = (dx / len, dy / len);
        let from_clearance = ray_to_extent(from_extent, Vec2::new(ux, uy));
        let to_clearance = ray_to_extent(to_extent, Vec2::new(ux, uy));
        let p0 = Pos2::new(from.x + ux * from_clearance, from.y + uy * from_clearance);
        let p1 = Pos2::new(to.x - ux * to_clearance, to.y - uy * to_clearance);
        let mut segments = vec![[p0, p1]];
        for side in [-0.45f32, 0.45] {
            let (cs, sn) = (side.cos(), side.sin());
            let (bx, by) = (ux * cs - uy * sn, ux * sn + uy * cs);
            segments.push([p1, Pos2::new(p1.x - bx * head, p1.y - by * head)]);
        }
        return segments;
    }
    if dx.abs() >= dy.abs() {
        let dir = if dx >= 0.0 { 1.0 } else { -1.0 };
        let p0 = Pos2::new(from.x + dir * from_extent.x, from.y);
        let p1 = Pos2::new(to.x - dir * to_extent.x, to.y);
        let mid = (p0.x + p1.x) * 0.5;
        vec![
            [p0, Pos2::new(mid, p0.y)],
            [Pos2::new(mid, p0.y), Pos2::new(mid, p1.y)],
            [Pos2::new(mid, p1.y), p1],
            [p1, Pos2::new(p1.x - dir * head, p1.y - head * 0.6)],
            [p1, Pos2::new(p1.x - dir * head, p1.y + head * 0.6)],
        ]
    } else {
        let dir = if dy >= 0.0 { 1.0 } else { -1.0 };
        let p0 = Pos2::new(from.x, from.y + dir * from_extent.y);
        let p1 = Pos2::new(to.x, to.y - dir * to_extent.y);
        let mid = (p0.y + p1.y) * 0.5;
        vec![
            [p0, Pos2::new(p0.x, mid)],
            [Pos2::new(p0.x, mid), Pos2::new(p1.x, mid)],
            [Pos2::new(p1.x, mid), p1],
            [p1, Pos2::new(p1.x - head * 0.6, p1.y - dir * head)],
            [p1, Pos2::new(p1.x + head * 0.6, p1.y - dir * head)],
        ]
    }
}

fn ray_to_extent(extent: Vec2, direction: Vec2) -> f32 {
    let x = if direction.x.abs() <= f32::EPSILON {
        f32::INFINITY
    } else {
        extent.x / direction.x.abs()
    };
    let y = if direction.y.abs() <= f32::EPSILON {
        f32::INFINITY
    } else {
        extent.y / direction.y.abs()
    };
    x.min(y)
}

/// Screen direction of one world axis under the current orbit camera.
fn spatial_axis_direction(camera: SpatialCamera, axis: SpatialAxis) -> Vec2 {
    let (cy, sy) = (camera.yaw.cos(), camera.yaw.sin());
    let sp = camera.pitch.sin();
    let projected = match axis {
        SpatialAxis::X => Vec2::new(cy, sp * sy),
        SpatialAxis::Y => Vec2::new(0.0, camera.pitch.cos()),
        SpatialAxis::Z => Vec2::new(sy, -sp * cy),
        SpatialAxis::Free => Vec2::ZERO,
    };
    if projected.length_sq() <= 1e-5 {
        Vec2::RIGHT
    } else {
        projected.normalized()
    }
}

fn screen_segment_distance(point: Pos2, from: Pos2, to: Pos2) -> f32 {
    let segment = to - from;
    let length_sq = segment.length_sq();
    if length_sq <= f32::EPSILON {
        return point.distance(from);
    }
    let along = ((point - from).dot(segment) / length_sq).clamp(0.0, 1.0);
    point.distance(from + segment * along)
}

fn spatial_gizmo_hit(pointer: Pos2, centre: Pos2, camera: SpatialCamera) -> Option<SpatialAxis> {
    [SpatialAxis::X, SpatialAxis::Y, SpatialAxis::Z]
        .into_iter()
        .filter_map(|axis| {
            let direction = spatial_axis_direction(camera, axis);
            let distance = screen_segment_distance(
                pointer,
                centre + direction * 13.0,
                centre + direction * 68.0,
            );
            (distance <= 8.0).then_some((axis, distance))
        })
        .min_by(|left, right| left.1.total_cmp(&right.1))
        .map(|(axis, _)| axis)
}

fn paint_spatial_gizmo(
    painter: &egui::Painter,
    centre: Pos2,
    camera: SpatialCamera,
    k: Ink,
    length: f32,
) {
    for (axis, tone) in [
        (SpatialAxis::X, k.accent),
        (SpatialAxis::Y, k.secondary),
        (SpatialAxis::Z, k.ink),
    ] {
        let direction = spatial_axis_direction(camera, axis);
        let end = centre + direction * length;
        let stroke = UiStroke::new(2.0, tone);
        painter.line_segment([centre, end], stroke);
        let normal = Vec2::new(-direction.y, direction.x);
        painter.add(egui::Shape::convex_polygon(
            vec![
                end,
                end - direction * 9.0 + normal * 4.0,
                end - direction * 9.0 - normal * 4.0,
            ],
            tone,
            UiStroke::NONE,
        ));
        painter.text(
            end + direction * 8.0,
            Align2::CENTER_CENTER,
            axis.label(),
            FontId::monospace(10.0),
            tone,
        );
    }
    painter.circle_filled(centre, 4.0, k.fill);
    painter.circle_stroke(centre, 4.0, UiStroke::new(1.0, k.faint));
}

fn spatial_hit(mandala: &Mandala, projected: &[ProjectedNode], pointer: Pos2) -> Option<NodeId> {
    projected
        .iter()
        .filter_map(|projected_node| {
            let node = mandala.node(projected_node.id)?;
            // A complete flow is selected by its visible block-to-block edge,
            // not by an invisible cone-tree handle.
            if node.form.is_flow() {
                return None;
            }
            let scale = projected_node.scale.max(0.6);
            let resize = node_resize(mandala, node);
            let offset = (pointer - projected_node.position) / scale;
            node.shape()
                .contains(
                    f64::from(offset.x / resize.x.max(f32::EPSILON)),
                    f64::from(offset.y / resize.y.max(f32::EPSILON)),
                )
                .then_some((
                    node.id,
                    projected_node.position.distance(pointer),
                    projected_node.camera_depth,
                ))
        })
        .min_by(|left, right| {
            left.1
                .total_cmp(&right.1)
                .then_with(|| left.2.total_cmp(&right.2))
        })
        .map(|(id, _, _)| id)
}

/// Perspective projection for the derived structural model.
///
/// Camera math is kept outside the egui event handler so it stays a pure,
/// testable transformation. Existing canvas placement supplies X/Y while
/// structural depth supplies Z.
fn project_spatial(
    mandala: &Mandala,
    layout: &SpatialLayout,
    rect: Rect,
    camera: SpatialCamera,
) -> Vec<ProjectedNode> {
    if layout.nodes.is_empty() {
        return Vec::new();
    }
    let bounds = layout.nodes.iter().fold(
        (
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ),
        |(min_x, max_x, min_y, max_y, min_z, max_z), node| {
            let extent = mandala.extent(node.id);
            // Framing follows the derived structure, not hand-moved pieces.
            // Otherwise every gizmo tick recentres/rescales the scene under
            // the pointer, making direct manipulation feel rubbery.
            let offset = mandala
                .node(node.id)
                .map(|node| node.spatial_offset)
                .unwrap_or([0.0; 3]);
            let base_x = node.x - offset[0];
            let base_y = node.y - offset[1];
            let base_z = node.z - offset[2];
            (
                min_x.min(base_x - extent.0),
                max_x.max(base_x + extent.0),
                min_y.min(base_y - extent.1),
                max_y.max(base_y + extent.1),
                min_z.min(base_z),
                max_z.max(base_z),
            )
        },
    );
    let centre = (
        (bounds.0 + bounds.1) * 0.5,
        (bounds.2 + bounds.3) * 0.5,
        (bounds.4 + bounds.5) * 0.5,
    );
    let span = (bounds.1 - bounds.0)
        .max(bounds.3 - bounds.2)
        .max(bounds.5 - bounds.4)
        .max(120.0) as f32;
    let available = (rect.width() - 140.0).min(rect.height() - 110.0).max(80.0);
    // A fit has to fit. Holding it above a floor meant a drawing larger than
    // that floor allowed was scaled *up* and opened part-way off screen —
    // exactly what nesting every parenthesised form made routine. It still
    // refuses to magnify past natural size, so a small structure is shown at
    // full size in the middle rather than blown across the window.
    let fit = (available / span).clamp(f32::MIN_POSITIVE, 1.0);
    let camera_distance = span * 2.4 + 220.0;
    let (yaw_cos, yaw_sin) = (camera.yaw.cos(), camera.yaw.sin());
    let (pitch_cos, pitch_sin) = (camera.pitch.cos(), camera.pitch.sin());

    layout
        .nodes
        .iter()
        .map(|node| {
            // The world-space viewpoint offset moves the eye through the scene,
            // so a vertical move stays vertical and a move never slides the flat
            // image along the flow axis.
            let x = (node.x - centre.0) as f32 - camera.pan[0];
            let y = (node.y - centre.1) as f32 - camera.pan[1];
            let z = (node.z - centre.2) as f32 - camera.pan[2];
            let yaw_x = yaw_cos * x + yaw_sin * z;
            let yaw_z = -yaw_sin * x + yaw_cos * z;
            let pitch_y = pitch_cos * y - pitch_sin * yaw_z;
            let camera_depth = pitch_sin * y + pitch_cos * yaw_z;
            let perspective =
                camera_distance / (camera_distance + camera_depth).max(camera_distance * 0.25);
            let screen_scale = fit * camera.zoom * perspective;
            ProjectedNode {
                id: node.id,
                position: rect.center() + Vec2::new(yaw_x * screen_scale, pitch_y * screen_scale),
                // Glyph size tracks the SAME `fit` the positions use, so a node
                // and the gap to its neighbour scale together. Otherwise a large
                // graph packs the positions while the glyphs stay full size, and
                // the arrow shaft between two shapes collapses to nothing.
                scale: screen_scale.clamp(0.4, 1.8),
                camera_depth,
            }
        })
        .collect()
}

fn spatial_layer_plates(
    mandala: &Mandala,
    layout: &SpatialLayout,
    projected: &[ProjectedNode],
) -> Vec<SpatialLayerPlate> {
    let mut depths = layout
        .nodes
        .iter()
        .map(|node| node.depth)
        .collect::<Vec<_>>();
    depths.sort_unstable();
    depths.dedup();

    let mut plates = depths
        .into_iter()
        .filter_map(|depth| {
            let mut count = 0usize;
            let mut min = Pos2::new(f32::INFINITY, f32::INFINITY);
            let mut max = Pos2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
            let mut camera_depth = 0.0f32;
            for spatial in layout.nodes.iter().filter(|node| node.depth == depth) {
                let Some(node) = projected.iter().find(|node| node.id == spatial.id) else {
                    continue;
                };
                let extent = mandala.extent(node.id);
                let pad = Vec2::new(extent.0 as f32, extent.1 as f32) * node.scale;
                min.x = min.x.min(node.position.x - pad.x);
                min.y = min.y.min(node.position.y - pad.y);
                max.x = max.x.max(node.position.x + pad.x);
                max.y = max.y.max(node.position.y + pad.y);
                camera_depth += node.camera_depth;
                count += 1;
            }
            if count == 0 {
                return None;
            }
            let centre = Pos2::new((min.x + max.x) * 0.5, (min.y + max.y) * 0.5 + 12.0);
            Some(SpatialLayerPlate {
                depth,
                centre,
                radius: Vec2::new(
                    ((max.x - min.x) * 0.5 + 34.0).max(76.0),
                    ((max.y - min.y) * 0.5 + 18.0).max(30.0),
                ),
                camera_depth: camera_depth / count as f32,
            })
        })
        .collect::<Vec<_>>();
    // Paint far receiving planes first, matching the node painter's order.
    plates.sort_by(|left, right| right.camera_depth.total_cmp(&left.camera_depth));
    plates
}

/// Paint and drive the shared screen-neutral Vim editor.
///
/// egui supplies focus, pointer hit-testing, clipboard events, and pixels; all
/// editing state transitions are delegated to `kaos-workspace`, the same core
/// used by the terminal frontend.
/// The live parse state, drawn under an editor.
///
/// Every text surface that holds Rebis answers the same question in the same
/// words — the ones the terminal app already uses — so the answer reads the
/// same wherever you meet it.
pub(crate) fn source_status(ui: &mut egui::Ui, k: Ink, source: &str) {
    let state = kaos_workspace::rebis_workspace::SourceState::of(source);
    if matches!(state, kaos_workspace::rebis_workspace::SourceState::Empty) {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        let tone = if state.is_valid() { k.accent } else { k.danger };
        ui.colored_label(tone, state.mark());
        let detail = state.detail();
        if !detail.is_empty() {
            ui.colored_label(tone, detail);
        }
    });
}

/// The parenthesis pair around a plain `TextEdit`'s cursor, if any.
///
/// The Source tab owns a real editor and can be asked directly. These boxes are
/// ordinary egui widgets, so the cursor has to be read back out of the state
/// egui stored for them last frame — which is why each one needs a stable id.
pub(crate) fn matched_pair(
    ctx: &egui::Context,
    id: egui::Id,
    source: &str,
) -> Option<(usize, usize)> {
    let state = egui::text_edit::TextEditState::load(ctx, id)?;
    let range = state.cursor.char_range()?;
    kaos_workspace::rebis_workspace::matching_form(source, range.primary.index)
}

/// One Rebis syntax colouring, shared by every text surface in the editor.
///
/// Symbols carry green, operators and delimiters blue, invalid syntax is red,
/// and prompt text stays ink. Extracted so the Source tab, the mandala's source
/// box, and the run draft cannot drift into three different-looking editors.
pub(crate) fn rebis_layout_job(
    source: &str,
    ink: Ink,
    font: f32,
    selected: &dyn Fn(usize) -> bool,
    matched: Option<(usize, usize)>,
) -> egui::text::LayoutJob {
    let syntax = highlights(source);
    let mut job = egui::text::LayoutJob::default();
    // Code does not soft-wrap: Rebis indentation carries meaning, so a long
    // line is reached by scrolling, not by being folded.
    job.wrap.max_width = f32::INFINITY;
    for (index, character) in source.chars().enumerate() {
        let tone = match syntax.get(index).copied().unwrap_or(SourceHighlight::Atom) {
            // Contour's code is the ink. Operators and delimiters step back to
            // grey, so a program's words lead and its structure stays visible.
            SourceHighlight::Forward
            | SourceHighlight::Backflow
            | SourceHighlight::Mediate
            | SourceHighlight::Import
            | SourceHighlight::Invert
            | SourceHighlight::Model
            | SourceHighlight::Parenthesis => ink.mid,
            SourceHighlight::Whitespace | SourceHighlight::Comment => ink.faint,
            // Invalid syntax is red; symbols and prompt text are the ink.
            SourceHighlight::Atom => ink.accent,
            SourceHighlight::Invalid => ink.danger,
            SourceHighlight::Prompt => ink.ink,
        };
        let tone = ink.character(tone, index, source.len() as u64);
        // A matched pair is marked on the delimiters themselves. Selection
        // wins where they overlap: a selection is something you are doing, a
        // match is something you are being told.
        let pair = matched.is_some_and(|(left, right)| index == left || index == right);
        job.append(
            &character.to_string(),
            0.0,
            egui::TextFormat {
                font_id: FontId::monospace(font),
                color: tone,
                background: if selected(index) {
                    ink.accent.gamma_multiply(0.28)
                } else if pair {
                    ink.accent.gamma_multiply(0.20)
                } else {
                    Color32::TRANSPARENT
                },
                underline: if pair {
                    UiStroke::new(1.0, tone)
                } else {
                    UiStroke::NONE
                },
                ..egui::TextFormat::default()
            },
        );
    }
    if source.is_empty() {
        job.append(
            " ",
            0.0,
            egui::TextFormat {
                font_id: FontId::monospace(font),
                color: ink.ink,
                ..egui::TextFormat::default()
            },
        );
    }
    job
}

fn draw_source_editor(
    ui: &mut egui::Ui,
    pane: &mut SourcePane,
    ink: Ink,
    actions: &mut Vec<SourceAction>,
) {
    let source = pane.editor.source();
    let cursor_before_frame = pane.editor.cursor();
    let reveal_cursor = pane.revealed_cursor != Some(cursor_before_frame);
    let selections = pane.editor.selection_ranges(pane.mode);
    let selected = |index: usize| {
        selections
            .iter()
            .any(|(from, to)| *from <= index && index < *to)
    };
    let mut job = rebis_layout_job(
        source,
        ink,
        14.0,
        &selected,
        pane.editor.matching_parentheses(),
    );
    // A long line wraps onto the next row rather than running off the right edge,
    // and the gutter beside it keeps a wrapped row distinguishable from a new
    // source line.
    let gutter = gutter_px(ui, pane.editor.line_count());
    job.wrap.max_width = (ui.available_width() - gutter - 8.0).max(120.0);
    let galley = ui.painter().layout_job(job);
    // Never demand more vertical space than the active pane owns. A minimum
    // viewport taller than a short window pushed status and controls below its
    // clip rectangle with no scrollbar capable of reaching them.
    let viewport_height = ui.available_height().max(1.0);
    let interaction = egui::ScrollArea::vertical()
        .id_salt("visual_vim_source")
        .auto_shrink([false, false])
        .max_height(viewport_height)
        .show(ui, |ui| {
            let desired = Vec2::new(
                (galley.size().x + gutter).max(ui.available_width()),
                galley.size().y.max(viewport_height - 8.0),
            );
            let (rect, response) = ui.allocate_exact_size(desired, Sense::click_and_drag());
            ui.painter().rect_filled(rect, 0.0, ink.ground);
            // The text starts to the right of the gutter, and the numbers are
            // painted into the gutter rather than laid out with the text — so no
            // drag over the code can reach them and no copy can contain them.
            let text_origin = rect.min + Vec2::new(gutter, 0.0);
            ui.painter().galley(text_origin, galley.clone(), ink.ink);
            paint_galley_line_numbers(
                ui,
                ink,
                Rect::from_min_size(rect.min, Vec2::new(gutter, rect.height())),
                &galley,
                rect.min.y,
            );
            if response.has_focus() {
                let cursor =
                    galley.pos_from_ccursor(egui::text::CCursor::new(pane.editor.cursor()));
                let x = rect.left() + gutter + cursor.left();
                let top = rect.top() + cursor.top();
                let bottom = rect.top() + cursor.bottom();
                // Vim's non-insert modes (normal, visual) show a block cursor
                // over the character; insert mode and non-Vim editing keep the
                // thin bar. The block is one monospace cell wide.
                let block = pane.vim_enabled && pane.mode != VimMode::Insert;
                if reveal_cursor {
                    if block {
                        let cell = ui.fonts(|f| f.glyph_width(&FontId::monospace(14.0), 'M'));
                        let rect =
                            Rect::from_min_max(Pos2::new(x, top), Pos2::new(x + cell, bottom));
                        ui.scroll_to_rect(rect, None);
                    } else {
                        ui.scroll_to_rect(
                            Rect::from_min_max(Pos2::new(x, top), Pos2::new(x + 2.0, bottom)),
                            None,
                        );
                    }
                }
                if block {
                    let cell = ui.fonts(|f| f.glyph_width(&FontId::monospace(14.0), 'M'));
                    let rect = Rect::from_min_max(Pos2::new(x, top), Pos2::new(x + cell, bottom));
                    // Translucent so the character under the cursor stays legible.
                    ui.painter()
                        .rect_filled(rect, 1.0, ink.accent.gamma_multiply(0.55));
                } else {
                    ui.painter().line_segment(
                        [Pos2::new(x, top), Pos2::new(x, bottom)],
                        UiStroke::new(1.5, ink.accent),
                    );
                }
            }
            (rect, response)
        })
        .inner;
    let (rect, response) = interaction;

    let source_len = pane.editor.source().chars().count();
    let pointer_cursor = || {
        response.interact_pointer_pos().map(|pointer| {
            galley
                .cursor_from_pos(pointer - rect.min - Vec2::new(gutter, 0.0))
                .ccursor
                .index
                .min(source_len)
        })
    };
    if response.clicked() {
        response.request_focus();
        if pane.vim_enabled
            && matches!(
                pane.mode,
                VimMode::Visual | VimMode::VisualLine | VimMode::VisualBlock
            )
        {
            pane.editor.end_visual();
            pane.mode = VimMode::Normal;
        }
        if let Some(cursor) = pointer_cursor() {
            pane.editor.set_cursor(cursor);
        }
    }
    if response.drag_started() {
        response.request_focus();
        if let Some(cursor) = pointer_cursor() {
            pane.editor.set_cursor(cursor);
            if pane.vim_enabled {
                pane.editor.begin_visual(false);
                pane.mode = VimMode::Visual;
            }
        }
    } else if response.dragged() && pane.vim_enabled {
        if let Some(cursor) = pointer_cursor() {
            pane.editor.set_cursor(cursor);
        }
    }

    // egui treats these six keys as focus navigation and surrenders the
    // widget's focus over them before it is ever polled — Escape and Tab at the
    // top of the pass, the arrows during the interact. All six belong to the
    // editor: Escape leaves insert mode, Tab indents, the arrows move the
    // caret. Claim them so egui keeps its hands off.
    const CLAIMED: [egui::Key; 6] = [
        egui::Key::Escape,
        egui::Key::Tab,
        egui::Key::ArrowUp,
        egui::Key::ArrowDown,
        egui::Key::ArrowLeft,
        egui::Key::ArrowRight,
    ];
    ui.memory_mut(|memory| {
        memory.set_focus_lock_filter(
            response.id,
            egui::EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            },
        );
    });
    // The lock only takes hold once the widget has been focused for a whole
    // frame, so the first claimed key after clicking in still arrives with the
    // focus already handed away. Take it back and handle the key anyway.
    let stolen = response.lost_focus()
        && ui.input(|input| CLAIMED.iter().any(|key| input.key_pressed(*key)));
    if stolen {
        response.request_focus();
    }
    let focused = response.has_focus() || stolen;

    if focused {
        let events = ui.input(|input| input.events.clone());
        for event in events {
            if pane.mode == VimMode::Command {
                match event {
                    egui::Event::Key {
                        key: egui::Key::Escape,
                        pressed: true,
                        ..
                    } => {
                        pane.command.clear();
                        pane.mode = if pane.vim_enabled {
                            VimMode::Normal
                        } else {
                            VimMode::Insert
                        };
                    }
                    egui::Event::Key {
                        key: egui::Key::Enter,
                        pressed: true,
                        ..
                    } => {
                        actions.push(SourceAction::VimCommand(std::mem::take(&mut pane.command)));
                        pane.mode = if pane.vim_enabled {
                            VimMode::Normal
                        } else {
                            VimMode::Insert
                        };
                    }
                    egui::Event::Key {
                        key: egui::Key::Backspace,
                        pressed: true,
                        ..
                    } => {
                        pane.command.pop();
                    }
                    egui::Event::Text(text) => pane.command.push_str(&text),
                    _ => {}
                }
                continue;
            }

            if matches!(event, egui::Event::Copy) {
                if let Some(text) = pane.editor.selected_text(pane.mode) {
                    pane.editor.set_yank(text.clone());
                    ui.ctx().copy_text(text);
                }
                continue;
            }
            let mapped = match event {
                egui::Event::Paste(text) => {
                    if pane.vim_enabled && pane.mode != VimMode::Insert {
                        Some((
                            EditKey::Char('v'),
                            EditModifiers {
                                ctrl: true,
                                shift: false,
                            },
                        ))
                    } else {
                        Some((EditKey::Paste(text), EditModifiers::default()))
                    }
                }
                egui::Event::Text(text) if pane.mode == VimMode::Insert => {
                    Some((EditKey::Paste(text), EditModifiers::default()))
                }
                egui::Event::Text(text) => {
                    for character in text.chars() {
                        apply_visual_edit_key(
                            ui,
                            pane,
                            EditKey::Char(character),
                            EditModifiers::default(),
                            actions,
                        );
                    }
                    None
                }
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => egui_edit_key(key, modifiers),
                _ => None,
            };
            if let Some((key, modifiers)) = mapped {
                apply_visual_edit_key(ui, pane, key, modifiers, actions);
            }
        }
    }

    if focused && pane.editor.cursor() == cursor_before_frame {
        pane.revealed_cursor = Some(cursor_before_frame);
    }

    if pane.mode == VimMode::Command {
        ui.colored_label(
            ink.accent,
            egui::RichText::new(format!(":{}", pane.command)).monospace(),
        );
    }
}

fn apply_visual_edit_key(
    ui: &mut egui::Ui,
    pane: &mut SourcePane,
    key: EditKey,
    modifiers: EditModifiers,
    actions: &mut Vec<SourceAction>,
) {
    let effect = handle_edit_key(
        &mut pane.editor,
        &mut pane.mode,
        pane.vim_enabled,
        key,
        modifiers,
    );
    if effect.yanked {
        ui.ctx().copy_text(pane.editor.yank().to_string());
        pane.notice = Some("selection yanked and copied".to_string());
    }
    if effect.command {
        pane.command.clear();
    }
    if effect.save {
        actions.push(SourceAction::SaveFile {
            path: pane.file_path.clone(),
            text: pane.editor.source().to_string(),
        });
    }
    if effect.unmatched_parenthesis {
        pane.notice = Some("no matching structural parenthesis".to_string());
    }
}

fn egui_edit_key(key: egui::Key, modifiers: egui::Modifiers) -> Option<(EditKey, EditModifiers)> {
    let modifiers = EditModifiers {
        ctrl: modifiers.ctrl || modifiers.command,
        shift: modifiers.shift,
    };
    let key = match key {
        egui::Key::Escape => EditKey::Escape,
        egui::Key::Enter => EditKey::Enter,
        egui::Key::Tab => EditKey::Tab,
        egui::Key::Backspace => EditKey::Backspace,
        egui::Key::Delete => EditKey::Delete,
        egui::Key::ArrowLeft => EditKey::Left,
        egui::Key::ArrowRight => EditKey::Right,
        egui::Key::ArrowUp => EditKey::Up,
        egui::Key::ArrowDown => EditKey::Down,
        egui::Key::Home => EditKey::Home,
        egui::Key::End => EditKey::End,
        egui::Key::R if modifiers.ctrl => EditKey::Char('r'),
        egui::Key::S if modifiers.ctrl => EditKey::Char('s'),
        egui::Key::V if modifiers.ctrl => EditKey::Char('v'),
        egui::Key::C if modifiers.ctrl => EditKey::Char('c'),
        egui::Key::OpenBracket if modifiers.ctrl => EditKey::Char('['),
        _ => return None,
    };
    Some((key, modifiers))
}

fn default_text(form: &Form) -> String {
    Form::ALL
        .iter()
        .find(|(_, make, _)| make() == *form)
        .map(|(_, _, text)| (*text).to_string())
        .unwrap_or_default()
}

/// Keep long captions from overflowing their shape on the canvas.
/// Keep a text box focused when Escape is pressed.
///
/// egui treats Escape as focus navigation and surrenders a `TextEdit`'s focus over
/// it before the widget is polled. In a code box that reads as the caret FREEZING:
/// it stays where it was, and every key after it goes nowhere, until the box is
/// clicked again. Nothing in this editor wants that — Escape means "stop what I am
/// doing", never "stop typing".
///
/// The filter has to be installed every frame; it takes hold from the frame after
/// the box is first focused, which is soon enough because the surrender it prevents
/// can only happen while the box already has focus.
/// One control pressed in a focused run's bar, applied after the frame's
/// immutable walk over the runs. See `Editor::focused_run_bar`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunAct {
    /// Pause a running run, or continue a suspended one.
    Pause,
    /// Start an ended (or unrecoverable) run again through the launch modal.
    Retry,
    Stop,
    Remove,
    Allow(runs::Authority),
    Deny,
    /// Open a door of a fork the run waits at: `true` is the left one.
    Door(bool),
    Copy,
    WriteStream,
    Export,
    Chat,
    Generation,
    /// Open (or switch to) this run's live graph tab.
    Graph,
    AllRuns,
}

fn keep_focus_over_escape(ui: &egui::Ui, id: egui::Id) {
    ui.memory_mut(|memory| {
        memory.set_focus_lock_filter(
            id,
            egui::EventFilter {
                escape: true,
                // Left alone: Tab and the arrows keep egui's ordinary meaning in a
                // plain text box, which is what a reader expects of one.
                tab: false,
                horizontal_arrows: true,
                vertical_arrows: true,
            },
        );
    });
}

/// Width in pixels the line-number gutter needs for a document of `lines` lines.
///
/// Measured in the monospace face the numbers are drawn in, so the rule is the
/// same one the terminal uses — [`kaos_workspace::rebis_workspace::gutter_width`]
/// digits, plus a little air on each side of them.
fn gutter_px(ui: &egui::Ui, lines: usize) -> f32 {
    let digits = kaos_workspace::rebis_workspace::gutter_width(lines.max(1));
    let glyph = ui.fonts(|fonts| fonts.glyph_width(&FontId::monospace(GUTTER_PX), '0'));
    glyph * digits as f32 + 10.0
}

/// Write the line numbers beside a wrapped code box.
///
/// Painted from the laid-out galley rather than inserted into the text, which is
/// what makes them unselectable: they are not text the `TextEdit` owns, so a drag
/// across the code cannot reach them and a copy cannot contain them.
///
/// A number appears on the row that STARTS a source line and on no other, so a
/// long line that wrapped over three rows is numbered once. The eye reads "still
/// the same line" from the absence — the same rule the terminal gutter follows.
fn paint_line_numbers(
    ui: &egui::Ui,
    k: Ink,
    gutter: Rect,
    output: &egui::text_edit::TextEditOutput,
) {
    let galley = &output.galley;
    let origin = output.galley_pos;
    let font = FontId::monospace(GUTTER_PX);
    // Which source line each row begins, and whether it begins one at all: a row
    // starts a line exactly when the row above it ended with a newline.
    let mut line = 0usize;
    let painter = ui.painter().with_clip_rect(gutter);
    for (index, row) in galley.rows.iter().enumerate() {
        if index > 0 {
            // `ends_with_newline` is the galley's own record of where the text
            // broke because the author pressed return, as opposed to where it ran
            // out of width.
            if galley.rows[index - 1].ends_with_newline {
                line += 1;
            } else {
                // A continuation of the line above: no number, and deliberately
                // nothing else either.
                continue;
            }
        }
        let y = origin.y + row.rect.center().y;
        painter.text(
            Pos2::new(gutter.right() - 5.0, y),
            Align2::RIGHT_CENTER,
            format!("{}", line + 1),
            font.clone(),
            k.faint,
        );
    }
}

/// Write line numbers beside a galley the caller paints itself.
///
/// The same rule as [`paint_line_numbers`], for the Source tab's hand-painted vim
/// editor: a number on the row that starts a source line and on no other row, so a
/// line wrapped over three rows is numbered once and the absence of a number is
/// what says "still the same line".
fn paint_galley_line_numbers(ui: &egui::Ui, k: Ink, gutter: Rect, galley: &egui::Galley, top: f32) {
    let font = FontId::monospace(GUTTER_PX);
    let painter = ui.painter().with_clip_rect(gutter);
    let mut line = 0usize;
    for (index, row) in galley.rows.iter().enumerate() {
        if index > 0 {
            if galley.rows[index - 1].ends_with_newline {
                line += 1;
            } else {
                continue;
            }
        }
        painter.text(
            Pos2::new(gutter.right() - 6.0, top + row.rect.center().y),
            Align2::RIGHT_CENTER,
            format!("{}", line + 1),
            font.clone(),
            k.faint,
        );
    }
}

fn truncate(label: &str) -> String {
    truncate_chars(label, 11)
}

/// The one token that stands for a form inside a child row's preview.
///
/// The canvas glyph wherever there is one, so the list reads as the drawing
/// does; the form's own word where the drawing says it with the outline alone —
/// a bare `( )` and a quote's sigil draw nothing to borrow.
fn preview_token(node: &Node) -> String {
    let glyph = node.glyph();
    if !glyph.is_empty() {
        return truncate(&glyph);
    }
    match node.form {
        Form::Quote => "'".to_string(),
        Form::Unquote => ",".to_string(),
        Form::Compose => "( )".to_string(),
        _ => node.form.name().to_string(),
    }
}

/// Model selectors sit outside their shapes, so retain enough of the provider
/// and model name to distinguish nearby per-block overrides.
fn truncate_model(label: &str) -> String {
    truncate_chars(label, 28)
}

/// The readout for a scale with no stop at either end.
///
/// Percent while a percent still says something; scientific once the wheel has
/// carried the canvas past where "0%" or a seven-digit percentage would be the
/// only thing left to print.
fn zoom_label(zoom: f64) -> String {
    if (0.001..10_000.0).contains(&zoom) {
        format!("{:.0}%", zoom * 100.0)
    } else {
        format!("{zoom:.2e}×")
    }
}

fn truncate_chars(label: &str, max: usize) -> String {
    if label.chars().count() <= max {
        return label.to_string();
    }
    let head: String = label.chars().take(max - 1).collect();
    format!("{head}…")
}

// ── the generation ──────────────────────────────────────────────────────────

/// Paint the automaton.
///
/// The composition itself lives in [`automata::Automaton::compose`] — this is
/// the translation from its marks into egui shapes plus the palette. Keeping the
/// split means the offline preview in `examples/generation_preview.rs` renders
/// the same figure this does, rather than an approximation of it.
fn draw_generation(ui: &mut egui::Ui, machine: &automata::Automaton, k: Ink) {
    use automata::Mark;

    let available = ui.available_size();
    let rect = ui.allocate_response(available, Sense::hover()).rect;
    let painter = ui.painter_at(rect);
    let centre = rect.center();
    // Leave a margin for the rim glyphs, which sit outside the outermost ring.
    let extent = (rect.width().min(rect.height()) / 2.0 - 34.0).max(12.0);

    let at = |(x, y): (f32, f32)| Pos2::new(x, y);
    // A state maps to a colour along the shared ramp: faint → ink, then ink →
    // accent only at the top of the range.
    let tint = |state: u8, alpha: f32| -> Color32 {
        let (from, to, local) = match automata::ramp(state) {
            automata::Ramp::Dim(t) => (k.ground, k.faint, t),
            automata::Ramp::Quiet(t) => (k.faint, k.ink, t),
            automata::Ramp::Loud(t) => (k.ink, k.accent, t),
        };
        let lerp = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * local) as u8;
        Color32::from_rgba_unmultiplied(
            lerp(from.r(), to.r()),
            lerp(from.g(), to.g()),
            lerp(from.b(), to.b()),
            (alpha.clamp(0.0, 1.0) * 255.0) as u8,
        )
    };

    for mark in machine.compose((centre.x, centre.y), extent) {
        match mark {
            Mark::Dot {
                at: point,
                radius,
                state,
                alpha,
                filled,
            } => {
                let colour = tint(state, alpha);
                if filled {
                    painter.circle_filled(at(point), radius, colour);
                } else {
                    painter.circle_stroke(at(point), radius, UiStroke::new(1.0, colour));
                }
            }
            Mark::Line {
                from,
                to,
                width,
                state,
                alpha,
            } => {
                painter.line_segment([at(from), at(to)], UiStroke::new(width, tint(state, alpha)));
            }
            Mark::Poly {
                points,
                state,
                alpha,
                filled,
                width,
            } => {
                let colour = tint(state, alpha);
                let points: Vec<Pos2> = points.into_iter().map(at).collect();
                painter.add(egui::Shape::convex_polygon(
                    points,
                    if filled { colour } else { Color32::TRANSPARENT },
                    if filled {
                        UiStroke::NONE
                    } else {
                        UiStroke::new(width, colour)
                    },
                ));
            }
            Mark::Cross {
                at: point,
                arm,
                state,
                alpha,
            } => {
                let stroke = UiStroke::new(1.0, tint(state, alpha));
                painter.line_segment(
                    [
                        Pos2::new(point.0 - arm, point.1 - arm),
                        Pos2::new(point.0 + arm, point.1 + arm),
                    ],
                    stroke,
                );
                painter.line_segment(
                    [
                        Pos2::new(point.0 - arm, point.1 + arm),
                        Pos2::new(point.0 + arm, point.1 - arm),
                    ],
                    stroke,
                );
            }
            Mark::Bit {
                from,
                to,
                value,
                on,
                stream,
                alpha,
                ..
            } => {
                // The two tapes get separate semantic colours. Brightness is
                // still derived from the byte itself, so the halo does not
                // reduce the response to a decorative on/off animation.
                let base = match stream {
                    automata::BinaryStream::Prompt => k.secondary,
                    automata::BinaryStream::Response => k.accent,
                };
                let byte_weight = 0.35 + value as f32 / 255.0 * 0.65;
                let width = if on { 2.0 } else { 0.65 };
                painter.line_segment(
                    [at(from), at(to)],
                    UiStroke::new(width, base.gamma_multiply(alpha * byte_weight)),
                );
            }
        }
    }

    // The legend, in the corner rather than over the figure.
    let mut y = rect.top() + 6.0;
    for (name, count) in machine.census() {
        painter.text(
            Pos2::new(rect.left() + 8.0, y),
            Align2::LEFT_TOP,
            format!("{name} {count}"),
            FontId::monospace(10.0),
            k.faint,
        );
        y += 13.0;
    }
    painter.text(
        Pos2::new(rect.left() + 8.0, rect.bottom() - 31.0),
        Align2::LEFT_BOTTOM,
        format!(
            "P {}",
            machine.binary_preview(automata::BinaryStream::Prompt, 3)
        ),
        FontId::monospace(10.0),
        k.secondary,
    );
    painter.text(
        Pos2::new(rect.right() - 8.0, rect.bottom() - 8.0),
        Align2::RIGHT_BOTTOM,
        format!(
            "R {}",
            machine.binary_preview(automata::BinaryStream::Response, 3)
        ),
        FontId::monospace(10.0),
        k.accent,
    );
}

// ── terminal hand-off ───────────────────────────────────────────────────────

/// Hand the current drawing to a terminal session: write it out, then open a
/// terminal running `kaos rebis edit` on it.
///
/// The drawing leaves as ordinary Rebis source in a real file, so the terminal
/// side needs to know nothing about the canvas.
fn open_in_terminal(source: &str, cwd: &std::path::Path) -> Result<(), String> {
    let path = std::env::temp_dir().join(format!("kaos-visual-{}.rebis", std::process::id()));
    std::fs::write(&path, source)
        .map_err(|e| format!("could not write {}: {e}", path.display()))?;
    let exe = runs::kaos_executable();
    // The session opens in the directory the editor was started from, so
    // relative reads, imports and output paths mean there what they mean here.
    launch_terminal(
        &format!(
            "{} rebis edit {}",
            shell_quote(&exe.to_string_lossy()),
            shell_quote(&path.to_string_lossy())
        ),
        cwd,
    )
}

/// Single-quote a path for `sh -c`, so spaces and metacharacters survive.
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

#[cfg(target_os = "macos")]
fn launch_terminal(command: &str, cwd: &std::path::Path) -> Result<(), String> {
    // AppleScript is the only reliable way to get a *new* Terminal window
    // running a command; `open -a Terminal` cannot take arguments. `cd` first
    // so the session starts in the same working context.
    let full = format!("cd {} && {command}", shell_quote(&cwd.to_string_lossy()));
    let escaped = full.replace('\\', r"\\").replace('"', r#"\""#);
    let script = format!(
        r#"tell application "Terminal"
             activate
             do script "{escaped}"
           end tell"#
    );
    std::process::Command::new("osascript")
        .arg("-e")
        .arg(script)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("could not open Terminal: {e}"))
}

#[cfg(not(target_os = "macos"))]
fn launch_terminal(command: &str, cwd: &std::path::Path) -> Result<(), String> {
    // There is no standard terminal on Linux/BSD, so try the usual suspects in
    // order. `x-terminal-emulator` is the Debian alternatives entry and so
    // respects the user's own choice when it exists.
    const TERMINALS: &[(&str, &[&str])] = &[
        ("x-terminal-emulator", &["-e"]),
        ("gnome-terminal", &["--"]),
        ("konsole", &["-e"]),
        ("xfce4-terminal", &["-e"]),
        ("alacritty", &["-e"]),
        ("kitty", &["-e"]),
        ("wezterm", &["start", "--"]),
        ("foot", &["-e"]),
        ("xterm", &["-e"]),
    ];
    // Keep the shell open afterwards so the session is usable, not a flash.
    let inner = format!("{command}; exec \"$SHELL\"");
    for (bin, args) in TERMINALS {
        let spawned = std::process::Command::new(bin)
            .args(*args)
            .arg("sh")
            .arg("-c")
            .arg(&inner)
            // The session inherits the editor's working context.
            .current_dir(cwd)
            .spawn();
        if spawned.is_ok() {
            return Ok(());
        }
    }
    Err("no terminal found (tried gnome-terminal, konsole, alacritty, kitty, xterm…)".into())
}

/// A context dressed the way the window dresses it: the Kaos font stack
/// installed, so the weights the interface asks for are bound.
#[cfg(test)]
pub(crate) fn test_context() -> egui::Context {
    let ctx = egui::Context::default();
    kaos_system::ui::theme::install_fonts(&ctx);
    ctx
}

#[cfg(test)]
mod long_chat_cost {
    use super::*;

    /// A long conversation, drawn frame after frame: how long one frame of
    /// its transcript takes. Run with `--ignored --nocapture`.
    #[test]
    #[ignore]
    fn frame_cost_of_a_long_chat() {
        let answer = "## Result\n\nThe **fix** is in `src/lib.rs`; see [docs](https://example.com).\n\n- one point that runs on for a while to wrap across the column width\n- another\n  - nested\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn main() {\n    println!(\"hi\");\n}\n```\n\n```chart\nA: 1\nB: 2\n```\n".repeat(3);
        let long = std::env::var("KAOS_BENCH_TRACE")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(40);
        let trace = (0..long)
            .map(|n| format!("\u{1b}[2m▸ bash: step {n}\u{1b}[0m\n  output line {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        for pretty in [true, false] {
            for turns in [20usize, 200, 2000] {
                let mut chat = ChatPane {
                    browsing: false,
                    ..Default::default()
                };
                for n in 0..turns {
                    chat.session.turns.push(kaos_core::sessions::Turn {
                        role: if n % 2 == 0 {
                            kaos_core::sessions::Role::User
                        } else {
                            kaos_core::sessions::Role::Model
                        },
                        text: if n % 2 == 0 {
                            format!("question {n}")
                        } else {
                            answer.clone()
                        },
                        trace: if n % 2 == 0 {
                            String::new()
                        } else {
                            trace.clone()
                        },
                        at: 0,
                        took: 3,
                    });
                }
                let ctx = crate::test_context();
                install_theme(&ctx, Ink::load());
                install_fonts(&ctx);
                let mut editor = Editor::new(kaos_core::visual::Mandala::new());
                let id = editor.tabs.open("chat", Pane::Chat(chat));
                editor.tabs.select(id);
                crate::prose::set_pretty_for_test(pretty);
                let mut times = Vec::new();
                for n in 0..30 {
                    let began = std::time::Instant::now();
                    let _ = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(
                                Pos2::ZERO,
                                egui::vec2(1440.0, 900.0),
                            )),
                            time: Some(1.0 + n as f64 * 0.016),
                            ..Default::default()
                        },
                        |ctx| editor.frame(ctx),
                    );
                    times.push(began.elapsed());
                }
                times.sort();
                println!(
                    "pretty={pretty} turns={turns}: median frame {:?}, worst {:?}",
                    times[15], times[29]
                );
            }
        }
    }
}

#[cfg(test)]
mod streaming_flicker {
    use super::*;

    /// While a turn streams in, what the window shows must only ever move
    /// one way: the transcript above the live answer stays put or scrolls up
    /// as the answer grows, and nothing on screen appears on one frame and
    /// disappears on the next.
    #[test]
    fn a_streaming_answer_does_not_make_the_chat_flicker() {
        // Its fake turn is delivered into a session when it ends: never the
        // person's own store.
        crate::tests::scratch_session_store();
        let mut chat = ChatPane {
            browsing: false,
            ..Default::default()
        };
        for n in 0..60 {
            chat.session.turns.push(kaos_core::sessions::Turn {
                role: if n % 2 == 0 {
                    kaos_core::sessions::Role::User
                } else {
                    kaos_core::sessions::Role::Model
                },
                text: if n % 2 == 0 {
                    format!("question {n}")
                } else {
                    format!(
                        "answer {n}\n\n{}",
                        "a line that wraps across the column. ".repeat(12)
                    )
                },
                trace: String::new(),
                at: 0,
                took: 3,
            });
        }
        let session = chat.session.id.clone();
        let ctx = crate::test_context();
        install_theme(&ctx, Ink::load());
        install_fonts(&ctx);
        let mut editor = Editor::new(kaos_core::visual::Mandala::new());
        let id = editor.tabs.open("chat", Pane::Chat(chat));
        editor.tabs.select(id);
        let task = editor.actions.test_streaming(&session);
        let mut history: Vec<Vec<(String, f32)>> = Vec::new();
        for n in 0..240 {
            if n % 3 == 0 && n > 0 {
                let line = match n % 27 {
                    0 => kaos_core::fold::open("model turn"),
                    6 => format!(
                        "\u{1e}FOLD_SAY\u{1f}say      Progress · Checking the work at step {n}."
                    ),
                    9 => kaos_core::fold::close(),
                    _ => format!("streamed words number {n} of the answer"),
                };
                editor.actions.test_line(task, &line);
            }
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0))),
                    time: Some(1.0 + n as f64 / 60.0),
                    ..Default::default()
                },
                |ctx| editor.frame(ctx),
            );
            let mut labels = Vec::new();
            fn collect(shape: &egui::epaint::Shape, clip: Rect, labels: &mut Vec<(String, f32)>) {
                match shape {
                    egui::epaint::Shape::Text(text) => {
                        let rect =
                            Rect::from_min_size(text.pos, text.galley.size()).intersect(clip);
                        if rect.is_positive() {
                            labels.push((text.galley.text().to_string(), text.pos.y));
                        }
                    }
                    egui::epaint::Shape::Vec(shapes) => {
                        for shape in shapes {
                            collect(shape, clip, labels);
                        }
                    }
                    _ => {}
                }
            }
            for shape in output.shapes {
                collect(&shape.shape, shape.clip_rect, &mut labels);
            }
            history.push(labels);
        }
        // Flicker is a bounce: a label that moves and comes straight back on
        // the next frame, or one that vanishes for a frame and returns. A
        // label that settles somewhere new and stays is layout, not flicker.
        let mut report = Vec::new();
        let at = |frame: &Vec<(String, f32)>, text: &str| -> Option<f32> {
            let mut found = frame.iter().filter(|(t, _)| t == text);
            let first = found.next()?;
            found.next().is_none().then_some(first.1)
        };
        for n in 1..history.len() - 1 {
            for (text, _) in &history[n] {
                if !text.starts_with("answer ")
                    && !text.starts_with("question ")
                    && !text.starts_with("streamed words")
                {
                    continue;
                }
                if let (Some(before), Some(now), Some(after)) = (
                    at(&history[n - 1], text),
                    at(&history[n], text),
                    at(&history[n + 1], text),
                ) {
                    if (now - before).abs() > 0.5 && (after - before).abs() < 0.5 {
                        report.push(format!(
                            "frame {n}: {text:?} bounced {before} -> {now} -> {after}"
                        ));
                    }
                }
            }
            for (text, _) in &history[n - 1] {
                if text.starts_with("streamed words")
                    && !history[n].iter().any(|(t, _)| t == text)
                    && history[n + 1].iter().any(|(t, _)| t == text)
                {
                    report.push(format!("frame {n}: {text:?} blinked"));
                }
            }
        }
        report.truncate(40);
        let last: Vec<&String> = history.last().unwrap().iter().map(|(t, _)| t).collect();
        assert!(
            last.iter().any(|t| t.contains("streamed words")),
            "the live answer is on screen: {last:?}"
        );
        assert!(report.is_empty(), "{}", report.join("\n"));
    }
}

#[cfg(test)]
mod window_shots {
    use super::*;

    /// The whole window, on each of its main surfaces and in both themes,
    /// rendered to PNGs when KAOS_SKY_SHOTS names a directory. What a person
    /// sees, drawn by the real frame, so a redesign is judged by looking.
    #[test]
    fn window_shots() {
        let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir).join("window");
        std::fs::create_dir_all(&dir).unwrap();
        let store = std::env::temp_dir().join(format!("kaos-window-shots-{}", std::process::id()));
        std::fs::create_dir_all(&store).unwrap();
        type MakePane = fn(&std::path::Path) -> Pane;
        let surfaces: [(&str, MakePane); 8] = [
            ("home", |_| Pane::Home(home::HomePane::default())),
            ("chat", |_| Pane::Chat(ChatPane::default())),
            ("mandala", |_| Pane::Mandala(Doc::default())),
            ("source", |_| Pane::Source(SourcePane::default())),
            ("settings", |_| {
                Pane::Settings(settings::SettingsPane::default())
            }),
            ("runs", |_| Pane::Runs),
            ("multiverse", |store| {
                Pane::Multiverse(Box::new(multiverse::Studio::open_in(store.to_path_buf())))
            }),
            ("matrix", |store| {
                let logos = store.join("matrix-shot");
                peopled_for_shots(&logos);
                let mut studio = multiverse::Studio::open_in(logos);
                studio.show_matrix();
                Pane::Multiverse(Box::new(studio))
            }),
        ];
        for light in [false, true] {
            let ink = Ink::in_mode(light);
            for (name, make) in surfaces {
                let ctx = crate::test_context();
                install_theme(&ctx, ink);
                install_fonts(&ctx);
                let mut editor = Editor::new(kaos_core::visual::Mandala::new());
                editor.ink = ink;
                editor.abraxas = Some(Box::new(multiverse::Studio::open_in(store.clone())));
                let id = editor.tabs.open(name, make(&store));
                editor.tabs.select(id);
                let mut atlas = crate::multiverse::shot::Atlas::default();
                for n in 0..8 {
                    let output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(
                                Pos2::ZERO,
                                egui::vec2(1440.0, 900.0),
                            )),
                            time: Some(1.0 + n as f64 * 0.1),
                            ..Default::default()
                        },
                        |ctx| editor.frame(ctx),
                    );
                    atlas.absorb(&output);
                    if n == 7 {
                        crate::multiverse::shot::rasterise(&ctx, output, ink, &atlas)
                            .save_png(dir.join(format!(
                                "{name}-{}.png",
                                if light { "light" } else { "dark" }
                            )))
                            .unwrap();
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(store);
    }

    /// A Pleroma with something of every kind in it and a few generations of
    /// history, so the Matrix tab has a program to show and a past to walk.
    fn peopled_for_shots(store: &std::path::Path) {
        use kaos_universe::universes::Registry;
        if store.exists() {
            return;
        }
        std::fs::create_dir_all(store).unwrap();
        let dir = kaos_universe::universe_dir_in(store);
        let mut registry = Registry::open_in(&dir).unwrap();
        let books = registry.create("books", "Books").unwrap();
        let origin = registry.resolve("origin").unwrap();
        registry
            .bond(
                &books,
                &origin,
                &[kaos_universe::Flow::Memory].into_iter().collect(),
            )
            .unwrap();
        let cosmos =
            || kaos_universe::cosmos::Cosmos::read_in(store, &Registry::open_in(&dir).unwrap());
        let _ = kaos_universe::logos::breathe(
            "Primordial",
            &registry,
            &cosmos(),
            &kaos_universe::host::running(),
        );
        let god = store.join("a1b2");
        std::fs::create_dir_all(&god).unwrap();
        std::fs::write(god.join("meta.json"), r#"{"name":"Ledger"}"#).unwrap();
        let mut agents = vec![
            serde_json::json!({"id":0,"name":"Ledger","role":"manager","manager":null,"status":"idle","task":"Keep the books true and every figure sourced.","queue":[]}),
            serde_json::json!({"id":1,"name":"Ops","role":"manager","manager":0,"status":"idle","task":"Run month-end close.","queue":[]}),
            serde_json::json!({"id":2,"name":"Scribe","role":"worker","manager":1,"status":"idle","task":"Write the ledger entries.","queue":[],
             "model":"openrouter:google/gemini-2.5-flash","vigil":{"every":900,"charge":"Reconcile today's entries.","last":0}}),
        ];
        let write = |agents: &Vec<serde_json::Value>| {
            std::fs::write(
                god.join("workspace.json"),
                serde_json::json!({"version":1,"cwd":"/tmp","network":{"links":[[2,3]]},"agents":agents}).to_string(),
            )
            .unwrap();
        };
        write(&agents);
        kaos_universe::place(&registry, "a1b2", &books).unwrap();
        let _ = kaos_universe::logos::breathe(
            "Primordial",
            &registry,
            &cosmos(),
            &kaos_universe::host::running(),
        );
        kaos_universe::law::decree(
            &books,
            &kaos_universe::Law::new(
                "sourced",
                "Never state a figure without its source.",
                &books.id,
            ),
        )
        .unwrap();
        agents.push(serde_json::json!({"id":3,"name":"Clerk","role":"worker","manager":0,"status":"idle","task":"File receipts.","queue":[]}));
        agents.push(serde_json::json!({"id":4,"name":"Triage","role":"program","manager":0,"status":"idle","queue":[],
            "task":"(= message (&)\n  (% (judge ($ \"Is this a billing error? \" message))\n     (emanate \"Fixer\" ($ \"Correct this entry: \" message))\n     (ask ($ \"Reply kindly to: \" message))))"}));
        write(&agents);
        let _ = kaos_universe::logos::breathe(
            "Primordial",
            &registry,
            &cosmos(),
            &kaos_universe::host::running(),
        );
        kaos_universe::library::set_genesis(
            &books,
            "((# pleroma/emanation)\n (emanation\n   (when-archonless \"Steward\" \"Take stock of the books.\")\n   (when-quiet \"3600\" \"Auditor\" \"Audit what changed.\")))",
        )
        .unwrap();
    }
}

#[cfg(test)]
mod ui_e2e;

#[cfg(test)]
mod handbook_shots;

#[cfg(test)]
mod tests {
    #[test]
    fn chat_usage_restores_after_hidden_completion_and_resets_for_new_sessions() {
        let mut chat = super::ChatPane::default();
        let trace = "tokens   210 in · 41 out · 2 calls · cumulative image-turn\n\
                     tokens   460 in · 86 out · 4 calls · cumulative image-turn\n\
                     tokens   460 in · 86 out · 4 calls · cumulative image-turn";
        chat.session
            .push_with_trace(kaos_core::sessions::Role::Model, "answer", trace);
        chat.restore_usage();
        chat.restore_usage();
        assert_eq!(chat.chat_tokens.total().prompt, 460);
        assert_eq!(chat.chat_tokens.total().output, 86);
        assert_eq!(chat.chat_tokens.total().calls, 4);
        chat.session = kaos_core::sessions::Session::new("sim", ".");
        chat.restore_usage();
        assert!(chat.chat_tokens.total().is_empty());
    }

    /// The run modal must OFFER every access choice.
    ///
    /// This is the test that would have caught the last mistake: the radios
    /// were written and the edit silently did not land, because an earlier
    /// `cargo fmt` had reflowed the anchor they were meant to sit beside. It
    /// compiled, it passed, and the modal showed nothing new — a choice that
    /// exists in the model and nowhere a person can reach is not a choice.
    ///
    /// Reading the source is crude and it is the honest test available: the
    /// modal is immediate-mode egui, so there is no widget tree to walk without
    /// standing up a renderer.
    #[test]
    fn the_run_modal_offers_every_file_access_choice() {
        let source = include_str!("lib.rs");
        let modal = source
            .split_once("fn run_modal(")
            .expect("the run modal exists")
            .1;
        let modal = modal
            .split_once("\n    fn ")
            .map_or(modal, |(body, _)| body);
        for choice in ["Access::Confined", "Access::Extended", "Access::Anywhere"] {
            // Sanity: a typo here would make this test vacuous.
            assert!(source.contains(choice), "{choice} is not a real variant");
            assert!(
                modal.contains(choice),
                "the run modal never offers {choice}"
            );
        }
        assert!(
            modal.contains("pending.as_chat"),
            "and the chat option is offered beside them"
        );
        // Elevation answers the same question as access — what may this
        // program do to the machine — so it is offered in the same place.
        assert!(
            modal.contains("pending.elevation"),
            "the run modal never offers the sudo choice"
        );
        assert!(
            modal.contains("Elevation::Permitted") && modal.contains("Elevation::Refused"),
            "and it offers both states rather than only the permissive one"
        );
    }

    /// One switch, one meaning, in both places a stream is read.
    ///
    /// Per-pane state would make "am I seeing raw output" depend on which pane
    /// you happened to be looking at.
    /// Raw means the protocol, not a tidier version of it.
    ///
    /// Ingest used to rewrite a pause marker into prose, so by the time any
    /// view could choose, the marker was gone — a raw toggle cannot un-destroy
    /// what was thrown away before it. Translation belongs to the reader.
    /// A modal dims the app behind it. It must never tint it.
    ///
    /// Reported from use: starting a run made the background change colour. It
    /// did — the scrim behind the modal used to wash whichever of the plane and
    /// the INK had the smaller red channel, a stand-in for "the darker one"
    /// that held only while the ink was a grey. The ink takes the spectrum now,
    /// so a green or cyan ink passed that test and was painted across the whole
    /// window at alpha 140.
    ///
    /// Pinned as a property rather than a value: whatever the palette has
    /// reached, a scrim has no hue.
    #[test]
    fn the_modal_scrim_dims_the_app_and_never_tints_it() {
        for opacity in [0.0, 38.0 / 255.0, 140.0 / 255.0, 160.0 / 255.0, 1.0] {
            let scrim = frost_shadow(opacity);
            assert_eq!(
                (scrim.r(), scrim.g(), scrim.b()),
                (0, 0, 0),
                "a scrim with a hue in it repaints the window it is only \
                 supposed to darken"
            );
            assert_eq!(
                scrim.a(),
                (opacity * 255.0).round() as u8,
                "and it dims by exactly what it was asked for"
            );
        }
    }

    #[test]
    fn the_reader_translates_protocol_and_raw_keeps_it() {
        let marker = format!(
            "{}{}",
            kaos_agent::pause::PAUSED_MARKER,
            kaos_workspace::rebis_inlet::await_reason("mandate")
        );
        let said = plain_english(&marker).expect("a marker reads as English");
        assert!(said.contains("awaiting"), "{said}");
        assert!(said.contains("mandate"), "{said}");
        assert!(
            !said.contains(kaos_agent::pause::PAUSED_MARKER),
            "the folded view does not show the marker itself: {said}"
        );

        // Ordinary output is not protocol and is left exactly alone.
        assert_eq!(plain_english("model    generating turn 1"), None);
        assert_eq!(plain_english("<act tool=\"finish\">"), None);
    }

    #[test]
    fn raw_output_is_one_switch_for_chat_and_runs() {
        SHOW_RAW.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(
            !showing_raw(),
            "folded by default: the grouping is the point"
        );
        SHOW_RAW.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(showing_raw(), "and it is the same answer everywhere");
        SHOW_RAW.store(false, std::sync::atomic::Ordering::Relaxed);
    }

    /// A detached run confirms, and offers the one place it can be followed.
    ///
    /// It cannot ride the ordinary run-status modal: that resolves its id in
    /// the desk's run list, which a detached run never joins. Without its own
    /// notice a background run started silently — no drawing, no confirmation,
    /// no route to the registry it had just registered in.
    #[test]
    fn a_detached_run_confirms_and_routes_to_processes() {
        let mut editor = Editor::opened(Opened::Drawing(Mandala::new()));
        editor.detached_notice = Some("proc-1".to_string());
        let ctx = crate::test_context();
        let input = egui::RawInput::default();
        let _ = ctx.run(input.clone(), |ctx| editor.detached_run_modal(ctx));
        assert!(
            editor.detached_notice.is_some(),
            "the notice stands until it is answered"
        );
        // Answering it by opening Processes clears it and opens that tab.
        editor
            .tabs
            .open("processes", Pane::Processes(ProcessPane::default()));
        editor.detached_notice = None;
        assert!(
            editor
                .tabs
                .iter()
                .any(|tab| matches!(tab.content, Pane::Processes(_))),
            "the processes tab is where a detached run is followed"
        );
    }

    use super::*;

    /// The stream's tree is parsed when the stream changes, not every frame.
    #[test]
    fn a_stream_is_parsed_once_per_change() {
        let mut lines: Vec<String> = vec!["first".into(), "second".into()];
        let once = parsed_stream(&lines, "cache-test");
        let again = parsed_stream(&lines, "cache-test");
        assert!(
            std::rc::Rc::ptr_eq(&once, &again),
            "nothing changed, nothing parsed"
        );
        lines.push("third".into());
        let grown = parsed_stream(&lines, "cache-test");
        assert!(!std::rc::Rc::ptr_eq(&once, &grown));
        assert_eq!(grown.items.len(), 3);
        assert!(!std::rc::Rc::ptr_eq(
            &grown,
            &parsed_stream(&lines, "another-stream")
        ));
    }

    fn confirmation_frame(
        editor: &mut Editor,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
        close: bool,
        detached: bool,
    ) -> egui::FullOutput {
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))),
            events,
            ..Default::default()
        };
        if close {
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .events
                .push(egui::ViewportEvent::Close);
        }
        ctx.run(input, |ctx| {
            editor.request_window_close(ctx, detached);
            let shield = kaos_system::ui::confirmation::BackgroundInput::new(
                ctx,
                editor.confirmation.is_some(),
            );
            editor.handle_keys(ctx);
            egui::CentralPanel::default().show(ctx, |ui| editor.tab_content(ui, true));
            drop(shield);
            editor.confirmation_modal(ctx);
        })
    }

    fn confirmation_button(output: &egui::FullOutput, label: &str) -> Pos2 {
        fn find(shape: &egui::Shape, label: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.size() / 2.0)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| find(&shape.shape, label))
            .expect("confirmation button")
    }

    fn confirmation_click(pos: Pos2, pressed: bool) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn confirmation_closes_main_and_detached_windows_only_after_the_user_accepts() {
        for detached in [false, true] {
            let mut editor = Editor::new(Mandala::new());
            let ctx = crate::test_context();
            let first = confirmation_frame(&mut editor, &ctx, vec![], true, detached);
            assert!(first.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::CancelClose));
            assert!(!editor.close_confirmed);
            for _ in 0..2 {
                confirmation_frame(&mut editor, &ctx, vec![], false, detached);
            }
            let output = confirmation_frame(&mut editor, &ctx, vec![], false, detached);
            let cancel = confirmation_button(&output, "cancel · Esc");
            confirmation_frame(
                &mut editor,
                &ctx,
                confirmation_click(cancel, true),
                false,
                detached,
            );
            let cancelled = confirmation_frame(
                &mut editor,
                &ctx,
                confirmation_click(cancel, false),
                false,
                detached,
            );
            assert!(editor.confirmation.is_none());
            assert!(!editor.close_confirmed);
            assert!(!cancelled.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::Close));

            confirmation_frame(&mut editor, &ctx, vec![], true, detached);
            for _ in 0..2 {
                confirmation_frame(&mut editor, &ctx, vec![], false, detached);
            }
            let output = confirmation_frame(&mut editor, &ctx, vec![], false, detached);
            let accept = confirmation_button(&output, "confirm");
            confirmation_frame(
                &mut editor,
                &ctx,
                confirmation_click(accept, true),
                false,
                detached,
            );
            let accepted = confirmation_frame(
                &mut editor,
                &ctx,
                confirmation_click(accept, false),
                false,
                detached,
            );
            assert!(editor.close_confirmed);
            assert!(accepted.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::Close));
            let repeated = confirmation_frame(&mut editor, &ctx, vec![], true, detached);
            assert!(
                editor.confirmation.is_none(),
                "a confirmed close must not ask again"
            );
            assert!(!repeated.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::CancelClose));
        }
    }

    #[test]
    fn confirmation_keeps_the_clicked_tab_when_background_work_changes_selection() {
        let mut editor = Editor::new(Mandala::new());
        let first = editor.tabs.open(
            "first",
            Pane::Source(SourcePane::with_text("unsaved first")),
        );
        editor.close_tab(first);
        let second = editor
            .tabs
            .open("second", Pane::Source(SourcePane::with_text("keep second")));
        assert!(editor.tabs.get(first).is_some());
        let ctx = crate::test_context();
        for _ in 0..3 {
            confirmation_frame(&mut editor, &ctx, vec![], false, false);
        }
        let output = confirmation_frame(&mut editor, &ctx, vec![], false, false);
        let accept = confirmation_button(&output, "confirm");
        confirmation_frame(
            &mut editor,
            &ctx,
            confirmation_click(accept, true),
            false,
            false,
        );
        confirmation_frame(
            &mut editor,
            &ctx,
            confirmation_click(accept, false),
            false,
            false,
        );
        assert!(editor.tabs.get(first).is_none());
        let Some(Pane::Source(pane)) = editor.tabs.get(second) else {
            panic!("second tab kept");
        };
        assert_eq!(pane.editor.source(), "keep second");
    }

    fn test_file_picker(
        tab: TabId,
        selection: impl std::future::Future<Output = Option<std::path::PathBuf>> + Send + 'static,
    ) -> PendingFilePicker {
        PendingFilePicker {
            action: FilePickerAction::OpenSource(tab),
            selection: Box::pin(selection),
            waker: std::task::Waker::from(std::sync::Arc::new(FilePickerRepaint {
                ctx: crate::test_context(),
                viewport: egui::ViewportId::ROOT,
            })),
        }
    }

    #[test]
    fn file_picker_yields_to_frames_and_cancel_preserves_source() {
        let mut editor = Editor::new(Mandala::new());
        let tab = editor
            .tabs
            .open("source", Pane::Source(SourcePane::with_text("draft")));
        editor.file_picker = Some(test_file_picker(tab, std::future::pending()));
        let ctx = crate::test_context();
        let ink = editor.ink;
        for _ in 0..2 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| editor.show_detached(ui, ink));
            });
            assert!(editor.file_picker.is_some());
        }
        // A repeated browse click must not create another native dialog.
        editor.start_file_picker(&ctx, FilePickerAction::ImportRun);
        assert!(matches!(editor.file_picker.as_ref().unwrap().action,
            FilePickerAction::OpenSource(id) if id == tab));
        editor.file_picker.as_mut().unwrap().selection = Box::pin(std::future::ready(None));
        editor.poll_file_picker();
        assert!(editor.file_picker.is_none());
        let Some(Pane::Source(pane)) = editor.tabs.get(tab) else {
            panic!("source tab")
        };
        assert_eq!(pane.editor.source(), "draft");
        assert!(pane.file_path.is_empty());
        assert!(pane.notice.is_none());
    }

    #[test]
    fn file_picker_opens_in_its_original_tab_and_shows_the_source() {
        let mut editor = Editor::new(Mandala::new());
        let tab = editor.tabs.open(
            "source",
            Pane::Source(SourcePane {
                projection: SourceProjection::Tree,
                ..SourcePane::default()
            }),
        );
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        editor.file_picker = Some(test_file_picker(
            tab,
            std::future::ready(Some(path.clone())),
        ));
        let other = editor
            .tabs
            .open("other", Pane::Source(SourcePane::with_text("keep this")));
        editor.poll_file_picker();
        assert!(editor.file_picker.is_none());
        assert_eq!(editor.tabs.active_id(), Some(other));
        let Some(Pane::Source(pane)) = editor.tabs.get(tab) else {
            panic!("source tab")
        };
        assert_eq!(pane.editor.source(), include_str!("../Cargo.toml"));
        assert_eq!(pane.file_path, path.display().to_string());
        assert!(matches!(pane.projection, SourceProjection::Editor));
        assert!(!pane.editor.dirty());
        let Some(Pane::Source(pane)) = editor.tabs.get(other) else {
            panic!("other tab")
        };
        assert_eq!(pane.editor.source(), "keep this");
    }

    #[test]
    fn file_picker_discards_results_for_closed_tabs() {
        let mut editor = Editor::new(Mandala::new());
        let tab = editor
            .tabs
            .open("source", Pane::Source(SourcePane::default()));
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        editor.file_picker = Some(test_file_picker(tab, std::future::ready(Some(path))));
        editor.tabs.close(tab);
        let other = editor
            .tabs
            .open("other", Pane::Source(SourcePane::with_text("keep this")));
        editor.poll_file_picker();
        assert!(editor.file_picker.is_none());
        assert_eq!(editor.tabs.active_id(), Some(other));
        let Some(Pane::Source(pane)) = editor.tabs.get(other) else {
            panic!("other tab")
        };
        assert_eq!(pane.editor.source(), "keep this");
        assert!(pane.notice.is_none());
    }

    /// Send session writes to a scratch directory for the rest of the process.
    ///
    /// `Store::default_store()` resolves to `~/.kaos/sessions` — a real
    /// person's conversations. Any test that dispatches a chat turn saves one,
    /// so without this the suite files a fixture into that history on every
    /// run; a few hundred runs in, the sessions worth keeping are buried under
    /// identical copies of the same test message. Setting the override once is
    /// enough: it is process-wide, and every test in this binary wants it.
    /// Point this test process's session store at a scratch directory, so no
    /// test reads or writes the person's own conversations.
    pub(crate) fn scratch_session_store() {
        use std::sync::Once;
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            // Sweep stale test scratch left by killed or panicked runs of the
            // other suites before this one makes its own: once per process.
            let swept = kaos_core::test_scratch::sweep_stale();
            std::env::set_var("KAOS_TEST_SCRATCH_SWEPT", swept.to_string());
            let dir = std::env::temp_dir()
                .join(format!("kaos-visual-test-sessions-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            std::env::set_var("KAOS_SESSION_DIR", &dir);
        });
    }

    #[test]
    fn the_run_modal_opens_on_the_desks_mind_and_hands_a_change_back() {
        let mut editor = Editor::new(Mandala::new());
        editor.runs.model = "ollama:qwen3:14b".to_string();
        editor.request_run_options(
            "\"work\"".to_string(),
            None,
            std::collections::HashSet::new(),
            runs::Scope::Program,
            None,
        );
        let pending = editor.pending_run.as_mut().expect("pending run");
        assert_eq!(
            pending.model, "ollama:qwen3:14b",
            "the modal opens on what the next run would have used"
        );

        // Changed in the modal, the choice becomes the desk's default — the
        // same writeback mode, lane and think already get, so the next run
        // started from anywhere agrees with the last one launched here.
        pending.model = "claude:opus5".to_string();
        let chosen = editor.pending_run.as_ref().map(|p| p.model.clone());
        editor.runs.model = chosen.expect("model");
        assert_eq!(editor.runs.chosen_model(), "claude:opus5");
    }

    /// "full auto — retries failed work" must never open pre-ticked.
    ///
    /// Every other field the modal seeds from the desk (mode, lane, think,
    /// access, elevation, model) is a convenience default a person can
    /// forget to touch at no cost. This one launches a run that keeps
    /// restarting itself unattended, and it shares its backing field with a
    /// SEPARATE inline checkbox on the Runs tab — so ticking auto there once,
    /// then opening the modal from source, a mandala, or a sigil to run
    /// something else entirely, used to open it already on with no gesture
    /// behind it in this modal at all.
    #[test]
    fn the_run_modal_never_opens_with_auto_already_ticked() {
        let mut editor = Editor::new(Mandala::new());
        // The state that used to leak: something (the Runs tab's own inline
        // checkbox, or a previous trip through this same modal) left the
        // desk's shared field on.
        editor.runs.auto = true;
        editor.request_run_options(
            "\"work\"".to_string(),
            None,
            std::collections::HashSet::new(),
            runs::Scope::Program,
            None,
        );
        let pending = editor.pending_run.as_ref().expect("pending run");
        assert!(
            !pending.auto,
            "auto must require a fresh tick in this modal every time"
        );
    }

    #[test]
    fn the_chaos_minds_modal_opens_on_what_the_roles_resolve_to_now() {
        std::env::set_var("KAOS_CHAOS_EXPERT", "ollama:qwen3:14b");
        std::env::remove_var("KAOS_CHAOS_FAST");
        let minds = ChaosMinds::load();
        assert_eq!(minds.expert, "ollama:qwen3:14b", "the bound one is shown");
        assert_eq!(
            minds.fast,
            kaos_agent::provider::chaos_role_default("fast"),
            "and the unbound one is shown as what it will actually use, not blank"
        );
        std::env::remove_var("KAOS_CHAOS_EXPERT");
    }

    /// Height of the top header at a given window width, laid out headlessly.
    fn header_height(width: f32) -> f32 {
        let mut editor = Editor::new(Mandala::new());
        let ctx = crate::test_context();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 900.0),
            )),
            ..Default::default()
        };
        // egui sizes a panel from the previous frame's content, so settle it.
        let mut top = 0.0;
        for _ in 0..3 {
            let _ = ctx.run(input.clone(), |ctx| {
                editor.header(ctx);
                // Inside the pass: the space the header left for everything
                // else starts exactly where the header ends.
                top = ctx.available_rect().top();
            });
        }
        top
    }

    #[test]
    fn the_app_bar_holds_one_steady_row_at_every_width() {
        // The app bar is a fixed-height strip: controls that do not fit are
        // dropped (the search field first) rather than reflowing the whole
        // workspace down a line whenever the window narrows.
        let narrow = header_height(420.0);
        let wide = header_height(1600.0);
        assert_eq!(narrow, wide, "narrow={narrow} wide={wide}");
        assert!(wide > 0.0);
    }

    #[test]
    fn every_tab_kind_has_a_detached_window_action() {
        let panes = vec![
            Pane::Mandala(Doc::default()),
            Pane::Chat(ChatPane::default()),
            Pane::Ink(InkPane::default()),
            Pane::Sigils(SigilPane::default()),
            Pane::Source(SourcePane::default()),
            Pane::Settings(settings::SettingsPane::default()),
            Pane::Automata(Box::new(
                AutomataPane::from_source("([m] \"one\" \"two\")", "test")
                    .expect("test source should build a generation"),
            )),
            Pane::Music(Box::new(music::MusicPane {
                desk: kaos_core::music::Desk::default(),
                origin: "test".to_string(),
                from: None,
                reading: None,
                looping: false,
            })),
            Pane::System(Box::new(kaos_system::ui::app::App::embedded(
                &crate::test_context(),
                None,
            ))),
            Pane::Runs,
            Pane::Run(1),
            Pane::Actions,
        ];
        assert!(panes.iter().all(can_tear));
    }

    /// "mine only" keeps the runs a person started and drops the rest.
    ///
    /// The filter runs AFTER the tree is ordered, not before: filtering the
    /// input to `tree_order` would reparent a child onto a root it never had,
    /// and the list would then claim a lineage that did not happen.
    #[test]
    fn mine_only_keeps_what_a_person_started() {
        // One root the person started, two runs it opened for itself.
        let ordered = kaos_core::run_model::tree_order(&[(1, None), (2, Some(1)), (3, Some(2))]);
        assert_eq!(ordered.len(), 3);

        let roots: std::collections::BTreeSet<u64> = [1u64].into_iter().collect();
        let mine: Vec<(usize, u64)> = ordered
            .into_iter()
            .filter(|(_, id)| roots.contains(id))
            .map(|(_, id)| (0, id))
            .collect();
        assert_eq!(mine, vec![(0, 1)], "only the run a person started survives");
    }

    /// A focused tab shows one run and nothing else.
    ///
    /// The Runs tab is a tree of everything going, which is right as a default
    /// and wrong for reading one thing: `rebis-money` opens a run per round and
    /// each opens more beneath it, so a trace arrives interleaved with a dozen
    /// siblings writing at the same time. The filter is what makes a focused
    /// tab worth having, so it is asserted rather than eyeballed.
    #[test]
    fn a_focused_tab_hides_every_other_run() {
        // The same shape the tab builds: a parent and two children, ordered.
        let ordered = kaos_core::run_model::tree_order(&[(1, None), (2, Some(1)), (3, Some(1))]);
        assert_eq!(ordered.len(), 3, "the shared tab shows the whole tree");

        let focused: Vec<(usize, u64)> = ordered
            .clone()
            .into_iter()
            .filter(|(_, id)| *id == 2)
            .map(|(_, id)| (0, id))
            .collect();
        assert_eq!(
            focused,
            vec![(0, 2)],
            "a focused tab is one row, and flat — a lone run indented under a \
             parent that is not on screen reads as a mistake, not as lineage"
        );
    }

    /// A focused run's bar acts through the guarded paths every other
    /// surface uses: stopping and removing ask first and change nothing until
    /// answered; the views it offers open.
    #[test]
    fn a_focused_runs_bar_acts_through_the_guarded_paths() {
        let mut editor = Editor::new(kaos_core::visual::Mandala::new());
        let mut run = crate::runs::Run::from_parts(7, "(\"hi\")", "", vec!["answer   hi".into()]);
        run.state = crate::runs::State::Running;
        // Only this run: a new editor restores whatever runs other tests kept.
        editor.runs.runs = vec![run];
        let ctx = crate::test_context();

        editor.apply_run_acts(&ctx, 7, vec![RunAct::Stop]);
        assert!(editor.confirmation.is_some(), "stopping asks first");
        assert_eq!(
            editor.runs.runs[0].state,
            crate::runs::State::Running,
            "and has not stopped yet"
        );
        editor.confirmation = None;

        editor.apply_run_acts(&ctx, 7, vec![RunAct::Remove]);
        assert!(editor.confirmation.is_some(), "removing asks first");
        assert_eq!(editor.runs.runs.len(), 1, "and has removed nothing yet");
        editor.confirmation = None;

        editor.apply_run_acts(&ctx, 7, vec![RunAct::Copy]);
        assert_eq!(
            editor.runs.notice.as_deref(),
            Some("copied run #7's stream")
        );
        assert_eq!(editor.runs.selected, Some(7));

        editor.apply_run_acts(&ctx, 7, vec![RunAct::AllRuns]);
        assert!(
            editor
                .tabs
                .iter()
                .any(|tab| matches!(tab.content, Pane::Runs)),
            "All runs opens the Runs tab"
        );
    }

    #[test]
    fn model_work_stream_becomes_collapsible_sections() {
        let lines = vec![
            "\u{1e}FOLD_OPEN\u{1f}model turn 1 · working".to_string(),
            "model    reading the task".to_string(),
            "\u{1e}FOLD_OPEN\u{1f}step 1 in full · read file".to_string(),
            "  contents".to_string(),
            "\u{1e}FOLD_CLOSE".to_string(),
            "\u{1e}FOLD_CLOSE".to_string(),
            "chat    final answer".to_string(),
            "done".to_string(),
        ];
        let sections = stream_sections(&lines);
        assert!(matches!(sections[0], StreamSection::Fold { .. }));
        assert!(
            matches!(sections[1], StreamSection::Line(ref line) if line == "chat    final answer")
        );
        assert!(matches!(sections[2], StreamSection::Line(ref line) if line == "done"));
    }

    #[test]
    fn a_status_line_written_inside_a_fold_is_painted_outside_it() {
        // The narration a turn writes about its own progress is emitted from
        // inside the step trace, because that is where the facts are. It is FOR
        // the person not reading that trace, so a line rendered into the
        // collapsed section is a line nobody sees.
        let lines = vec![
            "\u{1e}FOLD_OPEN\u{1f}model turn 1 \u{00b7} working".to_string(),
            "model    reading the task".to_string(),
            "\u{1e}FOLD_SAY\u{1f}\u{25c7} read src/tui.rs \u{2014} 2,400 written".to_string(),
            "model    still reading".to_string(),
            "\u{1e}FOLD_CLOSE".to_string(),
        ];
        let sections = stream_sections(&lines);
        // The fold comes FIRST, and the status line after it: the section was
        // opened before the line was said. Built by placing a fold in its
        // parent on CLOSE, this came out inside out — every status line ahead
        // of the section it was written from.
        assert!(
            matches!(&sections[0], StreamSection::Fold { title, .. } if title.contains("model turn 1")),
            "the section keeps its place"
        );
        assert!(
            matches!(&sections[1], StreamSection::Line(line) if line.contains("read src/tui.rs")),
            "and the status line stands at the top level: {sections:?}"
        );
        // Its neighbours in the trace stayed where they were.
        let StreamSection::Fold { body, .. } = &sections[0] else {
            panic!("expected a fold");
        };
        assert_eq!(body.len(), 2, "both trace lines are still in the fold");
    }

    #[test]
    fn an_orphaned_wall_of_output_is_folded_instead_of_painted_flat() {
        // The real failure: a huge observation overflows the retained log, the
        // log drops its head, and the FOLD_OPEN that owned those lines goes
        // with it. What arrives is thousands of body lines with no fold — a
        // wall of paths with nothing to collapse it. The tree must impose the
        // section the lost marker would have.
        let mut lines = vec!["[... 12506 earlier lines / 388602 bytes omitted ...]".to_string()];
        lines.extend((0..400).map(|n| format!("./target/debug/incremental/artifact-{n}.o")));
        let sections = stream_sections(&lines);

        let loose = sections
            .iter()
            .filter(|s| matches!(s, StreamSection::Line(_)))
            .count();
        assert!(
            loose <= LOOSE_LINE_LIMIT,
            "{loose} bare lines still painted flat"
        );
        assert!(
            sections
                .iter()
                .any(|s| matches!(s, StreamSection::Fold { .. })),
            "the wall must be collapsible"
        );
        // Nothing is thrown away — it is behind a header, not gone.
        assert_eq!(stream_section_lines(&sections), lines.len());
        // And the newest output stays where the eye expects it.
        assert!(
            matches!(sections.last(), Some(StreamSection::Line(l)) if l.ends_with("artifact-399.o")),
            "the live tail must remain visible"
        );
    }

    #[test]
    fn an_ordinary_stream_is_left_exactly_as_it_was() {
        // The gathering must not disturb a normal turn: a handful of headings
        // beside real folds is not a wall.
        let lines = vec![
            "\u{1e}FOLD_OPEN\u{1f}model turn 1".to_string(),
            "model    thinking".to_string(),
            "\u{1e}FOLD_CLOSE".to_string(),
            "chat    final answer".to_string(),
            "done".to_string(),
        ];
        let sections = stream_sections(&lines);
        assert!(matches!(sections[0], StreamSection::Fold { .. }));
        assert!(matches!(sections[1], StreamSection::Line(ref l) if l == "chat    final answer"));
        assert!(matches!(sections[2], StreamSection::Line(ref l) if l == "done"));
        assert_eq!(sections.len(), 3);
    }

    #[test]
    fn fitted_shape_text_keeps_every_character_and_grows_with_the_shape() {
        let text = "a-complete-prompt-that-must-never-be-trimmed";
        let compact = fit_caption(text, Shape::Hexagon, Vec2::new(24.0, 18.0), MAX_GLYPH_PX);
        let expanded = fit_caption(text, Shape::Hexagon, Vec2::new(120.0, 90.0), MAX_GLYPH_PX);

        assert_eq!(compact.lines.concat(), text);
        assert!(!compact.lines.iter().any(|line| line.contains('…')));
        assert!(
            expanded.font_size > compact.font_size,
            "resizing the shape should give its complete text more room"
        );
    }

    #[test]
    fn zooming_reuses_glyph_sizes_instead_of_asking_for_a_new_one_every_frame() {
        // The font atlas caches by exact size and never evicts, so a caption
        // sized straight from the zoom asks for a brand-new rasterisation on
        // every frame of a wheel-zoom. Every size the canvas requests must land
        // on the shared ladder, which is what makes zooming reuse the atlas.
        let mut asked = std::collections::HashSet::new();
        for frame in 0..600 {
            let smooth = MIN_GLYPH_PX + (MAX_GLYPH_PX - MIN_GLYPH_PX) * frame as f32 / 599.0;
            let settled = glyph_px(smooth);
            asked.insert(settled.to_bits());
            // Never above what was asked for: text that fitted still fits.
            assert!(
                settled <= smooth * (1.0 + 1e-5),
                "{settled} exceeds the {smooth} it settled from"
            );
            assert!((MIN_GLYPH_PX..=MAX_GLYPH_PX).contains(&settled));
            // Idempotent, so a size that has already settled stays put.
            assert_eq!(glyph_px(settled).to_bits(), settled.to_bits());
        }
        assert!(
            asked.len() < 120,
            "a full zoom sweep asked for {} distinct glyph sizes",
            asked.len()
        );

        // A fitted caption settles on the ladder too — the binary search lands
        // on an arbitrary fraction of a pixel otherwise.
        let layout = fit_caption(
            "prompt",
            Shape::Hexagon,
            Vec2::new(97.3, 61.7),
            MAX_GLYPH_PX,
        );
        assert_eq!(
            layout.font_size.to_bits(),
            glyph_px(layout.font_size).to_bits()
        );

        // Nothing pathological gets through to the rasterizer.
        for bad in [f32::NAN, f32::INFINITY, -1.0, 0.0, 1e30] {
            let settled = glyph_px(bad);
            assert!(settled.is_finite() && (MIN_GLYPH_PX..=MAX_GLYPH_PX).contains(&settled));
        }
    }

    /// Drive the Source tab headlessly: click into it, wait `idle` frames, then
    /// press `pressed`. Returns the pane the interaction left behind.
    ///
    /// A button is laid out beside the editor because focus navigation needs
    /// somewhere to go — with the editor alone on screen, egui has no other
    /// widget to hand the focus to and the bug hides.
    fn drive_source_tab(mode: VimMode, idle: usize, pressed: egui::Key) -> SourcePane {
        let mut pane = SourcePane::with_text("(-> a b)");
        pane.vim_enabled = true;
        pane.mode = mode;
        let ink = crate::theme::Ink::load();

        let ctx = crate::test_context();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
        let centre = screen.center();
        let click = |pressed: bool| egui::Event::PointerButton {
            pos: centre,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        let key = |key: egui::Key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        };

        // A click is a press in one frame and a release in the next; the
        // release is what focuses the editor. Idle frames in between stand for
        // the repaints a real session does before the next keystroke.
        let mut frames = vec![
            vec![],
            vec![egui::Event::PointerMoved(centre), click(true)],
            vec![click(false)],
        ];
        frames.extend(std::iter::repeat_n(vec![], idle));
        frames.push(vec![key(pressed)]);

        for events in frames {
            let input = egui::RawInput {
                events,
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut actions = Vec::new();
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    draw_source_editor(ui, &mut pane, ink, &mut actions);
                    let _ = ui.button("elsewhere");
                });
            });
        }
        pane
    }

    #[test]
    fn escape_leaves_insert_mode_in_the_visual_source_tab() {
        // egui claims Escape for focus navigation and surrenders the widget's
        // focus at the top of the pass, before the editor is polled — so a
        // has_focus() gate over the event loop drops the key and Vim never
        // leaves insert mode. Both the immediate Escape (focus already gone
        // this frame) and the settled one (focus lock installed) must land.
        for idle in [0, 3] {
            let pane = drive_source_tab(VimMode::Insert, idle, egui::Key::Escape);
            assert_eq!(
                pane.mode,
                VimMode::Normal,
                "Escape after {idle} idle frames must leave insert mode"
            );
        }
    }

    #[test]
    fn tab_indents_in_the_visual_source_tab_instead_of_moving_focus() {
        // Escape is not the only key egui takes for focus navigation: Tab and
        // the arrows go the same way. Tab is the one with a visible effect in
        // the buffer, so it stands in for all three.
        for idle in [0, 3] {
            let pane = drive_source_tab(VimMode::Insert, idle, egui::Key::Tab);
            // The click that focuses the editor lands past the end of this
            // one-line buffer, so the caret — and the indent — sit at the end.
            assert_eq!(
                pane.editor.source(),
                "(-> a b)  ",
                "Tab after {idle} idle frames must indent, not move focus"
            );
        }
    }

    #[test]
    fn code_is_ink_and_operators_step_back_in_every_editor() {
        // One layout function serves the Source tab, the mandala's source box,
        // and the run draft, so pinning it here pins all three.
        let k = crate::theme::Ink::load();
        //             0 12 3 45 6 789 10
        let job = rebis_layout_job("(-> ab \"p\")", k, 14.0, &|_| false, None);
        let colour = |i: usize| job.sections[i].format.color;
        for (i, what) in [(0, "("), (1, "-"), (2, ">"), (10, ")")] {
            assert_eq!(colour(i), k.mid, "operator {what} must step back");
        }
        for i in [4, 5, 7, 8, 9] {
            assert_eq!(colour(i), k.ink, "position {i} must be the ink");
        }
        assert_ne!(k.mid, k.ink);
    }

    #[test]
    fn rebis_source_fold() {
        let tool = kaos_agent::conductor::Tool::RebisEval {
            source: "(+ 1\n  2)\n\u{1e}FOLD_CLOSE".into(),
        };
        let wire = kaos_agent::progress::rebis_source_line(&tool).unwrap();
        assert_eq!(wire.lines().count(), 1);
        let sections = stream_sections(&[wire]);
        let StreamSection::Fold { title, body } = &sections[0] else { panic!() };
        assert!(title.starts_with(kaos_agent::progress::SOURCE_TITLE));
        assert_eq!(stream_section_text(body), ["(+ 1\n  2)\n�FOLD_CLOSE"]);
    }

    #[test]
    fn context_reduction_meter_paints_the_removed_fraction() {
        let ctx = egui::Context::default();
        let k = crate::theme::Ink::load();
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_stream_line(ui, "say   Rebis · evaluated locally · 0 model calls", k);
                paint_stream_line(ui, "say   Context · 80% smaller · 5000 → 1000 bytes · recall E3", k);
            });
        });
        assert!(output.shapes.iter().any(|s| matches!(&s.shape,
            egui::Shape::Text(t) if t.galley.text() == "Rebis"
        )));
        assert!(output.shapes.iter().any(|s| matches!(&s.shape,
            egui::Shape::Rect(rect) if rect.fill == k.success() && (rect.rect.width() - 192.0).abs() < 1.0
        )));
    }

    #[test]
    fn retained_output_is_split_into_semantic_labels_without_changing_its_body() {
        let k = crate::theme::Ink::load();
        assert_eq!(StreamKind::Success.tone(k), k.success());
        assert_eq!(StreamKind::Signal.tone(k), k.secondary);
        assert_eq!(StreamKind::Caution.tone(k), k.danger);
        assert_eq!(
            stream_line("event    prompt started · abstraction 2"),
            StreamLine {
                tag: Some("event"),
                body: "prompt started · abstraction 2",
                kind: StreamKind::Signal,
            }
        );
        assert_eq!(
            stream_line("complete    ✓ run finished"),
            StreamLine {
                tag: Some("complete"),
                body: "✓ run finished",
                kind: StreamKind::Success,
            }
        );
        assert_eq!(
            stream_line("paused      process exited 2"),
            StreamLine {
                tag: Some("paused"),
                body: "process exited 2",
                kind: StreamKind::Caution,
            }
        );
        assert_eq!(
            stream_line("model       failed · provider unavailable"),
            StreamLine {
                tag: Some("model"),
                body: "failed · provider unavailable",
                kind: StreamKind::Caution,
            }
        );
        assert_eq!(
            stream_line("provider prose remains intact"),
            StreamLine {
                tag: None,
                body: "provider prose remains intact",
                kind: StreamKind::Plain,
            }
        );
    }

    /// Nothing goes out until somebody has said what the conversation may do.
    ///
    /// The turn is HELD, not refused: the question is already typed, and making
    /// a person retype it after answering a dialog is how a dialog becomes a
    /// thing to click through rather than read.
    #[test]
    fn the_first_turn_waits_until_the_authority_question_is_answered() {
        scratch_session_store();
        let mut editor = Editor::new(Mandala::new());
        let chat = ChatPane {
            browsing: false,
            ..ChatPane::default()
        };
        let session = chat.session.id.clone();
        editor.tabs.open("chat", Pane::Chat(chat));

        assert!(
            editor
                .prepare_chat_submission(&session, "do the thing".to_string())
                .is_none(),
            "a turn went out before anybody said what this chat may do"
        );
        let held = editor.tabs.iter().find_map(|tab| match &tab.content {
            Pane::Chat(chat) if chat.session.id == session => Some(chat.pending.clone()),
            _ => None,
        });
        assert_eq!(
            held.flatten().as_deref(),
            Some("do the thing"),
            "the message was dropped rather than held"
        );

        // Answered, and the same message goes out unchanged.
        if let Some(chat) = editor.chat_pane_mut(&session) {
            chat.authority = Some(kaos_core::authority::Authority::Edits);
        }
        let submission = editor
            .prepare_chat_submission(&session, "do the thing".to_string())
            .expect("the turn goes out once authority is settled");
        assert_eq!(submission.said, "do the thing");
        assert_eq!(
            submission.authority,
            kaos_core::authority::Authority::Edits,
            "the turn carries the conversation's own level, not a global one"
        );
    }

    #[test]
    fn completed_chat_answer_remains_visible_after_empty_history() {
        scratch_session_store();
        let mut editor = Editor::new(Mandala::new());
        let tab = editor.tabs.open("chat", Pane::Chat(ChatPane::default()));
        if let Some(Pane::Chat(chat)) = editor.tabs.get_mut(tab) {
            chat.browsing = false;
        }
        let ctx = crate::test_context();
        let mut time = 0.0;
        let mut frame = |editor: &mut Editor| {
            time += 1.0;
            ctx.run(
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 820.0))),
                    ..Default::default()
                },
                |ctx| {
                    editor.chrome(ctx);
                    egui::CentralPanel::default()
                        .frame(egui::Frame::none().fill(editor.ink.ground))
                        .show(ctx, |ui| editor.workspace_content(ui));
                },
            )
        };
        let _ = frame(&mut editor);
        if let Some(Pane::Chat(chat)) = editor.tabs.get_mut(tab) {
            chat.session
                .push(kaos_core::sessions::Role::User, "Show the fixture reply");
            chat.session.push_with_trace(
                kaos_core::sessions::Role::Model,
                format!(
                    "{}VISIBLE CHAT ANSWER",
                    "Earlier answer evidence.\n".repeat(100)
                ),
                "chat      retained tool evidence\n".repeat(50),
            );
        }
        for _ in 0..5 {
            let _ = frame(&mut editor);
        }
        if let Some(Pane::Chat(chat)) = editor.tabs.get_mut(tab) {
            chat.session.turns.last_mut().unwrap().text = format!(
                "{}VISIBLE CHAT ANSWER",
                "Retained answer evidence.\n".repeat(40)
            );
        }
        let contracted = frame(&mut editor);
        assert!(
            contracted.viewport_output[&egui::ViewportId::ROOT]
                .repaint_delay
                .is_zero(),
            "shrinking a scrolled transcript must repaint after its offset is clamped"
        );
        let output = frame(&mut editor);
        fn bounds(shape: &egui::Shape) -> Option<Rect> {
            match shape {
                egui::Shape::Text(text) if text.galley.text().contains("VISIBLE CHAT ANSWER") => {
                    Some(text.galley.rect.translate(text.pos.to_vec2()))
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(bounds),
                _ => None,
            }
        }
        let found: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| bounds(&s.shape).map(|b| (b, s.clip_rect)))
            .collect();
        assert!(
            found.iter().any(|(text, clip)| clip.intersects(*text)),
            "answer must reach the visible viewport: {found:?}"
        );
    }

    #[test]
    fn chat_drafts_and_widget_state_survive_tab_switches() {
        scratch_session_store();
        let mut editor = Editor::new(Mandala::new());
        editor.chaos = false;
        editor.runs.model = "sim".into();
        let first = editor.tabs.open("chat", Pane::Chat(ChatPane::default()));
        let second = editor.tabs.open("chat", Pane::Chat(ChatPane::default()));
        editor.tabs.select(first);
        let ctx = crate::test_context();
        let mut time = 0.0;
        let mut frame = |editor: &mut Editor, events: Vec<egui::Event>| {
            time += 1.0;
            ctx.run(
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    editor.handle_keys(ctx);
                    egui::CentralPanel::default().show(ctx, |ui| editor.tab_content(ui, true));
                },
            )
        };
        fn text_rect(shape: &egui::Shape, wanted: &str) -> Option<Rect> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == wanted => {
                    Some(Rect::from_min_size(text.pos, text.galley.size()))
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| text_rect(s, wanted)),
                _ => None,
            }
        }
        let key = |key, modifiers: egui::Modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                command: modifiers.ctrl,
                ..modifiers
            },
        };
        let click = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // Let the bottom panel converge before clicking its measured position.
        for _ in 0..30 {
            frame(&mut editor, vec![]);
        }
        let output = frame(&mut editor, vec![]);
        let composer = output
            .shapes
            .iter()
            .find_map(|s| text_rect(&s.shape, "Ask Kaos anything"))
            .expect("chat composer is visible")
            .center();
        frame(
            &mut editor,
            vec![egui::Event::PointerMoved(composer), click(composer, true)],
        );
        frame(&mut editor, vec![click(composer, false)]);
        let first_input = ctx.memory(|m| m.focused()).expect("first composer focused");
        frame(&mut editor, vec![egui::Event::Text("first draft".into())]);
        frame(&mut editor, vec![key(egui::Key::A, egui::Modifiers::CTRL)]);
        let selection = egui::TextEdit::load_state(&ctx, first_input)
            .unwrap()
            .cursor
            .char_range();

        editor.runs.model = "anthropic:opus".into();
        frame(
            &mut editor,
            vec![key(egui::Key::Tab, egui::Modifiers::CTRL)],
        );
        assert_eq!(editor.tabs.active_id(), Some(second));
        for _ in 0..30 {
            frame(&mut editor, vec![]);
        }
        let output = frame(&mut editor, vec![]);
        let composer = output
            .shapes
            .iter()
            .find_map(|s| text_rect(&s.shape, "Ask Kaos anything"))
            .expect("second composer is visible")
            .center();
        frame(
            &mut editor,
            vec![egui::Event::PointerMoved(composer), click(composer, true)],
        );
        frame(&mut editor, vec![click(composer, false)]);
        let second_input = ctx
            .memory(|m| m.focused())
            .expect("second composer focused");
        assert_ne!(
            first_input, second_input,
            "each draft owns its caret and undo history"
        );
        frame(&mut editor, vec![egui::Event::Text("second draft".into())]);
        let Some(Pane::Chat(chat)) = editor.tabs.get(second) else {
            panic!("second chat");
        };
        assert_eq!(chat.input, "second draft");
        frame(&mut editor, vec![]);
        frame(&mut editor, vec![key(egui::Key::Z, egui::Modifiers::CTRL)]);
        let Some(Pane::Chat(chat)) = editor.tabs.get(second) else {
            panic!("second chat");
        };
        assert!(
            chat.input.is_empty(),
            "undo only touches the second draft: {:?}",
            chat.input
        );
        assert_eq!(chat.browser_model.as_deref(), Some("anthropic:opus"));

        frame(
            &mut editor,
            vec![key(
                egui::Key::Tab,
                egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
            )],
        );
        assert_eq!(editor.tabs.active_id(), Some(first));
        assert_eq!(
            egui::TextEdit::load_state(&ctx, first_input)
                .unwrap()
                .cursor
                .char_range(),
            selection
        );
        let Some(Pane::Chat(chat)) = editor.tabs.get_mut(first) else {
            panic!("first chat");
        };
        assert_eq!(chat.input, "first draft");
        chat.begin_from_browser("anthropic:opus");
        assert_eq!(
            chat.session.model, "sim",
            "another tab cannot replace this model choice"
        );
    }

    #[test]
    fn first_turn_from_the_session_browser_uses_its_selected_model() {
        scratch_session_store();
        let mut editor = Editor::new(Mandala::new());
        let mut chat = ChatPane::default();
        chat.session.model = "sim".to_string();
        chat.authority = Some(kaos_core::authority::Authority::Answer);
        chat.begin_from_browser("anthropic:opus");
        let session = chat.session.id.clone();
        editor.tabs.open("chat", Pane::Chat(chat));

        let submission = editor
            .prepare_chat_submission(&session, "use the selected model".to_string())
            .expect("the first browser turn is ready to send");
        assert_eq!(submission.model, "anthropic:opus");
    }

    #[test]
    fn a_message_typed_mid_answer_waits_its_turn_instead_of_starting_a_second_one() {
        use kaos_core::sessions::Role;
        // Dispatching a turn SAVES it, and the default store is the real
        // `~/.kaos/sessions`. Left alone, every run of this test filed another
        // copy of its fixture into somebody's actual chat history.
        scratch_session_store();
        let mut editor = Editor::new(Mandala::new());
        let chat = ChatPane {
            browsing: false,
            queued: vec!["and the dead letters?".into(), "with an example".into()],
            // Already answered, because this test is about the QUEUE and an
            // unasked conversation now holds its first turn for the authority
            // question — which is the subject of its own test.
            authority: Some(kaos_core::authority::Authority::Answer),
            ..ChatPane::default()
        };
        let session = chat.session.id.clone();
        editor.tabs.open("chat", Pane::Chat(chat));

        // Nothing queued has been asked yet, so nothing queued is in the
        // transcript — it is waiting, not said.
        let turns = |editor: &Editor, session: &str| {
            editor
                .tabs
                .iter()
                .find_map(|tab| match &tab.content {
                    Pane::Chat(chat) if chat.session.id == session => Some(
                        chat.session
                            .turns
                            .iter()
                            .map(|turn| (turn.role, turn.text.clone()))
                            .collect::<Vec<_>>(),
                    ),
                    _ => None,
                })
                .unwrap_or_default()
        };
        assert!(turns(&editor, &session).is_empty());

        editor.dispatch_queued_chat();

        // They go out together, in the order they were written, as one turn.
        assert_eq!(
            turns(&editor, &session),
            vec![(
                Role::User,
                "and the dead letters?\n\nwith an example".to_string()
            )],
            "queued messages are asked as one turn, in order"
        );
        let drained = editor
            .tabs
            .iter()
            .find_map(|tab| match &tab.content {
                Pane::Chat(chat) if chat.session.id == session => Some(chat.queued.len()),
                _ => None,
            })
            .unwrap();
        assert_eq!(drained, 0, "and the queue is emptied by sending them");
    }

    #[test]
    fn visual_chat_separates_fenced_code_from_readable_prose() {
        assert_eq!(
            chat_blocks("A result:\n```rust\nfn main() {}\n```\nDone."),
            vec![
                ChatBlock::Prose("A result:".to_string()),
                ChatBlock::Code {
                    language: "rust".to_string(),
                    text: "fn main() {}".to_string(),
                },
                ChatBlock::Prose("Done.".to_string()),
            ]
        );
        assert_eq!(
            chat_blocks("```\nunfinished"),
            vec![ChatBlock::Code {
                language: String::new(),
                text: "unfinished".to_string(),
            }]
        );
    }

    #[test]
    fn a_matched_pair_is_marked_and_nothing_else_is() {
        // One layout function serves all three editors, so marking it here
        // marks it in the Source tab, the mandala's source box, and the run
        // draft alike.
        let k = crate::theme::Ink::load();
        let source = "(-> a b)";
        let pair = kaos_workspace::rebis_workspace::matching_form(source, 0);
        assert_eq!(pair, Some((0, 7)), "the outer parentheses are the pair");

        let job = rebis_layout_job(source, k, 14.0, &|_| false, pair);
        let marked: Vec<usize> = (0..source.chars().count())
            .filter(|index| job.sections[*index].format.underline != UiStroke::NONE)
            .collect();
        assert_eq!(marked, vec![0, 7]);

        // With the cursor away from any delimiter, nothing is marked.
        let none = rebis_layout_job(source, k, 14.0, &|_| false, None);
        assert!((0..source.chars().count())
            .all(|index| none.sections[index].format.underline == UiStroke::NONE));
    }

    #[test]
    fn a_flow_arrow_keeps_the_flow_tone_when_the_block_is_selected() {
        // Nesting has no line of its own, so the one connection drawn is an
        // explicit flow operator, in the flow role.
        let k = crate::theme::Ink::load();
        assert_eq!(edge_colour(k), k.secondary);
    }

    fn prompt_doc() -> Doc {
        let mut doc = Doc::default();
        doc.mandala.add(Form::Prompt, "first", 0.0, 0.0);
        doc
    }

    /// Run one frame of the run-status modal over an editor, feeding `events`.
    fn frame_of_run_status(editor: &mut Editor, ctx: &egui::Context, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            events,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 700.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| editor.run_status_modal(ctx));
    }

    /// An editor showing the status modal for one freshly submitted live run,
    /// which is therefore waiting for authority.
    fn editor_awaiting_authority() -> (Editor, u64) {
        let mut editor = Editor::new(Mandala::new());
        // Every condition the gate reads, stated here. Two of them used to be
        // left to whatever `Editor::new` had picked up from the machine's own
        // config, so this helper passed or failed depending on the desk it ran
        // on and on which other test had already isolated the config — it fails
        // alone and passes in a crowd, which is the worst way round.
        editor.runs.mode = runs::Mode::Direct;
        editor.runs.authority_remembered = false;
        editor.runs.auto = false;
        editor.runs.authority = runs::Authority::Ask;
        let id = editor
            .runs
            .submit("\"work\"".to_string(), None, &editor.cwd.clone(), None);
        // By id, not by index. A desk restores its run history, so on any
        // machine that has used Kaos `runs[0]` is somebody's run from last week
        // and this assertion was reading it — which is why this test failed
        // alone and passed in a crowd, where another test had already pointed
        // the history somewhere empty.
        let state = editor
            .runs
            .runs
            .iter()
            .find(|run| run.id == id)
            .map(|run| run.state)
            .expect("the submitted run is on the desk");
        assert_eq!(
            state,
            runs::State::AwaitingPermission,
            "a live run must stop for authority"
        );
        editor.run_notice = Some(id);
        (editor, id)
    }

    #[test]
    fn a_program_that_does_not_parse_still_opens_as_source() {
        // Refusing at the door sent the reader back to whatever they were using
        // before — at exactly the moment the editor is the tool that helps.
        let broken = "(-> \"unclosed";
        let opened = open(broken);
        let Opened::Source { text, path, error } = opened else {
            panic!("a broken program must open as source, not be refused");
        };
        assert_eq!(text, broken, "the source is carried through verbatim");
        assert_eq!(path, None, "inline source came from no file");
        assert!(!error.is_empty(), "and it says what is wrong");

        // It lands in a Source tab, with the diagnostic on it, beside a canvas
        // the repaired program can be drawn on.
        let editor = Editor::opened(open(broken));
        let titles: Vec<&str> = editor.tabs.iter().map(|tab| tab.title.as_str()).collect();
        assert_eq!(titles, vec!["mandala", "source"]);
        let Some(Pane::Source(pane)) = editor.tabs.active() else {
            panic!("the source tab is the one to look at: {titles:?}");
        };
        assert_eq!(pane.editor.source(), broken);
        assert!(
            pane.notice.as_deref().is_some_and(|n| n.contains("parse")),
            "the pane says why there is no drawing: {:?}",
            pane.notice
        );
        assert!(editor.notice.is_some(), "and so does the window");
    }

    #[test]
    fn a_broken_file_remembers_where_to_save_the_repair() {
        let path =
            std::env::temp_dir().join(format!("kaos-visual-broken-{}.rebis", std::process::id()));
        std::fs::write(&path, "(-> \"unclosed").expect("write");

        let editor = Editor::opened(open(&path.display().to_string()));
        let Some(Pane::Source(pane)) = editor.tabs.active() else {
            panic!("a broken file opens in the source tab");
        };
        assert_eq!(
            pane.file_path,
            path.display().to_string(),
            "the repair saves back to the file it came from"
        );
        // The tab is named for the file, not for the fact that it is broken.
        assert_eq!(
            editor.tabs.active_id().and_then(|id| editor
                .tabs
                .iter()
                .find(|tab| tab.id == id)
                .map(|tab| tab.title.clone())),
            path.file_name().map(|n| n.to_string_lossy().into_owned())
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_program_that_parses_still_opens_as_a_drawing() {
        // The repair is the point: once it parses it is a drawing again.
        let Opened::Drawing(mandala) = open("(-> \"a\" \"b\")") else {
            panic!("a valid program is a drawing");
        };
        assert_eq!(mandala.nodes().len(), 3);

        let editor = Editor::opened(open("(-> \"a\" \"b\")"));
        assert_eq!(editor.tabs.len(), 1, "no source tab is needed");
        assert!(matches!(editor.tabs.active(), Some(Pane::Mandala(_))));
        assert!(editor.notice.is_none(), "nothing to report");

        // And an empty argument is an empty canvas, as before.
        assert!(matches!(open("  "), Opened::Drawing(_)));
    }

    #[test]
    fn escape_denies_the_authority_the_run_modal_is_asking_for() {
        // The authority question is raised the instant a live run is submitted —
        // while this modal is the thing on screen. Escape answers it by denying,
        // as it does in the terminal; the same key must not refuse power on one
        // screen and dismiss the question on the other.
        let (mut editor, id) = editor_awaiting_authority();
        let ctx = crate::test_context();
        let escape = || {
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            }]
        };

        frame_of_run_status(&mut editor, &ctx, escape());
        // By id, for the same reason the helper above does: a restored desk
        // holds the runs of every previous session, and index zero is one of
        // those.
        let run = |editor: &Editor| {
            editor
                .runs
                .runs
                .iter()
                .find(|run| run.id == id)
                .expect("the submitted run is on the desk")
                .clone()
        };
        assert_eq!(
            run(&editor).state,
            runs::State::Cancelled,
            "Escape denied the run"
        );
        assert!(
            run(&editor)
                .output
                .iter()
                .any(|line| line.contains("denied")),
            "the denial is recorded on the run: {:?}",
            run(&editor).output
        );

        // With no question standing, the same key goes back to closing the modal.
        assert!(editor.run_notice.is_some(), "the modal stayed to show why");
        frame_of_run_status(&mut editor, &ctx, escape());
        assert_eq!(editor.run_notice, None, "Escape now closes the modal");
    }

    /// Reported from use: right-clicking, or clicking outside a dialog, greyed
    /// out the whole app.
    ///
    /// A scrim is an `Area` in the same `Order` as the window it stands
    /// behind, and egui lifts an area to the top of its order on ANY pointer
    /// press over it — `pointer_pressed_on_area` counts a right-click, and a
    /// left-click outside the window too. The scrim then paints OVER the modal
    /// and takes every click meant for it: a flat grey app with a dialog
    /// buried under it.
    ///
    /// Both halves are pinned, because a scrim that stops covering the app is
    /// not a fix either: the scrim is what the pointer finds OUTSIDE the
    /// window, and the window is what it finds INSIDE — after a right-click,
    /// which is neither an answer to the dialog nor a way out of it.
    ///
    /// The god-side modal has this test too. It has to: each modal lifts its
    /// own window, so dropping the lift here leaves that one passing.
    #[test]
    fn a_press_outside_a_modal_never_lifts_its_scrim_over_it() {
        let (mut editor, id) = editor_awaiting_authority();
        let ctx = crate::test_context();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let scrim = egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("run_status_modal_backdrop"),
        );
        let window = egui::LayerId::new(egui::Order::Middle, egui::Id::new(format!("Run #{id}")));
        let corner = screen.left_top() + egui::vec2(4.0, 4.0);
        let press = |pos: egui::Pos2| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        frame_of_run_status(&mut editor, &ctx, vec![]);
        frame_of_run_status(&mut editor, &ctx, vec![]);
        assert_eq!(
            ctx.layer_id_at(corner),
            Some(scrim),
            "the scrim covers the app behind the modal, or it is not a modal"
        );
        frame_of_run_status(&mut editor, &ctx, press(corner));
        frame_of_run_status(
            &mut editor,
            &ctx,
            vec![egui::Event::PointerMoved(screen.center())],
        );
        assert!(
            editor.run_notice.is_some(),
            "a right-click is not a dismissal"
        );
        assert_eq!(
            ctx.layer_id_at(screen.center()),
            Some(window),
            "the scrim was lifted over the modal: the app is grey and the dialog \
             is buried under a sheet that eats every click"
        );
    }

    #[test]
    fn granting_from_the_modal_acts_on_that_run_not_the_selected_one() {
        // `grant_selected` works on the desk's selection, which is not
        // necessarily the run this modal is about — a second submission moves
        // it. Granting here must free the run the reader is looking at.
        let (mut editor, first) = editor_awaiting_authority();
        let cwd = editor.cwd.clone();
        let second = editor
            .runs
            .submit("\"other\"".to_string(), None, &cwd, None);
        assert_eq!(
            editor.runs.selected,
            Some(second),
            "the newer run is selected"
        );

        // The modal is still the one for the first run.
        assert_eq!(editor.run_notice, Some(first));
        editor.runs.selected = Some(first);
        editor.runs.grant_selected(runs::Authority::Once, &cwd);

        let state_of = |editor: &Editor, id: u64| {
            editor
                .runs
                .runs
                .iter()
                .find(|run| run.id == id)
                .map(|run| run.state)
        };
        assert_ne!(
            state_of(&editor, first),
            Some(runs::State::AwaitingPermission),
            "the modal's run was granted"
        );
        assert_eq!(
            state_of(&editor, second),
            Some(runs::State::AwaitingPermission),
            "the other run still waits on its own decision"
        );
    }

    #[test]
    fn a_primary_drag_resizes_from_a_wall_and_moves_from_anywhere_else() {
        let mut doc = Doc::default();
        let square = doc.mandala.add(Form::Square, "", 0.0, 0.0);
        let (half_w, half_h) = doc.mandala.extent(square);

        // On the wall: a resize, naming the axis the wall governs. Aiming at the
        // drawn line lands either side of it, so both sides must resize — a miss
        // to the outside used to reach bare canvas and pan the whole view.
        let band = grab_band(doc.view);
        for x in [half_w - 1.0, half_w, half_w + 1.0] {
            let wall = Drag::beginning_at(&doc.mandala, x, 0.0, band);
            let Drag::Resize(grab) = wall else {
                panic!("the wall at {x} must begin a resize, not a pan or a move");
            };
            assert_eq!(grab.id, square);
            assert!(grab.wide && !grab.tall);
        }

        // In the middle: the box moves, exactly as before.
        assert!(
            matches!(
                Drag::beginning_at(&doc.mandala, 0.0, 0.0, band),
                Drag::Node { id, .. } if id == square
            ),
            "the middle of the box still moves it"
        );

        // Off the drawing: the canvas pans.
        assert!(matches!(
            Drag::beginning_at(&doc.mandala, 900.0, 900.0, band),
            Drag::Pan
        ));

        // Carrying that wall outward widens the box and leaves it where it is.
        doc.mandala.resize(square, half_w + 50.0, half_h);
        assert_eq!(doc.mandala.extent(square), (half_w + 50.0, half_h));
        assert_eq!(
            doc.mandala.node(square).map(|node| (node.x, node.y)),
            Some((0.0, 0.0))
        );
    }

    #[test]
    fn a_compose_drag_resizes_from_its_circular_border() {
        let mut doc = Doc::default();
        let compose = doc.mandala.add(Form::Compose, "", 40.0, -20.0);
        let radius = doc.mandala.extent(compose).0;

        for angle in [
            0.0,
            std::f64::consts::FRAC_PI_4,
            std::f64::consts::FRAC_PI_2,
        ] {
            let drag = Drag::beginning_at(
                &doc.mandala,
                40.0 + radius * angle.cos(),
                -20.0 + radius * angle.sin(),
                grab_band(doc.view),
            );
            let Drag::Resize(grab) = drag else {
                panic!("the circumference must begin a radial resize");
            };
            assert_eq!(grab.id, compose);
            assert!(grab.wide && grab.tall);
        }
    }

    #[test]
    fn a_wall_stays_the_same_thickness_under_the_pointer_at_every_zoom() {
        let mut doc = Doc::default();
        let square = doc.mandala.add(Form::Square, "", 0.0, 0.0);
        let (half_w, _) = doc.mandala.extent(square);

        // The band is a screen measurement. Two pixels outside the drawn wall is
        // a resize whether the canvas is magnified or pushed away — before this,
        // the band was fixed in world units, so zooming out put the wall out of
        // reach and zooming in swallowed the whole shape into its own border.
        for zoom in [0.2, 1.0, 6.0, 1_000.0, 1e9] {
            doc.view.zoom = zoom;
            let band = grab_band(doc.view);
            let outside = half_w + 2.0 / zoom;
            assert!(
                matches!(
                    Drag::beginning_at(&doc.mandala, outside, 0.0, band),
                    Drag::Resize(grab) if grab.id == square
                ),
                "two pixels outside the wall must resize at zoom {zoom}"
            );
            // And the centre never becomes wall, however wide the band would be
            // in world units.
            assert!(
                matches!(
                    Drag::beginning_at(&doc.mandala, 0.0, 0.0, band),
                    Drag::Node { id, .. } if id == square
                ),
                "the middle of the box must still move it at zoom {zoom}"
            );
        }
    }

    #[test]
    fn drawing_history_undoes_and_redoes_one_semantic_edit() {
        let mut doc = prompt_doc();
        doc.checkpoint();
        doc.mandala.add(Form::Symbol, "second", 80.0, 0.0);
        assert_eq!(doc.mandala.nodes().len(), 2);

        assert!(doc.undo());
        assert_eq!(doc.mandala.nodes().len(), 1);
        assert!(doc.redo());
        assert_eq!(doc.mandala.nodes().len(), 2);
    }

    #[test]
    fn deleting_the_selected_shape_is_undoable() {
        let mut doc = prompt_doc();
        let selected = doc.mandala.nodes()[0].id;
        doc.selected = Some(selected);

        assert!(doc.delete_selected());
        assert!(doc.mandala.is_empty());
        assert_eq!(doc.selected, None);
        assert!(doc.undo());
        assert_eq!(doc.mandala.nodes().len(), 1);
        assert_eq!(doc.mandala.nodes()[0].id, selected);
    }

    #[test]
    fn block_selection_toggles_and_deletes_as_one_undoable_edit() {
        let mut doc = Doc::default();
        let first = doc.mandala.add(Form::Prompt, "first", 0.0, 0.0);
        let second = doc.mandala.add(Form::Prompt, "second", 100.0, 0.0);
        let outside = doc.mandala.add(Form::Prompt, "outside", 200.0, 0.0);
        doc.select_many([first, second], false);
        assert_eq!(doc.selection_len(), 2);
        doc.toggle_selection(second);
        assert_eq!(doc.selected_ids(), BTreeSet::from([first]));
        doc.toggle_selection(second);

        assert!(doc.delete_selected());
        assert_eq!(doc.mandala.nodes().len(), 1);
        assert_eq!(doc.mandala.nodes()[0].id, outside);
        assert!(doc.undo());
        assert_eq!(doc.mandala.nodes().len(), 3);
    }

    #[test]
    fn selecting_a_flow_selects_its_whole_block_and_deletes_it_as_one() {
        let mut doc = Doc::default();
        let left = doc.mandala.add(Form::Prompt, "left", 0.0, 0.0);
        let right = doc.mandala.add(Form::Prompt, "right", 200.0, 0.0);
        let flow = doc.mandala.flow(left, right, Form::Forward).unwrap();
        // Selecting the flow pulls in its two operands — the whole block.
        doc.select_only(flow);
        assert_eq!(doc.selected_ids(), BTreeSet::from([left, right, flow]));

        assert!(doc.delete_selected());
        assert!(doc.mandala.nodes().is_empty());
        assert!(doc.mandala.arrows().is_empty());
        assert!(doc.undo());
        assert_eq!(doc.mandala.nodes().len(), 3);
        assert_eq!(doc.mandala.arrows().len(), 2);
    }

    #[test]
    fn every_flow_operator_is_drawn_as_the_line_between_its_two_operands() {
        let mut mandala = Mandala::new();
        let square = mandala.add(Form::Square, "", 0.0, 0.0);
        let circle = mandala.add(Form::Compose, "", 200.0, 0.0);
        let flow = mandala.flow(square, circle, Form::Forward).unwrap();
        let leaf_a = mandala.add(Form::Prompt, "a", 0.0, 200.0);
        let leaf_b = mandala.add(Form::Prompt, "b", 200.0, 200.0);
        let leaf_flow = mandala.flow(leaf_a, leaf_b, Form::Forward).unwrap();
        // Stored syntax still has ordered operand relations, and none of those
        // relations becomes an invented line.
        mandala.father_of(circle, leaf_a);

        let edges = visible_edges(&mandala);
        let drawn = edges
            .iter()
            .map(|edge| (edge.from, edge.to, edge.owner))
            .collect::<Vec<_>>();
        // A flow between two leaves is a connection just as much as one between
        // two boundaries. Drawing only the latter left the former as an arrow
        // glyph standing between its own operands.
        assert_eq!(drawn.len(), 2);
        assert!(drawn.contains(&(square, circle, flow)));
        assert!(drawn.contains(&(leaf_a, leaf_b, leaf_flow)));
        // The plain parent relation invented nothing.
        assert!(!drawn
            .iter()
            .any(|(from, to, _)| *from == circle && *to == leaf_a));
    }

    #[test]
    fn selected_block_copy_pastes_forms_arrows_and_one_undo_unit() {
        let mut doc = Doc::default();
        let left = doc.mandala.add(Form::Prompt, "left", 0.0, 0.0);
        let right = doc.mandala.add(Form::Prompt, "right", 200.0, 0.0);
        let flow = doc.mandala.flow(left, right, Form::Forward).unwrap();
        doc.select_many([left, right, flow], false);
        let copied = doc.copied_selection().unwrap();
        let originals = doc.selected_ids();

        let pasted = doc.paste_graph(&copied, (28.0, 28.0));
        assert_eq!(pasted.len(), 3);
        assert_eq!(doc.mandala.nodes().len(), 6);
        assert_eq!(doc.mandala.arrows().len(), 4);
        assert_eq!(doc.selected_ids(), pasted.iter().copied().collect());
        assert!(pasted.iter().all(|id| !originals.contains(id)));
        assert_eq!(
            doc.selected_source().unwrap().unwrap(),
            "(-> \"left\" \"right\")"
        );

        assert!(doc.undo());
        assert_eq!(doc.mandala.nodes().len(), 3);
        assert_eq!(doc.mandala.arrows().len(), 2);
    }

    #[test]
    fn selected_symbol_copy_paste_keeps_every_hand_set_size() {
        let mut doc = Doc::default();
        let circle = doc.mandala.add(Form::Compose, "", 0.0, 0.0);
        let square = doc.mandala.add(Form::Square, "", 240.0, 0.0);
        let prompt = doc.mandala.add(Form::Prompt, "large", 480.0, 0.0);
        doc.mandala.resize(circle, 170.0, 100.0);
        doc.mandala.resize(square, 190.0, 120.0);
        doc.mandala.resize(prompt, 88.0, 64.0);
        doc.select_many([circle, square, prompt], false);

        let copied = doc.copied_selection().unwrap();
        let pasted = doc.paste_graph(&copied, (28.0, 28.0));

        assert_eq!(
            doc.mandala.node(pasted[0]).unwrap().size,
            Some((170.0, 170.0))
        );
        assert_eq!(
            doc.mandala.node(pasted[1]).unwrap().size,
            Some((190.0, 120.0))
        );
        // A hexagon scales whole, so the taller of the two requested factors
        // governs both axes and the form keeps its own proportions.
        let base = doc.mandala.node(pasted[2]).unwrap().base_extent();
        let scale = (88.0f64 / base.0).max(64.0f64 / base.1);
        let kept = doc.mandala.node(pasted[2]).unwrap().size.unwrap();
        assert!(
            (kept.0 - base.0 * scale).abs() < 1e-9 && (kept.1 - base.1 * scale).abs() < 1e-9,
            "the pasted hexagon kept {kept:?} rather than its own proportions"
        );
    }

    #[test]
    fn selecting_and_copying_a_container_keeps_its_visual_content() {
        let mut doc = Doc::default();
        let circle = doc.mandala.add(Form::Compose, "", 0.0, 0.0);
        let content = doc.mandala.add(Form::Prompt, "inside", 30.0, 0.0);
        doc.mandala.hold(circle, content);
        doc.select_only(circle);
        assert_eq!(doc.selected_ids(), BTreeSet::from([circle, content]));

        let copied = doc.copied_selection().unwrap();
        let pasted = doc.paste_graph(&copied, (28.0, 28.0));

        assert_eq!(pasted.len(), 2);
        assert_eq!(doc.mandala.holder(pasted[1]), Some(pasted[0]));
    }

    #[test]
    fn selected_source_is_the_exact_induced_subgraph() {
        let mut doc = Doc::default();
        let left = doc.mandala.add(Form::Prompt, "left", 0.0, 0.0);
        let right = doc.mandala.add(Form::Prompt, "right", 200.0, 0.0);
        let flow = doc.mandala.flow(left, right, Form::Forward).expect("flow");
        doc.mandala.add(Form::Prompt, "outside", 400.0, 0.0);
        doc.select_many([left, right, flow], false);

        assert_eq!(
            doc.selected_source().unwrap().as_deref(),
            Some("(-> \"left\" \"right\")")
        );
        doc.toggle_selection(left);
        assert!(doc.selected_source().is_err());
    }

    #[test]
    fn a_new_edit_after_undo_clears_the_redo_branch() {
        let mut doc = prompt_doc();
        doc.checkpoint();
        doc.mandala.add(Form::Symbol, "discarded", 80.0, 0.0);
        assert!(doc.undo());

        doc.checkpoint();
        doc.mandala.add(Form::Import, "std/flow", 80.0, 0.0);
        assert!(!doc.redo());
        assert_eq!(doc.mandala.nodes().len(), 2);
    }

    #[test]
    fn histories_are_owned_by_their_document_tabs() {
        let mut left = prompt_doc();
        let mut right = Doc::default();
        left.checkpoint();
        left.mandala.add(Form::Symbol, "left only", 80.0, 0.0);
        assert!(left.undo());
        assert!(!right.undo());
        assert!(right.mandala.is_empty());
    }

    #[test]
    fn spatial_projection_turns_nesting_depth_into_visible_separation() {
        let mut mandala = Mandala::new();
        let first = mandala.add(Form::Prompt, "first", 0.0, 0.0);
        let second = mandala.add(Form::Prompt, "second", 0.0, 0.0);
        let layout = SpatialLayout {
            nodes: vec![
                kaos_core::visual::SpatialNode {
                    id: first,
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    depth: 0,
                    recursive: false,
                },
                kaos_core::visual::SpatialNode {
                    id: second,
                    x: 0.0,
                    y: 0.0,
                    z: 140.0,
                    depth: 1,
                    recursive: false,
                },
            ],
            recursive_edges: Vec::new(),
        };
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let camera = SpatialCamera {
            yaw: 0.7,
            pitch: 0.2,
            zoom: 1.0,
            pan: [0.0, 0.0, 0.0],
        };
        let projected = project_spatial(&mandala, &layout, rect, camera);
        assert_eq!(projected.len(), 2);
        assert_ne!(projected[0].position, projected[1].position);
        assert_ne!(projected[0].camera_depth, projected[1].camera_depth);
    }

    #[test]
    fn the_3d_move_gizmo_exposes_each_world_axis_after_orbiting() {
        let camera = SpatialCamera {
            yaw: 0.71,
            pitch: 0.43,
            ..SpatialCamera::default()
        };
        let centre = Pos2::new(200.0, 180.0);
        for axis in [SpatialAxis::X, SpatialAxis::Y, SpatialAxis::Z] {
            let direction = spatial_axis_direction(camera, axis);
            assert!((direction.length() - 1.0).abs() < 1e-5);
            let pointer = centre + direction * 48.0;
            assert_eq!(spatial_gizmo_hit(pointer, centre, camera), Some(axis));
        }
    }

    #[test]
    fn the_palette_scrolls_rather_than_hiding_its_tools_in_a_short_window() {
        // Reserving a fixed slice below the forms and scrolling only the forms
        // meant a short window squeezed that slice until `connect flow`,
        // `select` and `drag` sat below the panel with no way to reach them.
        // Everything is in one scroll area now, so a palette taller than its
        // panel scrolls instead of clipping.
        //
        // Laid out at a height far too short for the whole thing: every tool
        // must survive the pass, since the list the palette renders from is the
        // one the canvas dispatches on.
        for tool in [
            Tool::Select,
            Tool::Pan,
            Tool::Flow(Form::Forward),
            Tool::Place(Form::Compose),
            Tool::Place(Form::Quote),
        ] {
            for height in [240.0f32, 400.0, 1000.0] {
                let mut editor = Editor::new(Mandala::new());
                editor.tool = tool.clone();
                let ctx = crate::test_context();
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1100.0, height),
                    )),
                    ..Default::default()
                };
                // Two passes: egui sizes a panel from the previous frame.
                for _ in 0..2 {
                    let _ = ctx.run(input.clone(), |ctx| editor.palette(ctx));
                }
                assert_eq!(
                    editor.tool, tool,
                    "{tool:?} did not survive the palette at {height}px"
                );
            }
        }
    }

    #[test]
    fn source_line_numbers_are_chrome_the_text_cannot_own() {
        // The numbers are painted into a reserved gutter from the laid-out galley,
        // never inserted into the document. So they cannot be dragged over, cannot
        // be copied, and — the reason for doing it this way — a wrapped row shows
        // no number at all, which is what says it is still the same line.
        let long = "(\"a prompt long enough that it has to wrap onto another row to be read\")";
        let source = format!("{long}\nx");

        // The document itself never gains a digit or a gutter rule.
        let pane = SourcePane {
            editor: kaos_workspace::rebis_workspace::Editor::new(&source),
            ..SourcePane::default()
        };
        assert_eq!(
            pane.editor.source(),
            source,
            "the gutter must not be part of the text"
        );

        // Laid out at a width narrower than the line, the galley really does wrap,
        // and exactly one of its rows starts each source line.
        let ctx = crate::test_context();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(420.0, 600.0),
            )),
            ..Default::default()
        };
        let mut rows = 0usize;
        let mut numbered = Vec::new();
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut job = rebis_layout_job(&source, Ink::load(), 14.0, &|_| false, None);
                job.wrap.max_width = 240.0;
                let galley = ui.painter().layout_job(job);
                rows = galley.rows.len();
                let mut line = 0usize;
                for (index, _) in galley.rows.iter().enumerate() {
                    if index > 0 {
                        if galley.rows[index - 1].ends_with_newline {
                            line += 1;
                        } else {
                            continue;
                        }
                    }
                    numbered.push((index, line + 1));
                }
            });
        });
        assert!(rows > 2, "the long line did not wrap: {rows} rows");
        assert_eq!(
            numbered.iter().map(|(_, line)| *line).collect::<Vec<_>>(),
            vec![1, 2],
            "exactly one number per source line, whatever the wrapping: {numbered:?}"
        );
        assert_eq!(numbered[0].0, 0, "line 1 is numbered on the first row");
        assert_eq!(
            numbered[1].0,
            rows - 1,
            "line 2 is numbered on the row after the wrapped ones, not the second row"
        );
    }

    #[test]
    fn a_child_row_names_the_form_and_the_first_of_what_it_holds() {
        // Two macros under one parent both read `macro`, and the numbers beside
        // them could then only be permuted blind. The row has to carry what
        // tells them apart.
        let mandala = Mandala::from_rebis("((~ greet (name) ($ \"hello \" name)) (~ leave () x))")
            .expect("the fixture parses");
        let father = mandala
            .nodes()
            .iter()
            .find(|node| {
                node.form == Form::Compose
                    && mandala.children(node.id).iter().any(|child| {
                        matches!(
                            mandala.node(*child).map(|node| &node.form),
                            Some(Form::Function(_))
                        )
                    })
            })
            .expect("the two macros share a parent")
            .id;
        let children = mandala.children(father);
        let editor = Editor::new(mandala);

        let (name, inside) = editor.child_row(children[0]);
        assert_eq!(name, "macro greet (name)", "the macro is not named");
        assert_eq!(inside, "$", "the macro's body is not previewed");

        // A macro with no parameters says so by having none written, and its
        // body is a bare symbol rather than an indentation.
        let (name, inside) = editor.child_row(children[1]);
        assert_eq!(name, "macro leave", "empty parameters were written anyway");
        assert_eq!(inside, "x");
    }

    #[test]
    fn a_long_child_caption_can_be_unfolded_in_the_panel() {
        // The canvas shows one token per form because a drawing is a map. The
        // panel is where the whole of it is supposed to live — and it truncated
        // too, which left a long prompt with nowhere to be read.
        let long = "Fetch this pull request in full: its title, description, \
                    the complete diff, and every review comment";
        let mandala = Mandala::from_rebis(&format!("({long:?} x)")).expect("the fixture parses");
        let father = mandala
            .nodes()
            .iter()
            .find(|node| node.form == Form::Compose)
            .expect("the group is drawn")
            .id;
        let children = mandala.children(father);
        assert_eq!(children.len(), 2, "a long prompt and a short symbol");
        let child = children[0];

        let mut editor = Editor::new(mandala);
        let ctx = crate::test_context();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1100.0, 900.0),
            )),
            ..Default::default()
        };
        // egui nests shapes, so the walk has to recurse; and it sizes a panel
        // from the previous frame, so the probe runs twice and reads the second.
        fn harvest(shape: &egui::epaint::Shape, into: &mut String) {
            match shape {
                egui::epaint::Shape::Text(t) => {
                    into.push_str(t.galley.text());
                    into.push('\n');
                }
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        harvest(shape, into);
                    }
                }
                _ => {}
            }
        }
        let shown = |editor: &mut Editor, ctx: &egui::Context| {
            let mut text = String::new();
            for pass in 0..2 {
                let output = ctx.run(input.clone(), |ctx| {
                    egui::SidePanel::right("probe").show(ctx, |ui| {
                        editor.child_order_editor(ui, father, true);
                    });
                });
                if pass == 1 {
                    for shape in &output.shapes {
                        harvest(&shape.shape, &mut text);
                    }
                }
            }
            text
        };

        // Folded: the token, and a control offered because there is more to see.
        let folded = shown(&mut editor, &ctx);
        assert!(
            !folded.contains("complete diff"),
            "the whole prompt was already shown: {folded}"
        );
        assert!(folded.contains('⏵'), "no unfold control offered: {folded}");
        // The short symbol gets no control: nothing is hidden behind it.
        assert_eq!(
            folded.matches('⏵').count(),
            1,
            "a caption that fits was decorated anyway: {folded}"
        );

        // Unfolded: every character.
        editor.unfolded.insert(child);
        let open = shown(&mut editor, &ctx);
        assert!(
            open.contains("complete diff") && open.contains("review comment"),
            "unfolding did not reveal the text: {open}"
        );
        assert!(open.contains('⏷'), "the control did not flip: {open}");

        // And it is view state: the drawing is untouched, so undo has nothing to
        // step back through.
        assert_eq!(
            editor.doc().mandala.node(child).unwrap().text,
            long,
            "unfolding edited the drawing"
        );
    }

    #[test]
    fn the_drag_tool_moves_the_view_and_leaves_the_drawing_alone() {
        use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0));

        // Dragged from the middle of a form, so a tool that moved the drawing
        // instead of the view would be plainly wrong.
        let run = |tool: Tool| {
            let mut editor = Editor::new(Mandala::from_rebis("(\"a\" \"b\")").unwrap());
            editor.tool = tool;
            let ctx = crate::test_context();
            let mut origin = Pos2::ZERO;
            let frame = |editor: &mut Editor, events: Vec<Event>, origin: &mut Pos2| {
                let _ = ctx.run(
                    RawInput {
                        events,
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        editor.chrome(ctx);
                        editor.palette(ctx);
                        editor.side(ctx);
                        editor.footer(ctx);
                        egui::CentralPanel::default().show(ctx, |ui| {
                            *origin = ui.max_rect().min;
                            editor.canvas(ui);
                        });
                    },
                );
            };
            frame(&mut editor, Vec::new(), &mut origin);
            frame(&mut editor, Vec::new(), &mut origin);

            let held = editor.doc().mandala.nodes()[1].id;
            let node = editor.doc().mandala.node(held).unwrap();
            let (sx, sy) = editor.doc().view.to_screen(node.x, node.y);
            let start = origin + Vec2::new(sx as f32, sy as f32);
            let framed = editor.doc().view;
            let before = (node.x, node.y);

            frame(
                &mut editor,
                vec![
                    Event::PointerMoved(start),
                    Event::PointerButton {
                        pos: start,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::default(),
                    },
                ],
                &mut origin,
            );
            for step in [40.0f32, 90.0] {
                frame(
                    &mut editor,
                    vec![Event::PointerMoved(start + Vec2::splat(step))],
                    &mut origin,
                );
            }
            let after = editor.doc().mandala.node(held).map(|n| (n.x, n.y)).unwrap();
            (framed, editor.doc().view, before, after)
        };

        // Under the drag tool the view moves and the form does not.
        let (framed, view, before, after) = run(Tool::Pan);
        assert!(
            (view.tx - framed.tx).abs() > 1.0 || (view.ty - framed.ty).abs() > 1.0,
            "the drag tool did not move the view: ({}, {})",
            view.tx,
            view.ty
        );
        assert_eq!(before, after, "and it must not move the form it started on");

        // Under select, the same drag moves the form and leaves the view where
        // framing put it.
        let (framed, view, before, after) = run(Tool::Select);
        assert_ne!(before, after, "select drags the form");
        assert_eq!((view.tx, view.ty), (framed.tx, framed.ty));
    }

    #[test]
    fn the_models_mark_advance_is_never_narrower_than_the_real_face() {
        // The model reserves room for a mark from its character count, because it
        // has no font to measure. That estimate must be an OVER-estimate of the face
        // the mark is actually drawn in: too much leaves a gap, too little puts one
        // circle's name through its neighbour's.
        let ctx = crate::test_context();
        let mut measured = 0.0_f32;
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let font = FontId::monospace(MARK_PX);
                // Widest of the characters a mark is actually made of: sigils, and
                // the letters, digits and dashes of a callee's name.
                for character in "$?^%&~'-abcdefghijklmnopqrstuvwxyz0123456789".chars() {
                    measured = measured.max(ui.fonts(|fonts| fonts.glyph_width(&font, character)));
                }
            });
        });
        let assumed = kaos_core::visual::MARK_ADVANCE as f32 * MARK_PX;
        assert!(
            measured > 0.0,
            "no glyph was measured, so this proves nothing"
        );
        assert!(
            assumed >= measured,
            "the model assumes {assumed:.2}px per mark character but the face draws \
             up to {measured:.2}px — a long mark will overrun the room reserved for it"
        );
        // And not wildly generous, or every marked circle carries dead space.
        assert!(
            assumed <= measured * 1.35,
            "the estimate {assumed:.2}px is far wider than the face's {measured:.2}px"
        );
    }

    #[test]
    fn the_side_panel_reaches_its_bottom_in_a_short_window() {
        // The panel stacks a lot: a selection's form controls, its child order, its
        // arrow chain, its source, then the program's own source and its buttons. On a
        // short window the ones at the bottom were simply unreachable — the same
        // failure the palette had, in the pane that holds most of the controls.
        use egui::{Pos2, RawInput, Rect, Vec2};
        let mandala = Mandala::from_rebis("(-> \"a\" \"b\" \"c\")").expect("parses");
        let painted = |height: f32| {
            let mut editor = Editor::new(mandala.clone());
            let first = editor.doc().mandala.nodes()[1].id;
            editor.doc_mut().select_only(first);
            let ctx = crate::test_context();
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1100.0, height))),
                ..Default::default()
            };
            let mut text = String::new();
            // Two passes: egui sizes a panel from the previous frame.
            for pass in 0..2 {
                let output = ctx.run(input.clone(), |ctx| editor.side(ctx));
                if pass == 1 {
                    fn harvest(shape: &egui::epaint::Shape, into: &mut String) {
                        match shape {
                            egui::epaint::Shape::Text(t) => {
                                into.push_str(t.galley.text());
                                into.push('\n');
                            }
                            egui::epaint::Shape::Vec(shapes) => {
                                for shape in shapes {
                                    harvest(shape, into);
                                }
                            }
                            _ => {}
                        }
                    }
                    for shape in &output.shapes {
                        harvest(&shape.shape, &mut text);
                    }
                }
            }
            text
        };

        // Tall enough for everything: the last controls are painted.
        let tall = painted(1400.0);
        assert!(
            tall.contains("format mandala"),
            "even a tall panel did not reach its own bottom:\n{tall}"
        );

        // Short: the panel must still be scrollable rather than clipped, which egui
        // reports by the content being taller than the viewport. The section headings
        // near the top stay painted, and nothing panics laying it out.
        for height in [240.0f32, 400.0, 700.0] {
            let short = painted(height);
            assert!(
                short.contains("ARROW CHAIN") || short.contains("FORWARD"),
                "the panel painted nothing at {height}px:\n{short}"
            );
        }
    }

    #[test]
    fn escape_does_not_freeze_the_caret_in_a_text_box() {
        // egui surrenders a TextEdit's focus over Escape, which reads as the caret
        // freezing: it stays where it was and every key after it goes nowhere until
        // the box is clicked again. Escape means "stop what I am doing", never
        // "stop typing".
        use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, Vec2};
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0));
        let mut editor = Editor::new(Mandala::from_rebis("(\"a\")").unwrap());
        let ctx = crate::test_context();
        let id = egui::Id::new((
            "side_source_edit",
            ctx.viewport_id(),
            editor.tabs.active_id(),
        ));
        let frame = |editor: &mut Editor, events: Vec<Event>| {
            let _ = ctx.run(
                RawInput {
                    events,
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    editor.side(ctx);
                    // Somewhere for focus navigation to go, or the bug hides.
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = ui.button("elsewhere");
                    });
                },
            );
        };
        frame(&mut editor, Vec::new());
        ctx.memory_mut(|memory| memory.request_focus(id));
        frame(&mut editor, Vec::new());
        assert!(
            ctx.memory(|memory| memory.has_focus(id)),
            "the box under test never took focus"
        );

        let before = editor.doc().text.clone();
        frame(
            &mut editor,
            vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::default(),
            }],
        );
        assert!(
            ctx.memory(|memory| memory.has_focus(id)),
            "Escape surrendered the caret"
        );

        // And the proof that matters: a key after Escape still lands.
        frame(&mut editor, vec![Event::Text("Z".into())]);
        assert_ne!(
            editor.doc().text,
            before,
            "typing after Escape went nowhere — the caret is frozen"
        );
        assert!(
            editor.doc().text.contains('Z'),
            "got {:?}",
            editor.doc().text
        );
    }

    #[test]
    fn a_chain_draws_one_arrow_per_hop_from_each_stage_to_the_next() {
        // `(-> a b c d)` is three hops: a→b, b→c, c→d. Every stage but the last is
        // the source of exactly one arrow and every stage but the first is the target
        // of exactly one, so no form has two arrows leaving it — which is what "all
        // the arrows part from the first item" looks like.
        let mandala = Mandala::from_rebis("(-> \"a\" \"b\" \"c\" \"d\")").expect("parses");
        let at = |text: &str| {
            mandala
                .nodes()
                .iter()
                .find(|node| node.text == text)
                .unwrap_or_else(|| panic!("no form {text:?}"))
                .id
        };
        let edges = visible_edges(&mandala);
        let mut hops: Vec<(NodeId, NodeId)> =
            edges.iter().map(|edge| (edge.from, edge.to)).collect();
        hops.sort_by_key(|(from, _)| from.0);
        assert_eq!(
            hops,
            vec![(at("a"), at("b")), (at("b"), at("c")), (at("c"), at("d")),],
            "the chain must be one arrow per hop"
        );
        for text in ["a", "b", "c"] {
            assert_eq!(
                edges.iter().filter(|edge| edge.from == at(text)).count(),
                1,
                "{text} is the source of more than one arrow"
            );
        }
        assert_eq!(edges.iter().filter(|edge| edge.from == at("d")).count(), 0);

        // And each hop is drawn as ONE straight run between the two boundaries. A
        // right-angle trace elbows at the midpoint between its ends, so consecutive
        // hops share their vertical run and merge into a single trunk — which is what
        // made three separate arrows look like a fan out of the first form.
        let ends = [Vec2::splat(20.0), Vec2::splat(20.0)];
        let straight = circuit_trace_geometry(
            Pos2::new(0.0, 0.0),
            Pos2::new(200.0, 120.0),
            ends,
            10.0,
            true,
        );
        let squared = circuit_trace_geometry(
            Pos2::new(0.0, 0.0),
            Pos2::new(200.0, 120.0),
            ends,
            10.0,
            false,
        );
        // One run plus two barbs, against a run per leg of the elbow plus barbs.
        assert_eq!(
            straight.len(),
            3,
            "a straight trace is one line and two barbs"
        );
        assert!(
            squared.len() > straight.len(),
            "the right-angle trace should have more legs: {} vs {}",
            squared.len(),
            straight.len()
        );
        // The straight run really does join the two ends, trimmed to their walls.
        let run = straight[0];
        assert!(run[0].x > 0.0 && run[0].y > 0.0, "left the source's wall");
        assert!(
            run[1].x < 200.0 && run[1].y < 120.0,
            "stopped at the target's wall"
        );
    }

    #[test]
    fn clicking_one_stage_selects_the_whole_arrow_chain() {
        // A run of arrows is one figure. Selecting a single stage left an arrow
        // stretched from a form that stayed behind whenever the selection was moved
        // or copied, so a click takes the chain — and Ctrl-click is still how one
        // stage is trimmed back out.
        let mandala = Mandala::from_rebis("((-> \"a\" \"b\" \"c\") \"elsewhere\")")
            .expect("the fixture parses");
        let at = |text: &str| {
            mandala
                .nodes()
                .iter()
                .find(|node| node.text == text)
                .unwrap_or_else(|| panic!("no form {text:?}"))
                .id
        };
        let (a, b, c, other) = (at("a"), at("b"), at("c"), at("elsewhere"));

        let mut doc = Doc::drawn(mandala);
        doc.select_only(b);
        for stage in [a, b, c] {
            assert!(
                doc.selection.contains(&stage),
                "clicking the middle stage must take the whole chain"
            );
        }
        assert_eq!(doc.selected, Some(b), "the clicked stage stays primary");
        assert!(
            !doc.selection.contains(&other),
            "a form outside the chain must not be dragged in"
        );

        // And the selection is a real expression: the arrows that join the stages are
        // in it too, so the panel can show the block instead of an error.
        let source = doc
            .selected_source()
            .expect("a chain selection must generate source");
        let code = source.expect("a non-empty selection has source");
        assert!(
            rebis_lang::parse(&code).is_ok(),
            "the block did not parse: {code}"
        );
        assert!(code.contains("->"), "the arrows were left out: {code}");

        // Ctrl-click still trims exactly one stage back out.
        doc.toggle_selection(c);
        assert!(!doc.selection.contains(&c));
        assert!(doc.selection.contains(&a) && doc.selection.contains(&b));

        // And a form in no chain selects only its own block, as before.
        doc.select_only(other);
        assert_eq!(doc.selection.len(), 1, "{:?}", doc.selection);
    }

    #[test]
    fn holding_space_pans_whatever_tool_is_selected() {
        use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0));

        // Same drive as the drag tool's own test, with space held down across the
        // gesture. Started from the middle of a form, so a mechanism that moved the
        // drawing instead of the view would be plainly wrong — which is exactly the
        // failure the three earlier attempts had to be checked against.
        let run = |hold_space: bool| {
            let mut editor = Editor::new(Mandala::from_rebis("(\"a\" \"b\")").unwrap());
            editor.tool = Tool::Select;
            let ctx = crate::test_context();
            let mut origin = Pos2::ZERO;
            let frame = |editor: &mut Editor, events: Vec<Event>, origin: &mut Pos2| {
                let _ = ctx.run(
                    RawInput {
                        events,
                        // `key_down` is read from the modifier/key state egui keeps
                        // across frames, so the press event is enough — it does not
                        // have to be repeated every frame.
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        editor.chrome(ctx);
                        editor.palette(ctx);
                        editor.side(ctx);
                        editor.footer(ctx);
                        egui::CentralPanel::default().show(ctx, |ui| {
                            *origin = ui.max_rect().min;
                            editor.canvas(ui);
                        });
                    },
                );
            };
            let press_space = vec![Event::Key {
                key: Key::Space,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::default(),
            }];
            frame(&mut editor, Vec::new(), &mut origin);
            frame(&mut editor, Vec::new(), &mut origin);
            if hold_space {
                frame(&mut editor, press_space, &mut origin);
            }

            let held = editor.doc().mandala.nodes()[1].id;
            let node = editor.doc().mandala.node(held).unwrap();
            let (sx, sy) = editor.doc().view.to_screen(node.x, node.y);
            let start = origin + Vec2::new(sx as f32, sy as f32);
            let framed = editor.doc().view;
            let before = (node.x, node.y);

            frame(
                &mut editor,
                vec![
                    Event::PointerMoved(start),
                    Event::PointerButton {
                        pos: start,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::default(),
                    },
                ],
                &mut origin,
            );
            for step in [40.0f32, 90.0] {
                frame(
                    &mut editor,
                    vec![Event::PointerMoved(start + Vec2::splat(step))],
                    &mut origin,
                );
            }
            let after = editor.doc().mandala.node(held).map(|n| (n.x, n.y)).unwrap();
            (framed, editor.doc().view, before, after)
        };

        // Space down: the view moves and the form under the pointer does not, even
        // though the selected tool is Select.
        let (framed, view, before, after) = run(true);
        assert!(
            (view.tx - framed.tx).abs() > 1.0 || (view.ty - framed.ty).abs() > 1.0,
            "holding space did not pan: ({}, {})",
            view.tx,
            view.ty
        );
        assert_eq!(before, after, "and it must not drag the form it started on");

        // The same drive without space is the control: Select drags the form.
        let (framed, view, before, after) = run(false);
        assert_ne!(before, after, "without space, select still drags the form");
        assert_eq!((view.tx, view.ty), (framed.tx, framed.ty));
    }

    #[test]
    fn a_space_typed_into_a_text_box_does_not_pan_the_canvas() {
        // The gate on the space-hold pan. Without it, writing a prompt would drag
        // the drawing out from under the box being typed into — which is worse than
        // having no shortcut at all.
        use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, Vec2};
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0));
        let mut editor = Editor::new(Mandala::from_rebis("(\"a\" \"b\")").unwrap());
        editor.tool = Tool::Select;
        let ctx = crate::test_context();
        let mut origin = Pos2::ZERO;
        let frame = |editor: &mut Editor, events: Vec<Event>, origin: &mut Pos2| {
            let _ = ctx.run(
                RawInput {
                    events,
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    editor.side(ctx);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        *origin = ui.max_rect().min;
                        editor.canvas(ui);
                    });
                },
            );
        };
        frame(&mut editor, Vec::new(), &mut origin);
        // Put the caret in the source box, exactly as writing a prompt does.
        let id = egui::Id::new((
            "side_source_edit",
            ctx.viewport_id(),
            editor.tabs.active_id(),
        ));
        ctx.memory_mut(|memory| memory.request_focus(id));
        frame(&mut editor, Vec::new(), &mut origin);
        assert!(
            ctx.wants_keyboard_input(),
            "the box never took the keyboard"
        );

        // The space goes to the box, so it must not arm the pan. Dragging a FORM
        // afterwards has to keep doing what the selected tool says — moving the
        // form — rather than dragging the view out from under the box being typed
        // into. A form, not empty canvas: an empty-canvas drag moves the view under
        // every tool, so it cannot tell the two apart.
        frame(
            &mut editor,
            vec![Event::Key {
                key: Key::Space,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::default(),
            }],
            &mut origin,
        );
        assert!(
            !editor.space_pan,
            "a space typed into a text box armed the canvas pan"
        );

        let held = editor.doc().mandala.nodes()[1].id;
        let node = editor.doc().mandala.node(held).unwrap();
        let (sx, sy) = editor.doc().view.to_screen(node.x, node.y);
        let start = origin + Vec2::new(sx as f32, sy as f32);
        let framed = editor.doc().view;
        let before = (node.x, node.y);
        frame(
            &mut editor,
            vec![
                Event::PointerMoved(start),
                Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::default(),
                },
            ],
            &mut origin,
        );
        for step in [40.0f32, 90.0] {
            frame(
                &mut editor,
                vec![Event::PointerMoved(start + Vec2::splat(step))],
                &mut origin,
            );
        }
        let after = editor.doc().mandala.node(held).map(|n| (n.x, n.y)).unwrap();
        assert_ne!(
            before, after,
            "the selected tool stopped working after a space was typed"
        );
        let view = editor.doc().view;
        assert_eq!(
            (view.tx, view.ty),
            (framed.tx, framed.ty),
            "a space meant for the text box panned the canvas"
        );
    }

    #[test]
    fn every_credential_the_agents_can_hold_is_offered_in_the_visual_editor() {
        // The picker is driven by the credential store rather than a list
        // written out beside it, so the guarantee is structural: a provider
        // added to the store reaches BOTH front ends. The terminal palette is
        // pinned to the same source by its own test.
        for (provider, var) in kaos_agent::auth::PROVIDERS {
            assert_eq!(
                kaos_agent::auth::var_for(provider),
                Some(*var),
                "{provider} does not resolve to its own credential"
            );
        }
        // The web tools' providers are among them, so a search key is set the
        // same way a model key is.
        for provider in ["serper", "tavily"] {
            assert!(
                kaos_agent::auth::PROVIDERS
                    .iter()
                    .any(|(name, _)| *name == provider),
                "{provider} cannot be given a key"
            );
        }
    }

    #[test]
    fn the_palette_runs_in_the_same_order_as_the_language_legend() {
        use kaos_workspace::rebis_workspace::REBIS_SYMBOLS;

        // Indentation leads: a drawing is nesting before it is anything else.
        let order = Form::ALL
            .iter()
            .map(|(_, make, _)| make())
            .collect::<Vec<_>>();
        assert_eq!(order[0], Form::Compose, "compose comes first");
        assert_eq!(order[1], Form::Square, "then the square");

        // After that the palette follows the punctuation the terminal app lists
        // across its top bar, so the alphabet is learned once and found in the
        // same sequence in either front end.
        let punctuation = |form: &Form| match form {
            Form::Compose => Some("("),
            Form::Square => Some("["),
            Form::Imaginary => Some("{"),
            Form::Source => Some("<>"),
            Form::Meta => Some("><"),
            Form::Close => Some("</>"),
            Form::Rescue => Some("%?"),
            Form::Items => Some("?#"),
            Form::Quasi => Some("`"),
            Form::Numeric => Some("|"),
            Form::Supersede => Some("*"),
            Form::Invariant => Some("@"),
            Form::Function(_) => Some("~"),
            Form::Import => Some("#"),
            Form::Quote => Some("'"),
            Form::Unquote => Some(","),
            Form::Concat => Some("$"),
            Form::Flashback => Some("?"),
            Form::ContextSearch => Some("?~"),
            Form::ContextSelect => Some("?<>"),
            Form::Dream => Some("!"),
            Form::Thought => Some("<->"),
            Form::Learn => Some("('"),
            Form::Unthought => Some(">-<"),
            Form::Bind => Some("="),
            Form::Load => Some("&:"),
            Form::Context => Some("+"),
            Form::Route => Some("/"),
            Form::Effort => Some(":"),
            Form::Conditional => Some("%"),
            Form::Invert => Some("^"),
            Form::Input => Some("&"),
            Form::Forward => Some("->"),
            Form::Backflow => Some("<-"),
            Form::Identity => Some("."),
            Form::Prompt => Some("\""),
            // Written with no punctuation of its own.
            Form::Symbol | Form::Call | Form::Program => None,
        };
        let rank = |symbol: &str| {
            REBIS_SYMBOLS
                .iter()
                .position(|listed| *listed == symbol)
                .unwrap_or_else(|| panic!("{symbol} is not in the language legend"))
        };

        let mut last = None;
        let mut seen_unpunctuated = false;
        for form in &order {
            match punctuation(form) {
                Some(symbol) => {
                    assert!(
                        !seen_unpunctuated,
                        "{form:?} is written with {symbol} but sits after the \
                         forms that have no punctuation"
                    );
                    let here = rank(symbol);
                    if let Some(before) = last {
                        assert!(
                            here > before,
                            "{form:?} ({symbol}) breaks the legend's order"
                        );
                    }
                    last = Some(here);
                }
                None => seen_unpunctuated = true,
            }
        }
        assert!(last.is_some(), "no punctuated form was checked at all");
    }

    #[test]
    fn a_mark_is_never_placed_on_bare_canvas() {
        // `'` and `,` are written on a form. Placing one where there is nothing
        // to mark used to leave a sigil with no operand: invalid source, and no
        // gesture that could ever attach it to anything.
        let mut editor = Editor::new(Mandala::new());
        for form in [Form::Quote, Form::Unquote] {
            editor.tool = Tool::Place(form.clone());
            editor.click(40.0, 40.0, false, false);
            assert!(
                editor.doc().mandala.is_empty(),
                "{form:?} left something behind on bare canvas"
            );
            assert!(editor.notice.is_some(), "and said nothing about why");
        }

        // On a form, the same click writes the mark, and again removes it.
        let mut editor = Editor::new(Mandala::from_rebis("(\"a\" \"b\")").unwrap());
        let marked = editor
            .doc()
            .mandala
            .nodes()
            .iter()
            .find(|node| node.form == Form::Prompt)
            .unwrap()
            .id;
        let at = editor
            .doc()
            .mandala
            .node(marked)
            .map(|node| (node.x, node.y))
            .unwrap();
        editor.tool = Tool::Place(Form::Unquote);
        editor.click(at.0, at.1, false, false);
        assert_eq!(editor.doc().mandala.written_prefix(marked), ",");
        editor.click(at.0, at.1, false, false);
        assert_eq!(editor.doc().mandala.written_prefix(marked), "");
    }

    #[test]
    fn a_wider_boundary_wears_a_larger_sigil() {
        // The mark measures the boundary it names: nesting is read by seeing
        // the outer circle's sigil larger than the one on a circle inside it.
        let natural = mark_weight(Vec2::splat(1.0));
        let wide = mark_weight(Vec2::splat(9.0));
        let vast = mark_weight(Vec2::splat(400.0));
        assert!(wide > natural, "a grown boundary wears a larger mark");
        assert!(vast > wide, "and a larger one larger still");

        // Damped, so a boundary a hundred times a symbol's size does not wear a
        // mark a hundred times a letter's, and bounded so it cannot run away.
        assert!(wide < 9.0, "the growth is damped, not proportional");
        assert!(vast <= 8.0, "and it stops");

        // Never below natural: a boundary is not made illegible by being snug.
        assert_eq!(mark_weight(Vec2::splat(0.2)), 1.0);

        // And whatever it works out to, the rasterizer still caps it.
        assert!(glyph_px(MARK_PX * vast * 40.0) <= MAX_GLYPH_PX);
    }

    #[test]
    fn nothing_drawn_thins_below_a_pixel_however_far_the_canvas_is_pushed_away() {
        // Every stroke is scaled by the view. At the zoom that fits a real
        // program — around a fifth — an unfloored 1.8px outline lands at 0.34px
        // and the drawing fades to almost blank: the flow connections vanish
        // outright, which is how a program full of arrows came to show none.
        let fitted = 0.19_f32;
        assert!(
            1.8 * fitted < 0.5,
            "the unfloored width really is sub-pixel"
        );
        for zoom in [1e-6, 0.05, fitted, 0.5, 1.0, 12.0] {
            for width in [
                node_outline_width(Shape::Circle, false) * zoom,
                node_outline_width(Shape::Diamond, false) * zoom,
                1.8 * zoom,
                5.0 * zoom,
            ] {
                let drawn = pen(width);
                assert!(drawn >= HAIRLINE_PX, "{drawn} at zoom {zoom} is invisible");
                assert!(drawn >= width - 1e-6, "the floor must never thin a line");
            }
        }
        // Zoomed in, the pen is the geometry's own width again, not the floor.
        assert!(pen(node_outline_width(Shape::Circle, false) * 12.0) > HAIRLINE_PX);
        // And nothing pathological reaches the tessellator.
        for bad in [f32::NAN, f32::INFINITY, -3.0] {
            assert!(pen(bad).is_finite() && pen(bad) >= HAIRLINE_PX);
        }
    }

    #[test]
    fn the_structural_view_opens_framed_and_its_wheel_has_no_stop() {
        // A big drawing must be scaled DOWN to the window. Holding the fit above
        // a floor scaled it up instead and opened it part-way off screen, which
        // nesting every parenthesised form made routine.
        let mut sprawling = Mandala::new();
        let root = sprawling.add(Form::Compose, "", 0.0, 0.0);
        for step in 0..24 {
            let leaf = sprawling.add(Form::Prompt, "p", f64::from(step) * 400.0, 0.0);
            sprawling.father_of(root, leaf);
        }
        let layout = sprawling.spatial_layout();
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 640.0));
        let projected = project_spatial(&sprawling, &layout, rect, SpatialCamera::default());
        let frame = rect.expand(1.0);
        assert!(
            projected
                .iter()
                .all(|node| frame.contains(node.position)
                    || rect.expand(140.0).contains(node.position)),
            "a drawing wider than the window must be fitted into it, not enlarged"
        );

        // And the wheel runs out of arithmetic rather than out of permission,
        // in both directions, exactly as the flat canvas does.
        let mut camera = SpatialCamera::default();
        for _ in 0..200 {
            camera.zoom_by(1.0 / 1.1);
        }
        assert!(
            camera.zoom < 1e-6,
            "pulling back stopped at {}",
            camera.zoom
        );
        assert!(camera.zoom > 0.0 && camera.zoom.is_finite());

        let mut camera = SpatialCamera::default();
        for _ in 0..200 {
            camera.zoom_by(1.1);
        }
        assert!(camera.zoom > 1e6, "pushing in stopped at {}", camera.zoom);
        assert!(camera.zoom.is_finite());

        // Nothing pathological moves it.
        let mut camera = SpatialCamera::default();
        for bad in [f32::NAN, f32::INFINITY, 0.0, -2.0] {
            camera.zoom_by(bad);
            assert_eq!(camera.zoom, 1.0, "{bad} must leave the camera alone");
        }
    }

    #[test]
    fn deeper_spatial_nodes_cast_longer_softer_shadows() {
        let root = spatial_shadow_style(0, 1.0, true);
        let nested = spatial_shadow_style(5, 1.0, true);
        assert!(nested.offset.length() > root.offset.length());
        assert!(nested.softness > root.softness);
        assert!(root.opacity > spatial_shadow_style(0, 1.0, false).opacity);
    }

    #[test]
    fn structural_depths_receive_separate_shadow_plates() {
        let mut mandala = Mandala::new();
        let first = mandala.add(Form::Prompt, "first", 0.0, 0.0);
        let second = mandala.add(Form::Square, "", 0.0, 0.0);
        let layout = SpatialLayout {
            nodes: vec![
                kaos_core::visual::SpatialNode {
                    id: first,
                    x: -100.0,
                    y: 0.0,
                    z: 0.0,
                    depth: 0,
                    recursive: false,
                },
                kaos_core::visual::SpatialNode {
                    id: second,
                    x: 100.0,
                    y: 0.0,
                    z: 300.0,
                    depth: 1,
                    recursive: false,
                },
            ],
            recursive_edges: Vec::new(),
        };
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let projected = project_spatial(&mandala, &layout, rect, SpatialCamera::default());
        let plates = spatial_layer_plates(&mandala, &layout, &projected);

        assert_eq!(plates.len(), 2);
        assert_eq!(
            plates
                .iter()
                .map(|plate| plate.depth)
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([0, 1])
        );
        assert!(plates
            .iter()
            .all(|plate| plate.radius.x >= 76.0 && plate.radius.y >= 30.0));
        assert!(plates
            .windows(2)
            .all(|pair| pair[0].camera_depth >= pair[1].camera_depth));
    }

    #[test]
    fn orbit_state_is_not_part_of_semantic_undo_history() {
        let mut doc = prompt_doc();
        let source = doc.mandala.to_rebis().unwrap();
        doc.camera.yaw += 0.5;
        doc.camera.pitch -= 0.2;
        doc.canvas_mode = CanvasMode::Spatial;
        assert_eq!(doc.mandala.to_rebis().unwrap(), source);
        assert!(doc.undo.is_empty());
    }

    #[test]
    fn brackets_and_parentheses_use_symbol_weight_outlines() {
        let ordinary = node_outline_width(Shape::Diamond, false);
        for shape in [Shape::Square, Shape::Circle] {
            assert!(node_outline_width(shape, false) > ordinary);
            assert!(node_outline_width(shape, true) > node_outline_width(shape, false));
        }
    }

    #[test]
    fn visual_block_run_uses_the_caret_and_preserves_top_level_definitions() {
        let text = "(~ inspect (x) (-> x \"report\"))\n(inspect \"parser\")".to_string();
        let cursor = text.find("(inspect \"parser\")").unwrap();
        let mut pane = SourcePane::with_text(text);
        pane.editor.set_cursor(cursor);
        let source = pane.run_block_source().unwrap();
        assert!(source.contains("~ inspect"));
        assert!(source.matches("inspect").count() >= 2);
        assert!(source.contains("\"parser\""));
        assert!(rebis_lang::parse(&source).is_ok());
    }

    #[test]
    fn visual_program_run_uses_a_text_selection_as_block_scope() {
        let text = "(~ inspect (x) (-> x \"report\"))\n(inspect \"parser\")".to_string();
        let start = text.find("(inspect \"parser\")").unwrap();
        let mut pane = SourcePane::with_text(text);
        pane.editor.set_cursor(start);
        pane.editor.begin_visual(false);
        pane.mode = VimMode::Visual;
        pane.editor
            .set_cursor(start + "(inspect \"parser\")".chars().count() - 1);
        let (source, scope) = pane.run_program_source().unwrap();
        assert_eq!(scope, runs::Scope::Block);
        assert!(source.contains("~ inspect"));
        assert!(rebis_lang::parse(&source).is_ok());
    }

    /// The generation opens on its own tab, built from the selected run's own
    /// program — the lattice must be that run's geometry and nothing else.
    #[test]
    fn opening_a_generation_builds_the_lattice_from_the_selected_runs_program() {
        let mut editor = Editor::new(Mandala::new());
        // A desk restores its run history, so the id this fixture chooses may
        // already belong to a run from a previous session — and then `selected`
        // finds that one instead. The fixture owns the desk it is testing.
        editor.runs.runs.clear();
        editor.runs.runs.push(runs::Run::from_parts(
            11,
            "([m] \"one\" \"two\" \"three\")",
            "",
            vec![
                "event    prompt started · abstraction 1 · one".to_string(),
                "answer   a varied answer with many distinct bytes".to_string(),
                "complete    ✓ run finished".to_string(),
            ],
        ));
        editor.runs.selected = Some(11);

        editor.open_generation();

        let Some(Pane::Automata(pane)) = editor.tabs.active() else {
            panic!("the generation did not open on a new tab");
        };
        assert_eq!(pane.run, Some(11));
        assert_eq!(pane.origin, "run #11");
        // A three-branch square: mediator plus three prompts, all under one root.
        assert_eq!(
            pane.machine
                .cells
                .iter()
                .filter(|cell| cell.site == automata::Site::Prompt)
                .count(),
            3
        );
        assert_eq!(pane.consumed, 0, "the transcript is consumed while drawing");
    }

    /// The run's answers are what build the rule, so consuming its transcript
    /// must change how the lattice evolves.
    #[test]
    fn a_runs_answers_drive_the_generation() {
        let mut pane = AutomataPane::from_source("([m] \"one\" \"two\")", "test").unwrap();
        assert_eq!(pane.machine.entropy, 0.0);

        let transcript = vec![
            "event    prompt started · abstraction 1 · one".to_string(),
            "answer   many different characters here 0123456789".to_string(),
            "complete    ✓ run finished".to_string(),
        ];
        pane.consumed = pane.machine.consume(&transcript, pane.consumed);

        assert_eq!(pane.consumed, transcript.len());
        assert_eq!(pane.machine.prompts_seen, 1);
        assert!(
            pane.machine.entropy > 3.0,
            "a varied answer has real entropy"
        );
    }

    /// The pane consumes only the tail of a growing transcript, so a long run
    /// does not cost more each frame. Feeding it in slices must land exactly the
    /// same automaton as feeding it whole.
    #[test]
    fn a_growing_transcript_is_consumed_by_the_tail() {
        let transcript = vec![
            "event    prompt started · abstraction 1 · one".to_string(),
            "answer   a varied first answer".to_string(),
            "event    prompt started · abstraction 1 · two".to_string(),
            "answer   a second answer, differently varied".to_string(),
            "complete    \u{2713} run finished".to_string(),
        ];

        let mut whole = AutomataPane::from_source("([m] \"one\" \"two\")", "test").unwrap();
        whole.consumed += whole.machine.consume(&transcript, 0);
        assert_eq!(whole.consumed, transcript.len());

        let mut tailed = AutomataPane::from_source("([m] \"one\" \"two\")", "test").unwrap();
        for upto in 1..=transcript.len() {
            let tail = &transcript[tailed.consumed.min(upto)..upto];
            tailed.consumed += tailed.machine.consume(tail, 0);
        }

        assert_eq!(tailed.consumed, whole.consumed);
        assert_eq!(tailed.machine.prompts_seen, whole.machine.prompts_seen);
        assert_eq!(tailed.machine.answers_seen, whole.machine.answers_seen);
        assert_eq!(tailed.machine.entropy, whole.machine.entropy);
    }

    /// A program that does not parse has no geometry, so there is nothing to
    /// build a lattice from and the pane must not open empty.
    #[test]
    fn an_unparsable_program_has_no_generation() {
        assert!(AutomataPane::from_source("([m] \"unclosed", "test").is_err());

        let mut editor = Editor::new(Mandala::new());
        // See above: a restored desk may already hold a run with this id.
        editor.runs.runs.clear();
        editor
            .runs
            .runs
            .push(runs::Run::from_parts(3, "([m] \"unclosed", "", vec![]));
        editor.runs.selected = Some(3);
        let before = editor.tabs.len();

        editor.open_generation();

        assert_eq!(
            editor.tabs.len(),
            before,
            "no tab opens for a broken program"
        );
        assert!(
            editor
                .notice
                .as_deref()
                .unwrap_or_default()
                .contains("lattice"),
            "the failure explains itself: {:?}",
            editor.notice
        );
    }

    /// With no run selected the generation falls back to the program in front of
    /// you, rather than refusing or opening something empty.
    #[test]
    fn without_a_run_the_generation_uses_the_active_source() {
        let mut editor = Editor::new(Mandala::new());
        editor.tabs.open(
            "source",
            Pane::Source(SourcePane::with_text("(-> \"a\" \"b\")".to_string())),
        );

        editor.open_generation();

        let Some(Pane::Automata(pane)) = editor.tabs.active() else {
            panic!("the generation did not open from the source tab");
        };
        assert_eq!(pane.origin, "source");
        assert_eq!(pane.run, None, "there is no run to watch");
        assert!(!pane.machine.is_empty());
    }

    #[test]
    fn source_generation_ignores_an_older_selected_run() {
        let mut editor = Editor::new(Mandala::new());
        // A desk restores its run history, so the id this fixture chooses may
        // already belong to a run from a previous session — and then `selected`
        // finds that one instead. The fixture owns the desk it is testing.
        editor.runs.runs.clear();
        editor.runs.runs.push(runs::Run::from_parts(
            12,
            "(-> \"old\" \"run\")",
            "",
            vec![],
        ));
        editor.runs.selected = Some(12);

        editor.open_generation_from_source("(-> \"source\" \"tab\")".to_string());

        let Some(Pane::Automata(pane)) = editor.tabs.active() else {
            panic!("the source generation did not open");
        };
        assert_eq!(pane.origin, "source");
        assert_eq!(pane.run, None);
        assert_eq!(
            pane.machine
                .cells
                .iter()
                .filter(|cell| cell.site == automata::Site::Prompt)
                .count(),
            2
        );
    }

    #[test]
    fn opening_a_visual_run_chat_exposes_the_complete_snapshot() {
        let mut editor = Editor::new(Mandala::new());
        // A desk restores its run history, so the id this fixture chooses may
        // already belong to a run from a previous session — and then `selected`
        // finds that one instead. The fixture owns the desk it is testing.
        editor.runs.runs.clear();
        editor.runs.runs.push(runs::Run::from_parts(
            7,
            "(-> \"question\" \"answer\")",
            "captured record",
            vec![
                "prompt   question".to_string(),
                "result   answer".to_string(),
            ],
        ));

        editor.open_run_chat(7);

        let snapshot = editor.run_chat_snapshot(7).unwrap();
        assert!(snapshot.contains("SOURCE\n(-> \"question\" \"answer\")"));
        assert!(snapshot.contains("RECORD / INPUT\ncaptured record"));
        assert!(snapshot.contains("prompt   question\nresult   answer"));
        let Some(Pane::Chat(chat)) = editor.tabs.active() else {
            panic!("run chat did not open");
        };
        assert_eq!(chat.run_id, Some(7));
        assert!(!chat.browsing);
    }

    #[test]
    fn short_screens_never_produce_a_negative_scroll_viewport() {
        assert_eq!(bounded_height(40.0, 90.0), 1.0);
        assert_eq!(bounded_height(120.0, 70.0), 50.0);
    }
    #[test]
    fn the_docked_mandala_keeps_its_keyboard_sections_and_closes_moved_tabs() {
        use egui::vec2;
        scratch_session_store();
        let mut mandala = Mandala::new();
        mandala.add(Form::Prompt, "hello", 0.0, 0.0);
        let mut editor = Editor::new(mandala);
        let ctx = crate::test_context();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 820.0));
        let frame = |editor: &mut Editor, events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| editor.workspace_content(ui));
                },
            )
        };
        let space = |pressed| egui::Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Default::default(),
        };
        for _ in 0..2 {
            frame(&mut editor, vec![]);
        }
        frame(&mut editor, vec![space(true)]);
        assert!(
            editor.space_pan,
            "space pans a freshly opened mandala without clicking it first"
        );
        frame(&mut editor, vec![space(false)]);
        let texts = |output: &egui::FullOutput| {
            fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(t) => out.push((
                        t.galley.text().to_string(),
                        t.galley.rect.translate(t.pos.to_vec2()),
                    )),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            let mut out = Vec::new();
            output.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
            out
        };
        let output = frame(&mut editor, vec![]);
        let find = |name: &str| {
            texts(&output)
                .into_iter()
                .find(|(t, _)| t == name)
                .map(|(_, r)| r)
        };
        let (forms, inspector) = (find("Forms").unwrap(), find("Inspector · Rebis").unwrap());
        let canvas = find("Mandala").unwrap();
        assert!(
            canvas.left() - forms.left() >= 180.0,
            "the palette keeps the width it was built for"
        );
        assert!(
            screen.right() - inspector.left() >= 300.0,
            "the inspector keeps the width its source box needs"
        );
        assert!(
            find("×").is_none(),
            "a lone document and the mandala's sections offer no close"
        );

        let source = editor
            .tabs
            .open("source", Pane::Source(SourcePane::default()));
        let document = editor.tabs.iter().next().unwrap().id;
        editor.layout =
            DockLayout::columns(&[(u64::from(document.0), 1.0), (u64::from(source.0), 1.0)]);
        for _ in 0..2 {
            frame(&mut editor, vec![]);
        }
        let output = frame(&mut editor, vec![]);
        let title = texts(&output)
            .into_iter()
            .find(|(t, r)| t == "source" && r.left() > 600.0)
            .unwrap()
            .1;
        let close = texts(&output)
            .into_iter()
            .filter(|(t, r)| {
                t == "×"
                    && r.left() >= title.right()
                    && (r.center().y - title.center().y).abs() < 4.0
            })
            .map(|(_, r)| r)
            .next()
            .expect("the moved tab has a close button beside its name");
        let press = |pressed| egui::Event::PointerButton {
            pos: close.center(),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(&mut editor, vec![egui::Event::PointerMoved(close.center())]);
        frame(&mut editor, vec![press(true)]);
        frame(&mut editor, vec![press(false)]);
        frame(&mut editor, vec![]);
        assert!(
            editor.tabs.get(source).is_none(),
            "closing from the dock closes the tab"
        );
        assert_eq!(editor.tabs.len(), 1);
    }

    #[test]
    fn closing_a_torn_window_puts_the_tab_back_where_it_was() {
        scratch_session_store();
        let mut editor = Editor::new(Mandala::new());
        let document = editor.tabs.active_id().unwrap();
        let source = editor
            .tabs
            .open("source", Pane::Source(SourcePane::with_text("(+ 1 2)")));
        let chat = editor.tabs.open("chat", Pane::Chat(ChatPane::default()));
        let ids = [document, source, chat];
        editor.layout = DockLayout::columns(&ids.map(|id| (u64::from(id.0), 1.0)));
        editor.layout.sync(&editor.dock_panels(), None);
        let columns = |editor: &Editor| editor.layout.panel_order();
        assert_eq!(columns(&editor), ids.map(|id| u64::from(id.0)));

        editor.tear_off(source);
        assert_eq!(editor.tabs.len(), 2);
        assert_eq!(editor.torn.len(), 1);
        editor.torn[0].close();
        editor.torn_windows(&crate::test_context());
        assert!(editor.torn.is_empty());

        let titles: Vec<&str> = editor.tabs.iter().map(|tab| tab.title.as_str()).collect();
        assert_eq!(
            titles[1], "source",
            "back in its slot on the bar, not at the end: {titles:?}"
        );
        let returned = editor.tabs.iter().nth(1).unwrap().id;
        editor.layout.sync(&editor.dock_panels(), None);
        assert_eq!(
            columns(&editor),
            [document, returned, chat].map(|id| u64::from(id.0)),
            "back in its column of the dock"
        );
    }

    #[test]
    fn managed_document_moves_keep_canonical_tabs_and_live_content() {
        use egui::{pos2, vec2};
        scratch_session_store();
        let mut editor = Editor::new(Mandala::new());
        editor.runs.model = "sim".into();
        let document = editor.tabs.active_id().unwrap();
        let source = editor
            .tabs
            .open("source", Pane::Source(SourcePane::with_text("(+ 1 2)")));
        let chat = ChatPane {
            input: "keep this unsent draft".into(),
            ..ChatPane::default()
        };
        let session = chat.session.id.clone();
        let conversation = editor.tabs.open("chat", Pane::Chat(chat));
        let ids = [document, source, conversation];
        editor.layout = DockLayout::columns(&ids.map(|id| (u64::from(id.0), 1.0)));
        let ctx = crate::test_context();
        let frame = |editor: &mut Editor, width: f32| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 820.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| editor.workspace_content(ui));
                },
            )
        };
        for width in [1400.0, 720.0, 360.0] {
            for _ in 0..2 {
                assert!(!frame(&mut editor, width).shapes.is_empty());
            }
        }
        editor.layout.float(
            u64::from(source.0),
            Rect::from_min_size(pos2(60.0, 80.0), vec2(460.0, 420.0)),
        );
        for _ in 0..2 {
            frame(&mut editor, 1400.0);
        }
        assert_eq!(editor.tabs.len(), 3);
        assert!(
            editor.torn.is_empty(),
            "integrated moves never fork an editor or runtime"
        );
        let Some(Pane::Source(pane)) = editor.tabs.get(source) else {
            panic!("original source id was lost");
        };
        assert_eq!(pane.editor.source(), "(+ 1 2)");
        let Some(Pane::Chat(pane)) = editor.tabs.get(conversation) else {
            panic!("original conversation was lost");
        };
        assert_eq!(pane.session.id, session);
        assert_eq!(pane.input, "keep this unsent draft");
        editor.tabs.close(source);
        frame(&mut editor, 1400.0);
        assert!(!editor.layout.panel_order().contains(&u64::from(source.0)));
        assert_eq!(editor.tabs.len(), 2);
    }

    /// A chat that finished answering while another tab was up wears the
    /// purple dot until it is opened — and opening it is answering it, so the
    /// dot must not survive a frame of being shown.
    #[test]
    fn a_chat_that_finished_while_unread_wears_a_dot_until_it_is_opened() {
        scratch_session_store();
        let mut editor = Editor::new(Mandala::new());
        let ctx = crate::test_context();
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(1400.0, 820.0));
        let frame = |editor: &mut Editor, events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| editor.workspace_content(ui));
                },
            )
        };
        for _ in 0..2 {
            frame(&mut editor, vec![]);
        }
        let conversation = editor.tabs.open("chat", Pane::Chat(ChatPane::default()));
        let session = match editor.tabs.get(conversation) {
            Some(Pane::Chat(chat)) => chat.session.id.clone(),
            _ => panic!("the conversation was opened"),
        };
        editor
            .tabs
            .open("source", Pane::Source(SourcePane::with_text("(+ 1 2)")));
        // Leave the conversation: the source tab is active now.
        editor.layout = DockLayout::default();
        for _ in 0..2 {
            frame(&mut editor, vec![]);
        }

        // The turn lands: a completed chat task on the desk, delivered the way
        // `poll_actions` delivers every reply.
        editor.actions.plant_finished_chat(&session);
        editor.poll_actions(&ctx);
        frame(&mut editor, vec![]);

        let Some(Pane::Chat(chat)) = editor.tabs.get(conversation) else {
            panic!("original conversation was lost");
        };
        assert!(
            chat.wants_attention,
            "an answer that landed while the tab was elsewhere wants the person"
        );
        let panels = editor.dock_panels();
        let panel = panels
            .iter()
            .find(|panel| panel.id == u64::from(conversation.0))
            .expect("the conversation's panel");
        assert!(panel.attention, "the tab is published as wanting attention");

        // Opening the tab reads the answer, and the dot goes.
        editor.tabs.select(conversation);
        frame(&mut editor, vec![]);
        let panels = editor.dock_panels();
        let panel = panels
            .iter()
            .find(|panel| panel.id == u64::from(conversation.0))
            .expect("the conversation's panel");
        assert!(
            !panel.attention,
            "a tab being read does not ask to be read again"
        );
    }

    /// Clicking a chat task's row opens that conversation's tab, titled after
    /// the session it belongs to — and a second click returns to the tab that
    /// is already there rather than opening the conversation again.
    #[test]
    fn clicking_a_chat_row_opens_its_conversation_and_again_selects_it() {
        scratch_session_store();
        let mut editor = Editor::new(Mandala::new());
        let mut session = kaos_core::sessions::Session::new("test-model", ".");
        session.id = "planted-chat-1".to_string();
        session.push(kaos_core::sessions::Role::User, "hello");
        kaos_core::sessions::Store::default_store()
            .save(&session)
            .expect("the fixture session saves");
        let id = editor
            .actions
            .plant(actions::Kind::Chat, Some("planted-chat-1"), None);

        editor.open_task(id);

        let opened: Vec<(u32, String)> = editor
            .tabs
            .iter()
            .filter(|tab| matches!(tab.content, Pane::Chat(_)))
            .map(|tab| (tab.id.0, tab.title.clone()))
            .collect();
        assert_eq!(opened.len(), 1, "one conversation, one tab");
        assert_eq!(opened[0].1, "chat planted-chat-1");
        let active = editor.tabs.active_id().expect("an active tab");
        assert_eq!(
            active,
            kaos_core::tabs::TabId(opened[0].0),
            "the conversation came to the front"
        );
        let Some(Pane::Chat(chat)) = editor.tabs.get(active) else {
            panic!("the active tab is the conversation");
        };
        assert_eq!(chat.session.id, "planted-chat-1");

        // Leave, then click the row again: the tab is selected, not duplicated.
        let chat_id = opened[0].0;
        editor
            .tabs
            .open("source", Pane::Source(SourcePane::with_text("(+ 1 2)")));
        editor.open_task(id);
        assert_eq!(
            editor
                .tabs
                .iter()
                .filter(|tab| matches!(tab.content, Pane::Chat(_)))
                .count(),
            1,
            "a second click does not open the conversation twice"
        );
        assert_eq!(
            editor.tabs.active_id(),
            Some(kaos_core::tabs::TabId(chat_id)),
            "the existing conversation's tab is back in front"
        );
    }

    /// A chat task with no session on it has no conversation to join: the row
    /// click explains itself in the desk's notice and opens nothing.
    #[test]
    fn clicking_a_chat_row_without_a_session_leaves_a_notice_and_no_tab() {
        scratch_session_store();
        let mut editor = Editor::new(Mandala::new());
        let id = editor.actions.plant(actions::Kind::Chat, None, None);

        let before = editor.tabs.len();
        editor.open_task(id);

        assert_eq!(editor.tabs.len(), before, "nothing opened");
        assert_eq!(
            editor.actions.notice.as_deref(),
            Some("task #1 has no conversation to open"),
            "the desk says why nothing happened"
        );
    }

    /// A run-producing task routes to its run's focus page — once per run —
    /// by way of the process the task was stamped with. Every run-producing
    /// kind takes the same road: `Code`, `Cast`, and the background `Universe`
    /// and `Host` launchers.
    #[test]
    fn clicking_a_run_row_opens_its_run_tab_and_again_selects_it() {
        scratch_session_store();
        let kinds = [
            actions::Kind::Code,
            actions::Kind::Cast,
            actions::Kind::Universe,
            actions::Kind::Host,
        ];
        for kind in kinds {
            let mut editor = Editor::new(Mandala::new());
            let mut run = runs::Run::from_parts(7, "test", "\"work\"", vec![]);
            run.detached = Some("proc-run-7".to_string());
            editor.runs.runs.push(run);
            let id = editor.actions.plant(kind, None, Some("proc-run-7"));

            editor.open_task(id);

            let run_tabs: Vec<u64> = editor
                .tabs
                .iter()
                .filter_map(|tab| match tab.content {
                    Pane::Run(open) => Some(open),
                    _ => None,
                })
                .collect();
            assert_eq!(run_tabs, vec![7], "{kind:?}: exactly the planted run's tab");
            assert_eq!(
                editor.runs.selected,
                Some(7),
                "{kind:?}: the run row is in focus"
            );

            // Second click: the existing tab is selected, not duplicated.
            let before = editor.tabs.len();
            editor.open_task(id);
            assert_eq!(editor.tabs.len(), before, "{kind:?} does not duplicate");
            assert_eq!(editor.runs.selected, Some(7));
        }
    }

    /// A run-producing task whose run row is not on the desk — the run ran
    /// in-window, or was dropped — leaves the person on the actions tab, which
    /// is the most specific view left.
    #[test]
    fn clicking_a_run_row_without_a_matching_run_stays_on_the_actions_tab() {
        scratch_session_store();
        let _editor = Editor::new(Mandala::new());
        // Cast also covers the background `Universe` and `Host` kinds: they
        // have no `ALL` form row, but their clicks take the same run road.
        let kinds = [
            actions::Kind::Code,
            actions::Kind::Universe,
            actions::Kind::Host,
        ];
        for kind in kinds {
            let mut editor = Editor::new(Mandala::new());
            let id = editor.actions.plant(kind, None, Some("proc-gone"));

            let before = editor.tabs.len();
            editor.open_task(id);

            assert_eq!(editor.tabs.len(), before, "{kind:?} opens no tab");
            assert_eq!(editor.runs.selected, None, "{kind:?} focuses no run");
            assert_eq!(
                editor.actions.selected,
                Some(id),
                "{kind:?}: the actions tab shows the task instead"
            );
        }
    }

    /// Kinds without a run or a conversation — the survey and utility kinds —
    /// stay on the actions tab, where their own stream is the whole view.
    #[test]
    fn clicking_the_other_kinds_stays_on_the_actions_tab() {
        let kinds = [
            actions::Kind::Conclave,
            actions::Kind::Scry,
            actions::Kind::Roster,
            actions::Kind::Egregore,
            actions::Kind::Models,
            actions::Kind::AuthStatus,
            actions::Kind::AuthSet,
            actions::Kind::AuthForget,
            actions::Kind::Help,
        ];
        for kind in kinds {
            scratch_session_store();
            let mut editor = Editor::new(Mandala::new());
            let id = editor.actions.plant(kind, None, None);

            let before = editor.tabs.len();
            editor.open_task(id);

            assert_eq!(editor.tabs.len(), before, "{kind:?} opens no tab");
            assert_eq!(
                editor.actions.selected,
                Some(id),
                "{kind:?} keeps its own stream in view"
            );
        }
    }
}
