//! Issue #856 — what a shape is painted with: DrawingML colours with their
//! modifiers (ECMA-376 part 1, 20.1.2.3), fills (20.1.8), lines (20.1.2.2.24)
//! and the theme's format scheme (20.1.4.1.14) a `<wps:style>` refers to.

use super::shape_tree::{Node, parse};
use crate::schema::measure::{EMU_EXTENT, attr_crop_edge, attr_emu};
use engine::drawing::{
    ArrowHead, ArrowKind, ArrowSize, FULL_SCALE, GradientRun, LineStripes, ShapeFill,
    ShapeGradient, ShapeLine, ShapeLineCap, ShapeLineJoin, ShapeShadow,
};
use engine::{DocumentTheme, SchemeColor};
use std::collections::HashMap;

pub(crate) type Rgba = [u8; 4];

/// The colours of the Office theme, for a document that brings none.
const OFFICE_COLORS: [(SchemeColor, [u8; 3]); 12] = [
    (SchemeColor::Dark1, [0x00, 0x00, 0x00]),
    (SchemeColor::Light1, [0xFF, 0xFF, 0xFF]),
    (SchemeColor::Dark2, [0x44, 0x54, 0x6A]),
    (SchemeColor::Light2, [0xE7, 0xE6, 0xE6]),
    (SchemeColor::Accent1, [0x44, 0x72, 0xC4]),
    (SchemeColor::Accent2, [0xED, 0x7D, 0x31]),
    (SchemeColor::Accent3, [0xA5, 0xA5, 0xA5]),
    (SchemeColor::Accent4, [0xFF, 0xC0, 0x00]),
    (SchemeColor::Accent5, [0x5B, 0x9B, 0xD5]),
    (SchemeColor::Accent6, [0x70, 0xAD, 0x47]),
    (SchemeColor::Hyperlink, [0x05, 0x63, 0xC1]),
    (SchemeColor::FollowedHyperlink, [0x95, 0x4F, 0x72]),
];

/// The line widths of the Office theme's three line styles.
const OFFICE_LINES: [i64; 3] = [6_350, 12_700, 19_050];

/// Colours one gradient may run through; a painter takes no more of them
/// (`layout::vector`), and a theme's gradient is copied into every shape
/// whose style names it.
const MAX_STOPS: usize = 64;

/// The theme as shapes use it.
pub(crate) struct ShapeTheme {
    colors: DocumentTheme,
    fills: Vec<Node>,
    backgrounds: Vec<Node>,
    lines: Vec<Node>,
}

impl ShapeTheme {
    /// `theme` is the document's, `part` the bytes of its theme part.
    pub fn read(theme: Option<&DocumentTheme>, part: Option<&[u8]>) -> Self {
        let mut colors = theme.cloned().unwrap_or_default();
        for (slot, rgb) in OFFICE_COLORS {
            if colors.colors.get(slot).is_none() {
                colors.colors.set(slot, rgb);
            }
        }
        let scheme = part.map(parse).and_then(|top| {
            top.iter()
                .find_map(|n| n.at(&["themeElements", "fmtScheme"]).cloned())
        });
        let list = |name: &str| {
            scheme
                .as_ref()
                .and_then(|s| s.child(name))
                .map_or_else(Vec::new, |l| l.children.clone())
        };
        Self {
            colors,
            fills: list("fillStyleLst"),
            backgrounds: list("bgFillStyleLst"),
            lines: list("lnStyleLst"),
        }
    }

    fn scheme(&self, name: &str) -> Option<Rgba> {
        /* `<w:clrSchemeMapping>` names the logical colours by their
        WordprocessingML spelling. */
        let color = match name {
            "tx1" => "text1",
            "bg1" => "background1",
            "tx2" => "text2",
            "bg2" => "background2",
            "dk1" => "dark1",
            "lt1" => "light1",
            "dk2" => "dark2",
            "lt2" => "light2",
            "hlink" => "hyperlink",
            "folHlink" => "followedHyperlink",
            accent => accent,
        };
        self.colors.resolve_color(&engine::ThemeColorRef {
            color: color.to_string(),
            ..Default::default()
        })
    }

    /// The colour the first colour element inside `parent` names. `ph` is
    /// what `phClr` stands for: the colour of the style reference.
    pub fn color(&self, parent: &Node, ph: Option<Rgba>) -> Option<Rgba> {
        parent.children.iter().find_map(|c| self.color_of(c, ph))
    }

