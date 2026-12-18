//! Marks: each panel type drawn into its own canvas, `w` wide. A mark picks
//! its height from its content, or from the panel's `height` when given.

use super::canvas::{mix, polyline, slice, wrap, Anchor, Canvas, Font};
use super::scale::{label_stride, time_ticks, Band, Linear};
use super::spec::{day_label, Axis, Branch, Edge, Mark, Node, Points, Series, Slice, Span, Stat};
use crate::draw::{
    amount, fit, width, ACCENT, DIM, DISPLAY, INFO, INK, MOSS, PANEL, PAPER, RULE, SUNK,
};

const AXIS: Font = Font::mono(11.0);
const LABEL: Font = Font::sans(12.5);
const VALUE: Font = Font::mono(11.5);

/// Draw `mark` `w` wide; `height` overrides the natural height of charts.
pub(crate) fn draw(mark: &Mark, w: f32, height: Option<f32>) -> (Canvas, f32) {
    let chart = height.unwrap_or_else(|| (w * 0.56).clamp(170.0, 340.0));
    let mut c = Canvas::default();
    let h = match mark {
        Mark::Bar {
            x,
            series,
            stacked,
            horizontal,
            unit,
        } => {
            let widest = x.iter().map(|l| width(l, LABEL.size)).fold(0.0, f32::max);
            let slot = w / x.len().max(1) as f32;
            let flip = horizontal.unwrap_or(x.len() > 14 || (widest > slot * 1.8 && x.len() > 5));
            if flip {
                bars_across(&mut c, w, x, series, *stacked, unit)
            } else {
                bars_up(&mut c, w, chart, x, series, *stacked, unit)
            }
        }
        Mark::Line {
            x,
            at,
            axis,
            series,
            area,
            unit,
        } => lines(&mut c, w, chart, x, at, *axis, series, *area, unit),
        Mark::Scatter {
            series,
            x_label,
            y_label,
        } => scatter(&mut c, w, chart, series, x_label, y_label),
        Mark::Pie {
            slices,
            donut,
            unit,
        } => pie(&mut c, w, slices, *donut, unit),
        Mark::Heatmap {
            rows,
            cols,
            values,
            unit,
        } => heatmap(&mut c, w, rows, cols, values, unit),
        Mark::Table { columns, rows } => table(&mut c, w, columns, rows),
        Mark::Stats { items } => stats(&mut c, w, items),
        Mark::Gauge {
            value,
            min,
            max,
            label,
            unit,
            colour,
        } => gauge(&mut c, w, *value, *min, *max, label, unit, colour),
        Mark::Progress { items } => progress(&mut c, w, items),
        Mark::Timeline { items, axis } => timeline(&mut c, w, items, *axis),
        Mark::Graph { nodes, edges } => graph(&mut c, w, nodes, edges),
        Mark::Tree { roots } => tree(&mut c, w, roots),
        Mark::Histogram { values, bins, unit } => histogram(&mut c, w, chart, values, *bins, unit),
        Mark::Radar { axes, series, max } => radar(&mut c, w, axes, series, *max),
        Mark::Text { text, colour } => note(&mut c, w, text, colour),
    };
    (c, h)
}

/// The series a legend lists: only named ones, and only when there are two.
pub(crate) fn legend_entries(mark: &Mark) -> Vec<(String, String)> {
    let named = |series: &[Series]| -> Vec<(String, String)> {
        if series.len() < 2 {
            return Vec::new();
        }
        series
            .iter()
            .filter(|s| !s.name.is_empty())
            .map(|s| (s.name.clone(), s.colour.clone()))
            .collect()
    };
    match mark {
        Mark::Bar { series, .. } | Mark::Line { series, .. } | Mark::Radar { series, .. } => {
            named(series)
        }
        Mark::Scatter { series, .. } if series.len() > 1 => series
            .iter()
            .filter(|s| !s.name.is_empty())
            .map(|s| (s.name.clone(), s.colour.clone()))
            .collect(),
        _ => Vec::new(),
    }
}

/// A row of swatches and names, wrapping; returns its height.
pub(crate) fn legend(c: &mut Canvas, w: f32, entries: &[(String, String)]) -> f32 {
    let (mut x, mut y) = (0.0, 12.0);
    for (name, colour) in entries {
        let name = fit(name, LABEL.size, w * 0.45);
        let need = 18.0 + width(&name, LABEL.size) + 18.0;
        if x > 0.0 && x + need > w {
            x = 0.0;
            y += 20.0;
        }
        c.rect(x, y - 9.0, 11.0, 11.0, 2.0, colour);
        c.text(x + 17.0, y + 1.0, LABEL, DIM, Anchor::Start, &name);
        x += need;
    }
    if entries.is_empty() {
        0.0
    } else {
        y + 10.0
    }
}

/// Grid lines and tick labels of a value axis down the left; returns the x
/// the plot starts at.
fn value_axis(c: &mut Canvas, w: f32, scale: &Linear, unit: &str) -> f32 {
    let left = scale
        .ticks
        .iter()
        .map(|t| width(&amount(*t, unit), AXIS.size))
        .fold(0.0, f32::max)
        + 8.0;
    for tick in &scale.ticks {
        let y = scale.map(*tick);
        c.line(
            left,
            y,
            w,
            y,
            if *tick == 0.0 { DIM } else { RULE },
            if *tick == 0.0 { 1.0 } else { 0.7 },
        );
        c.text(
            left - 6.0,
            y + 4.0,
            AXIS,
            DIM,
            Anchor::End,
            &amount(*tick, unit),
        );
    }
    left
}

/// Category labels under a band axis: straight when they fit, turned when
/// they do not, thinned when even that crowds. Returns the height used.
fn category_labels(
    c: &mut Canvas,
    labels: &[String],
    at: impl Fn(usize) -> f32,
    slot: f32,
    y: f32,
) -> f32 {
    let widest = labels
        .iter()
        .map(|l| width(l, AXIS.size))
        .fold(0.0, f32::max);
    if widest <= slot - 4.0 {
        for (i, label) in labels.iter().enumerate() {
            c.text(at(i), y + 14.0, AXIS, DIM, Anchor::Middle, label);
        }
        return 20.0;
    }
    let stride = label_stride(labels.len(), AXIS.size * 1.2, slot * labels.len() as f32);
    let longest = widest.min(110.0);
    for (i, label) in labels.iter().enumerate().filter(|(i, _)| i % stride == 0) {
        c.text_turned(
            at(i) + 3.0,
            y + 10.0,
            -40.0,
            AXIS,
            DIM,
            Anchor::End,
            &fit(label, AXIS.size, 110.0),
        );
    }
    longest * 0.66 + 16.0
}

