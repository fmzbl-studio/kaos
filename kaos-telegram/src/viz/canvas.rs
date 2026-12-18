//! The bottom layer: an SVG surface in local coordinates. Marks draw here and
//! know nothing of where their panel sits; the layout places finished
//! canvases with a translate.

use crate::draw::{esc, width, MONO, SANS};
use std::fmt::Write as _;

#[derive(Default)]
pub(crate) struct Canvas {
    body: String,
}

/// How a run of text is set.
#[derive(Clone, Copy)]
pub(crate) struct Font {
    pub size: f32,
    pub weight: u16,
    pub family: &'static str,
}

impl Font {
    pub const fn sans(size: f32) -> Self {
        Self {
            size,
            weight: 400,
            family: SANS,
        }
    }
    pub const fn strong(size: f32) -> Self {
        Self {
            size,
            weight: 500,
            family: SANS,
        }
    }
    pub const fn mono(size: f32) -> Self {
        Self {
            size,
            weight: 400,
            family: MONO,
        }
    }
    pub const fn with(self, family: &'static str) -> Self {
        Self { family, ..self }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Anchor {
    Start,
    Middle,
    End,
}

impl Anchor {
    const fn svg(self) -> &'static str {
        match self {
            Anchor::Start => "start",
            Anchor::Middle => "middle",
            Anchor::End => "end",
        }
    }
}

impl Canvas {
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, fill: &str) {
        let _ = write!(
            self.body,
            r#"<rect x="{x:.1}" y="{y:.1}" width="{:.1}" height="{:.1}" rx="{r}" fill="{fill}"/>"#,
            w.max(0.0),
            h.max(0.0)
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        fill: &str,
        stroke: &str,
        stroke_width: f32,
    ) {
        let _ = write!(
            self.body,
            r#"<rect x="{x:.1}" y="{y:.1}" width="{:.1}" height="{:.1}" rx="{r}" fill="{fill}" stroke="{stroke}" stroke-width="{stroke_width}"/>"#,
            w.max(0.0),
            h.max(0.0)
        );
    }

    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, stroke: &str, w: f32) {
        let _ = write!(
            self.body,
            r#"<line x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}" stroke="{stroke}" stroke-width="{w}" stroke-linecap="round"/>"#
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn dashed(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, stroke: &str, w: f32, dash: f32) {
        let _ = write!(
            self.body,
            r#"<line x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}" stroke="{stroke}" stroke-width="{w}" stroke-dasharray="{dash} {dash}"/>"#
        );
    }

    pub fn circle(&mut self, x: f32, y: f32, r: f32, fill: &str, opacity: f32) {
        let _ = write!(
            self.body,
            r#"<circle cx="{x:.1}" cy="{y:.1}" r="{r:.1}" fill="{fill}" fill-opacity="{opacity:.2}"/>"#
        );
    }

    pub fn ring(&mut self, x: f32, y: f32, r: f32, stroke: &str, w: f32) {
        let _ = write!(
            self.body,
            r#"<circle cx="{x:.1}" cy="{y:.1}" r="{r:.1}" fill="none" stroke="{stroke}" stroke-width="{w}"/>"#
        );
    }

    /// A filled path. `d` is built by the caller from numbers only.
    pub fn fill(&mut self, d: &str, fill: &str, opacity: f32) {
        let _ = write!(
            self.body,
            r#"<path d="{d}" fill="{fill}" fill-opacity="{opacity:.2}"/>"#
        );
    }

    /// A stroked path, optionally ending in the shared arrowhead.
    pub fn stroke(&mut self, d: &str, stroke: &str, w: f32, arrow: bool) {
        let _ = write!(
            self.body,
            r#"<path d="{d}" fill="none" stroke="{stroke}" stroke-width="{w}" stroke-linejoin="round" stroke-linecap="round"{}/>"#,
            if arrow {
                r#" marker-end="url(#arrow)""#
            } else {
                ""
            }
        );
    }

    pub fn text(&mut self, x: f32, y: f32, font: Font, fill: &str, anchor: Anchor, text: &str) {
        let _ = write!(
            self.body,
            r#"<text x="{x:.1}" y="{y:.1}" font-family="{}" font-size="{}" font-weight="{}" fill="{fill}" text-anchor="{}">{}</text>"#,
            font.family,
            font.size,
            font.weight,
            anchor.svg(),
            esc(text)
        );
    }

    /// Text turned about its anchor point, for crowded category axes.
    #[allow(clippy::too_many_arguments)]
    pub fn text_turned(
        &mut self,
        x: f32,
        y: f32,
        degrees: f32,
        font: Font,
        fill: &str,
        anchor: Anchor,
        text: &str,
    ) {
        let _ = write!(
            self.body,
            r#"<text x="{x:.1}" y="{y:.1}" transform="rotate({degrees:.1} {x:.1} {y:.1})" font-family="{}" font-size="{}" font-weight="{}" fill="{fill}" text-anchor="{}">{}</text>"#,
            font.family,
            font.size,
            font.weight,
            anchor.svg(),
            esc(text)
        );
    }

    /// Another canvas, drawn here with its origin at `(x, y)`.
    pub fn place(&mut self, x: f32, y: f32, other: Canvas) {
        let _ = write!(
            self.body,
            r#"<g transform="translate({x:.1} {y:.1})">{}</g>"#,
            other.body
        );
    }

    pub fn into_body(self) -> String {
        self.body
    }
}

/// Greedy word wrap to `max` at `size`; a word longer than a line is cut.
pub(crate) fn wrap(text: &str, size: f32, max: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let candidate = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if width(&candidate, size) <= max || line.is_empty() {
                line = candidate;
            } else {
                lines.push(std::mem::take(&mut line));
                line = word.to_string();
            }
            if width(&line, size) > max {
                lines.push(crate::draw::fit(&line, size, max));
                line.clear();
            }
        }
        lines.push(line);
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

/// `M x y L x y …` through `points`.
pub(crate) fn polyline(points: &[(f32, f32)]) -> String {
    let mut d = String::new();
    for (index, (x, y)) in points.iter().enumerate() {
        let _ = write!(d, "{}{x:.1} {y:.1} ", if index == 0 { "M" } else { "L" });
    }
    d
}

/// A ring slice (or a pie slice when `inner` is zero) from angle `a0` to
/// `a1`, in radians clockwise from twelve o'clock.
pub(crate) fn slice(cx: f32, cy: f32, outer: f32, inner: f32, a0: f32, a1: f32) -> String {
    let point = |r: f32, a: f32| (cx + r * a.sin(), cy - r * a.cos());
    let sweep = (a1 - a0).min(std::f32::consts::TAU - 1e-4);
    let a1 = a0 + sweep;
    let large = u8::from(sweep > std::f32::consts::PI);
    let (x0, y0) = point(outer, a0);
    let (x1, y1) = point(outer, a1);
    if inner <= 0.0 {
        return format!("M{cx:.1} {cy:.1} L{x0:.1} {y0:.1} A{outer:.1} {outer:.1} 0 {large} 1 {x1:.1} {y1:.1} Z");
    }
    let (x2, y2) = point(inner, a1);
    let (x3, y3) = point(inner, a0);
    format!(
        "M{x0:.1} {y0:.1} A{outer:.1} {outer:.1} 0 {large} 1 {x1:.1} {y1:.1} L{x2:.1} {y2:.1} A{inner:.1} {inner:.1} 0 {large} 0 {x3:.1} {y3:.1} Z"
    )
}

/// Mix two `#rrggbb` colours; `t` 0 is `a`, 1 is `b`.
pub(crate) fn mix(a: &str, b: &str, t: f32) -> String {
    let rgb = |hex: &str| {
        let hex = hex.trim_start_matches('#');
        let channel = |i: usize| {
            u8::from_str_radix(hex.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0) as f32
        };
        (channel(0), channel(2), channel(4))
    };
    let (a, b, t) = (rgb(a), rgb(b), t.clamp(0.0, 1.0));
    let lerp = |x: f32, y: f32| (x + (y - x) * t).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        lerp(a.0, b.0),
        lerp(a.1, b.1),
        lerp(a.2, b.2)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_keeps_words_and_paragraphs() {
        let lines = wrap("one two three four five six\nseven", 14.0, 80.0);
        assert!(lines.len() >= 3);
        assert_eq!(lines.last().unwrap(), "seven");
        assert!(lines.iter().all(|line| width(line, 14.0) <= 80.0 + 1.0));
    }

    #[test]
    fn colours_mix_in_rgb() {
        assert_eq!(mix("#000000", "#ffffff", 0.5), "#808080");
        assert_eq!(mix("#365f78", "#365f78", 0.3), "#365f78");
    }
}
