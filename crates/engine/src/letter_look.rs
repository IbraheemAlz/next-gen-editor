//! Issues #1208 / #912: what is drawn AT letters, besides their face and
//! colour: which line stands under them ([`UnderlineStyle`], every kind the
//! file format names) and in which colour, a double line through them, a box
//! around them, a mark on each of them, and the four old effects of Word's
//! Font dialog.
//!
//! How each looks on the page is `layout::letter_paint`'s business, the one
//! place both painters ask.

use crate::border_line::BorderLine;
use crate::text_ground::{AUTOMATIC, painted};
use crate::{BorderStroke, BorderStyle, DocumentTheme, SpanStyle, ThemeColorRef, UnderlineStyle};
use serde::{Deserialize, Serialize};

/// A kind of underline in every language that has a name for it: `w:val`
/// (`ST_Underline`, ECMA-376 17.18.99), the `Kul` of a `.doc` ([MS-DOC]
/// 2.9.135), Word's word in the HTML it writes (`text-underline`), the web's
/// (`text-decoration-style`).
struct Kind(UnderlineStyle, &'static str, u8, &'static str, &'static str);

/// The names whose first letters are another one's stand in front of it.
const KINDS: [Kind; 18] = {
    use UnderlineStyle as U;
    [
        Kind(U::None, "none", 0x00, "none", "solid"),
        Kind(U::Single, "single", 0x01, "single", "solid"),
        Kind(U::Words, "words", 0x02, "words", "solid"),
        Kind(U::Double, "double", 0x03, "double", "double"),
        Kind(U::Dotted, "dotted", 0x04, "dotted", "dotted"),
        Kind(U::Thick, "thick", 0x06, "thick", "solid"),
        Kind(U::Dashed, "dash", 0x07, "dash", "dashed"),
        Kind(U::DotDash, "dotDash", 0x09, "dot-dash", "dashed"),
        Kind(U::DotDotDash, "dotDotDash", 0x0A, "dot-dot-dash", "dashed"),
        Kind(U::Wavy, "wave", 0x0B, "wave", "wavy"),
        Kind(
            U::DottedHeavy,
            "dottedHeavy",
            0x14,
            "dotted-heavy",
            "dotted",
        ),
        Kind(U::DashedHeavy, "dashedHeavy", 0x17, "dash-heavy", "dashed"),
        Kind(
            U::DotDashHeavy,
            "dashDotHeavy",
            0x19,
            "dot-dash-heavy",
            "dashed",
        ),
        Kind(
            U::DotDotDashHeavy,
            "dashDotDotHeavy",
            0x1A,
            "dot-dot-dash-heavy",
            "dashed",
        ),
        Kind(U::WavyHeavy, "wavyHeavy", 0x1B, "wavy-heavy", "wavy"),
        Kind(U::DashLong, "dashLong", 0x27, "dash-long", "dashed"),
        Kind(U::WavyDouble, "wavyDouble", 0x2B, "wavy-double", "wavy"),
        Kind(
            U::DashLongHeavy,
            "dashLongHeavy",
            0x37,
            "dash-long-heavy",
            "dashed",
        ),
    ]
};

/// What repeats along a line under text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinePattern {
    Solid,
    Dots,
    Dashes,
    LongDashes,
    DotDash,
    DotDotDash,
    Wave,
}

impl UnderlineStyle {
    /// Every kind, "none" first.
    pub fn all() -> impl Iterator<Item = UnderlineStyle> {
        KINDS.iter().map(|k| k.0)
    }

