//! What a `<w:shd>` paints (issues #1060 / #955): the ONE reading of the
//! element for text, paragraphs, cells and the parts of a table style.
//!
//! A `<w:shd>` names a fill (`w:fill`, or a colour of the theme), and a
//! pattern in a second colour over it (`w:val`, ECMA-376 §17.18.78): a share
//! of that colour (`pct25`), all of it (`solid`), or lines. The model keeps
//! what the file says ([`ShadingPattern`] beside the fill); [`Shade::of`] says
//! what is seen. A share is one even colour, as Word draws it; lines are drawn
//! as lines ([`ShadeLines`]), and text on them stands on their average.
//!
//! "No fill" (`clear` with both colours `auto`) is something said:
//! [`NO_COLOR`], which covers what a style gives and paints nothing. `nil`
//! says nothing (both measured in Word for the web, 2026-12-24).
//!
//! Not measured: how close Word sets the lines ([`ShadeLines::PERIOD_PT`]).

use crate::text_ground::NO_COLOR;
use crate::theme::{DocumentTheme, ThemeColorRef};
use crate::{
    BorderStroke, CellBorders, CellProperties, PageBorders, ParaProperties, Paragraph,
    StyleCascade, TableStylePart,
};
use serde::{Deserialize, Serialize};

const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255; 4];

/// Issue #419 — what a `<w:shd>` says beyond a plain `w:fill`: the ST_Shd
/// pattern (`pct25`, `solid`, `horzStripe`, …) and its colour (`None` =
/// `auto`), drawn over the fill. Issue #1060 — and the colours of the theme
/// either of them names.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default, Hash)]
#[serde(default)]
pub struct ShadingPattern {
    pub val: String,
    pub color: Option<[u8; 4]>,
    /// `w:themeColor` / `w:themeTint` / `w:themeShade`: the pattern's colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_theme: Option<Box<ThemeColorRef>>,
    /// `w:themeFill` / `w:themeFillTint` / `w:themeFillShade`: the fill.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill_theme: Option<Box<ThemeColorRef>>,
}

/// The lines of a pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineSet {
    Horizontal,
    Vertical,
    /// From the upper left to the lower right (`reverseDiagStripe`).
    Falling,
    /// From the lower left to the upper right (`diagStripe`).
    Rising,
    /// Horizontal and vertical ones.
    Cross,
    /// Rising and falling ones.
    DiagonalCross,
}

/// Lines in the colour `ink` on `paper`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShadeLines {
    pub set: LineSet,
    pub thin: bool,
    pub ink: [u8; 4],
    pub paper: [u8; 4],
}

impl ShadeLines {
    /// From one line to the next, along an axis of the page: four pixels at
    /// 96 dpi, as in the hatch brushes Windows draws them with.
    pub const PERIOD_PT: f32 = 3.0;

    /// The width of a line in the same direction: half the way to the next
    /// one, a thin one a quarter.
    pub fn width_pt(&self) -> f32 {
        Self::PERIOD_PT / if self.thin { 4.0 } else { 2.0 }
    }

    /// How much of the area is ink, in thousandths.
    fn share(&self) -> u32 {
        match (self.set, self.thin) {
            (LineSet::Cross | LineSet::DiagonalCross, false) => 750,
            (LineSet::Cross | LineSet::DiagonalCross, true) => 438,
            (_, false) => 500,
            (_, true) => 250,
        }
    }
}

/// What an area is painted with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Shade {
    /// Its colour, of lines the average: what text on it stands on.
    pub rgba: [u8; 4],
    pub lines: Option<ShadeLines>,
}

impl From<[u8; 4]> for Shade {
    fn from(rgba: [u8; 4]) -> Self {
        Self { rgba, lines: None }
    }
}

/// `thousandths` of `ink` on `paper`.
fn mix(ink: [u8; 4], paper: [u8; 4], thousandths: u32) -> [u8; 4] {
    let channel = |i: usize| {
        let (ink, paper) = (u32::from(ink[i]), u32::from(paper[i]));
        ((ink * thousandths + paper * (1000 - thousandths) + 500) / 1000) as u8
    };
    [channel(0), channel(1), channel(2), 255]
}

/// What `w:val` draws.
enum Pattern {
    /// The fill alone.
    None,
    /// A share of the pattern's colour, in thousandths.
    Share(u32),
    Lines(LineSet, bool),
}

