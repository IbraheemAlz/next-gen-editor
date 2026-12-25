//! The number (or bullet) of a list item: where it stands, what follows it
//! and how it looks (issues #50 / #819 / #885 / #886).
//!
//! ONE model, Word's: the number is the first thing ON the paragraph's first
//! line, not a box in its margin. That line starts where a paragraph's first
//! line starts (at the start indent, out by a hanging indent, in by a
//! first-line one), and the number stands there as its level says
//! ([`LvlAlign`]): it starts there, is centred there or ends there. Behind it
//! comes what the level's `<w:suff>` says ([`LvlSuffix`]): a tab, which is a
//! tab like any other (rule 8 of [`crate::tabs`]: the hanging indent is one
//! of its stops), a space, or nothing. Then the text. So a number that
//! outgrows its gutter takes its text to the next stop and never stands on
//! it; a centred item keeps its number beside its text, and next to a float
//! the two move together. Everything runs along the READING direction: a
//! right-to-left item is the mirror image.
//!
//! The number is a line of its own ([`MarkerBox::line`]) that the line
//! builder of ordinary text shapes, in the look its caller resolved (the
//! paragraph mark's formatting under the level's own): bidi, faces, characters
//! a face lacks and symbols follow the text's rules, and painters draw it like
//! a line of text. It takes part in the height of the line it stands on. No
//! byte of the paragraph is in it: a caret never enters it.
//!
//! A number that leaves its text no room (no stop in reach, or not one letter
//! fits behind it where the lines below hold more) has the first line to
//! itself, and the text goes on below ([`crate::line_fill`]).

use crate::boxes::{LineBox, MarkerBox, Point, SpanFx, StyleSpan};
use crate::paragraph::{ParagraphConfig, build_line, measure_text, paragraph_bidi};
use engine::numbering::{LvlAlign, LvlSuffix};
use text_pipeline::{Script, ShapingDirection, script_of};

/// What a list item shows in front of its text.
#[derive(Debug, Clone, Default)]
pub struct ListMarker {
    /// What it reads (`"1."`, `"أ)"`, `"•"`). An empty number is one too: what
    /// follows it stays (Word: the text of a level that shows nothing still
    /// starts at the indent).
    pub text: String,
    /// Its look: spans over `text` like a paragraph's over its own; over an
    /// empty text one span of no length. None at all: upright black letters
    /// of [`ParagraphConfig::px_size_for_marker`].
    pub spans: Vec<StyleSpan>,
    pub suffix: LvlSuffix,
    pub align: LvlAlign,
    /// Issue #1288 — the font whose lines the number has
    /// ([`text_pipeline::FontStack::line_metrics`]) where that is not the one
    /// it is drawn in: Word's bullet is a letter of `Symbol`, read here
    /// through that font's table and drawn in the text's.
    pub lines_of: Option<&'static str>,
    /// Issue #1226 — it is the box of a checklist, with a tick in it or
    /// without.
    pub tick: Option<bool>,
}

impl From<String> for ListMarker {
    fn from(text: String) -> Self {
        ListMarker {
            text,
            ..Default::default()
        }
    }
}

impl From<&str> for ListMarker {
    fn from(text: &str) -> Self {
        text.to_string().into()
    }
}

/// Whether `cfg`'s paragraph is an item of a checklist with a tick in its box.
pub(crate) fn is_ticked(cfg: &ParagraphConfig<'_>) -> bool {
    let tick = cfg.marker_text.as_ref().and_then(|marker| marker.tick);
    tick == Some(true)
}

/// The paragraph's number, shaped. [`Self::beside`] puts it on the line.
#[derive(Debug, Clone)]
pub(crate) struct ShapedMarker {
    /// As the line builder made it: not placed yet.
    pub line: LineBox,
    text: String,
    /// How much of the number stands in front of the place where the line
    /// starts, along the reading direction.
    out: f32,
    suffix: LvlSuffix,
    /// The width of a space in the number's look, for a level that puts one
    /// behind it.
    space: f32,
}

/// What the first line's text needs to know of the number in front of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MarkerLead {
    /// Where the number ends, from the line's leading edge.
    pub pen: f32,
    pub suffix: LvlSuffix,
    pub space: f32,
}

