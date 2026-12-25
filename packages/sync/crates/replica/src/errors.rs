use std::error::Error;
use std::fmt;

use sync_core::errors::{JsonError, RecordError};

use crate::store::key::Table;

// A key whose part does not name what its table keeps there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyError {
    table: Table,
    part: usize,
    names: &'static str,
}

impl KeyError {
    pub fn new(table: Table, part: usize, names: &'static str) -> Self {
        Self { table, part, names }
    }
}

impl fmt::Display for KeyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { table, part, names } = self;
        write!(
            formatter,
            "part {part} of a {} key is not {names}",
            table.name()
        )
    }
}

impl Error for KeyError {}

// Why a stored body is not what its type reads.
#[derive(Clone, Debug, PartialEq)]
pub enum BodyFault {
    Json(JsonError),
    Key(KeyError),
    NotAnObject {
        place: &'static str,
    },
    UnknownMember {
        place: &'static str,
    },
    Missing {
        member: &'static str,
    },
    NotA {
        member: &'static str,
        expected: &'static str,
    },
    Record(RecordError),
    HalfAlone {
        half: &'static str,
    },
    // A record whose `version` is not the one this build reads.
    Version {
        read: u64,
    },
}

// A stored body that does not decode: its table, whose holder says what follows, and why. It carries nothing of the body.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyError {
    table: Table,
    fault: BodyFault,
}

impl BodyError {
    pub fn new(table: Table, fault: BodyFault) -> Self {
        Self { table, fault }
    }

    pub fn record(table: Table, error: RecordError) -> Self {
        Self::new(table, BodyFault::Record(error))
    }

    // The fault of a body that was never read, its key being one its table does not write.
    pub fn key_fault(&self) -> Option<&KeyError> {
        match &self.fault {
            BodyFault::Key(error) => Some(error),
            BodyFault::Json(_)
            | BodyFault::NotAnObject { .. }
            | BodyFault::UnknownMember { .. }
            | BodyFault::Missing { .. }
            | BodyFault::NotA { .. }
            | BodyFault::Record(_)
            | BodyFault::HalfAlone { .. }
            | BodyFault::Version { .. } => None,
        }
    }

    // A union whose `kind` names none of the variants its type has.
    pub fn kind(table: Table, expected: &'static str) -> Self {
        let member = "kind";
        Self::new(table, BodyFault::NotA { member, expected })
    }

    pub fn table(&self) -> Table {
        self.table
    }

    pub fn fault(&self) -> &BodyFault {
        &self.fault
    }
}

impl fmt::Display for BodyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let table = self.table.name();
        match &self.fault {
            BodyFault::Json(error) => write!(formatter, "a {table} body is not JSON: {error}"),
            BodyFault::Key(error) => write!(formatter, "a {table} body's key: {error}"),
            BodyFault::NotAnObject { place } => {
                write!(formatter, "a {table} body's {place} is not an object")
            }
            BodyFault::UnknownMember { place } => {
                write!(
                    formatter,
                    "a {table} body's {place} holds a member its type does not read"
                )
            }
            BodyFault::Missing { member } => write!(formatter, "a {table} body lacks `{member}`"),
            BodyFault::NotA { member, expected } => {
                write!(formatter, "`{member}` of a {table} body is not {expected}")
            }
            BodyFault::Record(error) => {
                write!(
                    formatter,
                    "a {table} body holds a record refused at `{}`",
                    error.place()
                )
            }
            BodyFault::HalfAlone { half } => {
                write!(
                    formatter,
                    "a {table} body is an entry's {half} without its other half"
                )
            }
            BodyFault::Version { read } => {
                write!(
                    formatter,
                    "a {table} body is not of version {read}, the one this build reads"
                )
            }
        }
    }
}

impl Error for BodyError {}

impl From<KeyError> for BodyError {
    fn from(error: KeyError) -> Self {
        Self::new(error.table, BodyFault::Key(error))
    }
}

// Why a canonical device is not one a replica's store can hold.
#[derive(Clone, Debug, PartialEq)]
pub enum DeviceError {
    Shape {
        place: Box<str>,
        expected: &'static str,
    },
    // The law names the active replica by its state: the bound one, or else the anon one.
    Active {
        named: Box<str>,
        by_state: Option<Box<str>>,
    },
    // A device is reachable only when each digest it states is the sum over the rows it holds.
    Digest {
        scope: Box<str>,
        stated: Box<str>,
        summed: Box<str>,
    },
    // A cursor's record names its scope's row sets: rows beside none, or staged beside one its type does not read, belong to nothing.
    RowsWithoutCursor {
        scope: Box<str>,
    },
}

impl DeviceError {
    pub fn shape(place: &str, expected: &'static str) -> Self {
        Self::Shape {
            place: place.into(),
            expected,
        }
    }
}

impl fmt::Display for DeviceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Shape { place, expected } => write!(formatter, "{place} is not {expected}"),
            Self::Active { named, by_state } => write!(
                formatter,
                "the device names {named} active, and by its replicas' states it is {by_state:?}"
            ),
            Self::Digest {
                scope,
                stated,
                summed,
            } => write!(
                formatter,
                "the digest of {scope} is stated as {stated}, and its rows sum to {summed}"
            ),
            Self::RowsWithoutCursor { scope } => {
                write!(formatter, "{scope} holds rows that no cursor record names")
            }
        }
    }
}

impl Error for DeviceError {}

// Why a request is turned away with nothing written: expected, and answered to its caller as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    // A device is seeded into a store that holds nothing, and this table answered a record.
    StoreNotEmpty { table: Table },
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StoreNotEmpty { table } => write!(
                formatter,
                "a device is seeded into a store that holds nothing, and this one holds a {} record",
                table.name()
            ),
        }
    }
}

impl Error for Refusal {}

// Why an evaluation ended before it decided: its level asked for what the slice lacks, or its request is turned away.
#[derive(Debug)]
pub(crate) enum Stopped {
    Lacking,
    Refused(Refusal),
}
