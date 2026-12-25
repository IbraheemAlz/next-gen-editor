//! How high a line is and where its text stands in it: THE rule for every line
//! of text, wrapped around a float or not, and for the line of an empty
//! paragraph.
//!
//! Measured in the PDF Word makes of a page (`tools/layout-compare`,
//! `make_probes.py`), for `<w:spacing w:line>`:
//!
//! * a line is as high as the largest ascent plus the largest descent of the
//!   faces its TEXT is set in ([`text_pipeline::LineMetrics`]). White space
//!   never counts. A line without anything else is as high as the sign that
//!   ends it: the break, in the look of its run, or the paragraph mark, which
//!   counts nowhere else (issue #1288);
//! * raised and lowered letters and the small ones of small capitals count
//!   with the size they are made from, on the baseline
//!   ([`crate::boxes::SpanFx::line_px`]); letters `<w:position>` moves count
//!   where they stand;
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
//!   higher, its descent does not (issue #886);
//! * small text over a word (issue #1189) makes the line higher by what it
//!   reaches past the text, like a raised run (issue #855).

use crate::boxes::{LineBox, StyleSpan, VisualRun};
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

/// Ascent and descent of the font `run` is measured by, at the size whose
/// line it has.
fn face_of(fonts: &FontStack, run: &VisualRun) -> Option<(f32, f32)> {
    let size = run.attrs.px_size.max(run.attrs.fx.line_px);
    Some(measure(fonts, run)?.scaled(size))
}

/// The same at the size of its own letters.
pub(crate) fn letters_of(fonts: &FontStack, run: &VisualRun) -> Option<(f32, f32)> {
    Some(measure(fonts, run)?.scaled(run.attrs.px_size))
}

fn measure(fonts: &FontStack, run: &VisualRun) -> Option<text_pipeline::LineMetrics> {
    let named = run.metrics_font.as_deref();
    let named = named.and_then(|id| fonts.line_metrics(id));
    named.or_else(|| fonts.line_metrics(&run.font))
}

/// The same of the break that ends `line`, a line without text. `None`: none
/// does, it is the paragraph's last.
fn break_of(cfg: &ParagraphConfig<'_>, line: &LineBox) -> Option<(f32, f32)> {
    let ends = line.runs.iter().map(|run| run.source_range.end);
    let end = ends.fold(line.source_start, u32::max);
    cfg.text.get(end as usize..)?.chars().next()?;
    let holds = |span: &&StyleSpan| span.start <= end && end < span.end;
    crate::mark::sign_line(cfg.fonts, cfg.spans.iter().find(holds)?)
}

/// Issue #1189 — ascent and descent of the largest faces of `line`. `None`: no
/// face of it is known.
pub(crate) fn largest_face(fonts: &FontStack, line: &LineBox) -> Option<(f32, f32)> {
    let runs = line.runs.iter().filter(|run| !run.glyphs.is_empty());
    runs.filter_map(|run| face_of(fonts, run)).reduce(larger)
}

/// How far up from the baseline the small texts over the words of `line` reach
/// (issue #1189).
fn guides_reach(line: &LineBox) -> f32 {
    let rooms = line.runs.iter().filter_map(|run| run.attrs.fx.guide);
    rooms.fold(0.0_f32, |most, room| most.max(room.reach))
}

/// The room of a line whose height follows its faces (issue #329).
fn from_faces(
    cfg: &ParagraphConfig<'_>,
    pitch: &FontLinePitch,
    line: &LineBox,
    number: Option<&LineBox>,
) -> LineRoom {
    let fonts = cfg.fonts;
    let mut picture = 0.0_f32;
    /* How far the text reaches from the baseline, moved as it is. */
    let mut reach = (0.0_f32, 0.0_f32);
    /* Issues #912 / #1208 — and with the marks on its letters and the boxes
    around them. */
    let mut marked = (0.0_f32, 0.0_f32);
    /* The largest face of each kind of run the line holds. */
    type Largest = Option<(f32, f32)>;
    let (mut text, mut beside_pictures) = (Largest::None, Largest::None);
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
            continue;
        } else {
            let raise = run.attrs.fx.raise_px;
            reach = larger(reach, (size.0 + raise, size.1 - raise));
            let letters = run.attrs.fx.letters;
            let (above, below) = mark_room(letters.mark);
            let line = letters.border.map_or(0.0, |b| b.room_px);
            if above + below + line > 0.0 {
                let (px, up) = (run.attrs.px_size, run.attrs.baseline_shift_px);
                let own = letters_of(fonts, run).unwrap_or(size);
                let own = (own.0 + above * px + up, own.1 + below * px - up);
                marked = larger(marked, (own.0 + line, own.1 + line));
            }
            &mut text
        };
        *kind = Some(kind.map_or(size, |most| larger(most, size)));
    }
    let ((ascent, descent), single) = match (text, beside_pictures) {
        (Some(size), _) => (size, size.0 + size.1),
        (None, Some(size)) => ((size.0 + size.1, 0.0), size.0 + size.1),
        (None, None) => {
            let size = break_of(cfg, line).unwrap_or(pitch.empty);
            (size, size.0 + size.1)
        }
    };
    let number = number.map_or(0.0, |number| {
        let ascents = number.runs.iter().filter_map(|run| face_of(fonts, run));
        ascents.fold(0.0_f32, |most, size| most.max(size.0))
    });
    /* Issue #855 — text that is moved makes room where it goes, on top of the
    line spacing, and leaves none where nothing else stays. */
    let (above, below) = match text {
        Some(size) => (reach.0 - size.0, reach.1 - size.1),
        None => (0.0, 0.0),
    };
    /* Issue #1189 — and so does small text over a word. */
    let above = above.max(guides_reach(line) - ascent);
    /* Issues #912 / #1208 — so do marks and boxes, first out of the space
    between the lines. */
    let marks = larger((0.0, 0.0), (marked.0 - ascent, marked.1 - descent));
    let with = |room: f32, mark: f32| if mark > 0.0 { room.max(mark) } else { room };
    let (above, below) = (with(above, marks.0), with(below, marks.1));
    let cut = pitch.multiple.min(1.0);
    let mut room = LineRoom {
        ascent: (ascent * cut + above).max(number * cut).max(picture),
        descent: descent * cut + below,
        spare: (single * (pitch.multiple - 1.0).max(0.0) - marks.0 - marks.1).max(0.0),
    };
    room.ascent += (pitch.at_least - room.height()).max(0.0);
    room
}

/// White space makes no line higher. (The break characters are on no line.)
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
    font.0 = font.0.max(guides_reach(line));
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
