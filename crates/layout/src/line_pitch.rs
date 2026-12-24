//! How high a line is and where its text stands in it: THE rule for every line
//! of text, wrapped around a float or not, and for the line of an empty
//! paragraph.
//!
//! Measured in the PDF Word makes of a page (`tools/layout-compare`,
//! `make_probes.py`), for `<w:spacing w:line>`:
//!
//! * a line is as high as the largest ascent plus the largest descent of the
//!   faces its TEXT is set in ([`text_pipeline::LineMetrics`]). White space
//!   counts only where there is nothing else, and the paragraph mark only in a
//!   paragraph without text;
//! * a multiple above 1 adds its extra space BELOW the line
//!   ([`LineRoom::spare`]): the text stands where it stands in single spacing,
//!   on the first line of a page too, and a page may end in that space;
//! * a multiple below 1 cuts the line above and below its baseline alike;
//! * "at least" adds what is missing ABOVE the text;
//! * "exactly" puts the baseline at four fifths of the line, whatever stands in
//!   it;
//! * a picture (a shape, a text box in line with the text) stands on the
//!   baseline and reaches as far up as the room is that it keeps: its height
//!   and what its file says it takes past that (issue #1276). The multiple
//!   counts on the text beside it. On a line of pictures alone the run
//!   they stand in counts like a picture as high as one of its lines, and
//!   nothing hangs below the baseline: a decorative line of no height still
//!   takes a line;
//! * the emphasis marks on letters and the box around them make their line
//!   higher where they stand; of the space between the lines they take first
//!   what is more than one line (issues #912 / #1208, [`crate::letter_paint`]);
//! * a list item's number reaches up like a picture: its ascent makes the line
//!   higher, its descent does not (issue #886).

use crate::boxes::{LineBox, VisualRun};
use crate::letter_paint::mark_room;
use crate::paragraph::{FontLinePitch, ParagraphConfig};
use text_pipeline::FontStack;

/// Where the baseline of an "exactly" high line is, from its top.
const EXACT_ASCENT: f32 = 0.8;

/// The room one line takes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct LineRoom {
    /// Above the baseline.
    pub ascent: f32,
    /// Below the baseline.
    pub descent: f32,
    /// Below that, the extra space of the line spacing ([`LineBox::spare`]).
    pub spare: f32,
}

impl LineRoom {
    pub(crate) fn height(&self) -> f32 {
        self.ascent + self.descent + self.spare
    }

    /// The room of two lines that share one baseline.
    pub(crate) fn beside(self, other: Self) -> Self {
        LineRoom {
            ascent: self.ascent.max(other.ascent),
            descent: self.descent.max(other.descent),
            spare: self.spare.max(other.spare),
        }
    }

    /// Make `line` as high as this.
    pub(crate) fn give(&self, line: &mut LineBox) {
        line.baseline = self.ascent;
        line.height = self.height();
        line.spare = self.spare;
    }

    /// The room `line` of `cfg` takes. `number` is the list item's on it.
    pub(crate) fn of(cfg: &ParagraphConfig<'_>, line: &LineBox, number: Option<&LineBox>) -> Self {
        if cfg.line_height_exact && cfg.line_height > 0.0 {
            let ascent = cfg.line_height * EXACT_ASCENT;
            return LineRoom {
                ascent,
                descent: cfg.line_height - ascent,
                spare: 0.0,
            };
        }
        match &cfg.font_line {
            Some(pitch) => from_faces(cfg, pitch, line, number),
            None => from_nominal(cfg, line, number),
        }
    }
}

/// The larger ascent and the larger descent.
fn larger(x: (f32, f32), y: (f32, f32)) -> (f32, f32) {
    (x.0.max(y.0), x.1.max(y.1))
}

/// Ascent and descent of the font `run` is measured by, at its size.
pub(crate) fn face_of(fonts: &FontStack, run: &VisualRun) -> Option<(f32, f32)> {
    let named = run.metrics_font.as_deref();
    let named = named.and_then(|id| fonts.line_metrics(id));
    let metrics = named.or_else(|| fonts.line_metrics(&run.font))?;
    Some(metrics.scaled(run.attrs.px_size))
}

