//! Tabs end to end through [`layout_paragraph`] — the rule of
//! [`crate::tabs`], one group per issue:
//!
//! * #639 — the automatic grid is the caller's distance and scales with the
//!   page; a distance that is no grid falls back to half an inch;
//! * #807 — a tab starts from the line's own leading edge (first-line and
//!   hanging indent, a float's edge), and a hanging indent is a tab stop;
//! * #808 — the breaker fills a line with the advance the tab is painted
//!   with: no line runs past its column, none wraps early, a tab without a
//!   stop in reach and a word that does not fit behind a tab start the next
//!   line, whatever the stop list;
//! * #884 — the word behind a tab moves with it, however long it is, and is
//!   cut behind a tab that opens its line;
//! * #881 — a decimal stop aligns a number's decimal sign, `1,234.50` too;
//! * #882 — in a table cell it takes the paragraph's lines without a tab.

use crate::boxes::{LineBox, ParagraphBox, StyleSpan, TabLeaderKind};
use crate::paragraph::{
    InlineObjectInfo, InlineObjectInfoKind, ParagraphConfig, layout_paragraph,
    layout_paragraph_fragment, layout_paragraph_wrapped,
};
use crate::tabs::{DEFAULT_TAB_GRID_PT, TabKind, TabStopPx};
use crate::wrap::WrapCutout;
use engine::run_content::{PTabAlignment, PTabLeader, PTabRelativeTo};
use std::collections::HashMap;
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection, shape_text};

const PX: f32 = 10.0;
const EPS: f32 = 0.05;

fn stack() -> FontStack {
    let face = |id: &str, bytes: &[u8]| {
        Arc::new(LoadedFont::parse(id.into(), bytes.to_vec()).expect("font"))
    };
    let mut faces = HashMap::new();
    faces.insert(
        "latin".to_string(),
        face(
            "latin",
            include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf"),
        ),
    );
    faces.insert(
        "naskh".to_string(),
        face(
            "naskh",
            include_bytes!("../../../ts/fonts/Amiri-Regular.ttf"),
        ),
    );
    FontStack::from_faces(faces, "latin")
}

fn span(len: usize, px: f32) -> StyleSpan {
    StyleSpan {
        start: 0,
        end: len as u32,
        px_size: px,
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
        fx: Default::default(),
    }
}

/// The knobs these tests turn; everything else is a plain paragraph.
#[derive(Clone)]
struct Knobs {
    max_width: f32,
    dir: ShapingDirection,
    alignment: Alignment,
    start: f32,
    end: f32,
    first_line: f32,
    hanging: f32,
    stops: Vec<TabStopPx>,
    grid: f32,
    px: f32,
    marker: Option<&'static str>,
    objects: Vec<InlineObjectInfo>,
}

impl Knobs {
    fn ltr(max_width: f32) -> Self {
        Knobs {
            max_width,
            dir: ShapingDirection::Ltr,
            alignment: Alignment::Start,
            start: 0.0,
            end: 0.0,
            first_line: 0.0,
            hanging: 0.0,
            stops: Vec::new(),
            grid: 36.0,
            px: PX,
            marker: None,
            objects: Vec::new(),
        }
    }

    fn rtl(max_width: f32) -> Self {
        Knobs {
            dir: ShapingDirection::Rtl,
            ..Knobs::ltr(max_width)
        }
    }

    fn stop(mut self, at: f32, kind: TabKind) -> Self {
        self.stops.push((at, kind, None));
        self
    }

    /// Every measure `by` times as large.
    fn scaled(&self, by: f32) -> Self {
        Knobs {
            max_width: self.max_width * by,
            start: self.start * by,
            end: self.end * by,
            first_line: self.first_line * by,
            hanging: self.hanging * by,
            stops: self
                .stops
                .iter()
                .map(|&(p, kind, leader)| (p * by, kind, leader))
                .collect(),
            grid: self.grid * by,
            px: self.px * by,
            ..self.clone()
        }
    }

    fn config<'a>(
        &'a self,
        fonts: &'a FontStack,
        text: &'a str,
        spans: &'a [StyleSpan],
    ) -> ParagraphConfig<'a> {
        ParagraphConfig {
            text,
            fonts,
            inline_objects: &self.objects,
            spans,
            base_direction: self.dir,
            max_width: self.max_width,
            line_height: 14.0,
            line_height_exact: false,
            alignment: self.alignment,
            indent_start_px: self.start,
            indent_end_px: self.end,
            first_line_indent_px: self.first_line,
            hanging_indent_px: self.hanging,
            marker_text: self.marker.map(Into::into),
            px_size_for_marker: self.px,
            tab_stops_px: &self.stops,
            default_tab_px: self.grid,
            hyphenation: None,
            breaks: Default::default(),
            font_line: None,
        }
    }
}

/// A laid-out paragraph and what the assertions read off it.
struct Laid<'t> {
    text: &'t str,
    para: ParagraphBox,
    rtl: bool,
}

fn lay<'t>(fonts: &FontStack, text: &'t str, k: &Knobs) -> Laid<'t> {
    let spans = [span(text.len(), k.px)];
    Laid {
        text,
        para: layout_paragraph(k.config(fonts, text, &spans)),
        rtl: matches!(k.dir, ShapingDirection::Rtl),
    }
}

/// `(byte, x, advance)` of every glyph of a line, physical.
fn glyphs(line: &LineBox) -> Vec<(usize, f32, f32)> {
    let mut pen = line.origin.x;
    let mut out = Vec::new();
    for run in &line.runs {
        for g in &run.glyphs {
            out.push((
                (run.source_range.start + g.cluster) as usize,
                pen,
                g.x_advance,
            ));
            pen += g.x_advance;
        }
    }
    out
}

impl Laid<'_> {
    fn range(&self, i: usize) -> std::ops::Range<usize> {
        let l = &self.para.lines[i];
        let start = l.source_start as usize;
        let end = l
            .runs
            .iter()
            .map(|r| r.source_range.end as usize)
            .max()
            .unwrap_or(start);
        start..end
    }

    fn lines(&self) -> Vec<&str> {
        (0..self.para.lines.len())
            .map(|i| &self.text[self.range(i)])
            .collect()
    }

    /// Where the bytes `range` lie on line `i`, along the READING direction
    /// from the leading margin: `(start, end)`.
    fn extent(&self, i: usize, range: std::ops::Range<usize>) -> (f32, f32) {
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for (at, x, advance) in glyphs(&self.para.lines[i]) {
            if range.contains(&at) {
                lo = lo.min(x);
                hi = hi.max(x + advance);
            }
        }
        if self.rtl {
            (self.para.size.width - hi, self.para.size.width - lo)
        } else {
            (lo, hi)
        }
    }

    /// `(line, start, end)` of the first occurrence of `word`.
    fn word(&self, word: &str) -> (usize, f32, f32) {
        let at = self.text.find(word).expect("word");
        let i = (0..self.para.lines.len())
            .find(|&i| self.range(i).contains(&at))
            .expect("line");
        let (lo, hi) = self.extent(i, at..at + word.len());
        (i, lo, hi)
    }

    /// Line of the glyph at byte `at` and its extent.
    fn glyph(&self, at: usize) -> (usize, f32, f32) {
        let i = (0..self.para.lines.len())
            .find(|&i| self.range(i).contains(&at))
            .expect("line");
        let (lo, hi) = self.extent(i, at..at + 1);
        (i, lo, hi)
    }

    /// End of the ink of line `i` (its trailing spaces hang).
    fn ink(&self, i: usize) -> (f32, f32) {
        let r = self.range(i);
        let ink = r.start + self.text[r.clone()].trim_end_matches(' ').len();
        self.extent(i, r.start..ink)
    }
}

