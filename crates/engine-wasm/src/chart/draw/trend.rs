//! Issue #948 — the curve of a trend line (`c:trendline`) by the formulas
//! Microsoft publishes for each kind ("Equations for calculating
//! trendlines"): least squares over the values, over their logarithms for
//! the exponential and the power curve. Pure arithmetic.

use engine::chart::{TrendKind, Trendline, format_number};

/// Stretches a curve is drawn in.
const STRETCHES: usize = 64;

/// A trend line worked out.
pub(super) struct Trend {
    /// The curve, in the values of the two axes.
    pub points: Vec<(f64, f64)>,
    /// Its equation and its R², as far as the line shows them.
    pub label: String,
}

/// What is fitted: `value` = Σ c_k t^k with t = (x - shift) / scale, x and
/// the value being logarithms where the kind asks for it.
struct Fit {
    log_x: bool,
    log_y: bool,
    shift: f64,
    scale: f64,
    c: Vec<f64>,
}

impl Fit {
    fn inner(&self, x: f64) -> f64 {
        let x = if self.log_x { x.ln() } else { x };
        let t = (x - self.shift) / self.scale;
        self.c.iter().rev().fold(0.0, |sum, c| sum * t + c)
    }

    fn at(&self, x: f64) -> f64 {
        let v = self.inner(x);
        if self.log_y { v.exp() } else { v }
    }

    /// The coefficients of x itself, the constant first.
    fn plain(&self) -> Vec<f64> {
        let mut out = vec![0.0; self.c.len()];
        /* (x - shift)^k / scale^k, term by term. */
        let mut power = vec![1.0];
        for c in &self.c {
            for (o, p) in out.iter_mut().zip(&power) {
                *o += c * p;
            }
            let mut next = vec![0.0; power.len() + 1];
            for (i, p) in power.iter().enumerate() {
                next[i] -= p * self.shift / self.scale;
                next[i + 1] += p / self.scale;
            }
            power = next;
        }
        /* What the rounding of all this leaves over is no term: at six powers
        some ten-billionths of the greatest one. */
        let noise = if out.len() > 2 { 1e-9 } else { 1e-14 };
        let reach = self.shift.abs() + self.scale;
        let mut sizes = Vec::with_capacity(out.len());
        for (k, c) in out.iter().enumerate() {
            sizes.push((c * reach.powi(k as i32)).abs());
        }
        let most = sizes.iter().copied().fold(0.0, f64::max);
        for (c, size) in out.iter_mut().zip(sizes) {
            if size < most * noise {
                *c = 0.0;
            }
        }
        out
    }
}

/// The trend line `t` through `data` (x, value); `None` where the values
/// allow none.
pub(super) fn trend(t: &Trendline, data: &[(f64, f64)]) -> Option<Trend> {
    if let TrendKind::MovingAverage(n) = t.kind {
        let n = usize::from(n).max(1);
        let mean = |w: &[(f64, f64)]| {
            let sum: f64 = w.iter().map(|p| p.1).sum();
            (w[n - 1].0, sum / n as f64)
        };
        let points: Vec<(f64, f64)> = data.windows(n).map(mean).collect();
        return (points.len() > 1).then(|| Trend {
            points,
            label: String::new(),
        });
    }
    let fit = fit(t, data)?;
    let lo = data.iter().map(|p| p.0).fold(f64::INFINITY, f64::min) - t.backward;
    let hi = data.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max) + t.forward;
    let points: Vec<(f64, f64)> = (0..=STRETCHES)
        .map(|i| lo + (hi - lo) * i as f64 / STRETCHES as f64)
        .map(|x| (x, fit.at(x)))
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .collect();
    let mut said = Vec::new();
    if t.shows_equation {
        said.push(equation(t, &fit));
    }
    if t.shows_r_squared {
        let r = r_squared(t, &fit, data);
        let own = t.format.as_deref().filter(|f| !is_general(f));
        said.push(format!(
            "R\u{b2} = {}",
            format_number(own.unwrap_or("0.0###"), r)
        ));
    }
    (points.len() > 1).then(|| Trend {
        points,
        label: said.join("\u{2028}"),
    })
}

/// The logarithms a kind works in, of x and of the values.
fn logs(kind: TrendKind) -> (bool, bool) {
    match kind {
        TrendKind::Exponential => (false, true),
        TrendKind::Logarithmic => (true, false),
        TrendKind::Power => (true, true),
        _ => (false, false),
    }
}

fn is_general(format: &str) -> bool {
    format.eq_ignore_ascii_case("general")
}

/// `data` as the kind's straight line or polynomial sees it.
fn seen(kind: TrendKind, data: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let (log_x, log_y) = logs(kind);
    let log = |on: bool, v: f64| if on { v.ln() } else { v };
    data.iter()
        .map(|(x, y)| (log(log_x, *x), log(log_y, *y)))
        .collect()
}

