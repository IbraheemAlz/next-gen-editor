//! Issue #862 — the text a date content control shows for a day: its
//! `<w:dateFormat>` picture, in the language of `<w:lid>` and the calendar
//! of `<w:calendar>`.
//!
//! The pictures are the DATE field's (`crate::fields::picture_item`); a
//! control has no clock, so a clock item writes midnight. `w:fullDate` is
//! always Gregorian; a Hijri control shows the same day in the Hijri
//! calendar.
//!
//! **Hijri** is the arithmetic (tabular) calendar: 30-year cycles with the
//! leap years 2, 5, 7, 10, 13, 16, 18, 21, 24, 26, 29, counted from
//! Thursday 15 July 622 (Julian). `w:val="umalqura"` is shown the same way;
//! the Saudi civil table can differ from it by a day.

use crate::DateLanguage;
use crate::content_control::{ControlCalendar, DateSpec};
use crate::fields::{PictureItem, picture_item, weekday_of};

/// Julian day number of 1 Muharram 1.
const HIJRI_EPOCH: i64 = 1_948_439;

const HIJRI_MONTHS_ENGLISH: [&str; 12] = [
    "Muharram",
    "Safar",
    "Rabi' I",
    "Rabi' II",
    "Jumada I",
    "Jumada II",
    "Rajab",
    "Sha'ban",
    "Ramadan",
    "Shawwal",
    "Dhu al-Qa'dah",
    "Dhu al-Hijjah",
];

const HIJRI_MONTHS_ARABIC: [&str; 12] = [
    "محرم",
    "صفر",
    "ربيع الأول",
    "ربيع الآخر",
    "جمادى الأولى",
    "جمادى الآخرة",
    "رجب",
    "شعبان",
    "رمضان",
    "شوال",
    "ذو القعدة",
    "ذو الحجة",
];

/// The Julian day number of a proleptic-Gregorian day.
fn julian_day(year: i32, month: u32, day: u32) -> i64 {
    let a = i64::from(month < 3);
    let y = i64::from(year) + 4800 - a;
    let m = i64::from(month) + 12 * a - 3;
    i64::from(day) + (153 * m + 2).div_euclid(5) + 365 * y + y.div_euclid(4) - y.div_euclid(100)
        + y.div_euclid(400)
        - 32045
}

/// Days from the epoch to 1 Muharram of `year`.
fn hijri_year_start(year: i64) -> i64 {
    354 * (year - 1) + (3 + 11 * year).div_euclid(30)
}

/// A Gregorian day in the Hijri calendar, `(year, month, day)`; `None`
/// before its first day.
pub fn hijri_from_gregorian(year: i32, month: u32, day: u32) -> Option<(i32, u32, u32)> {
    let days = julian_day(year, month, day) - HIJRI_EPOCH;
    if days < 0 {
        return None;
    }
    let mut y = (30 * days + 10_646).div_euclid(10_631);
    while hijri_year_start(y) > days {
        y -= 1;
    }
    while hijri_year_start(y + 1) <= days {
        y += 1;
    }
    let mut rest = days - hijri_year_start(y);
    let mut m = 1;
    loop {
        /* 30, 29, 30, … days; the last month takes the leap day. */
        let len = if m % 2 == 1 { 30 } else { 29 };
        if m == 12 || rest < len {
            break;
        }
        rest -= len;
        m += 1;
    }
    Some((i32::try_from(y).ok()?, m, u32::try_from(rest).ok()? + 1))
}

