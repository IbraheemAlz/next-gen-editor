//! Issue #827 — which day it is in the other calendars, and what a DATE
//! field with `\h`, `\u` or `\s` shows.

use super::*;
use crate::{Field, FieldEnv};

type Day = (i32, u32, u32);

/// What the field `code` shows on `day` in a run of the language `tag`.
fn shows(code: &str, day: Day, tag: &str) -> Option<String> {
    let field = Field {
        start: 0,
        end: 1,
        instruction: code.into(),
        span: None,
        source: None,
    };
    field.evaluate_in(&FieldEnv {
        date: Some(day),
        clock: Some((9, 5)),
        second: Some(0),
        language: DateLanguage::for_tag(tag),
        ..Default::default()
    })
}

/// Every result ECMA-376 prints for `\h`, `\s` and `bbbb` (§17.16.5.13,
/// §17.16.5.47 and the table of L.1.18.5). Its weekdays are in Word's own
/// spelling, which these pictures leave out.
#[test]
fn the_examples_of_the_standard() {
    let rows = [
        (
            "DATE \\@ \"d MMMM yyyy\" \\h",
            (2007, 12, 17),
            "8 Thoul Hijjah 1428",
        ),
        (
            "DATE \\@ \"MMMM dd, yyyy\" \\h",
            (2005, 12, 31),
            "Thoul Ki'dah 30, 1426",
        ),
        (
            "DATE \\h \\@ \"MMMM dd, yyyy\"",
            (2006, 1, 5),
            "Thoul Hijjah 05, 1426",
        ),
        (
            "DATE \\@ \"d MMMM yyyy\" \\s",
            (2007, 12, 17),
            "26 Agrahayana 1929",
        ),
        (
            "DATE \\@ \"MMMM d, yyyy\" \\s",
            (2006, 1, 5),
            "Pausa 15, 1927",
        ),
    ];
    for (code, day, want) in rows {
        assert_eq!(shows(code, day, "en-US").as_deref(), Some(want), "{code}");
    }
    assert_eq!(
        shows("DATE \\@ \"d MMMM bbbb\"", (2007, 12, 17), "th-TH").as_deref(),
        Some("17 ธันวาคม 2550")
    );
}

/// The civil calendar of Saudi Arabia on days that are known.
#[test]
fn umm_al_qura_days() {
    let rows: [(Day, Day); 13] = [
        /* The first and the last day of the published table. */
        ((1900, 4, 30), (1318, 1, 1)),
        ((2077, 11, 16), (1500, 12, 30)),
        /* The seizure of the Grand Mosque; the Basic Law of Government. */
        ((1979, 11, 20), (1400, 1, 1)),
        ((1992, 3, 1), (1412, 8, 27)),
        /* King Fahd's death, King Abdullah's death. */
        ((2005, 8, 1), (1426, 6, 26)),
        ((2015, 1, 23), (1436, 4, 3)),
        /* 1 Ramadan 1445 and 1446, 1 Muharram 1446 to 1448. */
        ((2024, 3, 11), (1445, 9, 1)),
        ((2025, 3, 1), (1446, 9, 1)),
        ((2024, 7, 7), (1446, 1, 1)),
        ((2025, 6, 26), (1447, 1, 1)),
        ((2026, 6, 16), (1448, 1, 1)),
        ((2026, 12, 24), (1448, 7, 15)),
        /* Two Ramadans begin in 2030. */
        ((2030, 1, 5), (1451, 9, 1)),
    ];
    for (gregorian, want) in rows {
        assert_eq!(DateCalendar::UmmAlQura.date(gregorian), Some(want));
    }
}

/// Outside the published years the calculated calendar answers.
#[test]
fn umm_al_qura_outside_its_table() {
    for day in [(1900, 4, 29), (2077, 11, 17), (1700, 1, 1), (2500, 6, 1)] {
        assert_eq!(
            DateCalendar::UmmAlQura.date(day),
            DateCalendar::Hijri.date(day),
            "{day:?}"
        );
    }
    assert_eq!(DateCalendar::UmmAlQura.date((622, 7, 17)), None);
}

#[test]
fn the_first_day_of_a_calendar() {
    assert_eq!(DateCalendar::Hijri.date((622, 7, 18)), Some((1, 1, 1)));
    assert_eq!(DateCalendar::Hijri.date((622, 7, 17)), None);
    assert_eq!(DateCalendar::Saka.date((79, 3, 22)), Some((1, 1, 1)));
    assert_eq!(DateCalendar::Saka.date((79, 3, 21)), None);
    /* The new year is a day earlier in a leap year. */
    assert_eq!(DateCalendar::Saka.date((2024, 3, 21)), Some((1946, 1, 1)));
    assert_eq!(DateCalendar::Saka.date((2025, 3, 21)), Some((1946, 12, 30)));
    assert_eq!(DateCalendar::Saka.date((2025, 3, 22)), Some((1947, 1, 1)));
}