fn stacks(series: &[Series], index: usize) -> (f64, f64) {
    series
        .iter()
        .filter_map(|s| s.values[index])
        .fold((0.0, 0.0), |(neg, pos), v| {
            if v < 0.0 {
                (neg + v, pos)
            } else {
                (neg, pos + v)
            }
        })
}

fn extent(series: &[Series], count: usize, stacked: bool) -> (f64, f64) {
    let mut lo: f64 = 0.0;
    let mut hi: f64 = 0.0;
    for i in 0..count {
        if stacked {
            let (neg, pos) = stacks(series, i);
            lo = lo.min(neg);
            hi = hi.max(pos);
        } else {
            for v in series.iter().filter_map(|s| s.values[i]) {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
    }
    (lo, hi)
}

/// Columns rising from a baseline, grouped or stacked.
fn bars_up(
    c: &mut Canvas,
    w: f32,
    h: f32,
    x: &[String],
    series: &[Series],
    stacked: bool,
    unit: &str,
) -> f32 {
    let (lo, hi) = extent(series, x.len(), stacked);
    let plot_bottom = h - 4.0;
    let scale = Linear::nice(lo, hi, plot_bottom, 8.0, 5);
    let left = value_axis(c, w, &scale, unit);
    let band = Band::new(x.len(), left + 4.0, w, 0.24);
    let groups = if stacked { 1 } else { series.len().max(1) };
    let bar = band.width() / groups as f32;
    let label_values = series.len() == 1 && x.len() <= 12 && bar > width("00.0K", VALUE.size);
    for i in 0..x.len() {
        let (mut neg, mut pos) = (0.0f64, 0.0f64);
        for (k, s) in series.iter().enumerate() {
            let Some(v) = s.values[i] else { continue };
            let (from, to, left_x) = if stacked {
                let base = if v < 0.0 { neg } else { pos };
                if v < 0.0 {
                    neg += v
                } else {
                    pos += v
                }
                (base, base + v, band.start(i))
            } else {
                (0.0, v, band.start(i) + bar * k as f32)
            };
            let (y0, y1) = (scale.map(from), scale.map(to));
            let (top, height) = (y0.min(y1), (y0 - y1).abs().max(1.5));
            c.rect(
                left_x,
                top,
                (bar - if groups > 1 { 2.0 } else { 0.0 }).max(1.0),
                height,
                2.5_f32.min(bar / 4.0),
                &s.colour,
            );
            if label_values {
                let y = if v < 0.0 {
                    top + height + 13.0
                } else {
                    top - 5.0
                };
                c.text(
                    left_x + bar / 2.0,
                    y,
                    VALUE,
                    INK,
                    Anchor::Middle,
                    &amount(v, unit),
                );
            }
        }
        if stacked && series.len() > 1 && x.len() <= 12 && band.width() > width("00.0K", VALUE.size)
        {
            c.text(
                band.middle(i),
                scale.map(pos) - 5.0,
                VALUE,
                INK,
                Anchor::Middle,
                &amount(pos + neg, unit),
            );
        }
    }
    plot_bottom + category_labels(c, x, |i| band.middle(i), band.step(), plot_bottom)
}

/// Bars across: long or many labels stay readable on a phone.
fn bars_across(
    c: &mut Canvas,
    w: f32,
    x: &[String],
    series: &[Series],
    stacked: bool,
    unit: &str,
) -> f32 {
    let shown = x.len().min(60);
    let label_w = x
        .iter()
        .take(shown)
        .map(|l| width(l, LABEL.size))
        .fold(40.0, f32::max)
        .min(w * 0.34);
    let groups = if stacked { 1 } else { series.len().max(1) };
    let row = if groups == 1 {
        26.0
    } else {
        10.0 + 13.0 * groups as f32
    };
    let (lo, hi) = extent(series, shown, stacked);
    let x0 = label_w + 10.0;
    let value_room = 58.0;
    let scale = Linear::nice(lo, hi, x0, w - value_room, 4);
    let top = 16.0;
    for tick in &scale.ticks {
        let x = scale.map(*tick);
        c.line(
            x,
            top - 4.0,
            x,
            top + row * shown as f32,
            if *tick == 0.0 { DIM } else { RULE },
            0.7,
        );
        c.text(
            x,
            top - 7.0,
            AXIS,
            DIM,
            Anchor::Middle,
            &amount(*tick, unit),
        );
    }
    let bar = (row - 8.0) / groups as f32;
    for (i, label) in x.iter().enumerate().take(shown) {
        let y = top + row * i as f32;
        c.text(
            0.0,
            y + row / 2.0 + 4.5,
            LABEL,
            INK,
            Anchor::Start,
            &fit(label, LABEL.size, label_w),
        );
        let (mut neg, mut pos) = (0.0f64, 0.0f64);
        for (k, s) in series.iter().enumerate() {
            let Some(v) = s.values[i] else { continue };
            let (from, to, by) = if stacked {
                let base = if v < 0.0 { neg } else { pos };
                if v < 0.0 {
                    neg += v
                } else {
                    pos += v
                }
                (base, base + v, y + 4.0)
            } else {
                (0.0, v, y + 4.0 + bar * k as f32)
            };
            let (a, b) = (scale.map(from), scale.map(to));
            c.rect(
                a.min(b),
                by,
                (a - b).abs().max(1.5),
                (bar - 1.5).max(2.0),
                2.5,
                &s.colour,
            );
            if !stacked && (groups == 1 || bar >= 11.0) {
                c.text(
                    a.max(b) + 5.0,
                    by + bar / 2.0 + 3.0,
                    VALUE,
                    INK,
                    Anchor::Start,
                    &amount(v, unit),
                );
            }
        }
        if stacked {
            c.text(
                scale.map(pos) + 5.0,
                y + row / 2.0 + 4.0,
                VALUE,
                INK,
                Anchor::Start,
                &amount(pos + neg, unit),
            );
        }
    }
    let mut h = top + row * shown as f32 + 4.0;
    if x.len() > shown {
        h += 16.0;
        c.text(
            0.0,
            h,
            LABEL,
            DIM,
            Anchor::Start,
            &format!("+{} more not drawn", x.len() - shown),
        );
    }
    h + 4.0
}

#[allow(clippy::too_many_arguments)]
fn lines(
    c: &mut Canvas,
    w: f32,
    h: f32,
    x: &[String],
    at: &[f64],
    axis: Axis,
    series: &[Series],
    area: bool,
    unit: &str,
) -> f32 {
    let values = series.iter().flat_map(|s| s.values.iter().flatten());
    let (lo, hi) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
        (lo.min(*v), hi.max(*v))
    });
    let lo = if area || (lo >= 0.0 && lo < hi * 0.4) {
        lo.min(0.0)
    } else {
        lo
    };
    let plot_bottom = h - 4.0;
    let y = Linear::nice(lo, hi, plot_bottom, 8.0, 5);
    let left = value_axis(c, w, &y, unit);
    let (x_lo, x_hi) = at
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(*v), hi.max(*v))
        });
    let inset = if axis == Axis::Category { 10.0 } else { 4.0 };
    let mut xs = Linear::exact(
        x_lo,
        if x_hi > x_lo { x_hi } else { x_lo + 1.0 },
        left + inset,
        w - inset,
        5,
    );
    if axis == Axis::Time {
        xs.ticks = time_ticks(xs.lo, xs.hi, ((w - left) / 80.0).clamp(2.0, 6.0) as usize);
    }
    let px = |i: usize| {
        if at.len() == 1 {
            (left + w) / 2.0
        } else {
            xs.map(at[i])
        }
    };
    // X labels.
    match axis {
        Axis::Category => {
            let widest = x.iter().map(|l| width(l, AXIS.size)).fold(0.0, f32::max);
            let stride = label_stride(x.len(), widest, w - left);
            for (i, label) in x.iter().enumerate().filter(|(i, _)| i % stride == 0) {
                c.text(
                    px(i),
                    plot_bottom + 16.0,
                    AXIS,
                    DIM,
                    Anchor::Middle,
                    &fit(label, AXIS.size, (w - left) / 3.0),
                );
            }
        }
        Axis::Number | Axis::Time => {
            let span = xs.hi - xs.lo;
            for tick in &xs.ticks {
                let label = if axis == Axis::Time {
                    day_label(*tick, span)
                } else {
                    amount(*tick, "")
                };
                c.text(
                    xs.map(*tick),
                    plot_bottom + 16.0,
                    AXIS,
                    DIM,
                    Anchor::Middle,
                    &label,
                );
            }
        }
    }
    let base = y.map(y.lo.max(0.0).min(y.hi));
    for s in series {
        // Runs between gaps.
        let mut runs: Vec<Vec<(f32, f32)>> = vec![Vec::new()];
        for (i, v) in s.values.iter().enumerate() {
            match v {
                Some(v) => runs.last_mut().unwrap().push((px(i), y.map(*v))),
                None if !runs.last().unwrap().is_empty() => runs.push(Vec::new()),
                None => {}
            }
        }
        for run in runs.iter().filter(|r| !r.is_empty()) {
            if area && run.len() > 1 {
                let mut d = polyline(run);
                d.push_str(&format!(
                    "L{:.1} {base:.1} L{:.1} {base:.1} Z",
                    run.last().unwrap().0,
                    run[0].0
                ));
                c.fill(&d, &s.colour, if series.len() > 1 { 0.12 } else { 0.18 });
            }
            if run.len() > 1 {
                if s.dashed {
                    for pair in run.windows(2) {
                        c.dashed(
                            pair[0].0, pair[0].1, pair[1].0, pair[1].1, &s.colour, 2.0, 5.0,
                        );
                    }
                } else {
                    c.stroke(&polyline(run), &s.colour, 2.4, false);
                }
            }
            if s.values.len() <= 24 || run.len() == 1 {
                for (px, py) in run {
                    c.circle(*px, *py, 3.6, PANEL, 1.0);
                    c.ring(*px, *py, 3.0, &s.colour, 1.8);
                }
            }
        }
        // The last value, said at the end of the line.
        if let Some((i, v)) = s
            .values
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, v)| v.map(|v| (i, v)))
        {
            if series.len() <= 4 {
                c.text(
                    px(i) - 4.0,
                    y.map(v) - 9.0,
                    VALUE,
                    &s.colour,
                    Anchor::End,
                    &amount(v, unit),
                );
            }
        }
    }
    plot_bottom + 24.0
}

