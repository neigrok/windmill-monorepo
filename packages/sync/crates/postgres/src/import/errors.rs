use std::error::Error;
use std::fmt;
use std::io;

use sync_core::clock::EpochMs;
use sync_core::digest::RowHash;
use sync_core::errors::{
    AccountNameError, DigestError, FoundName, JsonError, RecordError, ValueError,
};
use sync_core::id::{AccountId, ScopeKey};
use sync_core::limits::{IMPORT_LINE_BYTES, MAX_RECORD_BYTES};
use sync_server::errors::StoreFault;

use crate::errors::{Excerpt, HeadDifference};

// Why an import loaded nothing.
#[derive(Debug)]
pub enum ImportError {
    Store(StoreFault),
    Input(io::Error),
    Claimed,
    Occupied,
    Refused(ImportRefusal),
}

impl fmt::Display for ImportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(fault) => write!(formatter, "{fault}"),
            Self::Input(error) => write!(formatter, "the import cannot be read: {error}"),
            Self::Claimed => write!(
                formatter,
                "a service or a tool has the store; an import runs while neither does"
            ),
            Self::Occupied => write!(
                formatter,
                "the store holds a scope; an import fills one that holds none"
            ),
            Self::Refused(refusal) => write!(formatter, "{refusal}"),
        }
    }
}

impl Error for ImportError {}

impl From<StoreFault> for ImportError {
    fn from(fault: StoreFault) -> Self {
        Self::Store(fault)
    }
}

// Every fault an import found, in order, and the line it stopped reading at once they reached TOOL_FINDINGS.
#[derive(Debug, PartialEq)]
pub struct ImportRefusal {
    faults: Vec<ImportFault>,
    stopped_at: Option<u64>,
}

impl ImportRefusal {
    pub fn new(faults: Vec<ImportFault>, stopped_at: Option<u64>) -> Self {
        Self { faults, stopped_at }
    }

    pub fn faults(&self) -> &[ImportFault] {
        &self.faults
    }

    pub fn stopped_at(&self) -> Option<u64> {
        self.stopped_at
    }
}

impl fmt::Display for ImportRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "the import has {} faults", self.faults.len())?;
        if let Some(line) = self.stopped_at {
            write!(formatter, " by line {line}, and is read no further")?;
        }
        for fault in &self.faults {
            write!(formatter, "\n{fault}")?;
        }
        Ok(())
    }
}

// A rule an import breaks, and where: its line, its scope and its record, as far as each was read.
#[derive(Debug, PartialEq)]
pub struct ImportFault {
    line: u64,
    scope: Option<ScopeKey>,
    record: Option<Box<str>>,
    rule: ImportRule,
}

impl ImportFault {
    pub fn new(line: u64, rule: ImportRule) -> Self {
        Self {
            line,
            scope: None,
            record: None,
            rule,
        }
    }

    pub fn in_scope(self, scope: &ScopeKey) -> Self {
        Self {
            scope: Some(scope.clone()),
            ..self
        }
    }

    // The record by its type and its id's JCS.
    pub fn in_record(self, record: &str) -> Self {
        Self {
            record: Some(record.into()),
            ..self
        }
    }

    pub fn rule(&self) -> &ImportRule {
        &self.rule
    }
}

impl fmt::Display for ImportFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "line {}", self.line)?;
        if let Some(scope) = &self.scope {
            write!(formatter, ", {}", Excerpt::new(scope.as_str()))?;
        }
        if let Some(record) = &self.record {
            write!(formatter, ", {}", Excerpt::new(record))?;
        }
        write!(formatter, ": {}", Excerpt::new(&self.rule.to_string()))
    }
}

