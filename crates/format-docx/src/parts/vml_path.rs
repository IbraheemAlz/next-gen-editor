//! Issue #856 — the VML path language (ECMA-376 part 4, 14.2.1.6 and
//! 14.1.2.11): the commands of a `path` attribute, with the formulas and
//! adjust values its coordinates may name, computed into the notation of
//! `layout::shape_geometry`.
//!
//! Formulas are computed once, in order, for the shape's own coordinate
//! space; the outline is stretched with the shape afterwards.

use super::shape_tree::Node;
use std::f64::consts::PI;
use std::fmt::Write;

/// Coordinates one path may hold.
const MAX_NUMBERS: usize = 100_000;

/// A quarter of an ellipse as one cubic: how far the controls reach.
const QUADRANT: f64 = 0.552_284_75;

/// The largest number an outline is written with. Two letters (`@1`) can
/// stand for a formula's 1e300, which is 300 digits long.
const MAX_WRITTEN: f64 = 1e9;

/// `v` as an outline writes it, to a ten-thousandth of a path unit: far
/// below what is drawn, and no rounding noise stands in the text.
fn written(v: f64) -> f64 {
    if v.is_nan() {
        return 0.0;
    }
    (v.clamp(-MAX_WRITTEN, MAX_WRITTEN) * 10_000.0).round() / 10_000.0
}

/// A path with everything its numbers may name. The drawing records of a
/// binary Word file hold the same path in arrays instead of attributes
/// ([MS-ODRAW] 2.3.6): their reader spells it like this, so there is one
/// interpreter.
#[derive(Debug, Clone, Default)]
pub struct PathSource<'a> {
    /// The commands: `m@0,0l21600,#1xe`.
    pub path: &'a str,
    /// `<v:f eqn>` in order: what `@0`, `@1`, … stand for.
    pub formulas: Vec<String>,
    /// What `#0`, `#1`, … stand for.
    pub adjust: Vec<f64>,
    /// The left top corner of the shape's box in the path's coordinates, and
    /// the size it has in them.
    pub origin: (f64, f64),
    pub size: (f64, f64),
    /// The inside of the outline is never filled; the outline is never drawn.
    pub no_fill: bool,
    pub no_line: bool,
}

/// Formulas one path may have.
pub const MAX_FORMULAS: usize = 512;

impl PathSource<'_> {
    /// The outline in the notation of `layout::shape_geometry`.
    pub fn outline(self) -> String {
        let mut values = Values {
            adjust: self.adjust,
            size: self.size,
            formulas: Vec::new(),
        };
        for eqn in self.formulas.iter().take(MAX_FORMULAS) {
            let v = values.formula(eqn);
            values.formulas.push(v);
        }
        let mut out = Outline {
            text: String::new(),
            origin: self.origin,
            size: self.size,
            body: String::new(),
            no_fill: self.no_fill,
            no_line: self.no_line,
            always: (self.no_fill, self.no_line),
            pen: (0.0, 0.0),
            start: (0.0, 0.0),
        };
        out.run(&tokens(self.path), &values);
        out.flush();
        out.text
    }
}

/// The outline of `shape`, whose `<v:shapetype>` is `kind`; `None` without
/// a path.
pub(crate) fn outline(shape: &Node, kind: Option<&Node>) -> Option<String> {
    let both = [Some(shape), kind];
    let attr = |k: &str| both.iter().flatten().find_map(|n| n.attr(k));
    let detail = |k: &str| {
        both.iter()
            .flatten()
            .filter_map(|n| n.child("path"))
            .find_map(|p| p.attr(k))
    };
    let path = attr("path").or_else(|| detail("v"))?;
    let pair = |k: &str, d: (f64, f64)| {
        attr(k).map_or(d, |v| {
            let (x, y) = super::shape_vml::places(&v);
            let of = |v: &str, d: f64| {
                if v.is_empty() {
                    d
                } else {
                    number(v).unwrap_or(0.0)
                }
            };
            (of(x, d.0), of(y, d.1))
        })
    };
    let mut adjust: Vec<f64> = Vec::new();
    for v in both.iter().rev().flatten().filter_map(|n| n.attr("adj")) {
        /* The shape's own values over its type's; an empty place keeps it. */
        for (i, v) in v.split(',').take(16).enumerate() {
            if adjust.len() <= i {
                adjust.push(0.0);
            }
            if let Some(v) = number(v) {
                adjust[i] = v;
            }
        }
    }
    let formulas = both.iter().flatten().find_map(|n| n.child("formulas"));
    let formulas = formulas.iter().flat_map(|f| &f.children);
    let off = |k: &str| detail(k).is_some_and(|v| matches!(v.as_str(), "f" | "false" | "0"));
    let source = PathSource {
        path: &path,
        formulas: formulas
            .take(MAX_FORMULAS)
            .map(|f| f.attr("eqn").unwrap_or_default())
            .collect(),
        adjust,
        origin: pair("coordorigin", (0.0, 0.0)),
        size: pair("coordsize", (1_000.0, 1_000.0)),
        no_fill: off("fillok"),
        no_line: off("strokeok"),
    };
    Some(source.outline())
}