    fn color_of(&self, e: &Node, ph: Option<Rgba>) -> Option<Rgba> {
        let val = || e.attr("val").unwrap_or_default();
        let share = |k: &str| percent(&e.attr(k)?);
        let base = if e.is("srgbClr") {
            hex(&val())?
        } else if e.is("schemeClr") {
            match val().as_str() {
                "phClr" => ph?,
                name => self.scheme(name)?,
            }
        } else if e.is("sysClr") {
            e.attr("lastClr")
                .and_then(|v| hex(&v))
                .or_else(|| system_color(&val()))?
        } else if e.is("prstClr") {
            named(&preset_name(&val()))?
        } else if e.is("scrgbClr") {
            let c = |k: &str| encode(share(k).unwrap_or(0.0));
            [c("r"), c("g"), c("b"), 255]
        } else if e.is("hslClr") {
            let hue = e.number("hue").unwrap_or(0) as f64 / 21_600_000.0;
            let [r, g, b] = from_hsl([
                hue.rem_euclid(1.0),
                share("sat").unwrap_or(0.0),
                share("lum").unwrap_or(0.0),
            ]);
            [r, g, b, 255]
        } else {
            return None;
        };
        Some(e.children.iter().fold(base, modified))
    }

    /// The fill among the children of `parent` (a `spPr`, an `a:ln`, a theme
    /// entry); `None` when it names none, `Some(ShapeFill::None)` for
    /// `<a:noFill/>`.
    pub fn fill(
        &self,
        parent: &Node,
        ph: Option<Rgba>,
        media: &HashMap<String, String>,
        group: Option<&ShapeFill>,
    ) -> Option<ShapeFill> {
        parent
            .children
            .iter()
            .find_map(|f| self.fill_of(f, ph, media, group))
    }

    fn fill_of(
        &self,
        f: &Node,
        ph: Option<Rgba>,
        media: &HashMap<String, String>,
        group: Option<&ShapeFill>,
    ) -> Option<ShapeFill> {
        if f.is("noFill") {
            Some(ShapeFill::None)
        } else if f.is("solidFill") {
            Some(self.color(f, ph).map_or(ShapeFill::None, ShapeFill::Solid))
        } else if f.is("gradFill") {
            Some(self.gradient(f, ph).unwrap_or_default())
        } else if f.is("blipFill") {
            Some(picture_fill(f, media))
        } else if f.is("pattFill") {
            /* The pattern's colours mixed by how much of each it shows. */
            let color = |k: &str, d: Rgba| f.child(k).and_then(|c| self.color(c, ph)).unwrap_or(d);
            let (fg, bg) = (
                color("fgClr", [0, 0, 0, 255]),
                color("bgClr", [255, 255, 255, 255]),
            );
            let share = f
                .attr("prst")
                .and_then(|p| p.strip_prefix("pct")?.parse::<f64>().ok())
                .map_or(0.4, |p| (p / 100.0).clamp(0.0, 1.0));
            let mix = |i: usize| {
                (f64::from(bg[i]) + (f64::from(fg[i]) - f64::from(bg[i])) * share).round() as u8
            };
            Some(ShapeFill::Solid([mix(0), mix(1), mix(2), mix(3)]))
        } else if f.is("grpFill") {
            Some(group.cloned().unwrap_or_default())
        } else {
            None
        }
    }