#[track_caller]
fn near(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() < EPS,
        "{what}: expected {expected}, got {actual}"
    );
}

fn width(fonts: &FontStack, s: &str) -> f32 {
    shape_text(
        fonts.face("latin").expect("latin"),
        s,
        ShapingDirection::Ltr,
        PX,
    )
    .total_advance
}

/* ---------------- issue #639: the automatic grid ----------------------- */

/// The same page at three device scales is the same picture: every tab
/// stands at the same point of it. (The grid was 36 layout px at any
/// scale: at 2x an automatic tab was a quarter inch wide.)
#[test]
fn automatic_tabs_scale_with_everything_else() {
    let fonts = stack();
    let text = "\tone\ttwo\t\tthree four five\tsix";
    let k = Knobs {
        first_line: 10.0,
        ..Knobs::ltr(170.0)
    };
    let words = ["one", "two", "three", "four", "five", "six"];
    let at_1 = lay(&fonts, text, &k);
    near(at_1.word("one").1, 36.0, "one half-inch in");
    near(at_1.word("two").1, 72.0, "two");
    near(at_1.word("three").1, 144.0, "three, two stops on");
    for scale in [1.5_f32, 2.0] {
        let at = lay(&fonts, text, &k.scaled(scale));
        assert_eq!(at.lines(), at_1.lines(), "scale {scale}");
        for word in words {
            let (line, start, _) = at.word(word);
            let (line_1, start_1, _) = at_1.word(word);
            assert_eq!(line, line_1);
            assert!(
                (start - start_1 * scale).abs() < 0.01,
                "{word} at {scale}: {start} is not {scale} x {start_1}"
            );
        }
    }
}

/// `<w:defaultTabStop w:val="360"/>`: a stop every quarter inch, counted
/// from the margin and not from the indent; a custom stop comes first, and
/// the grid goes on behind it with its own multiples (the standard's
/// example: a stop at 2.28 in, then 2.5, 2.75 and 3 in).
#[test]
fn the_documents_own_grid_is_used() {
    let fonts = stack();
    let k = Knobs {
        grid: 18.0,
        ..Knobs::ltr(400.0)
    };
    let laid = lay(&fonts, "\ta\tb\t\tc", &k);
    near(laid.word("a").1, 18.0, "a");
    near(laid.word("b").1, 36.0, "b");
    near(laid.word("c").1, 72.0, "c");
    let laid = lay(
        &fonts,
        "\ta\tb\tc\td",
        &k.clone().stop(2.28 * 72.0, TabKind::Left),
    );
    near(laid.word("a").1, 2.28 * 72.0, "a at the custom stop");
    near(laid.word("b").1, 2.5 * 72.0, "b");
    near(laid.word("c").1, 2.75 * 72.0, "c");
    near(laid.word("d").1, 3.0 * 72.0, "d");
    let laid = lay(&fonts, "\ta", &Knobs { start: 20.0, ..k });
    near(laid.word("a").1, 36.0, "from the margin, not the indent");
}

/// A distance no grid can have (what a hand-built configuration may still
/// hold) is half an inch.
#[test]
fn an_unusable_grid_is_half_an_inch() {
    let fonts = stack();
    for grid in [0.0, -0.0, -36.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let laid = lay(
            &fonts,
            "\ta",
            &Knobs {
                grid,
                ..Knobs::ltr(400.0)
            },
        );
        near(laid.word("a").1, DEFAULT_TAB_GRID_PT, "fallback");
    }
}

/// In front of the margin (a negative indent) a tab goes to the first
/// multiple at or past it: a tab that stands on one stays there.
#[test]
fn tabs_in_the_margin_go_to_the_multiple_at_or_past_them() {
    let fonts = stack();
    let x = |text: &str, start: f32| {
        lay(
            &fonts,
            text,
            &Knobs {
                start,
                ..Knobs::ltr(400.0)
            },
        )
        .word("X")
        .1
    };
    near(x("\tX", -72.0), -72.0, "on a multiple");
    near(x("\tX", -60.0), -36.0, "the next multiple");
    near(x("a\t\tX", -60.0), -36.0, "the second tab stands on it");
    near(x("\t \tX", -60.0), 0.0, "past it, the margin");
    near(x("\t \t \tX", -60.0), 36.0, "and on");
}

/* ---------------- issue #807: where a tab starts ----------------------- */

/// A tab on a first line that is indented starts at the indent: it goes to
/// the same stop as any other text there. (It started from the start
/// indent, so the text behind it landed a whole first-line indent too far.)
#[test]
fn a_tab_starts_from_the_first_line_indent() {
    let fonts = stack();
    let k = Knobs {
        first_line: 20.0,
        ..Knobs::ltr(400.0)
    };
    near(lay(&fonts, "\tX", &k).word("X").1, 36.0, "grid");
    let stop = k.clone().stop(108.0, TabKind::Left);
    near(lay(&fonts, "\tX", &stop).word("X").1, 108.0, "custom");
    let right = k.clone().stop(200.0, TabKind::Right);
    near(lay(&fonts, "\tX12", &right).word("X12").2, 200.0, "right");
    /* An indent past a stop skips it. */
    let past = Knobs {
        first_line: 40.0,
        ..k.clone()
    };
    near(
        lay(&fonts, "\tX", &past).word("X").1,
        72.0,
        "past the first",
    );
    /* The lines below start at the start indent. */
    let text = "first\u{2028}\tX";
    near(lay(&fonts, text, &k).word("X").1, 36.0, "second line");
}

/// The classic hanging label: `1.`, a tab, the text. The hanging indent is
/// a tab stop at the start indent, so the text lines up with the lines
/// below it, wherever the automatic grid is.
#[test]
fn a_hanging_indent_is_a_tab_stop() {
    let fonts = stack();
    let prose = "body text that is long enough to wrap onto a second line of it";
    let text = format!("1.\t{prose}");
    for (start, hanging) in [(36.0, 36.0), (25.0, 25.0), (50.0, 18.0), (60.0, 60.0)] {
        let k = Knobs {
            start,
            hanging,
            ..Knobs::ltr(200.0)
        };
        let laid = lay(&fonts, &text, &k);
        near(laid.word("1.").1, start - hanging, "the label hangs out");
        near(laid.word("body").1, start, "the text starts at the indent");
        assert!(laid.para.lines.len() >= 2);
        for i in 1..laid.para.lines.len() {
            near(laid.ink(i).0, start, "and so do the lines below");
        }
    }
}

