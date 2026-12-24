//! What stands behind text, and the colour of text that names none (issues
//! #1026 / #1019).
//!
//! A run has TWO colours behind it: the highlighter's (`<w:highlight>`,
//! [`SpanStyle::highlight`], one of [`HIGHLIGHT_COLORS`]) and its shading
//! (`<w:shd>`, [`SpanStyle::bg_color`], any colour). They cascade apart, each
//! can say "none" over what a style gives ([`NO_COLOR`]), and where both show
//! the highlight lies on top: a run with yellow shading that says "no
//! highlight" stays yellow, a green highlight over it is green.
//!
//! Text without a colour of its own is black, or white where it stands on
//! something dark ([`automatic_text_color`]). What it stands on is the nearest
//! shading: the run's, the paragraph's, the cell's, the text box's, the page's.
//! A highlight does not count: text on a yellow highlight in a black cell stays
//! white. Text can also SAY so (issue #1070): [`AUTOMATIC`], `w:val="auto"` in
//! the file, switches off the colour a style gives.
//!
//! Measured on the pages of Word for the web, 2026-12-24; the page colour was
//! not measured.

use crate::{
    BlockPath, DocumentTree, ParaProperties, Paragraph, PathStep, SpanStyle, StyleCascade,
};

/// A colour that says "none": it covers what a style gives and paints nothing.
pub const NO_COLOR: [u8; 4] = [0; 4];

/// The text colour that says "automatic" ([`SpanStyle::color`]): it covers what
/// a style gives and names no colour itself. Ask [`SpanStyle::named_color`]
/// what a style's text is painted in, never the field.
pub const AUTOMATIC: [u8; 4] = NO_COLOR;

/// The text colour a tool set: any transparent one is [`AUTOMATIC`].
pub fn text_color(color: [u8; 4]) -> [u8; 4] {
    painted(Some(color)).unwrap_or(AUTOMATIC)
}

/// The highlighter's colours, by their `ST_HighlightColor` names ([MS-DOC]
/// 2.9.119 `Ico` has the values).
pub const HIGHLIGHT_COLORS: [(&str, [u8; 3]); 16] = [
    ("yellow", [255, 255, 0]),
    ("green", [0, 255, 0]),
    ("cyan", [0, 255, 255]),
    ("magenta", [255, 0, 255]),
    ("blue", [0, 0, 255]),
    ("red", [255, 0, 0]),
    ("darkBlue", [0, 0, 128]),
    ("darkCyan", [0, 128, 128]),
    ("darkGreen", [0, 128, 0]),
    ("darkMagenta", [128, 0, 128]),
    ("darkRed", [128, 0, 0]),
    ("darkYellow", [128, 128, 0]),
    ("darkGray", [128, 128, 128]),
    ("lightGray", [192, 192, 192]),
    ("black", [0, 0, 0]),
    ("white", [255, 255, 255]),
];

/// The colour the highlight `name` paints: [`NO_COLOR`] for "none", `None` for
/// a name Word does not have.
pub fn highlight_color(name: &str) -> Option<[u8; 4]> {
    let name = name.trim();
    if name.eq_ignore_ascii_case("none") {
        return Some(NO_COLOR);
    }
    HIGHLIGHT_COLORS
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
        .map(|(_, [r, g, b])| [*r, *g, *b, 255])
}

/// The name of a colour the highlighter has.
pub fn highlight_name([r, g, b, a]: [u8; 4]) -> Option<&'static str> {
    HIGHLIGHT_COLORS
        .iter()
        .find(|(_, rgb)| a != 0 && *rgb == [r, g, b])
        .map(|(name, _)| *name)
}

/// `color` where it paints something.
fn painted(color: Option<[u8; 4]>) -> Option<[u8; 4]> {
    color.filter(|&[_, _, _, alpha]| alpha != 0)
}

