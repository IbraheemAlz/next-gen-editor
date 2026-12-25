//! Issue #797 — a line with vowel signs, with lifted letters or with a لا is one
//! line to the readers people have, and looks as it did.

use super::font_program::{be16, be32, sfnt_table};
use super::letter_slots_tests::{assert_widths_agree, codes};
use super::test_support::{content_streams, inflated_streams, text_blocks, to_unicode_cmaps};
use super::text_map_tests::{Para, export, page, page_with, span, stack};
use super::*;
use rustybuzz::ttf_parser::{Face, GlyphId, OutlineBuilder};
use std::sync::Arc;

const VERSE: &str = "الْحَمْدُ رَبِّ الْعَالَمِينَ، شُكْرًا جِدًا";

fn in_face<'a>(face: &'a str, text: &'a str) -> Para<'a> {
    Para {
        face,
        ..Para::arabic(text)
    }
}

/// `text` without its vowel signs: two of them on one letter may be drawn by one
/// glyph, or in the other order.
fn letters(text: &str) -> String {
    let sign = |c: char| matches!(c, '\u{64B}'..='\u{652}' | '\u{670}');
    text.chars().filter(|&c| !sign(c)).collect()
}

/// Every code of the page's first text object with its text matrix.
fn shown(pdf: &[u8]) -> Vec<([f32; 6], u16)> {
    let stream = content_streams(pdf)
        .into_iter()
        .find(|s| !text_blocks(s).is_empty())
        .expect("a page with text");
    let codes = text_blocks(&stream).concat();
    let text = String::from_utf8_lossy(&stream).into_owned();
    let matrices = text.lines().filter_map(|l| l.strip_suffix(" Tm")).map(|m| {
        let numbers: Vec<f32> = m.split(' ').map(|n| n.parse().expect("a number")).collect();
        <[f32; 6]>::try_from(numbers).expect("six numbers")
    });
    matrices.zip(codes).collect()
}

/// The font program of the file's one font.
fn program(pdf: &[u8]) -> Vec<u8> {
    inflated_streams(pdf)
        .into_iter()
        .find(|s| s.starts_with(&[0, 1, 0, 0]))
        .expect("a TrueType program")
}

/// The box around what a glyph draws under a text matrix.
pub(super) struct Ink {
    matrix: [f32; 6],
    size: f32,
    edges: Option<[f32; 4]>,
    /// Around the contour being drawn. One that is a point draws nothing.
    contour: Option<[f32; 4]>,
}

impl Ink {
    pub(super) fn of(face: &Face<'_>, glyph: u16, px: f32, matrix: [f32; 6]) -> Option<[f32; 4]> {
        let size = px / f32::from(face.units_per_em());
        let mut ink = Self {
            matrix,
            size,
            edges: None,
            contour: None,
        };
        face.outline_glyph(GlyphId(glyph), &mut ink)?;
        ink.edges
    }

    fn add(&mut self, x: f32, y: f32) {
        let [a, b, c, d, e, f] = self.matrix;
        let (x, y) = (x * self.size, y * self.size);
        let (x, y) = (a * x + c * y + e, b * x + d * y + f);
        let [x0, y0, x1, y1] = self.contour.unwrap_or([x, y, x, y]);
        self.contour = Some([x0.min(x), y0.min(y), x1.max(x), y1.max(y)]);
    }
}