fn scatter(c: &mut Canvas, w: f32, h: f32, series: &[Points], x_label: &str, y_label: &str) -> f32 {
    let all = series.iter().flat_map(|s| s.points.iter());
    let (mut xl, mut xh, mut yl, mut yh, mut smax) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        0.0f64,
    );
    for (x, y, size, _) in all {
        xl = xl.min(*x);
        xh = xh.max(*x);
        yl = yl.min(*y);
        yh = yh.max(*y);
        smax = smax.max(size.unwrap_or(0.0));
    }
    let bottom = h - if x_label.is_empty() { 4.0 } else { 20.0 };
    let ys = Linear::nice(yl, yh, bottom, 10.0, 5);
    let mut left = value_axis(c, w, &ys, "");
    if !y_label.is_empty() {
        c.text_turned(
            10.0,
            (bottom + 10.0) / 2.0,
            -90.0,
            AXIS,
            DIM,
            Anchor::Middle,
            y_label,
        );
        left = left.max(26.0);
    }
    let xs = Linear::nice(xl, xh, left + 8.0, w - 8.0, 5);
    for tick in &xs.ticks {
        let x = xs.map(*tick);
        c.line(x, 10.0, x, bottom, RULE, 0.5);
        c.text(
            x,
            bottom + 15.0,
            AXIS,
            DIM,
            Anchor::Middle,
            &amount(*tick, ""),
        );
    }
    if !x_label.is_empty() {
        c.text(
            (left + w) / 2.0,
            bottom + 32.0,
            AXIS,
            DIM,
            Anchor::Middle,
            x_label,
        );
    }
    let labelled = series.iter().map(|s| s.points.len()).sum::<usize>() <= 40;
    for s in series {
        for (x, y, size, label) in &s.points {
            let r = match size {
                Some(size) if smax > 0.0 => 3.0 + 15.0 * (size.max(0.0) / smax).sqrt() as f32,
                _ => 4.2,
            };
            let (px, py) = (xs.map(*x), ys.map(*y));
            c.circle(px, py, r, &s.colour, 0.7);
            if labelled && !label.is_empty() {
                c.text(
                    px + r + 3.0,
                    py + 4.0,
                    AXIS,
                    INK,
                    Anchor::Start,
                    &fit(label, AXIS.size, 120.0),
                );
            }
        }
    }
    bottom + if x_label.is_empty() { 22.0 } else { 38.0 }
}

