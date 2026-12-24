//! Issue #1235 — `w:hint="eastAsia"` moves what several scripts share to the
//! East Asian font, range by range as [MS-OI29500] (Part 1 Section 17.3.2.26)
//! lists them.

use super::*;
use crate::Lang;
use FontBinding::{Name, Named};

/// Arial for Latin letters, Georgia for the other Latin ones, SimSun for East
/// Asian text, with the hint or without it, in text of the language `lang`.
fn run(hint: bool, lang: Option<&str>) -> SpanStyle {
    let family = |name| FontFamily::from_display_name(name).expect("a name");
    SpanStyle {
        font_family: Some(family("Arial")),
        font_bindings: Some(Box::new(RunFontBindings {
            ascii: Some(Name),
            h_ansi: Some(Named(family("Georgia"))),
            east_asia: Some(Named(family("SimSun"))),
            hints_east_asia: hint,
            ..Default::default()
        })),
        lang: lang.map(|lang| {
            Box::new(Lang {
                east_asia: Some(lang.into()),
                ..Default::default()
            })
        }),
        ..Default::default()
    }
}

fn font(style: &SpanStyle, c: char) -> String {
    let font = style.font_of(None, c.encode_utf8(&mut [0; 4]));
    font.expect("a font").display_name().to_string()
}

/// Ranges that move whatever the language is.
const ALWAYS: [(u32, u32); 39] = [
    (0xA1, 0xA1),
    (0xA4, 0xA4),
    (0xA7, 0xA8),
    (0xAA, 0xAA),
    (0xAF, 0xAF),
    (0xB0, 0xB4),
    (0xB6, 0xBA),
    (0xBC, 0xBF),
    (0xD7, 0xD7),
    (0xF7, 0xF7),
    (0x02B0, 0x02FF),
    (0x0374, 0x03CF),
    (0x0400, 0x04FF),
    (0x2010, 0x2027),
    (0x2030, 0x205E),
    (0x2070, 0x209F),
    (0x20A0, 0x20CF),
    (0x2100, 0x214F),
    (0x2150, 0x218F),
    (0x2190, 0x21FF),
    (0x2200, 0x22FF),
    (0x2300, 0x23FF),
    (0x2400, 0x243F),
    (0x2440, 0x245F),
    (0x2460, 0x24FF),
    (0x2500, 0x257F),
    (0x2580, 0x259F),
    (0x25A0, 0x25FF),
    (0x2600, 0x26FF),
    (0x2700, 0x27BF),
    (0x2E80, 0x2EFF),
    (0xE000, 0xF8FF),
    (0xFB00, 0xFB1C),
    /* Marks over letters: tested on their own, below. */
    (0x2000, 0x200A),
    (0x202F, 0x202F),
    (0x205F, 0x205F),
    (0x00B0, 0x00B0),
    (0x2013, 0x2014),
    (0x2018, 0x201D),
];

/// Ranges that move in Chinese text.
const IN_CHINESE: [(u32, u32); 10] = [
    (0xE0, 0xE1),
    (0xE8, 0xEA),
    (0xEC, 0xED),
    (0xF2, 0xF3),
    (0xF9, 0xFA),
    (0xFC, 0xFC),
    (0x0100, 0x017F),
    (0x0180, 0x024F),
    (0x0250, 0x02AF),
    (0x1E00, 0x1EFF),
];

/// Characters no hint moves.
const NEVER: [(u32, u32); 16] = [
    (0x20, 0x7E),
    (0xA0, 0xA0),
    (0xA2, 0xA3),
    (0xA5, 0xA6),
    (0xA9, 0xA9),
    (0xAB, 0xAC),
    (0xAE, 0xAE),
    (0xB5, 0xB5),
    (0xBB, 0xBB),
    (0xC0, 0xD6),
    (0xD8, 0xDF),
    (0xE2, 0xE7),
    (0xEE, 0xF1),
    (0xF4, 0xF6),
    (0x03D0, 0x03FF),
    (0x1F00, 0x1FFF),
];

fn each(ranges: &[(u32, u32)], check: impl Fn(char)) {
    for &(from, to) in ranges {
        (from..=to).filter_map(char::from_u32).for_each(&check);
    }
}

#[test]
fn the_hint_moves_the_ranges_word_names() {
    let (plain, hinted) = (run(false, None), run(true, None));
    let chinese = ["zh-CN", "zh-TW", "zh"].map(|lang| run(true, Some(lang)));
    let japanese = run(true, Some("ja-JP"));
    let latin = |c: char| if c.is_ascii() { "Arial" } else { "Georgia" };
    each(&ALWAYS, |c| {
        let what = format!("U+{:04X}", u32::from(c));
        assert_eq!(font(&plain, c), "Georgia", "{what}");
        for style in [&hinted, &japanese, &chinese[0], &chinese[1]] {
            assert_eq!(font(style, c), "SimSun", "{what}");
        }
    });
    each(&IN_CHINESE, |c| {
        let what = format!("U+{:04X}", u32::from(c));
        for style in [&plain, &hinted, &japanese, &run(false, Some("zh-CN"))] {
            assert_eq!(font(style, c), "Georgia", "{what}");
        }
        for style in &chinese {
            assert_eq!(font(style, c), "SimSun", "{what}");
        }
    });
    each(&NEVER, |c| {
        for style in [&plain, &hinted, &chinese[0]] {
            assert_eq!(font(style, c), latin(c), "U+{:04X}", u32::from(c));
        }
    });
    /* East Asian letters need no hint. */
    for style in [&plain, &hinted] {
        assert_eq!(font(style, '\u{6771}'), "SimSun");
    }
}

