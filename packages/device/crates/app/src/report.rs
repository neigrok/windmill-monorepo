use std::panic::Location;

// The name a call goes by in a report: its product's, then its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallName(&'static str);

impl CallName {
    pub fn new(name: &'static str) -> CallName {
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

// All that is told of a call that failed. A panic's own words are left out, since they may quote a person's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    call: CallName,
    place: Option<PanicPlace>,
}

impl Report {
    pub fn new(call: CallName, place: Option<PanicPlace>) -> Report {
        Report { call, place }
    }

    pub fn call(&self) -> CallName {
        self.call
    }

    pub fn place(&self) -> Option<&PanicPlace> {
        self.place.as_ref()
    }
}
