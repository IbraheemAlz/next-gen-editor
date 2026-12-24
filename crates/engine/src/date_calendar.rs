//! Issue #827 — the calendars a date is written in. A date is always KEPT as
//! a Gregorian day; [`DateCalendar::date`] is the one place that says which
//! day of another calendar it is, for a DATE field's `\h`, `\u` and `\s`
//! and for a date control's `<w:calendar>` (#862).
//!
//! **Hijri** (`\h`, `hijri`) is the calculated calendar: months of 30 and 29
//! days in turn, eleven leap years in thirty, counted from Thursday 15 July
//! 622 (Julian). Of its published variants only the one whose sixth leap
//! year is the 15th gives the three dates ECMA-376 §17.16.5.13 writes with
//! `\h` (30/11/1426 for 31 December 2005, 5/12/1426 for 5 January 2006,
//! 8/12/1428 for 17 December 2007). With the 16th year instead (the
//! `HijriCalendar` of .NET) two of them are a day off; the two variants
//! differ in one year of thirty: 1426, 1456, 1486.
//!
//! **Umm al-Qura** (`\u`, `umalqura`) is the civil calendar of Saudi Arabia.
//! It cannot be calculated, it is published: [`UMM_AL_QURA`] holds the years
//! 1318 to 1500 (30 April 1900 to 16 November 2077), outside them the
//! calculated calendar answers.
//!
//! **Saka** (`\s`, `saka`) is the national calendar of India: the year starts
//! on 22 March, on 21 March in a Gregorian leap year.

use std::iter::once;

use crate::DateLanguage;
use crate::date_language::{MonthForm, nth};

/// A calendar other than the day it is kept in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DateCalendar {
    #[default]
    Gregorian,
    Hijri,
    UmmAlQura,
    Saka,
}

/// Julian day number of 1 Muharram 1.
const HIJRI_EPOCH: i64 = 1_948_439;

/// The first year of [`UMM_AL_QURA`], and the Julian day number it starts on.
const UMM_AL_QURA_START: (i32, i64) = (1318, 2_415_140);

/// The months of each year with 30 days, the others have 29: bit 0 is
/// Muharram. Microsoft's table, taken from the .NET runtime
/// (`UmAlQuraCalendar.cs`, MIT licence, see `THIRD-PARTY-NOTICES.md`).
#[rustfmt::skip]
pub(crate) const UMM_AL_QURA: [u16; 183] = [
    746, 1769, 3794, 3748, 3402, 2710, 1334, 2741, 3498, 2980, 2889, 2707,
    1323, 2647, 1206, 2741, 1450, 3413, 3370, 2646, 1198, 2397, 748, 1749,
    1706, 1365, 1195, 2395, 698, 1397, 2994, 1892, 1865, 1621, 683, 1371,
    2778, 1748, 3785, 3474, 3365, 2637, 685, 1389, 2922, 2898, 2725, 2635,
    1175, 2359, 694, 1397, 3434, 3410, 2710, 2349, 605, 1245, 2778, 1492,
    3497, 3410, 2730, 1238, 2486, 884, 1897, 1874, 1701, 1355, 2731, 1370,
    2773, 3538, 3492, 3401, 2709, 1325, 2653, 1370, 2773, 1706, 1685, 1323,
    2647, 1198, 2422, 1388, 2901, 2730, 2645, 1197, 2397, 730, 1497, 3506,
    2980, 2890, 2645, 693, 1397, 2922, 3026, 3012, 2953, 2709, 1325, 1453,
    2922, 1748, 3529, 3474, 2726, 2390, 686, 1389, 874, 2901, 2730, 2381,
    1181, 2397, 698, 1461, 1450, 3413, 2714, 2350, 622, 1373, 2778, 1748,
    1701, 1355, 2711, 1358, 2734, 1452, 2985, 3474, 2853, 1611, 3243, 1370,
    2901, 1746, 3749, 3658, 2709, 1325, 2733, 876, 1881, 1746, 1685, 1325,
    2651, 1210, 2490, 948, 2921, 2898, 2726, 1206, 2413, 748, 1753, 3762,
    3412, 3370, 2646, 1198, 2413, 3434, 2900, 2857, 2707, 1323, 2647, 1334,
    2741, 1706, 3731,
];

/// The months of the Saka year as Unicode CLDR 48 writes them (`ca-indian`
/// of `en`, for every language, and of `hi`; the examples of ECMA-376
/// §17.16.5.13 have the same `Pausa` and `Agrahayana`).
const SAKA_ENGLISH: [&str; 12] = [
    "Chaitra",
    "Vaisakha",
    "Jyaistha",
    "Asadha",
    "Sravana",
    "Bhadra",
    "Asvina",
    "Kartika",
    "Agrahayana",
    "Pausa",
    "Magha",
    "Phalguna",
];

