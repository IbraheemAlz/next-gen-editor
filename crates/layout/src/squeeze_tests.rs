//! Issue #1241 — a justified line squeezes its spaces to take one more word:
//! Word's own line ends (its PDF of `tools/layout-compare`, `make_probes.py`,
//! `justify`), in points. The number of a note stays with its word, and spaces
//! of different widths share the room of a line as Word shares it (#1363).

use crate::boxes::{LineBox, ParagraphBox, StyleSpan};
use crate::break_rules::{SpaceShares, takes_by_squeezing};
use crate::paragraph::{
    InlineObjectInfo, InlineObjectInfoKind, ParagraphConfig, SHAPED_GLYPHS, layout_paragraph,
    layout_paragraph_fragment,
};
use crate::probe::Probe;
use crate::tabs::{DEFAULT_TAB_GRID_PT, TabKind};
use crate::{BreakRules, WrapCutout, layout_paragraph_wrapped};
use std::collections::HashMap;
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection};

const LTR: ShapingDirection = ShapingDirection::Ltr;
const RTL: ShapingDirection = ShapingDirection::Rtl;

fn stack() -> FontStack {
    let face = |id: &str, bytes: &[u8]| {
        let face = LoadedFont::parse(id.into(), bytes.to_vec()).expect("font");
        (id.to_string(), Arc::new(face))
    };
    let faces = HashMap::from([
        face(
            "latin",
            include_bytes!("../../../ts/public/fonts/LiberationSerif-Regular.ttf"),
        ),
        face(
            "naskh",
            include_bytes!("../../../ts/fonts/Amiri-Regular.ttf"),
        ),
    ]);
    FontStack::from_faces(faces, "latin")
}

fn cfg<'a>(
    text: &'a str,
    width: f32,
    fonts: &'a FontStack,
    spans: &'a [StyleSpan],
    dir: ShapingDirection,
) -> ParagraphConfig<'a> {
    ParagraphConfig {
        text,
        fonts,
        inline_objects: &[],
        spans,
        base_direction: dir,
        max_width: width,
        line_height: 14.0,
        line_height_exact: false,
        alignment: Alignment::Justify,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: 12.0,
        tab_stops_px: &[],
        default_tab_px: DEFAULT_TAB_GRID_PT,
        hyphenation: None,
        breaks: BreakRules::default(),
        font_line: None,
    }
}

fn spans(text: &str) -> [StyleSpan; 1] {
    [StyleSpan {
        start: 0,
        end: text.len() as u32,
        px_size: 12.0,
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
    }]
}

fn lay(text: &str, width: f32, dir: ShapingDirection) -> ParagraphBox {
    layout_paragraph(cfg(text, width, &stack(), &spans(text), dir))
}

/// The text of every line, without the spaces it ends with.
fn lines<'t>(p: &ParagraphBox, text: &'t str) -> Vec<&'t str> {
    let end = |i: usize| match p.lines.get(i + 1) {
        Some(next) => next.source_start as usize,
        None => text.len(),
    };
    p.lines
        .iter()
        .enumerate()
        .map(|(i, l)| text[l.source_start as usize..end(i)].trim_end())
        .collect()
}

/// The advances of the U+0020s of `line`, the ones it ends with left out.
fn gaps(line: &LineBox, text: &str) -> Vec<f32> {
    let end = line
        .runs
        .iter()
        .map(|r| r.source_range.end)
        .max()
        .unwrap_or(0) as usize;
    let ink = text[..end].trim_end().len();
    let at = |r: &crate::VisualRun, g: &crate::PositionedGlyph| {
        (r.source_range.start + g.cluster) as usize
    };
    line.runs
        .iter()
        .flat_map(|r| r.glyphs.iter().map(move |g| (at(r, g), g.x_advance)))
        .filter(|(at, _)| *at < ink && text.as_bytes()[*at] == b' ')
        .map(|(_, advance)| advance)
        .collect()
}

