//! Issue #856 — the geometry of DrawingML shapes: the guide formulas of
//! ECMA-376 part 1, 20.1.9.11, the paths they place, and the 187 preset
//! shapes as data (`preset_shapes.txt`, which also documents the notation).
//!
//! One notation serves both kinds of [`ShapeGeometry`]: a preset is looked up
//! in the table and takes the document's adjust values, a custom geometry
//! (`<a:custGeom>`, a VML path) was written in the notation by the reader.
//! [`outline`] evaluates either for a box of a given size.
//!
//! **Work is linear in the definition.** A guide is evaluated once, in
//! order, and refers only to what stands before it (anything else counts as
//! zero, as an unknown word does); a path keeps to
//! [`crate::vector::MAX_PATH_SEGMENTS`].

use crate::vector::{Transform, VectorPath};
use engine::drawing::ShapeGeometry;
use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::OnceLock;

/// A full turn: angles are 60 000ths of a degree.
const FULL_TURN: f64 = 21_600_000.0;

/// What a path does to the shape's fill (`ST_PathFillMode`): the lit and the
/// shaded sides of a cube, a can's lid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PathFill {
    None,
    #[default]
    Normal,
    Lighten,
    LightenLess,
    Darken,
    DarkenLess,
}

/// One path of an outline, in px from the top-left corner of the box.
#[derive(Debug, Clone, PartialEq)]
pub struct OutlinePath {
    pub path: VectorPath,
    pub fill: PathFill,
    /// `false` for a face that only carries the fill.
    pub stroke: bool,
}

impl OutlinePath {
    /// Whether there is anything to fill, to cut a picture to or to throw a
    /// shadow: one line from here to there has no inside, whatever the style
    /// fills shapes with.
    pub fn has_inside(&self) -> bool {
        self.fill != PathFill::None && self.path.segs().len() > 2
    }
}

/// A shape's outline at one size.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Outline {
    /// In paint order.
    pub paths: Vec<OutlinePath>,
    /// `[x0, y0, x1, y1]`: the rectangle the shape's text stands in, px.
    pub text: [f32; 4],
}

/// The outline of `geometry` for a box of `width` x `height` EMU, `px` layout
/// px to the EMU. A preset the table does not know is its bounding
/// rectangle.
pub fn outline(geometry: &ShapeGeometry, width: f64, height: f64, px: f64) -> Outline {
    match geometry {
        ShapeGeometry::Preset { name, adjust } => {
            let def = preset(name).or_else(|| preset("rect"));
            def.map_or_else(Outline::default, |d| d.evaluate(adjust, width, height, px))
        }
        ShapeGeometry::Custom(text) => Definition::parse(text).evaluate(&[], width, height, px),
    }
}

/// The preset `name`, parsed on first use.
fn preset(name: &str) -> Option<&'static Definition> {
    type Entry = (&'static str, OnceLock<Definition>);
    static TABLE: OnceLock<HashMap<&'static str, Entry>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        include_str!("preset_shapes.txt")
            .split("\n# ")
            .skip(1)
            .filter_map(|block| block.split_once('\n'))
            .map(|(name, body)| (name, (body, OnceLock::new())))
            .collect()
    });
    let (body, parsed) = table.get(name)?;
    Some(parsed.get_or_init(|| Definition::parse(body)))
}

