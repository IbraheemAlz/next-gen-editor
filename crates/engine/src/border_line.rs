//! Issue #487 — the `ST_Border` line styles (ECMA-376 Part 1 §17.18.2),
//! classified ONCE.
//!
//! [`BorderStyle`] keeps the four common values as variants and every
//! other `w:val` token verbatim in `Other` (the model's round-trip
//! contract). Everything that needs to know what a token MEANS — the
//! border painter (`layout::border_paint`, shared by the display list
//! and the PDF exporter), the `.docx` readers' token spelling and the
//! page-border artwork detection — asks [`BorderStyle::line`] /
//! [`BorderLine::from_token`] instead of keeping its own list.
//!
//! A token that is not one of the line styles below is an ARTWORK
//! border (`apples`, `babyPacifier`, … — §17.18.2 lists about 160):
//! [`BorderLine::Art`].

use crate::BorderStyle;

/// The gap between the lines of a thin / thick compound border.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BorderGap {
    Small,
    Medium,
    Large,
}

/// What a border edge's `w:val` draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BorderLine {
    /// `none` / `nil` — nothing.
    None,
    /// `single`.
    Single,
    /// `thick` — one line (the width is the stroke's own `w:sz`).
    Thick,
    /// `double` — two equal lines.
    Double,
    /// `triple` — three equal lines.
    Triple,
    Dotted,
    /// `dashed` — dashes with large gaps.
    Dashed,
    /// `dashSmallGap` — dashes with small gaps.
    DashSmallGap,
    DotDash,
    DotDotDash,
    DashDotStroked,
    /// `thinThick*Gap` — a thick line, then a thin one, read from the top
    /// down or from the left to the right on every side (the two names say
    /// it the other way round; Word's page rendering decides, issue #644).
    ThinThick(BorderGap),
    /// `thickThin*Gap` — a thin line, then a thick one, in that order.
    ThickThin(BorderGap),
    /// `thinThickThin*Gap` — a thick line between two thin ones.
    ThinThickThin(BorderGap),
    Wave,
    DoubleWave,
    ThreeDEmboss,
    ThreeDEngrave,
    Outset,
    Inset,
    /// An artwork border (`w:val` names one of Word's picture borders).
    Art,
}

/// Every line style with its canonical `ST_Border` spelling. Art
/// borders are not listed: anything missing here is artwork.
const LINE_TOKENS: &[(&str, BorderLine)] = {
    use BorderGap::{Large, Medium, Small};
    use BorderLine::*;
    &[
        ("nil", None),
        ("none", None),
        ("single", Single),
        ("thick", Thick),
        ("double", Double),
        ("triple", Triple),
        ("dotted", Dotted),
        ("dashed", Dashed),
        ("dashSmallGap", DashSmallGap),
        ("dotDash", DotDash),
        ("dotDotDash", DotDotDash),
        ("dashDotStroked", DashDotStroked),
        ("thinThickSmallGap", ThinThick(Small)),
        ("thickThinSmallGap", ThickThin(Small)),
        ("thinThickThinSmallGap", ThinThickThin(Small)),
        ("thinThickMediumGap", ThinThick(Medium)),
        ("thickThinMediumGap", ThickThin(Medium)),
        ("thinThickThinMediumGap", ThinThickThin(Medium)),
        ("thinThickLargeGap", ThinThick(Large)),
        ("thickThinLargeGap", ThickThin(Large)),
        ("thinThickThinLargeGap", ThinThickThin(Large)),
        ("wave", Wave),
        ("doubleWave", DoubleWave),
        ("threeDEmboss", ThreeDEmboss),
        ("threeDEngrave", ThreeDEngrave),
        ("outset", Outset),
        ("inset", Inset),
    ]
};

impl BorderLine {
    /// The `w:val` of every line style.
    pub fn tokens() -> impl Iterator<Item = &'static str> {
        LINE_TOKENS.iter().map(|&(token, _)| token)
    }

    /// The `w:val` of this line style; artwork has none of its own.
    pub fn token(self) -> &'static str {
        let mut named = LINE_TOKENS.iter().rev();
        named
            .find(|(_, line)| *line == self)
            .map_or("single", |&(token, _)| token)
    }

    /// The line style a `w:val` token names, matched without regard to
    /// case (a pre-#487 `.docx` read stored the tokens lowercased), or
    /// `None` for a token that is not a line style (an artwork border).
    pub fn from_token(token: &str) -> Option<BorderLine> {
        let token = token.trim();
        LINE_TOKENS
            .iter()
            .find(|(t, _)| t.eq_ignore_ascii_case(token))
            .map(|&(_, line)| line)
    }

    /// The canonical `ST_Border` spelling of a line-style token, or
    /// `None` for an artwork token.
    pub fn canonical_token(token: &str) -> Option<&'static str> {
        let token = token.trim();
        LINE_TOKENS
            .iter()
            .find(|(t, _)| t.eq_ignore_ascii_case(token))
            .map(|&(t, _)| t)
    }
}

