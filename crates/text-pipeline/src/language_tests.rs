//! Issue #1454 — the letters the shipped fonts have for one language.

use super::*;
use crate::shape::{ShapeContext, shape_text_in_context};
use crate::test_fonts::with_table;
use crate::{ShapingDirection, first_strong_direction};

const FONTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ts/public/fonts");

fn font(name: &str) -> LoadedFont {
    let bytes = std::fs::read(format!("{FONTS}/{name}.ttf")).expect(name);
    LoadedFont::parse(name.to_string(), bytes).expect("a font")
}

fn glyphs(font: &LoadedFont, language: &str, text: &str) -> Vec<u32> {
    let direction = first_strong_direction(text).unwrap_or(ShapingDirection::Rtl);
    let context = ShapeContext {
        language: LanguageForms::of(language),
        ..ShapeContext::default()
    };
    let run = shape_text_in_context(font, text, direction, 24.0, context);
    run.glyphs.iter().map(|g| g.glyph_id).collect()
}

/// What HarfBuzz 14.5 sets (`hb-shape --language`): the digits 4, 6 and 7 of
/// Persian and Urdu, an opening quotation mark and a comma.
#[test]
fn the_digits_and_signs_are_those_of_the_language() {
    let usual_amiri = [28, 16, 263, 262, 260];
    let usual_noto = [1338, 1311, 1295, 1262, 1294];
    let usual_scheherazade = [1499, 137, 1486, 1480, 1468];
    for (name, language, expected) in [
        ("Amiri-Regular", "", usual_amiri),
        ("Amiri-Regular", "ar-SA", usual_amiri),
        ("Amiri-Regular", "fa-IR", usual_amiri),
        ("Amiri-Regular", "ur-PK", [28, 16, 1465, 1464, 1463]),
        ("Amiri-Regular", "ks-Arab-IN", [28, 16, 1465, 1464, 1463]),
        ("Amiri-Regular", "sd-Arab-PK", [386, 16, 1465, 1464, 260]),
        ("Cairo-Regular", "fa-IR", [679, 731, 596, 595, 593]),
        ("Cairo-Regular", "ur-PK", [679, 731, 600, 585, 599]),
        ("NotoNaskhArabic-Regular", "ur-PK", usual_noto),
        (
            "NotoNaskhArabic-Regular",
            "fa-IR",
            [1338, 1313, 1295, 1262, 1294],
        ),
        (
            "NotoNaskhArabic-Bold",
            "fa-IR",
            [1338, 1313, 1295, 1262, 1294],
        ),
        ("ScheherazadeNew-Regular", "fa-IR", usual_scheherazade),
        (
            "ScheherazadeNew-Regular",
            "ur-PK",
            [1499, 137, 1489, 1483, 1471],
        ),
        (
            "ScheherazadeNew-Regular",
            "sd-Arab-PK",
            [1499, 137, 1489, 1483, 1468],
        ),
    ] {
        let set = glyphs(&font(name), language, "۴۶۷«،");
        assert_eq!(set, expected, "{name}, {language:?}");
    }
}

/// A Turkish i does not lose its dot in the ligature with an f, and Romanian,
/// Serbian and Macedonian have letters of their own.
#[test]
fn latin_and_cyrillic_letters_are_those_of_the_language() {
    for (name, language, text, expected) in [
        ("Amiri-Regular", "en-US", "fiş", &[6630, 6470][..]),
        ("Amiri-Regular", "tr-TR", "fiş", &[6261, 6665, 6470]),
        ("Gelasio-Regular", "en-US", "fiş", &[659, 565]),
        ("Gelasio-Regular", "tr-TR", "fiş", &[418, 452, 565]),
        ("Gelasio-Regular", "az-Latn-AZ", "fiş", &[418, 452, 565]),
        ("Gelasio-Regular", "ro-RO", "fiş", &[659, 567]),
        ("Carlito-Regular", "ro-RO", "fiş", &[67, 2193]),
        ("Carlito-Regular", "sr-Cyrl-RS", "бт", &[272, 288]),
        ("LiberationSerif-Italic", "ru-RU", "бт", &[994, 1011]),
        ("LiberationSerif-Italic", "sr-Cyrl-RS", "бт", &[994, 2608]),
        ("LiberationSerif-Italic", "mk-MK", "бт", &[994, 2608]),
    ] {
        let set = glyphs(&font(name), language, text);
        assert_eq!(set, expected, "{name}, {language:?}");
    }
}

