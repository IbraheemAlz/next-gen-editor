//! Issues #885 / #886 — the number of a list item: where it stands, what
//! follows it, how it looks. The distances of the first tests were read off
//! Word's own page (Arial, 10 pt, points).

use super::*;
use crate::boxes::ParagraphBox;
use crate::paragraph::{
    FontLinePitch, layout_paragraph, layout_paragraph_fragment, layout_paragraph_wrapped,
};
use crate::tabs::{TabKind, TabStopPx};
use crate::wrap::WrapCutout;
use std::collections::HashMap;
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont};

const PX: f32 = 10.0;
const COLUMN: f32 = 300.0;
const LTR: ShapingDirection = ShapingDirection::Ltr;
const RTL: ShapingDirection = ShapingDirection::Rtl;

fn stack() -> FontStack {
    let faces: [(&str, &[u8]); 3] = [
        (
            "latin",
            include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf"),
        ),
        (
            "naskh",
            include_bytes!("../../../ts/fonts/Amiri-Regular.ttf"),
        ),
        (
            "symbols",
            include_bytes!("../../../ts/public/fonts/NotoSansSymbols2-Regular.ttf"),
        ),
    ];
    let faces: HashMap<String, Arc<LoadedFont>> = faces
        .iter()
        .map(|(id, bytes)| {
            let face = LoadedFont::parse((*id).to_string(), bytes.to_vec()).expect("font");
            ((*id).to_string(), Arc::new(face))
        })
        .collect();
    FontStack::from_faces(faces, "latin")
        .with_priority(Script::Arabic, &["naskh"])
        .with_priority(Script::Common, &["latin"])
}

/// A list item: Word's defaults for a second-level one, which each test
/// changes where it needs to.
#[derive(Clone)]
struct Item {
    number: ListMarker,
    text: String,
    dir: ShapingDirection,
    alignment: Alignment,
    column: f32,
    start: f32,
    hanging: f32,
    first_line: f32,
    stops: Vec<TabStopPx>,
    pitch: Option<FontLinePitch>,
}

impl Item {
    fn new(number: &str, dir: ShapingDirection) -> Self {
        let word = if dir == LTR { "item " } else { "كلمة " };
        Item {
            number: number.into(),
            text: word.repeat(20).trim_end().to_string(),
            dir,
            alignment: Alignment::Start,
            column: COLUMN,
            start: 36.0,
            hanging: 18.0,
            first_line: 0.0,
            stops: Vec::new(),
            pitch: None,
        }
    }

    fn suffix(mut self, suffix: LvlSuffix) -> Self {
        self.number.suffix = suffix;
        self
    }

    fn align(mut self, align: LvlAlign) -> Self {
        self.number.align = align;
        self
    }

    fn indents(mut self, start: f32, hanging: f32, first_line: f32) -> Self {
        (self.start, self.hanging, self.first_line) = (start, hanging, first_line);
        self
    }

    fn with<R>(&self, fonts: &FontStack, lay: impl FnOnce(ParagraphConfig<'_>) -> R) -> R {
        let spans = [plain(self.text.len() as u32, PX)];
        lay(ParagraphConfig {
            text: &self.text,
            fonts,
            inline_objects: &[],
            spans: &spans,
            base_direction: self.dir,
            max_width: self.column,
            line_height: 14.0,
            line_height_exact: false,
            alignment: self.alignment,
            indent_start_px: self.start,
            indent_end_px: 0.0,
            first_line_indent_px: self.first_line,
            hanging_indent_px: self.hanging,
            marker_text: Some(self.number.clone()),
            px_size_for_marker: PX,
            tab_stops_px: &self.stops,
            default_tab_px: 36.0,
            hyphenation: None,
            breaks: Default::default(),
            font_line: self.pitch,
        })
    }

    fn lay(&self, fonts: &FontStack) -> Laid {
        self.laid(self.with(fonts, layout_paragraph))
    }

    fn laid(&self, para: ParagraphBox) -> Laid {
        Laid {
            para,
            column: self.column,
            dir: self.dir,
        }
    }
}

/// A laid-out item, measured from the margin its lines start at.
struct Laid {
    para: ParagraphBox,
    column: f32,
    dir: ShapingDirection,
}

impl Laid {
    fn extent(&self, line: &LineBox) -> (f32, f32) {
        let (x0, x1) = (line.origin.x, line.origin.x + line.width);
        match self.dir {
            ShapingDirection::Ltr => (x0, x1),
            ShapingDirection::Rtl => (self.column - x1, self.column - x0),
        }
    }

