use std::error::Error;
use std::fmt;

use sync_core::errors::{JsonError, RecordError, RegistryError};

use crate::hooks::questions::{Hook, Question};
use crate::identity::IdKind;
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

// A stored body that does not decode: its table, whose holder says what follows, and why. Printed for a log, it says a table, a place and this library's words, and nothing the body held.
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
            BodyFault::Json(error) => {
                write!(
                    formatter,
                    "a {table} body is not JSON at byte {}",
                    error.at()
                )
            }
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
            // Where a record is refused is named by its members, which a damaged body words itself.
            BodyFault::Record(_) => {
                write!(formatter, "a {table} body holds a record its type refuses")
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

// Why a canonical device is not one a replica's store can hold. It holds places and this library's words, and no text the device gave: a host logs it as it prints.
#[derive(Clone, Debug, PartialEq)]
pub enum DeviceError {
    Shape {
        place: &'static str,
        expected: &'static str,
    },
    // The law names the active replica by its state: the bound one, or else the anon one, here by its place among the device's replicas.
    Active {
        by_state: Option<usize>,
    },
    // A device is reachable only when each digest it states is the sum over the rows it holds: this cursor's, by its place among its replica's, is not.
    Digest {
        cursor: usize,
    },
    // A cursor's record names its scope's row sets: rows beside none, or staged beside one its type does not read, belong to nothing.
    RowsWithoutCursor {
        generation: u64,
    },
    // A store holds one record under a key, so a device names each record once. This one stands under the key of one before it, by its place among the records of its table as a seed puts them: replica by replica, and in each those its type reads before those kept as they came.
    NamedTwice {
        table: Table,
        place: usize,
    },
}

impl DeviceError {
    pub fn shape(place: &'static str, expected: &'static str) -> Self {
        Self::Shape { place, expected }
    }
}

impl fmt::Display for DeviceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Shape { place, expected } => write!(formatter, "{place} is not {expected}"),
            Self::Active {
                by_state: Some(replica),
            } => write!(
                formatter,
                "the device does not name replica {replica} of its list active, which its replicas' states do"
            ),
            Self::Active { by_state: None } => formatter.write_str(
                "the device names a replica active, and by its replicas' states none is",
            ),
            Self::Digest { cursor } => write!(
                formatter,
                "cursor {cursor} of a replica states a digest that its rows do not sum to"
            ),
            Self::RowsWithoutCursor { generation } => write!(
                formatter,
                "a row set of generation {generation} holds rows that no cursor record names"
            ),
            Self::NamedTwice { table, place } => write!(
                formatter,
                "record {place} of the table `{}`, counted as a seed puts them, stands under the key of one before it",
                table.name()
            ),
        }
    }
}

impl Error for DeviceError {}

// Why a request, or the gate of a write, is turned away with nothing written: expected, and answered to its caller as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    // A device is seeded into a store that holds nothing, and this table answered a record.
    StoreNotEmpty { table: Table },
    // A write needs a replica that writes, anon or bound, and the store holds none.
    NotWritable,
    // A write lands under the binding it was planned under, and the active replica's is another now.
    ReplicaChanged,
    // A sign-in, or the end of one that waits, of a store an account is signed in to: that account signs out first.
    SignedIn,
    // A sign-out of a store nobody is signed in to.
    SignedOut,
    // An account change while a sign-out of the store is open: it ends first, by its finish or its cancel.
    SignOutOpen,
    // The finish of a sign-out by the instance that began it, once a cancel ended it.
    SignOutEnded,
    // Unsent work is given up of a replica that lies dormant alone: this one is in use.
    NotDormant,
    // A sign-in brings together two device rows that differ under one key, and one holds work: no hook of its product merges them, so neither side gives way and nothing changes hands.
    DeviceRowsDiffer,
    // A product's hook answered of other products or rows than it was asked about, which is that product's bug.
    Misanswered(Hook),
    // What came back from the server is no answer of the law's, so nothing of it was taken: its host tells the engine that none came.
    UnreadAnswer,
    // A gesture that cannot be written as it was said, which a person's act can lead to: a second tap, a screen the store has moved under.
    Malformed(Malformed),
}