fn pie(c: &mut Canvas, w: f32, slices: &[Slice], donut: bool, unit: &str) -> f32 {
    let slices: Vec<&Slice> = slices.iter().filter(|s| s.value > 0.0).collect();
    let total: f64 = slices.iter().map(|s| s.value).sum();
    let side = w >= 420.0;
    let r = if side {
        (w * 0.22).clamp(70.0, 150.0)
    } else {
        (w * 0.36).min(130.0)
    };
    let (cx, cy) = (r + 6.0, r + 6.0);
    let cx = if side { cx } else { w / 2.0 };
    let mut a = 0.0f32;
    for s in &slices {
        let sweep = (s.value / total) as f32 * std::f32::consts::TAU;
        c.fill(
            &slice(cx, cy, r, if donut { r * 0.58 } else { 0.0 }, a, a + sweep),
            &s.colour,
            1.0,
        );
        if slices.len() > 1 {
            // Hairline between slices.
            let (sx, sy) = (cx + r * a.sin(), cy - r * a.cos());
            c.line(
                cx + if donut { r * 0.58 * a.sin() } else { 0.0 },
                cy - if donut { r * 0.58 * a.cos() } else { 0.0 },
                sx,
                sy,
                PANEL,
                2.0,
            );
        }
        a += sweep;
    }
    if donut {
        c.text(
            cx,
            cy + 2.0,
            Font::strong(r * 0.26).with(DISPLAY),
            INK,
            Anchor::Middle,
            &amount(total, unit),
        );
        c.text(
            cx,
            cy + 4.0 + r * 0.2,
            Font::sans(11.5),
            DIM,
            Anchor::Middle,
            "total",
        );
    }
    // Legend: swatch, name, value, share.
    let (lx, mut ly, lw) = if side {
        (
            cx + r + 28.0,
            (cy - slices.len() as f32 * 12.0).max(14.0),
            w - (cx + r + 28.0),
        )
    } else {
        (0.0, cy + r + 26.0, w)
    };
    for s in slices.iter().take(16) {
        let share = format!("{:.0}%", s.value / total * 100.0);
        let value = amount(s.value, unit);
        c.rect(lx, ly - 9.5, 11.0, 11.0, 2.0, &s.colour);
        let room = lw - 17.0 - width(&value, VALUE.size) - width("100%", VALUE.size) - 22.0;
        c.text(
            lx + 17.0,
            ly,
            LABEL,
            INK,
            Anchor::Start,
            &fit(&s.label, LABEL.size, room.max(30.0)),
        );
        c.text(lx + lw - 44.0, ly, VALUE, INK, Anchor::End, &value);
        c.text(lx + lw, ly, VALUE, DIM, Anchor::End, &share);
        ly += 24.0;
    }
    if slices.len() > 16 {
        c.text(
            lx,
            ly,
            LABEL,
            DIM,
            Anchor::Start,
            &format!("+{} more", slices.len() - 16),
        );
        ly += 24.0;
    }
    if side {
        (2.0 * r + 12.0).max(ly)
    } else {
        ly
    }
}

fn heatmap(
    c: &mut Canvas,
    w: f32,
    rows: &[String],
    cols: &[String],
    values: &[Vec<Option<f64>>],
    unit: &str,
) -> f32 {
    let flat = values.iter().flatten().flatten();
    let (lo, hi) = flat.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
        (lo.min(*v), hi.max(*v))
    });
    let diverging = lo < 0.0 && hi > 0.0;
    let colour = |v: f64| -> (String, bool) {
        if diverging {
            let m = lo.abs().max(hi.abs());
            let t = (v / m) as f32;
            if t < 0.0 {
                (mix(PAPER, ACCENT, -t), -t > 0.55)
            } else {
                (mix(PAPER, INFO, t), t > 0.55)
            }
        } else {
            let t = if hi > lo {
                ((v - lo) / (hi - lo)) as f32
            } else {
                1.0
            };
            (mix("#eef0ea", INFO, 0.08 + 0.92 * t), t > 0.5)
        }
    };
    let label_w = rows
        .iter()
        .map(|r| width(r, LABEL.size))
        .fold(0.0, f32::max)
        .min(w * 0.3)
        + if rows.iter().any(|r| !r.is_empty()) {
            8.0
        } else {
            0.0
        };
    let n = cols.len().max(1);
    let cell_w = (w - label_w) / n as f32;
    let widest = cols.iter().map(|l| width(l, AXIS.size)).fold(0.0, f32::max);
    let turned = widest > cell_w - 4.0;
    let head = if cols.iter().all(String::is_empty) {
        0.0
    } else if turned {
        widest.min(90.0) * 0.7 + 12.0
    } else {
        18.0
    };
    let cell_h = cell_w.clamp(18.0, 34.0);
    for (j, col) in cols.iter().enumerate() {
        let x = label_w + cell_w * (j as f32 + 0.5);
        if turned {
            c.text_turned(
                x,
                head - 4.0,
                -45.0,
                AXIS,
                DIM,
                Anchor::Start,
                &fit(col, AXIS.size, 90.0),
            );
        } else {
            c.text(x, head - 6.0, AXIS, DIM, Anchor::Middle, col);
        }
    }
    let show = cell_w >= width(&amount(hi.max(lo.abs()), ""), VALUE.size) + 6.0 && cell_h >= 18.0;
    for (i, row) in values.iter().enumerate() {
        let y = head + cell_h * i as f32;
        c.text(
            0.0,
            y + cell_h / 2.0 + 4.0,
            LABEL,
            INK,
            Anchor::Start,
            &fit(&rows[i], LABEL.size, label_w - 8.0),
        );
        for (j, v) in row.iter().enumerate().take(n) {
            let x = label_w + cell_w * j as f32;
            match v {
                Some(v) => {
                    let (fill, dark) = colour(*v);
                    c.rect(x + 1.0, y + 1.0, cell_w - 2.0, cell_h - 2.0, 2.0, &fill);
                    if show {
                        c.text(
                            x + cell_w / 2.0,
                            y + cell_h / 2.0 + 4.0,
                            VALUE,
                            if dark { PANEL } else { INK },
                            Anchor::Middle,
                            &amount(*v, ""),
                        );
                    }
                }
                None => c.rect(x + 1.0, y + 1.0, cell_w - 2.0, cell_h - 2.0, 2.0, SUNK),
            }
        }
    }
    // The scale, low to high.
    let y = head + cell_h * values.len() as f32 + 14.0;
    let steps = 24;
    let bar_w = (w * 0.4).min(220.0);
    let x0 = w - bar_w;
    for k in 0..steps {
        let v = lo + (hi - lo) * k as f64 / (steps - 1) as f64;
        c.rect(
            x0 + bar_w * k as f32 / steps as f32,
            y,
            bar_w / steps as f32 + 0.5,
            8.0,
            0.0,
            &colour(v).0,
        );
    }
    c.text(x0 - 6.0, y + 8.0, AXIS, DIM, Anchor::End, &amount(lo, unit));
    c.text(w, y + 22.0, AXIS, DIM, Anchor::End, &amount(hi, unit));
    y + 26.0
}

