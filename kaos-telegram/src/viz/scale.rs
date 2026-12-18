//! Scales: data to pixels. A linear axis with round ticks, and bands for
//! categories.

use crate::draw::ticks;

/// A continuous axis from `domain` to `range`, ticks at round numbers.
#[derive(Clone, Debug)]
pub(crate) struct Linear {
    pub lo: f64,
    pub hi: f64,
    from: f32,
    to: f32,
    pub ticks: Vec<f64>,
}

impl Linear {
    /// Round the data extent `[lo, hi]` out to ticks and map it onto
    /// `[from, to]` (either way round: y axes run upwards).
    pub fn nice(lo: f64, hi: f64, from: f32, to: f32, count: usize) -> Self {
        let (lo, hi) = if lo.is_finite() && hi.is_finite() {
            (lo.min(hi), lo.max(hi))
        } else {
            (0.0, 1.0)
        };
        let hi = if hi - lo < 1e-12 {
            lo + if lo == 0.0 { 1.0 } else { lo.abs() * 0.1 }
        } else {
            hi
        };
        let ticks = ticks(lo, hi, count);
        let (lo, hi) = (ticks[0], *ticks.last().unwrap());
        Self {
            lo,
            hi,
            from,
            to,
            ticks,
        }
    }

    /// The exact extent, no rounding; for axes that must not grow (dates).
    pub fn exact(lo: f64, hi: f64, from: f32, to: f32, count: usize) -> Self {
        let hi = if hi - lo < 1e-12 { lo + 1.0 } else { hi };
        let ticks = ticks(lo, hi, count)
            .into_iter()
            .filter(|t| *t >= lo - 1e-9 && *t <= hi + 1e-9)
            .collect();
        Self {
            lo,
            hi,
            from,
            to,
            ticks,
        }
    }

    pub fn map(&self, value: f64) -> f32 {
        let t = ((value - self.lo) / (self.hi - self.lo)) as f32;
        self.from + t * (self.to - self.from)
    }
}

/// Ticks on a time axis measured in days: whole minutes, hours, days, weeks
/// or months, about `count` of them, inside `[lo, hi]`.
pub(crate) fn time_ticks(lo: f64, hi: f64, count: usize) -> Vec<f64> {
    const MINUTE: f64 = 1.0 / 1440.0;
    const STEPS: [f64; 17] = [
        MINUTE,
        5.0 * MINUTE,
        10.0 * MINUTE,
        15.0 * MINUTE,
        30.0 * MINUTE,
        60.0 * MINUTE,
        120.0 * MINUTE,
        180.0 * MINUTE,
        360.0 * MINUTE,
        720.0 * MINUTE,
        1.0,
        2.0,
        7.0,
        14.0,
        30.0,
        91.0,
        365.0,
    ];
    let raw = (hi - lo).max(MINUTE) / count.max(1) as f64;
    let step = STEPS
        .iter()
        .copied()
        .find(|s| *s >= raw)
        .unwrap_or_else(|| (raw / 365.0).ceil() * 365.0);
    let mut tick = (lo / step - 1e-9).ceil() * step;
    let mut out = Vec::new();
    while tick <= hi + 1e-9 && out.len() < 24 {
        out.push(tick);
        tick += step;
    }
    out
}

/// `count` equal slots across `[from, to]`, each with `gap` (a share of the
/// slot) left empty around its band.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Band {
    from: f32,
    step: f32,
    gap: f32,
}

impl Band {
    pub fn new(count: usize, from: f32, to: f32, gap: f32) -> Self {
        Self {
            from,
            step: (to - from) / count.max(1) as f32,
            gap: gap.clamp(0.0, 0.9),
        }
    }
    pub fn step(&self) -> f32 {
        self.step
    }
    /// Width of the drawn band in a slot.
    pub fn width(&self) -> f32 {
        self.step * (1.0 - self.gap)
    }
    /// Where slot `index`'s band starts.
    pub fn start(&self, index: usize) -> f32 {
        self.from + self.step * index as f32 + self.step * self.gap / 2.0
    }
    pub fn middle(&self, index: usize) -> f32 {
        self.from + self.step * (index as f32 + 0.5)
    }
}

/// Every `n`th label, so labels of `widest` px never collide in `room` px.
pub(crate) fn label_stride(count: usize, widest: f32, room: f32) -> usize {
    if count == 0 || room <= 0.0 {
        return 1;
    }
    let fits = (room / (widest + 10.0)).floor().max(1.0) as usize;
    count.div_ceil(fits).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_rounds_out_and_maps_both_ways() {
        let y = Linear::nice(0.0, 87.0, 200.0, 0.0, 4);
        assert_eq!(y.lo, 0.0);
        assert!(y.hi >= 87.0);
        assert_eq!(y.map(y.lo), 200.0);
        assert_eq!(y.map(y.hi), 0.0);
        let flat = Linear::nice(5.0, 5.0, 0.0, 100.0, 4);
        assert!(flat.hi > flat.lo, "a flat series still has an axis");
    }

    #[test]
    fn bands_fill_the_range() {
        let band = Band::new(4, 0.0, 400.0, 0.2);
        assert_eq!(band.step(), 100.0);
        assert_eq!(band.start(0), 10.0);
        assert_eq!(band.middle(3), 350.0);
        assert_eq!(label_stride(30, 40.0, 300.0), 5);
        let hours = time_ticks(9.0 / 24.0, 12.0 / 24.0, 5);
        assert_eq!(
            hours
                .iter()
                .map(|t| (t * 1440.0).round() as i64)
                .collect::<Vec<_>>(),
            [540, 600, 660, 720]
        );
    }
}
