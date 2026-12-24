//! Issue #127 — what a file says of itself beside its words: who made it and
//! when, who saved it last and when, how often it was saved
//! (`docProps/core.xml`, ECMA-376 Part 2 §11).

use serde::{Deserialize, Serialize};

use crate::date_calendar::julian_day;

/// A point in time as files write it: seconds since the start of 1970 in UTC.
/// A clock on the wall shows it so many minutes east of Greenwich.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Moment(i64);

/// Year, month and day; hour, minute and second.
pub type WallClock = ((i32, u32, u32), [u32; 3]);

const DAY: i64 = 86_400;
/// The Julian day number of 1 January 1970.
const EPOCH: i64 = 2_440_588;

impl Moment {
    /// What a clock `east` minutes ahead of UTC shows. `None`: no such day or
    /// time.
    pub fn of_clock((day, time): WallClock, east: i32) -> Option<Moment> {
        let ((year, month, d), [hour, minute, second]) = (day, time);
        let (h, m, s) = (Some(hour), Some(minute), Some(second));
        crate::validate_render_date(year, month, d, h, m, s).ok()?;
        let days = julian_day(year, month, d) - EPOCH;
        let seconds = i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second);
        Some(Moment(days * DAY + seconds - i64::from(east) * 60))
    }

    /// What a clock `east` minutes ahead of UTC shows at this moment.
    pub fn on_clock(self, east: i32) -> WallClock {
        let local = self.0 + i64::from(east) * 60;
        let rest = local.rem_euclid(DAY) as u32;
        let time = [rest / 3600, rest % 3600 / 60, rest % 60];
        (civil_day(local.div_euclid(DAY)), time)
    }

    /// `2026-12-24T20:07:00Z` or another form of W3CDTF with a whole day; a
    /// time without a zone is taken as UTC, a day without a time as its start.
    pub fn parse(text: &str) -> Option<Moment> {
        let text = text.trim();
        let (day, time) = text.split_once('T').unwrap_or((text, ""));
        let mut parts = day.splitn(3, '-').map(|p| p.parse::<u32>().ok());
        let mut next = || parts.next().flatten();
        let day = (i32::try_from(next()?).ok()?, next()?, next()?);
        let zone = time.find(['Z', '+', '-']).unwrap_or(time.len());
        let (time, zone) = time.split_at(zone);
        let two = |s: &str| s.get(..2).and_then(|s| s.parse::<u32>().ok());
        let mut clock = [0; 3];
        for (slot, part) in clock.iter_mut().zip(time.split(':')) {
            *slot = if part.is_empty() { 0 } else { two(part)? };
        }
        let east = match zone.split_once(':') {
            Some((hours, minutes)) => {
                let east = two(hours.get(1..)?)? as i32 * 60 + two(minutes)? as i32;
                if zone.starts_with('-') { -east } else { east }
            }
            None => 0,
        };
        Moment::of_clock((day, clock), east)
    }
}

/// `2026-12-24T20:07:00Z`.
impl std::fmt::Display for Moment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ((year, month, day), [hour, minute, second]) = self.on_clock(0);
        write!(
            f,
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
        )
    }
}

/// The day `days` after 1 January 1970 (Howard Hinnant's `civil_from_days`).
pub fn civil_day(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year as i32, month, day)
}

/// What the file of a document says of itself. What is not known is not said.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct FileRecord {
    /// Who made it, of a document made here: an opened file keeps its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created: Option<Moment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved: Option<Moment>,
    /// Who saved it last.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub printed: Option<Moment>,
    /// How often it was saved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_is_utc_in_a_file_and_the_users_time_on_a_page() {
        /* 24 December 2026, 1:30 AM in Riyadh is the evening before in UTC. */
        let riyadh = ((2026, 12, 24), [1, 30, 5]);
        let moment = Moment::of_clock(riyadh, 180).expect("a day");
        assert_eq!(moment.to_string(), "2026-12-23T22:30:05Z");
        assert_eq!(moment.on_clock(180), riyadh);
        assert_eq!(moment.on_clock(-300), ((2026, 12, 23), [17, 30, 5]));
        assert_eq!(Moment::of_clock(((2026, 2, 30), [0; 3]), 0), None);
        assert_eq!(Moment::of_clock(((2026, 2, 3), [24, 0, 0]), 0), None);
    }

    #[test]
    fn every_form_a_file_writes_a_time_in_is_read() {
        let read = |text| Moment::parse(text).map(|m| m.to_string());
        let noon = Some("2026-12-24T12:00:00Z".to_owned());
        assert_eq!(read("2026-12-24T12:00:00Z"), noon);
        assert_eq!(read(" 2026-12-24T12:00Z "), noon);
        assert_eq!(read("2026-12-24T12:00:00.123Z"), noon);
        assert_eq!(read("2026-12-24T15:00:00+03:00"), noon);
        assert_eq!(read("2026-12-24T07:00:00-05:00"), noon);
        assert_eq!(read("2026-12-24T12:00:00"), noon);
        assert_eq!(read("2026-12-24"), Some("2026-12-24T00:00:00Z".into()));
        assert_eq!(
            read("1601-01-01T00:00:00Z"),
            Some("1601-01-01T00:00:00Z".into())
        );
        for wrong in [
            "",
            "2026",
            "2026-13-01",
            "today",
            "2026-12-24Tnoon",
            "2026-12-24T12:xx",
        ] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn the_days_count_back_as_they_count_on() {
        for days in (-150_000..150_000).step_by(37) {
            let (year, month, day) = civil_day(days);
            assert_eq!(julian_day(year, month, day) - EPOCH, days);
        }
    }
}
