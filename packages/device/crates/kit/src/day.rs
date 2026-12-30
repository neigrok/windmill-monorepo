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

    pub fn plus_millis(self, millis: i64) -> EpochMillis {
        EpochMillis(self.0.saturating_add(millis))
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

    // Its week's. The calendar begins with one, so every day has it.
    pub fn monday(self) -> LocalDay {
        let since_monday = Span::new().days(i64::from(self.weekday()) - 1);

        LocalDay(self.0.saturating_sub(since_monday))
    }

    pub fn first_of_month(self) -> LocalDay {
        LocalDay(self.0.first_of_month())
    }

    pub fn last_of_month(self) -> LocalDay {
        LocalDay(self.0.last_of_month())
    }

    pub(crate) fn date(self) -> Date {
        self.0
    }

    fn within_calendar(found: Date) -> Option<LocalDay> {
        (found.year() >= 1).then_some(LocalDay(found))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_knows_its_monday_and_the_ends_of_its_month() {
        let ends = |day: &str| {
            let day = LocalDay::new(day).unwrap();
            [day.monday(), day.first_of_month(), day.last_of_month()].map(LocalDay::text)
        };

        assert_eq!(
            ends("2028-02-29"),
            ["2028-02-28", "2028-02-01", "2028-02-29"]
        );
        assert_eq!(
            ends("2027-02-28"),
            ["2027-02-22", "2027-02-01", "2027-02-28"]
        );
        assert_eq!(
            ends("0001-01-01"),
            ["0001-01-01", "0001-01-01", "0001-01-31"]
        );
    }
}
