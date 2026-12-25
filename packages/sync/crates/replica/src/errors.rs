use std::error::Error;
use std::fmt;

use sync_core::errors::{JsonError, RecordError, RegistryError};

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

// Bytes that are not a key: where they stop being one. No host builds a key, so these are not bytes this library wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyBytesError {
    at: usize,
}

impl KeyBytesError {
    pub fn new(at: usize) -> Self {
        Self { at }
    }
}

impl fmt::Display for KeyBytesError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "the bytes are no key from byte {}", self.at)
    }
}

impl Error for KeyBytesError {}

// Why a stored body is not what its type reads.
#[derive(Clone, Debug, PartialEq)]
pub enum BodyFault {
    Json(JsonError),
    // JSON that is not the canonical text of itself: no entity wrote these bytes.
    NotCanonical {
        at: usize,
    },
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
            | BodyFault::NotCanonical { .. }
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
            BodyFault::NotCanonical { at } => write!(
                formatter,
                "a {table} body is not the canonical text of its JSON from byte {at}"
            ),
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

impl Refusal {
    // The code a refusal leaves the library with, which the door writes and a host logs.
    pub fn code(&self) -> &'static str {
        match self {
            Self::StoreNotEmpty { .. } => "store-not-empty",
        }
    }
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

// What a store handed back for a selection that the selection could not have found: the first such record, by its place among them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnswerError {
    position: usize,
}

impl AnswerError {
    pub fn new(position: usize) -> Self {
        Self { position }
    }

    pub fn position(&self) -> usize {
        self.position
    }
}

impl fmt::Display for AnswerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "record {} of an answer is not one its selection finds: a key it does not hold, a key a second time, or one past its limit",
            self.position
        )
    }
}

impl Error for AnswerError {}

// Why the bytes given for a registry open no door.
#[derive(Clone, Debug, PartialEq)]
pub enum RegistryBytesError {
    NotJson(JsonError),
    Refused(RegistryError),
}

impl fmt::Display for RegistryBytesError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson(error) => write!(formatter, "the registry is not JSON: {error}"),
            Self::Refused(error) => write!(formatter, "the registry is refused: {error}"),
        }
    }
}

impl Error for RegistryBytesError {}

// Why a frame is not what the door reads where it stands.
#[derive(Clone, Debug, PartialEq)]
pub enum FrameFault {
    // The bytes end inside the frame's length, or before the bytes that length counts.
    Cut,
    // It is frame 0 or a member of frame 0 names it, and the call holds no such frame.
    Missing,
    // A second member names it, or a member names frame 0, which every call names by standing first.
    NamedTwice,
    // No member of frame 0 names it.
    Unnamed,
    NotJson(JsonError),
    // Its JSON is not what the door reads at this place: a member that is missing, of another kind or not one the door reads.
    Shape {
        place: &'static str,
        expected: &'static str,
    },
    Key(KeyBytesError),
    // It is the key of a record that the selection it was found for could not have found.
    Stray,
    // The device a seed carries is not one a store can hold.
    Device(DeviceError),
}

impl FrameFault {
    pub fn shape(place: &'static str, expected: &'static str) -> Self {
        Self::Shape { place, expected }
    }

    // What the door answers the fault as: a word of a closed list, and nothing of the frame.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Cut => "cut",
            Self::Missing => "missing",
            Self::NamedTwice => "named-twice",
            Self::Unnamed => "unnamed",
            Self::NotJson(_) => "json",
            Self::Shape { .. } => "shape",
            Self::Key(_) => "key",
            Self::Stray => "stray",
            Self::Device(_) => "device",
        }
    }

    // The member or the item of frame 0 that a fault of shape stands at.
    pub fn place(&self) -> Option<&'static str> {
        match self {
            Self::Shape { place, .. } => Some(place),
            Self::Cut
            | Self::Missing
            | Self::NamedTwice
            | Self::Unnamed
            | Self::NotJson(_)
            | Self::Key(_)
            | Self::Stray
            | Self::Device(_) => None,
        }
    }
}

// Frames that are no call: the frame at fault, by its index, and why. A host's fault or another build's, and never a product's.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameError {
    frame: usize,
    fault: FrameFault,
}

impl FrameError {
    pub fn new(frame: usize, fault: FrameFault) -> Self {
        Self { frame, fault }
    }

    pub fn frame(&self) -> usize {
        self.frame
    }

    pub fn fault(&self) -> &FrameFault {
        &self.fault
    }
}

impl fmt::Display for FrameError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let frame = self.frame;
        match &self.fault {
            FrameFault::Cut => write!(formatter, "the bytes end inside frame {frame}"),
            FrameFault::Missing => write!(formatter, "frame {frame} is named and is not there"),
            FrameFault::NamedTwice => write!(formatter, "frame {frame} is named twice"),
            FrameFault::Unnamed => write!(formatter, "frame {frame} is named by nothing"),
            FrameFault::NotJson(error) => write!(formatter, "frame {frame} is not JSON: {error}"),
            FrameFault::Shape { place, expected } => {
                write!(formatter, "`{place}` of frame {frame} is not {expected}")
            }
            FrameFault::Key(error) => write!(formatter, "frame {frame} is no key: {error}"),
            FrameFault::Stray => write!(
                formatter,
                "frame {frame} is the key of a record its selection could not have found"
            ),
            FrameFault::Device(error) => {
                write!(
                    formatter,
                    "the device of frame {frame} is not one a store holds: {error}"
                )
            }
        }
    }
}

impl Error for FrameError {}
