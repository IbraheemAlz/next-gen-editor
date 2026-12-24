//! Issue #782 — DATE / TIME names in the language of the field result.

use super::*;
use crate::{Block, DateCalendar, DocumentTheme, DocumentTree, FieldEnv, GrabBag, Lang, StyleRun};

const DATE: &str = "DATE \\@ \"dddd d MMMM yyyy\"";

/// Wed 23 Dec 2026, 21:05:07.
fn env() -> FieldEnv {
    FieldEnv {
        date: Some((2026, 12, 23)),
        clock: Some((21, 5)),
        second: Some(7),
        ..Default::default()
    }
}

fn lang(val: Option<&str>, bidi: Option<&str>) -> Option<Box<Lang>> {
    Some(Box::new(Lang {
        val: val.map(str::to_string),
        bidi: bidi.map(str::to_string),
    }))
}

/// `before` + a field over `result` + `after`, the result formatted
/// `style`.
fn para(before: &str, result: &str, after: &str, code: &str, style: SpanStyle) -> Paragraph {
    let start = before.len() as u32;
    let end = start + result.len() as u32;
    let mut p = Paragraph {
        text: format!("{before}{result}{after}"),
        fields: vec![Field {
            start,
            end,
            instruction: code.into(),
            span: None,
            source: None,
        }],
        ..Default::default()
    };
    if style != SpanStyle::default() {
        p.spans = vec![StyleRun { start, end, style }];
    }
    p
}

fn doc(p: Paragraph) -> DocumentTree {
    let mut d = DocumentTree::from_text("");
    d.blocks = std::iter::once(Block::Paragraph(p)).collect();
    d
}

/// The first paragraph's text after the restamp pass (F9 / save).
fn restamped(d: &DocumentTree) -> String {
    let out = d.restamp_fields_with_env(&env());
    out.nth_paragraph(0).expect("paragraph").text.clone()
}

/// `<w:rtl/>` in the run's grab bag, as the reader leaves it.
fn rtl(mut style: SpanStyle) -> SpanStyle {
    GrabBag::push_into(&mut style.grab_bag, b"<w:rtl/>".to_vec());
    style
}

/// The acceptance row: an `ar-SA` run writes Arabic names and ASCII digits;
/// an English run is what it was.
#[test]
fn an_arabic_run_writes_arabic_names_and_an_english_run_is_unchanged() {
    let arabic = rtl(SpanStyle {
        lang: lang(Some("en-US"), Some("ar-SA")),
        ..Default::default()
    });
    let d = doc(para("التاريخ: ", "1/1/2020", "", DATE, arabic));
    assert_eq!(restamped(&d), "التاريخ: الأربعاء 23 ديسمبر 2026");

    let english = SpanStyle {
        lang: lang(Some("en-US"), Some("ar-SA")),
        ..Default::default()
    };
    let d = doc(para("Date: ", "1/1/2020", "", DATE, english));
    assert_eq!(restamped(&d), "Date: Wednesday 23 December 2026");
}

/// Every picture item that is not a number, per locale (CLDR 48).
#[test]
fn names_and_designators_by_locale() {
    let rows: &[(&str, &str, &str)] = &[
        ("ar-SA", "ddd d MMM yy", "الأربعاء 23 ديسمبر 26"),
        ("ar-SA", "h:mm:ss am/pm", "9:05:07 م"),
        ("ar-SA", "hh:mm AM/PM", "09:05 م"),
        ("ar-SA", "HH:mm", "21:05"),
        ("ar-SA", "d 'من' MMMM", "23 من ديسمبر"),
        ("ar", "MMMM", "ديسمبر"),
        ("ar-EG", "MMMM", "ديسمبر"),
        ("ar-SY", "d MMMM", "23 كانون الأول"),
        ("ar-JO", "d MMMM", "23 كانون الأول"),
        ("ar-LB", "d MMMM", "23 كانون الأول"),
        ("ar-PS", "d MMMM", "23 كانون الأول"),
        ("ar-IQ", "d MMM", "23 كانون الأول"),
        ("ar-DZ", "MMMM", "ديسمبر"),
        ("ar-MA", "MMMM", "دجنبر"),
        ("ar-MR", "MMMM", "دجمبر"),
        ("AR_sy", "MMMM", "كانون الأول"),
        ("ar-Arab-SY", "MMMM", "كانون الأول"),
        ("en-GB", "ddd d MMM h am/pm", "Wed 23 Dec 9 pm"),
        /* No table: the names stay English. */
        ("sw-KE", "MMMM", "December"),
        /* Not Arabic: only the first subtag names the language. */
        ("arc-SY", "MMMM", "December"),
        ("", "MMMM", "December"),
    ];
    for (tag, picture, want) in rows {
        let got = crate::render_date_time_picture(
            picture,
            DateCalendar::Gregorian,
            &env().with_language(DateLanguage::for_tag(tag)),
        );
        assert_eq!(got.as_deref(), Some(*want), "{tag} {picture:?}");
    }
    /* Morning, and the month tables' first entries. */
    let morning = FieldEnv {
        date: Some((2026, 1, 4)),
        clock: Some((0, 0)),
        ..Default::default()
    };
    for (tag, want) in [
        ("ar-SA", "الأحد يناير ص"),
        ("ar-SY", "الأحد كانون الثاني ص"),
        ("ar-TN", "الأحد جانفي ص"),
        ("en-US", "Sunday January am"),
    ] {
        let e = morning.with_language(DateLanguage::for_tag(tag));
        assert_eq!(
            crate::render_date_time_picture("dddd MMMM am/pm", DateCalendar::Gregorian, &e)
                .as_deref(),
            Some(want),
            "{tag}"
        );
    }
}