impl Refusal {
    // The code a refusal leaves the library with, which the door writes and a host logs.
    pub fn code(&self) -> &'static str {
        match self {
            Self::StoreNotEmpty { .. } => "store-not-empty",
            Self::NotWritable => "not-writable",
            Self::ReplicaChanged => "replica-changed",
            Self::SignedIn => "signed-in",
            Self::SignedOut => "signed-out",
            Self::SignOutOpen => "sign-out-open",
            Self::SignOutEnded => "sign-out-ended",
            Self::NotDormant => "not-dormant",
            Self::DeviceRowsDiffer => "device-rows-differ",
            Self::Misanswered(_) => "misanswered",
            Self::UnreadAnswer => "unread-answer",
            Self::Malformed(_) => "malformed",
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
            Self::NotWritable => formatter.write_str(
                "a write needs a replica that writes, and the store holds none that is anon or bound",
            ),
            Self::ReplicaChanged => formatter.write_str(
                "a write lands under the binding it was planned under, and the active replica's is another now",
            ),
            Self::SignedIn => formatter.write_str(
                "a sign-in begins and is cancelled while nobody is signed in, and an account is signed in to this store",
            ),
            Self::SignedOut => {
                formatter.write_str("a sign-out is of the account signed in, and none is signed in to this store")
            }
            Self::SignOutOpen => formatter.write_str(
                "an account change waits for the sign-out that is open in this store, which ends by its finish or its cancel",
            ),
            Self::SignOutEnded => formatter.write_str(
                "the sign-out this one finishes was cancelled, and its account is signed in still",
            ),
            Self::NotDormant => formatter.write_str(
                "unsent work is given up of a replica that lies dormant, and the one named is in use",
            ),
            Self::DeviceRowsDiffer => formatter.write_str(
                "the account's own replica holds another value under the key of a device row with work in it, and its product merges neither into the other",
            ),
            Self::UnreadAnswer => formatter
                .write_str("the server's answer is none of the law's, so nothing of it was taken"),
            Self::Misanswered(hook) => write!(
                formatter,
                "the hook `{}` answered of other products or rows than it was asked about",
                hook.name()
            ),
            Self::Malformed(malformed) => match malformed.change {
                Some(change) => write!(
                    formatter,
                    "the gesture is malformed at its change {change}: {}",
                    malformed.reason.name()
                ),
                None => write!(
                    formatter,
                    "the gesture is malformed: {}",
                    malformed.reason.name()
                ),
            },
        }
    }
}

impl Error for Refusal {}

// Why a gesture cannot be written, of a closed list, and the place among its changes of the one it stands at, where it stands at one. It holds nothing of what was typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Malformed {
    reason: MalformedReason,
    change: Option<usize>,
    segment: Option<usize>,
}

impl Malformed {
    pub fn new(reason: MalformedReason) -> Self {
        Self {
            reason,
            change: None,
            segment: None,
        }
    }

    pub fn at(reason: MalformedReason, change: usize) -> Self {
        Self {
            reason,
            change: Some(change),
            segment: None,
        }
    }

    pub fn reason(&self) -> MalformedReason {
        self.reason
    }

    pub fn change(&self) -> Option<usize> {
        self.change
    }

    // The same fault of one segment of an act, counted from its first.
    pub fn in_segment(self, segment: usize) -> Self {
        Self {
            segment: Some(segment),
            ..self
        }
    }

