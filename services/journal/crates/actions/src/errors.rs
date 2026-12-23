use std::error::Error;
use std::fmt;

use echoes::answers::Refusal;
use echoes::errors::{BatchError, OptimisticLockingError, StepError};
use sync_server::errors::{OpenError, StoreFault};

// Why a batch of one account was not stored.
#[derive(Debug, PartialEq)]
pub enum CommitFailure {
    // A row it saves has moved since it was loaded, so the action loads and decides again.
    Moved(OptimisticLockingError),
    Fenced,
    Erased,
    Store(StoreFault),
}

impl From<OpenError> for CommitFailure {
    fn from(error: OpenError) -> CommitFailure {
        match error {
            OpenError::Fenced => CommitFailure::Fenced,
            OpenError::Erased => CommitFailure::Erased,
            OpenError::Store(fault) => CommitFailure::Store(fault),
        }
    }
}

impl From<BatchError<StoreFault>> for CommitFailure {
    fn from(error: BatchError<StoreFault>) -> CommitFailure {
        match error {
            BatchError::Conflict(moved) => CommitFailure::Moved(moved),
            BatchError::Fault(fault) => CommitFailure::Store(fault),
        }
    }
}

impl From<StoreFault> for CommitFailure {
    fn from(fault: StoreFault) -> CommitFailure {
        CommitFailure::Store(fault)
    }
}

// Why an action did not finish.
#[derive(Debug, PartialEq)]
pub enum ActionFailure {
    Store(StoreFault),
    // The platform is linking the account away. It holds nothing, and takes no write until that is done.
    Fenced,
    Contended { attempts: usize },
}

impl ActionFailure {
    // Asked again, it may finish.
    pub fn is_transient(&self) -> bool {
        match self {
            ActionFailure::Store(fault) => matches!(fault, StoreFault::Transient(_)),
            ActionFailure::Fenced | ActionFailure::Contended { .. } => true,
        }
    }
}

impl fmt::Display for ActionFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ActionFailure::Store(fault) => write!(formatter, "{fault}"),
            ActionFailure::Fenced => formatter.write_str("the account takes no write now"),
            ActionFailure::Contended { attempts } => write!(
                formatter,
                "another write moved a row under each of {attempts} attempts"
            ),
        }
    }
}

impl Error for ActionFailure {}

impl From<StoreFault> for ActionFailure {
    fn from(fault: StoreFault) -> ActionFailure {
        ActionFailure::Store(fault)
    }
}

// Why a step brought its claimed page no further.
#[derive(Debug, PartialEq)]
pub enum Stop {
    Refused(Refusal),
    // The claim holds its page no more: the page was saved, its account erased or its Echoes turned off, or the claim's time ran out.
    Lost,
    Failed(ActionFailure),
}

impl From<Refusal> for Stop {
    fn from(refusal: Refusal) -> Stop {
        Stop::Refused(refusal)
    }
}

impl From<StepError> for Stop {
    fn from(error: StepError) -> Stop {
        match error {
            StepError::NothingOwed { .. }
            | StepError::NotReady { .. }
            | StepError::NotClaimed { .. }
            | StepError::BodyMoved { .. }
            | StepError::NotCut { .. }
            | StepError::EchoesOff { .. } => Stop::Lost,
        }
    }
}

impl From<StoreFault> for Stop {
    fn from(fault: StoreFault) -> Stop {
        Stop::Failed(ActionFailure::Store(fault))
    }
}

impl From<ActionFailure> for Stop {
    fn from(failure: ActionFailure) -> Stop {
        Stop::Failed(failure)
    }
}
