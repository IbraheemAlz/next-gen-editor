//! Issue #415 — which character shows which font of its run, and what the
//! cascade makes of the slots.

use super::*;
use crate::Lang;
use crate::theme::ThemeFontLang;
use FontBinding::{Name, Named, Theme};

fn family(name: &str) -> FontFamily {
    FontFamily::from_display_name(name).expect("a name")
}

fn theme_ref(value: &str) -> Option<FontBinding> {
    Some(Theme(value.into()))
}

/// A level as the reader makes it: the Latin family it names and its slots.
fn level(own: &str, slots: [Option<FontBinding>; 3]) -> SpanStyle {
    let [ascii, h_ansi, east_asia] = slots;
    let bindings = RunFontBindings {
        ascii,
        h_ansi,
        east_asia,
        ..Default::default()
    };
    SpanStyle {
        font_family: FontFamily::from_display_name(own),
        font_bindings: (!bindings.is_empty()).then(|| Box::new(bindings)),
        ..Default::default()
    }
}

/// A font picked in the toolbar for Latin text: a family, no slot.
fn picked(own: &str) -> SpanStyle {
    level(own, [None, None, None])
}

/// Word's `<w:docDefaults>`: every slot on the theme.
fn on_the_theme() -> SpanStyle {
    level(
        "",
        [
            theme_ref("minorHAnsi"),
            theme_ref("minorHAnsi"),
            theme_ref("minorEastAsia"),
        ],
    )
}

fn theme() -> DocumentTheme {
    let mut t = DocumentTheme::default();
    t.fonts.minor.latin = "Calibri".into();
    for (script, face) in [("Jpan", "MS Mincho"), ("Hang", "Batang")] {
        t.fonts.minor.by_script.insert(script.into(), face.into());
    }
    t
}

/// `text` cut where `style` changes its font, as `family: text`.
fn cut(style: &SpanStyle, theme: Option<&DocumentTheme>, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    style.font_stretches(theme, text, &mut |r, f| {
        let name = f.map_or("-", FontFamily::display_name);
        out.push(format!("{name}: {}", &text[r]));
    });
    out
}

/// What plain letters, accented letters and Chinese are shown in.
fn shown(style: &SpanStyle, theme: Option<&DocumentTheme>) -> [Option<String>; 3] {
    ["a", "é", "漢"].map(|text| {
        let font = style.font_of(theme, text)?;
        Some(font.display_name().to_string())
    })
}

fn names<const N: usize>(names: [&str; N]) -> [Option<String>; N] {
    names.map(|n| Some(n.to_string()))
}

#[test]
fn every_character_has_the_slot_word_gives_it() {
    use FontClass::{EastAsian, HighAnsi, Latin};
    for (chars, class) in [
        (
            "a~ 1\u{0628}\u{05D0}\u{0660}\u{FB1D}\u{FDF2}\u{FE70}\u{FEFC}",
            Latin,
        ),
        (
            "\u{A0}é\u{0301}αЖ\u{1E9E}“…•€\u{F0B7}\u{0E01}\u{0915}\u{FB01}",
            HighAnsi,
        ),
        (
            "\u{1100}、あア\u{3105}한漢\u{F900}\u{FE35}！\u{20000}\u{1F600}",
            EastAsian,
        ),
    ] {
        for c in chars.chars() {
            assert_eq!(FontClass::of(c), class, "U+{:04X}", u32::from(c));
        }
    }
}