/// A value a formula or a path refers to.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Operand {
    Number(f64),
    /// An adjust value or a guide, by its place in the evaluation.
    Slot(usize),
    /// A measure of the box over a divisor (`wd2`, `ssd8`).
    Measure(Measure, f64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Measure {
    Width,
    Height,
    Shorter,
    Longer,
}

/// The names every shape can use (20.1.10.55 lists them in `presetShape...`'s
/// guides): the box's edges, centre and sides, fractions of them, fractions
/// of a turn.
fn builtin(name: &str) -> Option<Operand> {
    let measure = |m, by| Some(Operand::Measure(m, by));
    match name {
        "l" | "t" => return Some(Operand::Number(0.0)),
        "r" | "w" => return measure(Measure::Width, 1.0),
        "b" | "h" => return measure(Measure::Height, 1.0),
        "hc" => return measure(Measure::Width, 2.0),
        "vc" => return measure(Measure::Height, 2.0),
        "ss" => return measure(Measure::Shorter, 1.0),
        "ls" => return measure(Measure::Longer, 1.0),
        _ => {}
    }
    let (of, by) = name.rsplit_once('d')?;
    let by = f64::from(by.parse::<u16>().ok().filter(|n| *n > 0)?);
    match of {
        "w" => measure(Measure::Width, by),
        "h" => measure(Measure::Height, by),
        "ss" => measure(Measure::Shorter, by),
        _ => {
            /* `cd4` a quarter turn, `3cd4` three of them. */
            let times = of.strip_suffix('c')?;
            let times = match times {
                "" => 1,
                n => n.parse::<u16>().ok()?,
            };
            Some(Operand::Number(FULL_TURN * f64::from(times) / by))
        }
    }
}

/// The operators of 20.1.9.11.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    MulDiv,
    AddSub,
    AddDiv,
    If,
    Abs,
    ArcTan,
    CosArcTan,
    Cos,
    Max,
    Min,
    Modulus,
    Pin,
    SinArcTan,
    Sin,
    Sqrt,
    Tan,
    Value,
}

impl Op {
    fn parse(token: &str) -> Option<Op> {
        Some(match token {
            "*/" => Op::MulDiv,
            "+-" => Op::AddSub,
            "+/" => Op::AddDiv,
            "?:" => Op::If,
            "abs" => Op::Abs,
            "at2" => Op::ArcTan,
            "cat2" => Op::CosArcTan,
            "cos" => Op::Cos,
            "max" => Op::Max,
            "min" => Op::Min,
            "mod" => Op::Modulus,
            "pin" => Op::Pin,
            "sat2" => Op::SinArcTan,
            "sin" => Op::Sin,
            "sqrt" => Op::Sqrt,
            "tan" => Op::Tan,
            "val" => Op::Value,
            _ => return None,
        })
    }

    /// The formula's value; a division by zero is zero.
    fn apply(self, [x, y, z]: [f64; 3]) -> f64 {
        let over = |n: f64, d: f64| if d == 0.0 { 0.0 } else { n / d };
        let v = match self {
            Op::MulDiv => over(x * y, z),
            Op::AddSub => x + y - z,
            Op::AddDiv => over(x + y, z),
            Op::If => {
                if x > 0.0 {
                    y
                } else {
                    z
                }
            }
            Op::Abs => x.abs(),
            Op::ArcTan => y.atan2(x) * FULL_TURN / (2.0 * PI),
            Op::CosArcTan => x * z.atan2(y).cos(),
            Op::Cos => x * radians(y).cos(),
            Op::Max => x.max(y),
            Op::Min => x.min(y),
            Op::Modulus => (x * x + y * y + z * z).sqrt(),
            /* Not `clamp`: the bounds may stand the wrong way round. */
            Op::Pin => {
                if y < x {
                    x
                } else if y > z {
                    z
                } else {
                    y
                }
            }
            Op::SinArcTan => x * z.atan2(y).sin(),
            Op::Sin => x * radians(y).sin(),
            Op::Sqrt => x.max(0.0).sqrt(),
            Op::Tan => x * radians(y).tan(),
            Op::Value => x,
        };
        if v.is_finite() { v } else { 0.0 }
    }
}