    fn number(&self) -> (f32, f32) {
        self.extent(&self.para.marker.as_ref().expect("a number").line)
    }

    /// Where the text of line `i` starts.
    fn text(&self, i: usize) -> f32 {
        self.extent(&self.para.lines[i]).0
    }
}

#[track_caller]
fn near(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() < 0.05,
        "{what}: expected {expected}, got {actual}"
    );
}

/// The advance of `s` at [`PX`] in the face an item of this direction shows
/// digits and signs in.
fn width(fonts: &FontStack, dir: ShapingDirection, s: &str) -> f32 {
    let face = if dir == LTR { "latin" } else { "naskh" };
    let face = fonts.face(face).expect("face");
    text_pipeline::shape_text(face, s, LTR, PX).total_advance
}

/// The tab behind a number is a tab like any other: the text goes to its
/// indent, and where the number has outgrown its gutter, to the next stop.
/// The number itself never moves (it used to slide into the page's margin so
/// that its end met the text).
#[test]
fn a_tab_takes_the_text_to_the_next_stop() {
    let fonts = stack();
    for dir in [LTR, RTL] {
        for (number, stop, text_at) in [
            ("9.", None, 36.0),
            ("100.", None, 72.0),
            ("1.2.3.4.", Some(72.0), 72.0),
            ("1.2.3.4.", Some(60.0), 60.0),
            /* A stop in the gutter is a stop too. */
            ("9.", Some(30.0), 30.0),
        ] {
            let mut item = Item::new(number, dir);
            item.stops = stop
                .map(|at| (at, TabKind::Left, None))
                .into_iter()
                .collect();
            let laid = item.lay(&fonts);
            let what = format!("{number} {dir:?} {stop:?}");
            near(laid.number().0, 18.0, &what);
            near(laid.number().1, 18.0 + width(&fonts, dir, number), &what);
            near(laid.text(0), text_at, &what);
            near(laid.text(1), 36.0, &what);
            assert_eq!(laid.para.marker.as_ref().unwrap().text, number);
        }
    }
}

/// `<w:suff>` space and nothing: the text right behind the number, whatever
/// the indent; the lines below hang at the indent.
#[test]
fn a_space_or_nothing_follows_the_number() {
    let fonts = stack();
    for dir in [LTR, RTL] {
        for (suffix, gap) in [(LvlSuffix::Space, " "), (LvlSuffix::Nothing, "")] {
            for number in ["1.", "100."] {
                let laid = Item::new(number, dir).suffix(suffix).lay(&fonts);
                let what = format!("{number} {suffix:?} {dir:?}");
                near(laid.number().0, 18.0, &what);
                let end = 18.0 + width(&fonts, dir, number) + width(&fonts, dir, gap);
                near(laid.text(0), end, &what);
                near(laid.text(1), 36.0, &what);
            }
        }
    }
}

/// `<w:lvlJc>`: the number starts, is centred or ends where its line starts,
/// and the text does not care. In a right-to-left item too: `end` is the end
/// of the reading direction.
#[test]
fn a_number_is_aligned_to_the_start_of_its_line() {
    let fonts = stack();
    for dir in [LTR, RTL] {
        for number in ["1.", "99."] {
            let w = width(&fonts, dir, number);
            for (align, before) in [
                (LvlAlign::Start, 0.0),
                (LvlAlign::Center, w / 2.0),
                (LvlAlign::End, w),
            ] {
                let laid = Item::new(number, dir).align(align).lay(&fonts);
                let what = format!("{number} {align:?} {dir:?}");
                near(laid.number().0, 18.0 - before, &what);
                near(laid.text(0), 36.0, &what);
                near(laid.text(1), 36.0, &what);
            }
        }
    }
    /* Indent 72, hanging 22: a wide one that ends at the line's start leaves
    the whole gutter free. */
    let wide = Item::new("100.", LTR).indents(72.0, 22.0, 0.0);
    let laid = wide.align(LvlAlign::End).lay(&fonts);
    near(laid.number().1, 50.0, "ends there");
    near(laid.text(0), 72.0, "the indent");
}

