//! Issues #862 / #275 — the check box, drawn as lines.
//!
//! A content control's box is a character (☐ / ☒, by default in MS Gothic) and
//! the faces the editor ships have no glyph for it: the box would be a gap in
//! the line and a tick would change nothing on the page. A legacy form field's
//! box is no character at all; Word draws it. Both are drawn here, from one
//! shape: the run keeps one glyph with no outline (id 0) that takes the box's
//! room, and [`VisualRun::reads_as`] says what it stands for, so the painters,
//! the PDF text layer and the caret need no rule of their own.
//!
//! A box character is drawn whenever the face its RUN is set in does not have
//! it ([`next_drawn`]). The symbols face a shell loads on demand (#763) has
//! boxes too, in other sizes: a form must not change its look when some other
//! character brings that face in, and no face is fetched for a check box.
//!
//! Measured on the page Word for the web prints (issue #275, 24 December
//! 2026): the square's side is 0.8 of the size, its bottom edge 0.14 of the
//! size below the baseline, the line thin and black, a ticked box holds a thin
//! cross from corner to corner.

use crate::boxes::{Point, ReadsAs, VisualRun};

/// Side of the square, in the run's size.
pub const BOX_SIDE_EM: f32 = 0.8;
/// How far the square's bottom edge hangs below the baseline.
const BOX_DROP_EM: f32 = 0.14;
/// The advance of the character ☐: MS Gothic sets it full width.
pub const BOX_ADVANCE_EM: f32 = 1.0;
/// The line's thickness.
const BOX_STROKE_EM: f32 = 0.05;

/// What the square holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckMark {
    Empty,
    Check,
    Cross,
}

/// The box a character is, `None` for every other character: the three
/// "ballot box" characters and the others Word's Wingdings boxes read as
/// (`text_pipeline::SymbolFont`).
pub fn check_mark(ch: char) -> Option<CheckMark> {
    match ch {
        '\u{2610}' | '\u{25FB}' | '\u{25A1}' => Some(CheckMark::Empty),
        '\u{2611}' => Some(CheckMark::Check),
        '\u{2612}' | '\u{2BBD}' | '\u{1F5F5}' => Some(CheckMark::Cross),
        _ => None,
    }
}

/// The character of a legacy form field's box.
pub fn form_box_char(checked: bool) -> char {
    if checked { '\u{2612}' } else { '\u{2610}' }
}

/// Whether `ch` is drawn where the face of its run does not have it. A white
/// square is an ordinary character first (and the stand-in for what no face
/// draws): any loaded face that has it shows it.
pub(crate) fn is_drawn(ch: char) -> bool {
    ch != engine::run_content::UNKNOWN_SYMBOL && check_mark(ch).is_some()
}

/// The first box character of `text` that is drawn, and its byte: one
/// `covered` (the run's own face) denies, and no emoji (U+FE0F behind it asks
/// for the coloured picture).
pub(crate) fn next_drawn(text: &str, covered: impl Fn(char) -> bool) -> Option<(usize, char)> {
    /* A cheap test ahead of the walk: all of them start with one of two
    bytes. */
    if !text.bytes().any(|b| b == 0xE2 || b == 0xF0) {
        return None;
    }
    text.char_indices().find(|&(i, c)| {
        is_drawn(c) && !covered(c) && !text[i + c.len_utf8()..].starts_with('\u{FE0F}')
    })
}

/// `text` without the boxes that are drawn: what is left may need a face that
/// is not loaded yet (`note_unseen_text`).
pub fn without_drawn_boxes(text: &str) -> std::borrow::Cow<'_, str> {
    let mut rest = text;
    let mut out = String::new();
    while let Some((at, ch)) = next_drawn(rest, |_| false) {
        out.push_str(&rest[..at]);
        rest = &rest[at + ch.len_utf8()..];
    }
    if rest.len() == text.len() {
        return text.into();
    }
    out.push_str(rest);
    out.into()
}

/// One drawn box, in the painter's space (y down).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CheckBoxShape {
    /// Top-left corner of the square.
    pub at: Point,
    pub side: f32,
    /// Thickness of every line.
    pub stroke: f32,
    pub mark: CheckMark,
}

impl VisualRun {
    /// The box this run is drawn as, with its pen at `pen_x` on `baseline`:
    /// a run that stands for a box character and has no glyph for it.
    pub fn check_box_at(&self, pen_x: f32, baseline: f32) -> Option<CheckBoxShape> {
        let Some(ReadsAs::Symbol(symbol)) = self.reads_as else {
            return None;
        };
        let mark = check_mark(symbol)?;
        let [glyph] = self.glyphs.as_slice() else {
            return None;
        };
        if glyph.id != 0 || glyph.x_advance <= 0.0 {
            return None;
        }
        let px = self.attrs.px_size;
        let side = BOX_SIDE_EM * px;
        Some(CheckBoxShape {
            at: Point {
                x: pen_x + glyph.x_offset,
                y: baseline + BOX_DROP_EM * px - side,
            },
            side,
            stroke: BOX_STROKE_EM * px,
            mark,
        })
    }
}

impl CheckBoxShape {
    /// The centre lines of its strokes. The square's outer edge is the box's.
    pub fn strokes(&self) -> Vec<[Point; 2]> {
        let half = self.stroke / 2.0;
        let (x0, y0) = (self.at.x + half, self.at.y + half);
        let (x1, y1) = (self.at.x + self.side - half, self.at.y + self.side - half);
        let p = |x: f32, y: f32| Point { x, y };
        let (left, right) = (self.at.x, self.at.x + self.side);
        let mut out = vec![
            [p(left, y0), p(right, y0)],
            [p(left, y1), p(right, y1)],
            [p(x0, self.at.y), p(x0, self.at.y + self.side)],
            [p(x1, self.at.y), p(x1, self.at.y + self.side)],
        ];
        let at = |fx: f32, fy: f32| p(x0 + (x1 - x0) * fx, y0 + (y1 - y0) * fy);
        match self.mark {
            CheckMark::Empty => {}
            CheckMark::Cross => {
                out.push([at(0.0, 0.0), at(1.0, 1.0)]);
                out.push([at(0.0, 1.0), at(1.0, 0.0)]);
            }
            CheckMark::Check => {
                out.push([at(0.18, 0.52), at(0.42, 0.8)]);
                out.push([at(0.42, 0.8), at(0.84, 0.2)]);
            }
        }
        out
    }
}
