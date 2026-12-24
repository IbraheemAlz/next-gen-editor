//! Issue #859 — the value axis of a chart: its limits, its tick step and
//! which category labels fit. Pure arithmetic.

/// Ticks one axis paints at most (a hostile `c:majorUnit` asks for more).
const MAX_TICKS: usize = 200;

/// The limits of a value axis and the distance between its ticks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Scale {
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

/// What the file fixes (`c:min`, `c:max`, `c:majorUnit`).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Fixed {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
}

impl Scale {
    /// Where `v` lies on the axis, 0 at its minimum and 1 at its maximum.
    pub fn at(&self, v: f64) -> f32 {
        ((v - self.min) / (self.max - self.min)).clamp(0.0, 1.0) as f32
    }

    pub fn ticks(&self) -> Vec<f64> {
        let n = ((self.max - self.min) / self.step + 1e-6).floor() as usize;
        (0..=n.min(MAX_TICKS))
            .map(|i| {
                let v = self.min + i as f64 * self.step;
                if v.abs() < self.step * 1e-9 { 0.0 } else { v }
            })
            .collect()
    }
}

/// The smallest 1 / 2 / 5 x 10^n step that covers `lo ..= hi` in at most
/// `most` intervals between multiples of itself.
fn nice_step(lo: f64, hi: f64, most: usize) -> f64 {
    let most = most.max(1) as f64;
    let mut power = 10f64.powf(((hi - lo) / most).log10().floor());
    for _ in 0..4 {
        for m in [1.0, 2.0, 5.0] {
            let step = m * power;
            if (hi / step - 1e-9).ceil() - (lo / step + 1e-9).floor() <= most {
                return step;
            }
        }
        power *= 10.0;
    }
    power
}

/// The scale of an axis over values `data` (lowest, highest) with room for
/// `most` intervals. Microsoft documents the automatic limits ("How chart
/// axis limits are determined"): 5 % of the values' range is left free, the
/// axis starts at zero unless the values lie within a sixth of their
/// largest, and both ends are multiples of the step.
pub(super) fn value_scale(data: Option<(f64, f64)>, fixed: Fixed, most: usize) -> Scale {
    /* Room for the arithmetic below: no overflow at the ends of `f64`. */
    const LARGEST: f64 = 1e300;
    let (lo, hi) = data.unwrap_or((0.0, 1.0));
    let (lo, hi) = (lo.clamp(-LARGEST, LARGEST), hi.clamp(-LARGEST, LARGEST));
    let range = hi - lo;
    let (mut min, mut max) = if lo >= 0.0 {
        let from_zero = range <= 0.0 || range > hi / 6.0;
        let min = if from_zero {
            0.0
        } else {
            (lo - range / 2.0).max(0.0)
        };
        (min, hi + 0.05 * if from_zero { hi } else { range })
    } else if hi <= 0.0 {
        let from_zero = range <= 0.0 || range > -lo / 6.0;
        let max = if from_zero {
            0.0
        } else {
            (hi + range / 2.0).min(0.0)
        };
        (lo - 0.05 * if from_zero { -lo } else { range }, max)
    } else {
        (lo - 0.05 * range, hi + 0.05 * range)
    };
    if let Some(m) = fixed.min {
        min = m;
    }
    if let Some(m) = fixed.max {
        max = m;
    }
    if !(max - min).is_finite() || max - min <= min.abs().max(max.abs()) * 1e-12 {
        max = min + min.abs().max(1.0);
    }
    let step = fixed
        .step
        .filter(|s| *s > 0.0 && (max - min) / s <= MAX_TICKS as f64)
        .unwrap_or_else(|| nice_step(min, max, most));
    if fixed.min.is_none() {
        min = (min / step + 1e-9).floor() * step;
    }
    if fixed.max.is_none() {
        max = (max / step - 1e-9).ceil() * step;
    }
    if max <= min {
        max = min + step;
    }
    Scale { min, max, step }
}