    pub fn segment(&self) -> Option<usize> {
        self.segment
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MalformedReason {
    // An update or a delete of a record that is not drawn.
    Absent,
    // A revive of an id that is not drawn and whose birth no spent id remembers.
    NoBorn,
    // A second change that writes a record an earlier change of the gesture wrote, other than a move and an update, which are one.
    Twice,
    // The record a create or a move is dropped below is in the list neither as it is drawn nor as it is stored.
    Anchor,
    // No id its label derives fits the domain of its type's ids.
    Id,
    // The gesture id its product gave is carried on the device already.
    GestureTaken,
    // A supersede in a replica that is not anonymous: what it holds may have been sent.
    SupersedeBound,
    // A superseded gesture that the replica does not hold whole in the gesture's scope and unsent.
    SupersedeGesture,
    // A string of its intents holds U+0000.
    Nul,
    // A written delta nests deeper than the deepest form that can come to hold it may, which is a notice's.
    TooDeep,
    // The replica's clock has no stamp left at the commit's moment.
    Clock,
    // A segment of an act writes a scope its product was given an id in, and no segment before it created the record that governs the scope.
    Unborn,
}

impl MalformedReason {
    // The word a host logs it by.
    pub fn name(self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::NoBorn => "no-born",
            Self::Twice => "twice",
            Self::Anchor => "anchor",
            Self::Id => "id",
            Self::GestureTaken => "gesture-taken",
            Self::SupersedeBound => "supersede-bound",
            Self::SupersedeGesture => "supersede-gesture",
            Self::Nul => "nul",
            Self::TooDeep => "too-deep",
            Self::Clock => "clock",
            Self::Unborn => "unborn",
        }
    }
}

// Why an evaluation ended before it decided: its level asked for what the slice lacks, it needs an id its host did not mint for it, more random bytes than its host gave or a product's answer, its request is turned away, or a body it read does not decode.
#[derive(Debug)]
pub enum Stopped {
    Lacking,
    // The ids the call is to come again with beside those it was given, one for each kind named.
    LackingIds(Vec<IdKind>),
    // How many random bytes the call is to come again with, those it was given among them.
    LackingDraws(usize),
    // What a product is to answer before the call comes again.
    Asking(Question),
    Refused(Refusal),
    Corrupt(BodyError),
}

impl Stopped {
    // The same end of one segment of an act, whose segments before it read so many of the random bytes: a fault says which segment is at fault, and bytes are counted for the act.
    pub(crate) fn in_segment(self, segment: usize, drawn: usize) -> Self {
        match self {
            Self::Refused(Refusal::Malformed(malformed)) => malformed.in_segment(segment).into(),
            Self::LackingDraws(draws) => Self::LackingDraws(drawn + draws),
            stopped @ (Self::Lacking
            | Self::LackingIds(_)
            | Self::Asking(_)
            | Self::Refused(_)
            | Self::Corrupt(_)) => stopped,
        }
    }
}

impl From<Malformed> for Stopped {
    fn from(malformed: Malformed) -> Self {
        Self::Refused(Refusal::Malformed(malformed))
    }
}

impl From<BodyError> for Stopped {
    fn from(error: BodyError) -> Self {
        Self::Corrupt(error)
    }
}

// Why the creates of a gesture did not all come by an id: a label derives none that fits its type's ids, or the random bytes ran out before the last was minted, with how many the call is to come again with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unidentified {
    Malformed(Malformed),
    ShortOfDraws(usize),
}

impl From<Unidentified> for Stopped {
    fn from(unidentified: Unidentified) -> Self {
        match unidentified {
            Unidentified::Malformed(malformed) => malformed.into(),
            Unidentified::ShortOfDraws(draws) => Self::LackingDraws(draws),
        }
    }
}

// What a store handed back for a selection that the selection could not have found: the first such record, by its place among them. Under a range of search keys the key that tells is the search key it was met at.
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
            "record {} of an answer is not one its selection finds: a key or search key it does not hold, one out of its walk's order, one a second time, or a record past its limit",
            self.position
        )
    }
}

impl Error for AnswerError {}

// A `Lacks` that names nothing its transaction was not asked for before, by the call's name and the round: this library's bug or its host's own, and never a wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NothingNew {
    call: &'static str,
    round: usize,
}

impl NothingNew {
    pub fn new(call: &'static str, round: usize) -> Self {
        Self { call, round }
    }
}

impl fmt::Display for NothingNew {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { call, round } = self;
        write!(
            formatter,
            "round {round} of `{call}` lacks nothing that its transaction was not asked for before"
        )
    }
}

impl Error for NothingNew {}

// Random bytes that ran out before an id was whole: how many of its symbols they gave. 64 bytes cover any id, so a host that gave fewer has a bug.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntropyError {
    kind: IdKind,
    drawn: usize,
    length: usize,
}

impl EntropyError {
    pub fn new(kind: IdKind, drawn: usize, length: usize) -> Self {
        Self {
            kind,
            drawn,
            length,
        }
    }
}

impl fmt::Display for EntropyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            kind,
            drawn,
            length,
        } = self;
        write!(
            formatter,
            "the random bytes gave {drawn} of the {length} symbols an id of the kind `{}` takes",
            kind.name()
        )
    }
}

impl Error for EntropyError {}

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
    // It is the key a record was met at, its own or under a range of search keys its search key, which the selection it was found for could not have met there: not one of its, out of its walk's order, a second time, or past its limit.
    Stray,
    // The device a seed carries is not one a store can hold.
    Device(DeviceError),
    // Its random bytes ran out before the id they were given for was whole.
    Entropy(EntropyError),
}