fn fit(t: &Trendline, data: &[(f64, f64)]) -> Option<Fit> {
    let order = match t.kind {
        TrendKind::Polynomial(n) => usize::from(n),
        _ => 1,
    };
    let (log_x, log_y) = logs(t.kind);
    let seen = seen(t.kind, data);
    /* A logarithm of nothing or less: Word offers no such line. */
    if seen.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
        return None;
    }
    /* A given intercept is the value at x = 0; a power curve has none. */
    let fixed = t
        .intercept
        .filter(|_| !log_x)
        .map(|v| if log_y { v.ln() } else { v })
        .filter(|v| v.is_finite());
    if seen.len() < order + usize::from(fixed.is_none()) {
        return None;
    }
    /* x between -1 and 1 keeps the sums of its powers comparable. */
    let lo = seen.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let hi = seen.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    let shift = if fixed.is_some() {
        0.0
    } else {
        (lo + hi) / 2.0
    };
    let scale = (hi - shift).abs().max((lo - shift).abs());
    let apart = scale > 0.0 && scale.is_finite();
    if !apart {
        return None;
    }
    let first = usize::from(fixed.is_some());
    let rows: Vec<(Vec<f64>, f64)> = seen
        .iter()
        .map(|(x, y)| {
            let t = (x - shift) / scale;
            let powers = (first..=order).map(|k| t.powi(k as i32)).collect();
            (powers, y - fixed.unwrap_or(0.0))
        })
        .collect();
    let mut c = least_squares(&rows, order + 1 - first)?;
    if let Some(v) = fixed {
        c.insert(0, v);
    }
    Some(Fit {
        log_x,
        log_y,
        shift,
        scale,
        c,
    })
}

/// The `n` factors c with the least sum of (y - Σ c_k f_k)² over `rows`
/// (f, y): the normal equations, solved by elimination.
fn least_squares(rows: &[(Vec<f64>, f64)], n: usize) -> Option<Vec<f64>> {
    let mut m = vec![vec![0.0f64; n + 1]; n];
    for (f, y) in rows {
        for (row, a) in m.iter_mut().zip(f) {
            for (sum, b) in row.iter_mut().zip(f.iter().chain(std::iter::once(y))) {
                *sum += a * b;
            }
        }
    }
    for i in 0..n {
        let largest = (i..n).max_by(|a, b| m[*a][i].abs().total_cmp(&m[*b][i].abs()))?;
        m.swap(i, largest);
        let pivot = m[i].clone();
        let solvable = pivot[i].abs() > 1e-12;
        if !solvable {
            return None;
        }
        for (k, row) in m.iter_mut().enumerate() {
            if k != i {
                let by = row[i] / pivot[i];
                for (v, p) in row.iter_mut().zip(&pivot) {
                    *v -= by * p;
                }
            }
        }
    }
    let c: Vec<f64> = (0..n).map(|i| m[i][n] / m[i][i]).collect();
    c.iter().all(|v| v.is_finite()).then_some(c)
}

fn r_squared(t: &Trendline, fit: &Fit, data: &[(f64, f64)]) -> f64 {
    let seen = seen(t.kind, data);
    let mean = seen.iter().map(|p| p.1).sum::<f64>() / seen.len() as f64;
    /* Through a given point: measured from there. */
    let from = match t.intercept.filter(|_| !fit.log_x) {
        Some(_) => fit.c[0],
        None => mean,
    };
    let left: f64 = seen
        .iter()
        .zip(data)
        .map(|((_, y), (x, _))| (y - fit.inner(*x)).powi(2))
        .sum();
    let all: f64 = seen.iter().map(|(_, y)| (y - from).powi(2)).sum();
    if all > 0.0 { 1.0 - left / all } else { 1.0 }
}

/// A factor as Word writes it: five digits, four of them behind the point
/// at most.
fn factor(t: &Trendline, v: f64) -> String {
    if let Some(f) = t.format.as_deref().filter(|f| !is_general(f)) {
        return format_number(f, v);
    }
    let size = v.abs();
    if size > 0.0 && size < 0.0001 {
        return format_number("0E+00", v);
    }
    let digits = if size >= 1.0 {
        (4.0 - size.log10().floor()).clamp(0.0, 4.0)
    } else {
        4.0
    };
    let by = 10f64.powi(digits as i32);
    format_number("General", (v * by).round() / by)
}