/// Line ends of Word's own page on both sides of its two limits: how far the
/// next word runs over, how many spaces the line then has, how much room there
/// is without it, one space's width, and whether Word took the word.
#[test]
fn a_word_is_taken_where_word_takes_it() {
    let (times_12, times_10, arial_11, calibri_11) = (3.0, 2.5, 3.0562, 2.486);
    for (over, spaces, short, space, took) in [
        (8.221, 16, 15.427, times_12, true),
        (6.195, 15, 11.465, times_12, false),
        (6.275, 13, 12.059, times_12, true),
        (7.541, 11, 13.119, times_12, false),
        (10.076, 15, 19.878, arial_11, true),
        (11.763, 16, 8.411, arial_11, false),
        (5.101, 12, 9.615, times_10, true),
        (6.247, 12, 11.248, times_10, false),
        (8.450, 15, 15.693, calibri_11, false),
        (0.015, 19, 53.820, calibri_11, true),
    ] {
        let (with, without) = (spaces as f32 * space, (spaces - 1) as f32 * space);
        assert_eq!(
            takes_by_squeezing(over, with, short, without),
            took,
            "{over} over, {spaces} spaces, {short} short"
        );
    }
    assert!(
        !takes_by_squeezing(12.1, 48.0, 400.0, 45.0),
        "over a quarter"
    );
    assert!(takes_by_squeezing(0.7, 3.0, 30.0, 0.0), "one space alone");
    assert!(!takes_by_squeezing(0.7, 0.0, 30.0, 0.0), "no space at all");
}

const FIVE: &str = "the insurer paid nine thousand";

/// The natural width of `text` on one line.
fn wide(text: &str, dir: ShapingDirection) -> f32 {
    lay(text, 10_000.0, dir).lines[0].width
}

/// The line that takes one more word ends at the column's edge, and its spaces
/// lose the same each; the text behind it opens the next line.
#[test]
fn a_squeezed_line_ends_at_the_edge() {
    let text = format!("{FIVE} pounds and more of the same in the years that followed");
    let width = wide(FIVE, LTR) - 2.4;
    let p = lay(&text, width, LTR);
    assert_eq!(lines(&p, &text)[0], FIVE);
    let first = gaps(&p.lines[0], &text);
    assert_eq!(first.len(), 4);
    for gap in first {
        assert!((gap - (3.0 - 0.6)).abs() < 0.01, "{gap}");
    }
    /* The space the line ends with hangs. */
    assert!((p.lines[0].width - 3.0 - width).abs() < 0.01);
    /* A quarter is the limit. */
    let narrow = lay(&text, wide(FIVE, LTR) - 3.1, LTR);
    assert_eq!(lines(&narrow, &text)[0], "the insurer paid nine");
    let first = gaps(&narrow.lines[0], &text);
    assert!(first.iter().all(|gap| *gap > 3.0), "stretched: {first:?}");
}

/// A short word that leaves little room behind goes on: the spaces would lose
/// more than half of what they gain without it.
#[test]
fn a_line_that_is_nearly_full_is_stretched() {
    let text = "the insurer paid nine i pounds and more of the same";
    let full = wide("the insurer paid nine i", LTR);
    let first = |over: f32| lines(&lay(text, full - over, LTR), text)[0];
    assert_eq!(first(2.4), "the insurer paid nine i");
    assert_eq!(first(2.7), "the insurer paid nine");
}

/// The paragraph's last line and the line a soft break ends take their last
/// word too, and then end at the edge like the others.
#[test]
fn the_last_line_is_squeezed_too() {
    let width = wide(FIVE, LTR) - 2.4;
    let p = lay(FIVE, width, LTR);
    assert_eq!(lines(&p, FIVE), [FIVE]);
    assert!((p.lines[0].width - width).abs() < 0.01);
    let soft = format!("{FIVE}\u{2028}and then");
    let p = lay(&soft, width, LTR);
    assert_eq!(p.lines.len(), 2);
    assert!((p.lines[0].width - width).abs() < 0.01);
    assert_eq!(gaps(&p.lines[1], &soft), [3.0], "the last line is ragged");
}