fn pattern_of(val: &str) -> Pattern {
    use LineSet::*;
    let lines = |name: &str| {
        Some(match name {
            "horzStripe" => Horizontal,
            "vertStripe" => Vertical,
            "reverseDiagStripe" => Falling,
            "diagStripe" => Rising,
            "horzCross" => Cross,
            "diagCross" => DiagonalCross,
            _ => return None,
        })
    };
    if let Some(set) = lines(val) {
        return Pattern::Lines(set, false);
    }
    /* `thinHorzStripe` is `horzStripe` with a capital. */
    if let Some(rest) = val.strip_prefix("thin")
        && let Some(first) = rest.chars().next()
        && let Some(set) = lines(&format!(
            "{}{}",
            first.to_ascii_lowercase(),
            &rest[first.len_utf8()..]
        ))
    {
        return Pattern::Lines(set, true);
    }
    if val == "solid" {
        return Pattern::Share(1000);
    }
    match val
        .strip_prefix("pct")
        .and_then(|n| n.parse::<u32>().ok())
        .filter(|n| *n <= 100)
    {
        /* Word names the eighths by their whole part. */
        Some(n @ (12 | 37 | 62 | 87)) => Pattern::Share(n * 10 + 5),
        Some(n) => Pattern::Share(n * 10),
        None => Pattern::None,
    }
}

impl ShadingPattern {
    /// A plain fill in a colour of the theme.
    pub fn of_theme(fill: ThemeColorRef) -> Self {
        Self {
            val: "clear".to_owned(),
            fill_theme: Some(Box::new(fill)),
            ..Self::default()
        }
    }

    /// A `<w:shd>` whose attributes say no more than its fill: the pattern is
    /// `clear` and names no colour.
    pub fn is_plain(&self) -> bool {
        self.val == "clear"
            && self.color.is_none()
            && self.color_theme.is_none()
            && self.fill_theme.is_none()
    }
}

/// The `<w:shd>` of `patch` over that of `base`, each as its fill and the
/// rest: one element, so what `patch` says replaces the whole of it, and
/// `nil` says nothing.
pub(crate) fn merged<P: AsRef<ShadingPattern>>(
    base: (Option<[u8; 4]>, Option<P>),
    patch: (Option<[u8; 4]>, Option<P>),
) -> (Option<[u8; 4]>, Option<P>) {
    let nil = patch.1.as_ref().is_some_and(|p| p.as_ref().val == "nil");
    let silent = patch.0.is_none() && (patch.1.is_none() || nil);
    if silent && (base.0.is_some() || base.1.is_some()) {
        base
    } else {
        patch
    }
}

impl AsRef<ShadingPattern> for ShadingPattern {
    fn as_ref(&self) -> &ShadingPattern {
        self
    }
}

impl Shade {
    /// What `<w:shd>` paints: `fill` is its `w:fill` ([`NO_COLOR`]: none, on
    /// purpose), `pattern` the rest of what it says. `None` where it says
    /// nothing, so that what is below decides; see [`Self::painted`].
    pub fn of(
        fill: Option<[u8; 4]>,
        pattern: Option<&ShadingPattern>,
        theme: Option<&DocumentTheme>,
    ) -> Option<Shade> {
        let Some(p) = pattern else {
            return fill.map(Shade::from);
        };
        let in_theme = |r: &Option<Box<ThemeColorRef>>, named: Option<[u8; 4]>| {
            crate::theme::color_over(theme, r.as_deref(), named)
        };
        let fill = in_theme(&p.fill_theme, fill);
        let (share, lines) = match pattern_of(&p.val) {
            Pattern::None => return fill.map(Shade::from),
            Pattern::Share(share) => (share, None),
            Pattern::Lines(set, thin) => (0, Some((set, thin))),
        };
        /* Automatic is black for the pattern and white under it. */
        let ink = in_theme(&p.color_theme, p.color).unwrap_or(BLACK);
        let paper = fill.filter(|c| c[3] != 0).unwrap_or(WHITE);
        let Some((set, thin)) = lines else {
            return Some(mix(ink, paper, share).into());
        };
        let lines = ShadeLines {
            set,
            thin,
            ink,
            paper,
        };
        Some(Shade {
            rgba: mix(ink, paper, lines.share()),
            lines: (ink != paper).then_some(lines),
        })
    }

    /// `shade` where it paints something.
    pub fn painted(shade: Option<Shade>) -> Option<Shade> {
        shade.filter(|s| s.rgba[3] != 0)
    }
}