// What an import refuses, one variant for each check, worded from the values that broke it.
#[derive(Debug, PartialEq)]
pub enum ImportRule {
    // The lines and the entries they hold.
    LineTooLong,
    LineCut,
    LineWithoutHash,
    HashOther(RowHash),
    NotJson(JsonError),
    HoldsNul,
    NotOneEntry(usize),
    AccountName(AccountNameError),
    Member(RecordError),
    NotACount(&'static str, &'static str),
    NotADigest(DigestError),
    NotAState {
        state: Box<str>,
        dated: bool,
    },
    WrittenOtherwise {
        at: usize,
    },
    Misplaced(&'static str),
    Unscoped,
    OutOfOrder {
        after: Box<str>,
    },
    Unclosed,
    TotalOther {
        kind: &'static str,
        told: u64,
        read: u64,
    },

    // A scope.
    UnservedScope(ScopeKey),
    UnknownOwner(AccountId),
    Erased(AccountId),
    Fenced(AccountId),
    DeadProduct,
    TimePastNow {
        what: &'static str,
        ms: u64,
        now: EpochMs,
    },
    HeadOther(HeadDifference),
    CounterUncapped {
        type_name: Box<str>,
    },
    PurgedHolds,
    DeadBefore {
        dead_at: EpochMs,
        ru: EpochMs,
    },

    // A row or a spent id.
    ForeignScopeKind,
    IdOffRule(ValueError),
    UnknownField {
        part: &'static str,
    },
    Lifeless,
    Unborn,
    DeadKept,
    DeadSpent,
    SpentAlive,
    DeadHolding,
    StampUnset,
    ValueOffRule {
        field: Box<str>,
        error: ValueError,
    },
    TextTooLong {
        field: Box<str>,
        max: u64,
        unit: &'static str,
    },
    PutInPart {
        field: Box<str>,
    },
    SeqOutside {
        seq: u64,
        head: u64,
    },
    RevOutside {
        field: Box<str>,
        rev: u64,
        seq: u64,
    },
    Unnumbered {
        field: Box<str>,
    },
    Orphan {
        field: Box<str>,
    },
    ParentElsewhere {
        parent: Box<str>,
    },
    RecordTooLarge {
        bytes: usize,
    },
    IdHeldElsewhere(ScopeKey),

    // A kept revision.
    RevisionAlone,
    RevisionOfNoText {
        field: Box<str>,
    },
    RevisionOutside {
        field: Box<str>,
        rev: u64,
        below: u64,
    },
    RevisionForgotten {
        field: Box<str>,
        rev: u64,
    },
    RevisionAhead {
        archived_at: EpochMs,
        now: EpochMs,
    },

    // A tree, its record and its overlays.
    TreeUngoverned {
        governing_scope: ScopeKey,
    },
    TreeOutlived {
        tree: &'static str,
        record: &'static str,
    },
    RecordTreeless,
    OverlayTreeless,
    OverlayOutlived {
        overlay: Option<EpochMs>,
        tree: Option<EpochMs>,
    },
}

impl From<RecordError> for ImportRule {
    fn from(error: RecordError) -> Self {
        Self::Member(error)
    }
}

impl fmt::Display for ImportRule {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LineTooLong => {
                write!(formatter, "longer than {} bytes", IMPORT_LINE_BYTES.get())
            }
            Self::LineCut => write!(formatter, "cut before its line feed"),
            Self::LineWithoutHash => {
                write!(
                    formatter,
                    "not 64 hex digits of a sha256, a space and a text"
                )
            }
            Self::HashOther(found) => {
                write!(
                    formatter,
                    "its text hashes to {found}, not to the hash before it"
                )
            }
            Self::NotJson(error) => write!(formatter, "not JSON: {error}"),
            Self::HoldsNul => write!(formatter, "holds U+0000, which no admission takes"),
            Self::AccountName(error) => write!(formatter, "{error}"),
            Self::NotOneEntry(found) => {
                write!(formatter, "{found} entries in one line, which holds one")
            }
            Self::Member(error) => write!(formatter, "{error}"),
            Self::NotACount(member, found) => write!(
                formatter,
                "{member}: {found} is not a count from 0 to 2^53 - 1"
            ),
            Self::NotADigest(error) => write!(formatter, "digest: {error}"),
            Self::NotAState { state, dated: true } => {
                write!(
                    formatter,
                    "state: {} with a deadAt, where dead or purged has one",
                    FoundName::new(state)
                )
            }
            Self::NotAState {
                state,
                dated: false,
            } => {
                write!(
                    formatter,
                    "state: {} without a deadAt, where alive alone has none",
                    FoundName::new(state)
                )
            }
            Self::WrittenOtherwise { at } => write!(
                formatter,
                "reads back otherwise from byte {at}: not canonical, or more than its record keeps"
            ),
            Self::Misplaced(after) => {
                write!(
                    formatter,
                    "stands after {after}, where none of its kind does"
                )
            }
            Self::Unscoped => write!(formatter, "stands before any scope"),
            Self::OutOfOrder { after } => {
                write!(
                    formatter,
                    "stands after {after}, which it equals or comes before"
                )
            }
            Self::Unclosed => write!(formatter, "the import ends without its totals"),
            Self::TotalOther { kind, told, read } => {
                write!(formatter, "{told} {kind} told, {read} read")
            }
            Self::UnservedScope(key) => {
                write!(formatter, "the registry serves no scope {}", key.as_str())
            }
            Self::UnknownOwner(owner) => {
                write!(
                    formatter,
                    "its owner {} is no account above",
                    owner.as_str()
                )
            }
            Self::Erased(account) => {
                write!(
                    formatter,
                    "account {} is erased in this store",
                    account.as_str()
                )
            }
            Self::Fenced(account) => {
                write!(
                    formatter,
                    "account {} is fenced in this store",
                    account.as_str()
                )
            }
            Self::DeadProduct => write!(formatter, "a product's scope never dies"),
            Self::TimePastNow { what, ms, now } => write!(
                formatter,
                "its {what} is at {ms}, past now, {}, by more than clocks differ",
                now.get()
            ),
            Self::HeadOther(difference) => write!(formatter, "{difference}"),
            Self::CounterUncapped { type_name } => {
                write!(
                    formatter,
                    "a counter of {type_name}, which has no cap in this scope"
                )
            }
            Self::PurgedHolds => write!(
                formatter,
                "purged, and tells of rows, spent ids or revisions"
            ),
            Self::DeadBefore { dead_at, ru } => write!(
                formatter,
                "its deadAt is {}, before the ru of a row it holds, {}, by more than clocks differ",
                dead_at.get(),
                ru.get()
            ),
            Self::ForeignScopeKind => write!(formatter, "its type lives in scopes of another kind"),
            Self::IdOffRule(error) => write!(formatter, "id: {error}"),
            Self::UnknownField { part } => write!(
                formatter,
                "{part}: holds a field the registry does not declare"
            ),
            Self::Lifeless => write!(formatter, "no life, where its type has one"),
            Self::Unborn => write!(formatter, "alive without a born, which its type's ids have"),
            Self::DeadKept => write!(formatter, "a dead row, where its type spends the id of one"),
            Self::DeadSpent => write!(formatter, "a spent id, where its type keeps a dead row"),
            Self::SpentAlive => write!(formatter, "a spent id that is alive"),
            Self::DeadHolding => {
                write!(
                    formatter,
                    "dead with fields, where its type never revives one"
                )
            }
            Self::StampUnset => write!(formatter, "holds the unset stamp"),
            Self::ValueOffRule { field, error } => write!(formatter, "f.{field}: {error}"),
            Self::TextTooLong { field, max, unit } => {
                write!(formatter, "x.{field}: longer than {max} {unit}")
            }
            Self::PutInPart { field } => write!(
                formatter,
                "f.{field}: not of its life's put, which writes every client field at one stamp"
            ),
            Self::SeqOutside { seq, head } => {
                write!(
                    formatter,
                    "its seq is {seq}, outside 1 to its scope's {head}"
                )
            }
            Self::RevOutside { field, rev, seq } => {
                write!(
                    formatter,
                    "x.{field}: its rev is {rev}, outside 1 to the row's seq, {seq}"
                )
            }
            Self::Unnumbered { field } => write!(formatter, "alive without its serial {field}"),
            Self::Orphan { field } => write!(formatter, "alive without its parent, {field}"),
            Self::ParentElsewhere { parent } => {
                write!(formatter, "its parent {parent} is not in its scope")
            }
            Self::RecordTooLarge { bytes } => {
                write!(
                    formatter,
                    "{bytes} bytes, past the record's {}",
                    MAX_RECORD_BYTES.get()
                )
            }
            Self::IdHeldElsewhere(scope) => {
                write!(formatter, "its id is one {} holds too", scope.as_str())
            }
            Self::RevisionAlone => write!(formatter, "a revision without its row before it"),
            Self::RevisionOfNoText { field } => {
                write!(
                    formatter,
                    "a revision of {field}, which is no text of its row's type"
                )
            }
            Self::RevisionOutside { field, rev, below } => write!(
                formatter,
                "a revision of {field} at rev {rev}, outside 1 to below {below}, where it was superseded"
            ),
            Self::RevisionForgotten { field, rev } => write!(
                formatter,
                "a revision of {field} at rev {rev}, whose text is blank and forgot its older versions"
            ),
            Self::RevisionAhead { archived_at, now } => write!(
                formatter,
                "a revision replaced at {}, after the import's own clock, {}",
                archived_at.get(),
                now.get()
            ),
            Self::TreeUngoverned { governing_scope } => {
                write!(formatter, "{governing_scope} holds no record of this tree")
            }
            Self::TreeOutlived { tree, record } => {
                write!(formatter, "the tree is {tree}, and its record is {record}")
            }
            Self::RecordTreeless => write!(formatter, "alive, and its tree's scope is missing"),
            Self::OverlayTreeless => write!(formatter, "its tree's scope is missing"),
            Self::OverlayOutlived { overlay, tree } => {
                let died = |at: &Option<EpochMs>| {
                    at.map_or("alive".into(), |at| format!("dead since {}", at.get()))
                };
                write!(
                    formatter,
                    "the overlay is {}, and its tree {}",
                    died(overlay),
                    died(tree)
                )
            }
        }
    }
}