/// Only what justification moves is squeezed: no no-break space, and nothing
/// in front of a tab.
#[test]
fn what_justification_keeps_keeps_its_width() {
    let text = "the\u{A0}insurer paid nine thousand pounds and more";
    let fits = "the\u{A0}insurer paid nine thousand";
    /* Three spaces of 3 pt may give 2.25. */
    let p = lay(text, wide(fits, LTR) - 2.2, LTR);
    assert_eq!(lines(&p, text)[0], fits);
    let p = lay(text, wide(fits, LTR) - 2.3, LTR);
    assert_eq!(lines(&p, text)[0], "the\u{A0}insurer paid nine");

    let text = "one two\tthe insurer paid nine thousand pounds and more";
    let fonts = stack();
    let spans = spans(text);
    let stops = [(60.0, TabKind::Left, None)];
    let at = |over: f32| {
        let mut cfg = cfg(text, 60.0 + wide(FIVE, LTR) - over, &fonts, &spans, LTR);
        cfg.tab_stops_px = &stops;
        layout_paragraph(cfg)
    };
    let p = at(2.4);
    assert_eq!(lines(&p, text)[0], format!("one two\t{FIVE}"));
    let first = gaps(&p.lines[0], text);
    assert_eq!(first[0], 3.0, "in front of the tab");
    assert!(
        first[1..].iter().all(|gap| (gap - 2.4).abs() < 0.01),
        "{first:?}"
    );
    assert_eq!(lines(&at(3.1), text)[0], "one two\tthe insurer paid nine");
}

/// Off in the older compatibility modes, and in text that is not justified.
#[test]
fn only_word_2013_and_later_squeeze() {
    let text = format!("{FIVE} pounds and more");
    let (fonts, spans) = (stack(), spans(&text));
    let width = wide(FIVE, LTR) - 2.4;
    let mut old = cfg(&text, width, &fonts, &spans, LTR);
    old.breaks.squeeze_spaces = false;
    assert_eq!(
        lines(&layout_paragraph(old), &text)[0],
        "the insurer paid nine"
    );
    let mut ragged = cfg(&text, width, &fonts, &spans, LTR);
    ragged.alignment = Alignment::Start;
    assert_eq!(
        lines(&layout_paragraph(ragged), &text)[0],
        "the insurer paid nine"
    );
}

/// Arabic text squeezes by the same rule, and no letter of the line is drawn
/// out for it.
#[test]
fn arabic_text_is_squeezed_at_its_spaces() {
    let five = "وافق الطرفان على هذه الشروط";
    let text = format!("{five} والأحكام الواردة في العقد كلها");
    let space = gaps(&lay(five, 10_000.0, RTL).lines[0], five)[0];
    let width = wide(five, RTL) - 0.8 * space;
    let p = lay(&text, width, RTL);
    assert_eq!(lines(&p, &text)[0], five);
    let line = &p.lines[0];
    for gap in gaps(line, &text) {
        assert!((gap - 0.8 * space).abs() < 0.01, "{gap}");
    }
    let drawn = line.runs.iter().flat_map(|r| &r.glyphs);
    assert_eq!(drawn.filter(|g| g.synthetic).count(), 0, "no Tatweel");
    /* The text ends at the left edge, the hanging space lies beyond it. */
    assert!((line.origin.x + space).abs() < 0.01, "{}", line.origin.x);
}

/// Beside a float and in the fragment of a cut paragraph a line ends where it
/// does in the whole one.
#[test]
fn every_composer_squeezes() {
    let text = format!("{FIVE} pounds and more of the same in the years that followed");
    let width = wide(FIVE, LTR) - 2.4;
    let whole = lay(&text, width, LTR);
    let (fonts, spans) = (stack(), spans(&text));
    let far = WrapCutout {
        x0: 0.0,
        x1: 10.0,
        y0: 5_000.0,
        y1: 5_010.0,
    };
    let beside = layout_paragraph_wrapped(cfg(&text, width, &fonts, &spans, LTR), &[far]);
    assert_eq!(lines(&beside.paragraph, &text), lines(&whole, &text));
    let cut = whole.lines[1].source_start as usize;
    let part = layout_paragraph_fragment(cfg(&text, width, &fonts, &spans, LTR), 0..cut);
    assert_eq!(
        part.lines[0].width.to_bits(),
        whole.lines[0].width.to_bits()
    );
}