/// The hanging stop takes its place among the paragraph's own: the nearest
/// one wins, and a label past the indent goes on to the grid.
#[test]
fn the_hanging_stop_is_one_of_the_paragraphs_stops() {
    let fonts = stack();
    let k = Knobs {
        start: 72.0,
        hanging: 72.0,
        ..Knobs::ltr(400.0)
    };
    let custom = k.clone().stop(36.0, TabKind::Left);
    let laid = lay(&fonts, "1\ta\tb\tc", &custom);
    near(laid.word("a").1, 36.0, "the paragraph's stop is nearer");
    near(laid.word("b").1, 72.0, "then the hanging one");
    near(laid.word("c").1, 108.0, "then the grid");
    let far = k.clone().stop(144.0, TabKind::Left);
    let laid = lay(&fonts, "1\ta\tb", &far);
    near(laid.word("a").1, 72.0, "in front of a farther stop");
    near(laid.word("b").1, 144.0, "no automatic stop before it");
    for (label, stop) in [("a label near it", 72.0), ("a longer label past it", 108.0)] {
        let text = format!("{label}\tX");
        let laid = lay(&fonts, &text, &k);
        assert_eq!(laid.word(label).2 < 72.0, stop == 72.0, "{label}");
        near(laid.word("X").1, stop, label);
    }
    /* A stop the paragraph sets AT the indent says how the text lies. */
    let same = k.clone().stop(72.0, TabKind::Right);
    near(
        lay(&fonts, "1\tab", &same).word("ab").2,
        72.0,
        "right, there",
    );
}

/// A right-to-left paragraph is the mirror image: distances run from the
/// right margin.
#[test]
fn right_to_left_tabs_mirror() {
    let fonts = stack();
    let (label, word) = ("أ", "كلمة");
    let text = format!("{label}\t{word}");
    let first = Knobs {
        first_line: 20.0,
        start: 10.0,
        ..Knobs::rtl(400.0)
    };
    let laid = lay(&fonts, &text, &first);
    near(laid.word(label).1, 30.0, "the first line's own edge");
    near(laid.word(word).1, 36.0, "the next multiple of the grid");
    let hanging = Knobs {
        start: 50.0,
        hanging: 50.0,
        ..Knobs::rtl(200.0)
    };
    let body = format!("{label}\t{}", vec![word; 14].join(" "));
    let laid = lay(&fonts, &body, &hanging);
    near(laid.word(label).1, 0.0, "the label at the right margin");
    near(laid.word(word).1, 50.0, "the text at the indent");
    assert!(laid.para.lines.len() >= 2);
    near(laid.ink(1).0, 50.0, "and the line below");
    for i in 0..laid.para.lines.len() {
        assert!(laid.ink(i).1 <= 200.0 + EPS, "line {i}: {}", laid.ink(i).1);
    }
    /* Asymmetric indents: the stop is counted from the leading margin. */
    let both = Knobs {
        start: 30.0,
        end: 80.0,
        ..Knobs::rtl(400.0)
    }
    .stop(150.0, TabKind::Left)
    .stop(300.0, TabKind::Right);
    let text = format!("{label}\t{word}\t{word}ا");
    let laid = lay(&fonts, &text, &both);
    near(laid.word(word).1, 150.0, "left stop");
    near(laid.word(&format!("{word}ا")).2, 300.0, "right stop");
}

/// A line beside a float starts at the float's edge, and a tab on it at
/// that edge: the stops stay where they are on the page.
#[test]
fn a_tab_beside_a_float_goes_to_the_stops_of_the_page() {
    let fonts = stack();
    let text = "\tone\ttwo";
    let spans = [span(text.len(), PX)];
    for dir in [ShapingDirection::Ltr, ShapingDirection::Rtl] {
        let k = Knobs {
            dir,
            ..Knobs::ltr(400.0)
        };
        let rtl = matches!(dir, ShapingDirection::Rtl);
        /* 100 px wide, at the leading margin. */
        let cut = WrapCutout {
            x0: if rtl { 300.0 } else { 0.0 },
            x1: if rtl { 400.0 } else { 100.0 },
            y0: 0.0,
            y1: 100.0,
        };
        let wrapped = layout_paragraph_wrapped(k.config(&fonts, text, &spans), &[cut]);
        assert!(wrapped.degraded.is_none());
        let laid = Laid {
            text,
            para: wrapped.paragraph,
            rtl,
        };
        assert_eq!(laid.lines(), [text]);
        near(laid.glyph(0).1, 100.0, "the tab starts at the float");
        let one = laid.word("one");
        near(one.1, 108.0, "and goes to the page's next stop");
        near(laid.word("two").1, 144.0, "so does the next");
    }
}

/// A list item's hanging indent is its marker's gutter: the marker and the
/// item's text stand where they stood, and a tab typed in the item goes to
/// the next stop past the text.
#[test]
fn list_markers_and_their_text_stay_put() {
    let fonts = stack();
    for dir in [ShapingDirection::Ltr, ShapingDirection::Rtl] {
        let k = Knobs {
            dir,
            start: 36.0,
            hanging: 18.0,
            marker: Some("1."),
            ..Knobs::ltr(300.0)
        };
        let word = if matches!(dir, ShapingDirection::Rtl) {
            "كلمة"
        } else {
            "item"
        };
        let bare = lay(&fonts, word, &k);
        let text = format!("{word}\tX");
        let tabbed = lay(&fonts, &text, &k);
        let marker = |l: &Laid<'_>| {
            let m = l.para.marker.as_ref().expect("marker");
            (m.line.origin.x, m.line.width)
        };
        assert_eq!(marker(&bare), marker(&tabbed));
        near(bare.word(word).1, 36.0, "the text at the indent");
        near(tabbed.word(word).1, 36.0, "with a tab behind it too");
        near(tabbed.word("X").1, 72.0, "the next stop");
        /* Issue #778 — a right-to-left item is the mirror image. */
        let (x, w) = marker(&bare);
        let from_the_margin = match dir {
            ShapingDirection::Ltr => x,
            ShapingDirection::Rtl => 300.0 - (x + w),
        };
        near(from_the_margin, 18.0, "the marker in its gutter");
        /* A tab that opens the item starts at the indent as well: there is
        no hanging stop behind it to go back to. */
        near(lay(&fonts, "\tX", &k).word("X").1, 72.0, "a leading tab");
    }
}

/* ---------------- issue #808: the breaker and the tab ------------------ */

/// The measured case of the issue: the breaker took a tab for a space, so a
/// line with a wide tab ran past the column. Text behind the tab wraps where
/// the PAINTED line is full.
#[test]
fn a_line_with_a_tab_ends_inside_its_column() {
    let fonts = stack();
    let text = "ab\tone two three four five six seven eight nine ten";
    let k = Knobs::ltr(200.0).stop(120.0, TabKind::Left);
    let laid = lay(&fonts, text, &k);
    near(laid.word("one").1, 120.0, "at the stop");
    assert_eq!(
        laid.lines()[0],
        "ab\tone two three ",
        "filled, not overfull"
    );
    for i in 0..laid.para.lines.len() {
        assert!(laid.ink(i).1 <= 200.0 + EPS, "line {i}: {}", laid.ink(i).1);
    }
}

/// A tab narrower than a space (its stop is a hair away) leaves the line its
/// room: nothing wraps early.
#[test]
fn a_narrow_tab_does_not_wrap_early() {
    let fonts = stack();
    let ab = width(&fonts, "ab");
    let text = "ab\tcd ef";
    let whole = ab + 0.5 + width(&fonts, "cd ef");
    let k = Knobs::ltr(whole + 0.01).stop(ab + 0.5, TabKind::Left);
    assert_eq!(lay(&fonts, text, &k).lines(), [text]);
    let k = Knobs::ltr(whole - 0.1).stop(ab + 0.5, TabKind::Left);
    assert_eq!(lay(&fonts, text, &k).lines(), ["ab\tcd ", "ef"]);
}

