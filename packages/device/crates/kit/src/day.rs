use std::ops::Range;

use jiff::Span;
use jiff::civil::{Date, date};

use crate::errors::DayError;

// An instant as a phone's clock tells it, before 1970 as well as after.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EpochMillis(i64);

impl EpochMillis {
    pub fn new(millis: i64) -> EpochMillis {
        EpochMillis(millis)
    }

    pub fn millis(self) -> i64 {
        self.0
    }
}

// A day of the Gregorian calendar as the person's own clock shows it, in the years 1 to 9999.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalDay(Date);

impl LocalDay {
    const MILLIS: i64 = 86_400_000;
    const EPOCH: Date = date(1970, 1, 1);

    pub fn new(text: &str) -> Result<LocalDay, DayError> {
        let bytes = text.as_bytes();
        let form_fits = bytes.len() == 10
            && bytes.iter().enumerate().all(|(at, byte)| match at {
                4 | 7 => *byte == b'-',
                0..=3 | 5..=6 | 8.. => byte.is_ascii_digit(),
            });
        if !form_fits {
            return Err(DayError::Form);
        }

        let number = |digits: Range<usize>| {
            let written = bytes.get(digits).unwrap_or_default();
            written.iter().fold(0_i16, |number, byte| number * 10 + i16::from(byte - b'0'))
        };
        let found = Date::new(number(0..4), number(5..7) as i8, number(8..10) as i8)
            .map_err(|_| DayError::Absent)?;

        LocalDay::within_calendar(found).ok_or(DayError::Absent)
    }

    // The day a clock shows that runs so many seconds ahead of UTC.
    pub fn shown(at: EpochMillis, offset_seconds: i32) -> Result<LocalDay, DayError> {
        let shown_millis = at
            .millis()
            .checked_add(i64::from(offset_seconds) * 1_000)
            .ok_or(DayError::BeyondCalendar)?;

        LocalDay(LocalDay::EPOCH).plus_days(shown_millis.div_euclid(LocalDay::MILLIS))
    }

    pub fn text(self) -> String {
        format!(
            "{:04}-{:02}-{:02}",
            self.0.year(),
            self.0.month(),
            self.0.day()
        )
    }

    pub fn plus_days(self, days: i64) -> Result<LocalDay, DayError> {
        let span = Span::new().try_days(days).map_err(|_| DayError::BeyondCalendar)?;
        let reached = self.0.checked_add(span).map_err(|_| DayError::BeyondCalendar)?;

        LocalDay::within_calendar(reached).ok_or(DayError::BeyondCalendar)
    }

    // Whole days from this day to the other, negative where the other is the earlier.
    pub fn days_until(self, other: LocalDay) -> i64 {
        self.0.duration_until(other.0).as_hours() / 24
    }

    // Monday is 1 and Sunday 7.
    pub fn weekday(self) -> u8 {
        self.0.weekday().to_monday_one_offset().unsigned_abs()
    }

    fn within_calendar(found: Date) -> Option<LocalDay> {
        (found.year() >= 1).then_some(LocalDay(found))
    }
}