/// Whether a line squeezes is asked with the widths the filler has: where no
/// line does, asking shapes a single space, and over many widths a justified
/// paragraph costs what it did.
#[test]
fn the_question_shapes_no_text_again() {
    let text = format!("{FIVE} pounds and more of the same in the years that followed, ").repeat(2);
    let (fonts, spans) = (stack(), spans(&text));
    let shaped = |width: f32, squeeze_spaces| {
        let mut cfg = cfg(&text, width, &fonts, &spans, LTR);
        cfg.breaks.squeeze_spaces = squeeze_spaces;
        SHAPED_GLYPHS.set(0);
        let p = layout_paragraph(cfg);
        let starts: Vec<u32> = p.lines.iter().map(|l| l.source_start).collect();
        (SHAPED_GLYPHS.get(), starts)
    };
    let (mut declined, mut together, mut before) = (0, 0, 0);
    for width in (60..400).step_by(11) {
        let (squeezed, now) = shaped(width as f32, true);
        let (stretched, then) = shaped(width as f32, false);
        if now == then {
            assert!(
                squeezed <= stretched + 1,
                "{width}: {squeezed}, {stretched}"
            );
            declined += 1;
        }
        together += squeezed;
        before += stretched;
    }
    assert!((3..28).contains(&declined), "{declined}");
    assert!(together <= before + before / 200, "{together}, {before}");
}

/// One span for the text of `text` and one for each of its object characters: the
/// mark of a note, a superscript as Word's style of it says (issue #1115).
fn spans_with_marks(text: &str) -> Vec<StyleSpan> {
    let [plain] = spans(text);
    let mut out: Vec<StyleSpan> = Vec::new();
    for (at, c) in text.char_indices() {
        let (start, end) = (at as u32, (at + c.len_utf8()) as u32);
        let mark = c == '\u{FFFC}';
        match out.last_mut() {
            Some(last) if !mark && last.baseline_shift_px == 0.0 => last.end = end,
            _ => out.push(StyleSpan {
                start,
                end,
                px_size: if mark {
                    crate::script_size(12.0, 0.65)
                } else {
                    12.0
                },
                baseline_shift_px: if mark { 12.0 } else { 0.0 },
                ..plain.clone()
            }),
        }
    }
    out
}

/// The lines of `text`, `#` for the number `mark` of a note at each of its
/// object characters.
fn lines_with_notes(text: &str, width: f32, mark: &str, alignment: Alignment) -> Vec<String> {
    let anchor = engine::NoteAnchor {
        kind: engine::NoteKind::Footnote,
        id: 2,
    };
    let note = |(at, _)| InlineObjectInfo {
        at: at as u32,
        width_px: 0.0,
        height_px: 0.0,
        kind: InlineObjectInfoKind::NoteMarker {
            text: mark.to_owned(),
            anchor: Some(anchor),
        },
    };
    let notes: Vec<InlineObjectInfo> = text.match_indices('\u{FFFC}').map(note).collect();
    let (fonts, spans) = (stack(), spans_with_marks(text));
    let p = layout_paragraph(ParagraphConfig {
        inline_objects: &notes,
        alignment,
        ..cfg(text, width, &fonts, &spans, LTR)
    });
    let shown = lines(&p, text);
    shown.iter().map(|l| l.replace('\u{FFFC}', "#")).collect()
}