const SAKA_HINDI: [&str; 12] = [
    "चैत्र",
    "वैशाख",
    "ज्येष्ठ",
    "आषाढ़",
    "श्रावण",
    "भाद्रपद",
    "अश्विन",
    "कार्तिक",
    "अग्रहायण",
    "पौष",
    "माघ",
    "फाल्गुन",
];

/// The Julian day number of a proleptic-Gregorian day.
pub(crate) fn julian_day(year: i32, month: u32, day: u32) -> i64 {
    let a = i64::from(month < 3);
    let y = i64::from(year) + 4800 - a;
    let m = i64::from(month) + 12 * a - 3;
    i64::from(day) + (153 * m + 2).div_euclid(5) + 365 * y + y.div_euclid(4) - y.div_euclid(100)
        + y.div_euclid(400)
        - 32045
}

/// The month and day `left` days into a year with months of these lengths;
/// the last month takes what is over.
fn day_in(lengths: impl IntoIterator<Item = i64>, mut left: i64) -> (u32, u32) {
    let mut month = 1;
    let mut lengths = lengths.into_iter().peekable();
    while let Some(len) = lengths.next() {
        if left < len || lengths.peek().is_none() {
            break;
        }
        left -= len;
        month += 1;
    }
    (month, u32::try_from(left).unwrap_or(0) + 1)
}

/// Days from the epoch to 1 Muharram of `year`.
fn hijri_year_start(year: i64) -> i64 {
    354 * (year - 1) + (11 * year + 4).div_euclid(30)
}

fn hijri(jd: i64) -> Option<(i32, u32, u32)> {
    let days = jd - HIJRI_EPOCH;
    if days < 0 {
        return None;
    }
    let mut year = (30 * days).div_euclid(10_631) + 1;
    if hijri_year_start(year) > days {
        year -= 1;
    } else if hijri_year_start(year + 1) <= days {
        year += 1;
    }
    let (m, d) = day_in(
        [30, 29].into_iter().cycle().take(12),
        days - hijri_year_start(year),
    );
    Some((i32::try_from(year).ok()?, m, d))
}

fn umm_al_qura(jd: i64) -> Option<(i32, u32, u32)> {
    let (first, start) = UMM_AL_QURA_START;
    let mut left = jd - start;
    if left < 0 {
        return None;
    }
    for (year, months) in (first..).zip(UMM_AL_QURA) {
        let len = 348 + i64::from(months.count_ones());
        if left < len {
            let (m, d) = day_in((0..12).map(|m| 29 + i64::from(months >> m & 1)), left);
            return Some((year, m, d));
        }
        left -= len;
    }
    None
}

fn saka(jd: i64, year: i32) -> Option<(i32, u32, u32)> {
    let leap = |y| i64::from(crate::days_in_month(y, 2) == 29);
    let new_year = |y| julian_day(y, 3, 22) - leap(y);
    let started = if jd < new_year(year) { year - 1 } else { year };
    let lengths = once(30 + leap(started)).chain([31; 5]).chain([30; 6]);
    let (m, d) = day_in(lengths, jd - new_year(started));
    (started > 78).then_some((started - 78, m, d))
}

impl DateCalendar {
    /// The calendars a DATE field asks for by a switch.
    pub(crate) const BY_SWITCH: [(&str, DateCalendar); 3] = [
        ("h", DateCalendar::Hijri),
        ("u", DateCalendar::UmmAlQura),
        ("s", DateCalendar::Saka),
    ];

    /// The calendar an `ST_CalendarType` names, as far as it is one of these.
    pub fn from_token(token: &str) -> DateCalendar {
        match token {
            "hijri" => DateCalendar::Hijri,
            "umalqura" => DateCalendar::UmmAlQura,
            "saka" => DateCalendar::Saka,
            _ => DateCalendar::Gregorian,
        }
    }

    /// The name of `month` (1-based) of this calendar's year.
    pub(crate) fn month_name(
        self,
        month: u32,
        language: DateLanguage,
        form: MonthForm,
    ) -> Option<&'static str> {
        match self {
            DateCalendar::Gregorian => language.month_name(month, form),
            DateCalendar::Hijri | DateCalendar::UmmAlQura => language.hijri_month_name(month),
            DateCalendar::Saka if language.tag() == "hi" => nth(&SAKA_HINDI, month),
            DateCalendar::Saka => nth(&SAKA_ENGLISH, month),
        }
    }

    /// The Gregorian day `(year, month, day)` in this calendar; `None` before
    /// the calendar's first year.
    pub fn date(self, day: (i32, u32, u32)) -> Option<(i32, u32, u32)> {
        let (y, m, d) = day;
        let jd = julian_day(y, m, d);
        match self {
            DateCalendar::Gregorian => Some(day),
            DateCalendar::Hijri => hijri(jd),
            DateCalendar::UmmAlQura => umm_al_qura(jd).or_else(|| hijri(jd)),
            DateCalendar::Saka => saka(jd, y),
        }
    }
}

#[cfg(test)]
#[path = "date_calendar_tests.rs"]
mod tests;
