use crate::boxes::{LineBox, ParagraphBox, StyleSpan};
use crate::guide::{GuideBox, WordGuide};
use crate::paragraph::{ParagraphConfig, layout_paragraph, layout_paragraph_fragment};
use crate::tabs::DEFAULT_TAB_GRID_PT;
use crate::{BreakRules, WrapCutout, layout_fragment_wrapped, layout_paragraph_wrapped};
use engine::phonetic_guide::GuideAlign;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection};

const PX: f32 = 20.0;
const SMALL: f32 = 10.0;
const RAISE: f32 = 18.0;
const LTR: ShapingDirection = ShapingDirection::Ltr;
const RTL: ShapingDirection = ShapingDirection::Rtl;

fn stack() -> FontStack {
    let face = |id: &str, bytes: &[u8]| {
        let face = LoadedFont::parse(id.into(), bytes.to_vec()).expect("font");
        (id.to_string(), Arc::new(face))
    };
    let latin = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
    let naskh = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf");
    let faces = HashMap::from([face("latin", latin), face("naskh", naskh)]);
    FontStack::from_faces(faces, "latin")
}

fn span(text: &str, px_size: f32) -> StyleSpan {
    StyleSpan {
        start: 0,
        end: text.len() as u32,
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
        fx: Default::default(),
    }
}

/// `small` over the first `word` in `text`.
fn guide(text: &str, word: &str, small: &str, align: GuideAlign) -> WordGuide {
    let start = text.find(word).expect("the word") as u32;
    WordGuide {
        word: start..start + word.len() as u32,
        text: small.into(),
        spans: vec![span(small, SMALL)],
        align,
        raise_px: RAISE,
    }
}

struct Page<'a> {
    text: &'a str,
    guides: &'a [WordGuide],
    width: f32,
    dir: ShapingDirection,
    alignment: Alignment,
}

