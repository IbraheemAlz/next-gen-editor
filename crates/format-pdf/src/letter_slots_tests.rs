//! Issue #797 — a glyph that several Arabic letters share is found, copied and
//! read out letter by letter, by the readers people have: they collect the codes
//! of a line from left to right and turn a right-to-left line round.

use super::test_support::{
    content_streams, inflated_streams, placed_codes, searchable_text, text_blocks, to_unicode_cmaps,
};
use super::text_map_tests::{Para, export, page, spans, stack};
use super::*;
use text_pipeline::ShapingDirection;

const PROFILES: [PdfProfile; 5] = [
    PdfProfile::Plain,
    PdfProfile::A1b,
    PdfProfile::A2u,
    PdfProfile::X3,
    PdfProfile::Ua1,
];

/// The size `text_map_tests::page` lays its text out in.
const PX: f32 = 20.0;

fn naskh(text: &str) -> Para<'_> {
    Para {
        face: "noto-naskh",
        ..Para::arabic(text)
    }
}

/// `/W` of the file's one font.
fn widths(pdf: &[u8]) -> Vec<f32> {
    let text = searchable_text(pdf);
    let (_, list) = text.split_once("/W [0 [").expect("one /W array");
    let list = list.split(']').next().expect("its end");
    list.split_whitespace()
        .map(|w| w.parse().expect("a width"))
        .collect()
}

/// Every code of the page's first text object with the text matrix it is drawn
/// under.
pub(super) fn placed(pdf: &[u8]) -> Vec<([f32; 6], u16)> {
    let stream = content_streams(pdf)
        .into_iter()
        .find(|s| !text_blocks(s).is_empty())
        .expect("a page with text");
    let widths = widths(pdf);
    let mut end = 0.0;
    let mut out = Vec::new();
    for (mut matrix, back, code) in placed_codes(&stream) {
        let em = PX * matrix[0];
        if let Some(back) = back {
            matrix[4] = end - back / 1000.0 * em;
        }
        end = matrix[4] + widths[usize::from(code)] / 1000.0 * em;
        out.push((matrix, code));
    }
    out
}

/// [`codes`], one list for each object that shows some of them.
pub(super) fn objects(pdf: &[u8]) -> Vec<Vec<(f32, f32, String)>> {
    let streams = content_streams(pdf).into_iter();
    let mut placed = streams.map(|s| placed_codes(&s)).filter(|p| !p.is_empty());
    let placed = placed.next().expect("a page with text");
    let mut out: Vec<Vec<_>> = Vec::new();
    for ((_, back, _), code) in placed.into_iter().zip(codes(pdf)) {
        if back.is_none() {
            out.push(Vec::new());
        }
        out.last_mut().expect("the first has a place").push(code);
    }
    out
}

/// Each code of the page's one text object: where it starts, where the font
/// says it ends, and what it stands for.
pub(super) fn codes(pdf: &[u8]) -> Vec<(f32, f32, String)> {
    let (widths, map) = (widths(pdf), &to_unicode_cmaps(pdf)[0]);
    let placed = placed(pdf).into_iter();
    placed
        .map(|(matrix, code)| {
            let wide = widths[usize::from(code)] / 1000.0 * PX * matrix[0];
            (matrix[4], matrix[4] + wide, map[&code].clone())
        })
        .collect()
}

/// A right-to-left line as those readers have it.
fn turned_round(codes: &[(f32, f32, String)]) -> String {
    let line: String = codes.iter().map(|c| c.2.as_str()).collect();
    line.chars().rev().collect()
}

#[test]
fn every_letter_of_a_shared_glyph_has_a_code_of_its_own() {
    let stack = stack();
    let face = stack.face("noto-naskh").expect("noto-naskh");
    let shared = text_pipeline::shape_text(face, "لله", ShapingDirection::Rtl, PX);
    assert_eq!(shared.glyphs.len(), 1, "precondition: لله is one glyph");
    let text = "بسم الله الرحمن، والله أعلم";
    let paras = [naskh(text)];
    let page = page(&stack, &paras);
    for profile in PROFILES {
        let pdf = export(&page, &stack, &paras, profile);
        let codes = codes(&pdf);
        assert_eq!(turned_round(&codes), text, "{profile:?}");
        assert!(codes.iter().all(|c| c.2.chars().count() == 1), "{codes:?}");
        assert_eq!(spans(&pdf), 0, "{profile:?}: nothing left to correct");
        /* None starts before the one in front of it ends (a fifth of an em is
        where pdf.js begins a new piece of text), and none leaves a gap that
        reads as a space (a tenth). */
        for pair in codes.windows(2) {
            let gap = (pair[1].0 - pair[0].1) / PX;
            assert!((-0.1..0.1).contains(&gap), "{profile:?}: {pair:?}");
        }
    }
}

/// The faces of [`stack`], and Cairo, the Arabic of a new document: one glyph of
/// it draws لا.
fn with_cairo() -> FontStack {
    let faces = ["liberation", "amiri", "noto-naskh"].map(|id| {
        let bytes = stack().face(id).expect(id).data().to_vec();
        (id, bytes)
    });
    let cairo = include_bytes!("../../../ts/public/fonts/Cairo-Regular.ttf");
    let faces = faces.into_iter().chain([("cairo", cairo.to_vec())]);
    let faces = faces.map(|(id, bytes)| {
        let face = LoadedFont::parse(id.into(), bytes).expect("a face");
        (id.to_string(), std::sync::Arc::new(face))
    });
    FontStack::from_faces(faces.collect(), "liberation")
}

