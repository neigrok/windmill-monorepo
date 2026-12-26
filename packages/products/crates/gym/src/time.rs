use std::time::Duration;

use crate::errors::{QueryError, Refusal, ValueError};

// An instant the lifter's wall clock reads, as the wire carries it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EpochMillis(u64);

impl EpochMillis {
    pub const EPOCH: EpochMillis = EpochMillis(0);
    // 9999-12-31T23:59:59Z, the last instant a store's timestamp and a wire's date both hold.
    pub const MAX: EpochMillis = EpochMillis(253_402_300_799_000);

    // How far ahead of the server's clock an agent's may run.
    pub const SLACK: Duration = Duration::from_secs(5 * 60);

    pub fn new(millis: u64) -> EpochMillis {
        EpochMillis(millis)
    }

    // An instant a door is given: a real one, which the epoch itself never is.
    pub fn entered(millis: i64) -> Result<EpochMillis, ValueError> {
        match u64::try_from(millis) {
            Ok(entered) if (1..=EpochMillis::MAX.0).contains(&entered) => Ok(EpochMillis(entered)),
            Ok(_) | Err(_) => Err(ValueError::Instant),
        }
    }

    pub fn refuse_ahead(self, now: EpochMillis) -> Result<(), Refusal> {
        if self > now.after(EpochMillis::SLACK) {
            return Err(Refusal::ClockAhead { at: self, now });
        }

        Ok(())
    }

    pub fn millis(self) -> u64 {
        self.0
    }

    pub fn after(self, span: Duration) -> EpochMillis {
        let span_millis = u64::try_from(span.as_millis()).unwrap_or(u64::MAX);
        EpochMillis(self.0.saturating_add(span_millis))
    }

    pub fn before(self, span: Duration) -> EpochMillis {
        let span_millis = u64::try_from(span.as_millis()).unwrap_or(u64::MAX);
        EpochMillis(self.0.saturating_sub(span_millis))
    }

    // Nothing for an instant ahead of this one: a device's clock may date a set before its workout began.
    pub fn since(self, earlier: EpochMillis) -> Duration {
        Duration::from_millis(self.0.saturating_sub(earlier.0))
    }
}

// The instants from one on and before another: what a reader narrows the log to, and what a link opens of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Period {
    from: EpochMillis,
    until: EpochMillis,
}

impl Period {
    pub const WHOLE: Period = Period {
        from: EpochMillis::EPOCH,
        until: EpochMillis::MAX,
    };

    pub fn new(from: EpochMillis, until: EpochMillis) -> Result<Period, QueryError> {
        if from >= until {
            return Err(QueryError::RangeEmpty { from, until });
        }
        if until > EpochMillis::MAX {
            return Err(QueryError::InstantPastEnd { at: until });
        }

        Ok(Period { from, until })
    }

    pub fn from(self) -> EpochMillis {
        self.from
    }

    pub fn until(self) -> EpochMillis {
        self.until
    }

    pub fn holds(self, at: EpochMillis) -> bool {
        self.from <= at && at < self.until
    }

    // The instants both hold, if there is one.
    pub fn common(self, other: Period) -> Option<Period> {
        let from = self.from.max(other.from);
        let until = self.until.min(other.until);

        (from < until).then_some(Period { from, until })
    }
}

// A calendar day as a weigh-in is keyed by it: four, two and two digits, in the calendar or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day {
    year: u16,
    month: u8,
    day: u8,
}

impl Day {
    const DAYS_PER_ERA: u64 = 146_097;
    const MILLIS: u64 = 86_400_000;

    pub fn new(text: &str) -> Result<Day, ValueError> {
        let bytes = text.as_bytes();
        let shape_fits = bytes.len() == 10
            && bytes.iter().enumerate().all(|(at, byte)| match at {
                4 | 7 => *byte == b'-',
                0..=3 | 5..=6 | 8.. => byte.is_ascii_digit(),
            });
        if !shape_fits {
            return Err(ValueError::Day);
        }

        let digits = |range: std::ops::Range<usize>| {
            bytes[range].iter().fold(0_u16, |number, byte| number * 10 + u16::from(byte - b'0'))
        };
        Ok(Day {
            year: digits(0..4),
            month: digits(5..7) as u8,
            day: digits(8..10) as u8,
        })
    }

    // A day a door is given: one the calendar has, as a weigh-in's own key need not be.
    pub fn entered(text: &str) -> Result<Day, ValueError> {
        let entered = Day::new(text)?;

        let is_leap_year = entered.year.is_multiple_of(4)
            && (!entered.year.is_multiple_of(100) || entered.year.is_multiple_of(400));
        let month_length = match entered.month {
            2 if is_leap_year => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            0 | 13.. => 0,
        };
        match (1..=month_length).contains(&entered.day) {
            true => Ok(entered),
            false => Err(ValueError::Day),
        }
    }