fn table(c: &mut Canvas, w: f32, columns: &[String], rows: &[Vec<String>]) -> f32 {
    let n = columns
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0))
        .max(1);
    let cell = |row: &[String], j: usize| row.get(j).cloned().unwrap_or_default();
    let numeric: Vec<bool> = (0..n)
        .map(|j| {
            let cells: Vec<String> = rows
                .iter()
                .map(|r| cell(r, j))
                .filter(|s| !s.is_empty())
                .collect();
            !cells.is_empty() && cells.iter().all(|s| super::spec::number_text(s).is_some())
        })
        .collect();
    let shown = rows.len().min(40);
    // Columns as wide as their content asks, shrunk together to fit.
    let mut want: Vec<f32> = (0..n)
        .map(|j| {
            let head = columns.get(j).map_or(0.0, |h| width(h, LABEL.size + 0.5));
            rows.iter()
                .take(shown)
                .map(|r| width(&cell(r, j), LABEL.size))
                .fold(head, f32::max)
                .max(28.0)
                + 16.0
        })
        .collect();
    let total: f32 = want.iter().sum();
    if total > w {
        let floor = (w / n as f32).min(60.0);
        let flexible: f32 = want.iter().map(|x| (x - floor).max(0.0)).sum();
        let excess = total - w;
        for x in &mut want {
            *x -= (*x - floor).max(0.0) / flexible.max(1.0) * excess;
        }
    } else if let Some(last) = want.last_mut() {
        *last += w - total;
    }
    let mut xs = vec![0.0f32];
    for x in &want {
        xs.push(xs.last().unwrap() + x);
    }
    let row_h = 26.0;
    let mut y = 0.0;
    let put = |c: &mut Canvas, j: usize, y: f32, font: Font, fill: &str, text: &str| {
        let room = want[j] - 16.0;
        if numeric[j] {
            c.text(
                xs[j + 1] - 8.0,
                y,
                font,
                fill,
                Anchor::End,
                &fit(text, font.size, room),
            );
        } else {
            c.text(
                xs[j] + 8.0,
                y,
                font,
                fill,
                Anchor::Start,
                &fit(text, font.size, room),
            );
        }
    };
    if !columns.is_empty() {
        c.rect(0.0, 0.0, w, row_h, 4.0, SUNK);
        for (j, head) in columns.iter().enumerate().take(n) {
            put(c, j, 17.5, Font::strong(LABEL.size), INK, head);
        }
        y += row_h;
    }
    for (i, row) in rows.iter().take(shown).enumerate() {
        if i % 2 == 1 {
            c.rect(0.0, y, w, row_h, 0.0, "#f8f5ee");
        }
        for (j, is_numeric) in numeric.iter().enumerate().take(n) {
            let font = if *is_numeric { VALUE } else { LABEL };
            put(c, j, y + 17.5, font, INK, &cell(row, j));
        }
        y += row_h;
        c.line(0.0, y, w, y, RULE, 0.5);
    }
    if rows.len() > shown {
        y += 18.0;
        c.text(
            8.0,
            y,
            LABEL,
            DIM,
            Anchor::Start,
            &format!("+{} more rows", rows.len() - shown),
        );
    }
    y + 4.0
}

fn stats(c: &mut Canvas, w: f32, items: &[Stat]) -> f32 {
    let per_row = items
        .len()
        .clamp(1, ((w + 10.0) / 150.0).floor().max(1.0) as usize);
    let tile_w = (w - 10.0 * (per_row - 1) as f32) / per_row as f32;
    let tile_h = 84.0;
    for (i, item) in items.iter().enumerate() {
        let (col, row) = (i % per_row, i / per_row);
        let (x, y) = (col as f32 * (tile_w + 10.0), row as f32 * (tile_h + 10.0));
        c.rect(x, y, tile_w, tile_h, 8.0, "#f8f5ee");
        c.rect(x, y + 12.0, 3.0, tile_h - 24.0, 1.5, &item.colour);
        let size = 30.0f32.min((tile_w - 28.0) / width(&item.value, 1.0).max(1.0));
        c.text(
            x + 16.0,
            y + 42.0,
            Font::strong(size).with(DISPLAY),
            &item.colour,
            Anchor::Start,
            &item.value,
        );
        c.text(
            x + 16.0,
            y + 66.0,
            LABEL,
            DIM,
            Anchor::Start,
            &fit(
                &item.label,
                LABEL.size,
                tile_w - 26.0 - width(&item.delta, VALUE.size),
            ),
        );
        if !item.delta.is_empty() {
            let delta = item.delta.trim();
            let (mark, colour) = match delta.chars().next() {
                Some('+') => ("▲ ", MOSS),
                Some('-' | '−') => ("▼ ", ACCENT),
                _ => ("", DIM),
            };
            c.text(
                x + tile_w - 10.0,
                y + 66.0,
                VALUE,
                colour,
                Anchor::End,
                &format!("{mark}{}", delta.trim_start_matches(['+', '-', '−'])),
            );
        }
    }
    let rows = items.len().div_ceil(per_row);
    rows as f32 * (tile_h + 10.0) - 10.0
}