/// Without a hanging indent there is no gutter: the number stands where the
/// line starts and the text at the next stop of the page.
#[test]
fn a_number_without_a_gutter_pushes_its_text_along() {
    let fonts = stack();
    for dir in [LTR, RTL] {
        for (indents, number_at, text_at, second) in [
            ((0.0, 0.0, 0.0), 0.0, 36.0, 0.0),
            ((0.0, 0.0, 36.0), 36.0, 72.0, 0.0),
            ((50.0, 10.0, 0.0), 40.0, 50.0, 50.0),
            ((20.0, 20.0, 0.0), 0.0, 20.0, 20.0),
        ] {
            let (start, hanging, first) = indents;
            let laid = Item::new("1.", dir)
                .indents(start, hanging, first)
                .lay(&fonts);
            let what = format!("{indents:?} {dir:?}");
            near(laid.number().0, number_at, &what);
            near(laid.text(0), text_at, &what);
            near(laid.text(1), second, &what);
        }
    }
}

/// A level that shows nothing (`<w:numFmt w:val="none"/>` without a text)
/// still has what follows its number.
#[test]
fn an_empty_number_keeps_its_tab() {
    let fonts = stack();
    let laid = Item::new("", LTR).lay(&fonts);
    assert!(laid.para.marker.is_none(), "nothing to draw");
    near(laid.text(0), 36.0, "a tab from 18");
    let laid = Item::new("", LTR).suffix(LvlSuffix::Space).lay(&fonts);
    near(
        laid.text(0),
        18.0 + width(&fonts, LTR, " "),
        "a space from 18",
    );
}

/// The number has a look of its own (its caller resolves it: the mark's under
/// the level's), and the line is as high as the bigger of the two.
#[test]
fn a_number_is_drawn_in_its_own_look() {
    let fonts = stack();
    let pitch = Some(FontLinePitch {
        multiple: 1.0,
        at_least: 0.0,
        empty: (0.0, 0.0),
    });
    let red = [192, 0, 0, 255];
    let look = |px: f32| StyleSpan {
        color: red,
        bold: true,
        italic: true,
        strike: true,
        ..plain(2, px)
    };
    let height = |pitch, px: f32| {
        let mut item = Item::new("1.", LTR);
        item.pitch = pitch;
        item.number.spans = vec![look(px)];
        let laid = item.lay(&fonts);
        let marker = laid.para.marker.clone().unwrap();
        let attrs = &marker.line.runs[0].attrs;
        assert_eq!((attrs.px_size, attrs.color), (px, red));
        assert!(attrs.faux_bold && attrs.faux_italic && attrs.strike);
        let first = &laid.para.lines[0];
        assert_eq!(first.runs[0].attrs.px_size, PX, "the text keeps its own");
        assert_eq!(marker.line.origin.y, first.origin.y);
        assert_eq!(marker.line.baseline, first.baseline);
        assert_eq!(marker.line.height, first.height);
        let second = laid.para.lines[1].height;
        (first.height, second)
    };
    for pitch in [pitch, None] {
        let (small, below) = height(pitch, 6.0);
        assert_eq!(small, below, "a smaller number changes no line");
        let (big, below) = height(pitch, 28.0);
        assert_eq!(small, below);
        assert!(big > 2.0 * below, "{big} over {below}");
    }
    /* The font's own pitch: the line of a 28 pt number is one of 28 pt text. */
    let (a, d) = fonts.face("latin").unwrap().line_metrics().scaled(28.0);
    near(height(pitch, 28.0).0, a + d, "28 pt");
}

