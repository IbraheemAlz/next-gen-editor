//! Issue #1361 — a right-to-left line with a number, a Latin word or a word in
//! another face has one font, so that Firefox copies it in its order, and looks as
//! it did.

use super::moved_glyphs_tests::Ink;
use super::test_support::{content_streams, inflated_streams, text_blocks, to_unicode_cmaps};
use super::text_map_tests::{Para, export, page_with, span, stack};
use super::*;
use layout::StyleSpan;
use rustybuzz::ttf_parser::{Face, GlyphId};
use std::sync::Arc;
use text_pipeline::ShapingDirection;

const PROFILES: [PdfProfile; 5] = [
    PdfProfile::Plain,
    PdfProfile::A1b,
    PdfProfile::A2u,
    PdfProfile::X3,
    PdfProfile::Ua1,
];

/// A part of a text with its face and its size.
type Other<'a> = (&'a str, &'a str, f32);

/// `text` in `face`, each of `other` in its own face and size.
fn spans(text: &str, face: &str, other: &[Other<'_>]) -> Vec<StyleSpan> {
    let mut cuts: Vec<(usize, usize, &str, f32)> = Vec::new();
    for &(part, face, size) in other {
        for (at, _) in text.match_indices(part) {
            cuts.push((at, at + part.len(), face, size));
        }
    }
    cuts.sort_by_key(|cut| cut.0);
    let mut out = Vec::new();
    let mut at = 0;
    let mut push = |start: usize, end: usize, face: &str, px_size: f32| {
        if start < end {
            out.push(StyleSpan {
                start: start as u32,
                end: end as u32,
                px_size,
                ..span(text, face)
            });
        }
    };
    for (start, end, own, size) in cuts {
        push(at, start, face, 20.0);
        push(start, end, own, size);
        at = end;
    }
    push(at, text.len(), face, 20.0);
    out
}

/// A code of the page's one text object: its font, its size there, its text
/// matrix.
struct Shown {
    font: usize,
    size: f32,
    matrix: [f32; 6],
    code: u16,
}

fn shown(pdf: &[u8]) -> Vec<Shown> {
    let stream = content_streams(pdf)
        .into_iter()
        .find(|s| !text_blocks(s).is_empty())
        .expect("a page with text");
    let mut codes = text_blocks(&stream).concat().into_iter();
    let numbers = |list: &str| -> Vec<f32> {
        let list = list.split(' ');
        list.map(|n| n.parse().expect("a number")).collect()
    };
    let (mut font, mut size) = (0, 0.0);
    let mut out = Vec::new();
    for line in String::from_utf8_lossy(&stream).lines() {
        if let Some(set) = line.strip_suffix(" Tf") {
            let (name, px) = set.split_once(' ').expect("a font and its size");
            font = name.trim_start_matches("/F").parse().expect("its number");
            size = px.parse().expect("a size");
        } else if let Some(matrix) = line.strip_suffix(" Tm") {
            out.push(Shown {
                font,
                size,
                matrix: numbers(matrix).try_into().expect("six numbers"),
                code: codes.next().expect("a code for each matrix"),
            });
        }
    }
    assert!(codes.next().is_none(), "a matrix for each code");
    out
}

/// What each piece of Firefox's viewer holds, from left to right: it begins a new
/// one where the font or its size changes.
pub(super) fn pieces(pdf: &[u8]) -> Vec<String> {
    let maps = to_unicode_cmaps(pdf);
    let mut out: Vec<String> = Vec::new();
    let mut last = None;
    for s in shown(pdf) {
        let font = Some((s.font, s.size.to_bits()));
        if font != last {
            out.push(String::new());
            last = font;
        }
        let piece = out.last_mut().expect("a piece");
        piece.push_str(&maps[s.font][&s.code]);
    }
    out
}

/// `text` as it stands on the page's one line, from left to right.
fn on_the_line(page: &PageBox, text: &str) -> Vec<String> {
    let para = page.blocks[0].as_paragraph().expect("a paragraph");
    assert_eq!(para.lines.len(), 1, "one line");
    let runs = para.lines[0].runs.iter();
    runs.map(|run| {
        let own = &text[run.source_range.start as usize..run.source_range.end as usize];
        match run.direction {
            ShapingDirection::Ltr => own.to_string(),
            ShapingDirection::Rtl => own.chars().rev().collect(),
        }
    })
    .collect()
}

/// The ink of every glyph of the page's one line, as the layout has it.
pub(super) fn laid_out(page: &PageBox, stack: &FontStack) -> Vec<Option<[f32; 4]>> {
    let para = page.blocks[0].as_paragraph().expect("a paragraph");
    let line = &para.lines[0];
    let mut pen = 72.0 + para.origin.x + line.origin.x;
    let y = 770.0 - para.origin.y - line.origin.y - line.baseline;
    let mut out = Vec::new();
    for run in &line.runs {
        let face = stack.face(&run.font).expect("its face").face_rustybuzz();
        for g in &run.glyphs {
            let wide = run.attrs.fx.x_scale;
            let slant = if run.attrs.faux_italic {
                FAUX_ITALIC_SHEAR * wide
            } else {
                0.0
            };
            let at = [wide, 0.0, slant, 1.0, pen + g.x_offset, y + g.y_offset];
            out.push(Ink::of(face, g.id, run.attrs.px_size, at));
            pen += g.x_advance;
        }
    }
    out
}

/// The programs of the file's fonts, in their order.
fn programs(pdf: &[u8]) -> Vec<Vec<u8>> {
    let all = inflated_streams(pdf).into_iter();
    all.filter(|s| s.starts_with(&[0, 1, 0, 0])).collect()
}

/// The file draws what the layout has, glyph for glyph.
pub(super) fn assert_ink(pdf: &[u8], wanted: &[Option<[f32; 4]>], about: &str) {
    let programs = programs(pdf);
    let found = shown(pdf);
    assert_eq!(found.len(), wanted.len(), "{about}");
    for (s, wanted) in found.iter().zip(wanted) {
        let face = Face::parse(&programs[s.font], 0).expect("it parses");
        let found = Ink::of(&face, s.code, s.size, s.matrix);
        let (Some(found), Some(wanted)) = (found, wanted) else {
            assert_eq!(&found, wanted, "{about}: a space draws nothing");
            continue;
        };
        let off = found.iter().zip(wanted).map(|(a, b)| (a - b).abs());
        assert!(
            off.fold(0.0, f32::max) < 0.05,
            "{about}: {found:?} {wanted:?}"
        );
    }
}

/// `/W` of every font says what its program says.
pub(super) fn assert_widths_agree(pdf: &[u8], about: &str) {
    let text = test_support::searchable_text(pdf);
    let lists = text.split("/W [0 [").skip(1);
    let programs = programs(pdf);
    let mut fonts = 0;
    for (list, program) in lists.zip(&programs) {
        fonts += 1;
        let face = Face::parse(program, 0).expect("it parses");
        let em = f32::from(face.units_per_em());
        let list = list.split(']').next().expect("its end");
        for (code, said) in list.split_whitespace().enumerate() {
            let own = face.glyph_hor_advance(GlyphId(code as u16));
            let own = f32::from(own.expect("an advance")) * 1000.0 / em;
            let said: f32 = said.parse().expect("a width");
            assert!((own - said).abs() <= 1.0, "{about}: {code}: {own}, {said}");
        }
    }
    assert_eq!(fonts, programs.len(), "{about}: a list for each font");
}

const ARTICLE: &str = "المادة 1 من العقد: يلتزم الطرف بما في المادة 25 لكل";

#[test]
fn a_line_with_a_number_or_another_word_is_one_piece() {
    let stack = stack();
    let cases: [(&str, &[Other<'_>]); 6] = [
        (
            ARTICLE,
            &[("1", "liberation", 20.0), ("25", "liberation", 20.0)],
        ),
        ("اضغط Save ثم افتح", &[("Save", "liberation", 20.0)]),
        /* One glyph of Carlito draws two letters of it. */
        (
            "برنامج office suite جديد",
            &[("office suite", "carlito", 20.0)],
        ),
        /* A word in another Arabic face, with a glyph of three letters. */
        (
            "قال بسم الله الرحمن 7",
            &[("بسم الله", "noto-naskh", 20.0), ("7", "carlito", 20.0)],
        ),
        /* A number of another size. */
        ("المادة 12 من العقد", &[("12", "liberation", 28.0)]),
        /* It ends with the word, and begins with one. */
        (
            "2026 كان عاما طويلا في Paris",
            &[("2026", "liberation", 20.0), ("Paris", "carlito", 20.0)],
        ),
    ];
    for (text, other) in cases {
        let paras = [Para::arabic(text)];
        let page = page_with(&stack, &paras, |p| spans(p.text, p.face, other));
        let line = on_the_line(&page, text);
        assert!(line.len() > 1, "precondition, several runs: {line:?}");
        for profile in PROFILES {
            let pdf = export(&page, &stack, &paras, profile);
            let about = format!("{text}, {profile:?}");
            assert_eq!(pieces(&pdf), [line.concat()], "{about}");
            assert_widths_agree(&pdf, &about);
        }
        /* الله is cut up into its letters, which are not drawn. */
        if !text.contains("الله") {
            let pdf = export(&page, &stack, &paras, PdfProfile::Plain);
            assert_ink(&pdf, &laid_out(&page, &stack), text);
        }
    }
}

/// Vowel signs and lifted letters of the other face stand on the line too.
#[test]
fn a_word_with_vowel_signs_goes_with_its_line() {
    let stack = stack();
    let text = "قال الْحَمْدُ وانتهى محمد";
    let other = [("الْحَمْدُ", "noto-naskh", 20.0)];
    let paras = [Para::arabic(text)];
    let page = page_with(&stack, &paras, |p| spans(p.text, p.face, &other));
    let pdf = export(&page, &stack, &paras, PdfProfile::A2u);
    let read = pieces(&pdf);
    assert_eq!(read.len(), 1, "{read:?}");
    let read: String = read[0].chars().rev().collect();
    assert_eq!(read.chars().count(), text.chars().count(), "{read}");
    let all = shown(&pdf);
    assert!(all.iter().all(|s| s.matrix[5] == all[0].matrix[5]));
    assert_ink(&pdf, &laid_out(&page, &stack), text);
    assert_widths_agree(&pdf, text);
}

/// In an English line the phrase that is turned round has one font; what stands
/// around it keeps its own.
#[test]
fn a_phrase_in_an_english_line_is_one_piece() {
    let stack = stack();
    let text = "See المادة 3 من العقد for more";
    let other = [("المادة", "amiri", 20.0), ("من العقد", "amiri", 20.0)];
    let paras = [Para::ltr(text)];
    let page = page_with(&stack, &paras, |p| spans(p.text, p.face, &other));
    let pdf = export(&page, &stack, &paras, PdfProfile::Plain);
    let read = pieces(&pdf);
    assert_eq!(read.concat(), on_the_line(&page, text).concat());
    let phrase = read.iter().position(|p| p.contains('3')).expect("the 3");
    let turned: String = "المادة 3 من العقد".chars().rev().collect();
    assert!(read[phrase].contains(&turned), "{read:?}");
    assert!(
        read[0].starts_with("See") && !read[0].contains('ا'),
        "{read:?}"
    );
    assert!(read[phrase + 1].contains("for more"), "{read:?}");
    assert_ink(&pdf, &laid_out(&page, &stack), text);
}

/// Where nothing is turned round, every run is written with its own font.
#[test]
fn other_lines_keep_their_fonts() {
    let stack = stack();
    for (text, other) in [
        ("Two faces in one line", [("faces", "carlito", 20.0)]),
        ("The word سلام is one", [("سلام", "amiri", 20.0)]),
    ] {
        let paras = [Para::ltr(text)];
        let page = page_with(&stack, &paras, |p| spans(p.text, p.face, &other));
        let pdf = export(&page, &stack, &paras, PdfProfile::Plain);
        let read = pieces(&pdf);
        assert_eq!(read, on_the_line(&page, text), "{text}");
        assert_eq!(read.len(), 3, "{text}");
    }
}

/// A slanted word and one stretched to one and a half keep their looks.
#[test]
fn a_slanted_and_a_wide_word_look_as_they_did() {
    let stack = stack();
    let text = "المادة Word من";
    let paras = [Para::arabic(text)];
    let other = [("Word", "liberation", 24.0)];
    let mut page = page_with(&stack, &paras, |p| spans(p.text, p.face, &other));
    let LayoutBlock::Paragraph(para) = &mut page.blocks[0] else {
        unreachable!("one paragraph")
    };
    for run in para.lines[0].runs.iter_mut() {
        if run.font == "liberation" {
            run.attrs.faux_italic = true;
            run.attrs.fx.x_scale = 1.5;
            run.glyphs.iter_mut().for_each(|g| g.x_advance *= 1.5);
        }
    }
    let pdf = export(&page, &stack, &paras, PdfProfile::Plain);
    assert_eq!(pieces(&pdf).len(), 1);
    assert_ink(&pdf, &laid_out(&page, &stack), text);
}

/// CFF outlines are not taken over: the number has its own font, and is there.
#[test]
fn a_number_with_cff_outlines_keeps_its_font() {
    let own = stack();
    let liberation = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
    let cff = cff_test_font::cff_from_truetype(liberation, "NGE Synth Sans");
    let face = LoadedFont::parse("synth".into(), cff).expect("parse font");
    let amiri = own.face("amiri").expect("amiri").data().to_vec();
    let amiri = LoadedFont::parse("amiri".into(), amiri).expect("parse font");
    let faces = [
        ("synth".to_string(), Arc::new(face)),
        ("amiri".to_string(), Arc::new(amiri)),
    ];
    let stack = FontStack::from_faces(faces.into(), "amiri");
    let text = "المادة 12 من العقد";
    let paras = [Para::arabic(text)];
    let page = page_with(&stack, &paras, |p| {
        spans(p.text, p.face, &[("12", "synth", 20.0)])
    });
    let pdf = export(&page, &stack, &paras, PdfProfile::A2u);
    let read = pieces(&pdf);
    assert_eq!(read, on_the_line(&page, text));
    assert_eq!(read.len(), 3);
}

/// A rasterizer makes room for what `maxp` says ("Maximum Profile"), and refuses a
/// font with more than two zones.
#[test]
fn the_program_says_what_its_new_glyphs_need() {
    let stack = stack();
    let text = "قال الْحَمْدُ في 8 لكم";
    let other = [("8", "liberation", 20.0)];
    let paras = [Para::arabic(text)];
    let page = page_with(&stack, &paras, |p| spans(p.text, p.face, &other));
    let pdf = export(&page, &stack, &paras, PdfProfile::Plain);
    let font = shown(&pdf)[0].font;
    let said = |file: &[u8]| -> Vec<u16> {
        let maxp = font_program::sfnt_table(file, *b"maxp").expect("maxp");
        let word = |at| font_program::be16(maxp, at).expect("a number");
        (4..32).step_by(2).map(word).collect()
    };
    let own = said(stack.face("amiri").expect("amiri").data());
    let now = said(&programs(&pdf)[font]);
    /* Points and contours of a simple glyph, then of a composite one. */
    assert!((1..5).all(|i| now[i] >= own[i]), "{now:?} {own:?}");
    assert!(now[3] > own[3] && now[4] > own[4], "{now:?} {own:?}");
    /* The zones, and all that instructions need. */
    assert_eq!(now[5..12], own[5..12]);
    assert!(now[13] > own[13], "one more level of components");
}
