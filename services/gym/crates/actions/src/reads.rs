use std::future::Future;
use std::sync::Arc;

use binding::declarations::Declarations;
use binding::door::read_account::{ReadAccount, ReadDesk, SnapshotAccount};
use binding::door::write_action::DoorAnswer;
use binding::log_tables::{SetTable, WorkoutTable};
use domain::ids::AccountId;
use sync_server::ports::store::Store;

use crate::close_stale::CloseStaleAction;
use crate::errors::ReadFailure;
use crate::writes::Writes;

// A read one of the service's doors asks for, of one snapshot of the account.
pub trait ReadAction: Send + Sync {
    type Answer: Send;

    // Whether an abandoned workout is closed first, so the answer shows it as every device does.
    fn closes_stale(&self) -> bool;

    fn read<A: ReadAccount>(
        &self,
        account: &mut A,
    ) -> impl Future<Output = Result<Self::Answer, ReadFailure>> + Send;
}

// What the doors read through: the port a door holds the reads by.
pub trait Reads: Send + Sync {
    fn read<A: ReadAction>(
        &self,
        account: &AccountId,
        action: &A,
    ) -> impl Future<Output = Result<A::Answer, ReadFailure>> + Send;
}

// The reads over one store, and the engine that closes what was abandoned.
pub struct StoreReads<S, W, T, E> {
    store: Arc<S>,
    desk: ReadDesk<W, T>,
    writes: Arc<E>,
}

impl<S, W, T, E> StoreReads<S, W, T, E> {
    pub fn new(store: Arc<S>, desk: ReadDesk<W, T>, writes: Arc<E>) -> Self {
        Self {
            store,
            desk,
            writes,
        }
    }
}

impl<S, W, T, E> Reads for StoreReads<S, W, T, E>
where
    S: Store,
    W: WorkoutTable<S::Read>,
    T: SetTable<S::Read>,
    E: Writes,
{
    async fn read<A: ReadAction>(
        &self,
        account: &AccountId,
        action: &A,
    ) -> Result<A::Answer, ReadFailure> {
        if action.closes_stale() {
            match self.writes.write(account, CloseStaleAction).await? {
                DoorAnswer::Done(()) => {}
                DoorAnswer::Refused(refusal) => return Err(ReadFailure::Refused(refusal)),
                DoorAnswer::Stopped { code } => return Err(ReadFailure::Unsettled { code }),
            }
        }

        let account = Declarations::engine_account(account)?;
        let mut read = self.store.read().await?;
        let mut account = SnapshotAccount::new(&self.desk, account, &mut read);
        action.read(&mut account).await
    }
}