#[test]
fn a_run_changes_its_font_with_its_characters() {
    let style = level(
        "Arial",
        [
            Some(Name),
            Some(Named(family("Georgia"))),
            Some(Named(family("SimSun"))),
        ],
    );
    let t = |text| cut(&style, None, text);
    assert_eq!(
        t("naïve 漢字 ok"),
        [
            "Arial: na",
            "Georgia: ï",
            "Arial: ve ",
            "SimSun: 漢字",
            "Arial:  ok"
        ]
    );
    /* A letter keeps its marks, whatever slot those are of. */
    assert_eq!(t("ae\u{301}b"), ["Arial: ae\u{301}b"]);
    /* What draws nothing goes with the text in front of it. */
    assert_eq!(
        t("a\u{200D}b\u{FFFC}\tc\u{2028}é\u{2028}"),
        ["Arial: a\u{200D}b\u{FFFC}\tc\u{2028}", "Georgia: é\u{2028}"]
    );
    /* …and at the start with the text behind it. */
    assert_eq!(t("\u{200F}é"), ["Georgia: \u{200F}é"]);
    assert_eq!(t("plain"), ["Arial: plain"]);
    assert_eq!(t(""), ["Arial: "]);
    /* Arabic in a run without a mark is of the `ascii` slot. */
    assert_eq!(t("سلام"), ["Arial: سلام"]);
}

#[test]
fn a_run_with_one_font_is_one_stretch() {
    let same = level("Arial", [Some(Name), Some(Name), Some(Name)]);
    assert_eq!(cut(&same, None, "aé漢"), ["Arial: aé漢"]);
    assert_eq!(cut(&picked("Arial"), None, "aé漢"), ["Arial: aé漢"]);
    /* Two spellings of one theme font. */
    let t = theme();
    let two = level("", [theme_ref("minorAscii"), theme_ref("minorHAnsi"), None]);
    assert_eq!(cut(&two, Some(&t), "aé"), ["Calibri: aé"]);
    assert_eq!(cut(&SpanStyle::default(), None, "aé漢"), ["-: aé漢"]);
    /* A marked run shows all its text in the complex-script font. */
    let marked = SpanStyle {
        rtl: Some(true),
        font_family_cs: Some(family("Amiri")),
        ..level("Arial", [Some(Name), Some(Named(family("Georgia"))), None])
    };
    assert_eq!(cut(&marked, None, "aé سلام"), ["Amiri: aé سلام"]);
}

#[test]
fn east_asian_text_takes_the_theme_font_of_its_script() {
    let (t, style) = (theme(), on_the_theme());
    let of = |text| style.font_of(Some(&t), text).expect("a font");
    assert_eq!(of("かな漢字").display_name(), "MS Mincho");
    assert_eq!(of("한국어").display_name(), "Batang");
    /* Chinese in a document that says nothing about it: like the rest. */
    assert_eq!(of("漢字").display_name(), "Calibri");
    /* The run says which language it is in (`w:lang w:eastAsia`). */
    let korean = SpanStyle {
        lang: Some(Box::new(Lang {
            east_asia: Some("ko-KR".into()),
            ..Default::default()
        })),
        ..on_the_theme()
    };
    let font = korean.font_of(Some(&t), "漢字").expect("a font");
    assert_eq!(font.display_name(), "Batang");
    /* The document's own statement goes first. */
    let mut japanese = theme();
    japanese.font_lang = ThemeFontLang {
        east_asia: Some("ja-JP".into()),
        ..Default::default()
    };
    for style in [&style, &korean] {
        let font = style.font_of(Some(&japanese), "漢字").expect("a font");
        assert_eq!(font.display_name(), "MS Mincho");
    }
    assert_eq!(
        cut(&style, Some(&japanese), "Tokyo 東京"),
        ["Calibri: Tokyo ", "MS Mincho: 東京"]
    );
}

#[test]
fn times_new_roman_is_no_font_for_east_asian_text() {
    let times = || Some(Named(family("Times New Roman")));
    let alike = level("Arial", [Some(Name), Some(Name), times()]);
    assert_eq!(shown(&alike, None), names(["Arial", "Arial", "Arial"]));
    let apart = level(
        "Arial",
        [Some(Name), Some(Named(family("Georgia"))), times()],
    );
    assert_eq!(
        shown(&apart, None),
        names(["Arial", "Georgia", "Times New Roman"])
    );
}

/// `patch` over `base`: what the three kinds of text are shown in.
fn over(base: &SpanStyle, patch: &SpanStyle) -> SpanStyle {
    base.clone().merged_with(patch.clone())
}