fn equation(t: &Trendline, fit: &Fit) -> String {
    let c = fit.plain();
    let at = |k: usize| c.get(k).copied().unwrap_or(0.0);
    let text = |v: f64| factor(t, v);
    match t.kind {
        TrendKind::Exponential => format!("y = {}e^({}x)", text(at(0).exp()), text(at(1))),
        TrendKind::Power => format!("y = {}x^{}", text(at(0).exp()), text(at(1))),
        _ => {
            let x = if fit.log_x { "ln(x)" } else { "x" };
            let mut out = String::from("y =");
            for k in (0..c.len()).rev() {
                let size = text(at(k).abs());
                if size.trim_matches(|c| c == '0' || c == '.').is_empty() {
                    continue;
                }
                let first = out.ends_with('=');
                out.push_str(match (first, at(k) < 0.0) {
                    (true, false) => " ",
                    (true, true) => " -",
                    (false, false) => " + ",
                    (false, true) => " - ",
                });
                if k == 0 || size != "1" {
                    out.push_str(&size);
                }
                if k > 0 {
                    out.push_str(x);
                    let powers = [
                        "", "", "\u{b2}", "\u{b3}", "\u{2074}", "\u{2075}", "\u{2076}",
                    ];
                    out.push_str(powers.get(k).copied().unwrap_or(""));
                }
            }
            if out.ends_with('=') {
                out.push_str(" 0");
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(kind: TrendKind) -> Trendline {
        Trendline {
            kind,
            shows_equation: true,
            shows_r_squared: true,
            ..Trendline::default()
        }
    }

    fn data(f: impl Fn(f64) -> f64, n: usize) -> Vec<(f64, f64)> {
        (1..=n).map(|i| (i as f64, f(i as f64))).collect()
    }

    fn label(kind: TrendKind, f: impl Fn(f64) -> f64) -> String {
        trend(&line(kind), &data(f, 9)).expect("a line").label
    }

    #[test]
    fn every_kind_finds_the_curve_its_values_lie_on() {
        let is = |kind, f: fn(f64) -> f64, equation: &str| {
            assert_eq!(label(kind, f), format!("{equation}\u{2028}R\u{b2} = 1.0"));
            let t = trend(&line(kind), &data(f, 9)).unwrap();
            for (x, y) in t.points {
                assert!(
                    (y - f(x)).abs() <= 1e-6 * (1.0 + y.abs()),
                    "{equation} at {x}"
                );
            }
        };
        is(TrendKind::Linear, |x| 2.5 * x - 1.0, "y = 2.5x - 1");
        is(TrendKind::Linear, |x| 3.0 - x, "y = -x + 3");
        is(TrendKind::Linear, |_| 4.0, "y = 4");
        is(
            TrendKind::Exponential,
            |x| 2.0 * (0.3 * x).exp(),
            "y = 2e^(0.3x)",
        );
        is(
            TrendKind::Logarithmic,
            |x| 1.5 * x.ln() + 2.0,
            "y = 1.5ln(x) + 2",
        );
        is(TrendKind::Power, |x| 3.0 * x.powf(1.5), "y = 3x^1.5");
        is(
            TrendKind::Polynomial(3),
            |x| x * x * x - 2.0 * x * x + 5.0,
            "y = x\u{b3} - 2x\u{b2} + 5",
        );
        is(TrendKind::Polynomial(6), |x| x * x, "y = x\u{b2}");
    }

    #[test]
    fn values_beside_the_line_are_measured() {
        /* Excel's LINEST and RSQ over 4.3, 2.5, 3.5, 4.5. */
        let all = [(1.0, 4.3), (2.0, 2.5), (3.0, 3.5), (4.0, 4.5)];
        let t = trend(&line(TrendKind::Linear), &all).unwrap();
        assert_eq!(t.label, "y = 0.16x + 3.3\u{2028}R\u{b2} = 0.0516");
        /* Through a given point. */
        let zero = Trendline {
            intercept: Some(0.0),
            ..line(TrendKind::Linear)
        };
        let t = trend(&zero, &all).unwrap();
        assert!(t.label.starts_with("y = 1.26x\u{2028}"), "{}", t.label);
        /* Further than the values reach. */
        let far = Trendline {
            forward: 2.0,
            backward: 0.5,
            ..line(TrendKind::Linear)
        };
        let t = trend(&far, &all).unwrap();
        assert_eq!((t.points[0].0, t.points.last().unwrap().0), (0.5, 6.0));
    }

    #[test]
    fn an_average_moves_along() {
        let t = trend(&line(TrendKind::MovingAverage(3)), &data(|x| x * x, 5)).unwrap();
        let means = [(3.0, 14.0 / 3.0), (4.0, 29.0 / 3.0), (5.0, 50.0 / 3.0)];
        assert_eq!(t.points, means);
        assert!(t.label.is_empty());
    }

    #[test]
    fn what_has_no_curve_has_none() {
        let none = |kind, d: &[(f64, f64)]| assert!(trend(&line(kind), d).is_none(), "{kind:?}");
        none(TrendKind::Linear, &[]);
        none(TrendKind::Linear, &[(1.0, 2.0)]);
        none(TrendKind::Linear, &[(1.0, 2.0), (1.0, 3.0)]);
        none(
            TrendKind::Exponential,
            &[(1.0, 2.0), (2.0, -3.0), (3.0, 1.0)],
        );
        none(TrendKind::Power, &[(0.0, 2.0), (2.0, 3.0), (3.0, 1.0)]);
        none(TrendKind::Polynomial(6), &data(|x| x, 6));
        none(TrendKind::MovingAverage(6), &data(|x| x, 6));
        for v in [f64::MAX, f64::MIN, 1e-300] {
            for kind in [
                TrendKind::Linear,
                TrendKind::Polynomial(6),
                TrendKind::Power,
            ] {
                if let Some(t) = trend(&line(kind), &data(|x| v / x, 9)) {
                    assert!(t.points.iter().all(|(x, y)| x.is_finite() && y.is_finite()));
                }
            }
        }
    }
}