    // The day an instant falls in under UTC, by Howard Hinnant's civil-from-days.
    pub fn utc(at: EpochMillis) -> Day {
        let shifted = at.millis() / Day::MILLIS + 719_468;
        let era = shifted / Day::DAYS_PER_ERA;
        let day_of_era = shifted % Day::DAYS_PER_ERA;
        let year_of_era =
            (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted_month = (5 * day_of_year + 2) / 153;

        let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
        let month = if shifted_month < 10 {
            shifted_month + 3
        } else {
            shifted_month - 9
        };
        let year = year_of_era + era * 400 + u64::from(month <= 2);
        Day {
            year: year as u16,
            month: month as u8,
            day: day as u8,
        }
    }

    // The day the clock of a zone shows at an instant.
    pub fn local(at: EpochMillis, zone: &dyn Zone) -> Day {
        let offset = Duration::from_secs(u64::from(zone.offset_seconds(at).unsigned_abs()));
        let shown = match zone.offset_seconds(at) >= 0 {
            true => at.after(offset),
            false => at.before(offset),
        };

        Day::utc(shown)
    }

    pub fn text(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    pub fn month(self) -> Month {
        Month::new(self.year, self.month)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Month {
    year: u16,
    month: u8,
}

impl Month {
    fn new(year: u16, month: u8) -> Month {
        Month { year, month }
    }

    pub fn text(self) -> String {
        format!("{:04}-{:02}", self.year, self.month)
    }
}

// A training week, from its Monday 00:00 UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Week(EpochMillis);

impl Week {
    const LENGTH: Duration = Duration::from_secs(7 * 24 * 60 * 60);
    // The epoch was a Thursday, three days after its week's Monday.
    const MONDAY_TO_EPOCH: Duration = Duration::from_secs(3 * 24 * 60 * 60);

    // The week of 1970's first days began before the epoch, so it reads as the first instant after it.
    pub fn holding(at: EpochMillis) -> Week {
        let length = Week::LENGTH.as_millis() as u64;
        let since_monday = at.after(Week::MONDAY_TO_EPOCH).millis() % length;
        let monday = at.millis().saturating_sub(since_monday);

        Week(EpochMillis::new(monday.max(1)))
    }

    pub fn next(self) -> Week {
        Week::holding(self.0.after(Week::LENGTH))
    }

    pub fn start(self) -> EpochMillis {
        self.0
    }
}

// Where the lifter's calendar stands from UTC at an instant; the zones themselves are outside the domain.
pub trait Zone {
    fn offset_seconds(&self, at: EpochMillis) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_utc_day_is_the_calendar_s_across_leap_years_and_month_ends() {
        let days: Vec<String> = [0, 951_782_400_000, 951_868_800_000, 1_798_761_599_999]
            .into_iter()
            .map(|millis| Day::utc(EpochMillis::new(millis)).text())
            .collect();

        assert_eq!(
            days,
            ["1970-01-01", "2000-02-29", "2000-03-01", "2026-12-31"]
        );
    }

    #[test]
    fn a_day_sorts_as_its_text_and_one_a_door_is_given_is_the_calendars() {
        let day = Day::new("2026-12-31").unwrap();

        assert_eq!(day, Day::utc(EpochMillis::new(1_798_675_200_000)));
        assert_eq!(day.month().text(), "2026-12");
        assert!(Day::new("2027-01-01").unwrap() > day);
        assert_eq!(
            Day::new("2026-1-31").unwrap_err().to_string(),
            "a day is one of the calendar's, written as 2026-01-31, and this one is not"
        );

        let sent = [
            "2026-02-28",
            "2026-02-29",
            "2000-02-29",
            "2100-02-29",
            "2026-04-31",
            "2026-12-31",
            "2026-13-01",
            "2026-00-10",
            "2026-01-00",
        ];
        assert_eq!(
            sent.map(|text| Day::entered(text).is_ok()),
            [true, false, true, false, false, true, false, false, false]
        );
    }

    #[test]
    fn a_week_starts_on_its_monday_and_the_first_one_at_the_first_instant() {
        let monday = EpochMillis::new(1_800_230_400_000);
        let sunday_night = EpochMillis::new(1_800_835_199_999);

        assert_eq!(Week::holding(monday).start(), monday);
        assert_eq!(Week::holding(sunday_night).start(), monday);
        assert_eq!(
            Week::holding(monday).next().start(),
            EpochMillis::new(1_800_835_200_000)
        );

        assert_eq!(
            Week::holding(EpochMillis::EPOCH).start(),
            EpochMillis::new(1)
        );
        assert_eq!(
            Week::holding(EpochMillis::EPOCH).next().start(),
            EpochMillis::new(345_600_000)
        );
    }
}
