//! Issue #862 — the text a date content control shows for a day: its
//! `<w:dateFormat>` picture, in the language of `<w:lid>` and the calendar
//! of `<w:calendar>` ([`crate::date_calendar`]).
//!
//! It is written like the result of a DATE field. A control has no clock, so
//! a clock item writes midnight. `w:fullDate` is always Gregorian.

use crate::content_control::DateSpec;
use crate::{DateLanguage, FieldEnv, render_date_time_picture};

/// The text of the Gregorian `day` in a control described by `spec`; a
/// picture the engine cannot write (an East Asian era) gives the date in
/// figures. `None` for a day that is no day of its calendar.
pub fn control_date_text(spec: &DateSpec, day: (i32, u32, u32)) -> Option<String> {
    let (year, month, d) = day;
    if !crate::is_valid_date(year, month, d) {
        return None;
    }
    let env = FieldEnv {
        date: Some(day),
        clock: Some((0, 0)),
        second: Some(0),
        language: DateLanguage::for_tag(&spec.language),
        ..Default::default()
    };
    [spec.format.as_str(), "yyyy-MM-dd"]
        .iter()
        .find_map(|picture| render_date_time_picture(picture, spec.calendar, &env))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DateCalendar;

    fn spec(format: &str, language: &str, calendar: DateCalendar) -> DateSpec {
        DateSpec {
            full_date: None,
            format: format.into(),
            language: language.into(),
            calendar,
            ..DateSpec::default()
        }
    }

    #[test]
    fn a_day_is_written_in_the_controls_format_language_and_calendar() {
        let day = (2026, 12, 24);
        let text = |f: &str, l: &str, c| control_date_text(&spec(f, l, c), day).unwrap();
        use DateCalendar::*;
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
}