/// Every table is twelve / seven distinct names with no digit, space at an
/// edge or empty entry, and an out-of-range index is refused.
#[test]
fn name_tables_are_complete() {
    use ArabicMonths as A;
    let languages = [
        DateLanguage::English,
        DateLanguage::Arabic(A::Standard),
        DateLanguage::Arabic(A::Levant),
        DateLanguage::Arabic(A::AlgeriaTunisia),
        DateLanguage::Arabic(A::Morocco),
        DateLanguage::Arabic(A::Mauritania),
    ];
    for l in languages {
        let months: std::collections::HashSet<_> = (1..=12)
            .map(|m| l.month_name(m, MonthForm::WithDay).unwrap())
            .collect();
        assert_eq!(months.len(), 12, "{l:?}");
        let days: std::collections::HashSet<_> =
            (0..7).map(|d| l.weekday_name(d, false).unwrap()).collect();
        assert_eq!(days.len(), 7, "{l:?}");
        assert!(
            months
                .iter()
                .chain(&days)
                .all(|n| !n.is_empty() && n.trim() == *n)
        );
        for m in [0, 13, u32::MAX] {
            assert_eq!(l.month_name(m, MonthForm::Short), None);
        }
        assert_eq!(l.weekday_name(7, false), None);
    }
}

/// Where the language comes from, level by level.
#[test]
fn the_language_cascades_to_the_result_run() {
    let default = SpanStyle::default();
    let arabic = "اليوم ";
    let resolve = |d: &DocumentTree| {
        let p = d.nth_paragraph(0).expect("paragraph");
        d.field_language(p, &p.fields[0])
    };
    let sy = DateLanguage::Arabic(ArabicMonths::Levant);
    let sa = DateLanguage::Arabic(ArabicMonths::Standard);

    /* docDefaults `w:lang w:bidi` reaches an Arabic run with none. */
    let mut d = doc(para(arabic, "1/1/2020", "", DATE, default.clone()));
    d.style_run_defaults.lang = lang(Some("en-US"), Some("ar-SY"));
    assert_eq!(resolve(&d), sy);
    /* The run's own wins, attribute by attribute. */
    let own = SpanStyle {
        lang: lang(None, Some("ar-SA")),
        ..Default::default()
    };
    let mut d2 = doc(para(arabic, "1/1/2020", "", DATE, own));
    d2.style_run_defaults.lang = lang(Some("en-US"), Some("ar-SY"));
    assert_eq!(resolve(&d2), sa);
    /* No run or default names one: the theme's language. */
    let mut d3 = doc(para(arabic, "1/1/2020", "", DATE, default.clone()));
    let mut theme = DocumentTheme::default();
    theme.font_lang.bidi = Some("ar-LB".into());
    d3.theme = Some(theme.into());
    assert_eq!(resolve(&d3), sy);
    /* Nothing names one: Arabic text is Arabic, Latin text English. */
    let d4 = doc(para(arabic, "1/1/2020", "", DATE, default.clone()));
    assert_eq!(resolve(&d4), sa);
    let d5 = doc(para("Today ", "1/1/2020", "", DATE, default.clone()));
    assert_eq!(resolve(&d5), DateLanguage::English);
    /* `w:val` of an Arabic language on a Latin run is honoured. */
    let val = SpanStyle {
        lang: lang(Some("ar-MA"), None),
        ..Default::default()
    };
    let d6 = doc(para("Today ", "1/1/2020", "", DATE, val));
    assert_eq!(resolve(&d6), DateLanguage::Arabic(ArabicMonths::Morocco));
}

