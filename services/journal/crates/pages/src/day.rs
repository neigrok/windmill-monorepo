use std::ops::Range;

use crate::errors::ValueError;

// The writer's own local day, one that exists in the Gregorian calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day {
    year: u16,
    month: u8,
    day: u8,
}

impl Day {
    pub fn new(text: &str) -> Result<Day, ValueError> {
        let bytes = text.as_bytes();
        let form_fits = bytes.len() == 10
            && bytes.iter().enumerate().all(|(at, byte)| match at {
                4 | 7 => *byte == b'-',
                0..=3 | 5..=6 | 8.. => byte.is_ascii_digit(),
            });
        if !form_fits {
            return Err(ValueError::DayForm {
                text: text.to_owned(),
            });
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
            return Err(ValueError::DayAbsent {
                text: text.to_owned(),
            });
        }

        Ok(Day { year, month, day })
    }

    pub fn text(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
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
        assert_eq!(
            Day::new("2026-1-01").unwrap_err().to_string(),
            "a day is written as 2026-01-31, and \"2026-1-01\" is not"
        );
        assert_eq!(
            Day::new("2026-01-1é").unwrap_err().to_string(),
            "a day is written as 2026-01-31, and \"2026-01-1é\" is not"
        );

        let absent = [
            "0000-01-01",
            "2026-00-10",
            "2026-13-01",
            "2026-04-31",
            "2026-04-00",
        ];
        for text in absent {
            assert_eq!(
                Day::new(text).unwrap_err().to_string(),
                format!("the calendar from 0001-01-01 to 9999-12-31 has no day {text}")
            );
        }
    }
}
