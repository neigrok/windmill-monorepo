use std::error::Error;
use std::fmt;

use sync_core::errors::{
    AccountNameError, DigestError, FoundValue, IdError, JsonError, RecordError, StampError,
};
use sync_core::id::{AccountId, ScopeKey, TreeId};
use sync_core::json::Json;
use sync_server::errors::{EpochError, StoreFault};

// A server state the memory store cannot be seeded from, or cannot write back: where, and why.
#[derive(Debug, PartialEq)]
pub struct StateError {
    place: Box<str>,
    fault: StateFault,
}

#[derive(Debug, PartialEq)]
pub enum StateFault {
    NotA {
        expected: &'static str,
        found: Json,
    },
    UnknownMember(Box<str>),
    MissingMember(Box<str>),
    Id(IdError),
    AccountName(AccountNameError),
    Epoch(EpochError),
    Record(RecordError),
    Digest(DigestError),
    Stamp(StampError),
    UndeclaredType(Box<str>),
    UndeclaredField(Box<str>),
    KindMismatch {
        kind: Box<str>,
        place: &'static str,
    },
    Owner {
        owner: AccountId,
        account: AccountId,
    },
    GovernedProduct(Box<str>),
    OverlayGovernor {
        governed_by: Box<str>,
        tree: ScopeKey,
    },
    TreeGovernor {
        governed_by: Box<str>,
        tree: TreeId,
    },
    NotAGovernor(Box<str>),
    DeadAt {
        state: &'static str,
    },
    DeadFields(Box<str>),
    HeadlessRows(ScopeKey),
    Store(StoreFault),
    NotJson(JsonError),
    Product(Box<str>),
}

impl StateError {
    pub fn new(place: &str, fault: StateFault) -> Self {
        Self {
            place: place.into(),
            fault,
        }
    }

    pub fn not_a(place: &str, expected: &'static str, found: &Json) -> Self {
        let found = found.clone();
        Self::new(place, StateFault::NotA { expected, found })
    }

    pub fn place(&self) -> &str {
        &self.place
    }

    pub fn fault(&self) -> &StateFault {
        &self.fault
    }
}

impl fmt::Display for StateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let place = &self.place;
        match &self.fault {
            StateFault::NotA { expected, found } => {
                write!(
                    formatter,
                    "{place} holds {}, not {expected}",
                    FoundValue::new(found)
                )
            }
            StateFault::UnknownMember(name) => {
                write!(
                    formatter,
                    "{place} holds {name:?}, which a server state does not"
                )
            }
            StateFault::MissingMember(name) => write!(formatter, "{place} lacks {name:?}"),
            StateFault::Id(error) => write!(formatter, "{place}: {error}"),
            StateFault::AccountName(error) => write!(formatter, "{place}: {error}"),
            StateFault::Epoch(error) => write!(formatter, "{place}: {error}"),
            StateFault::Record(error) => {
                write!(formatter, "{place} is no row of its type: {error}")
            }
            StateFault::Digest(error) => write!(formatter, "{place}: {error}"),
            StateFault::Stamp(error) => write!(formatter, "{place}: {error}"),
            StateFault::UndeclaredType(name) => write!(
                formatter,
                "{place} names the type {name:?}, which the registry does not declare"
            ),
            StateFault::UndeclaredField(name) => write!(
                formatter,
                "{place} names the field {name:?}, which its type does not declare"
            ),
            StateFault::KindMismatch { kind, place: keyed } => write!(
                formatter,
                "{place} is of kind {kind:?}, but its key names a {keyed} scope"
            ),
            StateFault::Owner { owner, account } => write!(
                formatter,
                "{place} is owned by {:?}, but its key names the account {:?}",
                owner.as_str(),
                account.as_str()
            ),
            StateFault::GovernedProduct(governed_by) => write!(
                formatter,
                "{place} is governed by {governed_by:?}, but no record governs a product scope"
            ),
            StateFault::OverlayGovernor { governed_by, tree } => write!(
                formatter,
                "{place} is governed by {governed_by:?}, but an overlay is governed by its tree {tree}"
            ),
            StateFault::TreeGovernor { governed_by, tree } => write!(
                formatter,
                "{place} is governed by {governed_by:?}, but a tree by `<scope>#<type>#{}`",
                tree.as_str()
            ),
            StateFault::NotAGovernor(name) => {
                write!(
                    formatter,
                    "{place} names the type {name:?}, which governs no tree"
                )
            }
            StateFault::DeadAt { state } => write!(
                formatter,
                "{place} is {state}, so it holds deadAt exactly when it is dead"
            ),
            StateFault::DeadFields(type_name) => write!(
                formatter,
                "{place} is a dead row of {type_name:?}, which does not revive, so it holds no field"
            ),
            StateFault::HeadlessRows(scope) => write!(
                formatter,
                "{place} names the scope {scope}, but state.scopes holds no head of it"
            ),
            StateFault::Store(fault) => write!(formatter, "{place}: {fault}"),
            StateFault::NotJson(error) => {
                write!(formatter, "{place} is stored as no JSON: {error}")
            }
            StateFault::Product(reason) => {
                write!(formatter, "{place} is not read by its product: {reason}")
            }
        }
    }
}

impl Error for StateError {}

// A store's fault while a whole state is seeded into it or read out of it.
impl From<StoreFault> for StateError {
    fn from(fault: StoreFault) -> Self {
        Self::new("store", StateFault::Store(fault))
    }
}