/// Issue #912 — the number of a note is kerned like its text: Word sets the 11
/// of a note at 4.0 pt a digit in 8 pt, in a document that says nothing of
/// kerning. The line is measured as it is painted.
#[test]
fn the_number_of_a_note_is_kerned_like_its_text() {
    let text = "aaaa bbbb\u{FFFC} cc";
    let notes = [InlineObjectInfo {
        at: text.find('\u{FFFC}').expect("the note") as u32,
        width_px: 0.0,
        height_px: 0.0,
        kind: InlineObjectInfoKind::NoteMarker {
            text: "11".to_owned(),
            anchor: None,
        },
    }];
    let fonts = stack();
    let number = |unkerned: bool| {
        let mut spans = spans_with_marks(text);
        for span in &mut spans {
            span.fx.unkerned = unkerned;
        }
        let cfg = ParagraphConfig {
            inline_objects: &notes,
            alignment: Alignment::Start,
            ..cfg(text, 10_000.0, &fonts, &spans, LTR)
        };
        let measured = Probe::new(&cfg).advance(0, 0..text.len());
        let line = &layout_paragraph(cfg).lines[0];
        assert!((line.width - measured).abs() < 0.01, "{measured}");
        let mark = |r: &&crate::VisualRun| r.source_range.start == notes[0].at;
        let run = line.runs.iter().find(mark).expect("the number");
        run.glyphs.iter().map(|g| g.x_advance).sum::<f32>()
    };
    let digit = crate::script_size(12.0, 0.65) * 0.5;
    assert!(
        (number(true) - 2.0 * digit).abs() < 0.01,
        "{}",
        number(true)
    );
    assert!(number(false) < 2.0 * digit - 0.1, "{}", number(false));
}

/// The number of a note is a character of the word in front of it: both stand
/// on one line. The first case is a line of Word's own page.
#[test]
fn the_number_of_a_note_stays_with_its_word() {
    let text = "answered all three at once, and it did so with a severity that surprised even its \
                supporters.\u{FFFC} Such a reading has its limits, because the letters that \
                survive are those that somebody had a reason to keep.";
    let page = lines_with_notes(text, 425.15, "12", Alignment::Justify);
    assert!(page[0].ends_with("even its supporters.#"), "{page:?}");
    assert!(page[1].starts_with("Such a reading"), "{page:?}");

    let left = |text: &str, width: f32, mark: &str| {
        lines_with_notes(text, width, mark, Alignment::Start).join("|")
    };
    let two = wide("aaaa bbbb!", LTR) + 1.0;
    assert_eq!(left("aaaa bbbb!\u{FFFC} cc", two, "1"), "aaaa|bbbb!# cc");
    assert_eq!(left("aaaa bbbb! cc", two, "1"), "aaaa bbbb!|cc");
    /* Behind a space the line may end. */
    assert_eq!(left("aaaa bbbb! \u{FFFC} cc", two, "1"), "aaaa bbbb!|# cc");
    /* The author's own mark is text behind an empty number. */
    assert_eq!(left("aaaa bbbb!\u{FFFC}* cc", two, ""), "aaaa|bbbb!#* cc");
    /* A word no line can hold is cut as ever. */
    assert_eq!(
        left("bbbb!\u{FFFC}", two / 3.0, "1").replace('|', ""),
        "bbbb!#"
    );
}

/// Issue #1363 — lines of Word's own page (`justify-more`, part `two sizes`):
/// how many spaces of 8 and of 14 pt text they hold, the room all of them
/// shared, and what one of each size got. The page stands on a grid of a
/// quarter point.
#[test]
fn a_space_gets_what_word_gives_it() {
    for (small, large, room, at_8, at_14) in [
        (5, 8, -5.65, -0.28, -0.53),
        (14, 5, -5.55, -0.24, -0.45),
        (13, 4, 5.29, 0.26, 0.47),
        (4, 8, 9.00, 0.52, 0.86),
        (4, 8, 12.58, 0.68, 1.23),
        (4, 9, 19.69, 0.95, 1.76),
        (8, 5, 20.43, 1.28, 2.04),
        (9, 7, 29.04, 1.49, 2.23),
        (4, 7, 29.76, 2.27, 2.96),
        (6, 7, 47.87, 3.27, 4.04),
    ] {
        let mut widths = vec![2.0; small];
        widths.resize(small + large, 3.5);
        let shares = SpaceShares::of(&widths, room).expect("spaces");
        for (width, word) in [(2.0, at_8), (3.5, at_14)] {
            let ours = shares.at(width);
            assert!((ours - word).abs() < 0.08, "{room}: {ours}, Word {word}");
        }
    }
    assert_eq!(SpaceShares::of(&[], 3.0), None);
    /* Nothing changes for spaces of one width, not in the last bit. */
    let alike = SpaceShares::of(&[3.0; 7], 5.3).expect("spaces");
    assert_eq!(alike.at(3.0).to_bits(), (5.3_f32 / 7.0).to_bits());
}

