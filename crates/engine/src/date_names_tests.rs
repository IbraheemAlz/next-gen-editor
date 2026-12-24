//! Issue #828 — the names of `date_names.txt`: Thursday, 24 December 2026,
//! 9:05 in the evening, in every language of the table.

use super::*;
use crate::{DateCalendar, FieldEnv, render_date_time_picture};

fn on(picture: &str, tag: &str) -> String {
    let env = FieldEnv {
        date: Some((2026, 12, 24)),
        clock: Some((21, 5)),
        language: DateLanguage::for_tag(tag),
        ..Default::default()
    };
    render_date_time_picture(picture, DateCalendar::Gregorian, &env).expect("a date")
}

#[test]
fn a_date_in_every_language() {
    let rows = [
        ("cs-CZ", "čtvrtek 24 prosince 2026"),
        ("da-DK", "torsdag 24 december 2026"),
        ("de-DE", "Donnerstag 24 Dezember 2026"),
        ("el-GR", "Πέμπτη 24 Δεκεμβρίου 2026"),
        ("es-ES", "jueves 24 diciembre 2026"),
        ("fa-IR", "پنجشنبه 24 دسامبر 2026"),
        ("fi-FI", "torstai 24 joulukuuta 2026"),
        ("fr-FR", "jeudi 24 décembre 2026"),
        ("he-IL", "יום חמישי 24 דצמבר 2026"),
        ("hi-IN", "गुरुवार 24 दिसंबर 2026"),
        ("hu-HU", "csütörtök 24 december 2026"),
        ("id-ID", "Kamis 24 Desember 2026"),
        ("it-IT", "giovedì 24 dicembre 2026"),
        ("ms-MY", "Khamis 24 Disember 2026"),
        ("nb-NO", "torsdag 24 desember 2026"),
        ("nl-NL", "donderdag 24 december 2026"),
        ("pl-PL", "czwartek 24 grudnia 2026"),
        ("pt-BR", "quinta-feira 24 dezembro 2026"),
        ("ro-RO", "joi 24 decembrie 2026"),
        ("ru-RU", "четверг 24 декабря 2026"),
        ("sv-SE", "torsdag 24 december 2026"),
        ("th-TH", "วันพฤหัสบดี 24 ธันวาคม 2026"),
        ("tr-TR", "Perşembe 24 Aralık 2026"),
        ("uk-UA", "четвер 24 грудня 2026"),
        ("ur-PK", "جمعرات 24 دسمبر 2026"),
        ("vi-VN", "Thứ Năm 24 tháng 12 2026"),
    ];
    for (tag, want) in rows {
        assert_eq!(on("dddd d MMMM yyyy", tag), want, "{tag}");
    }
    assert_eq!(rows.len(), NAMES.len(), "a language without a row here");
}

/// Languages with cases have a second form of the month: beside its day it is
/// "of December", without one "December".
#[test]
fn a_month_without_its_day_stands_alone() {
    for (tag, with, alone) in [
        ("pl-PL", "24 grudnia", "grudzień 2026"),
        ("ru-RU", "24 декабря", "декабрь 2026"),
        ("uk-UA", "24 грудня", "грудень 2026"),
        ("cs-CZ", "24 prosince", "prosinec 2026"),
        ("fi-FI", "24 joulukuuta", "joulukuu 2026"),
        ("el-GR", "24 Δεκεμβρίου", "Δεκέμβριος 2026"),
        ("de-DE", "24 Dezember", "Dezember 2026"),
    ] {
        assert_eq!(on("d MMMM", tag), with, "{tag}");
        assert_eq!(on("MMMM yyyy", tag), alone, "{tag}");
        /* A weekday is no day of the month. */
        let weekday = on("dddd", tag);
        assert_eq!(
            on("dddd MMMM yyyy", tag),
            format!("{weekday} {alone}"),
            "{tag}"
        );
    }
}

#[test]
fn short_names_and_the_halves_of_the_day() {
    for (tag, want) in [
        ("de-DE", "Do 24 Dez. 9:05 PM"),
        ("fr-CA", "jeu. 24 déc. 9:05 PM"),
        ("es-MX", "jue 24 dic 9:05 p.\u{202F}m."),
        ("tr-TR", "Per 24 Ara 9:05 ÖS"),
        ("pl-PL", "czw. 24 gru 9:05 PM"),
        /* No shorter form: the whole name. */
        ("fa-IR", "پنجشنبه 24 دسامبر 9:05 ب.ظ."),
        ("ur-PK", "جمعرات 24 دسمبر 9:05 PM"),
    ] {
        assert_eq!(on("ddd d MMM h:mm AM/PM", tag), want, "{tag}");
    }
    assert_eq!(on("h am/pm", "de-DE"), "9 pm");
}

/// The file holds what its reader looks for: whole lists of names, no line
/// of another kind, no language twice.
#[test]
fn the_table_is_complete() {
    const KEYS: [(&str, usize); 7] = [
        ("months", 12),
        ("alone", 12),
        ("short", 12),
        ("days", 7),
        ("short-days", 7),
        ("clock", 2),
        ("hijri", 12),
    ];
    let mut tags = std::collections::HashSet::new();
    for entry in include_str!("date_names.txt").split("\n@").skip(1) {
        let mut lines = entry.lines();
        let tag = lines.next().expect("a language");
        assert!(tags.insert(tag), "{tag} twice");
        assert_eq!(DateLanguage::for_tag(tag).tag(), tag);
        let mut found = std::collections::HashSet::new();
        for line in lines {
            let (key, names) = line.split_once(' ').expect("a key and names");
            let (_, count) = KEYS.iter().find(|(k, _)| *k == key).expect("a known key");
            let names: Vec<&str> = names.split(',').collect();
            assert_eq!(names.len(), *count, "{tag} {key}");
            assert!(names.iter().all(|n| !n.is_empty() && n.trim() == *n));
            let distinct: std::collections::HashSet<_> = names.iter().collect();
            assert_eq!(distinct.len(), *count, "{tag} {key}");
            assert!(found.insert(key), "{tag} {key} twice");
        }
        assert!(found.contains("months") && found.contains("days"), "{tag}");
    }
    assert_eq!(tags.len(), NAMES.len());
}