fn cut(style: &SpanStyle, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    style.font_stretches(None, text, &mut |r, f| {
        let name = f.map_or("-", FontFamily::display_name);
        out.push(format!("{name}: {}", &text[r]));
    });
    out
}

#[test]
fn the_quotes_around_chinese_words_are_in_their_font() {
    let text = "\u{201c}\u{4e1c}\u{4eac}\u{201d} ok";
    let quoted = "SimSun: \u{201c}\u{4e1c}\u{4eac}\u{201d}";
    assert_eq!(cut(&run(true, None), text), [quoted, "Arial:  ok"]);
    assert_eq!(
        cut(&run(false, None), text),
        [
            "Georgia: \u{201c}",
            "SimSun: \u{4e1c}\u{4eac}",
            "Georgia: \u{201d}",
            "Arial:  ok"
        ]
    );
    /* A letter keeps its marks (U+0300 - U+036F move alone only). */
    assert_eq!(cut(&run(true, None), "e\u{301}"), ["Arial: e\u{301}"]);
    /* A run in the complex-script set shows all of it in that font. */
    let marked = SpanStyle {
        rtl: Some(true),
        font_family_cs: FontFamily::from_display_name("Amiri"),
        ..run(true, None)
    };
    assert_eq!(
        cut(&marked, "\u{201c}a\u{201d}"),
        ["Amiri: \u{201c}a\u{201d}"]
    );
}

/// The hint goes through the cascade like a slot: a level that says nothing of
/// fonts keeps it, and so does one that names another font.
#[test]
fn the_hint_is_inherited() {
    let bold = SpanStyle {
        bold: Some(true),
        ..Default::default()
    };
    let picked = SpanStyle {
        font_family: FontFamily::from_display_name("Verdana"),
        ..Default::default()
    };
    let only_the_hint = SpanStyle {
        font_bindings: Some(Box::new(RunFontBindings {
            hints_east_asia: true,
            ..Default::default()
        })),
        ..Default::default()
    };
    let shown = |style: &SpanStyle| ['a', '\u{e9}', '\u{201c}'].map(|c| font(style, c));
    let hinted = run(true, None);
    assert_eq!(shown(&hinted), ["Arial", "Georgia", "SimSun"]);
    assert_eq!(shown(&hinted.clone().merged_with(bold)), shown(&hinted));
    assert_eq!(
        shown(&hinted.merged_with(picked)),
        ["Verdana", "Verdana", "SimSun"]
    );
    let below = run(false, None);
    assert_eq!(shown(&below), ["Arial", "Georgia", "Georgia"]);
    let over = below.merged_with(only_the_hint.clone());
    assert_eq!(shown(&over), ["Arial", "Georgia", "SimSun"]);
    /* A family named alone stays one for all Latin text. */
    let alone = SpanStyle {
        font_family: FontFamily::from_display_name("Verdana"),
        ..Default::default()
    };
    let over = alone.merged_with(only_the_hint);
    assert_eq!(shown(&over), ["Verdana", "Verdana", "Verdana"]);
    assert_eq!(
        over.without_east_asian_hint().font_bindings,
        None,
        "nothing is left of it"
    );
}

/// Word writes a hint of its own into every list level, so what the text of
/// the item hints says nothing about its number.
#[test]
fn a_number_goes_by_the_hint_of_its_level() {
    let hint = |on: bool| {
        Some(Box::new(SpanStyle {
            font_bindings: Some(Box::new(RunFontBindings {
                east_asia: Some(Named(FontFamily::from_display_name("SimSun").unwrap())),
                hints_east_asia: on,
                ..Default::default()
            })),
            ..Default::default()
        }))
    };
    let item = crate::Paragraph {
        mark_style: hint(true),
        ..Default::default()
    };
    let styles = std::collections::HashMap::new();
    let cascade = crate::StyleCascade::new(&styles);
    for (of_the_level, font_of_the_number) in [(true, "SimSun"), (false, "Georgia")] {
        let level = crate::numbering::LvlDef {
            marker_style: hint(of_the_level),
            ..Default::default()
        };
        let look = cascade.marker_style(&run(true, None), &item, Some(&level));
        assert_eq!(font(&look, '\u{2460}'), font_of_the_number);
    }
}