/// What the spaces of the first line of `text` gain, `at` being where the text
/// changes from 8 to 14 px: the line `first`, `room` wider than its ink. The
/// lines have to end where the test says.
fn gains(first: &str, at: usize, room: f32) -> Vec<f32> {
    let text = format!("{first} incomprehensibilities and more");
    let [plain] = spans(&text);
    let span = |start: usize, end: usize, px_size| StyleSpan {
        start: start as u32,
        end: end as u32,
        px_size,
        ..plain.clone()
    };
    let (fonts, spans) = (stack(), [span(0, at, 8.0), span(at, text.len(), 14.0)]);
    let lay = |width: f32, alignment| {
        layout_paragraph(ParagraphConfig {
            alignment,
            ..cfg(&text, width, &fonts, &spans, LTR)
        })
    };
    let ink = {
        let alone = lay(10_000.0, Alignment::Start);
        let glyphs = alone.lines[0].runs.iter().flat_map(|r| {
            let start = r.source_range.start;
            r.glyphs.iter().map(move |g| (start + g.cluster, g))
        });
        let ink = glyphs.filter(|(byte, _)| (*byte as usize) < first.len());
        ink.map(|(_, g)| g.x_advance).sum::<f32>()
    };
    let p = lay(ink + room, Alignment::Justify);
    assert_eq!(lines(&p, &text)[0], first);
    let natural = |byte: usize| if byte < at { 2.0 } else { 3.5 };
    let bytes = first.match_indices(' ').map(|(byte, _)| byte);
    let line = gaps(&p.lines[0], &text);
    assert!((p.lines[0].width - 3.5 - ink - room).abs() < 0.01, "full");
    line.iter()
        .zip(bytes)
        .map(|(g, b)| g - natural(b))
        .collect()
}

/// A line of two sizes gives its wide spaces more, and takes more from them;
/// what goes beyond half of their widths is shared alike.
#[test]
fn the_spaces_of_two_sizes_share_by_their_widths() {
    let first = "one two three four five six seven eight";
    let at = first.find("five").expect("the larger text");
    /* Four spaces of 2 and three of 3.5: 18.5 together. */
    for (room, small, large) in [
        (-1.85, -0.2, -0.35),
        (3.7, 0.4, 0.7),
        (9.25, 1.0, 1.75),
        (9.25 + 7.0, 2.0, 2.75),
    ] {
        let gained = gains(first, at, room);
        let want = [small, small, small, small, large, large, large];
        let near = gained.iter().zip(want).all(|(g, w)| (g - w).abs() < 0.01);
        assert!(
            gained.len() == 7 && near,
            "{room}: {gained:?}, not {want:?}"
        );
    }
}

/// A space that is kerned with the letter behind it is no narrower space: in a
/// line of one look every space gains the same.
#[test]
fn a_kerned_space_gains_what_the_others_gain() {
    let first = "one Avenue two Alleys three ways";
    let text = format!("{first} incomprehensibilities and more");
    let ragged = gaps(&lay(first, 10_000.0, LTR).lines[0], first);
    assert!(ragged.iter().any(|g| *g < 2.95), "kerned: {ragged:?}");
    let full = lay(&text, wide(first, LTR) + 6.0, LTR);
    assert_eq!(lines(&full, &text)[0], first);
    for (after, before) in gaps(&full.lines[0], &text).iter().zip(ragged) {
        assert!((after - before - 1.2).abs() < 0.01, "{after} {before}");
    }
}