    fn kind(self) -> &'static Kind {
        /* Every kind is in the table: `every_kind_has_its_names`. */
        KINDS.iter().find(|k| k.0 == self).unwrap_or(&KINDS[1])
    }

    /// `w:val`.
    pub fn token(self) -> &'static str {
        self.kind().1
    }

    /// The kind a `w:val` names; one nobody knows is a single line.
    pub fn from_token(token: &str) -> UnderlineStyle {
        let token = token.trim();
        let kind = KINDS.iter().find(|k| k.1.eq_ignore_ascii_case(token));
        kind.map_or(UnderlineStyle::Single, |k| k.0)
    }

    /// The kind a `Kul` stands for; one the specification does not list is a
    /// single line.
    pub fn from_kul(kul: u8) -> UnderlineStyle {
        let kind = KINDS.iter().find(|k| k.2 == kul);
        kind.map_or(UnderlineStyle::Single, |k| k.0)
    }

    /// Word's and the web's name in HTML.
    pub(crate) fn css_words(self) -> (&'static str, &'static str) {
        let k = self.kind();
        (k.3, k.4)
    }

    /// The kind Word's `text-underline` names.
    pub(crate) fn from_css_word(word: &str) -> Option<UnderlineStyle> {
        let kind = KINDS.iter().find(|k| k.3.eq_ignore_ascii_case(word));
        kind.map(|k| k.0)
    }

    /// What repeats along the line, whether it is drawn twice as thick, and
    /// whether there are two of it. `None`: nothing is drawn.
    pub fn drawn(self) -> Option<(LinePattern, bool, bool)> {
        use LinePattern as P;
        use UnderlineStyle as U;
        Some(match self {
            U::None => return None,
            U::Single | U::Words => (P::Solid, false, false),
            U::Double => (P::Solid, false, true),
            U::Thick => (P::Solid, true, false),
            U::Dotted => (P::Dots, false, false),
            U::DottedHeavy => (P::Dots, true, false),
            U::Dashed => (P::Dashes, false, false),
            U::DashedHeavy => (P::Dashes, true, false),
            U::DashLong => (P::LongDashes, false, false),
            U::DashLongHeavy => (P::LongDashes, true, false),
            U::DotDash => (P::DotDash, false, false),
            U::DotDashHeavy => (P::DotDash, true, false),
            U::DotDotDash => (P::DotDotDash, false, false),
            U::DotDotDashHeavy => (P::DotDotDash, true, false),
            U::Wavy => (P::Wave, false, false),
            U::WavyHeavy => (P::Wave, true, false),
            U::WavyDouble => (P::Wave, false, true),
        })
    }
}

/// `<w:em>`: the mark that stands on (or under) every letter of a run.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum EmphasisMark {
    /// Said to have none, over what a style gives.
    #[default]
    None,
    Dot,
    Comma,
    Circle,
    UnderDot,
}

impl EmphasisMark {
    /// By `kcd`, the operand of a `.doc`'s `sprmCKcd`.
    const ALL: [(EmphasisMark, &'static str); 5] = [
        (EmphasisMark::None, "none"),
        (EmphasisMark::Dot, "dot"),
        (EmphasisMark::Comma, "comma"),
        (EmphasisMark::Circle, "circle"),
        (EmphasisMark::UnderDot, "underDot"),
    ];

    pub fn token(self) -> &'static str {
        Self::ALL[self as usize].1
    }

    /// The mark a `w:val` (`ST_Em`) names.
    pub fn from_token(token: &str) -> Option<EmphasisMark> {
        let named = |(_, t): &&(EmphasisMark, &str)| t.eq_ignore_ascii_case(token.trim());
        Self::ALL.iter().find(named).map(|&(mark, _)| mark)
    }

    pub fn from_kcd(kcd: u8) -> Option<EmphasisMark> {
        Self::ALL.get(usize::from(kcd)).map(|&(mark, _)| mark)
    }
}

/// How the letters themselves are drawn, of the four effects one run may ask
/// for: relief shows alone, a shadow may lie behind an outline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LetterEffect {
    #[default]
    Plain,
    Outline,
    Shadow,
    OutlineShadow,
    Emboss,
    Imprint,
}

/// See the module docs. Every field folds like [`SpanStyle::bold`]: `None`
/// leaves it to the level below, a set value replaces it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct LetterLook {
    /// `<w:u w:color>`; [`AUTOMATIC`] is the colour of the text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_color: Option<[u8; 4]>,
    /// Its colour of the theme, which stands over that. The two are one
    /// property.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_color_theme: Option<Box<ThemeColorRef>>,
    /// `<w:dstrike/>`. No toggle in a style, unlike `<w:strike/>`
    /// (ECMA-376 17.7.3); a run shows one of the two.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub double_strike: Option<bool>,
    /// `<w:bdr>`: the box around the text, one with the runs beside it that
    /// have the same.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border: Option<Box<BorderStroke>>,
    /// `<w:em>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emphasis: Option<EmphasisMark>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emboss: Option<bool>,
    /// `<w:imprint/>`, Word's "Engrave".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imprint: Option<bool>,
}

