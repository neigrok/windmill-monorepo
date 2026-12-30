use std::future::Future;
use std::sync::Arc;

use binding::declarations::Declarations;
use binding::door::read_account::{ReadAccount, ReadDesk, SnapshotAccount};
use binding::door::write_action::DoorAnswer;
use binding::log_tables::{SetTable, WorkoutTable};
use product_gym::ids::AccountId;
use sync_server::ports::store::Store;

use crate::close_stale::CloseStaleAction;
use crate::errors::{NoLogTurn, ReadFailure};
use crate::writes::Writes;

// A read one of the service's doors asks for, of one snapshot of the account.
pub trait ReadAction: Send + Sync {
    type Answer: Send;

    // Whether an abandoned workout is closed first, so the answer shows it as every device does.
    fn closes_stale(&self) -> bool;

    // Whether it holds the whole log at once, which it then waits its turn for.
    fn reads_whole_log(&self) -> bool;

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

// The turns whole logs are read in. One is taken before a connection, a snapshot or a lock, so who waits holds none.
pub trait LogTurns: Send + Sync {
    // It ends once it is let go: with what was read, or with the write that read it.
    type Turn: Send + Sync + 'static;

    fn take(&self) -> impl Future<Output = Result<Self::Turn, NoLogTurn>> + Send;
}

// The reads over one store, the engine that closes what was abandoned, and the turns of the whole logs.
pub struct StoreReads<S, W, T, E, L> {
    store: Arc<S>,
    desk: ReadDesk<W, T>,
    writes: Arc<E>,
    log_turns: Arc<L>,
}

impl<S, W, T, E, L> StoreReads<S, W, T, E, L> {
    pub fn new(store: Arc<S>, desk: ReadDesk<W, T>, writes: Arc<E>, log_turns: Arc<L>) -> Self {
        Self {
            store,
            desk,
            writes,
            log_turns,
        }
    }
}

impl<S, W, T, E, L> Reads for StoreReads<S, W, T, E, L>
where
    S: Store,
    W: WorkoutTable<S::Read>,
    T: SetTable<S::Read>,
    E: Writes,
    L: LogTurns,
{
    async fn read<A: ReadAction>(
        &self,
        account: &AccountId,
        action: &A,
    ) -> Result<A::Answer, ReadFailure> {
        let _turn = match action.reads_whole_log() {
            true => Some(self.log_turns.take().await?),
            false => None,
        };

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
