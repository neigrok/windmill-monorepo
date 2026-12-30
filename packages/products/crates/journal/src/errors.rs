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

// A value the journal keeps by a rule of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Body,
    Mood,
    Energy,
    Source,
    Placeholder,
    PrivacyLine,
    FirstPage,
    Scales,
}

impl Field {
    pub fn name(self) -> &'static str {
        match self {
            Field::Body => "body",
            Field::Mood => "mood",
            Field::Energy => "energy",
            Field::Source => "source",
            Field::Placeholder => "placeholder",
            Field::PrivacyLine => "privacyLine",
            Field::FirstPage => "firstPage",
            Field::Scales => "scales",
        }
    }

    // The record it stands in, as the contract names it.
    pub fn record(self) -> &'static str {
        match self {
            Field::Body | Field::Mood | Field::Energy | Field::Source => "page",
            Field::Placeholder | Field::PrivacyLine | Field::FirstPage | Field::Scales => {
                "journalState"
            }
        }
    }
}

// What a refused value broke, with the bound that refused it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breach {
    Nul,
    TooLong { max: usize, measured: usize },
    Below { min: i64 },
    Above { max: i64 },
    NotOneOf,
}

// A value refused by its field's rule. It never holds the value, which may be a person's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Violation {
    field: Field,
    breach: Breach,
}

impl Violation {
    pub fn new(field: Field, breach: Breach) -> Violation {
        Violation { field, breach }
    }

    pub fn field(self) -> Field {
        self.field
    }

    pub fn breach(self) -> Breach {
        self.breach
    }
}

impl fmt::Display for Violation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{} ", self.field.record(), self.field.name())?;

        match self.breach {
            Breach::Nul => formatter.write_str("holds U+0000"),
            Breach::TooLong { max, measured } => {
                write!(formatter, "holds {measured} bytes, over {max}")
            }
            Breach::Below { min } => write!(formatter, "is below {min}"),
            Breach::Above { max } => write!(formatter, "is above {max}"),
            Breach::NotOneOf => formatter.write_str("is none of its choices"),
        }
    }
}

impl Error for Violation {}