impl LetterLook {
    /// Nothing set (what serde skips, so older snapshots stay as they are).
    pub fn is_unset(&self) -> bool {
        *self == Self::default()
    }

    /// Whether this level says which colour the line under the text has.
    pub fn says_line_color(&self) -> bool {
        self.line_color.is_some() || self.line_color_theme.is_some()
    }

    /// `patch` laid over this level.
    pub fn merged_with(self, patch: Self) -> Self {
        let (line_color, line_color_theme) = if patch.says_line_color() {
            (patch.line_color, patch.line_color_theme)
        } else {
            (self.line_color, self.line_color_theme)
        };
        Self {
            line_color,
            line_color_theme,
            double_strike: patch.double_strike.or(self.double_strike),
            border: patch.border.or(self.border),
            emphasis: patch.emphasis.or(self.emphasis),
            outline: patch.outline.or(self.outline),
            shadow: patch.shadow.or(self.shadow),
            emboss: patch.emboss.or(self.emboss),
            imprint: patch.imprint.or(self.imprint),
        }
    }

    /// What these values set beyond a style that gives `given`: a value the
    /// style gives too is not the run's own.
    pub(crate) fn beyond(self, given: &Self) -> Self {
        fn own<T: PartialEq>(value: Option<T>, given: &Option<T>) -> Option<T> {
            if value == *given { None } else { value }
        }
        let same_line = (self.line_color, &self.line_color_theme)
            == (given.line_color, &given.line_color_theme);
        let (line_color, line_color_theme) = if same_line {
            (None, None)
        } else {
            (self.line_color, self.line_color_theme)
        };
        Self {
            line_color,
            line_color_theme,
            double_strike: own(self.double_strike, &given.double_strike),
            border: own(self.border, &given.border),
            emphasis: own(self.emphasis, &given.emphasis),
            outline: own(self.outline, &given.outline),
            shadow: own(self.shadow, &given.shadow),
            emboss: own(self.emboss, &given.emboss),
            imprint: own(self.imprint, &given.imprint),
        }
    }

    /// Every property spelled, what no level names as off.
    pub(crate) fn spell_out(&mut self) {
        if !self.says_line_color() {
            self.line_color = Some(AUTOMATIC);
        }
        self.border.get_or_insert_with(|| Box::new(no_border()));
        self.emphasis.get_or_insert(EmphasisMark::None);
        for flag in [
            &mut self.double_strike,
            &mut self.outline,
            &mut self.shadow,
            &mut self.emboss,
            &mut self.imprint,
        ] {
            flag.get_or_insert(false);
        }
    }

    /// Only what is drawn of it, its colours out of the theme.
    pub(crate) fn drawn(self, theme: Option<&DocumentTheme>) -> Self {
        let on = |flag: Option<bool>| flag.filter(|on| *on);
        let border = self.box_line().cloned();
        let color = self.line_color_theme.as_deref();
        Self {
            line_color: crate::theme::color_over(theme, color, painted(self.line_color)),
            line_color_theme: None,
            double_strike: on(self.double_strike),
            border: border.map(|line| Box::new(line.in_theme(theme))),
            emphasis: self.emphasis.filter(|mark| *mark != EmphasisMark::None),
            outline: on(self.outline),
            shadow: on(self.shadow),
            emboss: on(self.emboss),
            imprint: on(self.imprint),
        }
    }

    /// The box that is drawn.
    pub fn box_line(&self) -> Option<&BorderStroke> {
        let line = self.border.as_deref()?;
        (line.style.line() != BorderLine::None).then_some(line)
    }