impl FrameFault {
    // A fault of shape in so many words. A reader that answers one of an argument both where a call is decoded and where the reader is made names it once.
    pub const fn shape(place: &'static str, expected: &'static str) -> Self {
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
            Self::Entropy(_) => "entropy",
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
            | Self::Device(_)
            | Self::Entropy(_) => None,
        }
    }
}

impl fmt::Display for FrameFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cut => formatter.write_str("the bytes end inside it"),
            Self::Missing => formatter.write_str("it is named and is not there"),
            Self::NamedTwice => formatter.write_str("it is named twice"),
            Self::Unnamed => formatter.write_str("it is named by nothing"),
            Self::NotJson(error) => write!(formatter, "it is not JSON at byte {}", error.at()),
            Self::Shape { place, expected } => write!(formatter, "`{place}` is not {expected}"),
            Self::Key(error) => write!(formatter, "it is no key: {error}"),
            Self::Stray => formatter.write_str(
                "it is the key a record was met at, and its selection could not have met it there",
            ),
            Self::Device(error) => {
                write!(formatter, "its device is not one a store holds: {error}")
            }
            Self::Entropy(error) => write!(formatter, "it mints no id: {error}"),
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
        write!(formatter, "frame {}: {}", self.frame, self.fault)
    }
}

impl Error for FrameError {}

#[cfg(test)]
mod tests {
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{ReplicaId, ScopeRef};
    use sync_core::json::Json;

    use crate::model::confirmed_row::ConfirmedRow;
    use crate::model::device::Device;
    use crate::store::body::Body;
    use crate::store::key::{Handle, Key, KeyPart, RowSet, Table};

    fn probe_registry() -> Registry {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }

    // A host logs an error by its `Display`: a place, a table and this library's words, and nothing of what it was handed.
    #[test]
    fn a_device_that_is_refused_is_told_by_places_and_never_by_the_texts_it_held() {
        let registry = probe_registry();
        let said = |device: &str| {
            let device = Json::parse(device.as_bytes()).unwrap();
            Device::decode(&device, &registry).unwrap_err().to_string()
        };
        let replica = r#""meta":{"replica":"rp_00000000000000000000000000000001"}"#;

        assert_eq!(
            said(r#"{"active":"Dear diary","replicas":[]}"#),
            "the device names a replica active, and by its replicas' states none is"
        );
        assert_eq!(
            said(&format!(
                r#"{{"replicas":[{{{replica},"confirmed":{{"tree/DearDiary":[{{"t":"card","id":"cardAAAA0001"}}]}}}}]}}"#
            )),
            "a row set of generation 0 holds rows that no cursor record names"
        );
        assert_eq!(
            said(&format!(
                r#"{{"replicas":[{{{replica},"confirmed":{{"self/probe":[]}},"cursors":{{"self/probe":{{"digest":"Dear diary"}}}}}}]}}"#
            )),
            "cursor 0 of a replica states a digest that its rows do not sum to"
        );
        assert_eq!(
            said(r#"{"replicas":[{"meta":{"replica":"Dear diary"}}]}"#),
            "meta.replica is not a replica id"
        );
    }

    #[test]
    fn a_body_that_is_refused_is_told_by_its_table_and_never_by_a_name_it_held() {
        let registry = probe_registry();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let row_set = RowSet::new(handle, ScopeRef::new("self/probe").unwrap(), 0);
        let said = |row: &str| {
            let row = Json::parse(row.as_bytes()).unwrap();
            ConfirmedRow::new(row_set.clone(), &registry, &row).unwrap_err().to_string()
        };
        let no_json = Body::stored(
            Key::new(Table::DeviceRow, vec![KeyPart::text("replica")]),
            br#"{"Dear diary":"\q"}"#,
        );

        assert_eq!(
            said(
                r#"{"t":"card","id":"cardAAAA0001","f":{"Dear diary":["Big task","5000:0:r_aaaaaaaaaaaa"]}}"#
            ),
            "a ConfirmedRow body holds a record its type refuses"
        );
        assert_eq!(
            said(r#"{"t":"card","id":"cardAAAA0001","Dear diary":1}"#),
            "a ConfirmedRow body holds a record its type refuses"
        );
        assert_eq!(
            no_json.json().unwrap_err().to_string(),
            "a DeviceRow body is not JSON at byte 15"
        );
    }
}
