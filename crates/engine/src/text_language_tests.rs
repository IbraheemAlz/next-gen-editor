//! Issue #1154 — which language of a run a command names, and what a save
//! writes of it.

use super::*;
use crate::{GrabBag, Paragraph};

fn patch(slot: LangSlot, tag: &str) -> SpanStyle {
    SpanStyle {
        lang: Some(Box::new(Lang::named(slot, tag))),
        ..SpanStyle::default()
    }
}

fn written(style: &SpanStyle) -> Vec<String> {
    let all = GrabBag::fragments_of(&style.grab_bag).iter();
    all.map(|f| String::from_utf8_lossy(f).into_owned())
        .collect()
}

#[test]
fn a_language_goes_by_its_script_and_a_letter_by_its_own() {
    use LangSlot::{ComplexScript, EastAsian, Latin};
    for (tag, slot) in [
        ("en-US", Latin),
        ("de-DE", Latin),
        ("el-GR", Latin),
        ("ru-RU", Latin),
        ("vi-VN", Latin),
        ("ar-SA", ComplexScript),
        ("he-IL", ComplexScript),
        ("fa-IR", ComplexScript),
        ("th-TH", ComplexScript),
        ("ja-JP", EastAsian),
        ("zh-CN", EastAsian),
        ("ko-KR", EastAsian),
    ] {
        assert_eq!(LangSlot::of_language(tag), slot, "{tag}");
    }
    let slots = |text: &str| -> Vec<_> { text.chars().map(LangSlot::of_letter).collect() };
    assert_eq!(slots("a\u{DF}\u{416}"), [Some(Latin); 3]);
    assert_eq!(slots("\u{645}\u{5D0}\u{E01}"), [Some(ComplexScript); 3]);
    assert_eq!(slots("\u{65E5}\u{3042}\u{30FC}"), [Some(EastAsian); 3]);
    /* A digit, a space, a full stop; a vowel mark, a tatweel, an accent. */
    assert_eq!(slots("7 .\u{64E}\u{640}\u{301}"), [None; 6]);
}

#[test]
fn a_language_tag_is_letters_digits_and_hyphens() {
    for tag in ["ar", "en-US", "zh-Hant-TW", "de-DE", "es-419", "x-none"] {
        assert_eq!(is_language_tag(tag), tag != "x-none", "{tag}");
    }
    for tag in [
        "",
        "e",
        "en_US",
        "en-",
        "-US",
        "en US",
        "\"/>",
        "عربي",
        "toolonglanguage",
    ] {
        assert!(!is_language_tag(tag), "{tag}");
    }
}

/// The element of the file keeps its other languages; a run without one gets
/// one. Formatting that names no language leaves it alone.
#[test]
fn the_element_a_save_writes_says_the_new_language() {
    let german = patch(LangSlot::Latin, "de-DE");
    let new = SpanStyle::default().formatted_with(german.clone());
    assert_eq!(written(&new), ["<w:lang w:val=\"de-DE\"/>"]);

    let mut own = SpanStyle {
        lang: Some(Box::new(Lang {
            val: Some("en-GB".into()),
            bidi: Some("ar-SA".into()),
            east_asia: None,
        })),
        ..SpanStyle::default()
    };
    let element = b"<w:lang w:val=\"en-GB\" w:bidi=\"ar-SA\"/>";
    GrabBag::push_into(&mut own.grab_bag, element.to_vec());
    let both = own.clone().formatted_with(german);
    assert_eq!(
        written(&both),
        ["<w:lang w:val=\"de-DE\" w:bidi=\"ar-SA\"/>"]
    );
    let lang = both.lang.as_deref().expect("a language");
    assert_eq!(lang.of(LangSlot::Latin), Some("de-DE"));
    assert_eq!(lang.of(LangSlot::ComplexScript), Some("ar-SA"));

    let hebrew = own
        .clone()
        .formatted_with(patch(LangSlot::ComplexScript, "he-IL"));
    assert_eq!(
        written(&hebrew),
        ["<w:lang w:val=\"en-GB\" w:bidi=\"he-IL\"/>"]
    );
    let japanese = own
        .clone()
        .formatted_with(patch(LangSlot::EastAsian, "ja-JP"));
    let all = "<w:lang w:val=\"en-GB\" w:bidi=\"ar-SA\" w:eastAsia=\"ja-JP\"/>";
    assert_eq!(written(&japanese), [all]);

    let bold = SpanStyle {
        bold: Some(true),
        ..SpanStyle::default()
    };
    let element = String::from_utf8_lossy(element);
    assert_eq!(written(&own.formatted_with(bold)), [element]);
}

/// A word in a language of its own: the text around it keeps its.
#[test]
fn a_word_takes_a_language_and_its_neighbours_do_not() {
    let p = Paragraph {
        text: "one two three".into(),
        ..Paragraph::default()
    };
    let p = p.apply_style(4, 7, patch(LangSlot::Latin, "fr-FR"));
    assert_eq!(p.spans.len(), 1);
    assert_eq!((p.spans[0].start, p.spans[0].end), (4, 7));
    assert_eq!(written(&p.spans[0].style), ["<w:lang w:val=\"fr-FR\"/>"]);
}