impl ShapedMarker {
    /// The number of `cfg`'s paragraph.
    pub(crate) fn of(cfg: &ParagraphConfig<'_>) -> Option<Self> {
        let marker = cfg.marker_text.as_ref()?;
        let spans = look(cfg, marker);
        let own = ParagraphConfig {
            text: &marker.text,
            inline_objects: &[],
            spans: &spans,
            marker_text: None,
            tab_stops_px: &[],
            hyphenation: None,
            ..*cfg
        };
        let mut line = build_line(&own, &paragraph_bidi(&own), 0, marker.text.len());
        if let Some(font) = marker.lines_of {
            for run in &mut line.runs {
                run.metrics_font = Some(font.to_string());
            }
        }
        let space = match (marker.suffix, spans.last()) {
            (LvlSuffix::Space, Some(last)) => {
                let blank = StyleSpan {
                    start: 0,
                    end: 1,
                    ..last.clone()
                };
                measure_text(cfg.fonts, " ", 0, &[blank], cfg.base_direction, &[], None)
            }
            _ => 0.0,
        };
        Some(ShapedMarker {
            text: marker.text.clone(),
            out: line.width * marker.align.share_in_front(),
            suffix: marker.suffix,
            space,
            line,
        })
    }

    pub(crate) fn lead(&self) -> MarkerLead {
        MarkerLead {
            pen: self.line.width - self.out,
            suffix: self.suffix,
            space: self.space,
        }
    }

    /// The number on `first`, the paragraph's finished first line, whose text
    /// starts `lead` behind the place where the line does. An empty number
    /// draws nothing.
    pub(crate) fn beside(
        self,
        first: &LineBox,
        lead: f32,
        direction: ShapingDirection,
    ) -> Option<MarkerBox> {
        if self.text.is_empty() {
            return None;
        }
        let x = match direction {
            ShapingDirection::Ltr => first.origin.x - lead - self.out,
            ShapingDirection::Rtl => {
                first.origin.x + first.width + lead + self.out - self.line.width
            }
        };
        Some(MarkerBox {
            line: LineBox {
                origin: Point {
                    x,
                    y: first.origin.y,
                },
                baseline: first.baseline,
                height: first.height,
                spare: first.spare,
                ..self.line
            },
            text: self.text,
        })
    }
}

/// The spans the number is shaped with.
///
/// Digits and signs belong to no script. In a right-to-left item they take the
/// Arabic face of the text around them, unless the look names a family of its
/// own; a number of Latin letters is Latin text there too.
fn look(cfg: &ParagraphConfig<'_>, marker: &ListMarker) -> Vec<StyleSpan> {
    let mut spans = marker.spans.clone();
    if spans.is_empty() {
        spans.push(plain(marker.text.len() as u32, cfg.px_size_for_marker));
    }
    let latin = |c: char| script_of(c) == Script::Latin;
    if cfg.base_direction == ShapingDirection::Ltr || marker.text.contains(latin) {
        return spans;
    }
    let Some((arabic, ..)) = cfg.fonts.resolve(Script::Arabic, None, false, false) else {
        return spans;
    };
    /* One whose measures are known is a font too (#1288). */
    let named = |family: &Option<String>| {
        let family = family.as_deref();
        let found = |f| {
            cfg.fonts
                .resolve_detailed(Script::Common, Some(f), false, false)
        };
        let known = |r: text_pipeline::Resolved| r.matched.is_some() || r.metrics_id.is_some();
        family.and_then(found).is_some_and(known)
    };
    for span in &mut spans {
        let twin = span.cs.as_mut().map(|cs| &mut cs.font_family);
        for family in std::iter::once(&mut span.font_family).chain(twin) {
            if !named(family) {
                *family = Some(arabic.clone());
            }
        }
    }
    spans
}

/// A span over `len` bytes that says nothing but its size.
fn plain(len: u32, px_size: f32) -> StyleSpan {
    StyleSpan {
        start: 0,
        end: len,
        px_size,
        color: [0, 0, 0, 255],
        bold: false,
        italic: false,
        underline: engine::UnderlineStyle::None,
        strike: false,
        bg_color: None,
        font_family: None,
        caps_transform: false,
        baseline_shift_px: 0.0,
        cs: None,
        fx: SpanFx::default(),
    }
}

#[cfg(test)]
#[path = "marker_tests.rs"]
mod tests;