    fn gradient(&self, f: &Node, ph: Option<Rgba>) -> Option<ShapeFill> {
        let mut stops: Vec<(i64, Rgba)> = f
            .child("gsLst")?
            .children
            .iter()
            .filter(|g| g.is("gs"))
            .take(MAX_STOPS)
            .filter_map(|g| {
                let at = percent(&g.attr("pos")?)? * FULL_SCALE as f64;
                Some(((at.round() as i64).clamp(0, FULL_SCALE), self.color(g, ph)?))
            })
            .collect();
        engine::sort::by_key(&mut stops, |(at, _)| *at);
        let run = if let Some(p) = f.child("path") {
            let edge = |k: &str| {
                p.child("fillToRect")
                    .and_then(|r| percent(&r.attr(k)?))
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0)
            };
            let middle = |a: &str, b: &str| {
                ((edge(a) + 1.0 - edge(b)) / 2.0 * FULL_SCALE as f64).round() as i64
            };
            GradientRun::Radial {
                x: middle("l", "r"),
                y: middle("t", "b"),
            }
        } else {
            let lin = f.child("lin");
            GradientRun::Linear {
                angle: lin.and_then(|l| l.number("ang")).unwrap_or(0) % 21_600_000,
                scaled: lin.is_some_and(|l| l.on("scaled")),
            }
        };
        match stops.as_slice() {
            [] => None,
            [(_, only)] => Some(ShapeFill::Solid(*only)),
            _ => Some(ShapeFill::Gradient(Box::new(ShapeGradient { stops, run }))),
        }
    }

    /// The fill of `<a:fillRef idx>` (1.. = a fill style, 1001.. = a
    /// background fill style, 0 = none).
    pub fn style_fill(&self, reference: &Node, media: &HashMap<String, String>) -> ShapeFill {
        let ph = self.color(reference, None);
        let idx = reference.number("idx").unwrap_or(0);
        let (list, at) = match idx {
            1..=1000 => (&self.fills, idx - 1),
            1001.. => (&self.backgrounds, idx - 1001),
            _ => return ShapeFill::None,
        };
        usize::try_from(at)
            .ok()
            .and_then(|i| list.get(i.min(list.len().checked_sub(1)?)))
            .and_then(|f| self.fill_of(f, ph, media, None))
            .unwrap_or_else(|| ph.map_or(ShapeFill::None, ShapeFill::Solid))
    }

    /// What a shape (`<wps:wsp>` and its like) is painted with: what it says
    /// itself, else what its style names.
    pub fn paint(
        &self,
        shape: &Node,
        media: &HashMap<String, String>,
        group: Option<&ShapeFill>,
    ) -> (ShapeFill, Option<ShapeLine>) {
        let own = shape.child("spPr");
        let style = |name: &str| shape.child("style").and_then(|s| s.child(name));
        let fill = own
            .and_then(|p| self.fill(p, None, media, group))
            .or_else(|| style("fillRef").map(|r| self.style_fill(r, media)))
            .unwrap_or_default();
        let line = self.line(own.and_then(|p| p.child("ln")), style("lnRef"), media);
        (fill, line)
    }

    /// Issue #942 — the shadow a shape's `spPr` asks for (`<a:outerShdw>`). The
    /// theme's effects (`<a:effectRef>`) are not read.
    pub fn shadow(&self, props: &Node) -> Option<Box<ShapeShadow>> {
        let cast = props.child("effectLst")?.child("outerShdw")?;
        let measure = |name: &[u8]| attr_emu(&cast.start, name, EMU_EXTENT).unwrap_or(0);
        let share = |name: &str| {
            let share = cast.attr(name).and_then(|v| percent(&v));
            share.map_or(FULL_SCALE, |v| (v * FULL_SCALE as f64).round() as i64)
        };
        let angle = |name: &str| cast.number(name).unwrap_or(0);
        let align = cast.attr("algn");
        let align = match align.as_deref() {
            None => "b",
            Some("ctr") => "",
            Some(side) => side,
        };
        let along = |near: char, far: char| match (align.contains(near), align.contains(far)) {
            (true, _) => 0,
            (_, true) => FULL_SCALE,
            _ => FULL_SCALE / 2,
        };
        Some(Box::new(ShapeShadow {
            color: self.color(cast, None)?,
            blur_emu: measure(b"blurRad"),
            distance_emu: measure(b"dist"),
            direction: angle("dir"),
            scale: [share("sx"), share("sy")],
            skew: [angle("kx"), angle("ky")],
            align: [along('l', 'r'), along('t', 'b')],
            turns: cast.attr("rotWithShape").is_none() || cast.on("rotWithShape"),
        }))
    }

    /// The line of a shape: its own `<a:ln>` over the one its style's
    /// `<a:lnRef>` names, attribute by attribute. `None` = no line.
    pub fn line(
        &self,
        own: Option<&Node>,
        reference: Option<&Node>,
        media: &HashMap<String, String>,
    ) -> Option<ShapeLine> {
        let idx = reference.and_then(|r| r.number("idx")).unwrap_or(0);
        let style_at = usize::try_from(idx - 1).ok();
        let style = style_at.and_then(|i| self.lines.get(i.min(self.lines.len().checked_sub(1)?)));
        let ph = reference.and_then(|r| self.color(r, None));
        let paint = own
            .and_then(|l| self.fill(l, ph, media, None))
            .or_else(|| style.and_then(|l| self.fill(l, ph, media, None)))
            .or_else(|| style_at.and(ph).map(ShapeFill::Solid))?;
        if paint == ShapeFill::None {
            return None;
        }
        let both = [own, style];
        let pick = |name: &str| both.iter().flatten().find_map(|l| l.child(name));
        let width = both
            .iter()
            .flatten()
            .find_map(|l| attr_emu(&l.start, b"w", EMU_EXTENT));
        let office = style_at.and_then(|i| OFFICE_LINES.get(i).copied());
        let cap = both.iter().flatten().find_map(|l| l.attr("cap"));
        let cap = match cap.as_deref() {
            Some("rnd") => ShapeLineCap::Round,
            Some("sq") => ShapeLineCap::Square,
            _ => ShapeLineCap::Flat,
        };
        Some(ShapeLine {
            width_emu: width.or(office).unwrap_or(9_525),
            paint,
            dash: both
                .iter()
                .flatten()
                .find_map(|l| dash_of(l))
                .map(|d| capped(d, cap))
                .unwrap_or_default(),
            cap,
            join: both
                .iter()
                .flatten()
                .find_map(|l| join_of(l))
                .unwrap_or_default(),
            head: pick("headEnd").and_then(arrow_head),
            tail: pick("tailEnd").and_then(arrow_head),
            stripes: both
                .iter()
                .flatten()
                .find_map(|l| l.attr("cmpd"))
                .map(|token| LineStripes::from_token(&token))
                .unwrap_or_default(),
        })
    }
}