impl Page<'_> {
    fn with<T>(&self, lay: impl FnOnce(ParagraphConfig<'_>) -> T) -> T {
        self.spanned(&[span(self.text, PX)], lay)
    }

    fn spanned<T>(&self, spans: &[StyleSpan], lay: impl FnOnce(ParagraphConfig<'_>) -> T) -> T {
        lay(ParagraphConfig {
            text: self.text,
            fonts: &stack(),
            inline_objects: &[],
            spans,
            base_direction: self.dir,
            max_width: self.width,
            line_height: 24.0,
            line_height_exact: false,
            alignment: self.alignment,
            indent_start_px: 0.0,
            indent_end_px: 0.0,
            first_line_indent_px: 0.0,
            hanging_indent_px: 0.0,
            marker_text: None,
            px_size_for_marker: PX,
            tab_stops_px: &[],
            default_tab_px: DEFAULT_TAB_GRID_PT,
            hyphenation: None,
            breaks: BreakRules {
                guides: self.guides,
                ..BreakRules::default()
            },
            font_line: Some(crate::paragraph::FontLinePitch {
                multiple: 1.0,
                at_least: 0.0,
                empty: (16.0, 4.0),
            }),
        })
    }
}

fn page<'a>(text: &'a str, guides: &'a [WordGuide]) -> Page<'a> {
    Page {
        text,
        guides,
        width: 400.0,
        dir: LTR,
        alignment: Alignment::Start,
    }
}

fn lay(text: &str, guides: &[WordGuide]) -> ParagraphBox {
    page(text, guides).with(layout_paragraph)
}

/// The left edge, the width and the byte of every letter of `line`, from left
/// to right.
fn letters(line: &LineBox) -> Vec<(f32, f32, u32)> {
    let mut x = 0.0;
    let mut out = Vec::new();
    for run in &line.runs {
        for g in &run.glyphs {
            out.push((
                x + g.x_offset,
                g.x_advance,
                run.source_range.start + g.cluster,
            ));
            x += g.x_advance;
        }
    }
    out
}

/// From where to where the bytes `word` reach on `line`.
fn extent(line: &LineBox, word: Range<u32>) -> (f32, f32) {
    let mut x = 0.0;
    let mut out = (f32::MAX, f32::MIN);
    for run in &line.runs {
        for g in &run.glyphs {
            if word.contains(&(run.source_range.start + g.cluster)) {
                out = (out.0.min(x), out.1.max(x + g.x_advance));
            }
            x += g.x_advance;
        }
    }
    out
}

fn close(a: f32, b: f32, what: &str) {
    assert!((a - b).abs() < 0.05, "{what}: {a} vs {b}");
}

fn only(p: &ParagraphBox) -> (&LineBox, &GuideBox) {
    let line = p.lines.iter().find(|l| !l.runs.guides().is_empty());
    let line = line.expect("a line with a small text");
    assert_eq!(line.runs.guides().len(), 1);
    (line, &line.runs.guides()[0])
}

/// Over a word that is wide enough the small text stands as the file says, and
/// the word is set as if it were not there.
#[test]
fn a_small_text_stands_within_the_width_of_its_word() {
    let text = "one ABCDEFGH two";
    let plain = lay(text, &[]);
    for (align, name) in [
        (GuideAlign::Center, "center"),
        (GuideAlign::Left, "left"),
        (GuideAlign::Right, "right"),
        (GuideAlign::DistributeLetter, "letters"),
        (GuideAlign::DistributeSpace, "spaces"),
        (GuideAlign::RightVertical, "vertical"),
    ] {
        let p = lay(text, &[guide(text, "ABCDEFGH", "xyz", align)]);
        assert_eq!(letters(&p.lines[0]), letters(&plain.lines[0]), "{name}");
        let (line, small) = only(&p);
        assert_eq!((small.word.clone(), &small.text[..]), (4..12, "xyz"));
        let (left, right) = extent(line, 4..12);
        let natural: f32 = {
            let short = lay("xyz", &[]);
            short.lines[0].width / PX * SMALL
        };
        let free = right - left - natural;
        assert!(free > 20.0, "the test needs room: {free}");
        let own = letters(&small.line);
        let from = small.line.origin.x;
        let (first, last) = (own[0], own[2]);
        let (before, between, behind) = match align {
            GuideAlign::Left => (0.0, 0.0, free),
            GuideAlign::Right => (free, 0.0, 0.0),
            GuideAlign::DistributeLetter => (0.0, free / 2.0, 0.0),
            GuideAlign::DistributeSpace => (free / 6.0, free / 3.0, free / 6.0),
            GuideAlign::Center | GuideAlign::RightVertical => (free / 2.0, 0.0, free / 2.0),
        };
        close(from + first.0, left + before, name);
        /* The room between two letters is in the advance of the first. */
        let narrow = lay("xyz", &[]);
        let own_width = letters(&narrow.lines[0])[0].1 / PX * SMALL;
        close(first.1, own_width + between, name);
        close(from + last.0 + last.1, right - behind, name);
        close(small.line.origin.y + small.line.baseline, -RAISE, name);
    }
}

/// A word that is too narrow takes the room its small text needs.
#[test]
fn a_word_makes_room_for_a_wider_small_text() {
    let text = "one AB two";
    let wide = "a much wider text";
    let plain = lay(text, &[]);
    let (plain_left, plain_right) = extent(&plain.lines[0], 4..6);
    for (align, share) in [
        (GuideAlign::Center, (0.5, 0.0)),
        (GuideAlign::Left, (0.0, 0.0)),
        (GuideAlign::Right, (1.0, 0.0)),
        (GuideAlign::DistributeLetter, (0.0, 1.0)),
        (GuideAlign::DistributeSpace, (0.25, 0.5)),
    ] {
        let p = lay(text, &[guide(text, "AB", wide, align)]);
        let (line, small) = only(&p);
        let (left, right) = extent(line, 4..6);
        close(left, plain_left, "it starts where it did");
        close(right - left, small.line.width, "as wide as the small text");
        close(small.line.origin.x, left, "which stands right over it");
        let extra = (right - left) - (plain_right - plain_left);
        let own: Vec<_> = letters(line).into_iter().filter(|l| l.2 / 2 == 2).collect();
        let (a, b) = (own[0], own[1]);
        close(a.0, left + share.0 * extra, "room in front");
        let natural = letters(&plain.lines[0])[4].1;
        let between = share.1 * extra;
        close(b.0, a.0 + natural + between, "room between");
        close(
            line.width,
            plain.lines[0].width + extra,
            "the line has it too",
        );
    }
}

/// The line reaches up to the small text; the lines around it stay as they are.
#[test]
fn a_line_is_as_high_as_its_small_text_reaches() {
    let text = "one two\u{2028}three four\u{2028}five";
    let plain = lay(text, &[]);
    let p = lay(text, &[guide(text, "four", "small", GuideAlign::Center)]);
    let (_, small) = only(&p);
    let reach = RAISE + small.line.baseline;
    let of = |p: &ParagraphBox, i: usize| (p.lines[i].baseline, p.lines[i].height);
    let (baseline, height) = of(&plain, 1);
    assert!(reach > baseline + 3.0, "{reach} over {baseline}");
    close(of(&p, 1).0, reach, "ascent");
    close(of(&p, 1).1, height + reach - baseline, "height");
    assert_eq!((of(&p, 0), of(&p, 2)), (of(&plain, 0), of(&plain, 2)));
    /* Only as much as it needs: one that stays under the letters needs none. */
    let mut low = guide(text, "four", "small", GuideAlign::Center);
    low.raise_px = 1.0;
    assert_eq!(of(&lay(text, &[low]), 1), of(&plain, 1));
}

/// No line ends between a word and its guide, whatever breaks the word offers.
#[test]
fn a_line_never_ends_inside_a_guided_word() {
    let text = "aaa bbb ccc ddd";
    let ends = |p: &ParagraphBox| -> Vec<u32> { p.lines.iter().map(|l| l.source_start).collect() };
    let narrow = |guides: &[WordGuide]| {
        let page = Page {
            width: 85.0,
            ..page(text, guides)
        };
        page.with(layout_paragraph)
    };
    assert_eq!(ends(&narrow(&[])), [0, 8]);
    let p = narrow(&[guide(text, "bbb ccc", "x", GuideAlign::Center)]);
    assert_eq!(ends(&p), [0, 4, 12]);
    let (line, small) = only(&p);
    assert_eq!((line.source_start, small.word.clone()), (4, 4..11));
}

/// A word longer than a line is cut like any other; its small text stands over
/// the beginning of it, and nothing is lost.
#[test]
fn a_guided_word_longer_than_a_line_is_cut() {
    let text = "x wwwwwwwwwwwwwwwwwwww y";
    let word = "wwwwwwwwwwwwwwwwwwww";
    let guides = [guide(text, word, "small", GuideAlign::Center)];
    let page = Page {
        width: 100.0,
        ..page(text, &guides)
    };
    let p = page.with(layout_paragraph);
    let bytes: usize = p.lines.iter().map(|l| letters(l).len()).sum();
    assert_eq!(bytes, text.len());
    let over: Vec<usize> = p.lines.iter().map(|l| l.runs.guides().len()).collect();
    assert_eq!(over.iter().sum::<usize>(), 1);
    assert_eq!(over[1], 1, "{over:?}");
    assert_eq!(p.lines[1].source_start, 2);
    /* The rest of the paragraph on another page, from inside the word on: its
    small text stands on the page the word begins on. */
    let rest = p.lines[2].source_start as usize..text.len();
    let alone = page.with(|cfg| layout_paragraph_fragment(cfg, rest.clone()));
    let beside = page.with(|cfg| layout_fragment_wrapped(cfg, &[], 100, rest));
    for q in [&alone, &beside.paragraph] {
        let wide = |lines: &[LineBox]| lines.iter().map(|l| l.width).collect::<Vec<_>>();
        assert_eq!(wide(&q.lines), wide(&p.lines[2..]));
        let small = q.lines.iter().map(|l| l.runs.guides().len());
        assert_eq!(small.sum::<usize>(), 0, "no second small text");
    }
}

/// A small text wider than the column makes no word wider than that, and goes
/// out on both sides alike.
#[test]
fn a_small_text_wider_than_the_column_stands_out() {
    let text = "one AB two";
    let small = "a small text that is a good deal wider than its column";
    let guides = [guide(text, "AB", small, GuideAlign::Center)];
    let page = Page {
        width: 120.0,
        ..page(text, &guides)
    };
    let p = page.with(layout_paragraph);
    let (line, small) = only(&p);
    let (left, right) = extent(line, 4..6);
    close(right - left, 120.0, "the word fills the column");
    assert!(small.line.width > 130.0);
    let middle = small.line.origin.x + small.line.width / 2.0;
    close(middle, (left + right) / 2.0, "in the middle");
    assert_eq!(p.flow.fits_from, None);
}

/// Arabic: the word is read from the right, the sides of the page stay what
/// they are, and joined letters stay joined.
#[test]
fn an_arabic_word_keeps_its_letters_together() {
    let text = "هذا كتاب جديد";
    let word = "كتاب";
    let start = text.find(word).expect("it") as u32;
    let bytes = start..start + word.len() as u32;
    let rtl = |guides: &[WordGuide]| {
        let page = Page {
            dir: RTL,
            ..page(text, guides)
        };
        page.with(layout_paragraph)
    };
    let plain = rtl(&[]);
    let of_word = |p: &ParagraphBox| -> Vec<(f32, u32)> {
        let all = letters(&p.lines[0]).into_iter();
        let own = all.filter(|l| bytes.contains(&l.2));
        own.map(|(x, _, byte)| (x, byte)).collect()
    };
    let shape = |letters: &[(f32, u32)]| -> Vec<f32> {
        letters.iter().map(|l| l.0 - letters[0].0).collect()
    };
    for (align, share) in [
        (GuideAlign::Center, 0.5),
        (GuideAlign::DistributeLetter, 0.5),
        (GuideAlign::DistributeSpace, 0.5),
        (GuideAlign::Left, 0.0),
        (GuideAlign::Right, 1.0),
    ] {
        let p = rtl(&[guide(text, word, "a book, in English", align)]);
        let (line, small) = only(&p);
        let (left, right) = extent(line, bytes.clone());
        close(right - left, small.line.width, "as wide as the small text");
        let (own, natural) = (of_word(&p), of_word(&plain));
        for (a, b) in shape(&own).iter().zip(shape(&natural)) {
            close(*a, b, "the letters stand as they do without it");
        }
        let (from, to) = extent(&plain.lines[0], bytes.clone());
        let extra = (right - left) - (to - from);
        assert!(extra > 10.0);
        close(
            own[0].0 - left,
            share * extra + natural[0].0 - from,
            "the sides are those of the page",
        );
        /* The right edge of the line, where the paragraph starts, stays. */
        let end = |p: &ParagraphBox| p.lines[0].origin.x + p.lines[0].width;
        close(end(&p), end(&plain), "it starts where it did");
    }
    /* And a small Arabic text over a wide word. */
    let latin = "ABCDEFGHIJ";
    let p = lay(
        latin,
        &[guide(latin, latin, word, GuideAlign::DistributeLetter)],
    );
    let (line, small) = only(&p);
    let middle = small.line.origin.x + small.line.width / 2.0;
    close(middle, line.width / 2.0, "in the middle");
    assert!(small.line.width < 40.0, "{}", small.line.width);
}

/// Hidden text has no small text over it, and the small text over a word that
/// shows in part stands over that part.
#[test]
fn a_hidden_word_has_no_small_text() {
    let text = "one abcd two";
    let guides = [guide(text, "abcd", "x", GuideAlign::Center)];
    let hiding = |hidden: Range<u32>| {
        let part = |start: u32, end: u32, hidden: bool| {
            let mut s = span(text, PX);
            (s.start, s.end, s.fx.hidden) = (start, end, hidden);
            s
        };
        let spans = [
            part(0, hidden.start, false),
            part(hidden.start, hidden.end, true),
            part(hidden.end, text.len() as u32, false),
        ];
        page(text, &guides).spanned(&spans, layout_paragraph)
    };
    let p = hiding(4..8);
    assert!(p.lines.iter().all(|l| l.runs.guides().is_empty()));
    assert_eq!(p.lines[0].height, lay(text, &[]).lines[0].height);
    let p = hiding(6..10);
    let (line, small) = only(&p);
    assert_eq!(small.word, 4..6);
    let (left, right) = extent(line, 4..6);
    let middle = small.line.origin.x + small.line.width / 2.0;
    close(middle, (left + right) / 2.0, "over what shows");
}

/// Beside a floating object, and in a part of a paragraph that moved to another
/// column, the same.
#[test]
fn it_is_the_same_beside_an_object_and_in_another_column() {
    let text = "one two three four five six seven eight";
    let guides = [guide(text, "six", "a wider text", GuideAlign::Center)];
    let page = Page {
        width: 200.0,
        ..page(text, &guides)
    };
    let cut = [WrapCutout {
        x0: 0.0,
        x1: 60.0,
        y0: 0.0,
        y1: 30.0,
    }];
    let wrapped = page.with(|cfg| layout_paragraph_wrapped(cfg, &cut).paragraph);
    let word = text.find("six").expect("it");
    let tail = page.with(|cfg| layout_paragraph_fragment(cfg, word..text.len()));
    /* The rest of a paragraph on the next page, beside a letterhead's logo
    (issue #1360): that rest alone. */
    let beside = page.with(|cfg| layout_fragment_wrapped(cfg, &cut, 100, word..text.len()));
    let beside = beside.paragraph;
    assert_eq!(beside.lines[0].source_start as usize, word);
    assert!(
        beside.lines[0].origin.x >= 60.0,
        "it runs around the object"
    );
    for p in [&wrapped, &tail, &beside] {
        let (line, small) = only(p);
        let (left, right) = extent(line, small.word.clone());
        close(small.line.origin.x, left, "over its word");
        close(right - left, small.line.width, "with the room it needs");
        let all: usize = p.lines.iter().map(|l| letters(l).len()).sum();
        assert!(all >= text.len() - word);
    }
}

/// The spaces a justified line stretches are inside a word too: its small text
/// stands over all of it.
#[test]
fn a_stretched_word_has_its_small_text_in_the_middle() {
    let text = "one two three four five six seven";
    let guides = [guide(text, "two three", "x", GuideAlign::Center)];
    let page = Page {
        width: 160.0,
        alignment: Alignment::Justify,
        ..page(text, &guides)
    };
    let p = page.with(layout_paragraph);
    let plain = Page {
        guides: &[],
        ..page
    };
    let plain = plain.with(layout_paragraph);
    let (line, small) = only(&p);
    close(line.width, plain.lines[0].width, "the line is full");
    let (left, right) = extent(line, 4..13);
    let middle = small.line.origin.x + small.line.width / 2.0;
    close(middle, (left + right) / 2.0, "in the middle");
}

/// The strokes that draw a line out move the word in it; the room it has for
/// its small text goes along.
#[test]
fn a_word_keeps_its_room_in_a_line_drawn_out() {
    let text = "كتاب جميل عن مكتبة قديمة في مدينة بعيدة عن البحر";
    let word = "عن";
    let guides = [guide(text, word, "about it", GuideAlign::Center)];
    let start = text.find(word).expect("it") as u32;
    let mut drawn_out = 0;
    for width in (140..300).step_by(10) {
        let page = Page {
            width: width as f32,
            dir: RTL,
            alignment: Alignment::HighKashida,
            ..page(text, &guides)
        };
        let p = page.with(layout_paragraph);
        let (line, small) = only(&p);
        let (left, right) = extent(line, start..start + word.len() as u32);
        let (wide, room) = (small.line.width, right - left);
        /* The word can have a stroke too. */
        assert!(room > wide - 0.05, "{width}: {room} for {wide}");
        let middle = small.line.origin.x + wide / 2.0;
        close(middle, (left + right) / 2.0, "in the middle");
        let glyphs = line.runs.iter().map(|run| run.glyphs.len());
        let ends = line.runs.iter().map(|run| run.source_range.end);
        let shown = line.source_start as usize..ends.max().unwrap_or(0) as usize;
        drawn_out += usize::from(glyphs.sum::<usize>() > text[shown].chars().count());
    }
    assert!(drawn_out > 5, "{drawn_out}");
}

/// Ranges that are no words of the text are left alone.
#[test]
fn a_guide_that_points_nowhere_is_none() {
    let text = "aé b";
    let at = |(from, to): (u32, u32), small: &str| WordGuide {
        word: from..to,
        ..guide("x", "x", small, GuideAlign::Center)
    };
    let plain = lay(text, &[]);
    for guides in [
        vec![at((2, 4), "x")],
        vec![at((3, 9), "x")],
        vec![at((4, 4), "x")],
        vec![at((0, 1), "")],
        vec![at((3, 1), "x")],
    ] {
        assert_eq!(lay(text, &guides), plain, "{guides:?}");
    }
    /* Of two that overlap the first counts. */
    let p = lay(text, &[at((0, 3), "x"), at((1, 5), "y")]);
    assert_eq!(only(&p).1.text, "x");
}
