use std::error::Error;
use std::fmt;

// Why a text names no day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DayError {
    Form { text: String },
    Absent { text: String },
}

impl fmt::Display for DayError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DayError::Form { text } => {
                write!(
                    formatter,
                    "a day is written as 2026-01-31, and {text:?} is not"
                )
            }
            DayError::Absent { text } => {
                write!(
                    formatter,
                    "the calendar from 0001-01-01 to 9999-12-31 has no day {text}"
                )
            }
        }
    }
}

impl Error for DayError {}