/// A stroke that draws a justified line out in front of a لا is part of its lam,
/// whether the face draws the two letters with one glyph (Cairo) or with two.
#[test]
fn a_stroke_in_front_of_a_lam_alef_is_part_of_the_lam() {
    let stack = with_cairo();
    let text = "السلام على أهل الإسلام في بلاد السلام وكلام الإسلام عن خلاف كلا السلامين";
    for face in ["cairo", "noto-naskh", "amiri"] {
        let mut strokes = 0;
        for width in (160..400).step_by(24) {
            let paras = [Para {
                face,
                drawn_out: true,
                width: width as f32,
                ..Para::arabic(text)
            }];
            let page = page(&stack, &paras);
            let LayoutBlock::Paragraph(p) = &page.blocks[0] else {
                unreachable!("one paragraph")
            };
            /* The text object holds the lines one behind the other, each from
            its left end. */
            let mut lines = String::new();
            for line in p.lines.iter().rev() {
                let ranges = line.runs.iter().map(|r| r.source_range.clone());
                let end = ranges.map(|r| r.end).max().expect("a run") as usize;
                lines.push_str(&text[line.source_start as usize..end]);
                for run in &line.runs {
                    let at =
                        |g: &layout::PositionedGlyph| (run.source_range.start + g.cluster) as usize;
                    let in_front = |g: &&layout::PositionedGlyph| text[at(g)..].starts_with("لا");
                    strokes += run
                        .glyphs
                        .iter()
                        .filter(|g| g.synthetic)
                        .filter(in_front)
                        .count();
                }
            }
            for profile in [PdfProfile::Plain, PdfProfile::A1b] {
                let pdf = export(&page, &stack, &paras, profile);
                let codes = codes(&pdf);
                assert_eq!(turned_round(&codes), lines, "{face} {width} {profile:?}");
                assert_eq!(spans(&pdf), 0, "{face} {width} {profile:?}");
                assert_widths_agree(&pdf);
            }
        }
        assert!(strokes > 0, "{face}: a stroke in front of a lam-alef");
    }
}

/// PDF/A compares the advances of the file with those of the embedded program.
#[test]
fn the_embedded_program_says_the_same_widths() {
    let stack = stack();
    let paras = [naskh("الله لا إله إلا هو")];
    let page = page(&stack, &paras);
    assert_widths_agree(&export(&page, &stack, &paras, PdfProfile::A1b));
}

/// `/W` of the file's one font says what the embedded program says.
pub(super) fn assert_widths_agree(pdf: &[u8]) {
    let program = inflated_streams(pdf)
        .into_iter()
        .find(|s| s.starts_with(&[0, 1, 0, 0]))
        .expect("a TrueType program");
    let face = rustybuzz::ttf_parser::Face::parse(&program, 0).expect("it parses");
    let em = f32::from(face.units_per_em());
    for (code, said) in widths(pdf).into_iter().enumerate() {
        let own = face.glyph_hor_advance(rustybuzz::ttf_parser::GlyphId(code as u16));
        let own = f32::from(own.expect("an advance")) * 1000.0 / em;
        assert!((own - said).abs() <= 1.0, "code {code}: {own} and {said}");
    }
}

/// Vocalised text: every sign is read behind its own letter, also a shadda with
/// a vowel, which one glyph draws, and the signs on the glyph of الله.
#[test]
fn vowel_signs_are_read_behind_their_own_letter() {
    let stack = stack();
    for text in [
        "قال اللَّه",
        "بِسْمِ اللَّهِ الرَّحْمَٰنِ الرَّحِيمِ",
        "الْحَمْدُ لِلَّهِ رَبِّ الْعَالَمِينَ",
    ] {
        for face in ["noto-naskh", "amiri"] {
            let paras = [Para {
                face,
                ..Para::arabic(text)
            }];
            let page = page(&stack, &paras);
            for profile in PROFILES {
                let pdf = export(&page, &stack, &paras, profile);
                let read = turned_round(&codes(&pdf));
                assert!(
                    text_map::same_text(&read, text),
                    "{face} {profile:?}: {read}"
                );
                let content = content_streams(&pdf).concat();
                let content = String::from_utf8_lossy(&content).into_owned();
                assert!(
                    !content.contains("/ActualText"),
                    "{face} {profile:?}: {text}"
                );
            }
        }
    }
}

/// Text without such a glyph is written as it always was.
#[test]
fn other_arabic_text_has_no_invisible_letters() {
    let stack = stack();
    for para in [naskh("لا أحد يعرف"), Para::arabic("بسم الله")] {
        let paras = [para];
        let page = page(&stack, &paras);
        let pdf = export(&page, &stack, &paras, PdfProfile::Plain);
        for stream in content_streams(&pdf) {
            assert!(!String::from_utf8_lossy(&stream).contains(" Tr"));
        }
    }
}

/// Bold drawn with a stroke stays bold behind the invisible letters.
#[test]
fn bold_text_stays_bold_behind_it() {
    let stack = stack();
    let paras = [naskh("عبد الله")];
    let mut page = page(&stack, &paras);
    let LayoutBlock::Paragraph(para) = &mut page.blocks[0] else {
        unreachable!("one paragraph")
    };
    for run in para.lines[0].runs.iter_mut() {
        run.attrs.faux_bold = true;
    }
    let pdf = export(&page, &stack, &paras, PdfProfile::Plain);
    let stream = content_streams(&pdf).concat();
    let text = String::from_utf8_lossy(&stream).into_owned();
    let modes: Vec<&str> = text.lines().filter_map(|l| l.strip_suffix(" Tr")).collect();
    let first = modes
        .iter()
        .position(|m| *m == "3")
        .expect("invisible letters");
    assert_eq!(&modes[first..first + 2], ["3", "2"], "{modes:?}");
    assert_eq!(modes.last(), Some(&"0"));
}
