//! Issue #928 — the separator between the text of a page and its notes.
//!
//! In Word it is a paragraph of its own (the notes part's stories of
//! `w:type="separator"` and `"continuationSeparator"`, ECMA-376 §17.11.23)
//! whose text is a line (§17.3.3.23, §17.3.3.1). So the paragraph's formatting
//! says how much room it takes and on which side the line stands. Measured on
//! Word's pages: the line is 2 inches long and stands a fixed way above the
//! baseline of its paragraph's line ([`note_rule_rise`]). Over a note that goes
//! on from the page before it is as wide as the text.

use engine::NoteKind;

/// How long the line is, where the column is not narrower.
const RULE_LENGTH_PT: f32 = 144.0;
/// How far it stands above the end of its paragraph's line: 1.6 pt above the
/// baseline, below which a line of 10 pt text has 2.3 pt.
const RULE_RISE_PT: f32 = 3.9;
const ABOVE_BASELINE_PT: f32 = 1.6;
/// How thick it is (not measured: ours since issue #80).
const RULE_WIDTH_PT: f32 = 0.75;

/// How far above the end of its paragraph's line the rule stands, in points;
/// `exact`: the height of a line of "exactly" so many, a fifth of which lies
/// below the baseline. Measured (issue #931): against an ordinary line the rule
/// is 1.5 pt lower in one of exactly 4 pt, as high in one of 12, 2.8 pt higher
/// in one of 24.
pub fn note_rule_rise(exact: Option<f32>) -> f32 {
    exact.map_or(RULE_RISE_PT, |height| ABOVE_BASELINE_PT + height * 0.2)
}

/// One separator paragraph, in layout units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteSeparator {
    /// The room between the text and the first note.
    pub height: f32,
    /// How far above the first note the line stands. `None`: the document
    /// took the line out of the paragraph.
    pub rise: Option<f32>,
    /// The paragraph's indents, on the page's left and right.
    pub insets: (f32, f32),
    /// How much of the room beside the line lies to its left: `0.0` for a
    /// line at the left edge, `1.0` at the right one.
    pub left_share: f32,
}

impl NoteSeparator {
    /// The separator of a flow nobody told about its document: a line in the
    /// middle of 12 pt.
    fn plain(scale: f32) -> Self {
        Self {
            height: crate::FOOTNOTE_SEPARATOR_HEIGHT_PT * scale,
            rise: Some(crate::FOOTNOTE_SEPARATOR_HEIGHT_PT / 2.0 * scale),
            insets: (0.0, 0.0),
            left_share: 0.0,
        }
    }

    /// The line in a column of `width`, over notes that begin at `y`, as
    /// `(x in the column, top, width, height)`.
    pub(crate) fn rule(
        &self,
        width: f32,
        y: f32,
        continued: bool,
        scale: f32,
    ) -> Option<(f32, f32, f32, f32)> {
        let (left, right) = self.insets;
        let room = (width - left - right).max(0.0);
        let length = if continued {
            room
        } else {
            (RULE_LENGTH_PT * scale).min(room)
        };
        let x = left + (room - length) * self.left_share;
        Some((x, y - self.rise?, length, RULE_WIDTH_PT * scale))
    }
}

/// A band nothing stands in.
impl Default for NoteSeparator {
    fn default() -> Self {
        Self::plain(1.0)
    }
}

/// The separators of one document: a pair for its footnotes and one for its
/// endnotes, `[over a note that begins on the page, over one that goes on]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteSeparators {
    pub footnotes: [NoteSeparator; 2],
    pub endnotes: [NoteSeparator; 2],
}

impl NoteSeparators {
    pub(crate) fn plain(scale: f32) -> Self {
        let pair = [NoteSeparator::plain(scale); 2];
        Self {
            footnotes: pair,
            endnotes: pair,
        }
    }

    /// The one that opens a band whose first note is `kind` and, when
    /// `continued`, goes on from the page before.
    pub fn over(&self, kind: NoteKind, continued: bool) -> NoteSeparator {
        let pair = match kind {
            NoteKind::Footnote => &self.footnotes,
            NoteKind::Endnote => &self.endnotes,
        };
        pair[usize::from(continued)]
    }
}
