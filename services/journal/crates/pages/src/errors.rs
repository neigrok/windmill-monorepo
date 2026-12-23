use std::error::Error;
use std::fmt;

// Why a text names no day. It never holds the text, which may be a person's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayError {
    Form,
    Absent,
}

impl fmt::Display for DayError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DayError::Form => {
                formatter.write_str("a day is written as 2026-01-31, and this text is not")
            }
            DayError::Absent => {
                formatter.write_str("the calendar from 0001-01-01 to 9999-12-31 has no such day")
            }
        }
    }
}

impl Error for DayError {}