fn radians(angle: f64) -> f64 {
    angle * 2.0 * PI / FULL_TURN
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Command {
    MoveTo([Operand; 2]),
    LineTo([Operand; 2]),
    /// Radii, start angle, sweep.
    ArcTo([Operand; 4]),
    QuadTo([Operand; 4]),
    CubicTo([Operand; 6]),
    Close,
}

#[derive(Debug, Clone, Default)]
struct PathDef {
    /// The size of the path's own space; `None` = the box in EMU.
    width: Option<f64>,
    height: Option<f64>,
    fill: PathFill,
    unstroked: bool,
    commands: Vec<Command>,
}

/// A shape as written: see `preset_shapes.txt` for the notation.
#[derive(Debug, Default)]
struct Definition {
    /// The adjust values with their defaults: slots `0..adjust.len()`.
    adjust: Vec<(String, f64)>,
    /// The guides fill the slots after them.
    guides: Vec<(Op, [Operand; 3])>,
    text: Option<[Operand; 4]>,
    paths: Vec<PathDef>,
}

impl Definition {
    fn parse(text: &str) -> Definition {
        let mut def = Definition::default();
        /* The adjust values stand first, so a slot is final when a guide is
        read; a name defined again means its newest value from there on. */
        let mut names: HashMap<&str, usize> = HashMap::new();
        for line in text.lines() {
            let mut words = line.split_ascii_whitespace();
            let Some(kind) = words.next() else { continue };
            let operand = |word: &str| -> Operand {
                if let Ok(n) = word.parse::<f64>() {
                    return Operand::Number(if n.is_finite() { n } else { 0.0 });
                }
                match names.get(word) {
                    Some(slot) => Operand::Slot(*slot),
                    None => builtin(word).unwrap_or(Operand::Number(0.0)),
                }
            };
            match kind {
                "a" if def.guides.is_empty() => {
                    let (Some(name), Some(value)) = (words.next(), words.next()) else {
                        continue;
                    };
                    let value = value.parse().ok().filter(|v: &f64| v.is_finite());
                    def.adjust.push((name.to_string(), value.unwrap_or(0.0)));
                    names.insert(name, def.adjust.len() - 1);
                }
                "g" => {
                    let (Some(name), Some(op)) = (words.next(), words.next()) else {
                        continue;
                    };
                    let args = take(&mut words, &operand);
                    def.guides.push((Op::parse(op).unwrap_or(Op::Value), args));
                    names.insert(name, def.adjust.len() + def.guides.len() - 1);
                }
                "r" => def.text = Some(take(&mut words, &operand)),
                "p" => def.paths.push(path_def(words)),
                _ => {
                    let Some(path) = def.paths.last_mut() else {
                        continue;
                    };
                    path.commands.push(match kind {
                        "M" => Command::MoveTo(take(&mut words, &operand)),
                        "L" => Command::LineTo(take(&mut words, &operand)),
                        "A" => Command::ArcTo(take(&mut words, &operand)),
                        "Q" => Command::QuadTo(take(&mut words, &operand)),
                        "C" => Command::CubicTo(take(&mut words, &operand)),
                        "Z" => Command::Close,
                        _ => continue,
                    });
                }
            }
        }
        def
    }

    fn evaluate(&self, adjust: &[(String, i64)], width: f64, height: f64, px: f64) -> Outline {
        let (w, h) = (width.max(0.0), height.max(0.0));
        let mut slots: Vec<f64> = Vec::with_capacity(self.adjust.len() + self.guides.len());
        for (name, default) in &self.adjust {
            let set = adjust.iter().rev().find(|(n, _)| n == name);
            slots.push(set.map_or(*default, |(_, v)| *v as f64));
        }
        let value = |slots: &[f64], o: Operand| match o {
            Operand::Number(n) => n,
            Operand::Slot(i) => slots.get(i).copied().unwrap_or(0.0),
            Operand::Measure(m, by) => {
                (match m {
                    Measure::Width => w,
                    Measure::Height => h,
                    Measure::Shorter => w.min(h),
                    Measure::Longer => w.max(h),
                }) / by
            }
        };
        for (op, args) in &self.guides {
            let v = op.apply(args.map(|a| value(&slots, a)));
            slots.push(v);
        }
        let v = |o: Operand| value(&slots, o) as f32;
        let text = match self.text {
            Some([l, t, r, b]) => [v(l), v(t), v(r), v(b)],
            None => [0.0, 0.0, w as f32, h as f32],
        };
        Outline {
            paths: self
                .paths
                .iter()
                .map(|p| OutlinePath {
                    path: p.build(&v).transformed(Transform::scale(
                        (px * p.width.map_or(1.0, |own| w / own)) as f32,
                        (px * p.height.map_or(1.0, |own| h / own)) as f32,
                    )),
                    fill: p.fill,
                    stroke: !p.unstroked,
                })
                .collect(),
            text: text.map(|e| (f64::from(e) * px) as f32),
        }
    }
}

/// The next `N` operands; what a cut line leaves out is zero.
fn take<'a, const N: usize>(
    words: &mut impl Iterator<Item = &'a str>,
    operand: &impl Fn(&str) -> Operand,
) -> [Operand; N] {
    std::array::from_fn(|_| words.next().map_or(Operand::Number(0.0), operand))
}