/// Every how many categories a label is shown so that neighbours, `widest`
/// wide and `gap` apart, never touch on a pitch of `pitch`.
pub(super) fn label_step(widest: f32, gap: f32, pitch: f32, asked: Option<u32>) -> usize {
    if let Some(n) = asked {
        return n.max(1) as usize;
    }
    if !(pitch > 0.0 && widest.is_finite()) {
        return 1;
    }
    ((widest + gap) / pitch).ceil().clamp(1.0, 1e6) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auto(lo: f64, hi: f64, most: usize) -> (f64, f64, f64) {
        let s = value_scale(Some((lo, hi)), Fixed::default(), most);
        (s.min, s.max, s.step)
    }

    #[test]
    fn automatic_limits_are_words() {
        /* The four charts of the Word reference. */
        assert_eq!(auto(1.8, 4.5, 6), (0.0, 5.0, 1.0));
        assert_eq!(auto(0.0, 7.3, 10), (0.0, 8.0, 1.0));
        /* Word's own sample data: 5 is no top of an axis. */
        assert_eq!(auto(1.8, 5.0, 7), (0.0, 6.0, 1.0));
        assert_eq!(auto(0.0, 100.0, 7), (0.0, 120.0, 20.0));
        assert_eq!(auto(3.0, 950.0, 6), (0.0, 1000.0, 200.0));
        /* Close together: the axis leaves zero. */
        assert_eq!(auto(95.0, 100.0, 10), (92.0, 101.0, 1.0));
        assert_eq!(auto(-4.0, 6.0, 8), (-6.0, 8.0, 2.0));
        assert_eq!(auto(-7.0, -1.0, 8), (-8.0, 0.0, 1.0));
        assert_eq!(auto(0.0, 0.0, 5), (0.0, 1.0, 0.2));
        assert_eq!(auto(7.0, 7.0, 8), (0.0, 8.0, 1.0));
    }

    #[test]
    fn the_files_limits_win() {
        let fixed = |min, max, step| Fixed { min, max, step };
        let s = value_scale(Some((1.0, 9.0)), fixed(Some(0.5), Some(10.0), Some(2.0)), 6);
        assert_eq!((s.min, s.max, s.step), (0.5, 10.0, 2.0));
        assert_eq!(s.ticks(), [0.5, 2.5, 4.5, 6.5, 8.5]);
        /* A step that would paint millions of ticks is no step. */
        let s = value_scale(Some((0.0, 9.0)), fixed(None, None, Some(1e-9)), 6);
        assert!(s.ticks().len() <= 10, "{s:?}");
        /* Limits the wrong way round still give an axis. */
        let s = value_scale(Some((0.0, 9.0)), fixed(Some(5.0), Some(2.0), None), 6);
        assert!(s.max > s.min && s.step > 0.0);
        for v in [f64::MAX, f64::MIN, 1e-300] {
            let s = value_scale(Some((v.min(0.0), v.max(0.0))), Fixed::default(), 6);
            assert!(s.ticks().len() <= MAX_TICKS + 1);
            assert!((0.0..=1.0).contains(&s.at(v)));
        }
    }

    #[test]
    fn ticks_are_exact_multiples() {
        let s = value_scale(Some((-0.25, 0.55)), Fixed::default(), 10);
        assert_eq!(s.step, 0.1);
        assert!(s.ticks().contains(&0.0), "{:?}", s.ticks());
    }

    #[test]
    fn labels_that_do_not_fit_are_skipped() {
        assert_eq!(label_step(20.0, 4.0, 40.0, None), 1);
        assert_eq!(label_step(38.0, 4.0, 40.0, None), 2);
        assert_eq!(label_step(100.0, 4.0, 10.0, None), 11);
        assert_eq!(label_step(100.0, 4.0, 10.0, Some(3)), 3);
        assert_eq!(label_step(10.0, 4.0, 0.0, None), 1);
    }
}