#[test]
fn a_slot_a_level_does_not_name_keeps_what_it_showed() {
    let t = theme();
    let t = Some(&t);
    let ascii_only = level("Arial", [Some(Name), None, None]);
    let h_ansi_only = level("Georgia", [None, Some(Name), None]);
    let four_alike = level("Verdana", [Some(Name), Some(Name), Some(Name)]);
    let east_asia_only = level("", [None, None, Some(Named(family("SimSun")))]);

    /* Over a named font: only the named slot changes. */
    let base = picked("Verdana");
    assert_eq!(
        shown(&over(&base, &ascii_only), t),
        names(["Arial", "Verdana", "Verdana"])
    );
    assert_eq!(
        shown(&over(&base, &h_ansi_only), t),
        names(["Verdana", "Georgia", "Georgia"])
    );
    assert_eq!(
        shown(&over(&base, &east_asia_only), t),
        names(["Verdana", "Verdana", "SimSun"])
    );
    assert_eq!(
        shown(&over(&four_alike, &ascii_only), t),
        names(["Arial", "Verdana", "Verdana"])
    );
    /* …in both orders, and back again. */
    let both = over(&over(&base, &ascii_only), &h_ansi_only);
    assert_eq!(both, over(&over(&base, &h_ansi_only), &ascii_only));
    assert_eq!(shown(&both, t), names(["Arial", "Georgia", "Georgia"]));
    let back = over(&both, &level("Arial", [None, Some(Name), None]));
    assert_eq!(shown(&back, t), names(["Arial", "Arial", "Arial"]));

    /* Over the theme. */
    assert_eq!(
        shown(&over(&on_the_theme(), &ascii_only), t),
        names(["Arial", "Calibri", "Calibri"])
    );
    assert_eq!(
        shown(&over(&on_the_theme(), &h_ansi_only), t),
        names(["Calibri", "Georgia", "Georgia"])
    );
    /* A theme slot over names. */
    let themed = level("", [None, theme_ref("minorHAnsi"), None]);
    assert_eq!(
        shown(&over(&both, &themed), t),
        names(["Arial", "Calibri", "Calibri"])
    );
    /* A level that says nothing about fonts. */
    let bold = SpanStyle {
        bold: Some(true),
        ..Default::default()
    };
    assert_eq!(over(&both, &bold).font_bindings, both.font_bindings);
}

/// A font picked in the toolbar is `w:ascii` + `w:hAnsi`: East Asian text
/// keeps what it had, and picking the same font again changes nothing.
#[test]
fn a_picked_font_takes_both_latin_slots_and_leaves_east_asia() {
    for base in [
        level("Verdana", [Some(Name), Some(Name), Some(Name)]),
        level(
            "Verdana",
            [
                Some(Name),
                Some(Named(family("Georgia"))),
                Some(Named(family("SimSun"))),
            ],
        ),
        level("Verdana", [Some(Name), None, Some(Name)]),
        picked("Verdana"),
        on_the_theme(),
    ] {
        let before = shown(&base, None)[2].clone();
        let once = over(&base, &picked("Arial"));
        let [ascii, h_ansi, east_asia] = shown(&once, None);
        assert_eq!([ascii, h_ansi], names(["Arial", "Arial"]));
        let named = base
            .font_bindings
            .as_deref()
            .is_some_and(|b| matches!(b.east_asia, Some(Name | Named(_))));
        match named {
            true => assert_eq!(east_asia, before, "{base:?}"),
            false => assert_eq!(east_asia.as_deref(), Some("Arial")),
        }
        assert_eq!(over(&once, &picked("Arial")), once, "again: {base:?}");
    }
    /* Back to the first font, nothing of the way there is left. */
    let four = level("Verdana", [Some(Name), Some(Name), Some(Name)]);
    let there = over(&four, &picked("Arial"));
    assert_eq!(over(&there, &picked("Verdana")), four);
}