#[allow(clippy::too_many_arguments)]
fn gauge(
    c: &mut Canvas,
    w: f32,
    value: f64,
    min: f64,
    max: f64,
    label: &str,
    unit: &str,
    colour: &str,
) -> f32 {
    let r = (w * 0.36).min(130.0);
    let (cx, cy) = (w / 2.0, r + 8.0);
    let half = std::f32::consts::FRAC_PI_2;
    let t = if max > min {
        ((value - min) / (max - min)).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    c.fill(&slice(cx, cy, r, r * 0.74, -half, half), SUNK, 1.0);
    if t > 0.0 {
        c.fill(
            &slice(cx, cy, r, r * 0.74, -half, -half + t * std::f32::consts::PI),
            colour,
            1.0,
        );
    }
    c.text(
        cx,
        cy - 4.0,
        Font::strong(r * 0.32).with(DISPLAY),
        INK,
        Anchor::Middle,
        &amount(value, unit),
    );
    c.text(
        cx - r * 0.87,
        cy + 18.0,
        AXIS,
        DIM,
        Anchor::Middle,
        &amount(min, unit),
    );
    c.text(
        cx + r * 0.87,
        cy + 18.0,
        AXIS,
        DIM,
        Anchor::Middle,
        &amount(max, unit),
    );
    if !label.is_empty() {
        c.text(
            cx,
            cy + 22.0,
            LABEL,
            DIM,
            Anchor::Middle,
            &fit(label, LABEL.size, r * 1.2),
        );
    }
    cy + 32.0
}

fn progress(c: &mut Canvas, w: f32, items: &[(String, f64, f64, String)]) -> f32 {
    let row = 40.0;
    for (i, (label, value, max, note)) in items.iter().enumerate() {
        let y = row * i as f32;
        let share = if *max > 0.0 {
            (value / max).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let figure = if (*max - 1.0).abs() < 1e-9 && *value <= 1.0 {
            format!("{:.0}%", share * 100.0)
        } else if (*max - 100.0).abs() < 1e-9 {
            format!("{}%", amount(*value, ""))
        } else {
            format!("{}/{}", amount(*value, ""), amount(*max, ""))
        };
        let right = width(&figure, VALUE.size);
        c.text(
            0.0,
            y + 14.0,
            LABEL,
            INK,
            Anchor::Start,
            &fit(
                label,
                LABEL.size,
                w - right - 10.0 - if note.is_empty() { 0.0 } else { w * 0.3 },
            ),
        );
        if !note.is_empty() {
            c.text(
                w - right - 12.0,
                y + 14.0,
                Font::sans(11.5),
                DIM,
                Anchor::End,
                &fit(note, 11.5, w * 0.3),
            );
        }
        c.text(w, y + 14.0, VALUE, INK, Anchor::End, &figure);
        c.rect(0.0, y + 21.0, w, 8.0, 4.0, SUNK);
        let colour = if share >= 1.0 { MOSS } else { INFO };
        c.rect(
            0.0,
            y + 21.0,
            (w * share).max(if share > 0.0 { 6.0 } else { 0.0 }),
            8.0,
            4.0,
            colour,
        );
    }
    row * items.len() as f32 - 6.0
}

fn timeline(c: &mut Canvas, w: f32, items: &[Span], axis: Axis) -> f32 {
    let lo = items.iter().map(|s| s.start).fold(f64::INFINITY, f64::min);
    let hi = items
        .iter()
        .map(|s| s.end.unwrap_or(s.start))
        .fold(f64::NEG_INFINITY, f64::max);
    let label_w = items
        .iter()
        .map(|s| width(&s.label, LABEL.size))
        .fold(40.0, f32::max)
        .min(w * 0.34);
    let x0 = label_w + 12.0;
    let pad = ((hi - lo) * 0.02).max(if axis == Axis::Time { 0.02 } else { 0.0 });
    let mut scale = Linear::exact(
        lo - pad,
        hi + pad,
        x0,
        w - 8.0,
        ((w - x0) / 90.0).max(2.0) as usize,
    );
    if axis == Axis::Time {
        scale.ticks = time_ticks(
            scale.lo,
            scale.hi,
            ((w - x0) / 90.0).clamp(2.0, 8.0) as usize,
        );
    }
    let span = scale.hi - scale.lo;
    let top = 20.0;
    let row = 26.0;
    let bottom = top + row * items.len() as f32;
    for tick in &scale.ticks {
        let x = scale.map(*tick);
        c.line(x, top - 4.0, x, bottom, RULE, 0.6);
        let label = if axis == Axis::Time {
            day_label(*tick, span)
        } else {
            amount(*tick, "")
        };
        c.text(x, top - 8.0, AXIS, DIM, Anchor::Middle, &label);
    }
    let mut group = "";
    for (i, s) in items.iter().enumerate() {
        let y = top + row * i as f32;
        if i > 0 && !s.group.is_empty() && s.group != group {
            c.line(0.0, y, w, y, RULE, 0.8);
        }
        group = &s.group;
        c.text(
            0.0,
            y + row / 2.0 + 4.5,
            LABEL,
            INK,
            Anchor::Start,
            &fit(&s.label, LABEL.size, label_w),
        );
        let x = scale.map(s.start);
        match s.end {
            Some(end) => {
                let x1 = scale.map(end);
                c.rect(x, y + 6.0, (x1 - x).max(3.0), row - 12.0, 3.0, &s.colour);
            }
            None => {
                let (cy, r) = (y + row / 2.0, 6.0);
                c.fill(
                    &format!(
                        "M{x:.1} {:.1} L{:.1} {cy:.1} L{x:.1} {:.1} L{:.1} {cy:.1} Z",
                        cy - r,
                        x + r,
                        cy + r,
                        x - r
                    ),
                    &s.colour,
                    1.0,
                );
            }
        }
    }
    // Groups, named once in a legend.
    let mut groups: Vec<(String, String)> = Vec::new();
    for s in items {
        if !s.group.is_empty() && !groups.iter().any(|(g, _)| *g == s.group) {
            groups.push((s.group.clone(), s.colour.clone()));
        }
    }
    let mut h = bottom + 6.0;
    if groups.len() > 1 {
        let mut legend_canvas = Canvas::default();
        let lh = legend(&mut legend_canvas, w, &groups);
        c.place(0.0, h, legend_canvas);
        h += lh;
    }
    h
}

/// A layered drawing of a directed graph, top to bottom: longest-path layers,
/// two barycentre sweeps against crossings, back edges bowed to the side.
fn graph(c: &mut Canvas, w: f32, nodes: &[Node], edges: &[Edge]) -> f32 {
    let n = nodes.len();
    let index = |id: &str| nodes.iter().position(|node| node.id == id);
    let links: Vec<(usize, usize, &str)> = edges
        .iter()
        .filter_map(|e| Some((index(&e.from)?, index(&e.to)?, e.label.as_str())))
        .collect();
    // Back edges by depth-first search, so cycles still layer.
    let mut state = vec![0u8; n];
    let mut back = vec![false; links.len()];
    fn visit(node: usize, links: &[(usize, usize, &str)], state: &mut [u8], back: &mut [bool]) {
        state[node] = 1;
        for (k, (from, to, _)) in links.iter().enumerate() {
            if *from == node {
                match state[*to] {
                    0 => visit(*to, links, state, back),
                    1 => back[k] = true,
                    _ => {}
                }
            }
        }
        state[node] = 2;
    }
    for node in 0..n {
        if state[node] == 0 {
            visit(node, &links, &mut state, &mut back);
        }
    }
    let mut layer = vec![0usize; n];
    for _ in 0..n {
        let mut changed = false;
        for (k, (from, to, _)) in links.iter().enumerate() {
            if !back[k] && *from != *to && layer[*to] < layer[*from] + 1 {
                layer[*to] = layer[*from] + 1;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let depth = layer.iter().copied().max().unwrap_or(0) + 1;
    let mut rows: Vec<Vec<usize>> = vec![Vec::new(); depth];
    for (node, l) in layer.iter().enumerate() {
        rows[*l].push(node);
    }
    let mut order = vec![0.0f32; n];
    for row in &rows {
        for (i, node) in row.iter().enumerate() {
            order[*node] = i as f32 / row.len().max(1) as f32;
        }
    }
    for _ in 0..2 {
        for (l, layer_row) in rows.iter_mut().enumerate().take(depth).skip(1) {
            let mut row = layer_row.clone();
            let bary = |node: usize| {
                let parents: Vec<f32> = links
                    .iter()
                    .filter(|(_, to, _)| *to == node)
                    .filter(|(from, ..)| layer[*from] < l)
                    .map(|(from, ..)| order[*from])
                    .collect();
                if parents.is_empty() {
                    order[node]
                } else {
                    parents.iter().sum::<f32>() / parents.len() as f32
                }
            };
            row.sort_by(|a, b| bary(*a).total_cmp(&bary(*b)));
            for (i, node) in row.iter().enumerate() {
                order[*node] = i as f32 / row.len().max(1) as f32;
            }
            *layer_row = row;
        }
    }
    // Boxes: a row wider than the panel wraps onto sub-rows.
    let gap = 12.0;
    let box_h = 32.0;
    let font = Font::strong(12.5);
    let mut place = vec![(0.0f32, 0.0f32, 0.0f32); n];
    let mut y = 4.0;
    let level_gap = 44.0;
    let has_back = back.iter().any(|b| *b);
    let side = if has_back { 26.0 } else { 0.0 };
    let room = w - 2.0 * side;
    for row in &rows {
        let widths: Vec<f32> = row
            .iter()
            .map(|node| (width(&nodes[*node].label, font.size) + 22.0).clamp(54.0, room.min(220.0)))
            .collect();
        let mut start = 0;
        while start < row.len() {
            let mut end = start;
            let mut used = 0.0;
            while end < row.len() && (end == start || used + widths[end] + gap <= room) {
                used += widths[end] + if end > start { gap } else { 0.0 };
                end += 1;
            }
            let mut x = side + (room - used) / 2.0;
            for k in start..end {
                place[row[k]] = (x, y, widths[k]);
                x += widths[k] + gap;
            }
            y += box_h + if end < row.len() { 14.0 } else { level_gap };
            start = end;
        }
    }
    let height = y - level_gap + box_h * 0.0 + 6.0;
    // Edges under boxes.
    let mut labels: Vec<(f32, f32, &str)> = Vec::new();
    for (k, (from, to, label)) in links.iter().enumerate() {
        let (fx, fy, fw) = place[*from];
        let (tx, ty, tw) = place[*to];
        if from == to {
            let (x, y) = (fx + fw, fy + box_h / 2.0);
            c.stroke(
                &format!(
                    "M{x:.1} {:.1} C{:.1} {:.1} {:.1} {:.1} {x:.1} {:.1}",
                    y - 6.0,
                    x + 22.0,
                    y - 16.0,
                    x + 22.0,
                    y + 16.0,
                    y + 6.0
                ),
                DIM,
                1.3,
                true,
            );
            continue;
        }
        if back[k] || ty <= fy {
            // Up the side.
            let right = fx + fw / 2.0 > w / 2.0;
            let (sx, ex) = if right { (fx + fw, tx + tw) } else { (fx, tx) };
            let bow = if right { w - 4.0 } else { 4.0 };
            let (sy, ey) = (fy + box_h / 2.0, ty + box_h / 2.0);
            c.stroke(
                &format!("M{sx:.1} {sy:.1} C{bow:.1} {sy:.1} {bow:.1} {ey:.1} {ex:.1} {ey:.1}"),
                ACCENT,
                1.3,
                true,
            );
            if !label.is_empty() {
                labels.push((bow + if right { -4.0 } else { 4.0 }, (sy + ey) / 2.0, label));
            }
            continue;
        }
        let (sx, sy) = (fx + fw / 2.0, fy + box_h);
        let (ex, ey) = (tx + tw / 2.0, ty - 2.0);
        let mid = (sy + ey) / 2.0;
        c.stroke(
            &format!("M{sx:.1} {sy:.1} C{sx:.1} {mid:.1} {ex:.1} {mid:.1} {ex:.1} {ey:.1}"),
            DIM,
            1.3,
            true,
        );
        if !label.is_empty() {
            labels.push(((sx + ex) / 2.0, mid, label));
        }
    }
    for (node, (x, y, bw)) in place.iter().enumerate() {
        let colour = &nodes[node].colour;
        c.frame(
            *x,
            *y,
            *bw,
            box_h,
            7.0,
            &mix(PANEL, colour, 0.1),
            colour,
            1.3,
        );
        c.text(
            x + bw / 2.0,
            y + 20.5,
            font,
            INK,
            Anchor::Middle,
            &fit(&nodes[node].label, font.size, bw - 14.0),
        );
    }
    for (x, y, label) in labels {
        let label = fit(label, 11.0, 150.0);
        let lw = width(&label, 11.0) + 10.0;
        c.rect(x - lw / 2.0, y - 8.0, lw, 15.0, 4.0, PAPER);
        c.text(x, y + 3.5, Font::sans(11.0), DIM, Anchor::Middle, &label);
    }
    height
}

/// An outline with elbow connectors: deep trees stay legible on a phone.
fn tree(c: &mut Canvas, w: f32, roots: &[Branch]) -> f32 {
    let mut rows: Vec<(usize, &Branch, Vec<bool>)> = Vec::new();
    fn walk<'a>(
        branch: &'a Branch,
        depth: usize,
        trail: Vec<bool>,
        rows: &mut Vec<(usize, &'a Branch, Vec<bool>)>,
    ) {
        if rows.len() >= 160 {
            return;
        }
        rows.push((depth, branch, trail.clone()));
        for (i, child) in branch.children.iter().enumerate() {
            let mut next = trail.clone();
            next.push(i + 1 == branch.children.len());
            walk(child, depth + 1, next, rows);
        }
    }
    for root in roots {
        walk(root, 0, Vec::new(), &mut rows);
    }
    let row = 24.0;
    let indent = 20.0;
    for (i, (depth, branch, trail)) in rows.iter().enumerate() {
        let y = row * i as f32 + row / 2.0;
        // Verticals for ancestors that still have siblings below.
        for (level, last) in trail.iter().enumerate() {
            let x = indent * level as f32 + 6.0;
            if level + 1 == trail.len() {
                c.line(
                    x,
                    y - row / 2.0,
                    x,
                    if *last { y } else { y + row / 2.0 },
                    RULE,
                    1.2,
                );
                c.line(x, y, x + indent - 8.0, y, RULE, 1.2);
            } else if !last {
                c.line(x, y - row / 2.0, x, y + row / 2.0, RULE, 1.2);
            }
        }
        let x = indent * *depth as f32 + if *depth == 0 { 0.0 } else { 6.0 };
        let dot = if branch.children.is_empty() { 3.0 } else { 4.5 };
        c.circle(x + dot + 1.0, y, dot, &branch.colour, 1.0);
        let font = if branch.children.is_empty() {
            LABEL
        } else {
            Font::strong(LABEL.size)
        };
        let note_w = if branch.note.is_empty() {
            0.0
        } else {
            width(&branch.note, VALUE.size) + 12.0
        };
        c.text(
            x + 2.0 * dot + 7.0,
            y + 4.5,
            font,
            INK,
            Anchor::Start,
            &fit(&branch.label, font.size, w - x - 2.0 * dot - 10.0 - note_w),
        );
        if !branch.note.is_empty() {
            c.text(w, y + 4.5, VALUE, DIM, Anchor::End, &branch.note);
        }
    }
    row * rows.len() as f32
}

fn histogram(c: &mut Canvas, w: f32, h: f32, values: &[f64], bins: usize, unit: &str) -> f32 {
    let (lo, hi) = values
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(*v), hi.max(*v))
        });
    let bins = if bins > 0 {
        bins
    } else {
        ((values.len() as f64).sqrt().ceil() as usize).clamp(4, 30)
    };
    let span = if hi > lo { hi - lo } else { 1.0 };
    let mut counts = vec![0usize; bins];
    for v in values {
        let k = (((v - lo) / span) * bins as f64).floor() as usize;
        counts[k.min(bins - 1)] += 1;
    }
    let bottom = h - 4.0;
    let ys = Linear::nice(
        0.0,
        *counts.iter().max().unwrap_or(&1) as f64,
        bottom,
        8.0,
        4,
    );
    let left = value_axis(c, w, &ys, "");
    let xs = Linear::exact(lo, lo + span, left + 2.0, w - 2.0, 5);
    let bin_w = (w - left - 4.0) / bins as f32;
    for (k, n) in counts.iter().enumerate() {
        let top = ys.map(*n as f64);
        c.rect(
            left + 2.0 + bin_w * k as f32 + 0.75,
            top,
            bin_w - 1.5,
            bottom - top,
            1.5,
            INFO,
        );
    }
    for tick in &xs.ticks {
        c.text(
            xs.map(*tick),
            bottom + 16.0,
            AXIS,
            DIM,
            Anchor::Middle,
            &amount(*tick, unit),
        );
    }
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let mx = xs.map(mean);
    c.dashed(mx, 8.0, mx, bottom, ACCENT, 1.4, 4.0);
    c.text(
        mx + 4.0,
        18.0,
        VALUE,
        ACCENT,
        Anchor::Start,
        &format!("mean {}", amount(mean, unit)),
    );
    bottom + 24.0
}

fn radar(c: &mut Canvas, w: f32, axes: &[String], series: &[Series], max: Option<f64>) -> f32 {
    let n = axes.len().max(3);
    let top = match max {
        Some(max) if max > 0.0 => max,
        _ => {
            Linear::nice(
                0.0,
                series
                    .iter()
                    .flat_map(|s| s.values.iter().flatten())
                    .fold(0.0, |m, v| m.max(*v)),
                0.0,
                1.0,
                4,
            )
            .hi
        }
    };
    let label_room = axes
        .iter()
        .map(|a| width(a, LABEL.size))
        .fold(0.0, f32::max)
        .min(110.0);
    let r = (w / 2.0 - label_room - 12.0).clamp(60.0, 150.0);
    let (cx, cy) = (w / 2.0, r + 22.0);
    let at = |k: usize, t: f32| {
        let a = std::f32::consts::TAU * k as f32 / n as f32;
        (cx + r * t * a.sin(), cy - r * t * a.cos())
    };
    for ring in 1..=4 {
        let t = ring as f32 / 4.0;
        let mut pts: Vec<(f32, f32)> = (0..n).map(|k| at(k, t)).collect();
        pts.push(pts[0]);
        c.stroke(&polyline(&pts), RULE, 0.8, false);
        c.text(
            cx + 3.0,
            cy - r * t + 11.0,
            AXIS,
            DIM,
            Anchor::Start,
            &amount(top * f64::from(t), ""),
        );
    }
    for (k, axis) in axes.iter().enumerate() {
        let (x, y) = at(k, 1.0);
        c.line(cx, cy, x, y, RULE, 0.8);
        let (lx, ly) = at(k, 1.0 + 16.0 / r);
        let anchor = if (lx - cx).abs() < 4.0 {
            Anchor::Middle
        } else if lx > cx {
            Anchor::Start
        } else {
            Anchor::End
        };
        c.text(
            lx,
            ly + 4.0,
            LABEL,
            INK,
            anchor,
            &fit(axis, LABEL.size, label_room),
        );
    }
    for s in series {
        let mut pts: Vec<(f32, f32)> = (0..axes.len())
            .map(|k| at(k, (s.values[k].unwrap_or(0.0) / top).clamp(0.0, 1.2) as f32))
            .collect();
        if pts.is_empty() {
            continue;
        }
        pts.push(pts[0]);
        let mut d = polyline(&pts);
        d.push('Z');
        c.fill(&d, &s.colour, 0.14);
        c.stroke(&polyline(&pts), &s.colour, 2.0, false);
        for (x, y) in &pts[..pts.len() - 1] {
            c.circle(*x, *y, 3.0, &s.colour, 1.0);
        }
    }
    cy + r + 26.0
}

fn note(c: &mut Canvas, w: f32, text: &str, colour: &str) -> f32 {
    let callout = colour != INK;
    let x = if callout { 14.0 } else { 0.0 };
    let lines = wrap(text, 14.0, w - x);
    for (i, line) in lines.iter().enumerate() {
        c.text(
            x,
            16.0 + 21.0 * i as f32,
            Font::sans(14.0),
            INK,
            Anchor::Start,
            line,
        );
    }
    let h = 21.0 * lines.len() as f32 + 4.0;
    if callout {
        c.rect(0.0, 0.0, 3.5, h, 1.5, colour);
    }
    h
}
