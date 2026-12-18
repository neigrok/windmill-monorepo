use std::error::Error;
use std::fmt;

use binding::errors::{CallRefusal, StoredAccountError};
use domain::errors::{ForkError, RefreshError};
use domain::ids::{AccountId, RequestId, TreeId};
use sync_server::errors::{CallError, EngineRefusal, StoreFault};

// Why a listing worker's action did not finish.
#[derive(Debug)]
pub enum RefreshFailure {
    Store(StoreFault),
    Account(StoredAccountError),
    Claim(RefreshError),
    Contended {
        tree: Option<TreeId>,
        attempts: usize,
    },
}

impl fmt::Display for RefreshFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RefreshFailure::Store(fault) => write!(formatter, "{fault}"),
            RefreshFailure::Account(error) => write!(formatter, "{error}"),
            RefreshFailure::Claim(error) => write!(formatter, "{error}"),
            RefreshFailure::Contended {
                tree: Some(tree),
                attempts,
            } => write!(
                formatter,
                "the refresh of {} moved under each of {attempts} attempts",
                tree.text()
            ),
            RefreshFailure::Contended {
                tree: None,
                attempts,
            } => write!(
                formatter,
                "another worker claimed the refresh found under each of {attempts} attempts"
            ),
        }
    }
}

impl Error for RefreshFailure {}

impl From<StoreFault> for RefreshFailure {
    fn from(fault: StoreFault) -> Self {
        RefreshFailure::Store(fault)
    }
}

impl From<StoredAccountError> for RefreshFailure {
    fn from(error: StoredAccountError) -> Self {
        RefreshFailure::Account(error)
    }
}

impl From<RefreshError> for RefreshFailure {
    fn from(error: RefreshError) -> Self {
        RefreshFailure::Claim(error)
    }
}

// Why a read did not answer: the store or the stored account failed it, or the caller may read no such tree.
#[derive(Debug)]
pub enum ReadFailure {
    Store(StoreFault),
    Account(StoredAccountError),
    NoSuchTree(TreeId),
}

impl fmt::Display for ReadFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadFailure::Store(fault) => write!(formatter, "{fault}"),
            ReadFailure::Account(error) => write!(formatter, "{error}"),
            ReadFailure::NoSuchTree(tree) => {
                write!(formatter, "no tree {} the caller may read", tree.text())
            }
        }
    }
}

impl Error for ReadFailure {}

impl From<StoreFault> for ReadFailure {
    fn from(fault: StoreFault) -> Self {
        ReadFailure::Store(fault)
    }
}

impl From<StoredAccountError> for ReadFailure {
    fn from(error: StoredAccountError) -> Self {
        ReadFailure::Account(error)
    }
}

// Why a gallery page has no answer: the store failed, or held what no listing's source decodes from.
#[derive(Debug)]
pub enum GalleryFailure {
    Store(StoreFault),
    Account(StoredAccountError),
}

impl fmt::Display for GalleryFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GalleryFailure::Store(fault) => write!(formatter, "{fault}"),
            GalleryFailure::Account(error) => write!(formatter, "{error}"),
        }
    }
}

impl Error for GalleryFailure {}

impl From<StoreFault> for GalleryFailure {
    fn from(fault: StoreFault) -> Self {
        GalleryFailure::Store(fault)
    }
}

impl From<StoredAccountError> for GalleryFailure {
    fn from(error: StoredAccountError) -> Self {
        GalleryFailure::Account(error)
    }
}

// Why a server-origin call has no answer: an admit failed, no turn was free for it, or the caller is no account.
#[derive(Debug)]
pub enum CallFailure {
    Call(CallError),
    Unserved(EngineRefusal),
    Exchanges { most: usize },
    Caller(AccountId),
}

impl fmt::Display for CallFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CallFailure::Call(error) => write!(formatter, "{error}"),
            CallFailure::Unserved(refusal) => {
                write!(formatter, "the engine took no call: {refusal}")
            }
            CallFailure::Exchanges { most } => write!(
                formatter,
                "the caller has {most} exchanges under way already, as many as one account may: retry once one ends"
            ),
            CallFailure::Caller(caller) => {
                write!(
                    formatter,
                    "the account id {} is none the engine names",
                    caller.as_str()
                )
            }
        }
    }
}

impl Error for CallFailure {}

// Why a fork answered no copy: crowded out, refused before anything was written or by its stored answer, or failed.
#[derive(Debug)]
pub enum ForkFailure {
    Crowded { most: usize },
    Refused(CallRefusal<ForkError>),
    Stored(StoredFailure),
    Call(CallFailure),
    Store(StoreFault),
    Account(StoredAccountError),
}

impl fmt::Display for ForkFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ForkFailure::Crowded { most } => write!(
                formatter,
                "{most} forks are running already, as many as the engine runs at once: retry shortly"
            ),
            ForkFailure::Refused(refusal) => write!(formatter, "{refusal}"),
            ForkFailure::Stored(failure) => write!(formatter, "{failure}"),
            ForkFailure::Call(failure) => write!(formatter, "{failure}"),
            ForkFailure::Store(fault) => write!(formatter, "{fault}"),
            ForkFailure::Account(error) => write!(formatter, "{error}"),
        }
    }
}

// A stored answer that is no fork outcome, final as stored: named by its request and code, never by its values.
#[derive(Debug)]
pub struct StoredFailure {
    request: RequestId,
    code: Option<Box<str>>,
}

impl StoredFailure {
    pub fn new(request: RequestId, code: Option<&str>) -> Self {
        Self {
            request,
            code: code.map(Box::from),
        }
    }
}

impl fmt::Display for StoredFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let request = self.request.as_str();
        match &self.code {
            Some(code) => write!(
                formatter,
                "the fork's request {request} holds a refusal no fork makes, `{code}`: the fork failed for good"
            ),
            None => write!(
                formatter,
                "the fork's request {request} holds an answer with no receipt: the fork failed for good"
            ),
        }
    }
}

impl Error for ForkFailure {}

impl From<ForkError> for ForkFailure {
    fn from(refused: ForkError) -> Self {
        ForkFailure::Refused(CallRefusal::Own(refused))
    }
}

impl From<StoreFault> for ForkFailure {
    fn from(fault: StoreFault) -> Self {
        ForkFailure::Store(fault)
    }
}

impl From<StoredAccountError> for ForkFailure {
    fn from(error: StoredAccountError) -> Self {
        ForkFailure::Account(error)
    }
}