/// Digits read left to right in a right-to-left number too: `10.` shows its
/// full stop on the left of its digits (it used to come out as `.01`). A
/// letter keeps its place, and a Latin one its face.
#[test]
fn a_right_to_left_number_reads_in_its_own_order() {
    let fonts = stack();
    let drawn = |number: &str, dir| {
        let laid = Item::new(number, dir).lay(&fonts);
        let marker = laid.para.marker.unwrap();
        let runs = marker.line.runs.iter();
        let glyphs = runs.flat_map(|run| {
            run.glyphs.iter().map(|g| {
                let at = (run.source_range.start + g.cluster) as usize;
                (run.font.clone(), marker.text[at..].chars().next().unwrap())
            })
        });
        glyphs.collect::<Vec<_>>()
    };
    let text = |drawn: &[(String, char)]| drawn.iter().map(|(_, c)| *c).collect::<String>();
    let ten = drawn("10.", RTL);
    assert_eq!(text(&ten), ".10");
    assert!(ten.iter().all(|(face, _)| face == "naskh"), "{ten:?}");
    assert_eq!(text(&drawn("أ)", RTL)), ")أ");
    let latin = drawn("a.", RTL);
    assert_eq!(text(&latin), ".a");
    assert!(latin.iter().all(|(face, _)| face == "latin"), "{latin:?}");
    let ltr = drawn("10.", LTR);
    assert_eq!(text(&ltr), "10.");
    assert!(ltr.iter().all(|(face, _)| face == "latin"));
}

/// A bullet font stays a bullet font, whatever the direction; what it lacks
/// comes from another face, and only what none has is a box. Issue #996 — a
/// tick with its variation selector is a tick.
#[test]
fn a_bullet_keeps_its_face_and_paints_no_stray_box() {
    let fonts = stack();
    let boxed = fonts.face("latin").unwrap().glyph_id('\u{25A1}').unwrap();
    for dir in [LTR, RTL] {
        let mut item = Item::new("\u{2714}\u{FE0F}", dir);
        for family in [Some("symbols"), None] {
            item.number.spans = vec![StyleSpan {
                font_family: family.map(str::to_string),
                ..plain(6, PX)
            }];
            let marker = item.lay(&fonts).para.marker.unwrap();
            let glyphs: Vec<_> = (marker.line.runs.iter())
                .flat_map(|r| r.glyphs.iter().map(|g| (r.font.as_str(), g.id)))
                .filter(|(_, id)| *id != 0)
                .collect();
            let tick = fonts.face("symbols").unwrap().glyph_id('\u{2714}').unwrap();
            assert!(glyphs.contains(&("symbols", tick)), "{dir:?} {glyphs:?}");
            assert!(
                !glyphs
                    .iter()
                    .any(|&(font, id)| font == "latin" && id == boxed),
                "{dir:?} {glyphs:?}"
            );
        }
    }
    let marker = Item::new("\u{4E2D}", LTR).lay(&fonts).para.marker.unwrap();
    assert_eq!(marker.line.runs[0].glyphs[0].id, boxed, "no face draws it");
}

/// The number is part of its line: a centred or right-aligned item keeps it
/// beside the text, a justified one stretches the text alone.
#[test]
fn the_alignment_moves_number_and_text_together() {
    let fonts = stack();
    for dir in [LTR, RTL] {
        let mut item = Item::new("1.", dir);
        item.text.truncate(item.text.find(' ').unwrap());
        let start = item.lay(&fonts);
        let ink = start.para.lines[0].width;
        for (alignment, moved) in [
            (Alignment::Center, (COLUMN - 36.0 - ink) / 2.0),
            (Alignment::End, COLUMN - 36.0 - ink),
        ] {
            item.alignment = alignment;
            let laid = item.lay(&fonts);
            let what = format!("{alignment:?} {dir:?}");
            near(laid.number().0, 18.0 + moved, &what);
            near(laid.text(0), 36.0 + moved, &what);
        }
    }
    let mut item = Item::new("1.", LTR);
    item.alignment = Alignment::Justify;
    let laid = item.lay(&fonts);
    near(laid.number().0, 18.0, "justified: the number");
    near(laid.text(0), 36.0, "the text's start");
    let line = &laid.para.lines[0];
    let hang = width(&fonts, LTR, " ");
    near(line.origin.x + line.width - hang, COLUMN, "its end");
}

/// An empty item shows its number, and the caret stands where the text will.
#[test]
fn an_empty_item_has_its_number_and_its_caret_behind_it() {
    let fonts = stack();
    for dir in [LTR, RTL] {
        let mut item = Item::new("1.", dir);
        item.text.clear();
        let laid = item.lay(&fonts);
        assert_eq!(laid.para.lines.len(), 1);
        near(laid.number().0, 18.0, "the number");
        near(laid.text(0), 36.0, "the caret");
    }
}

