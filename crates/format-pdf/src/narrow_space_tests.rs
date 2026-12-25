//! Issue #1504 — the words of spaced and condensed text are found and copied as
//! they are written, in Chrome and Edge.

use super::letter_slots_tests::objects;
use super::moved_glyphs_tests::{in_face, letters};
use super::test_support::to_unicode_cmaps;
use super::text_map_tests::{Para, export, page_with, span, stack};
use super::*;
use std::collections::HashMap;
use std::sync::Arc;

const PX: f32 = 20.0;

/// The faces of the other tests, and the one new Arabic text gets, which draws
/// ين and ير as one glyph.
fn with_cairo() -> FontStack {
    let cairo = include_bytes!("../../../ts/public/fonts/Cairo-Regular.ttf");
    let mut data = vec![("cairo", cairo.to_vec())];
    for id in ["liberation", "carlito", "amiri", "noto-naskh"] {
        data.push((id, stack().face(id).expect("a face").data().to_vec()));
    }
    let face = |(id, data): (&str, _)| {
        let face = LoadedFont::parse(id.into(), data).expect("a font");
        (id.to_owned(), Arc::new(face))
    };
    let faces: HashMap<_, _> = data.into_iter().map(face).collect();
    FontStack::from_faces(faces, "liberation")
}

fn spaced(stack: &FontStack, para: Para<'_>, by: f32, profile: PdfProfile) -> Vec<u8> {
    let paras = [para];
    let page = page_with(stack, &paras, |p| {
        let mut span = span(p.text, p.face);
        span.fx.spacing_px = by;
        vec![span]
    });
    export(&page, stack, &paras, profile)
}

/// What PDFium reads in a line, from left to right: it passes over an object
/// without ink, and makes a space of a gap in front of an object that is wider
/// than a share of the wider one of the two letters beside it.
fn as_chrome_reads(pdf: &[u8]) -> String {
    let mut read = String::new();
    let mut last = None;
    for object in objects(pdf) {
        if object.iter().all(|code| code.2.trim().is_empty()) {
            continue;
        }
        let first = &object[0];
        if let Some((from, to)) = last {
            assert!(first.0 >= from, "{first:?} stands in front of {from}");
            let wide = f32::max(to - from, first.1 - first.0);
            let share = match wide / PX * 1000.0 {
                em if em > 800.0 => 6.0,
                em if em >= 700.0 => 5.0,
                em if em > 400.0 => 4.0,
                _ => 2.0,
            };
            let gap = first.0 - to > wide / share;
            if gap && !read.ends_with(' ') && !first.2.starts_with(' ') {
                read.push(' ');
            }
        }
        last = object.last().map(|code| (code.0, code.1));
        read.extend(object.into_iter().map(|code| code.2));
    }
    read
}

/// The letters of a right-to-left `text` from left to right: words in Latin
/// letters and numbers keep their order.
fn from_the_left(text: &str) -> String {
    let word = |word: &str| match word.is_ascii() {
        true => word.to_owned(),
        false => word.chars().rev().collect(),
    };
    let words: Vec<String> = text.split(' ').rev().map(word).collect();
    words.join(" ")
}

#[test]
fn chrome_finds_the_words_of_spaced_and_condensed_text() {
    let stack = with_cairo();
    let every = ["cairo", "amiri", "noto-naskh"];
    /* Only Cairo has Latin letters of its own. */
    for (faces, text) in [
        (&every[..], "السلام على أهل الإسلام، لا إلا الله"),
        (&every[..], "كتاب رقم 25 في المكتبة"),
        (&every[..1], "كتاب Word رقم 25 في المكتبة"),
        (&every[..], "الْحَمْدُ رَبِّ الْعَالَمِينَ، خَبِيرًا بَصِيرًا"),
        (&every[..], "لَا إِلَّا الْأَوَّلُ الْآنَ فِي عَلَى مَتَى الَّتِي بَنِي"),
    ] {
        for face in faces {
            for by in [-1.6, -0.8, -0.3, 0.0, 0.5, 2.0] {
                let pdf = spaced(&stack, in_face(face, text), by, PdfProfile::A2u);
                assert_eq!(to_unicode_cmaps(&pdf).len(), 1, "{face}: one font");
                let read = letters(&as_chrome_reads(&pdf));
                assert_eq!(read, from_the_left(&letters(text)), "{face}, {by}");
            }
        }
    }
    let text = "The quick brown fox: AV To, a lazy dog";
    for face in ["carlito", "liberation"] {
        for by in [-1.6, -0.8, -0.3, 0.0, 0.5, 2.0] {
            let para = Para {
                face,
                ..Para::ltr(text)
            };
            let pdf = spaced(&stack, para, by, PdfProfile::Ua1);
            assert_eq!(as_chrome_reads(&pdf), text, "{face}, {by}");
        }
    }
}

/// Firefox cuts a line at a gap under a tenth of the size, and gives the pieces of
/// a right-to-left one in the wrong order. So no letter of condensed text, of a
/// Latin word in it either, reaches into what comes behind it. (The لا and لى of
/// Cairo, one glyph each, stand a little further to the left.)
#[test]
fn each_letter_of_condensed_text_begins_where_the_one_before_it_ends() {
    let stack = with_cairo();
    let number = "كتاب Word رقم 25 في المكتبة";
    let verse = "الْحَمْدُ رَبِّ الْعَالَمِينَ، شُكْرًا جِدًا";
    for (face, text) in [
        ("cairo", number),
        ("amiri", number),
        ("amiri", verse),
        ("amiri", "السلام على أهل الإسلام"),
        ("noto-naskh", number),
        ("noto-naskh", verse),
        ("noto-naskh", "السلام على أهل الإسلام"),
    ] {
        for by in [-1.6, -1.2, -0.8, -0.3] {
            let pdf = spaced(&stack, in_face(face, text), by, PdfProfile::A2u);
            let codes = objects(&pdf).concat();
            for pair in codes.windows(2).filter(|pair| pair[1].2 != " ") {
                let gap = pair[1].0 - pair[0].1;
                assert!(gap.abs() < 0.05, "{face}, {by}: {gap} {pair:?}");
            }
        }
    }
}

/// A narrow space stands where it was laid out, one behind another too. One of its
/// own size is an object of its own.
#[test]
fn a_space_that_joins_a_letter_stays_where_it_is() {
    let stack = stack();
    for by in [-1.6, -0.8, -0.5] {
        for text in ["على أهل  الدار", "رقم 25 في"] {
            let pdf = spaced(&stack, in_face("amiri", text), by, PdfProfile::Plain);
            let objects = objects(&pdf);
            let blank = |o: &Vec<(f32, f32, String)>| o.iter().all(|code| code.2 == " ");
            assert!(!objects.iter().any(blank), "{by}: {objects:?}");
            let codes = objects.concat();
            for pair in codes.windows(2).filter(|pair| pair[1].2 == " ") {
                let gap = pair[1].0 - pair[0].1;
                assert!((gap - by).abs() < 0.05, "{by}: {gap} {pair:?}");
            }
        }
    }
    let pdf = spaced(&stack, in_face("amiri", "على أهل"), 0.0, PdfProfile::A2u);
    assert!(objects(&pdf).iter().any(|o| o.len() == 1 && o[0].2 == " "));
}