impl OutlineBuilder for Ink {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.add(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.add(x1, y1);
        self.add(x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.add(x1, y1);
        self.add(x2, y2);
        self.add(x, y);
    }
    fn close(&mut self) {
        let Some([x0, y0, x1, y1]) = self.contour.take() else {
            return;
        };
        if x0 < x1 || y0 < y1 {
            let [a, b, c, d] = self.edges.unwrap_or([x0, y0, x1, y1]);
            self.edges = Some([a.min(x0), b.min(y0), c.max(x1), d.max(y1)]);
        }
    }
}

#[test]
fn a_line_with_vowel_signs_stands_on_one_baseline() {
    let stack = stack();
    for (face, text) in [
        ("amiri", VERSE),
        ("noto-naskh", VERSE),
        ("noto-naskh", "لا إله إلا هو، ولا يجوز إلا ذلك"),
        ("amiri", "بحجم محمد الحج لمح نجح"),
    ] {
        let paras = [in_face(face, text)];
        let page = page(&stack, &paras);
        for profile in [
            PdfProfile::Plain,
            PdfProfile::A1b,
            PdfProfile::A2u,
            PdfProfile::X3,
            PdfProfile::Ua1,
        ] {
            let pdf = export(&page, &stack, &paras, profile);
            let codes = codes(&pdf);
            let read: String = codes.iter().rev().map(|c| c.2.as_str()).collect();
            assert_eq!(letters(&read), letters(text), "{face}, {profile:?}");
            let shown = shown(&pdf);
            let line = shown[0].0[5];
            assert!(shown.iter().all(|(m, _)| m[5] == line), "{face}: {shown:?}");
            for pair in codes.windows(2) {
                let gap = pair[1].0 - pair[0].1;
                assert!(gap.abs() < 1.0, "{face}, {profile:?}: {pair:?}");
            }
            /* pdf.js forgets where a letter without a width stood. */
            assert!(codes.iter().all(|c| c.1 > c.0), "{face}: {codes:?}");
        }
    }
}

/// Where the layout has the ink of each glyph, beside the place of its letter in
/// the text.
fn laid_out(page: &PageBox, face: &Face<'_>) -> Vec<(u32, Option<[f32; 4]>)> {
    let mut out = Vec::new();
    for block in &page.blocks {
        let para = block.as_paragraph().expect("a paragraph");
        for line in &para.lines {
            let mut pen = 72.0 + para.origin.x + line.origin.x;
            let y = 770.0 - para.origin.y - line.origin.y - line.baseline;
            for run in &line.runs {
                for g in &run.glyphs {
                    if text_map::shows(g) {
                        let at = [1.0, 0.0, 0.0, 1.0, pen + g.x_offset, y + g.y_offset];
                        let ink = Ink::of(face, g.id, run.attrs.px_size, at);
                        out.push((run.source_range.start + g.cluster, ink));
                    }
                    pen += g.x_advance;
                }
            }
        }
    }
    out
}

/// The ink of each code of `pdf` is where `wanted` has it.
fn assert_ink(pdf: &[u8], wanted: &[Option<[f32; 4]>], about: &str) {
    let program = program(pdf);
    let embedded = Face::parse(&program, 0).expect("it parses");
    let found: Vec<_> = shown(pdf)
        .into_iter()
        .map(|(matrix, code)| Ink::of(&embedded, code, 20.0, matrix))
        .collect();
    assert_eq!(found.len(), wanted.len(), "{about}");
    for (found, wanted) in found.iter().zip(wanted) {
        let (Some(found), Some(wanted)) = (found, wanted) else {
            assert_eq!(found, wanted, "{about}: a space draws nothing");
            continue;
        };
        let off = found.iter().zip(wanted).map(|(a, b)| (a - b).abs());
        assert!(
            off.fold(0.0, f32::max) < 0.03,
            "{about}: {found:?} {wanted:?}"
        );
    }
}

/// The page looks as before: every glyph's ink is where the layout has it.
#[test]
fn the_ink_stays_where_the_layout_has_it() {
    let stack = stack();
    for (face, text) in [
        ("amiri", VERSE),
        ("noto-naskh", VERSE),
        ("amiri", "سالم محمد بحجم"),
    ] {
        let paras = [in_face(face, text)];
        let page = page(&stack, &paras);
        let own = stack.face(face).expect("the face").face_rustybuzz();
        let wanted: Vec<_> = laid_out(&page, own).into_iter().map(|w| w.1).collect();
        let pdf = export(&page, &stack, &paras, PdfProfile::A2u);
        assert_ink(&pdf, &wanted, face);
    }
}

/// Lines whose letters are drawn with several glyphs, or with the glyph of
/// another character: the lam of لك in Amiri, a letter that fills its line, a
/// joiner, a no-break space.
fn made_lines() -> Vec<Para<'static>> {
    let filled = "والشكر لمن جعل السلام طريقا للتفاهم بين الأمم وجعل التسامح أساسا للتعايش";
    let mut all = Vec::new();
    for face in ["amiri", "noto-naskh"] {
        all.push(in_face(face, "لكم الكتاب، ولكن ذلك للمملكة"));
        all.push(in_face(face, "می\u{200C}خواهم کتاب\u{200C}ها را"));
        all.push(in_face(face, "بيت\u{A0}كبير في بيت"));
        all.push(Para {
            drawn_out: true,
            width: 300.0,
            ..in_face(face, filled)
        });
    }
    all.push(in_face("amiri", "لَكُمُ الْكِتَابُ"));
    all
}