/// A word that does not fit behind a tab takes the tab with it: it opens
/// the next line at that line's first stop.
#[test]
fn a_word_that_does_not_fit_takes_its_tab_along() {
    let fonts = stack();
    let k = Knobs::ltr(200.0);
    /* Four tabs reach 180; the word needs more than the 20 px left. */
    let text = "a\t\t\t\t\tword";
    let laid = lay(&fonts, text, &k);
    assert_eq!(laid.lines(), ["a\t\t\t\t", "\tword"]);
    near(laid.word("word").1, 36.0, "the first stop of the next line");
    /* The same with an indent and a custom stop. */
    let k = Knobs {
        start: 20.0,
        ..Knobs::ltr(200.0)
    }
    .stop(60.0, TabKind::Left)
    .stop(190.0, TabKind::Left);
    let laid = lay(&fonts, "a\tb\tword", &k);
    assert_eq!(laid.lines(), ["a\tb", "\tword"]);
    near(laid.word("word").1, 60.0, "the first stop again");
}

/// A tab past the last stop of the line starts a new one, as Tab does in
/// Word at the end of a line.
#[test]
fn a_tab_past_the_last_stop_starts_a_new_line() {
    let fonts = stack();
    let k = Knobs::ltr(100.0);
    let laid = lay(&fonts, "a\t\t\tb", &k);
    assert_eq!(laid.lines(), ["a\t\t", "\tb"]);
    near(laid.word("b").1, 36.0, "on the next line");
    /* At the end of the text the tab is on the new line all the same: the
    caret goes there. */
    let laid = lay(&fonts, "a\t\t\t", &k);
    assert_eq!(laid.lines(), ["a\t\t", "\t"]);
    near(laid.glyph(3).2, 36.0, "the caret behind it");
    /* A stop exactly at the end of the line is still on it. */
    let laid = lay(&fonts, "a\t\t\t", &Knobs::ltr(108.0));
    assert_eq!(laid.lines(), ["a\t\t\t"]);
    near(laid.glyph(3).2, 108.0, "at the edge");
}

/// A tab that finds no stop even on a line of its own takes that line, and
/// the text goes on below: a left stop past the margin, a cell narrower
/// than the first automatic stop.
#[test]
fn a_tab_without_a_stop_takes_a_line() {
    let fonts = stack();
    let k = Knobs::ltr(200.0).stop(260.0, TabKind::Left);
    let laid = lay(&fonts, "Name\tPage", &k);
    assert_eq!(laid.lines(), ["Name", "\t", "Page"]);
    near(laid.word("Page").1, 0.0, "the third line");
    let cell = Knobs::ltr(30.0);
    assert_eq!(lay(&fonts, "\tt1", &cell).lines(), ["\t", "t1"]);
    assert_eq!(lay(&fonts, "a\tt2", &cell).lines(), ["a", "\t", "t2"]);
    for text in ["\tt1", "a\tt2", "a\t\t\tb"] {
        let laid = lay(&fonts, text, &cell);
        for i in 0..laid.para.lines.len() {
            assert!(laid.extent(i, laid.range(i)).1 <= 30.0 + EPS);
        }
    }
}

/// Issue #884 — a line never ends between a tab and the word behind it. The
/// tab that opens its line has no better one to go to, so the word is cut
/// behind it, even where a line of its own would hold it.
#[test]
fn a_tab_that_opens_its_line_stays() {
    let fonts = stack();
    let word = "w".repeat(8);
    let k = Knobs::ltr(100.0).stop(80.0, TabKind::Left);
    assert!(width(&fonts, &word) > 20.0 && width(&fonts, &word) < 100.0);
    let text = format!("\t{word} x");
    let laid = lay(&fonts, &text, &k);
    assert_eq!(laid.lines(), ["\tww", "wwwwww x"]);
    near(laid.word("ww").1, 80.0, "at the stop");
    let text = format!("a\t{word}");
    let laid = lay(&fonts, &text, &k);
    assert_eq!(laid.lines(), ["a", "\tww", "wwwwww"]);
    /* No room for one letter: the tab has the line to itself. */
    let k = Knobs::ltr(100.0).stop(98.0, TabKind::Left);
    let laid = lay(&fonts, &text, &k);
    assert_eq!(laid.lines(), ["a", "\t", &word[..]]);
    /* Right-to-left the same. */
    let k = Knobs::rtl(100.0).stop(80.0, TabKind::Left);
    let laid = lay(&fonts, &text, &k);
    assert_eq!(laid.lines(), ["a", "\tww", "wwwwww"]);
    near(laid.word("ww").1, 80.0, "from the right");
}

/// Issue #884 — a word longer than a whole line moves down with its tab like
/// any other, and is cut there: `[1]`, a tab, a long address leaves the label
/// alone on its line. Behind an aligned tab it fills the line from its start.
#[test]
fn a_word_longer_than_a_line_is_cut_behind_its_tab() {
    let fonts = stack();
    let long = "x".repeat(90);
    let k = Knobs {
        start: 30.0,
        hanging: 30.0,
        ..Knobs::ltr(200.0)
    };
    let text = format!("[1]\t{long}");
    let laid = lay(&fonts, &text, &k);
    assert_eq!(laid.lines()[0], "[1]");
    assert_eq!(laid.word("xxx").0, 1, "{:?}", laid.lines());
    near(laid.word("xxx").1, 36.0, "the first stop past the indent");
    for i in 1..laid.para.lines.len() {
        assert!(laid.ink(i).1 <= 200.0 + EPS, "line {i}: {}", laid.ink(i).1);
        assert!(i + 1 == laid.para.lines.len() || laid.ink(i).1 > 200.0 - 6.0);
    }
    let text = format!("a\t{long}");
    for kind in [TabKind::Center, TabKind::Right, TabKind::DECIMAL_POINT] {
        let laid = lay(&fonts, &text, &Knobs::ltr(200.0).stop(100.0, kind));
        assert_eq!(laid.lines()[0], "a", "{kind:?}");
        let (start, end) = laid.ink(1);
        near(start, 0.0, "the tab gives way");
        assert!(end > 200.0 - 5.0 && end <= 200.0 + EPS, "{kind:?}: {end}");
    }
}

/// Center, right and decimal stops: the text is placed against the stop as
/// long as there is room, then the tab gives way — the line is filled
/// before it wraps and never runs past the column.
#[test]
fn aligned_tabs_give_way_to_their_text() {
    let fonts = stack();
    let k = |kind| Knobs::ltr(200.0).stop(100.0, kind);
    let laid = lay(&fonts, "a\tmid", &k(TabKind::Center));
    let (_, lo, hi) = laid.word("mid");
    near((lo + hi) / 2.0, 100.0, "centred on the stop");
    let laid = lay(&fonts, "a\t123.45", &k(TabKind::DECIMAL_POINT));
    near(laid.glyph("a\t123".len()).1, 100.0, "the point on the stop");
    let laid = lay(&fonts, "a\tend", &k(TabKind::Right));
    near(laid.word("end").2, 100.0, "ends at the stop");
    /* Wider than what is in front of the stop: the tab is nothing and the
    text goes on past the stop. */
    let text = "label in front\twide enough";
    let laid = lay(&fonts, text, &k(TabKind::Right));
    assert_eq!(laid.lines(), [text]);
    near(laid.word("wide").1, laid.word("front").2, "no gap");
    assert!(laid.word("enough").2 > 100.0);
    for kind in [TabKind::Center, TabKind::Right, TabKind::DECIMAL_POINT] {
        let text = "label\tsome words that do not all fit on the line behind it";
        let laid = lay(&fonts, text, &k(kind));
        assert!(laid.para.lines.len() >= 2);
        for i in 0..laid.para.lines.len() {
            assert!(laid.ink(i).1 <= 200.0 + EPS, "{kind:?} {i}");
        }
    }
}