/// The text of the Gregorian `day` in a control described by `spec`.
/// `None` for a day that is no day of its calendar.
pub fn control_date_text(spec: &DateSpec, day: (i32, u32, u32)) -> Option<String> {
    let (gy, gm, gd) = day;
    if !crate::is_valid_date(gy, gm, gd) {
        return None;
    }
    let language = DateLanguage::for_tag(&spec.language);
    let hijri = spec.calendar == ControlCalendar::Hijri;
    let (y, m, d) = if hijri {
        hijri_from_gregorian(gy, gm, gd)?
    } else {
        day
    };
    let month_name = |short: bool| -> Option<&'static str> {
        if !hijri {
            return language.month_name(m, short);
        }
        let names = match language {
            DateLanguage::Arabic(_) => &HIJRI_MONTHS_ARABIC,
            DateLanguage::English => &HIJRI_MONTHS_ENGLISH,
        };
        names.get(m as usize - 1).copied()
    };
    let pad = |v: u32, width: u8| {
        if width >= 2 {
            format!("{v:02}")
        } else {
            v.to_string()
        }
    };
    let mut out = String::new();
    let mut rest = spec.format.as_str();
    while let Some(ch) = rest.chars().next() {
        if ch == '\'' {
            let body = &rest[1..];
            let close = body.find('\'').unwrap_or(body.len());
            out.push_str(&body[..close]);
            rest = body.get(close + 1..).unwrap_or("");
            continue;
        }
        let Some((item, len)) = picture_item(rest) else {
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
            continue;
        };
        rest = &rest[len..];
        match item {
            PictureItem::Day(n) if n <= 2 => out.push_str(&pad(d, n)),
            PictureItem::Day(n) => {
                out.push_str(language.weekday_name(weekday_of(gy, gm, gd)?, n == 3)?);
            }
            PictureItem::Month(n) if n <= 2 => out.push_str(&pad(m, n)),
            PictureItem::Month(n) => out.push_str(month_name(n == 3)?),
            PictureItem::Year(4) => out.push_str(&format!("{y:04}")),
            PictureItem::Year(_) => out.push_str(&format!("{:02}", y.rem_euclid(100))),
            PictureItem::Hour24(n) => out.push_str(&pad(0, n)),
            PictureItem::Hour12(_) => out.push_str("12"),
            PictureItem::Minute(n) | PictureItem::Second(n) => out.push_str(&pad(0, n)),
            PictureItem::AmPm(upper) => out.push_str(language.meridiem(false, upper)),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(format: &str, language: &str, calendar: ControlCalendar) -> DateSpec {
        DateSpec {
            full_date: None,
            format: format.into(),
            language: language.into(),
            calendar,
        }
    }

    #[test]
    fn a_day_is_written_in_the_controls_format_language_and_calendar() {
        let day = (2026, 12, 24);
        let text = |f: &str, l: &str, c| control_date_text(&spec(f, l, c), day).unwrap();
        use ControlCalendar::*;
        assert_eq!(
            text("dddd, d MMMM yyyy", "en-US", Gregorian),
            "Thursday, 24 December 2026"
        );
        assert_eq!(text("M/d/yyyy", "", Gregorian), "12/24/2026");
        assert_eq!(text("dd-MMM-yy", "en-GB", Gregorian), "24-Dec-26");
        assert_eq!(text("d MMMM yyyy", "ar-SA", Gregorian), "24 ديسمبر 2026");
        assert_eq!(text("dd/MM/yyyy", "ar-SA", Hijri), "15/07/1448");
        assert_eq!(text("d MMMM yyyy", "ar-SA", Hijri), "15 رجب 1448");
        assert_eq!(text("dddd d MMMM", "en-US", Hijri), "Thursday 15 Rajab");
        assert_eq!(text("d 'of' M", "en-US", Gregorian), "24 of 12");
        assert_eq!(
            text("d/M HH:mm h AM/PM", "", Gregorian),
            "24/12 00:00 12 AM"
        );
        assert_eq!(
            control_date_text(&spec("d", "", Gregorian), (2026, 2, 30)),
            None
        );
    }

    #[test]
    fn the_hijri_calendar_agrees_with_known_days() {
        /* The first day, a cycle later, and days Windows' calendar gives. */
        assert_eq!(hijri_from_gregorian(622, 7, 18), Some((1, 1, 1)));
        assert_eq!(hijri_from_gregorian(622, 7, 17), None);
        assert_eq!(hijri_from_gregorian(2000, 1, 1), Some((1420, 9, 25)));
        assert_eq!(hijri_from_gregorian(2026, 12, 24), Some((1448, 7, 15)));
        /* Consecutive days never skip or repeat. */
        let mut last = hijri_from_gregorian(2020, 1, 1).unwrap();
        for i in 1..4000i64 {
            let jd = julian_day(2020, 1, 1) + i;
            /* Walk the Gregorian calendar by its own day number. */
            let (mut y, mut m, mut d) = (2020, 1u32, 1u32);
            let mut left = jd - julian_day(2020, 1, 1);
            while left > 0 {
                let len = i64::from(crate::days_in_month(y, m)) - i64::from(d) + 1;
                if left < len {
                    d += left as u32;
                    break;
                }
                left -= len;
                d = 1;
                m += 1;
                if m > 12 {
                    m = 1;
                    y += 1;
                }
            }
            let now = hijri_from_gregorian(y, m, d).unwrap();
            let next_day = now == (last.0, last.1, last.2 + 1);
            let next_month = now.2 == 1
                && last.2 >= 29
                && (now.1 == last.1 + 1 || (now.0 == last.0 + 1 && now.1 == 1));
            assert!(next_day || next_month, "{last:?} -> {now:?}");
            last = now;
        }
    }
}