/// The dashes an `<a:ln>` names; an unbroken line is named too.
fn dash_of(line: &Node) -> Option<Vec<i64>> {
    match (line.child("prstDash"), line.child("custDash")) {
        (Some(preset), _) => Some(
            preset
                .attr("val")
                .and_then(|v| preset_dash(&v))
                .unwrap_or_default(),
        ),
        (None, custom) => custom.map(custom_dash),
    }
}

/// The corners an `<a:ln>` names.
fn join_of(line: &Node) -> Option<ShapeLineJoin> {
    [
        ("round", ShapeLineJoin::Round),
        ("bevel", ShapeLineJoin::Bevel),
        ("miter", ShapeLineJoin::Miter),
    ]
    .into_iter()
    .find_map(|(name, join)| line.child(name).map(|_| join))
}

fn picture_fill(f: &Node, media: &HashMap<String, String>) -> ShapeFill {
    let key = f
        .child("blip")
        .and_then(|b| b.attr("r:embed"))
        .and_then(|rid| media.get(&rid).cloned());
    let edge = |k: &[u8]| {
        f.child("srcRect")
            .map_or(0, |r| attr_crop_edge(&r.start, k))
    };
    key.map_or(ShapeFill::None, |key| ShapeFill::Picture {
        key,
        crop: engine::ImageCrop {
            left: edge(b"l"),
            top: edge(b"t"),
            right: edge(b"r"),
            bottom: edge(b"b"),
        },
    })
}

/// `<a:prstDash val>`: lengths alternately drawn and left out, in line widths.
const PRESET_DASHES: [(&str, &[i64]); 10] = [
    ("dot", &[1, 3]),
    ("dash", &[4, 3]),
    ("lgDash", &[8, 3]),
    ("dashDot", &[4, 3, 1, 3]),
    ("lgDashDot", &[8, 3, 1, 3]),
    ("lgDashDotDot", &[8, 3, 1, 3, 1, 3]),
    ("sysDash", &[3, 1]),
    ("sysDot", &[1, 1]),
    ("sysDashDot", &[3, 1, 1, 1]),
    ("sysDashDotDot", &[3, 1, 1, 1, 1, 1]),
];

/// `<a:prstDash val>` in thousandths of the line's width.
pub fn preset_dash(val: &str) -> Option<Vec<i64>> {
    let (_, units) = PRESET_DASHES.iter().find(|(name, _)| *name == val)?;
    Some(units.iter().map(|u| u * 1_000).collect())
}

/// The preset that reads as `dash` in a line with these caps.
pub(crate) fn preset_dash_name(dash: &[i64], cap: ShapeLineCap) -> Option<&'static str> {
    let reads = |name: &str| preset_dash(name).is_some_and(|d| capped(d, cap) == dash);
    let mut names = PRESET_DASHES.iter().map(|(name, _)| *name);
    names.find(|name| reads(name))
}

fn custom_dash(d: &Node) -> Vec<i64> {
    d.children
        .iter()
        .filter(|s| s.is("ds"))
        .take(64)
        .flat_map(|s| {
            ["d", "sp"].map(|k| {
                let v = s.attr(k).and_then(|v| percent(&v)).unwrap_or(1.0);
                (v.clamp(0.0, 1_000.0) * 1_000.0) as i64
            })
        })
        .collect()
}