/// Issue #108 — Word tells Amiri that Arabic text is Arabic: the first of two
/// tehs is 274 thousandths of an em wide in its printed lines, not 319.
#[test]
fn the_first_of_two_tehs_is_that_of_arabic() {
    for (name, usual, arabic) in [
        ("Amiri-Regular", 3262, 3257),
        ("Amiri-Bold", 3119, 3114),
        ("Amiri-Italic", 3262, 3257),
    ] {
        let first = |language| {
            *glyphs(&font(name), language, "تتكرر")
                .last()
                .expect("a teh")
        };
        assert_eq!(first(""), usual, "{name}");
        assert_eq!(first("fa-IR"), usual, "{name}");
        assert_eq!(first("ar-SA"), arabic, "{name}");
    }
}

/// Caladea has one set of letters for Turkish and Romanian, with a comma under
/// the ş. The Turkish letter has a cedilla: it keeps the usual one.
#[test]
fn a_turkish_s_keeps_its_cedilla() {
    let caladea = font("Caladea-Regular");
    assert_eq!(glyphs(&caladea, "en-US", "ş"), [235]);
    assert_eq!(glyphs(&caladea, "tr-TR", "ş"), [235]);
    assert_eq!(glyphs(&caladea, "az-Latn-AZ", "ş"), [235]);
    assert_eq!(glyphs(&caladea, "ro-RO", "ş"), [237]);
    assert_eq!(glyphs(&caladea, "en-US", "ș"), [237]);
}

/// A language the font has nothing for is told to nobody: the text shares its
/// buffer and its plan with the text around it.
#[test]
fn a_font_is_asked_whose_letters_it_has() {
    let known = |name: &str| -> Vec<&str> {
        let font = font(name);
        let all = LANGUAGES.iter().map(|(subtag, _)| *subtag);
        all.filter(|l| font.with_forms(LanguageForms::of(l)).is_some())
            .collect()
    };
    assert_eq!(known("Amiri-Regular"), ["ar", "ks", "ms", "sd", "ur", "tr"]);
    assert_eq!(known("Cairo-Regular"), ["ur", "mo"]);
    assert_eq!(known("LiberationSerif-Bold"), [""; 0]);
    assert_eq!(font("Amiri-Regular").with_forms(None), None);
    for language in ["", "-", "arabic", "en-US", "u", "urdu", "x-none"] {
        assert_eq!(LanguageForms::of(language), None, "{language:?}");
    }
    assert_eq!(LanguageForms::of("UR-pk"), LanguageForms::of("ur"));
}

/// A `GSUB` table with `scripts` scripts, which share `languages` language
/// systems, which share one list of `features` features.
fn crowded(scripts: u16, languages: u16, features: u16) -> Vec<u8> {
    let words = |words: &[u16]| -> Vec<u8> { words.iter().flat_map(|w| w.to_be_bytes()).collect() };
    let mut out = words(&[1, 0, 10, 0, 0]);
    out.extend(scripts.to_be_bytes());
    for n in 0..scripts {
        out.extend(if n == 0 {
            *b"arab"
        } else {
            [b'b', b'c', (n >> 8) as u8, n as u8]
        });
        out.extend((2 + 6 * scripts).to_be_bytes());
    }
    /* The usual features are none, so that every language has its own. */
    let systems = 4 + 6 * languages;
    out.extend(words(&[systems, languages]));
    for n in 0..languages {
        out.extend([
            b'A' + (n >> 10) as u8,
            (n >> 5) as u8 & 31,
            n as u8 & 31,
            b' ',
        ]);
        out.extend((systems + 6).to_be_bytes());
    }
    out.extend(words(&[0, 0xFFFF, 0, 0, 0xFFFF, features]));
    out.extend(std::iter::repeat_n([0, 0], usize::from(features)).flatten());
    /* No features, no lookups: both lists are this empty one. */
    let end = (out.len() as u16).to_be_bytes();
    out.extend([0, 0]);
    out[6..8].copy_from_slice(&end);
    out[8..10].copy_from_slice(&end);
    out
}

/// A font that lists very many languages costs no more than one that does not.
#[test]
fn very_many_language_systems_are_not_all_read() {
    let cairo = font("Cairo-Regular");
    let table = crowded(1500, 7000, 10);
    let crowd = LoadedFont::parse("crowd".into(), with_table(cairo.data(), b"GSUB", &table));
    let crowd = crowd.expect("a font");
    let read = crowd.face_rustybuzz().tables().gsub.expect("the table");
    assert_eq!(read.scripts.len(), 1500);
    assert_eq!(own_systems(read).count(), MAX_SYSTEMS);
    let began = std::time::Instant::now();
    assert_eq!(glyphs(&crowd, "ur-PK", "۴").len(), 1);
    assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
}