/// Issue #881 — behind a decimal stop a number's integer part ends at it:
/// at the document's decimal sign, not at the mark that groups its
/// thousands; without a sign behind its last digit; without a digit the text
/// ends there. Numbers run left to right, so it is the same physical point in
/// a right-to-left paragraph, measured from the right margin.
#[test]
fn a_decimal_stop_aligns_the_decimal_sign() {
    let fonts = stack();
    /* `text`, and what stands left of the stop. */
    let point: [(&str, &str); 16] = [
        ("1,234.50", "1,234"),
        ("1234.56 decimal", "1234"),
        ("12.5", "12"),
        ("7", "7"),
        ("abc", "abc"),
        ("-3.25", "-3"),
        ("5 kg", "5"),
        ("(12.50)", "(12"),
        ("$12.50", "$12"),
        (".5", ""),
        ("No. 5 of 7.1", "No. 5"),
        ("1,234", "1,234"),
        ("1\u{A0}234.5", "1\u{A0}234"),
        ("1'234.5", "1'234"),
        ("12, 13.5", "12"),
        (
            "\u{0661}\u{066C}\u{0662}\u{0663}\u{0664}\u{066B}\u{0665}",
            "\u{0661}\u{066C}\u{0662}\u{0663}\u{0664}",
        ),
    ];
    let comma: [(&str, &str); 4] = [
        ("1.234,50", "1.234"),
        ("12,50", "12"),
        ("1.234", "1.234"),
        ("5 kg", "5"),
    ];
    let cases = point
        .iter()
        .map(|c| ('.', c))
        .chain(comma.iter().map(|c| (',', c)));
    for (sign, (text, left)) in cases {
        for rtl in [false, true] {
            let text = format!("\t{text}");
            let k = if rtl {
                Knobs::rtl(200.0)
            } else {
                Knobs::ltr(200.0)
            };
            let k = k.stop(100.0, TabKind::Decimal { sign, leads: false });
            let laid = lay(&fonts, &text, &k);
            assert_eq!(laid.lines(), [&text[..]]);
            /* The physical right edge of what stands left of the stop. */
            let edge = |at: usize| {
                let (_, start, end) = laid.glyph(at);
                if rtl { start } else { end }
            };
            let what = format!("{text:?} {sign:?} rtl {rtl}");
            match left.char_indices().last() {
                Some((at, _)) => near(edge(1 + at), 100.0, &what),
                None => {
                    let (_, start, end) = laid.glyph(1);
                    near(if rtl { end } else { start }, 100.0, &what);
                }
            }
        }
    }
}

/// The decimal stop of a table cell's paragraph that has no other.
const CELL_STOP: TabKind = TabKind::Decimal {
    sign: '.',
    leads: true,
};

/// Issue #882 — such a stop takes every line of the paragraph without a tab:
/// the wrapped ones, the one a soft break opens, an empty one. Text wider
/// than the room in front of it starts at the line's edge.
#[test]
fn a_cells_decimal_stop_takes_every_line_without_a_tab() {
    let fonts = stack();
    for rtl in [false, true] {
        let knobs = |width: f32| {
            let k = if rtl {
                Knobs::rtl(width)
            } else {
                Knobs::ltr(width)
            };
            k.stop(50.0, CELL_STOP)
        };
        /* The physical right end of the integer part. */
        let edge = |laid: &Laid, at: usize| {
            let (_, start, end) = laid.glyph(at);
            if rtl { start } else { end }
        };
        /* A second number that has the room it needs on both sides of the
        stop, but not behind the first one. */
        let (second, units) = if rtl {
            ("1.2345678", 5)
        } else {
            ("1234567.2", 11)
        };
        let text = format!("12.5 {second}\u{2028}3.5");
        let laid = lay(&fonts, &text, &knobs(65.0));
        assert_eq!(laid.lines(), ["12.5 ", second, "3.5"], "rtl {rtl}");
        for at in [1, units, 17] {
            near(edge(&laid, at), 50.0, &format!("byte {at} rtl {rtl}"));
        }
        /* What stands in front of the stop there is the integer part in a
        left-to-right line, the fraction in a right-to-left one. */
        let (wide, first) = if rtl {
            ("1.234567890123", 13)
        } else {
            ("123456789012.5", 0)
        };
        let wide = lay(&fonts, wide, &knobs(200.0));
        near(wide.glyph(first).1, 0.0, "wider than the room");

        /* An empty paragraph, and an empty line: the caret waits at the stop. */
        for text in ["", "\u{2028}"] {
            let laid = lay(&fonts, text, &knobs(80.0));
            for line in &laid.para.lines {
                let x = line.origin.x;
                near(
                    if rtl { 80.0 - x } else { x },
                    50.0,
                    &format!("{text:?} rtl {rtl}"),
                );
            }
        }
    }
}

/// A table-of-contents line: the page number stays while it fits between
/// the text and the right stop, else it opens the next line with its tab,
/// flush right, leader and all.
#[test]
fn a_page_number_that_does_not_fit_goes_to_the_next_line() {
    let fonts = stack();
    let heading = "A heading that is long";
    let w = width(&fonts, heading);
    let number = width(&fonts, "123");
    let text = format!("{heading}\t123");
    let stop = |max: f32| {
        let mut k = Knobs::ltr(max);
        k.stops = vec![(max, TabKind::Right, Some(TabLeaderKind::Dot))];
        k
    };
    let fits = w + number + 0.1;
    let laid = lay(&fonts, &text, &stop(fits));
    assert_eq!(laid.lines(), [&text[..]], "a tab of a tenth of a px");
    near(laid.word("123").2, fits, "flush right");
    let laid = lay(&fonts, &text, &stop(fits - 0.5));
    assert_eq!(laid.lines(), [heading, "\t123"]);
    near(
        laid.word("123").2,
        fits - 0.5,
        "flush right on the next line",
    );
    let tab = laid.para.lines[1]
        .runs
        .iter()
        .flat_map(|r| &r.glyphs)
        .find(|g| g.leader.is_some());
    let fill = tab.expect("leader").leader.expect("a fill");
    assert_eq!(fill.kind, TabLeaderKind::Dot);
}