/// Firefox does not read an `/ActualText`, and cuts the line where one begins:
/// the pieces were copied in the wrong order. One code reads as such a letter.
#[test]
fn a_letter_of_several_glyphs_is_one_code() {
    let stack = stack();
    for para in made_lines() {
        let about = format!("{} {}", para.face, para.text);
        let paras = [para];
        let page = page(&stack, &paras);
        for profile in [PdfProfile::Plain, PdfProfile::A2u, PdfProfile::Ua1] {
            let pdf = export(&page, &stack, &paras, profile);
            let content = content_streams(&pdf).concat();
            let content = String::from_utf8_lossy(&content).into_owned();
            assert!(!content.contains("/ActualText"), "{about}");
            let map = &to_unicode_cmaps(&pdf)[0];
            let mut lines: Vec<(f32, String)> = Vec::new();
            for (matrix, code) in shown(&pdf) {
                match lines.last_mut() {
                    Some((y, line)) if *y == matrix[5] => line.insert_str(0, &map[&code]),
                    _ => lines.push((matrix[5], map[&code].clone())),
                }
            }
            let read: String = lines.into_iter().map(|l| l.1).collect();
            assert!(text_map::same_text(&read, paras[0].text), "{about}: {read}");
            assert_widths_agree(&pdf);
        }
    }
}

/// And looks as before: what its glyphs draw, together.
#[test]
fn a_letter_of_several_glyphs_keeps_its_ink() {
    let stack = stack();
    let mut of_several = 0;
    for para in made_lines().into_iter().filter(|p| !p.text.contains('َ')) {
        let paras = [para];
        let page = page(&stack, &paras);
        let own = stack.face(paras[0].face).expect("the face");
        let mut wanted: Vec<(u32, Option<[f32; 4]>)> = Vec::new();
        for (letter, ink) in laid_out(&page, own.face_rustybuzz()) {
            match wanted.last_mut() {
                Some((same, all)) if *same == letter => {
                    of_several += 1;
                    let (Some([a, b, c, d]), Some([e, f, g, h])) = (*all, ink) else {
                        panic!("{}: a part without ink", paras[0].text);
                    };
                    *all = Some([a.min(e), b.min(f), c.max(g), d.max(h)]);
                }
                _ => wanted.push((letter, ink)),
            }
        }
        let wanted: Vec<_> = wanted.into_iter().map(|w| w.1).collect();
        let pdf = export(&page, &stack, &paras, PdfProfile::Plain);
        assert_ink(&pdf, &wanted, paras[0].text);
    }
    assert!(of_several > 10, "letters of several glyphs: {of_several}");
}

/// From where to where the glyph with this code reaches, as `program` says in
/// front of its outline; `None` for one without ink.
fn height(program: &[u8], code: u16) -> Option<[i16; 2]> {
    let table = |tag: &[u8; 4]| sfnt_table(program, *tag);
    let (loca, glyf) = (table(b"loca")?, table(b"glyf")?);
    let long = be16(table(b"head")?, 50)? != 0;
    let place = |g: usize| match long {
        true => be32(loca, g * 4).map(|at| at as usize),
        false => be16(loca, g * 2).map(|half| usize::from(half) * 2),
    };
    let glyph = glyf.get(place(code.into())?..place(usize::from(code) + 1)?)?;
    Some([be16(glyph, 4)? as i16, be16(glyph, 8)? as i16])
}

/// PDFium ends the line between two glyphs of which no part is equally high. So a
/// sign over a letter in a heading reaches down among the letters, by a point that
/// draws nothing, and so does the first letter of محمد in Amiri.
#[test]
fn a_sign_over_a_letter_is_as_high_as_the_letter_somewhere() {
    let stack = stack();
    for (face, text) in [
        ("amiri", VERSE),
        ("noto-naskh", VERSE),
        ("amiri", "قال سالم محمد بن إبراهيم محمد: الكلام بحجم محدود"),
    ] {
        let paras = [in_face(face, text)];
        let page = page(&stack, &paras);
        let pdf = export(&page, &stack, &paras, PdfProfile::Plain);
        let program = program(&pdf);
        let heights: Vec<_> = shown(&pdf)
            .into_iter()
            .filter_map(|(_, code)| height(&program, code))
            .collect();
        assert!(heights.len() > 30, "{face}: {}", heights.len());
        for pair in heights.windows(2) {
            let (low, high) = (pair[0][0].max(pair[1][0]), pair[0][1].min(pair[1][1]));
            assert!(low < high, "{face}: {pair:?}");
        }
    }
}

