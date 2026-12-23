use crate::day::Month;

// An instant the server's wall clock reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EpochMillis(u64);

impl EpochMillis {
    pub const DAY_MILLIS: u64 = 24 * 60 * 60 * 1_000;

    pub const fn new(millis: u64) -> EpochMillis {
        EpochMillis(millis)
    }

    pub fn millis(self) -> u64 {
        self.0
    }

    pub fn plus_millis(self, millis: u64) -> EpochMillis {
        EpochMillis(self.0.saturating_add(millis))
    }

    // The calendar month this instant falls in, in UTC.
    pub fn month(self) -> Month {
        const DAYS_BEFORE_1970: u64 = 719_468;
        const DAYS_IN_FOUR_CENTURIES: u64 = 146_097;

        // Counted as `Day` counts, in years that begin in March.
        let days = self.0 / EpochMillis::DAY_MILLIS + DAYS_BEFORE_1970;
        let day = days % DAYS_IN_FOUR_CENTURIES;
        let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
        let day_of_year = day - (year * 365 + year / 4 - year / 100);
        let month = (5 * day_of_year + 2) / 153;
        let years = days / DAYS_IN_FOUR_CENTURIES * 400 + year;

        Month::new(years * Month::IN_A_YEAR + month + 2)
    }
}

#[cfg(test)]
mod tests {
    use crate::day::Day;

    use super::*;

    #[test]
    fn an_instant_falls_in_the_utc_month_of_its_day() {
        let first_day = Day::new("1970-01-01").unwrap();
        let days = [
            "1970-01-01",
            "1999-12-31",
            "2000-02-29",
            "2000-03-01",
            "2026-02-28",
            "2026-03-01",
            "2026-12-31",
            "2027-01-01",
            "2100-02-28",
            "2100-03-01",
            "2400-02-29",
            "9999-12-31",
        ];

        for text in days {
            let day = Day::new(text).unwrap();
            let days = u64::try_from(day.days_since(first_day)).unwrap();
            let midnight = EpochMillis::new(days * EpochMillis::DAY_MILLIS);
            let last_moment = midnight.plus_millis(EpochMillis::DAY_MILLIS - 1);

            assert_eq!(midnight.month(), day.month(), "{text}");
            assert_eq!(last_moment.month(), day.month(), "{text}");
        }

        let may_begins = EpochMillis::new(1_777_593_600_000);
        assert_eq!(may_begins.month(), Day::new("2026-05-01").unwrap().month());
        assert_eq!(
            EpochMillis::new(1_777_593_599_999).month(),
            Day::new("2026-04-30").unwrap().month()
        );
    }
}