impl ParaProperties {
    /// What stands behind the paragraph, `None` for nothing.
    pub fn shade(&self, theme: Option<&DocumentTheme>) -> Option<Shade> {
        Shade::painted(self.own_shade(theme))
    }

    /// What this `<w:shd>` says, "no fill" included.
    pub(crate) fn own_shade(&self, theme: Option<&DocumentTheme>) -> Option<Shade> {
        Shade::of(self.shading, self.shading_pattern.as_ref(), theme)
    }
}

impl StyleCascade<'_> {
    /// Issue #955 — give `para` the plain fill `color` as its own; `None`
    /// takes the colour away, also one its style gives. A colour picked takes
    /// the place of a pattern, as Word's shading button does it.
    pub(crate) fn set_direct_shading(
        &self,
        para: &mut Paragraph,
        style_defaults: &ParaProperties,
        color: Option<[u8; 4]>,
        theme: Option<&DocumentTheme>,
    ) {
        let own = &mut para.direct_overrides;
        let had = (own.shading.take(), own.shading_pattern.take());
        let inherited = self.resolve(style_defaults, para.style_id.as_deref(), own);
        let inherited = inherited.shade(theme);
        let want = direct_fill(color, inherited);
        let shown = |shade: Option<Shade>| Shade::painted(shade.or(inherited));
        let looks = shown(Shade::of(had.0, had.1.as_ref(), theme));
        (own.shading, own.shading_pattern) = if looks == shown(want.map(Shade::from)) {
            had
        } else {
            (want, None)
        };
        let resolved = self.resolve(
            style_defaults,
            para.style_id.as_deref(),
            &para.direct_overrides,
        );
        para.props.shading = resolved.shading;
        para.props.shading_pattern = resolved.shading_pattern;
    }
}

impl CellProperties {
    /// What the cell's own `<w:shd>` says, "no fill" included.
    pub fn own_shade(&self, theme: Option<&DocumentTheme>) -> Option<Shade> {
        Shade::of(self.shading, self.shading_pattern.as_deref(), theme)
    }

    /// Give the cell the plain fill `color`; `None`: say nothing.
    pub fn set_shading(&mut self, color: Option<[u8; 4]>) {
        self.shading = color;
        self.shading_pattern = None;
    }
}

impl TableStylePart {
    /// What the part's `<w:shd>` says, "no fill" included.
    pub(crate) fn shade(&self, theme: Option<&DocumentTheme>) -> Option<Shade> {
        Shade::of(self.shading, self.shading_pattern.as_deref(), theme)
    }
}

impl BorderStroke {
    /// This line with the colour it is drawn in: a colour of the theme stands
    /// over the one written beside it.
    pub fn in_theme(mut self, theme: Option<&DocumentTheme>) -> Self {
        if let Some(r) = self.color_theme.take() {
            self.color = crate::theme::color_over(theme, Some(&r), self.color);
        }
        self
    }
}

impl CellBorders {
    /// These lines, each with the colour it is drawn in.
    pub fn in_theme(self, theme: Option<&DocumentTheme>) -> Self {
        let line = |s: Option<BorderStroke>| s.map(|s| s.in_theme(theme));
        let CellBorders {
            top,
            left,
            bottom,
            right,
            inside_h,
            inside_v,
            tl2br,
            tr2bl,
        } = self;
        CellBorders {
            top: line(top),
            left: line(left),
            bottom: line(bottom),
            right: line(right),
            inside_h: line(inside_h),
            inside_v: line(inside_v),
            tl2br: line(tl2br),
            tr2bl: line(tr2bl),
        }
    }
}

impl PageBorders {
    /// These lines, each with the colour it is drawn in.
    pub fn in_theme(mut self, theme: Option<&DocumentTheme>) -> Self {
        for edge in [
            &mut self.top,
            &mut self.left,
            &mut self.bottom,
            &mut self.right,
        ] {
            *edge = edge.take().map(|s| s.in_theme(theme));
        }
        self
    }
}

/// The fill a command gives something whose style gives it `inherited`:
/// taking the colour away says so where a style would paint one.
pub(crate) fn direct_fill(want: Option<[u8; 4]>, inherited: Option<Shade>) -> Option<[u8; 4]> {
    let want = want.filter(|c| c[3] != 0);
    want.or_else(|| Shade::painted(inherited).map(|_| NO_COLOR))
}