/// The room of a line whose height follows its faces (issue #329).
fn from_faces(
    cfg: &ParagraphConfig<'_>,
    pitch: &FontLinePitch,
    line: &LineBox,
    number: Option<&LineBox>,
) -> LineRoom {
    let fonts = cfg.fonts;
    let mut raised: Vec<(f32, f32, f32)> = Vec::new();
    let mut picture = 0.0_f32;
    /* Issues #912 / #1208 — what marks on letters and boxes around them
    reach. */
    let mut marked = (0.0_f32, 0.0_f32);
    /* The largest face of each kind of run the line holds. */
    type Largest = Option<(f32, f32)>;
    let (mut text, mut blank, mut beside_pictures) = (Largest::None, Largest::None, Largest::None);
    for run in line.runs.iter().filter(|run| !run.glyphs.is_empty()) {
        for g in run.glyphs.iter().filter(|g| g.is_object_in_line()) {
            picture = picture.max(g.inline_object_height);
        }
        let Some(mut size) = face_of(fonts, run) else {
            continue;
        };
        /* Issue #858 — a formula stands on the baseline like one letter. */
        if let Some(math) = &run.math {
            size = larger(size, (math.ascent, math.descent));
        }
        let bytes = run.source_range.start as usize..run.source_range.end as usize;
        let kind = if run.glyphs.iter().all(|g| g.is_object_in_line()) {
            &mut beside_pictures
        } else if run.glyphs.iter().all(|g| g.float.is_some()) {
            /* A floating object is not on the line. */
            continue;
        } else if cfg.text.get(bytes).is_some_and(|t| t.chars().all(is_blank)) {
            &mut blank
        } else {
            if run.attrs.fx.raise_px != 0.0 {
                raised.push((size.0, size.1, run.attrs.fx.raise_px));
            }
            let (letters, px) = (run.attrs.fx.letters, run.attrs.px_size);
            let (above, below) = mark_room(letters.mark);
            let line = letters.border.map_or(0.0, |b| b.room_px);
            if above + below + line > 0.0 {
                let up = run.attrs.baseline_shift_px;
                let reach = (size.0 + above * px + up, size.1 + below * px - up);
                marked = larger(marked, (reach.0 + line, reach.1 + line));
            }
            &mut text
        };
        *kind = Some(kind.map_or(size, |most| larger(most, size)));
    }
    let ((ascent, descent), single) = match (text, beside_pictures) {
        (Some(size), _) => (size, size.0 + size.1),
        (None, Some(size)) => ((size.0 + size.1, 0.0), size.0 + size.1),
        (None, None) => {
            let size = blank.unwrap_or(pitch.empty);
            (size, size.0 + size.1)
        }
    };
    let number = number.map_or(0.0, |number| {
        let ascents = number.runs.iter().filter_map(|run| face_of(fonts, run));
        ascents.fold(0.0_f32, |most, size| most.max(size.0))
    });
    /* Issue #855 — a raised or lowered run makes room on top of that. */
    let (above, below) = crate::char_fx::growth(&raised, (ascent, descent));
    let marks = larger((0.0, 0.0), (marked.0 - ascent, marked.1 - descent));
    let (above, below) = larger((above, below), marks);
    let cut = pitch.multiple.min(1.0);
    let mut room = LineRoom {
        ascent: (ascent * cut + above).max(number * cut).max(picture),
        descent: descent * cut + below,
        spare: (single * (pitch.multiple - 1.0).max(0.0) - marks.0 - marks.1).max(0.0),
    };
    room.ascent += (pitch.at_least - room.height()).max(0.0);
    room
}

/// White space makes no line higher that holds anything else. (The break
/// characters are on no line.)
fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t' | crate::break_rules::INERT_BREAK)
}

/// The room of a line of the configured height (no document has one:
/// [`ParagraphConfig::font_line`]): its baseline at 82 % of it. Text or a
/// formula that is higher than that makes it as high as it is, a picture as
/// high as it is and the rest below.
fn from_nominal(cfg: &ParagraphConfig<'_>, line: &LineBox, number: Option<&LineBox>) -> LineRoom {
    let line_height = cfg.line_height;
    let mut font = (0.0_f32, 0.0_f32);
    let mut picture = 0.0_f32;
    for run in line
        .runs
        .iter()
        .chain(number.iter().flat_map(|n| n.runs.iter()))
    {
        if let Some(face) = cfg.fonts.face(&run.font) {
            let m = face.metrics(run.attrs.px_size);
            font = larger(font, (m.ascent, m.descent.abs()));
        }
        if let Some(math) = &run.math {
            font = larger(font, (math.ascent, math.descent));
        }
        for g in run.glyphs.iter().filter(|g| g.is_object_in_line()) {
            picture = picture.max(g.inline_object_height);
        }
    }
    let envelope = font.0 + font.1;
    let (ascent, descent) = if line_height <= 0.0 {
        (
            if envelope <= 0.0 {
                0.0
            } else {
                font.0.max(picture)
            },
            font.1,
        )
    } else {
        let total = line_height.max(envelope).max(picture + line_height * 0.18);
        if envelope > line_height {
            let ascent = font.0.max(picture);
            (ascent, (total - ascent).max(font.1))
        } else {
            let ascent = (total * 0.82).max(picture);
            (ascent, total - ascent)
        }
    };
    LineRoom {
        ascent,
        descent,
        spare: 0.0,
    }
}

#[cfg(test)]
#[path = "line_pitch_tests.rs"]
mod tests;