/// The colour text without one of its own has on `ground` (`None`: white
/// paper): white on a colour whose luma, `0.299 R + 0.587 G + 0.114 B`, is
/// under 60, else black. That is Word's line: `3B3B3B` takes white text and
/// `3C3C3C` black, `C00000` (57.4) white and `E00000` (67) black.
pub fn automatic_text_color(ground: Option<[u8; 4]>) -> [u8; 4] {
    let dark = painted(ground).is_some_and(|[r, g, b, _]| {
        299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b) < 60_000
    });
    if dark {
        [255, 255, 255, 255]
    } else {
        [0, 0, 0, 255]
    }
}

impl SpanStyle {
    /// The colour the text says for itself (`w:val`); `None` where it says
    /// nothing or "automatic". [`Self::resolve_color`] knows the theme too.
    pub fn named_color(&self) -> Option<[u8; 4]> {
        painted(self.color)
    }

    /// Whether this level says something about the text's colour, be it
    /// "automatic".
    pub fn says_color(&self) -> bool {
        self.color.is_some() || self.color_theme.is_some()
    }

    /// The colour behind the text: the highlight, else the run's shading.
    pub fn shading(&self) -> Option<[u8; 4]> {
        painted(self.highlight).or(self.fill())
    }

    /// The run's own shading, what its text stands on.
    pub fn fill(&self) -> Option<[u8; 4]> {
        painted(self.bg_color)
    }

    /// This style with what the highlight tool puts behind the text: one of
    /// Word's colours is a highlight, as Word writes it; any other colour has
    /// no name there and is shading; a transparent one takes both away.
    pub fn with_color_behind(mut self, color: Option<[u8; 4]>) -> Self {
        let Some(color) = color else { return self };
        if painted(Some(color)).is_none() {
            self.highlight = Some(NO_COLOR);
            self.bg_color = Some(NO_COLOR);
        } else if highlight_name(color).is_some() {
            self.highlight = Some(color);
        } else {
            self.highlight = Some(NO_COLOR);
            self.bg_color = Some(color);
        }
        self
    }
}

impl ParaProperties {
    /// The colour the paragraph's shading paints. [`Self::shading`] can say
    /// "none" too, over the colour of its style.
    pub fn fill(&self) -> Option<[u8; 4]> {
        painted(self.shading)
    }
}

impl StyleCascade<'_> {
    /// Issue #217 — colour the paragraph itself. `None` is no colour: said
    /// out loud where its style has one, for a paragraph that says nothing
    /// shows the style's. A new fill keeps the pattern the paragraph draws
    /// over it (issue #419).
    pub fn set_direct_shading(
        &self,
        para: &mut Paragraph,
        style_defaults: &ParaProperties,
        color: Option<[u8; 4]>,
    ) {
        let style = para.style_id.as_deref();
        let own = &mut para.direct_overrides;
        own.shading = color;
        if color.is_none() {
            own.shading_pattern = None;
            let inherited = self.para(style_defaults, style);
            if inherited.fill().is_some() || inherited.shading_pattern.is_some() {
                own.shading = Some(NO_COLOR);
            }
        }
        let shown = self.resolve(style_defaults, style, own);
        para.props.shading = shown.shading;
        para.props.shading_pattern = shown.shading_pattern;
    }
}

impl DocumentTree {
    /// What the text of the paragraph at `path` stands on where its run has no
    /// shading: the paragraph's own, else that of the innermost cell around it
    /// that has one. `None` for paper (the page's colour, a text box's fill are
    /// their owners' to say).
    pub fn text_ground_at(&self, path: &BlockPath) -> Option<[u8; 4]> {
        let own = self.paragraph_at_path(path).and_then(|p| p.props.fill());
        let cell = |at: usize| {
            let PathStep::Cell { row, col } = path.steps[at] else {
                return None;
            };
            let table = self.table_at_path(&BlockPath {
                steps: path.steps[..at].to_vec(),
            })?;
            let styles = &self.table_styles;
            painted(crate::resolve_cell_shading(
                table,
                row as usize,
                col as usize,
                styles,
            ))
        };
        own.or_else(|| (0..path.steps.len()).rev().find_map(cell))
    }
}

#[cfg(test)]
#[path = "text_ground_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "text_color_tests.rs"]
mod color_tests;