/// Issue #1488 — the dots of a contents list stand as far apart as the tab's
/// own font sets its full stops: Word repeats the character, and so does the
/// PDF. The two kinds that repeat none leave the distance to the painter.
#[test]
fn a_leader_is_as_dense_as_the_signs_of_its_font() {
    let amiri = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf").to_vec();
    let amiri = LoadedFont::parse("naskh".into(), amiri).expect("font");
    let amiri = HashMap::from([("naskh".to_string(), Arc::new(amiri))]);
    let mut seen = Vec::new();
    for fonts in [stack(), FontStack::from_faces(amiri, "naskh")] {
        let fill = |kind| {
            let mut knobs = Knobs::ltr(200.0);
            knobs.stops = vec![(200.0, TabKind::Right, Some(kind))];
            let laid = lay(&fonts, "Chapter\t7", &knobs);
            let runs = &laid.para.lines[0].runs;
            let tab = |r: &crate::boxes::VisualRun| {
                let fill = r.glyphs.iter().find_map(|g| g.leader)?;
                Some((r.font.clone(), fill.pitch(256.0)))
            };
            runs.iter().find_map(tab).expect("a leader")
        };
        for (kind, sign) in [(TabLeaderKind::Dot, '.'), (TabLeaderKind::Hyphen, '-')] {
            let (font, pitch) = fill(kind);
            let face = fonts.face(&font).expect("face");
            let wide = face.glyph_metrics(sign, 256.0).expect("the sign");
            let pitch = pitch.expect("the font has the sign") as f32;
            assert!(
                (pitch - wide.advance_width).abs() <= 0.5,
                "{sign} in {font}"
            );
            seen.push(pitch);
        }
        assert_eq!(fill(TabLeaderKind::MiddleDot).1, None);
        assert_eq!(fill(TabLeaderKind::Heavy).1, None);
    }
    assert_ne!(seen[0], seen[2], "each font its own: {seen:?}");
}

/// A right stop past the margin (a letter-size footer on an A4 page) is a
/// right stop at the end of the line; one between the end indent and the
/// margin is used where it is, and only that line runs to it.
#[test]
fn stops_past_the_end_of_the_line() {
    let fonts = stack();
    let prose = "words that go on until the paragraph has more than one line of them";
    for rtl in [false, true] {
        let (a, b) = if rtl {
            ("يسار", "رقم")
        } else {
            ("left", "page")
        };
        let base = |end: f32| Knobs {
            end,
            ..if rtl {
                Knobs::rtl(200.0)
            } else {
                Knobs::ltr(200.0)
            }
        };
        let text = format!("{a}\t{b}");
        for kind in [TabKind::Right, TabKind::Center, TabKind::DECIMAL_POINT] {
            let laid = lay(&fonts, &text, &base(0.0).stop(260.0, kind));
            assert_eq!(laid.lines(), [&text[..]]);
            near(laid.word(b).2, 200.0, "at the margin");
            let laid = lay(&fonts, &text, &base(30.0).stop(260.0, kind));
            near(laid.word(b).2, 170.0, "at the end indent");
        }
        let laid = lay(&fonts, &text, &base(30.0).stop(190.0, TabKind::Right));
        assert_eq!(laid.lines(), [&text[..]]);
        near(laid.word(a).1, 0.0, "the line starts where it started");
        near(laid.word(b).2, 190.0, "in the end indent, used");
        let laid = lay(&fonts, &text, &base(30.0).stop(175.0, TabKind::Left));
        assert_eq!(laid.lines(), [&text[..]], "the line runs to the margin");
        near(laid.word(b).1, 175.0, "a left stop too");
    }
    let k = Knobs {
        end: 60.0,
        ..Knobs::ltr(200.0)
    }
    .stop(150.0, TabKind::Left);
    let text = format!("a\tb {prose}");
    let laid = lay(&fonts, &text, &k);
    let end = laid.ink(0).1;
    assert!(end > 150.0 && end <= 200.0 + EPS, "line 0 ends at {end}");
    for i in 1..laid.para.lines.len() {
        assert!(laid.ink(i).1 <= 140.0 + EPS, "line {i}: {}", laid.ink(i).1);
    }
    /* An automatic stop lies inside the indents only. */
    let k = Knobs {
        end: 70.0,
        ..Knobs::ltr(200.0)
    };
    assert_eq!(lay(&fonts, "a\t\t\t\tb", &k).lines(), ["a\t\t\t", "\tb"]);
}

/// Justified text: what stands in front of the last tab keeps its place and
/// the tab keeps its width; only the text behind it is stretched. Behind a
/// right tab the room goes to the words, not to the tab.
#[test]
fn justification_stretches_the_text_behind_the_last_tab() {
    let fonts = stack();
    let text = "a b\tc d\tone two three four five six seven eight nine";
    for dir in [ShapingDirection::Ltr, ShapingDirection::Rtl] {
        let k = Knobs {
            dir,
            alignment: Alignment::Justify,
            ..Knobs::ltr(200.0)
        };
        let laid = lay(&fonts, text, &k);
        let plain = lay(
            &fonts,
            text,
            &Knobs {
                alignment: Alignment::Start,
                ..k.clone()
            },
        );
        assert_eq!(laid.lines(), plain.lines());
        near(laid.ink(0).1, 200.0, "flush at the margin");
        near(laid.ink(0).0, 0.0, "from the margin");
        if matches!(dir, ShapingDirection::Ltr) {
            for word in ["a", "b", "c", "d", "one"] {
                near(laid.word(word).1, plain.word(word).1, word);
            }
            assert!(laid.word("two").1 > plain.word("two").1 + 0.5);
        }
    }
    let k = Knobs {
        alignment: Alignment::Justify,
        ..Knobs::ltr(200.0)
    }
    .stop(200.0, TabKind::Right);
    let text = "label\tone two three four five six seven eight nine";
    let laid = lay(&fonts, text, &k);
    near(
        laid.word("one").1,
        laid.word("label").2,
        "the tab gives way",
    );
    near(laid.ink(0).1, 200.0, "the spaces do not");
    /* Arabic behind a tab: its spaces, or its letters too, behind the tab
    only. (A line that is 2 px wider squeezes its spaces for one more word.) */
    let arabic = "كتاب\tقلم مدرسة كتاب قلم مدرسة كتاب قلم مدرسة";
    for alignment in [Alignment::Justify, Alignment::LowKashida] {
        let k = Knobs {
            alignment,
            ..Knobs::rtl(118.0)
        };
        let laid = lay(&fonts, arabic, &k);
        let plain = lay(
            &fonts,
            arabic,
            &Knobs {
                alignment: Alignment::Start,
                ..k.clone()
            },
        );
        assert_eq!(laid.lines(), plain.lines());
        let (_, lo, hi) = laid.word("كتاب");
        let (_, plo, phi) = plain.word("كتاب");
        near(lo, plo, "the word in front of the tab");
        near(hi, phi, "is not stretched");
        near(laid.ink(0).1, 118.0, "the line is full");
        let (_, lo, hi) = laid.word("مدرسة");
        let (_, plo, phi) = plain.word("مدرسة");
        let longer = (hi - lo) - (phi - plo);
        match alignment.draws_out() {
            true => assert!(longer > 0.5, "drawn out by {longer}"),
            false => near(longer, 0.0, "a word keeps its width"),
        }
    }
}

/// A tab is measured from where the text in front of it really ends: with
/// kerning across the words, one that ends exactly on a stop goes to the
/// next one, one that ends a hair in front of it stays.
#[test]
fn the_pen_in_front_of_a_tab_is_exact() {
    let fonts = stack();
    let text = "To AV. Wa, Te\tX";
    let ink = lay(&fonts, text, &Knobs::ltr(400.0))
        .word("To AV. Wa, Te")
        .2;
    for (off, on_it) in [(0.0, true), (0.2, false)] {
        let k = Knobs::ltr(400.0)
            .stop(ink + off, TabKind::Left)
            .stop(300.0, TabKind::Left);
        let x = lay(&fonts, text, &k).word("X").1;
        near(x, if on_it { 300.0 } else { ink + off }, "the stop");
    }
}

