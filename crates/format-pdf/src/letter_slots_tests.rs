//! Issue #797 — a glyph that several Arabic letters share is found, copied and
//! read out letter by letter, by the readers people have: they collect the codes
//! of a line from left to right and turn a right-to-left line round.

use super::test_support::{
    content_streams, inflated_streams, searchable_text, text_blocks, to_unicode_cmaps,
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

/// Each code of the page's one text object: where it starts, where the font
/// says it ends, and what it stands for.
pub(super) fn codes(pdf: &[u8]) -> Vec<(f32, f32, String)> {
    let stream = content_streams(pdf)
        .into_iter()
        .find(|s| !text_blocks(s).is_empty())
        .expect("a page with text");
    let shown: Vec<u16> = text_blocks(&stream).concat();
    let text = String::from_utf8_lossy(&stream).into_owned();
    let places: Vec<(f32, f32)> = text
        .lines()
        .filter_map(|l| l.strip_suffix(" Tm"))
        .map(|m| {
            let m: Vec<f32> = m.split(' ').map(|n| n.parse().expect("a number")).collect();
            (m[4], m[0])
        })
        .collect();
    assert_eq!(shown.len(), places.len(), "every code has its own place");
    let (widths, map) = (widths(pdf), &to_unicode_cmaps(pdf)[0]);
    shown
        .iter()
        .zip(places)
        .map(|(&code, (x, scale))| {
            let wide = widths[usize::from(code)] / 1000.0 * PX * scale;
            (x, x + wide, map[&code].clone())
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