/// Only the piece that starts the paragraph has the number, and only its
/// first line the number's place.
#[test]
fn a_later_piece_of_an_item_has_no_number() {
    let fonts = stack();
    let item = Item::new("1.", LTR);
    let whole = item.lay(&fonts);
    let second = whole.para.lines[1].source_start as usize;
    let len = item.text.len();
    let tail = item.laid(item.with(&fonts, |cfg| layout_paragraph_fragment(cfg, second..len)));
    assert!(tail.para.marker.is_none());
    near(tail.text(0), 36.0, "at the indent");
    let head = item.laid(item.with(&fonts, |cfg| layout_paragraph_fragment(cfg, 0..second)));
    assert_eq!(head.number(), whole.number());
    near(head.text(0), 36.0, "behind its number");
}

/// Beside a float the line starts at the float's edge, and so do the number
/// and the tab behind it. (The number used to be drawn over the float.)
#[test]
fn a_number_beside_a_float_stands_beside_it() {
    let fonts = stack();
    for dir in [LTR, RTL] {
        let (x0, x1) = if dir == LTR {
            (0.0, 90.0)
        } else {
            (210.0, 300.0)
        };
        let cut = |x0, x1| WrapCutout {
            x0,
            x1,
            y0: 0.0,
            y1: 14.0,
        };
        let item = Item::new("1.", dir);
        let wrapped = item.with(&fonts, |cfg| layout_paragraph_wrapped(cfg, &[cut(x0, x1)]));
        assert!(wrapped.degraded.is_none());
        let laid = item.laid(wrapped.paragraph);
        near(laid.number().0, 90.0, "the float's edge");
        near(laid.text(0), 108.0, "the page's next stop");
        near(laid.text(1), 36.0, "below it, the indent");
        /* A float that leaves the first line no room at all: the number goes
        down with the text. */
        let item = Item::new("1.", dir);
        let wrapped = item.with(&fonts, |cfg| {
            layout_paragraph_wrapped(cfg, &[cut(f32::NEG_INFINITY, f32::INFINITY)])
        });
        let laid = item.laid(wrapped.paragraph);
        assert!(laid.para.lines[0].origin.y >= 14.0);
        let marker = laid.para.marker.as_ref().unwrap();
        assert_eq!(marker.line.origin.y, laid.para.lines[0].origin.y);
        near(laid.number().0, 18.0, "in its gutter");
    }
}

/// A number that leaves its text no room has the first line to itself; the
/// text goes on below, at the indent, and nothing of it is lost.
#[test]
fn a_number_without_room_behind_it_stands_alone() {
    let fonts = stack();
    for dir in [LTR, RTL] {
        for suffix in [LvlSuffix::Tab, LvlSuffix::Space, LvlSuffix::Nothing] {
            let number = "1000000000000.";
            let mut item = Item::new(number, dir).suffix(suffix);
            item.column = 18.0 + width(&fonts, dir, number) + 1.0;
            let laid = item.lay(&fonts);
            let what = format!("{suffix:?} {dir:?}");
            near(laid.number().0, 18.0, &what);
            let first = &laid.para.lines[0];
            assert!(first.runs.is_empty(), "{what}");
            assert_eq!(
                (first.source_start, laid.para.lines[1].source_start),
                (0, 0)
            );
            assert!(first.height > 0.0);
            assert_eq!(laid.para.lines[1].origin.y, first.height);
            near(laid.text(1), 36.0, &what);
            let shown: usize = (laid.para.lines.iter().flat_map(|l| &l.runs))
                .map(|r| r.source_range.len())
                .sum();
            assert_eq!(shown, item.text.len(), "{what}");
        }
    }
    /* A long word is cut behind a number like behind any tab that opens its
    line, as long as a letter fits. */
    let mut item = Item::new("1.", LTR);
    item.text = "W".repeat(60);
    let laid = item.lay(&fonts);
    near(laid.text(0), 36.0, "beside its number");
    assert!(laid.para.lines[0].width > COLUMN - 36.0 - 10.0);
    /* Where the lines below are no wider, moving down would help nothing. */
    let mut item = Item::new("1.", LTR).indents(18.0, 18.0, 0.0);
    item.column = 20.0;
    item.text = "W".to_string();
    let laid = item.lay(&fonts);
    assert_eq!(laid.para.lines.len(), 1);
}

