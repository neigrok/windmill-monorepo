use std::panic::Location;

use device_kit::errors::{DayError, StoreError, ZoneError};

// The name a call goes by in a report: its product's, then its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallName(&'static str);

impl CallName {
    pub const fn new(name: &'static str) -> CallName {
        CallName(name)
    }

    pub fn as_str(self) -> &'static str {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanicPlace {
    file: String,
    line: u32,
}

impl PanicPlace {
    pub fn file(&self) -> &str {
        &self.file
    }

    pub fn line(&self) -> u32 {
        self.line
    }
}

impl From<&Location<'_>> for PanicPlace {
    fn from(location: &Location<'_>) -> Self {
        PanicPlace {
            file: location.file().to_owned(),
            line: location.line(),
        }
    }
}

// Why a call failed. A panic's own words are left out, since they may quote a person's, and a failure goes by a word of ours, with SQLite's code where it gave one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cause {
    // It is absent where the panic named no place.
    Panic(Option<PanicPlace>),
    Failure {
        word: &'static str,
        code: Option<i32>,
    },
}

impl Cause {
    pub const fn word(word: &'static str) -> Cause {
        Cause::Failure { word, code: None }
    }
}

impl From<&StoreError> for Cause {
    fn from(error: &StoreError) -> Self {
        let (word, code) = error.told();
        Cause::Failure { word, code }
    }
}

impl From<ZoneError> for Cause {
    fn from(error: ZoneError) -> Self {
        let word = match error {
            ZoneError::TablesUnread => "zone.tables",
            ZoneError::Unknown => "zone.unknown",
        };
        Cause::Failure { word, code: None }
    }
}

impl From<DayError> for Cause {
    fn from(error: DayError) -> Self {
        let word = match error {
            DayError::Form => "day.form",
            DayError::Absent => "day.absent",
            DayError::BeyondCalendar => "day.beyond_calendar",
        };
        Cause::Failure { word, code: None }
    }
}

// All that is told of a call that failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    call: CallName,
    cause: Cause,
}

impl Report {
    pub fn new(call: CallName, cause: Cause) -> Report {
        Report { call, cause }
    }

    pub fn call(&self) -> CallName {
        self.call
    }

    pub fn cause(&self) -> &Cause {
        &self.cause
    }
}
