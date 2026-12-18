use std::error::Error;
use std::fmt;

use binding::errors::StoredAccountError;
use domain::errors::RefreshError;
use domain::ids::TreeId;
use sync_server::errors::StoreFault;

// Why the listing worker's action did not finish: the store failed, the owner's account did not read, the refresh
// was not claimable, or other workers moved it at every attempt.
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