/// The float-wrap composer and the plain one share the filler: a cutout far
/// below changes no line of a tabbed paragraph.
#[test]
fn the_wrap_composer_breaks_tabbed_lines_like_the_plain_one() {
    let fonts = stack();
    let text = "1.\tone two\tthree four five\tsix\u{2028}seven\t\t\teight nine ten\televen";
    let spans = [span(text.len(), PX)];
    let far = [WrapCutout {
        x0: 0.0,
        x1: 50.0,
        y0: 10_000.0,
        y1: 10_100.0,
    }];
    for alignment in [Alignment::Start, Alignment::Justify, Alignment::Center] {
        for dir in [ShapingDirection::Ltr, ShapingDirection::Rtl] {
            let k = Knobs {
                dir,
                alignment,
                start: 30.0,
                hanging: 30.0,
                end: 20.0,
                ..Knobs::ltr(150.0)
            }
            .stop(140.0, TabKind::Right);
            let plain = lay(&fonts, text, &k);
            let wrapped = layout_paragraph_wrapped(k.config(&fonts, text, &spans), &far);
            assert!(wrapped.degraded.is_none());
            let wrapped = Laid {
                text,
                para: wrapped.paragraph,
                rtl: plain.rtl,
            };
            assert_eq!(plain.lines(), wrapped.lines(), "{alignment:?} {dir:?}");
            for i in 0..plain.para.lines.len() {
                let (a, b) = (plain.ink(i), wrapped.ink(i));
                if a.0.is_finite() {
                    near(a.0, b.0, "line start");
                    near(a.1, b.1, "line end");
                }
            }
        }
    }
}

/// A fragment of a tabbed paragraph (its lines moved to the next column) is
/// laid out like the same lines of the whole.
#[test]
fn a_fragment_keeps_its_tabs() {
    let fonts = stack();
    let text = "1.\tone two three four five six\tseven eight\tnine ten eleven twelve";
    let k = Knobs {
        start: 30.0,
        hanging: 30.0,
        ..Knobs::ltr(120.0)
    };
    let whole = lay(&fonts, text, &k);
    assert!(whole.para.lines.len() >= 3, "{:?}", whole.lines());
    let from = whole.range(1).start;
    let spans = [span(text.len(), PX)];
    let part = |range: std::ops::Range<usize>, k: &Knobs| Laid {
        text,
        para: layout_paragraph_fragment(k.config(&fonts, text, &spans), range),
        rtl: false,
    };
    let tail = part(from..text.len(), &k);
    assert_eq!(tail.lines(), whole.lines()[1..]);
    for i in 0..tail.para.lines.len() {
        assert_eq!(
            tail.para.lines[i].origin.x,
            whole.para.lines[i + 1].origin.x
        );
        assert_eq!(tail.para.lines[i].width, whole.para.lines[i + 1].width);
    }
    /* A head that ends where a line wrapped: that line's trailing space
    still hangs, so its right tab leaves the same room. */
    let k = Knobs {
        stops: vec![(120.0, TabKind::Right, None)],
        ..k
    };
    let whole = lay(&fonts, text, &k);
    assert!(whole.lines()[0].ends_with(' '), "{:?}", whole.lines());
    let head = part(0..whole.range(0).end, &k);
    assert_eq!(head.lines(), whole.lines()[..1]);
    near(
        head.word("one").1,
        whole.word("one").1,
        "behind the right tab",
    );
}

/// A positional tab (`<w:ptab>`) whose place on the line is taken goes there
/// on the next line; alone on a line past its place it is nothing.
#[test]
fn a_positional_tab_past_its_place_goes_to_the_next_line() {
    let fonts = stack();
    let ptab = |at: usize, alignment| InlineObjectInfo {
        at: at as u32,
        width_px: 0.0,
        height_px: 0.0,
        kind: InlineObjectInfoKind::PositionalTab {
            alignment,
            relative_to: PTabRelativeTo::Margin,
            leader: PTabLeader::None,
        },
    };
    let text = "text past the middle\u{FFFC}then";
    let at = text.find('\u{FFFC}').expect("tab");
    let k = Knobs {
        objects: vec![ptab(at, PTabAlignment::Center)],
        ..Knobs::ltr(150.0)
    };
    assert!(width(&fonts, "text past the middle") > 75.0);
    let laid = lay(&fonts, text, &k);
    assert_eq!(laid.lines(), ["text past the middle", "\u{FFFC}then"]);
    let (_, lo, hi) = laid.word("then");
    near((lo + hi) / 2.0, 75.0, "centred on the next line");
    let k = Knobs {
        objects: vec![ptab(at, PTabAlignment::Left)],
        ..k
    };
    let laid = lay(&fonts, text, &k);
    assert_eq!(laid.lines(), ["text past the middle", "\u{FFFC}then"]);
    near(
        laid.word("then").1,
        0.0,
        "the leading margin of the next line",
    );
    let k = Knobs {
        start: 20.0,
        objects: vec![ptab(0, PTabAlignment::Left)],
        ..Knobs::ltr(150.0)
    };
    let laid = lay(&fonts, "\u{FFFC}then", &k);
    assert_eq!(laid.lines(), ["\u{FFFC}then"]);
    near(laid.word("then").1, 20.0, "past its place on a fresh line");
}

/// A soft hyphen in front of a tab ends no word: a line that ends there
/// draws no hyphen, and one inside the word behind a tab still works.
#[test]
fn soft_hyphens_around_a_tab() {
    let fonts = stack();
    let k = Knobs::ltr(60.0);
    let laid = lay(&fonts, "abcdefgh\u{AD}\tword", &k);
    assert_eq!(laid.lines(), ["abcdefgh\u{AD}", "\tword"]);
    assert!(laid.para.lines.iter().all(|l| l.hyphen.is_none()));
    let laid = lay(&fonts, "\tab\u{AD}cdefgh", &k);
    assert_eq!(laid.lines(), ["\tab\u{AD}", "cdefgh"]);
    assert!(!laid.para.lines[0].hyphen.is_none(), "a hyphen is drawn");
    assert!(laid.extent(0, laid.range(0)).1 <= 60.0 + EPS);
}

/* ---------------- the breaker over generated paragraphs ---------------- */

/// A small deterministic generator (xorshift): the same cases every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn within(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * (self.next() % 10_000) as f32 / 10_000.0
    }
}

const LATIN: [&str; 8] = ["a", "to", "word", "column", "1.", "12.5", "sentence", "(x)"];
const ARABIC: [&str; 8] = ["و", "من", "كتاب", "مدرسة", "أ", "المكتبة", "قلم", "بيت"];

/// Text with tabs in every position: leading, trailing, doubled, next to
/// spaces and soft breaks.
fn tabbed_text(rng: &mut Rng, words: &[&str]) -> String {
    let mut text = String::new();
    for _ in 0..rng.below(14) + 2 {
        match rng.below(12) {
            0..=2 => text.push('\t'),
            3 => text.push_str("\t\t"),
            4 => text.push_str(" \t"),
            5 => text.push('\u{2028}'),
            _ => text.push(' '),
        }
        text.push_str(words[rng.below(words.len())]);
    }
    if rng.below(4) == 0 {
        text.push('\t');
    }
    text
}