fn path_def<'a>(attributes: impl Iterator<Item = &'a str>) -> PathDef {
    let mut p = PathDef::default();
    /* A size of zero is "none given" (`w` and `h` default to it). */
    let size = |v: &str| v.parse().ok().filter(|v: &f64| v.is_finite() && *v > 0.0);
    for (key, value) in attributes.filter_map(|a| a.split_once('=')) {
        match key {
            "w" => p.width = size(value),
            "h" => p.height = size(value),
            "stroke" => p.unstroked = matches!(value, "false" | "0"),
            "fill" => {
                p.fill = match value {
                    "none" => PathFill::None,
                    "lighten" => PathFill::Lighten,
                    "lightenLess" => PathFill::LightenLess,
                    "darken" => PathFill::Darken,
                    "darkenLess" => PathFill::DarkenLess,
                    _ => PathFill::Normal,
                }
            }
            _ => {}
        }
    }
    p
}

impl PathDef {
    /// The path in its own space.
    fn build(&self, v: &impl Fn(Operand) -> f32) -> VectorPath {
        let mut path = VectorPath::new();
        for c in &self.commands {
            match *c {
                Command::MoveTo([x, y]) => path.move_to(v(x), v(y)),
                Command::LineTo([x, y]) => path.line_to(v(x), v(y)),
                Command::ArcTo([rx, ry, start, sweep]) => path.arc_to(
                    v(rx),
                    v(ry),
                    radians(f64::from(v(start))) as f32,
                    radians(f64::from(v(sweep))) as f32,
                ),
                Command::QuadTo([ax, ay, x, y]) => path.quad_to(v(ax), v(ay), v(x), v(y)),
                Command::CubicTo([ax, ay, bx, by, x, y]) => {
                    path.cubic_to(v(ax), v(ay), v(bx), v(by), v(x), v(y))
                }
                Command::Close => path.close(),
            };
        }
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vector::PathSeg;

    fn op(name: &str, x: f64, y: f64, z: f64) -> f64 {
        Op::parse(name).expect("operator").apply([x, y, z])
    }

    /// Every operator of 20.1.9.11, on numbers worked out by hand.
    #[test]
    fn the_guide_formulas_compute_what_the_standard_says() {
        const TURN_30: f64 = 1_800_000.0;
        for (name, args, want) in [
            ("*/", [7.0, 6.0, 4.0], 10.5),
            ("+-", [7.0, 6.0, 4.0], 9.0),
            ("+/", [7.0, 5.0, 4.0], 3.0),
            ("?:", [1.0, 5.0, 4.0], 5.0),
            ("?:", [0.0, 5.0, 4.0], 4.0),
            ("?:", [-1.0, 5.0, 4.0], 4.0),
            ("abs", [-7.0, 0.0, 0.0], 7.0),
            /* at2 x y = arctan(y / x): straight down is a quarter turn. */
            ("at2", [0.0, 5.0, 0.0], 5_400_000.0),
            ("at2", [5.0, 5.0, 0.0], 2_700_000.0),
            ("at2", [-5.0, -5.0, 0.0], -8_100_000.0),
            /* x cos(arctan(z / y)), the 3-4-5 triangle. */
            ("cat2", [10.0, 3.0, 4.0], 6.0),
            ("sat2", [10.0, 3.0, 4.0], 8.0),
            ("cos", [10.0, 2.0 * TURN_30, 0.0], 5.0),
            ("sin", [10.0, TURN_30, 0.0], 5.0),
            ("tan", [10.0, 2_700_000.0, 0.0], 10.0),
            ("max", [3.0, 9.0, 0.0], 9.0),
            ("min", [3.0, 9.0, 0.0], 3.0),
            ("mod", [2.0, 3.0, 6.0], 7.0),
            ("pin", [0.0, 7.0, 5.0], 5.0),
            ("pin", [0.0, -7.0, 5.0], 0.0),
            ("pin", [0.0, 3.0, 5.0], 3.0),
            ("sqrt", [49.0, 0.0, 0.0], 7.0),
            ("val", [49.0, 0.0, 0.0], 49.0),
        ] {
            let got = op(name, args[0], args[1], args[2]);
            assert!((got - want).abs() < 1e-6, "{name} {args:?} = {got}");
        }
    }

    #[test]
    fn a_formula_without_an_answer_is_zero() {
        assert_eq!(op("*/", 1.0, 1.0, 0.0), 0.0);
        assert_eq!(op("+/", 1.0, 1.0, 0.0), 0.0);
        assert_eq!(op("sqrt", -4.0, 0.0, 0.0), 0.0);
        assert_eq!(op("*/", 1e300, 1e300, 1.0), 0.0);
        /* The bounds the wrong way round: the lower one wins. */
        assert_eq!(op("pin", 10.0, 7.0, 5.0), 10.0);
    }

    #[test]
    fn the_names_of_the_box_and_of_the_turn() {
        let at = |name: &str| {
            let o = Definition::parse(&format!("g v val {name}\nr v 0 0 0\n"));
            o.evaluate(&[], 640.0, 320.0, 1.0).text[0]
        };
        for (name, want) in [
            ("l", 0.0),
            ("r", 640.0),
            ("b", 320.0),
            ("hc", 320.0),
            ("vc", 160.0),
            ("ss", 320.0),
            ("ls", 640.0),
            ("wd32", 20.0),
            ("hd6", 320.0 / 6.0),
            ("ssd8", 40.0),
            ("cd2", 10_800_000.0),
            ("3cd4", 16_200_000.0),
            ("7cd8", 18_900_000.0),
            ("-25", -25.0),
            ("nothing", 0.0),
            ("wd0", 0.0),
        ] {
            assert_eq!(at(name), want, "{name}");
        }
    }

    /// `M 0,100 L 100,0 ...` with two decimals, curves by their end points.
    fn text_of(p: &OutlinePath) -> String {
        let n = |v: f32| {
            let r = (f64::from(v) * 100.0).round() / 100.0;
            format!("{}", if r == 0.0 { 0.0 } else { r })
        };
        let mut out = String::new();
        for s in p.path.segs() {
            let (c, q) = match *s {
                PathSeg::MoveTo(q) => ('M', Some(q)),
                PathSeg::LineTo(q) => ('L', Some(q)),
                PathSeg::QuadTo(_, q) => ('Q', Some(q)),
                PathSeg::CubicTo(_, _, q) => ('C', Some(q)),
                PathSeg::Close => ('Z', None),
            };
            out.push(c);
            if let Some(q) = q {
                out.push_str(&format!("{},{} ", n(q.x), n(q.y)));
            }
        }
        out.trim_end().to_string()
    }

    fn preset_at(name: &str, adjust: &[(&str, i64)], w: f64, h: f64) -> Outline {
        let geometry = ShapeGeometry::Preset {
            name: name.into(),
            adjust: adjust.iter().map(|(n, v)| (n.to_string(), *v)).collect(),
        };
        /* 10 EMU to the px: the scale is applied once. */
        outline(&geometry, w * 10.0, h * 10.0, 0.1)
    }

    /// A dozen shapes against points worked out by hand from the standard's
    /// formulas, in boxes that are not square.
    #[test]
    fn preset_shapes_have_their_exact_points() {
        for (name, adjust, (w, h), want) in [
            (
                "rect",
                &[][..],
                (200.0, 100.0),
                "M0,0 L200,0 L200,100 L0,100 Z",
            ),
            ("triangle", &[], (200.0, 100.0), "M0,100 L100,0 L200,100 Z"),
            (
                "triangle",
                &[("adj", 25_000)],
                (200.0, 100.0),
                "M0,100 L50,0 L200,100 Z",
            ),
            ("rtTriangle", &[], (200.0, 100.0), "M0,100 L0,0 L200,100 Z"),
            (
                "diamond",
                &[],
                (200.0, 100.0),
                "M0,50 L100,0 L200,50 L100,100 Z",
            ),
            /* 25 % of the shorter side. */
            (
                "parallelogram",
                &[],
                (200.0, 100.0),
                "M0,100 L25,0 L200,0 L175,100 Z",
            ),
            (
                "trapezoid",
                &[],
                (200.0, 100.0),
                "M0,100 L25,0 L175,0 L200,100 Z",
            ),
            (
                "hexagon",
                &[("adj", 25_000), ("vf", 100_000)],
                (200.0, 100.0),
                "M0,50 L25,6.7 L175,6.7 L200,50 L175,93.3 L25,93.3 Z",
            ),
            (
                "rightArrow",
                &[],
                (200.0, 100.0),
                "M0,25 L150,25 L150,0 L200,50 L150,100 L150,75 L0,75 Z",
            ),
            (
                "leftArrow",
                &[],
                (200.0, 100.0),
                "M0,50 L50,0 L50,25 L200,25 L200,75 L50,75 L50,100 Z",
            ),
            (
                "downArrow",
                &[],
                (100.0, 200.0),
                "M0,150 L25,150 L25,0 L75,0 L75,150 L100,150 L50,200 Z",
            ),
            (
                "chevron",
                &[],
                (200.0, 100.0),
                "M0,0 L150,0 L200,50 L150,100 L0,100 L50,50 Z",
            ),
            (
                "homePlate",
                &[],
                (200.0, 100.0),
                "M0,0 L150,0 L200,50 L150,100 L0,100 Z",
            ),
            (
                "plus",
                &[],
                (200.0, 100.0),
                "M0,25 L25,25 L25,0 L175,0 L175,25 L200,25 L200,75 L175,75 L175,100 L25,100 \
                 L25,75 L0,75 Z",
            ),
            (
                "roundRect",
                &[("adj", 25_000)],
                (200.0, 100.0),
                "M0,25 C25,0 L175,0 C200,25 L200,75 C175,100 L25,100 C0,75 Z",
            ),
            (
                "ellipse",
                &[],
                (200.0, 100.0),
                "M0,50 C100,0 C200,50 C100,100 C0,50 Z",
            ),
            (
                "bentConnector3",
                &[],
                (200.0, 100.0),
                "M0,0 L100,0 L100,100 L200,100",
            ),
            ("line", &[], (200.0, 100.0), "M0,0 L200,100"),
            /* The pointer leaves the bottom edge: 20.833 % left of the
            centre, 62.5 % below it. */
            (
                "wedgeRectCallout",
                &[],
                (240.0, 120.0),
                "M0,0 L40,0 L40,0 L100,0 L240,0 L240,70 L240,70 L240,100 L240,120 L100,120 \
                 L70,135 L40,120 L0,120 L0,100 L0,70 L0,70 Z",
            ),
        ] {
            let o = preset_at(name, adjust, w, h);
            assert_eq!(text_of(&o.paths[0]), want, "{name} {adjust:?}");
        }
    }

    #[test]
    fn a_cube_has_a_lit_top_and_a_shaded_side() {
        let o = preset_at("cube", &[], 100.0, 100.0);
        let faces: Vec<_> = o.paths.iter().map(|p| (p.fill, p.stroke)).collect();
        assert_eq!(
            faces,
            [
                (PathFill::Normal, false),
                (PathFill::DarkenLess, false),
                (PathFill::LightenLess, false),
                (PathFill::None, true),
            ]
        );
        assert_eq!(text_of(&o.paths[1]), "M75,25 L100,0 L100,75 L75,100 Z");
        assert_eq!(o.text, [0.0, 25.0, 75.0, 100.0], "text on the front face");
    }

    /// `flowChartMultidocument` is written in a space of 21 600 x 21 600.
    #[test]
    fn a_path_in_its_own_space_fills_the_box() {
        let o = preset_at("flowChartMultidocument", &[], 216.0, 108.0);
        assert!(
            text_of(&o.paths[0]).starts_with("M0,103.91 C185.95,90.11 L185.95,18.38 L0,18.38 Z")
        );
    }

    /// The text rectangle of an ellipse is the box inside it.
    #[test]
    fn text_stands_inside_the_outline() {
        let o = preset_at("ellipse", &[], 200.0, 100.0);
        let inset = |side: f32| side / 2.0 * (1.0 - std::f32::consts::FRAC_1_SQRT_2);
        for (got, want) in o.text.into_iter().zip([
            inset(200.0),
            inset(100.0),
            200.0 - inset(200.0),
            100.0 - inset(100.0),
        ]) {
            assert!((got - want).abs() < 0.01, "{got} {want}");
        }
    }

    #[test]
    fn an_unknown_preset_is_its_bounding_rectangle() {
        let known = preset_at("rect", &[], 50.0, 20.0);
        assert_eq!(preset_at("noSuchShape", &[("adj", 5)], 50.0, 20.0), known);
    }

    /// Two hexagons from one definition, the second in a scaled space, with
    /// guides that lean on each other and on a name defined twice.
    #[test]
    fn a_custom_geometry_speaks_the_same_notation() {
        let text = "a adj 25\n\
                    g x */ w adj 100\n\
                    g x +- x 10 0\n\
                    r l t x b\n\
                    p\nM x t\nL r b\nZ\n\
                    p w=10 h=10 fill=none stroke=0\nM 0 0\nL 5 10\nQ 6 6 10 10\n";
        let o = outline(&ShapeGeometry::Custom(text.into()), 200.0, 100.0, 1.0);
        assert_eq!(text_of(&o.paths[0]), "M60,0 L200,100 Z");
        assert_eq!(text_of(&o.paths[1]), "M0,0 L100,100 Q200,100");
        assert_eq!(
            (o.paths[1].fill, o.paths[1].stroke),
            (PathFill::None, false)
        );
        assert_eq!(o.text, [0.0, 0.0, 60.0, 100.0]);
    }

    #[test]
    fn a_broken_custom_geometry_ends_where_it_breaks() {
        let o = outline(
            &ShapeGeometry::Custom("L 1 1\np w=0 h=x\nM 5\nX 1 2\nL 1e999 nan\ng z ** 1\n".into()),
            100.0,
            100.0,
            1.0,
        );
        assert_eq!(text_of(&o.paths[0]), "M5,0 L0,0");
    }

    /// Every preset at every kind of size: all numbers finite, the outline
    /// near its box (a callout's tail and a brace's tip may leave it).
    #[test]
    fn all_presets_draw_at_every_size() {
        let names: Vec<&str> = include_str!("preset_shapes.txt")
            .lines()
            .filter_map(|l| l.strip_prefix("# "))
            .collect();
        assert_eq!(names.len(), 187);
        for name in names {
            for (w, h) in [
                (100.0, 100.0),
                (400.0, 50.0),
                (50.0, 400.0),
                (0.0, 100.0),
                (100.0, 0.0),
                (0.0, 0.0),
                (1584.0, 1584.0),
            ] {
                let o = preset_at(name, &[], w, h);
                assert!(!o.paths.is_empty(), "{name}");
                let longest = w.max(h) as f32;
                for p in &o.paths {
                    assert!(!p.path.is_empty() && p.path.is_finite(), "{name} {w}x{h}");
                    let b = p.path.bounds().expect("bounds");
                    assert!(
                        b.iter().all(|e| e.abs() <= 2.0 * longest + 1.0),
                        "{name} {w}x{h}: {b:?}"
                    );
                }
                assert!(o.text.iter().all(|e| e.is_finite()), "{name}");
            }
        }
    }

    /// Hostile adjust values stay numbers.
    #[test]
    fn a_hostile_adjust_value_draws_something_finite() {
        for name in ["circularArrow", "leftRightCircularArrow", "gear9", "arc"] {
            for v in [i64::MIN, i64::MAX, 0, -1] {
                let adjust = ["adj", "adj1", "adj2", "adj3", "adj4", "adj5"].map(|n| (n, v));
                let o = preset_at(name, &adjust, 100.0, 60.0);
                for p in &o.paths {
                    assert!(p.path.is_finite(), "{name} {v}");
                }
            }
        }
    }
}