impl BorderStyle {
    /// The model's style for a `w:val` token: `none` / `nil` (any case)
    /// is [`BorderStyle::None`], the four common styles their variants,
    /// any other line style `Other` in its canonical spelling, and an
    /// artwork name `Other` exactly as written (trimmed) — so a
    /// regenerated `<w:pBdr>` / `<w:pgBorders>` writes a valid
    /// `ST_Border` value back.
    pub fn from_token(token: &str) -> BorderStyle {
        let token = token.trim();
        match BorderLine::from_token(token) {
            Some(BorderLine::None) => BorderStyle::None,
            Some(BorderLine::Single) => BorderStyle::Single,
            Some(BorderLine::Double) => BorderStyle::Double,
            Some(BorderLine::Dotted) => BorderStyle::Dotted,
            Some(BorderLine::Dashed) => BorderStyle::Dashed,
            Some(_) => BorderStyle::Other(
                BorderLine::canonical_token(token)
                    .unwrap_or(token)
                    .to_string(),
            ),
            Option::None => BorderStyle::Other(token.to_string()),
        }
    }

    /// The `w:val` token the writer emits: the variant's spelling, an
    /// `Other` line style in its canonical spelling (whatever case the
    /// model holds), an artwork name verbatim.
    pub fn token(&self) -> &str {
        match self {
            BorderStyle::Single => "single",
            BorderStyle::Double => "double",
            BorderStyle::Dotted => "dotted",
            BorderStyle::Dashed => "dashed",
            BorderStyle::None => "none",
            BorderStyle::Other(o) => BorderLine::canonical_token(o).unwrap_or(o.as_str()),
        }
    }

    /// What this style draws.
    pub fn line(&self) -> BorderLine {
        match self {
            BorderStyle::Single => BorderLine::Single,
            BorderStyle::Double => BorderLine::Double,
            BorderStyle::Dotted => BorderLine::Dotted,
            BorderStyle::Dashed => BorderLine::Dashed,
            BorderStyle::None => BorderLine::None,
            BorderStyle::Other(o) => BorderLine::from_token(o).unwrap_or(BorderLine::Art),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_token_round_trips_through_the_model_in_its_canonical_spelling() {
        for &(token, line) in LINE_TOKENS {
            for spelling in [token.to_string(), token.to_ascii_lowercase()] {
                let style = BorderStyle::from_token(&spelling);
                assert_eq!(style.line(), line, "{spelling}");
                let back = style.token();
                if line == BorderLine::None {
                    assert_eq!(back, "none");
                } else {
                    assert_eq!(back, token, "{spelling} writes back canonically");
                }
            }
        }
    }

    #[test]
    fn a_pre_487_lowercased_token_still_classifies_and_writes_canonically() {
        let style = BorderStyle::Other("thinthicksmallgap".into());
        assert_eq!(style.line(), BorderLine::ThinThick(BorderGap::Small));
        assert_eq!(style.token(), "thinThickSmallGap");
    }

    #[test]
    fn artwork_names_keep_their_spelling_and_classify_as_art() {
        let style = BorderStyle::from_token(" babyPacifier ");
        assert_eq!(style, BorderStyle::Other("babyPacifier".into()));
        assert_eq!(style.line(), BorderLine::Art);
        assert_eq!(style.token(), "babyPacifier");
    }

    #[test]
    fn the_four_variants_and_none_map_to_their_variants() {
        assert_eq!(BorderStyle::from_token("Single"), BorderStyle::Single);
        assert_eq!(BorderStyle::from_token("double"), BorderStyle::Double);
        assert_eq!(BorderStyle::from_token("DOTTED"), BorderStyle::Dotted);
        assert_eq!(BorderStyle::from_token("dashed"), BorderStyle::Dashed);
        assert_eq!(BorderStyle::from_token("nil"), BorderStyle::None);
        assert_eq!(BorderStyle::from_token("none"), BorderStyle::None);
    }
}