/// Every reader takes a gap between two letters for a space: spaced out words were
/// not found, and Firefox had "وز ير", which Amiri draws with one. And it cuts the
/// line where a letter begins far inside the one before it, as in "شركة" and "يذكر".
#[test]
fn a_letter_has_the_room_the_line_gives_it() {
    let stack = stack();
    for (para, spaced) in [
        (in_face("amiri", "وزير يطلب المزيد"), 0.0),
        (in_face("amiri", "يذكر شركة كاملة في كل مركز"), 0.0),
        (in_face("amiri", "نص متباعد"), 4.0),
        (in_face("noto-naskh", "نص متباعد لا غير"), 4.0),
        (Para::ltr("Spaced out"), 4.0),
    ] {
        let paras = [para];
        let mut page = page(&stack, &paras);
        let LayoutBlock::Paragraph(para) = &mut page.blocks[0] else {
            unreachable!("one paragraph")
        };
        for run in &mut para.lines[0].runs {
            for glyph in run.glyphs.iter_mut().filter(|g| g.x_advance > 0.0) {
                glyph.x_advance += spaced;
            }
        }
        let pdf = export(&page, &stack, &paras, PdfProfile::A2u);
        let about = paras[0].text;
        for pair in codes(&pdf).windows(2).filter(|pair| pair[0].2 != " ") {
            let gap = (pair[1].0 - pair[0].1) / 20.0;
            assert!((-0.17..0.051).contains(&gap), "{about}: {gap} {pair:?}");
        }
        let own = stack.face(paras[0].face).expect("the face");
        let wanted = laid_out(&page, own.face_rustybuzz());
        let wanted: Vec<_> = wanted.into_iter().map(|w| w.1).collect();
        assert_ink(&pdf, &wanted, about);
        assert_widths_agree(&pdf);
    }
}

/// Condensed text takes the room off the leftmost glyph of a letter, which can be
/// one without any: a vowel sign, or the alef of a لا. No letter stands to the
/// right of the one that comes behind it then: PDFium read السلام as الس الم.
#[test]
fn the_letters_of_condensed_text_stand_in_their_order() {
    let stack = stack();
    let mut compared = 0;
    for (face, text) in [
        ("noto-naskh", "السلام على أهل الإسلام"),
        ("noto-naskh", VERSE),
        ("amiri", VERSE),
    ] {
        let paras = [in_face(face, text)];
        let page = page_with(&stack, &paras, |p| {
            let mut span = span(p.text, p.face);
            span.fx.spacing_px = -0.5;
            vec![span]
        });
        let own = stack.face(face).expect("the face").face_rustybuzz();
        let glyphs = laid_out(&page, own);
        let pdf = export(&page, &stack, &paras, PdfProfile::A2u);
        let codes = codes(&pdf);
        let read: String = codes.iter().rev().map(|c| c.2.as_str()).collect();
        assert_eq!(letters(&read), letters(text), "{face}");
        for pair in codes.windows(2) {
            assert!(pair[1].0 > pair[0].0 - 0.01, "{face}: {pair:?}");
        }
        assert_widths_agree(&pdf);
        let wanted: Vec<_> = glyphs.into_iter().map(|w| w.1).collect();
        if wanted.len() == codes.len() {
            assert_ink(&pdf, &wanted, face);
            compared += 1;
        }
    }
    assert!(compared > 0, "the ink of one line at least");
}

/// The advances the file says for the moved glyphs are the program's.
#[test]
fn the_program_and_the_file_agree_about_the_moved_glyphs() {
    let stack = stack();
    let paras = [in_face("noto-naskh", VERSE)];
    let page = page(&stack, &paras);
    let pdf = export(&page, &stack, &paras, PdfProfile::A1b);
    assert_widths_agree(&pdf);
}

/// CFF outlines take no composite glyph: the line is written at the places of
/// its ink, and no letter is lost.
#[test]
fn a_cff_face_is_written_as_before() {
    let amiri = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf");
    let cff = cff_test_font::cff_from_truetype(amiri, "NGE Synth Amiri");
    let face = LoadedFont::parse("amiri".into(), cff).expect("parse font");
    let stack = FontStack::from_faces([("amiri".to_string(), Arc::new(face))].into(), "amiri");
    let paras = [in_face("amiri", VERSE)];
    let page = page(&stack, &paras);
    let pdf = export(&page, &stack, &paras, PdfProfile::A2u);
    let text: String = test_support::extracted_text(&pdf).concat();
    for letter in VERSE.chars().filter(|c| !c.is_whitespace()) {
        let count = |s: &str| s.matches(letter).count();
        assert_eq!(count(&text), count(VERSE), "{letter:?} in {text}");
    }
}
