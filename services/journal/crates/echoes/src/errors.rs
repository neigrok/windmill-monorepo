use std::error::Error;
use std::fmt;

use product_journal::clock::EpochMillis;
use product_journal::day::Day;

use crate::ids::{AccountId, Version};

// A segmenter named no start on a page that has more than one atom: it decided nothing, so the call failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoStartNamed {
    atoms: usize,
}

impl NoStartNamed {
    pub fn new(atoms: usize) -> NoStartNamed {
        NoStartNamed { atoms }
    }
}

impl fmt::Display for NoStartNamed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "a page of {} atoms was answered without the start of any unit",
            self.atoms
        )
    }
}

impl Error for NoStartNamed {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotFinite {
    at: usize,
    components: usize,
}

impl NotFinite {
    pub fn new(at: usize, components: usize) -> NotFinite {
        NotFinite { at, components }
    }
}

impl fmt::Display for NotFinite {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "component {} of an embedding of {} is not a finite number",
            self.at, self.components
        )
    }
}

impl Error for NotFinite {}

// The embedder gave another number of vectors than the texts it was asked for, so none can be told to its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbeddingCount {
    asked: usize,
    answered: usize,
}

impl EmbeddingCount {
    pub fn new(asked: usize, answered: usize) -> EmbeddingCount {
        EmbeddingCount { asked, answered }
    }
}

impl fmt::Display for EmbeddingCount {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "the embedder was asked for {} passages and answered {}",
            self.asked, self.answered
        )
    }
}

impl Error for EmbeddingCount {}

// Why a page takes no step of a derivation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepError {
    NothingOwed { day: Day },
    NotReady { day: Day, ready_at: EpochMillis },
    NotClaimed { day: Day, until: EpochMillis },
    BodyMoved { day: Day },
    NotCut { day: Day },
    EchoesOff { day: Day },
}

impl fmt::Display for StepError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StepError::NothingOwed { day } => {
                write!(
                    formatter,
                    "nothing is owed for {}, so it cannot be claimed",
                    day.text()
                )
            }
            StepError::NotReady { day, ready_at } => write!(
                formatter,
                "{} cannot be claimed before {}",
                day.text(),
                ready_at.millis()
            ),
            StepError::NotClaimed { day, until } => write!(
                formatter,
                "{} is held no more by the claim that ends at {}, so it takes no answer from it",
                day.text(),
                until.millis()
            ),
            StepError::BodyMoved { day } => write!(
                formatter,
                "the passages are of a body that {} no longer has",
                day.text()
            ),
            StepError::NotCut { day } => write!(
                formatter,
                "{} cannot be judged before its own body is cut by the versions served",
                day.text()
            ),
            StepError::EchoesOff { day } => write!(
                formatter,
                "Echoes was turned off while {} was at work, so nothing of it is stored",
                day.text()
            ),
        }
    }
}

impl Error for StepError {}

// A row that a step loaded and another write has moved since. The step loads again and decides again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OptimisticLockingError {
    Page {
        account: AccountId,
        day: Day,
        loaded: Version,
    },
    Account {
        account: AccountId,
        loaded: Version,
    },
}

impl fmt::Display for OptimisticLockingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OptimisticLockingError::Page {
                account,
                day,
                loaded,
            } => write!(
                formatter,
                "the echo page {} of {} was loaded at version {}, and another write has moved it since",
                day.text(),
                account.as_str(),
                loaded.value()
            ),
            OptimisticLockingError::Account { account, loaded } => write!(
                formatter,
                "the echo account {} was loaded at version {}, and another write has moved it since",
                account.as_str(),
                loaded.value()
            ),
        }
    }
}

impl Error for OptimisticLockingError {}

// Why a batch was not written: a row it saves has moved, or the store failed.
#[derive(Debug, PartialEq)]
pub enum BatchError<F> {
    Conflict(OptimisticLockingError),
    Fault(F),
}

impl<F: fmt::Display> fmt::Display for BatchError<F> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BatchError::Conflict(conflict) => write!(formatter, "{conflict}"),
            BatchError::Fault(fault) => write!(formatter, "{fault}"),
        }
    }
}

impl<F: fmt::Debug + fmt::Display> Error for BatchError<F> {}
