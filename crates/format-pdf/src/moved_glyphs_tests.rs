//! Issue #797 — a line with vowel signs, with lifted letters or with a لا is one
//! line to the readers people have, and looks as it did.

use super::font_program::{be16, be32, sfnt_table};
use super::letter_slots_tests::{assert_widths_agree, codes};
use super::test_support::{content_streams, inflated_streams, text_blocks};
use super::text_map_tests::{Para, export, page, stack};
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
struct Ink {
    matrix: [f32; 6],
    size: f32,
    edges: Option<[f32; 4]>,
}

impl Ink {
    fn of(face: &Face<'_>, glyph: u16, px: f32, matrix: [f32; 6]) -> Option<[f32; 4]> {
        let size = px / f32::from(face.units_per_em());
        let edges = None;
        let mut ink = Self {
            matrix,
            size,
            edges,
        };
        face.outline_glyph(GlyphId(glyph), &mut ink)?;
        ink.edges
    }

    fn add(&mut self, x: f32, y: f32) {
        let [a, b, c, d, e, f] = self.matrix;
        let (x, y) = (x * self.size, y * self.size);
        let (x, y) = (a * x + c * y + e, b * x + d * y + f);
        let [x0, y0, x1, y1] = self.edges.unwrap_or([x, y, x, y]);
        self.edges = Some([x0.min(x), y0.min(y), x1.max(x), y1.max(y)]);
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
    fn close(&mut self) {}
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

/// The page looks as before: every glyph's ink is where the layout has it.
#[test]
fn the_ink_stays_where_the_layout_has_it() {
    let stack = stack();
    for face in ["amiri", "noto-naskh"] {
        let paras = [in_face(face, VERSE)];
        let page = page(&stack, &paras);
        let own = stack.face(face).expect("the face").face_rustybuzz();
        let mut wanted = Vec::new();
        for block in &page.blocks {
            let para = block.as_paragraph().expect("a paragraph");
            for line in &para.lines {
                let mut pen = 72.0 + para.origin.x + line.origin.x;
                let y = 770.0 - para.origin.y - line.origin.y - line.baseline;
                for run in &line.runs {
                    for g in &run.glyphs {
                        if text_map::shows(g) {
                            let at = [1.0, 0.0, 0.0, 1.0, pen + g.x_offset, y + g.y_offset];
                            wanted.push(Ink::of(own, g.id, run.attrs.px_size, at));
                        }
                        pen += g.x_advance;
                    }
                }
            }
        }
        let pdf = export(&page, &stack, &paras, PdfProfile::A2u);
        let program = program(&pdf);
        let embedded = Face::parse(&program, 0).expect("it parses");
        let found: Vec<_> = shown(&pdf)
            .into_iter()
            .map(|(matrix, code)| Ink::of(&embedded, code, 20.0, matrix))
            .collect();
        assert_eq!(found.len(), wanted.len(), "{face}");
        for (found, wanted) in found.iter().zip(&wanted) {
            let (Some(found), Some(wanted)) = (found, wanted) else {
                assert_eq!(found, wanted, "{face}: a space draws nothing");
                continue;
            };
            let off = found.iter().zip(wanted).map(|(a, b)| (a - b).abs());
            assert!(
                off.fold(0.0, f32::max) < 0.03,
                "{face}: {found:?} {wanted:?}"
            );
        }
    }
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

/// In a heading PDFium ends the line between two glyphs of which no part is
/// equally high. So a sign over a letter reaches down among the letters, by a
/// point that draws nothing.
#[test]
fn a_sign_over_a_letter_is_as_high_as_the_letter_somewhere() {
    let stack = stack();
    for face in ["amiri", "noto-naskh"] {
        let paras = [in_face(face, VERSE)];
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