/// Day after day over the whole table and beyond: a month has 29 to 31 days,
/// a year twelve months, and nothing is left out.
#[test]
fn the_days_of_every_calendar_follow_each_other() {
    for calendar in [
        DateCalendar::Gregorian,
        DateCalendar::Hijri,
        DateCalendar::UmmAlQura,
        DateCalendar::Saka,
    ] {
        let mut last = calendar.date((1900, 4, 30)).expect("a day");
        let mut months = 0;
        for year in 1900..=2077 {
            for month in 1..=12 {
                for day in 1..=crate::days_in_month(year, month) {
                    if (year, month, day) <= (1900, 4, 30) || (year, month, day) > (2077, 11, 16) {
                        continue;
                    }
                    let now = calendar.date((year, month, day)).expect("a day");
                    let (y, m, d) = last;
                    if now != (y, m, d + 1) {
                        let next = if m == 12 {
                            (y + 1, 1, 1)
                        } else {
                            (y, m + 1, 1)
                        };
                        assert_eq!(now, next, "{calendar:?} {year}-{month}-{day}");
                        assert!((28..=31).contains(&d), "{calendar:?} {last:?}");
                        months += 1;
                    }
                    last = now;
                }
            }
        }
        assert!((2130..=2196).contains(&months), "{calendar:?} {months}");
    }
}

/// The reader's own case: an Arabic document.
#[test]
fn a_hijri_date_in_arabic_and_in_other_languages() {
    let day = (2026, 12, 24);
    let rows = [
        ("ar-SA", "الخميس 15 رجب 1448"),
        ("fa-IR", "پنجشنبه 15 رجب 1448"),
        ("ur-PK", "جمعرات 15 رجب 1448"),
        ("tr-TR", "Perşembe 15 Recep 1448"),
        ("fr-FR", "jeudi 15 rajab 1448"),
        /* No months of its own: the English ones. */
        ("it-IT", "giovedì 15 Rajab 1448"),
    ];
    for (tag, want) in rows {
        let code = "DATE \\u \\@ \"dddd d MMMM yyyy\"";
        assert_eq!(shows(code, day, tag).as_deref(), Some(want), "{tag}");
    }
    assert_eq!(
        shows("DATE \\h \\@ \"yyyy/MM/dd\"", day, "ar-SA").as_deref(),
        Some("1448/07/15")
    );
    /* Without a picture. */
    assert_eq!(
        shows("DATE \\u", day, "ar-SA").as_deref(),
        Some("7/15/1448")
    );
}

/// What is not known keeps the result the file came with.
#[test]
fn a_date_the_engine_cannot_write_is_left_alone() {
    let day = (2026, 12, 24);
    for (code, tag) in [
        /* The Hebrew calendar. */
        ("DATE \\h \\@ \"d MMMM yyyy\"", "he-IL"),
        /* `AlKhamis`, `Bruhaspathivara`. */
        ("DATE \\h \\@ \"dddd, d MMMM\"", "en-US"),
        ("DATE \\u \\@ \"ddd d\"", "en-US"),
        ("DATE \\s \\@ \"dddd\"", "en-US"),
        /* Two calendars at once, a calendar for a time of day. */
        ("DATE \\h \\u \\@ \"d MMMM\"", "ar-SA"),
        ("TIME \\h \\@ \"HH:mm\"", "ar-SA"),
        /* An era. */
        ("DATE \\@ \"ggge年M月d日\"", "ja-JP"),
    ] {
        assert_eq!(shows(code, day, tag), None, "{code} {tag}");
    }
    /* The same words in quotes are no picture items. */
    assert_eq!(
        shows("DATE \\h \\@ \"d MMMM 'dddd'\"", day, "en-US").as_deref(),
        Some("15 Rajab dddd")
    );
    assert_eq!(
        shows("DATE \\@ \"yyyy年M月d日\"", day, "ja-JP").as_deref(),
        Some("2026年12月24日")
    );
}

/// The date picker counts with the same table
/// (`packages/ui/src/controlCalendar.ts`).
/// `NGE_UPDATE_UMM_AL_QURA=1 cargo test -p engine umm_al_qura` writes it.
#[test]
fn the_shell_has_the_same_umm_al_qura_table() {
    let mut want = String::from(
        "/* GENERATED from crates/engine/src/date_calendar.rs, DO NOT EDIT.\n\
         \x20* Regenerate: NGE_UPDATE_UMM_AL_QURA=1 cargo test -p engine umm_al_qura\n\
         \x20* `cargo test -p engine` fails while this file is stale (issue #827).\n\
         \x20* From the .NET runtime, MIT licence, see THIRD-PARTY-NOTICES.md. */\n\n",
    );
    want += &format!(
        "export const UMM_AL_QURA_FIRST_YEAR = {};\n\n\
         /** The months of each year with 30 days, the others have 29: bit 0 is\n\
         \x20*  Muharram. */\n\
         export const UMM_AL_QURA: readonly number[] = [\n",
        UMM_AL_QURA_START.0
    );
    for row in UMM_AL_QURA.chunks(12) {
        let row: Vec<String> = row.iter().map(u16::to_string).collect();
        want += &format!("    {},\n", row.join(", "));
    }
    want += "];\n";
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/ui/src/ummAlQura.generated.ts");
    if std::env::var_os("NGE_UPDATE_UMM_AL_QURA").is_some() {
        std::fs::write(&path, &want).expect("written");
    }
    let found = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(found, want, "stale: run it with NGE_UPDATE_UMM_AL_QURA=1");
}
