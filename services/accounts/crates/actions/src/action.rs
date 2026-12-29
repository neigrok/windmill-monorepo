use std::error::Error;
use std::fmt;
use std::future::Future;
use std::sync::Arc;

use domain::account::AccountId;
use domain::arrival::Arrival;
use domain::caller::SignedIn;
use domain::clock::{Clock, EpochMillis};
use domain::secrets::{Digest, Mint};
use domain::session::{SessionId, UserAgent};
use domain::sign_in::ForkSource;
use storage::database::Database;
use storage::errors::{OptimisticLockingError, SaveError, StoreFault};

// What every action works with.
#[derive(Clone)]
pub struct Workbench {
    pub database: Database,
    pub clock: Arc<dyn Clock>,
    pub mint: Arc<dyn Mint>,
}

impl Workbench {
    pub fn arrival(&self, user_agent: &UserAgent, fork_source: Option<&ForkSource>) -> Arrival {
        Arrival {
            fork_source: fork_source.cloned(),
            user_agent: user_agent.clone(),
            new_account: AccountId::new(self.mint.id()),
            session: SessionId::new(self.mint.id()),
            token: self.mint.token(),
        }
    }

    pub async fn find_signed_in(
        &self,
        session: &Digest,
        now: EpochMillis,
    ) -> Result<Option<SignedIn>, StoreFault> {
        let Some(session) = self.database.sessions().find_by_digest(session).await? else {
            return Ok(None);
        };
        let Some(account) = self.database.accounts().find(session.account()).await? else {
            return Ok(None);
        };

        Ok(SignedIn::new(session, account, now))
    }
}

// One use of the service: it loads, the domain decides, one batch writes. A lost race begins it again from the loading.
pub trait Action: Sync {
    type Input: Sync;
    type Outcome: Send;

    const ATTEMPTS: usize = 8;

    fn attempt(
        &self,
        input: &Self::Input,
    ) -> impl Future<Output = Result<Self::Outcome, AttemptError>> + Send;

    fn run(
        &self,
        input: &Self::Input,
    ) -> impl Future<Output = Result<Self::Outcome, ActionError>> + Send {
        async move {
            for _ in 0..Self::ATTEMPTS {
                match self.attempt(input).await {
                    Ok(outcome) => return Ok(outcome),
                    Err(AttemptError::Moved(_)) => {}
                    Err(AttemptError::Store(fault)) => return Err(ActionError::Store(fault)),
                }
            }
            Err(ActionError::Contended {
                attempts: Self::ATTEMPTS,
            })
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttemptError {
    Moved(OptimisticLockingError),
    Store(StoreFault),
}

impl From<StoreFault> for AttemptError {
    fn from(fault: StoreFault) -> Self {
        Self::Store(fault)
    }
}

impl From<SaveError> for AttemptError {
    fn from(error: SaveError) -> Self {
        match error {
            SaveError::Moved(moved) => Self::Moved(moved),
            SaveError::Store(fault) => Self::Store(fault),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionError {
    Store(StoreFault),
    Contended { attempts: usize },
}

impl fmt::Display for ActionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(fault) => write!(formatter, "{fault}"),
            Self::Contended { attempts } => {
                write!(
                    formatter,
                    "other writes came first in each of {attempts} attempts"
                )
            }
        }
    }
}

impl Error for ActionError {}
