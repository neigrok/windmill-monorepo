use std::ops::Range;

use crate::errors::DayError;

// The writer's own local day, one that exists in the Gregorian calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day {
    year: u16,
    month: u8,
    day: u8,
}

impl Day {
    pub const FIRST: Day = Day {
        year: 1,
        month: 1,
        day: 1,
    };
    pub const LAST: Day = Day {
        year: 9_999,
        month: 12,
        day: 31,
    };
    // The day that instants are counted from.
    pub const EPOCH: Day = Day {
        year: 1970,
        month: 1,
        day: 1,
    };

    pub fn new(text: &str) -> Result<Day, DayError> {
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
            bytes[digits].iter().fold(0_u16, |number, byte| number * 10 + u16::from(byte - b'0'))
        };
        let year = number(0..4);
        let month = number(5..7) as u8;
        let day = number(8..10) as u8;

        let is_leap_year =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let month_length = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if is_leap_year => 29,
            2 => 28,
            _ => 0,
        };
        if year == 0 || day == 0 || day > month_length {
            return Err(DayError::Absent);
        }

        Ok(Day { year, month, day })
    }

    pub fn text(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    // Whole days from the earlier day to this one, negative where it is the later.
    pub fn days_since(self, earlier: Day) -> i64 {
        self.number() - earlier.number()
    }

    pub fn month(self) -> Month {
        Month(u64::from(self.year) * Month::IN_A_YEAR + u64::from(self.month) - 1)
    }

    // Counted in years that begin in March, so that a leap day is a year's last and no month's length asks for the year.
    fn number(self) -> i64 {
        let year = i64::from(self.year) - i64::from(self.month <= 2);
        let month = (i64::from(self.month) + 9) % 12;
        let day_of_year = (153 * month + 2) / 5 + i64::from(self.day);

        year * 365 + year / 4 - year / 100 + year / 400 + day_of_year
    }
}

// A month of one year, counted from January of year 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Month(u64);

impl Month {
    pub const IN_A_YEAR: u64 = 12;

    pub fn new(number: u64) -> Month {
        Month(number)
    }

    pub fn number(self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_keeps_its_text_and_sorts_as_the_calendar_does() {
        let mut days: Vec<Day> = ["9999-12-31", "2026-10-01", "0001-01-01", "2026-09-30"]
            .into_iter()
            .map(|text| Day::new(text).unwrap())
            .collect();
        days.sort();

        let texts: Vec<String> = days.into_iter().map(Day::text).collect();
        assert_eq!(
            texts,
            ["0001-01-01", "2026-09-30", "2026-10-01", "9999-12-31"]
        );
    }

    #[test]
    fn every_month_has_the_calendar_s_days_and_no_more() {
        let month_lengths = |year: &str| -> Vec<usize> {
            (1..=12)
                .map(|month| {
                    let days = (0..=99).map(|day| Day::new(&format!("{year}-{month:02}-{day:02}")));
                    days.filter(Result::is_ok).count()
                })
                .collect()
        };

        assert_eq!(
            month_lengths("2026"),
            [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
        );
        assert_eq!(
            month_lengths("2028"),
            [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
        );
    }

    #[test]
    fn a_leap_day_exists_every_fourth_year_and_every_fourth_century() {
        assert!(Day::new("2024-02-29").is_ok());
        assert!(Day::new("2000-02-29").is_ok());

        assert!(Day::new("2026-02-29").is_err());
        assert!(Day::new("1900-02-29").is_err());
        assert!(Day::new("2000-02-30").is_err());
    }

    #[test]
    fn a_refused_day_says_whether_its_form_or_the_calendar_refused_it() {
        assert_eq!(Day::new("2026-1-01"), Err(DayError::Form));
        assert_eq!(Day::new("2026-01-1é"), Err(DayError::Form));
        assert_eq!(
            DayError::Form.to_string(),
            "a day is written as 2026-01-31, and this text is not"
        );

        let absent = [
            "0000-01-01",
            "2026-00-10",
            "2026-13-01",
            "2026-04-31",
            "2026-04-00",
        ];
        for text in absent {
            assert_eq!(Day::new(text), Err(DayError::Absent));
        }
        assert_eq!(
            DayError::Absent.to_string(),
            "the calendar from 0001-01-01 to 9999-12-31 has no such day"
        );
    }

    #[test]
    fn days_are_counted_across_leap_years_and_centuries() {
        let days_between = |earlier: &str, later: &str| {
            Day::new(later).unwrap().days_since(Day::new(earlier).unwrap())
        };

        assert_eq!(days_between("2026-10-01", "2026-10-01"), 0);
        assert_eq!(days_between("2024-02-28", "2024-03-01"), 2);
        assert_eq!(days_between("2100-02-28", "2100-03-01"), 1);
        assert_eq!(days_between("2000-02-28", "2000-03-01"), 2);
        assert_eq!(days_between("2026-12-31", "2027-01-01"), 1);
        assert_eq!(days_between("2026-10-08", "2026-10-01"), -7);
        assert_eq!(days_between("0001-01-01", "9999-12-31"), 3_652_058);
    }

    #[test]
    fn a_month_is_one_of_its_year() {
        let month = |day: &str| Day::new(day).unwrap().month();

        assert_eq!(month("2026-10-01"), month("2026-10-31"));
        assert!(month("2026-12-31") < month("2027-01-01"));
        assert_eq!(month("2026-01-31"), Month::new(2026 * 12));
    }
}
