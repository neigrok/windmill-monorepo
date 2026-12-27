use std::error::Error;
use std::fmt;

// Why there is no such day. It never holds the text it was read from, which may be a person's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayError {
    Form,
    Absent,
    BeyondCalendar,
}

impl fmt::Display for DayError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason = match self {
            DayError::Form => "a day is written as 2026-01-31, and this text is not",
            DayError::Absent => "the calendar from 0001-01-01 to 9999-12-31 has no such day",
            DayError::BeyondCalendar => "the day lies outside 0001-01-01 to 9999-12-31",
        };

        formatter.write_str(reason)
    }
}

impl Error for DayError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneError {
    TablesUnread,
    Unknown,
}

impl fmt::Display for ZoneError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason = match self {
            ZoneError::TablesUnread => "no zone tables could be read where the host says they lie",
            ZoneError::Unknown => "the zone tables hold no zone of this name",
        };

        formatter.write_str(reason)
    }
}

impl Error for ZoneError {}