/// Which of `w:val` / `w:bidi` a run without `<w:rtl/>` takes: its own
/// letters, else the text beside it, else the paragraph's direction.
#[test]
fn the_script_of_an_unflagged_result() {
    let plain = SpanStyle::default;
    let of = |p: Paragraph| {
        let d = doc(p);
        let p = d.nth_paragraph(0).unwrap();
        d.field_language(p, &p.fields[0])
    };
    let sa = DateLanguage::Arabic(ArabicMonths::Standard);
    let en = DateLanguage::English;
    /* The result's own letters win over its surroundings, so a second F9
    never changes the language the first one wrote. */
    assert_eq!(of(para("Due ", "23 ديسمبر", "", DATE, plain())), sa);
    assert_eq!(of(para("اليوم ", "23 December", "", DATE, plain())), en);
    /* A numeric result: the nearest letter before, else after. */
    assert_eq!(of(para("abc عربي ", "1/1/2020", " xyz", DATE, plain())), sa);
    assert_eq!(of(para("", "1/1/2020", " هو التاريخ", DATE, plain())), sa);
    assert_eq!(of(para("", "1/1/2020", " is the date", DATE, plain())), en);
    /* The letters of the other complex scripts are not Arabic's. */
    for (text, tag) in [("היום ", "he"), ("दिनांक ", "hi"), ("วันที่ ", "th")]
    {
        let named = DateLanguage::for_tag(tag);
        assert_eq!(named.tag(), tag);
        assert_eq!(of(para(text, "1/1/2020", "", DATE, plain())), named);
    }
    /* No letter at all: the paragraph's direction. */
    let mut alone = para("", "1/1/2020", "", DATE, plain());
    assert_eq!(of(alone.clone()), en);
    alone.props.direction = Some(TextDirection::Rtl);
    assert_eq!(of(alone), sa);
    /* `<w:rtl/>` decides over a Latin result (Word's own shape). */
    assert_eq!(
        of(para("", "23 December", "", DATE, rtl(plain()))),
        sa,
        "the run is complex-script whatever its cached text"
    );
    /* A kind that writes no names resolves to the default. */
    assert_eq!(of(para("اليوم ", "1", "", "PAGE", plain())), en);
}

/// A second F9 at the same instant changes nothing (byte-stable save).
#[test]
fn an_arabic_result_is_stable() {
    let d = doc(para(
        "التاريخ: ",
        "1/1/2020",
        "",
        DATE,
        SpanStyle::default(),
    ));
    let once = d.restamp_fields_with_env(&env());
    let twice = once.restamp_fields_with_env(&env());
    assert_eq!(
        once.nth_paragraph(0).unwrap().text,
        twice.nth_paragraph(0).unwrap().text
    );
    assert_eq!(
        once.nth_paragraph(0).unwrap().text,
        "التاريخ: الأربعاء 23 ديسمبر 2026"
    );
}

/// Issue #827 — F9 and a save write the date of the calendar the switch asks
/// for; a time of day has none, so its stored result stands.
#[test]
fn a_calendar_switch_is_written_by_the_restamp() {
    for (switch, want) in [
        ("\\h", "14 رجب 1448"),
        ("\\u", "14 رجب 1448"),
        ("\\s", "2 Pausa 1948"),
    ] {
        for code in [
            format!("DATE \\@ \"d MMMM yyyy\" {switch}"),
            format!("DATE {switch} \\@ \"d MMMM yyyy\""),
        ] {
            let p = para("التاريخ: ", "1/1/2020", "", &code, SpanStyle::default());
            assert_eq!(restamped(&doc(p)), format!("التاريخ: {want}"), "{code}");
        }
        let time = format!("TIME {switch}");
        let p = para("الساعة ", "9:00", "", &time, SpanStyle::default());
        assert_eq!(restamped(&doc(p)), "الساعة 9:00", "{time}");
    }
    /* `\l` (the last format used) changes no calendar. */
    let p = para("On ", "1/1/2020", "", "DATE \\l", SpanStyle::default());
    assert_eq!(restamped(&doc(p)), "On 12/23/2026");
}

/// `InsertField`'s first value: the language of the text it lands in.
#[test]
fn an_inserted_field_takes_the_language_of_its_surroundings() {
    let at = |text: &str, code: &str| {
        let d = DocumentTree::from_text(text);
        d.inserted_field_value(
            &crate::LogicalPos::new(crate::BlockPath::top(0), text.len() as u32),
            code,
            &env(),
        )
    };
    let time = "TIME \\@ \"h:mm am/pm\"";
    assert_eq!(at("الساعة ", time).as_deref(), Some("9:05 م"));
    assert_eq!(at("At ", time).as_deref(), Some("9:05 pm"));
    assert_eq!(at("At ", "PAGE"), None, "the paginator's");
}