/// A dash is as long as its pattern says INCLUDING the caps that round or
/// square it off: the pen draws it one line width shorter.
pub fn capped(dash: Vec<i64>, cap: ShapeLineCap) -> Vec<i64> {
    if cap == ShapeLineCap::Flat {
        return dash;
    }
    dash.iter()
        .enumerate()
        .map(|(i, d)| {
            if i % 2 == 0 {
                (d - 1_000).max(10)
            } else {
                d + 1_000
            }
        })
        .collect()
}

fn arrow_head(e: &Node) -> Option<ArrowHead> {
    let size = |k: &str| match e.attr(k).as_deref() {
        Some("sm") => ArrowSize::Small,
        Some("lg") => ArrowSize::Large,
        _ => ArrowSize::Medium,
    };
    Some(ArrowHead {
        kind: match e.attr("type")?.as_str() {
            "triangle" => ArrowKind::Triangle,
            "stealth" => ArrowKind::Stealth,
            "diamond" => ArrowKind::Diamond,
            "oval" => ArrowKind::Oval,
            "arrow" => ArrowKind::Arrow,
            _ => return None,
        },
        width: size("w"),
        length: size("len"),
    })
}

/// `ST_Percentage`: thousandths of a percent, or a number with `%`; 1.0 =
/// all of it.
pub(crate) fn percent(raw: &str) -> Option<f64> {
    let raw = raw.trim();
    let v = match raw.strip_suffix('%') {
        Some(n) => n.trim().parse::<f64>().ok()? / 100.0,
        None => raw.parse::<f64>().ok()? / 100_000.0,
    };
    v.is_finite().then_some(v)
}

/// One colour modifier applied to `c`; the children of a colour element
/// apply in document order.
fn modified(c: Rgba, m: &Node) -> Rgba {
    let v = || m.attr("val").and_then(|v| percent(&v));
    let [r, g, b, a] = c;
    let rgb = [r, g, b];
    let hsl = |f: &dyn Fn([f64; 3]) -> [f64; 3]| {
        let [r, g, b] = from_hsl(f(to_hsl(rgb)));
        [r, g, b, a]
    };
    let light = |f: &dyn Fn(f64) -> f64| {
        let [r, g, b] = rgb.map(|v| encode(f(decode(v))));
        [r, g, b, a]
    };
    let alpha = |v: f64| [r, g, b, (v.clamp(0.0, 1.0) * 255.0).round() as u8];
    let name = m.start.local_name();
    let name = name.as_ref();
    /* The ones without a value. */
    match name {
        b"comp" => return hsl(&|[h, s, l]| [(h + 0.5).rem_euclid(1.0), s, l]),
        b"inv" => return light(&|v| 1.0 - v),
        b"gray" => {
            let y = 0.2126 * decode(rgb[0]) + 0.7152 * decode(rgb[1]) + 0.0722 * decode(rgb[2]);
            let y = encode(y);
            return [y, y, y, a];
        }
        _ => {}
    }
    let Some(v) = v() else { return c };
    match name {
        b"alpha" => alpha(v),
        b"alphaMod" => alpha(f64::from(a) / 255.0 * v),
        b"alphaOff" => alpha(f64::from(a) / 255.0 + v),
        b"lum" => hsl(&|[h, s, _]| [h, s, v]),
        b"lumMod" => hsl(&|[h, s, l]| [h, s, l * v]),
        b"lumOff" => hsl(&|[h, s, l]| [h, s, l + v]),
        b"sat" => hsl(&|[h, _, l]| [h, v, l]),
        b"satMod" => hsl(&|[h, s, l]| [h, s * v, l]),
        b"satOff" => hsl(&|[h, s, l]| [h, s + v, l]),
        /* `hue` / `hueOff` are angles (60 000ths of a degree); `percent`
        read them as thousandths of a percent. */
        b"hue" => hsl(&|[_, s, l]| [(v * 100_000.0 / 21_600_000.0).rem_euclid(1.0), s, l]),
        b"hueOff" => hsl(&|[h, s, l]| [(h + v * 100_000.0 / 21_600_000.0).rem_euclid(1.0), s, l]),
        b"hueMod" => hsl(&|[h, s, l]| [(h * v).rem_euclid(1.0), s, l]),
        /* In light, not in sRGB numbers (4472C4 with a 50 % shade is
        Office's 2F528F). */
        b"shade" => light(&|x| x * v),
        b"tint" => light(&|x| x * v + (1.0 - v)),
        _ => c,
    }
}