    /// What the effects make of the letters.
    pub fn effect(&self) -> LetterEffect {
        let on = |flag: Option<bool>| flag == Some(true);
        if on(self.emboss) {
            LetterEffect::Emboss
        } else if on(self.imprint) {
            LetterEffect::Imprint
        } else {
            match (on(self.outline), on(self.shadow)) {
                (true, true) => LetterEffect::OutlineShadow,
                (true, false) => LetterEffect::Outline,
                (false, true) => LetterEffect::Shadow,
                (false, false) => LetterEffect::Plain,
            }
        }
    }
}

/// `<w:bdr w:val="none">`: no box, whatever a style says.
pub fn no_border() -> BorderStroke {
    BorderStroke {
        style: BorderStyle::None,
        ..BorderStroke::default()
    }
}

/// The line a `<w:bdr>` says, out of its bytes.
fn box_of(tag: &str) -> Option<BorderStroke> {
    let attr = |name| crate::xml_attr(tag, name);
    let number = |name| attr(name).and_then(|v| v.trim().parse::<u16>().ok());
    let on = |name| attr(name).is_some_and(|v| !matches!(v.as_str(), "0" | "false" | "off"));
    let rgb = attr("w:color").and_then(|v| {
        let n = u32::from_str_radix(v.trim(), 16).ok()?;
        let [_, r, g, b] = n.to_be_bytes();
        (v.trim().len() == 6).then_some([r, g, b, 255])
    });
    Some(BorderStroke {
        style: BorderStyle::from_token(&attr("w:val")?),
        size_eighth_pt: number("w:sz").unwrap_or(4),
        color: rgb,
        space_pt: number("w:space"),
        shadow: on("w:shadow"),
        frame: on("w:frame"),
        color_theme: attr("w:themeColor").map(|color| {
            Box::new(ThemeColorRef {
                color,
                tint: attr("w:themeTint"),
                shade: attr("w:themeShade"),
            })
        }),
    })
}

impl SpanStyle {
    /// The elements of [`LetterLook`] out of the grab bag, where a snapshot
    /// from before the fields holds them.
    pub fn lift_letters(&mut self) {
        let Some(bag) = self.grab_bag.as_deref_mut() else {
            return;
        };
        let l = &mut self.letters;
        bag.fragments.retain(|f| {
            let Some(tag) = std::str::from_utf8(f).ok().filter(|t| t.starts_with('<')) else {
                return true;
            };
            let name = tag[1..].split(['/', '>', ' ', '\t', '\r', '\n']).next();
            let name = name.unwrap_or_default();
            let on = || Some(crate::toggle_fragment_on(f, name.as_bytes()));
            match name {
                "w:dstrike" => l.double_strike = on(),
                "w:outline" => l.outline = on(),
                "w:shadow" => l.shadow = on(),
                "w:emboss" => l.emboss = on(),
                "w:imprint" => l.imprint = on(),
                "w:em" => {
                    let mark = crate::xml_attr(tag, "w:val");
                    let Some(mark) = mark.and_then(|v| EmphasisMark::from_token(&v)) else {
                        return true;
                    };
                    l.emphasis = Some(mark);
                }
                "w:bdr" => {
                    let Some(mut line) = box_of(tag) else {
                        return true;
                    };
                    crate::border_bounds::repair_text_box_line(&mut line);
                    l.border = Some(Box::new(line));
                }
                _ => return true,
            }
            false
        });
        if bag.is_empty() {
            self.grab_bag = None;
        }
    }

    /// The colour of the line under the text; `None`: the text's own.
    pub fn resolve_line_color(&self, theme: Option<&DocumentTheme>) -> Option<[u8; 4]> {
        let l = &self.letters;
        crate::theme::color_over(theme, l.line_color_theme.as_deref(), painted(l.line_color))
    }

    /// The line through the text, as a person changes it: one line and a
    /// double one take each other's place (Word's two boxes in the Font
    /// dialog). `self` is a patch.
    pub fn with_one_strike(mut self) -> SpanStyle {
        if self.strike == Some(true) {
            self.letters.double_strike.get_or_insert(false);
        } else if self.letters.double_strike == Some(true) {
            self.strike.get_or_insert(false);
        }
        self
    }
}

#[cfg(test)]
#[path = "letter_look_tests.rs"]
mod tests;
