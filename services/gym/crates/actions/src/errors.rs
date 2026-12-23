use std::error::Error;
use std::fmt;

use binding::errors::AdmissionFault;
use domain::errors::Refusal;
use sync_server::errors::{CallError, EngineRefusal, StoreFault};

// Why a write has no answer: its admission failed, or no turn was free for it.
#[derive(Debug)]
pub enum WriteFailure {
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
            Self::Call(CallError::Transient(_)) | Self::Unserved(_) | Self::Exchanges { .. } => {
                true
            }
            Self::Account(_)
            | Self::Admission(_)
            | Self::Call(CallError::Unrecorded { .. } | CallError::Fenced) => false,
        }
    }
}

impl fmt::Display for WriteFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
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

impl From<AdmissionFault> for WriteFailure {
    fn from(fault: AdmissionFault) -> Self {
        Self::Admission(fault)
    }
}

// Why a read has no answer: gym refuses what it asks for, the store failed, or an abandoned workout could not be closed.
#[derive(Debug)]
pub enum ReadFailure {
    Refused(Refusal),
    Store(StoreFault),
    Write(WriteFailure),
    Unsettled { code: Box<str> },
}

impl ReadFailure {
    // Whether the same read, asked again, may be answered.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Store(StoreFault::Transient(_)) => true,
            Self::Write(failure) => failure.is_transient(),
            Self::Refused(_) | Self::Store(StoreFault::Fault(_)) | Self::Unsettled { .. } => false,
        }
    }
}

impl fmt::Display for ReadFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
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