/// sRGB → light, 0..=1.
fn decode(v: u8) -> f64 {
    let v = f64::from(v) / 255.0;
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn encode(v: f64) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let v = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (v * 255.0).round() as u8
}

/// Hue as a share of a turn, saturation, lightness.
fn to_hsl(rgb: [u8; 3]) -> [f64; 3] {
    let [r, g, b] = rgb.map(|c| f64::from(c) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((max + min) / 2.0, max - min);
    if d == 0.0 {
        return [0.0, 0.0, l];
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        (g - b) / d
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [(h / 6.0).rem_euclid(1.0), s, l]
}

fn from_hsl([h, s, l]: [f64; 3]) -> [u8; 3] {
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let chroma = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let channel = |shift: f64| {
        let k = (h * 6.0 + shift).rem_euclid(6.0);
        let v = (k - 3.0).abs() - 1.0;
        (((v.clamp(0.0, 1.0) - 0.5) * chroma + l) * 255.0).round() as u8
    };
    [channel(0.0), channel(4.0), channel(2.0)]
}

/// `RRGGBB` or `RGB`, with or without `#`.
pub(crate) fn hex(v: &str) -> Option<Rgba> {
    let h = v.trim().trim_start_matches('#');
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    match h.len() {
        6 => Some([(n >> 16) as u8, (n >> 8) as u8, n as u8, 255]),
        3 => {
            let d = |at: u32| ((n >> at & 0xF) * 17) as u8;
            Some([d(8), d(4), d(0), 255])
        }
        _ => None,
    }
}

fn system_color(name: &str) -> Option<Rgba> {
    match name.to_ascii_lowercase().as_str() {
        "window" | "background" | "highlighttext" | "captiontext" => Some([255, 255, 255, 255]),
        "windowtext" | "menutext" | "btntext" | "infotext" => Some([0, 0, 0, 255]),
        "btnface" | "3dface" | "menu" | "scrollbar" => Some([240, 240, 240, 255]),
        "btnshadow" | "3dshadow" | "graytext" => Some([160, 160, 160, 255]),
        "highlight" => Some([0, 120, 215, 255]),
        _ => None,
    }
}

/// `ST_PresetColorVal` shortens CSS's `dark`, `light` and `medium`.
fn preset_name(v: &str) -> String {
    for (short, long) in [("dk", "dark"), ("lt", "light"), ("med", "medium")] {
        if let Some(rest) = v.strip_prefix(short)
            && rest.starts_with(|c: char| c.is_ascii_uppercase())
        {
            return format!("{long}{rest}").to_ascii_lowercase();
        }
    }
    v.to_ascii_lowercase()
}

/// A CSS colour name (`ST_PresetColorVal`, VML), or a Windows system
/// colour's.
pub(crate) fn named(name: &str) -> Option<Rgba> {
    let name = name.trim().to_ascii_lowercase().replace("grey", "gray");
    if let Ok(i) = CSS_COLORS.binary_search_by(|(n, _)| (*n).cmp(name.as_str())) {
        let n = CSS_COLORS[i].1;
        return Some([(n >> 16) as u8, (n >> 8) as u8, n as u8, 255]);
    }
    system_color(&name)
}

/// The colour names of CSS Color 4 section 6.1, sorted.
#[rustfmt::skip]
const CSS_COLORS: [(&str, u32); 141] = [
    ("aliceblue", 0xF0F8FF), ("antiquewhite", 0xFAEBD7), ("aqua", 0x00FFFF),
    ("aquamarine", 0x7FFFD4), ("azure", 0xF0FFFF), ("beige", 0xF5F5DC),
    ("bisque", 0xFFE4C4), ("black", 0x000000), ("blanchedalmond", 0xFFEBCD),
    ("blue", 0x0000FF), ("blueviolet", 0x8A2BE2), ("brown", 0xA52A2A),
    ("burlywood", 0xDEB887), ("cadetblue", 0x5F9EA0), ("chartreuse", 0x7FFF00),
    ("chocolate", 0xD2691E), ("coral", 0xFF7F50), ("cornflowerblue", 0x6495ED),
    ("cornsilk", 0xFFF8DC), ("crimson", 0xDC143C), ("cyan", 0x00FFFF),
    ("darkblue", 0x00008B), ("darkcyan", 0x008B8B), ("darkgoldenrod", 0xB8860B),
    ("darkgray", 0xA9A9A9), ("darkgreen", 0x006400), ("darkkhaki", 0xBDB76B),
    ("darkmagenta", 0x8B008B), ("darkolivegreen", 0x556B2F), ("darkorange", 0xFF8C00),
    ("darkorchid", 0x9932CC), ("darkred", 0x8B0000), ("darksalmon", 0xE9967A),
    ("darkseagreen", 0x8FBC8F), ("darkslateblue", 0x483D8B), ("darkslategray", 0x2F4F4F),
    ("darkturquoise", 0x00CED1), ("darkviolet", 0x9400D3), ("deeppink", 0xFF1493),
    ("deepskyblue", 0x00BFFF), ("dimgray", 0x696969), ("dodgerblue", 0x1E90FF),
    ("firebrick", 0xB22222), ("floralwhite", 0xFFFAF0), ("forestgreen", 0x228B22),
    ("fuchsia", 0xFF00FF), ("gainsboro", 0xDCDCDC), ("ghostwhite", 0xF8F8FF),
    ("gold", 0xFFD700), ("goldenrod", 0xDAA520), ("gray", 0x808080),
    ("green", 0x008000), ("greenyellow", 0xADFF2F), ("honeydew", 0xF0FFF0),
    ("hotpink", 0xFF69B4), ("indianred", 0xCD5C5C), ("indigo", 0x4B0082),
    ("ivory", 0xFFFFF0), ("khaki", 0xF0E68C), ("lavender", 0xE6E6FA),
    ("lavenderblush", 0xFFF0F5), ("lawngreen", 0x7CFC00), ("lemonchiffon", 0xFFFACD),
    ("lightblue", 0xADD8E6), ("lightcoral", 0xF08080), ("lightcyan", 0xE0FFFF),
    ("lightgoldenrodyellow", 0xFAFAD2), ("lightgray", 0xD3D3D3), ("lightgreen", 0x90EE90),
    ("lightpink", 0xFFB6C1), ("lightsalmon", 0xFFA07A), ("lightseagreen", 0x20B2AA),
    ("lightskyblue", 0x87CEFA), ("lightslategray", 0x778899), ("lightsteelblue", 0xB0C4DE),
    ("lightyellow", 0xFFFFE0), ("lime", 0x00FF00), ("limegreen", 0x32CD32),
    ("linen", 0xFAF0E6), ("magenta", 0xFF00FF), ("maroon", 0x800000),
    ("mediumaquamarine", 0x66CDAA), ("mediumblue", 0x0000CD), ("mediumorchid", 0xBA55D3),
    ("mediumpurple", 0x9370DB), ("mediumseagreen", 0x3CB371), ("mediumslateblue", 0x7B68EE),
    ("mediumspringgreen", 0x00FA9A), ("mediumturquoise", 0x48D1CC), ("mediumvioletred", 0xC71585),
    ("midnightblue", 0x191970), ("mintcream", 0xF5FFFA), ("mistyrose", 0xFFE4E1),
    ("moccasin", 0xFFE4B5), ("navajowhite", 0xFFDEAD), ("navy", 0x000080),
    ("oldlace", 0xFDF5E6), ("olive", 0x808000), ("olivedrab", 0x6B8E23),
    ("orange", 0xFFA500), ("orangered", 0xFF4500), ("orchid", 0xDA70D6),
    ("palegoldenrod", 0xEEE8AA), ("palegreen", 0x98FB98), ("paleturquoise", 0xAFEEEE),
    ("palevioletred", 0xDB7093), ("papayawhip", 0xFFEFD5), ("peachpuff", 0xFFDAB9),
    ("peru", 0xCD853F), ("pink", 0xFFC0CB), ("plum", 0xDDA0DD),
    ("powderblue", 0xB0E0E6), ("purple", 0x800080), ("rebeccapurple", 0x663399),
    ("red", 0xFF0000), ("rosybrown", 0xBC8F8F), ("royalblue", 0x4169E1),
    ("saddlebrown", 0x8B4513), ("salmon", 0xFA8072), ("sandybrown", 0xF4A460),
    ("seagreen", 0x2E8B57), ("seashell", 0xFFF5EE), ("sienna", 0xA0522D),
    ("silver", 0xC0C0C0), ("skyblue", 0x87CEEB), ("slateblue", 0x6A5ACD),
    ("slategray", 0x708090), ("snow", 0xFFFAFA), ("springgreen", 0x00FF7F),
    ("steelblue", 0x4682B4), ("tan", 0xD2B48C), ("teal", 0x008080),
    ("thistle", 0xD8BFD8), ("tomato", 0xFF6347), ("turquoise", 0x40E0D0),
    ("violet", 0xEE82EE), ("wheat", 0xF5DEB3), ("white", 0xFFFFFF),
    ("whitesmoke", 0xF5F5F5), ("yellow", 0xFFFF00), ("yellowgreen", 0x9ACD32),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn color(xml: &str) -> Option<Rgba> {
        let theme = ShapeTheme::read(None, None);
        let top = parse(format!("<x>{xml}</x>").as_bytes());
        theme.color(&top[0], Some([1, 2, 3, 255]))
    }

    /// What Word shows for the colours of its own palette.
    #[test]
    fn colours_take_their_modifiers_in_order() {
        for (xml, want) in [
            (r#"<a:srgbClr val="4472C4"/>"#, [0x44, 0x72, 0xC4, 255]),
            (r#"<a:schemeClr val="accent2"/>"#, [0xED, 0x7D, 0x31, 255]),
            (r#"<a:schemeClr val="phClr"/>"#, [1, 2, 3, 255]),
            /* The default outline of a blue shape. */
            (
                r#"<a:schemeClr val="accent1"><a:shade val="50000"/></a:schemeClr>"#,
                [0x2F, 0x52, 0x8F, 255],
            ),
            /* "Blue, Accent 1, Darker 50%" and "Lighter 60%". */
            (
                r#"<a:schemeClr val="accent1"><a:lumMod val="50000"/></a:schemeClr>"#,
                [0x20, 0x38, 0x64, 255],
            ),
            (
                r#"<a:schemeClr val="accent1"><a:lumMod val="40000"/><a:lumOff val="60000"/></a:schemeClr>"#,
                [0xB4, 0xC6, 0xE7, 255],
            ),
            (
                r#"<a:srgbClr val="FF0000"><a:alpha val="50%"/></a:srgbClr>"#,
                [255, 0, 0, 128],
            ),
            (r#"<a:prstClr val="ltGreen"/>"#, [0x90, 0xEE, 0x90, 255]),
            (
                r#"<a:sysClr val="windowText" lastClr="102030"/>"#,
                [0x10, 0x20, 0x30, 255],
            ),
            (
                r#"<a:hslClr hue="7200000" sat="100000" lum="50000"/>"#,
                [0, 255, 0, 255],
            ),
            (
                r#"<a:scrgbClr r="100000" g="0" b="50000"/>"#,
                [255, 0, 188, 255],
            ),
        ] {
            assert_eq!(color(xml), Some(want), "{xml}");
        }
        assert_eq!(color(r#"<a:srgbClr val="nope"/>"#), None);
    }

    #[test]
    fn the_colour_names_are_sorted() {
        assert!(CSS_COLORS.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(named("LightGrey"), Some([0xD3, 0xD3, 0xD3, 255]));
        assert_eq!(named("window"), Some([255, 255, 255, 255]));
        assert_eq!(named("nope"), None);
    }

    #[test]
    fn a_line_takes_from_its_style_what_it_does_not_say() {
        let theme = ShapeTheme::read(
            None,
            Some(
                br#"<a:theme><a:themeElements><a:fmtScheme><a:lnStyleLst><a:ln w="6350"/><a:ln w="12700" cap="rnd"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="dash"/><a:miter lim="800000"/></a:ln></a:lnStyleLst></a:fmtScheme></a:themeElements></a:theme>"#,
            ),
        );
        let top = parse(
            br#"<x><a:ln w="19050"><a:tailEnd type="triangle" len="lg"/></a:ln><a:lnRef idx="2"><a:srgbClr val="FF0000"/></a:lnRef><a:lnRef idx="0"/></x>"#,
        );
        let media = HashMap::new();
        let [own, style, none] = top[0].children.as_slice() else {
            panic!()
        };
        let line = theme.line(Some(own), Some(style), &media).expect("a line");
        assert_eq!(line.width_emu, 19_050, "its own");
        assert_eq!(
            line.paint,
            ShapeFill::Solid([255, 0, 0, 255]),
            "the style's"
        );
        assert_eq!(line.dash, [3_000, 4_000], "round caps lengthen a dash");
        assert_eq!(line.join, ShapeLineJoin::Miter);
        let tail = line.tail.expect("arrow");
        assert_eq!(
            (tail.kind, tail.length, tail.width),
            (ArrowKind::Triangle, ArrowSize::Large, ArrowSize::Medium)
        );
        assert_eq!(theme.line(Some(own), Some(none), &media), None);
        assert_eq!(theme.line(None, None, &media), None);
        let styled = theme.line(None, Some(style), &media).expect("a line");
        assert_eq!(styled.width_emu, 12_700);
    }
}