fn number(v: &str) -> Option<f64> {
    v.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

struct Values {
    adjust: Vec<f64>,
    size: (f64, f64),
    formulas: Vec<f64>,
}

impl Values {
    fn operand(&self, word: &str) -> f64 {
        let at = |list: &[f64], i: &str| {
            i.parse::<usize>()
                .ok()
                .and_then(|i| list.get(i).copied())
                .unwrap_or(0.0)
        };
        if let Some(i) = word.strip_prefix('@') {
            return at(&self.formulas, i);
        }
        if let Some(i) = word.strip_prefix('#') {
            return at(&self.adjust, i);
        }
        match word {
            "width" | "pixelwidth" => self.size.0,
            "height" | "pixelheight" => self.size.1,
            "xcenter" => self.size.0 / 2.0,
            "ycenter" => self.size.1 / 2.0,
            "pixellinewidth" | "hasstroke" | "hasfill" => 1.0,
            _ => number(word).unwrap_or(0.0),
        }
    }

    /// `<v:f eqn>` (14.1.2.8); angles are 65 536ths of a degree.
    fn formula(&self, eqn: &str) -> f64 {
        let mut words = eqn.split_ascii_whitespace();
        let op = words.next().unwrap_or_default();
        let mut next = || words.next().map_or(0.0, |w| self.operand(w));
        let (a, b, c) = (next(), next(), next());
        let angle = |v: f64| v / 65_536.0 * PI / 180.0;
        let v = match op {
            "sum" => a + b - c,
            "prod" if c == 0.0 => 0.0,
            "prod" => a * b / c,
            "mid" => (a + b) / 2.0,
            "abs" => a.abs(),
            "min" => a.min(b),
            "max" => a.max(b),
            "if" => {
                if a > 0.0 {
                    b
                } else {
                    c
                }
            }
            "mod" => (a * a + b * b + c * c).sqrt(),
            "atan2" => b.atan2(a) * 180.0 / PI * 65_536.0,
            "sin" => a * angle(b).sin(),
            "cos" => a * angle(b).cos(),
            "tan" => a * angle(b).tan(),
            "cosatan2" => a * c.atan2(b).cos(),
            "sinatan2" => a * c.atan2(b).sin(),
            "sqrt" => a.max(0.0).sqrt(),
            "sumangle" => a + (b - c) * 65_536.0,
            "ellipse" if b == 0.0 => 0.0,
            "ellipse" => c * (1.0 - (a / b) * (a / b)).max(0.0).sqrt(),
            _ => a,
        };
        if v.is_finite() { v } else { 0.0 }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Command(String),
    /// A number, `@n`, `#n`, or empty: a place left out counts as zero.
    Value(String),
}

/// Split a path. Numbers need no separator where a sign, `@` or `#` starts
/// the next one; `,,` leaves a value out.
fn tokens(path: &str) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    let mut chars = path.chars().peekable();
    /* A comma that follows a value separates; one that follows a comma or a
    command leaves a value out. */
    let mut open_place = true;
    while let Some(&c) = chars.peek() {
        if out.len() >= MAX_NUMBERS {
            break;
        }
        if c.is_ascii_alphabetic() {
            /* `x` and `e` stand alone, everything else with two letters is
            in the list. */
            chars.next();
            let mut name = c.to_ascii_lowercase().to_string();
            if let Some(&d) = chars.peek() {
                let two = format!("{name}{}", d.to_ascii_lowercase());
                const TWO: [&str; 12] = [
                    "nf", "ns", "ae", "al", "at", "ar", "wa", "wr", "qx", "qy", "qb", "ha",
                ];
                if TWO.contains(&two.as_str()) {
                    chars.next();
                    name = two;
                }
            }
            out.push(Token::Command(name));
            open_place = true;
        } else if c == ',' {
            chars.next();
            if open_place {
                out.push(Token::Value(String::new()));
            }
            open_place = true;
        } else if c.is_ascii_digit() || matches!(c, '@' | '#' | '-' | '+' | '.') {
            let mut v = String::from(c);
            chars.next();
            while let Some(&d) = chars.peek() {
                if d.is_ascii_digit() || (d == '.' && !v.contains('.')) {
                    v.push(d);
                    chars.next();
                } else {
                    break;
                }
            }
            out.push(Token::Value(v));
            open_place = false;
        } else {
            chars.next();
        }
    }
    out
}

struct Outline {
    text: String,
    origin: (f64, f64),
    size: (f64, f64),
    /// The commands of the path being written.
    body: String,
    no_fill: bool,
    no_line: bool,
    always: (bool, bool),
    pen: (f64, f64),
    start: (f64, f64),
}

impl Outline {
    fn flush(&mut self) {
        if !self.body.is_empty() {
            let _ = writeln!(
                self.text,
                "p w={} h={}{}{}",
                written(self.size.0),
                written(self.size.1),
                if self.no_fill { " fill=none" } else { "" },
                if self.no_line { " stroke=false" } else { "" },
            );
            self.text.push_str(&self.body);
            self.body.clear();
        }
        (self.no_fill, self.no_line) = self.always;
    }

    /// A command with the points it takes; the pen moves to the last one.
    fn put(&mut self, letter: char, points: &[(f64, f64)]) {
        self.body.push(letter);
        for (x, y) in points {
            let (x, y) = (written(x - self.origin.0), written(y - self.origin.1));
            let _ = write!(self.body, " {x} {y}");
        }
        self.body.push('\n');
        if let Some((x, y)) = points.last() {
            self.pen = (written(*x), written(*y));
            if letter == 'M' {
                self.start = self.pen;
            }
        }
    }

    fn run(&mut self, tokens: &[Token], values: &Values) {
        let mut at = 0;
        while let Some(token) = tokens.get(at) {
            at += 1;
            let Token::Command(name) = token else {
                continue;
            };
            let from = at;
            while matches!(tokens.get(at), Some(Token::Value(_))) {
                at += 1;
            }
            let v: Vec<f64> = tokens[from..at]
                .iter()
                .map(|t| match t {
                    Token::Value(v) => values.operand(v),
                    Token::Command(_) => 0.0,
                })
                .collect();
            self.command(name, &v);
        }
    }

    fn command(&mut self, name: &str, v: &[f64]) {
        let pair = |v: &[f64]| -> Vec<(f64, f64)> {
            v.chunks(2)
                .map(|p| (p[0], p.get(1).copied().unwrap_or(0.0)))
                .collect()
        };
        match name {
            "m" => {
                for (i, p) in pair(v).into_iter().enumerate() {
                    self.put(if i == 0 { 'M' } else { 'L' }, &[p]);
                }
                if v.is_empty() {
                    self.put('M', &[(0.0, 0.0)]);
                }
            }
            "l" => {
                for p in pair(v) {
                    self.put('L', &[p]);
                }
            }
            "c" => {
                for c in pair(v).chunks_exact(3) {
                    self.put('C', c);
                }
            }
            "t" | "r" => {
                for (i, (dx, dy)) in pair(v).into_iter().enumerate() {
                    let p = (self.pen.0 + dx, self.pen.1 + dy);
                    self.put(if name == "t" && i == 0 { 'M' } else { 'L' }, &[p]);
                }
            }
            "v" => {
                for c in pair(v).chunks_exact(3) {
                    let (x, y) = self.pen;
                    let c: Vec<_> = c.iter().map(|(dx, dy)| (x + dx, y + dy)).collect();
                    self.put('C', &c);
                }
            }
            "x" => {
                self.body.push_str("Z\n");
                self.pen = self.start;
            }
            "e" => self.flush(),
            "nf" => self.no_fill = true,
            "ns" => self.no_line = true,
            "at" | "ar" | "wa" | "wr" => {
                for a in v.chunks_exact(8) {
                    self.box_arc(a, name.starts_with('w'), name.ends_with('r'));
                }
            }
            "ae" | "al" => {
                for a in v.chunks_exact(6) {
                    let turn = |v: f64| v / 65_536.0 * PI / 180.0;
                    self.ellipse_arc(
                        (a[0], a[1]),
                        (a[2].abs(), a[3].abs()),
                        turn(a[4]),
                        turn(a[5]),
                        name == "al",
                    );
                }
            }
            "qx" | "qy" => {
                let mut along_x = name == "qx";
                for (x, y) in pair(v) {
                    let (x0, y0) = self.pen;
                    let (dx, dy) = (x - x0, y - y0);
                    let k = QUADRANT;
                    let controls = if along_x {
                        [(x0 + dx * k, y0), (x, y - dy * k), (x, y)]
                    } else {
                        [(x0, y0 + dy * k), (x - dx * k, y), (x, y)]
                    };
                    self.put('C', &controls);
                    along_x = !along_x;
                }
            }
            "qb" => {
                /* Control points one after the other, the curve touching the
                middle between two of them; the last point ends it. */
                let points = pair(v);
                if let [controls @ .., end] = points.as_slice() {
                    for (i, c) in controls.iter().enumerate() {
                        let to = match controls.get(i + 1) {
                            Some(n) => ((c.0 + n.0) / 2.0, (c.1 + n.1) / 2.0),
                            None => *end,
                        };
                        self.put('Q', &[*c, to]);
                    }
                }
            }
            _ => {}
        }
    }

    /// An arc of the ellipse inside a box, from the ray through one point to
    /// the ray through another.
    fn box_arc(&mut self, a: &[f64], clockwise: bool, new_subpath: bool) {
        let &[l, t, r, b, sx, sy, ex, ey] = a else {
            return;
        };
        let (cx, cy) = ((l + r) / 2.0, (t + b) / 2.0);
        let radii = ((r - l).abs() / 2.0, (b - t).abs() / 2.0);
        let ray = |x: f64, y: f64| (y - cy).atan2(x - cx);
        let (from, to) = (ray(sx, sy), ray(ex, ey));
        let full = 2.0 * PI;
        let sweep = if clockwise {
            let s = (to - from).rem_euclid(full);
            if s == 0.0 { full } else { s }
        } else {
            let s = (from - to).rem_euclid(full);
            -(if s == 0.0 { full } else { s })
        };
        self.ellipse_arc((cx, cy), radii, from, sweep, new_subpath);
    }

    /// Angles are those of rays from the centre, clockwise.
    fn ellipse_arc(
        &mut self,
        (cx, cy): (f64, f64),
        (rx, ry): (f64, f64),
        from: f64,
        sweep: f64,
        new_subpath: bool,
    ) {
        let on = |ray: f64| {
            let t = (rx * ray.sin()).atan2(ry * ray.cos());
            (cx + rx * t.cos(), cy + ry * t.sin())
        };
        let start = if self.body.is_empty() || new_subpath {
            'M'
        } else {
            'L'
        };
        self.put(start, &[on(from)]);
        let unit = 180.0 / PI * 60_000.0;
        let (rx, ry) = (written(rx), written(ry));
        let _ = writeln!(
            self.body,
            "A {rx} {ry} {} {}",
            (from.rem_euclid(2.0 * PI) * unit).round(),
            (sweep * unit).round().clamp(-21_600_000.0, 21_600_000.0)
        );
        self.pen = on(from + sweep);
    }
}

#[cfg(test)]
mod tests {
    use super::super::shape_tree::parse;
    use super::*;

    fn of(xml: &str) -> String {
        outline(&parse(xml.as_bytes())[0], None).expect("a path")
    }

    #[test]
    fn a_path_is_computed_from_its_formulas_and_adjust_values() {
        /* Word's right arrow: its shaft from the adjust values. */
        let xml = r##"<v:shape coordsize="21600,21600" adj="16200,5400" path="m@0,l@0@1,0@1,0@2@0@2@0,21600,21600,10800xe"><v:formulas><v:f eqn="val #0"/><v:f eqn="val #1"/><v:f eqn="sum height 0 #1"/></v:formulas></v:shape>"##;
        assert_eq!(
            of(xml),
            "p w=21600 h=21600\nM 16200 0\nL 16200 5400\nL 0 5400\nL 0 16200\nL 16200 16200\nL 16200 21600\nL 21600 10800\nZ\n"
        );
    }

    #[test]
    fn the_curves_and_the_paths_of_one_outline() {
        let xml = r#"<v:shape coordsize="100,100" path="m0,50qy50,,100,50e nf m0,0r10,20v1,1,2,2,3,3e"/>"#;
        let text = of(xml);
        let parts: Vec<&str> = text.split("p w=").skip(1).collect();
        assert_eq!(parts.len(), 2, "{text}");
        assert!(
            parts[0].starts_with("100 h=100\nM 0 50\nC 0 22.38"),
            "{text}"
        );
        assert!(parts[1].starts_with("100 h=100 fill=none\nM 0 0\nL 10 20\nC 11 21 12 22 13 23"));
    }

    #[test]
    fn an_arc_runs_the_way_its_command_says() {
        /* A half circle over the box 0,0..100,100 from the left to the right. */
        let over = of(r#"<v:shape coordsize="100,100" path="wr0,0,100,100,0,50,100,50e"/>"#);
        assert_eq!(over, "p w=100 h=100\nM 0 50\nA 50 50 10800000 10800000\n");
        let under = of(r#"<v:shape coordsize="100,100" path="ar0,0,100,100,0,50,100,50e"/>"#);
        assert!(under.ends_with("A 50 50 10800000 -10800000\n"), "{under}");
    }

    #[test]
    fn a_hostile_path_ends() {
        let xml = format!(
            r#"<v:shape path="m{}" coordsize="x" adj=",,,"/>"#,
            "1,".repeat(300_000)
        );
        assert!(of(&xml).len() < 5_000_000);
        assert_eq!(of(r#"<v:shape path="zz@99#7,-.-"/>"#), "");
    }
}