fn stops(rng: &mut Rng, max: f32) -> Vec<TabStopPx> {
    let kinds = [
        TabKind::Left,
        TabKind::Center,
        TabKind::Right,
        TabKind::DECIMAL_POINT,
    ];
    let mut stops: Vec<TabStopPx> = (0..rng.below(5))
        .map(|_| (rng.within(-20.0, max * 1.3), kinds[rng.below(4)], None))
        .collect();
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    stops
}

/// Over generated tab / width / indent / stop-list combinations, both
/// directions and every alignment, plain and beside a float: the lines hold
/// the whole text in order, no line's ink leaves its column on either side,
/// and none of them wrapped early — the next word, with the tab in front of
/// it if it brought one along, would not have fitted.
#[test]
fn generated_tabbed_paragraphs_fill_their_columns() {
    let fonts = stack();
    let mut rng = Rng(0x0808_0808_5EED);
    let (mut wrapped_lines, mut tabs) = (0, 0);
    for case in 0..900 {
        let rtl = rng.below(3) == 0;
        let words = if rtl { &ARABIC } else { &LATIN };
        let text = tabbed_text(&mut rng, words);
        let max = rng.within(60.0, 260.0);
        let start = [0.0, 0.0, rng.within(0.0, 30.0)][rng.below(3)];
        let k = Knobs {
            dir: if rtl {
                ShapingDirection::Rtl
            } else {
                ShapingDirection::Ltr
            },
            alignment: [
                Alignment::Start,
                Alignment::Start,
                Alignment::Justify,
                Alignment::Center,
                Alignment::End,
                Alignment::Distribute,
                Alignment::LowKashida,
            ][rng.below(7)],
            start,
            end: [0.0, rng.within(0.0, 20.0)][rng.below(2)],
            first_line: [0.0, rng.within(0.0, 20.0)][rng.below(2)],
            hanging: 0.0,
            stops: match rng.below(4) {
                0 => vec![(rng.within(-10.0, max * 1.2), CELL_STOP, None)],
                _ => stops(&mut rng, max),
            },
            grid: [36.0, 18.0, rng.within(5.0, 60.0)][rng.below(3)],
            ..Knobs::ltr(max)
        };
        let k = if rng.below(3) == 0 {
            Knobs {
                first_line: 0.0,
                hanging: start,
                ..k
            }
        } else {
            k
        };
        let laid = lay(&fonts, &text, &k);
        let why = |what: &str| format!("case {case}: {what}\n{:?}\n{:?}", text, laid.lines());
        /* The lines are the text, soft breaks apart. */
        assert_eq!(
            laid.lines().concat(),
            text.replace('\u{2028}', ""),
            "{}",
            why("text")
        );
        for i in 0..laid.para.lines.len() {
            let (lo, hi) = laid.ink(i);
            if !lo.is_finite() {
                continue;
            }
            assert!(
                hi <= max + EPS,
                "{}",
                why(&format!("line {i} ends at {hi}"))
            );
            assert!(lo >= -EPS, "{}", why(&format!("line {i} starts at {lo}")));
            tabs += laid.lines()[i].matches('\t').count();
        }
        wrapped_lines += laid.para.lines.len() - 1;
        assert_no_early_wrap(&fonts, &laid, &k, &why);
    }
    assert!(wrapped_lines > 900 && tabs > 1500, "{wrapped_lines} {tabs}");
}

/// Lay the text of every wrapped line out again with what follows it up to
/// the end of its first word, in the same width: it must not fit on one
/// line.
fn assert_no_early_wrap(
    fonts: &FontStack,
    laid: &Laid<'_>,
    k: &Knobs,
    why: &dyn Fn(&str) -> String,
) {
    let text = laid.text;
    for i in 0..laid.para.lines.len().saturating_sub(1) {
        let line = laid.range(i);
        let next = laid.range(i + 1);
        if line.end != next.start || line.is_empty() {
            continue; // a soft break
        }
        /* The next line's first tab and word (or the piece of one). */
        let rest = &text[next.start..];
        let lead = rest.len() - rest.trim_start_matches('\t').len();
        let lead = lead.min(1);
        let word = rest[lead..]
            .find([' ', '\t', '\u{2028}'])
            .map_or(rest.len(), |n| lead + n);
        let upto = line.start..next.start + word.max(1);
        let spans = [span(text.len(), k.px)];
        let plain = Knobs {
            alignment: Alignment::Start,
            ..k.clone()
        };
        let cfg = plain.config(fonts, text, &spans);
        let again = layout_paragraph_fragment(cfg, upto.clone());
        assert!(
            again.lines.len() > 1,
            "{}",
            why(&format!("line {i} wrapped early: {:?}", &text[upto]))
        );
    }
}

/// Stop lists no reader would hand over — NaN, infinities, negative and
/// duplicate stops, 64 of them — and columns narrower than a letter or of no
/// width: the breaker ends, and every byte is on a line.
#[test]
fn hostile_stop_lists_terminate() {
    let fonts = stack();
    let kinds = [
        TabKind::Left,
        TabKind::Center,
        TabKind::Right,
        TabKind::DECIMAL_POINT,
    ];
    let mut lists: Vec<Vec<TabStopPx>> = vec![
        (0..64).map(|i| (f32::NAN, kinds[i % 4], None)).collect(),
        (0..64)
            .map(|i| (f32::INFINITY, kinds[i % 4], None))
            .collect(),
        (0..64)
            .map(|i| (f32::NEG_INFINITY, kinds[i % 4], None))
            .collect(),
        (0..64).map(|i| (1.0e-30, kinds[i % 4], None)).collect(),
        (0..64)
            .map(|i| (50.0 + i as f32 * 1.0e-4, kinds[i % 4], None))
            .collect(),
        (0..64)
            .map(|i| (-1.0e30 + i as f32 * 3.2e28, kinds[i % 4], None))
            .collect(),
        (0..64)
            .map(|i| (i as f32 * 1.0e4, kinds[(i / 3) % 4], None))
            .collect(),
    ];
    let odd = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1.0e-30, 50.0];
    lists.extend(odd.map(|at| vec![(at, CELL_STOP, None)]));
    let texts = [
        "\t\t\t\t\t\t\t\t".to_string(),
        "a\tb\tc\td e f\tg".to_string(),
        "\u{0301}\t\u{0301}a\t\u{AD}b\t \t ".to_string(),
        format!("{}word", "\t".repeat(150)),
        format!("x\t{}", "y".repeat(60)),
        "أ\tab\tج\t12.5\tد".to_string(),
    ];
    /* (width, automatic grid, start indent, hanging indent) */
    let frames = [
        (0.0, 36.0, 0.0, 0.0),
        (1.0, 1.0e-30, 30.0, 60.0),
        (40.0, 0.05, 0.0, 0.0),
        (40.0, 1.0e30, 30.0, 60.0),
        (300.0, 36.0, 500.0, 0.0),
        (300.0, 0.05, 30.0, 60.0),
    ];
    for list in &lists {
        for text in &texts {
            for (max, grid, start, hanging) in frames {
                for dir in [ShapingDirection::Ltr, ShapingDirection::Rtl] {
                    let k = Knobs {
                        dir,
                        start,
                        hanging,
                        stops: list.clone(),
                        grid,
                        ..Knobs::ltr(max)
                    };
                    let laid = lay(&fonts, text, &k);
                    assert_eq!(laid.lines().concat(), *text);
                    for line in &laid.para.lines {
                        assert!(line.width.is_finite() && line.origin.x.is_finite());
                    }
                }
            }
        }
    }
}