/// Issue #1115 — a note mark in a superscript span (`<w:vertAlign>`, which
/// `materialize_span` has already shrunk to 65 % and raised) is drawn at that
/// span's own size and raise, as an ordinary superscript is, not shrunk again
/// to 42 % of the text. A plain span still gets the mark's reduced size and
/// its raise, and the mark is as wide in both (same size, same height).
#[test]
fn note_marker_of_a_superscript_span_is_not_shrunk_twice() {
    use crate::paragraph::{
        InlineObjectInfo, InlineObjectInfoKind, NOTE_MARK_RAISE, NOTE_MARK_SCALE,
    };
    let fonts = stack();
    let text = "ab\u{FFFC}";
    /* (size, raise, advance) of the mark's run in the span given. */
    let mark = |span: StyleSpan| {
        let objects = [InlineObjectInfo {
            at: 2,
            width_px: 0.0,
            height_px: 0.0,
            kind: InlineObjectInfoKind::NoteMarker {
                text: "1".to_string(),
                anchor: None,
            },
        }];
        let spans = [span];
        let para = layout_paragraph(ParagraphConfig {
            text,
            fonts: &fonts,
            inline_objects: &objects,
            spans: &spans,
            base_direction: LTR,
            max_width: COLUMN,
            line_height: 14.0,
            line_height_exact: false,
            alignment: Alignment::Start,
            indent_start_px: 0.0,
            indent_end_px: 0.0,
            first_line_indent_px: 0.0,
            hanging_indent_px: 0.0,
            marker_text: None,
            px_size_for_marker: PX,
            tab_stops_px: &[],
            default_tab_px: 36.0,
            hyphenation: None,
            breaks: Default::default(),
            font_line: None,
        });
        let run = para.lines[0]
            .runs
            .iter()
            .find(|r| r.source_range.contains(&2))
            .expect("the note mark");
        let advance: f32 = run.glyphs.iter().map(|g| g.x_advance).sum();
        (run.attrs.px_size, run.attrs.baseline_shift_px, advance)
    };
    let len = text.len() as u32;
    let plain_size = 10.0;
    let (size, raise, plain_advance) = mark(plain(len, plain_size));
    near(size, plain_size * NOTE_MARK_SCALE, "a plain span: the mark's size");
    near(raise, plain_size * NOTE_MARK_RAISE, "a plain span: its raise");

    /* What `materialize_span` gives a `<w:vertAlign w:val="superscript"/>`
    span of 10 pt text: 65 % of the size, raised by the superscript shift. */
    let sup_size = plain_size * NOTE_MARK_SCALE;
    let sup = StyleSpan {
        baseline_shift_px: plain_size * NOTE_MARK_RAISE,
        ..plain(len, sup_size)
    };
    let (size, raise, sup_advance) = mark(sup);
    near(size, sup_size, "a superscript span: the mark is its size, not 42 %");
    near(raise, plain_size * NOTE_MARK_RAISE, "a superscript span: no second raise");
    near(sup_advance, plain_advance, "the same mark, the same width");
}

/// The first line that wraps behind a number is as wide as what the number
/// leaves: no letter runs past the column.
#[test]
fn the_first_line_ends_inside_its_column() {
    let fonts = stack();
    for dir in [LTR, RTL] {
        for (number, suffix) in [
            ("1.", LvlSuffix::Tab),
            ("100.", LvlSuffix::Tab),
            ("100.", LvlSuffix::Space),
        ] {
            let laid = Item::new(number, dir).suffix(suffix).lay(&fonts);
            for (i, line) in laid.para.lines.iter().enumerate() {
                let hang = if i + 1 < laid.para.lines.len() {
                    3.5
                } else {
                    0.0
                };
                let end = laid.extent(line).1;
                assert!(end <= COLUMN + hang, "{number} {dir:?} line {i}: {end}");
            }
        }
    }
}