/// …unless it is a font for East Asian text: that takes all four slots.
#[test]
fn a_picked_east_asian_font_takes_its_slot_too() {
    let pick = |own| picked(own).with_cs_twins().with_east_asian_font();
    for base in [
        level(
            "Verdana",
            [Some(Name), Some(Name), Some(Named(family("SimSun")))],
        ),
        on_the_theme(),
        SpanStyle::default(),
    ] {
        let once = over(&base, &pick("Source Han Sans"));
        assert_eq!(shown(&once, None), names(["Source Han Sans"; 3]));
        assert_eq!(once.font_family_cs, once.font_family);
        assert_eq!(over(&once, &pick("Source Han Sans")), once);
    }
    let size = SpanStyle {
        font_size: Some(20.0),
        ..Default::default()
    };
    assert_eq!(
        size.clone().with_east_asian_font(),
        size,
        "no font, no slot"
    );
}

#[test]
fn a_symbol_font_in_one_slot_is_read_in_that_slot_alone() {
    let style = level("Arial", [Some(Name), Some(Named(family("Symbol"))), None]);
    let read = |text| crate::run_content::displayed_run_text(&style, None, text).into_owned();
    assert_eq!(read("a\u{F0B7}b"), "a•b");
    let whole = picked("Symbol");
    let read = |text| crate::run_content::displayed_run_text(&whole, None, text).into_owned();
    assert_eq!(read("a\u{F0B7}"), "α•");
}

/// Issue #1288 — which signs of a run marked right-to-left Word shows in the
/// font of Latin text (`kinds-more` of `tools/layout-compare/make_probes.py`).
#[test]
fn the_numbers_of_marked_text_are_found_as_word_finds_them() {
    let found = |text: &str| {
        let mut out = Vec::new();
        numbers(text, |at| out.push(text[at].to_string()));
        out
    };
    assert_eq!(
        found("3,500.75 12/25 50% 1-2 +5 $7 12:30 (9) #1"),
        [
            "3,500.75", "12", "25", "50", "1", "2", "5", "7", "12:30", "9", "1"
        ]
    );
    assert_eq!(found("نص 2026 نص"), ["2026"]);
    assert_eq!(found("ب2026"), ["2026"]);
    assert_eq!(found("2026 نص"), ["2026"]);
    /* A sign at the edge of a number is none of it. */
    assert_eq!(found("3. .5 :7 1,, 2"), ["3", "5", "7", "1", "2"]);
    /* Arabic digits are Arabic text, and those behind Latin letters Latin. */
    assert_eq!(found("٢٠٢٦ ٣٫٥"), [""; 0]);
    assert_eq!(found("Hxg 2026"), [""; 0]);
    assert_eq!(found("Hxg 20 نص 26"), ["26"]);
}

/// The stretches of such a run cover it, each once.
#[test]
fn a_marked_run_changes_its_font_at_its_numbers() {
    let style = SpanStyle {
        font_family: Some(family("Arial")),
        font_family_cs: Some(family("Traditional Arabic")),
        rtl: Some(true),
        ..SpanStyle::default()
    };
    let stretches = |style: &SpanStyle, text: &str| {
        let mut out = Vec::new();
        style.font_stretches(None, text, &mut |at, font| {
            let font = font.map(|f| f.display_name().to_string());
            out.push((text[at].to_string(), font.unwrap_or_default()));
        });
        out
    };
    let (latin, arabic) = ("Arial".to_string(), "Traditional Arabic".to_string());
    assert_eq!(
        stretches(&style, "نص 2026."),
        [
            ("نص ".to_string(), arabic.clone()),
            ("2026".to_string(), latin.clone()),
            (".".to_string(), arabic.clone()),
        ]
    );
    assert_eq!(stretches(&style, "12"), [("12".to_string(), latin.clone())]);
    assert_eq!(
        stretches(&style, "نص"),
        [("نص".to_string(), arabic.clone())]
    );
    let one_font = SpanStyle {
        font_family_cs: Some(family("Arial")),
        ..style
    };
    assert_eq!(stretches(&one_font, "نص 2026").len(), 1);
}
