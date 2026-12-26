use std::error::Error;
use std::fmt;
use std::time::Duration;

use binding::errors::AdmissionFault;
use product_gym::errors::Refusal;
use sync_server::errors::{CallError, EngineRefusal, StoreFault};

// No turn to read a whole log came for all the time one waited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoLogTurn {
    waited: Duration,
}

impl NoLogTurn {
    pub fn new(waited: Duration) -> Self {
        Self { waited }
    }
}

impl fmt::Display for NoLogTurn {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "no turn to read a whole log came within {} s",
            self.waited.as_secs()
        )
    }
}

impl Error for NoLogTurn {}

// Why a write has no answer: its admission failed, or no turn was free for it.
#[derive(Debug)]
pub enum WriteFailure {
    NoLogTurn(NoLogTurn),
    Account(StoreFault),
    Admission(AdmissionFault),
    Call(CallError),
    Unserved(EngineRefusal),
    Exchanges { most: usize },
}

impl WriteFailure {
    // Whether the same write, sent again, may be answered.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::NoLogTurn(_)
            | Self::Call(CallError::Transient(_))
            | Self::Unserved(_)
            | Self::Exchanges { .. } => true,
            Self::Account(_)
            | Self::Admission(_)
            | Self::Call(CallError::Unrecorded { .. } | CallError::Fenced) => false,
        }
    }
}

impl fmt::Display for WriteFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoLogTurn(no_turn) => write!(formatter, "{no_turn}"),
            Self::Account(fault) => write!(formatter, "{fault}"),
            Self::Admission(fault) => write!(formatter, "{fault}"),
            Self::Call(error) => write!(formatter, "{error}"),
            Self::Unserved(refusal) => write!(formatter, "the engine took no call: {refusal}"),
            Self::Exchanges { most } => write!(
                formatter,
                "the account has {most} exchanges under way already, as many as one may: retry once one ends"
            ),
        }
    }
}

impl Error for WriteFailure {}

impl From<NoLogTurn> for WriteFailure {
    fn from(no_turn: NoLogTurn) -> Self {
        Self::NoLogTurn(no_turn)
    }
}

impl From<AdmissionFault> for WriteFailure {
    fn from(fault: AdmissionFault) -> Self {
        Self::Admission(fault)
    }
}

// Why a read has no answer: gym refuses it, its turn did not come, the store failed, or a stale workout stayed open.
#[derive(Debug)]
pub enum ReadFailure {
    NoLogTurn(NoLogTurn),
    Refused(Refusal),
    Store(StoreFault),
    Write(WriteFailure),
    Unsettled { code: Box<str> },
}

impl ReadFailure {
    // Whether the same read, asked again, may be answered.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::NoLogTurn(_) | Self::Store(StoreFault::Transient(_)) => true,
            Self::Write(failure) => failure.is_transient(),
            Self::Refused(_) | Self::Store(StoreFault::Fault(_)) | Self::Unsettled { .. } => false,
        }
    }
}

impl fmt::Display for ReadFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoLogTurn(no_turn) => write!(formatter, "{no_turn}"),
            Self::Refused(refusal) => write!(formatter, "{refusal}"),
            Self::Store(fault) => write!(formatter, "{fault}"),
            Self::Write(failure) => write!(formatter, "{failure}"),
            Self::Unsettled { code } => {
                write!(
                    formatter,
                    "an abandoned workout was not closed, by {code:?}"
                )
            }
        }
    }
}

impl Error for ReadFailure {}

impl From<NoLogTurn> for ReadFailure {
    fn from(no_turn: NoLogTurn) -> Self {
        Self::NoLogTurn(no_turn)
    }
}

impl From<Refusal> for ReadFailure {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<StoreFault> for ReadFailure {
    fn from(fault: StoreFault) -> Self {
        Self::Store(fault)
    }
}

impl From<WriteFailure> for ReadFailure {
    fn from(failure: WriteFailure) -> Self {
        Self::Write(failure)
    }
}
